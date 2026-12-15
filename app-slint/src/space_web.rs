//! UP 主空间右上角菜单的「网页投稿」（#463，EPIC #352 模块 6）。
//!
//! 对应基线 `MemberVideoWeb`（`/videoWeb`，网页端投稿搜索）与 `MemberSSWeb`
//! （`/ssWeb`，网页端的某个合集 / 列表），两者共用 `BaseVideoWebCtr`。去哪一个由
//! 菜单打开时投稿标签停在哪个二级标签决定（基线 `_toWebArchive`，见
//! [`crate::space_action`]）。接口 `bili_api::space::fetch_space_archive_search` /
//! `fetch_space_season_web`，总页数与到底在 `bili_domain::space_rules`
//! （`space_web_total_pages` / `space_web_is_end`）；这里只管什么时候取、怎么摆。
//!
//! - **翻页**：每页 30 条，到底加载接着往后取；翻页器显示「最后取到的页 / 总页数」，
//!   ‹ › 与「跳至」都是从那一页起重取（基线 `jumpToPage`：`page = p` 后整页重载）。
//! - **投稿搜索**：排序「最新发布 / 最多播放 / 最多收藏」；分类标签条是服务端给的
//!   分类前面补一条「全部类型」（条数取未筛选时的总数）；点专题（如充电专属）发
//!   `special_type`，点分区发 `tid`。
//! - **合集 / 列表**：排序「默认 / 倒序」（倒序 = 正序取）。
//! - **点开**：课堂进课堂页（#919）；番剧进番剧详情播放页（#904）；其余进详情页。
//!
//! 返回栈里只记页号：同一时间只有一份网页投稿页。
//!
//! 调试：`KK_NAV=…:space=<mid>,…:space-web`（同菜单）、`space-web-season=<id>` /
//! `space-web-series=<id>`、`space-web-order=n`、`space-web-order-menu`、`space-web-tag=n`、
//! `space-web-jump=n`、`space-web-jump-menu`、`space-web-next|prev|more`、`space-web-open=n`。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::{RequestContext, TransportConfig};
use bili_api::space::{SpaceArchiveSearchOrder, SpaceSeasonWebKind};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::{display_format, image_url};
use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::space::{
    SpaceArchiveSearchPage, SpaceArchiveTag, SpaceSeasonWebPage, SpaceWebBadge, SpaceWebVideo,
};
use bili_domain::space_rules;
use bili_protocol::risk::{RiskTokens, SystemEntropy};
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::{Covers, Pixels};
use crate::retry::LoadError;
use crate::session::{Anonymous, Session, api};
use crate::slots::SlotList;
use crate::{AppWindow, FavItemCard, FeedPhase, FooterPhase, SpaceWeb};

/// 页号（`app.slint` 的 `page`）。
pub const WEB_PAGE: i32 = 32;

/// 每页条数（基线 `ps = 30`）。
const PAGE_SIZE: i64 = 30;

/// 投稿搜索的排序（基线 `ArchiveOrderTypeWeb`，文案留在宿主）。
const ARCHIVE_ORDERS: [(&str, SpaceArchiveSearchOrder); 3] = [
    ("最新发布", SpaceArchiveSearchOrder::Pubdate),
    ("最多播放", SpaceArchiveSearchOrder::Click),
    ("最多收藏", SpaceArchiveSearchOrder::Stow),
];

/// 合集 / 列表的排序（基线 `ArchiveSortTypeApp`：默认 = 倒序取，「倒序」= 正序取）。
const SEASON_ORDERS: [&str; 2] = ["默认", "倒序"];

/// 打开的是哪一种。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// 投稿搜索（`/videoWeb`）。
    Archive,
    /// 某个合集 / 列表（`/ssWeb`）。
    Season(SpaceSeasonWebKind, i64),
}

/// 一页的结果，两种接口归一。
enum Fetched {
    Archive(SpaceArchiveSearchPage),
    Season(SpaceSeasonWebPage),
}

impl Fetched {
    fn items(&self) -> &[SpaceWebVideo] {
        match self {
            Self::Archive(p) => &p.items,
            Self::Season(p) => &p.items,
        }
    }

