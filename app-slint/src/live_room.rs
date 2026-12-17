//! 直播间（#566，EPIC #355 模块 9 的第一单）：页面骨架、房间信息与直播播放。
//!
//! 对应基线 `LiveRoomController`（`onInit` / `queryLiveUrl` / `initLiveUrl` /
//! `queryLiveInfoH5` / `changeQn` / 开播计时）与 `LiveRoomPage` 的顶栏菜单。
//! 规则都在 Rust 业务 crate 里，这里只管什么时候取、怎么摆：
//!
//! - **取流**：`bili_api::live::fetch_room_play_info`（WBI 签名，「记录观看」槽位，
//!   同基线 `RustLive.roomPlayInfo`）。能不能播、按偏好选流、起播画质、画质表、
//!   拼地址都在 `bili_core::live_play`（#564）。不能播时弹框（「当前直播间未开播」
//!   /「无法获取播放地址」/ 请求失败的原文），框里「关闭」只关框、「退出」离开
//!   直播间（基线 `_showDialog`）。
//! - **房间信息**：`fetch_room_h5`，失败只提示（基线 `res.toast()`）。
//! - **播放**：全局播放器的直播模式（`crate::player::begin_live` / `play_live`）：
//!   没有进度条、不能拖动、不变速、不续播、不报观看记录。
//! - **画质 / 切换路线**：换画质重新取流（基线 `changeQn`）；切线路不重新取流，
//!   直接按新下标拼地址，并记下协议 / 封装 / 编码名作为以后选流的偏好（基线写
//!   `SettingBoxKey.liveStream`，这里写进同名设置项 [`KEY_STREAM`]）。
//! - **开播时长**：`bili_core::live_message::live_duration_label`，五分钟刷新一次。
//! - **进房上报**：「记录观看」槽位已登录且没暂停观看历史时发一次
//!   `roomEntryAction`（基线 `onInit`），结果不看。
//! - **观看心跳（#1005）**：「记录观看」槽位已登录、在播时按服务端给的间隔发
//!   `x25Kn` E/X，累计粉丝勋章观看时长。何时开始 / 停见 [`trace`]。
//! - **右上菜单**：复制链接、分享直播间（移动端系统分享）、浏览器打开、分享至
//!   消息（#560 还没合，先提示）。链接拼法在 `bili_core::share_link::live`。
//!
//! - **弹幕长连接（#567）**：播放器在播时连（基线 `playerListener` →
//!   `startLiveMsg`），暂停、离开、换房间时关（`closeLiveMsg`）。token 走
//!   `bili_api::live_danmaku::fetch_token`，连接、解包、屏蔽过滤与有界队列都在
//!   `bili_api::live_socket::SocketSession`，这里每 100ms 取一批（同基线
//!   `LiveMessageSession`）；每次连都换一代，过期的回调按代丢弃。聊天区为空时
//!   先取历史弹幕（`fetch_prefetch`）。断线不自动重连（基线同），下次开播再连。
//! - **屏蔽规则**：「记录观看」槽位已登录时，第一次取流成功后取
//!   `fetch_shield_info`，关键词 + 用户下发给连接（基线 `_fetchBlockRules`）。
//!   直播弹幕屏蔽页（#571，[`dm_block`]）离开时把改过的规则直接交回来
//!   （[`update_block_rules`]，基线 `updateBlockRules`）。
//! - **聊天区 / 弹幕层**：事件按 `bili_core::live_message::dispatch` 分派；弹幕进
//!   聊天区（裁剪用 `ChatTrim`），同时交给 `crate::danmaku` 的直播模式上屏；
//!   看过 / 高能观众 / 标题变更更新顶栏。条目菜单：复制弹幕信息、去 TA 的空间、
//!   @TA（带进发弹幕面板，见 [`send`]）、屏蔽发送者、举报选中弹幕。
//!
//! - **醒目留言（#568）**：进房（聊天区为空、长连接第一次连上）时取
//!   `fetch_super_chat`（「记录观看」槽位）接在列表后面，长连接推来的插到最前，
//!   同时进聊天区（常驻样式，显示开始时间）。显示方式、倒计时、到期与全屏浮层
//!   寿命都在 `bili_core::live_message`（#565）：每秒按墙钟重算一次剩余秒数，
//!   到期的标记后 300ms 统一移除（基线 `DebounceStreamState` → `clearSC`）。
//!   聊天区与醒目留言两页切换（基线 `PageView`）；全屏时左下角浮层（基线 `fsSC`）。
//!   卡片菜单：访问发送者空间、复制 SC 信息、保存为图片（#659，`crate::save_card`）、
//!   举报（与举报弹幕共用理由表与对话框，接口 `super_chat_report_request`）。
//!   显示方式进房时按设置读（[`SC_MODE_KEY`]，#618）；浮层开关 / 宽度 / 缩放 /
//!   不透明度也是进房时读（[`FsScPrefs`]，设置页「全屏 SuperChat 设置」#619）。
//!
//! - **发弹幕、直播表情与点赞（#569）**：在 [`send`]。
//! - **贡献榜（#570）**：点顶栏「高能观众(n)」打开，在 [`rank`]。
//! - **弹幕屏蔽页（#571）**：播放器底栏「屏蔽」打开（页号 51），在 [`dm_block`]。
//! - **粉丝勋章（#1006）**：进房自动佩戴、发弹幕面板上的勋章按钮，在 [`medal`]。
//!
//! - **起播画质与 CDN 覆盖**按设置（#617，`bili_core::prefs::live_quality` /
//!   `live_cdn_url`，桌面恒按 Wi-Fi）。
//!
//! - **定时关闭（#648）**：播放器顶栏按钮，与视频共用，见 `player::shutdown`。
//!
//! 没做的（播放器能力，不在设置页）：播放信息、置顶、后台播放、仅播音频；
//! 按视频实际宽高判竖屏（基线订阅播放器的 `size`，这里只看取流响应的
//! `is_portrait`）。
//!
//! 调试（`KK_NAV`）：`live=<房间号>` 打开直播间，`live-menu` 弹出右上菜单，
//! `live-menu-pick=k` 执行第 k 项，`live-routes` 打开切换路线，`live-route=n` 点第
//! n 行，`live-qn=n` 选画质表第 n 项；`live-chat-menu=n` 打开聊天区第 n 条的菜单，
//! `live-chat-pick=k` 点菜单第 k 项，`live-report-pick=n` 选第 n 个举报理由，
//! `live-chat-top` 模拟用户往上翻；`live-sc-demo` 插一条假醒目留言（基线调试版的
//! 「add superchat」，全屏时也上浮层），`live-sc-page=0|1` 切聊天 / 醒目留言页，
//! `live-sc-menu=n` 打开醒目留言页第 n 张卡的菜单，`live-sc-pick=k` 点菜单第 k 项。

pub(crate) mod dm_block;
mod medal;
mod rank;
mod send;
mod superchat;
mod trace;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bili_api::http::TransportConfig;
use bili_api::live_socket::SocketSession;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::live_message::{
    ChatTrim, DanmakuEntryOptions, FullscreenSuperChatContext, LiveMessageAction,
    SuperChatCountdown, SuperChatMode,
};
use bili_core::live_play::{
    self, LivePlayPlan, LiveQualityOption, LiveStreamIndex, LiveUnplayable,
};
use bili_core::{image_url, live_message, share_link};
use bili_domain::error::DomainError;
use bili_domain::live::{LiveMedal, LiveRoomH5, LiveRoomPlayInfo, LiveShieldInfo, LiveStream};
use bili_domain::live_danmaku::{
    LiveBlockRules, LiveDanmakuMessage, LiveDanmakuToken, LiveEvent, LiveSuperChat,
    LiveSuperChatUser,
};
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::Covers;
use crate::reply_text::{self, Span, SpanStyle};
use crate::session::{Session, api};
use crate::slots::SlotList;
use crate::store::Store;
use crate::{
    AppWindow, Danmaku, LiveChatRow, LiveRoom, LiveRouteRow, LiveScCard, Player, QualityItem,
};

/// 页号（`app.slint` 的 `page`）。与在途的其他单错开，留在 50。
pub const LIVE_ROOM_PAGE: i32 = 50;

/// 选流偏好的设置项（基线 `SettingBoxKey.liveStream`：协议 / 封装 / 编码名）。
const KEY_STREAM: &str = bili_domain::settings::keys::LIVE_STREAM;

/// 观看历史暂停的设置项（同 `history.rs`）。
const HISTORY_PAUSE_KEY: &str = bili_domain::settings::keys::HISTORY_PAUSE;

/// 长连接取批的间隔（基线 `LiveMessageSession` 的 `Timer.periodic(100ms)`）。
const POLL_INTERVAL: Duration = Duration::from_millis(100);

/// 自动滚到底的节流（基线 `EasyThrottle.throttle('liveDm', 500ms)`：窗口内的
/// 后续请求直接丢掉，不补发）。
const SCROLL_THROTTLE: Duration = Duration::from_millis(500);

/// 外观设置「显示粉丝勋章」（#622，基线 `GlobalData().showMedal`，默认开）。
/// 每次进房间时读（[`show`]）：每条弹幕都要看，不在那里逐条读设置。
static SHOW_MEDAL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// 「@xx」的颜色（基线深色背景下的 primary / inversePrimary，与本页其他强调色
/// 同一个粉色）。
const REPLY_ARGB: u32 = 0xFFFF_B1C6;

/// `uemote` 非官方表情的边长（物理像素，基线 `162.0 / devicePixelRatio`）。
const UEMOTE_PX: f32 = 162.0;

/// 移动端才有「分享直播间」（基线 `PlatformUtils.isMobile`）。
const SYSTEM_SHARE: bool = cfg!(any(target_os = "android", target_os = "ios"));

/// 醒目留言显示方式的设置项（基线 `Pref.superChatType`，默认「有效时间内
/// 显示」；设置页「播放器设置」#618）。进房时读一次（基线
/// `LiveRoomController` 创建时读），存在 `State::sc_mode`。
const SC_MODE_KEY: &str = "superChatType";

/// 全屏醒目留言浮层的设置（基线 `Pref.enableFullScreenSC` / `fullScreenSCWidth` /
/// `fullScreenSCScale` / `fullScreenSCOpacity`；设置页「全屏 SuperChat 设置」
/// #619，`settings/fs_sc.rs`）。基线在直播间控制器 / 页面创建时读一次。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FsScPrefs {
    pub enabled: bool,
    pub width: f64,
    pub scale: f64,
    pub opacity: f64,
}

impl FsScPrefs {
    pub const ENABLED_KEY: &str = "enableFullScreenSC";
    pub const WIDTH_KEY: &str = "fullScreenSCWidth";
    pub const SCALE_KEY: &str = "fullScreenSCScale";
    pub const OPACITY_KEY: &str = "fullScreenSCOpacity";

    pub fn read(s: &bili_domain::settings::Settings) -> Self {
        Self {
            enabled: s.bool(Self::ENABLED_KEY),
            width: s.double(Self::WIDTH_KEY),
            scale: s.double(Self::SCALE_KEY),
            opacity: s.double(Self::OPACITY_KEY),
        }
    }
}

/// 醒目留言倒计时的步长（基线 `SuperChatCard` 的 `Timer.periodic(1s)`）。
const SC_TICK: Duration = Duration::from_secs(1);

