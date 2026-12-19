//! 其它设置（#624，对应基线 `v0.1.0:lib/pages/setting/models/extra_settings.dart`）。
//!
//! 项的有无、顺序、默认值、取值范围照基线，平台限定项按基线的平台分支显隐：
//! 桌面多「退出时最小化」，Android 多「允许三方APP访问私有存储」。基线桌面端的
//! 「缓存路径」属模块 11 下载（#357），本单不做。
//!
//! 改了之后在哪里生效：
//!
//! - 禁用 SSL 证书验证、HTTP/2、连接重试次数 / 间隔、代理：启动时装配一次
//!   （`bili_api::http::TransportConfig::install_default`，`main.rs`），同基线
//!   重启生效；
//! - 搜索建议、记录搜索历史、大家都在搜、搜索发现：每次打开搜索页时读
//!   （[`crate::search`]，基线 `SSearchController` 建出来时读）；搜索默认词：
//!   切开关立即取 / 清首页搜索框的默认词（基线 `onChanged`），启动时按它取；
//! - 显示热门推荐：启动时读（[`crate::popular`]，基线标了重启生效）；
//! - 展示追番时间表：启动时读（[`crate::pgc`]，基线重启生效）；
//! - 空降助手：开关由 [`crate::sponsor`] 每次开视频时读；点整行进配置页
//!   （[`super::sponsor_set`]，#625）；
//! - 快速收藏：开关与默认收藏夹由 [`crate::fav_panel`] 点「收藏」时读；
//! - 消息页禁用「收到的赞」：[`crate::whisper`] 摆入口、算红点时读；
//! - 最大缓存大小：写完立即交给封面磁盘缓存（`upkeep::apply_max_cache_size`）；
//! - 检查更新：打开时立即查一次（基线 `Update.checkUpdate(false)`），提示与新版本
//!   弹框在 `crate::update_dialog`（#627）。
//!
//! 只存设置、Slint 里还没有对应功能的（已知差异，写在 PR 里）：退出时最小化
//! （没有托盘，关窗即退出）、允许三方APP访问私有存储（要 JNI）、番剧片头 /
//! 片尾跳过类型（Slint 的空降只做 UGC）、使用外部浏览器打开链接（Slint 本来就
//! 交给外部浏览器）、预览 Live Photo、侧滑关闭二级页面、静默下载图片、图片菜单、震动
//! 反馈、AI 总结（详情页还没有 AI 总结入口）。
//!
//! 调试：`KK_NAV=…:settings-select=8` 打开本页；「设置代理」整行
//! `settings-tap=n` 打开 host / port 对话框，`settings-field=k:文本` 填第 k 个
//! 输入框，`settings-ok` 保存（会真的写设置，配 `KK_STORE` 用）。

use std::cell::RefCell;
use std::rc::Rc;

use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::cache_rules::{format_size, max_cache_size_from_mb};
use bili_domain::settings::{SettingValue, Settings, control, keys};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use super::item::{Item, Kind};
use super::{Dialog, render, toast, window, with_state};
use crate::session::api;
use crate::{
    AppWindow, PullRefreshSettings, SettingBuvidRow, SettingsUi, TabBounds, TabSwipeSettings,
};

const DESKTOP: bool = !cfg!(any(target_os = "android", target_os = "ios"));
const ANDROID: bool = cfg!(target_os = "android");

const KEY_PROXY_HOST: &str = "systemProxyHost";
const KEY_PROXY_PORT: &str = "systemProxyPort";

/// 「番剧片头/片尾跳过类型」的选项（基线 `SkipType.values` 的 label）。
const SKIP_TYPES: [&str; 5] = ["总是跳过", "跳过一次", "手动跳过", "仅显示", "禁用"];

crate::ui_local::ui_local! {
    /// 「选择默认收藏夹」里各项的收藏夹 id，与选项一一对应。
    static FOLDERS: RefCell<Vec<i64>> = const { RefCell::new(Vec::new()) };
}

fn switch(key: &'static str) -> Kind {
    Kind::Switch { key, split: None }
}