    fn into_items(self) -> Vec<SpaceWebVideo> {
        match self {
            Self::Archive(p) => p.items,
            Self::Season(p) => p.items,
        }
    }
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    mid: i64,
    mode: Mode,
    items: Vec<SpaceWebVideo>,
    /// 网格（#938 虚拟化，见 [`crate::space::grid_slots`]）。
    cards: Rc<SlotList<FavItemCard>>,
    phase: FeedPhase,
    error: String,
    footer: FooterPhase,
    footer_error: String,
    /// 下一次要取的页（基线 `page`，从 1 起；取到一页后加一）。
    page: i64,
    total_pages: Option<i64>,
    count: Option<i64>,
    end: bool,
    loading: bool,
    generation: u64,
    scroll_token: i32,
    /// 当前排序在 [`ARCHIVE_ORDERS`] / [`SEASON_ORDERS`] 里的下标。
    order: usize,
    // 投稿搜索的筛选。
    tid: i64,
    special_type: Option<String>,
    /// 标签条（已补上「全部类型」）；服务端没给时为空。
    tags: Vec<SpaceArchiveTag>,
    /// 未筛选时的总数（「全部类型」的条数）。
    total_count: Option<i64>,
    jump_shown: bool,
    jump_text: String,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

fn toast(text: &str) {
    if let Some(app) = with_state(|s| s.window.upgrade()).flatten() {
        crate::toast::show(&app, text, false);
    }
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let ui = app.global::<SpaceWeb>();
    let weak = app.as_weak();
    let cards = crate::space::grid_slots(move |extent| {
        if let Some(app) = weak.upgrade() {
            app.global::<SpaceWeb>().set_slot_extent(extent);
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
    ui.on_choose_order(choose_order);
    ui.on_choose_tag(choose_tag);
    ui.on_prev_page(|| step_page(-1));
    ui.on_next_page(|| step_page(1));
    ui.on_open_jump(open_jump);
    ui.on_jump_edited(|t| {
        with_state(|s| s.jump_text = t.to_string());
    });
    ui.on_jump_accept(jump_accept);
    ui.on_jump_cancel(close_jump);
    ui.on_clicked(clicked);
    ui.on_load_more(|| load(Load::Next));
    ui.on_retry(retry);
    ui.on_refresh(|| load(Load::Page(1)));
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        mid: 0,
        mode: Mode::Archive,
        items: Vec::new(),
        cards,
        phase: FeedPhase::Loading,
        error: String::new(),
        footer: FooterPhase::Idle,
        footer_error: String::new(),
        page: 1,
        total_pages: None,
        count: None,
        end: false,
        loading: false,
        generation: 0,
        scroll_token: 0,
        order: 0,
        tid: 0,
        special_type: None,
        tags: Vec::new(),
        total_count: None,
        jump_shown: false,
        jump_text: String::new(),
    }));
}

/// 打开 `mid`（昵称 `name`）的网页投稿页。
pub fn open(mid: i64, name: &str, mode: Mode) {
    with_state(|s| {
        s.mid = mid;
        s.mode = mode;
        s.order = 0;
        s.tid = 0;
        s.special_type = None;
        s.tags.clear();
        s.total_count = None;
        s.count = None;
        s.total_pages = None;
        s.jump_shown = false;
        s.items.clear();
        s.cards.set_vec(Vec::new());
        s.scroll_token = s.scroll_token.wrapping_add(1);
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<SpaceWeb>();
            ui.set_title(name.into());
            ui.set_scroll_token(s.scroll_token);
        }
    });
    crate::nav::open_page(WEB_PAGE);
    load(Load::Page(1));
}

// ------------------------------------------------------------------ 取数

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Load {
    /// 从第 n 页起整页重取（首屏、换排序 / 分类、翻页器）。
    Page(i64),
    /// 到底往后接一页。
    Next,
}

fn retry() {
    let fresh = with_state(|s| {
        if s.items.is_empty() {
            true
        } else {
            s.footer = FooterPhase::Idle;
            false
        }
    })
    .unwrap_or(true);
    if fresh {
        let page = with_state(|s| s.page).unwrap_or(1);
        load(Load::Page(page));
    } else {
        load(Load::Next);
    }
}

struct Job {
    mid: i64,
    mode: Mode,
    page: i64,
    order: usize,
    tid: i64,
    special_type: Option<String>,
    generation: u64,
}

