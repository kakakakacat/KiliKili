//! 直播搜索（#574，EPIC #355 模块 9）。
//!
//! 对应基线 `v0.1.0:lib/pages/live_search/`（`LiveSearchPage` /
//! `LiveSearchController`，子页 `LiveSearchChildPage` /
//! `LiveSearchChildController`，卡片 `LiveCardVSearch` / `LiveSearchUserItem`），
//! 入口是直播分区详情页（#573）右上角的搜索。
//!
//! - **提交**（回车或点搜索）：输入为空不理；纯数字（基线
//!   `IdUtils.digitOnlyRegExp`）直接进那个直播间；否则显示结果，两个标签都
//!   回到顶部、重取首屏（基线 `onReload`）。
//! - **两个标签**「正在直播」「主播」各一份列表与页码（基线两个子控制器），
//!   接口 `bili_api::live::fetch_search`，`kind` 是 `room` / `user`。每页回来把
//!   服务端总数（`total_room` / `total_user`，缺失算 0）写到标签上；累计条数
//!   达到总数即到底（与分区列表同一条规则
//!   `bili_domain::live::live_feed_reached_end` 的 `Second { count }`）。
//!   空页到底由 [`Pager`] 负责。再点当前标签回到顶部。
//! - **清空**：有字时清字、总数复位、收起结果；没字时返回（界面上判断）。
//!   输入框被删空也收起结果。
//! - **点卡片 / 点主播**都进直播间（基线 `PageUtils.toLiveRoom(item.roomid)`），
//!   房间号缺失不响应。
//!
//! 与基线的差别：翻页用提交时的关键词（基线用输入框里的当前文字，改了字没
//! 提交再翻页会混着搜）；纯数字超出 `i64` 时当普通关键词搜（基线
//! `int.parse` 抛异常）；卡片没有长按 / 右键「保存封面」；
//! 标签之间不能左右滑；下一页失败时页脚显示原因、可点重试（基线静默）。
//!
//! 调试（`KK_NAV`）：`live-search` 打开，`live-search-submit=关键词` 填字并
//! 提交，`live-search-tab=n` 点第 n 个标签，`live-search-more` 当前标签取下
//! 一页，`live-search-room=n` / `live-search-user=n` 点第 n 项，
//! `live-search-clear` 点清空。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::display_format;
use bili_domain::live::{
    LiveFeedEndHint, LiveSearchData, LiveSearchRoom, LiveSearchUser, live_feed_reached_end,
};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;
use virtual_list::{Config, Sizing};

use super::{CardData, cover_url, set_cover, to_card};
use crate::covers::Covers;
use crate::feed_slots::{self, FeedList};
use crate::pager::{Outcome, Pager, Ticket};
use crate::retry::{LoadError, auto_retry};
use crate::session::{Session, api};
use crate::slots::SlotList;
use crate::{
    AppWindow, FeedPhase, FeedSlots, FooterPhase, LiveSearch, LiveSearchUser as UserItem, VideoCard,
};

/// 页号（`app.slint` 的 `page`）。
pub const PAGE: i32 = 72;

/// 两个标签（基线 `LiveSearchType`），下标即标签序号。
const KINDS: [&str; 2] = ["room", "user"];
const ROOM: usize = 0;
const USER: usize = 1;
/// 主播一格的高（`live_search.slint` 的 `UserGrid.cell-h`）。
const USER_ROW_HEIGHT: f32 = 60.0;
/// 可见区上下各多摆多远（#938）。
const USER_OVERSCAN: f32 = 300.0;

/// 一个标签（基线一个 `LiveSearchChildController`）。
struct Tab {
    pager: Pager,
    /// 只摆可见区附近的几行（#938）。
    rooms_model: Rc<FeedList>,
    /// 主播列表，界面只实例化可见区附近的几格（#938）。
    users_model: Rc<SlotList<UserItem>>,
    /// 每项的房间号，与列表同序。
    room_ids: Vec<Option<i64>>,
    /// 服务端总数（基线 `counts`，`-1` 记作 `None`）。
    total: Option<i64>,
    phase: FeedPhase,
    error: SharedString,
    footer: FooterPhase,
    footer_error: SharedString,
    scroll_token: i32,
}