pub fn items() -> Vec<Item> {
    let mut items = Vec::new();
    if DESKTOP {
        items.push(Item::new("退出时最小化", switch("minimizeOnExit")));
    } else if ANDROID {
        items.push(
            Item::new("允许三方APP访问私有存储", switch("enableDocProvider"))
                .subtitle("允许三方APP（例如MT管理器）通过访问外部存储的方式访问私有存储下的文件"),
        );
    }
    items.extend([
        Item::new(
            "空降助手",
            Kind::Switch {
                key: keys::ENABLE_SPONSOR_BLOCK,
                split: Some(open_sponsor),
            },
        )
        .subtitle("点击配置"),
        Item::new(
            "番剧片头/片尾跳过类型",
            Kind::Popup {
                key: "pgcSkipType",
                labels: &SKIP_TYPES,
            },
        ),
        Item::new("禁用 SSL 证书验证", switch("badCertificateCallback"))
            .subtitle("谨慎开启，禁用容易受到中间人攻击"),
        Item::new("使用外部浏览器打开链接", switch("openInBrowser")),
        Item::new(
            "横向滑动阈值",
            Kind::Input {
                key: "touchSlopH",
                dialog_title: "横向滑动阈值",
                suffix: "",
                initial: |s| control::decimal_text(control::touch_slop_h(s)),
                parse: parse_decimal,
            },
        )
        .subtitle_with(|s| {
            format!(
                "当前:「{}」，系统默认值: {}",
                control::decimal_text(control::touch_slop_h(s)),
                control::decimal_text(control::DEVICE_TOUCH_SLOP)
            )
        })
        .on_change(tab_swipe_changed)
        .advanced(),
        Item::new(
            "刷新指示器高度",
            Kind::Slider {
                key: "refreshDisplacement",
                divisions: Some(9),
                precise: 1,
                suffix: "",
            },
        )
        .subtitle_with(|s| {
            let v = s.double("refreshDisplacement");
            format!(
                "当前指示器高度: {}, 刷新滑动距离: {}",
                control::decimal_text(v),
                control::decimal_text(control::refresh_drag_extent(v))
            )
        })
        .on_change(pull_refresh_changed)
        .advanced(),
        Item::new("显示热门推荐", switch("showHotRcmd"))
            .subtitle("热门页面显示每周必看等推荐内容入口"),
        Item::new("搜索建议", switch("searchSuggestion")),
        Item::new("记录搜索历史", switch(keys::RECORD_SEARCH_HISTORY)),
        Item::new("预览 Live Photo", switch("enableLivePhoto"))
            .subtitle("开启则以视频形式预览 Live Photo，否则预览静态图片"),
        Item::new("侧滑关闭二级页面", switch("slideDismissReplyPage")),
        Item::new("展示追番时间表", switch("showPgcTimeline")),
        Item::new("静默下载图片", switch("silentDownImg")).subtitle("不显示下载 Loading 弹窗"),
        Item::new("长按/右键显示图片菜单", switch("enableImgMenu")),
        Item::new("震动反馈", switch("feedBackEnable")).subtitle("请确定手机设置中已开启震动反馈"),
        Item::new("大家都在搜", switch("enableHotKey")).subtitle("是否展示「大家都在搜」"),
        Item::new("搜索发现", switch("enableSearchRcmd")).subtitle("是否展示「搜索发现」"),
        Item::new("搜索默认词", switch("enableSearchWord"))
            .subtitle("是否展示搜索框默认词")
            .on_change(crate::search::search_word_changed),
        Item::new(
            "快速收藏",
            Kind::Switch {
                key: keys::ENABLE_QUICK_FAV,
                split: Some(ask_quick_fav),
            },
        )
        .subtitle("点击设置默认收藏夹\n点按收藏至默认，长按选择文件夹"),
        Item::new("启用AI总结", switch("enableAi")).subtitle("视频详情页开启AI总结"),
        Item::new("消息页禁用\"收到的赞\"功能", switch("disableLikeMsg"))
            .subtitle("禁止打开入口，降低网络社交依赖"),
        Item::new("启用HTTP/2", switch("enableHttp2")),
        Item::new(
            "连接重试次数",
            Kind::Slider {
                key: "retryCount",
                divisions: Some(8),
                precise: 0,
                suffix: "",
            },
        )
        .subtitle("为0时禁用")
        .toast("重启生效"),
        Item::new(
            "连接重试间隔",
            Kind::Slider {
                key: "retryDelay",
                divisions: Some(10),
                precise: 0,
                suffix: "ms",
            },
        )
        .subtitle("实际间隔 = 间隔 * 第x次重试")
        .toast("重启生效"),
        Item::new(
            "设置代理",
            Kind::Switch {
                key: "enableSystemProxy",
                split: Some(ask_proxy),
            },
        )
        .subtitle("设置代理 host:port"),
        Item::new(
            "最大缓存大小",
            Kind::Input {
                key: keys::MAX_CACHE_SIZE,
                dialog_title: "最大缓存大小",
                suffix: "MB",
                // 基线输入框每次打开都是空的。
                initial: |_| String::new(),
                parse: parse_cache_size,
            },
        )
        .subtitle_with(|s| {
            format!(
                "当前最大缓存大小: 「{}」",
                format_size(s.double(keys::MAX_CACHE_SIZE))
            )
        })
        .on_change(cache_size_changed),
        Item::new("检查更新", switch(keys::AUTO_UPDATE))
            .subtitle("每次启动时检查是否需要更新")
            .on_change(auto_update_changed),
    ]);
    items
}

