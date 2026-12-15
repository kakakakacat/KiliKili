//! 直播分区详情页（#573，EPIC #355 模块 9）。
//!
//! 对应基线 `v0.1.0:lib/pages/live_area_detail/`（`LiveAreaDetailPage` /
//! `LiveAreaDetailController`，子页 `LiveAreaChildPage` /
//! `LiveAreaChildController`），入口是「全部标签」页（#572）点宫格或常用。
//!
//! - **子分区**：打开时取同一父分区下的子分区（`bili_api::live::fetch_room_area_list`，
//!   「推荐」槽位），失败或为空按 `retry.rs` 自动重试。取到且非空：顶部一排
//!   子分区标签，初始选中点进来的那个（按 id 找，找不到落在第一个）；否则
//!   （失败或为空）只有点进来那个分区、没有标签行——同基线。
//! - **每个子分区**各有一份列表、页码、排序与排序标签（基线每个子页一个
//!   控制器、keep-alive）。第一次切到时才取首屏。列表是分区二级列表
//!   `bili_api::live::fetch_second_list`，到底判断用
//!   `bili_domain::live::live_feed_reached_end`（`count`）；排序标签每次回来都
//!   换成服务端给的，高亮按当前排序找、找不到落在第一个（基线
//!   `max(0, indexWhere)`）。点排序标签：正在加载就不理（基线 `isLoading`），
//!   否则刷新并回到顶部。
//! - **再点当前子分区**回到顶部（基线 `animateToTop`）。
//! - **封面 / 首帧**：整页一个开关，所有子分区一起换（基线 `showFirstFrame`）。
//! - **显示菜单**：全屏宫格，点一格关菜单并切到那个子分区。
//! - **点卡片**进直播间（`live_room::open_live_room`），房间号缺失不响应；
//!   **搜索**进直播搜索（`live_search`，#574）。
//!
//! 与基线的差别：子分区之间不能左右滑，只能点标签；切换后各子分区不留滚动
//! 位置（回到顶部）；下一页失败时页脚显示原因、可点重试（基线静默）。
//!
//! 调试（`KK_NAV`）：`live-area-detail=<子分区 id>-<父分区 id>[-父分区名]` 打开（`KK_NAV` 按逗号拆动作），
//! `live-area-detail-tab=n` 点第 n 个子分区，`live-area-detail-tag=n` 点第 n 个
//! 排序，`live-area-detail-menu` 开菜单，`live-area-detail-pick=n` 点菜单第 n 格，
//! `live-area-detail-frame` 切封面 / 首帧，`live-area-detail-more` 取下一页，
//! `live-area-detail-card=n` 点第 n 张卡，`live-area-detail-search` 点搜索。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::image_url;
use bili_domain::live::{LiveArea, LiveFeedEndHint, LiveSecondPage, live_feed_reached_end};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use super::{CardData, cover_url, live_card, pick_cover, set_cover, to_card};
use crate::covers::Covers;
use crate::feed_slots::{self, FeedList};
use crate::pager::{Outcome, Pager, Ticket};
use crate::retry::{LoadError, auto_retry};
use crate::session::{Session, api};
use crate::slots::SlotList;
use crate::{AppWindow, FeedPhase, FeedSlots, FooterPhase, LiveAreaCell, LiveAreaDetail};

/// 页号（`app.slint` 的 `page`）。
pub const PAGE: i32 = 70;

/// 一个子分区（基线一个 `LiveAreaChildController`）。
struct Child {
    area_id: i64,
    parent_id: i64,
    pager: Pager,
    /// 有请求在飞（基线 `isLoading`）。
    busy: bool,
    /// 只摆可见区附近的几行（#938）。各子分区轮流摆在同一个网格上，切过去时
    /// `show`。
    model: Rc<FeedList>,
    /// 每张卡的房间号与 `(封面, 首帧)`，与 `model` 同序。
    rooms: Vec<Option<i64>>,
    covers: Vec<(String, String)>,
    /// 排序标签 `(名字, sort_type)`（基线 `newTags`）。
    tags: Vec<(String, Option<String>)>,
    sort_type: Option<String>,
    tag_index: i32,
    phase: FeedPhase,
    error: SharedString,
    footer: FooterPhase,
    footer_error: SharedString,
    /// 首屏发过没有（第一次切到时才发）。
    started: bool,
}

