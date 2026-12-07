//! UP 主空间的「动态」标签、「我的动态」页与空间搜索的动态结果（#499，EPIC #353
//! 模块 7）。
//!
//! 对应 Flutter `MemberDynamicsPage` / `MemberDynamicsController`（空间标签与
//! 「我的」页进去的「我的动态」是同一个页面，后者带标题栏）和
//! `MemberSearchChildController` 的动态那一半。取数、过滤、整页被滤光时续取都在
//! `bili_api::dyn_read::{fetch_space, fetch_space_search}`（#486）；卡片借
//! `dyn_feed` 的第 [`crate::dyn_feed::SPACE_TAB`] / [`crate::dyn_feed::MINE_TAB`] /
//! [`crate::dyn_feed::SEARCH_TAB`] 个「标签」摆，点击、点赞、菜单、图片回填都走那边
//! （空间与我的动态菜单是删除 + 置顶，`DynMenuOps::SPACE`；搜索结果只读）。这里只管
//! 什么时候取、翻页、到底。
//!
//! - **空间标签**：标签第一次露面才取（基线标签懒建）。空间页在几个人之间来回切
//!   时，按 mid 记住最近几个人已摆的卡片与翻页位置，返回时摆回来、不重新请求
//!   （基线每个空间各有一个控制器）。
//! - **我的动态**：每次进来都重取（基线每次 `Get.toNamed` 新建控制器）。
//! - **翻页**：`offset` 续取。到底：`has_more == false`、服务端没给 `offset`（基线
//!   记成 `-1`），或翻到空页。首屏失败或为空先自动重试（#376）。到底的判定与
//!   关注动态流（`dyn_feed.rs`）同在宿主：Flutter 这几处还吃 Dart 的
//!   `DynamicItemModel`，随卡片改接 FRB 时一起下沉。
//! - **空间搜索**：搜索框提交时视频与动态一起重取（基线 `submit` 两个控制器都
//!   `onReload`）。页号从 1 起每页加一，`offset` 原样传回；到底另看
//!   `space_rules::space_search_is_end(总数, 已有条数)`。标签上的数是这一页的
//!   `total ?? 0`（基线 `counts[1]`）。
//!
//! 与基线不同的地方：「动态页启用瀑布流」（`dynamicsWaterfallFlow`，默认关）在
//! 外观设置（#622）里能切，但这里的列表还只有单列，没有接这个开关。屏蔽词
//! 与带货过滤取动态设置（#621）。
//!
//! 调试（`KK_NAV`）：`space-dyn-more` 空间动态取下一页，`my-dyn` 打开我的动态
//! （没登录时提示），`my-dyn=<mid>` 按给的 mid 打开（出图用）；`KK_SPACE_DYN_FIXTURE=<feed/space 响应 JSON>` 让这三处不发请求、
//! 摆这份数据（出图用）。

use std::cell::RefCell;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::dyn_card::{DynCard, DynFeedFilter, DynFeedPage, DynTab};
use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::space_rules;
use bili_protocol::risk::{RiskTokens, SystemEntropy};
use slint::{ComponentHandle, SharedString, Weak};
use tokio::runtime::Handle;

use crate::retry::LoadError;
use crate::session::{Session, api};
use crate::{AppWindow, DynTabView, FeedPhase, FooterPhase, SpaceDyn};

/// 「我的动态」页的页号（`app.slint` 的 `page`）。
pub const MY_DYN_PAGE: i32 = 45;

/// 三处列表在 [`State::lists`] 里的下标（也是 `SpaceDyn` 回调的参数）。
const SPACE: usize = 0;
const MINE: usize = 1;
const SEARCH: usize = 2;

/// 记住最近几个人的空间动态（同 `space.rs` 的空间缓存）。
const CACHE: usize = 8;

/// 第 w 处列表的卡片借 `dyn_feed` 的哪个「标签」摆。
const fn card_tab(w: usize) -> usize {
    match w {
        SPACE => crate::dyn_feed::SPACE_TAB,
        MINE => crate::dyn_feed::MINE_TAB,
        _ => crate::dyn_feed::SEARCH_TAB,
    }
}

