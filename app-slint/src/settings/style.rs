//! 外观设置（#622，对应 Flutter `lib/pages/setting/models/style_settings.dart`）。
//!
//! 项的有无、顺序、默认值与平台显隐照基线。「首页标签页」「Navbar编辑」进
//! [`super::bar_set`]（页号 88）；「应用主题」「App字体设置」「屏幕帧率」（只
//! Android）是 #623 的三个子页（[`super::theme_pick`]、[`super::font_pick`]、
//! [`super::display_mode`]）。
//!
//! 改了之后在哪生效（Slint 已有对应能力的）：
//!
//! - 显示粉丝勋章：下次进直播间（[`crate::live_room`]）；
//! - 动态页 UP 主显示位置（左 / 右侧常驻）、显示所有已关注 UP 主、展开正在
//!   直播 UP 列表：重启后（[`crate::dyn_up`]，同基线「重启生效」）；
//! - 动态未读标记：立刻（[`crate::dyn_feed::badge_mode_changed`]）；消息未读
//!   标记与消息未读类型：立刻重查（[`crate::whisper::badge_settings_changed`]）；
//! - 用户页默认展示 TAB、显示 UP 主页小店 TAB：下次打开空间（[`crate::space`]）；
//! - 气泡提示不透明度：下一条提示（[`crate::toast`]）；
//! - 我的页卡片：「我的」页下次刷新（[`crate::mine`]）；
//! - 首页顶栏、底栏收起：重启后（`settings::install` 读一次，同基线「重启
//!   生效」），按首页列表的滚动方向收起 / 露出（#724）。只做了「顶/底栏收起
//!   类型」的 instant 档；基线默认的 sync 档（栏跟着滚动距离逐像素移动）没做，
//!   「顶/底栏收起类型」目前只存值；
//! - 主题模式、纯黑主题、应用主题：立刻（[`crate::theme`]）；App 字体：点「确定」
//!   后立刻（[`crate::fonts::apply_app_font`]）。
//!
//! 其余项 Slint 还没有对应的界面或能力（窗口标题栏、托盘、横屏适配、侧栏、
//! 界面缩放、首页切换动画 / 刷新按钮、页面过渡动画、平板导航栏、MD3 / 悬浮
//! 底栏、装扮、表情 Tooltip、列宽、播放页安全边距 / 深色、动态瀑布流、
//! 图片质量、默认启动页、首页标签与 Navbar 的顺序、返回时直接退出），
//! 只存值，写进 PR 与 RELEASE-VALIDATION 的已知差异，留给所有者定。「深色下
//! 图片颜色叠加」（基线取色器）与「滑动动画弹簧参数」（Slint 的滚动没有弹簧
//! 物理）没有可用的对话框，点了只提示。基线 Linux 上的「使用SSD」是 Flutter
//! 窗口外壳的开关文件，Slint 不读，不列。

use bili_domain::settings::Settings;

use super::item::{Item, Kind};

const DESKTOP: bool = !cfg!(any(target_os = "android", target_os = "ios"));
const ANDROID: bool = cfg!(target_os = "android");

/// 基线 GetX `Transition` 的名字（「页面过渡动画」存下标）。
const TRANSITIONS: [(i64, &str); 17] = [
    (0, "fade"),
    (1, "fadeIn"),
    (2, "rightToLeft"),
    (3, "leftToRight"),
    (4, "upToDown"),
    (5, "downToUp"),
    (6, "rightToLeftWithFade"),
    (7, "leftToRightWithFade"),
    (8, "zoom"),
    (9, "topLevel"),
    (10, "noTransition"),
    (11, "cupertino"),
    (12, "cupertinoDialog"),
    (13, "size"),
    (14, "circularReveal"),
    (15, "native"),
    (16, "sharedAxis"),
];

/// 基线 `MemberTabType`（「用户页默认展示TAB」存下标）。
const MEMBER_TABS: [(i64, &str); 8] = [
    (0, "默认"),
    (1, "主页"),
    (2, "动态"),
    (3, "投稿"),
    (4, "收藏"),
    (5, "番剧"),
    (6, "课堂"),
    (7, "小店"),
];

