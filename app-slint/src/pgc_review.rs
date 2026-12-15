//! 番剧点评页（#658，EPIC #357 模块 11）：短评 / 长评两个标签、排序、分页，
//! 短评的点赞 / 点踩 / 编辑 / 删除 / 举报，写短评面板与写长评入口。
//!
//! 对应基线 `v0.1.0:lib/pages/pgc_review/*`（`PgcReviewPage`、`PgcReviewChildPage`、
//! `PgcReviewController`、`PgcReviewPostPanel`）。规则都在 Rust 业务 crate 里，
//! 这里只管什么时候取、怎么摆：
//!
//! - **取数**：`bili_api::pgc::fetch_reviews`（游标分页，主账号；两条路径都不在
//!   接口表里，按基线落到主账号）。首屏失败或为空先自动重试（#376）。
//! - **标签顺序、排序、表头总数、到底**：`bili_core::pgc_review_view`
//!   （`TABS`、`ReviewSort`、`shown_count`、`is_end`）。每个标签各留各的列表、
//!   游标与排序（基线每个标签一个常驻控制器）。
//! - **点赞 / 点踩**：`bili_api::pgc::review_like_request` /
//!   `review_dislike_request`，成功后本地改计数（`after_like` / `after_dislike`，
//!   接口不回传新状态）；失败提示服务端文案。
//! - **长按菜单**（桌面右键）：`pgc_review_view::menu`——自己的短评有「编辑」
//!   「删除」（先确认），一律有「举报」（网页）。
//! - **写短评 / 编辑**：星星位置换算、档位名、分值折算、正文上限都在
//!   `pgc_review_view`；发表 `review_post_request`（不可重发）、修改
//!   `review_modify_request`。成功后关面板、提示，**不刷新列表**（同基线）。
//! - **写长评**：基线进内置网页；Slint 的内置网页随 #661，这里先用系统浏览器
//!   打开同一个地址。举报同样。
//!
//! 与基线不同的地方：
//! - 写操作在发请求前先看有没有登录，没登录提示「账号未登录」（基线只有发表
//!   短评查，点赞 / 点踩 / 删除不查、直接拿服务端的错误提示）；
//! - 游标为空就算到底（基线会从第一页再取一遍，见 `pgc_review_view::is_end`）；
//! - 下拉或 F5 / ⌘R 刷新当前标签；标签切换没有左右滑动；
//! - 举报、写长评用系统浏览器（见上）。
//!
//! 入口：基线在番剧播放页简介详情的「点评」标签；Slint 在番剧详情播放页
//! 简介里的「点评」标签（#903，`pgc_detail::tag_clicked`）。
//!
//! 调试（`KK_NAV`）：`pgc-review=<media_id>[-<名字>]` 打开点评页，
//! `pgc-review-tab=k` 切标签，`pgc-review-sort` 切排序，`pgc-review-like=n`、
//! `pgc-review-dislike=n` 点第 n 条的赞 / 踩，`pgc-review-menu=n` 打开第 n 条的
//! 菜单，`pgc-review-write` 打开写短评面板，`pgc-review-score=k` 点第 k 颗星，
//! `pgc-review-text=字` 填正文，`pgc-review-send` 发出。

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::{RequestContext, TransportConfig};
use bili_api::pgc::path;
use bili_api::request::PreparedWrite;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::image_url;
use bili_core::pgc_review_view::{self as view, MenuItem, ReviewKind, ReviewSort, TABS};
use bili_domain::article::ArticleKind;
use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::pgc::{PgcReviewItem, PgcReviewPage};
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::Covers;
use crate::retry::LoadError;
use crate::session::Session;
use crate::slots::SlotList;
use crate::{AppWindow, FeedPhase, FooterPhase, PgcReview, PgcReviewRow};

/// 页号（`app.slint` 的 `page`）。
pub const PAGE: i32 = 116;

/// 头像的缩略图质量。
const QUALITY: u32 = image_url::DEFAULT_QUALITY;

