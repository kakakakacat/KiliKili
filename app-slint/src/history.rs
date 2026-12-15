//! 观看记录页与搜索观看记录页（#422，EPIC #351 模块 5）。
//!
//! 对应基线 `HistoryPage` / `HistoryController` / `HistoryBaseController`
//! 与 `HistorySearchPage` / `HistorySearchController`。接口都在 Rust
//! （`bili_api::history`），角标、进度、翻页游标、删除 id、「已看」筛选与点开
//! 去哪在 `bili_domain::mine`（#420），观看时间的写法在
//! `bili_core::display_format::history_date`，从记录续播停在哪一 P 在
//! `bili_domain::mine::resume_part`；这里只管什么时候取、把结果摆到界面上。
//!
//! - **账号**：读、删、清空、暂停都走「观看记录」账号（基线 `Accounts.history`，
//!   [`crate::credentials::CredentialStore::history_account`]）；「稍后再看」走
//!   主账号（基线 `RustHistory.toViewLater` 的 `Accounts.main`）。
//! - **分类**：「全部」第一次取回来时带着服务端的分类（视频 / 直播 / 专栏…），
//!   之后每个分类各自一份列表与游标，切过去才取（基线 `TabBarView` 懒建）。
//! - **暂停**：状态由服务端给（`history_status`），本地存一份（存储键
//!   `history.pause`，与基线的 `historyPause` 同义），页面打开时先摆它。
//!   Slint 宿主还没有上报观看进度（心跳），所以这个开关目前只影响服务端。
//! - **多选**：右键或长按一张卡进入，各分类共用一个开关（基线
//!   `HistoryBaseController.enableMultiSelect`）；换分类时退出。搜索页自己一份。
//! - **点开**：稿件进详情页、停在记录的那一 P、从记录的进度起播
//!   （[`crate::nav::open_video_at`]）；专栏按 `article_id()` 进 Read 页（文集用 cid），
//!   直播进直播间（#577，未开播的提示），番剧进番剧详情播放页（#904），课程进课堂页（#919）。
//!
//! 调试：`KK_NAV=…:history` 打开本页，`…:history-search=关键字` 打开搜索页并搜索，
//! `…:history-menu` 弹出右上角菜单。

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::{RequestContext, TransportConfig};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::{display_format, image_url};
use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::mine::{HistoryBadgeKind, HistoryCursor, HistoryOpenKind};
use bili_domain::user::{HistoryItem, HistoryPage as Page};
use slint::{ComponentHandle, Image, ModelRc, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::Covers;
use crate::session::Session;
use crate::slots::SlotList;
use crate::store::Store;
use crate::swap_slots::{Stage, SwapList};
use crate::{
    AppWindow, FeedPhase, FooterPhase, History, HistoryCard, HistorySearch, HistorySlotSet,
};

/// 观看记录页的页号（`app.slint` 的 `page`）。
pub const HISTORY_PAGE: i32 = 11;
/// 搜索观看记录页的页号。
pub const SEARCH_PAGE: i32 = 12;

/// 存储键：服务端说观看历史已暂停（基线 `LocalCacheKey.historyPause`）。
const PAUSE_KEY: &str = bili_domain::settings::keys::HISTORY_PAUSE;
/// 每页条数（基线 `RustHistory.historyList` 的 `ps` 默认 20）。
const PAGE_SIZE: i64 = 20;

/// 哪一份列表：观看记录的第几个分类（0 是「全部」），或搜索结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Which {
    Tab(usize),
    Search,
}

struct List {
    /// 分类的 `type`（「全部」是 `all`）。搜索结果不用。
    kind: String,
    name: String,
    items: Vec<HistoryItem>,
    /// 界面只摆可见区附近的几张（#938）。
    cards: SwapList<HistoryCard>,
    /// 选中的删除 id（`HistoryItem::del_id`）。
    selected: HashSet<String>,
    phase: FeedPhase,
    error: String,
    footer: FooterPhase,
    footer_error: String,
    /// 观看记录的翻页游标。
    cursor: HistoryCursor,
    /// 搜索结果的下一页页码。
    page: i64,
    end: bool,
    loading: bool,
    /// 取过没有（分类切过去才取）。
    started: bool,
    /// 刷新时加一，丢掉在飞的旧结果。
    generation: u64,
}

impl List {
    fn new(kind: &str, name: &str) -> Self {
        Self {
            kind: kind.to_owned(),
            name: name.to_owned(),
            items: Vec::new(),
            cards: SwapList::default(),
            selected: HashSet::new(),
            phase: FeedPhase::Loading,
            error: String::new(),
            footer: FooterPhase::Idle,
            footer_error: String::new(),
            cursor: HistoryCursor::default(),
            page: 1,
            end: false,
            loading: false,
            started: false,
            generation: 0,
        }
    }
}

