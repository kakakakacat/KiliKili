//! 首页的列表标签：直播（#342）、热门（#335）、推荐（#336）、分区（#340）。取数、分页、
//! 把结果搬上 UI 线程。
//!
//! 接口、解析、过滤都是现成的 Rust（基线走的也是它们）：
//! 热门是 `bili_api::video_feed::fetch_hot`，推荐是
//! `bili_api::video_rcmd::fetch`（含「攒够一屏」），分区是
//! `video_feed::fetch_rank` / `pgc::fetch_rank`，分区表是
//! `bili_domain::rank_zone`，直播是 `bili_api::live::fetch_index` /
//! `fetch_second_list`（到底判断在 `bili_domain::live`）。这里只有宿主的活：
//! 何时发请求、结果怎么变成卡片。
//!
//! 线程模型：请求与封面解码在 tokio 运行时上跑；状态（分页、列表模型）只在
//! UI 线程上动，放在 thread_local 里。跨线程只传 `Send` 的数据（[`CardData`]、
//! 像素），由 `slint::invoke_from_event_loop` 投递回来。

pub mod live_area;
pub mod live_area_detail;
pub mod live_feedback;
pub mod live_follow;
pub mod live_search;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use bili_api::transport_reqwest::ReqwestTransport;
use bili_api::video_rcmd::{AppSigning, RcmdRequest};
use bili_api::{live, pgc, video_feed, video_rcmd};
use bili_core::{display_format, image_url};
use bili_domain::live::{LiveFeedEndHint, LiveFollowSection, LiveRoomCard, live_feed_reached_end};
use bili_domain::pgc::PgcRankItem;
use bili_domain::rank_zone::{self, RankSource};
use bili_domain::video_feed::{FeedFilter, FeedVideoItem};
use bili_domain::video_rcmd::{
    BANNER_LIMIT, RcmdItem, RcmdSource, banner, grid_allows, keep_last_count,
};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;
use virtual_list::{Config, Sizing};

use crate::covers::{Covers, Pixels};
use crate::feed_slots::{self, FeedList};
use crate::pager::{Outcome, Pager, Ticket};
use crate::retry::LoadError;
use crate::session::{Session, api};
use crate::slots::SlotList;
use crate::{
    AppWindow, FeedPhase, FeedSlots, FooterPhase, HotFeed, LiveFeed, LiveFollowUp, RankFeed,
    RankZoneView, RcmdFeed, VideoCard,
};

/// 热门每页条数。与基线的 `HotController`（`ps: 20`）一致。
const HOT_PAGE_SIZE: i64 = 20;

/// 「已关注的 UP 主不受过滤」（基线 `Pref.exemptFilterForFollowed`）。
/// 过滤阈值与「保留上次内容」也都按设置走（推荐流设置 #616），每次请求时读。
const KEY_EXEMPT_FOLLOWED: &str = "exemptFilterForFollowed";
/// 下拉刷新时保留上次内容（基线 `Pref.enableSaveLastData`）。
const KEY_SAVE_LAST_DATA: &str = "enableSaveLastData";

/// 首屏等页面上报「一屏放几张」最多等多久，超时就按单次请求处理。与
/// 基线 `RcmdController._capacityWait` 一致。
const CAPACITY_WAIT: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Live,
    Hot,
    Rcmd,
    /// 分区页的第 n 个分区（`rank_zone::ZONES` 的下标）。
    Rank(usize),
}

struct Feed {
    banner_ids: Vec<SharedString>,
    pager: Pager,
    /// 只摆可见区附近的几行（#938）。
    model: Rc<FeedList>,
    /// 页面上报的一屏容量；推荐刷新时作为 `min_count`。
    capacity: usize,
    /// 推荐的首屏是否已经发出（等容量或超时，二者先到者触发）。
    started: bool,
}

/// 直播页除列表之外的状态：选了哪个分区、哪个排序，封面还是首帧。
/// 对应基线 `LiveController` 的 areaIndex / areaId / sortType 那几个字段。
#[derive(Default)]
struct LiveSel {
    /// 顶部分区入口（不含打头的「推荐」）。
    entrances: Vec<AreaIds>,
    /// 0 是「推荐」，i 是 `entrances[i - 1]`。
    area: usize,
    /// 当前分区的排序标签，与界面上的 `tags` 同序。
    sort_types: Vec<Option<String>>,
    sort_type: Option<String>,
    first_frame: bool,
    /// 每张卡的房间号（#577），与列表模型同序；点卡片据此进直播间。
    rooms: Vec<Option<i64>>,
    /// 每张卡的 `(封面, 首帧)` 地址，与列表模型同序；切换时据此换图。
    covers: Vec<(String, String)>,
    /// 每张卡的「不感兴趣」反馈（#576），与列表模型同序。
    feedback: Vec<live_feedback::Entry>,
    scroll_token: i32,
    /// 「我的关注」横条里每个人的 `(房间号, mid)`，与 [`State::follow_ups`] 同序。
    follow: Vec<(Option<i64>, Option<i64>)>,
    follow_token: i32,
}

impl LiveSel {
    /// 当前选中的分区；「推荐」为 `None`。
    fn area_ids(&self) -> Option<AreaIds> {
        self.area
            .checked_sub(1)
            .and_then(|i| self.entrances.get(i).copied())
    }
}

struct State {
    live: Feed,
    live_sel: LiveSel,
    /// 「我的关注」横条，只摆可见区附近的几个（#938）。
    follow_ups: Rc<SlotList<LiveFollowUp>>,
    hot: Feed,
    rcmd: Feed,
    /// 与 `rank_zone::ZONES` 一一对应。
    rank: Vec<Feed>,
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
}

impl State {
    /// 下标来自界面（`RankFeed` 的回调），越界时返回 `None`。
    fn feed(&mut self, kind: Kind) -> Option<&mut Feed> {
        match kind {
            Kind::Live => Some(&mut self.live),
            Kind::Hot => Some(&mut self.hot),
            Kind::Rcmd => Some(&mut self.rcmd),
            Kind::Rank(i) => self.rank.get_mut(i),
        }
    }
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    /// 调试出图用（`KK_LIVE_AREA`）：顶部入口第一次回来后选中第 n 个。
    static DEBUG_LIVE_AREA: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
}

/// 见 `main.rs` 的 `KK_LIVE_AREA`。
pub fn debug_select_live_area(n: i32) {
    DEBUG_LIVE_AREA.set(Some(n));
}

/// 直播的一次请求取哪条接口。
#[derive(Debug, Clone, Default)]
struct LiveQuery {
    /// `None` 是「推荐」（首页推荐接口），否则是分区二级列表。
    area: Option<AreaIds>,
    sort_type: Option<String>,
    /// 分区模式下刷新时顺带重取顶部入口（基线 `onRefresh` → `queryTop`）。
    refresh_top: bool,
    /// 换了分区或排序：新列表回来后回到顶部（基线 `_jumpToListTop`）。
    to_top: bool,
}

/// 一次请求要做什么。
#[derive(Debug, Clone)]
struct Job {
    kind: Kind,
    ticket: Ticket,
    /// 推荐：攒够多少条。0 = 单次请求。
    min_count: usize,
    /// 推荐的「补满一屏」：结果追加在末尾，不是替换。
    top_up: bool,
    /// 只有直播用。
    live: Option<LiveQuery>,
}

