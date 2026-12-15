//! 收到的赞、点赞详情与系统通知（#555，EPIC #354 模块 8）。
//!
//! 对应基线 `LikeMePage` / `LikeMeController`、`LikeDetailPage` /
//! `LikeDetailController`、`SysMsgPage` / `SysMsgController`。接口在
//! `bili_api::msg`，规则在 Rust：到底判定与系统通知的两个游标在
//! `bili_domain::msg`（`LikeFeed::reached_end`、`like_detail_reached_end`、
//! `sys_msg_cursors`），本次新消息标记是 `FeedUnreadSnapshot`，点一条赞去哪
//! 是 `bili_domain::msg_nav::like_tap`，系统通知正文切段是
//! `bili_api::msg_text::sys_msg_segments`，链接去哪走链接路由
//! （[`crate::link::push_from_url`]，#660）。这里只管什么时候取、把结果摆到
//! 界面上。
//!
//! 三个列表共用一个全局 `MsgLike`，下标 `l`：0 收到的赞（页号 [`LIKE_PAGE`]）、
//! 1 点赞详情（[`DETAIL_PAGE`]）、2 系统通知（[`SYS_PAGE`]）。
//!
//! - **收到的赞**：一页里「最新」（latest）与「累计」（total）两段，翻页时
//!   两段各自接在后面（基线 `insertAll(0, 旧的)`）；按 total 的游标（id +
//!   time）翻页，到底见 `LikeFeed::reached_end`。基线是 `CommonDataController`，
//!   没有首屏自动重试、翻页失败不提示——这里翻页失败在页脚显示，可点重试。
//!   本次新消息只认 latest 段（基线 `unread.add(latest: true)`，不取未读数）。
//!   长按 / 右键菜单：删除（先确认，`tp` 0）、不再通知（先确认）/ 接收通知
//!   （不确认），成功后替换那一条。点条目按 `like_tap`：多人进点赞详情、单人
//!   直接跳、无效不动；单人时点头像进空间。右上设置进消息设置（#559）。
//! - **点赞详情**：`pn` 从 1 起、`last_mid` 取上一页最后一人；首屏失败或为空
//!   按 #376 自动重试。顶部「类型: 标题」点了按原条目的链接跳（无效不动）。
//! - **系统通知**：每轮先取一次未读数，翻页游标是上一页最后一条的 `cursor`；
//!   第一页取回后回写已读游标（失败提示服务端的话）；长按 / 右键确认删除；
//!   正文链接按切段结果跳。首屏失败或为空自动重试。
//!
//! 「消息页禁用收到的赞」读设置项 `disableLikeMsg`（「其它设置」，#624；入口在
//! `whisper.rs`）。
//!
//! 调试：`KK_NAV=…:like-me` / `sys-msg` 打开，`like-detail=<card id>-<人数>`
//! 直接开点赞详情；`msg-like-open=n` 点当前列表第 n 条，`msg-like-face=n`
//! 点头像，`msg-like-press=n` 长按第 n 条，`msg-like-pick=k` 选菜单第 k 项，
//! `msg-like-ok` 点确认框「确认」，`msg-like-link=n-k` 点系统通知第 n 条正文
//! 的第 k 个片段，`msg-like-card` 点点赞详情顶部卡片。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::{RequestContext, TransportConfig};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::{display_format, image_url};
use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::msg::{
    self as msg_rules, FeedUnreadSnapshot, LikeDetail, LikeDetailItem, LikeFeed, LikeFeedItem,
    SysMsgItem,
};
use bili_domain::msg_nav::{self, LikeTapKind, SysMsgLink, SysMsgSegment};
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;
use virtual_list::{Config, Sizing};

use crate::covers::Covers;
use crate::reply_text::{self, Span};
use crate::retry::LoadError;
use crate::session::Session;
use crate::slots::SlotList;
use crate::{AppWindow, FeedPhase, FooterPhase, LikeRow, LikeUserRow, MsgLike, SysMsgRow};

/// 收到的赞的页号（`app.slint` 的 `page`）。
pub const LIKE_PAGE: i32 = 56;
/// 点赞详情的页号。
pub const DETAIL_PAGE: i32 = 57;
/// 系统通知的页号。
pub const SYS_PAGE: i32 = 58;

const LIKE: usize = 0;
const DETAIL: usize = 1;
const SYS: usize = 2;

/// 系统通知一页条数（基线 `sysNotifyPageSize`）。
const SYS_PAGE_SIZE: i64 = 20;

/// 删除接口的 `tp`：收到的赞是 0（基线 `delMsgfeed(0, id)`）。
const LIKE_DEL_TP: i64 = 0;

/// 标题昵称片段的占位链接（只为染主色，点了等于点整行）。
const NAME_LINK: &str = "name";

/// 没量过的一条先按多高占位，逻辑像素（#938）：收到的赞两三行、系统通知标题加几行正文。
const LIKE_ESTIMATE: f32 = 100.0;
const SYS_ESTIMATE: f32 = 130.0;
/// 点赞详情每行一样高（`LikeUserItem` 的 69px）。
const DETAIL_ROW: f32 = 69.0;
/// 可见区上下各多摆多远，逻辑像素：约两三条，滚进来之前先量好高度。
const OVERSCAN: f32 = 300.0;

// ------------------------------------------------------------------ 状态

/// 列表的通用状态（加载阶段、页脚、代数）。
struct Paging {
    phase: FeedPhase,
    error: String,
    footer: FooterPhase,
    footer_error: String,
    loading: bool,
    end: bool,
    generation: u64,
    scroll_token: i32,
}

impl Paging {
    fn new() -> Self {
        Self {
            phase: FeedPhase::Loading,
            error: String::new(),
            footer: FooterPhase::Idle,
            footer_error: String::new(),
            loading: false,
            end: false,
            generation: 0,
            scroll_token: 0,
        }
    }