/// 翻到哪了。
#[derive(Debug, Clone, Default)]
struct Cursor {
    /// 下一页的 `offset`；`None` 是首页（发空串）。
    offset: Option<String>,
    /// 搜索的页号（从 1 起）。
    page: i64,
    end: bool,
    /// 已摆出来的卡片数（搜索判到底用）。
    loaded: i64,
}

struct List {
    mid: i64,
    keyword: String,
    cursor: Cursor,
    phase: FeedPhase,
    error: String,
    footer: FooterPhase,
    footer_error: String,
    loading: bool,
    started: bool,
    generation: u64,
    scroll_token: i32,
}

impl List {
    fn new() -> Self {
        Self {
            mid: 0,
            keyword: String::new(),
            cursor: Cursor {
                page: 1,
                ..Cursor::default()
            },
            phase: FeedPhase::Loading,
            error: String::new(),
            footer: FooterPhase::Idle,
            footer_error: String::new(),
            loading: false,
            started: false,
            generation: 0,
            scroll_token: 0,
        }
    }

    /// 清空、回顶，等下一次取首页（不动 mid 与搜索词）。
    fn reset(&mut self) {
        self.generation += 1;
        self.cursor = Cursor {
            page: 1,
            ..Cursor::default()
        };
        self.phase = FeedPhase::Loading;
        self.error.clear();
        self.footer = FooterPhase::Idle;
        self.footer_error.clear();
        self.loading = false;
        self.started = false;
        self.scroll_token = self.scroll_token.wrapping_add(1);
    }
}

/// 切走的那个人的空间动态。
struct Saved {
    mid: i64,
    cards: Vec<DynCard>,
    cursor: Cursor,
    phase: FeedPhase,
    error: String,
    footer: FooterPhase,
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    lists: [List; 3],
    saved: Vec<Saved>,
    fixture: Option<String>,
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

fn toast(text: &str) {
    if let Some(app) = with_state(|s| s.window.upgrade()).flatten() {
        crate::toast::show(&app, text, false);
    }
}

/// 接到窗口上。必须在 UI 线程、`dyn_feed::install` 之后调。
pub fn install(app: &AppWindow, rt: Handle, session: Arc<Session>) {
    let ui = app.global::<SpaceDyn>();
    let tabs = [SPACE, MINE, SEARCH].map(|w| i32::try_from(card_tab(w)).unwrap_or(0));
    ui.set_space_tab(tabs[SPACE]);
    ui.set_mine_tab(tabs[MINE]);
    ui.set_search_tab(tabs[SEARCH]);
    ui.on_load_more(|w| load(which(w), false));
    ui.on_retry(|w| retry(which(w)));
    ui.on_refresh(|w| refresh(which(w)));
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        session,
        lists: [List::new(), List::new(), List::new()],
        saved: Vec::new(),
        fixture: std::env::var("KK_SPACE_DYN_FIXTURE")
            .ok()
            .and_then(|p| std::fs::read_to_string(p).ok()),
    }));
    with_state(|s| {
        for w in [SPACE, MINE, SEARCH] {
            publish(s, w);
        }
    });
}

fn which(w: i32) -> usize {
    usize::try_from(w).unwrap_or(SPACE).min(SEARCH)
}

// ─────────────────────────────── 三个入口

/// 空间页摆出某人时（打开、返回、切标签）：换了人就存起上一个、摆回这个人
/// 记住的那份；当前在「动态」标签且还没取过就取首页。
pub fn show_space(mid: i64, active: bool) {
    let start = with_state(|s| {
        if s.lists[SPACE].mid != mid {
            switch_space(s, mid);
        }
        let l = &s.lists[SPACE];
        active && !l.started && mid > 0
    })
    .unwrap_or(false);
    if start {
        load(SPACE, true);
    }
}

