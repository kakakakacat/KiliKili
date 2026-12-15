//! 首页「番剧」「影视」标签（#343）：推荐网格与追番时间表的取数、分页、把
//! 结果搬上 UI 线程。
//!
//! 两个标签共用一套代码，按标签分的取值（`index_type`、有没有时间表）在
//! `bili_domain::pgc_home`；推荐走 `bili_api::pgc::fetch_default_index`，
//! 时间表走 `bili_api::pgc::fetch_home_timeline`（番剧、国创两条在那里合成
//! 一条）。基线的 `PgcController` 调的是同样几个函数。
//!
//! 线程模型同 `feeds.rs`：请求与封面解码在 tokio 上跑，状态只在 UI 线程上
//! 动（thread_local），跨线程只传 `Send` 的数据。
//!
//! 「最近追番 / 追剧」要登录，#334 先做未登录，这里没有。
//!
//! 「推荐」右边的「查看更多」进索引页（#657，`pgc_index.rs`），推荐卡片的
//! 数据与封面贴图也给那边复用。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::pgc;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::image_url;
use bili_domain::pgc::{PgcIndexItem, TimelineDay, TimelineEpisode};
use bili_domain::pgc_home::PgcHomeTab;
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};
use tokio::runtime::Handle;
use virtual_list::{Config, Sizing};

use crate::covers::{Covers, Pixels};
use crate::pager::{Outcome, Pager, Ticket};
use crate::retry::LoadError;
use crate::session::{Session, api};
use crate::slots::SlotList;
use crate::{
    AppWindow, FeedPhase, FooterPhase, PgcCard, PgcFeed, PgcSlots, PgcTabView, SlotExtent,
    TimelineDayView,
};

/// 界面上的顺序：0 番剧、1 影视（与 `PgcFeed.tabs` 的下标一致）。
const TABS: [PgcHomeTab; 2] = [PgcHomeTab::Bangumi, PgcHomeTab::Cinema];

/// 可见区前后各多摆多远（#938）：约一行竖版卡片，快速滚动时不露白。
const OVERSCAN: f32 = 300.0;

/// 竖版封面网格的排法（推荐与索引页共用）。列数与格高由界面按宽度算好报来，这里只是
/// 初值；行距、列距随档位变，算进格子自己的尺寸里，这里为 0。
pub(crate) fn grid_config() -> Config {
    Config {
        sizing: Sizing::Fixed(200.),
        lanes: 3,
        spacing: 0.,
        cross_spacing: 0.,
        overscan: OVERSCAN,
    }
}

/// 一组卡片槽位，`publish` 把总长交给界面。
pub(crate) fn card_list(
    config: Config,
    publish: impl Fn(SlotExtent) + 'static,
) -> Rc<SlotList<PgcCard>> {
    Rc::new(SlotList::new(config, 1, |_: &PgcCard| 0, publish))
}

/// 每组槽位交给界面的那一份，按下标排。
pub(crate) fn slot_sets(lists: &[Rc<SlotList<PgcCard>>]) -> ModelRc<PgcSlots> {
    let sets: Vec<PgcSlots> = lists
        .iter()
        .map(|l| PgcSlots {
            rows: l.rows(0),
            spots: l.spots(0),
        })
        .collect();
    Rc::new(VecModel::from(sets)).into()
}

/// 时间表胶囊上的星期几。显示文案，宿主字面量（#343「不在本单」）。
const WEEKDAYS: [&str; 7] = ["一", "二", "三", "四", "五", "六", "日"];

struct Tab {
    tab: PgcHomeTab,
    pager: Pager,
    started: bool,
    /// 推荐网格，界面只实例化可见区附近的几张（#938）。
    items: Rc<SlotList<PgcCard>>,
    /// 时间表每天一个模型；与 `PgcTabView.days` 的行一一对应。界面只拿它数条数，
    /// 摆出来的是 `strip`。
    days: Vec<Rc<VecModel<PgcCard>>>,
    /// 时间表横条：选中那天的分集（#938）。
    strip: Rc<SlotList<PgcCard>>,
    /// 横条眼下摆的是第几天。
    shown_day: usize,
    /// 时间表请求的代数：刷新时作废在飞的那次。
    timeline_gen: u64,
    /// 时间表数据被整体替换的次数，界面据此把选中的日期复位到今天。
    timeline_token: i32,
    /// 有没有时间表：只有番剧有，且设置「展示追番时间表」开着（`showPgcTimeline`，
    /// 基线重启生效，启动时读，#624）。
    timeline: bool,
}

