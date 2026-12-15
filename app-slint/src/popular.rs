//! 「每周必看」「入站必刷」两个二级页与热门顶部的入口图标（#359）。
//!
//! 接口、签名、解析都是现成的 Rust（`bili_api::video_feed::fetch_popular_*`，
//! 基线走的也是它们）；这两条要「装成网页」的请求头在
//! `bili_api::defaults::with_web_page_headers`，默认期号在
//! `bili_domain::video_feed::latest_series_number`。这里只有宿主的活：
//! 何时发请求、结果怎么变成卡片。
//!
//! 两页都只有一页数据（基线也不翻页），所以不用 [`crate::pager::Pager`]，
//! 用一个代号丢掉过期的结果就够了：刷新、换期号时旧请求可能还在飞。
//!
//! 线程模型同 `feeds.rs`：状态只在 UI 线程上动，跨线程只传 `Send` 的数据。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::defaults::with_web_page_headers;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_api::video_feed::{self, PRECIOUS_REFERER, series_referer};
use bili_domain::video_feed::{PopularSeriesListItem, latest_series_number};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::Covers;
use crate::feed_slots::{self, FeedList};
use crate::feeds::{CardData, hot_card, set_cover, to_card};
use crate::retry::LoadError;
use crate::session::{Session, api};
use crate::{AppWindow, FeedPhase, FeedSlots, PopularFeed};

/// 入站必刷只取第一页，与基线一致（`PopularPreciousPage` 不调
/// `onLoadMore`）。每页 100 条（`popular_precious_request` 里写死）。
const PRECIOUS_PAGE: i64 = 1;

/// 三个入口的图标：排行榜、每周必看、入站必刷。照抄基线 `HotPage`
/// 的地址——这是界面素材，不是业务规则，跟着宿主走（AGENTS.md §2）。
const ENTRANCE_ICONS: [&str; 3] = [
    "https://i0.hdslb.com/bfs/archive/a3f11218aaf4521b4967db2ae164ecd3052586b9.png",
    "https://i0.hdslb.com/bfs/archive/552ebe8c4794aeef30ebd1568b59ad35f15e21ad.png",
    "https://i0.hdslb.com/bfs/archive/3693ec9335b78ca57353ac0734f36a46f3d179a9.png",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Which {
    Series,
    Precious,
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    /// 只摆可见区附近的几行（#938）。
    series: Rc<FeedList>,
    precious: Rc<FeedList>,
    /// 期号列表，与 `PopularFeed.series-names` 同序。空 = 还没取到。
    series_list: Vec<PopularSeriesListItem>,
    /// 当前（或正在取的）期号。
    number: Option<i64>,
    /// 每发一次请求加一；回来时对不上就丢掉。
    series_gen: u64,
    precious_gen: u64,
    /// 有请求在飞。打开页面时据此不重复发。
    series_busy: bool,
    precious_busy: bool,
}

impl State {
    fn model(&self, which: Which) -> &Rc<FeedList> {
        match which {
            Which::Series => &self.series,
            Which::Precious => &self.precious,
        }
    }
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// 一期每周必看取回来的东西。
struct SeriesFetched {
    /// 新取到的期号列表；沿用旧列表时为 `None`。
    list: Option<Vec<PopularSeriesListItem>>,
    number: i64,
    title: Option<String>,
    label: Option<String>,
    reminder: Option<String>,
    cards: Vec<CardData>,
}

/// 接到窗口上，并开始下载入口图标。两页的数据等第一次打开时才取。
/// 必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let ui = app.global::<PopularFeed>();
    let slots = app.global::<FeedSlots>();
    let series = FeedList::attach(&slots, feed_slots::SERIES);
    let precious = FeedList::attach(&slots, feed_slots::PRECIOUS);
    ui.set_series_items(series.items());
    ui.set_precious_items(precious.items());
    // 基线 `HotPage` 建出来时读 `Pref.showHotRcmd`（重启生效，#624）。
    ui.set_show_entrances(crate::store::current_settings().bool("showHotRcmd"));
    ui.set_entrance_icons(ModelRc::new(VecModel::from(vec![
        Image::default();
        ENTRANCE_ICONS.len()
    ])));
    ui.on_open_series(|| open(Which::Series));
    ui.on_open_precious(|| open(Which::Precious));
    ui.on_refresh_series(|| load_series(None));
    ui.on_refresh_precious(load_precious);
    ui.on_pick_series(pick_series);

    load_entrance_icons(app, &rt, &covers);
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        series,
        precious,
        series_list: Vec::new(),
        number: None,
        series_gen: 0,
        precious_gen: 0,
        series_busy: false,
        precious_busy: false,
    }));
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