/// 等确认框回话的动作。
#[derive(Debug, Clone, Copy)]
enum Pending {
    Clear,
    /// 置为暂停（true）或恢复（false）。
    Pause(bool),
    RemoveSelected(Which),
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    covers: Arc<Covers>,
    store: Rc<Store>,
    /// 第 0 个是「全部」。
    tabs: Vec<List>,
    current: usize,
    selecting: bool,
    search: List,
    search_selecting: bool,
    /// 搜索页最近一次提交的关键字。
    keyword: String,
    paused: bool,
    pending: Option<Pending>,
    scroll_token: i32,
    search_scroll_token: i32,
    /// 观看记录页与搜索页的网格眼下摆的是哪一份（#938）。
    stage: Stage<HistoryCard>,
    search_stage: Stage<HistoryCard>,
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
pub fn install(
    app: &AppWindow,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    store: Rc<Store>,
) {
    let ui = app.global::<History>();
    ui.on_open(open);
    ui.on_refresh(|| {
        if let Some(i) = with_state(|s| s.current) {
            load(Which::Tab(i), true);
        }
    });
    ui.on_select_tab(|i| {
        if let Ok(i) = usize::try_from(i) {
            select_tab(i);
        }
    });
    ui.on_load_more(|| {
        if let Some(i) = with_state(|s| s.current) {
            load(Which::Tab(i), false);
        }
    });
    ui.on_retry(|| retry(None));
    ui.on_clicked(|i| clicked(None, i));
    ui.on_long_pressed(|i| long_pressed(None, i));
    ui.on_menu(|i, a| menu(None, i, a));
    ui.on_toggle_pause(ask_pause);
    ui.on_clear(ask_clear);
    ui.on_delete_viewed(delete_viewed);
    ui.on_search(|| {
        open_search();
        if let Some(app) = window() {
            app.invoke_open_page(SEARCH_PAGE);
        }
    });
    ui.on_select_all(|| select_all(None));
    ui.on_cancel_select(|| cancel_select(None));
    ui.on_remove_selected(|| ask_remove(None));
    ui.on_confirm_accept(confirm_accept);
    ui.on_confirm_cancel(confirm_cancel);
    // 可见区直接交给眼下摆的那份，不经 `with_state`（见 `swap_slots::Stage`）。
    let stage = Stage::default();
    let shown = stage.clone();
    ui.on_arrange(move |view, fresh| shown.arrange(&view, fresh));

    let ui = app.global::<HistorySearch>();
    ui.on_submit(submit);
    ui.on_load_more(|| load(Which::Search, false));
    ui.on_retry(|| retry(Some(Which::Search)));
    ui.on_clicked(|i| clicked(Some(Which::Search), i));
    ui.on_long_pressed(|i| long_pressed(Some(Which::Search), i));
    ui.on_menu(|i, a| menu(Some(Which::Search), i, a));
    ui.on_select_all(|| select_all(Some(Which::Search)));
    ui.on_cancel_select(|| cancel_select(Some(Which::Search)));
    ui.on_remove_selected(|| ask_remove(Some(Which::Search)));
    ui.on_confirm_accept(confirm_accept);
    ui.on_confirm_cancel(confirm_cancel);
    let search_stage = Stage::default();
    let shown = search_stage.clone();
    ui.on_arrange(move |view, fresh| shown.arrange(&view, fresh));

    let paused = store.settings().bool(PAUSE_KEY);
    app.global::<History>().set_paused(paused);
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        session,
        covers,
        store,
        tabs: vec![List::new("all", "全部")],
        current: 0,
        selecting: false,
        search: List::new("", ""),
        search_selecting: false,
        keyword: String::new(),
        paused,
        pending: None,
        scroll_token: 0,
        search_scroll_token: 0,
        stage,
        search_stage,
    }));
}

/// 读观看记录的请求上下文：「观看记录」账号；没有时按未登录发（服务端回
/// 「账号未登录」，错误页照常显示）。
fn read_context(session: &Session, anon: &crate::session::Anonymous) -> RequestContext {
    session
        .credentials()
        .history_account()
        .as_ref()
        .and_then(bili_api::account_request::web_context)
        .unwrap_or_else(|| Session::anonymous_context(anon))
}

/// 写操作（删、清空、暂停）的请求上下文：要带 csrf，没登录就没有。
fn write_context(session: &Session) -> Result<RequestContext, DomainError> {
    session
        .credentials()
        .history_account()
        .as_ref()
        .and_then(bili_api::account_request::web_context)
        .ok_or_else(|| DomainError::new(ErrorKind::Auth, "请先登录"))
}

// ------------------------------------------------------------------ 打开

