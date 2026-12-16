//! 搜索结果页（#364）。请求、解析、筛选表和时间区间都复用 Rust 业务层；
//! 此处只管理 Slint 页面的选择、分页、封面和异步生命周期。

use std::cell::RefCell;
use std::sync::Arc;

use bili_api::search::{self, SearchParams};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::{display_format, image_url};
use bili_domain::msg_nav;
use bili_domain::search::{
    SearchAllEntry, SearchAllResult, SearchArticleItem, SearchLiveItem, SearchPgcItem,
    SearchUserItem, SearchVideoItem,
};
use bili_domain::search_filter as filters;
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::Covers;
use crate::pager::{Outcome, Pager, Ticket};
use crate::retry::LoadError;
use crate::session::{Session, api};
use crate::slots::SlotList;
use crate::swap_slots::{Stage, SwapList};
use crate::{
    AppWindow, FeedPhase, FilterOption, FooterPhase, ResultItem, ResultSlotSet, SearchResults,
};

#[derive(Default, Clone)]
struct Selection {
    order: usize,
    article_order_touched: bool,
    duration: usize,
    zone: usize,
    pub_time: usize,
    user_type: usize,
    custom_range: Option<filters::PubTimeRange>,
    custom_begin: String,
    custom_end: String,
}

struct Tab {
    pager: Pager,
    /// 界面只摆可见区附近的几张（#938）。
    rows: SwapList<ResultItem>,
    count: Option<i64>,
    phase: FeedPhase,
    error: String,
    footer: FooterPhase,
    footer_error: String,
    selection: Selection,
    started: bool,
}

impl Tab {
    fn new() -> Self {
        Self {
            pager: Pager::default(),
            rows: SwapList::default(),
            count: None,
            phase: FeedPhase::Loading,
            error: String::new(),
            footer: FooterPhase::Idle,
            footer_error: String::new(),
            selection: Selection::default(),
            started: false,
        }
    }
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    tabs: Vec<Tab>,
    keyword: String,
    current: usize,
    generation: u64,
    scroll_token: i32,
    /// 结果网格眼下摆的是哪个分类的那份（#938）。
    stage: Stage<ResultItem>,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let ui = app.global::<SearchResults>();
    ui.set_tabs(ModelRc::new(VecModel::from(
        filters::SEARCH_TABS
            .iter()
            .map(|t| SharedString::from(t.label))
            .collect::<Vec<_>>(),
    )));
    ui.on_open(|word| open(word.as_str()));
    ui.on_open_match(|cid| {
        if let Ok(cid) = cid.trim().parse::<i64>() {
            crate::match_info::open(cid);
        }
    });
    ui.on_open_pgc(|season| {
        if let Ok(id) = season.trim().parse::<i64>() {
            crate::nav::open_pgc(Some(id), None, None);
        }
    });
    ui.on_open_live(|room| {
        if let Ok(room) = room.trim().parse::<i64>() {
            crate::live_room::open_live_room(room);
        }
    });
    ui.on_select(select);
    ui.on_choose(choose);
    ui.on_custom_dates(|begin, end| custom_dates(begin.as_str(), end.as_str()));
    ui.on_refresh(refresh);
    ui.on_more(more);
    ui.on_retry(retry);
    // 可见区直接交给眼下摆的那份，不经 `with_state`（见 `swap_slots::Stage`）。
    let stage = Stage::default();
    let shown = stage.clone();
    ui.on_arrange(move |view, fresh| shown.arrange(&view, fresh));
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        tabs: (0..filters::SEARCH_TABS.len())
            .map(|_| Tab::new())
            .collect(),
        keyword: String::new(),
        current: 0,
        generation: 0,
        scroll_token: 0,
        stage,
    }));
}

fn open(word: &str) {
    if word.is_empty() {
        return;
    }
    with_state(|s| {
        if s.keyword != word {
            s.keyword = word.to_owned();
            s.current = 0;
            s.generation += 1;
            s.scroll_token = s.scroll_token.wrapping_add(1);
            s.tabs = (0..filters::SEARCH_TABS.len())
                .map(|_| Tab::new())
                .collect();
        }
        show(s);
    });
    ensure_loaded();
}