/// 没量过的一条先按多高占位，逻辑像素（头像行、星星、两三行正文、赞踩）。
const ROW_ESTIMATE: f32 = 170.0;

/// 可见区上下各多摆多远，逻辑像素：约两条，滚进来之前先量好高度。
const ROW_OVERSCAN: f32 = 300.0;

#[derive(Default, Clone)]
enum Phase {
    #[default]
    Loading,
    Ready,
    Error(String),
}

/// 一个标签的列表（基线一个 `PgcReviewController`）。
struct TabList {
    kind: ReviewKind,
    sort: ReviewSort,
    items: Vec<PgcReviewItem>,
    /// 下一页的游标；首屏不带。
    next: Option<String>,
    /// 表头的总数（已按 `shown_count` 过滤）。
    count: Option<i64>,
    end: bool,
    loading: bool,
    started: bool,
    generation: u64,
    phase: Phase,
    footer: FooterPhase,
    footer_error: String,
}

impl TabList {
    fn new(kind: ReviewKind) -> Self {
        Self {
            kind,
            sort: ReviewSort::default(),
            items: Vec::new(),
            next: None,
            count: None,
            end: false,
            loading: false,
            started: false,
            generation: 0,
            phase: Phase::Loading,
            footer: FooterPhase::Idle,
            footer_error: String::new(),
        }
    }

    /// 清空、从头取（基线 `onReload` / `onRefresh`）；排序保留。
    fn reset(&mut self) {
        let (kind, sort, generation) = (self.kind, self.sort, self.generation + 1);
        *self = Self::new(kind);
        self.sort = sort;
        self.generation = generation;
    }
}

/// 写短评面板的状态。
#[derive(Default)]
struct Post {
    /// 编辑哪一条；`None` 是新写一条。
    review_id: Option<i64>,
    stars: i64,
    /// 点过星星（基线 `_enablePost`）。
    scored: bool,
    sending: bool,
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    /// 当前番剧的 `media_id`；0 = 还没打开过。
    media_id: i64,
    /// 番剧名（写短评面板的标题）。
    name: String,
    /// 换番剧时作废在途的请求。
    generation: u64,
    tabs: Vec<TabList>,
    current: usize,
    rows: Rc<SlotList<PgcReviewRow>>,
    scroll_token: i32,
    /// 长按菜单针对的（标签，review_id）。
    menu: Option<(usize, i64)>,
    /// 正在点赞 / 点踩 / 删除的 review_id（防连点重复发）。
    acting: HashSet<i64>,
    post: Post,
    /// 正在取的头像地址。
    faces: HashSet<String>,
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

fn window() -> Option<AppWindow> {
    with_state(|s| s.window.upgrade()).flatten()
}

fn toast(text: &str) {
    if let Some(app) = window() {
        crate::toast::show(&app, text, false);
    }
}

/// 基线两处（申诉、写长评）都是 `Get.toNamed('/webview')`。
fn open_browser(url: &str) {
    crate::link::webview(url);
}

pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    // 只摆可见区附近的几条（#938）。只有一种条目：标题、赞踩数是可选部分。
    let weak = app.as_weak();
    let rows = Rc::new(SlotList::new(
        virtual_list::Config::measured(ROW_ESTIMATE, ROW_OVERSCAN),
        1,
        |_| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<PgcReview>().set_slot_extent(extent);
            }
        },
    ));
    let ui = app.global::<PgcReview>();
    ui.set_rows(rows.source());
    ui.set_slots(rows.rows(0));
    ui.set_spots(rows.spots(0));
    // 这两个不经 `with_state`：界面建槽位的途中就会调到，不能要求 STATE 没被借着。
    let list = rows.clone();
    ui.on_arrange(move |view, fresh| list.arrange(&view, fresh));
    let list = rows.clone();
    ui.on_sized(move |sized, fresh| list.sized(&sized, fresh));
    ui.set_tabs(ModelRc::new(VecModel::from(
        TABS.iter()
            .map(|k| SharedString::from(k.label()))
            .collect::<Vec<_>>(),
    )));
    ui.on_select_tab(select_tab);
    ui.on_toggle_sort(toggle_sort);
    ui.on_open(open_row);
    ui.on_space(space);
    ui.on_like(|n| act(n, Act::Like));
    ui.on_dislike(|n| act(n, Act::Dislike));
    ui.on_menu(menu);
    ui.on_menu_pick(menu_pick);
    ui.on_confirm_delete(delete);
    ui.on_write_short(|| write_short(None));
    ui.on_write_long(write_long);
    ui.on_post_score(|x, w| post_score(f64::from(x), f64::from(w)));
    ui.on_post_edited(|t| post_edited(t.as_str()));
    ui.on_post_send(post_send);
    ui.on_more(more);
    ui.on_retry(retry);
    ui.on_refresh(refresh);
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        media_id: 0,
        name: String::new(),
        generation: 0,
        tabs: TABS.iter().map(|k| TabList::new(*k)).collect(),
        current: 0,
        rows,
        scroll_token: 0,
        menu: None,
        acting: HashSet::new(),
        post: Post::default(),
        faces: HashSet::new(),
    }));
}