/// 打开观看记录页（压栈时，基线每次进页面都是新控制器）：分类只剩「全部」、
/// 退出多选，重新取第一页与暂停状态。从详情页返回不走这里，列表原样还在。
fn open() {
    with_state(|s| {
        s.tabs.truncate(1);
        let all = &mut s.tabs[0];
        all.generation += 1;
        all.items.clear();
        all.cards.set_vec(Vec::new());
        all.selected.clear();
        all.phase = FeedPhase::Loading;
        s.current = 0;
        s.selecting = false;
        s.pending = None;
        publish_tabs(s);
        publish(s, Which::Tab(0));
    });
    load(Which::Tab(0), true);
    query_status();
}

/// 打开搜索页：基线每次进来都是空的。
fn open_search() {
    with_state(|s| {
        s.search.generation += 1;
        s.search.items.clear();
        s.search.cards.set_vec(Vec::new());
        s.search.selected.clear();
        s.search.phase = FeedPhase::Loading;
        s.search_selecting = false;
        s.keyword.clear();
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<HistorySearch>();
            ui.set_keyword("".into());
            ui.set_searched(false);
        }
        publish(s, Which::Search);
    });
}

fn select_tab(i: usize) {
    let need_load = with_state(|s| {
        if i >= s.tabs.len() || i == s.current {
            return false;
        }
        // 基线：多选中切分类，先退出上一个分类的多选。
        if s.selecting {
            let prev = s.current;
            clear_selection(s, Which::Tab(prev));
            s.selecting = false;
        }
        s.current = i;
        s.scroll_token = s.scroll_token.wrapping_add(1);
        if let Some(app) = s.window.upgrade() {
            app.global::<History>().set_scroll_token(s.scroll_token);
        }
        publish_tabs(s);
        publish(s, Which::Tab(i));
        !s.tabs[i].started
    })
    .unwrap_or(false);
    if need_load {
        load(Which::Tab(i), true);
    }
}

fn submit() {
    let keyword = window()
        .map(|app| {
            app.global::<HistorySearch>()
                .get_keyword()
                .trim()
                .to_owned()
        })
        .unwrap_or_default();
    // 基线：没字时不搜。
    if keyword.is_empty() {
        return;
    }
    with_state(|s| {
        s.keyword = keyword;
        if s.search_selecting {
            clear_selection(s, Which::Search);
            s.search_selecting = false;
        }
        s.search.phase = FeedPhase::Loading;
        s.search_scroll_token = s.search_scroll_token.wrapping_add(1);
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<HistorySearch>();
            ui.set_searched(true);
            ui.set_scroll_token(s.search_scroll_token);
        }
        publish(s, Which::Search);
    });
    load(Which::Search, true);
}

fn retry(which: Option<Which>) {
    let which = which.unwrap_or_else(|| Which::Tab(with_state(|s| s.current).unwrap_or(0)));
    // 首屏失败重来；翻页失败只重取下一页。
    let fresh =
        with_state(|s| list(s, which).is_none_or(|l| l.phase != FeedPhase::Ready)).unwrap_or(true);
    if !fresh {
        with_state(|s| {
            if let Some(l) = list_mut(s, which) {
                l.footer = FooterPhase::Idle;
            }
        });
    }
    load(which, fresh);
}

fn list(s: &State, which: Which) -> Option<&List> {
    match which {
        Which::Tab(i) => s.tabs.get(i),
        Which::Search => Some(&s.search),
    }
}

fn list_mut(s: &mut State, which: Which) -> Option<&mut List> {
    match which {
        Which::Tab(i) => s.tabs.get_mut(i),
        Which::Search => Some(&mut s.search),
    }
}

// ------------------------------------------------------------------ 取数

enum Job {
    History { kind: String, cursor: HistoryCursor },
    Search { keyword: String, page: i64 },
}

/// 取一页。`fresh` 从头取（刷新），否则取下一页。
fn load(which: Which, fresh: bool) {
    let job = with_state(|s| {
        let keyword = s.keyword.clone();
        let l = list_mut(s, which)?;
        if fresh {
            l.generation += 1;
            l.cursor = HistoryCursor::default();
            l.page = 1;
            l.end = false;
            l.loading = false;
            l.footer = FooterPhase::Idle;
        } else if l.loading || l.end || l.phase != FeedPhase::Ready || l.footer != FooterPhase::Idle
        {
            return None;
        }
        l.loading = true;
        l.started = true;
        if !fresh {
            l.footer = FooterPhase::Loading;
        }
        let job = match which {
            Which::Tab(_) => Job::History {
                kind: l.kind.clone(),
                cursor: l.cursor,
            },
            Which::Search => Job::Search {
                keyword,
                page: l.page,
            },
        };
        let generation = l.generation;
        publish(s, which);
        Some((job, generation, s.rt.clone(), s.session.clone()))
    })
    .flatten();
    let Some((job, generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let anon = session.get().await;
        let ctx = read_context(&session, &anon);
        let result = match job {
            Job::History { kind, cursor } => {
                bili_api::history::fetch_history_list(
                    &transport,
                    &ctx,
                    &kind,
                    PAGE_SIZE,
                    cursor.max,
                    cursor.view_at,
                )
                .await
            }
            Job::Search { keyword, page } => {
                bili_api::history::fetch_search_history(&transport, &ctx, page, &keyword).await
            }
        };
        if let Err(e) = &result {
            crate::login::note_error_code(e.code());
        }
        let _ = slint::invoke_from_event_loop(move || loaded(which, generation, fresh, result));
    });
}