fn select(index: i32) {
    let Ok(index) = usize::try_from(index) else {
        return;
    };
    with_state(|s| {
        if index >= s.tabs.len() {
            return;
        }
        s.current = index;
        s.scroll_token = s.scroll_token.wrapping_add(1);
        show(s);
    });
    ensure_loaded();
}

fn ensure_loaded() {
    let should = with_state(|s| !s.tabs[s.current].started).unwrap_or(false);
    if should {
        refresh();
    }
}

fn choose(group: i32, index: i32) {
    let Ok(index) = usize::try_from(index) else {
        return;
    };
    let changed = with_state(|s| {
        let tab = s.current;
        let sel = &mut s.tabs[tab].selection;
        let target = match group {
            0 if matches!(tab, 0 | 1 | 4 | 5) => &mut sel.order,
            1 if matches!(tab, 0 | 1) => &mut sel.duration,
            2 if matches!(tab, 0 | 1 | 5) => &mut sel.zone,
            3 if matches!(tab, 0 | 1) => &mut sel.pub_time,
            4 if tab == 4 => &mut sel.user_type,
            _ => return false,
        };
        let limit = match (group, tab) {
            (0, 4) => filters::USER_ORDERS.len(),
            (0, 5) => filters::ARTICLE_ORDERS.len(),
            (0, _) => filters::VIDEO_ORDERS.len(),
            (1, _) => filters::VIDEO_DURATIONS.len(),
            (2, 5) => filters::ARTICLE_ZONES.len(),
            (2, _) => filters::VIDEO_ZONES.len(),
            (3, _) => filters::VIDEO_PUB_TIMES.len(),
            (4, _) => filters::USER_TYPES.len(),
            _ => 0,
        };
        let clearing_custom = group == 3 && sel.custom_range.is_some();
        // 专栏的初始文案虽是「综合排序」，首请求却不带 order；第一次
        // 点同一行时要发 totalrank，不能当成无操作。
        let explicit_article_default = group == 0 && tab == 5 && !sel.article_order_touched;
        if index >= limit || (*target == index && !clearing_custom && !explicit_article_default) {
            return false;
        }
        *target = index;
        if group == 0 && tab == 5 {
            sel.article_order_touched = true;
        }
        if group == 3 {
            sel.custom_range = None;
        }
        show(s);
        true
    })
    .unwrap_or(false);
    if changed {
        refresh();
    }
}

fn options<'a>(
    labels: impl IntoIterator<Item = &'a str>,
    selected: usize,
) -> ModelRc<FilterOption> {
    ModelRc::new(VecModel::from(
        labels
            .into_iter()
            .enumerate()
            .map(|(i, label)| FilterOption {
                label: label.into(),
                selected: i == selected,
            })
            .collect::<Vec<_>>(),
    ))
}

fn show(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<SearchResults>();
    let tab = &s.tabs[s.current];
    let sel = &tab.selection;
    ui.set_current(i32::try_from(s.current).unwrap_or_default());
    ui.set_scroll_token(s.scroll_token);
    s.stage.show(&tab.rows);
    ui.set_items(tab.rows.items());
    ui.set_slots(ResultSlotSet {
        rows: tab.rows.rows(),
        spots: tab.rows.spots(),
        extent: tab.rows.extent(),
    });
    ui.set_phase(tab.phase);
    ui.set_refreshing(tab.pager.refreshing());
    ui.set_error(tab.error.clone().into());
    ui.set_footer(tab.footer);
    ui.set_footer_error(tab.footer_error.clone().into());
    ui.set_count_label(
        tab.count
            .map(|n| format!("共 {} 条结果", display_format::count(n)))
            .unwrap_or_default()
            .into(),
    );
    let video = matches!(s.current, 0 | 1);
    ui.set_orders(if video {
        options(filters::VIDEO_ORDERS.iter().map(|o| o.label), sel.order)
    } else if s.current == 4 {
        options(filters::USER_ORDERS.iter().map(|o| o.label), sel.order)
    } else if s.current == 5 {
        options(filters::ARTICLE_ORDERS.iter().map(|o| o.label), sel.order)
    } else {
        options([], 0)
    });
    ui.set_durations(if video {
        options(filters::VIDEO_DURATIONS, sel.duration)
    } else {
        options([], 0)
    });
    ui.set_zones(if video {
        options(filters::VIDEO_ZONES.iter().map(|o| o.label), sel.zone)
    } else if s.current == 5 {
        options(filters::ARTICLE_ZONES.iter().map(|o| o.label), sel.zone)
    } else {
        options([], 0)
    });
    ui.set_pub_times(if video {
        options(
            filters::VIDEO_PUB_TIMES.iter().map(|o| o.label),
            if sel.custom_range.is_some() {
                usize::MAX
            } else {
                sel.pub_time
            },
        )
    } else {
        options([], 0)
    });
    ui.set_user_types(if s.current == 4 {
        options(filters::USER_TYPES, sel.user_type)
    } else {
        options([], 0)
    });
    ui.set_custom_begin(sel.custom_begin.clone().into());
    ui.set_custom_end(sel.custom_end.clone().into());
    ui.set_date_error(String::new().into());
}