    /// 刷新 / 重新进入：代数加一让在飞的结果作废，滚回顶部。
    fn reset(&mut self) {
        let generation = self.generation + 1;
        let scroll_token = self.scroll_token.wrapping_add(1);
        *self = Self::new();
        self.generation = generation;
        self.scroll_token = scroll_token;
    }

    /// 能不能开始取下一页。
    fn can_load(&self, fresh: bool) -> bool {
        !self.loading
            && (fresh
                || (!self.end
                    && self.phase == FeedPhase::Ready
                    && self.footer == FooterPhase::Idle))
    }

    fn ok(&mut self) {
        self.phase = FeedPhase::Ready;
        self.error.clear();
        self.footer = if self.end {
            FooterPhase::End
        } else {
            FooterPhase::Idle
        };
    }

    fn fail(&mut self, fresh: bool, empty: bool, message: String) {
        if fresh || empty {
            self.phase = FeedPhase::Error;
            self.error = message;
        } else {
            self.footer = FooterPhase::Error;
            self.footer_error = message;
        }
    }
}

/// 「收到的赞」的一条，带它在哪一段。
#[derive(Clone)]
struct LikeEntry {
    latest: bool,
    item: LikeFeedItem,
}

struct LikeList {
    /// 显示顺序：先全部 latest，再全部 total。
    entries: Vec<LikeEntry>,
    rows: Rc<SlotList<LikeRow>>,
    cursor: Option<i64>,
    cursor_time: Option<i64>,
    unread: FeedUnreadSnapshot,
    paging: Paging,
}

struct DetailList {
    card_id: String,
    uri: Option<String>,
    counts: i64,
    card: String,
    items: Vec<LikeDetailItem>,
    rows: Rc<SlotList<LikeUserRow>>,
    pn: i64,
    last_mid: String,
    paging: Paging,
}

struct SysList {
    items: Vec<SysMsgItem>,
    segments: Vec<Vec<SysMsgSegment>>,
    rows: Rc<SlotList<SysMsgRow>>,
    cursor: Option<i64>,
    unread: FeedUnreadSnapshot,
    paging: Paging,
}

/// 长按菜单 / 确认框针对的东西。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pending {
    /// 收到的赞：（是否 latest 段, 条目 id）。
    Like(bool, i64),
    /// 系统通知：条目 id。
    Sys(i64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Delete,
    /// 设置通知状态为这个值（1 不再通知、0 接收通知）。
    Notice(i64),
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    covers: Arc<Covers>,
    like: LikeList,
    detail: DetailList,
    sys: SysList,
    /// 打开着的长按菜单。
    menu: Option<Pending>,
    /// 打开着的确认框。
    confirm: Option<(Pending, Action)>,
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

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let ui = app.global::<MsgLike>();
    ui.on_refresh(|l| refresh(list_index(l)));
    ui.on_load_more(|l| load(list_index(l), false));
    ui.on_retry(|l| retry(list_index(l)));
    ui.on_clicked(|l, i| clicked(list_index(l), i));
    ui.on_face_clicked(|l, i| face_clicked(list_index(l), i));
    ui.on_long_pressed(|l, i| long_pressed(list_index(l), i));
    ui.on_link(|i, link| sys_link(i, &link));
    ui.on_card_clicked(card_clicked);
    ui.on_settings(settings);
    ui.on_menu_pick(menu_pick);
    ui.on_menu_close(close_menu);
    ui.on_confirm_accept(confirm_accept);
    ui.on_confirm_cancel(confirm_cancel);

    let like_rows = slot_list(
        app,
        Config::measured(LIKE_ESTIMATE, OVERSCAN),
        |ui, extent| ui.set_slot_extent(extent),
    );
    let detail_rows = slot_list(
        app,
        Config {
            sizing: Sizing::Fixed(DETAIL_ROW),
            ..Config::measured(DETAIL_ROW, OVERSCAN)
        },
        |ui, extent| ui.set_detail_slot_extent(extent),
    );
    let sys_rows = slot_list(
        app,
        Config::measured(SYS_ESTIMATE, OVERSCAN),
        |ui, extent| ui.set_sys_slot_extent(extent),
    );
    ui.set_slots(like_rows.rows(0));
    ui.set_spots(like_rows.spots(0));
    ui.set_detail_slots(detail_rows.rows(0));
    ui.set_detail_spots(detail_rows.spots(0));
    ui.set_sys_slots(sys_rows.rows(0));
    ui.set_sys_spots(sys_rows.spots(0));
    // 这两个不经 `with_state`：界面建槽位的途中就会调到，不能要求 STATE 没被借着。
    // 三列的数据类型不同，各自转一手。
    {
        let (like, detail, sys) = (like_rows.clone(), detail_rows.clone(), sys_rows.clone());
        ui.on_arrange(move |l, view, fresh| match list_index(l) {
            LIKE => like.arrange(&view, fresh),
            DETAIL => detail.arrange(&view, fresh),
            _ => sys.arrange(&view, fresh),
        });
    }
    {
        let (like, detail, sys) = (like_rows.clone(), detail_rows.clone(), sys_rows.clone());
        ui.on_sized(move |l, sized, fresh| match list_index(l) {
            LIKE => like.sized(&sized, fresh),
            DETAIL => detail.sized(&sized, fresh),
            _ => sys.sized(&sized, fresh),
        });
    }

    let state = State {
        window: app.as_weak(),
        rt,
        session,
        covers,
        like: LikeList {
            entries: Vec::new(),
            rows: like_rows,
            cursor: None,
            cursor_time: None,
            unread: FeedUnreadSnapshot::default(),
            paging: Paging::new(),
        },
        detail: DetailList {
            card_id: String::new(),
            uri: None,
            counts: 0,
            card: String::new(),
            items: Vec::new(),
            rows: detail_rows,
            pn: 1,
            last_mid: "0".to_owned(),
            paging: Paging::new(),
        },
        sys: SysList {
            items: Vec::new(),
            segments: Vec::new(),
            rows: sys_rows,
            cursor: None,
            unread: FeedUnreadSnapshot::default(),
            paging: Paging::new(),
        },
        menu: None,
        confirm: None,
    };
    for l in [LIKE, DETAIL, SYS] {
        publish(&state, l);
    }
    publish_overlay(&state);
    STATE.with_borrow_mut(|s| *s = Some(state));
}

