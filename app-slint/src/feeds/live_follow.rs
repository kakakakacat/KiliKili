//! 关注的直播页（#575，EPIC #355 模块 9）。
//!
//! 对应基线 `v0.1.0:lib/pages/live_follow/`（`LiveFollowPage` /
//! `LiveFollowController` / `LiveCardVFollow`）。入口：首页直播「我的关注」区块
//! 的「查看更多」与末尾「>」、动态页 UP 横条的「直播关注」（长按 / 右键）。
//!
//! - **取数**：`bili_api::live::fetch_follow`（`/xlive/web-ucenter/user/following`，
//!   主账号，主机换成直播主机，同基线 `RustLive._context(Api.liveFollow)`），页码
//!   从 1 起；只含正在直播的（解析时已按 `live_status == 1` 过滤）。
//! - **到底**：基线 `checkIsEnd` 是「已加载条数 ≥ `live_count`」、缺失不判，与
//!   分区二级列表的 `count` 同一条规则，直接用
//!   `bili_domain::live::live_feed_reached_end(Second { count: live_count })`；
//!   空的一屏由 `Pager` 判到底（基线 `endIfNullOrEmpty`）。
//! - **标题**：每屏回来都按 `live_count` 换成「N人正在直播」，没给时「关注直播」。
//! - **卡片**：封面 `room_cover`、标题、主播，左上「`text_small`围观」，右下分区名；
//!   点卡片进直播间（`live_room::open_live_room`），房间号缺失不响应。
//!
//! 与基线的差别：卡片长按 / 右键「保存封面」没做；下一页失败时
//! 页脚显示原因、可点重试（基线静默）。
//!
//! 调试（`KK_NAV`）：`live-follow` 打开，`live-follow-more` 取下一页，
//! `live-follow-card=n` 点第 n 张卡；首页区块见 `feeds.rs` 的 `debug_run`。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::live::{
    LiveFeedEndHint, LiveFollowItem, LiveFollowingPage, live_feed_reached_end,
};
use slint::{ComponentHandle, Weak};
use tokio::runtime::Handle;

use super::{CardData, cover_url, set_cover, to_card};
use crate::covers::Covers;
use crate::feed_slots::{self, FeedList};
use crate::pager::{Outcome, Pager, Ticket};
use crate::retry::LoadError;
use crate::session::{Session, api};
use crate::{AppWindow, FeedPhase, FeedSlots, FooterPhase, LiveFollow};

/// 页号（`app.slint` 的 `page`）。
pub const PAGE: i32 = 74;

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    /// 每次打开加一，对不上的回调丢掉。
    generation: u64,
    pager: Pager,
    model: Rc<FeedList>,
    /// 每张卡的房间号，与 `model` 同序。
    rooms: Vec<Option<i64>>,
    scroll_token: i32,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let model = FeedList::attach(&app.global::<FeedSlots>(), feed_slots::LIVE_FOLLOW);
    let ui = app.global::<LiveFollow>();
    ui.set_items(model.items());
    ui.on_tap_card(|i| tap_card(usize::try_from(i).unwrap_or(usize::MAX)));
    ui.on_load_more(load_more);
    ui.on_retry(retry);
    ui.on_refresh(refresh);
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        generation: 0,
        pager: Pager::default(),
        model,
        rooms: Vec::new(),
        scroll_token: 0,
    }));
}

/// 打开关注的直播页（基线 `Get.to(const LiveFollowPage())`）：每次都是新的一页。
pub fn open() {
    let job = with_state(|s| {
        s.generation += 1;
        s.pager = Pager::default();
        s.model.set_vec(Vec::new());
        s.rooms.clear();
        let ticket = s.pager.refresh();
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<LiveFollow>();
            ui.set_title("关注直播".into());
            ui.set_phase(FeedPhase::Loading);
            ui.set_footer(FooterPhase::Idle);
            s.scroll_token = s.scroll_token.wrapping_add(1).max(1);
            ui.set_scroll_top_token(s.scroll_token);
        }
        fetch_job(s, ticket)
    });
    crate::nav::open_page(PAGE);
    if let Some(job) = job {
        start(job);
    }
}