/// 跨线程传回来的卡片数据（`VideoCard` 里有 `Image`，不是 `Send`）。
#[derive(Debug, Clone)]
pub(crate) struct CardData {
    title: String,
    up_name: String,
    view: String,
    danmaku: String,
    duration: String,
    date: String,
    badge: String,
    /// 封面右下角的标签（「合作」「充电专属」）与它是不是警示色。
    corner: String,
    corner_error: bool,
    follow_stat: bool,
    cover_url: String,
    /// 点击进详情页的 BV 号；空串 = 这张卡暂时没有去处（#369）。
    bvid: String,
}

struct Fetched {
    banner_len: usize,
    cards: Vec<CardData>,
    consumed: i64,
    live: Option<LiveExtra>,
}

/// 分区入口在接口里的身份：`(area_v2_id, area_v2_parent_id)`。
type AreaIds = (Option<i64>, Option<i64>);

/// 直播一屏除卡片之外带回来的东西。
struct LiveExtra {
    hint: LiveFeedEndHint,
    /// 每张卡的房间号，与 `cards` 同序。
    rooms: Vec<Option<i64>>,
    /// 每张卡的 `(封面, 首帧)`，与 `cards` 同序。
    covers: Vec<(String, String)>,
    /// 每张卡的「不感兴趣」反馈，与 `cards` 同序。
    feedback: Vec<live_feedback::Entry>,
    /// 新的顶部分区入口：`(名字, area_v2_id, area_v2_parent_id)`。只有刷新
    /// 时才有（首页推荐的首屏，或分区模式下顺带重取的顶部）。
    entrances: Option<Vec<(String, AreaIds)>>,
    /// 新的排序标签 `(名字, sort_type)`。只有分区列表的首屏才有。
    tags: Option<Vec<(String, Option<String>)>>,
    /// 新的「我的关注」区块（#575）：与 `entrances` 同时更新（基线
    /// `topState` 是两者一起换的）；内层 `None` 表示服务端这次没下发，区块隐藏。
    follow: Option<Option<FollowStrip>>,
}

/// 「我的关注」区块（`LiveFollowSection`）里宿主要的东西。
struct FollowStrip {
    total: i64,
    /// 每个人的 `(昵称, 头像地址, 房间号, mid)`。
    ups: Vec<(String, String, Option<i64>, Option<i64>)>,
}

impl From<LiveFollowSection> for FollowStrip {
    fn from(f: LiveFollowSection) -> Self {
        Self {
            total: f.total_count,
            ups: f
                .items
                .into_iter()
                .map(|c| {
                    (
                        c.uname.unwrap_or_default(),
                        face_url(c.face.as_deref()),
                        c.roomid,
                        c.uid,
                    )
                })
                .collect(),
        }
    }
}

// ---- 两个标签各有一个 Slint global，形状相同。用一个 trait 抹平。

trait FeedUi {
    fn phase(&self) -> FeedPhase;
    fn set_phase(&self, p: FeedPhase);
    fn set_refreshing(&self, active: bool);
    fn set_error(&self, e: SharedString);
    fn set_footer(&self, f: FooterPhase);
    fn set_footer_error(&self, e: SharedString);
}

macro_rules! feed_ui {
    ($t:ident) => {
        impl FeedUi for $t<'_> {
            fn phase(&self) -> FeedPhase {
                self.get_phase()
            }
            fn set_phase(&self, p: FeedPhase) {
                $t::set_phase(self, p);
            }
            fn set_refreshing(&self, active: bool) {
                $t::set_refreshing(self, active);
            }
            fn set_error(&self, e: SharedString) {
                $t::set_error(self, e);
            }
            fn set_footer(&self, f: FooterPhase) {
                $t::set_footer(self, f);
            }
            fn set_footer_error(&self, e: SharedString) {
                $t::set_footer_error(self, e);
            }
        }
    };
}
feed_ui!(LiveFeed);
feed_ui!(HotFeed);
feed_ui!(RcmdFeed);

/// 分区页的状态不在 global 上，而在 `RankFeed.zones` 的第 i 行：每个分区
/// 各有一份阶段与页脚，切走再切回要原样还在。
struct RankZoneUi {
    zones: ModelRc<RankZoneView>,
    row: usize,
}

impl RankZoneUi {
    fn update(&self, f: impl FnOnce(&mut RankZoneView)) {
        if let Some(mut z) = self.zones.row_data(self.row) {
            f(&mut z);
            self.zones.set_row_data(self.row, z);
        }
    }
}

impl FeedUi for RankZoneUi {
    fn phase(&self) -> FeedPhase {
        self.zones
            .row_data(self.row)
            .map_or(FeedPhase::Loading, |z| z.phase)
    }
    fn set_phase(&self, p: FeedPhase) {
        self.update(|z| z.phase = p);
    }
    fn set_refreshing(&self, active: bool) {
        self.update(|z| z.refreshing = active);
    }
    fn set_error(&self, e: SharedString) {
        self.update(|z| z.error = e);
    }
    fn set_footer(&self, f: FooterPhase) {
        self.update(|z| z.footer = f);
    }
    fn set_footer_error(&self, e: SharedString) {
        self.update(|z| z.footer_error = e);
    }
}

fn with_ui(app: &AppWindow, kind: Kind, f: impl FnOnce(&dyn FeedUi)) {
    match kind {
        Kind::Live => f(&app.global::<LiveFeed>()),
        Kind::Hot => f(&app.global::<HotFeed>()),
        Kind::Rcmd => f(&app.global::<RcmdFeed>()),
        Kind::Rank(row) => f(&RankZoneUi {
            zones: app.global::<RankFeed>().get_zones(),
            row,
        }),
    }
}