/// 一列的数据与槽位（#938）。每列只有一种条目。
fn slot_list<T: Clone + 'static>(
    app: &AppWindow,
    config: Config,
    publish: fn(&MsgLike, crate::SlotExtent),
) -> Rc<SlotList<T>> {
    let weak = app.as_weak();
    Rc::new(SlotList::new(
        config,
        1,
        |_| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                publish(&app.global::<MsgLike>(), extent);
            }
        },
    ))
}

fn list_index(l: i32) -> usize {
    match l {
        1 => DETAIL,
        2 => SYS,
        _ => LIKE,
    }
}

fn web_context(session: &Session) -> Result<RequestContext, DomainError> {
    session
        .main_account()
        .as_ref()
        .and_then(bili_api::account_request::web_context)
        .ok_or_else(|| DomainError::new(ErrorKind::Auth, "账号未登录"))
}

/// 系统通知的列表、已读游标与删除走 `message.bilibili.com`。
fn message_context(session: &Session) -> Result<RequestContext, DomainError> {
    let mut ctx = web_context(session)?;
    bili_api::msg::MESSAGE_BASE_URL.clone_into(&mut ctx.base_url);
    Ok(ctx)
}

// ------------------------------------------------------------------ 打开

/// 打开「收到的赞」。每次都是新页面（基线 `Get.toNamed` 新建控制器）。
pub fn open_like() {
    with_state(|s| {
        reset(s, LIKE);
        s.menu = None;
        s.confirm = None;
        publish_overlay(s);
    });
    if let Some(app) = window() {
        app.invoke_open_page(LIKE_PAGE);
    }
    load(LIKE, true);
}

/// 打开「系统通知」。
pub fn open_sys() {
    with_state(|s| {
        reset(s, SYS);
        s.menu = None;
        s.confirm = None;
        publish_overlay(s);
    });
    if let Some(app) = window() {
        app.invoke_open_page(SYS_PAGE);
    }
    load(SYS, true);
}

/// 打开点赞详情（基线 `msgLikeDetail`，参数 id / uri / counts）。
fn open_detail(card_id: String, uri: Option<String>, counts: i64) {
    with_state(|s| {
        s.detail.card_id = card_id;
        s.detail.uri = uri;
        s.detail.counts = counts;
        reset(s, DETAIL);
    });
    if let Some(app) = window() {
        app.invoke_open_page(DETAIL_PAGE);
    }
    load(DETAIL, true);
}

/// 清空一个列表，回到第一页之前的状态（基线 `onRefresh`）。
fn reset(s: &mut State, l: usize) {
    match l {
        LIKE => {
            let list = &mut s.like;
            list.entries.clear();
            list.rows.clear();
            list.cursor = None;
            list.cursor_time = None;
            list.unread.reset();
            list.paging.reset();
        }
        DETAIL => {
            let list = &mut s.detail;
            list.card.clear();
            list.items.clear();
            list.rows.clear();
            list.pn = 1;
            "0".clone_into(&mut list.last_mid);
            list.paging.reset();
        }
        _ => {
            let list = &mut s.sys;
            list.items.clear();
            list.segments.clear();
            list.rows.clear();
            list.cursor = None;
            list.unread.reset();
            list.paging.reset();
        }
    }
    publish(s, l);
}

fn paging(s: &mut State, l: usize) -> &mut Paging {
    match l {
        LIKE => &mut s.like.paging,
        DETAIL => &mut s.detail.paging,
        _ => &mut s.sys.paging,
    }
}

fn refresh(l: usize) {
    with_state(|s| reset(s, l));
    load(l, true);
}

fn retry(l: usize) {
    let fresh = with_state(|s| {
        let empty = match l {
            LIKE => s.like.entries.is_empty(),
            DETAIL => false,
            _ => s.sys.items.is_empty(),
        };
        let p = paging(s, l);
        if p.phase == FeedPhase::Ready && !empty {
            p.footer = FooterPhase::Idle;
            false
        } else {
            true
        }
    })
    .unwrap_or(true);
    if fresh {
        refresh(l);
    } else {
        load(l, false);
    }
}

// ------------------------------------------------------------------ 取数

fn load(l: usize, fresh: bool) {
    match l {
        LIKE => load_like(fresh),
        DETAIL => load_detail(fresh),
        _ => load_sys(fresh),
    }
}

/// 开始取一页：占住 `loading`、页脚转圈。不能取返回 `None`。
fn begin(s: &mut State, l: usize, fresh: bool) -> Option<u64> {
    let p = paging(s, l);
    if !p.can_load(fresh) {
        return None;
    }
    p.loading = true;
    if !fresh {
        p.footer = FooterPhase::Loading;
    }
    let generation = p.generation;
    publish(s, l);
    Some(generation)
}