impl Tab {
    fn new(rooms_model: Rc<FeedList>, users_model: Rc<SlotList<UserItem>>) -> Self {
        Self {
            pager: Pager::default(),
            rooms_model,
            users_model,
            room_ids: Vec::new(),
            total: None,
            phase: FeedPhase::Loading,
            error: SharedString::new(),
            footer: FooterPhase::Idle,
            footer_error: SharedString::new(),
            scroll_token: 0,
        }
    }

    fn len(&self, kind: usize) -> usize {
        if kind == ROOM {
            self.rooms_model.row_count()
        } else {
            self.users_model.row_count()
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
    /// 提交时的关键词（翻页沿用它）。
    keyword: String,
    tabs: [Tab; 2],
    current: usize,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

/// 主播列表（#938）。`shown` 为假的那份属于「正在直播」标签，它不摆主播，总长不报给
/// 界面。
fn user_list(app: &AppWindow, shown: bool) -> Rc<SlotList<UserItem>> {
    let weak = app.as_weak();
    Rc::new(SlotList::new(
        Config {
            sizing: Sizing::Fixed(USER_ROW_HEIGHT),
            lanes: 1,
            spacing: 0.,
            cross_spacing: 0.,
            overscan: USER_OVERSCAN,
        },
        1,
        |_| 0,
        move |extent| {
            if shown && let Some(app) = weak.upgrade() {
                app.global::<LiveSearch>().set_user_extent(extent);
            }
        },
    ))
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let ui = app.global::<LiveSearch>();
    ui.on_submit(submit);
    ui.on_edited(|text| edited(&text));
    ui.on_clear(clear);
    ui.on_select_tab(|i| select_tab(usize::try_from(i).unwrap_or(usize::MAX)));
    ui.on_tap_room(|i| tap(ROOM, usize::try_from(i).unwrap_or(usize::MAX)));
    ui.on_tap_user(|i| tap(USER, usize::try_from(i).unwrap_or(usize::MAX)));
    ui.on_load_more(|k| load_more(usize::try_from(k).unwrap_or(usize::MAX)));
    ui.on_retry(|k| retry(usize::try_from(k).unwrap_or(usize::MAX)));
    ui.on_refresh(|k| refresh(usize::try_from(k).unwrap_or(usize::MAX), true));
    // 各标签都有一份直播间网格和一份主播列表，只有「直播间」标签的网格和「主播」
    // 标签的列表摆到界面上，另外两份是占位。
    let slots = app.global::<FeedSlots>();
    let users = user_list(app, true);
    let tabs = [
        Tab::new(
            FeedList::attach(&slots, feed_slots::LIVE_SEARCH),
            user_list(app, false),
        ),
        Tab::new(
            FeedList::detached(&slots, feed_slots::LIVE_SEARCH),
            users.clone(),
        ),
    ];
    ui.set_rooms(tabs[ROOM].rooms_model.items());
    ui.set_users(users.source());
    ui.set_user_slots(users.rows(0));
    ui.set_user_spots(users.spots(0));
    // 不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    ui.on_arrange_users(move |view, fresh| users.arrange(&view, fresh));
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        generation: 0,
        keyword: String::new(),
        tabs,
        current: 0,
    }));
}

/// 打开直播搜索（基线 `Get.to(const LiveSearchPage())`）：每次都是新的一页。
pub fn open() {
    let ok = with_state(|s| {
        s.generation += 1;
        s.keyword.clear();
        s.current = 0;
        for t in &mut s.tabs {
            t.pager = Pager::default();
            t.rooms_model.set_vec(Vec::new());
            t.users_model.set_vec(Vec::new());
            t.room_ids.clear();
            t.total = None;
            t.phase = FeedPhase::Loading;
            t.footer = FooterPhase::Idle;
        }
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<LiveSearch>();
            ui.set_keyword(SharedString::new());
            ui.set_has_data(false);
            ui.set_tab(0);
            publish_all(&ui, s);
        }
    })
    .is_some();
    if ok {
        crate::nav::open_page(PAGE);
    }
}