/// 把两个标签接到窗口上，并发出热门的首屏请求；推荐的首屏等页面上报容量。
/// 必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    live_follow::install(app, rt.clone(), covers.clone(), session.clone());
    live_area::install(app, rt.clone(), covers.clone(), session.clone());
    live_area_detail::install(app, rt.clone(), covers.clone(), session.clone());
    live_search::install(app, rt.clone(), covers.clone(), session.clone());
    let slots = app.global::<FeedSlots>();
    let new_feed = |pager, id| Feed {
        banner_ids: Vec::new(),
        pager,
        model: FeedList::attach(&slots, id),
        capacity: 0,
        started: false,
    };
    let live = new_feed(Pager::default(), feed_slots::LIVE);
    let hot = new_feed(Pager::default(), feed_slots::HOT);
    let rcmd = new_feed(Pager::endless(), feed_slots::RCMD);
    app.global::<LiveFeed>().set_items(live.model.items());
    app.global::<HotFeed>().set_items(hot.model.items());
    app.global::<RcmdFeed>().set_items(rcmd.model.items());

    let live_ui = app.global::<LiveFeed>();
    live_ui.set_areas(area_labels(&[]));
    live_ui.on_activate(activate_live);
    live_ui.on_open_room(open_live_card);
    live_ui.on_refresh(|| refresh(Kind::Live));
    live_ui.on_load_more(|| load_more(Kind::Live));
    live_ui.on_retry(|| retry(Kind::Live));
    live_ui.on_select_area(select_live_area);
    live_ui.on_select_tag(select_live_tag);
    live_ui.on_toggle_first_frame(toggle_first_frame);
    live_ui.on_open_areas(live_area::open);
    live_ui.on_follow_room(|i| follow_room(usize::try_from(i).unwrap_or(usize::MAX)));
    live_ui.on_follow_space(|i| follow_space(usize::try_from(i).unwrap_or(usize::MAX)));
    live_ui.on_open_follow(live_follow::open);
    let follow_ups = follow_strip(app);
    live_ui.set_follow_ups(follow_ups.source());
    live_ui.set_follow_slots(follow_ups.rows(0));
    live_ui.set_follow_spots(follow_ups.spots(0));
    // 不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    {
        let list = follow_ups.clone();
        live_ui.on_follow_arrange(move |view, fresh| list.arrange(&view, fresh));
    }
    live_ui.on_open_match(open_match);
    live_feedback::install(&live_ui);
    let hot_ui = app.global::<HotFeed>();
    hot_ui.on_refresh(|| refresh(Kind::Hot));
    hot_ui.on_load_more(|| load_more(Kind::Hot));
    hot_ui.on_retry(|| retry(Kind::Hot));
    let rcmd_ui = app.global::<RcmdFeed>();
    rcmd_ui.on_refresh(|| refresh(Kind::Rcmd));
    rcmd_ui.on_load_more(|| load_more(Kind::Rcmd));
    rcmd_ui.on_retry(|| retry(Kind::Rcmd));
    rcmd_ui.on_report_capacity(|n| report_capacity(usize::try_from(n).unwrap_or(0)));

    let rank: Vec<Feed> = (0..rank_zone::ZONES.len())
        .map(|i| new_feed(Pager::single_page(), feed_slots::RANK + i))
        .collect();
    let zones: Vec<RankZoneView> = rank_zone::ZONES
        .iter()
        .zip(&rank)
        .map(|(z, feed)| RankZoneView {
            label: z.label.into(),
            visited: false,
            refreshing: false,
            phase: FeedPhase::Loading,
            error: SharedString::default(),
            footer: FooterPhase::Idle,
            footer_error: SharedString::default(),
            items: feed.model.items(),
        })
        .collect();
    let rank_ui = app.global::<RankFeed>();
    rank_ui.set_zones(Rc::new(VecModel::from(zones)).into());
    rank_ui.on_select(select_zone);
    rank_ui.on_refresh(|i| rank_index(i).map_or((), |i| refresh(Kind::Rank(i))));
    rank_ui.on_retry(|i| rank_index(i).map_or((), |i| retry(Kind::Rank(i))));

    STATE.with_borrow_mut(|s| {
        *s = Some(State {
            live,
            live_sel: LiveSel::default(),
            follow_ups,
            hot,
            rcmd,
            rank,
            window: app.as_weak(),
            rt,
            covers,
            session,
        });
    });
    refresh(Kind::Hot);
    // 启动时就落在分区页（KK_TAB=3）：界面的 `changed current-tab` 不会触发，
    // 这里补一次。
    if app.get_current_tab() == 3 {
        select_zone(rank_ui.get_current());
    }
    if app.get_current_tab() == 0 {
        activate_live();
    }
    // 页面迟迟不报容量（例如推荐标签还没布局）时，按单次请求起步。
    slint::Timer::single_shot(CAPACITY_WAIT, || {
        if with_state(|s| !s.rcmd.started).unwrap_or(false) {
            refresh(Kind::Rcmd);
        }
    });
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

fn rank_index(i: i32) -> Option<usize> {
    usize::try_from(i)
        .ok()
        .filter(|i| *i < rank_zone::ZONES.len())
}

/// 选中一个分区：第一次选中时建网格并发出首屏请求，之后什么也不做（列表
/// 一直留着，刷新要显式按 F5 或再点一次「分区」标签）。
fn select_zone(i: i32) {
    let Some(row) = rank_index(i) else { return };
    let first = with_state(|s| s.rank.get(row).is_some_and(|f| !f.started)).unwrap_or(false);
    if !first {
        return;
    }
    if let Some(app) = with_state(|s| s.window.clone()).and_then(|w| w.upgrade()) {
        RankZoneUi {
            zones: app.global::<RankFeed>().get_zones(),
            row,
        }
        .update(|z| z.visited = true);
    }
    refresh(Kind::Rank(row));
}

/// F5 / 再点一次标签。直播在分区模式下顺带重取顶部入口。
fn refresh(kind: Kind) {
    refresh_with(kind, false);
}

fn refresh_with(kind: Kind, to_top: bool) {
    let job = with_state(|s| {
        let live = (kind == Kind::Live).then(|| {
            let area = s.live_sel.area_ids();
            LiveQuery {
                refresh_top: area.is_some() && !to_top,
                area,
                sort_type: s.live_sel.sort_type.clone(),
                to_top,
            }
        });
        let feed = s.feed(kind)?;
        feed.started = true;
        Some(Job {
            kind,
            ticket: feed.pager.refresh(),
            min_count: feed.capacity,
            top_up: false,
            live,
        })
    });
    if let Some(job) = job.flatten() {
        start(job);
    }
}

fn load_more(kind: Kind) {
    let job = with_state(|s| {
        let live = live_query(s, kind);
        s.feed(kind)?.pager.more().map(|ticket| Job {
            kind,
            ticket,
            min_count: 0,
            top_up: false,
            live,
        })
    });
    if let Some(job) = job.flatten() {
        start(job);
    }
}

fn retry(kind: Kind) {
    let job = with_state(|s| {
        let live = live_query(s, kind);
        let feed = s.feed(kind)?;
        let capacity = feed.capacity;
        feed.pager.retry().map(|ticket| Job {
            kind,
            ticket,
            min_count: if ticket.first { capacity } else { 0 },
            top_up: false,
            live,
        })
    });
    if let Some(job) = job.flatten() {
        start(job);
    }
}

/// 页面上报新的一屏容量（基线 `RcmdController.updateScreenCapacity`）：
/// 首次上报时发出首屏；之后变大且列表不够一屏时补满，结果追加在末尾。
fn report_capacity(capacity: usize) {
    enum Next {
        Nothing,
        FirstLoad,
        TopUp(Job),
    }
    let next = with_state(|s| {
        let feed = &mut s.rcmd;
        if capacity == feed.capacity || capacity == 0 {
            return Next::Nothing;
        }
        feed.capacity = capacity;
        if !feed.started {
            return Next::FirstLoad;
        }
        let loaded = feed.model.row_count().saturating_sub(feed.banner_ids.len());
        if !feed.pager.has_first() || loaded >= capacity {
            return Next::Nothing;
        }
        feed.pager.more().map_or(Next::Nothing, |ticket| {
            Next::TopUp(Job {
                kind: Kind::Rcmd,
                ticket,
                min_count: capacity - loaded,
                top_up: true,
                live: None,
            })
        })
    });
    match next {
        Some(Next::FirstLoad) => refresh(Kind::Rcmd),
        Some(Next::TopUp(job)) => start(job),
        _ => {}
    }
}

/// 翻页与重试用的直播查询：沿用当前分区与排序，不重取顶部。
fn live_query(s: &State, kind: Kind) -> Option<LiveQuery> {
    (kind == Kind::Live).then(|| LiveQuery {
        area: s.live_sel.area_ids(),
        sort_type: s.live_sel.sort_type.clone(),
        ..LiveQuery::default()
    })
}

