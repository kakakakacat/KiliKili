//! 番剧 / 影视索引页（#657，EPIC #357 模块 11）。
//!
//! 对应基线 `PgcIndexPage` / `PgcIndexController` 与 `PgcPage` 里「查看
//! 更多」的入口。规则都在 `bili_domain::pgc_index`，这里只管什么时候取、
//! 怎么摆：
//!
//! - **入口**：首页「番剧」标签进一个索引（不带 `index_type`）；「影视」进
//!   五个标签，`index_type` 按 `CINEMA_INDEX_TYPES`，标签名是这里的字面量。
//!   每次进来都重建（基线 `Get.to` 每次新建控制器）。
//! - **筛选条件**：标签第一次露面时取（`bili_api::pgc::fetch_index_condition`），
//!   成功后按 `IndexFilters::from_condition` 定默认值，再查第一页结果；失败
//!   就停在错误态，点重试重取条件。
//! - **结果**：`bili_api::pgc::fetch_index`，页码从 1 起；`has_next` 为空或 0
//!   即到底（`index_reached_end`），空页也到底（`Pager`）。点筛选项就整页
//!   重查并滚回顶部（基线 `onReload`）。
//! - **点卡片**：进番剧详情播放页（#904，基线 `viewPgc(seasonId)`）。
//!
//! 调试（`KK_NAV`）：`pgc-index=0|1` 打开番剧 / 影视索引，`pgc-index-tab=k`
//! 切标签，`pgc-index-pick=r-k` 选当前标签第 r 组第 k 项，`pgc-index-expand`
//! 展开 / 收起。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::pgc::{self, IndexParams};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::pgc::PgcIndexCondition;
use bili_domain::pgc_index::{CINEMA_INDEX_TYPES, IndexFilters, IndexScope, index_reached_end};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::Covers;
use crate::pager::{Outcome, Pager, Ticket};
use crate::pgc::{CardData, card_list, grid_config, index_card, slot_sets, to_card, with_cover};
use crate::retry::LoadError;
use crate::session::{Session, api};
use crate::slots::SlotList;
use crate::{
    AppWindow, FeedPhase, FooterPhase, PgcCard, PgcIndex, PgcIndexChip, PgcIndexRow, PgcIndexView,
    SlotExtent,
};

/// 页号（`app.slint` 的 `page`）。
pub const PAGE: i32 = 120;

/// 影视索引的标签名，与 `CINEMA_INDEX_TYPES` 一一对应（显示文案，宿主字面量）。
const CINEMA_TITLES: [&str; 5] = ["全部", "电影", "电视剧", "纪录片", "综艺"];

struct Tab {
    scope: IndexScope,
    started: bool,
    /// 条件请求的代数：重试时作废在飞的那次。
    cond_gen: u64,
    filters: Option<IndexFilters>,
    expanded: bool,
    pager: Pager,
    /// 结果网格，界面只实例化可见区附近的几张（#938）。
    items: Rc<SlotList<PgcCard>>,
    scroll_token: i32,
}