fn load(kind: Load) {
    let job = with_state(|s| {
        if s.mid <= 0 {
            return None;
        }
        match kind {
            Load::Page(p) => {
                // 基线 `onReload` / `jumpToPage`：整页回到加载中。
                s.generation += 1;
                s.page = p.max(1);
                s.end = false;
                s.footer = FooterPhase::Idle;
                s.items.clear();
                s.cards.set_vec(Vec::new());
                s.phase = FeedPhase::Loading;
                s.scroll_token = s.scroll_token.wrapping_add(1);
            }
            Load::Next => {
                if s.loading
                    || s.end
                    || s.phase != FeedPhase::Ready
                    || s.footer != FooterPhase::Idle
                    || s.items.is_empty()
                {
                    return None;
                }
                s.generation += 1;
                s.footer = FooterPhase::Loading;
            }
        }
        s.loading = true;
        publish(s);
        Some((
            Job {
                mid: s.mid,
                mode: s.mode,
                page: s.page,
                order: s.order,
                tid: s.tid,
                special_type: s.special_type.clone(),
                generation: s.generation,
            },
            s.rt.clone(),
            s.session.clone(),
        ))
    })
    .flatten();
    let Some((job, rt, session)) = job else {
        return;
    };
    let fresh = matches!(kind, Load::Page(_));
    rt.spawn(async move {
        let sess = &session;
        let j = &job;
        let result = crate::retry::auto_retry(
            "网页投稿",
            fresh,
            |p: &Fetched| p.items().is_empty(),
            || async move { fetch(sess, j).await },
        )
        .await;
        let generation = job.generation;
        let _ = slint::invoke_from_event_loop(move || loaded(generation, fresh, result));
    });
}

/// 空间网页接口的上下文（基线 `RustSpace._spaceHeaders`）：按接口选账号，
/// UA 换成桌面浏览器，referer / origin 换成个人空间。
fn space_context(session: &Session, anon: &Anonymous, path: &str, mid: i64) -> RequestContext {
    let mut ctx = session.context(anon, path);
    ctx.headers.retain(|(k, _)| {
        !matches!(
            k.to_ascii_lowercase().as_str(),
            "user-agent" | "origin" | "referer"
        )
    });
    let space = "https://space.bilibili.com";
    ctx.headers
        .push(("referer".to_owned(), format!("{space}/{mid}/dynamic")));
    ctx.headers.push((
        "user-agent".to_owned(),
        bili_api::defaults::PC_USER_AGENT.to_owned(),
    ));
    ctx.headers.push(("origin".to_owned(), space.to_owned()));
    ctx
}

async fn fetch(session: &Session, job: &Job) -> Result<Fetched, LoadError> {
    let anon = session.get().await;
    let transport = ReqwestTransport::new(TransportConfig::default());
    match job.mode {
        Mode::Archive => {
            // 拿不到 WBI key 就别发（基线 `_mixinKey`）。
            let Some(key) = anon.mixin_key.clone() else {
                return Err(LoadError::from(DomainError::new(
                    ErrorKind::Network,
                    "WBI 签名密钥获取失败",
                )));
            };
            let ctx = space_context(session, &anon, api::SEARCH_ARCHIVE, job.mid);
            let tokens = RiskTokens::generate(&mut SystemEntropy);
            let order = ARCHIVE_ORDERS
                .get(job.order)
                .map_or(SpaceArchiveSearchOrder::Pubdate, |(_, o)| *o);
            Ok(Fetched::Archive(
                bili_api::space::fetch_space_archive_search(
                    &transport,
                    &ctx,
                    job.mid,
                    job.tid,
                    job.page,
                    PAGE_SIZE,
                    None,
                    job.special_type.as_deref(),
                    order,
                    &tokens,
                    &key,
                    chrono::Utc::now().timestamp(),
                )
                .await?,
            ))
        }
        Mode::Season(kind, id) => {
            let path = match kind {
                SpaceSeasonWebKind::Season => api::SEASON_ARCHIVES,
                SpaceSeasonWebKind::Series => api::SERIES_ARCHIVES,
            };
            let ctx = space_context(session, &anon, path, job.mid);
            Ok(Fetched::Season(
                bili_api::space::fetch_space_season_web(
                    &transport,
                    &ctx,
                    kind,
                    job.mid,
                    id,
                    job.page,
                    PAGE_SIZE,
                    // 「倒序」那一项是正序取。
                    job.order == 1,
                )
                .await?,
            ))
        }
    }
}