fn switch_space(s: &mut State, mid: i64) {
    let old = s.lists[SPACE].mid;
    if old > 0 && s.lists[SPACE].started && !s.lists[SPACE].loading {
        let l = &s.lists[SPACE];
        let saved = Saved {
            mid: old,
            cards: crate::dyn_feed::tab_cards(card_tab(SPACE)),
            cursor: l.cursor.clone(),
            phase: l.phase,
            error: l.error.clone(),
            footer: l.footer,
        };
        s.saved.retain(|v| v.mid != old);
        s.saved.push(saved);
        if s.saved.len() > CACHE {
            s.saved.remove(0);
        }
    }
    let l = &mut s.lists[SPACE];
    l.reset();
    l.mid = mid;
    let restored = s
        .saved
        .iter()
        .position(|v| v.mid == mid)
        .map(|i| s.saved.remove(i));
    match restored {
        Some(v) => {
            l.cursor = v.cursor;
            l.phase = v.phase;
            l.error = v.error;
            l.footer = v.footer;
            l.started = true;
            crate::dyn_feed::put_cards(card_tab(SPACE), v.cards, true);
        }
        None => crate::dyn_feed::put_cards(card_tab(SPACE), Vec::new(), true),
    }
    publish(s, SPACE);
}

/// 「我的」页的「动态」计数：进「我的动态」，每次都重取（基线 `push('memberDynamics')`）。
pub fn open_mine(mid: i64) {
    with_state(|s| {
        let l = &mut s.lists[MINE];
        l.reset();
        l.mid = mid;
        publish(s, MINE);
    });
    crate::dyn_feed::put_cards(card_tab(MINE), Vec::new(), true);
    crate::nav::open_page(MY_DYN_PAGE);
    load(MINE, true);
}

/// 空间搜索提交（或换了人、清空）：`keyword` 为空时只清掉结果。
pub fn search(mid: i64, keyword: &str) {
    with_state(|s| {
        let l = &mut s.lists[SEARCH];
        l.reset();
        l.mid = mid;
        keyword.clone_into(&mut l.keyword);
        publish(s, SEARCH);
    });
    crate::dyn_feed::put_cards(card_tab(SEARCH), Vec::new(), true);
    if !keyword.is_empty() {
        load(SEARCH, true);
    }
}

// ─────────────────────────────── 取数

/// F5：空间页只在「动态」标签取过之后才刷新它。
fn refresh(w: usize) {
    let go = with_state(|s| {
        let l = &s.lists[w];
        l.mid > 0 && (w != SEARCH || !l.keyword.is_empty()) && (w != SPACE || l.started)
    })
    .unwrap_or(false);
    if go {
        load(w, true);
    }
}

/// 空间页 F5（`space::reload`）：在「动态」标签上时一起刷新。
pub fn refresh_space() {
    refresh(SPACE);
}

/// 空间搜索再点一次「动态」标签：回到顶部（基线 `animateToTop`）。
pub fn search_to_top() {
    with_state(|s| {
        let l = &mut s.lists[SEARCH];
        l.scroll_token = l.scroll_token.wrapping_add(1);
        publish(s, SEARCH);
    });
}

/// 空间搜索页 F5，停在「动态」标签上时。
pub fn refresh_search() {
    refresh(SEARCH);
}

/// 错误态的「重试」与页脚的「点击重试」。
fn retry(w: usize) {
    let fresh = with_state(|s| {
        let l = &mut s.lists[w];
        if l.cursor.loaded == 0 {
            true
        } else {
            l.footer = FooterPhase::Idle;
            false
        }
    })
    .unwrap_or(true);
    load(w, fresh);
}

struct Job {
    mid: i64,
    keyword: String,
    cursor: Cursor,
    generation: u64,
    rt: Handle,
    session: Arc<Session>,
    fixture: Option<String>,
}

