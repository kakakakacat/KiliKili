//! 设置首页与设置页通用控件（#615，EPIC #356 模块 10），页号 [`HOME_PAGE`] /
//! [`CATEGORY_PAGE`]。
//!
//! 对应基线 `SettingPage`（v0.1.0:lib/pages/setting/view.dart）、`CommonSetting` 与
//! `v0.1.0:lib/pages/setting/widgets/*`：
//!
//! - **首页**：搜索框、九个分类 + WebDAV（带基线的副标题）、切换账号、退出登录
//!   （有账号时）、关于。竖屏点分类进二级页（[`CATEGORY_PAGE`]），横屏左右两栏、
//!   右栏显示选中的分类（打开时选中「隐私设置」，同基线）。宽窄由页面判断
//!   （ui/settings_page.slint）。
//! - **各分类的设置项**逐页填进 [`items_of`]：隐私（[`privacy`]）与推荐流
//!   （[`recommend`]）是 #616，音视频（[`video`]）是 #617，播放器（[`play`]）是
//!   #618，其余随 #619–#628；没填之前右栏 / 二级页
//!   提示「还没迁移过来」与对应的单号。
//! - **设置搜索**（#629，页号 [`SEARCH_PAGE`]，基线 `SettingsSearchPage`）：首页
//!   搜索框进来，边输边搜分类设置项（基线的顺序与匹配规则在
//!   `bili_domain::settings::search`，标题 / 副标题按当前设置由各分类模块给）。
//!   结果就是普通的设置项行，点了直接在结果页里操作（同一套 `tap` / 对话框），
//!   改完不重新筛（基线也只在输入变化时筛）。回到首页时右栏换回进搜索前的分类。
//! - **通用控件**（[`item`]）：普通项、开关、分栏开关、弹出选择、单选、选一个或
//!   自定义、多选、有序多选、滑杆、双滑杆、文本输入。值按设置项表
//!   （`bili_domain::settings`，#610）读写，写入时由 Rust 校验类型与范围
//!   （[`Store::set_setting`]）；标了重启生效的开关切完提示「重启生效」，
//!   `badCertificateCallback` 打开前先确认（基线 `SetSwitchItem`）。
//! - **切换账号**：去账号管理页（[`crate::accounts`]，基线是对话框）。**退出登录**：
//!   多选账号 →「点错了 / 仅登出 / 确认」，确认走 `bili_api::login::logout`，部分
//!   失败按基线提示（[`crate::accounts::logout_mids`]）；主账号因此变成未登录时
//!   回到首页（#164，基线 `Get.until(isFirst)`）。
//!
//! 调试：`KK_NAV=…:settings` 打开首页，`settings-select=n` 点第 n 个分类（竖屏会
//! 进二级页），`settings-demo` 在右栏 / 二级页摆一份覆盖全部控件的演示列表
//! （**会真的写设置**，配 `KK_STORE` 用），`settings-tap=n` 点第 n 行、
//! `settings-switch=n` 点第 n 行的分栏开关、`settings-pick=k` 在单选里选第 k 项、
//! `settings-toggle=k` 在多选里点第 k 项、`settings-slide=0:v` 拖滑杆、
//! `settings-input=文本` 填输入框、`settings-ok` / `settings-cancel` /
//! `settings-extra` 点对话框按钮、`settings-logout` 点「退出登录」。隐私设置
//! （第 0 类，[`privacy`]）的 buvid 框：`settings-buvid-random=k` 点第 k 行的
//! 「随机」、`settings-buvid-set=k:文本` 填第 k 行（「确定」会真的改 buvid，配
//! `KK_CREDENTIALS` 用）。推荐流设置是第 1 类（[`recommend`]），音视频设置是第 2 类（[`video`]，
//! #617；「CDN 设置」用 `settings-tap=3` 打开，开着测速时会真的下载样片），
//! 播放器设置是第 3 类（[`play`]，#618；调试构建里第 2 行是「音量均衡」），它的
//! 两个子页「倍速设置」（[`speed`]，页号 82）与「全屏 SuperChat 设置」（[`fs_sc`]，
//! 页号 83）是 #619，调试入口 `settings-speed…` / `settings-fs-sc…` 见各自模块。
//! 弹幕设置是第 4 类（[`dm`]，#620；第 2 行在桌面端是「弹幕行高」），它的
//! 「弹幕屏蔽」进弹幕屏蔽页（[`dm_block`]，页号 84），调试入口 `settings-dm-block…`。
//! 评论设置是第 5 类（[`reply`]，#621；第 6 行起在 Android 上多一行「哔哩发评反诈」），
//! 动态设置是第 6 类（[`dynamics`]，#621；`settings-tap=0` 打开检查周期输入框）。
//! 外观设置是第 7 类（[`style`]，#622），它的「首页标签页」「Navbar编辑」进
//! [`bar_set`]（页号 88），调试入口 `settings-bar…`；「应用主题」「App字体设置」
//! 「屏幕帧率」（#623）进 [`theme_pick`]（页号 93）、[`font_pick`]（94）、
//! [`display_mode`]（95），调试入口 `settings-theme…`、`settings-font…`、
//! `settings-display…`。其它设置是第 8 类（[`extra`]，#624；桌面端第 0 行是
//! 「退出时最小化」），`settings-field=k:文本` 填「设置代理」对话框的第 k 个输入框；
//! 它的「空降助手」整行进 [`sponsor_set`]（#625，页号 86），调试入口 `settings-sponsor…`。
//! WebDAV 是第 9 类（[`webdav`]，#626），关于是第 10 类（[`about`]，#627），两者
//! 都不是设置项列表，各自一块界面，调试入口 `settings-webdav…`、`settings-about…`。
//! 错误日志页是 [`logs`]（#628，页号 85），从关于页（#627）进，调试入口 `settings-logs…`。
//! 问题反馈页是 [`feedback`]（#794，页号 131），从关于页与日志页进，调试入口
//! `settings-feedback…`。
//! 设置搜索：`settings-search` 打开搜索页，`settings-search=关键词` 打开并搜（之后
//! 用 `settings-tap=n` 等点结果的第 n 行）。

mod about;
mod bar_set;
mod display_mode;
mod dm;
pub mod dm_block;
mod dynamics;
mod extra;
pub mod feedback;
pub mod font_pick;
mod fs_sc;
pub mod item;
pub mod logs;
mod message_preferences;
mod play;
mod privacy;
mod recommend;
mod reply;
mod search_preferences;
mod speed;
mod sponsor_set;
mod style;
mod theme_pick;
mod video;
mod webdav;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_domain::settings::{SettingType, SettingValue, Settings, control, search, spec};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::session::Session;
use crate::store::Store;
use crate::{AppWindow, SettingBuvidRow, SettingCategory, SettingItem, SettingsUi};
use item::{Item, Kind};

/// 设置首页的页号（`app.slint` 的 `page`）。
pub const HOME_PAGE: i32 = 80;
/// 竖屏时分类的二级页。
pub const CATEGORY_PAGE: i32 = 81;
/// 设置搜索页（#629）。
pub const SEARCH_PAGE: i32 = 87;

const SEARCH_PREFERENCES: usize = 11;
const MESSAGE_PREFERENCES: usize = 12;
/// 控件演示（只有调试入口能进）。
const DEMO: usize = 13;
/// 设置搜索页显示的「分类」：`items` 是搜索结果（不经 [`select`]）。
const SEARCH: usize = 14;

/// 基线 `SettingType` 的标题、首页的副标题，以及还没迁移时提示的单号。
const CATEGORIES: [(&str, &str, &str); 13] = [
    ("隐私设置", "账号、黑名单", "#616"),
    ("推荐流设置", "过滤器与刷新偏好", "#616"),
    ("音视频设置", "画质、音质、解码、音频输出等", "#617"),
    (
        "播放器设置",
        "双击/长按、全屏、后台播放、弹幕、字幕、底部进度条等",
        "#618",
    ),
    ("弹幕设置", "点击弹幕、弹幕行高、彩色弹幕、合并弹幕", "#620"),
    ("评论设置", "过滤、屏蔽、记录、默认展示等", "#621"),
    ("动态设置", "关注 UP 主、动态未读与内容过滤", "#621"),
    ("外观设置", "主题、字号、侧栏、首页、图片与屏幕帧率", "#622"),
    ("其它设置", "手势、震动、快捷收藏、代理、缓存等", "#624"),
    ("WebDAV 设置", "", "#626"),
    ("关于", "", "#627"),
    ("搜索偏好", "搜索建议、搜索发现与本地历史", "#1038"),
    ("消息偏好", "未读标记、消息类型与收到的赞", "#1038"),
];

// 导航用稳定分类编号，显示顺序不再被调试入口和已有路由绑住。
const CATEGORY_RAIL: [usize; CATEGORIES.len()] = [
    0,
    1,
    SEARCH_PREFERENCES,
    2,
    3,
    4,
    5,
    6,
    MESSAGE_PREFERENCES,
    7,
    8,
    9,
    10,
];

