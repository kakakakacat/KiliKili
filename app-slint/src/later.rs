//! 稍后再看页与稍后再看搜索页（#423，EPIC #351 模块 5）。
//!
//! 对应基线 `LaterPage` / `LaterController` / `LaterBaseController` /
//! `LaterViewChildPage` / `VideoCardHLater` 与 `LaterSearchPage` /
//! `LaterSearchController`。接口都在 Rust（`bili_api::history` 的
//! `fetch_see_you_later` / `to_view_del` / `to_view_clear`，复制 / 移动走
//! `bili_api::fav::copy_or_move_fav_request`），角标、进度、点开去哪与按总数
//! 判到底在 `bili_domain::mine`（#420 / #423）；这里只管什么时候取、把结果摆
//! 到界面上。
//!
//! - **账号**：全部走主账号（基线 `Accounts.main`），按路径查表
//!   （[`crate::session::api`]）。
//! - **标签**：「全部」（`viewed=0`）与「未看完」（`viewed=2`），各自一份列表、
//!   计数与排序（基线每个标签一个 `LaterController`，`asc` 挂在控制器上），切
//!   过去才取。计数取自每页的 `count`，删掉几条就减几（基线 `updateCount`）。
//! - **到底**：空页，或已加载条数达到 `count`（`mine::reached_total`）。搜索
//!   只看空页（基线搜索控制器没覆写 `checkIsEnd`）。
//! - **多选**：右键或长按一张卡进入，两个标签共用一个开关；换标签时退出。
//!   搜索页自己一份。复制 / 移动先选收藏夹（[`crate::fav_pick`]）。
//! - **点开**：稿件进详情页（带播放列表，#433；搜索页同样带，#542）；番剧进番剧详情播放页（#904），课程进课堂页（#919）。「播放全部」见 `play_all.rs`（#433）。
//!
//! 调试：`KK_NAV=…:later` 打开本页，`later-tab=n`、`later-select=n`、
//! `later-sort=asc|desc`、`later-clear=n`（弹确认框）、`later-search=关键字`、
//! `later-copy` / `later-move`（多选后弹收藏夹框）。

use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::Arc;

use bili_api::fav::{FavMoveMode, FavMoveTarget};
use bili_api::http::{RequestContext, TransportConfig};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::{display_format, image_url};
use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::mine::{self, LaterBadgeKind, LaterOpenKind};
use bili_domain::user::{LaterItem, LaterPage as Page};
use slint::{ComponentHandle, Image, ModelRc, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::Covers;
use crate::session::{Session, api};
use crate::slots::SlotList;
use crate::swap_slots::{Stage, SwapList};
use crate::{AppWindow, FeedPhase, FooterPhase, Later, LaterCard, LaterSearch, LaterSlotSet};

/// 稍后再看页的页号（`app.slint` 的 `page`）。
pub const LATER_PAGE: i32 = 13;
/// 稍后再看搜索页的页号。
pub const SEARCH_PAGE: i32 = 14;

/// 每页条数（基线 `RustHistory.seeYouLater` 的 `ps` 默认 20）。
const PAGE_SIZE: i64 = 20;

/// 两个标签：接口的 `viewed` 与名字（基线 `LaterViewType`：`all(0)`、
/// `unfinished(2)`；`toView(1)` / `viewed(3)` 基线注释掉了）。
const TABS: [(i64, &str); 2] = [(0, "全部"), (2, "未看完")];

/// 哪一份列表：第几个标签，或搜索结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Which {
    Tab(usize),
    Search,
}

struct List {
    items: Vec<LaterItem>,
    /// 界面只摆可见区附近的几张（#938）。
    cards: SwapList<LaterCard>,
    /// 选中的 aid（基线 `idOf` = aid，删除接口认的也是 aid）。
    selected: HashSet<i64>,
    phase: FeedPhase,
    error: String,
    footer: FooterPhase,
    footer_error: String,
    /// 下一页页码。
    page: i64,
    end: bool,
    loading: bool,
    /// 取过没有（标签切过去才取）。
    started: bool,
    /// 服务端给的总数（基线 `counts`，`-1` 未知）。
    count: Option<i64>,
    /// 按「最早添加」排。
    asc: bool,
    /// 刷新时加一，丢掉在飞的旧结果。
    generation: u64,
}