fn loaded(generation: u64, fresh: bool, result: Result<Fetched, LoadError>) {
    with_state(|s| {
        if s.generation != generation {
            return;
        }
        s.loading = false;
        match result {
            Ok(p) => {
                if fresh {
                    take_meta(s, &p);
                }
                let items = p.into_items();
                let from = if fresh { 0 } else { s.cards.row_count() };
                if items.is_empty() {
                    // 空页即到底（基线 `endIfNullOrEmpty`）。
                    s.end = true;
                } else {
                    let (now, offset) = clock();
                    s.cards.extend(items.iter().map(|i| card(i, now, offset)));
                    s.items.extend(items);
                    s.end = space_rules::space_web_is_end(
                        s.page,
                        s.total_pages,
                        s.count,
                        i64::try_from(s.items.len()).unwrap_or(i64::MAX),
                    );
                }
                s.page += 1;
                s.phase = FeedPhase::Ready;
                s.error.clear();
                s.footer = if s.end && !s.items.is_empty() {
                    FooterPhase::End
                } else {
                    FooterPhase::Idle
                };
                load_covers(s, from);
            }
            Err(e) => {
                if fresh {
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

/// 整页重取时更新总数、总页数与标签条（基线 `customHandleResponse` 的 `isRefresh`）。
fn take_meta(s: &mut State, p: &Fetched) {
    match p {
        Fetched::Archive(p) => {
            if let Some(count) = p.count {
                if s.tid == 0 && s.special_type.is_none() {
                    s.total_count = Some(count);
                }
                s.count = Some(count);
                s.total_pages = Some(space_rules::space_web_total_pages(count, PAGE_SIZE));
            }
            if !p.tags.is_empty() {
                // 「全部类型」是本地拼的一条，服务端不下发：它代表「不带筛选参数」
                // 这个状态，总数只有未筛选那次请求才知道。
                let mut tags = vec![SpaceArchiveTag {
                    tid: Some(0),
                    count: s.total_count,
                    name: Some("全部类型".to_owned()),
                    special_type: None,
                }];
                tags.extend(p.tags.iter().cloned());
                s.tags = tags;
            }
        }
        Fetched::Season(p) => {
            if let Some(total) = p.total {
                s.count = Some(total);
                s.total_pages = Some(space_rules::space_web_total_pages(total, PAGE_SIZE));
            }
        }
    }
}

// ------------------------------------------------------------------ 摆放

/// 翻页器上显示的页（基线 `controller.page - 1`：最后取到的那一页）。
fn shown_page(s: &State) -> i64 {
    s.page - 1
}

/// 标签是不是当前筛选（基线：有专题时比专题，否则比 `tid`）。
fn tag_selected(s: &State, t: &SpaceArchiveTag) -> bool {
    match &s.special_type {
        Some(st) => t.special_type.as_deref() == Some(st.as_str()),
        None => t.tid.unwrap_or(0) == s.tid,
    }
}

/// 标签的字（基线 `'${item.name!} ${item.count}'`，没有条数时写出「null」）。
fn tag_text(t: &SpaceArchiveTag) -> String {
    format!(
        "{} {}",
        t.name.as_deref().unwrap_or_default(),
        t.count.map_or_else(|| "null".to_owned(), |n| n.to_string())
    )
}

fn publish(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<SpaceWeb>();
    ui.set_phase(s.phase);
    ui.set_error(s.error.as_str().into());
    ui.set_footer(s.footer);
    ui.set_footer_error(s.footer_error.as_str().into());
    ui.set_count_text(
        s.count
            .map(|c| format!("共 {c} 视频"))
            .unwrap_or_default()
            .into(),
    );
    let page = shown_page(s);
    match s.total_pages {
        Some(total) => {
            ui.set_page_text(format!("{page} / {total}").into());
            ui.set_can_back(page > 1);
            ui.set_can_forward(page < total);
        }
        None => {
            ui.set_page_text(SharedString::new());
            ui.set_can_back(false);
            ui.set_can_forward(false);
        }
    }
    let tags: Vec<SharedString> = s.tags.iter().map(|t| tag_text(t).into()).collect();
    ui.set_tags(ModelRc::new(VecModel::from(tags)));
    ui.set_tag(
        s.tags
            .iter()
            .position(|t| tag_selected(s, t))
            .and_then(|i| i32::try_from(i).ok())
            .unwrap_or(-1),
    );
    let orders: Vec<SharedString> = match s.mode {
        Mode::Archive => ARCHIVE_ORDERS.iter().map(|(t, _)| (*t).into()).collect(),
        Mode::Season(..) => SEASON_ORDERS.iter().map(|t| (*t).into()).collect(),
    };
    ui.set_orders(ModelRc::new(VecModel::from(orders)));
    ui.set_order(i32::try_from(s.order).unwrap_or(0));
    ui.set_jump_shown(s.jump_shown);
    ui.set_jump_text(s.jump_text.as_str().into());
}

fn clock() -> (i64, i64) {
    let now = chrono::Local::now();
    (now.timestamp(), i64::from(now.offset().local_minus_utc()))
}

/// 一张卡（基线 `VideoCardH`：时长处有观看进度时写「已看完」或「看到 / 时长」）。
fn card(v: &SpaceWebVideo, now: i64, offset: i64) -> FavItemCard {
    let count = |n: Option<i64>| n.map(display_format::count).unwrap_or_default();
    let duration = v.duration.unwrap_or(0);
    let duration_text = match v.progress {
        Some(-1) => "已看完".to_owned(),
        Some(p) if p != 0 => format!(
            "{}/{}",
            display_format::duration(p),
            display_format::duration(duration)
        ),
        _ if duration > 0 => display_format::duration(duration),
        _ => String::new(),
    };
    FavItemCard {
        title: v.title.clone().unwrap_or_default().into(),
        up_name: v.owner_name.clone().unwrap_or_default().into(),
        view: count(v.view).into(),
        danmaku: count(v.danmaku).into(),
        duration: duration_text.into(),
        date: v
            .pubdate
            .map(|t| display_format::relative_date(t, now, offset))
            .unwrap_or_default()
            .into(),
        badge: match v.badge {
            Some(SpaceWebBadge::Lesson) => "课堂",
            Some(SpaceWebBadge::Charging) => "充电专属",
            Some(SpaceWebBadge::Union) => "合作",
            None => "",
        }
        .into(),
        cover_url: v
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
        let covers = s.covers.clone();
        s.rt.spawn(async move {
            if let Some(px) = covers.load(&url).await {
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| put(s, row, &url, px));
                });
            }
        });
    }
}

/// 贴图：按地址认领。
fn put(s: &State, row: usize, url: &str, px: Pixels) {
    if let Some(mut card) = s.cards.row_data(row)
        && card.cover_url.as_str() == url
    {
        card.cover = Image::from_rgba8(px);
        s.cards.set_row_data(row, card);
    }
}

// ------------------------------------------------------------------ 点击

/// 排序菜单选第 `i` 项（基线 `queryBySort`：加载中不理）。
fn choose_order(i: i32) {
    let ok = with_state(|s| {
        let i = usize::try_from(i).ok()?;
        let n = match s.mode {
            Mode::Archive => ARCHIVE_ORDERS.len(),
            Mode::Season(..) => SEASON_ORDERS.len(),
        };
        if i >= n || s.loading {
            return None;
        }
        s.order = i;
        Some(())
    })
    .flatten();
    if ok.is_some() {
        load(Load::Page(1));
    }
}

/// 点第 `i` 个分类标签（已选中的不理）。
fn choose_tag(i: i32) {
    let ok = with_state(|s| {
        let t = s.tags.get(usize::try_from(i).ok()?)?.clone();
        if tag_selected(s, &t) {
            return None;
        }
        s.tid = t.tid.unwrap_or(0);
        s.special_type = t.special_type;
        Some(())
    })
    .flatten();
    if ok.is_some() {
        load(Load::Page(1));
    }
}

/// ‹ / ›：从前 / 后一页起重取。
fn step_page(delta: i64) {
    let target = with_state(|s| {
        let total = s.total_pages?;
        let page = shown_page(s) + delta;
        (1..=total).contains(&page).then_some(page)
    })
    .flatten();
    if let Some(p) = target {
        load(Load::Page(p));
    }
}

fn open_jump() {
    with_state(|s| {
        if s.total_pages.is_none() {
            return;
        }
        s.jump_text = shown_page(s).to_string();
        s.jump_shown = true;
        publish(s);
    });
}

fn close_jump() {
    with_state(|s| {
        s.jump_shown = false;
        publish(s);
    });
}

/// 「跳至」确认：页数夹到 1–总页数（基线 `clamp(1, totalPage)`）。
fn jump_accept() {
    let target = with_state(|s| {
        s.jump_shown = false;
        publish(s);
        let total = s.total_pages?;
        Some(
            s.jump_text
                .trim()
                .parse::<i64>()
                .map(|p| p.clamp(1, total.max(1))),
        )
    })
    .flatten();
    match target {
        Some(Ok(p)) => load(Load::Page(p)),
        Some(Err(_)) => toast("请输入页数"),
        None => {}
    }
}

/// 点开第 `i` 张（基线 `pushVideoH`）：课堂进课堂页（#919）；番剧进番剧页。
fn clicked(i: i32) {
    let Some(v) = with_state(|s| s.items.get(usize::try_from(i).ok()?).cloned()).flatten() else {
        return;
    };
    // 基线 `pushVideoH`：课堂 `viewPugv(seasonId:)`（#919）。
    if v.badge == Some(SpaceWebBadge::Lesson) {
        crate::nav::open_pugv(v.season_id, None, None, None);
        return;
    }
    // 基线 `pushVideoH`：有 `redirect_url` 先按它试番剧页（#904），认不出照常
    // 进详情页。
    if let Some(url) = v.redirect_url.as_deref().filter(|u| !u.is_empty())
        && crate::nav::open_pgc_uri(url, None)
    {
        return;
    }
    match v.bvid.as_deref() {
        Some(bvid) if !bvid.is_empty() => crate::nav::open_video(bvid),
        _ => {}
    }
}

// ------------------------------------------------------------------ 调试

/// `KK_NAV` 的 `space-web…`（`rest` 是去掉 `space-web` 之后的部分）。打开的是
/// 当前空间页那个人的。
pub fn debug_run(rest: &str) -> bool {
    let (mid, name) = crate::space::snapshot()
        .map(|s| (s.mid, s.name.unwrap_or_default()))
        .unwrap_or_default();
    let name = name.as_str();
    let num = |p: &str| rest.strip_prefix(p).and_then(|n| n.parse::<i64>().ok());
    if rest.is_empty() {
        crate::space_action::open_web_archive();
    } else if let Some(id) = num("-season=") {
        open(mid, name, Mode::Season(SpaceSeasonWebKind::Season, id));
    } else if let Some(id) = num("-series=") {
        open(mid, name, Mode::Season(SpaceSeasonWebKind::Series, id));
    } else if let Some(n) = num("-order=") {
        choose_order(i32::try_from(n).unwrap_or(-1));
    } else if let Some(n) = num("-tag=") {
        choose_tag(i32::try_from(n).unwrap_or(-1));
    } else if let Some(n) = num("-jump=") {
        with_state(|s| s.jump_text = n.to_string());
        jump_accept();
    } else if let Some(n) = num("-open=") {
        clicked(i32::try_from(n).unwrap_or(-1));
    } else {
        match rest {
            "-jump-menu" => open_jump(),
            "-order-menu" => {
                if let Some(app) = with_state(|s| s.window.upgrade()).flatten() {
                    app.invoke_show_space_web_order_menu();
                }
            }
            "-next" => step_page(1),
            "-prev" => step_page(-1),
            "-more" => load(Load::Next),
            _ => return false,
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_text_follows_the_baseline() {
        let t = SpaceArchiveTag {
            tid: Some(0),
            count: Some(12),
            name: Some("全部类型".to_owned()),
            special_type: None,
        };
        assert_eq!(tag_text(&t), "全部类型 12");
        let t = SpaceArchiveTag {
            count: None,
            name: Some("充电专属".to_owned()),
            ..t
        };
        assert_eq!(tag_text(&t), "充电专属 null");
    }

    #[test]
    fn card_shows_progress_in_duration() {
        let v = SpaceWebVideo {
            title: Some("t".to_owned()),
            duration: Some(120),
            progress: Some(-1),
            badge: Some(SpaceWebBadge::Charging),
            ..SpaceWebVideo::default()
        };
        let c = card(&v, 0, 0);
        assert_eq!(c.duration.as_str(), "已看完");
        assert_eq!(c.badge.as_str(), "充电专属");
        let v = SpaceWebVideo {
            progress: Some(30),
            ..v
        };
        assert_eq!(card(&v, 0, 0).duration.as_str(), "00:30/02:00");
        let v = SpaceWebVideo {
            progress: None,
            ..v
        };
        assert_eq!(card(&v, 0, 0).duration.as_str(), "02:00");
    }
}