fn tab_label(kind: usize, total: Option<i64>) -> String {
    let name = if kind == ROOM {
        "正在直播"
    } else {
        "主播"
    };
    format!(
        "{name} {}",
        total.map(|n| n.to_string()).unwrap_or_default()
    )
}

fn publish_labels(ui: &LiveSearch<'_>, s: &State) {
    let labels: Vec<SharedString> = (0..2)
        .map(|k| tab_label(k, s.tabs[k].total).into())
        .collect();
    ui.set_tabs(ModelRc::new(VecModel::from(labels)));
}

fn publish(ui: &LiveSearch<'_>, kind: usize, t: &Tab) {
    if kind == ROOM {
        ui.set_room_phase(t.phase);
        ui.set_room_error(t.error.clone());
        ui.set_room_footer(t.footer);
        ui.set_room_footer_error(t.footer_error.clone());
    } else {
        ui.set_user_phase(t.phase);
        ui.set_user_error(t.error.clone());
        ui.set_user_footer(t.footer);
        ui.set_user_footer_error(t.footer_error.clone());
    }
}

fn publish_all(ui: &LiveSearch<'_>, s: &State) {
    publish_labels(ui, s);
    for (k, t) in s.tabs.iter().enumerate() {
        publish(ui, k, t);
    }
}

fn scroll_top(ui: &LiveSearch<'_>, kind: usize, t: &mut Tab) {
    t.scroll_token = t.scroll_token.wrapping_add(1).max(1);
    if kind == ROOM {
        ui.set_room_scroll_token(t.scroll_token);
    } else {
        ui.set_user_scroll_token(t.scroll_token);
    }
}

/// 提交时纯数字直接进房间（基线 `IdUtils.digitOnlyRegExp` + `int.parse`）。
fn room_id_of(text: &str) -> Option<i64> {
    if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) {
        text.parse().ok()
    } else {
        None
    }
}

/// 回车 / 点搜索（基线 `submit`）。
fn submit() {
    let Some(text) = with_state(|s| {
        s.window
            .upgrade()
            .map(|app| app.global::<LiveSearch>().get_keyword().to_string())
    })
    .flatten() else {
        return;
    };
    if text.is_empty() {
        return;
    }
    if let Some(room) = room_id_of(&text) {
        crate::live_room::open_live_room(room);
        return;
    }
    let ok = with_state(|s| {
        s.keyword = text;
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<LiveSearch>();
            ui.set_has_data(true);
            for (k, t) in s.tabs.iter_mut().enumerate() {
                scroll_top(&ui, k, t);
            }
        }
    })
    .is_some();
    if ok {
        refresh(ROOM, true);
        refresh(USER, true);
    }
}

/// 输入框被删空时收起结果（基线 `onChanged`）。
fn edited(text: &str) {
    if text.is_empty() {
        with_state(|s| {
            if let Some(app) = s.window.upgrade() {
                app.global::<LiveSearch>().set_has_data(false);
            }
        });
    }
}

/// 清空按钮、输入框有字时（基线 `onClear` 的前一半；没字返回在界面上）。
fn clear() {
    with_state(|s| {
        for t in &mut s.tabs {
            t.total = None;
        }
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<LiveSearch>();
            ui.set_keyword(SharedString::new());
            ui.set_has_data(false);
            publish_labels(&ui, s);
        }
    });
}

/// 点第 `i` 个标签；点当前的回到顶部（基线 `animateToTop`）。
fn select_tab(i: usize) {
    with_state(|s| {
        if i >= s.tabs.len() {
            return;
        }
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let ui = app.global::<LiveSearch>();
        if i == s.current {
            scroll_top(&ui, i, &mut s.tabs[i]);
        } else {
            s.current = i;
            ui.set_tab(i32::try_from(i).unwrap_or(0));
        }
    });
}

struct Fetch {
    generation: u64,
    kind: usize,
    ticket: Ticket,
    keyword: String,
    rt: Handle,
    session: Arc<Session>,
}