// ─────────────────────────── 打开与返回 ───────────────────────────

/// 打开番剧 `media_id` 的点评页（基线简介详情里的「点评」标签）。`name` 是番剧名。
pub fn open(media_id: i64, name: &str) {
    if media_id <= 0 {
        return;
    }
    crate::nav::open_page(PAGE);
    let same = with_state(|s| s.media_id == media_id).unwrap_or(false);
    if same {
        return;
    }
    with_state(|s| {
        s.media_id = media_id;
        s.name = name.to_owned();
        s.generation += 1;
        s.tabs = TABS.iter().map(|k| TabList::new(*k)).collect();
        s.current = 0;
        s.menu = None;
        s.acting.clear();
        s.post = Post::default();
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<PgcReview>();
            ui.set_name(name.into());
            close_layers(&ui);
        }
        publish(s, true);
    });
    load(0, true);
}

fn close_layers(ui: &PgcReview) {
    ui.set_menu_open(false);
    ui.set_confirm_open(false);
    ui.set_write_open(false);
    ui.set_post_open(false);
}

/// 叠在页面上的框先关（返回键）：确认框、菜单、写短评面板、「写短评 / 写长评」。
pub fn close_top() -> bool {
    let Some(app) = window() else {
        return false;
    };
    let ui = app.global::<PgcReview>();
    if ui.get_confirm_open() {
        ui.set_confirm_open(false);
    } else if ui.get_menu_open() {
        ui.set_menu_open(false);
    } else if ui.get_post_open() {
        ui.set_post_open(false);
    } else if ui.get_write_open() {
        ui.set_write_open(false);
    } else {
        return false;
    }
    true
}

// ─────────────────────────── 标签、排序与列表 ───────────────────────────

/// 点了第 `k` 个标签。已经在这一栏就回顶，否则切过去，没取过的先取。
fn select_tab(k: i32) {
    let Ok(k) = usize::try_from(k) else { return };
    let start = with_state(|s| {
        if k >= s.tabs.len() {
            return false;
        }
        let same = s.current == k;
        s.current = k;
        publish(s, true);
        !same && !s.tabs[k].started
    })
    .unwrap_or(false);
    if start {
        load(k, true);
    }
}

/// 排序按钮（基线 `queryBySort`）：正在取就不理，否则切换并清空重取。
fn toggle_sort() {
    let k = with_state(|s| {
        let tab = s.tabs.get_mut(s.current)?;
        if tab.loading {
            return None;
        }
        tab.sort = tab.sort.toggled();
        tab.reset();
        let k = s.current;
        publish(s, true);
        Some(k)
    })
    .flatten();
    if let Some(k) = k {
        load(k, true);
    }
}

/// 第 `n` 条（当前标签）。
fn item(s: &State, n: i32) -> Option<&PgcReviewItem> {
    s.tabs.get(s.current)?.items.get(usize::try_from(n).ok()?)
}