fn loaded(which: Which, generation: u64, fresh: bool, result: Result<Page, DomainError>) {
    with_state(|s| {
        let (now, offset) = clock();
        let Some(l) = list_mut(s, which) else { return };
        if l.generation != generation {
            return;
        }
        l.loading = false;
        let mut new_tabs = Vec::new();
        match result {
            Ok(page) => {
                let cursor = page.next_cursor();
                if fresh {
                    l.items.clear();
                    l.cards.set_vec(Vec::new());
                    l.selected.clear();
                    // 分类只从「全部」的第一页拿一次（基线 `customHandleResponse`）。
                    if which == Which::Tab(0) {
                        new_tabs = page.tabs.clone();
                    }
                }
                let from = l.cards.row_count();
                l.cards.extend(
                    page.list
                        .iter()
                        .map(|item| card_view(item, false, now, offset)),
                );
                l.items.extend(page.list);
                match which {
                    // 观看记录：游标由 Rust 算，空页判到底。
                    Which::Tab(_) => {
                        l.cursor = cursor;
                        l.end = cursor.is_end;
                    }
                    // 搜索：按页码，空页判到底（基线 `endIfNullOrEmpty`）。
                    Which::Search => {
                        l.page += 1;
                        l.end = cursor.is_end;
                    }
                }
                l.phase = FeedPhase::Ready;
                l.error.clear();
                l.footer = if l.end {
                    FooterPhase::End
                } else {
                    FooterPhase::Idle
                };
                load_covers(s, which, from);
            }
            Err(e) => {
                if fresh || l.items.is_empty() {
                    l.phase = FeedPhase::Error;
                    l.error = e.detail().to_owned();
                } else {
                    l.footer = FooterPhase::Error;
                    l.footer_error = e.detail().to_owned();
                }
            }
        }
        if s.tabs.len() == 1 && !new_tabs.is_empty() {
            for t in new_tabs {
                s.tabs.push(List::new(
                    t.kind.as_deref().unwrap_or_default(),
                    t.name.as_deref().unwrap_or_default(),
                ));
            }
            publish_tabs(s);
        }
        publish(s, which);
    });
}

/// 现在与本地时区偏移（观看时间按本地日历日写）。
fn clock() -> (i64, i64) {
    let now = chrono::Local::now();
    (now.timestamp(), i64::from(now.offset().local_minus_utc()))
}

/// 取服务端的暂停状态，存一份到本地（基线 `HistoryController.historyStatus`）。
fn query_status() {
    let Some((rt, session)) = with_state(|s| (s.rt.clone(), s.session.clone())) else {
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let anon = session.get().await;
        let ctx = read_context(&session, &anon);
        let result = bili_api::history::fetch_history_status(&transport, &ctx).await;
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok(paused) => set_paused(paused),
            Err(e) => toast(e.detail()),
        });
    });
}

fn set_paused(paused: bool) {
    with_state(|s| {
        s.paused = paused;
        s.store.set_setting(PAUSE_KEY, paused);
        if let Some(app) = s.window.upgrade() {
            app.global::<History>().set_paused(paused);
        }
    });
}

// ------------------------------------------------------------------ 界面

fn publish_tabs(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<History>();
    let names: Vec<slint::SharedString> = s.tabs.iter().map(|t| t.name.as_str().into()).collect();
    ui.set_tabs(ModelRc::new(VecModel::from(names)));
    ui.set_current_tab(i32::try_from(s.current).unwrap_or(0));
}

/// 把一份列表的状态写到界面（观看记录只写当前分类）。
fn publish(s: &State, which: Which) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let Some(l) = list(s, which) else { return };
    let count = i32::try_from(l.selected.len()).unwrap_or(i32::MAX);
    match which {
        Which::Tab(i) => {
            if i != s.current {
                return;
            }
            let ui = app.global::<History>();
            s.stage.show(&l.cards);
            ui.set_items(l.cards.items());
            ui.set_slots(slot_set(&l.cards));
            ui.set_phase(l.phase);
            ui.set_refreshing(l.loading && l.footer != FooterPhase::Loading);
            ui.set_error(l.error.as_str().into());
            ui.set_footer(l.footer);
            ui.set_footer_error(l.footer_error.as_str().into());
            ui.set_selecting(s.selecting);
            ui.set_checked_count(count);
        }
        Which::Search => {
            let ui = app.global::<HistorySearch>();
            s.search_stage.show(&l.cards);
            ui.set_items(l.cards.items());
            ui.set_slots(slot_set(&l.cards));
            ui.set_phase(l.phase);
            ui.set_error(l.error.as_str().into());
            ui.set_footer(l.footer);
            ui.set_footer_error(l.footer_error.as_str().into());
            ui.set_selecting(s.search_selecting);
            ui.set_checked_count(count);
        }
    }
}