/// 基线 `MsgUnReadType`。
const MSG_TYPES: [&str; 5] = ["私信", "回复我的", "@我", "收到的赞", "系统通知"];
/// 基线 `MineTabType`。
const MINE_TABS: [&str; 4] = ["我的收藏", "观看记录", "稍后再看", "我的订阅"];
/// 基线 `DynamicBadgeMode`（动态 / 消息未读标记共用）。
const BADGE_MODES: [&str; 3] = ["隐藏", "红点", "数字"];
/// 基线 `UpPanelPosition`。
pub const UP_PANEL_POSITIONS: [&str; 5] = ["顶部", "左侧常驻", "右侧常驻", "左侧抽屉", "右侧抽屉"];
/// 基线 `BarHideType`。
const BAR_HIDE_TYPES: [&str; 2] = ["即时", "同步"];
/// 基线 `NavigationBarType`（「默认启动页」与「Navbar编辑」）。
pub const NAV_BARS: [&str; 3] = ["首页", "动态", "我的"];
/// 基线 `HomeTabType`（「首页标签页」）。
pub const HOME_TABS: [&str; 6] = ["直播", "推荐", "热门", "分区", "番剧", "影视"];

fn switch(key: &'static str) -> Kind {
    Kind::Switch { key, split: None }
}

fn normal(tap: fn()) -> Kind {
    Kind::Normal { tap: Some(tap) }
}

