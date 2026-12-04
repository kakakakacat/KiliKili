//! 直播间（#566，EPIC #355 模块 9 的第一单）：页面骨架、房间信息与直播播放。
//!
//! 对应 Flutter `LiveRoomController`（`onInit` / `queryLiveUrl` / `initLiveUrl` /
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
//!   `SettingBoxKey.liveStream`，这里存在本地存储 [`KEY_STREAM`]）。
//! - **开播时长**：`bili_core::live_message::live_duration_label`，五分钟刷新一次。
//! - **进房上报**：「记录观看」槽位已登录且没暂停观看历史时发一次
//!   `roomEntryAction`（基线 `onInit`），结果不看。
//! - **右上菜单**：复制链接、分享直播间（移动端系统分享）、浏览器打开、分享至
//!   消息（#560 还没合，先提示）。链接拼法在 `bili_core::share_link::live`。
//!
//! 没做的（随后几单或模块 10）：聊天区、醒目留言、发弹幕、直播弹幕、屏蔽词、
//! 高能观众（都依赖弹幕长连接）；播放信息、定时关闭、置顶、后台播放、仅播音频；
//! 起播画质与 CDN 覆盖的设置（模块 10，现在用基线默认值、桌面恒按 Wi-Fi）；
//! 按视频实际宽高判竖屏（基线订阅播放器的 `size`，这里只看取流响应的
//! `is_portrait`）。
//!
//! 调试（`KK_NAV`）：`live=<房间号>` 打开直播间，`live-menu` 弹出右上菜单，
//! `live-menu-pick=k` 执行第 k 项，`live-routes` 打开切换路线，`live-route=n` 点第
//! n 行，`live-qn=n` 选画质表第 n 项。

use std::cell::RefCell;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::live_play::{
    self, LivePlayPlan, LiveQualityOption, LiveStreamIndex, LiveStreamPref, LiveUnplayable,
};
use bili_core::{image_url, live_message, share_link};
use bili_domain::error::DomainError;
use bili_domain::live::{LiveRoomH5, LiveRoomPlayInfo, LiveStream};
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::Covers;
use crate::session::{Session, api};
use crate::store::Store;
use crate::{AppWindow, LiveRoom, LiveRouteRow, Player, QualityItem};

/// 页号（`app.slint` 的 `page`）。与在途的其他单错开，留在 50。
pub const LIVE_ROOM_PAGE: i32 = 50;

/// 选流偏好的存储键（基线 `SettingBoxKey.liveStream`：协议 / 封装 / 编码名）。
const KEY_STREAM: &str = "live.stream";

/// 观看历史暂停的存储键（同 `history.rs`）。
const HISTORY_PAUSE_KEY: &str = "history.pause";

/// 移动端才有「分享直播间」（基线 `PlatformUtils.isMobile`）。
const SYSTEM_SHARE: bool = cfg!(any(target_os = "android", target_os = "ios"));

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    store: std::rc::Rc<Store>,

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
}

thread_local! {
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
    ui.on_send_placeholder(|| toast("「发送弹幕」还没迁移到这个版本"));
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        store,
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
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<LiveRoom>();
            ui.set_dialog(SharedString::new());
            ui.set_routes_open(false);
        }
        was
    })
    .unwrap_or(false);
    if was_active {
        crate::player::stop();
    }
}

/// 换成房间 `room_id`：清空、取流、取房间信息、进房上报（基线 `onInit`）。
fn show(room_id: i64) {
    let job = with_state(|s| {
        s.opened = room_id;
        s.room_id = room_id;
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
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<LiveRoom>();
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
            app.global::<Player>().set_title(SharedString::new());
        }
        let paused = s.store.get::<bool>(HISTORY_PAUSE_KEY).unwrap_or(false);
        (s.generation, s.rt.clone(), s.session.clone(), paused)
    });
    let Some((generation, rt, session, paused)) = job else {
        return;
    };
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
        // Wi-Fi；起播画质的设置随模块 10。
        let qn = live_play::request_quality(
            s.current_qn,
            true,
            live_play::DEFAULT_LIVE_QUALITY,
            live_play::DEFAULT_LIVE_QUALITY_CELLULAR,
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
        let pref = s
            .store
            .get::<Vec<String>>(KEY_STREAM)
            .and_then(|parts| LiveStreamPref::from_parts(&parts));
        // CDN 覆盖（基线 `Pref.liveCdnUrl`）的设置随模块 10，默认不覆盖。
        let plan = match live_play::plan_live_play(&info, pref.as_ref(), s.index, None) {
            Ok(plan) => plan,
            Err(e) => return Some(Err(unplayable_text(e).to_owned())),
        };
        if let Some(id) = info.room_id {
            s.room_id = id;
        }
        s.live_time = info.live_time;
        start_timer(s);
        s.streams = info.streams;
        if let Some(app) = s.window.upgrade() {
            app.global::<LiveRoom>()
                .set_room_portrait(info.is_portrait.unwrap_or(false));
        }
        Some(Ok(apply_plan(s, plan)))
    })
    .flatten();
    match outcome {
        Some(Ok(url)) => crate::player::play_live(url),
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
            s.store.set(KEY_STREAM, &pref.to_parts());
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
            // 基线是应用内网页；Slint 宿主没有内嵌浏览器，交给系统浏览器（同其它分享）。
            if let Err(e) = webbrowser::open(&url) {
                eprintln!("[live] 打开 {url} 失败：{e}");
                crate::toast::show(&app, "打开失败", false);
            }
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
    }
}

#[cfg(test)]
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

    #[test]
    fn every_unplayable_reason_has_the_baseline_title() {
        assert_eq!(unplayable_text(LiveUnplayable::NotLive), "当前直播间未开播");
        assert_eq!(
            unplayable_text(LiveUnplayable::NoStream),
            "无法获取播放地址"
        );
    }
}
