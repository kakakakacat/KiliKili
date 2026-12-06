//! 部落（#656，EPIC #357 模块 11）。
//!
//! 对应 Flutter `BubblePage` / `BubbleController`。规则都在 Rust 业务 crate
//! 里，这里只管什么时候取、怎么摆：
//!
//! - **取数**：`bili_api::dynamic::fetch_bubble`（主账号），`page_num` 从 1 起
//!   翻页；到底同基线 `CommonListController`：翻到空页为止（接口不给
//!   `has_more`）。首屏失败或为空先自动重试（#376）。
//! - **分类标签**：「全部」那一栏第一次取回来时按 `categories` 建标签，之后
//!   不再改（基线 `tabController == null` 才建）。第 k 个标签取数带哪个分类
//!   id 由 `bili_domain::dynamic::bubble_tab_category` 判（第一个是「全部」、
//!   不带分类）。每个标签各留各的列表与页码（基线每个标签一个常驻控制器）。
//! - **排序**：只在「全部」那一栏（基线 FAB 只包着那一栏）；按钮上的字与画不画
//!   由 `BubbleSortInfo::current` 判，每次「全部」刷新都拿服务端给的覆盖。选了
//!   别的排序就清空重取「全部」（基线 `onSort` → `onReload`）。
//! - **点帖子**：按动态 id 进图文页（基线 `ArticlePage.toArticlePage(type: opus)`）。
//! - **标题**：「<部落名>小站」，拼字在 Slint 里。
//!
//! 入口：链接（`link::push_from_url` → `bili_domain::link_route` 的 `Bubble`）。
//! 其余各处链接的统一接入随「链接路由②」（#660）。
//!
//! 调试（`KK_NAV`）：`bubble=<id>` 打开部落，`bubble-tab=k` 切到第 k 个标签，
//! `bubble-sort=k` 选第 k 个排序，`bubble-open=n` 点第 n 条帖子。

use std::cell::RefCell;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::article::ArticleKind;
use bili_domain::dynamic::{
    Bubble, BubbleCategory, BubbleDyn, BubbleSortItem, bubble_tab_category,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::retry::LoadError;
use crate::session::{Session, api};
use crate::{AppWindow, BubbleFeed, BubbleRow, FeedPhase, FooterPhase};

/// 页号（`app.slint` 的 `page`）。
pub const PAGE: i32 = 103;

/// 一个分类标签的列表（基线一个 `BubbleController`）。
#[derive(Default)]
struct TabList {
    /// 取数带的分类 id；`None` 是「全部」。
    category: Option<String>,
    items: Vec<BubbleDyn>,
    /// 下一次要取的页（基线 `page`，从 1 起，成功一次加一）。
    page: i64,
    end: bool,
    loading: bool,
    /// 取过（至少发出过一次首屏）。
    started: bool,
    generation: u64,
    phase: Phase,
    footer: FooterPhase,
    footer_error: String,
}

#[derive(Default, Clone)]
enum Phase {
    #[default]
    Loading,
    Ready,
    Error(String),
}

impl TabList {
    fn new(category: Option<String>) -> Self {
        Self {
            category,
            page: 1,
            footer: FooterPhase::Idle,
            ..Self::default()
        }
    }
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    /// 当前部落；空 = 还没打开过。
    id: String,
    /// 换部落时作废在途的请求。
    generation: u64,
    tabs: Vec<TabList>,
    current: usize,
    /// 标签建过了（基线 `tabController != null`）。
    tabs_built: bool,
    /// 「全部」的排序（基线 `sortType`），`None` 不带。
    sort_type: Option<i64>,
    sort_items: Vec<BubbleSortItem>,
    scroll_token: i32,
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

pub fn install(app: &AppWindow, rt: Handle, session: Arc<Session>) {
    let ui = app.global::<BubbleFeed>();
    ui.on_select_tab(select_tab);
    ui.on_sort(sort);
    ui.on_open(open_row);
    ui.on_more(more);
    ui.on_retry(retry);
    ui.on_refresh(refresh);
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        session,
        id: String::new(),
        generation: 0,
        tabs: Vec::new(),
        current: 0,
        tabs_built: false,
        sort_type: None,
        sort_items: Vec::new(),
        scroll_token: 0,
    }));
}

// ─────────────────────────── 打开与返回 ───────────────────────────

/// 打开部落（基线 `Get.toNamed('/bubble', arguments: {'id': id})`）。
pub fn open(id: &str) {
    let id = id.trim();
    if id.is_empty() {
        return;
    }
    crate::nav::open_bubble(id);
    show(id);
}

/// 返回栈回到这个部落：还是同一个就原样留着，否则重取。
pub fn restore(id: &str) {
    let same = with_state(|s| s.id == id).unwrap_or(false);
    if !same {
        show(id);
    }
}