/// 打开页面：没有数据、也没有请求在飞时才取。已经取过的保留（基线每次
/// 打开都重建控制器重新取；这里留着上次的结果，要新的就点刷新）。
fn open(which: Which) {
    let Some((ready, busy)) = with_state(|s| {
        let Some(app) = s.window.upgrade() else {
            return (true, true);
        };
        let ui = app.global::<PopularFeed>();
        match which {
            Which::Series => (ui.get_series_phase() == FeedPhase::Ready, s.series_busy),
            Which::Precious => (ui.get_precious_phase() == FeedPhase::Ready, s.precious_busy),
        }
    }) else {
        return;
    };
    if ready || busy {
        return;
    }
    match which {
        Which::Series => load_series(None),
        Which::Precious => load_precious(),
    }
}

fn pick_series(i: i32) {
    let number = with_state(|s| {
        usize::try_from(i)
            .ok()
            .and_then(|i| s.series_list.get(i))
            .and_then(|item| item.number)
    })
    .flatten();
    if let Some(n) = number {
        load_series(Some(n));
    }
}

/// 取每周必看。`switch_to` 为换到的期号；`None` 是刷新当前期（还没有期号
/// 时先取期号列表、选最新一期）。
fn load_series(switch_to: Option<i64>) {
    let Some(job) = with_state(|s| {
        s.series_gen += 1;
        s.series_busy = true;
        if switch_to.is_some() {
            s.number = switch_to;
        }
        let app = s.window.upgrade()?;
        let ui = app.global::<PopularFeed>();
        ui.set_series_refreshing(true);
        // 换期号时旧列表是别的一期，清掉显示骨架；刷新时留着旧列表直到新
        // 数据回来（与首页各标签一致）。
        if switch_to.is_some() {
            s.series.set_vec(Vec::new());
        }
        if s.series.row_count() == 0 {
            ui.set_series_phase(FeedPhase::Loading);
        }
        // 期号列表还没有时，连同列表一起取；有了就只取这一期。
        let number = if s.series_list.is_empty() {
            None
        } else {
            s.number
        };
        Some((s.series_gen, number, s.rt.clone(), s.session.clone()))
    })
    .flatten() else {
        return;
    };
    let (generation, number, rt, session) = job;
    rt.spawn(async move {
        // 失败时自动重试（#376）。失败多半是跨天换了 WBI key 或会话没
        // 取到，每次失败都让下一次重新取会话。
        let sess = &session;
        let result = crate::retry::auto_retry(
            "每周必看",
            true,
            |f: &SeriesFetched| f.cards.is_empty(),
            || async move {
                let r = fetch_series(sess, number).await;
                if r.is_err() {
                    sess.invalidate();
                }
                r
            },
        )
        .await;
        let _ = slint::invoke_from_event_loop(move || finish_series(generation, result));
    });
}

fn clock() -> (i64, i64) {
    let now = chrono::Local::now();
    (now.timestamp(), i64::from(now.offset().local_minus_utc()))
}

async fn fetch_series(session: &Session, number: Option<i64>) -> Result<SeriesFetched, LoadError> {
    let anon = session.get().await;
    let mixin_key = anon
        .mixin_key
        .clone()
        .ok_or(LoadError::from("WBI 签名密钥获取失败"))?;
    let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
    let clock = clock();
    let (list, number) = match number {
        Some(n) => (None, n),
        None => {
            let ctx = with_web_page_headers(
                session.context(&anon, api::SERIES_LIST),
                &series_referer(None),
            );
            let list = video_feed::fetch_popular_series_list(&transport, &ctx, &mixin_key, clock.0)
                .await?;
            let Some(n) = latest_series_number(&list) else {
                return Err("没有数据".into());
            };
            (Some(list), n)
        }
    };
    let ctx = with_web_page_headers(
        session.context(&anon, api::SERIES_ONE),
        &series_referer(Some(number)),
    );
    let one =
        video_feed::fetch_popular_series_one(&transport, &ctx, number, &mixin_key, clock.0).await?;
    let config = one
        .config
        .unwrap_or(bili_domain::video_feed::PopularSeriesConfig {
            name: None,
            label: None,
            media_id: None,
        });
    Ok(SeriesFetched {
        list,
        number,
        title: config.name,
        label: config.label,
        reminder: one.reminder,
        cards: one
            .list
            .unwrap_or_default()
            .iter()
            .map(|i| hot_card(i, clock))
            .collect(),
    })
}