/// 到期的醒目留言攒一下再统一移除（基线 `SuperChatPanel` 的 300ms 防抖 → `clearSC`）。
const SC_CLEAR_DEBOUNCE: Duration = Duration::from_millis(300);

/// 聊天区相邻两条的间距（基线 `separatorBuilder` 的 8），同 `live_room.slint`。
const CHAT_GAP: f32 = 8.;

/// 醒目留言页相邻两张卡片的间距（基线 `SuperChatPanel` 的 8）。
const SC_GAP: f32 = 8.;

/// 没量过的弹幕先按多高占位，逻辑像素（一行弹幕约这么高）。
const CHAT_ESTIMATE: f32 = 30.;

/// 没量过的醒目留言卡片先按多高占位，逻辑像素（两行正文的一张约这么高）。
const SC_ESTIMATE: f32 = 110.;

/// 聊天区与醒目留言页可见区上下各多摆多远，逻辑像素。
const CHAT_OVERSCAN: f32 = 240.;

/// 聊天区的一条：弹幕，或夹在里面的醒目留言（基线 `messages` 是 `List<dynamic>`）。
#[derive(Clone)]
enum ChatItem {
    Danmaku(LiveDanmakuMessage),
    SuperChat(LiveSuperChat),
}

/// 醒目留言页的一张卡（基线 `LiveSuperChatState`）。
struct ScEntry {
    data: LiveSuperChat,
    /// 到期了、等防抖后移除（基线 `expired`）。
    expired: bool,
}

/// 举报框举报的是什么。
#[derive(Clone)]
enum ReportTarget {
    Danmaku(LiveDanmakuMessage),
    SuperChat(LiveSuperChat),
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    store: std::rc::Rc<Store>,
    /// 醒目留言显示方式（进房时读设置，见 [`SC_MODE_KEY`]）。
    sc_mode: SuperChatMode,
    /// 全屏醒目留言浮层开关（进房时读，见 [`FsScPrefs`]）。
    fs_sc_enabled: bool,

    /// 打开时用的房间号（返回栈按它认）；0 = 没打开。
    opened: i64,
    /// 当前房间号：取流后换成服务端给的真实房间号（短号 → 长号，基线同）。
    room_id: i64,
    /// 换房间、离开时作废在途的请求。
    generation: u64,
    /// 取流请求的序号：只认最后一次（连点刷新 / 换画质）。
    play_request: u64,
    /// 页面在前台（离开时停播，返回时重新取流）。
    active: bool,
    h5: Option<LiveRoomH5>,
    streams: Vec<LiveStream>,
    index: LiveStreamIndex,
    /// 当前画质：服务端实际给的，或用户在菜单里选的（基线 `currentQn`）。
    current_qn: Option<i64>,
    qualities: Vec<LiveQualityOption>,
    live_time: Option<i64>,
    timer: Option<slint::Timer>,
    /// 「切换路线」每行对应的下标；不是线路的行为 `None`。
    route_index: Vec<Option<LiveStreamIndex>>,

    /// 主播 uid（取流响应的 `uid`，基线 `ruid`）：聊天区的「主播」标。
    ruid: Option<i64>,
    /// 这个房间取流成功过（基线 `isLoaded`）：屏蔽规则只在第一次成功时取。
    loaded: bool,
    /// 打开房间时主账号的 mid（基线 `onInit` 里定下的 `isLogin` / `mid`）。
    self_mid: Option<i64>,
    /// 播放器最近一次报的播 / 停（不论页面在不在前台）。
    playing: bool,

    // ---- 观看心跳（#1005） ----
    trace: Option<trace::Running>,
    /// 这个房间的心跳 uuid，打开房间时生成（上游每个直播间一份）。
    trace_uuid: String,

    // ---- 弹幕长连接（#567） ----
    /// 长连接在用（基线 `LiveMessageSession.active`）。
    msg_active: bool,
    /// 每连一次加一；token、历史弹幕、取批的回调按它认自己是不是过期的。
    msg_generation: u64,
    socket: Option<SocketSession>,
    poll_timer: Option<slint::Timer>,
    rules: LiveBlockRules,

    // ---- 聊天区 ----
    /// 与 `chat` 的行一一对应；裁掉的不留（`trim.trimmed()` 记着裁掉了多少）。
    messages: std::collections::VecDeque<ChatItem>,
    /// 只摆可见区附近的几条（#938）；弹幕与醒目留言卡片分两池。
    chat: Rc<SlotList<LiveChatRow>>,
    trim: ChatTrim,
    /// 基线 `autoScroll`：菜单开着时临时关掉。
    auto_scroll: bool,
    /// 基线 `disableAutoScroll`：用户往上翻了。
    scroll_paused: bool,
    last_scroll: Option<Instant>,
    /// 菜单开着的那条；关菜单时要不要恢复自动滚动。
    menu: Option<LiveDanmakuMessage>,
    menu_restore_scroll: bool,
    /// 举报框：举报的那条与选中的理由码。
    report: Option<(ReportTarget, Option<i64>)>,
    /// 聊天区表情与醒目留言卡片上的图（头像、头像框、背景），按地址缓存。
    emote_images: HashMap<String, Image>,
    emote_pending: HashSet<String>,

    // ---- 醒目留言（#568） ----
    /// 与 `sc_model` 一一对应，新的在最前。
    sc_list: Vec<ScEntry>,
    /// 只摆可见区附近的几张（#938）。
    sc_model: Rc<SlotList<LiveScCard>>,
    /// 全屏浮层上那条与它的展示到期时刻（基线 `fsSC` 的 `displayEndTime`）。
    fs_sc: Option<(LiveSuperChat, i64)>,
    sc_timer: Option<slint::Timer>,
    /// 已排了一次到期移除，别重复排。
    sc_clear_pending: bool,
    /// 菜单开着的那张卡（基线开菜单时停住那张卡的倒计时）。
    sc_menu: Option<LiveSuperChat>,
    /// 调试插入的假留言计数。
    sc_demo_seq: i64,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|cell| {
        let mut guard = cell.try_borrow_mut().ok()?;
        guard.as_mut().map(f)
    })
}

fn window() -> Option<AppWindow> {
    with_state(|s| s.window.upgrade()).flatten()
}

fn toast(text: &str) {
    if let Some(app) = window() {
        crate::toast::show(&app, text, false);
    }
}

pub fn install(
    app: &AppWindow,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    store: std::rc::Rc<Store>,
) {
    let ui = app.global::<LiveRoom>();
    ui.set_share_system(SYSTEM_SHARE);
    ui.on_open_anchor(open_anchor);
    ui.on_menu(menu);
    ui.on_dialog_close(close_dialog);
    ui.on_dialog_exit(|| {
        // 基线 `Get..back()..back()`：先关框，再离开直播间。
        close_dialog();
        crate::nav::back();
    });
    ui.on_pick_route(|i| pick_route(usize::try_from(i).unwrap_or(usize::MAX)));
    ui.on_close_routes(close_routes);
    ui.on_chat_link(|i, link| chat_link(usize::try_from(i).unwrap_or(usize::MAX), &link));
    ui.on_chat_scrolled(chat_scrolled);
    ui.on_chat_jump_bottom(jump_to_bottom);
    ui.on_chat_menu_pick(chat_menu_pick);
    ui.on_chat_menu_close(close_chat_menu);
    ui.on_report_select(|i| report_select(usize::try_from(i).unwrap_or(usize::MAX)));
    ui.on_report_send(report_send);
    ui.on_report_cancel(close_report);
    ui.on_sc_open_menu(|source, i| open_sc_menu(source, usize::try_from(i).unwrap_or(usize::MAX)));
    ui.on_sc_menu_pick(sc_menu_pick);
    ui.on_sc_menu_close(close_sc_menu);
    ui.on_sc_close_overlay(close_fs_sc);
    let weak = app.as_weak();
    let chat = Rc::new(SlotList::new(
        virtual_list::Config {
            spacing: CHAT_GAP,
            ..virtual_list::Config::measured(CHAT_ESTIMATE, CHAT_OVERSCAN)
        },
        2,
        |row: &LiveChatRow| usize::from(row.sc),
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<LiveRoom>().set_chat_extent(extent);
            }
        },
    ));
    ui.set_chat_bubble_slots(chat.rows(0));
    ui.set_chat_bubble_spots(chat.spots(0));
    ui.set_chat_card_slots(chat.rows(1));
    ui.set_chat_card_spots(chat.spots(1));
    let weak = app.as_weak();
    let sc_model = Rc::new(SlotList::new(
        virtual_list::Config {
            spacing: SC_GAP,
            ..virtual_list::Config::measured(SC_ESTIMATE, CHAT_OVERSCAN)
        },
        1,
        |_: &LiveScCard| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<LiveRoom>().set_sc_extent(extent);
            }
        },
    ));
    ui.set_sc_slots(sc_model.rows(0));
    ui.set_sc_spots(sc_model.spots(0));
    // 这几个不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    let list = chat.clone();
    ui.on_chat_arrange(move |view, fresh| list.arrange(&view, fresh));
    let list = chat.clone();
    ui.on_chat_sized(move |sized, fresh| list.sized(&sized, fresh));
    let list = sc_model.clone();
    ui.on_sc_arrange(move |view, fresh| list.arrange(&view, fresh));
    let list = sc_model.clone();
    ui.on_sc_sized(move |sized, fresh| list.sized(&sized, fresh));
    let reasons: Vec<SharedString> = bili_domain::live::live_report_reasons()
        .into_iter()
        .map(|r| r.label.into())
        .collect();
    ui.set_report_reasons(ModelRc::new(VecModel::from(reasons)));
    send::install(app);
    medal::install(app);
    rank::install(app);
    dm_block::install(app);
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        store,
        sc_mode: SuperChatMode::default(),
        fs_sc_enabled: true,
        opened: 0,
        room_id: 0,
        generation: 0,
        play_request: 0,
        active: false,
        h5: None,
        streams: Vec::new(),
        index: LiveStreamIndex::default(),
        current_qn: None,
        qualities: Vec::new(),
        live_time: None,
        timer: None,
        route_index: Vec::new(),
        ruid: None,
        loaded: false,
        self_mid: None,
        playing: false,
        trace: None,
        trace_uuid: String::new(),
        msg_active: false,
        msg_generation: 0,
        socket: None,
        poll_timer: None,
        rules: LiveBlockRules::default(),
        messages: std::collections::VecDeque::new(),
        chat,
        trim: ChatTrim::new(),
        auto_scroll: true,
        scroll_paused: false,
        last_scroll: None,
        menu: None,
        menu_restore_scroll: false,
        report: None,
        emote_images: HashMap::new(),
        emote_pending: HashSet::new(),
        sc_list: Vec::new(),
        sc_model,
        fs_sc: None,
        sc_timer: None,
        sc_clear_pending: false,
        sc_menu: None,
        sc_demo_seq: 0,
    }));
}

// ─────────────────────────── 打开、返回与离开 ───────────────────────────

/// 打开直播间（基线 `PageUtils.toLiveRoom`）。房间号不是正数时不响应（基线
/// `roomId == null` 时直接返回）。各处入口随后单独一单接入。
pub fn open_live_room(room_id: i64) {
    if room_id <= 0 {
        return;
    }
    crate::nav::open_live_room(room_id);
    show(room_id);
}