/// 开着的对话框。
enum Dialog {
    None,
    /// 单选（`Select` 与 `CustomInt`）。`values` 与选项一一对应；`CustomInt` 的
    /// 最后一项「自定义」不在 `values` 里。
    Select {
        row: usize,
        values: Vec<i64>,
    },
    /// 「自定义」的数字输入框。
    CustomInput {
        row: usize,
    },
    /// 存字符串的单选（`SelectStr`）。
    SelectStr {
        row: usize,
    },
    /// 单行输入框（`Input`）。
    Input {
        row: usize,
    },
    /// CDN 选择（[`video`]）：选项是 `bili_core::cdn::CDN_SERVICES`，开着测速
    /// 时 `results` 与选项一一对应（`None` 显示 `---`），关着时为空。
    Cdn {
        results: Vec<Option<String>>,
        /// 测速批次，见 `video::RUN`。
        run: u64,
        task: Option<video::AbortOnDrop>,
    },
    /// 文本输入框。
    TextInput {
        row: usize,
    },
    Multi {
        row: usize,
        selected: Vec<usize>,
    },
    Ordered {
        row: usize,
        order: Vec<usize>,
    },
    Slider {
        row: usize,
        v: [f64; 2],
    },
    /// 打开 `badCertificateCallback` 前的确认。
    ConfirmSwitch {
        row: usize,
    },
    /// 退出登录第一步：选账号。
    LogoutPick {
        mids: Vec<i64>,
        selected: Vec<usize>,
    },
    /// 退出登录第二步：点错了 / 仅登出 / 确认。
    LogoutConfirm {
        mids: Vec<i64>,
    },
    /// 只看的说明框，一个「确认」（「了解账号模式」）。正文可滚动。
    Info {
        title: &'static str,
        text: String,
    },
    /// 选项由分类模块自己算的单选（「音量均衡」，[`play`]）：点了关框、调
    /// `on_pick`。
    Choice {
        title: String,
        options: Vec<String>,
        selected: i32,
        on_pick: fn(usize),
    },
    /// 由分类模块自己处理的单行输入框（「音量均衡」的自定义参数，[`play`]）：
    /// 「确定」关框、把输入交给 `on_ok`。
    Prompt {
        title: String,
        text: String,
        /// 输入框里的灰字（倍速设置「添加倍速」的「自定义倍速」，[`speed`]）。
        hint: &'static str,
        /// 输入框右边的单位（动态设置「检查周期」的 `min`，[`dynamics`]）。
        suffix: &'static str,
        on_ok: fn(String),
        /// 「取消」左边多一个按钮：（按钮上的字，点了关框后调的函数）。空降助手
        /// 设置页「用户ID」的「随机」、「服务器地址」的「重置」（[`sponsor_set`]）。
        extra: Option<(&'static str, fn())>,
    },
    /// buvid 设置（[`privacy`]）：每行一个输入框，行的内容在 `model` 里由界面
    /// 双向绑定改写。
    Buvid {
        targets: Vec<privacy::BuvidTarget>,
        model: Rc<VecModel<SettingBuvidRow>>,
    },
    /// 几个带标题的输入框（「设置代理」的 host / port，[`extra`]）：与 buvid 框
    /// 同一套界面（没有「随机」），「确定」关框、按行把输入交给 `on_ok`。
    Fields {
        title: &'static str,
        model: Rc<VecModel<SettingBuvidRow>>,
        on_ok: fn(Vec<String>),
    },
    /// 不带勾选标记的选项列表（基线 `SimpleDialog`，关于页的「导入/导出…」与
    /// 「重置所有设置」，[`about`]）：点了关框、调 `on_pick`。
    Menu {
        title: String,
        options: Vec<&'static str>,
        on_pick: fn(usize),
    },
    /// 取消 / 确定的确认框，「确定」关框后调 `on_ok`（关于页「清除缓存」、导入
    /// 数据包前的确认与警告）。`ok_label` 为空时按钮是「确定」。
    Confirm {
        title: String,
        text: String,
        ok_label: &'static str,
        on_ok: fn(),
    },
    /// 可滚动的长文 + 取消 / 确定（关于页从剪贴板导入前的预览）。
    Review {
        title: String,
        text: String,
        on_ok: fn(),
    },
    /// 多行输入框（关于页导入时的「输入」）。`on_ok` 返回 `Err` 时提示、框不关
    /// （基线 `validator` 把错误写在输入框下面）。
    MultiInput {
        title: String,
        on_ok: fn(String) -> Result<(), String>,
    },
}

struct State {
    window: Weak<AppWindow>,
    store: Rc<Store>,
    session: Arc<Session>,
    rt: Handle,
    current: usize,
    /// 只在当前分类展开，离开后恢复默认收起。
    advanced_open: bool,
    /// 进设置搜索前显示的分类，回首页时换回来。
    before_search: usize,
    items: Vec<Item>,
    dialog: Dialog,
    busy: bool,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

fn window() -> Option<AppWindow> {
    with_state(|s| s.window.upgrade()).flatten()
}

fn toast(text: &str) {
    if let Some(app) = window() {
        crate::toast::show(&app, text, false);
    }
}

fn index(i: i32) -> Option<usize> {
    usize::try_from(i).ok()
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, session: Arc<Session>, store: Rc<Store>) {
    let settings = store.settings();
    extra::install_tab_swipe(app, &settings);
    extra::install_pull_refresh(app, &settings);
    // 首页顶 / 底栏随滚动收起（#724）：两项都标了「重启生效」，启动时读一次。
    app.set_hide_home_top_bar(settings.bool("hideSearchBar"));
    app.set_hide_home_bottom_bar(settings.bool("hideTabBar"));

    let ui = app.global::<SettingsUi>();
    let cats: Vec<SettingCategory> = CATEGORY_RAIL
        .iter()
        .map(|&id| {
            let (title, subtitle, _) = CATEGORIES[id];
            SettingCategory {
                id: i32::try_from(id).unwrap_or_default(),
                title: title.into(),
                subtitle: subtitle.into(),
            }
        })
        .collect();
    ui.set_categories(ModelRc::new(VecModel::from(cats)));
    ui.on_open(open);
    ui.on_select(|i| {
        if let Some(i) = index(i) {
            select(i);
        }
    });
    ui.on_search(open_search);
    ui.on_search_edited(|q| run_search(&q));
    webdav::install(app);
    about::install(app);
    ui.on_switch_account(|| {
        if let Some(app) = window() {
            app.invoke_open_page(crate::accounts::ACCOUNTS_PAGE);
        }
    });
    ui.on_logout(ask_logout);
    ui.on_item_tap(|i| {
        if let Some(i) = index(i) {
            tap(i);
        }
    });
    ui.on_item_switch(|i| {
        if let Some(i) = index(i) {
            flip_switch(i);
        }
    });
    ui.on_popup_pick(|i, k| {
        if let (Some(i), Some(k)) = (index(i), index(k)) {
            popup_pick(i, k);
        }
    });
    ui.on_dialog_pick(|k| {
        if let Some(k) = index(k) {
            dialog_pick(k);
        }
    });
    ui.on_dialog_toggle(|k| {
        if let Some(k) = index(k) {
            dialog_toggle(k);
        }
    });
    ui.on_dialog_ok(dialog_ok);
    ui.on_dialog_cancel(|| {
        close_top();
    });
    ui.on_dialog_extra(|| logout_confirmed(false));
    ui.on_dialog_remove(dialog_remove);
    ui.on_slider_moved(|which, v| slider_moved(which, f64::from(v)));
    ui.on_buvid_random(|k| {
        if let Some(k) = index(k) {
            privacy::random(k);
        }
    });
    speed::install(app);
    fs_sc::install(app);
    dm_block::install(app, &store);
    sponsor_set::install(app);
    bar_set::install(app);
    theme_pick::install(app);
    font_pick::install(app);
    display_mode::install(app);
    logs::install(app);
    feedback::install(app);
    STATE.set(Some(State {
        window: app.as_weak(),
        store,
        session,
        rt,
        current: 0,
        advanced_open: false,
        before_search: 0,
        items: Vec::new(),
        dialog: Dialog::None,
        busy: false,
    }));
    feedback::flush_queue();
}

/// 设置页以外的地方改一项设置（播放器上切弹幕开关，#620）。返回写没写进去。
pub fn set_setting(key: &str, value: impl Into<SettingValue>) -> bool {
    with_state(|s| s.store.clone()).is_some_and(|store| store.set_setting(key, value))
}

/// 打开设置首页（`app.slint` 的 `open-page(80)` 调）：右栏回到第一个分类
/// （基线每次进设置页 `_type = privacySetting`）。
fn open() {
    with_state(|s| {
        s.dialog = Dialog::None;
        s.busy = false;
    });
    select(0);
    refresh_account();
}

/// 外观设置的分类下标（`items_of` 的 7）。
pub const STYLE_CATEGORY: usize = 7;
/// 动态设置的分类下标（`items_of` 的 6）。
pub const DYNAMICS_CATEGORY: usize = 6;

/// 直接打开某个分类（#702：「我的」页的「主题与外观」、动态页的「动态设置」）。
/// 先进设置首页，再选分类；竖屏时再压一层分类页（同 `KK_NAV` 的 `-select=`）。
pub fn open_category(i: usize) {
    let Some(app) = window() else { return };
    app.invoke_open_page(HOME_PAGE);
    select(i);
    if !app.invoke_settings_wide() {
        crate::nav::open_page(CATEGORY_PAGE);
    }
}

/// 露出了某一页（`nav.rs` 调）：回到首页时重看有没有账号（在账号管理页登出、
/// 登录回来）。
pub fn page_shown(p: i32) {
    // 离开弹幕屏蔽页：规则存下来、交给弹幕层（#620）。
    if p != dm_block::PAGE {
        dm_block::leave();
    }
    if p == HOME_PAGE {
        // 从搜索页回来：右栏换回进搜索前的分类（搜索结果占着 `items`）。
        if let Some(prev) =
            with_state(|s| (s.current == SEARCH).then_some(s.before_search)).flatten()
        {
            select(prev);
        }
        refresh_account();
    }
}

/// 首页搜索框：清空关键词与结果，进搜索页（基线 `Get.toNamed('/settingsSearch')`，
/// 每次进来都是空的）。
fn open_search() {
    with_state(|s| {
        if s.current != SEARCH {
            s.before_search = s.current;
        }
        s.current = SEARCH;
        s.advanced_open = false;
        s.items = Vec::new();
        s.dialog = Dialog::None;
    });
    if let Some(app) = window() {
        app.global::<SettingsUi>()
            .set_search_text(SharedString::new());
    }
    render();
    if let Some(app) = window() {
        app.invoke_open_page(SEARCH_PAGE);
    }
}

/// 搜索框改了（基线 `onValueChanged`）：空关键词清空结果。
fn run_search(query: &str) {
    let Some(settings) =
        with_state(|s| (s.current == SEARCH).then(|| s.store.settings())).flatten()
    else {
        return;
    };
    let items = search_items(query, &settings);
    with_state(|s| {
        s.items = items;
        s.dialog = Dialog::None;
    });
    render();
}

/// 高级项允许明确的标题片段命中，不拿长说明或单字关键词扩大结果。
/// 标题、副标题按当前设置算（基线 `effectiveTitle` / `effectiveSubtitle`）；
/// 弹出选择没有副标题（基线
/// `PopupModel.effectiveSubtitle` 恒为 null，副标题位显示的是当前值）。
fn search_items(query: &str, settings: &Settings) -> Vec<Item> {
    if query.is_empty() {
        return Vec::new();
    }
    let all: Vec<Item> = search::SEARCH_CATEGORIES
        .iter()
        .copied()
        .chain([SEARCH_PREFERENCES, MESSAGE_PREFERENCES])
        .flat_map(items_of)
        .chain([about::auto_update_item()])
        .filter(|it| {
            !it.advanced
                || it.title == query
                || (query.chars().take(2).count() == 2 && search::matches(query, it.title, None))
        })
        .collect();
    let texts: Vec<(String, Option<String>)> = all
        .iter()
        .map(|it| {
            let sub = match it.kind {
                Kind::Popup { .. } => None,
                _ => Some(it.display_subtitle(settings)),
            };
            let mut title = it.display_title();
            if !it.search_alias.is_empty() {
                title.push(' ');
                title.push_str(it.search_alias);
            }
            (title, sub)
        })
        .collect();
    search::search(
        query,
        texts.iter().map(|(t, sub)| (t.as_str(), sub.as_deref())),
    )
    .into_iter()
    .filter_map(|i| all.get(i).copied())
    .collect()
}

fn refresh_account() {
    with_state(|s| {
        let has = s.session.credentials().has_accounts();
        if let Some(app) = s.window.upgrade() {
            app.global::<SettingsUi>().set_has_account(has);
        }
    });
}

/// 各分类的设置项。随 #616–#628 逐页填进来；空的分类显示「还没迁移过来」。
fn items_of(category: usize) -> Vec<Item> {
    match category {
        0 => privacy::items(),
        1 => recommend::items(),
        2 => video::items(),
        3 => play::items(),
        4 => dm::items(),
        5 => reply::items(),
        6 => dynamics::items(),
        7 => style::items(),
        8 => extra::items(),
        SEARCH_PREFERENCES => search_preferences::items(),
        MESSAGE_PREFERENCES => message_preferences::items(),
        DEMO => demo_items(),
        _ => Vec::new(),
    }
}

/// 日常行采用现有样式和索引；有高级项的分类多一个可展开的普通行。
fn visible_items(category: usize, expanded: bool) -> Vec<Item> {
    let (mut ordinary, advanced): (Vec<_>, Vec<_>) =
        items_of(category).into_iter().partition(|it| !it.advanced);
    if advanced.is_empty() {
        return ordinary;
    }
    let description = match category {
        1 => "兼容旧版推荐刷新方式",
        2 => "播放缓冲、音画同步、硬解模式；通常无需调整",
        8 => "横滑与下拉刷新手势；通常无需调整",
        _ => "通常无需调整",
    };
    ordinary.push(
        Item::new(
            if expanded {
                "收起高级选项"
            } else {
                "展开高级选项"
            },
            Kind::Normal {
                tap: Some(toggle_advanced),
            },
        )
        .subtitle(description),
    );
    if expanded {
        ordinary.extend(advanced);
    }
    ordinary
}

fn toggle_advanced() {
    with_state(|s| {
        s.advanced_open = !s.advanced_open;
        s.items = visible_items(s.current, s.advanced_open);
        s.dialog = Dialog::None;
    });
    render();
}

fn select(i: usize) {
    if i > DEMO {
        return;
    }
    with_state(|s| {
        s.current = i;
        s.advanced_open = false;
        s.items = visible_items(i, false);
        s.dialog = Dialog::None;
    });
    if i == webdav::CATEGORY {
        webdav::open();
    }
    if i == about::CATEGORY {
        about::open();
    }
    render();
}

fn category_title(i: usize) -> &'static str {
    if i == DEMO {
        "控件演示（调试）"
    } else if i == SEARCH {
        "搜索"
    } else {
        CATEGORIES.get(i).map_or("", |c| c.0)
    }
}

/// 按当前设置重摆右栏 / 二级页与对话框。
fn render() {
    with_state(|s| {
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let ui = app.global::<SettingsUi>();
        let settings = s.store.settings();
        app.global::<crate::About>()
            .set_auto_update(settings.bool(bili_domain::settings::keys::AUTO_UPDATE));
        ui.set_current(i32::try_from(s.current).unwrap_or(0));
        ui.set_pane_title(category_title(s.current).into());
        let placeholder = if s.current == SEARCH {
            // 基线结果为空（含还没输入）时显示 `HttpError` 的「没有数据」。
            if s.items.is_empty() {
                "没有数据".to_owned()
            } else {
                String::new()
            }
        } else if s.items.is_empty()
            && s.current != webdav::CATEGORY
            && s.current != about::CATEGORY
        {
            let issue = CATEGORIES.get(s.current).map_or("", |c| c.2);
            format!(
                "「{}」还没迁移到这个版本（{issue}）",
                category_title(s.current)
            )
        } else {
            String::new()
        };
        ui.set_placeholder(placeholder.into());
        let rows: Vec<SettingItem> = s.items.iter().map(|it| row(it, &settings)).collect();
        // 只给外观分类标视觉分组；搜索沿用服务器/本地原顺序与行索引。
        let theme_start = if s.current == STYLE_CATEGORY {
            s.items
                .iter()
                .position(|it| {
                    matches!(
                        it.kind,
                        Kind::Switch {
                            key: "isPureBlackTheme",
                            ..
                        }
                    )
                })
                .and_then(|i| i32::try_from(i).ok())
                .unwrap_or(-1)
        } else {
            -1
        };
        ui.set_theme_start(theme_start);
        ui.set_items(ModelRc::new(VecModel::from(rows)));
        render_dialog(s, &ui, &settings);
    });
}

fn strings(v: impl IntoIterator<Item = String>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        v.into_iter().map(SharedString::from).collect::<Vec<_>>(),
    ))
}