fn load_more() {
    let job = with_state(|s| {
        let ticket = s.pager.more()?;
        if let Some(app) = s.window.upgrade() {
            app.global::<LiveFollow>().set_footer(FooterPhase::Loading);
        }
        Some(fetch_job(s, ticket))
    })
    .flatten();
    if let Some(job) = job {
        start(job);
    }
}

/// 下拉刷新（基线 `refreshIndicator(onRefresh)`）：页码回到起点重取首屏。
fn refresh() {
    let job = with_state(|s| {
        let ticket = s.pager.refresh();
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<LiveFollow>();
            ui.set_phase(FeedPhase::Loading);
            ui.set_footer(FooterPhase::Idle);
        }
        fetch_job(s, ticket)
    });
    if let Some(job) = job {
        start(job);
    }
}

/// 整页错误或空态的「重试」重取首屏（基线 `HttpError(onReload)`）；页脚的
/// 「重试」重发下一页。
fn retry() {
    let job = with_state(|s| {
        if s.pager.has_first() && s.model.row_count() > 0 {
            return None;
        }
        let ticket = s.pager.refresh();
        if let Some(app) = s.window.upgrade() {
            app.global::<LiveFollow>().set_phase(FeedPhase::Loading);
        }
        Some(fetch_job(s, ticket))
    })
    .flatten();
    match job {
        Some(job) => start(job),
        None => load_more(),
    }
}

struct Fetch {
    generation: u64,
    ticket: Ticket,
    rt: Handle,
    session: Arc<Session>,
}

fn fetch_job(s: &State, ticket: Ticket) -> Fetch {
    Fetch {
        generation: s.generation,
        ticket,
        rt: s.rt.clone(),
        session: s.session.clone(),
    }
}

fn start(job: Fetch) {
    let Fetch {
        generation,
        ticket,
        rt,
        session,
    } = job;
    rt.spawn(async move {
        let anon = session.get().await;
        let mut ctx = session.context(&anon, api::LIVE_FOLLOW);
        bili_api::defaults::LIVE_BASE_URL.clone_into(&mut ctx.base_url);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result = bili_api::live::fetch_follow(&transport, &ctx, ticket.page)
            .await
            .map(Fetched::from)
            .map_err(LoadError::from);
        let _ = slint::invoke_from_event_loop(move || finish(generation, ticket, result));
    });
}

/// 跨线程传回来的一页（`VideoCard` 里有 `Image`，不是 `Send`）。
struct Fetched {
    live_count: Option<i64>,
    cards: Vec<CardData>,
    rooms: Vec<Option<i64>>,
}

impl From<LiveFollowingPage> for Fetched {
    fn from(page: LiveFollowingPage) -> Self {
        Self {
            live_count: page.live_count,
            cards: page.items.iter().map(follow_card).collect(),
            rooms: page.items.iter().map(|c| c.roomid).collect(),
        }
    }
}

/// 一条关注 → 卡片（基线 `LiveCardVFollow`）。
fn follow_card(item: &LiveFollowItem) -> CardData {
    CardData {
        title: item.title.clone().unwrap_or_default(),
        up_name: item.uname.clone().unwrap_or_default(),
        // 基线 `CoverWatchedPill(watched: '${textSmall}围观')`，缺失不显示。
        view: item
            .text_small
            .as_deref()
            .map(|t| format!("{t}围观"))
            .unwrap_or_default(),
        danmaku: String::new(),
        duration: String::new(),
        // 基线 `liveMeta(areaName)`。
        date: item.area_name.clone().unwrap_or_default(),
        badge: String::new(),
        corner: String::new(),
        corner_error: false,
        follow_stat: false,
        cover_url: cover_url(item.room_cover.as_deref()),
        bvid: String::new(),
    }
}