/// 返回栈回到这个直播间：还是同一个房间就保留房间信息、重新取流开播；否则
/// 整个重来。
pub fn restore(room_id: i64) {
    let same = with_state(|s| s.opened == room_id && s.h5.is_some()).unwrap_or(false);
    if same {
        with_state(|s| {
            s.active = true;
            s.generation += 1;
            start_timer(s);
            start_sc_timer(s);
        });
        query_url();
    } else {
        show(room_id);
    }
}

/// 离开直播间（压了别的页、或返回出去）：停播、停计时、作废在途请求。
pub fn leave() {
    let was_active = with_state(|s| {
        let was = s.active;
        s.active = false;
        s.generation += 1;
        s.timer = None;
        close_msg(s);
        s.menu = None;
        s.menu_restore_scroll = false;
        s.auto_scroll = true;
        s.report = None;
        // 醒目留言列表留着（同聊天区，回来接着显示）；浮层与菜单收掉。
        s.sc_timer = None;
        s.sc_menu = None;
        s.fs_sc = None;
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<LiveRoom>();
            ui.set_dialog(SharedString::new());
            ui.set_routes_open(false);
            ui.set_chat_menu_open(false);
            ui.set_report_open(false);
            ui.set_sc_menu_open(false);
            ui.set_fs_sc_open(false);
        }
        was
    })
    .unwrap_or(false);
    send::leave();
    rank::close();
    if was_active {
        crate::player::stop();
        crate::player::reset_brightness();
    }
    // 不看 `was_active`：压页时留着的心跳，要在之后某次切页（回首页、清栈）时收掉。
    trace::stop_unless_stacked();
}

/// 换成房间 `room_id`：清空、取流、取房间信息、进房上报（基线 `onInit`）。
fn show(room_id: i64) {
    let job = with_state(|s| {
        s.opened = room_id;
        s.room_id = room_id;
        let settings = s.store.settings();
        s.sc_mode = SuperChatMode::from_index(settings.int(SC_MODE_KEY));
        let fs = FsScPrefs::read(&settings);
        s.fs_sc_enabled = fs.enabled;
        SHOW_MEDAL.store(
            settings.bool("showMedal"),
            std::sync::atomic::Ordering::Relaxed,
        );
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<LiveRoom>();
            #[allow(clippy::cast_possible_truncation)] // 界面尺寸与比例
            {
                ui.set_fs_sc_width(fs.width as f32);
                ui.set_fs_sc_scale(fs.scale as f32);
                ui.set_fs_sc_opacity(fs.opacity as f32);
            }
        }
        s.generation += 1;
        s.active = true;
        s.h5 = None;
        s.streams.clear();
        s.index = LiveStreamIndex::default();
        s.current_qn = None;
        s.qualities.clear();
        s.live_time = None;
        s.timer = None;
        s.route_index.clear();
        s.ruid = None;
        s.loaded = false;
        s.self_mid = s.session.main_account().and_then(|a| a.mid());
        // 换房间：旧房间的心跳停掉，新房间另起一个 uuid。
        trace::stop(s);
        s.trace_uuid = trace::new_uuid();
        close_msg(s);
        s.rules = LiveBlockRules::default();
        s.messages.clear();
        s.chat.clear();
        s.trim.reset();
        s.auto_scroll = true;
        s.scroll_paused = false;
        s.last_scroll = None;
        s.menu = None;
        s.menu_restore_scroll = false;
        s.report = None;
        s.sc_list.clear();
        s.sc_model.clear();
        publish_sc_count(s);
        s.fs_sc = None;
        s.sc_menu = None;
        s.sc_clear_pending = false;
        start_sc_timer(s);
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<LiveRoom>();
            ui.set_show_sc(s.sc_mode.shows());
            ui.set_sc_page(false);
            ui.set_sc_menu_open(false);
            ui.set_fs_sc_open(false);
            ui.set_chat_paused(false);
            ui.set_chat_menu_open(false);
            ui.set_report_open(false);
            ui.set_has_info(false);
            ui.set_anchor_name(SharedString::new());
            ui.set_anchor_face(Image::default());
            ui.set_online(SharedString::new());
            ui.set_watched(SharedString::new());
            ui.set_live_time(SharedString::new());
            ui.set_background(Image::default());
            ui.set_room_portrait(false);
            ui.set_dialog(SharedString::new());
            ui.set_routes_open(false);
            ui.set_routes_scroll_y(0.0);
            app.global::<Player>().set_title(SharedString::new());
        }
        let paused = s.store.settings().bool(HISTORY_PAUSE_KEY);
        (s.generation, s.rt.clone(), s.session.clone(), paused)
    });
    let Some((generation, rt, session, paused)) = job else {
        return;
    };
    send::reset();
    medal::reset();
    rank::close();
    query_url();
    query_h5(generation, &rt, session.clone(), room_id);
    room_entry(&rt, &session, room_id, paused);
}

// ─────────────────────────── 取流 ───────────────────────────

/// 取流并开播（基线 `queryLiveUrl`）。刷新、换画质、重试都走这里。
pub fn refresh() {
    query_url();
}

fn query_url() {
    let job = with_state(|s| {
        if !s.active || s.room_id <= 0 {
            return None;
        }
        s.play_request += 1;
        // 桌面端基线在构造时就用 `Pref.liveQuality` 填好当前画质，等于恒按
        // Wi-Fi（#617 起按设置）。
        let settings = s.store.settings();
        let qn = live_play::request_quality(
            s.current_qn,
            true,
            bili_core::prefs::live_quality(&settings, false),
            bili_core::prefs::live_quality(&settings, true),
        );
        Some((
            s.generation,
            s.play_request,
            s.rt.clone(),
            s.session.clone(),
            s.room_id,
            qn,
        ))
    })
    .flatten();
    let Some((generation, request, rt, session, room_id, qn)) = job else {
        return;
    };
    crate::player::begin_live();
    show_title();
    rt.spawn(async move {
        let result = fetch_play_info(&session, room_id, qn).await;
        if result.is_err() {
            // 签名被拒时多半是跨天换了 key，下一次重新取（同播放器）。
            session.invalidate();
        }
        let _ = slint::invoke_from_event_loop(move || on_play_info(generation, request, result));
    });
}

async fn fetch_play_info(
    session: &Session,
    room_id: i64,
    qn: i64,
) -> Result<LiveRoomPlayInfo, String> {
    let anon = session.get().await;
    let Some(key) = &anon.mixin_key else {
        return Err("WBI 签名密钥获取失败".to_owned());
    };
    let mut ctx = session.context(&anon, api::LIVE_ROOM_PLAY_INFO);
    bili_api::defaults::LIVE_BASE_URL.clone_into(&mut ctx.base_url);
    let transport = ReqwestTransport::new(TransportConfig::default());
    let wts = chrono::Local::now().timestamp();
    // 「仅播放音频」随后迁移，先恒为假。
    bili_api::live::fetch_room_play_info(&transport, &ctx, room_id, Some(qn), false, key, wts)
        .await
        .map_err(|e: DomainError| {
            crate::login::note_error_code(e.code());
            e.detail().to_owned()
        })
}

fn on_play_info(generation: u64, request: u64, result: Result<LiveRoomPlayInfo, String>) {
    let outcome = with_state(|s| {
        if s.generation != generation || s.play_request != request {
            return None;
        }
        let info = match result {
            Ok(info) => info,
            Err(e) => return Some(Err(e)),
        };
        let settings = s.store.settings();
        let pref = bili_core::prefs::live_stream_pref(&settings);
        // CDN 覆盖（基线 `Pref.liveCdnUrl`，#617 起按设置）。
        let cdn = bili_core::prefs::live_cdn_url(&settings);
        let plan = match live_play::plan_live_play(&info, pref.as_ref(), s.index, cdn.as_deref()) {
            Ok(plan) => plan,
            Err(e) => return Some(Err(unplayable_text(e).to_owned())),
        };
        if let Some(id) = info.room_id {
            s.room_id = id;
        }
        s.ruid = info.uid;
        s.live_time = info.live_time;
        start_timer(s);
        s.streams = info.streams;
        if let Some(app) = s.window.upgrade() {
            app.global::<LiveRoom>()
                .set_room_portrait(info.is_portrait.unwrap_or(false));
        }
        // 基线 `if (!isLoaded.value && Accounts.heartbeat.isLogin) _fetchBlockRules()`。
        let first = !s.loaded;
        s.loaded = true;
        Some(Ok((apply_plan(s, plan), first)))
    })
    .flatten();
    match outcome {
        Some(Ok((url, first))) => {
            crate::player::play_live(url);
            if first {
                fetch_block_rules();
                // 自己在这个主播下的勋章与自动佩戴（#1006），要主播 uid，所以也等取流。
                medal::on_room_loaded();
            }
        }
        Some(Err(text)) => {
            // 基线不能播时播放器不出现（`isLoaded` 为假），只弹框。
            crate::player::stop();
            if let Some(app) = window() {
                app.global::<LiveRoom>().set_dialog(text.into());
            }
        }
        None => {}
    }
}

/// 弹框标题（基线 `_showDialog` 的文案）。
fn unplayable_text(e: LiveUnplayable) -> &'static str {
    match e {
        LiveUnplayable::NotLive => "当前直播间未开播",
        LiveUnplayable::NoStream => "无法获取播放地址",
    }
}

/// 记下选中的流并把画质表摆到播放器上（基线 `initLiveUrl`），返回播放地址。
fn apply_plan(s: &mut State, plan: LivePlayPlan) -> String {
    s.index = plan.index;
    // 以服务端返回的码率为准。
    s.current_qn = Some(plan.current.code);
    s.qualities = plan.qualities;
    if let Some(app) = s.window.upgrade() {
        let p = app.global::<Player>();
        let items: Vec<QualityItem> = s
            .qualities
            .iter()
            .map(|q| QualityItem {
                label: q.label.clone().into(),
                available: true,
                // 直播档位都能选，不标会员。
                vip: false,
            })
            .collect();
        let index = s
            .qualities
            .iter()
            .position(|q| q.code == plan.current.code)
            .and_then(|i| i32::try_from(i).ok())
            .unwrap_or(-1);
        p.set_qualities(ModelRc::new(VecModel::from(items)));
        p.set_quality_index(index);
        p.set_live_quality(plan.current.label.clone().into());
    }
    plan.url
}

/// 画质菜单选了第 `i` 项（基线 `changeQn`：同一档不动，否则重新取流）。
pub fn select_quality(i: usize) {
    let changed = with_state(|s| {
        let code = s.qualities.get(i)?.code;
        if s.current_qn == Some(code) {
            return None;
        }
        s.current_qn = Some(code);
        Some(())
    })
    .flatten();
    if changed.is_some() {
        query_url();
    }
}

// ─────────────────────────── 切换路线 ───────────────────────────

/// 打开「切换路线」（基线 `_showLiveStreamDialog`）。还没取到流时不开。
pub fn show_routes() {
    with_state(|s| {
        if s.streams.is_empty() {
            return;
        }
        let (rows, index) = route_rows(&s.streams, s.index);
        s.route_index = index;
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<LiveRoom>();
            ui.set_routes(ModelRc::new(VecModel::from(rows)));
            ui.set_routes_open(true);
        }
    });
}