fn load(w: usize, fresh: bool) {
    let job = with_state(|s| {
        let (rt, session, fixture) = (s.rt.clone(), s.session.clone(), s.fixture.clone());
        let l = &mut s.lists[w];
        if l.mid <= 0 || (w == SEARCH && l.keyword.is_empty()) {
            return None;
        }
        if fresh {
            l.generation += 1;
            l.cursor = Cursor {
                page: 1,
                ..Cursor::default()
            };
            l.footer = FooterPhase::Idle;
            if l.phase != FeedPhase::Ready {
                l.phase = FeedPhase::Loading;
            }
        } else if l.loading
            || l.cursor.end
            || l.phase != FeedPhase::Ready
            || l.footer != FooterPhase::Idle
        {
            return None;
        } else {
            l.footer = FooterPhase::Loading;
        }
        l.started = true;
        l.loading = true;
        let job = Job {
            mid: l.mid,
            keyword: l.keyword.clone(),
            cursor: l.cursor.clone(),
            generation: l.generation,
            rt,
            session,
            fixture,
        };
        publish(s, w);
        Some(job)
    })
    .flatten();
    let Some(job) = job else { return };
    let Job {
        mid,
        keyword,
        cursor,
        generation,
        rt,
        session,
        fixture,
    } = job;
    rt.spawn(async move {
        let first = cursor.offset.is_none();
        let (sess, kw, cur, fx) = (&session, keyword.as_str(), &cursor, fixture.as_deref());
        let result = crate::retry::auto_retry(
            if w == SEARCH {
                "动态搜索"
            } else {
                "空间动态"
            },
            first,
            |p: &DynFeedPage| p.items.is_empty(),
            || async move { fetch(sess, w, mid, kw, cur, fx).await },
        )
        .await;
        let _ = slint::invoke_from_event_loop(move || loaded(w, generation, fresh, result));
    });
}

/// 取一页（基线 `RustDynamic.spaceDynamic` / `spaceDynamicSearch`）：Web 接口；
/// 空间动态用主账号，搜索走「推荐」槽位（`session::api` 的注释）。
async fn fetch(
    session: &Session,
    w: usize,
    mid: i64,
    keyword: &str,
    cursor: &Cursor,
    fixture: Option<&str>,
) -> Result<DynFeedPage, LoadError> {
    // 屏蔽词与带货取动态设置（#621，基线 `Pref.banWordForDyn` / `antiGoodsDyn`，
    // 每次请求现读）；空间动态不看临时屏蔽（基线 `tempBannedList` 只在关注
    // 动态流里用）。
    let settings = crate::store::current_settings().dyn_filter(Vec::new());
    let filter = DynFeedFilter::compile(&settings, DynTab::All)?;
    if let Some(body) = fixture {
        // 调试数据只有一页。
        if cursor.offset.is_some() {
            return Ok(DynFeedPage::default());
        }
        let raw = bili_api::dyn_read::parse_space(body)?;
        let (items, _) = filter.apply(raw.page.items, raw.page.has_more);
        return Ok(DynFeedPage {
            items,
            has_more: Some(false),
            ..raw.page
        });
    }
    let anon = session.get().await;
    let transport = ReqwestTransport::new(TransportConfig::default());
    let offset = cursor.offset.clone().unwrap_or_default();
    let raw = if w == SEARCH {
        let ctx = session.context(&anon, api::SPACE_DYN_SEARCH);
        bili_api::dyn_read::fetch_space_search(
            &transport,
            &ctx,
            mid,
            cursor.page,
            &offset,
            keyword,
            &filter,
        )
        .await?
    } else {
        let mixin = anon
            .mixin_key
            .clone()
            .ok_or_else(|| DomainError::new(ErrorKind::Network, "WBI 签名密钥获取失败"))?;
        let ctx = session.context(&anon, api::SPACE_DYNAMIC);
        bili_api::dyn_read::fetch_space(
            &transport,
            &ctx,
            mid,
            offset,
            &filter,
            &mixin,
            chrono::Utc::now().timestamp(),
            || RiskTokens::generate(&mut SystemEntropy),
        )
        .await?
    };
    Ok(raw.page)
}