struct State {
    tabs: Vec<Tab>,
    views: Rc<VecModel<PgcTabView>>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

/// 跨线程传回来的卡片数据（`PgcCard` 里有 `Image`，不是 `Send`）。
#[derive(Debug, Clone)]
pub(crate) struct CardData {
    title: String,
    badge: String,
    corner: String,
    meta: String,
    cover_url: String,
    /// 点开去哪（#904）：季 id、分集 id。
    season_id: Option<i64>,
    ep_id: Option<i64>,
}

#[derive(Debug, Clone)]
struct DayData {
    label: String,
    today: bool,
    episodes: Vec<CardData>,
}

/// 哪个模型里的封面：推荐网格，或时间表的第 n 天。
#[derive(Debug, Clone, Copy)]
enum Target {
    Items,
    Day(usize),
}

pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let show_timeline = crate::store::current_settings().bool("showPgcTimeline");
    let grid_extents = Rc::new(VecModel::from(vec![SlotExtent::default(); TABS.len()]));
    let strip_extents = Rc::new(VecModel::from(vec![SlotExtent::default(); TABS.len()]));
    let grids: Vec<Rc<SlotList<PgcCard>>> = (0..TABS.len())
        .map(|i| {
            let extents = grid_extents.clone();
            card_list(grid_config(), move |e| extents.set_row_data(i, e))
        })
        .collect();
    // 横条的卡宽随窗口变（界面报来），卡与卡之间固定 10（`Timeline` 的 `gap`）。
    let strips: Vec<Rc<SlotList<PgcCard>>> = (0..TABS.len())
        .map(|i| {
            let extents = strip_extents.clone();
            let config = Config {
                sizing: Sizing::Fixed(96.),
                lanes: 1,
                spacing: 10.,
                cross_spacing: 0.,
                overscan: OVERSCAN,
            };
            card_list(config, move |e| extents.set_row_data(i, e))
        })
        .collect();
    let tabs: Vec<Tab> = TABS
        .iter()
        .zip(grids.iter().zip(&strips))
        .map(|(&tab, (items, strip))| Tab {
            tab,
            pager: Pager::default(),
            started: false,
            items: items.clone(),
            days: Vec::new(),
            strip: strip.clone(),
            shown_day: 0,
            timeline_gen: 0,
            timeline_token: 0,
            timeline: show_timeline && tab.has_timeline(),
        })
        .collect();
    let views: Vec<PgcTabView> = tabs
        .iter()
        .map(|t| PgcTabView {
            visited: false,
            has_timeline: t.timeline,
            refreshing: false,
            phase: FeedPhase::Loading,
            error: SharedString::default(),
            footer: FooterPhase::Idle,
            footer_error: SharedString::default(),
            items: t.items.source(),
            timeline_phase: FeedPhase::Loading,
            timeline_error: SharedString::default(),
            timeline_token: 0,
            days: ModelRc::default(),
            today: 0,
        })
        .collect();
    let views = Rc::new(VecModel::from(views));
    let ui = app.global::<PgcFeed>();
    ui.set_tabs(views.clone().into());
    ui.set_grids(slot_sets(&grids));
    ui.set_strips(slot_sets(&strips));
    ui.set_grid_extents(grid_extents.into());
    ui.set_strip_extents(strip_extents.into());
    // 这两个不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    ui.on_arrange_grid(move |i, view, fresh| {
        usize::try_from(i)
            .ok()
            .and_then(|i| grids.get(i))
            .map_or(0., |l| l.arrange(&view, fresh))
    });
    ui.on_arrange_strip(move |i, view, fresh| {
        usize::try_from(i)
            .ok()
            .and_then(|i| strips.get(i))
            .map_or(0., |l| l.arrange(&view, fresh))
    });
    ui.on_select(|i| tab_index(i).map_or((), select));
    ui.on_refresh(|i| tab_index(i).map_or((), refresh));
    ui.on_retry(|i| tab_index(i).map_or((), retry));
    ui.on_load_more(|i| tab_index(i).map_or((), load_more));
    ui.on_retry_timeline(|i| tab_index(i).map_or((), refresh_timeline));
    // 「查看更多」：番剧进单个索引，影视进分标签的索引（#657）。
    ui.on_open_index(|i| crate::pgc_index::open(tab_index(i) == Some(1)));
    ui.on_open(open_card);
    ui.on_timeline_day(|i, d| {
        if let (Some(i), Ok(d)) = (tab_index(i), usize::try_from(d)) {
            with_state(|s| {
                if let Some(tab) = s.tabs.get_mut(i) {
                    show_day(tab, d);
                }
            });
            load_covers(i, Target::Day(d), 0);
        }
    });

    STATE.with_borrow_mut(|s| {
        *s = Some(State {
            tabs,
            views,
            rt,
            covers,
            session,
        });
    });
    // 启动时就落在这两个标签（KK_TAB=4/5）：界面的 `changed current-tab`
    // 不会触发，这里补一次。
    if let Some(i) = app.get_current_tab().checked_sub(4).and_then(tab_index) {
        select(i);
    }
}

