//! UP 主空间里的搜索：搜 TA 的投稿（#466，EPIC #352 模块 6）。
//!
//! 对应基线 `MemberSearchPage` / `MemberSearchController` 与视频标签的
//! `MemberSearchChildController`、`SearchArchiveGrpc`。接口是 gRPC 的
//! `bili_api::grpc_space::fetch_search_archive`；到没到底
//! `space_rules::space_search_is_end`、点开去哪 `space_rules::space_search_open`。
//! 这里只管什么时候取、怎么摆。
//!
//! - **入口**：空间页右上角的搜索按钮（[`open_current`]）。每次进来都是新的一页
//!   （基线每次 `Get.toNamed` 新建控制器）：输入框空、停在「视频」标签。
//! - **搜索**：回车或点搜索按钮，输入框不空才搜；搜了之后才出现标签与结果
//!   （基线 `hasData`）。输入框被删空时收起结果；清空按钮有字清字（同时清掉
//!   标签上的数），没字返回。
//! - **视频**：每页 20 条；标签写「视频 <总数>」；空页或条数够了总数即到底
//!   （总数缺省按 0）。首页失败或为空时同各列表页先自动重试（#376）。点开：
//!   视频进详情页；番剧进番剧详情播放页（#904），课堂进课堂页（#919）。再点一次当前标签回到顶部。
//! - **动态**（#499）：取数、翻页与卡片在 [`crate::space_dyn`]；提交、清空、换人时
//!   这里通知它，它把每页的总数写回标签（「动态 N」）。
//!
//! 与基线不同的地方：标题里 `<em>` 命中的字基线加粗加下划线，这里是纯文字
//! （同 Slint 的搜索结果页）；卡片右上角「⋮」菜单（复制 BV 号、稍后再看）与
//! 长按存封面没有做。
//!
//! 调试：`KK_NAV=…:space=<mid>,…:space-search[=关键字]`，`space-search-tab=n`、
//! `space-search-open=n`、`space-search-more`。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::{display_format, image_url};
use bili_domain::space::{SpaceSearchArchiveItem, SpaceSearchArchivePage};
use bili_domain::space_rules::{self, SpaceSearchOpen};
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::{Covers, Pixels};
use crate::retry::LoadError;
use crate::session::Session;
use crate::slots::SlotList;
use crate::{AppWindow, FavItemCard, FeedPhase, FooterPhase, SpaceSearch};

/// 页号（`app.slint` 的 `page`）。31、32 留给 #463。
pub const SEARCH_PAGE: i32 = 33;

/// 每页条数（基线 `_ps = 20`）。
const PAGE_SIZE: i64 = 20;

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    mid: i64,
    /// 正在搜的词（提交时从输入框取下来，翻页沿用它）。
    keyword: String,
    /// 视频结果的总数；还没取过为 `None`（标签上不写数）。
    total: Option<i64>,
    /// 动态结果的总数（#499），同上。
    dyn_total: Option<i64>,
    items: Vec<SpaceSearchArchiveItem>,
    /// 网格（#938 虚拟化，见 [`crate::space::grid_slots`]）。
    cards: Rc<SlotList<FavItemCard>>,
    phase: FeedPhase,
    error: String,
    footer: FooterPhase,
    footer_error: String,
    page: i64,
    end: bool,
    loading: bool,
    generation: u64,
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
    let ui = app.global::<SpaceSearch>();
    let weak = app.as_weak();
    let cards = crate::space::grid_slots(move |extent| {
        if let Some(app) = weak.upgrade() {
            app.global::<SpaceSearch>().set_slot_extent(extent);
        }
    });
    ui.set_items(cards.source());
    ui.set_slots(cards.rows(0));
    ui.set_spots(cards.spots(0));
    // 不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    ui.on_arrange({
        let cards = cards.clone();
        move |view, fresh| cards.arrange(&view, fresh)
    });
    ui.on_submit(submit);
    ui.on_edited(|t| {
        if t.is_empty() {
            set_searched(false);
        }
    });
    ui.on_clear(clear);
    ui.on_select_tab(select_tab);
    ui.on_load_more(|| load(false));
    ui.on_retry(retry);
    ui.on_refresh(refresh);
    ui.on_clicked(clicked);
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        mid: 0,
        keyword: String::new(),
        total: None,
        dyn_total: None,
        items: Vec::new(),
        cards,
        phase: FeedPhase::Loading,
        error: String::new(),
        footer: FooterPhase::Idle,
        footer_error: String::new(),
        page: 1,
        end: false,
        loading: false,
        generation: 0,
        scroll_token: 0,
    }));
}

