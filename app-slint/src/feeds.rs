//! 首页的列表标签：热门（#335）、推荐（#336）、分区（#340）。取数、分页、
//! 把结果搬上 UI 线程。
//!
//! 接口、解析、过滤都是现成的 Rust（Flutter 走的也是它们）：
//! 热门是 `bili_api::video_feed::fetch_hot`，推荐是
//! `bili_api::video_rcmd::fetch`（含「攒够一屏」），分区是
//! `video_feed::fetch_rank` / `pgc::fetch_rank`，分区表是
//! `bili_domain::rank_zone`。这里只有宿主的活：何时发请求、结果怎么变成
//! 卡片。
//!
//! 线程模型：请求与封面解码在 tokio 运行时上跑；状态（分页、列表模型）只在
//! UI 线程上动，放在 thread_local 里。跨线程只传 `Send` 的数据（[`CardData`]、
//! 像素），由 `slint::invoke_from_event_loop` 投递回来。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use bili_api::transport_reqwest::ReqwestTransport;
use bili_api::video_rcmd::{AppSigning, RcmdRequest};
use bili_api::{pgc, video_feed, video_rcmd};
use bili_core::{display_format, image_url};
use bili_domain::pgc::PgcRankItem;
use bili_domain::rank_zone::{self, RankSource};
use bili_domain::video_feed::{FeedFilter, FeedFilterSettings, FeedVideoItem};
use bili_domain::video_rcmd::{RcmdItem, RcmdSource};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::{Covers, Pixels};
use crate::pager::{Outcome, Pager, Ticket};
use crate::session::Session;
use crate::{
    AppWindow, FeedPhase, FooterPhase, HotFeed, RankFeed, RankZoneView, RcmdFeed, VideoCard,
};

/// 热门每页条数。与 Flutter 的 `HotController`（`ps: 20`）一致。
const HOT_PAGE_SIZE: i64 = 20;

/// 推荐来源。Flutter 的默认值是 App 端（`Pref.appRcmd` 默认 true）；设置页
/// 迁过来（模块 10）之前固定用它。
const RCMD_SOURCE: RcmdSource = RcmdSource::App;

/// 「已关注的 UP 主不受过滤」的默认值（`Pref.exemptFilterForFollowed`）。
const EXEMPT_FOLLOWED: bool = true;

/// 首屏等页面上报「一屏放几张」最多等多久，超时就按单次请求处理。与
/// Flutter `RcmdController._capacityWait` 一致。
const CAPACITY_WAIT: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Hot,
    Rcmd,
    /// 分区页的第 n 个分区（`rank_zone::ZONES` 的下标）。
    Rank(usize),
}

struct Feed {
    pager: Pager,
    model: Rc<VecModel<VideoCard>>,
    /// 页面上报的一屏容量；推荐刷新时作为 `min_count`。
    capacity: usize,
    /// 推荐的首屏是否已经发出（等容量或超时，二者先到者触发）。
    started: bool,
}

struct State {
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
            Kind::Hot => Some(&mut self.hot),
            Kind::Rcmd => Some(&mut self.rcmd),
            Kind::Rank(i) => self.rank.get_mut(i),
        }
    }
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// 一次请求要做什么。
#[derive(Debug, Clone, Copy)]
struct Job {
    kind: Kind,
    ticket: Ticket,
    /// 推荐：攒够多少条。0 = 单次请求。
    min_count: usize,
    /// 推荐的「补满一屏」：结果追加在末尾，不是替换。
    top_up: bool,
}

/// 跨线程传回来的卡片数据（`VideoCard` 里有 `Image`，不是 `Send`）。
#[derive(Debug, Clone)]
struct CardData {
    title: String,
    up_name: String,
    view: String,
    danmaku: String,
    duration: String,
    date: String,
    badge: String,
    follow_stat: bool,
    cover_url: String,
}

struct Fetched {
    cards: Vec<CardData>,
    consumed: i64,
}

// ---- 两个标签各有一个 Slint global，形状相同。用一个 trait 抹平。