/// 重取首屏（基线 `onReload`：先回到加载中）。
fn refresh(kind: usize, reload: bool) {
    let job = with_state(|s| {
        let (generation, keyword) = (s.generation, s.keyword.clone());
        let (rt, session) = (s.rt.clone(), s.session.clone());
        let app = s.window.upgrade();
        let t = s.tabs.get_mut(kind)?;
        let ticket = t.pager.refresh();
        if reload || t.phase != FeedPhase::Ready {
            t.phase = FeedPhase::Loading;
        }
        t.footer = FooterPhase::Idle;
        if let Some(app) = app {
            publish(&app.global::<LiveSearch>(), kind, t);
        }
        Some(Fetch {
            generation,
            kind,
            ticket,
            keyword,
            rt,
            session,
        })
    })
    .flatten();
    if let Some(job) = job {
        start(job);
    }
}

fn load_more(kind: usize) {
    let job = with_state(|s| {
        let (generation, keyword) = (s.generation, s.keyword.clone());
        let (rt, session) = (s.rt.clone(), s.session.clone());
        let app = s.window.upgrade();
        let t = s.tabs.get_mut(kind)?;
        let ticket = t.pager.more()?;
        t.footer = FooterPhase::Loading;
        if let Some(app) = app {
            publish(&app.global::<LiveSearch>(), kind, t);
        }
        Some(Fetch {
            generation,
            kind,
            ticket,
            keyword,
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
fn retry(kind: usize) {
    let first = with_state(|s| s.tabs.get(kind).map(|t| !t.pager.has_first()))
        .flatten()
        .unwrap_or(false);
    if first {
        refresh(kind, true);
    } else {
        load_more(kind);
    }
}

fn start(job: Fetch) {
    let Fetch {
        generation,
        kind,
        ticket,
        keyword,
        rt,
        session,
    } = job;
    rt.spawn(async move {
        let anon = session.get().await;
        let mut ctx = session.context(&anon, api::LIVE_SEARCH);
        bili_api::defaults::LIVE_BASE_URL.clone_into(&mut ctx.base_url);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result: Result<LiveSearchData, LoadError> = auto_retry(
            "直播搜索",
            ticket.first,
            |p: &LiveSearchData| {
                if kind == ROOM {
                    p.rooms.is_empty()
                } else {
                    p.users.is_empty()
                }
            },
            || {
                let id = session.live_identity(
                    &anon,
                    api::LIVE_SEARCH,
                    chrono::Local::now().timestamp(),
                );
                let (transport, ctx, keyword) = (&transport, &ctx, keyword.as_str());
                async move {
                    bili_api::live::fetch_search(
                        transport,
                        ctx,
                        &id,
                        ticket.page,
                        keyword,
                        KINDS[kind],
                    )
                    .await
                    .map_err(LoadError::from)
                }
            },
        )
        .await;
        let result = result.map(|p| Fetched::new(kind, p));
        let _ = slint::invoke_from_event_loop(move || finish(generation, kind, ticket, result));
    });
}

/// 主播一行（`Image` 不是 `Send`，先带回文字）。
struct UserData {
    name: String,
    face_url: String,
    living: bool,
    detail: String,
}

/// 跨线程传回来的一页。
struct Fetched {
    /// 服务端总数（基线 `totalRoom ?? 0` / `totalUser ?? 0`）。
    total: i64,
    rooms: Vec<CardData>,
    users: Vec<UserData>,
    room_ids: Vec<Option<i64>>,
}

impl Fetched {
    fn new(kind: usize, page: LiveSearchData) -> Self {
        if kind == ROOM {
            Self {
                total: page.total_room.unwrap_or(0),
                room_ids: page.rooms.iter().map(|r| r.roomid).collect(),
                rooms: page.rooms.iter().map(room_card).collect(),
                users: Vec::new(),
            }
        } else {
            Self {
                total: page.total_user.unwrap_or(0),
                room_ids: page.users.iter().map(|u| u.roomid).collect(),
                rooms: Vec::new(),
                users: page.users.iter().map(user_data).collect(),
            }
        }
    }

    fn len(&self) -> usize {
        self.room_ids.len()
    }
}

/// 直播间卡（基线 `LiveCardVSearch`）：左上角围观数，信息行是主播名（基线把
/// `item.name` 传给 `liveMeta` 的 `areaName`，排在信息行右侧）。
fn room_card(r: &LiveSearchRoom) -> CardData {
    CardData {
        title: r.title.clone().unwrap_or_default(),
        up_name: String::new(),
        view: r.watched_text.clone().unwrap_or_default(),
        danmaku: String::new(),
        duration: String::new(),
        date: r.name.clone().unwrap_or_default(),
        badge: String::new(),
        corner: String::new(),
        corner_error: false,
        follow_stat: false,
        cover_url: cover_url(r.cover.as_deref()),
        bvid: String::new(),
    }
}

/// 主播一行（基线 `LiveSearchUserItem`）。
fn user_data(u: &LiveSearchUser) -> UserData {
    UserData {
        name: u.name.clone().unwrap_or_default(),
        face_url: cover_url(u.face.as_deref()),
        living: u.live_status == Some(1),
        detail: user_detail(u),
    }
}

fn user_detail(u: &LiveSearchUser) -> String {
    format!(
        "分区: {}    关注数: {}",
        u.area_name.as_deref().unwrap_or_default(),
        display_format::count(u.fans_num.unwrap_or(0))
    )
}

fn finish(generation: u64, kind: usize, ticket: Ticket, result: Result<Fetched, LoadError>) {
    with_state(|s| {
        if s.generation != generation {
            return;
        }
        let (rt, covers, window) = (s.rt.clone(), s.covers.clone(), s.window.clone());
        let Some(t) = s.tabs.get_mut(kind) else {
            return;
        };
        let outcome = t.pager.finish(
            ticket,
            result.as_ref().map(|f| (f.len(), 1)).map_err(|_| ()),
        );
        if outcome == Outcome::Stale {
            return;
        }
        let mut total_changed = false;
        match (outcome, result) {
            (Outcome::Replace | Outcome::Append, Ok(f)) => {
                // 基线 `getDataList`：每页都把总数写到标签上。
                t.total = Some(f.total);
                total_changed = true;
                let replace = outcome == Outcome::Replace;
                let n = f.len();
                let loaded = if replace { n } else { t.len(kind) + n };
                // 基线 `checkIsEnd`：累计条数达到总数即到底。
                if n > 0
                    && live_feed_reached_end(
                        LiveFeedEndHint::Second {
                            count: Some(f.total),
                        },
                        ticket.first,
                        loaded,
                    )
                {
                    t.pager.mark_end();
                }
                let from = if replace { 0 } else { t.len(kind) };
                if replace {
                    t.room_ids = f.room_ids;
                } else {
                    t.room_ids.extend(f.room_ids);
                }
                if kind == ROOM {
                    let cards: Vec<VideoCard> = f.rooms.into_iter().map(to_card).collect();
                    if replace {
                        t.rooms_model.set_vec(cards);
                    } else {
                        t.rooms_model.extend(cards);
                    }
                    load_covers(&rt, &covers, generation, &t.rooms_model, from);
                } else {
                    let rows: Vec<UserItem> = f
                        .users
                        .into_iter()
                        .map(|u| UserItem {
                            face: covers
                                .cached(&u.face_url)
                                .map(Image::from_rgba8)
                                .unwrap_or_default(),
                            name: u.name.into(),
                            face_url: u.face_url.into(),
                            living: u.living,
                            detail: u.detail.into(),
                        })
                        .collect();
                    if replace {
                        t.users_model.set_vec(rows);
                    } else {
                        t.users_model.extend(rows);
                    }
                    load_faces(&rt, &covers, generation, &t.users_model, from);
                }
                t.phase = FeedPhase::Ready;
                t.footer = if t.pager.is_end() {
                    FooterPhase::End
                } else {
                    FooterPhase::Idle
                };
            }
            (Outcome::FirstFailed, Err(e)) => {
                // 基线首屏失败整页换成 HttpError（不留旧列表）。
                t.rooms_model.set_vec(Vec::new());
                t.users_model.set_vec(Vec::new());
                t.room_ids.clear();
                t.phase = FeedPhase::Error;
                t.error = e.message.into();
            }
            (Outcome::MoreFailed, Err(e)) => {
                t.footer = FooterPhase::Error;
                t.footer_error = e.message.into();
            }
            _ => {}
        }
        if let Some(app) = window.upgrade() {
            let ui = app.global::<LiveSearch>();
            publish(&ui, kind, &s.tabs[kind]);
            if total_changed {
                publish_labels(&ui, s);
            }
        }
    });
}

/// 给 `from` 之后的卡片取封面。
fn load_covers(rt: &Handle, covers: &Arc<Covers>, generation: u64, model: &FeedList, from: usize) {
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
                        if s.generation == generation {
                            set_cover(&s.tabs[ROOM].rooms_model, row, &url, &px);
                        }
                    });
                });
            }
        });
    }
}