impl Child {
    fn new(area_id: i64, parent_id: i64, slots: &FeedSlots<'_>) -> Self {
        Self {
            area_id,
            parent_id,
            pager: Pager::default(),
            busy: false,
            model: FeedList::detached(slots, feed_slots::LIVE_AREA),
            rooms: Vec::new(),
            covers: Vec::new(),
            tags: Vec::new(),
            sort_type: None,
            tag_index: 0,
            phase: FeedPhase::Loading,
            error: SharedString::new(),
            footer: FooterPhase::Idle,
            footer_error: SharedString::new(),
            started: false,
        }
    }
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    /// 每次打开加一，对不上的回调丢掉。
    generation: u64,
    /// 点进来的分区。
    area_id: i64,
    parent_id: i64,
    /// 子分区列表（取到且非空时才有，与标签行同序）。
    areas: Vec<LiveArea>,
    children: Vec<Child>,
    current: usize,
    first_frame: bool,
    scroll_token: i32,
    /// 「显示菜单」的宫格，界面只实例化可见区附近的几格（#938）。
    cells: Rc<SlotList<LiveAreaCell>>,
}

impl State {
    fn child(&mut self) -> Option<&mut Child> {
        self.children.get_mut(self.current)
    }
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let weak = app.as_weak();
    let cells = Rc::new(SlotList::new(
        super::live_area::area_grid_config(),
        1,
        |_: &LiveAreaCell| 0,
        move |e| {
            if let Some(app) = weak.upgrade() {
                app.global::<LiveAreaDetail>().set_cell_extent(e);
            }
        },
    ));
    let ui = app.global::<LiveAreaDetail>();
    ui.set_cells(cells.source());
    ui.set_cell_slots(cells.rows(0));
    ui.set_cell_spots(cells.spots(0));
    // 不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    let list = cells.clone();
    ui.on_arrange_cells(move |view, fresh| list.arrange(&view, fresh));
    ui.on_select_tab(|i| select_tab(usize::try_from(i).unwrap_or(usize::MAX)));
    ui.on_select_tag(|i| select_tag(usize::try_from(i).unwrap_or(usize::MAX)));
    ui.on_toggle_first_frame(toggle_first_frame);
    ui.on_open_menu(open_menu);
    ui.on_pick_cell(|i| pick_cell(usize::try_from(i).unwrap_or(usize::MAX)));
    ui.on_search(search);
    ui.on_tap_card(|i| tap_card(usize::try_from(i).unwrap_or(usize::MAX)));
    ui.on_load_more(load_more);
    ui.on_retry(retry);
    ui.on_refresh(|| refresh(true));
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        generation: 0,
        area_id: 0,
        parent_id: 0,
        areas: Vec::new(),
        children: Vec::new(),
        current: 0,
        first_frame: false,
        scroll_token: 0,
        cells,
    }));
}

/// 打开分区详情（基线 `Get.to(LiveAreaDetailPage(areaId, parentAreaId,
/// parentName))`）：每次都是新的一页。
pub fn open(area_id: i64, parent_id: i64, parent_name: &str) {
    let job = with_state(|s| {
        s.generation += 1;
        s.area_id = area_id;
        s.parent_id = parent_id;
        s.areas.clear();
        s.children.clear();
        s.current = 0;
        s.first_frame = false;
        s.cells.clear();
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<LiveAreaDetail>();
            ui.set_title(parent_name.into());
            ui.set_top_loading(true);
            ui.set_tabbed(false);
            ui.set_tabs(ModelRc::default());
            ui.set_current_tab(0);
            ui.set_menu_open(false);
            ui.set_menu_scroll_y(0.0);
            ui.set_first_frame(false);
            ui.set_items(ModelRc::default());
            ui.set_tags(ModelRc::default());
            ui.set_phase(FeedPhase::Loading);
        }
        (s.generation, s.rt.clone(), s.session.clone())
    });
    let Some((generation, rt, session)) = job else {
        return;
    };
    crate::nav::open_page(PAGE);
    rt.spawn(async move {
        let anon = session.get().await;
        let mut ctx = session.context(&anon, api::LIVE_ROOM_AREA_LIST);
        bili_api::defaults::LIVE_BASE_URL.clone_into(&mut ctx.base_url);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result: Result<Vec<LiveArea>, LoadError> =
            auto_retry("直播子分区", true, Vec::is_empty, || {
                let id = session.live_identity(
                    &anon,
                    api::LIVE_ROOM_AREA_LIST,
                    chrono::Local::now().timestamp(),
                );
                let (transport, ctx) = (&transport, &ctx);
                async move {
                    bili_api::live::fetch_room_area_list(transport, ctx, &id, parent_id)
                        .await
                        .map_err(LoadError::from)
                }
            })
            .await;
        let _ = slint::invoke_from_event_loop(move || areas_loaded(generation, result));
    });
}