impl Tab {
    /// `items` 是第几个标签的那组槽位，用之前清空。
    fn new(index_type: Option<i64>, items: Rc<SlotList<PgcCard>>) -> Self {
        items.clear();
        Self {
            scope: IndexScope::new(index_type),
            started: false,
            cond_gen: 0,
            filters: None,
            expanded: false,
            pager: Pager::default(),
            items,
            scroll_token: 0,
        }
    }
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    /// 打开一次加一：重新进来之后，上一次在飞的请求一律丢掉（新的 `Pager`
    /// 代数又从头数，单靠它分不出来）。
    epoch: u64,
    tabs: Vec<Tab>,
    views: Rc<VecModel<PgcIndexView>>,
    /// 各标签的结果网格，按标签下标；标签最多五个（影视），每次打开时清空复用。
    grids: Vec<Rc<SlotList<PgcCard>>>,
    current: usize,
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

pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let ui = app.global::<PgcIndex>();
    ui.on_select_tab(|i| tab_index(i).map_or((), select_tab));
    ui.on_choose(|i, r, k| {
        if let (Some(i), Ok(r), Ok(k)) = (tab_index(i), usize::try_from(r), usize::try_from(k)) {
            choose(i, r, k);
        }
    });
    ui.on_toggle_expand(|i| tab_index(i).map_or((), toggle_expand));
    ui.on_retry_condition(|i| tab_index(i).map_or((), load_condition));
    ui.on_retry(|i| tab_index(i).map_or((), retry));
    ui.on_refresh(|i| tab_index(i).map_or((), refresh));
    ui.on_load_more(|i| tab_index(i).map_or((), load_more));
    ui.on_open(crate::pgc::open_card);
    let views = Rc::new(VecModel::default());
    ui.set_tabs(views.clone().into());
    let count = CINEMA_INDEX_TYPES.len().max(1);
    let extents = Rc::new(VecModel::from(vec![SlotExtent::default(); count]));
    let grids: Vec<Rc<SlotList<PgcCard>>> = (0..count)
        .map(|i| {
            let extents = extents.clone();
            card_list(grid_config(), move |e| extents.set_row_data(i, e))
        })
        .collect();
    ui.set_grids(slot_sets(&grids));
    ui.set_grid_extents(extents.into());
    // 不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    let lists = grids.clone();
    ui.on_arrange(move |i, view, fresh| {
        usize::try_from(i)
            .ok()
            .and_then(|i| lists.get(i))
            .map_or(0., |l| l.arrange(&view, fresh))
    });
    STATE.with_borrow_mut(|s| {
        *s = Some(State {
            window: app.as_weak(),
            rt,
            covers,
            session,
            epoch: 0,
            tabs: Vec::new(),
            views,
            grids,
            current: 0,
        });
    });
}

fn tab_index(i: i32) -> Option<usize> {
    let i = usize::try_from(i).ok()?;
    with_state(|s| i < s.tabs.len()).filter(|ok| *ok).map(|_| i)
}

/// 打开索引页：`cinema` 为真时是影视的五个标签，否则是番剧的一个索引。
pub fn open(cinema: bool) {
    let Some((app, grids)) = with_state(|s| Some((s.window.upgrade()?, s.grids.clone()))).flatten()
    else {
        return;
    };
    let tabs: Vec<Tab> = if cinema {
        CINEMA_INDEX_TYPES
            .iter()
            .zip(&grids)
            .map(|(&t, items)| Tab::new(Some(t), items.clone()))
            .collect()
    } else {
        grids
            .first()
            .map(|items| Tab::new(None, items.clone()))
            .into_iter()
            .collect()
    };
    let views: Vec<PgcIndexView> = tabs.iter().map(fresh_view).collect();
    let ui = app.global::<PgcIndex>();
    let titles: Vec<SharedString> = if cinema {
        CINEMA_TITLES.iter().map(|&t| t.into()).collect()
    } else {
        Vec::new()
    };
    ui.set_tab_titles(ModelRc::new(VecModel::from(titles)));
    ui.set_current(0);
    with_state(|s| {
        s.epoch += 1;
        s.tabs = tabs;
        s.views.set_vec(views);
        s.current = 0;
    });
    crate::nav::open_page(PAGE);
    select_tab(0);
}

fn fresh_view(tab: &Tab) -> PgcIndexView {
    PgcIndexView {
        cond_phase: FeedPhase::Loading,
        cond_error: SharedString::default(),
        rows: ModelRc::default(),
        collapsible: false,
        expanded: false,
        empty: false,
        phase: FeedPhase::Loading,
        error: SharedString::default(),
        footer: FooterPhase::Idle,
        footer_error: SharedString::default(),
        items: tab.items.source(),
        scroll_token: 0,
    }
}