/// 换成部落 `id`：清空、回顶、取「全部」的首屏。
fn show(id: &str) {
    with_state(|s| {
        s.id = id.to_owned();
        s.generation += 1;
        s.tabs = vec![TabList::new(None)];
        s.current = 0;
        s.tabs_built = false;
        s.sort_type = None;
        s.sort_items.clear();
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<BubbleFeed>();
            ui.set_name(SharedString::default());
            ui.set_tabs(ModelRc::default());
            ui.set_current_tab(0);
            ui.set_sort_label(SharedString::default());
            ui.set_sorts(ModelRc::default());
            ui.set_sort_index(-1);
            ui.set_sort_open(false);
        }
        publish(s, true);
    });
    load(0, true);
}

/// 排序框开着时先关它（返回键）。
pub fn close_top() -> bool {
    with_state(|s| {
        let app = s.window.upgrade()?;
        let ui = app.global::<BubbleFeed>();
        if ui.get_sort_open() {
            ui.set_sort_open(false);
            return Some(true);
        }
        Some(false)
    })
    .flatten()
    .unwrap_or(false)
}

// ─────────────────────────── 交互 ───────────────────────────

/// 点了第 `k` 个标签。已经在这一栏就回顶（基线 `animToTop`），否则切过去，
/// 没取过的先取。
fn select_tab(k: i32) {
    let Ok(k) = usize::try_from(k) else { return };
    let start = with_state(|s| {
        if k >= s.tabs.len() {
            return false;
        }
        let same = s.current == k;
        s.current = k;
        publish(s, true);
        if same {
            return false;
        }
        !s.tabs[k].started
    })
    .unwrap_or(false);
    if start {
        load(k, true);
    }
}

/// 选第 `k` 个排序（基线 `onSort` → `onReload`，只作用于「全部」）。
fn sort(k: i32) {
    let picked = with_state(|s| {
        let item = s.sort_items.get(usize::try_from(k).ok()?)?;
        s.sort_type = item.sort_type;
        if let Some(app) = s.window.upgrade() {
            app.global::<BubbleFeed>().set_sort_index(k);
        }
        Some(())
    })
    .flatten();
    if picked.is_some() {
        reload_tab(0);
    }
}

/// 点了当前标签的第 `n` 条：按动态 id 进图文页。
fn open_row(n: i32) {
    let id = with_state(|s| {
        let tab = s.tabs.get(s.current)?;
        tab.items.get(usize::try_from(n).ok()?)?.dyn_id.clone()
    })
    .flatten();
    if let Some(id) = id.filter(|i| !i.is_empty()) {
        crate::article::open(ArticleKind::Opus, &id);
    }
}

fn more() {
    let k = with_state(|s| s.current).unwrap_or(0);
    load(k, false);
}

fn retry() {
    let Some((k, first)) = with_state(|s| {
        let tab = s.tabs.get_mut(s.current)?;
        let first = tab.items.is_empty();
        if !first {
            tab.footer = FooterPhase::Idle;
        }
        Some((s.current, first))
    })
    .flatten() else {
        return;
    };
    if first {
        reload_tab(k);
    } else {
        load(k, false);
    }
}

/// F5 / ⌘R（基线下拉刷新）：当前标签从第一页重取。
pub fn refresh() {
    let k = with_state(|s| (!s.id.is_empty()).then_some(s.current)).flatten();
    if let Some(k) = k {
        reload_tab(k);
    }
}

/// 清空第 `k` 个标签、从头取（基线 `onReload`）。
fn reload_tab(k: usize) {
    with_state(|s| {
        let Some(tab) = s.tabs.get_mut(k) else { return };
        let category = tab.category.take();
        let generation = tab.generation + 1;
        *tab = TabList::new(category);
        tab.generation = generation;
        if s.current == k {
            publish(s, true);
        }
    });
    load(k, true);
}

// ─────────────────────────── 取数 ───────────────────────────

/// 取第 `k` 个标签的一页。`first`：首屏（换部落、换排序、刷新、首屏重试）。
fn load(k: usize, first: bool) {
    let job = with_state(|s| {
        let sort_type = if k == 0 { s.sort_type } else { None };
        let tab = s.tabs.get_mut(k)?;
        if s.id.is_empty() || tab.loading || (!first && (tab.end || tab.items.is_empty())) {
            return None;
        }
        tab.loading = true;
        tab.started = true;
        if !first {
            tab.footer = FooterPhase::Loading;
        }
        let job = (
            s.id.clone(),
            tab.category.clone(),
            sort_type,
            tab.page,
            s.generation,
            tab.generation,
            s.rt.clone(),
            s.session.clone(),
        );
        if !first && s.current == k {
            publish(s, false);
        }
        Some(job)
    })
    .flatten();
    let Some((id, category, sort_type, page, generation, tab_generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let (sess, id, category) = (&session, &id, &category);
        let result = crate::retry::auto_retry(
            "部落",
            first,
            |b: &Bubble| b.content.as_ref().is_none_or(|c| c.items.is_empty()),
            || async move {
                let anon = sess.get().await;
                let ctx = sess.context(&anon, api::BUBBLE);
                let transport = ReqwestTransport::new(TransportConfig::default());
                bili_api::dynamic::fetch_bubble(
                    &transport,
                    &ctx,
                    id,
                    category.as_deref(),
                    sort_type,
                    page,
                )
                .await
                .map_err(LoadError::from)
            },
        )
        .await;
        let _ = slint::invoke_from_event_loop(move || {
            loaded(k, generation, tab_generation, first, result);
        });
    });
}