fn custom_dates(begin: &str, end: &str) {
    let now = chrono::Local::now();
    let offset = now.offset().local_minus_utc();
    let parsed = (|| {
        let b = chrono::NaiveDate::parse_from_str(begin, "%Y-%m-%d").ok()?;
        let e = chrono::NaiveDate::parse_from_str(end, "%Y-%m-%d").ok()?;
        let date_sec = |d: chrono::NaiveDate| {
            d.and_hms_opt(12, 0, 0)
                .map(|t| t.and_utc().timestamp() - i64::from(offset))
        };
        if e > now.date_naive() {
            return None;
        }
        let (b, e) = (date_sec(b)?, date_sec(e)?);
        if b > e || b < filters::pub_date_min(offset) {
            return None;
        }
        Some(filters::pub_time_custom_range(b, e, offset))
    })();
    let Some(range) = parsed else {
        with_state(|s| {
            if let Some(app) = s.window.upgrade() {
                app.global::<SearchResults>()
                    .set_date_error("日期应为 YYYY-MM-DD，范围在 2009-06-26 至今天".into());
            }
        });
        return;
    };
    let changed = with_state(|s| {
        if !matches!(s.current, 0 | 1) {
            return false;
        }
        let sel = &mut s.tabs[s.current].selection;
        sel.custom_range = Some(range);
        sel.custom_begin = begin.to_owned();
        sel.custom_end = end.to_owned();
        show(s);
        true
    })
    .unwrap_or(false);
    if changed {
        refresh();
    }
}

#[derive(Clone)]
struct Job {
    tab: usize,
    generation: u64,
    ticket: Ticket,
    params: SearchParams,
}

fn params(tab: usize, keyword: &str, page: i64, sel: &Selection) -> SearchParams {
    // 综合页动任一筛选后变成纯视频，沿用基线 SearchAllController 的行为。
    let video_filter = sel.order != 0
        || sel.duration != 0
        || sel.zone != 0
        || sel.pub_time != 0
        || sel.custom_range.is_some();
    let mut p = SearchParams {
        // 综合首屏返回混合卡片；后续页基线也切成纯视频。
        search_type: if tab == 0 && (video_filter || page > 1) {
            "video"
        } else {
            filters::SEARCH_TABS[tab].search_type
        }
        .to_owned(),
        keyword: keyword.to_owned(),
        page,
        ..SearchParams::default()
    };
    if matches!(tab, 0 | 1) {
        p.order = Some(filters::VIDEO_ORDERS[sel.order].order.to_owned());
        p.duration = Some(sel.duration as i64);
        p.tids = filters::VIDEO_ZONES[sel.zone].tids.map(i64::from);
        if let Some(r) = sel.custom_range {
            p.pub_begin = Some(r.begin);
            p.pub_end = Some(r.end);
        } else if let Some(days) = filters::VIDEO_PUB_TIMES[sel.pub_time].days_back {
            let now = chrono::Local::now();
            let r = filters::pub_time_preset_range(
                days,
                now.timestamp(),
                now.offset().local_minus_utc(),
            );
            p.pub_begin = Some(r.begin);
            p.pub_end = Some(r.end);
        }
    } else if tab == 4 {
        let o = filters::USER_ORDERS[sel.order];
        p.order = Some(o.order.to_owned());
        p.order_sort = Some(i64::from(o.order_sort));
        p.user_type = Some(sel.user_type as i64);
    } else if tab == 5 {
        if sel.article_order_touched {
            p.order = Some(filters::ARTICLE_ORDERS[sel.order].order.to_owned());
        }
        p.category_id = Some(i64::from(filters::ARTICLE_ZONES[sel.zone].category_id));
    }
    p
}