/// 给 `from` 之后的主播取头像。
fn load_faces(
    rt: &Handle,
    covers: &Arc<Covers>,
    generation: u64,
    model: &SlotList<UserItem>,
    from: usize,
) {
    for row in from..model.row_count() {
        let Some(item) = model.row_data(row) else {
            continue;
        };
        let url = item.face_url.to_string();
        if url.is_empty() || covers.cached(&url).is_some() {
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
                        let model = &s.tabs[USER].users_model;
                        if let Some(mut item) = model.row_data(row)
                            && item.face_url.as_str() == url
                        {
                            item.face = Image::from_rgba8(px);
                            model.set_row_data(row, item);
                        }
                    });
                });
            }
        });
    }
}

/// 点第 `i` 项（基线 `PageUtils.toLiveRoom(item.roomid)`）。
fn tap(kind: usize, i: usize) {
    let room = with_state(|s| {
        s.tabs
            .get(kind)
            .and_then(|t| t.room_ids.get(i).copied().flatten())
    })
    .flatten();
    if let Some(room) = room {
        crate::live_room::open_live_room(room);
    }
}

/// 调试（`KK_NAV`）。认得就返回 `true`。
pub fn debug_run(action: &str) -> bool {
    let Some(rest) = action.strip_prefix("live-search") else {
        return false;
    };
    let num = |p: &str| rest.strip_prefix(p).and_then(|n| n.parse::<usize>().ok());
    if rest.is_empty() {
        open();
    } else if let Some(text) = rest.strip_prefix("-submit=") {
        let typed = with_state(|s| {
            if let Some(app) = s.window.upgrade() {
                app.global::<LiveSearch>().set_keyword(text.into());
            }
        });
        if typed.is_some() {
            submit();
        }
    } else if let Some(n) = num("-tab=") {
        select_tab(n);
    } else if let Some(n) = num("-room=") {
        tap(ROOM, n);
    } else if let Some(n) = num("-user=") {
        tap(USER, n);
    } else if rest == "-more" {
        if let Some(k) = with_state(|s| s.current) {
            load_more(k);
        }
    } else if rest == "-clear" {
        clear();
    } else {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_open_room() {
        assert_eq!(room_id_of("21452505"), Some(21_452_505));
        assert_eq!(room_id_of("0"), Some(0));
        assert_eq!(room_id_of("12a"), None);
        assert_eq!(room_id_of(" 12"), None);
        assert_eq!(room_id_of(""), None);
        assert_eq!(room_id_of("１２"), None);
        // 超出 i64：当普通关键词搜。
        assert_eq!(room_id_of("99999999999999999999"), None);
    }

    #[test]
    fn labels() {
        assert_eq!(tab_label(ROOM, None), "正在直播 ");
        assert_eq!(tab_label(ROOM, Some(12)), "正在直播 12");
        assert_eq!(tab_label(USER, Some(0)), "主播 0");
    }

    #[test]
    fn user_line() {
        let u = LiveSearchUser {
            roomid: Some(1),
            name: Some("a".into()),
            face: None,
            live_status: Some(1),
            area_name: Some("单机游戏".into()),
            fans_num: Some(123_456),
        };
        assert_eq!(user_detail(&u), "分区: 单机游戏    关注数: 12.3万");
        let d = user_data(&u);
        assert!(d.living);
        let none = LiveSearchUser {
            area_name: None,
            fans_num: None,
            live_status: Some(0),
            ..u
        };
        assert_eq!(user_detail(&none), "分区:     关注数: 0");
        assert!(!user_data(&none).living);
    }
}