fn slot_set(cards: &SwapList<HistoryCard>) -> HistorySlotSet {
    HistorySlotSet {
        rows: cards.rows(),
        spots: cards.spots(),
        extent: cards.extent(),
    }
}

fn cover_url(h: &HistoryItem) -> String {
    let raw = h
        .cover
        .clone()
        .filter(|c| !c.is_empty())
        .or_else(|| h.covers.first().cloned())
        .unwrap_or_default();
    if raw.is_empty() {
        raw
    } else {
        image_url::thumbnail(&raw, image_url::DEFAULT_QUALITY)
    }
}

/// 一条的卡片：文案在这里给，判定都来自 `bili_domain::mine`。
fn card_view(h: &HistoryItem, checked: bool, now: i64, offset: i64) -> HistoryCard {
    let p = h.progress_view();
    let mut c = HistoryCard {
        title: h.title.clone().unwrap_or_default().into(),
        up_name: h.author_name.clone().unwrap_or_default().into(),
        date: h
            .view_at
            .map(|t| display_format::history_date(t, now, offset))
            .unwrap_or_default()
            .into(),
        cover_url: cover_url(h).into(),
        show_bar: p.show_bar,
        checked,
        has_up: h.author_mid.is_some() && h.author_name.as_deref().is_some_and(|n| !n.is_empty()),
        can_later: h.can_watch_later(),
        ..Default::default()
    };
    // 番剧的分集名（基线：`openKind == pgc` 且 `showTitle` 非空）。
    if h.open_kind() == HistoryOpenKind::Pgc {
        c.sub = h.show_title.clone().unwrap_or_default().into();
    }
    if let Some(b) = h.badge_view() {
        c.badge = match b.kind {
            HistoryBadgeKind::Fav => "已收藏".into(),
            HistoryBadgeKind::Badge => b.text.unwrap_or_default().into(),
        };
        c.badge_muted = b.muted;
        c.badge_low = p.has_duration;
    }
    if p.has_duration {
        c.progress = if p.finished {
            "已看完".into()
        } else {
            format!(
                "{}/{}",
                display_format::duration(h.progress.unwrap_or(0)),
                display_format::duration(h.duration.unwrap_or(0))
            )
            .into()
        };
    }
    #[allow(clippy::cast_possible_truncation)]
    {
        c.ratio = p.ratio as f32;
    }
    c
}

fn load_covers(s: &State, which: Which, from: usize) {
    let Some(l) = list(s, which) else { return };
    let generation = l.generation;
    for row in from..l.cards.row_count() {
        let Some(card) = l.cards.row_data(row) else {
            continue;
        };
        let url = card.cover_url.to_string();
        if url.is_empty() {
            continue;
        }
        if let Some(px) = s.covers.cached(&url) {
            put_cover(&l.cards, row, &url, px);
            continue;
        }
        let covers = s.covers.clone();
        s.rt.spawn(async move {
            if let Some(px) = covers.load(&url).await {
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| {
                        if let Some(l) = list(s, which)
                            && l.generation == generation
                        {
                            put_cover(&l.cards, row, &url, px);
                        }
                    });
                });
            }
        });
    }
}

fn put_cover(model: &SlotList<HistoryCard>, row: usize, url: &str, px: crate::covers::Pixels) {
    if let Some(mut card) = model.row_data(row)
        && card.cover_url.as_str() == url
    {
        card.cover = Image::from_rgba8(px);
        model.set_row_data(row, card);
    }
}

// ------------------------------------------------------------------ 点击

fn resolve(s: &State, which: Option<Which>) -> Which {
    which.unwrap_or(Which::Tab(s.current))
}

fn selecting(s: &State, which: Which) -> bool {
    match which {
        Which::Tab(_) => s.selecting,
        Which::Search => s.search_selecting,
    }
}

fn set_selecting(s: &mut State, which: Which, on: bool) {
    match which {
        Which::Tab(_) => s.selecting = on,
        Which::Search => s.search_selecting = on,
    }
}

fn clicked(which: Option<Which>, i: i32) {
    let Ok(i) = usize::try_from(i) else { return };
    let item = with_state(|s| {
        let which = resolve(s, which);
        if selecting(s, which) {
            toggle(s, which, i);
            return None;
        }
        list(s, which)?.items.get(i).cloned()
    })
    .flatten();
    if let Some(item) = item {
        open_item(&item);
    }
}