/// 直播页第一次露面时发首屏；之后什么也不做。
fn activate_live() {
    if with_state(|s| !s.live.started).unwrap_or(false) {
        refresh(Kind::Live);
    }
}

/// 「游戏赛事」（#576）。基线是应用内网页（`/webview`，`uaType: mob`），走
/// [`crate::link::webview_ua`]。
fn open_match() {
    let Some(app) = window() else { return };
    let dark = app.global::<crate::Theme>().get_dark();
    let url = format!(
        "https://www.bilibili.com/h5/match/data/home?navhide=1&native.theme={}&night={}",
        if dark { 2 } else { 1 },
        i32::from(dark)
    );
    crate::link::webview_ua(&url, bili_domain::web_page::UaType::Mob);
}

fn window() -> Option<AppWindow> {
    with_state(|s| s.window.clone()).and_then(|w| w.upgrade())
}

/// 选中顶部第 i 个分区入口（0 是「推荐」）。对应基线 `onSelectArea`：
/// 排序回到默认、清掉旧的排序标签，重取，回来后回到顶部。
///
/// 基线在加载中会直接忽略这次点击（`if (isLoading) return`，怕
/// areaIndex 与在飞的请求对不上）；这边的刷新会作废在飞的请求（见
/// `Pager` 的模块文档），所以不需要忽略。
fn select_live_area(i: i32) {
    let Ok(i) = usize::try_from(i) else { return };
    let changed = with_state(|s| {
        let sel = &mut s.live_sel;
        if i == sel.area || i > sel.entrances.len() {
            return false;
        }
        sel.area = i;
        sel.sort_type = None;
        sel.sort_types.clear();
        true
    })
    .unwrap_or(false);
    if !changed {
        return;
    }
    if let Some(app) = window() {
        let ui = app.global::<LiveFeed>();
        ui.set_current_area(i32::try_from(i).unwrap_or(0));
        ui.set_tags(ModelRc::default());
        ui.set_current_tag(0);
    }
    refresh_with(Kind::Live, true);
}

/// 选中第 i 个排序标签（基线 `onSelectTag`）。
fn select_live_tag(i: i32) {
    let Ok(row) = usize::try_from(i) else { return };
    let ok = with_state(|s| {
        let sel = &mut s.live_sel;
        let Some(sort) = sel.sort_types.get(row) else {
            return false;
        };
        sel.sort_type.clone_from(sort);
        true
    })
    .unwrap_or(false);
    if !ok {
        return;
    }
    if let Some(app) = window() {
        app.global::<LiveFeed>().set_current_tag(i);
    }
    refresh_with(Kind::Live, true);
}

/// 封面 / 首帧切换（基线 `showFirstFrame`）：换掉每张卡的封面地址，重新
/// 取图。旧图留着直到新图回来，免得整页闪一下灰。
fn toggle_first_frame() {
    let Some((first_frame, urls, model, rt, covers)) = with_state(|s| {
        s.live_sel.first_frame = !s.live_sel.first_frame;
        let ff = s.live_sel.first_frame;
        let urls: Vec<String> = s
            .live_sel
            .covers
            .iter()
            .map(|c| pick_cover(c, ff).to_owned())
            .collect();
        (
            ff,
            urls,
            s.live.model.clone(),
            s.rt.clone(),
            s.covers.clone(),
        )
    }) else {
        return;
    };
    if let Some(app) = window() {
        app.global::<LiveFeed>().set_first_frame(first_frame);
    }
    for (row, url) in urls.into_iter().enumerate() {
        if let Some(mut card) = model.row_data(row) {
            card.cover_url = url.into();
            model.set_row_data(row, card);
        }
    }
    load_covers(&rt, &covers, Kind::Live, &model, 0);
}

/// `system_cover` 在解析时已经回落到 `cover`（`bili_domain::live`），这里
/// 只防地址为空。
fn pick_cover((cover, first): &(String, String), first_frame: bool) -> &str {
    if first_frame && !first.is_empty() {
        first
    } else {
        cover
    }
}

/// 顶部入口行的文字：打头一个「推荐」，后面是服务端给的入口名。
fn area_labels(names: &[SharedString]) -> ModelRc<SharedString> {
    let mut v = Vec::with_capacity(names.len() + 1);
    v.push(SharedString::from("推荐"));
    v.extend_from_slice(names);
    Rc::new(VecModel::from(v)).into()
}

/// 发出一个请求，并先把界面切到「加载中」。
fn start(job: Job) {
    let Some((rt, window, session)) =
        with_state(|s| (s.rt.clone(), s.window.clone(), s.session.clone()))
    else {
        return;
    };
    if let Some(app) = window.upgrade() {
        with_ui(&app, job.kind, |ui| {
            if job.ticket.first {
                ui.set_refreshing(true);
                // 已经有数据时刷新不清空列表：保持原样直到新数据回来，与下拉
                // 刷新的观感一致；只有从没成功过（或上次失败）才显示骨架。
                if ui.phase() != FeedPhase::Ready {
                    ui.set_phase(FeedPhase::Loading);
                }
                ui.set_footer(FooterPhase::Idle);
            } else {
                ui.set_footer(FooterPhase::Loading);
            }
        });
    }

    rt.spawn(async move {
        // 失败或首屏为空时自动重试（#376）。首屏失败多半是会话问题（没取到
        // buvid、跨天换了 WBI key），每次失败都让下一次重新取会话。
        let (sess, j) = (&session, &job);
        let result = crate::retry::auto_retry(
            "首页列表",
            j.ticket.first,
            |f: &Fetched| f.cards.is_empty(),
            || async move {
                let r = fetch(sess, j).await;
                if r.is_err() && j.ticket.first {
                    sess.invalidate();
                }
                r
            },
        )
        .await;
        let _ = slint::invoke_from_event_loop(move || finish(job, result));
    });
}