/// 两个标签的文字（基线 `'视频 ${count != -1 ? count : ''}'`，动态同）。
fn tab_texts(total: Option<i64>, dyn_total: Option<i64>) -> [String; 2] {
    let n = |t: Option<i64>| t.map(|n| n.to_string()).unwrap_or_default();
    [
        format!("视频 {}", n(total)),
        format!("动态 {}", n(dyn_total)),
    ]
}

/// 动态结果回来一页（[`crate::space_dyn`]）：改标签上的数。
pub fn set_dyn_total(n: i64) {
    with_state(|s| {
        s.dyn_total = Some(n);
        publish(s);
    });
}

/// 从空间页右上角进来：搜当前摆着的这个人。
pub fn open_current() {
    if let Some(snap) = crate::space::snapshot() {
        open(snap.mid, snap.name.unwrap_or_default());
    }
}

/// 打开某人的空间搜索。每次都是新的一页。
pub fn open(mid: i64, name: String) {
    with_state(|s| {
        s.mid = mid;
        s.keyword.clear();
        s.generation += 1;
        s.loading = false;
        s.total = None;
        s.dyn_total = None;
        reset(s);
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<SpaceSearch>();
            ui.set_name(name.into());
            ui.set_keyword(SharedString::new());
            ui.set_searched(false);
            ui.set_tab(0);
        }
        publish(s);
    });
    crate::space_dyn::search(mid, "");
    crate::nav::open_page(SEARCH_PAGE);
}

/// 清掉结果（不动输入框与标签上的数：基线重搜时数要等新结果回来才变）。
fn reset(s: &mut State) {
    s.items.clear();
    s.cards.set_vec(Vec::new());
    s.phase = FeedPhase::Loading;
    s.error.clear();
    s.footer = FooterPhase::Idle;
    s.page = 1;
    s.end = false;
    s.scroll_token = s.scroll_token.wrapping_add(1);
}

fn set_searched(v: bool) {
    with_state(|s| {
        if let Some(app) = s.window.upgrade() {
            app.global::<SpaceSearch>().set_searched(v);
        }
    });
}

/// 回车 / 搜索按钮：输入框不空才搜，回到顶部重取。
fn submit() {
    let ok = with_state(|s| {
        let Some(app) = s.window.upgrade() else {
            return false;
        };
        let ui = app.global::<SpaceSearch>();
        let keyword = ui.get_keyword().to_string();
        if keyword.is_empty() {
            return false;
        }
        s.keyword = keyword;
        ui.set_searched(true);
        true
    })
    .unwrap_or(false);
    if ok {
        load(true);
        search_dyn();
    }
}

/// 动态那一半跟着视频一起重取（基线 `submit` 两个控制器都 `onReload`）。
fn search_dyn() {
    if let Some((mid, keyword)) = with_state(|s| (s.mid, s.keyword.clone())) {
        crate::space_dyn::search(mid, &keyword);
    }
}

/// 清空按钮（有字时）：清字、清掉标签上的数、收起结果。
fn clear() {
    with_state(|s| {
        s.generation += 1;
        s.loading = false;
        s.total = None;
        s.dyn_total = None;
        reset(s);
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<SpaceSearch>();
            ui.set_keyword(SharedString::new());
            ui.set_searched(false);
        }
        publish(s);
    });
    if let Some(mid) = with_state(|s| s.mid) {
        crate::space_dyn::search(mid, "");
    }
}

/// 点标签：切过去；点的是当前标签就回到顶部（基线 `animateToTop`）。
fn select_tab(i: i32) {
    with_state(|s| {
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let ui = app.global::<SpaceSearch>();
        if ui.get_tab() == i && i == 1 {
            crate::space_dyn::search_to_top();
        } else if ui.get_tab() == i {
            s.scroll_token = s.scroll_token.wrapping_add(1);
            ui.set_scroll_token(s.scroll_token);
        } else {
            ui.set_tab(i);
        }
    });
}

/// F5：搜过就按当前的词重取当前标签（基线下拉刷新只刷当前标签）。
fn refresh() {
    let (searched, tab) = with_state(|s| {
        s.window.upgrade().map_or((false, 0), |app| {
            let ui = app.global::<SpaceSearch>();
            (ui.get_searched(), ui.get_tab())
        })
    })
    .unwrap_or((false, 0));
    if !searched {
        return;
    }
    if tab == 1 {
        crate::space_dyn::refresh_search();
    } else {
        load(true);
    }
}

/// 错误态的「重试」与页脚的「点击重试」。
fn retry() {
    let fresh = with_state(|s| {
        if s.items.is_empty() {
            s.phase = FeedPhase::Loading;
            true
        } else {
            s.footer = FooterPhase::Idle;
            false
        }
    })
    .unwrap_or(true);
    load(fresh);
}