trait FeedUi {
    fn phase(&self) -> FeedPhase;
    fn set_phase(&self, p: FeedPhase);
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
    let new_feed = |pager| Feed {
        pager,
        model: Rc::new(VecModel::<VideoCard>::default()),
        capacity: 0,
        started: false,
    };
    let hot = new_feed(Pager::default());
    let rcmd = new_feed(Pager::endless());
    app.global::<HotFeed>().set_items(hot.model.clone().into());
    app.global::<RcmdFeed>()
        .set_items(rcmd.model.clone().into());

    let hot_ui = app.global::<HotFeed>();
    hot_ui.on_refresh(|| refresh(Kind::Hot));
    hot_ui.on_load_more(|| load_more(Kind::Hot));
    hot_ui.on_retry(|| retry(Kind::Hot));
    let rcmd_ui = app.global::<RcmdFeed>();
    rcmd_ui.on_refresh(|| refresh(Kind::Rcmd));
    rcmd_ui.on_load_more(|| load_more(Kind::Rcmd));
    rcmd_ui.on_retry(|| retry(Kind::Rcmd));
    rcmd_ui.on_report_capacity(|n| report_capacity(usize::try_from(n).unwrap_or(0)));

    let rank: Vec<Feed> = rank_zone::ZONES
        .iter()
        .map(|_| new_feed(Pager::single_page()))
        .collect();
    let zones: Vec<RankZoneView> = rank_zone::ZONES
        .iter()
        .zip(&rank)
        .map(|(z, feed)| RankZoneView {
            label: z.label.into(),
            visited: false,
            phase: FeedPhase::Loading,
            error: SharedString::default(),
            footer: FooterPhase::Idle,
            footer_error: SharedString::default(),
            items: feed.model.clone().into(),
        })
        .collect();
    let rank_ui = app.global::<RankFeed>();
    rank_ui.set_zones(Rc::new(VecModel::from(zones)).into());
    rank_ui.on_select(select_zone);
    rank_ui.on_refresh(|i| rank_index(i).map_or((), |i| refresh(Kind::Rank(i))));
    rank_ui.on_retry(|i| rank_index(i).map_or((), |i| retry(Kind::Rank(i))));

    STATE.with_borrow_mut(|s| {
        *s = Some(State {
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

fn refresh(kind: Kind) {
    let job = with_state(|s| {
        let feed = s.feed(kind)?;
        feed.started = true;
        Some(Job {
            kind,
            ticket: feed.pager.refresh(),
            min_count: feed.capacity,
            top_up: false,
        })
    });
    if let Some(job) = job.flatten() {
        start(job);
    }
}

fn load_more(kind: Kind) {
    let job = with_state(|s| {
        s.feed(kind)?.pager.more().map(|ticket| Job {
            kind,
            ticket,
            min_count: 0,
            top_up: false,
        })
    });
    if let Some(job) = job.flatten() {
        start(job);
    }
}

fn retry(kind: Kind) {
    let job = with_state(|s| {
        let feed = s.feed(kind)?;
        let capacity = feed.capacity;
        feed.pager.retry().map(|ticket| Job {
            kind,
            ticket,
            min_count: if ticket.first { capacity } else { 0 },
            top_up: false,
        })
    });
    if let Some(job) = job.flatten() {
        start(job);
    }
}

/// 页面上报新的一屏容量（Flutter `RcmdController.updateScreenCapacity`）：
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
        let loaded = feed.model.row_count();
        if !feed.pager.has_first() || loaded >= capacity {
            return Next::Nothing;
        }
        feed.pager.more().map_or(Next::Nothing, |ticket| {
            Next::TopUp(Job {
                kind: Kind::Rcmd,
                ticket,
                min_count: capacity - loaded,
                top_up: true,
            })
        })
    });
    match next {
        Some(Next::FirstLoad) => refresh(Kind::Rcmd),
        Some(Next::TopUp(job)) => start(job),
        _ => {}
    }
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
        let result = fetch(&session, &job).await;
        if result.is_err() && job.ticket.first {
            // 首屏失败多半是会话问题（没取到 buvid、跨天换了 WBI key），
            // 重试时重新取一遍。
            session.invalidate();
        }
        let _ = slint::invoke_from_event_loop(move || finish(job, result));
    });
}