/// 右键 / 长按：进入多选并选中这一张（基线 `onLongPress`，多选中不响应）。
fn long_pressed(which: Option<Which>, i: i32) {
    let Ok(i) = usize::try_from(i) else { return };
    with_state(|s| {
        let which = resolve(s, which);
        if selecting(s, which) {
            return;
        }
        set_selecting(s, which, true);
        toggle(s, which, i);
    });
}

fn toggle(s: &mut State, which: Which, i: usize) {
    let Some(l) = list_mut(s, which) else { return };
    let Some(item) = l.items.get(i) else { return };
    let id = item.del_id();
    let checked = if l.selected.remove(&id) {
        false
    } else {
        l.selected.insert(id);
        true
    };
    if let Some(mut card) = l.cards.row_data(i) {
        card.checked = checked;
        l.cards.set_row_data(i, card);
    }
    // 基线：取消到一个都不剩就退出多选。
    if l.selected.is_empty() {
        set_selecting(s, which, false);
    }
    publish(s, which);
}

fn select_all(which: Option<Which>) {
    with_state(|s| {
        let which = resolve(s, which);
        let Some(l) = list_mut(s, which) else { return };
        l.selected = l.items.iter().map(HistoryItem::del_id).collect();
        for row in 0..l.cards.row_count() {
            if let Some(mut card) = l.cards.row_data(row)
                && !card.checked
            {
                card.checked = true;
                l.cards.set_row_data(row, card);
            }
        }
        publish(s, which);
    });
}

fn clear_selection(s: &mut State, which: Which) {
    let Some(l) = list_mut(s, which) else { return };
    l.selected.clear();
    for row in 0..l.cards.row_count() {
        if let Some(mut card) = l.cards.row_data(row)
            && card.checked
        {
            card.checked = false;
            l.cards.set_row_data(row, card);
        }
    }
}

fn cancel_select(which: Option<Which>) {
    with_state(|s| {
        let which = resolve(s, which);
        clear_selection(s, which);
        set_selecting(s, which, false);
        publish(s, which);
    });
}

/// 点开一条（基线 `onPushHistory`）：去哪由 `HistoryItem::open_kind` 判。
fn open_item(h: &HistoryItem) {
    match h.open_kind() {
        HistoryOpenKind::Video => {
            let bvid = h
                .history
                .bvid
                .clone()
                .filter(|b| !b.is_empty())
                .or_else(|| h.history.oid.and_then(bili_protocol::bvid::av_to_bv));
            match bvid {
                Some(bvid) => crate::nav::open_video_at(
                    &bvid,
                    crate::detail::Resume {
                        cid: h.history.cid,
                        page: h.history.page,
                        start_ms: h.playback_progress_ms(),
                    },
                ),
                None => not_migrated("这类记录"),
            }
        }
        HistoryOpenKind::LiveOffline => toast("直播未开播"),
        HistoryOpenKind::Live => {
            if let Some(room) = h.history.oid {
                crate::live_room::open_live_room(room);
            }
        }
        // 基线 `viewPgc(epId: history.epid, progress:)`（#904）。
        HistoryOpenKind::Pgc => {
            crate::nav::open_pgc(None, h.history.epid, h.playback_progress_ms());
        }
        // 基线 `viewPgcFromUri(uri, isPgc: false, aid: oid, progress:)`（#919）。
        HistoryOpenKind::Cheese => {
            if let Some(uri) = h.uri.as_deref().filter(|u| !u.is_empty()) {
                crate::nav::open_pugv_uri(uri, h.history.oid, h.playback_progress_ms());
            }
        }
        HistoryOpenKind::Article => {
            if let Some(id) = h.article_id() {
                crate::nav::open_article(bili_domain::article::ArticleKind::Read, &id.to_string());
            }
        }
    }
}

fn not_migrated(what: &str) {
    toast(&format!("「{what}」还没迁移到这个版本"));
}

/// 卡片菜单：0 访问 UP 主、1 稍后再看、2 删除记录。
fn menu(which: Option<Which>, i: i32, action: i32) {
    let Ok(i) = usize::try_from(i) else { return };
    let Some((which, item)) = with_state(|s| {
        let which = resolve(s, which);
        list(s, which)
            .and_then(|l| l.items.get(i).cloned())
            .map(|item| (which, item))
    })
    .flatten() else {
        return;
    };
    match action {
        0 => match item.author_mid {
            Some(mid) => crate::nav::open_space(mid),
            None => not_migrated("UP 主空间"),
        },
        1 => watch_later(&item),
        _ => delete(which, vec![item.del_id()]),
    }
}