async fn fetch(session: &Session, job: &Job) -> Result<Fetched, LoadError> {
    // 过滤设置：黑名单取本地屏蔽集合（#431），其余取推荐流设置（#616）。
    let filter = FeedFilter::compile(&crate::blacklist::feed_filter_settings())?;
    let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
    let anon = session.get().await;
    // 这里的六种列表（热门、推荐、排行两种、直播两条）在接口表里都归「推荐」
    // 槽位（`session::tests` 钉住），所以共用一个上下文。
    let ctx = session.context(&anon, api::HOT);
    let now = chrono::Local::now();
    let clock = (now.timestamp(), i64::from(now.offset().local_minus_utc()));
    match job.kind {
        Kind::Live => {
            let id = session.live_identity(&anon, api::LIVE_FEED, clock.0);
            fetch_live(&transport, &ctx, id, &filter, job).await
        }
        Kind::Hot => {
            let items =
                video_feed::fetch_hot(&transport, &ctx, &filter, job.ticket.page, HOT_PAGE_SIZE)
                    .await?;
            Ok(Fetched {
                banner_len: 0,
                consumed: i64::from(!items.is_empty()),
                cards: items.iter().map(|i| hot_card(i, clock)).collect(),
                live: None,
            })
        }
        Kind::Rcmd => {
            let settings = crate::store::current_settings();
            let initial = job.ticket.first && !job.top_up;
            let mixin_key = anon.mixin_key.clone().unwrap_or_default();
            if mixin_key.is_empty() {
                return Err("WBI 签名密钥获取失败".into());
            }
            // Cookie 登录缺 access_key 时 App 会给匿名推荐，只用于轮播补充内容。
            // 格子始终由带推荐账号 Cookie 的 Web 请求提供，分页也只跟它走。
            let (access_key, buvid) = session.app_identity(&anon, api::RCMD_APP);
            let app_ctx = bili_api::http::RequestContext {
                base_url: video_rcmd::APP_BASE_URL.to_owned(),
                cookie: None,
                csrf: None,
                headers: video_rcmd::app_headers(&buvid),
                timeout: bili_api::defaults::TIMEOUT,
            };
            let signing = AppSigning {
                appkey: bili_api::defaults::APP_KEY.to_owned(),
                appsec: bili_api::defaults::APP_SEC.to_owned(),
                access_key,
                ts: clock.0,
            };
            let req = RcmdRequest {
                source: RcmdSource::Web,
                fresh_idx: job.ticket.page,
                min_count: if initial && job.min_count > 0 {
                    job.min_count + BANNER_LIMIT
                } else {
                    job.min_count
                },
                mixin_key: &mixin_key,
                wts: clock.0,
                app: Some(&signing),
                exempt_followed: settings.bool(KEY_EXEMPT_FOLLOWED),
            };
            let web = video_rcmd::fetch(&transport, &ctx, &filter, &req);
            let (batch, app, desktop) = if initial {
                let app_req = RcmdRequest {
                    source: RcmdSource::App,
                    min_count: 0,
                    ..req
                };
                let desktop_req = RcmdRequest {
                    source: RcmdSource::Desktop,
                    min_count: 0,
                    ..req
                };
                let (web, app, desktop) = tokio::join!(
                    web,
                    video_rcmd::fetch(&transport, &app_ctx, &filter, &app_req),
                    video_rcmd::fetch(&transport, &ctx, &filter, &desktop_req),
                );
                // 两路补充来源失败不阻断首页。Web 失败仍走原来的重试与错误页。
                (
                    web?,
                    app.map(|b| b.items).unwrap_or_default(),
                    desktop.map(|b| b.items).unwrap_or_default(),
                )
            } else {
                (web.await?, Vec::new(), Vec::new())
            };
            let featured = if initial {
                banner(&app, &batch.items, &desktop)
            } else {
                Vec::new()
            };
            Ok(Fetched {
                banner_len: featured.len(),
                cards: featured
                    .into_iter()
                    .chain(&batch.items)
                    .map(|i| rcmd_card(i, clock))
                    .collect(),
                consumed: batch.consumed,
                live: None,
            })
        }
        Kind::Rank(i) => {
            let zone = rank_zone::ZONES.get(i).ok_or("没有这个分区")?;
            let mixin_key = anon.mixin_key.as_deref().unwrap_or_default();
            // 两种排行榜都要 WBI 签名；拿不到 key 就别发（同基线的
            // `RustVideoFeed.rank` / `RustPgc.rank`）。
            if mixin_key.is_empty() {
                return Err("WBI 签名密钥获取失败".into());
            }
            let cards = match zone.source {
                RankSource::Video { rid } => {
                    video_feed::fetch_rank(&transport, &ctx, &filter, rid, mixin_key, clock.0)
                        .await?
                        .iter()
                        .map(|i| hot_card(i, clock))
                        .collect()
                }
                RankSource::Pgc { season_type } => pgc::fetch_rank(
                    &transport,
                    &ctx,
                    rank_zone::pgc_rank_uses_season_api(season_type),
                    rank_zone::PGC_RANK_DAY,
                    season_type,
                    mixin_key,
                    clock.0,
                )
                .await?
                .iter()
                .map(pgc_rank_card)
                .collect(),
            };
            Ok(Fetched {
                banner_len: 0,
                cards,
                consumed: 1,
                live: None,
            })
        }
    }
}

/// 直播的一屏：「推荐」走首页推荐接口，选了分区走分区二级列表。
///
/// 两条都是 App 接口：主机是直播主机、要 App 签名与 App 请求头，身份按
/// 「推荐」槽位的账号取（`Session::live_identity`，未登录时同
/// `bili_api::defaults::anonymous_live_identity`）。
async fn fetch_live(
    transport: &ReqwestTransport,
    ctx: &bili_api::http::RequestContext,
    id: bili_api::live::AppIdentity,
    filter: &FeedFilter,
    job: &Job,
) -> Result<Fetched, LoadError> {
    let q = job.live.clone().unwrap_or_default();
    // 基线 `RustLive._context`：同一账号的头与 cookie，只把主机换成直播主机。
    let mut lctx = ctx.clone();
    bili_api::defaults::LIVE_BASE_URL.clone_into(&mut lctx.base_url);
    let entrances_of = |cards: &[LiveRoomCard]| {
        cards
            .iter()
            .map(|c| {
                (
                    c.title.clone().unwrap_or_default(),
                    (c.area_v2_id, c.area_v2_parent_id),
                )
            })
            .collect::<Vec<_>>()
    };
    let (mut cards, hint, entrances, tags, follow) = match q.area {
        None => {
            let page = live::fetch_index(transport, &lctx, &id, job.ticket.page, false).await?;
            // 首屏顺带带回顶部入口（基线 `customHandleResponse` 的
            // `isRefresh` 分支）；服务端没给时 Rust 已回落到内置表。
            let entrances = job.ticket.first.then(|| entrances_of(&page.area_entrance));
            // 「我的关注」同在首屏换（基线 `topState = Pair(res.follow, …)`）。
            let follow = job.ticket.first.then(|| page.follow.map(FollowStrip::from));
            let hint = LiveFeedEndHint::Index {
                has_more: page.has_more,
            };
            (page.cards, hint, entrances, None, follow)
        }
        Some((area_id, parent_area_id)) => {
            let page = live::fetch_second_list(
                transport,
                &lctx,
                &id,
                job.ticket.page,
                area_id,
                parent_area_id,
                q.sort_type.as_deref(),
            )
            .await?;
            let tags = job.ticket.first.then(|| {
                page.tags
                    .iter()
                    .map(|t| (t.name.clone().unwrap_or_default(), t.sort_type.clone()))
                    .collect()
            });
            // 分区模式下刷新：顶部入口另取一次（基线 `queryTop`）。在列表
            // 之后串行取，失败了就保持旧入口——基线也只在成功时更新。
            let top = if q.refresh_top {
                live::fetch_index(transport, &lctx, &id, 1, true).await.ok()
            } else {
                None
            };
            let entrances = top.as_ref().map(|top| entrances_of(&top.area_entrance));
            // `queryTop` 成功时「我的关注」随入口一起换。
            let follow = top.map(|top| top.follow.map(FollowStrip::from));
            let hint = LiveFeedEndHint::Second { count: page.count };
            (page.cards, hint, entrances, tags, follow)
        }
    };
    // 拉黑的主播不出现（#999）。
    bili_domain::live::retain_unblocked_rooms(&mut cards, filter);
    Ok(Fetched {
        banner_len: 0,
        consumed: i64::from(!cards.is_empty()),
        cards: cards.iter().map(live_card).collect(),
        live: Some(LiveExtra {
            hint,
            rooms: cards.iter().map(|c| c.roomid).collect(),
            covers: cards
                .iter()
                .map(|c| {
                    (
                        cover_url(c.cover.as_deref()),
                        cover_url(c.system_cover.as_deref()),
                    )
                })
                .collect(),
            feedback: cards.iter().map(live_feedback::entry).collect(),
            entrances,
            tags,
            follow,
        }),
    })
}