fn close_routes() {
    if let Some(app) = window() {
        app.global::<LiveRoom>().set_routes_open(false);
    }
}

/// 线路树摊平成行：每层缩进一级，线路行带上它的下标。
fn route_rows(
    streams: &[LiveStream],
    current: LiveStreamIndex,
) -> (Vec<LiveRouteRow>, Vec<Option<LiveStreamIndex>>) {
    let mut rows = Vec::new();
    let mut index = Vec::new();
    let mut push = |label: String, depth: i32, selected: bool, at: Option<LiveStreamIndex>| {
        rows.push(LiveRouteRow {
            label: label.into(),
            depth,
            selected,
        });
        index.push(at);
    };
    for (si, s) in live_play::live_route_tree(streams, current)
        .into_iter()
        .enumerate()
    {
        push(s.label, 0, s.selected, None);
        for (fi, f) in s.formats.into_iter().enumerate() {
            push(f.label, 1, f.selected, None);
            for (ci, c) in f.codecs.into_iter().enumerate() {
                push(c.label, 2, c.selected, None);
                for (ui, u) in c.urls.into_iter().enumerate() {
                    let at = LiveStreamIndex {
                        stream: si,
                        format: fi,
                        codec: ci,
                        url: ui,
                    };
                    push(u.label, 3, u.selected, Some(at));
                }
            }
        }
    }
    (rows, index)
}

/// 点了一条线路：不重新取流，按新下标拼地址开播，并记下偏好（基线
/// `initLiveUrl(...)` + 写 `liveStream`）。名字缺失时只切线路、不存偏好。
fn pick_route(row: usize) {
    let url = with_state(|s| {
        let at = (*s.route_index.get(row)?)?;
        if at == s.index {
            return None;
        }
        if let Some(pref) = live_play::route_pref(&s.streams, at) {
            s.store.set_setting(KEY_STREAM, pref.to_parts().to_vec());
        }
        let plan = live_play::live_play_plan(&s.streams, at, None)?;
        if let Some(app) = s.window.upgrade() {
            app.global::<LiveRoom>().set_routes_open(false);
        }
        Some(apply_plan(s, plan))
    })
    .flatten();
    if let Some(url) = url {
        crate::player::play_live(url);
    }
}

// ─────────────────────────── 房间信息 ───────────────────────────

fn query_h5(generation: u64, rt: &Handle, session: Arc<Session>, room_id: i64) {
    rt.spawn(async move {
        let anon = session.get().await;
        let mut ctx = session.context(&anon, api::LIVE_ROOM_H5);
        bili_api::defaults::LIVE_BASE_URL.clone_into(&mut ctx.base_url);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result = bili_api::live::fetch_room_h5(&transport, &ctx, room_id).await;
        let _ = slint::invoke_from_event_loop(move || on_h5(generation, result));
    });
}

fn on_h5(generation: u64, result: Result<LiveRoomH5, DomainError>) {
    let room = match result {
        Ok(room) => room,
        Err(e) => {
            if with_state(|s| s.generation == generation).unwrap_or(false) {
                toast(e.detail());
            }
            return;
        }
    };
    let images = with_state(|s| {
        if s.generation != generation {
            return None;
        }
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<LiveRoom>();
            ui.set_has_info(true);
            ui.set_anchor_name(room.anchor_name.clone().unwrap_or_default().into());
            ui.set_watched(room.watched_text.clone().unwrap_or_default().into());
        }
        let face = room
            .anchor_face
            .as_deref()
            .filter(|f| !f.is_empty())
            .map(|f| image_url::thumbnail(f, image_url::DEFAULT_QUALITY));
        let background = room
            .app_background
            .as_deref()
            .filter(|f| !f.is_empty())
            .map(|f| image_url::thumbnail(f, image_url::DEFAULT_QUALITY));
        s.h5 = Some(room);
        // H5 晚于开播回来时，分区这时才凑齐。
        trace::maybe_start(s);
        Some((face, background, s.covers.clone(), s.rt.clone()))
    })
    .flatten();
    show_title();
    let Some((face, background, covers, rt)) = images else {
        return;
    };
    for (url, is_face) in [(face, true), (background, false)] {
        let Some(url) = url else { continue };
        let covers = covers.clone();
        rt.spawn(async move {
            let px = covers.load(&url).await;
            let _ = slint::invoke_from_event_loop(move || {
                let Some(px) = px else { return };
                if !with_state(|s| s.generation == generation).unwrap_or(false) {
                    return;
                }
                if let Some(app) = window() {
                    let ui = app.global::<LiveRoom>();
                    if is_face {
                        ui.set_anchor_face(Image::from_rgba8(px));
                    } else {
                        ui.set_background(Image::from_rgba8(px));
                    }
                }
            });
        });
    }
}

/// 播放器顶栏的标题（基线 `LiveHeaderControl(title: roomInfoH5?.title)`）。
fn show_title() {
    with_state(|s| {
        let title =
            s.h5.as_ref()
                .and_then(|h| h.title.clone())
                .unwrap_or_default();
        if let Some(app) = s.window.upgrade() {
            app.global::<Player>().set_title(title.into());
        }
    });
}

/// 点主播头像 / 名字进空间（基线 `/member?mid=${roomInfoH5.uid}`）。
fn open_anchor() {
    let mid = with_state(|s| s.h5.as_ref().and_then(|h| h.uid)).flatten();
    if let Some(mid) = mid {
        crate::nav::open_space(mid);
    }
}

// ─────────────────────────── 开播时长 ───────────────────────────

/// 有开播时刻时立刻刷一次文案，之后每五分钟刷一次（基线 `startLiveTimer`）。
fn start_timer(s: &mut State) {
    show_live_time(s);
    if s.live_time.is_none() || s.timer.is_some() {
        return;
    }
    let timer = slint::Timer::default();
    timer.start(
        slint::TimerMode::Repeated,
        std::time::Duration::from_secs(live_message::LIVE_TIME_REFRESH_SECS),
        || {
            with_state(show_live_time);
        },
    );
    s.timer = Some(timer);
}

fn show_live_time(s: &mut State) {
    let now_ms = chrono::Local::now().timestamp_millis();
    let text = live_message::live_duration_label(s.live_time, now_ms).unwrap_or_default();
    if let Some(app) = s.window.upgrade() {
        app.global::<LiveRoom>().set_live_time(text.into());
    }
}

// ─────────────────────────── 进房上报 ───────────────────────────

/// 基线 `if (Accounts.heartbeat.isLogin && !Pref.historyPause)
/// RustVideoWrite.roomEntryAction(roomId)`：静默上报，结果不看。
fn room_entry(rt: &Handle, session: &Session, room_id: i64, history_paused: bool) {
    if history_paused {
        return;
    }
    let Some(mut ctx) = session
        .account_for(api::ROOM_ENTRY_ACTION)
        .as_ref()
        .and_then(bili_api::account_request::web_context)
    else {
        return;
    };
    bili_api::defaults::LIVE_BASE_URL.clone_into(&mut ctx.base_url);
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let prepared = bili_api::video_write::room_entry_action_request(room_id);
        if let Err(e) = bili_api::video_write::send_write(&transport, &ctx, &prepared).await {
            eprintln!("[live] 进房上报失败：{}", e.detail());
        }
    });
}

// ─────────────────────────── 弹幕长连接（#567） ───────────────────────────

/// 播放器播 / 停（基线 `playerListener`）：在播就连长连接、弹幕层走时钟；
/// 暂停、断流就关长连接、弹幕停住。
pub fn on_player_state(playing: bool) {
    let active = with_state(|s| {
        s.playing = playing;
        s.active
    });
    if !active.unwrap_or(false) {
        return;
    }
    crate::danmaku::live_set_playing(playing);
    // 观看心跳跟着播 / 停走（上游 `playerListener` → `startService` / `stopService`）。
    with_state(|s| {
        if playing {
            trace::maybe_start(s);
        } else {
            trace::stop(s);
        }
    });
    if playing {
        start_msg();
    } else {
        with_state(close_msg);
    }
}

/// 基线 `startLiveMsg`：已经连着就不动；聊天区为空时先取历史弹幕。
fn start_msg() {
    let job = with_state(|s| {
        if !s.active || s.msg_active || s.room_id <= 0 {
            return None;
        }
        close_msg(s);
        s.msg_active = true;
        s.msg_generation += 1;
        let empty = s.messages.is_empty() && s.trim.trimmed() == 0;
        Some((
            s.msg_generation,
            s.rt.clone(),
            s.session.clone(),
            s.room_id,
            empty,
            s.sc_mode.shows(),
        ))
    })
    .flatten();
    let Some((generation, rt, session, room_id, empty, show_sc)) = job else {
        return;
    };
    let token_session = session.clone();
    rt.spawn(async move {
        let result = fetch_token(&token_session, room_id).await;
        let _ = slint::invoke_from_event_loop(move || on_token(generation, room_id, result));
    });
    if empty && show_sc {
        // 基线 `getSuperChatMsg`：与历史弹幕一起，只在聊天区为空时取。
        let session = session.clone();
        rt.spawn(async move {
            let anon = session.get().await;
            let mut ctx = session.context(&anon, api::LIVE_SC_LIST);
            bili_api::defaults::LIVE_BASE_URL.clone_into(&mut ctx.base_url);
            let transport = ReqwestTransport::new(TransportConfig::default());
            let result = bili_api::live_danmaku::fetch_super_chat(&transport, &ctx, room_id).await;
            let _ = slint::invoke_from_event_loop(move || on_sc_list(generation, result));
        });
    }
    if empty {
        rt.spawn(async move {
            let anon = session.get().await;
            let mut ctx = session.context(&anon, api::LIVE_DM_PREFETCH);
            bili_api::defaults::LIVE_BASE_URL.clone_into(&mut ctx.base_url);
            let transport = ReqwestTransport::new(TransportConfig::default());
            let result = bili_api::live_danmaku::fetch_prefetch(
                &transport,
                &ctx,
                room_id,
                bili_api::defaults::PC_USER_AGENT,
            )
            .await;
            let _ = slint::invoke_from_event_loop(move || on_prefetch(generation, result));
        });
    }
}

async fn fetch_token(session: &Session, room_id: i64) -> Result<LiveDanmakuToken, String> {
    let anon = session.get().await;
    let Some(key) = &anon.mixin_key else {
        return Err("WBI 密钥获取失败，请稍后重试".to_owned());
    };
    let mut ctx = session.context(&anon, api::LIVE_DM_TOKEN);
    bili_api::defaults::LIVE_BASE_URL.clone_into(&mut ctx.base_url);
    let transport = ReqwestTransport::new(TransportConfig::default());
    let wts = chrono::Local::now().timestamp();
    bili_api::live_danmaku::fetch_token(&transport, &ctx, room_id, key, wts)
        .await
        .map_err(|e| e.detail().to_owned())
}

fn owns_msg(s: &State, generation: u64) -> bool {
    s.msg_active && s.msg_generation == generation
}