/// 把第 `d` 天的分集换进时间表横条。
fn show_day(tab: &mut Tab, d: usize) {
    tab.shown_day = d;
    let cards = tab
        .days
        .get(d)
        .map(|m| m.iter().collect::<Vec<_>>())
        .unwrap_or_default();
    tab.strip.set_vec(cards);
}

fn tab_index(i: i32) -> Option<usize> {
    usize::try_from(i).ok().filter(|i| *i < TABS.len())
}

fn update_view(s: &State, i: usize, f: impl FnOnce(&mut PgcTabView)) {
    if let Some(mut v) = s.views.row_data(i) {
        f(&mut v);
        s.views.set_row_data(i, v);
    }
}

/// 标签第一次露面：建页面并发出推荐与时间表的首屏请求。之后什么也不做
/// （列表一直留着，刷新要显式按 F5 或再点一次标签）。
fn select(i: usize) {
    let first = with_state(|s| {
        let tab = s.tabs.get_mut(i)?;
        if tab.started {
            return None;
        }
        tab.started = true;
        update_view(s, i, |v| v.visited = true);
        Some(())
    })
    .flatten()
    .is_some();
    if first {
        refresh(i);
    }
}

/// 刷新推荐，有时间表的标签连同时间表一起（基线 `PgcController.onRefresh`）。
fn refresh(i: usize) {
    if let Some(ticket) = with_state(|s| s.tabs.get_mut(i).map(|t| t.pager.refresh())).flatten() {
        start_index(i, ticket);
    }
    refresh_timeline(i);
}

fn retry(i: usize) {
    if let Some(ticket) = with_state(|s| s.tabs.get_mut(i).and_then(|t| t.pager.retry())).flatten()
    {
        start_index(i, ticket);
    }
}

fn load_more(i: usize) {
    if let Some(ticket) = with_state(|s| s.tabs.get_mut(i).and_then(|t| t.pager.more())).flatten() {
        start_index(i, ticket);
    }
}