/// 开关显示与点击都以同一份配置为准，避免把表中的默认值当成代理的实际默认值。
fn switch_on(key: &str, s: &Settings) -> bool {
    if key == extra::KEY_HTTP_AUTO {
        extra::http_auto_on(s)
    } else {
        s.bool(key)
    }
}

fn row(it: &Item, s: &Settings) -> SettingItem {
    let mut r = SettingItem {
        kind: 0,
        title: it.display_title().into(),
        subtitle: it.display_subtitle(s).into(),
        on: false,
        value: SharedString::new(),
        options: ModelRc::default(),
        selected: -1,
        desktop_choice: false,
    };
    match it.kind {
        Kind::Switch { key, split } => {
            r.kind = if split.is_some() { 2 } else { 1 };
            r.on = switch_on(key, s);
        }
        Kind::Popup { key, labels, .. } => {
            r.kind = 3;
            r.desktop_choice = key == "themeMode";
            r.selected = item::selected_index(it, s);
            r.value = index(r.selected)
                .and_then(|i| labels.get(i))
                .copied()
                .unwrap_or_default()
                .into();
            r.options = strings(labels.iter().map(|l| (*l).to_owned()));
        }
        _ => {
            if let Some(f) = it.trailing {
                r.value = f(s).into();
            }
        }
    }
    r
}