fn finish(job: Job, mut result: Result<Fetched, LoadError>) {
    STATE.with_borrow_mut(|s| {
        let Some(s) = s.as_mut() else { return };
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let covers = s.covers.clone();
        let rt = s.rt.clone();
        // 直播：卡片的封面地址按当前的「封面 / 首帧」选择填上。放在这里而
        // 不是取数时，是因为请求在飞的时候用户可能已经切过一次。
        let first_frame = s.live_sel.first_frame;
        let live_extra = result.as_mut().ok().and_then(|f| {
            let x = f.live.take()?;
            for (card, c) in f.cards.iter_mut().zip(&x.covers) {
                pick_cover(c, first_frame).clone_into(&mut card.cover_url);
            }
            Some(x)
        });
        let Some(feed) = s.feed(job.kind) else { return };
        // 只在分页票据被接受后替换轮播，过期响应不能污染下一页的排除集合。
        let outcome = feed.pager.finish(
            job.ticket,
            result
                .as_ref()
                .map(|f| (f.cards.len(), f.consumed))
                .map_err(|_| ()),
        );
        let landed = matches!(outcome, Outcome::Replace | Outcome::Append);
        let replacing = outcome == Outcome::Replace && !job.top_up;
        if let (Some(x), Ok(f)) = (&live_extra, &result)
            && landed
            && !f.cards.is_empty()
        {
            let loaded = if replacing {
                f.cards.len()
            } else {
                feed.model.row_count() + f.cards.len()
            };
            if live_feed_reached_end(x.hint, job.ticket.first, loaded) {
                feed.pager.mark_end();
            }
        }
        let end = feed.pager.is_end();
        let footer = if end {
            FooterPhase::End
        } else {
            FooterPhase::Idle
        };
        let old_banner = feed.banner_ids.len();
        if replacing && let Ok(f) = &result {
            feed.banner_ids = f
                .cards
                .iter()
                .take(f.banner_len)
                .map(|c| c.bvid.as_str().into())
                .collect();
        }
        let ids = feed.banner_ids.clone();
        let allowed = |id: &str| grid_allows(ids.iter().map(SharedString::as_str), id);
        let model = feed.model.clone();
        let switched = job.live.as_ref().is_some_and(|q| q.to_top);
        if switched && outcome == Outcome::FirstFailed {
            s.live_sel.rooms.clear();
            s.live_sel.covers.clear();
            s.live_sel.feedback.clear();
        }
        if job.ticket.first && outcome != Outcome::Stale {
            with_ui(&app, job.kind, |ui| ui.set_refreshing(false));
        }
        with_ui(&app, job.kind, |ui| match (outcome, result) {
            (Outcome::Stale, _) => {}
            (Outcome::Replace, Ok(f)) if !job.top_up => {
                let mut incoming = f.cards.into_iter();
                let mut cards = incoming
                    .by_ref()
                    .take(f.banner_len)
                    .map(to_card)
                    .collect::<Vec<_>>();
                for c in &mut cards {
                    // 非透明色标记需要取主色的卡片，普通格子不做像素统计。
                    c.glow = slint::Color::from_argb_encoded(0xffffffff);
                }
                cards.extend(incoming.filter(|c| allowed(&c.bvid)).map(to_card));
                if job.kind == Kind::Rcmd {
                    app.global::<RcmdFeed>()
                        .set_banner_count(f.banner_len as i32);
                }
                // 推荐刷新「保留上次数据」（基线 `enableSaveLastData` 默认开，
                // #378；设置页可关，#616）：新卡在前，旧卡接在后面；留多少由
                // Rust 定（`video_rcmd::keep_last_count`）。旧卡带着已解码的
                // 封面，不重下。
                if job.kind == Kind::Rcmd
                    && crate::store::current_settings().bool(KEY_SAVE_LAST_DATA)
                {
                    let old = model.row_count().saturating_sub(old_banner);
                    cards.extend(
                        (old_banner..old_banner + keep_last_count(old))
                            .filter_map(|r| model.row_data(r))
                            .filter(|c| allowed(&c.bvid)),
                    );
                }
                // 轮播那几张不进网格（#938）；只有推荐有轮播。
                let banner = if job.kind == Kind::Rcmd {
                    f.banner_len
                } else {
                    0
                };
                model.set_vec_with_banner(cards, banner);
                ui.set_phase(FeedPhase::Ready);
                ui.set_footer(footer);
                load_covers(&rt, &covers, job.kind, &model, 0);
            }
            (Outcome::Replace | Outcome::Append, Ok(f)) => {
                let from = model.row_count();
                for c in f.cards.into_iter().filter(|c| allowed(&c.bvid)) {
                    model.push(to_card(c));
                }
                ui.set_footer(footer);
                load_covers(&rt, &covers, job.kind, &model, from);
            }
            (Outcome::FirstFailed, Err(e)) => {
                // 已经有旧数据时（刷新失败）不把整页换成错误态，留着旧列表，
                // 错误放到页脚——与基线下拉刷新失败只弹提示的观感一致。
                // 直播换了分区或排序时例外：旧列表是别的分区的，留着会让人
                // 以为新分区就是这些，所以清掉、整页报错（基线此时也是
                // 整页 HttpError）。
                if switched {
                    model.set_vec(Vec::new());
                }
                if model.row_count() > 0 {
                    ui.set_footer(FooterPhase::Error);
                    ui.set_footer_error(e.into());
                } else {
                    ui.set_phase(FeedPhase::Error);
                    ui.set_error(e.into());
                }
            }
            (Outcome::MoreFailed, Err(e)) => {
                ui.set_footer(FooterPhase::Error);
                ui.set_footer_error(e.into());
            }
            // Pager 的结论来自同一个 result，Ok/Err 不会对不上。
            _ => {}
        });
        if let Some(x) = live_extra
            && landed
        {
            let res = (&covers, &rt);
            let sel = (&mut s.live_sel, &*s.follow_ups);
            apply_live_extra(sel, &app, x, replacing, switched, res);
            live_feedback::mark(&s.live.model, &s.live_sel.feedback);
        }
    });
}