fn start_index(i: usize, ticket: Ticket) {
    let Some((rt, session, tab)) = with_state(|s| {
        let tab = s.tabs.get(i)?.tab;
        update_view(s, i, |v| {
            if ticket.first {
                v.refreshing = true;
                // 已经有数据时刷新不清空列表，同 feeds.rs。
                if v.phase != FeedPhase::Ready {
                    v.phase = FeedPhase::Loading;
                }
                v.footer = FooterPhase::Idle;
            } else {
                v.footer = FooterPhase::Loading;
            }
        });
        Some((s.rt.clone(), s.session.clone(), tab))
    })
    .flatten() else {
        return;
    };
    rt.spawn(async move {
        // 失败或首屏为空时自动重试（#376），每次失败都让下一次重新取会话。
        let sess = &session;
        let result =
            crate::retry::auto_retry("PGC 推荐", ticket.first, Vec::is_empty, || async move {
                let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
                let anon = sess.get().await;
                let ctx = sess.context(&anon, api::PGC_INDEX);
                let r =
                    pgc::fetch_default_index(&transport, &ctx, Some(ticket.page), tab.index_type())
                        .await
                        .map(|page| page.list.iter().map(index_card).collect::<Vec<_>>())
                        .map_err(LoadError::from);
                if r.is_err() && ticket.first {
                    sess.invalidate();
                }
                r
            })
            .await;
        let _ = slint::invoke_from_event_loop(move || finish_index(i, ticket, result));
    });
}