/// 加入稍后再看（主账号）。基线不提示结果；这里成功、失败都给一句。
fn watch_later(item: &HistoryItem) {
    let Some((rt, session)) = with_state(|s| (s.rt.clone(), s.session.clone())) else {
        return;
    };
    let bvid = item.history.bvid.clone();
    let aid = if bvid.is_some() {
        None
    } else {
        item.history.oid
    };
    rt.spawn(async move {
        let result = match session
            .main_account()
            .as_ref()
            .and_then(bili_api::account_request::web_context)
        {
            Some(ctx) => {
                let transport = ReqwestTransport::new(TransportConfig::default());
                bili_api::history::to_view_later(&transport, &ctx, aid, bvid.as_deref()).await
            }
            None => Err(DomainError::new(ErrorKind::Auth, "请先登录")),
        };
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok(()) => toast("已添加到稍后再看"),
            Err(e) => toast(e.detail()),
        });
    });
}

/// 删掉一批（基线 `_onDelete` / `onDelHistory`）：成功后从列表里摘掉，摘空了
/// 而还没到底就重新取（基线 `afterDeleteIds`）。
fn delete(which: Which, ids: Vec<String>) {
    if ids.is_empty() {
        return;
    }
    let Some((rt, session)) = with_state(|s| (s.rt.clone(), s.session.clone())) else {
        return;
    };
    let mid = session
        .credentials()
        .history_account()
        .and_then(|a| a.mid());
    let joined = ids.join(",");
    rt.spawn(async move {
        let result = match write_context(&session) {
            Ok(ctx) => {
                let transport = ReqwestTransport::new(TransportConfig::default());
                bili_api::history::del_history(&transport, &ctx, &joined).await
            }
            Err(e) => Err(e),
        };
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok(()) => {
                removed(which, &ids, mid);
                toast("已删除");
            }
            Err(e) => toast(e.detail()),
        });
    });
}

fn removed(which: Which, ids: &[String], mid: Option<i64>) {
    let reload = with_state(|s| {
        let ids: HashSet<&str> = ids.iter().map(String::as_str).collect();
        let videos: Vec<_> = list(s, which)
            .into_iter()
            .flat_map(|l| &l.items)
            .filter(|item| ids.contains(item.del_id().as_str()))
            .filter_map(|item| item.history.bvid.clone())
            .collect();
        crate::player::resume::forget(&s.store, mid, Some(&videos));
        let Some(l) = list_mut(s, which) else {
            return false;
        };
        let mut row = 0;
        l.items.retain(|item| {
            let keep = !ids.contains(item.del_id().as_str());
            if keep {
                row += 1;
            } else {
                l.cards.remove(row);
            }
            keep
        });
        for id in &ids {
            l.selected.remove(*id);
        }
        let reload = l.items.is_empty() && !l.end;
        if selecting(s, which) && list(s, which).is_some_and(|l| l.selected.is_empty()) {
            set_selecting(s, which, false);
        }
        publish(s, which);
        reload
    })
    .unwrap_or(false);
    if reload {
        load(which, true);
    }
}

/// 「删除已看记录」：当前分类里已看完的（基线不确认，直接删）。
fn delete_viewed() {
    let Some((which, ids)) = with_state(|s| {
        let which = Which::Tab(s.current);
        let ids: Vec<String> = list(s, which)
            .map(|l| {
                l.items
                    .iter()
                    .filter(|i| i.is_finished())
                    .map(HistoryItem::del_id)
                    .collect()
            })
            .unwrap_or_default();
        (which, ids)
    }) else {
        return;
    };
    if ids.is_empty() {
        toast("无已看记录");
    } else {
        delete(which, ids);
    }
}

// ---------------------------------------------------------------- 确认框

fn show_confirm(which: Which, text: &str, ok: &str) {
    if let Some(app) = window() {
        match which {
            Which::Tab(_) => {
                let ui = app.global::<History>();
                ui.set_confirm_text(text.into());
                ui.set_confirm_ok(ok.into());
            }
            Which::Search => {
                let ui = app.global::<HistorySearch>();
                ui.set_confirm_text(text.into());
                ui.set_confirm_ok(ok.into());
            }
        }
    }
}

fn hide_confirm() {
    if let Some(app) = window() {
        app.global::<History>().set_confirm_text("".into());
        app.global::<HistorySearch>().set_confirm_text("".into());
    }
}

fn ask_pause() {
    let Some(paused) = with_state(|s| {
        let to = !s.paused;
        s.pending = Some(Pending::Pause(to));
        to
    }) else {
        return;
    };
    if paused {
        show_confirm(Which::Tab(0), "啊叻？你要暂停历史记录功能吗？", "确认暂停");
    } else {
        show_confirm(Which::Tab(0), "啊叻？要恢复历史记录功能吗？", "确认恢复");
    }
}

fn ask_clear() {
    with_state(|s| s.pending = Some(Pending::Clear));
    show_confirm(Which::Tab(0), "啊叻？你要清空历史记录功能吗？", "确认清空");
}