fn refresh() {
    with_state(|s| {
        s.scroll_token = s.scroll_token.wrapping_add(1);
    });
    launch(true, false);
}
fn more() {
    launch(false, false);
}
fn retry() {
    launch(false, true);
}

fn launch(first: bool, retry: bool) {
    let job = with_state(|s| {
        if s.keyword.is_empty() {
            return None;
        }
        let tab = s.current;
        let data = &mut s.tabs[tab];
        let ticket = if first {
            Some(data.pager.refresh())
        } else if retry {
            data.pager.retry()
        } else {
            data.pager.more()
        }?;
        data.started = true;
        if ticket.first {
            if data.rows.row_count() == 0 {
                data.phase = FeedPhase::Loading;
            }
            data.footer = FooterPhase::Idle;
        } else {
            data.footer = FooterPhase::Loading;
        }
        let job = Job {
            tab,
            generation: s.generation,
            params: params(tab, &s.keyword, ticket.page, &data.selection),
            ticket,
        };
        show(s);
        Some((job, s.rt.clone(), s.session.clone()))
    })
    .flatten();
    let Some((job, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        // 失败或首屏为空时自动重试（#376）。首屏失败多半是会话问题（没取到
        // buvid、跨天换了 WBI key），每次失败都让下一次重新取会话。
        let (sess, j) = (&session, &job);
        let result = crate::retry::auto_retry(
            "搜索结果",
            j.ticket.first,
            |f: &Fetched| f.rows.is_empty(),
            || async move {
                let r = fetch(sess, j).await;
                if r.is_err() && j.ticket.first {
                    sess.invalidate();
                }
                r
            },
        )
        .await;
        let _ = slint::invoke_from_event_loop(move || finish(job, result));
    });
}

struct Fetched {
    rows: Vec<Row>,
    count: Option<i64>,
}

struct Row {
    title: String,
    subtitle: String,
    detail: String,
    cover: String,
    kind: &'static str,
    /// 点击进详情页的 BV 号；只有视频结果有（#369）。
    bvid: String,
    /// 点击进 UP 主空间的 mid；只有用户结果有（#459）。
    mid: String,
    /// 点击进直播间的房间号（#577）：直播结果、视频结果里的直播间、综合页的
    /// 直播活动卡。
    room: String,
    /// 点击进比赛详情的比赛 id（#656）：只有综合页的赛事卡有。
    contest: String,
    /// 点击进番剧详情播放页的季 id（#904）：只有番剧 / 影视结果有。
    season: String,
    /// 封面右下角的总时长（#969）：只有视频结果有（直播间条目没有），其余为空。
    duration: String,
}