/// 「收到的赞」一页（基线 `LikeMeController.customGetData`，不自动重试）。
fn load_like(fresh: bool) {
    let job = with_state(|s| {
        let generation = begin(s, LIKE, fresh)?;
        Some((
            s.like.cursor,
            s.like.cursor_time,
            generation,
            s.rt.clone(),
            s.session.clone(),
        ))
    })
    .flatten();
    let Some((cursor, cursor_time, generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let result = async {
            let ctx = web_context(&session)?;
            let transport = ReqwestTransport::new(TransportConfig::default());
            bili_api::msg::fetch_like_feed(&transport, &ctx, cursor, cursor_time).await
        }
        .await
        .map_err(LoadError::from);
        let _ = slint::invoke_from_event_loop(move || like_loaded(generation, fresh, result));
    });
}

fn like_loaded(generation: u64, fresh: bool, result: Result<LikeFeed, LoadError>) {
    with_state(|s| {
        let list = &mut s.like;
        if list.paging.generation != generation {
            return;
        }
        list.paging.loading = false;
        match result {
            Ok(feed) => {
                if feed.reached_end() {
                    list.paging.end = true;
                }
                let cursor = feed.total.as_ref().and_then(|t| t.cursor.clone());
                list.cursor = cursor.as_ref().and_then(|c| c.id);
                list.cursor_time = cursor.as_ref().and_then(|c| c.time);
                let latest = feed.latest.unwrap_or_default();
                // latest 是服务端独立的未读段，total 不套用未读计数。
                let ids: Vec<Option<i64>> = latest.items.iter().map(|i| i.id).collect();
                let times: Vec<i64> = latest
                    .items
                    .iter()
                    .map(|i| i.like_time.unwrap_or(0))
                    .collect();
                list.unread.add(&ids, &times, latest.last_view_at, true);
                if fresh {
                    list.entries.clear();
                }
                // 新的 latest 接在旧的 latest 后面、total 之前；新的 total 接在最后。
                let split = list.entries.iter().take_while(|e| e.latest).count();
                let new_latest = latest
                    .items
                    .into_iter()
                    .map(|item| LikeEntry { latest: true, item });
                list.entries.splice(split..split, new_latest);
                let total = feed.total.map(|t| t.items).unwrap_or_default();
                list.entries.extend(total.into_iter().map(|item| LikeEntry {
                    latest: false,
                    item,
                }));
                list.paging.ok();
                rebuild_like(s);
            }
            Err(e) => {
                let empty = list.entries.is_empty();
                list.paging.fail(fresh, empty, e.message);
            }
        }
        publish(s, LIKE);
    });
}

/// 点赞详情一页（基线 `LikeDetailController`，首屏自动重试）。
fn load_detail(fresh: bool) {
    let job = with_state(|s| {
        let generation = begin(s, DETAIL, fresh)?;
        Some((
            s.detail.card_id.clone(),
            s.detail.pn,
            s.detail.last_mid.clone(),
            generation,
            s.rt.clone(),
            s.session.clone(),
        ))
    })
    .flatten();
    let Some((card_id, pn, last_mid, generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result = crate::retry::auto_retry(
            "点赞详情",
            fresh,
            |d: &LikeDetail| d.items.is_empty(),
            || {
                let session = session.clone();
                let transport = transport.clone();
                let card_id = card_id.clone();
                let last_mid = last_mid.clone();
                async move {
                    let ctx = web_context(&session)?;
                    let d =
                        bili_api::msg::fetch_like_detail(&transport, &ctx, &card_id, pn, &last_mid)
                            .await?;
                    Ok::<_, LoadError>(d)
                }
            },
        )
        .await;
        let _ = slint::invoke_from_event_loop(move || detail_loaded(generation, fresh, result));
    });
}

fn detail_loaded(generation: u64, fresh: bool, result: Result<LikeDetail, LoadError>) {
    with_state(|s| {
        let list = &mut s.detail;
        if list.paging.generation != generation {
            return;
        }
        list.paging.loading = false;
        match result {
            Ok(detail) => {
                // 基线 `getDataList`：先记卡片，再按最后一人记翻页用的 mid。
                list.card = detail
                    .card
                    .map(|c| {
                        // 基线把可空值直接插进字符串（缺了是「null」）；这里缺了留空。
                        format!(
                            "{}: {}",
                            c.business.unwrap_or_default(),
                            c.title.unwrap_or_default()
                        )
                    })
                    .unwrap_or_default();
                if let Some(mid) = detail.items.last().and_then(|i| i.user.as_ref()?.mid) {
                    list.last_mid = mid.to_string();
                }
                if fresh {
                    list.items.clear();
                    list.rows.clear();
                }
                let page_len = detail.items.len();
                let from = list.items.len();
                list.items.extend(detail.items);
                if msg_rules::like_detail_reached_end(list.items.len(), page_len, list.counts) {
                    list.paging.end = true;
                }
                list.pn += 1;
                let (now, off) = clock();
                list.rows.extend(
                    list.items[from..]
                        .iter()
                        .map(|item| detail_row(item, now, off)),
                );
                list.paging.ok();
                load_images(s, DETAIL);
            }
            Err(e) => {
                list.paging.fail(fresh, list.items.is_empty(), e.message);
            }
        }
        publish(s, DETAIL);
    });
}