/// 点了第 `n` 条：长评进专栏（基线 `ArticlePage.toArticlePage(type: read)`），
/// 短评不响应。
fn open_row(n: i32) {
    let id = with_state(|s| {
        let tab = s.tabs.get(s.current)?;
        if tab.kind != ReviewKind::Long {
            return None;
        }
        item(s, n)?.article_id
    })
    .flatten();
    if let Some(id) = id {
        crate::article::open(ArticleKind::Read, &id.to_string());
    }
}

/// 点了第 `n` 条的头像或昵称：进作者空间。
fn space(n: i32) {
    let mid = with_state(|s| item(s, n)?.author.as_ref()?.mid).flatten();
    if let Some(mid) = mid.filter(|m| *m > 0) {
        crate::nav::open_space(mid);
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
        if first {
            tab.reset();
        } else {
            tab.footer = FooterPhase::Idle;
        }
        Some((s.current, first))
    })
    .flatten() else {
        return;
    };
    if first {
        with_state(|s| publish(s, false));
    }
    load(k, first);
}

/// F5 / ⌘R（基线下拉刷新）：当前标签从第一页重取。
fn refresh() {
    let k = with_state(|s| {
        if s.media_id <= 0 {
            return None;
        }
        let k = s.current;
        s.tabs.get_mut(k)?.reset();
        publish(s, true);
        Some(k)
    })
    .flatten();
    if let Some(k) = k {
        load(k, true);
    }
}