/// 子分区列表回来了（基线 `getDataList` + `_buildBody` 的三个分支）。
fn areas_loaded(generation: u64, result: Result<Vec<LiveArea>, LoadError>) {
    let ok = with_state(|s| {
        if s.generation != generation {
            return false;
        }
        let areas = match result {
            Ok(areas) => areas,
            Err(e) => {
                eprintln!("[live_area_detail] 取子分区失败：{e}");
                Vec::new()
            }
        };
        let Some(app) = s.window.upgrade() else {
            return false;
        };
        let ui = app.global::<LiveAreaDetail>();
        let slots = app.global::<FeedSlots>();
        if areas.is_empty() {
            s.children = vec![Child::new(s.area_id, s.parent_id, &slots)];
            s.current = 0;
            ui.set_tabbed(false);
        } else {
            s.current = areas.iter().position(|a| a.id == s.area_id).unwrap_or(0);
            s.children = areas
                .iter()
                .map(|a| Child::new(a.id, a.parent_id, &slots))
                .collect();
            let names: Vec<SharedString> = areas
                .iter()
                .map(|a| a.name.clone().unwrap_or_default().into())
                .collect();
            ui.set_tabs(ModelRc::new(VecModel::from(names)));
            ui.set_current_tab(i32::try_from(s.current).unwrap_or(0));
            ui.set_tabbed(true);
        }
        s.areas = areas;
        ui.set_top_loading(false);
        true
    })
    .unwrap_or(false);
    if ok {
        show_current();
    }
}

/// 把当前子分区摆到界面上；第一次露面时发首屏。
fn show_current() {
    let start = with_state(|s| {
        let app = s.window.upgrade()?;
        let ui = app.global::<LiveAreaDetail>();
        ui.set_current_tab(i32::try_from(s.current).unwrap_or(0));
        let c = s.child()?;
        ui.set_items(c.model.items());
        c.model.show();
        publish(&ui, c);
        publish_tags(&ui, c);
        let first = !c.started;
        c.started = true;
        s.scroll_token = s.scroll_token.wrapping_add(1).max(1);
        ui.set_scroll_top_token(s.scroll_token);
        Some(first)
    })
    .flatten()
    .unwrap_or(false);
    if start {
        refresh(false);
    }
}

fn publish(ui: &LiveAreaDetail<'_>, c: &Child) {
    ui.set_phase(c.phase);
    ui.set_error(c.error.clone());
    ui.set_footer(c.footer);
    ui.set_footer_error(c.footer_error.clone());
}

fn publish_tags(ui: &LiveAreaDetail<'_>, c: &Child) {
    let names: Vec<SharedString> = c.tags.iter().map(|(n, _)| n.as_str().into()).collect();
    ui.set_tags(ModelRc::new(VecModel::from(names)));
    ui.set_current_tag(c.tag_index);
}

/// 当前子分区刷新（首屏、重试、换排序）。`reload` 为真时先回到加载中（基线
/// `onReload`）；否则留着旧列表直到新数据回来（基线 `onRefresh`）。
fn refresh(reload: bool) {
    let job = with_state(|s| {
        let generation = s.generation;
        let index = s.current;
        let (rt, session) = (s.rt.clone(), s.session.clone());
        let app = s.window.upgrade();
        let c = s.child()?;
        let ticket = c.pager.refresh();
        c.busy = true;
        if reload || c.phase != FeedPhase::Ready {
            c.phase = FeedPhase::Loading;
        }
        c.footer = FooterPhase::Idle;
        if let Some(app) = app {
            publish(&app.global::<LiveAreaDetail>(), c);
        }
        Some(Fetch {
            generation,
            index,
            ticket,
            area_id: c.area_id,
            parent_id: c.parent_id,
            sort_type: c.sort_type.clone(),
            rt,
            session,
        })
    })
    .flatten();
    if let Some(job) = job {
        start(job);
    }
}