async fn fetch(session: &Session, job: &Job) -> Result<Fetched, String> {
    // 过滤设置用默认值（全部关闭）：设置的存储还没迁到 Rust（模块 0 的后续
    // 一刀），Flutter 那边的默认值也是全关。
    let filter =
        FeedFilter::compile(&FeedFilterSettings::default()).map_err(|e| e.detail().to_owned())?;
    let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
    let anon = session.get().await;
    let ctx = Session::context(&anon);
    let now = chrono::Local::now();
    let clock = (now.timestamp(), i64::from(now.offset().local_minus_utc()));
    match job.kind {
        Kind::Hot => {
            let items =
                video_feed::fetch_hot(&transport, &ctx, &filter, job.ticket.page, HOT_PAGE_SIZE)
                    .await
                    .map_err(|e| e.detail().to_owned())?;
            Ok(Fetched {
                consumed: i64::from(!items.is_empty()),
                cards: items.iter().map(|i| hot_card(i, clock)).collect(),
            })
        }
        Kind::Rcmd => {
            let mixin_key = anon.mixin_key.clone().unwrap_or_default();
            if RCMD_SOURCE != RcmdSource::App && mixin_key.is_empty() {
                return Err("WBI 签名密钥获取失败".to_owned());
            }
            let app_ctx = bili_api::http::RequestContext {
                base_url: video_rcmd::APP_BASE_URL.to_owned(),
                cookie: None,
                csrf: None,
                headers: video_rcmd::app_headers(&anon.buvid),
                timeout: bili_api::defaults::TIMEOUT,
            };
            let signing = AppSigning {
                appkey: bili_api::defaults::APP_KEY.to_owned(),
                appsec: bili_api::defaults::APP_SEC.to_owned(),
                access_key: None,
                ts: clock.0,
            };
            let req = RcmdRequest {
                source: RCMD_SOURCE,
                fresh_idx: job.ticket.page,
                min_count: job.min_count,
                mixin_key: &mixin_key,
                wts: clock.0,
                app: Some(&signing),
                exempt_followed: EXEMPT_FOLLOWED,
            };
            let rctx = if RCMD_SOURCE == RcmdSource::App {
                &app_ctx
            } else {
                &ctx
            };
            let batch = video_rcmd::fetch(&transport, rctx, &filter, &req)
                .await
                .map_err(|e| e.detail().to_owned())?;
            Ok(Fetched {
                cards: batch.items.iter().map(|i| rcmd_card(i, clock)).collect(),
                consumed: batch.consumed,
            })
        }
        Kind::Rank(i) => {
            let zone = rank_zone::ZONES.get(i).ok_or("没有这个分区")?;
            let mixin_key = anon.mixin_key.as_deref().unwrap_or_default();
            // 两种排行榜都要 WBI 签名；拿不到 key 就别发（同 Flutter 的
            // `RustVideoFeed.rank` / `RustPgc.rank`）。
            if mixin_key.is_empty() {
                return Err("WBI 签名密钥获取失败".to_owned());
            }
            let cards = match zone.source {
                RankSource::Video { rid } => {
                    video_feed::fetch_rank(&transport, &ctx, &filter, rid, mixin_key, clock.0)
                        .await
                        .map_err(|e| e.detail().to_owned())?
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
                .await
                .map_err(|e| e.detail().to_owned())?
                .iter()
                .map(pgc_rank_card)
                .collect(),
            };
            Ok(Fetched { cards, consumed: 1 })
        }
    }
}

fn finish(job: Job, result: Result<Fetched, String>) {
    STATE.with_borrow_mut(|s| {
        let Some(s) = s.as_mut() else { return };
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let covers = s.covers.clone();
        let rt = s.rt.clone();
        let Some(feed) = s.feed(job.kind) else { return };
        let outcome = feed.pager.finish(
            job.ticket,
            result
                .as_ref()
                .map(|f| (f.cards.len(), f.consumed))
                .map_err(|_| ()),
        );
        let end = feed.pager.is_end();
        let footer = if end {
            FooterPhase::End
        } else {
            FooterPhase::Idle
        };
        let model = feed.model.clone();
        with_ui(&app, job.kind, |ui| match (outcome, result) {
            (Outcome::Stale, _) => {}
            (Outcome::Replace, Ok(f)) if !job.top_up => {
                model.set_vec(f.cards.into_iter().map(to_card).collect::<Vec<_>>());
                ui.set_phase(FeedPhase::Ready);
                ui.set_footer(footer);
                load_covers(&rt, &covers, job.kind, &model, 0);
            }
            (Outcome::Replace | Outcome::Append, Ok(f)) => {
                let from = model.row_count();
                for c in f.cards {
                    model.push(to_card(c));
                }
                ui.set_footer(footer);
                load_covers(&rt, &covers, job.kind, &model, from);
            }
            (Outcome::FirstFailed, Err(e)) => {
                // 已经有旧数据时（刷新失败）不把整页换成错误态，留着旧列表，
                // 错误放到页脚——与 Flutter 下拉刷新失败只弹提示的观感一致。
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
    });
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

fn hot_card(item: &FeedVideoItem, (now, offset): (i64, i64)) -> CardData {
    CardData {
        title: item.title.clone().unwrap_or_default(),
        up_name: item.owner.name.clone().unwrap_or_default(),
        // 不公开的计数（服务端给字符串）不显示，与 Flutter 的 CoverTopInfoBar
        // 跳过 null 一致。
        view: count(item.stat.view),
        danmaku: count(item.stat.danmaku),
        duration: duration(item.duration),
        date: item
            .pubdate
            .map(|t| display_format::relative_date(t, now, offset))
            .unwrap_or_default(),
        badge: String::new(),
        follow_stat: false,
        cover_url: cover_url(item.cover.as_deref()),
    }
}

/// PGC 排行榜卡片，对应 Flutter 的 `PgcRankCard`：封面上是播放数与追番数，
/// 没有 UP 主；「更新到第几集」放在日期的位置（Flutter 的 `metaBuilder`
/// 也是占那一行的右侧）。
fn pgc_rank_card(item: &PgcRankItem) -> CardData {
    CardData {
        title: item.title.clone().unwrap_or_default(),
        up_name: String::new(),
        // 两个计数缺失时都是 0（基线 `?? 0`），照样显示，与 Flutter 一致。
        view: display_format::count(item.view),
        danmaku: display_format::count(item.follow),
        duration: String::new(),
        date: item.new_ep_index_show.clone().unwrap_or_default(),
        badge: String::new(),
        follow_stat: true,
        cover_url: cover_url(item.cover.as_deref()),
    }
}

/// 推荐卡片，对应 Flutter 的 `VideoCardV`：日期只有 Web / 桌面端有，且用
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
        follow_stat: false,
        cover_url: cover_url(item.cover.as_deref()),
    }
}

fn to_card(c: CardData) -> VideoCard {
    VideoCard {
        title: c.title.into(),
        up_name: c.up_name.into(),
        view: c.view.into(),
        danmaku: c.danmaku.into(),
        duration: c.duration.into(),
        date: c.date.into(),
        badge: c.badge.into(),
        follow_stat: c.follow_stat,
        cover: Image::default(),
        cover_url: c.cover_url.into(),
    }
}

/// 给 `from` 之后的卡片取封面。缓存命中的当场贴上，其余异步取回再贴。
fn load_covers(
    rt: &Handle,
    covers: &Arc<Covers>,
    kind: Kind,
    model: &VecModel<VideoCard>,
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
fn set_cover(model: &VecModel<VideoCard>, row: usize, url: &str, px: &Pixels) {
    if let Some(mut card) = model.row_data(row)
        && card.cover_url.as_str() == url
    {
        card.cover = Image::from_rgba8(px.clone());
        model.set_row_data(row, card);
    }
}

/// 给 `CardText.indent` 用：返回能顶开 `width`（逻辑像素）的全角空格。
///
/// 全角空格的宽度等于字号（14 px），个数取 `round(width / 14)`：向上取整时
/// 胶囊后面会空出将近一个字，比 Flutter 版松得多。
pub fn indent(width: f32) -> SharedString {
    const EM: f32 = 14.0;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 胶囊宽度为正且很小
    let n = (width / EM).round().max(0.0) as usize;
    "\u{3000}".repeat(n).into()
}