/// 系统通知一页（基线 `SysMsgController.customGetData`）：这一轮还没取过
/// 未读数就先取；第一页取回后回写已读游标。
fn load_sys(fresh: bool) {
    let job = with_state(|s| {
        let generation = begin(s, SYS, fresh)?;
        Some((
            s.sys.cursor,
            s.sys.unread.needs_capture(),
            generation,
            s.rt.clone(),
            s.session.clone(),
        ))
    })
    .flatten();
    let Some((cursor, capture, generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        // 进入前的未读数（取失败按 `None`，不猜）。
        let count = if capture {
            match web_context(&session) {
                Ok(ctx) => bili_api::msg::fetch_feed_unread(&transport, &ctx)
                    .await
                    .ok()
                    .map(|u| u.sys_msg),
                Err(_) => None,
            }
        } else {
            None
        };
        let result = crate::retry::auto_retry(
            "系统通知",
            fresh,
            |p: &Vec<SysMsgItem>| p.is_empty(),
            || {
                let session = session.clone();
                let transport = transport.clone();
                async move {
                    let ctx = message_context(&session)?;
                    let items =
                        bili_api::msg::fetch_sys_notify(&transport, &ctx, cursor, SYS_PAGE_SIZE)
                            .await?;
                    Ok::<_, LoadError>(items)
                }
            },
        )
        .await;
        // 第一页回写已读游标（基线 `msgSysUpdateCursor`，失败提示）。
        let mut ack_error = None;
        if let Ok(items) = &result
            && let Some(ack) = msg_rules::sys_msg_cursors(items, cursor.is_none()).ack
        {
            let sent = async {
                let ctx = message_context(&session)?;
                let csrf = ctx
                    .csrf
                    .as_ref()
                    .map(|c| c.expose().clone())
                    .ok_or_else(|| DomainError::new(ErrorKind::Auth, "未登录"))?;
                bili_api::msg::update_sys_cursor(&transport, &ctx, ack, &csrf).await
            }
            .await;
            if let Err(e) = sent {
                ack_error = Some(e.detail().to_owned());
            }
        }
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(e) = ack_error {
                toast(&e);
            }
            sys_loaded(generation, fresh, capture.then_some(count), result);
        });
    });
}

fn sys_loaded(
    generation: u64,
    fresh: bool,
    captured: Option<Option<i64>>,
    result: Result<Vec<SysMsgItem>, LoadError>,
) {
    with_state(|s| {
        let list = &mut s.sys;
        if list.paging.generation != generation {
            return;
        }
        list.paging.loading = false;
        if let Some(count) = captured {
            list.unread.capture(count);
        }
        match result {
            Ok(items) => {
                // 基线 `endIfNullOrEmpty`：空页到底；否则游标取最后一条。
                if items.is_empty() {
                    list.paging.end = true;
                } else {
                    // 基线 `cursor = dataList.last.cursor`：最后一条缺游标时照样置空。
                    list.cursor = msg_rules::sys_msg_cursors(&items, false).next;
                }
                let ids: Vec<Option<i64>> = items.iter().map(|i| i.id).collect();
                list.unread.add(&ids, &vec![0; ids.len()], None, false);
                if fresh {
                    list.items.clear();
                    list.segments.clear();
                    list.rows.clear();
                }
                let mut rows = Vec::with_capacity(items.len());
                for item in items {
                    let segments =
                        bili_api::msg_text::sys_msg_segments(item.content.as_deref().unwrap_or(""));
                    rows.push(sys_row(&item, &segments, &list.unread));
                    list.items.push(item);
                    list.segments.push(segments);
                }
                // 一页一起接上，只排一次。
                list.rows.extend(rows);
                list.paging.ok();
            }
            Err(e) => {
                list.paging.fail(fresh, list.items.is_empty(), e.message);
            }
        }
        publish(s, SYS);
    });
}

// ------------------------------------------------------------------ 行

fn clock() -> (i64, i64) {
    let now = chrono::Local::now();
    (now.timestamp(), i64::from(now.offset().local_minus_utc()))
}

fn thumb(url: &str) -> String {
    if url.is_empty() {
        String::new()
    } else {
        image_url::thumbnail(url, image_url::DEFAULT_QUALITY)
    }
}

fn plain(text: &str) -> Span {
    Span {
        text: text.to_owned(),
        ..Span::default()
    }
}

/// 一条赞要的图：最多 4 个头像 + 右侧图（缩略地址，空串是没有）。
fn like_urls(item: &LikeFeedItem) -> ([String; 4], String) {
    let mut faces: [String; 4] = Default::default();
    for (slot, user) in faces.iter_mut().zip(&item.users) {
        *slot = thumb(user.avatar.as_deref().unwrap_or(""));
    }
    let image = thumb(
        item.item
            .as_ref()
            .and_then(|c| c.image.as_deref())
            .unwrap_or(""),
    );
    (faces, image)
}

/// 一条赞 → 一行（基线 `_buildItem`）。图由 [`fill_like_images`] 填。
fn like_row(
    e: &LikeEntry,
    header: &str,
    unread: &FeedUnreadSnapshot,
    now: i64,
    off: i64,
) -> LikeRow {
    let item = &e.item;
    let content = item.item.clone().unwrap_or_default();
    let first = item.users.first().cloned().unwrap_or_default();
    let mut title = vec![Span {
        text: first.nickname.unwrap_or_default(),
        link: NAME_LINK.to_owned(),
        ..Span::default()
    }];
    if let Some(n) = item.counts.filter(|n| *n > 1) {
        title.push(plain(&format!(" 等{n}人")));
    }
    title.push(plain(&format!(
        " 赞了我的{}",
        content.business.unwrap_or_default()
    )));
    LikeRow {
        header: header.into(),
        title: reply_text::model(title),
        fresh: item.id.is_some_and(|id| unread.contains(id)),
        face_count: i32::try_from(item.users.len().min(4)).unwrap_or(0),
        subtitle: content.title.unwrap_or_default().into(),
        time: display_format::relative_date(item.like_time.unwrap_or(0), now, off).into(),
        has_image: content.image.is_some_and(|i| !i.is_empty()),
        notice_off: item.notice_state == Some(1),
        ..Default::default()
    }
}