fn load_more() {
    let job = with_state(|s| {
        let generation = s.generation;
        let index = s.current;
        let (rt, session) = (s.rt.clone(), s.session.clone());
        let app = s.window.upgrade();
        let c = s.child()?;
        let ticket = c.pager.more()?;
        c.busy = true;
        c.footer = FooterPhase::Loading;
        if let Some(app) = app {
            publish(&app.global::<LiveAreaDetail>(), c);
        }
        Some(Fetch {
            generation,
            index,
            ticket,
            area_id: c.area_id,
            parent_id: c.parent_id,
            sort_type: c.sort_type.clone(),
            rt,
            session,
        })
    })
    .flatten();
    if let Some(job) = job {
        start(job);
    }
}

/// 整页错误的「重试」重取首屏；页脚的「重试」重发下一页。
fn retry() {
    let first = with_state(|s| s.child().map(|c| !c.pager.has_first()))
        .flatten()
        .unwrap_or(false);
    if first {
        refresh(true);
    } else {
        load_more();
    }
}

struct Fetch {
    generation: u64,
    index: usize,
    ticket: Ticket,
    area_id: i64,
    parent_id: i64,
    sort_type: Option<String>,
    rt: Handle,
    session: Arc<Session>,
}

fn start(job: Fetch) {
    let Fetch {
        generation,
        index,
        ticket,
        area_id,
        parent_id,
        sort_type,
        rt,
        session,
    } = job;
    rt.spawn(async move {
        let anon = session.get().await;
        let mut ctx = session.context(&anon, api::LIVE_SECOND_LIST);
        bili_api::defaults::LIVE_BASE_URL.clone_into(&mut ctx.base_url);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result: Result<LiveSecondPage, LoadError> = auto_retry(
            "直播分区列表",
            ticket.first,
            |p: &LiveSecondPage| p.cards.is_empty(),
            || {
                let id = session.live_identity(
                    &anon,
                    api::LIVE_SECOND_LIST,
                    chrono::Local::now().timestamp(),
                );
                let (transport, ctx, sort_type) = (&transport, &ctx, sort_type.as_deref());
                async move {
                    bili_api::live::fetch_second_list(
                        transport,
                        ctx,
                        &id,
                        ticket.page,
                        Some(area_id),
                        Some(parent_id),
                        sort_type,
                    )
                    .await
                    .map_err(LoadError::from)
                }
            },
        )
        .await;
        let result = result.map(Fetched::from);
        let _ = slint::invoke_from_event_loop(move || finish(generation, index, ticket, result));
    });
}

/// 跨线程传回来的一页（`VideoCard` 里有 `Image`，不是 `Send`）。
struct Fetched {
    count: Option<i64>,
    cards: Vec<CardData>,
    rooms: Vec<Option<i64>>,
    covers: Vec<(String, String)>,
    tags: Vec<(String, Option<String>)>,
}

impl From<LiveSecondPage> for Fetched {
    fn from(page: LiveSecondPage) -> Self {
        Self {
            count: page.count,
            cards: page.cards.iter().map(live_card).collect(),
            rooms: page.cards.iter().map(|c| c.roomid).collect(),
            covers: page
                .cards
                .iter()
                .map(|c| {
                    (
                        cover_url(c.cover.as_deref()),
                        cover_url(c.system_cover.as_deref()),
                    )
                })
                .collect(),
            tags: page
                .tags
                .into_iter()
                .map(|t| (t.name.unwrap_or_default(), t.sort_type))
                .collect(),
        }
    }
}