fn label_of(table: &[(i64, &'static str)], v: i64) -> &'static str {
    table.iter().find(|c| c.0 == v).map_or("", |c| c.1)
}

/// 基线 `NumExt.toPrecision` 后 `toInt()`：列宽只显示整数部分。
#[allow(clippy::cast_possible_truncation)] // 列宽在 150–500
fn whole(v: f64) -> i64 {
    v.trunc() as i64
}

fn ui_scale_subtitle(s: &Settings) -> String {
    format!("当前缩放比例：{:.2}", s.double("uiScale"))
}

fn transition_subtitle(s: &Settings) -> String {
    format!("当前：{}", label_of(&TRANSITIONS, s.int("pageTransition")))
}

/// 基线还带「屏幕宽度:xxdp」，设置项的副标题拿不到窗口宽度，不显示。
fn card_width_subtitle(s: &Settings) -> String {
    format!(
        "当前: 主页{}dp 其他{}dp，宽度越小列数越多。",
        whole(s.double("recommendCardWidth")),
        whole(s.double("smallCardWidth"))
    )
}

fn msg_types_subtitle(s: &Settings) -> String {
    let names: Vec<&str> = s
        .msg_unread_types()
        .indices()
        .into_iter()
        .filter_map(|i| MSG_TYPES.get(i).copied())
        .collect();
    format!("当前消息类型：{}", names.join("、"))
}

fn member_tab_subtitle(s: &Settings) -> String {
    format!(
        "当前优先展示「{}」",
        label_of(&MEMBER_TABS, s.int("memberTab"))
    )
}

fn mine_tabs_subtitle(s: &Settings) -> String {
    let names: Vec<&str> = s
        .mine_tabs()
        .into_iter()
        .filter_map(|i| {
            usize::try_from(i)
                .ok()
                .and_then(|i| MINE_TABS.get(i))
                .copied()
        })
        .collect();
    format!("当前显示：{}", names.join("、"))
}

fn reduce_lux_trailing(s: &Settings) -> String {
    // 基线右边画一个色块（没设时白色），这里写颜色值。
    s.opt_int("reduceLuxColor").map_or_else(
        || "#FFFFFF".to_owned(),
        |c| format!("#{:06X}", c & 0xFF_FFFF),
    )
}

pub fn items() -> Vec<Item> {
    let mut items = Vec::new();
    if DESKTOP {
        items.extend([
            Item::new("显示窗口标题栏", switch("showWindowTitleBar")),
            Item::new("显示托盘图标", switch("showTrayIcon")),
        ]);
    }
    items.extend([
        Item::new("横屏适配", switch("horizontalScreen"))
            .subtitle(
                "启用横屏布局与逻辑，平板、折叠屏等可开启；建议全屏方向设为【不改变当前方向】",
            )
            // 基线开关时立刻改允许的屏幕方向（`fullMode` / `portraitUpMode`）。
            .on_change(crate::system_ui::apply_idle_orientation),
        Item::new("改用侧边栏", switch("useSideBar"))
            .subtitle("开启后底栏与顶栏被替换，且相关设置失效"),
        Item::new("隐藏侧边栏文字", switch("hideSideBarLabel"))
            .subtitle("仅显示图标，减少侧边栏占用宽度"),
        Item::new("App字体设置", normal(super::font_pick::open)).subtitle("点击设置"),
        Item::new(
            "界面缩放",
            Kind::Slider {
                key: "uiScale",
                // 基线 `(max - min) * 20`。
                divisions: Some(30),
                precise: 2,
                suffix: "",
            },
        )
        .subtitle_with(ui_scale_subtitle),
        Item::new("首页切换页面动画", switch("mainTabBarView")),
    ]);
    if DESKTOP {
        items.push(Item::new("首页显示刷新按钮", switch("showRefreshFAB")));
    }
    items.extend([
        Item::new(
            "页面过渡动画",
            Kind::Select {
                key: "pageTransition",
                dialog_title: "页面过渡动画",
                choices: &TRANSITIONS,
                read: None,
            },
        )
        .subtitle_with(transition_subtitle),
        Item::new("优化平板导航栏", switch("optTabletNav"))
            .subtitle("启用侧边栏时，平板使用抽屉式导航布局"),
        Item::new("MD3样式底栏", switch("enableMYBar"))
            .subtitle("Material You设计规范底栏，关闭可变窄"),
        Item::new("悬浮底栏", switch("floatingNavBar")),
        Item::new("显示粉丝勋章", switch("showMedal")),
        Item::new("展示头像/评论/动态装饰", switch("showDynDecorate")),
        Item::new("点击表情显示 Tooltip", switch("enableEmoteTooltip")),
        Item::new(
            "列表宽度（dp）限制",
            Kind::DualSlider {
                keys: ["recommendCardWidth", "smallCardWidth"],
                descs: ["主页推荐流", "其他"],
                divisions: Some(35),
                precise: 1,
                suffix: "dp",
            },
        )
        .subtitle_with(card_width_subtitle)
        .toast("重启生效"),
        Item::new("播放页移除安全边距", switch("removeSafeArea")),
        Item::new("视频播放页使用深色主题", switch("darkVideoPage")),
        Item::new("动态页启用瀑布流", switch("dynamicsWaterfallFlow")).subtitle("关闭会显示为单列"),
        Item::new(
            "动态页UP主显示位置",
            Kind::Popup {
                key: "upPanelPosition",
                labels: &UP_PANEL_POSITIONS,
            },
        )
        .toast("重启生效"),
        Item::new(
            "动态页显示所有已关注UP主",
            switch("dynamicsShowAllFollowedUp"),
        ),
        Item::new("动态页展开正在直播UP列表", switch("expandDynLivePanel")),
        Item::new(
            "动态未读标记",
            Kind::Popup {
                key: "dynamicBadgeMode",
                labels: &BADGE_MODES,
            },
        )
        .on_change(crate::dyn_feed::badge_mode_changed),
        Item::new(
            "消息未读标记",
            Kind::Popup {
                key: "msgBadgeMode",
                labels: &BADGE_MODES,
            },
        )
        .on_change(crate::whisper::badge_settings_changed),
        Item::new(
            "消息未读类型",
            Kind::MultiSelect {
                key: "msgUnReadTypeV2",
                labels: &MSG_TYPES,
            },
        )
        .subtitle_with(msg_types_subtitle)
        .read_list(|s| s.msg_unread_types().indices())
        .toast("设置成功")
        .on_change(crate::whisper::badge_settings_changed),
        Item::new(
            "顶/底栏收起类型",
            Kind::Popup {
                key: "barHideType",
                labels: &BAR_HIDE_TYPES,
            },
        )
        .toast("重启生效"),
        Item::new(
            "用户页默认展示TAB",
            Kind::Select {
                key: "memberTab",
                dialog_title: "用户页默认展示TAB",
                choices: &MEMBER_TABS,
                read: None,
            },
        )
        .subtitle_with(member_tab_subtitle),
        Item::new("显示UP主页小店TAB", switch("showMemberShop")),
        Item::new("首页顶栏收起", switch("hideSearchBar")).subtitle("首页列表滑动时，收起顶栏"),
        Item::new("首页底栏收起", switch("hideTabBar")).subtitle("首页列表滑动时，收起底栏"),
        Item::new(
            "图片质量",
            Kind::Slider {
                key: "defaultPicQa",
                divisions: Some(9),
                precise: 0,
                suffix: "%",
            },
        )
        .subtitle("选择合适的图片清晰度，上限100%")
        .trailing(|s| format!("{}%", s.int("defaultPicQa")))
        .toast("设置成功"),
        Item::new(
            "查看大图质量",
            Kind::Slider {
                key: "previewQuality",
                divisions: Some(9),
                precise: 0,
                suffix: "%",
            },
        )
        .subtitle("选择合适的图片清晰度，上限100%")
        .trailing(|s| format!("{}%", s.int("previewQuality")))
        .toast("设置成功"),
        Item::new(
            "深色下图片颜色叠加",
            normal(|| super::toast("Slint 还没有图片颜色叠加与取色器")),
        )
        .subtitle("显示颜色=图片原色x所选颜色，大图查看不受影响")
        .trailing(reduce_lux_trailing),
        Item::new(
            "气泡提示不透明度",
            Kind::Slider {
                key: "defaultToastOp",
                divisions: Some(10),
                precise: 1,
                suffix: "",
            },
        )
        .subtitle("自定义气泡提示(Toast)不透明度")
        .trailing(|s| format!("{:.1}", s.double("defaultToastOp")))
        .toast("设置成功"),
        Item::new(
            "主题模式",
            Kind::Popup {
                key: "themeMode",
                labels: &super::theme_pick::MODES,
            },
        )
        .on_change(crate::theme::reload),
        // 基线只在深色（或播放页深色）时重建主题；这里两套都在，直接重算。
        Item::new("纯黑主题", switch("isPureBlackTheme")).on_change(crate::theme::colors_changed),
        Item::new("应用主题", normal(super::theme_pick::open))
            .subtitle_with(super::theme_pick::subtitle),
        Item::new(
            "我的页卡片",
            Kind::OrderedMultiSelect {
                key: "mineTabs",
                labels: &MINE_TABS,
            },
        )
        .subtitle_with(mine_tabs_subtitle)
        .toast("重启生效"),
        Item::new(
            "默认启动页",
            Kind::Popup {
                key: "defaultHomePage",
                labels: &NAV_BARS,
            },
        )
        .toast("重启生效"),
        Item::new(
            "滑动动画弹簧参数",
            normal(|| super::toast("Slint 的滚动没有弹簧参数可调")),
        ),
        Item::new("首页标签页", normal(super::bar_set::open_home_tabs))
            .subtitle("删除或调换首页标签页"),
        Item::new("Navbar编辑", normal(super::bar_set::open_nav_bar)).subtitle("删除或调换Navbar"),
        Item::new("返回时直接退出", switch("directExitOnBack"))
            .subtitle("开启后在主页任意tab按返回键都直接退出，关闭则先回到Navbar的第一个tab"),
    ]);
    if ANDROID {
        items.push(Item::new("屏幕帧率", normal(super::display_mode::open)));
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;
    use bili_domain::settings::HostPlatform;

    #[test]
    fn order_follows_baseline() {
        let titles: Vec<_> = items().iter().map(|it| it.title).collect();
        let mut want = Vec::new();
        if DESKTOP {
            want.extend(["显示窗口标题栏", "显示托盘图标"]);
        }
        want.extend([
            "横屏适配",
            "改用侧边栏",
            "隐藏侧边栏文字",
            "App字体设置",
            "界面缩放",
            "首页切换页面动画",
        ]);
        if DESKTOP {
            want.push("首页显示刷新按钮");
        }
        want.extend([
            "页面过渡动画",
            "优化平板导航栏",
            "MD3样式底栏",
            "悬浮底栏",
            "显示粉丝勋章",
            "展示头像/评论/动态装饰",
            "点击表情显示 Tooltip",
            "列表宽度（dp）限制",
            "播放页移除安全边距",
            "视频播放页使用深色主题",
            "动态页启用瀑布流",
            "动态页UP主显示位置",
            "动态页显示所有已关注UP主",
            "动态页展开正在直播UP列表",
            "动态未读标记",
            "消息未读标记",
            "消息未读类型",
            "顶/底栏收起类型",
            "用户页默认展示TAB",
            "显示UP主页小店TAB",
            "首页顶栏收起",
            "首页底栏收起",
            "图片质量",
            "查看大图质量",
            "深色下图片颜色叠加",
            "气泡提示不透明度",
            "主题模式",
            "纯黑主题",
            "应用主题",
            "我的页卡片",
            "默认启动页",
            "滑动动画弹簧参数",
            "首页标签页",
            "Navbar编辑",
            "返回时直接退出",
        ]);
        if ANDROID {
            want.push("屏幕帧率");
        }
        assert_eq!(titles, want);
    }

    #[test]
    fn subtitles_follow_baseline() {
        let mut s = Settings::new(HostPlatform::current());
        assert_eq!(ui_scale_subtitle(&s), "当前缩放比例：1.00");
        assert_eq!(transition_subtitle(&s), "当前：native");
        assert_eq!(
            card_width_subtitle(&s),
            "当前: 主页240dp 其他240dp，宽度越小列数越多。"
        );
        assert_eq!(
            msg_types_subtitle(&s),
            "当前消息类型：私信、回复我的、@我、收到的赞、系统通知"
        );
        assert_eq!(member_tab_subtitle(&s), "当前优先展示「默认」");
        assert_eq!(mine_tabs_subtitle(&s), "当前显示：我的收藏");
        assert_eq!(reduce_lux_trailing(&s), "#FFFFFF");
        s.set("msgUnReadTypeV2", vec![1_i64, 4]).ok();
        assert_eq!(msg_types_subtitle(&s), "当前消息类型：回复我的、系统通知");
        s.set("reduceLuxColor", 0xFF12_34AB_i64).ok();
        assert_eq!(reduce_lux_trailing(&s), "#1234AB");
    }
}