impl List {
    fn new() -> Self {
        Self {
            items: Vec::new(),
            cards: SwapList::default(),
            selected: HashSet::new(),
            phase: FeedPhase::Loading,
            error: String::new(),
            footer: FooterPhase::Idle,
            footer_error: String::new(),
            page: 1,
            end: false,
            loading: false,
            started: false,
            count: None,
            asc: false,
            generation: 0,
        }
    }

    fn reset(&mut self) {
        self.generation += 1;
        self.items.clear();
        self.cards.set_vec(Vec::new());
        self.selected.clear();
        self.phase = FeedPhase::Loading;
        self.footer = FooterPhase::Idle;
        self.loading = false;
        self.started = false;
        self.end = false;
        self.page = 1;
    }
}

/// 等确认框回话的动作。
#[derive(Debug, Clone, Copy)]
enum Pending {
    /// 卡片右下角的移除：那一条的 aid。
    RemoveOne(Which, i64),
    RemoveSelected(Which),
    /// 清空：接口的 `clean_type`（`None` 全部）。
    Clear(Option<i64>),
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    covers: Arc<Covers>,
    tabs: Vec<List>,
    current: usize,
    selecting: bool,
    search: List,
    search_selecting: bool,
    /// 搜索页最近一次提交的关键字。
    keyword: String,
    pending: Option<Pending>,
    scroll_token: i32,
    search_scroll_token: i32,
    /// 稍后再看页与搜索页的网格眼下摆的是哪一份（#938）。
    stage: Stage<LaterCard>,
    search_stage: Stage<LaterCard>,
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
    let ui = app.global::<Later>();
    ui.on_open(open);
    ui.on_refresh(|| {
        if let Some(i) = with_state(|s| s.current) {
            scroll_top(None);
            load(Which::Tab(i), true);
        }
    });
    ui.on_select_tab(|i| {
        if let Ok(i) = usize::try_from(i) {
            select_tab(i);
        }
    });
    ui.on_set_sort(set_sort);
    ui.on_load_more(|| {
        if let Some(i) = with_state(|s| s.current) {
            load(Which::Tab(i), false);
        }
    });
    ui.on_retry(|| retry(None));
    ui.on_play_all(play_all);
    ui.on_clicked(|i| clicked(None, i));
    ui.on_long_pressed(|i| long_pressed(None, i));
    ui.on_remove(|i| ask_remove_one(None, i));
    ui.on_clear(ask_clear);
    ui.on_search(|| {
        open_search();
        if let Some(app) = window() {
            app.invoke_open_page(SEARCH_PAGE);
        }
    });
    ui.on_select_all(|| select_all(None));
    ui.on_cancel_select(|| cancel_select(None));
    ui.on_remove_selected(|| ask_remove_selected(None));
    ui.on_copy_selected(|copy| copy_or_move(None, copy));
    ui.on_confirm_accept(confirm_accept);
    ui.on_confirm_cancel(confirm_cancel);
    // 可见区直接交给眼下摆的那份，不经 `with_state`（见 `swap_slots::Stage`）。
    let stage = Stage::default();
    let shown = stage.clone();
    ui.on_arrange(move |view, fresh| shown.arrange(&view, fresh));

    let ui = app.global::<LaterSearch>();
    ui.on_submit(submit);
    ui.on_load_more(|| load(Which::Search, false));
    ui.on_retry(|| retry(Some(Which::Search)));
    ui.on_clicked(|i| clicked(Some(Which::Search), i));
    ui.on_long_pressed(|i| long_pressed(Some(Which::Search), i));
    ui.on_remove(|i| ask_remove_one(Some(Which::Search), i));
    ui.on_select_all(|| select_all(Some(Which::Search)));
    ui.on_cancel_select(|| cancel_select(Some(Which::Search)));
    ui.on_remove_selected(|| ask_remove_selected(Some(Which::Search)));
    ui.on_copy_selected(|copy| copy_or_move(Some(Which::Search), copy));
    ui.on_confirm_accept(confirm_accept);
    ui.on_confirm_cancel(confirm_cancel);
    let search_stage = Stage::default();
    let shown = search_stage.clone();
    ui.on_arrange(move |view, fresh| shown.arrange(&view, fresh));

    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        session,
        covers,
        tabs: TABS.iter().map(|_| List::new()).collect(),
        current: 0,
        selecting: false,
        search: List::new(),
        search_selecting: false,
        keyword: String::new(),
        pending: None,
        scroll_token: 0,
        search_scroll_token: 0,
        stage,
        search_stage,
    }));
}