fn on_token(generation: u64, room_id: i64, result: Result<LiveDanmakuToken, String>) {
    let failed = with_state(|s| {
        if !owns_msg(s, generation) {
            return None;
        }
        let token = match result {
            Ok(token) => token,
            Err(e) => {
                close_msg(s);
                return Some(e);
            }
        };
        // 基线 `uid: Accounts.heartbeat.mid`（未登录为 0）。
        let uid = s
            .session
            .account_for(api::LIVE_DM_TOKEN)
            .and_then(|a| a.mid())
            .unwrap_or(0);
        // `SocketSession::start` 要在 tokio 运行时里起任务。
        let socket = {
            let _guard = s.rt.enter();
            SocketSession::start(
                token.servers,
                room_id,
                uid,
                token.token,
                TransportConfig::default(),
            )
        };
        socket.set_rules(s.rules.clone());
        s.socket = Some(socket);
        let timer = slint::Timer::default();
        timer.start(slint::TimerMode::Repeated, POLL_INTERVAL, poll_msg);
        s.poll_timer = Some(timer);
        None
    })
    .flatten();
    if let Some(e) = failed {
        toast(&e);
    }
}

fn on_prefetch(generation: u64, result: Result<Vec<LiveDanmakuMessage>, DomainError>) {
    let list = match result {
        Ok(list) => list,
        Err(e) => {
            // 基线只在调试版上报。
            eprintln!("[live] 取历史弹幕失败：{}", e.detail());
            return;
        }
    };
    with_state(|s| {
        if !owns_msg(s, generation) {
            return;
        }
        // 基线 `messages.addAll`：按屏蔽规则滤掉，不经裁剪，加完滚到底。
        let scale = scale_factor(s);
        for msg in list {
            if s.rules.is_blocked(&msg.text, msg.mid) {
                continue;
            }
            let item = ChatItem::Danmaku(msg);
            let row = chat_row(s, &item, scale);
            s.chat.push(row);
            s.messages.push_back(item);
        }
        request_scroll(s);
    });
}

/// 进房取到的醒目留言（基线 `superChatMsg.addAll`：接在已有的后面，失败不提示）。
fn on_sc_list(generation: u64, result: Result<Vec<LiveSuperChat>, DomainError>) {
    let list = match result {
        Ok(list) => list,
        Err(e) => {
            eprintln!("[live] 取醒目留言失败：{}", e.detail());
            return;
        }
    };
    with_state(|s| {
        if !owns_msg(s, generation) {
            return;
        }
        let now = chrono::Local::now().timestamp();
        let offset = utc_offset();
        for sc in list {
            let countdown = super_chat_countdown(s.sc_mode, sc.end_time, now);
            let card = sc_card(s, &sc, countdown, offset);
            s.sc_model.push(card);
            s.sc_list.push(ScEntry {
                data: sc,
                expired: false,
            });
        }
        publish_sc_count(s);
    });
}

/// 取一批事件并处理（基线 `_poll` → `onBatch` → `_danmakuListener`）。
fn poll_msg() {
    let failed = with_state(|s| {
        let batch = s.socket.as_ref()?.poll();
        if std::env::var("KK_PLAYER_LOG").is_ok_and(|v| v == "1")
            && (batch.dropped > 0 || !batch.events.is_empty())
        {
            println!(
                "[live] 长连接一批 {} 条，队列丢弃 {} 条，聊天区 {} 条",
                batch.events.len(),
                batch.dropped,
                s.messages.len()
            );
        }
        let now = chrono::Local::now().timestamp();
        for event in &batch.events {
            on_event(s, event, now);
        }
        if let Some(e) = batch.error {
            close_msg(s);
            // 基线 `kind != 'cancelled'` 才提示。
            return (!e.kind().is_cancellation()).then(|| e.detail().to_owned());
        }
        if batch.ended {
            close_msg(s);
        }
        None
    })
    .flatten();
    if let Some(e) = failed {
        toast(&e);
    }
}

fn on_event(s: &mut State, event: &LiveEvent, now_secs: i64) {
    let entry = DanmakuEntryOptions {
        // 「屏蔽彩色弹幕」（#620，`danmakuBlockType` 含 6）。
        block_colorful: crate::danmaku::block_colorful(),
        self_mid: s.self_mid,
    };
    let fullscreen = fs_sc_context(s);
    match live_message::dispatch(event, entry, fullscreen, now_secs) {
        LiveMessageAction::Danmaku { msg, entry } => {
            crate::danmaku::live_push(&entry.text, entry.argb, entry.mode, entry.self_send);
            add_chat(s, ChatItem::Danmaku(msg.clone()));
        }
        LiveMessageAction::SuperChat { sc, fullscreen_end } => {
            add_super_chat(s, sc.clone(), fullscreen_end, now_secs);
        }
        LiveMessageAction::Watched(text) => {
            if let Some(app) = s.window.upgrade() {
                app.global::<LiveRoom>()
                    .set_watched(text.unwrap_or_default().into());
            }
        }
        LiveMessageAction::OnlineCount(count) => {
            if let Some(app) = s.window.upgrade() {
                app.global::<LiveRoom>().set_online(count.into());
            }
        }
        LiveMessageAction::Title(title) => {
            if let Some(h5) = s.h5.as_mut() {
                h5.title = Some(title.to_owned());
            }
            if let Some(app) = s.window.upgrade() {
                app.global::<Player>().set_title(title.into());
            }
        }
        LiveMessageAction::Ignore => {}
    }
}

/// 决定新醒目留言上不上全屏浮层用的状态（基线 `_danmakuListener` 的条件）。
/// Slint 宿主没有 Android 画中画与桌面小窗，这两项恒假。
fn fs_sc_context(s: &State) -> FullscreenSuperChatContext {
    let (show_danmaku, is_fullscreen) = s.window.upgrade().map_or((false, false), |app| {
        (
            app.global::<Danmaku>().get_enabled(),
            app.global::<Player>().get_fullscreen(),
        )
    });
    FullscreenSuperChatContext {
        mode: s.sc_mode,
        enabled: s.fs_sc_enabled,
        in_system_pip: false,
        show_danmaku,
        is_fullscreen,
        is_desktop_pip: false,
    }
}

/// 基线 `closeLiveMsg`：作废这一代、停取批、关连接。
fn close_msg(s: &mut State) {
    s.msg_active = false;
    s.msg_generation += 1;
    s.poll_timer = None;
    if let Some(mut socket) = s.socket.take() {
        socket.close();
    }
}

/// 取屏蔽设置并下发（基线 `_fetchBlockRules`）。「记录观看」槽位未登录时不取。
fn fetch_block_rules() {
    let job = with_state(|s| {
        if s.room_id <= 0 || s.session.account_for(api::LIVE_INFO_BY_USER).is_none() {
            return None;
        }
        Some((s.generation, s.rt.clone(), s.session.clone(), s.room_id))
    })
    .flatten();
    let Some((generation, rt, session, room_id)) = job else {
        return;
    };
    rt.spawn(async move {
        let anon = session.get().await;
        let Some(key) = anon.mixin_key.clone() else {
            return;
        };
        let mut ctx = session.context(&anon, api::LIVE_INFO_BY_USER);
        bili_api::defaults::LIVE_BASE_URL.clone_into(&mut ctx.base_url);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let wts = chrono::Local::now().timestamp();
        let result = bili_api::live::fetch_shield_info(&transport, &ctx, room_id, &key, wts).await;
        let _ = slint::invoke_from_event_loop(move || on_block_rules(generation, result));
    });
}

/// 粉丝勋章页 / 选择框里换了佩戴（#1006）：开着直播间时重取发弹幕面板上的勋章。
/// `worn` 见 [`medal::refresh`]。
pub fn medal_changed(worn: Option<i64>) {
    let opened = with_state(|s| s.opened > 0).unwrap_or(false);
    if opened {
        medal::refresh(worn);
    }
}

/// 屏蔽页离开时交回的规则（基线 `updateBlockRules`）：记下，连着就下发。
/// 已经换了房间的不收（基线屏蔽页拿的是那个直播间的控制器）。
fn update_block_rules(room_id: i64, keywords: Vec<String>, uids: Vec<i64>) {
    with_state(|s| {
        if s.opened != room_id {
            return;
        }
        s.rules = LiveBlockRules { keywords, uids };
        if let Some(socket) = &s.socket {
            socket.set_rules(s.rules.clone());
        }
    });
}

fn on_block_rules(generation: u64, result: Result<LiveShieldInfo, DomainError>) {
    // 基线失败时什么也不做。
    let Ok(info) = result else { return };
    with_state(|s| {
        if s.generation != generation {
            return;
        }
        s.rules = LiveBlockRules {
            keywords: info.keywords,
            uids: info.shield_users.iter().map(|u| u.uid).collect(),
        };
        if let Some(socket) = &s.socket {
            socket.set_rules(s.rules.clone());
        }
    });
}

// ─────────────────────────── 聊天区 ───────────────────────────

fn scale_factor(s: &State) -> f32 {
    s.window
        .upgrade()
        .map_or(1.0, |app| app.window().scale_factor())
}

/// 基线 `addDm`：先裁剪，再加；跟着底部时滚到底。
fn add_chat(s: &mut State, msg: ChatItem) {
    let following = s.auto_scroll && !s.scroll_paused;
    let len = s.trim.trimmed() + s.messages.len();
    // 基线的 `chatSimpleIndex` 是列表最后建到的那一条。这里没有逐条回报：
    // 跟着底部时就是最后一条；用户往上翻了就当停在已裁处，不裁（宁可多留）。
    let visible = if following {
        len.saturating_sub(1)
    } else {
        s.trim.trimmed()
    };
    let before = s.trim.trimmed();
    if let Some(range) = s.trim.before_add(len, visible) {
        let n = range.end.saturating_sub(before).min(s.messages.len());
        s.messages.drain(..n);
        for _ in 0..n {
            s.chat.remove(0);
        }
    }
    let scale = scale_factor(s);
    let row = chat_row(s, &msg, scale);
    s.chat.push(row);
    s.messages.push_back(msg);
    if following {
        request_scroll(s);
    }
}

/// 聊天区的一行（基线 `LiveRoomChatPanel.itemBuilder`）：醒目留言是常驻样式的卡片
/// （`SuperChatCard(persistentSC: true)`，显示开始时间、不倒计时）。
fn chat_row(s: &mut State, item: &ChatItem, scale: f32) -> LiveChatRow {
    match item {
        ChatItem::Danmaku(msg) => danmaku_row(s, msg, scale),
        ChatItem::SuperChat(sc) => LiveChatRow {
            sc: true,
            card: sc_card(s, sc, SuperChatCountdown::Persistent, utc_offset()),
            ..LiveChatRow::default()
        },
    }
}