fn finish_index(i: usize, ticket: Ticket, result: Result<Vec<CardData>, LoadError>) {
    let from = with_state(|s| {
        let tab = s.tabs.get_mut(i)?;
        let outcome = tab.pager.finish(
            ticket,
            result.as_ref().map(|c| (c.len(), 1)).map_err(|_| ()),
        );
        let footer = if tab.pager.is_end() {
            FooterPhase::End
        } else {
            FooterPhase::Idle
        };
        let model = tab.items.clone();
        let mut from = None;
        if ticket.first && outcome != Outcome::Stale {
            update_view(s, i, |v| v.refreshing = false);
        }
        update_view(s, i, |v| match (outcome, result) {
            (Outcome::Replace, Ok(cards)) => {
                model.set_vec(cards.into_iter().map(to_card).collect::<Vec<_>>());
                v.phase = FeedPhase::Ready;
                v.footer = footer;
                from = Some(0);
            }
            (Outcome::Append, Ok(cards)) => {
                from = Some(model.row_count());
                model.extend(cards.into_iter().map(to_card));
                v.footer = footer;
            }
            (Outcome::FirstFailed, Err(e)) => {
                if model.row_count() > 0 {
                    v.footer = FooterPhase::Error;
                    v.footer_error = e.into();
                } else {
                    v.phase = FeedPhase::Error;
                    v.error = e.into();
                }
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
        load_covers(i, Target::Items, from);
    }
}

fn refresh_timeline(i: usize) {
    let Some((rt, session, generation)) = with_state(|s| {
        let tab = s.tabs.get_mut(i)?;
        if !tab.timeline {
            return None;
        }
        tab.timeline_gen += 1;
        let generation = tab.timeline_gen;
        update_view(s, i, |v| {
            // 已有数据时刷新不收起时间表，等新数据回来再换。
            if v.timeline_phase != FeedPhase::Ready {
                v.timeline_phase = FeedPhase::Loading;
            }
        });
        Some((s.rt.clone(), s.session.clone(), generation))
    })
    .flatten() else {
        return;
    };
    rt.spawn(async move {
        // 时间表只有一页，按首屏对待（#376）。
        let sess = &session;
        let result = crate::retry::auto_retry("追番时间表", true, Vec::is_empty, || async move {
            let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
            let anon = sess.get().await;
            let ctx = sess.context(&anon, api::PGC_TIMELINE);
            pgc::fetch_home_timeline(&transport, &ctx)
                .await
                .map(|days| days.iter().map(day_data).collect::<Vec<_>>())
                .map_err(LoadError::from)
        })
        .await;
        let _ = slint::invoke_from_event_loop(move || finish_timeline(i, generation, result));
    });
}

fn finish_timeline(i: usize, generation: u64, result: Result<Vec<DayData>, LoadError>) {
    let today = with_state(|s| {
        let tab = s.tabs.get_mut(i)?;
        if tab.timeline_gen != generation {
            return None;
        }
        match result {
            Ok(days) => {
                // 没有标成今天的那天时选第一天（基线 `max(0, indexWhere)`）。
                let today = days.iter().position(|d| d.today).unwrap_or(0);
                tab.days = days
                    .iter()
                    .map(|d| {
                        Rc::new(VecModel::from(
                            d.episodes.iter().cloned().map(to_card).collect::<Vec<_>>(),
                        ))
                    })
                    .collect();
                tab.timeline_token += 1;
                show_day(tab, today);
                let views: Vec<TimelineDayView> = days
                    .iter()
                    .zip(&tab.days)
                    .map(|(d, m)| TimelineDayView {
                        label: d.label.clone().into(),
                        episodes: m.clone().into(),
                    })
                    .collect();
                let token = tab.timeline_token;
                update_view(s, i, |v| {
                    v.timeline_phase = FeedPhase::Ready;
                    v.days = Rc::new(VecModel::from(views)).into();
                    v.today = i32::try_from(today).unwrap_or(0);
                    v.timeline_token = token;
                });
                Some(today)
            }
            Err(e) => {
                let had_days = !tab.days.is_empty();
                update_view(s, i, |v| {
                    // 刷新失败时留着旧的时间表，只有从没成功过才换成错误态。
                    if !had_days {
                        v.timeline_phase = FeedPhase::Error;
                        v.timeline_error = e.into();
                    }
                });
                None
            }
        }
    })
    .flatten();
    if let Some(today) = today {
        load_covers(i, Target::Day(today), 0);
    }
}

// ---- 条目 → 卡片。显示什么由这里决定（宿主的事）。

fn cover_url(cover: Option<&str>) -> String {
    cover
        .filter(|c| !c.is_empty())
        .map(|c| image_url::thumbnail(c, image_url::DEFAULT_QUALITY))
        .unwrap_or_default()
}

/// 推荐卡片，对应 `PgcCardVPgcIndex`：右上角标、左上排名、底部「更新至」。
pub(crate) fn index_card(item: &PgcIndexItem) -> CardData {
    CardData {
        title: item.title.clone().unwrap_or_default(),
        badge: item.badge.clone().unwrap_or_default(),
        corner: item.order.clone().unwrap_or_default(),
        meta: item.index_show.clone().unwrap_or_default(),
        cover_url: cover_url(item.cover.as_deref()),
        season_id: item.season_id,
        ep_id: None,
    }
}

/// 时间表卡片，对应 `PgcCardVTimeline`：右上「已追番」、左上更新时间、底部
/// 第几话。
fn episode_card(ep: &TimelineEpisode) -> CardData {
    CardData {
        title: ep.title.clone().unwrap_or_default(),
        badge: if ep.follow == Some(1) {
            "已追番".to_owned()
        } else {
            String::new()
        },
        corner: ep.pub_time.clone().unwrap_or_default(),
        meta: ep.pub_index.clone().unwrap_or_default(),
        cover_url: cover_url(ep.cover.as_deref()),
        season_id: ep.season_id,
        ep_id: ep.episode_id,
    }
}

/// 胶囊文字照基线：`日期 今天` 或 `日期 周几`。
fn day_data(day: &TimelineDay) -> DayData {
    let today = day.is_today == Some(1);
    let date = day.date.clone().unwrap_or_default();
    let suffix = if today {
        Some("今天".to_owned())
    } else {
        day.day_of_week
            .and_then(|d| usize::try_from(d - 1).ok())
            .and_then(|d| WEEKDAYS.get(d))
            .map(|w| format!("周{w}"))
    };
    DayData {
        label: suffix.map_or_else(|| date.clone(), |s| format!("{date} {s}")),
        today,
        episodes: day.episodes.iter().map(episode_card).collect(),
    }
}

pub(crate) fn to_card(c: CardData) -> PgcCard {
    PgcCard {
        title: c.title.into(),
        badge: c.badge.into(),
        corner: c.corner.into(),
        meta: c.meta.into(),
        cover: Image::default(),
        cover_url: c.cover_url.into(),
        season_id: id_int(c.season_id),
        ep_id: id_int(c.ep_id),
    }
}

/// 季 / 分集 id 放进 Slint 的 `int`（i32）；放不下或没有为 0（点了不动）。
fn id_int(id: Option<i64>) -> i32 {
    id.and_then(|v| i32::try_from(v).ok()).unwrap_or(0)
}

/// 点了一张番剧卡（首页推荐 / 时间表、索引页）：基线 `viewPgc(seasonId, epId)`。
pub(crate) fn open_card(season_id: i32, ep_id: i32) {
    let id = |v: i32| (v > 0).then_some(i64::from(v));
    crate::nav::open_pgc(id(season_id), id(ep_id), None);
}

fn card_at(tab: &Tab, target: Target, row: usize) -> Option<PgcCard> {
    match target {
        Target::Items => tab.items.row_data(row),
        Target::Day(d) => tab.days.get(d)?.row_data(row),
    }
}

fn card_count(tab: &Tab, target: Target) -> usize {
    match target {
        Target::Items => tab.items.row_count(),
        Target::Day(d) => tab.days.get(d).map_or(0, |m| m.row_count()),
    }
}

/// 贴封面。时间表那天正摆在横条上的话，横条里那一张也换上。
fn put_cover(tab: &Tab, target: Target, row: usize, url: &str, px: &Pixels) {
    let Some(card) = card_at(tab, target, row).and_then(|c| with_cover(c, url, px)) else {
        return;
    };
    match target {
        Target::Items => tab.items.set_row_data(row, card),
        Target::Day(d) => {
            if let Some(model) = tab.days.get(d) {
                model.set_row_data(row, card.clone());
            }
            if tab.shown_day == d {
                tab.strip.set_row_data(row, card);
            }
        }
    }
}

/// 给 `from` 之后还没有封面的卡片取封面。时间表只在某天被选中时才取那一天
/// 的（十几天一起取要几百张图）；已经贴上的不再取，所以反复点同一天无妨。
fn load_covers(i: usize, target: Target, from: usize) {
    with_state(|s| {
        let Some(tab) = s.tabs.get(i) else {
            return;
        };
        for row in from..card_count(tab, target) {
            let Some(card) = card_at(tab, target, row) else {
                continue;
            };
            let url = card.cover_url.to_string();
            if url.is_empty() || card.cover.size().width > 0 {
                continue;
            }
            if let Some(px) = s.covers.cached(&url) {
                put_cover(tab, target, row, &url, &px);
                continue;
            }
            let covers = s.covers.clone();
            s.rt.spawn(async move {
                if let Some(px) = covers.load(&url).await {
                    let _ = slint::invoke_from_event_loop(move || {
                        with_state(|s| {
                            if let Some(tab) = s.tabs.get(i) {
                                put_cover(tab, target, row, &url, &px);
                            }
                        });
                    });
                }
            });
        }
    });
}

/// 换上封面后的卡片。只有那一行的封面地址仍是这张图时才换：刷新后同一行可能已经
/// 换了条目，这时给 `None`。
pub(crate) fn with_cover(mut card: PgcCard, url: &str, px: &Pixels) -> Option<PgcCard> {
    (card.cover_url.as_str() == url).then(|| {
        card.cover = Image::from_rgba8(px.clone());
        card
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(date: &str, dow: i64, today: bool) -> TimelineDay {
        TimelineDay {
            date: Some(date.to_owned()),
            date_ts: Some(1),
            day_of_week: Some(dow),
            episodes: vec![],
            is_today: Some(i64::from(today)),
        }
    }

    #[test]
    fn day_labels_follow_the_baseline_format() {
        assert_eq!(day_data(&day("11-29", 7, true)).label, "11-29 今天");
        assert_eq!(day_data(&day("11-30", 1, false)).label, "11-30 周一");
        assert_eq!(day_data(&day("12-01", 9, false)).label, "12-01", "越界不猜");
    }

    #[test]
    fn timeline_cards_put_the_time_top_left_and_follow_top_right() {
        let ep = TimelineEpisode {
            cover: None,
            episode_id: None,
            follow: Some(1),
            pub_index: Some("第3话".to_owned()),
            pub_time: Some("19:00".to_owned()),
            season_id: None,
            title: Some("t".to_owned()),
        };
        let c = episode_card(&ep);
        assert_eq!(
            (c.badge.as_str(), c.corner.as_str(), c.meta.as_str()),
            ("已追番", "19:00", "第3话")
        );
    }
}