pub(super) fn install_pull_refresh(app: &AppWindow, settings: &Settings) {
    let displacement = settings.double("refreshDisplacement");
    let ui = app.global::<PullRefreshSettings>();
    ui.set_displacement(displacement as f32);
    ui.set_drag_extent(control::refresh_drag_extent(displacement) as f32);
}

fn pull_refresh_changed() {
    if let (Some(app), Some(store)) = (window(), with_state(|s| s.store.clone())) {
        install_pull_refresh(&app, &store.settings());
    }
}

pub(super) fn install_tab_swipe(app: &AppWindow, settings: &Settings) {
    let swipe = app.global::<TabSwipeSettings>();
    swipe.on_create_bounds(|count| {
        ModelRc::new(VecModel::from(vec![
            TabBounds::default();
            count.max(0) as usize
        ]))
    });
    apply_tab_swipe(app, settings);
}

fn apply_tab_swipe(app: &AppWindow, settings: &Settings) {
    let threshold = control::touch_slop_h(settings);
    let threshold = if threshold.is_finite() && threshold >= 0.0 && threshold <= f64::from(f32::MAX)
    {
        threshold
    } else {
        control::DEVICE_TOUCH_SLOP
    };
    app.global::<TabSwipeSettings>()
        .set_threshold(threshold as f32);
}

fn tab_swipe_changed() {
    if let (Some(app), Some(store)) = (window(), with_state(|s| s.store.clone())) {
        apply_tab_swipe(&app, &store.settings());
    }
}

/// 「横向滑动阈值」：基线 `double.parse`，失败时提示、框不关。
fn parse_decimal(text: &str) -> Result<Option<SettingValue>, String> {
    control::parse_decimal(text)
        .map(|v| Some(SettingValue::Double(v)))
        .ok_or_else(|| "请输入有效的数字".to_owned())
}

/// 「最大缓存大小」：输入框只放行数字与小数点、最多 6 个字符（基线
/// `maxLength: 6` + `FilteringText.decimal`），存字节数。
fn parse_cache_size(text: &str) -> Result<Option<SettingValue>, String> {
    let t = text.trim();
    if t.chars().count() > 6 || control::parse_decimal(t).is_none() {
        return Err("请输入有效的数字".to_owned());
    }
    max_cache_size_from_mb(t)
        .map(|v| Some(SettingValue::Double(v)))
        .ok_or_else(|| "请输入有效的数字".to_owned())
}

fn cache_size_changed() {
    if let Some(store) = with_state(|s| s.store.clone()) {
        crate::upkeep::apply_max_cache_size(&store);
    }
}

/// 「检查更新」：打开时查一次（基线 `if (val) Update.checkUpdate(false)`，手动
/// 检查的提示）。
fn auto_update_changed() {
    let on = with_state(|s| s.store.settings().bool(keys::AUTO_UPDATE)).unwrap_or(false);
    if !on {
        return;
    }
    crate::update_dialog::check(false);
}

/// 「空降助手」整行：进空降助手设置页（基线 `/sponsorBlock`，#625）。
fn open_sponsor() {
    super::sponsor_set::open();
}