/// 一条弹幕 → 聊天区的一行（基线 `_buildMsg`）。
fn danmaku_row(s: &mut State, msg: &LiveDanmakuMessage, scale: f32) -> LiveChatRow {
    let mut spans = vec![Span {
        text: format!("{}: ", msg.name),
        // 基线 `mid == 0` 时昵称不可点。
        link: if msg.mid == 0 {
            String::new()
        } else {
            "m".to_owned()
        },
        style: SpanStyle {
            // 不可点时没有链接色，按非竖屏的昵称色画。
            color: (msg.mid == 0).then_some(0x99FF_FFFF),
            ..SpanStyle::default()
        },
        ..Span::default()
    }];
    if let Some(reply) = &msg.reply {
        let color = Some(REPLY_ARGB);
        spans.push(Span {
            // 基线 `'@${reply.name} '`：名字缺失时插值写出 "null"。
            text: format!("@{} ", reply.name.as_deref().unwrap_or("null")),
            link: format!("r{}", reply.mid),
            style: SpanStyle {
                color,
                dark_color: color,
                ..SpanStyle::default()
            },
            ..Span::default()
        });
    }
    if let Some(uemote) = &msg.uemote {
        // 基线：官方表情按图片像素 / 设备像素比，其余一律 162 物理像素见方。
        let size = if uemote.is_official {
            (uemote.width.max(uemote.height) as f32) / scale
        } else {
            UEMOTE_PX / scale
        };
        spans.push(Span::emote(uemote.url.clone(), size));
    } else {
        for segment in &msg.segments {
            let emote = segment
                .emote_index
                .and_then(|i| msg.emotes.get(usize::try_from(i).ok()?));
            match emote {
                // 基线按表情自己的宽高画；这里的行内表情是方块，取长边、等比放进去。
                Some(e) => spans.push(Span::emote(
                    e.emote.url.clone(),
                    e.emote.width.max(e.emote.height) as f32,
                )),
                None => spans.push(Span {
                    text: segment.text.clone(),
                    ..Span::default()
                }),
            }
        }
    }
    let urls: Vec<String> = spans
        .iter()
        .filter_map(|sp| sp.emote.as_ref().map(|e| e.url.clone()))
        .filter(|u| !u.is_empty())
        .collect();
    let model = reply_text::model_with_images(spans, |u| s.emote_images.get(u).cloned());
    for url in urls {
        load_emote(s, url);
    }
    let (medal_name, medal_level, medal_bg, medal_fg) = medal(msg.medal.as_ref());
    LiveChatRow {
        anchor: s.ruid == Some(msg.mid),
        medal_name: medal_name.into(),
        medal_level: medal_level.into(),
        medal_bg,
        medal_fg,
        spans: model,
        ..LiveChatRow::default()
    }
}

/// 粉丝勋章（基线 `MedalWidget.fromMedalInfo`：名字、等级、两种颜色缺一个就抛，
/// 外面 catch 住不显示）。
fn medal(m: Option<&LiveMedal>) -> (String, String, slint::Color, slint::Color) {
    if !SHOW_MEDAL.load(std::sync::atomic::Ordering::Relaxed) {
        return medal_parts(None);
    }
    medal_parts(m)
}

/// 勋章的名字、等级、底色、字色（基线 `MedalWidget.fromMedalInfo`：四项缺一不画）。
/// 不看聊天区的「显示勋章」设置，贡献榜（[`rank`]）也用它。
pub(crate) fn medal_parts(m: Option<&LiveMedal>) -> (String, String, slint::Color, slint::Color) {
    let none = (
        String::new(),
        String::new(),
        slint::Color::default(),
        slint::Color::default(),
    );
    let Some(m) = m else { return none };
    let (Some(name), Some(level), Some(bg), Some(fg)) = (
        m.name.as_ref(),
        m.level,
        m.color_start
            .as_deref()
            .and_then(crate::medal_wall::medal_bg),
        m.color_text
            .as_deref()
            .and_then(crate::medal_wall::medal_fg),
    ) else {
        return none;
    };
    (name.clone(), level.to_string(), bg, fg)
}

fn load_emote(s: &mut State, url: String) {
    if s.emote_images.contains_key(&url) || !s.emote_pending.insert(url.clone()) {
        return;
    }
    let covers = s.covers.clone();
    s.rt.spawn(async move {
        let px = covers.load(&url).await;
        let _ = slint::invoke_from_event_loop(move || {
            with_state(|s| {
                s.emote_pending.remove(&url);
                let Some(px) = px else { return };
                let image = Image::from_rgba8(px);
                for i in 0..s.chat.row_count() {
                    let Some(mut row) = s.chat.row_data(i) else {
                        continue;
                    };
                    if row.sc {
                        if superchat::paint_card(&mut row.card, &url, &image) {
                            s.chat.set_row_data(i, row);
                        }
                    } else {
                        reply_text::paint(&row.spans, &url, &image);
                    }
                }
                superchat::paint_model(&s.sc_model, &url, &image);
                if let Some(app) = s.window.upgrade() {
                    let ui = app.global::<LiveRoom>();
                    let mut card = ui.get_fs_sc();
                    if superchat::paint_card(&mut card, &url, &image) {
                        ui.set_fs_sc(card);
                    }
                }
                s.emote_images.insert(url, image);
            });
        });
    });
}

/// 滚到底（基线 `scrollToBottom`：500ms 节流，下一帧再滚）。
fn request_scroll(s: &mut State) {
    if s.last_scroll.is_some_and(|t| t.elapsed() < SCROLL_THROTTLE) {
        return;
    }
    s.last_scroll = Some(Instant::now());
    // 下一帧再滚：新加的行要先排版，列表高度才对。
    slint::Timer::single_shot(Duration::from_millis(16), scroll_now);
}

fn scroll_now() {
    if let Some(app) = window() {
        let ui = app.global::<LiveRoom>();
        ui.set_chat_scroll(ui.get_chat_scroll().wrapping_add(1));
    }
}

/// 用户拖了聊天列表（基线 `listener`）：往上翻就停住；往下翻到离底 100 以内恢复。
fn chat_scrolled(up: bool, near_bottom: bool) {
    with_state(|s| {
        let paused = if up {
            true
        } else if near_bottom {
            false
        } else {
            s.scroll_paused
        };
        if paused != s.scroll_paused {
            s.scroll_paused = paused;
            if let Some(app) = s.window.upgrade() {
                app.global::<LiveRoom>().set_chat_paused(paused);
            }
        }
    });
}

/// 「回到底部」（基线 `handleJumpToBottom`：不带动画直接跳）。
fn jump_to_bottom() {
    with_state(|s| {
        s.scroll_paused = false;
        if let Some(app) = s.window.upgrade() {
            app.global::<LiveRoom>().set_chat_paused(false);
        }
    });
    scroll_now();
}

/// 聊天区第 `i` 行里点了链接。
fn chat_link(i: usize, link: &str) {
    if let Some(mid) = link.strip_prefix('r').and_then(|m| m.parse::<i64>().ok()) {
        // 基线 `Get.toNamed('/member?mid=${reply.mid}')`。
        crate::nav::open_space(mid);
        return;
    }
    if link != "m" {
        return;
    }
    with_state(|s| {
        let Some(ChatItem::Danmaku(msg)) = s.messages.get(i).cloned() else {
            return;
        };
        // 基线：菜单开着时暂停自动滚动，关了再恢复并滚到底。
        s.menu_restore_scroll = s.auto_scroll && !s.scroll_paused;
        if s.menu_restore_scroll {
            s.auto_scroll = false;
        }
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<LiveRoom>();
            ui.set_chat_menu_name(msg.name.clone().into());
            ui.set_chat_menu_login(s.self_mid.is_some());
            ui.set_chat_menu_open(true);
        }
        s.menu = Some(msg);
    });
}

fn close_chat_menu() {
    with_state(|s| {
        s.menu = None;
        if let Some(app) = s.window.upgrade() {
            app.global::<LiveRoom>().set_chat_menu_open(false);
        }
        if std::mem::take(&mut s.menu_restore_scroll) {
            s.auto_scroll = true;
            request_scroll(s);
        }
    });
}

/// 条目菜单的第 `k` 项（基线 `_showMsgMenu` 的 `PopupMenuItem`）。
fn chat_menu_pick(k: i32) {
    let Some((msg, login)) =
        with_state(|s| s.menu.clone().map(|m| (m, s.self_mid.is_some()))).flatten()
    else {
        return;
    };
    close_chat_menu();
    match k {
        0 => {
            if let Some(app) = window() {
                crate::share::copy_text(&app, &danmaku_info_json(&msg), "已复制");
            }
        }
        1 => crate::nav::open_space(msg.mid),
        2 if login => send::at_user(&msg),
        3 if login => shield_user(msg.mid),
        4 if login => open_report(ReportTarget::Danmaku(msg)),
        _ => {}
    }
}

/// 「复制弹幕信息」（基线 `Utils.jsonEncoder`：四空格缩进，字段顺序照抄）。
/// 这是给人看的剪贴板文案，同其他文案留在宿主。
fn danmaku_info_json(msg: &LiveDanmakuMessage) -> String {
    #[derive(serde::Serialize)]
    struct Emote<'a> {
        key: &'a str,
        url: &'a str,
        is_official: bool,
        emoticon_unique: &'a str,
        width: f64,
        height: f64,
    }
    #[derive(serde::Serialize)]
    struct Reply<'a> {
        mid: i64,
        name: Option<&'a str>,
    }
    #[derive(serde::Serialize)]
    struct Medal<'a> {
        name: Option<&'a str>,
        level: Option<i64>,
        id: Option<i64>,
        ruid: Option<i64>,
        color_start: Option<&'a str>,
        color_text: Option<&'a str>,
    }
    #[derive(serde::Serialize)]
    struct Info<'a> {
        id: &'a str,
        mid: i64,
        name: &'a str,
        text: &'a str,
        dm_type: i64,
        ts: i64,
        ct: &'a str,
        color: i64,
        mode: i64,
        emotes: Vec<Emote<'a>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        reply: Option<Reply<'a>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        medal: Option<Medal<'a>>,
    }
    let info = Info {
        id: &msg.id,
        mid: msg.mid,
        name: &msg.name,
        text: &msg.text,
        dm_type: msg.dm_type,
        ts: msg.ts,
        ct: &msg.ct,
        color: msg.color,
        mode: msg.mode,
        emotes: msg
            .emotes
            .iter()
            .map(|e| Emote {
                key: &e.key,
                url: &e.emote.url,
                is_official: e.emote.is_official,
                emoticon_unique: &e.emote.emoticon_unique,
                width: e.emote.width,
                height: e.emote.height,
            })
            .collect(),
        reply: msg.reply.as_ref().map(|r| Reply {
            mid: r.mid,
            name: r.name.as_deref(),
        }),
        medal: msg.medal.as_ref().map(|m| Medal {
            name: m.name.as_deref(),
            level: m.level,
            id: m.id,
            ruid: m.ruid,
            color_start: m.color_start.as_deref(),
            color_text: m.color_text.as_deref(),
        }),
    };
    let mut out = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
    let mut ser = serde_json::Serializer::with_formatter(&mut out, formatter);
    if serde::Serialize::serialize(&info, &mut ser).is_err() {
        return String::new();
    }
    String::from_utf8(out).unwrap_or_default()
}

/// 写操作的上下文（主账号，直播域）。未登录为 `None`。
fn write_context(s: &State, endpoint: &str) -> Option<bili_api::http::RequestContext> {
    let mut ctx = s
        .session
        .account_for(endpoint)
        .as_ref()
        .and_then(bili_api::account_request::web_context)?;
    bili_api::defaults::LIVE_BASE_URL.clone_into(&mut ctx.base_url);
    Some(ctx)
}