fn finish(generation: u64, index: usize, ticket: Ticket, result: Result<Fetched, LoadError>) {
    with_state(|s| {
        if s.generation != generation {
            return;
        }
        let first_frame = s.first_frame;
        let current = s.current == index;
        let (rt, covers, window) = (s.rt.clone(), s.covers.clone(), s.window.clone());
        let Some(c) = s.children.get_mut(index) else {
            return;
        };
        let outcome = c.pager.finish(
            ticket,
            result.as_ref().map(|f| (f.cards.len(), 1)).map_err(|_| ()),
        );
        if outcome == Outcome::Stale {
            return;
        }
        c.busy = false;
        let mut tags_changed = false;
        match (outcome, result) {
            (Outcome::Replace | Outcome::Append, Ok(mut f)) => {
                for (card, cv) in f.cards.iter_mut().zip(&f.covers) {
                    pick_cover(cv, first_frame).clone_into(&mut card.cover_url);
                }
                let replace = outcome == Outcome::Replace;
                let loaded = if replace {
                    f.cards.len()
                } else {
                    c.model.row_count() + f.cards.len()
                };
                // 基线 `checkIsEnd`：只在非空时看（空页 Pager 已判到底）。
                if !f.cards.is_empty()
                    && live_feed_reached_end(
                        LiveFeedEndHint::Second { count: f.count },
                        ticket.first,
                        loaded,
                    )
                {
                    c.pager.mark_end();
                }
                // 基线 `getDataList`：每次回来都换排序标签、重算高亮。
                c.tag_index = c
                    .sort_type
                    .as_ref()
                    .map_or_else(
                        || f.tags.iter().position(|(_, t)| t.is_none()),
                        |cur| f.tags.iter().position(|(_, t)| t.as_ref() == Some(cur)),
                    )
                    .and_then(|p| i32::try_from(p).ok())
                    .unwrap_or(0);
                c.tags = f.tags;
                tags_changed = true;
                let from = if replace {
                    c.model
                        .set_vec(f.cards.into_iter().map(to_card).collect::<Vec<_>>());
                    c.rooms = f.rooms;
                    c.covers = f.covers;
                    0
                } else {
                    let from = c.model.row_count();
                    for card in f.cards {
                        c.model.push(to_card(card));
                    }
                    c.rooms.extend(f.rooms);
                    c.covers.extend(f.covers);
                    from
                };
                c.phase = FeedPhase::Ready;
                c.footer = if c.pager.is_end() {
                    FooterPhase::End
                } else {
                    FooterPhase::Idle
                };
                load_covers(&rt, &covers, generation, index, &c.model, from);
            }
            (Outcome::FirstFailed, Err(e)) => {
                // 基线首屏失败整页换成 HttpError（不留旧列表）。
                c.model.set_vec(Vec::new());
                c.rooms.clear();
                c.covers.clear();
                c.phase = FeedPhase::Error;
                c.error = e.message.into();
            }
            (Outcome::MoreFailed, Err(e)) => {
                c.footer = FooterPhase::Error;
                c.footer_error = e.message.into();
            }
            _ => {}
        }
        if current && let Some(app) = window.upgrade() {
            let ui = app.global::<LiveAreaDetail>();
            publish(&ui, c);
            if tags_changed {
                publish_tags(&ui, c);
            }
            if ticket.first && outcome == Outcome::Replace {
                s.scroll_token = s.scroll_token.wrapping_add(1).max(1);
                ui.set_scroll_top_token(s.scroll_token);
            }
        }
    });
}

/// 给 `from` 之后的卡片取封面。
fn load_covers(
    rt: &Handle,
    covers: &Arc<Covers>,
    generation: u64,
    index: usize,
    model: &FeedList,
    from: usize,
) {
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
                    with_state(|s| {
                        if s.generation != generation {
                            return;
                        }
                        if let Some(c) = s.children.get(index) {
                            set_cover(&c.model, row, &url, &px);
                        }
                    });
                });
            }
        });
    }
}

/// 点第 `i` 个子分区；点当前的回到顶部（基线 `animateToTop`）。
fn select_tab(i: usize) {
    let switched = with_state(|s| {
        if i >= s.children.len() {
            return None;
        }
        if i == s.current {
            s.scroll_token = s.scroll_token.wrapping_add(1).max(1);
            if let Some(app) = s.window.upgrade() {
                app.global::<LiveAreaDetail>()
                    .set_scroll_top_token(s.scroll_token);
            }
            return Some(false);
        }
        s.current = i;
        Some(true)
    })
    .flatten()
    .unwrap_or(false);
    if switched {
        show_current();
    }
}

/// 点第 `i` 个排序标签（基线 `onSelectTag`）。
fn select_tag(i: usize) {
    let ok = with_state(|s| {
        let app = s.window.upgrade();
        let c = s.child()?;
        if c.busy {
            return None;
        }
        let sort = c.tags.get(i)?.1.clone();
        c.sort_type = sort;
        c.tag_index = i32::try_from(i).unwrap_or(0);
        if let Some(app) = app {
            app.global::<LiveAreaDetail>().set_current_tag(c.tag_index);
        }
        Some(())
    })
    .flatten()
    .is_some();
    if ok {
        refresh(false);
    }
}

/// 封面 / 首帧（基线 `showFirstFrame`）：所有子分区一起换图。
fn toggle_first_frame() {
    with_state(|s| {
        s.first_frame = !s.first_frame;
        let ff = s.first_frame;
        if let Some(app) = s.window.upgrade() {
            app.global::<LiveAreaDetail>().set_first_frame(ff);
        }
        for (index, c) in s.children.iter().enumerate() {
            for (row, cv) in c.covers.iter().enumerate() {
                if let Some(mut card) = c.model.row_data(row) {
                    card.cover_url = pick_cover(cv, ff).into();
                    c.model.set_row_data(row, card);
                }
            }
            load_covers(&s.rt, &s.covers, s.generation, index, &c.model, 0);
        }
    });
}