fn loaded(w: usize, generation: u64, fresh: bool, result: Result<DynFeedPage, LoadError>) {
    let put = with_state(|s| {
        let l = &mut s.lists[w];
        if l.generation != generation {
            return None;
        }
        l.loading = false;
        let put = match result {
            Ok(page) => {
                let n = i64::try_from(page.items.len()).unwrap_or(i64::MAX);
                l.cursor.loaded = if fresh { n } else { l.cursor.loaded + n };
                l.cursor.page += 1;
                l.cursor.end = page.items.is_empty()
                    || page.has_more == Some(false)
                    || if w == SEARCH {
                        // 基线 `counts[1] = total ?? 0` 后 `checkIsEnd`。
                        space_rules::space_search_is_end(
                            Some(page.total.unwrap_or(0)),
                            l.cursor.loaded,
                        )
                    } else {
                        // 基线没给 `offset` 记成 `-1`，下一次就不取了。
                        page.offset.as_deref().is_none_or(str::is_empty)
                    };
                l.cursor.offset = Some(page.offset.clone().unwrap_or_default());
                l.phase = FeedPhase::Ready;
                l.error.clear();
                l.footer = if l.cursor.end {
                    FooterPhase::End
                } else {
                    FooterPhase::Idle
                };
                if fresh {
                    l.scroll_token = l.scroll_token.wrapping_add(1);
                }
                if w == SEARCH {
                    crate::space_search::set_dyn_total(page.total.unwrap_or(0));
                }
                Some(page.items)
            }
            Err(e) => {
                if fresh || l.cursor.loaded == 0 {
                    l.phase = FeedPhase::Error;
                    l.error = e.message;
                } else {
                    l.footer = FooterPhase::Error;
                    l.footer_error = e.message;
                }
                None
            }
        };
        publish(s, w);
        put
    })
    .flatten();
    if let Some(cards) = put {
        crate::dyn_feed::put_cards(card_tab(w), cards, fresh);
    } else if fresh {
        // 刷新失败：上一份已经不作数了（基线错误态整页替换）。
        let failed = with_state(|s| s.lists[w].phase == FeedPhase::Error).unwrap_or(false);
        if failed {
            crate::dyn_feed::put_cards(card_tab(w), Vec::new(), true);
        }
    }
}

fn publish(s: &State, w: usize) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let l = &s.lists[w];
    let view = DynTabView {
        label: SharedString::default(),
        // 首屏还在取（含自动重试）时整页骨架；刷新时旧列表留着。
        phase: l.phase,
        error: l.error.as_str().into(),
        footer: l.footer,
        footer_error: l.footer_error.as_str().into(),
        items: crate::dyn_feed::tab_rows(card_tab(w)).unwrap_or_default(),
        scroll_token: l.scroll_token,
        refreshing: l.loading && l.footer != FooterPhase::Loading,
    };
    let ui = app.global::<SpaceDyn>();
    match w {
        SPACE => ui.set_space(view),
        MINE => ui.set_mine(view),
        _ => ui.set_search(view),
    }
}

/// `KK_NAV` 的 `space-dyn…` / `my-dyn`：`space-dyn-more` 空间动态取下一页，
/// `my-dyn` 打开我的动态（没登录时提示，同「我的」页的计数），`my-dyn=<mid>`
/// 不看登录态、按这个 mid 打开（出图用）。
pub fn debug_run(action: &str) -> bool {
    match action {
        "space-dyn-more" => load(SPACE, false),
        "my-dyn" => {
            let mid = with_state(|s| s.session.main_account().and_then(|a| a.mid())).flatten();
            match mid {
                Some(mid) => open_mine(mid),
                None => toast("账号未登录"),
            }
        }
        _ => match action.strip_prefix("my-dyn=").and_then(|m| m.parse().ok()) {
            // 出图用：不看登录态，按给的 mid 摆「我的动态」页。
            Some(mid) => open_mine(mid),
            None => return false,
        },
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_tabs_are_distinct_and_past_the_feed_tabs() {
        let t = [card_tab(SPACE), card_tab(MINE), card_tab(SEARCH)];
        assert!(t.iter().all(|&i| i > crate::dyn_feed::TOPIC_TAB));
        assert!(t[0] != t[1] && t[1] != t[2] && t[0] != t[2]);
    }

    #[test]
    fn which_clamps_to_known_lists() {
        assert_eq!(which(0), SPACE);
        assert_eq!(which(1), MINE);
        assert_eq!(which(2), SEARCH);
        assert_eq!(which(9), SEARCH);
        assert_eq!(which(-1), SPACE);
    }
}