fn update_view(s: &State, i: usize, f: impl FnOnce(&mut PgcIndexView)) {
    if let Some(mut v) = s.views.row_data(i) {
        f(&mut v);
        s.views.set_row_data(i, v);
    }
}

/// 切标签。第一次露面才取条件；再点一次当前标签滚回顶部（基线
/// `animateToTop`）。
fn select_tab(i: usize) {
    let first = with_state(|s| {
        let again = s.current == i;
        s.current = i;
        if let Some(app) = s.window.upgrade() {
            app.global::<PgcIndex>()
                .set_current(i32::try_from(i).unwrap_or(0));
        }
        let tab = s.tabs.get_mut(i)?;
        if !tab.started {
            tab.started = true;
            return Some(true);
        }
        if again {
            tab.scroll_token += 1;
            let token = tab.scroll_token;
            update_view(s, i, |v| v.scroll_token = token);
        }
        Some(false)
    })
    .flatten()
    .unwrap_or(false);
    if first {
        load_condition(i);
    }
}

/// 筛选胶囊：露出来的那几组，每项带「选中没有」。
fn rows_view(filters: &IndexFilters, expanded: bool) -> ModelRc<PgcIndexRow> {
    let rows: Vec<PgcIndexRow> = filters
        .rows()
        .iter()
        .take(filters.visible_rows(expanded))
        .enumerate()
        .map(|(r, row)| PgcIndexRow {
            chips: ModelRc::new(VecModel::from(
                row.options
                    .iter()
                    .enumerate()
                    .map(|(k, o)| PgcIndexChip {
                        text: o.name.clone().into(),
                        selected: filters.is_selected(r, k),
                    })
                    .collect::<Vec<_>>(),
            )),
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

fn sync_rows(s: &State, i: usize) {
    let Some(tab) = s.tabs.get(i) else {
        return;
    };
    let Some(filters) = &tab.filters else {
        return;
    };
    let rows = rows_view(filters, tab.expanded);
    let collapsible = filters.collapsible();
    let empty = filters.rows().is_empty();
    let expanded = tab.expanded;
    update_view(s, i, |v| {
        v.rows = rows;
        v.collapsible = collapsible;
        v.expanded = expanded;
        v.empty = empty;
    });
}

fn load_condition(i: usize) {
    let Some((rt, session, scope, epoch, generation)) = with_state(|s| {
        let epoch = s.epoch;
        let tab = s.tabs.get_mut(i)?;
        tab.cond_gen += 1;
        let out = (
            s.rt.clone(),
            s.session.clone(),
            tab.scope,
            epoch,
            tab.cond_gen,
        );
        update_view(s, i, |v| v.cond_phase = FeedPhase::Loading);
        Some(out)
    })
    .flatten() else {
        return;
    };
    rt.spawn(async move {
        let sess = &session;
        let result = crate::retry::auto_retry(
            "PGC 索引条件",
            true,
            |c: &PgcIndexCondition| c.filter.is_empty() && c.order.is_empty(),
            || async move {
                let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
                let anon = sess.get().await;
                let ctx = sess.context(&anon, api::PGC_INDEX_CONDITION);
                pgc::fetch_index_condition(
                    &transport,
                    &ctx,
                    scope.season_type,
                    scope.type_,
                    scope.index_type,
                )
                .await
                .map_err(LoadError::from)
            },
        )
        .await;
        let _ = slint::invoke_from_event_loop(move || {
            finish_condition(i, epoch, generation, result);
        });
    });
}

fn finish_condition(
    i: usize,
    epoch: u64,
    generation: u64,
    result: Result<PgcIndexCondition, LoadError>,
) {
    let ok = with_state(|s| {
        if s.epoch != epoch {
            return false;
        }
        let Some(tab) = s.tabs.get_mut(i) else {
            return false;
        };
        if tab.cond_gen != generation {
            return false;
        }
        match result {
            Ok(cond) => {
                tab.filters = Some(IndexFilters::from_condition(&cond));
                update_view(s, i, |v| v.cond_phase = FeedPhase::Ready);
                sync_rows(s, i);
                true
            }
            Err(e) => {
                update_view(s, i, |v| {
                    v.cond_phase = FeedPhase::Error;
                    v.cond_error = e.into();
                });
                false
            }
        }
    })
    .unwrap_or(false);
    if ok {
        refresh(i);
    }
}

fn choose(i: usize, r: usize, k: usize) {
    let changed = with_state(|s| {
        let tab = s.tabs.get_mut(i)?;
        if !tab.filters.as_mut()?.choose(r, k) {
            return None;
        }
        tab.scroll_token += 1;
        let token = tab.scroll_token;
        sync_rows(s, i);
        update_view(s, i, |v| v.scroll_token = token);
        Some(())
    })
    .flatten()
    .is_some();
    if changed {
        refresh(i);
    }
}

fn toggle_expand(i: usize) {
    with_state(|s| {
        if let Some(tab) = s.tabs.get_mut(i) {
            tab.expanded = !tab.expanded;
            sync_rows(s, i);
        }
    });
}

/// 重查结果第一页。条件还没回来时什么也不做。
fn refresh(i: usize) {
    let ticket = with_state(|s| {
        let tab = s.tabs.get_mut(i)?;
        tab.filters.as_ref()?;
        Some(tab.pager.refresh())
    })
    .flatten();
    if let Some(ticket) = ticket {
        start(i, ticket);
    }
}

fn retry(i: usize) {
    let ticket = with_state(|s| {
        let tab = s.tabs.get_mut(i)?;
        tab.filters.as_ref()?;
        tab.pager.retry()
    })
    .flatten();
    if let Some(ticket) = ticket {
        start(i, ticket);
    }
}

fn load_more(i: usize) {
    if let Some(ticket) = with_state(|s| s.tabs.get_mut(i).and_then(|t| t.pager.more())).flatten() {
        start(i, ticket);
    }
}

fn start(i: usize, ticket: Ticket) {
    let Some((rt, session, params, epoch)) = with_state(|s| {
        let tab = s.tabs.get(i)?;
        let params = IndexParams {
            page: ticket.page,
            filters: tab.filters.as_ref()?.query(),
            season_type: tab.scope.season_type,
            index_type: tab.scope.index_type,
            type_: Some(tab.scope.type_),
        };
        update_view(s, i, |v| {
            if ticket.first {
                // 换筛选项是整页重查（基线 `onReload` 先回到加载态）。
                v.phase = FeedPhase::Loading;
                v.footer = FooterPhase::Idle;
            } else {
                v.footer = FooterPhase::Loading;
            }
        });
        Some((s.rt.clone(), s.session.clone(), params, s.epoch))
    })
    .flatten() else {
        return;
    };
    rt.spawn(async move {
        let sess = &session;
        let params = &params;
        let result = crate::retry::auto_retry(
            "PGC 索引",
            ticket.first,
            |(cards, _): &(Vec<CardData>, bool)| cards.is_empty(),
            || async move {
                let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
                let anon = sess.get().await;
                let ctx = sess.context(&anon, api::PGC_INDEX);
                let r = pgc::fetch_index(&transport, &ctx, params)
                    .await
                    .map(|page| {
                        (
                            page.list.iter().map(index_card).collect::<Vec<_>>(),
                            index_reached_end(&page),
                        )
                    })
                    .map_err(LoadError::from);
                if r.is_err() && ticket.first {
                    sess.invalidate();
                }
                r
            },
        )
        .await;
        let _ = slint::invoke_from_event_loop(move || finish(i, epoch, ticket, result));
    });
}

fn finish(i: usize, epoch: u64, ticket: Ticket, result: Result<(Vec<CardData>, bool), LoadError>) {
    let from = with_state(|s| {
        if s.epoch != epoch {
            return None;
        }
        let tab = s.tabs.get_mut(i)?;
        let outcome = tab.pager.finish(
            ticket,
            result.as_ref().map(|(c, _)| (c.len(), 1)).map_err(|_| ()),
        );
        if matches!(result, Ok((_, true))) && matches!(outcome, Outcome::Replace | Outcome::Append)
        {
            tab.pager.mark_end();
        }
        let footer = if tab.pager.is_end() {
            FooterPhase::End
        } else {
            FooterPhase::Idle
        };
        let model = tab.items.clone();
        let mut from = None;
        update_view(s, i, |v| match (outcome, result) {
            (Outcome::Replace, Ok((cards, _))) => {
                model.set_vec(cards.into_iter().map(to_card).collect::<Vec<_>>());
                v.phase = FeedPhase::Ready;
                v.footer = footer;
                from = Some(0);
            }
            (Outcome::Append, Ok((cards, _))) => {
                from = Some(model.row_count());
                model.extend(cards.into_iter().map(to_card));
                v.footer = footer;
            }
            (Outcome::FirstFailed, Err(e)) => {
                model.clear();
                v.phase = FeedPhase::Error;
                v.error = e.into();
            }
            (Outcome::MoreFailed, Err(e)) => {
                v.footer = FooterPhase::Error;
                v.footer_error = e.into();
            }
            _ => {}
        });
        from
    })
    .flatten();
    if let Some(from) = from {
        load_covers(i, epoch, from);
    }
}

/// 给 `from` 之后还没有封面的卡片取封面（同 `pgc.rs`）。
fn load_covers(i: usize, epoch: u64, from: usize) {
    let Some((model, rt, covers)) = with_state(|s| {
        let model = s.tabs.get(i)?.items.clone();
        Some((model, s.rt.clone(), s.covers.clone()))
    })
    .flatten() else {
        return;
    };
    for row in from..model.row_count() {
        let Some(card) = model.row_data(row) else {
            continue;
        };
        let url = card.cover_url.to_string();
        if url.is_empty() || card.cover.size().width > 0 {
            continue;
        }
        if let Some(px) = covers.cached(&url) {
            set_cover(&model, row, &url, &px);
            continue;
        }
        let covers = covers.clone();
        rt.spawn(async move {
            if let Some(px) = covers.load(&url).await {
                let _ = slint::invoke_from_event_loop(move || {
                    let model = with_state(|s| {
                        (s.epoch == epoch)
                            .then(|| s.tabs.get(i).map(|t| t.items.clone()))
                            .flatten()
                    });
                    if let Some(model) = model.flatten() {
                        set_cover(&model, row, &url, &px);
                    }
                });
            }
        });
    }
}

fn set_cover(list: &SlotList<PgcCard>, row: usize, url: &str, px: &crate::covers::Pixels) {
    if let Some(card) = list.row_data(row).and_then(|c| with_cover(c, url, px)) {
        list.set_row_data(row, card);
    }
}

/// `KK_NAV` 的 `pgc-index…` 动作，见模块注释。`rest` 是去掉 `pgc-index`
/// 之后的部分。
pub fn debug_run(rest: &str) {
    let current = with_state(|s| s.current).unwrap_or(0);
    if let Some(v) = rest.strip_prefix('=') {
        open(v == "1");
    } else if let Some(k) = rest
        .strip_prefix("-tab=")
        .and_then(|v| v.parse::<i32>().ok())
        .and_then(tab_index)
    {
        select_tab(k);
    } else if let Some((r, k)) = rest.strip_prefix("-pick=").and_then(|v| v.split_once('-'))
        && let (Ok(r), Ok(k)) = (r.parse(), k.parse())
    {
        choose(current, r, k);
    } else if rest == "-expand" {
        toggle_expand(current);
    }
}