fn render_dialog(s: &State, ui: &SettingsUi<'_>, settings: &Settings) {
    let item = |row: usize| s.items.get(row);
    let mut kind = 0;
    let mut title = String::new();
    let mut text = String::new();
    let mut options: Vec<String> = Vec::new();
    let mut selected = -1;
    let mut marks: Vec<i32> = Vec::new();
    let mut subtitles: Vec<String> = Vec::new();
    // 单行输入框左边多一个「删掉这一项」的按钮（「屏蔽评论@数量」的「禁用」）。
    let mut remove_label = "";
    // 「确定」换个字（空 = 按种类）。
    let mut ok_label = "";
    match &s.dialog {
        Dialog::None => {}
        Dialog::SelectStr { row } => {
            let Some(it) = item(*row) else { return };
            let Kind::SelectStr {
                dialog_title,
                choices,
                ..
            } = it.kind
            else {
                return;
            };
            kind = 1;
            title = dialog_title.to_owned();
            options = choices.iter().map(|c| c.1.to_owned()).collect();
            selected = item::selected_index(it, settings);
        }
        Dialog::Cdn { results, .. } => {
            kind = 1;
            "CDN 设置".clone_into(&mut title);
            (options, subtitles, selected) = video::cdn_dialog(settings, results);
        }
        Dialog::Input { row } => {
            let Some(it) = item(*row) else { return };
            let Kind::Input {
                dialog_title,
                suffix,
                ..
            } = it.kind
            else {
                return;
            };
            kind = 6;
            title = dialog_title.to_owned();
            ui.set_input_suffix(suffix.into());
            ui.set_input_hint(SharedString::new());
            remove_label = it.remove_label.unwrap_or_default();
        }
        Dialog::Select { row, values } => {
            let Some(it) = item(*row) else { return };
            kind = 1;
            match it.kind {
                Kind::Select {
                    dialog_title,
                    choices,
                    ..
                } => {
                    title = dialog_title.to_owned();
                    options = choices.iter().map(|c| c.1.to_owned()).collect();
                    selected = item::selected_index(it, settings);
                }
                Kind::CustomInt {
                    key,
                    suffix,
                    filter,
                    ..
                } => {
                    title = format!(
                        "选择{}{}",
                        it.title,
                        if filter { "（0即不过滤）" } else { "" }
                    );
                    options = values
                        .iter()
                        .map(|v| {
                            if suffix.is_empty() {
                                v.to_string()
                            } else {
                                format!("{v} {suffix}")
                            }
                        })
                        .collect();
                    options.push("自定义".to_owned());
                    let v = settings.int(key);
                    selected = values
                        .iter()
                        .position(|x| *x == v)
                        .and_then(|i| i32::try_from(i).ok())
                        .unwrap_or(-1);
                }
                _ => return,
            }
        }
        Dialog::CustomInput { row } => {
            let Some(it) = item(*row) else { return };
            kind = 6;
            title = format!("自定义{}", it.title);
            if let Kind::CustomInt { suffix, .. } = it.kind {
                ui.set_input_suffix(suffix.into());
            }
            ui.set_input_hint(SharedString::new());
        }
        Dialog::TextInput { row } => {
            let Some(it) = item(*row) else { return };
            kind = 6;
            title = it.title.to_owned();
            text = "使用|隔开，如：尝试|测试".to_owned();
            ui.set_input_suffix(SharedString::new());
            if let Kind::Text { hint, .. } = it.kind {
                ui.set_input_hint(hint.into());
            }
        }
        Dialog::Multi { row, selected: sel } => {
            let Some(it) = item(*row) else { return };
            let Kind::MultiSelect { labels, .. } = it.kind else {
                return;
            };
            kind = 2;
            title = it.title.to_owned();
            options = labels.iter().map(|l| (*l).to_owned()).collect();
            marks = (0..labels.len())
                .map(|k| i32::from(sel.contains(&k)))
                .collect();
        }
        Dialog::Ordered { row, order } => {
            let Some(it) = item(*row) else { return };
            let (Kind::OrderedMultiSelect { labels, .. } | Kind::OrderedStr { labels, .. }) =
                it.kind
            else {
                return;
            };
            kind = 3;
            title = it.title.to_owned();
            options = labels.iter().map(|l| (*l).to_owned()).collect();
            marks = (0..labels.len())
                .map(|k| {
                    order
                        .iter()
                        .position(|x| *x == k)
                        .and_then(|p| i32::try_from(p + 1).ok())
                        .unwrap_or(0)
                })
                .collect();
        }
        Dialog::Slider { row, v } => {
            let Some(it) = item(*row) else { return };
            let Some(sl) = slider_spec(it) else { return };
            kind = if sl.dual.is_some() { 5 } else { 4 };
            title = it.title.to_owned();
            #[allow(clippy::cast_possible_truncation)] // 设置页的范围都很小
            {
                ui.set_slider_min(sl.min as f32);
                ui.set_slider_max(sl.max as f32);
                ui.set_slider_step(sl.step() as f32);
                ui.set_slider1(v[0] as f32);
                ui.set_slider2(v[1] as f32);
            }
            ui.set_slider1_label(control::slider_label(v[0], sl.precise, sl.suffix).into());
            ui.set_slider2_label(control::slider_label(v[1], sl.precise, sl.suffix).into());
            let descs = sl.dual.unwrap_or(["", ""]);
            ui.set_slider1_desc(descs[0].into());
            ui.set_slider2_desc(descs[1].into());
        }
        Dialog::ConfirmSwitch { .. } => {
            kind = 7;
            "确定禁用 SSL 证书验证？".clone_into(&mut title);
            "禁用容易受到中间人攻击".clone_into(&mut text);
        }
        Dialog::LogoutPick {
            mids,
            selected: sel,
        } => {
            kind = 2;
            "选择要登出的账号uid".clone_into(&mut title);
            options = mids.iter().map(i64::to_string).collect();
            marks = (0..mids.len())
                .map(|k| i32::from(sel.contains(&k)))
                .collect();
        }
        Dialog::LogoutConfirm { mids } => {
            kind = 8;
            "提示".clone_into(&mut title);
            let list: Vec<String> = mids.iter().map(i64::to_string).collect();
            text = format!("确认要退出以下账号登录吗\n\n{}", list.join("\n"));
        }
        Dialog::Info {
            title: t,
            text: body,
        } => {
            kind = 9;
            (*t).clone_into(&mut title);
            body.clone_into(&mut text);
        }
        Dialog::Choice {
            title: t,
            options: o,
            selected: sel,
            ..
        } => {
            kind = 1;
            t.clone_into(&mut title);
            options.clone_from(o);
            selected = *sel;
        }
        Dialog::Prompt {
            title: t,
            text: x,
            hint,
            suffix,
            extra,
            ..
        } => {
            kind = 6;
            if let Some((label, _)) = extra {
                remove_label = label;
            }
            t.clone_into(&mut title);
            x.clone_into(&mut text);
            ui.set_input_suffix((*suffix).into());
            ui.set_input_hint((*hint).into());
        }
        Dialog::Buvid { .. } => {
            kind = 10;
            "buvid".clone_into(&mut title);
        }
        Dialog::Fields { title: t, .. } => {
            kind = 11;
            (*t).clone_into(&mut title);
        }
        Dialog::Menu {
            title: t,
            options: o,
            ..
        } => {
            kind = 12;
            t.clone_into(&mut title);
            options = o.iter().map(|x| (*x).to_owned()).collect();
        }
        Dialog::Confirm {
            title: t,
            text: x,
            ok_label: l,
            ..
        } => {
            kind = 7;
            t.clone_into(&mut title);
            x.clone_into(&mut text);
            ok_label = *l;
        }
        Dialog::Review {
            title: t, text: x, ..
        } => {
            kind = 14;
            t.clone_into(&mut title);
            x.clone_into(&mut text);
        }
        Dialog::MultiInput { title: t, .. } => {
            kind = 13;
            t.clone_into(&mut title);
        }
    }
    ui.set_dialog(kind);
    ui.set_dialog_title(title.into());
    ui.set_dialog_text(text.into());
    ui.set_dialog_options(strings(options));
    ui.set_dialog_selected(selected);
    ui.set_dialog_marks(ModelRc::new(VecModel::from(marks)));
    ui.set_dialog_subtitles(strings(subtitles));
    ui.set_dialog_remove_label(remove_label.into());
    ui.set_dialog_ok_label(ok_label.into());
    ui.set_busy(s.busy);
}