/// 直播一屏回来之后，更新列表之外的那些状态：封面地址表、顶部入口、排序
/// 标签、回到顶部。
fn apply_live_extra(
    (sel, follow_ups): (&mut LiveSel, &SlotList<LiveFollowUp>),
    app: &AppWindow,
    x: LiveExtra,
    replacing: bool,
    to_top: bool,
    (covers, rt): (&Arc<Covers>, &Handle),
) {
    let ui = app.global::<LiveFeed>();
    if replacing {
        sel.rooms.clear();
    }
    sel.rooms.extend(x.rooms);
    if replacing {
        sel.covers = x.covers;
        sel.feedback = x.feedback;
    } else {
        sel.covers.extend(x.covers);
        sel.feedback.extend(x.feedback);
    }

    if let Some(list) = x.entrances {
        let ids: Vec<_> = list.iter().map(|(_, ids)| *ids).collect();
        // 选着分区时按 id 在新入口里找回它（基线 `queryTop` 的
        // `indexWhere(...) + 1`）。找不到时基线会退回「推荐」高亮，而
        // 列表仍是分区的、下一页却去取推荐——这里改成**不换入口**，保持
        // 当前选择，免得出现那种对不上的状态。
        let area = match sel.area_ids() {
            None => Some(0),
            Some(cur) => ids.iter().position(|e| *e == cur).map(|p| p + 1),
        };
        if let Some(area) = area {
            sel.entrances = ids;
            sel.area = area;
            let names: Vec<SharedString> = list.into_iter().map(|(n, _)| n.into()).collect();
            ui.set_areas(area_labels(&names));
            ui.set_current_area(i32::try_from(area).unwrap_or(0));
            if let Some(n) = DEBUG_LIVE_AREA.take() {
                // 此刻还在 STATE 的借用里，选分区要再借一次，推到下一轮。
                slint::Timer::single_shot(Duration::ZERO, move || select_live_area(n));
            }
        }
    }

    if let Some(tags) = x.tags {
        // 选过排序时把高亮落到它上面；服务端这次没给这个排序就都不高亮
        // （基线的 `indexWhere` 回 -1）。
        let current = sel.sort_type.as_ref().map_or(0, |cur| {
            tags.iter()
                .position(|(_, t)| t.as_ref() == Some(cur))
                .map_or(-1, |p| i32::try_from(p).unwrap_or(-1))
        });
        let names: Vec<SharedString> = tags.iter().map(|(n, _)| n.as_str().into()).collect();
        sel.sort_types = tags.into_iter().map(|(_, t)| t).collect();
        ui.set_tags(Rc::new(VecModel::from(names)).into());
        ui.set_current_tag(current);
    }

    if to_top && replacing {
        sel.scroll_token = sel.scroll_token.wrapping_add(1).max(1);
        ui.set_scroll_top_token(sel.scroll_token);
    }

    if let Some(follow) = x.follow {
        apply_follow(sel, follow_ups, &ui, follow, covers, rt);
    }
}

/// 摆「我的关注」区块（基线 `_buildFollowList`），横条回到最左（基线刷新后
/// `followController.jumpToTop`）。头像异步取回后按地址贴上。
fn apply_follow(
    sel: &mut LiveSel,
    list: &SlotList<LiveFollowUp>,
    ui: &LiveFeed<'_>,
    follow: Option<FollowStrip>,
    covers: &Arc<Covers>,
    rt: &Handle,
) {
    sel.follow_token = sel.follow_token.wrapping_add(1).max(1);
    ui.set_follow_token(sel.follow_token);
    let Some(f) = follow else {
        sel.follow.clear();
        ui.set_follow_shown(false);
        list.clear();
        return;
    };
    sel.follow = f
        .ups
        .iter()
        .map(|(_, _, room, mid)| (*room, *mid))
        .collect();
    let ups: Vec<LiveFollowUp> = f
        .ups
        .into_iter()
        .map(|(name, url, _, _)| LiveFollowUp {
            name: name.into(),
            face: covers
                .cached(&url)
                .map(Image::from_rgba8)
                .unwrap_or_default(),
            face_url: url.into(),
        })
        .collect();
    let pending: Vec<String> = ups
        .iter()
        .map(|u| u.face_url.to_string())
        .filter(|u| !u.is_empty() && covers.cached(u).is_none())
        .collect();
    ui.set_follow_total(i32::try_from(f.total).unwrap_or(i32::MAX));
    list.set_vec(ups);
    ui.set_follow_shown(true);
    for url in pending {
        let covers = covers.clone();
        rt.spawn(async move {
            let Some(px) = covers.load(&url).await else {
                return;
            };
            let _ = slint::invoke_from_event_loop(move || {
                let image = Image::from_rgba8(px);
                with_state(|s| {
                    let list = &s.follow_ups;
                    for row in 0..list.row_count() {
                        if let Some(mut u) = list.row_data(row)
                            && u.face_url.as_str() == url
                        {
                            u.face = image.clone();
                            list.set_row_data(row, u);
                        }
                    }
                });
            });
        });
    }
}

/// 「我的关注」横条的数据与槽位（#938）。每格一样宽：头像 56 + 间隔 12，同界面
/// `LiveFollowHeader.step`；间隔算进格宽，`Config` 里不另设。
fn follow_strip(app: &AppWindow) -> Rc<SlotList<LiveFollowUp>> {
    const STEP: f32 = 68.0;
    const OVERSCAN: f32 = 200.0;
    let weak = app.as_weak();
    Rc::new(SlotList::new(
        Config {
            sizing: Sizing::Fixed(STEP),
            ..Config::measured(STEP, OVERSCAN)
        },
        1,
        |_| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<LiveFeed>().set_follow_extent(extent);
            }
        },
    ))
}

/// 点横条里第 `i` 个人进直播间（基线 `PageUtils.toLiveRoom(item.roomid)`）。
fn follow_room(i: usize) {
    let room = with_state(|s| s.live_sel.follow.get(i).and_then(|f| f.0)).flatten();
    if let Some(room) = room {
        crate::live_room::open_live_room(room);
    }
}

/// 长按 / 右键横条里第 `i` 个人进空间（基线 `/member?mid=${item.uid}`）。
fn follow_space(i: usize) {
    let mid = with_state(|s| s.live_sel.follow.get(i).and_then(|f| f.1)).flatten();
    if let Some(mid) = mid {
        crate::nav::open_space(mid);
    }
}

/// 调试（`KK_NAV`）：`live-follow-up=n` 点首页横条第 n 个人，
/// `live-follow-space=n` 长按第 n 个人，`live-follow-header` 点「查看更多」。
/// `rest` 是去掉 `live-follow` 之后的部分。
fn debug_follow_strip(rest: &str) -> bool {
    let num = |p: &str| rest.strip_prefix(p).and_then(|n| n.parse::<usize>().ok());
    if let Some(n) = num("-up=") {
        follow_room(n);
    } else if let Some(n) = num("-space=") {
        follow_space(n);
    } else if rest == "-header" {
        live_follow::open();
    } else {
        return false;
    }
    true
}

fn face_url(face: Option<&str>) -> String {
    face.filter(|f| !f.is_empty())
        .map(|f| image_url::thumbnail(f, image_url::DEFAULT_QUALITY))
        .unwrap_or_default()
}

// ---- 条目 → 卡片。显示什么由这里决定（宿主的事），每个字段怎么写成字由
// ---- `bili_core::display_format` 决定。

fn cover_url(cover: Option<&str>) -> String {
    cover
        .filter(|c| !c.is_empty())
        .map(|c| image_url::thumbnail(c, image_url::DEFAULT_QUALITY))
        .unwrap_or_default()
}

fn count(n: Option<i64>) -> String {
    n.map(display_format::count).unwrap_or_default()
}

fn duration(d: Option<i64>) -> String {
    // 时长未知或为 0 时不显示（两种卡片都是 `duration > 0`）。
    d.filter(|d| *d > 0)
        .map(display_format::duration)
        .unwrap_or_default()
}