fn finish_series(generation: u64, result: Result<SeriesFetched, LoadError>) {
    STATE.with_borrow_mut(|s| {
        let Some(s) = s.as_mut() else { return };
        if generation != s.series_gen {
            return;
        }
        s.series_busy = false;
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let ui = app.global::<PopularFeed>();
        ui.set_series_refreshing(false);
        match result {
            Ok(f) => {
                if let Some(list) = f.list {
                    let names: Vec<SharedString> = list
                        .iter()
                        .map(|i| i.name.clone().unwrap_or_default().into())
                        .collect();
                    ui.set_series_names(ModelRc::new(VecModel::from(names)));
                    s.series_list = list;
                }
                s.number = Some(f.number);
                let current = s
                    .series_list
                    .iter()
                    .position(|i| i.number == Some(f.number))
                    .and_then(|i| i32::try_from(i).ok())
                    .unwrap_or(-1);
                ui.set_series_current(current);
                ui.set_series_title(f.title.unwrap_or_else(|| "每周必看".to_owned()).into());
                ui.set_series_label(f.label.unwrap_or_default().into());
                ui.set_series_reminder(f.reminder.unwrap_or_default().into());
                s.series
                    .set_vec(f.cards.into_iter().map(to_card).collect::<Vec<_>>());
                ui.set_series_phase(FeedPhase::Ready);
                load_covers(&s.rt, &s.covers, Which::Series, &s.series);
            }
            Err(e) => {
                s.series.set_vec(Vec::new());
                ui.set_series_phase(FeedPhase::Error);
                ui.set_series_error(e.into());
            }
        }
    });
}

fn load_precious() {
    let Some(job) = with_state(|s| {
        s.precious_gen += 1;
        s.precious_busy = true;
        let app = s.window.upgrade()?;
        app.global::<PopularFeed>().set_precious_refreshing(true);
        if s.precious.row_count() == 0 {
            app.global::<PopularFeed>()
                .set_precious_phase(FeedPhase::Loading);
        }
        Some((s.precious_gen, s.rt.clone(), s.session.clone()))
    })
    .flatten() else {
        return;
    };
    let (generation, rt, session) = job;
    rt.spawn(async move {
        let sess = &session;
        let result = crate::retry::auto_retry("入站必刷", true, Vec::is_empty, || async move {
            let r = fetch_precious(sess).await;
            if r.is_err() {
                sess.invalidate();
            }
            r
        })
        .await;
        let _ = slint::invoke_from_event_loop(move || finish_precious(generation, result));
    });
}

async fn fetch_precious(session: &Session) -> Result<Vec<CardData>, LoadError> {
    let anon = session.get().await;
    let mixin_key = anon
        .mixin_key
        .clone()
        .ok_or(LoadError::from("WBI 签名密钥获取失败"))?;
    let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
    let clock = clock();
    let ctx = with_web_page_headers(session.context(&anon, api::PRECIOUS), PRECIOUS_REFERER);
    let res =
        video_feed::fetch_popular_precious(&transport, &ctx, PRECIOUS_PAGE, &mixin_key, clock.0)
            .await?;
    Ok(res
        .list
        .unwrap_or_default()
        .iter()
        .map(|i| hot_card(i, clock))
        .collect())
}

fn finish_precious(generation: u64, result: Result<Vec<CardData>, LoadError>) {
    STATE.with_borrow_mut(|s| {
        let Some(s) = s.as_mut() else { return };
        if generation != s.precious_gen {
            return;
        }
        s.precious_busy = false;
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let ui = app.global::<PopularFeed>();
        ui.set_precious_refreshing(false);
        match result {
            Ok(cards) => {
                s.precious
                    .set_vec(cards.into_iter().map(to_card).collect::<Vec<_>>());
                ui.set_precious_phase(FeedPhase::Ready);
                load_covers(&s.rt, &s.covers, Which::Precious, &s.precious);
            }
            Err(e) => {
                s.precious.set_vec(Vec::new());
                ui.set_precious_phase(FeedPhase::Error);
                ui.set_precious_error(e.into());
            }
        }
    });
}

/// 给整张列表取封面。缓存命中的当场贴上，其余异步取回再贴；贴的时候按
/// 地址比对（`set_cover`），刷新后同一行换了视频也不会贴错。
fn load_covers(rt: &Handle, covers: &Arc<Covers>, which: Which, model: &FeedList) {
    for row in 0..model.row_count() {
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
                    with_state(|s| set_cover(s.model(which), row, &url, &px));
                });
            }
        });
    }
}

fn load_entrance_icons(app: &AppWindow, rt: &Handle, covers: &Arc<Covers>) {
    for (i, url) in ENTRANCE_ICONS.iter().enumerate() {
        let covers = covers.clone();
        let window = app.as_weak();
        rt.spawn(async move {
            if let Some(px) = covers.load(url).await {
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(app) = window.upgrade() {
                        app.global::<PopularFeed>()
                            .get_entrance_icons()
                            .set_row_data(i, Image::from_rgba8(px));
                    }
                });
            }
        });
    }
}