// ------------------------------------------------------------------ 代理

/// 「设置代理」整行：host / port 两个输入框（基线 `_showProxyDialog`）。
fn ask_proxy() {
    with_state(|s| {
        let settings = s.store.settings();
        let rows = vec![
            SettingBuvidRow {
                label: "请输入Host，使用 . 分割".into(),
                text: settings.string(KEY_PROXY_HOST).into(),
            },
            SettingBuvidRow {
                label: "请输入Port".into(),
                text: settings.string(KEY_PROXY_PORT).into(),
            },
        ];
        let model = Rc::new(VecModel::from(rows));
        s.dialog = Dialog::Fields {
            title: "设置代理",
            model: model.clone(),
            on_ok: proxy_ok,
        };
        if let Some(app) = s.window.upgrade() {
            app.global::<SettingsUi>()
                .set_buvid_rows(ModelRc::from(model));
        }
    });
    render();
}

/// 「确认」：两项照写，不校验（基线如此；半截配置在装配时按直连）。端口只留
/// 数字（基线输入框只收数字）。
fn proxy_ok(texts: Vec<String>) {
    let host = texts.first().cloned().unwrap_or_default();
    let port = control::digits_only(texts.get(1).map_or("", String::as_str));
    super::set_setting(KEY_PROXY_HOST, host);
    super::set_setting(KEY_PROXY_PORT, port);
}

/// 调试用：填多输入框对话框的第 `k` 个。
pub fn set_field(k: usize, text: &str) {
    with_state(|s| {
        if let Dialog::Fields { model, .. } = &s.dialog
            && let Some(mut row) = model.row_data(k)
        {
            row.text = SharedString::from(text);
            model.set_row_data(k, row);
        }
    });
}

// ------------------------------------------------------------------ 快速收藏

/// 「快速收藏」整行：登录了才取收藏夹列表（基线 `_showFavDialog`），没有收藏
/// 夹时什么也不做，失败提示。
fn ask_quick_fav() {
    let Some((rt, session)) = with_state(|s| (s.rt.clone(), s.session.clone())) else {
        return;
    };
    let Some(mid) = session.main_account().and_then(|a| a.mid()) else {
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
        let anon = session.get().await;
        let ctx = session.context(&anon, api::FAV_FOLDER_ALL);
        let result = bili_api::fav::fetch(
            &transport,
            &ctx,
            &bili_api::fav::all_fav_folders_request(mid),
            bili_api::fav::parse_fav_folder_list,
        )
        .await
        .map(|l| l.list);
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok(list) => show_folders(&list),
            Err(e) => toast(e.detail()),
        });
    });
}

fn show_folders(list: &[bili_domain::fav::FavFolder]) {
    if list.is_empty() {
        return;
    }
    let ids: Vec<i64> = list.iter().map(|f| f.id).collect();
    let options: Vec<String> = list.iter().map(|f| f.title.clone()).collect();
    with_state(|s| {
        let current = s.store.settings().opt_int(keys::QUICK_FAV_ID);
        let selected = current
            .and_then(|id| ids.iter().position(|x| *x == id))
            .and_then(|i| i32::try_from(i).ok())
            .unwrap_or(-1);
        FOLDERS.set(ids);
        s.dialog = Dialog::Choice {
            title: "选择默认收藏夹".to_owned(),
            options,
            selected,
            on_pick: fav_picked,
        };
    });
    render();
}

/// 选了第 `k` 个收藏夹。再点已选的那个是取消（基线 `toggleable: true`，写
/// null）。
fn fav_picked(k: usize) {
    let Some(id) = FOLDERS.with_borrow(|ids| ids.get(k).copied()) else {
        return;
    };
    let Some(store) = with_state(|s| s.store.clone()) else {
        return;
    };
    let ok = if quick_fav_toggled(&store.settings(), id) {
        store.remove_setting(keys::QUICK_FAV_ID);
        true
    } else {
        store.set_setting(keys::QUICK_FAV_ID, id)
    };
    if ok {
        toast("设置成功");
    }
}