/// 屏蔽发送者（基线 `RustLiveWrite.shieldUser`）：只提示结果，不改本地规则（基线同）。
fn shield_user(mid: i64) {
    let Some((ctx, rt, room_id)) = with_state(|s| {
        Some((
            write_context(s, api::LIVE_SHIELD_USER)?,
            s.rt.clone(),
            s.room_id,
        ))
    })
    .flatten() else {
        toast("账号未登录");
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result =
            bili_api::live_write::send_shield_user(&transport, &ctx, &mid.to_string(), room_id)
                .await;
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok(_) => toast("屏蔽成功"),
            Err(e) => toast(e.detail()),
        });
    });
}

// ─────────────────────────── 举报选中弹幕 ───────────────────────────

/// 弹幕：基线 `HeaderControl.reportLiveDanmaku`，未登录提示「请先登录」；
/// 醒目留言：基线 `reportSC`，未登录提示「账号未登录」。两者同一套理由表与对话框
/// （`autoWrapReportDialog` + `reportOptions`）。
fn open_report(target: ReportTarget) {
    let not_login = match target {
        ReportTarget::Danmaku(_) => "请先登录",
        ReportTarget::SuperChat(_) => "账号未登录",
    };
    let opened = with_state(|s| {
        if s.session.main_account().is_none() {
            return false;
        }
        s.report = Some((target, None));
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<LiveRoom>();
            ui.set_report_reason(-1);
            ui.set_reporting(false);
            ui.set_report_open(true);
        }
        true
    })
    .unwrap_or(false);
    if !opened {
        toast(not_login);
    }
}

fn report_select(i: usize) {
    with_state(|s| {
        let Some(code) = bili_domain::live::live_report_reasons()
            .get(i)
            .map(|r| r.code)
        else {
            return;
        };
        let Some((_, reason)) = s.report.as_mut() else {
            return;
        };
        *reason = Some(code);
        if let Some(app) = s.window.upgrade() {
            app.global::<LiveRoom>()
                .set_report_reason(i32::try_from(i).unwrap_or(-1));
        }
    });
}

fn report_send() {
    let job = with_state(|s| {
        let (target, reason) = s.report.as_ref()?;
        let reason_id = (*reason)?;
        let (prepared, ctx) = match target {
            ReportTarget::Danmaku(msg) => {
                let params = bili_api::live_write::LiveDmReportParams {
                    room_id: s.room_id,
                    mid: msg.mid,
                    msg: msg.text.clone(),
                    reason_id,
                    dm_type: msg.dm_type,
                    id_str: msg.id.clone(),
                    ts: msg.ts.to_string(),
                    sign: msg.ct.clone(),
                };
                (
                    bili_api::live_write::dm_report_request(&params),
                    write_context(s, api::LIVE_DM_REPORT),
                )
            }
            // 基线 `reportSC` → `RustLiveWrite.superChatReport`。
            ReportTarget::SuperChat(sc) => {
                let params = bili_api::live_write::SuperChatReportParams {
                    id: sc.id,
                    room_id: s.room_id,
                    uid: sc.uid,
                    msg: sc.message.clone(),
                    reason_id,
                    ts: sc.ts,
                    token: sc.token.clone(),
                };
                (
                    bili_api::live_write::super_chat_report_request(&params),
                    write_context(s, api::LIVE_SC_REPORT),
                )
            }
        };
        if let Some(app) = s.window.upgrade() {
            app.global::<LiveRoom>().set_reporting(ctx.is_some());
        }
        Some((ctx, prepared, s.rt.clone()))
    })
    .flatten();
    let Some((ctx, prepared, rt)) = job else {
        return;
    };
    let Some(ctx) = ctx else {
        toast("请先登录");
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result = match prepared {
            Ok(prepared) => bili_api::live_write::send(&transport, &ctx, &prepared).await,
            Err(e) => Err(e),
        };
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(app) = window() {
                app.global::<LiveRoom>().set_reporting(false);
            }
            match result {
                Ok(()) => {
                    close_report();
                    toast("举报成功");
                }
                Err(e) => toast(e.detail()),
            }
        });
    });
}

fn close_report() {
    with_state(|s| {
        s.report = None;
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<LiveRoom>();
            ui.set_report_open(false);
            ui.set_reporting(false);
        }
    });
}

// ─────────────────────────── 醒目留言（#568） ───────────────────────────

fn utc_offset() -> i64 {
    i64::from(chrono::Local::now().offset().local_minus_utc())
}

/// 醒目留言页的卡片此刻的倒计时（显示方式按 `State::sc_mode`）。
fn super_chat_countdown(mode: SuperChatMode, display_end: i64, now: i64) -> SuperChatCountdown {
    live_message::super_chat_countdown(mode, display_end, now)
}

/// 设置页「全屏 SuperChat 设置」的预览卡（#619，基线 `LiveSuperChatState.random`
/// 摆成常驻样式的 `SuperChatCard`）：固定的颜色与文案，勋章等级随机。没有头像。
pub fn preview_sc_card() -> LiveScCard {
    let now = chrono::Utc::now().timestamp();
    let nanos = i64::from(chrono::Utc::now().timestamp_subsec_nanos());
    let sc = LiveSuperChat {
        id: nanos,
        uid: 0,
        price: 66,
        background_image: None,
        background_color: "#EDF5FF".to_owned(),
        background_bottom_color: "#2A60B2".to_owned(),
        background_price_color: "#7497CD".to_owned(),
        message_font_color: "#FFFFFF".to_owned(),
        start_time: now,
        end_time: now + 5,
        message: "这是一条用于预览的醒目留言。".to_owned(),
        token: String::new(),
        ts: now,
        user_info: LiveSuperChatUser {
            face: String::new(),
            face_frame: None,
            uname: "UNAME".to_owned(),
            name_color: "#000000".to_owned(),
        },
        medal: Some(LiveMedal {
            name: Some("Medal".to_owned()),
            level: Some(nanos % 40),
            id: Some(123),
            ruid: Some(456),
            color_start: Some("#4C7DFF99".to_owned()),
            color_text: Some("#FFFFFF".to_owned()),
        }),
        room_id: nanos,
    };
    superchat::card(&sc, SuperChatCountdown::Persistent, utc_offset(), |_| None)
}

/// 摆一张卡，顺手把要用的图排上加载。
fn sc_card(
    s: &mut State,
    sc: &LiveSuperChat,
    countdown: SuperChatCountdown,
    offset: i64,
) -> LiveScCard {
    let card = superchat::card(sc, countdown, offset, |u| s.emote_images.get(u).cloned());
    for url in superchat::image_urls(sc) {
        if !url.is_empty() {
            load_emote(s, url);
        }
    }
    card
}

/// 长连接推来一条（基线 `_danmakuListener` 的 `superChat` 分支）：插到醒目留言
/// 列表最前、进聊天区；`fullscreen_end` 有值时上全屏浮层（替换掉原来那条）。
fn add_super_chat(s: &mut State, sc: LiveSuperChat, fullscreen_end: Option<i64>, now: i64) {
    let offset = utc_offset();
    let countdown = super_chat_countdown(s.sc_mode, sc.end_time, now);
    let card = sc_card(s, &sc, countdown, offset);
    s.sc_model.insert(0, card);
    s.sc_list.insert(
        0,
        ScEntry {
            data: sc.clone(),
            expired: false,
        },
    );
    publish_sc_count(s);
    add_chat(s, ChatItem::SuperChat(sc.clone()));
    if let Some(end) = fullscreen_end {
        // 浮层卡片不是常驻样式（基线 `SuperChatCard` 默认 `persistentSC: false`），
        // 恒按「有效时间内」倒计时。
        let countdown = live_message::super_chat_countdown(SuperChatMode::Valid, end, now);
        let card = sc_card(s, &sc, countdown, offset);
        s.fs_sc = Some((sc, end));
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<LiveRoom>();
            ui.set_fs_sc(card);
            ui.set_fs_sc_open(true);
        }
    }
}

fn start_sc_timer(s: &mut State) {
    if !s.sc_mode.shows() {
        return;
    }
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, SC_TICK, sc_tick);
    s.sc_timer = Some(timer);
}

/// 每秒一次（基线每张卡各自的 `Timer.periodic`）：重算剩余秒数，到期的标记后
/// 排一次防抖移除；浮层到期、或已经退出全屏（基线 `_buildPlayer` 里
/// `!isFullScreen` 时清 `fsSC`）就收掉。菜单开着的那张不动（基线开菜单时停表）。
fn sc_tick() {
    let clear = with_state(|s| {
        let now = chrono::Local::now().timestamp();
        let offset = utc_offset();
        let menu_id = s.sc_menu.as_ref().map(|m| m.id);
        let mode = s.sc_mode;
        let mut any_expired = false;
        for (i, entry) in s.sc_list.iter_mut().enumerate() {
            if entry.expired || Some(entry.data.id) == menu_id {
                continue;
            }
            let countdown = super_chat_countdown(mode, entry.data.end_time, now);
            if countdown == SuperChatCountdown::Expired {
                entry.expired = true;
                any_expired = true;
                continue;
            }
            if let Some(mut card) = s.sc_model.row_data(i)
                && superchat::set_countdown(&mut card, &entry.data, countdown, offset)
            {
                s.sc_model.set_row_data(i, card);
            }
        }
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<LiveRoom>();
            let fullscreen = app.global::<Player>().get_fullscreen();
            let mut drop_fs = false;
            if let Some((sc, end)) = &s.fs_sc
                && Some(sc.id) != menu_id
            {
                let countdown = live_message::super_chat_countdown(SuperChatMode::Valid, *end, now);
                if countdown == SuperChatCountdown::Expired || !fullscreen {
                    drop_fs = true;
                } else {
                    let mut card = ui.get_fs_sc();
                    if superchat::set_countdown(&mut card, sc, countdown, offset) {
                        ui.set_fs_sc(card);
                    }
                }
            }
            if drop_fs {
                s.fs_sc = None;
                ui.set_fs_sc_open(false);
            }
        }
        let schedule = any_expired && !s.sc_clear_pending;
        if schedule {
            s.sc_clear_pending = true;
        }
        schedule
    })
    .unwrap_or(false);
    if clear {
        slint::Timer::single_shot(SC_CLEAR_DEBOUNCE, clear_sc);
    }
}

/// 基线 `clearSC`：移除所有已到期的。
fn clear_sc() {
    with_state(|s| {
        s.sc_clear_pending = false;
        let mut i = 0;
        while i < s.sc_list.len() {
            if s.sc_list[i].expired {
                s.sc_list.remove(i);
                s.sc_model.remove(i);
            } else {
                i += 1;
            }
        }
        publish_sc_count(s);
    });
}

/// 醒目留言的条数（入口上的数字）。卡片本身经 `sc_model` 的槽位摆。
fn publish_sc_count(s: &State) {
    if let Some(app) = s.window.upgrade() {
        app.global::<LiveRoom>()
            .set_sc_count(i32::try_from(s.sc_model.row_count()).unwrap_or(i32::MAX));
    }
}

/// 浮层右上角的关闭（基线 `fsSC.value = null`）。
fn close_fs_sc() {
    with_state(|s| {
        s.fs_sc = None;
        if let Some(app) = s.window.upgrade() {
            app.global::<LiveRoom>().set_fs_sc_open(false);
        }
    });
}