/// 读的请求上下文：主账号；没登录按未登录发（服务端回「账号未登录」，错误
/// 页照常显示）。
fn read_context(session: &Session, anon: &crate::session::Anonymous) -> RequestContext {
    session.context(anon, api::SEE_YOU_LATER)
}

/// 写操作的请求上下文：要带 csrf，没登录就没有。
fn write_context(session: &Session, path: &str) -> Result<RequestContext, DomainError> {
    session
        .account_for(path)
        .as_ref()
        .and_then(bili_api::account_request::web_context)
        .ok_or_else(|| DomainError::new(ErrorKind::Auth, "请先登录"))
}

// ------------------------------------------------------------------ 打开

/// 打开稍后再看页（压栈时，基线每次进页面都是新控制器）：回到「全部」、
/// 两个标签的计数与排序复位、退出多选，重新取「全部」的第一页。从详情页
/// 返回不走这里，列表原样还在。
fn open() {
    with_state(|s| {
        for l in &mut s.tabs {
            l.reset();
            l.count = None;
            l.asc = false;
        }
        s.current = 0;
        s.selecting = false;
        s.pending = None;
        s.scroll_token = s.scroll_token.wrapping_add(1);
        if let Some(app) = s.window.upgrade() {
            app.global::<Later>().set_scroll_token(s.scroll_token);
        }
        publish_tabs(s);
        publish(s, Which::Tab(0));
    });
    load(Which::Tab(0), true);
}

/// 打开搜索页：基线每次进来都是空的。
fn open_search() {
    with_state(|s| {
        s.search.reset();
        s.search_selecting = false;
        s.keyword.clear();
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<LaterSearch>();
            ui.set_keyword("".into());
            ui.set_searched(false);
        }
        publish(s, Which::Search);
    });
}

fn scroll_top(which: Option<Which>) {
    with_state(|s| {
        let Some(app) = s.window.upgrade() else {
            return;
        };
        if which == Some(Which::Search) {
            s.search_scroll_token = s.search_scroll_token.wrapping_add(1);
            app.global::<LaterSearch>()
                .set_scroll_token(s.search_scroll_token);
        } else {
            s.scroll_token = s.scroll_token.wrapping_add(1);
            app.global::<Later>().set_scroll_token(s.scroll_token);
        }
    });
}

fn select_tab(i: usize) {
    let need_load = with_state(|s| {
        if i >= s.tabs.len() || i == s.current {
            return false;
        }
        // 基线：多选中切标签，先退出上一个标签的多选。
        if s.selecting {
            let prev = s.current;
            clear_selection(s, Which::Tab(prev));
            s.selecting = false;
        }
        s.current = i;
        publish_tabs(s);
        publish(s, Which::Tab(i));
        !s.tabs[i].started
    })
    .unwrap_or(false);
    scroll_top(None);
    if need_load {
        load(Which::Tab(i), true);
    }
}

/// 换排序（基线 `asc.value = value; onReload()`）：只动当前标签。
fn set_sort(asc: bool) {
    let Some(i) = with_state(|s| {
        let i = s.current;
        s.tabs[i].asc = asc;
        if let Some(app) = s.window.upgrade() {
            app.global::<Later>().set_asc(asc);
        }
        i
    }) else {
        return;
    };
    scroll_top(None);
    load(Which::Tab(i), true);
}

fn submit() {
    let keyword = window()
        .map(|app| app.global::<LaterSearch>().get_keyword().trim().to_owned())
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
        if let Some(app) = s.window.upgrade() {
            app.global::<LaterSearch>().set_searched(true);
        }
        publish(s, Which::Search);
    });
    scroll_top(Some(Which::Search));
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

struct Job {
    viewed: i64,
    keyword: String,
    asc: bool,
    page: i64,
}