/// 滑杆对话框的参数。
struct SliderSpec {
    keys: [&'static str; 2],
    dual: Option<[&'static str; 2]>,
    min: f64,
    max: f64,
    divisions: Option<u32>,
    precise: u32,
    suffix: &'static str,
    /// 显示值 = 存的值 × `scale`（[`Kind::RangeSlider`]）；别的滑杆是 1。
    scale: f64,
    /// 写回时的精度（只对 `scale != 1` 有用）。
    store_precise: u32,
}

impl SliderSpec {
    /// 滑杆上的值换回存的值。
    fn stored(&self, v: f64) -> f64 {
        #[allow(clippy::float_cmp)] // 1 是字面量，没有误差
        if self.scale == 1.0 {
            v
        } else {
            control::to_precision(v / self.scale, self.store_precise)
        }
    }

    fn step(&self) -> f64 {
        self.divisions
            .filter(|n| *n > 0)
            .map_or(0.0, |n| (self.max - self.min) / f64::from(n))
    }
}

fn slider_spec(it: &Item) -> Option<SliderSpec> {
    if let Kind::RangeSlider {
        key,
        min,
        max,
        divisions,
        precise,
        suffix,
        scale,
        store_precise,
    } = it.kind
    {
        return Some(SliderSpec {
            keys: [key, key],
            dual: None,
            min,
            max,
            divisions,
            precise,
            suffix,
            scale,
            store_precise,
        });
    }
    let (keys, dual, divisions, precise, suffix) = match it.kind {
        Kind::Slider {
            key,
            divisions,
            precise,
            suffix,
        } => ([key, key], None, divisions, precise, suffix),
        Kind::DualSlider {
            keys,
            descs,
            divisions,
            precise,
            suffix,
        } => (keys, Some(descs), divisions, precise, suffix),
        _ => return None,
    };
    let (min, max) = control::slider_bounds(spec(keys[0])?)?;
    Some(SliderSpec {
        keys,
        dual,
        min,
        max,
        divisions,
        precise,
        suffix,
        scale: 1.0,
        store_precise: precise,
    })
}

/// 滑杆读的值：整数项按整数读（「倾斜角度阈值」）。
#[allow(clippy::cast_precision_loss)] // 设置里的整数远小于 2^53
fn slider_read(s: &Settings, key: &str) -> f64 {
    match spec(key).map(|sp| sp.ty) {
        Some(SettingType::Int) => s.int(key) as f64,
        _ => s.double(key),
    }
}

/// 滑杆写回的值：整数项取整（基线 `res.toInt()`），别的存小数。
#[allow(clippy::cast_possible_truncation)] // 滑杆范围都很小
fn slider_value(key: &str, v: f64) -> SettingValue {
    match spec(key).map(|sp| sp.ty) {
        Some(SettingType::Int) => SettingValue::Int(v as i64),
        _ => SettingValue::Double(v),
    }
}

/// 点了第 `row` 行（分栏开关是整行那块）。
fn tap(row: usize) {
    let Some((it, settings)) =
        with_state(|s| Some((*s.items.get(row)?, s.store.settings()))).flatten()
    else {
        return;
    };
    let dialog = match it.kind {
        Kind::Normal { tap } => {
            if let Some(f) = tap {
                f();
            }
            return;
        }
        Kind::Switch { split: Some(f), .. } => {
            f();
            return;
        }
        Kind::Switch { split: None, .. } => {
            flip_switch(row);
            return;
        }
        // 弹出菜单由页面自己弹。
        Kind::Popup { .. } => return,
        Kind::Select { choices, .. } => Dialog::Select {
            row,
            values: choices.iter().map(|c| c.0).collect(),
        },
        Kind::CustomInt { .. } => Dialog::Select {
            row,
            values: it.custom_choices(&settings),
        },
        Kind::Text { key, .. } => {
            set_input(&settings.string(key));
            Dialog::TextInput { row }
        }
        Kind::MultiSelect { key, labels } => Dialog::Multi {
            row,
            selected: it.read_list.map_or_else(
                || item::index_list(&settings, key, labels.len()),
                |f| f(&settings),
            ),
        },
        Kind::OrderedMultiSelect { key, labels } => Dialog::Ordered {
            row,
            order: item::index_list(&settings, key, labels.len()),
        },
        Kind::OrderedStr {
            key,
            values,
            joined,
            ..
        } => Dialog::Ordered {
            row,
            order: item::str_order(&settings, key, values, joined),
        },
        Kind::SelectStr { .. } => Dialog::SelectStr { row },
        Kind::Input { initial, .. } => {
            set_input(&initial(&settings));
            Dialog::Input { row }
        }
        Kind::Slider { .. } | Kind::DualSlider { .. } | Kind::RangeSlider { .. } => {
            let Some(sl) = slider_spec(&it) else { return };
            Dialog::Slider {
                row,
                v: sl.keys.map(|k| slider_read(&settings, k) * sl.scale),
            }
        }
    };
    with_state(|s| s.dialog = dialog);
    render();
}

fn set_input(text: &str) {
    if let Some(app) = window() {
        app.global::<SettingsUi>().set_input_text(text.into());
    }
}

/// 写一项并做写完之后的事。返回写没写进去。
fn write(row: usize, key: &str, value: SettingValue) -> bool {
    let Some((store, it)) = with_state(|s| Some((s.store.clone(), *s.items.get(row)?))).flatten()
    else {
        return false;
    };
    if !store.set_setting(key, value) {
        return false;
    }
    if let Some(f) = it.on_change {
        f();
    }
    // 开关的「重启生效」看设置项表（基线 `needReboot`）；别的控件各自写提示。
    let reboot =
        matches!(it.kind, Kind::Switch { .. }) && spec(key).is_some_and(|sp| sp.need_reboot);
    if reboot {
        toast("重启生效");
    } else if let Some(t) = it.toast {
        toast(t);
    }
    true
}

/// 切第 `row` 行的开关（基线 `SetSwitchItem.switchChange`）。
fn flip_switch(row: usize) {
    let Some((key, on)) = with_state(|s| match s.items.get(row)?.kind {
        Kind::Switch { key, .. } => Some((key, switch_on(key, &s.store.settings()))),
        _ => None,
    })
    .flatten() else {
        return;
    };
    if !on && key == "badCertificateCallback" {
        with_state(|s| s.dialog = Dialog::ConfirmSwitch { row });
        render();
        return;
    }
    write(row, key, SettingValue::Bool(!on));
    render();
}

fn popup_pick(row: usize, k: usize) {
    let Some(key) = with_state(|s| match s.items.get(row)?.kind {
        Kind::Popup { key, labels } if k < labels.len() => Some(key),
        _ => None,
    })
    .flatten() else {
        return;
    };
    let Ok(v) = i64::try_from(k) else { return };
    // 基线选了当前值不回调。
    if with_state(|s| s.store.settings().int(key)) == Some(v) {
        return;
    }
    write(row, key, SettingValue::Int(v));
    render();
}

/// 单选里点了第 `k` 项：点了就关（基线 `RadioGroup.onChanged` 直接 pop）。
fn dialog_pick(k: usize) {
    if with_state(|s| matches!(s.dialog, Dialog::Cdn { .. })) == Some(true) {
        video::cdn_picked(k);
        return;
    }
    let choice = with_state(|s| match s.dialog {
        Dialog::Choice {
            ref options,
            on_pick,
            ..
        } if k < options.len() => Some(on_pick),
        Dialog::Menu {
            ref options,
            on_pick,
            ..
        } if k < options.len() => Some(on_pick),
        _ => None,
    })
    .flatten();
    if let Some(on_pick) = choice {
        with_state(|s| s.dialog = Dialog::None);
        on_pick(k);
        render();
        return;
    }
    let str_row = with_state(|s| match s.dialog {
        Dialog::SelectStr { row } => Some(row),
        _ => None,
    })
    .flatten();
    if let Some(row) = str_row {
        pick_str(row, k);
        return;
    }
    let Some((row, picked, custom)) = with_state(|s| match &s.dialog {
        Dialog::Select { row, values } => Some((*row, values.get(k).copied(), k == values.len())),
        _ => None,
    })
    .flatten() else {
        return;
    };
    let Some(it) = with_state(|s| s.items.get(row).copied()).flatten() else {
        return;
    };
    if custom {
        set_input("");
        with_state(|s| s.dialog = Dialog::CustomInput { row });
        render();
        return;
    }
    with_state(|s| s.dialog = Dialog::None);
    if let (Some(v), Kind::Select { key, .. } | Kind::CustomInt { key, .. }) = (picked, it.kind) {
        write(row, key, SettingValue::Int(v));
    }
    render();
}

/// 存字符串的单选里点了第 `k` 项：点了就关、写入。
fn pick_str(row: usize, k: usize) {
    let picked = with_state(|s| {
        s.dialog = Dialog::None;
        match s.items.get(row)?.kind {
            Kind::SelectStr { key, choices, .. } => choices.get(k).map(|c| (key, c.0)),
            _ => None,
        }
    })
    .flatten();
    if let Some((key, v)) = picked {
        write(row, key, SettingValue::Str(v.to_owned()));
    }
    render();
}

fn dialog_toggle(k: usize) {
    with_state(|s| match &mut s.dialog {
        Dialog::Multi { selected, row } => {
            let n = match s.items.get(*row).map(|it| it.kind) {
                Some(Kind::MultiSelect { labels, .. }) => labels.len(),
                _ => 0,
            };
            if k < n {
                control::multi_toggle(selected, k);
            }
        }
        Dialog::Ordered { order, row } => {
            let n = match s.items.get(*row).map(|it| it.kind) {
                Some(Kind::OrderedMultiSelect { labels, .. } | Kind::OrderedStr { labels, .. }) => {
                    labels.len()
                }
                _ => 0,
            };
            if k < n {
                control::ordered_toggle(order, k);
            }
        }
        Dialog::LogoutPick { mids, selected } if k < mids.len() => {
            control::multi_toggle(selected, k);
        }
        _ => {}
    });
    render();
}

fn slider_moved(which: i32, raw: f64) {
    with_state(|s| {
        let Dialog::Slider { row, v } = &mut s.dialog else {
            return;
        };
        let Some(sl) = s.items.get(*row).and_then(slider_spec) else {
            return;
        };
        let Some(slot) = index(which).and_then(|w| v.get_mut(w)) else {
            return;
        };
        *slot = control::slider_value(raw, sl.min, sl.max, sl.divisions, sl.precise);
    });
    render();
}

fn input_text() -> String {
    window()
        .map(|app| app.global::<SettingsUi>().get_input_text().to_string())
        .unwrap_or_default()
}

fn dialog_ok() {
    let Some(dialog) = with_state(|s| std::mem::replace(&mut s.dialog, Dialog::None)) else {
        return;
    };
    match dialog {
        Dialog::None
        | Dialog::Select { .. }
        | Dialog::SelectStr { .. }
        | Dialog::Cdn { .. }
        | Dialog::Choice { .. }
        | Dialog::Menu { .. }
        | Dialog::Info { .. } => {}
        Dialog::Confirm { on_ok, .. } | Dialog::Review { on_ok, .. } => on_ok(),
        Dialog::MultiInput { title, on_ok } => {
            if let Err(e) = on_ok(input_text()) {
                toast(&e);
                with_state(|s| s.dialog = Dialog::MultiInput { title, on_ok });
            }
        }
        Dialog::Prompt { on_ok, .. } => on_ok(input_text()),
        Dialog::Input { row } => input_ok(row),
        Dialog::Buvid { targets, model } => privacy::save(&targets, &model),
        Dialog::Fields { model, on_ok, .. } => {
            on_ok(model.iter().map(|r| r.text.to_string()).collect());
        }
        Dialog::CustomInput { row } => {
            let Some(key) = row_key(row) else { return };
            // 基线 `int.parse` 失败时提示异常、框不关。
            let ok = control::parse_custom_int(&input_text())
                .is_some_and(|v| write(row, key, SettingValue::Int(v)));
            if !ok {
                toast("请输入有效的数字");
                with_state(|s| s.dialog = Dialog::CustomInput { row });
            }
        }
        Dialog::TextInput { row } => {
            if let Some(key) = row_key(row)
                && write(row, key, SettingValue::Str(input_text()))
            {
                toast("已保存");
            }
        }
        Dialog::Multi { row, mut selected } => {
            if let Some(key) = row_key(row) {
                selected.sort_unstable();
                write(row, key, item::index_value(&selected));
            }
        }
        Dialog::Ordered { row, order } => {
            let it = with_state(|s| s.items.get(row).copied()).flatten();
            match it.map(|it| it.kind) {
                // 基线 `res != null && res.isNotEmpty` 才写。
                Some(Kind::OrderedStr {
                    key,
                    values,
                    joined,
                    ..
                }) => {
                    if !order.is_empty() {
                        write(row, key, item::str_order_value(&order, values, joined));
                    }
                }
                _ => {
                    if let Some(key) = row_key(row) {
                        write(row, key, item::index_value(&order));
                    }
                }
            }
        }
        Dialog::Slider { row, v } => {
            let spec = with_state(|s| s.items.get(row).and_then(slider_spec)).flatten();
            if let Some(sl) = spec {
                if sl.dual.is_some() {
                    // 两项一起写，提示只出一次（基线 `putAll` 后一条 toast）。
                    let store = with_state(|s| s.store.clone());
                    if let Some(store) = store
                        && store.set_setting(sl.keys[0], slider_value(sl.keys[0], v[0]))
                    {
                        write(row, sl.keys[1], slider_value(sl.keys[1], v[1]));
                    }
                } else {
                    write(row, sl.keys[0], slider_value(sl.keys[0], sl.stored(v[0])));
                }
            }
        }
        Dialog::ConfirmSwitch { row } => {
            if let Some(key) = row_key(row) {
                write(row, key, SettingValue::Bool(true));
            }
        }
        Dialog::LogoutPick { mids, selected } => {
            // 基线：没选或取消就什么也不做。按列表顺序排。
            let picked: Vec<i64> = mids
                .iter()
                .enumerate()
                .filter(|(k, _)| selected.contains(k))
                .map(|(_, m)| *m)
                .collect();
            if !picked.is_empty() {
                with_state(|s| s.dialog = Dialog::LogoutConfirm { mids: picked });
            }
        }
        Dialog::LogoutConfirm { mids } => {
            with_state(|s| s.dialog = Dialog::LogoutConfirm { mids });
            logout_confirmed(true);
            return;
        }
    }
    render();
}

/// 单行输入框点了「确定」：解析失败提示、框不关（基线 `try … catch` 里
/// `showToast`）；解析出「删掉」时删这一项。
fn input_ok(row: usize) {
    let Some((store, it)) = with_state(|s| Some((s.store.clone(), *s.items.get(row)?))).flatten()
    else {
        return;
    };
    let Kind::Input { key, parse, .. } = it.kind else {
        return;
    };
    match parse(&input_text()) {
        Ok(Some(v)) => {
            write(row, key, v);
        }
        Ok(None) => {
            store.remove_setting(key);
            if let Some(f) = it.on_change {
                f();
            }
        }
        Err(e) => {
            toast(&e);
            with_state(|s| s.dialog = Dialog::Input { row });
        }
    }
}

/// 单行输入框左边的「禁用」：删掉这一项、关框（基线 `onChanged()` 写 null）。
fn dialog_remove() {
    let extra = with_state(|s| match s.dialog {
        Dialog::Prompt {
            extra: Some((_, f)),
            ..
        } => {
            s.dialog = Dialog::None;
            Some(f)
        }
        _ => None,
    })
    .flatten();
    if let Some(f) = extra {
        f();
        render();
        return;
    }
    let Some((store, it)) = with_state(|s| {
        let Dialog::Input { row } = s.dialog else {
            return None;
        };
        let it = *s.items.get(row)?;
        s.dialog = Dialog::None;
        Some((s.store.clone(), it))
    })
    .flatten() else {
        return;
    };
    if let Kind::Input { key, .. } = it.kind {
        store.remove_setting(key);
        if let Some(f) = it.on_change {
            f();
        }
    }
    render();
}

fn row_key(row: usize) -> Option<&'static str> {
    with_state(|s| match s.items.get(row)?.kind {
        Kind::Switch { key, .. }
        | Kind::Popup { key, .. }
        | Kind::Select { key, .. }
        | Kind::CustomInt { key, .. }
        | Kind::MultiSelect { key, .. }
        | Kind::OrderedMultiSelect { key, .. }
        | Kind::Slider { key, .. }
        | Kind::RangeSlider { key, .. }
        | Kind::Text { key, .. }
        | Kind::SelectStr { key, .. }
        | Kind::OrderedStr { key, .. }
        | Kind::Input { key, .. } => Some(key),
        Kind::DualSlider { keys, .. } => Some(keys[0]),
        Kind::Normal { .. } => None,
    })
    .flatten()
}

/// 关掉最上面的对话框（返回键、点遮罩、「取消」）。登出请求在路上时不关。
pub fn close_top() -> bool {
    // 弹幕屏蔽页的输入框与确认框（#620）。
    if dm_block::close_top() {
        return true;
    }
    // 倍速设置的底部菜单（#619）。
    if speed::close_menu() {
        return true;
    }
    // 空降助手设置页的取色框（#625）。
    if sponsor_set::close_picker() {
        return true;
    }
    let closed = with_state(|s| {
        if matches!(s.dialog, Dialog::None) {
            return false;
        }
        if !s.busy {
            s.dialog = Dialog::None;
        }
        true
    })
    .unwrap_or(false);
    if closed {
        render();
    }
    closed
}

/// 「退出登录」：先选账号（基线 `MultiSelectDialog`，一个都不预选）。
fn ask_logout() {
    with_state(|s| {
        let mids = s.session.credentials().mids();
        if mids.is_empty() || s.busy {
            return;
        }
        s.dialog = Dialog::LogoutPick {
            mids,
            selected: Vec::new(),
        };
    });
    render();
}

/// 确认框里点了「确认」（`remote`）或「仅登出」。
fn logout_confirmed(remote: bool) {
    let Some((mids, rt, session)) = with_state(|s| match &s.dialog {
        Dialog::LogoutConfirm { mids } if !s.busy => {
            Some((mids.clone(), s.rt.clone(), s.session.clone()))
        }
        _ => None,
    })
    .flatten() else {
        return;
    };
    if remote {
        with_state(|s| s.busy = true);
    } else {
        with_state(|s| s.dialog = Dialog::None);
    }
    render();
    crate::accounts::logout_mids(rt, session, mids, remote, |outcome| {
        with_state(|s| {
            s.busy = false;
            // 全部失败时基线不关框（只提示）。
            if outcome.removed_any {
                s.dialog = Dialog::None;
            }
        });
        refresh_account();
        render();
        // 主账号因此变成未登录：回首页（#164）。
        if outcome.main_logged_out {
            crate::nav::go_home();
        }
    });
}

/// 调试（`KK_NAV` 的 `settings…`），见模块文档。返回认不认得这个动作。
pub fn debug_run(action: &str) -> bool {
    let Some(rest) = action.strip_prefix("settings") else {
        return false;
    };
    let arg = |p: &str| rest.strip_prefix(p);
    if let Some(r) = arg("-webdav") {
        return webdav::debug_run(r);
    }
    if let Some(r) = arg("-about") {
        return about::debug_run(r);
    }
    if let Some(r) = arg("-speed") {
        return speed::debug_run(r);
    }
    if let Some(r) = arg("-fs-sc") {
        return fs_sc::debug_run(r);
    }
    if let Some(r) = arg("-dm-block") {
        return dm_block::debug_run(r);
    }
    if let Some(r) = arg("-sponsor") {
        return sponsor_set::debug_run(r);
    }
    if let Some(r) = arg("-bar") {
        return bar_set::debug_run(r);
    }
    if let Some(r) = arg("-theme") {
        return theme_pick::debug_run(r);
    }
    if let Some(r) = arg("-font") {
        return font_pick::debug_run(r);
    }
    if let Some(r) = arg("-display") {
        return display_mode::debug_run(r);
    }
    if let Some(r) = arg("-logs") {
        return logs::debug_run(r);
    }
    if let Some(r) = arg("-feedback") {
        return feedback::debug_run(r);
    }
    if rest.is_empty() {
        if let Some(app) = window() {
            app.invoke_open_page(HOME_PAGE);
        }
    } else if rest == "-search" {
        open_search();
    } else if let Some(q) = arg("-search=") {
        open_search();
        if let Some(app) = window() {
            app.global::<SettingsUi>().set_search_text(q.into());
        }
        run_search(q);
    } else if let Some(n) = arg("-select=").and_then(|n| n.parse::<i32>().ok()) {
        if let Some(app) = window() {
            app.global::<SettingsUi>().invoke_select(n);
            if !app.invoke_settings_wide() {
                crate::nav::open_page(CATEGORY_PAGE);
            }
        }
    } else if rest == "-demo" {
        select(DEMO);
        if let Some(app) = window()
            && !app.invoke_settings_wide()
        {
            crate::nav::open_page(CATEGORY_PAGE);
        }
    } else if let Some(n) = arg("-tap=").and_then(|n| n.parse().ok()) {
        tap(n);
    } else if let Some(n) = arg("-switch=").and_then(|n| n.parse().ok()) {
        flip_switch(n);
    } else if let Some(k) = arg("-pick=").and_then(|n| n.parse().ok()) {
        dialog_pick(k);
    } else if let Some(k) = arg("-toggle=").and_then(|n| n.parse().ok()) {
        dialog_toggle(k);
    } else if let Some(v) = arg("-slide=") {
        if let Some((w, v)) = v.split_once(':')
            && let (Ok(w), Ok(v)) = (w.parse(), v.parse())
        {
            slider_moved(w, v);
        }
    } else if let Some(t) = arg("-input=") {
        set_input(t);
    } else if rest == "-ok" {
        dialog_ok();
    } else if rest == "-cancel" {
        close_top();
    } else if rest == "-extra" {
        logout_confirmed(false);
    } else if rest == "-remove" {
        dialog_remove();
    } else if rest == "-logout" {
        ask_logout();
    } else if let Some(k) = arg("-buvid-random=").and_then(|n| n.parse().ok()) {
        privacy::random(k);
    } else if let Some(v) = arg("-buvid-set=") {
        if let Some((k, t)) = v.split_once(':')
            && let Ok(k) = k.parse()
        {
            privacy::set_row(k, t);
        }
    } else if let Some(v) = arg("-field=") {
        if let Some((k, t)) = v.split_once(':')
            && let Ok(k) = k.parse()
        {
            extra::set_field(k, t);
        }
    } else {
        return false;
    }
    true
}

/// 控件演示：每种控件一行，绑在设置项表里真实的键上（标题照基线对应项）。
/// 只给 `KK_NAV=…:settings-demo` 用，验控件能打开、能写、不报错。
fn demo_items() -> Vec<Item> {
    const THEME: [&str; 3] = ["浅色", "深色", "跟随系统"];
    const MSG_TYPES: [&str; 5] = ["私信", "回复我的", "@我", "收到的赞", "系统通知"];
    const MINE_TABS: [&str; 4] = ["我的收藏", "观看记录", "稍后再看", "我的订阅"];
    const REPLY_SORT: [(i64, &str); 3] = [(0, "按时间"), (1, "按热度"), (2, "精选评论")];
    vec![
        Item::new("说明", Kind::Normal { tap: None })
            .subtitle("这一页只在调试入口出现，每种控件一行，会真的写设置"),
        Item::new(
            "允许不安全的 SSL 证书",
            Kind::Switch {
                key: "badCertificateCallback",
                split: None,
            },
        ),
        Item::new(
            "空降助手",
            Kind::Switch {
                key: "enableSponsorBlock",
                split: Some(sponsor_set::open),
            },
        )
        .subtitle("点击配置"),
        Item::new(
            "主题模式",
            Kind::Popup {
                key: "themeMode",
                labels: &THEME,
            },
        )
        .on_change(crate::theme::reload),
        Item::new(
            "评论展示",
            Kind::Select {
                key: "replySortType",
                dialog_title: "评论展示",
                choices: &REPLY_SORT,
                read: None,
            },
        )
        .subtitle_with(|s| {
            let label = REPLY_SORT
                .iter()
                .find(|c| c.0 == s.int("replySortType"))
                .map_or("", |c| c.1);
            format!("当前优先展示「{label}」")
        })
        .toast("设置成功"),
        Item::new(
            "视频时长",
            Kind::CustomInt {
                key: "minDurationForRcmd",
                presets: &[0, 30, 60, 90, 120],
                suffix: "s",
                filter: true,
                scope: "",
            },
        ),
        Item::new(
            "标题关键词过滤",
            Kind::Text {
                key: "banWordForRecommend",
                hint: "",
                scope: "",
            },
        ),
        Item::new(
            "消息未读类型",
            Kind::MultiSelect {
                key: "msgUnReadTypeV2",
                labels: &MSG_TYPES,
            },
        )
        .toast("设置成功"),
        Item::new(
            "我的页卡片",
            Kind::OrderedMultiSelect {
                key: "mineTabs",
                labels: &MINE_TABS,
            },
        )
        .toast("重启生效"),
        Item::new(
            "Toast不透明度",
            Kind::Slider {
                key: "defaultToastOp",
                divisions: Some(10),
                precise: 1,
                suffix: "",
            },
        )
        .toast("设置成功"),
        Item::new(
            "列表最大列宽度（默认240dp）",
            Kind::DualSlider {
                keys: ["recommendCardWidth", "smallCardWidth"],
                descs: ["主页推荐流", "其他"],
                divisions: Some(35),
                precise: 1,
                suffix: "dp",
            },
        )
        .toast("重启生效"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn category_rail_uses_stable_ids() {
        let titles = CATEGORY_RAIL.map(|id| CATEGORIES[id].0);
        assert_eq!(
            titles,
            [
                "隐私设置",
                "推荐流设置",
                "搜索偏好",
                "音视频设置",
                "播放器设置",
                "弹幕设置",
                "评论设置",
                "动态设置",
                "消息偏好",
                "外观设置",
                "其它设置",
                "WebDAV 设置",
                "关于",
            ]
        );
        assert_eq!(
            CATEGORY_RAIL
                .into_iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            CATEGORIES.len()
        );
        assert_eq!(CATEGORIES[STYLE_CATEGORY].0, "外观设置");
        assert_eq!(CATEGORIES[DYNAMICS_CATEGORY].0, "动态设置");
        assert_eq!(CATEGORIES[webdav::CATEGORY].0, "WebDAV 设置");
        assert_eq!(CATEGORIES[about::CATEGORY].0, "关于");
    }

    #[test]
    fn moved_preferences_are_unique_and_searchable() {
        let s = Settings::new(bili_domain::settings::HostPlatform::current());
        let all = (0..CATEGORIES.len()).flat_map(items_of).collect::<Vec<_>>();
        for (category, title) in [
            (SEARCH_PREFERENCES, "搜索建议"),
            (SEARCH_PREFERENCES, "搜索发现"),
            (SEARCH_PREFERENCES, "记录搜索历史"),
            (MESSAGE_PREFERENCES, "消息未读标记"),
            (MESSAGE_PREFERENCES, "消息未读类型"),
            (MESSAGE_PREFERENCES, "消息页禁用\"收到的赞\"功能"),
            (DYNAMICS_CATEGORY, "动态未读标记"),
            (DYNAMICS_CATEGORY, "动态页UP主显示位置"),
        ] {
            assert!(items_of(category).iter().any(|it| it.title == title));
            assert_eq!(all.iter().filter(|it| it.title == title).count(), 1);
            assert_eq!(
                search_items(title, &s)
                    .iter()
                    .filter(|it| it.title == title)
                    .count(),
                1
            );
        }
        assert!(
            !all.iter()
                .any(|it| it.title == "主题模式" || it.title.contains("检查更新"))
        );
        let theme = search_items("主题模式", &s);
        assert_eq!(theme.len(), 1);
        assert_eq!(theme[0].title, "应用主题");
        assert!(matches!(theme[0].kind, Kind::Normal { tap: Some(_) }));
        let update = search_items("检查更新", &s);
        assert_eq!(update.len(), 1);
        assert!(matches!(
            update[0].kind,
            Kind::Switch {
                key: bili_domain::settings::keys::AUTO_UPDATE,
                ..
            }
        ));
        assert!(update[0].on_change.is_some());
        assert_eq!(
            items_of(SEARCH_PREFERENCES).last().map(|i| i.title),
            Some("记录搜索历史")
        );
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn reclassified_preferences_use_existing_settings_routes() {
        i_slint_backend_testing::init_no_event_loop();
        let app = AppWindow::new().expect("创建测试窗口");
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("创建测试运行时");
        let store = Rc::new(Store::in_memory());
        let credentials = Arc::new(crate::credentials::CredentialStore::in_memory());
        install(
            &app,
            rt.handle().clone(),
            Arc::new(Session::new(credentials)),
            store.clone(),
        );
        let ui = app.global::<SettingsUi>();
        let categories = ui.get_categories();
        for (category, title) in [
            (SEARCH_PREFERENCES, "搜索偏好"),
            (MESSAGE_PREFERENCES, "消息偏好"),
        ] {
            let entry = categories
                .iter()
                .find(|c| c.title.as_str() == title)
                .expect("分类入口");
            assert_eq!(entry.id, i32::try_from(category).expect("分类编号"));
            ui.invoke_select(entry.id);
            assert_eq!(ui.get_pane_title().as_str(), title);
            ui.invoke_search();
            ui.invoke_search_edited("主题模式".into());
            assert_eq!(ui.get_items().row_count(), 1);
            page_shown(HOME_PAGE);
            assert_eq!(ui.get_current(), entry.id);
        }
        ui.invoke_select(i32::try_from(SEARCH_PREFERENCES).expect("搜索分类编号"));
        let rows = ui.get_items();
        let history = rows
            .iter()
            .position(|row| row.title.as_str() == "记录搜索历史")
            .expect("历史开关");
        ui.invoke_item_switch(i32::try_from(history).expect("历史开关编号"));
        assert!(
            !store
                .settings()
                .bool(bili_domain::settings::keys::RECORD_SEARCH_HISTORY)
        );

        let about = app.global::<crate::About>();
        ui.invoke_select(i32::try_from(about::CATEGORY).expect("关于分类编号"));
        // 只关闭自动检查，不走更新网络请求；把状态再从搜索入口读一遍。
        assert!(about.get_auto_update());
        about.invoke_toggle_auto_update();
        assert!(
            !store
                .settings()
                .bool(bili_domain::settings::keys::AUTO_UPDATE)
        );
        assert!(!about.get_auto_update());
        ui.invoke_search();
        ui.invoke_search_edited("检查更新".into());
        let result = ui.get_items().row_data(0).expect("自动更新搜索结果");
        assert_eq!(result.title.as_str(), "启动时自动检查更新");
        assert!(!result.on);
    }

    #[test]
    fn category_opens_collapsed_without_hiding_user_choices() {
        for (cat, ordinary, advanced) in [
            (1, "标题关键词过滤", "刷新后追加上一批推荐"),
            (2, "开启硬解", "硬解模式"),
            (2, "蜂窝网络画质", "缓冲时长"),
            (2, "蜂窝网络直播默认画质", "直播缓冲大小"),
            (8, "侧滑关闭二级页面", "横向滑动阈值"),
            (8, "显示热门推荐", "刷新指示器高度"),
        ] {
            let collapsed = visible_items(cat, false);
            assert!(collapsed.iter().any(|it| it.title == ordinary));
            assert!(!collapsed.iter().any(|it| it.title == advanced));
            assert!(collapsed.iter().any(|it| {
                it.title == "展开高级选项" && matches!(it.kind, Kind::Normal { tap: Some(_) })
            }));
            let shown = visible_items(cat, true);
            assert!(shown.iter().any(|it| it.title == "收起高级选项"));
            assert!(shown.iter().any(|it| it.title == advanced && it.advanced));
        }
        assert!(
            !visible_items(3, false)
                .iter()
                .any(|it| it.title == "展开高级选项")
        );
    }

    #[test]
    fn search_finds_advanced_rows_by_title_not_description() {
        let s = Settings::new(bili_domain::settings::HostPlatform::current());
        assert!(search_items("冲", &s).iter().all(|it| !it.advanced));
        for (query, title) in [
            ("缓冲", "直播缓冲大小"),
            ("硬解", "硬解模式"),
            ("横向滑动", "横向滑动阈值"),
        ] {
            assert!(
                search_items(query, &s)
                    .iter()
                    .any(|it| it.title == title && it.advanced)
            );
        }
        assert!(
            search_items("代理", &s)
                .iter()
                .any(|it| it.title == "设置代理")
        );
        for title in [
            "直播缓冲大小",
            "视频同步",
            "刷新指示器高度",
            "刷新后追加上一批推荐",
        ] {
            let results = search_items(title, &s);
            assert!(results.iter().any(|it| it.title == title && it.advanced));
        }
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn http_protocol_switch_uses_effective_preference_on_first_tap() {
        i_slint_backend_testing::init_no_event_loop();
        let app = AppWindow::new().expect("创建测试窗口");
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("创建测试运行时");
        let store = Rc::new(Store::in_memory());
        let credentials = Arc::new(crate::credentials::CredentialStore::in_memory());
        install(
            &app,
            rt.handle().clone(),
            Arc::new(Session::new(credentials)),
            store.clone(),
        );
        let ui = app.global::<SettingsUi>();
        let key = extra::KEY_HTTP_AUTO;
        let protocol_row = || {
            ui.get_items()
                .iter()
                .enumerate()
                .find(|(_, row)| row.title.as_str() == "允许自动协商 HTTP 协议")
                .expect("找到 HTTP 协议设置")
        };

        for (proxy_port, stored, auto) in [
            (None, None, true),
            (Some(""), None, true),
            (Some("8080"), None, false),
            (Some("8080"), Some(true), true),
            (Some("8080"), Some(false), false),
            (None, Some(false), false),
        ] {
            store.remove_setting(key);
            if let Some(stored) = stored {
                assert!(store.set_setting(key, stored));
            }
            assert!(store.set_setting("enableSystemProxy", proxy_port.is_some()));
            assert!(store.set_setting("systemProxyHost", "127.0.0.1"));
            assert!(store.set_setting("systemProxyPort", proxy_port.unwrap_or_default()));
            ui.invoke_select(8);

            let (index, row) = protocol_row();
            assert_eq!(row.on, auto, "port={proxy_port:?}, stored={stored:?}");
            let text = if auto { "自动协商" } else { "仅 HTTP/1.1" };
            assert!(row.subtitle.contains(text));
            assert_eq!(
                store.settings().stored(key),
                stored.map(SettingValue::Bool).as_ref()
            );

            ui.invoke_item_tap(i32::try_from(index).expect("设置行索引在 i32 范围内"));
            assert_eq!(
                store.settings().stored(key),
                Some(&SettingValue::Bool(!auto))
            );
            assert_eq!(protocol_row().1.on, !auto);
        }

        STATE.set(None);
    }

    #[test]
    fn search_covers_categories_in_baseline_order() {
        let s = Settings::new(bili_domain::settings::HostPlatform::current());
        assert!(search_items("", &s).is_empty());
        // 「空降助手」在其它设置（基线搜索表的第一段）。
        let hits = search_items("空降助手", &s);
        assert!(hits.iter().any(|it| it.title == "空降助手"));
        // 大小写不敏感，命中的每一项标题或副标题里都有关键词。
        let hits = search_items("cdn", &s);
        assert!(!hits.is_empty());
        for it in &hits {
            let sub = match it.kind {
                Kind::Popup { .. } => String::new(),
                _ => it.display_subtitle(&s),
            };
            let text = format!(
                "{}
{sub}",
                it.display_title()
            )
            .to_lowercase();
            assert!(text.contains("cdn"), "{}", it.title);
        }
        // 结果按分类顺序：其它设置的项排在外观设置之前。
        let all = search_items("设置", &s);
        let first_extra = all
            .iter()
            .position(|it| extra::items().iter().any(|x| x.title == it.title));
        let first_style = all
            .iter()
            .position(|it| style::items().iter().any(|x| x.title == it.title));
        if let (Some(e), Some(st)) = (first_extra, first_style) {
            assert!(e < st);
        }
    }

    #[test]
    fn demo_items_point_at_real_settings() {
        for it in demo_items() {
            let keys: Vec<&str> = match it.kind {
                Kind::Normal { .. } => Vec::new(),
                Kind::DualSlider { keys, .. } => keys.to_vec(),
                Kind::Switch { key, .. }
                | Kind::Popup { key, .. }
                | Kind::Select { key, .. }
                | Kind::CustomInt { key, .. }
                | Kind::MultiSelect { key, .. }
                | Kind::OrderedMultiSelect { key, .. }
                | Kind::Slider { key, .. }
                | Kind::RangeSlider { key, .. }
                | Kind::Text { key, .. }
                | Kind::SelectStr { key, .. }
                | Kind::OrderedStr { key, .. }
                | Kind::Input { key, .. } => vec![key],
            };
            for k in keys {
                assert!(spec(k).is_some(), "{k}");
            }
            if matches!(it.kind, Kind::Slider { .. } | Kind::DualSlider { .. }) {
                assert!(slider_spec(&it).is_some(), "{}", it.title);
            }
        }
    }
}