/// 点了卡片顶部（基线 `onTapUp` / 桌面右键 → `_showMenu`）。`source`：0 醒目留言页
/// 第 `i` 张、1 聊天区第 `i` 行、2 全屏浮层。
fn open_sc_menu(source: i32, i: usize) {
    with_state(|s| {
        let sc = match source {
            0 => s.sc_list.get(i).map(|e| e.data.clone()),
            1 => match s.messages.get(i) {
                Some(ChatItem::SuperChat(sc)) => Some(sc.clone()),
                _ => None,
            },
            2 => s.fs_sc.as_ref().map(|(sc, _)| sc.clone()),
            _ => None,
        };
        let Some(sc) = sc else { return };
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<LiveRoom>();
            ui.set_sc_menu_name(format!("访问: {}", sc.user_info.uname).into());
            ui.set_sc_menu_open(true);
        }
        s.sc_menu = Some(sc);
    });
}

fn close_sc_menu() {
    with_state(|s| {
        s.sc_menu = None;
        if let Some(app) = s.window.upgrade() {
            app.global::<LiveRoom>().set_sc_menu_open(false);
        }
    });
}

/// 卡片菜单第 `k` 项：0 访问发送者、1 复制 SC 信息、2 保存为图片、3 举报。
fn sc_menu_pick(k: i32) {
    let Some(sc) = with_state(|s| s.sc_menu.clone()).flatten() else {
        return;
    };
    close_sc_menu();
    match k {
        // 基线 `Get.toNamed('/member?mid=${item.data.uid}')`。
        0 => crate::nav::open_space(sc.uid),
        1 => {
            if let Some(app) = window() {
                crate::share::copy_text(&app, &superchat::info_json(&sc), "已复制");
            }
        }
        // 基线把卡片离屏渲染成 PNG 存进相册；这里摆进 `save_card` 的浮层截图（#659）。
        // 卡片是常驻样式（不倒计时，价格右边是开始时间），同基线 `_build(item: item)`。
        2 => {
            let card =
                with_state(|s| sc_card(s, &sc, SuperChatCountdown::Persistent, utc_offset()));
            if let Some(card) = card {
                let stem = bili_core::save_card::superchat_file_stem(
                    sc.room_id,
                    &sc.user_info.uname,
                    sc.price,
                    sc.id,
                );
                crate::save_card::open_superchat(card, stem);
            }
        }
        3 => open_report(ReportTarget::SuperChat(sc)),
        _ => {}
    }
}

/// 调试：插一条假醒目留言（基线调试版「add superchat」：进列表、进聊天区，
/// 全屏时直接上浮层）。
fn sc_demo() {
    with_state(|s| {
        s.sc_demo_seq += 1;
        let now = chrono::Local::now().timestamp();
        let sc = superchat::demo(s.sc_demo_seq, s.room_id, now);
        let fs = s
            .window
            .upgrade()
            .is_some_and(|app| app.global::<Player>().get_fullscreen());
        let end = fs.then(|| {
            sc.end_time
                .min(now + live_message::FULLSCREEN_SUPER_CHAT_SECS)
        });
        add_super_chat(s, sc, end, now);
    });
}

// ─────────────────────────── 右上菜单与对话框 ───────────────────────────

fn menu(action: i32) {
    let Some(app) = window() else { return };
    let Some(room_id) = with_state(|s| s.room_id) else {
        return;
    };
    let url = share_link::live(room_id);
    match action {
        0 => crate::share::copy_text(&app, &url, "已复制"),
        1 => crate::share::system_share(&app, &url),
        2 => {
            // 「浏览器打开」：基线 `PageUtils.inAppWebview`。
            crate::link::in_app_webview(&url);
        }
        3 => crate::toast::show(&app, "「分享至消息」还没迁移到这个版本", false),
        _ => {}
    }
}

fn close_dialog() {
    if let Some(app) = window() {
        app.global::<LiveRoom>().set_dialog(SharedString::new());
    }
}

/// 叠在直播间上的框 / 面板开着时，返回先关它（返回键、Esc）。
pub fn close_top() -> bool {
    let Some(app) = window() else { return false };
    let ui = app.global::<LiveRoom>();
    if send::close_top() {
        return true;
    }
    if rank::close_top() {
        return true;
    }
    if ui.get_report_open() {
        close_report();
        return true;
    }
    if ui.get_sc_menu_open() {
        close_sc_menu();
        return true;
    }
    if ui.get_chat_menu_open() {
        close_chat_menu();
        return true;
    }
    if ui.get_routes_open() {
        ui.set_routes_open(false);
        return true;
    }
    if !ui.get_dialog().is_empty() {
        ui.set_dialog(SharedString::new());
        return true;
    }
    false
}

/// 调试（`KK_NAV`）：`live-menu`、`live-menu-pick=k`、`live-routes`、
/// `live-route=n`、`live-qn=n`。
pub fn debug_run(app: &AppWindow, action: &str) {
    let ui = app.global::<LiveRoom>();
    // 「全部标签」（#572）不在直播间里，借 `live-` 前缀的分派，免得改 main.rs。
    if send::debug_run(app, action)
        || rank::debug_run(action)
        || dm_block::debug_run(action)
        || crate::feeds::live_follow::debug_run(action)
        || crate::feeds::live_area::debug_run(action)
        || crate::feeds::live_area_detail::debug_run(action)
        || crate::feeds::live_feedback::debug_run(action)
        || crate::feeds::live_search::debug_run(action)
    {
        return;
    }
    if action == "live-menu" {
        ui.set_debug_menu(ui.get_debug_menu() + 1);
    } else if action == "live-routes" {
        show_routes();
    } else if let Some(k) = action
        .strip_prefix("live-menu-pick=")
        .and_then(|k| k.parse().ok())
    {
        menu(k);
    } else if let Some(n) = action
        .strip_prefix("live-route=")
        .and_then(|n| n.parse().ok())
    {
        pick_route(n);
    } else if let Some(n) = action.strip_prefix("live-qn=").and_then(|n| n.parse().ok()) {
        select_quality(n);
    } else if let Some(n) = action
        .strip_prefix("live-chat-menu=")
        .and_then(|n| n.parse().ok())
    {
        chat_link(n, "m");
    } else if let Some(k) = action
        .strip_prefix("live-chat-pick=")
        .and_then(|k| k.parse().ok())
    {
        chat_menu_pick(k);
    } else if let Some(n) = action
        .strip_prefix("live-report-pick=")
        .and_then(|n| n.parse().ok())
    {
        report_select(n);
    } else if action == "live-chat-top" {
        chat_scrolled(true, false);
    } else if action == "live-sc-demo" {
        sc_demo();
    } else if let Some(p) = action.strip_prefix("live-sc-page=") {
        ui.set_sc_page(p == "1");
    } else if let Some(n) = action
        .strip_prefix("live-sc-menu=")
        .and_then(|n| n.parse().ok())
    {
        open_sc_menu(0, n);
    } else if let Some(k) = action
        .strip_prefix("live-sc-pick=")
        .and_then(|k| k.parse().ok())
    {
        sc_menu_pick(k);
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)] // 前提不成立时就该崩掉并指出原因
mod tests {
    use super::*;
    use bili_domain::live::{LiveCodec, LiveFormat, LiveQn, LiveUrlInfo};

    fn stream() -> LiveStream {
        LiveStream {
            protocol_name: Some("http_stream".to_owned()),
            format: vec![LiveFormat {
                format_name: Some("flv".to_owned()),
                codec: vec![LiveCodec {
                    codec_name: Some("avc".to_owned()),
                    current_qn: LiveQn {
                        code: 10000,
                        desc: None,
                    },
                    accept_qn: Vec::new(),
                    base_url: "/live.flv?".to_owned(),
                    url_info: vec![
                        LiveUrlInfo {
                            host: "https://a.invalid".to_owned(),
                            extra: String::new(),
                        },
                        LiveUrlInfo {
                            host: "https://b.invalid".to_owned(),
                            extra: String::new(),
                        },
                    ],
                }],
            }],
        }
    }

    #[test]
    fn route_rows_flatten_the_tree_and_only_urls_are_pickable() {
        let current = LiveStreamIndex::default();
        let (rows, index) = route_rows(&[stream()], current);
        let depths: Vec<i32> = rows.iter().map(|r| r.depth).collect();
        assert_eq!(depths, [0, 1, 2, 3, 3]);
        assert_eq!(rows[2].label.as_str(), "avc (原画)");
        assert!(rows[3].selected && !rows[4].selected);
        assert_eq!(index[..3], [None, None, None]);
        assert_eq!(
            index[4],
            Some(LiveStreamIndex {
                url: 1,
                ..LiveStreamIndex::default()
            })
        );
    }

    fn message() -> LiveDanmakuMessage {
        LiveDanmakuMessage {
            id: "dm1".to_owned(),
            mid: 7,
            dm_type: 0,
            ts: 1_700_000_000,
            ct: "ct".to_owned(),
            color: 16_777_215,
            mode: 1,
            name: "观众".to_owned(),
            text: "你好".to_owned(),
            segments: Vec::new(),
            emotes: Vec::new(),
            uemote: None,
            reply: None,
            medal: None,
        }
    }

    #[test]
    fn danmaku_info_json_keeps_the_baseline_order_and_indent() {
        let mut msg = message();
        msg.reply = Some(bili_domain::live_danmaku::LiveDanmakuReply { mid: 9, name: None });
        let json = danmaku_info_json(&msg);
        assert!(json.starts_with("{\n    \"id\": \"dm1\",\n    \"mid\": 7,"));
        let keys: Vec<usize> = ["\"id\"", "\"text\"", "\"mode\"", "\"emotes\"", "\"reply\""]
            .iter()
            .map(|k| json.find(k).expect("字段缺失"))
            .collect();
        assert!(keys.windows(2).all(|w| w[0] < w[1]));
        assert!(json.contains("\"name\": null"));
        // 没有勋章时不写这一项（基线 `if (item.medal case final medal?)`）。
        assert!(!json.contains("\"medal\""));
    }

    #[test]
    fn medal_needs_every_field_like_the_baseline() {
        let mut msg = message();
        assert!(medal(msg.medal.as_ref()).0.is_empty());
        msg.medal = Some(bili_domain::live::LiveMedal {
            name: Some("勋章".to_owned()),
            level: Some(21),
            id: None,
            ruid: None,
            color_start: Some("#5866C7FF".to_owned()),
            color_text: None,
        });
        assert!(medal(msg.medal.as_ref()).0.is_empty());
        if let Some(m) = msg.medal.as_mut() {
            m.color_text = Some("#FFFFFF".to_owned());
        }
        let (name, level, bg, fg) = medal(msg.medal.as_ref());
        assert_eq!((name.as_str(), level.as_str()), ("勋章", "21"));
        assert_eq!(bg, slint::Color::from_argb_u8(0xFF, 0x58, 0x66, 0xC7));
        assert_eq!(fg, slint::Color::from_rgb_u8(0xFF, 0xFF, 0xFF));
    }

    #[test]
    fn every_unplayable_reason_has_the_baseline_title() {
        assert_eq!(unplayable_text(LiveUnplayable::NotLive), "当前直播间未开播");
        assert_eq!(
            unplayable_text(LiveUnplayable::NoStream),
            "无法获取播放地址"
        );
    }
}