async fn fetch(session: &Session, job: &Job) -> Result<Fetched, LoadError> {
    let anon = session.get().await;
    let Some(key) = &anon.mixin_key else {
        return Err("WBI 签名密钥获取失败".into());
    };
    let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
    let ctx = search::result_context(
        // 综合与分类两条接口都归「推荐」槽位。
        session.context(
            &anon,
            if job.params.search_type == "all" {
                api::SEARCH_ALL
            } else {
                api::SEARCH_TYPE
            },
        ),
        &job.params.search_type,
        &job.params.keyword,
    );
    let now = chrono::Local::now();
    let clock = (now.timestamp(), i64::from(now.offset().local_minus_utc()));
    let p = &job.params;
    match p.search_type.as_str() {
        "all" => {
            let page =
                search::fetch_search_parsed(&transport, &ctx, p, key, clock.0, search::parse_all)
                    .await?;
            Ok(all_rows(page, clock))
        }
        "video" => {
            let page =
                search::fetch_search_parsed(&transport, &ctx, p, key, clock.0, search::parse_video)
                    .await?;
            Ok(Fetched {
                count: page.num_results,
                rows: page.items.iter().map(|v| video_row(v, clock)).collect(),
            })
        }
        "media_bangumi" | "media_ft" => {
            let page =
                search::fetch_search_parsed(&transport, &ctx, p, key, clock.0, search::parse_pgc)
                    .await?;
            Ok(Fetched {
                count: page.num_results,
                rows: page.items.iter().map(pgc_row).collect(),
            })
        }
        "live_room" => {
            let page =
                search::fetch_search_parsed(&transport, &ctx, p, key, clock.0, search::parse_live)
                    .await?;
            Ok(Fetched {
                count: page.num_results,
                rows: page.items.iter().map(live_row).collect(),
            })
        }
        "bili_user" => {
            let page =
                search::fetch_search_parsed(&transport, &ctx, p, key, clock.0, search::parse_user)
                    .await?;
            Ok(Fetched {
                count: page.num_results,
                rows: page.items.iter().map(user_row).collect(),
            })
        }
        "article" => {
            let page = search::fetch_search_parsed(
                &transport,
                &ctx,
                p,
                key,
                clock.0,
                search::parse_article,
            )
            .await?;
            Ok(Fetched {
                count: page.num_results,
                rows: page.items.iter().map(article_row).collect(),
            })
        }
        _ => Err(LoadError::fatal("不支持的搜索类型")),
    }
}

fn all_rows(page: SearchAllResult, clock: (i64, i64)) -> Fetched {
    let mut rows = Vec::new();
    // 用户卡后面跟着的代表作没有 UP 主字段，拿前面那张用户卡的名字补上。
    let mut last_user = String::new();
    for entry in page.ordered_entries() {
        if let SearchAllEntry::User(user) = entry {
            last_user = user.uname.clone().unwrap_or_default();
        }
        rows.push(match entry {
            SearchAllEntry::Esport(event) => Row {
                season: String::new(),
                contest: event.id.map(|id| id.to_string()).unwrap_or_default(),
                title: event
                    .season
                    .as_ref()
                    .and_then(|s| s.title.clone())
                    .unwrap_or_default(),
                subtitle: format!(
                    "{} vs {}",
                    event
                        .home_team
                        .as_ref()
                        .and_then(|t| t.title.as_deref())
                        .unwrap_or_default(),
                    event
                        .away_team
                        .as_ref()
                        .and_then(|t| t.title.as_deref())
                        .unwrap_or_default()
                ),
                detail: event.game_stage.clone().unwrap_or_default(),
                cover: String::new(),
                kind: "赛事",
                duration: String::new(),
                bvid: String::new(),
                mid: String::new(),
                room: String::new(),
            },
            SearchAllEntry::Activity(activity) => Row {
                season: String::new(),
                contest: String::new(),
                title: activity.title.clone().unwrap_or_default(),
                subtitle: activity.author.clone().unwrap_or_default(),
                detail: activity.desc.clone().unwrap_or_default(),
                cover: activity.cover.clone().unwrap_or_default(),
                kind: "活动",
                duration: String::new(),
                bvid: String::new(),
                mid: String::new(),
                room: activity
                    .url
                    .as_deref()
                    .and_then(msg_nav::web_live_room)
                    .map(|r| r.to_string())
                    .unwrap_or_default(),
            },
            SearchAllEntry::User(user) => Row {
                season: String::new(),
                contest: String::new(),
                title: user.uname.clone().unwrap_or_default(),
                subtitle: user.usign.clone().unwrap_or_default(),
                detail: user
                    .fans
                    .map(|n| format!("{} 粉丝", display_format::count(n)))
                    .unwrap_or_default(),
                cover: user.upic.clone().unwrap_or_default(),
                kind: "用户",
                duration: String::new(),
                bvid: String::new(),
                mid: user.mid.map(|m| m.to_string()).unwrap_or_default(),
                room: String::new(),
            },
            SearchAllEntry::Work(video) => {
                let mut row = video_row(video, clock);
                if row.subtitle.is_empty() {
                    row.subtitle.clone_from(&last_user);
                }
                row
            }
            SearchAllEntry::Video(video) => video_row(video, clock),
            SearchAllEntry::Media(media) => pgc_row(media),
        });
    }
    Fetched {
        rows,
        count: page.num_results,
    }
}