pub(crate) fn hot_card(item: &FeedVideoItem, (now, offset): (i64, i64)) -> CardData {
    // 角标：充电 > 合作 > 服务端给的 pgc_label。哪一类由 Rust 判
    // （`FeedVideoItem::badge_kind`），文案属界面（ADR-011 决策二），与
    // 基线的 `HotVideoItemModel` 同一张表。
    let kind = item.badge_kind.as_deref();
    let corner = match kind {
        Some("charging") => "充电专属".to_owned(),
        Some("cooperation") => "合作".to_owned(),
        _ => item.pgc_label.clone().unwrap_or_default(),
    };
    CardData {
        title: item.title.clone().unwrap_or_default(),
        up_name: item.owner.name.clone().unwrap_or_default(),
        // 不公开的计数（服务端给字符串）不显示，与基线的 CoverTopInfoBar
        // 跳过 null 一致。
        view: count(item.stat.view),
        danmaku: count(item.stat.danmaku),
        duration: duration(item.duration),
        date: item
            .pubdate
            .map(|t| display_format::relative_date(t, now, offset))
            .unwrap_or_default(),
        badge: String::new(),
        corner: corner.clone(),
        corner_error: kind == Some("charging"),
        follow_stat: false,
        cover_url: cover_url(item.cover.as_deref()),
        bvid: item.video_bvid().unwrap_or_default().to_owned(),
    }
}

/// PGC 排行榜卡片，对应基线的 `PgcRankCard`：封面上是播放数与追番数，
/// 没有 UP 主；「更新到第几集」放在日期的位置（基线的 `metaBuilder`
/// 也是占那一行的右侧）。
fn pgc_rank_card(item: &PgcRankItem) -> CardData {
    CardData {
        title: item.title.clone().unwrap_or_default(),
        up_name: String::new(),
        // 两个计数缺失时都是 0（基线 `?? 0`），照样显示，与基线一致。
        view: display_format::count(item.view),
        danmaku: display_format::count(item.follow),
        duration: String::new(),
        date: item.new_ep_index_show.clone().unwrap_or_default(),
        badge: String::new(),
        corner: String::new(),
        corner_error: false,
        follow_stat: true,
        cover_url: cover_url(item.cover.as_deref()),
        // 番剧详情是 PGC 页，不在 #369。
        bvid: String::new(),
    }
}

/// 推荐卡片，对应基线的 `VideoCardV`：日期只有 Web / 桌面端有，且用
/// 紧凑格式；封面底部的角标是番剧标签或推荐理由。
fn rcmd_card(item: &RcmdItem, (now, offset): (i64, i64)) -> CardData {
    let badge = if item.goto.as_deref() == Some("bangumi") {
        item.pgc_badge.clone()
    } else {
        item.rcmd_reason.clone()
    };
    CardData {
        title: item.title.clone().unwrap_or_default(),
        up_name: item.owner_name.clone().unwrap_or_default(),
        view: count(item.view),
        // 「动态」卡没有弹幕数（VideoCardV：`goto != 'picture'`）。
        danmaku: if item.goto.as_deref() == Some("picture") {
            String::new()
        } else {
            count(item.danmaku)
        },
        duration: duration(Some(item.duration)),
        date: item
            .pubdate
            .map(|t| display_format::relative_date_compact(t, now, offset))
            .unwrap_or_default(),
        badge: badge.unwrap_or_default(),
        corner: String::new(),
        corner_error: false,
        follow_stat: false,
        cover_url: cover_url(item.cover.as_deref()),
        bvid: item.video_bvid().unwrap_or_default().to_owned(),
    }
}

/// 直播卡片，对应基线的 `LiveCardVApp`：封面左上角是围观数（与
/// 播放数同一个图标，`CoverWatchedPill`），主播名胶囊 + 标题，信息行右侧是
/// 分区名（`liveMeta`，占日期那一格）。封面地址在 `finish` 里按封面 / 首帧
/// 填。
fn live_card(item: &LiveRoomCard) -> CardData {
    CardData {
        title: item.title.clone().unwrap_or_default(),
        up_name: item.uname.clone().unwrap_or_default(),
        view: item.watched_text.clone().unwrap_or_default(),
        danmaku: String::new(),
        duration: String::new(),
        date: item.area_name.clone().unwrap_or_default(),
        badge: String::new(),
        corner: String::new(),
        corner_error: false,
        follow_stat: false,
        cover_url: String::new(),
        // 没有 BV 号：点卡片喊 `open-room`，见 [`open_live_card`]。
        bvid: String::new(),
    }
}

/// 点直播标签第 `i` 张卡（基线 `LiveCardVApp` 的 `PageUtils.toLiveRoom(item.roomid)`，
/// #577）。房间号缺失不响应。
fn open_live_card(i: i32) {
    let Ok(i) = usize::try_from(i) else { return };
    let room = with_state(|s| s.live_sel.rooms.get(i).copied().flatten()).flatten();
    if let Some(room) = room {
        crate::live_room::open_live_room(room);
    }
}

pub(crate) fn to_card(c: CardData) -> VideoCard {
    VideoCard {
        title: c.title.into(),
        up_name: c.up_name.into(),
        view: c.view.into(),
        danmaku: c.danmaku.into(),
        duration: c.duration.into(),
        date: c.date.into(),
        badge: c.badge.into(),
        corner: c.corner.into(),
        corner_error: c.corner_error,
        follow_stat: c.follow_stat,
        glow: Default::default(),
        cover: Image::default(),
        cover_url: c.cover_url.into(),
        bvid: c.bvid.into(),
        menu: false,
    }
}

/// 给 `from` 之后的卡片取封面。缓存命中的当场贴上，其余异步取回再贴。
fn load_covers(rt: &Handle, covers: &Arc<Covers>, kind: Kind, model: &FeedList, from: usize) {
    for row in from..model.row_count() {
        let Some(card) = model.row_data(row) else {
            continue;
        };
        let url = card.cover_url.to_string();
        if url.is_empty() {
            continue;
        }
        if let Some(px) = covers.cached(&url) {
            set_cover(model, row, &url, &px);
            continue;
        }
        let covers = covers.clone();
        rt.spawn(async move {
            if let Some(px) = covers.load(&url).await {
                let _ = slint::invoke_from_event_loop(move || {
                    STATE.with_borrow_mut(|s| {
                        if let Some(feed) = s.as_mut().and_then(|s| s.feed(kind)) {
                            set_cover(&feed.model, row, &url, &px);
                        }
                    });
                });
            }
        });
    }
}

/// 只有那一行的封面地址仍是这张图时才贴：刷新后同一行可能已经换了视频。
pub(crate) fn set_cover(model: &impl Model<Data = VideoCard>, row: usize, url: &str, px: &Pixels) {
    if let Some(mut card) = model.row_data(row)
        && card.cover_url.as_str() == url
    {
        if card.glow.alpha() != 0 {
            card.glow = slint::Color::from_argb_encoded(
                bili_core::cover_scrim::cover_dominant_argb(px.as_bytes()),
            );
        }
        card.cover = Image::from_rgba8(px.clone());
        model.set_row_data(row, card);
    }
}

/// 给 `CardText.indent` 用：返回能顶开 `width`（逻辑像素）的全角空格。
///
/// 全角空格的宽度等于字号（14 px），个数取 `round(width / 14)`：向上取整时
/// 胶囊后面会空出将近一个字，比基线松得多。
pub fn indent(width: f32) -> SharedString {
    const EM: f32 = 14.0;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 胶囊宽度为正且很小
    let n = (width / EM).round().max(0.0) as usize;
    "\u{3000}".repeat(n).into()
}