/// 按当前条目重建整张表（分段标题跟着第一条走，删除 / 翻页后要重排）。
fn rebuild_like(s: &State) {
    let (now, off) = clock();
    let list = &s.like;
    let mut rows = Vec::with_capacity(list.entries.len());
    // 删掉的那行调用方已从 `rows` 里拿掉，这里只会多不会少；保险起见截掉多余的尾巴。
    while list.rows.row_count() > list.entries.len() {
        list.rows.remove(list.rows.row_count() - 1);
    }
    for (i, e) in list.entries.iter().enumerate() {
        let first_of_section = i == 0 || list.entries[i - 1].latest != e.latest;
        let header = match (first_of_section, e.latest) {
            (true, true) => "最新",
            (true, false) => "累计",
            _ => "",
        };
        rows.push(like_row(e, header, &list.unread, now, off));
    }
    // 只改真变了的行、接上新的，不整个换掉：整个换掉的话槽位和量过的高度全丢，
    // 翻页时看着的内容会跳（#938）。图先沿用这一格原来的，下面 `load_images` 按地址补对。
    let model = &list.rows;
    let old = model.row_count();
    let mut tail = Vec::new();
    for (i, mut row) in rows.into_iter().enumerate() {
        let Some(prev) = (i < old).then(|| model.row_data(i)).flatten() else {
            tail.push(row);
            continue;
        };
        // 标题是新建的模型，按指针比永远不等，所以只比会变的那几项（分段标题、
        // 本次新消息、不再通知、时间……）。删除时那一行调用方已经拿掉了。
        let same = row.header == prev.header
            && row.fresh == prev.fresh
            && row.notice_off == prev.notice_off
            && row.face_count == prev.face_count
            && row.has_image == prev.has_image
            && row.subtitle == prev.subtitle
            && row.time == prev.time;
        if !same {
            row.face0 = prev.face0;
            row.face1 = prev.face1;
            row.face2 = prev.face2;
            row.face3 = prev.face3;
            row.image = prev.image;
            model.set_row_data(i, row);
        }
    }
    model.extend(tail);
    load_images(s, LIKE);
}

fn detail_row(item: &LikeDetailItem, now: i64, off: i64) -> LikeUserRow {
    let user = item.user.clone().unwrap_or_default();
    LikeUserRow {
        name: user.nickname.unwrap_or_default().into(),
        time: display_format::relative_date(item.like_time.unwrap_or(0), now, off).into(),
        ..Default::default()
    }
}

/// 系统通知一条 → 一行。链接片段的 `link` 是片段下标。
fn sys_row(
    item: &SysMsgItem,
    segments: &[SysMsgSegment],
    unread: &FeedUnreadSnapshot,
) -> SysMsgRow {
    let spans = segments
        .iter()
        .enumerate()
        .map(|(k, seg)| Span {
            text: seg.text.clone(),
            link: if seg.link.is_some() {
                k.to_string()
            } else {
                String::new()
            },
            ..Span::default()
        })
        .collect();
    SysMsgRow {
        // 基线 `"${item.title}"`：缺了是「null」；这里缺了留空。
        title: item.title.clone().unwrap_or_default().into(),
        fresh: item.id.is_some_and(|id| unread.contains(id)),
        content: reply_text::model(spans),
        time: item.time_at.clone().unwrap_or_default().into(),
    }
}

// ------------------------------------------------------------------ 图

/// 当前列表每一行要的图地址：（行, 槽位, 地址）。槽位 0–3 头像、4 右侧图。
fn image_slots(s: &State, l: usize) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    match l {
        LIKE => {
            for (i, e) in s.like.entries.iter().enumerate() {
                let (faces, image) = like_urls(&e.item);
                for (k, url) in faces.into_iter().enumerate() {
                    if !url.is_empty() {
                        out.push((i, k, url));
                    }
                }
                if !image.is_empty() {
                    out.push((i, 4, image));
                }
            }
        }
        DETAIL => {
            for (i, item) in s.detail.items.iter().enumerate() {
                let url = thumb(
                    item.user
                        .as_ref()
                        .and_then(|u| u.avatar.as_deref())
                        .unwrap_or(""),
                );
                if !url.is_empty() {
                    out.push((i, 0, url));
                }
            }
        }
        _ => {}
    }
    out
}

/// 填图：缓存里有的当场填，没有的取回来后按地址再找一遍（删除后行号会挪）。
fn load_images(s: &State, l: usize) {
    let generation = match l {
        LIKE => s.like.paging.generation,
        _ => s.detail.paging.generation,
    };
    let mut missing: Vec<String> = Vec::new();
    for (_, _, url) in image_slots(s, l) {
        if let Some(px) = s.covers.cached(&url) {
            put_image(s, l, &url, &Image::from_rgba8(px));
        } else if !missing.contains(&url) {
            missing.push(url);
        }
    }
    for url in missing {
        let covers = s.covers.clone();
        s.rt.spawn(async move {
            if let Some(px) = covers.load(&url).await {
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| {
                        let current = match l {
                            LIKE => s.like.paging.generation,
                            _ => s.detail.paging.generation,
                        };
                        if current == generation {
                            put_image(s, l, &url, &Image::from_rgba8(px));
                        }
                    });
                });
            }
        });
    }
}

fn put_image(s: &State, l: usize, url: &str, image: &Image) {
    for (row, slot, u) in image_slots(s, l) {
        if u != url {
            continue;
        }
        match l {
            LIKE => {
                let Some(mut r) = s.like.rows.row_data(row) else {
                    continue;
                };
                match slot {
                    0 => r.face0 = image.clone(),
                    1 => r.face1 = image.clone(),
                    2 => r.face2 = image.clone(),
                    3 => r.face3 = image.clone(),
                    _ => r.image = image.clone(),
                }
                s.like.rows.set_row_data(row, r);
            }
            _ => {
                let Some(mut r) = s.detail.rows.row_data(row) else {
                    continue;
                };
                r.face = image.clone();
                s.detail.rows.set_row_data(row, r);
            }
        }
    }
}