fn video_row(v: &SearchVideoItem, clock: (i64, i64)) -> Row {
    // 缺的计数整项不写：综合页里用户卡带出来的「代表作」（`Work`）没有
    // 弹幕数，原先会显示成孤零零的「弹幕」两个字（#375 回归发现）。
    let detail = [
        v.stat
            .view
            .map(|n| format!("{} 播放", display_format::count(n))),
        v.stat
            .danmaku
            .map(|n| format!("{} 弹幕", display_format::count(n))),
        v.pubdate
            .map(|t| display_format::relative_date_compact(t, clock.0, clock.1)),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join("  ");
    // 基线 `pushVideoH`：`item_type == "live_room"` 的条目（角标「直播」）点了
    // 进直播间，缺房间号时什么也不做，不进视频页。
    let live = v.item_type.as_deref() == Some("live_room");
    Row {
        season: String::new(),
        contest: String::new(),
        title: v.title.clone(),
        subtitle: v.owner.name.clone().unwrap_or_default(),
        detail,
        cover: v.pic.clone().unwrap_or_default(),
        kind: if live { "直播" } else { "视频" },
        duration: if live || v.duration_secs <= 0 {
            String::new()
        } else {
            display_format::duration(v.duration_secs)
        },
        bvid: if live {
            String::new()
        } else {
            v.bvid.clone().unwrap_or_default()
        },
        mid: String::new(),
        room: if live {
            v.roomid.map(|r| r.to_string()).unwrap_or_default()
        } else {
            String::new()
        },
    }
}

fn pgc_row(v: &SearchPgcItem) -> Row {
    Row {
        // 基线 `viewPgc(seasonId: item.seasonId)`（#904）。
        season: v.season_id.map(|id| id.to_string()).unwrap_or_default(),
        contest: String::new(),
        title: v.title.clone(),
        subtitle: v.index_show.clone().unwrap_or_default(),
        detail: v.desc.clone().unwrap_or_default(),
        cover: v.cover.clone().unwrap_or_default(),
        kind: "番剧/影视",
        duration: String::new(),
        bvid: String::new(),
        mid: String::new(),
        room: String::new(),
    }
}

fn live_row(v: &SearchLiveItem) -> Row {
    Row {
        season: String::new(),
        contest: String::new(),
        title: v.title.clone(),
        subtitle: v.uname.clone().unwrap_or_default(),
        detail: format!(
            "{}  {} 人气",
            v.cate_name.as_deref().unwrap_or_default(),
            v.online.map(display_format::count).unwrap_or_default()
        ),
        cover: v
            .cover
            .clone()
            .or_else(|| v.user_cover.clone())
            .unwrap_or_default(),
        kind: "直播",
        duration: String::new(),
        bvid: String::new(),
        mid: String::new(),
        room: v.roomid.map(|r| r.to_string()).unwrap_or_default(),
    }
}

fn user_row(v: &SearchUserItem) -> Row {
    Row {
        season: String::new(),
        contest: String::new(),
        title: v.uname.clone().unwrap_or_default(),
        subtitle: v.usign.clone().unwrap_or_default(),
        detail: format!(
            "{} 粉丝  {} 投稿",
            v.fans.map(display_format::count).unwrap_or_default(),
            v.videos.map(display_format::count).unwrap_or_default()
        ),
        cover: v.upic.clone().unwrap_or_default(),
        kind: "用户",
        duration: String::new(),
        bvid: String::new(),
        mid: v.mid.map(|m| m.to_string()).unwrap_or_default(),
        room: String::new(),
    }
}

fn article_row(v: &SearchArticleItem) -> Row {
    Row {
        season: String::new(),
        contest: String::new(),
        title: v.title.clone(),
        subtitle: v.category_name.clone().unwrap_or_default(),
        detail: format!(
            "{} 阅读  {} 赞",
            v.view.map(display_format::count).unwrap_or_default(),
            v.like.map(display_format::count).unwrap_or_default()
        ),
        cover: v.image_urls.first().cloned().unwrap_or_default(),
        kind: "专栏",
        duration: String::new(),
        bvid: String::new(),
        mid: String::new(),
        room: String::new(),
    }
}

fn finish(job: Job, result: Result<Fetched, LoadError>) {
    with_state(|s| {
        if s.generation != job.generation {
            return;
        }
        let Some(tab) = s.tabs.get_mut(job.tab) else {
            return;
        };
        let count = result.as_ref().ok().and_then(|r| r.count);
        let n = result.as_ref().map(|r| r.rows.len()).unwrap_or(0);
        let outcome = tab
            .pager
            .finish(job.ticket, result.as_ref().map(|_| (n, 1)).map_err(|_| ()));
        match outcome {
            Outcome::Stale => return,
            Outcome::Replace | Outcome::Append => {
                let fetched = result.unwrap_or_else(|_| unreachable!());
                let from = if outcome == Outcome::Replace {
                    0
                } else {
                    tab.rows.row_count()
                };
                // 翻页只接上新的一页：整份重摆的话槽位全要换数据。
                let rows: Vec<ResultItem> = fetched
                    .rows
                    .into_iter()
                    .map(|r| ResultItem {
                        title: r.title.into(),
                        subtitle: r.subtitle.into(),
                        detail: r.detail.into(),
                        cover: Image::default(),
                        cover_url: if r.cover.is_empty() {
                            String::new()
                        } else {
                            image_url::thumbnail(&r.cover, image_url::DEFAULT_QUALITY)
                        }
                        .into(),
                        kind: r.kind.into(),
                        bvid: r.bvid.into(),
                        mid: r.mid.into(),
                        room: r.room.into(),
                        season: r.season.into(),
                        contest: r.contest.into(),
                        duration: r.duration.into(),
                    })
                    .collect();
                if from == 0 {
                    tab.rows.set_vec(rows);
                } else {
                    tab.rows.extend(rows);
                }
                tab.count = count.or(tab.count);
                tab.phase = FeedPhase::Ready;
                tab.footer = if tab.pager.is_end() {
                    FooterPhase::End
                } else {
                    FooterPhase::Idle
                };
                load_covers(s, job.tab, from);
            }
            Outcome::FirstFailed => {
                tab.phase = FeedPhase::Error;
                tab.error = result.err().map(|e| e.message).unwrap_or_default();
            }
            Outcome::MoreFailed => {
                tab.footer = FooterPhase::Error;
                tab.footer_error = result.err().map(|e| e.message).unwrap_or_default();
            }
        }
        if s.current == job.tab {
            show(s);
        }
    });
}

fn load_covers(s: &State, tab: usize, from: usize) {
    let model = &s.tabs[tab].rows;
    for row in from..model.row_count() {
        let Some(item) = model.row_data(row) else {
            continue;
        };
        let url = item.cover_url.to_string();
        if url.is_empty() {
            continue;
        }
        if let Some(px) = s.covers.cached(&url) {
            put_cover(model, row, &url, px);
            continue;
        }
        let covers = s.covers.clone();
        s.rt.spawn(async move {
            if let Some(px) = covers.load(&url).await {
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| {
                        if let Some(t) = s.tabs.get(tab) {
                            put_cover(&t.rows, row, &url, px);
                        }
                    });
                });
            }
        });
    }
}

fn put_cover(model: &SlotList<ResultItem>, row: usize, url: &str, px: crate::covers::Pixels) {
    if let Some(mut item) = model.row_data(row)
        && item.cover_url.as_str() == url
    {
        item.cover = Image::from_rgba8(px);
        model.set_row_data(row, item);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comprehensive_filter_switches_to_video_and_reset_restores_all() {
        let mut sel = Selection::default();
        assert_eq!(params(0, "词", 1, &sel).search_type, "all");
        sel.duration = 2;
        let p = params(0, "词", 1, &sel);
        assert_eq!(p.search_type, "video");
        assert_eq!(p.duration, Some(2));
        sel.duration = 0;
        assert_eq!(params(0, "词", 1, &sel).search_type, "all");
        assert_eq!(params(0, "词", 2, &sel).search_type, "video");
        assert_eq!(params(1, "词", 1, &sel).duration, Some(0));
        assert_eq!(params(4, "词", 1, &sel).user_type, Some(0));
        assert_eq!(params(5, "词", 1, &sel).order, None);
        sel.article_order_touched = true;
        assert_eq!(params(5, "词", 1, &sel).order.as_deref(), Some("totalrank"));
    }
}