fn load(fresh: bool) {
    let job = with_state(|s| {
        if s.mid <= 0 || s.keyword.is_empty() {
            return None;
        }
        if fresh {
            s.generation += 1;
            reset(s);
        } else if s.loading || s.end || s.phase != FeedPhase::Ready || s.footer != FooterPhase::Idle
        {
            return None;
        } else {
            s.footer = FooterPhase::Loading;
        }
        s.loading = true;
        publish(s);
        Some((
            s.mid,
            s.keyword.clone(),
            s.page,
            s.generation,
            s.rt.clone(),
            s.session.clone(),
        ))
    })
    .flatten();
    let Some((mid, keyword, page, generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let (sess, kw) = (&session, keyword.as_str());
        let result = crate::retry::auto_retry(
            "空间搜索",
            page == 1,
            |p: &SpaceSearchArchivePage| p.items.is_empty(),
            || async move { fetch(sess, mid, kw, page).await },
        )
        .await;
        let _ = slint::invoke_from_event_loop(move || loaded(generation, fresh, result));
    });
}

/// 取一页（基线 `RustSpace.searchArchiveGrpc`）：走 gRPC 网关，身份在 metadata 里。
async fn fetch(
    session: &Session,
    mid: i64,
    keyword: &str,
    page: i64,
) -> Result<SpaceSearchArchivePage, LoadError> {
    let anon = session.get().await;
    let ctx = session.grpc_context(&anon);
    let transport = ReqwestTransport::new(TransportConfig::default());
    Ok(
        bili_api::grpc_space::fetch_search_archive(&transport, &ctx, mid, keyword, page, PAGE_SIZE)
            .await?,
    )
}

fn loaded(generation: u64, fresh: bool, result: Result<SpaceSearchArchivePage, LoadError>) {
    with_state(|s| {
        if s.generation != generation {
            return;
        }
        s.loading = false;
        match result {
            Ok(p) => {
                if fresh {
                    s.items.clear();
                    s.cards.set_vec(Vec::new());
                }
                let from = s.cards.row_count();
                let (now, offset) = clock();
                s.cards
                    .extend(p.items.iter().map(|item| card(item, now, offset)));
                // 基线每页都用这一页的 `total ?? 0` 改标签上的数。
                s.total = Some(p.total.unwrap_or(0));
                let page_empty = p.items.is_empty();
                s.items.extend(p.items);
                let loaded = i64::try_from(s.items.len()).unwrap_or(i64::MAX);
                s.end = page_empty || space_rules::space_search_is_end(s.total, loaded);
                s.page += 1;
                s.phase = FeedPhase::Ready;
                s.error.clear();
                s.footer = if s.end {
                    FooterPhase::End
                } else {
                    FooterPhase::Idle
                };
                load_covers(s, from);
            }
            Err(e) => {
                if fresh || s.items.is_empty() {
                    s.phase = FeedPhase::Error;
                    s.error = e.message;
                } else {
                    s.footer = FooterPhase::Error;
                    s.footer_error = e.message;
                }
            }
        }
        publish(s);
    });
}

fn publish(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<SpaceSearch>();
    // 首页还在取（含自动重试）时整页骨架。
    ui.set_phase(if s.loading && s.items.is_empty() {
        FeedPhase::Loading
    } else {
        s.phase
    });
    ui.set_refreshing(s.loading && s.footer != FooterPhase::Loading);
    ui.set_error(s.error.as_str().into());
    ui.set_footer(s.footer);
    ui.set_footer_error(s.footer_error.as_str().into());
    ui.set_scroll_token(s.scroll_token);
    let tabs: Vec<SharedString> = tab_texts(s.total, s.dyn_total)
        .into_iter()
        .map(Into::into)
        .collect();
    ui.set_tabs(ModelRc::new(VecModel::from(tabs)));
}

fn clock() -> (i64, i64) {
    let now = chrono::Local::now();
    (now.timestamp(), i64::from(now.offset().local_minus_utc()))
}

/// 一张卡（基线 `SearchArchiveGrpc` → `CoverScrimCard`）：播放 / 弹幕数、时长、
/// UP 主、发布日期，课堂稿件右下角「课堂」。
fn card(i: &SpaceSearchArchiveItem, now: i64, offset: i64) -> FavItemCard {
    let count = |n: Option<i64>| n.map(display_format::count).unwrap_or_default();
    FavItemCard {
        title: i
            .title_spans
            .iter()
            .map(|p| p.text.as_str())
            .collect::<String>()
            .into(),
        up_name: i.author_name.clone().unwrap_or_default().into(),
        view: count(i.view).into(),
        danmaku: count(i.danmaku).into(),
        duration: i
            .duration
            .filter(|&d| d > 0)
            .map(display_format::duration)
            .unwrap_or_default()
            .into(),
        date: i
            .pubdate
            .map(|t| display_format::relative_date(t, now, offset))
            .unwrap_or_default()
            .into(),
        badge: if i.is_pugv { "课堂" } else { "" }.into(),
        cover_url: i
            .cover
            .as_deref()
            .filter(|u| !u.is_empty())
            .map(|u| image_url::thumbnail(u, image_url::DEFAULT_QUALITY))
            .unwrap_or_default()
            .into(),
        ..FavItemCard::default()
    }
}