/// 取一页。`fresh` 从头取（刷新），否则取下一页。
fn load(which: Which, fresh: bool) {
    let job = with_state(|s| {
        let keyword = s.keyword.clone();
        let l = list_mut(s, which)?;
        if fresh {
            l.generation += 1;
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
            Which::Tab(i) => Job {
                viewed: TABS[i].0,
                keyword: String::new(),
                asc: l.asc,
                page: l.page,
            },
            // 基线搜索：`viewed` 与 `asc` 都取默认（0 / false）。
            Which::Search => Job {
                viewed: 0,
                keyword,
                asc: false,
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
        let result = match anon.mixin_key.as_deref() {
            Some(key) => {
                bili_api::history::fetch_see_you_later(
                    &transport,
                    &ctx,
                    job.page,
                    PAGE_SIZE,
                    job.viewed,
                    &job.keyword,
                    job.asc,
                    key,
                    chrono::Utc::now().timestamp(),
                )
                .await
            }
            None => Err(DomainError::new(ErrorKind::Network, "WBI 签名密钥获取失败")),
        };
        if let Err(e) = &result {
            crate::login::note_error_code(e.code());
        }
        let _ = slint::invoke_from_event_loop(move || loaded(which, generation, fresh, result));
    });
}

fn loaded(which: Which, generation: u64, fresh: bool, result: Result<Page, DomainError>) {
    with_state(|s| {
        let Some(l) = list_mut(s, which) else { return };
        if l.generation != generation {
            return;
        }
        l.loading = false;
        match result {
            Ok(page) => {
                if fresh {
                    l.items.clear();
                    l.cards.set_vec(Vec::new());
                    l.selected.clear();
                }
                let empty = page.list.is_empty();
                let from = l.cards.row_count();
                l.cards
                    .extend(page.list.iter().map(|item| card_view(item, false)));
                l.items.extend(page.list);
                l.page += 1;
                l.end = match which {
                    // 基线 `getDataList` 每页都更新计数，`checkIsEnd` 按它判。
                    Which::Tab(_) => {
                        l.count = page.count.or(Some(0));
                        empty || mine::reached_total(l.items.len(), l.count)
                    }
                    Which::Search => empty,
                };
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
        if matches!(which, Which::Tab(_)) {
            publish_tabs(s);
        }
        publish(s, which);
    });
}

// ------------------------------------------------------------------ 界面

/// 标签文案：计数已知时带「(n)」（基线 `'${title}${count != -1 ? '($count)' : ''}'`）。
fn tab_label(name: &str, count: Option<i64>) -> String {
    match count {
        Some(n) => format!("{name}({n})"),
        None => name.to_owned(),
    }
}

fn publish_tabs(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<Later>();
    let names: Vec<slint::SharedString> = TABS
        .iter()
        .zip(&s.tabs)
        .map(|((_, name), l)| tab_label(name, l.count).into())
        .collect();
    ui.set_tabs(ModelRc::new(VecModel::from(names)));
    ui.set_current_tab(i32::try_from(s.current).unwrap_or(0));
    ui.set_asc(s.tabs[s.current].asc);
}

/// 把一份列表的状态写到界面（标签只写当前那个）。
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
            let ui = app.global::<Later>();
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
            let ui = app.global::<LaterSearch>();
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

fn slot_set(cards: &SwapList<LaterCard>) -> LaterSlotSet {
    LaterSlotSet {
        rows: cards.rows(),
        spots: cards.spots(),
        extent: cards.extent(),
    }
}

fn cover_url(l: &LaterItem) -> String {
    match l.pic.as_deref() {
        Some(raw) if !raw.is_empty() => image_url::thumbnail(raw, image_url::DEFAULT_QUALITY),
        _ => String::new(),
    }
}

/// 一条的卡片：文案在这里给，判定都来自 `bili_domain::mine`。
fn card_view(l: &LaterItem, checked: bool) -> LaterCard {
    let pgc = l.is_pgc_card();
    let p = l.progress_view();
    let mut c = LaterCard {
        title: if pgc {
            l.season_title.clone().or_else(|| l.title.clone())
        } else {
            l.title.clone()
        }
        .unwrap_or_default()
        .into(),
        cover_url: cover_url(l).into(),
        show_bar: p.has_progress,
        checked,
        ..Default::default()
    };
    if pgc {
        // 番剧：分集名压在封面底部（基线 metaBuilder），不显示 UP 主与播放数。
        c.sub = l.subtitle.clone().unwrap_or_default().into();
    } else {
        c.up_name = l.owner_name.clone().unwrap_or_default().into();
        c.view = l.view.map(display_format::count).unwrap_or_default().into();
        c.danmaku = l
            .danmaku
            .map(display_format::count)
            .unwrap_or_default()
            .into();
    }
    // 基线 `laterProgressText`。
    c.duration = if p.has_progress {
        if p.finished {
            "已看完".to_owned()
        } else {
            format!(
                "{}/{}",
                display_format::duration(l.progress.unwrap_or(0)),
                display_format::duration(l.duration.unwrap_or(0))
            )
        }
    } else if p.show_duration {
        display_format::duration(l.duration.unwrap_or(0))
    } else {
        String::new()
    }
    .into();
    if let Some(b) = l.badge_view() {
        c.badge = match b.kind {
            LaterBadgeKind::Charging => "充电专属".into(),
            LaterBadgeKind::Cooperation => "合作".into(),
            LaterBadgeKind::Pgc => b.text.unwrap_or_default().into(),
            LaterBadgeKind::Pugv => "课堂".into(),
        };
        c.badge_error = b.kind == LaterBadgeKind::Charging;
        c.badge_low = b.below_top_row;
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

fn put_cover(model: &SlotList<LaterCard>, row: usize, url: &str, px: crate::covers::Pixels) {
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

fn aid_of(item: &LaterItem) -> i64 {
    item.aid.unwrap_or(0)
}

fn clicked(which: Option<Which>, i: i32) {
    let Ok(i) = usize::try_from(i) else { return };
    let item = with_state(|s| {
        let which = resolve(s, which);
        if selecting(s, which) {
            toggle(s, which, i);
            return None;
        }
        let item = list(s, which)?.items.get(i).cloned()?;
        // 点开稿件带上播放列表（#433 / #542，基线 `enablePlayAll` 默认开）：点的
        // 不是第一条时从这一条接着播。搜索页的 `desc` 基线写死 `false`，不跟标签
        // 页的「最早添加」开关走（`later_search/view.dart`）。
        let continue_from = (i != 0).then_some(aid_of(&item));
        let asc = s.tabs.get(s.current).is_some_and(|l| l.asc);
        let source = match which {
            Which::Tab(_) => play_all_source(s, asc, continue_from),
            Which::Search => play_all_source(s, false, continue_from),
        };
        Some((item, source))
    })
    .flatten();
    if let Some((item, source)) = item {
        match (source, item.open_kind(), video_bvid(&item)) {
            (Some(source), LaterOpenKind::Video, Some(bvid)) => {
                crate::play_all::start(source, &bvid);
            }
            _ => open_item(&item),
        }
    }
}

/// 稿件条目要打开的 BV 号：没有 bvid 时由 aid 换算。
fn video_bvid(l: &LaterItem) -> Option<String> {
    l.bvid
        .clone()
        .filter(|b| !b.is_empty())
        .or_else(|| l.aid.and_then(bili_protocol::bvid::av_to_bv))
}

/// 稍后再看的播放列表来源（基线 `toViewPlayAll` / `onViewLater` 的
/// `extraArguments`）：`biz_id` 是自己的 mid，总数取「全部」标签的，`desc`
/// 基线传的就是 `asc.value`（搜索页写死 `false`，所以由调用方给）。没登录时
/// 为 `None`。
fn play_all_source(
    s: &State,
    desc: bool,
    continue_from: Option<i64>,
) -> Option<crate::play_all::Source> {
    let mid = s.session.main_account().and_then(|a| a.mid())?;
    Some(crate::play_all::Source {
        title: "稍后再看".to_owned(),
        media_type: bili_domain::play_queue::media_type::WATCH_LATER,
        biz_id: mid,
        desc,
        count: s.tabs.first().and_then(|l| l.count),
        continue_from,
        is_owner: true,
        sort_field: None,
    })
}

/// 右下角「播放全部」（#433）：从当前标签第一条能播的开始（基线
/// `toViewPlayAll`，规则 `LaterItem::starts_play_all`）。
pub fn play_all() {
    let job = with_state(|s| {
        let l = s.tabs.get(s.current)?;
        let bvid = l
            .items
            .iter()
            .find(|i| i.starts_play_all())
            .and_then(video_bvid)?;
        Some((
            play_all_source(s, s.tabs.get(s.current).is_some_and(|l| l.asc), None)?,
            bvid,
        ))
    })
    .flatten();
    if let Some((source, bvid)) = job {
        crate::play_all::start(source, &bvid);
    }
}

/// 右键 / 长按：进入多选并选中这一张（多选中不响应）。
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
    let id = aid_of(item);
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
        l.selected = l.items.iter().map(aid_of).collect();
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

/// 点开一条（基线 `onPushLater`）：去哪由 `LaterItem::open_kind` 判。「我的」
/// 页的稍后再看横条也走这里。
pub fn open_item(l: &LaterItem) {
    match l.open_kind() {
        LaterOpenKind::Video => match video_bvid(l) {
            Some(bvid) => crate::nav::open_video(&bvid),
            None => not_migrated("这类稿件"),
        },
        // 基线 `viewPugv(seasonId: item.aid)`：稍后再看里的课程，`aid` 就是季 id（#919）。
        LaterOpenKind::Pugv => crate::nav::open_pugv(l.aid, None, None, None),
        // 基线 `viewPgc(epId:)` / `viewPgcFromUri(redirectUrl)`（#904）。基线带的
        // `viewLater`（番剧页里的稍后再看列表）没迁。
        LaterOpenKind::PgcEpisode => crate::nav::open_pgc(None, l.ep_id, None),
        LaterOpenKind::PgcRedirect => {
            crate::nav::open_pgc_uri(l.redirect_url.as_deref().unwrap_or_default(), None);
        }
        // 基线：番剧既没有 ep_id 也没有链接时什么也不做。
        LaterOpenKind::PgcUnavailable => {}
    }
}

fn not_migrated(what: &str) {
    toast(&format!("「{what}」还没迁移到这个版本"));
}

/// 选中的 aid，按列表顺序（请求稳定可复现）。
fn selected_aids(s: &State, which: Which) -> Vec<i64> {
    list(s, which)
        .map(|l| {
            l.items
                .iter()
                .map(aid_of)
                .filter(|id| l.selected.contains(id))
                .collect()
        })
        .unwrap_or_default()
}

fn join(ids: &[i64]) -> String {
    ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",")
}

/// 删掉一批之后从列表里摘掉（基线 `afterDeleteIds`）：摘空了而还没到底就
/// 重新取；`reload_if_empty` 为假时只摘（基线单条移除 `removeAt`）。
fn removed(which: Which, ids: &[i64], reload_if_empty: bool) {
    let reload = with_state(|s| {
        let ids: HashSet<i64> = ids.iter().copied().collect();
        let Some(l) = list_mut(s, which) else {
            return false;
        };
        let mut row = 0;
        l.items.retain(|item| {
            let keep = !ids.contains(&aid_of(item));
            if keep {
                row += 1;
            } else {
                l.cards.remove(row);
            }
            keep
        });
        for id in &ids {
            l.selected.remove(id);
        }
        let reload = reload_if_empty && l.items.is_empty() && !l.end;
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

/// 计数减 n（基线 `updateCount`，只有标签页有，搜索页没有）。
fn decrease_count(which: Which, n: usize) {
    let Which::Tab(i) = which else { return };
    with_state(|s| {
        if let Some(c) = s.tabs.get_mut(i).and_then(|l| l.count.as_mut()) {
            *c -= i64::try_from(n).unwrap_or(0);
        }
        publish_tabs(s);
    });
}

fn spawn_write(
    path: &'static str,
    prepared: bili_api::request::PreparedWrite,
    done: impl FnOnce(Result<(), DomainError>) + Send + 'static,
) {
    let Some((rt, session)) = with_state(|s| (s.rt.clone(), s.session.clone())) else {
        return;
    };
    rt.spawn(async move {
        let result = match write_context(&session, path) {
            Ok(ctx) => {
                let transport = ReqwestTransport::new(TransportConfig::default());
                bili_api::fav::send_write(&transport, &ctx, &prepared).await
            }
            Err(e) => Err(e),
        };
        let _ = slint::invoke_from_event_loop(move || done(result));
    });
}

/// 移除（基线 `toViewDel` / `onRemove`）。
fn remove(which: Which, ids: Vec<i64>, single: bool) {
    if ids.is_empty() {
        return;
    }
    let prepared = bili_api::history::to_view_del_request(&join(&ids));
    spawn_write(api::TO_VIEW_DEL, prepared, move |result| match result {
        Ok(()) => {
            decrease_count(which, ids.len());
            removed(which, &ids, !single);
        }
        Err(e) => toast(e.detail()),
    });
}

/// 复制 / 移动到收藏夹（基线 `RequestUtils.onCopyOrMoveLater`）。
fn copy_or_move(which: Option<Which>, copy: bool) {
    let Some((which, ids, mid)) = with_state(|s| {
        let which = resolve(s, which);
        let mid = s.session.main_account().and_then(|a| a.mid());
        (which, selected_aids(s, which), mid)
    }) else {
        return;
    };
    if ids.is_empty() {
        return;
    }
    let title = if copy { "复制到" } else { "移动到" };
    crate::fav_pick::pick(title, move |target| {
        let (mode, path) = if copy {
            (FavMoveMode::Copy, api::COPY_TO_VIEW)
        } else {
            (FavMoveMode::Move, api::MOVE_TO_VIEW)
        };
        let prepared = bili_api::fav::copy_or_move_fav_request(
            mode,
            FavMoveTarget::ToView,
            None,
            target,
            // 基线：复制带 mid，移动不带。
            if copy { mid } else { None },
            &join(&ids),
        );
        spawn_write(path, prepared, move |result| match result {
            Ok(()) => {
                cancel_select(Some(which));
                if !copy {
                    removed(which, &ids, true);
                }
                toast(if copy { "复制成功" } else { "移动成功" });
            }
            Err(e) => toast(e.detail()),
        });
    });
}

/// 清空（基线 `toViewClear`）：成功后各标签都重新取。
fn clear(clean_type: Option<i64>) {
    let prepared = bili_api::history::to_view_clear_request(clean_type);
    spawn_write(api::TO_VIEW_CLEAR, prepared, |result| match result {
        Ok(()) => {
            let reload: Vec<usize> = with_state(|s| {
                s.selecting = false;
                let current = s.current;
                // 当前标签马上重取；别的标签取过的也重取，没取过的切过去再取。
                (0..s.tabs.len())
                    .filter(|&i| i == current || s.tabs[i].started)
                    .collect()
            })
            .unwrap_or_default();
            scroll_top(None);
            for i in reload {
                load(Which::Tab(i), true);
            }
            toast("已清空");
        }
        Err(e) => toast(e.detail()),
    });
}

// ---------------------------------------------------------------- 确认框

fn show_confirm(which: Which, title: &str, text: &str, ok: &str) {
    if let Some(app) = window() {
        match which {
            Which::Tab(_) => {
                let ui = app.global::<Later>();
                ui.set_confirm_title(title.into());
                ui.set_confirm_text(text.into());
                ui.set_confirm_ok(ok.into());
            }
            Which::Search => {
                let ui = app.global::<LaterSearch>();
                ui.set_confirm_title(title.into());
                ui.set_confirm_text(text.into());
                ui.set_confirm_ok(ok.into());
            }
        }
    }
}

fn hide_confirm() {
    if let Some(app) = window() {
        app.global::<Later>().set_confirm_text("".into());
        app.global::<LaterSearch>().set_confirm_text("".into());
    }
}

/// 确认框开着没有（返回键先关它）。
pub fn confirm_open() -> bool {
    with_state(|s| s.pending.is_some()).unwrap_or(false)
}

fn ask_remove_one(which: Option<Which>, i: i32) {
    let Ok(i) = usize::try_from(i) else { return };
    let Some(which) = with_state(|s| {
        let which = resolve(s, which);
        let aid = list(s, which)?.items.get(i).map(aid_of)?;
        s.pending = Some(Pending::RemoveOne(which, aid));
        Some(which)
    })
    .flatten() else {
        return;
    };
    show_confirm(which, "提示", "即将移除该视频，确定是否移除", "确认移除");
}

fn ask_remove_selected(which: Option<Which>) {
    let Some(which) = with_state(|s| {
        let which = resolve(s, which);
        s.pending = Some(Pending::RemoveSelected(which));
        which
    }) else {
        return;
    };
    show_confirm(which, "提示", "确认删除所选稍后再看吗？", "确认");
}

/// 清空菜单：0 全部、1 失效、2 看完。
fn ask_clear(kind: i32) {
    let (clean_type, text) = match kind {
        1 => (Some(1), "确定清空已失效视频吗？"),
        2 => (Some(2), "确定清空已看完视频吗？"),
        _ => (None, "确定清空稍后再看列表吗？"),
    };
    with_state(|s| s.pending = Some(Pending::Clear(clean_type)));
    show_confirm(Which::Tab(0), "确认", text, "确认");
}

pub fn confirm_cancel() {
    with_state(|s| s.pending = None);
    hide_confirm();
}

fn confirm_accept() {
    let pending = with_state(|s| s.pending.take()).flatten();
    hide_confirm();
    match pending {
        // 按 aid 摘（基线按下标 `removeAt`；确认框开着时列表可能已经变了）。
        Some(Pending::RemoveOne(which, aid)) => remove(which, vec![aid], true),
        Some(Pending::RemoveSelected(which)) => {
            let ids = with_state(|s| selected_aids(s, which)).unwrap_or_default();
            remove(which, ids, false);
        }
        Some(Pending::Clear(t)) => clear(t),
        None => {}
    }
}

// ------------------------------------------------------------------ 调试

/// 调试（`KK_NAV=…:later-search=关键字`）：打开搜索页并搜索。
pub fn debug_search(keyword: &str) {
    open_search();
    if let Some(app) = window() {
        app.invoke_open_page(SEARCH_PAGE);
        app.global::<LaterSearch>().set_keyword(keyword.into());
    }
    submit();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_uses_domain_badge_and_progress() {
        let l = LaterItem {
            title: Some("t".to_owned()),
            owner_name: Some("up".to_owned()),
            view: Some(12_345),
            danmaku: Some(6),
            progress: Some(30),
            duration: Some(60),
            is_charging: true,
            ..Default::default()
        };
        let c = card_view(&l, true);
        assert_eq!(c.title.as_str(), "t");
        assert_eq!(c.up_name.as_str(), "up");
        assert_eq!(c.view.as_str(), display_format::count(12_345));
        assert_eq!(c.duration.as_str(), "00:30/01:00");
        assert_eq!(c.badge.as_str(), "充电专属");
        assert!(c.badge_error && c.badge_low && c.show_bar && c.checked);
        assert!((c.ratio - 0.5).abs() < f32::EPSILON);
    }

    #[test]
    fn pgc_card_uses_season_title_and_hides_up() {
        let l = LaterItem {
            title: Some("季 第1话".to_owned()),
            season_title: Some("季".to_owned()),
            subtitle: Some("第1话".to_owned()),
            owner_name: Some("up".to_owned()),
            view: Some(1),
            is_pgc: Some(true),
            pgc_label: Some("番剧".to_owned()),
            duration: Some(90),
            progress: Some(-1),
            ..Default::default()
        };
        let c = card_view(&l, false);
        assert_eq!(c.title.as_str(), "季");
        assert_eq!(c.sub.as_str(), "第1话");
        assert_eq!(c.up_name.as_str(), "");
        assert_eq!(c.view.as_str(), "");
        assert_eq!(c.duration.as_str(), "已看完");
        assert_eq!(c.badge.as_str(), "番剧");
    }

    #[test]
    fn duration_only_without_progress() {
        let l = LaterItem {
            duration: Some(75),
            ..Default::default()
        };
        let c = card_view(&l, false);
        assert_eq!(c.duration.as_str(), "01:15");
        assert!(!c.show_bar);
    }

    #[test]
    fn tab_label_shows_known_count() {
        assert_eq!(tab_label("全部", None), "全部");
        assert_eq!(tab_label("全部", Some(12)), "全部(12)");
    }
}