fn loaded(
    k: usize,
    generation: u64,
    tab_generation: u64,
    first: bool,
    result: Result<Bubble, LoadError>,
) {
    with_state(|s| {
        if s.generation != generation {
            return;
        }
        let Some(tab) = s.tabs.get_mut(k) else { return };
        if tab.generation != tab_generation {
            return;
        }
        tab.loading = false;
        let mut bubble = match result {
            Ok(b) => b,
            Err(e) => {
                if first || tab.items.is_empty() {
                    tab.phase = Phase::Error(e.message);
                } else {
                    tab.footer_error = e.message;
                    tab.footer = FooterPhase::Error;
                }
                if s.current == k {
                    publish(s, false);
                }
                return;
            }
        };
        let items = bubble.content.take().map(|c| c.items).unwrap_or_default();
        if items.is_empty() {
            tab.end = true;
        }
        tab.items.extend(items);
        tab.page += 1;
        tab.phase = Phase::Ready;
        tab.footer = if tab.end {
            FooterPhase::End
        } else {
            FooterPhase::Idle
        };
        // 「全部」刷新时拿排序、部落名，第一次还建标签（基线 `customHandleResponse`）。
        if k == 0 && first {
            head_loaded(s, &bubble);
        }
        if s.current == k {
            publish(s, false);
        }
    });
}

fn head_loaded(s: &mut State, bubble: &Bubble) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<BubbleFeed>();
    if let Some(name) = bubble.base_info.as_ref().and_then(|b| b.title.as_deref()) {
        ui.set_name(name.into());
    }
    let sort = bubble.sort_info.as_ref();
    let label = sort
        .and_then(|i| i.current())
        .and_then(|i| i.text.clone())
        .unwrap_or_default();
    s.sort_items = sort.map(|i| i.items.clone()).unwrap_or_default();
    let index = sort
        .and_then(|i| i.items.iter().position(|e| e.sort_type == i.cur_sort_type))
        .and_then(|i| i32::try_from(i).ok())
        .unwrap_or(-1);
    let names: Vec<SharedString> = s
        .sort_items
        .iter()
        .map(|i| i.text.clone().unwrap_or_default().into())
        .collect();
    ui.set_sort_label(label.into());
    ui.set_sorts(ModelRc::new(VecModel::from(names)));
    ui.set_sort_index(index);
    if !s.tabs_built && !bubble.categories.is_empty() {
        s.tabs_built = true;
        build_tabs(s, &ui, &bubble.categories);
    }
}

fn build_tabs(s: &mut State, ui: &BubbleFeed, categories: &[BubbleCategory]) {
    for k in 1..categories.len() {
        s.tabs.push(TabList::new(
            bubble_tab_category(categories, k).map(str::to_owned),
        ));
    }
    let names: Vec<SharedString> = categories
        .iter()
        .map(|c| c.name.clone().unwrap_or_default().into())
        .collect();
    ui.set_tabs(ModelRc::new(VecModel::from(names)));
}

/// 把当前标签摆出来。`scroll`：回顶（换部落、换标签、清空重取）。
fn publish(s: &mut State, scroll: bool) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<BubbleFeed>();
    let Some(tab) = s.tabs.get(s.current) else {
        return;
    };
    ui.set_current_tab(i32::try_from(s.current).unwrap_or(0));
    let rows: Vec<BubbleRow> = tab
        .items
        .iter()
        .map(|d| BubbleRow {
            title: d.title.clone().unwrap_or_default().into(),
            time: d.time_text.clone().unwrap_or_default().into(),
        })
        .collect();
    ui.set_rows(ModelRc::new(VecModel::from(rows)));
    match &tab.phase {
        Phase::Loading => ui.set_phase(FeedPhase::Loading),
        Phase::Ready => ui.set_phase(FeedPhase::Ready),
        Phase::Error(e) => {
            ui.set_error(e.as_str().into());
            ui.set_phase(FeedPhase::Error);
        }
    }
    ui.set_footer(tab.footer);
    ui.set_footer_error(tab.footer_error.as_str().into());
    if scroll {
        s.scroll_token = s.scroll_token.wrapping_add(1);
        ui.set_scroll_token(s.scroll_token);
    }
}

/// `KK_NAV` 的 `bubble…`（`rest` 是去掉 `bubble` 之后的部分）。
pub fn debug_run(rest: &str) -> bool {
    let num = |p: &str| {
        rest.strip_prefix(p)
            .and_then(|n| n.trim().parse::<i32>().ok())
    };
    if let Some(id) = rest.strip_prefix('=') {
        open(id);
    } else if let Some(k) = num("-tab=") {
        select_tab(k);
    } else if let Some(k) = num("-sort=") {
        sort(k);
    } else if let Some(n) = num("-open=") {
        open_row(n);
    } else {
        return false;
    }
    true
}