fn ask_remove(which: Option<Which>) {
    let Some(which) = with_state(|s| {
        let which = resolve(s, which);
        s.pending = Some(Pending::RemoveSelected(which));
        which
    }) else {
        return;
    };
    show_confirm(which, "确认删除所选历史记录吗？", "确认");
}

fn confirm_cancel() {
    with_state(|s| s.pending = None);
    hide_confirm();
}

fn confirm_accept() {
    let pending = with_state(|s| s.pending.take()).flatten();
    hide_confirm();
    match pending {
        Some(Pending::Clear) => clear(),
        Some(Pending::Pause(to)) => pause(to),
        Some(Pending::RemoveSelected(which)) => {
            let ids = with_state(|s| {
                list(s, which)
                    .map(|l| {
                        // 按列表顺序给，删除请求稳定可复现。
                        l.items
                            .iter()
                            .map(HistoryItem::del_id)
                            .filter(|id| l.selected.contains(id))
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default()
            })
            .unwrap_or_default();
            delete(which, ids);
        }
        None => {}
    }
}

/// 清空观看记录（不可逆，`bili_api` 定级不自动重发）。成功后各分类都摆成空。
fn clear() {
    let Some((rt, session)) = with_state(|s| (s.rt.clone(), s.session.clone())) else {
        return;
    };
    let mid = session
        .credentials()
        .history_account()
        .and_then(|a| a.mid());
    rt.spawn(async move {
        let result = match write_context(&session) {
            Ok(ctx) => {
                let transport = ReqwestTransport::new(TransportConfig::default());
                bili_api::history::clear_history(&transport, &ctx).await
            }
            Err(e) => Err(e),
        };
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok(()) => {
                with_state(|s| {
                    crate::player::resume::forget(&s.store, mid, None);
                    for l in &mut s.tabs {
                        l.generation += 1;
                        l.items.clear();
                        l.cards.set_vec(Vec::new());
                        l.selected.clear();
                        l.phase = FeedPhase::Ready;
                        l.footer = FooterPhase::Idle;
                        l.loading = false;
                        l.end = true;
                        l.started = true;
                    }
                    s.selecting = false;
                    let current = s.current;
                    publish(s, Which::Tab(current));
                });
                toast("清空观看历史");
            }
            Err(e) => toast(e.detail()),
        });
    });
}

fn pause(to: bool) {
    let Some((rt, session)) = with_state(|s| (s.rt.clone(), s.session.clone())) else {
        return;
    };
    rt.spawn(async move {
        let result = match write_context(&session) {
            Ok(ctx) => {
                let transport = ReqwestTransport::new(TransportConfig::default());
                bili_api::history::pause_history(&transport, &ctx, to).await
            }
            Err(e) => Err(e),
        };
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok(()) => {
                set_paused(to);
                toast(if to {
                    "暂停观看历史"
                } else {
                    "恢复观看历史"
                });
            }
            Err(e) => toast(e.detail()),
        });
    });
}

// ------------------------------------------------------------------ 调试

/// 调试（`KK_NAV=…:history-search=关键字`）：打开搜索页并搜索。
pub fn debug_search(keyword: &str) {
    open_search();
    if let Some(app) = window() {
        app.invoke_open_page(SEARCH_PAGE);
        app.global::<HistorySearch>().set_keyword(keyword.into());
    }
    submit();
}

#[cfg(test)]
mod tests {
    use super::*;
    use bili_domain::user::HistoryRef;

    #[test]
    fn card_uses_domain_badge_progress_and_date() {
        let h = HistoryItem {
            title: Some("t".to_owned()),
            author_name: Some("up".to_owned()),
            author_mid: Some(1),
            progress: Some(30),
            duration: Some(60),
            is_fav: Some(1),
            view_at: Some(1_795_838_400 - 60),
            history: HistoryRef {
                business: Some("archive".to_owned()),
                ..Default::default()
            },
            ..Default::default()
        };
        let c = card_view(&h, true, 1_795_838_400, 8 * 3600);
        assert_eq!(c.badge.as_str(), "已收藏");
        assert!(c.badge_muted);
        assert!(c.badge_low);
        assert_eq!(c.progress.as_str(), "00:30/01:00");
        assert!(c.show_bar);
        assert!((c.ratio - 0.5).abs() < f32::EPSILON);
        assert_eq!(c.date.as_str(), "今天 11:59");
        assert!(c.has_up && c.can_later && c.checked);
    }

    #[test]
    fn pgc_card_shows_episode_title() {
        let h = HistoryItem {
            show_title: Some("第1话".to_owned()),
            history: HistoryRef {
                business: Some("pgc".to_owned()),
                ..Default::default()
            },
            ..Default::default()
        };
        let c = card_view(&h, false, 0, 0);
        assert_eq!(c.sub.as_str(), "第1话");
        assert!(!c.can_later);
        assert_eq!(c.progress.as_str(), "");
    }
}