fn icon_url(area: &LiveArea) -> String {
    area.pic
        .as_deref()
        .filter(|u| !u.is_empty())
        .map(|u| image_url::thumbnail(u, image_url::DEFAULT_QUALITY))
        .unwrap_or_default()
}

/// 「显示菜单」：摆宫格并取图标。
fn open_menu() {
    with_state(|s| {
        let Some(app) = s.window.upgrade() else {
            return;
        };
        if s.areas.is_empty() {
            return;
        }
        let cells: Vec<LiveAreaCell> = s
            .areas
            .iter()
            .map(|a| {
                let url = icon_url(a);
                LiveAreaCell {
                    name: a.name.clone().unwrap_or_default().into(),
                    icon: s
                        .covers
                        .cached(&url)
                        .map(Image::from_rgba8)
                        .unwrap_or_default(),
                    icon_url: url.into(),
                }
            })
            .collect();
        let pending: Vec<(usize, String)> = cells
            .iter()
            .enumerate()
            .filter(|(_, c)| !c.icon_url.is_empty() && s.covers.cached(&c.icon_url).is_none())
            .map(|(i, c)| (i, c.icon_url.to_string()))
            .collect();
        s.cells.set_vec(cells);
        app.global::<LiveAreaDetail>().set_menu_open(true);
        let generation = s.generation;
        for (i, url) in pending {
            let covers = s.covers.clone();
            s.rt.spawn(async move {
                if let Some(px) = covers.load(&url).await {
                    let _ = slint::invoke_from_event_loop(move || {
                        with_state(|s| {
                            if s.generation != generation {
                                return;
                            }
                            if let Some(mut c) = s.cells.row_data(i)
                                && c.icon_url.as_str() == url
                            {
                                c.icon = Image::from_rgba8(px);
                                s.cells.set_row_data(i, c);
                            }
                        });
                    });
                }
            });
        }
    });
}

/// 菜单里点第 `i` 格：关菜单、切过去（基线 `Get.back(); tabController.index = i`）。
fn pick_cell(i: usize) {
    close_menu();
    select_tab(i);
}

/// 关「显示菜单」。开着时返回 `true`（`nav::back` 先关它）。
pub fn close_menu() -> bool {
    with_state(|s| {
        let app = s.window.upgrade()?;
        let ui = app.global::<LiveAreaDetail>();
        let open = ui.get_menu_open();
        ui.set_menu_open(false);
        Some(open)
    })
    .flatten()
    .unwrap_or(false)
}

/// 右上角搜索（基线 `Get.to(LiveSearchPage())`，#574）。
fn search() {
    super::live_search::open();
}

/// 点第 `i` 张卡（基线 `PageUtils.toLiveRoom(item.roomid)`）。
fn tap_card(i: usize) {
    let room = with_state(|s| s.child().and_then(|c| c.rooms.get(i).copied().flatten())).flatten();
    if let Some(room) = room {
        crate::live_room::open_live_room(room);
    }
}

/// 调试（`KK_NAV`）。认得就返回 `true`。
pub fn debug_run(action: &str) -> bool {
    let Some(rest) = action.strip_prefix("live-area-detail") else {
        return false;
    };
    let num = |p: &str| rest.strip_prefix(p).and_then(|n| n.parse::<usize>().ok());
    if let Some(args) = rest.strip_prefix('=') {
        let mut it = args.splitn(3, '-');
        let area = it.next().and_then(|n| n.trim().parse().ok());
        let parent = it.next().and_then(|n| n.trim().parse().ok());
        let name = it.next().unwrap_or("直播");
        let (Some(area), Some(parent)) = (area, parent) else {
            return false;
        };
        open(area, parent, name);
    } else if let Some(n) = num("-tab=") {
        select_tab(n);
    } else if let Some(n) = num("-tag=") {
        select_tag(n);
    } else if let Some(n) = num("-pick=") {
        pick_cell(n);
    } else if let Some(n) = num("-card=") {
        tap_card(n);
    } else if rest == "-menu" {
        open_menu();
    } else if rest == "-frame" {
        toggle_first_frame();
    } else if rest == "-more" {
        load_more();
    } else if rest == "-search" {
        search();
    } else {
        return false;
    }
    true
}