/// 点的是不是当前的默认收藏夹（再点一次即取消）。
fn quick_fav_toggled(s: &Settings, id: i64) -> bool {
    s.opt_int(keys::QUICK_FAV_ID) == Some(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bili_domain::settings::HostPlatform;

    #[test]
    fn order_and_defaults_follow_baseline() {
        let titles: Vec<_> = items().iter().map(|it| it.title).collect();
        let mut want = Vec::new();
        if DESKTOP {
            want.push("退出时最小化");
        } else if ANDROID {
            want.push("允许三方APP访问私有存储");
        }
        want.extend([
            "空降助手",
            "番剧片头/片尾跳过类型",
            "禁用 SSL 证书验证",
            "使用外部浏览器打开链接",
            "横向滑动阈值",
            "刷新指示器高度",
            "显示热门推荐",
            "搜索建议",
            "记录搜索历史",
            "预览 Live Photo",
            "侧滑关闭二级页面",
            "展示追番时间表",
            "静默下载图片",
            "长按/右键显示图片菜单",
            "震动反馈",
            "大家都在搜",
            "搜索发现",
            "搜索默认词",
            "快速收藏",
            "启用AI总结",
            "消息页禁用\"收到的赞\"功能",
            "启用HTTP/2",
            "连接重试次数",
            "连接重试间隔",
            "设置代理",
            "最大缓存大小",
            "检查更新",
        ]);
        assert_eq!(titles, want);

        let s = Settings::new(HostPlatform::current());
        for (key, on) in [
            ("minimizeOnExit", true),
            ("enableSponsorBlock", false),
            ("badCertificateCallback", false),
            ("openInBrowser", false),
            ("showHotRcmd", false),
            ("searchSuggestion", true),
            ("recordSearchHistory", true),
            ("enableLivePhoto", true),
            ("showPgcTimeline", true),
            ("silentDownImg", false),
            ("enableImgMenu", false),
            ("feedBackEnable", false),
            ("enableHotKey", true),
            ("enableSearchRcmd", true),
            ("enableSearchWord", false),
            ("enableQuickFav", false),
            ("enableAi", false),
            ("disableLikeMsg", false),
            ("enableHttp2", false),
            ("enableSystemProxy", false),
            ("autoUpdate", true),
        ] {
            assert_eq!(s.bool(key), on, "{key}");
        }
        assert_eq!(s.int("pgcSkipType"), 1);
        assert_eq!(s.int("retryCount"), 2);
        assert_eq!(s.int("retryDelay"), 500);
        assert_eq!(s.opt_int(keys::QUICK_FAV_ID), None);
    }

    #[test]
    fn subtitles_follow_baseline() {
        let s = Settings::new(HostPlatform::current());
        let items = items();
        let sub = |title: &str| {
            items
                .iter()
                .find(|it| it.title == title)
                .map(|it| it.display_subtitle(&s))
                .unwrap_or_default()
        };
        assert_eq!(sub("横向滑动阈值"), "当前:「24.0」，系统默认值: 18.0");
        assert_eq!(sub("最大缓存大小"), "当前最大缓存大小: 「1.00G」");
        let d = s.double("refreshDisplacement");
        assert_eq!(
            sub("刷新指示器高度"),
            format!(
                "当前指示器高度: {}, 刷新滑动距离: {}",
                control::decimal_text(d),
                control::decimal_text((d + 49.0) * 1.5)
            )
        );
    }

    #[test]
    fn inputs_parse_like_baseline() {
        assert_eq!(
            parse_cache_size("512"),
            Ok(Some(SettingValue::Double(512.0 * 1024.0 * 1024.0)))
        );
        assert!(parse_cache_size("1234567").is_err());
        assert!(parse_cache_size("-1").is_err());
        assert!(parse_cache_size("").is_err());
        assert_eq!(parse_decimal("20"), Ok(Some(SettingValue::Double(20.0))));
        assert!(parse_decimal("x").is_err());
    }

    #[test]
    fn picking_current_quick_fav_clears_it() {
        let mut s = Settings::new(HostPlatform::current());
        assert!(!quick_fav_toggled(&s, 7));
        s.set(keys::QUICK_FAV_ID, 7_i64).ok();
        assert!(quick_fav_toggled(&s, 7));
        assert!(!quick_fav_toggled(&s, 8));
    }
}