/// 取第 `k` 个标签的一页。`first`：首屏（打开、换排序、刷新、首屏重试）。
fn load(k: usize, first: bool) {
    let job = with_state(|s| {
        let tab = s.tabs.get_mut(k)?;
        if s.media_id <= 0 || tab.loading || (!first && (tab.end || tab.items.is_empty())) {
            return None;
        }
        tab.loading = true;
        tab.started = true;
        if !first {
            tab.footer = FooterPhase::Loading;
        }
        let job = (
            s.media_id,
            tab.kind,
            tab.sort,
            if first { None } else { tab.next.clone() },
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
    let Some((media_id, kind, sort, cursor, generation, tab_generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let (sess, cursor) = (&session, &cursor);
        let result = crate::retry::auto_retry(
            "番剧点评",
            first,
            |p: &PgcReviewPage| p.list.is_empty(),
            || async move {
                let anon = sess.get().await;
                let api = if kind.is_long() {
                    path::REVIEW_LONG
                } else {
                    path::REVIEW_SHORT
                };
                let ctx = sess.context(&anon, api);
                let transport = ReqwestTransport::new(TransportConfig::default());
                bili_api::pgc::fetch_reviews(
                    &transport,
                    &ctx,
                    kind.is_long(),
                    media_id,
                    sort.value(),
                    cursor.as_deref(),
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
    result: Result<PgcReviewPage, LoadError>,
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
        let page = match result {
            Ok(p) => p,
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
        let page_len = page.list.len();
        if first {
            tab.items = page.list;
        } else {
            tab.items.extend(page.list);
        }
        tab.count = view::shown_count(tab.kind, tab.sort, page.count);
        tab.end = view::is_end(page_len, tab.items.len(), tab.count, page.next.as_deref());
        tab.next = page.next;
        tab.phase = Phase::Ready;
        tab.footer = if tab.end {
            FooterPhase::End
        } else {
            FooterPhase::Idle
        };
        if s.current == k {
            publish(s, false);
        }
    });
}

fn thumb(url: &str) -> String {
    image_url::thumbnail(url, QUALITY)
}

fn row_of(s: &State, it: &PgcReviewItem) -> PgcReviewRow {
    let author = it.author.as_ref();
    let face_url = author
        .and_then(|a| a.avatar.as_deref())
        .filter(|u| !u.is_empty())
        .map(thumb)
        .unwrap_or_default();
    let stat = it.stat.as_ref();
    PgcReviewRow {
        face: s
            .covers
            .cached(&face_url)
            .filter(|_| !face_url.is_empty())
            .map(Image::from_rgba8)
            .unwrap_or_default(),
        face_url: face_url.into(),
        name: author
            .and_then(|a| a.uname.clone())
            .unwrap_or_default()
            .into(),
        vip: author.is_some_and(view::vip_name),
        level: author
            .and_then(|a| a.level)
            .and_then(|l| i32::try_from(l).ok())
            .unwrap_or(0),
        time: it.push_time_str.clone().unwrap_or_default().into(),
        stars: i32::try_from(view::stars(it.score)).unwrap_or(0),
        title: it.title.clone().unwrap_or_default().into(),
        content: it.content.clone().unwrap_or_default().into(),
        liked: view::liked(stat),
        disliked: view::disliked(stat),
        likes: view::likes_label(stat).into(),
    }
}

/// 把当前标签摆出来。`scroll`：回顶（换番剧、换标签、清空重取）。
fn publish(s: &mut State, scroll: bool) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<PgcReview>();
    let Some(tab) = s.tabs.get(s.current) else {
        return;
    };
    ui.set_current_tab(i32::try_from(s.current).unwrap_or(0));
    ui.set_long(tab.kind == ReviewKind::Long);
    ui.set_count_label(view::count_label(tab.count).into());
    ui.set_sort_label(tab.sort.label().into());
    let rows: Vec<PgcReviewRow> = tab.items.iter().map(|it| row_of(s, it)).collect();
    let missing: Vec<String> = rows
        .iter()
        .filter(|r| r.face.size().width == 0 && !r.face_url.is_empty())
        .map(|r| r.face_url.to_string())
        .filter(|u| !s.faces.contains(u))
        .collect();
    if scroll || rows.len() < s.rows.row_count() {
        s.rows.set_vec(rows);
    } else {
        sync_rows(&s.rows, rows);
    }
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
    for url in missing {
        // 同一个人的几条点评共用一张头像：只取一次。
        if !s.faces.insert(url.clone()) {
            continue;
        }
        let covers = s.covers.clone();
        s.rt.spawn(async move {
            let px = covers.load(&url).await;
            let _ = slint::invoke_from_event_loop(move || {
                with_state(|s| {
                    s.faces.remove(&url);
                    let Some(px) = px else { return };
                    let img = Image::from_rgba8(px);
                    for i in 0..s.rows.row_count() {
                        if let Some(mut row) = s.rows.row_data(i)
                            && row.face_url.as_str() == url
                        {
                            row.face = img.clone();
                            s.rows.set_row_data(i, row);
                        }
                    }
                });
            });
        });
    }
}

/// 翻页、出错后重摆当前标签：前面那些行多半没变，只改真变了的、接上新的。整个换掉
/// 的话槽位和量过的高度全丢，看着的内容会跳（#938）。
fn sync_rows(model: &SlotList<PgcReviewRow>, rows: Vec<PgcReviewRow>) {
    let old = model.row_count();
    let mut tail = Vec::new();
    for (i, mut row) in rows.into_iter().enumerate() {
        let Some(prev) = (i < old).then(|| model.row_data(i)).flatten() else {
            tail.push(row);
            continue;
        };
        // 头像是取回来后填进行里的，重建的行里可能还没有：沿用。
        if row.face_url == prev.face_url && prev.face.size().width > 0 {
            row.face = prev.face.clone();
        }
        if row != prev {
            model.set_row_data(i, row);
        }
    }
    model.extend(tail);
}

/// 列表里 review_id 那一条变了：当前标签就是它所在的标签时，原地改那一行。
fn refresh_row(s: &State, k: usize, review_id: i64) {
    if s.current != k {
        return;
    }
    let Some(tab) = s.tabs.get(k) else { return };
    if let Some(i) = tab
        .items
        .iter()
        .position(|it| it.review_id == Some(review_id))
    {
        let row = row_of(s, &tab.items[i]);
        if i < s.rows.row_count() {
            s.rows.set_row_data(i, row);
        }
    }
}

// ─────────────────────────── 写操作 ───────────────────────────

/// 主账号的写请求上下文；未登录为 `Err`。
fn write_context(session: &Session, api: &str) -> Result<RequestContext, DomainError> {
    session
        .account_for(api)
        .as_ref()
        .and_then(bili_api::account_request::web_context)
        .ok_or_else(|| DomainError::new(ErrorKind::Auth, "账号未登录"))
}

async fn send(session: &Session, prepared: PreparedWrite) -> Result<(), DomainError> {
    let ctx = write_context(session, prepared.path)?;
    let transport = ReqwestTransport::new(TransportConfig::default());
    bili_api::pgc::send_review_write(&transport, &ctx, &prepared).await
}

fn error_text(e: &DomainError) -> String {
    let d = e.detail();
    if d.is_empty() {
        "操作失败".to_owned()
    } else {
        d.to_owned()
    }
}

#[derive(Debug, Clone, Copy)]
enum Act {
    Like,
    Dislike,
}

/// 点了第 `n` 条的赞 / 踩（只有短评；基线 `onLike` / `onDislike`）。
fn act(n: i32, what: Act) {
    let job = with_state(|s| {
        let k = s.current;
        if s.tabs.get(k)?.kind != ReviewKind::Short {
            return None;
        }
        let review_id = item(s, n)?.review_id?;
        if !s.acting.insert(review_id) {
            return None;
        }
        let prepared = match what {
            Act::Like => bili_api::pgc::review_like_request(s.media_id, review_id),
            Act::Dislike => bili_api::pgc::review_dislike_request(s.media_id, review_id),
        };
        Some((
            k,
            review_id,
            s.generation,
            prepared,
            s.rt.clone(),
            s.session.clone(),
        ))
    })
    .flatten();
    let Some((k, review_id, generation, prepared, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let result = send(&session, prepared).await;
        let _ = slint::invoke_from_event_loop(move || {
            acted(k, review_id, generation, what, result);
        });
    });
}

fn acted(k: usize, review_id: i64, generation: u64, what: Act, result: Result<(), DomainError>) {
    let err = with_state(|s| {
        s.acting.remove(&review_id);
        if let Err(e) = result {
            return Some(error_text(&e));
        }
        if s.generation != generation {
            return None;
        }
        let it = s
            .tabs
            .get_mut(k)?
            .items
            .iter_mut()
            .find(|it| it.review_id == Some(review_id))?;
        it.stat = Some(match what {
            Act::Like => view::after_like(it.stat.as_ref()),
            Act::Dislike => view::after_dislike(it.stat.as_ref()),
        });
        refresh_row(s, k, review_id);
        None
    })
    .flatten();
    if let Some(e) = err {
        toast(&e);
    }
}

/// 长按（桌面右键）第 `n` 条：短评出菜单（基线 `showMore`）。
fn menu(n: i32) {
    with_state(|s| {
        let k = s.current;
        let kind = s.tabs.get(k)?.kind;
        let it = item(s, n)?;
        let review_id = it.review_id?;
        let me = s.session.main_account().and_then(|a| a.mid());
        let items = view::menu(kind, it.author.as_ref().and_then(|a| a.mid), me);
        if items.is_empty() {
            return None;
        }
        s.menu = Some((k, review_id));
        let app = s.window.upgrade()?;
        let ui = app.global::<PgcReview>();
        ui.set_menu_own(items.contains(&MenuItem::Edit));
        ui.set_menu_open(true);
        Some(())
    });
}

/// 菜单里点了一项：0 编辑、1 删除、2 举报。
fn menu_pick(k: i32) {
    let Some((tab, review_id, media_id)) =
        with_state(|s| s.menu.map(|(t, r)| (t, r, s.media_id))).flatten()
    else {
        return;
    };
    if let Some(app) = window() {
        app.global::<PgcReview>().set_menu_open(false);
    }
    match k {
        0 => write_short(Some((tab, review_id))),
        1 => {
            if let Some(app) = window() {
                app.global::<PgcReview>().set_confirm_open(true);
            }
        }
        2 => open_browser(&view::report_url(review_id, media_id)),
        _ => {}
    }
}

/// 确认删除（基线「删除短评，同时删除评分？」→ `onDel`）。
fn delete() {
    if let Some(app) = window() {
        app.global::<PgcReview>().set_confirm_open(false);
    }
    let job = with_state(|s| {
        let (k, review_id) = s.menu?;
        if !s.acting.insert(review_id) {
            return None;
        }
        Some((
            k,
            review_id,
            s.generation,
            bili_api::pgc::review_del_request(s.media_id, review_id),
            s.rt.clone(),
            s.session.clone(),
        ))
    })
    .flatten();
    let Some((k, review_id, generation, prepared, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let result = send(&session, prepared).await;
        let _ = slint::invoke_from_event_loop(move || {
            deleted(k, review_id, generation, result);
        });
    });
}

fn deleted(k: usize, review_id: i64, generation: u64, result: Result<(), DomainError>) {
    let msg = with_state(|s| {
        s.acting.remove(&review_id);
        if let Err(e) = result {
            return error_text(&e);
        }
        if s.generation == generation
            && let Some(tab) = s.tabs.get_mut(k)
            && let Some(i) = tab
                .items
                .iter()
                .position(|it| it.review_id == Some(review_id))
        {
            tab.items.remove(i);
            if s.current == k && i < s.rows.row_count() {
                s.rows.remove(i);
            }
        }
        "删除成功".to_owned()
    });
    if let Some(m) = msg {
        toast(&m);
    }
}

// ─────────────────────────── 写短评面板 ───────────────────────────

/// 打开写短评面板。`edit`：编辑（标签，review_id）那一条，带上原来的评分与正文。
fn write_short(edit: Option<(usize, i64)>) {
    with_state(|s| {
        if s.media_id <= 0 {
            return None;
        }
        let (stars, content) = match edit {
            Some((k, review_id)) => {
                let it = s
                    .tabs
                    .get(k)?
                    .items
                    .iter()
                    .find(|it| it.review_id == Some(review_id))?;
                (
                    view::stars(it.score),
                    view::clamp_content(it.content.as_deref().unwrap_or_default()),
                )
            }
            None => (0, String::new()),
        };
        s.post = Post {
            review_id: edit.map(|(_, r)| r),
            stars,
            scored: false,
            sending: false,
        };
        let app = s.window.upgrade()?;
        let ui = app.global::<PgcReview>();
        ui.set_write_open(false);
        ui.set_post_modify(edit.is_some());
        ui.set_post_text(content.as_str().into());
        ui.set_post_counter(view::content_counter(&content).into());
        ui.set_post_share(false);
        publish_post(s, &ui);
        ui.set_post_open(true);
        Some(())
    });
}

/// 写长评（基线进内置网页；内置网页随 #661，先用系统浏览器）。
fn write_long() {
    let Some(app) = window() else { return };
    app.global::<PgcReview>().set_write_open(false);
    let media_id = with_state(|s| s.media_id).unwrap_or(0);
    if media_id <= 0 {
        return;
    }
    let dark = app.global::<crate::Theme>().get_dark();
    open_browser(&view::long_review_url(media_id, dark));
}

fn publish_post(s: &State, ui: &PgcReview) {
    let p = &s.post;
    ui.set_post_stars(i32::try_from(p.stars).unwrap_or(0));
    ui.set_post_label(view::score_label(p.stars).into());
    ui.set_post_enabled(!p.sending && view::can_post(p.review_id.is_some(), p.scored));
    ui.set_post_sending(p.sending);
}

/// 点 / 拖星星（基线 `_onScore`）：`x` 是在那一排里的横向位置，`w` 是一颗星宽。
fn post_score(x: f64, w: f64) {
    with_state(|s| {
        s.post.stars = view::score_at(x, w);
        s.post.scored = true;
        if let Some(app) = s.window.upgrade() {
            publish_post(s, &app.global::<PgcReview>());
        }
    });
}

/// 正文改了：超长截掉、更新计数。
fn post_edited(text: &str) {
    let Some(app) = window() else { return };
    let ui = app.global::<PgcReview>();
    let clamped = view::clamp_content(text);
    if clamped != text {
        ui.set_post_text(clamped.as_str().into());
    }
    ui.set_post_counter(view::content_counter(&clamped).into());
}

/// 发布 / 编辑（基线 `_onPost`）。
fn post_send() {
    let Some(app) = window() else { return };
    let ui = app.global::<PgcReview>();
    let content = view::clamp_content(ui.get_post_text().as_str());
    let share = ui.get_post_share();
    let job = with_state(|s| {
        let p = &s.post;
        if p.sending || !view::can_post(p.review_id.is_some(), p.scored) {
            return None;
        }
        // 新写一条要先登录（基线 `Accounts.main.isLogin`）；编辑只能从自己的
        // 短评进来，登录与否在发请求时再看。
        if p.review_id.is_none() && s.session.main_account().is_none() {
            return Some(Err(()));
        }
        let score = view::post_score(p.stars);
        let prepared = match p.review_id {
            Some(id) => bili_api::pgc::review_modify_request(s.media_id, id, score, &content),
            None => bili_api::pgc::review_post_request(s.media_id, score, &content, share),
        };
        s.post.sending = true;
        publish_post(s, &ui);
        Some(Ok((
            s.post.review_id.is_some(),
            prepared,
            s.rt.clone(),
            s.session.clone(),
        )))
    })
    .flatten();
    let Some(job) = job else { return };
    let Ok((modify, prepared, rt, session)) = job else {
        toast("账号未登录");
        return;
    };
    rt.spawn(async move {
        let result = send(&session, prepared).await;
        let _ = slint::invoke_from_event_loop(move || posted(modify, result));
    });
}

fn posted(modify: bool, result: Result<(), DomainError>) {
    let msg = with_state(|s| {
        s.post.sending = false;
        let app = s.window.upgrade()?;
        let ui = app.global::<PgcReview>();
        publish_post(s, &ui);
        Some(match result {
            Ok(()) => {
                ui.set_post_open(false);
                (if modify {
                    "编辑成功"
                } else {
                    "点评成功"
                })
                .to_owned()
            }
            Err(e) => error_text(&e),
        })
    })
    .flatten();
    if let Some(m) = msg {
        toast(&m);
    }
}

/// `KK_NAV` 的 `pgc-review…`（`rest` 是去掉 `pgc-review` 之后的部分）。
pub fn debug_run(rest: &str) -> bool {
    let num = |p: &str| {
        rest.strip_prefix(p)
            .and_then(|n| n.trim().parse::<i32>().ok())
    };
    if let Some(arg) = rest.strip_prefix('=') {
        let (id, name) = arg.split_once('-').unwrap_or((arg, ""));
        if let Ok(id) = id.trim().parse() {
            open(id, name);
        }
    } else if let Some(k) = num("-tab=") {
        select_tab(k);
    } else if rest == "-sort" {
        toggle_sort();
    } else if let Some(n) = num("-like=") {
        act(n, Act::Like);
    } else if let Some(n) = num("-dislike=") {
        act(n, Act::Dislike);
    } else if let Some(n) = num("-menu=") {
        menu(n);
    } else if rest == "-write" {
        write_short(None);
    } else if let Some(k) = num("-score=") {
        post_score((f64::from(k) - 0.5) * view::STAR_WIDTH, view::STAR_WIDTH);
    } else if let Some(t) = rest.strip_prefix("-text=") {
        if let Some(app) = window() {
            app.global::<PgcReview>().set_post_text(t.into());
        }
        post_edited(t);
    } else if rest == "-send" {
        post_send();
    } else {
        return false;
    }
    true
}