fn load_covers(s: &State, from: usize) {
    for row in from..s.cards.row_count() {
        let Some(url) = s
            .cards
            .row_data(row)
            .map(|c| c.cover_url.to_string())
            .filter(|u| !u.is_empty())
        else {
            continue;
        };
        if let Some(px) = s.covers.cached(&url) {
            put(s, row, &url, px);
            continue;
        }
        let generation = s.generation;
        let covers = s.covers.clone();
        s.rt.spawn(async move {
            if let Some(px) = covers.load(&url).await {
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| {
                        if s.generation == generation {
                            put(s, row, &url, px);
                        }
                    });
                });
            }
        });
    }
}

fn put(s: &State, row: usize, url: &str, px: Pixels) {
    if let Some(mut card) = s.cards.row_data(row)
        && card.cover_url.as_str() == url
    {
        card.cover = Image::from_rgba8(px);
        s.cards.set_row_data(row, card);
    }
}

/// 点开第 `i` 张（`space_rules::space_search_open`）。
fn clicked(i: i32) {
    let Some(item) = usize::try_from(i)
        .ok()
        .and_then(|i| with_state(|s| s.items.get(i).cloned()).flatten())
    else {
        return;
    };
    match space_rules::space_search_open(&item) {
        // 基线 aid 缺省按 0 照样转 BV 号；0 转不出合法的号，这里就不响应。
        SpaceSearchOpen::Video => {
            if let Some(b) = item.aid.and_then(bili_protocol::bvid::av_to_bv) {
                crate::nav::open_video(&b);
            }
        }
        // 基线 `viewPgcFromUri(redirectUrl)`（#904）。
        SpaceSearchOpen::Pgc => {
            crate::nav::open_pgc_uri(item.redirect_url.as_deref().unwrap_or_default(), None);
        }
        // 基线 `viewPgcFromUri(uri, isPgc: false)`（#919）。
        SpaceSearchOpen::Pugv => {
            crate::nav::open_pugv_uri(item.uri.as_deref().unwrap_or_default(), None, None);
        }
    }
}

/// `KK_NAV` 的 `space-search…`（`rest` 是去掉 `space-search` 之后的部分）：
/// 空串打开当前空间的搜索，`=关键字` 打开并搜，`-tab=n` 切标签，`-open=n`
/// 点第 n 张，`-more` 取下一页。
pub fn debug_run(rest: &str) -> bool {
    if rest.is_empty() {
        open_current();
    } else if let Some(k) = rest.strip_prefix('=') {
        open_current();
        with_state(|s| {
            if let Some(app) = s.window.upgrade() {
                app.global::<SpaceSearch>().set_keyword(k.into());
            }
        });
        submit();
    } else if let Some(n) = rest.strip_prefix("-tab=").and_then(|n| n.parse().ok()) {
        select_tab(n);
    } else if let Some(n) = rest.strip_prefix("-open=").and_then(|n| n.parse().ok()) {
        clicked(n);
    } else if rest == "-more" {
        load(false);
    } else {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use bili_domain::search::TitleSpan;

    #[test]
    fn tab_texts_follow_the_baseline() {
        assert_eq!(
            tab_texts(None, None),
            ["视频 ".to_owned(), "动态 ".to_owned()]
        );
        assert_eq!(tab_texts(Some(0), None)[0], "视频 0");
        assert_eq!(tab_texts(Some(12), Some(3)), ["视频 12", "动态 3"]);
    }

    #[test]
    fn card_joins_the_title_and_marks_pugv() {
        let item = SpaceSearchArchiveItem {
            title_spans: vec![
                TitleSpan {
                    is_em: false,
                    text: "我的".to_owned(),
                },
                TitleSpan {
                    is_em: true,
                    text: "世界".to_owned(),
                },
            ],
            duration: Some(0),
            view: Some(12_345),
            is_pugv: true,
            author_name: Some("某人".to_owned()),
            ..SpaceSearchArchiveItem::default()
        };
        let c = card(&item, 0, 0);
        assert_eq!(c.title.as_str(), "我的世界");
        assert_eq!(c.badge.as_str(), "课堂");
        assert_eq!(c.duration.as_str(), "");
        assert_eq!(c.view.as_str(), "1.2万");
        assert_eq!(c.up_name.as_str(), "某人");
    }
}