// ------------------------------------------------------------------ 发布

fn publish(s: &State, l: usize) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<MsgLike>();
    match l {
        LIKE => {
            let p = &s.like.paging;
            ui.set_items(s.like.rows.source());
            ui.set_phase(p.phase);
            ui.set_error(p.error.as_str().into());
            ui.set_footer(p.footer);
            ui.set_footer_error(p.footer_error.as_str().into());
            ui.set_scroll_token(p.scroll_token);
        }
        DETAIL => {
            let p = &s.detail.paging;
            ui.set_detail_card(s.detail.card.as_str().into());
            ui.set_detail_items(s.detail.rows.source());
            ui.set_detail_phase(p.phase);
            ui.set_detail_error(p.error.as_str().into());
            ui.set_detail_footer(p.footer);
            ui.set_detail_footer_error(p.footer_error.as_str().into());
            ui.set_detail_scroll_token(p.scroll_token);
        }
        _ => {
            let p = &s.sys.paging;
            ui.set_sys_items(s.sys.rows.source());
            ui.set_sys_phase(p.phase);
            ui.set_sys_error(p.error.as_str().into());
            ui.set_sys_footer(p.footer);
            ui.set_sys_footer_error(p.footer_error.as_str().into());
            ui.set_sys_scroll_token(p.scroll_token);
        }
    }
}

fn publish_overlay(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<MsgLike>();
    let menu: Vec<SharedString> = match s.menu {
        Some(Pending::Like(latest, id)) => {
            let notice = like_entry(s, latest, id).is_some_and(|e| e.item.notice_state == Some(0));
            vec![
                "删除".into(),
                if notice {
                    "不再通知"
                } else {
                    "接收通知"
                }
                .into(),
            ]
        }
        _ => Vec::new(),
    };
    ui.set_menu_items(ModelRc::new(VecModel::from(menu)));
    let (title, text) = match s.confirm {
        Some((Pending::Like(..), Action::Delete)) => (
            "删除",
            "该条通知删除后，当有新点赞时会重新出现在列表，是否继续？",
        ),
        Some((Pending::Like(..), Action::Notice(_))) => (
            "不再通知",
            "这条内容的点赞将不再通知，但仍可在列表内查看，是否继续？",
        ),
        Some((Pending::Sys(_), _)) => ("确定删除该通知?", ""),
        None => ("", ""),
    };
    ui.set_confirm_title(title.into());
    ui.set_confirm_text(text.into());
}

fn like_entry(s: &State, latest: bool, id: i64) -> Option<&LikeEntry> {
    s.like
        .entries
        .iter()
        .find(|e| e.latest == latest && e.item.id == Some(id))
}

// ------------------------------------------------------------------ 点击

fn like_at(i: i32) -> Option<LikeEntry> {
    let i = usize::try_from(i).ok()?;
    with_state(|s| s.like.entries.get(i).cloned()).flatten()
}

fn clicked(l: usize, i: i32) {
    if l != LIKE {
        return;
    }
    let Some(e) = like_at(i) else {
        return;
    };
    let item = e.item;
    let uri = item.item.as_ref().and_then(|c| c.native_uri.as_deref());
    let tap = msg_nav::like_tap(item.counts, uri);
    match tap.kind {
        LikeTapKind::Detail => {
            // 基线 `item.id!`：缺 id 时进不去（会抛异常），这里不动。
            if let Some(id) = item.id {
                open_detail(id.to_string(), tap.uri, item.counts.unwrap_or(0));
            }
        }
        LikeTapKind::Open => {
            if let Some(uri) = tap.uri {
                crate::link::push_from_url(&uri);
            }
        }
        LikeTapKind::None => {}
    }
}

fn face_clicked(l: usize, i: i32) {
    let Ok(i) = usize::try_from(i) else {
        return;
    };
    let mid = with_state(|s| match l {
        // 只有单人时头像可点（多人是叠放的小头像，基线不可点）。
        LIKE => s
            .like
            .entries
            .get(i)
            .filter(|e| e.item.users.len() == 1)
            .and_then(|e| e.item.users.first()?.mid),
        DETAIL => s.detail.items.get(i).and_then(|d| d.user.as_ref()?.mid),
        _ => None,
    })
    .flatten();
    if let Some(mid) = mid {
        crate::nav::open_space(mid);
    }
}

/// 点赞详情顶部卡片：按原条目的链接跳（基线只在 `uri` 有效时带过来）。
fn card_clicked() {
    let uri = with_state(|s| s.detail.uri.clone()).flatten();
    if let Some(uri) = uri {
        crate::link::push_from_url(&uri);
    }
}

/// 系统通知正文里的链接（`link` 是片段下标）。
fn sys_link(i: i32, link: &str) {
    let (Ok(i), Ok(k)) = (usize::try_from(i), link.parse::<usize>()) else {
        return;
    };
    let target = with_state(|s| s.sys.segments.get(i)?.get(k)?.link.clone()).flatten();
    match target {
        Some(SysMsgLink::Url(url)) => {
            crate::link::push_from_url(&url);
        }
        Some(SysMsgLink::Video { bvid, .. }) => crate::nav::open_video(&bvid),
        Some(SysMsgLink::Dynamic(id)) => crate::dyn_detail::open_id(&id),
        None => {}
    }
}

/// 右上角「设置」：「收到的赞」的通知设置（#559）。
fn settings() {
    crate::whisper::msg_setting::open(bili_domain::im::setting_page_type::OLD_RECEIVE_LIKE);
}

// ------------------------------------------------------------------ 菜单与确认