fn finish(generation: u64, ticket: Ticket, result: Result<Fetched, LoadError>) {
    with_state(|s| {
        if s.generation != generation {
            return;
        }
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let ui = app.global::<LiveFollow>();
        let outcome = s.pager.finish(
            ticket,
            result.as_ref().map(|f| (f.cards.len(), 1)).map_err(|_| ()),
        );
        match (outcome, result) {
            (Outcome::Replace | Outcome::Append, Ok(f)) => {
                // 基线 `getDataList`：每屏都按 `liveCount` 换标题。
                ui.set_title(
                    f.live_count
                        .map_or_else(|| "关注直播".to_owned(), |n| format!("{n}人正在直播"))
                        .into(),
                );
                let replace = outcome == Outcome::Replace;
                let loaded = if replace {
                    f.cards.len()
                } else {
                    s.model.row_count() + f.cards.len()
                };
                // 基线 `checkIsEnd`：只在非空时看（空页 Pager 已判到底）。
                if !f.cards.is_empty()
                    && live_feed_reached_end(
                        LiveFeedEndHint::Second {
                            count: f.live_count,
                        },
                        ticket.first,
                        loaded,
                    )
                {
                    s.pager.mark_end();
                }
                let from = if replace {
                    s.model
                        .set_vec(f.cards.into_iter().map(to_card).collect::<Vec<_>>());
                    s.rooms = f.rooms;
                    0
                } else {
                    let from = s.model.row_count();
                    for card in f.cards {
                        s.model.push(to_card(card));
                    }
                    s.rooms.extend(f.rooms);
                    from
                };
                ui.set_phase(FeedPhase::Ready);
                ui.set_footer(if s.pager.is_end() {
                    FooterPhase::End
                } else {
                    FooterPhase::Idle
                });
                load_covers(s, from);
            }
            (Outcome::FirstFailed, Err(e)) => {
                s.model.set_vec(Vec::new());
                s.rooms.clear();
                ui.set_phase(FeedPhase::Error);
                ui.set_error(e.message.into());
            }
            (Outcome::MoreFailed, Err(e)) => {
                ui.set_footer(FooterPhase::Error);
                ui.set_footer_error(e.message.into());
            }
            _ => {}
        }
    });
}

/// 给 `from` 之后的卡片取封面。
fn load_covers(s: &State, from: usize) {
    for row in from..s.model.row_count() {
        let Some(card) = s.model.row_data(row) else {
            continue;
        };
        let url = card.cover_url.to_string();
        if url.is_empty() {
            continue;
        }
        if let Some(px) = s.covers.cached(&url) {
            set_cover(&s.model, row, &url, &px);
            continue;
        }
        let covers = s.covers.clone();
        let generation = s.generation;
        s.rt.spawn(async move {
            if let Some(px) = covers.load(&url).await {
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| {
                        if s.generation == generation {
                            set_cover(&s.model, row, &url, &px);
                        }
                    });
                });
            }
        });
    }
}

/// 点第 `i` 张卡（基线 `PageUtils.toLiveRoom(liveItem.roomid)`）。
fn tap_card(i: usize) {
    let room = with_state(|s| s.rooms.get(i).copied().flatten()).flatten();
    if let Some(room) = room {
        crate::live_room::open_live_room(room);
    }
}

/// 调试（`KK_NAV`）。认得就返回 `true`。
pub fn debug_run(action: &str) -> bool {
    let Some(rest) = action.strip_prefix("live-follow") else {
        return false;
    };
    if rest.is_empty() {
        open();
    } else if rest == "-more" {
        load_more();
    } else if let Some(n) = rest.strip_prefix("-card=").and_then(|n| n.parse().ok()) {
        tap_card(n);
    } else {
        return super::debug_follow_strip(rest);
    }
    true
}