fn long_pressed(l: usize, i: i32) {
    let Ok(i) = usize::try_from(i) else {
        return;
    };
    with_state(|s| {
        match l {
            LIKE => {
                let Some(e) = s.like.entries.get(i) else {
                    return;
                };
                let Some(id) = e.item.id else {
                    return;
                };
                s.menu = Some(Pending::Like(e.latest, id));
            }
            SYS => {
                let Some(id) = s.sys.items.get(i).and_then(|m| m.id) else {
                    return;
                };
                s.confirm = Some((Pending::Sys(id), Action::Delete));
            }
            _ => return,
        }
        publish_overlay(s);
    });
}

fn menu_pick(k: i32) {
    let action = with_state(|s| {
        let pending = s.menu.take()?;
        let Pending::Like(latest, id) = pending else {
            publish_overlay(s);
            return None;
        };
        let notice = like_entry(s, latest, id).is_some_and(|e| e.item.notice_state == Some(0));
        // 基线：「删除」先确认；「不再通知」先确认，「接收通知」直接发。
        let action = match k {
            0 => {
                s.confirm = Some((pending, Action::Delete));
                None
            }
            1 if notice => {
                s.confirm = Some((pending, Action::Notice(1)));
                None
            }
            1 => Some((pending, Action::Notice(0))),
            _ => None,
        };
        publish_overlay(s);
        action
    })
    .flatten();
    if let Some((pending, action)) = action {
        run(pending, action);
    }
}

fn close_menu() {
    with_state(|s| {
        s.menu = None;
        publish_overlay(s);
    });
}

fn confirm_cancel() {
    with_state(|s| {
        s.confirm = None;
        publish_overlay(s);
    });
}

fn confirm_accept() {
    let job = with_state(|s| {
        let job = s.confirm.take();
        publish_overlay(s);
        job
    })
    .flatten();
    if let Some((pending, action)) = job {
        run(pending, action);
    }
}

pub fn overlay_open() -> bool {
    with_state(|s| s.menu.is_some() || s.confirm.is_some()).unwrap_or(false)
}

pub fn close_overlay() {
    with_state(|s| {
        s.menu = None;
        s.confirm = None;
        publish_overlay(s);
    });
}

/// 发写请求，成功后改列表（基线 `onRemove` / `onSetNotice`）。
fn run(pending: Pending, action: Action) {
    let job = with_state(|s| (s.rt.clone(), s.session.clone()));
    let Some((rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result = async {
            match (pending, action) {
                (Pending::Like(_, id), Action::Delete) => {
                    let ctx = web_context(&session)?;
                    // id 按字符串过去：服务端对它既可能回整数也可能回字符串（#166）。
                    bili_api::msg::del_msg_feed(&transport, &ctx, LIKE_DEL_TP, &id.to_string())
                        .await
                }
                (Pending::Like(_, id), Action::Notice(state)) => {
                    let ctx = web_context(&session)?;
                    bili_api::msg::set_notice(&transport, &ctx, &id.to_string(), state).await
                }
                (Pending::Sys(id), _) => {
                    let ctx = message_context(&session)?;
                    bili_api::msg::del_sys_msg(&transport, &ctx, &id.to_string()).await
                }
            }
        }
        .await;
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok(()) => {
                with_state(|s| applied(s, pending, action));
                toast(if action == Action::Delete {
                    "删除成功"
                } else {
                    "设置成功"
                });
            }
            Err(e) => {
                crate::login::note_error_code(e.code());
                toast(e.detail());
            }
        });
    });
}

fn applied(s: &mut State, pending: Pending, action: Action) {
    match (pending, action) {
        (Pending::Like(latest, id), action) => {
            let Some(i) = s
                .like
                .entries
                .iter()
                .position(|e| e.latest == latest && e.item.id == Some(id))
            else {
                return;
            };
            match action {
                Action::Delete => {
                    s.like.entries.remove(i);
                    s.like.rows.remove(i);
                }
                Action::Notice(state) => s.like.entries[i].item.notice_state = Some(state),
            }
            rebuild_like(s);
            publish(s, LIKE);
        }
        (Pending::Sys(id), _) => {
            if let Some(i) = s.sys.items.iter().position(|m| m.id == Some(id)) {
                s.sys.items.remove(i);
                s.sys.segments.remove(i);
                s.sys.rows.remove(i);
            }
            publish(s, SYS);
        }
    }
}

// ------------------------------------------------------------------ 调试

/// `KK_NAV` 的调试动作，认得返回真。见模块文档。
pub fn debug_run(action: &str) -> bool {
    let current = || {
        window().map_or(LIKE, |app| match app.get_page() {
            DETAIL_PAGE => DETAIL,
            SYS_PAGE => SYS,
            _ => LIKE,
        })
    };
    let num = |v: &str| v.parse::<i32>().ok();
    match action {
        "like-me" => open_like(),
        "sys-msg" => open_sys(),
        "msg-like-ok" => confirm_accept(),
        "msg-like-card" => card_clicked(),
        _ => {
            if let Some(v) = action.strip_prefix("like-detail=") {
                let (id, counts) = v.split_once('-').unwrap_or((v, "0"));
                open_detail(id.to_owned(), None, counts.parse().unwrap_or(0));
                return true;
            }
            let Some(rest) = action.strip_prefix("msg-like-") else {
                return false;
            };
            let Some((key, val)) = rest.split_once('=') else {
                return false;
            };
            match (key, num(val)) {
                ("open", Some(n)) => clicked(current(), n),
                ("face", Some(n)) => face_clicked(current(), n),
                ("press", Some(n)) => long_pressed(current(), n),
                ("pick", Some(n)) => menu_pick(n),
                ("link", _) => {
                    if let Some((n, k)) = val.split_once('-')
                        && let Some(n) = num(n)
                    {
                        sys_link(n, k);
                    }
                }
                _ => eprintln!("[msg_like] 不认识的调试动作：{action}"),
            }
        }
    }
    true
}
