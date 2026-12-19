//! 评论区（#382，EPIC #349 模块 3）：视频详情页与动态详情页（#494）共用。
//!
//! 按（`oid`，评论区类型）打开（[`Target`]）：视频是（aid，1），动态的评论区由
//! `bili_domain::dyn_card::reply_target` 判。界面状态在 `ReplyFeed` 这一个
//! global 里，同一时间只摆一个评论区；从动态详情返回视频页（或反过来）时
//! 换了评论区，就清空重取。
//!
//! 规则都在 Rust 业务 crate 里，这里只是宿主的活：何时发请求、结果怎么摆。
//!
//! - 取数：`bili_api::grpc_reply::fetch_main_list` / `fetch_detail_list`
//!   （App gRPC；过滤、UP 置顶合并、整页被滤空时自动翻页都在里面）
//! - 过滤规则：`bili_domain::reply_filter`，黑名单取本地屏蔽集合（#431），其余
//!   取评论设置（#621，`Settings::reply_filter`，每次取数现读）
//! - 评论设置（#621）：根评论 / 楼中楼的默认排序（`replySortType` /
//!   `reply2SortType`）、正文折叠行数（`replyLengthLimit`，点「查看更多」展开）、
//!   评论区搜索关键词（`enableWordRe`）在换评论区 / 开一楼时读，同基线（控制器
//!   建出来时读）
//! - 正文分词：`bili_domain::reply_richtext::segment`
//! - 时间与计数：`bili_core::display_format`
//!
//! 正文按领域分词生成纯文本片段，交给 `reply_text` 测量、排版与命中（#384）。
//! `kk:N` 只标识 [`State::links`] 的下标，视频、搜索词、跳转秒数留在 Rust。
//!
//! 表情（#385）是正文里的一个表情片段，由 `reply_text` 行内排版；配图是缩略图
//! 九宫格。两者都走 `covers.rs` 的图片缓存，图回来后按地址填进所有用到它的行
//! （[`paint_url`]），只换图、不重排。
//!
//! 写操作（#386）在 `reply_write.rs`：它经下面「写操作的接口」一节改这里的
//! 实体与行，规则在 `bili_domain::reply_action`。
//!
//! 楼中楼的线程化视图（#1004）：点「树形」时拉不拉全楼、问不问、两轮隔多久在
//! `bili_domain::reply_thread`，树的折叠态与可见投影在 `reply_tree.rs`。树摆
//! 出来时 `thread_items` 装的是树的可见行，写操作接口里楼中楼（`list` 1）的
//! 行号也就是可见行号，由下面几个接口换算回实体。
//!
//! 线程模型同 `detail.rs`：状态只在 UI 线程上动，跨线程只传 `Send` 的数据。

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use bili_api::grpc_reply::{self, ReplyMode};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::{display_format, image_url};
use bili_domain::reply_filter::ReplyFilter;
use bili_domain::reply_grpc::{
    ReplyDetailPage, ReplyEntity, ReplyFlatPage, ReplyFoldCard, ReplyMainPage,
};
use bili_domain::reply_jump::{self, ReplyJump};
use bili_domain::reply_richtext::{
    self, ReplyRichTextInput, ReplyRichTextSettings, ReplySegment, ReplySegmentKind, ReplyTapAction,
};
use bili_domain::reply_thread::{
    self, ReplyRowReason, ThreadFetchState, ThreadRound, ThreadToggle,
};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::{Covers, Pixels};
use crate::reply_text::{self, Span};
use crate::reply_tree::{Removal, Tree};
use crate::session::Session;
use crate::slots::SlotList;
use crate::{AppWindow, FeedPhase, FooterPhase, ReplyFeed, ReplyPicture, ReplyPreview, ReplyRow};

/// 视频稿件的评论区类型（基线 `ReplyType.video`）。
pub const KIND_VIDEO: i64 = 1;

/// 一个评论区：评论区 id 与类型（基线 `oid` / `replyType`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Target {
    pub oid: i64,
    pub kind: i64,
}

/// 头像、表情、配图的缩略图质量（同详情页 UP 主头像）。
const FACE_QUALITY: u32 = image_url::DEFAULT_QUALITY;

/// 表情边长的基准：`size` 为 1 时 20 逻辑像素（基线 `emote.size * 20.0`）。
const EMOTE_UNIT: f32 = 20.0;

/// 没量过的评论先按多高占位，逻辑像素（两三行正文的一条大约这么高）。
const ROW_ESTIMATE: f32 = 150.0;

/// 可见区上下各多摆多远，逻辑像素：约两条，滚进来之前先量好高度。
const ROW_OVERSCAN: f32 = 300.0;

/// 正文里一个可点的地方点下去干什么。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Link {
    /// 跳到播放进度（秒）。
    Seek(i64),
    /// 打开视频详情。
    Video(String),
    /// 打开搜索结果。
    Search(String),
    /// 打开 UP 主空间（#459）。
    Space(i64),
    /// 打开图文 / 专栏（#495）。
    Article(bili_domain::article::ArticleKind, String),
    /// 网页链接（购物链接、外链等，#936）：基线 `PageUtils.handleWebview`，
    /// 能认出的站内链接进对应页面，其余按「外部浏览器打开」设置开网页。
    Web(String),
    /// 服务端给的跳转串（#936）：基线 `PiliScheme.routePushFromUrl`。
    Scheme(String),
    /// 目标认不出来（没有 mid 的 @、解析不出 BV 号的稿件链接），先不处理。
    Unsupported(&'static str),
}

/// 一列评论（根评论列表或一楼的楼中楼）的翻页状态。
#[derive(Debug, Default)]
struct Paging {
    next: String,
    end: bool,
    loading: bool,
    /// 已经取回的页数（线程化时估算还剩几页，#1004）。
    pages: i64,
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    /// 当前评论区；`oid == 0` = 还没摆出来。
    target: Target,
    up_mid: i64,
    /// 当前稿件时长（毫秒），决定时间戳能不能点（`ReplyRichTextSettings`）。
    duration_ms: Option<i64>,
    /// 稿件简介（「屏蔽复制简介评论」用，基线 `intro`）；动态、专栏没有。
    intro: Option<String>,
    mode: ReplyMode,
    /// 楼中楼的排序（基线 `reply2SortType`，每开一楼按设置重设）。
    thread_mode: ReplyMode,
    /// 评论区搜索关键词（基线 `enableWordRe`），换评论区时读。
    word_re: bool,
    /// 评论标签第一次显示时才取第一页。
    started: bool,
    generation: u64,
    main: Paging,
    jump: Option<ReplyJump>,
    thread_jump: Option<i64>,
    items: Rc<SlotList<ReplyRow>>,
    /// 与 `items` 一一对应的评论本身（rpid `int` 装不下；写操作要原样的
    /// 实体改计数、重排一行，#386）。
    ents: Vec<ReplyEntity>,
    /// 正在看的那一楼：根评论 rpid。
    thread: Option<i64>,
    thread_generation: u64,
    thread_paging: Paging,
    thread_items: Rc<SlotList<ReplyRow>>,
    /// 与 `thread_items` 一一对应。
    thread_ents: Vec<ReplyEntity>,
    /// 楼中楼顶部的楼主。
    thread_root: Option<ReplyEntity>,
    /// 楼中楼里被过滤规则删掉的那些（线程化时拿来给子树占位，#1004）。
    thread_removed: HashMap<i64, ReplyEntity>,
    /// 楼中楼还没展开的折叠卡。拉全楼时翻到底后要再取一次折叠列表。
    thread_fold: Option<ReplyFoldCard>,
    /// 线程化视图（#1004）。建好后一直留着，直到换楼或刷新。
    tree: Option<Tree>,
    /// 眼下摆的是树（否则是平铺）。
    tree_shown: bool,
    /// 平铺时发了 / 删了回复，树跟它对不上了：切回树时重建。
    tree_dirty: bool,
    /// 正在把整楼拉全。
    tree_fetching: bool,
    links: Vec<Link>,
    /// 正在下载的表情 / 配图地址，同一张只取一次。
    images_loading: HashSet<String>,
    /// 第一页失败时服务端给的业务码（编辑动态时判评论区是否已关，#497）。
    main_error_code: Option<i64>,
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

/// 一列评论的数据与槽位（#935）。只有一种条目：配图与预览是可选部分，不另分池。
fn slot_list(
    app: &AppWindow,
    publish: fn(&ReplyFeed, crate::SlotExtent),
) -> Rc<SlotList<ReplyRow>> {
    let weak = app.as_weak();
    Rc::new(SlotList::new(
        virtual_list::Config::measured(ROW_ESTIMATE, ROW_OVERSCAN),
        1,
        |_| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                publish(&app.global::<ReplyFeed>(), extent);
            }
        },
    ))
}

pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let items = slot_list(app, |ui, extent| ui.set_slot_extent(extent));
    let thread_items = slot_list(app, |ui, extent| ui.set_thread_slot_extent(extent));
    let ui = app.global::<ReplyFeed>();
    ui.set_items(items.source());
    ui.set_slots(items.rows(0));
    ui.set_spots(items.spots(0));
    ui.set_thread_items(thread_items.source());
    ui.set_thread_slots(thread_items.rows(0));
    ui.set_thread_spots(thread_items.spots(0));
    // 这两个不经 `with_state`：界面建槽位的途中就会调到，不能要求 STATE 没被借着。
    let lists = [items.clone(), thread_items.clone()];
    let pick = move |list: i32| lists[usize::from(list == 1)].clone();
    ui.on_arrange({
        let pick = pick.clone();
        move |list, view, fresh| pick(list).arrange(&view, fresh)
    });
    ui.on_sized(move |list, sized, fresh| pick(list).sized(&sized, fresh));
    ui.on_activate(activate);
    ui.on_set_hot(set_hot);
    ui.on_expand(expand);
    ui.on_more(more);
    ui.on_retry(retry);
    ui.on_refresh(refresh);
    ui.on_open_thread(open_thread);
    ui.on_close_thread(close_thread);
    ui.on_thread_more(thread_more);
    ui.on_thread_show_tree(show_tree);
    ui.on_thread_collapse(collapse);
    app.global::<crate::ReplyWrite>()
        .on_thread_fetch_all(start_fetch);
    ui.on_link(|url| link(url.as_str()));
    if std::env::var("KK_DETAIL_TAB").is_ok_and(|v| v == "1") {
        ui.set_active(true);
    }
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        target: Target::default(),
        up_mid: 0,
        duration_ms: None,
        intro: None,
        mode: ReplyMode::Hot,
        thread_mode: ReplyMode::Time,
        word_re: false,
        started: false,
        generation: 0,
        main: Paging::default(),
        jump: None,
        thread_jump: None,
        items,
        ents: Vec::new(),
        thread: None,
        thread_generation: 0,
        main_error_code: None,
        thread_paging: Paging::default(),
        thread_items,
        thread_ents: Vec::new(),
        thread_root: None,
        thread_removed: HashMap::new(),
        thread_fold: None,
        tree: None,
        tree_shown: false,
        tree_dirty: false,
        tree_fetching: false,
        links: Vec::new(),
        images_loading: HashSet::new(),
    }));
}

/// 详情页摆出了一个评论区。同一个再摆一次（刷新、返回）不清空。
///
/// `active`：评论这一栏眼下是不是露着（详情页的评论标签）。`ReplyFeed.active`
/// 两个详情页共用，由这里按调用方的标签重设，免得从另一页带过来。
///
/// `intro`：稿件简介（视频才有），「屏蔽复制简介评论」开着时与它相同的评论滤掉。
pub fn open(
    target: Target,
    up_mid: i64,
    duration_ms: Option<i64>,
    intro: Option<String>,
    count: &str,
    active: bool,
) {
    open_impl(target, up_mid, duration_ms, intro, count, active, None);
}

pub fn open_jump(
    target: Target,
    up_mid: i64,
    duration_ms: Option<i64>,
    intro: Option<String>,
    count: &str,
    jump: ReplyJump,
) {
    open_impl(target, up_mid, duration_ms, intro, count, true, Some(jump));
}

fn open_impl(
    target: Target,
    up_mid: i64,
    duration_ms: Option<i64>,
    intro: Option<String>,
    count: &str,
    active: bool,
    jump: Option<ReplyJump>,
) {
    let active = with_state(|s| {
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<ReplyFeed>();
            ui.set_count(count.into());
            ui.set_active(active);
        }
        if s.target == target && jump.is_none() {
            // 同一个评论区：露出来时还没取过就取（`activate` 同款）。
            if active && !s.started && s.target.oid != 0 {
                s.started = true;
                return true;
            }
            return false;
        }
        s.target = target;
        s.up_mid = up_mid;
        s.duration_ms = duration_ms;
        s.intro = intro;
        s.started = false;
        // 换了评论区：排序回到设置的默认（基线每个评论区一个新控制器）。
        s.mode = sort_mode(crate::store::current_settings().int("replySortType"));
        if let Some(app) = s.window.upgrade() {
            app.global::<ReplyFeed>().set_hot(s.mode == ReplyMode::Hot);
        }
        reset_main(s);
        s.jump = jump;
        // 评论这一栏正露着（从一条视频的评论区点进另一条）：直接取。
        if active {
            s.started = true;
        }
        active
    })
    .unwrap_or(false);
    if active {
        load_main(true);
    }
}

/// 设置里的排序（`ReplySortType` 下标：0 按时间、1 按热度）→ 请求的排序。
/// 只有「按时间」走时间序，其余同基线按热度。
fn sort_mode(index: i64) -> ReplyMode {
    if index == 0 {
        ReplyMode::Time
    } else {
        ReplyMode::Hot
    }
}

/// 没完成的锚点不得移到下一条视频或返回后的旧页面（包括同一 BV 再打开）。
pub fn cancel_jump() {
    with_state(|s| {
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<ReplyFeed>();
            ui.set_jump_pending(false);
            ui.set_thread_jump_pending(false);
        }
        if s.jump.is_some() {
            reset_main(s);
            s.started = false;
        } else if s.thread_jump.is_some() {
            close_thread_in(s);
        }
    });
}

fn reset_main(s: &mut State) {
    s.jump = None;
    let settings = crate::store::current_settings();
    s.word_re = settings.bool("enableWordRe");
    s.generation += 1;
    s.main_error_code = None;
    s.main = Paging::default();
    s.items.clear();
    s.ents.clear();
    s.links.clear();
    close_thread_in(s);
    if let Some(app) = s.window.upgrade() {
        let ui = app.global::<ReplyFeed>();
        ui.set_phase(FeedPhase::Loading);
        ui.set_footer(FooterPhase::Idle);
        ui.set_jump_pending(false);
        ui.set_scroll_token(ui.get_scroll_token().wrapping_add(1));
        let lines = settings.reply_length_limit().unwrap_or(0);
        ui.set_max_lines(i32::try_from(lines).unwrap_or(i32::MAX));
    }
}

/// 根评论列表第 `index` 行点了「查看更多」：这一行不再折叠。
fn expand(index: i32) {
    with_state(|s| {
        let i = usize::try_from(index).ok()?;
        let mut r = s.items.row_data(i)?;
        r.expanded = true;
        s.items.set_row_data(i, r);
        Some(())
    });
}

/// 评论标签显示出来了。
fn activate() {
    let start = with_state(|s| {
        if s.started || s.target.oid == 0 {
            return false;
        }
        s.started = true;
        true
    })
    .unwrap_or(false);
    if start {
        load_main(true);
    }
}

fn set_hot(hot: bool) {
    let mode = if hot { ReplyMode::Hot } else { ReplyMode::Time };
    let changed = with_state(|s| {
        if s.mode == mode {
            return false;
        }
        s.mode = mode;
        reset_main(s);
        s.started = true;
        true
    })
    .unwrap_or(false);
    if changed {
        load_main(true);
    }
}

fn more() {
    load_main(false);
}

/// 评论区还判不出来（动态详情先取一次详情，#494）或没有评论区：清掉旧的，
/// `error` 为空时显示加载中，否则显示这条错误。
pub fn unavailable(error: &str, count: &str) {
    with_state(|s| {
        s.target = Target::default();
        s.started = false;
        reset_main(s);
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<ReplyFeed>();
            ui.set_count(count.into());
            if !error.is_empty() {
                ui.set_error(error.into());
                ui.set_phase(FeedPhase::Error);
            }
        }
    });
}

/// 清空重取当前评论区（动态详情改了互动设置之后，基线 `onReload`）。
/// 当前评论区第一页失败时的业务码（`oid` 不对时为 `None`）。编辑动态时
/// 判评论区是否已关（`bili_domain::dyn_compose::edit_reply_closed`，#497）。
pub fn main_error_code(oid: i64) -> Option<i64> {
    with_state(|s| {
        if s.target.oid == oid {
            s.main_error_code
        } else {
            None
        }
    })
    .flatten()
}

fn refresh() {
    let (thread, tree) = with_state(|s| (s.thread.is_some(), s.tree_shown)).unwrap_or_default();
    if tree {
        // 树是整楼拉全以后建的，刷新等于把这些都扔掉重拉；基线与 PiliPlus
        // `7929ad232` 都是摆着树时不刷新，切回平铺才能刷。
        return;
    }
    if thread {
        load_thread(true);
    } else {
        reload();
    }
}

pub fn reload() {
    let go = with_state(|s| {
        if s.target.oid == 0 {
            return false;
        }
        reset_main(s);
        s.started = true;
        true
    })
    .unwrap_or(false);
    if go {
        load_main(true);
    }
}

/// 首屏失败或页脚失败后的重试。
fn retry() {
    let first = with_state(|s| s.ents.is_empty()).unwrap_or(true);
    load_main(first);
}

fn filter(intro: Option<String>) -> Result<ReplyFilter, String> {
    ReplyFilter::compile(&crate::blacklist::reply_filter_settings(intro)).map_err(|e| e.to_string())
}

fn load_main(first: bool) {
    let Some(job) = with_state(|s| {
        if s.target.oid == 0 || s.main.loading || (!first && s.main.end) {
            return None;
        }
        s.main.loading = true;
        let app = s.window.upgrade()?;
        let ui = app.global::<ReplyFeed>();
        if first {
            ui.set_phase(FeedPhase::Loading);
        } else {
            ui.set_footer(FooterPhase::Loading);
        }
        let offset = (!first).then(|| s.main.next.clone());
        Some((
            s.generation,
            s.target,
            s.mode,
            offset,
            if first { s.jump } else { None },
            s.intro.clone(),
            s.rt.clone(),
            s.session.clone(),
        ))
    })
    .flatten() else {
        return;
    };
    let (generation, target, mode, offset, jump, intro, rt, session) = job;
    rt.spawn(async move {
        let result = async {
            let anon = session.get().await;
            let ctx = session.grpc_context(&anon);
            let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
            let filter = filter(intro).map_err(|e| (e, None))?;
            if let Some(jump) = jump {
                grpc_reply::fetch_main_jump(
                    &transport,
                    &ctx,
                    &filter,
                    target.oid,
                    target.kind,
                    jump.root,
                    mode,
                )
                .await
            } else {
                grpc_reply::fetch_main_list(
                    &transport,
                    &ctx,
                    &filter,
                    target.oid,
                    target.kind,
                    None,
                    mode,
                    offset.as_deref(),
                    offset.is_none(),
                )
                .await
            }
            .map_err(|e| (e.to_string(), e.code()))
        }
        .await;
        let _ = slint::invoke_from_event_loop(move || main_loaded(generation, first, result));
    });
}

fn main_loaded(generation: u64, first: bool, result: Result<ReplyMainPage, (String, Option<i64>)>) {
    let thread = with_state(|s| {
        if generation != s.generation {
            return None;
        }
        s.main.loading = false;
        let app = s.window.upgrade()?;
        let ui = app.global::<ReplyFeed>();
        let page = match result {
            Ok(page) => page,
            Err((e, code)) => {
                eprintln!("[reply] 取评论失败：{e}");
                if first {
                    s.main_error_code = code;
                    ui.set_phase(FeedPhase::Error);
                    ui.set_error(e.into());
                } else {
                    ui.set_footer(FooterPhase::Error);
                    ui.set_footer_error(e.into());
                }
                return None;
            }
        };
        s.main.next = page.next_offset;
        s.main.end = page.is_end || s.main.next.is_empty();
        let now = clock();
        let start = s.items.row_count();
        for reply in &page.replies {
            let row = row(s, reply, now, false);
            s.items.push(row);
            s.ents.push(reply.clone());
        }
        ui.set_phase(FeedPhase::Ready);
        ui.set_footer(if s.main.end {
            FooterPhase::End
        } else {
            FooterPhase::Idle
        });
        let faces: Vec<(usize, String)> = page
            .replies
            .iter()
            .enumerate()
            .map(|(i, r)| (start + i, face_url(r)))
            .collect();
        load_faces(s, false, &faces);
        load_images(s, page.replies.iter());
        let jump = s.jump.take()?;
        if !ui.get_active() || app.get_page() != crate::nav::VIDEO_PAGE {
            return None;
        }
        if let Some(index) = reply_jump::position(&s.ents, jump.root) {
            ui.set_jump_offset(s.items.placement(index));
            ui.set_jump_pending(true);
            jump.child
                .and_then(|child| i32::try_from(index).ok().map(|i| (i, child)))
        } else {
            crate::toast::show(&app, "未能定位目标评论，可能已删除或不可见", false);
            None
        }
    })
    .flatten();
    if let Some((index, child)) = thread {
        open_thread_with(index, Some(child));
    }
    // 调试出图：`KK_REPLY_THREAD=n` 首屏回来后打开第 n 楼。
    if first
        && let Some(n) = std::env::var("KK_REPLY_THREAD")
            .ok()
            .and_then(|v| v.parse::<i32>().ok())
    {
        slint::Timer::single_shot(std::time::Duration::ZERO, move || open_thread(n));
    }
}

// ─────────────────────────── 楼中楼 ───────────────────────────

/// 打开第 `index` 楼；`index < 0` = 重试当前这一楼的首屏。
fn open_thread(index: i32) {
    open_thread_with(index, None);
}

fn open_thread_with(index: i32, child: Option<i64>) {
    if index < 0 {
        if with_state(|s| s.thread.is_some()).unwrap_or(false) {
            load_thread(true);
        }
        return;
    }
    let opened = with_state(|s| {
        let ent = s.ents.get(usize::try_from(index).ok()?)?.clone();
        let root = s.items.row_data(usize::try_from(index).ok()?)?;
        s.thread = Some(ent.id);
        s.thread_jump = child;
        s.thread_root = Some(ent);
        s.thread_mode = sort_mode(crate::store::current_settings().int("reply2SortType"));
        s.thread_ents.clear();
        s.thread_generation += 1;
        s.thread_paging = Paging::default();
        s.thread_items.clear();
        reset_tree(s);
        let app = s.window.upgrade()?;
        let ui = app.global::<ReplyFeed>();
        ui.set_thread_root(root);
        ui.set_thread_open(true);
        ui.set_thread_phase(FeedPhase::Loading);
        ui.set_thread_footer(FooterPhase::Idle);
        Some(())
    })
    .flatten();
    if opened.is_some() {
        load_thread(true);
    }
}

fn close_thread() {
    with_state(close_thread_in);
}

/// 返回键先关楼中楼（#769 详情页起楼中楼是叠在页面上的面板 / 侧栏，
/// 返回应当关面板而不是退出整页）。关了返回 true。
pub fn close_top() -> bool {
    with_state(|s| {
        if s.thread.is_none() {
            return false;
        }
        close_thread_in(s);
        true
    })
    .unwrap_or(false)
}

fn close_thread_in(s: &mut State) {
    s.thread = None;
    s.thread_jump = None;
    s.thread_generation += 1;
    s.thread_paging = Paging::default();
    s.thread_items.clear();
    s.thread_ents.clear();
    s.thread_root = None;
    reset_tree(s);
    if let Some(app) = s.window.upgrade() {
        let ui = app.global::<ReplyFeed>();
        ui.set_thread_jump_pending(false);
        ui.set_thread_open(false);
    }
}

fn thread_more() {
    load_thread(false);
}

fn load_thread(first: bool) {
    let Some(job) = with_state(|s| {
        let root = s.thread?;
        if s.thread_paging.loading || (!first && s.thread_paging.end) {
            return None;
        }
        s.thread_paging.loading = true;
        let app = s.window.upgrade()?;
        let ui = app.global::<ReplyFeed>();
        if first {
            ui.set_thread_phase(FeedPhase::Loading);
        } else {
            ui.set_thread_footer(FooterPhase::Loading);
        }
        let offset = (!first).then(|| s.thread_paging.next.clone());
        Some((
            s.thread_generation,
            s.target,
            root,
            s.thread_mode,
            offset,
            if first { s.thread_jump } else { None },
            s.intro.clone(),
            s.rt.clone(),
            s.session.clone(),
        ))
    })
    .flatten() else {
        return;
    };
    let (generation, target, root, mode, offset, child, intro, rt, session) = job;
    rt.spawn(async move {
        let result = async {
            let anon = session.get().await;
            let ctx = session.grpc_context(&anon);
            let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
            let filter = filter(intro)?;
            let result = if let Some(child) = child {
                grpc_reply::fetch_thread_jump(
                    &transport,
                    &ctx,
                    &filter,
                    target.oid,
                    target.kind,
                    root,
                    child,
                    mode,
                )
                .await
            } else {
                grpc_reply::fetch_detail_list(
                    &transport,
                    &ctx,
                    &filter,
                    target.oid,
                    target.kind,
                    root,
                    0,
                    mode,
                    offset.as_deref(),
                )
                .await
            };
            if child.is_some() && result.as_ref().is_err_and(reply_jump::unavailable) {
                return Ok(None);
            }
            result.map(Some).map_err(|e| e.to_string())
        }
        .await;
        let _ = slint::invoke_from_event_loop(move || thread_loaded(generation, first, result));
    });
}

fn thread_loaded(generation: u64, first: bool, result: Result<Option<ReplyDetailPage>, String>) {
    with_state(|s| {
        if generation != s.thread_generation {
            return;
        }
        s.thread_paging.loading = false;
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let ui = app.global::<ReplyFeed>();
        let page = match result {
            Ok(Some(page)) if s.thread_jump.is_none() || Some(page.root.id) == s.thread => page,
            Ok(_) => {
                close_thread_in(s);
                crate::toast::show(&app, "目标主评论已不可用", false);
                return;
            }
            Err(e) => {
                eprintln!("[reply] 取楼中楼失败：{e}");
                stop_fetch(s, &app);
                if first {
                    ui.set_thread_phase(FeedPhase::Error);
                    ui.set_thread_error(e.into());
                } else {
                    ui.set_thread_footer(FooterPhase::Error);
                    ui.set_thread_footer_error(e.into());
                }
                return;
            }
        };
        s.thread_paging.next = page.next_offset;
        s.thread_paging.end = page.is_end || s.thread_paging.next.is_empty();
        let now = clock();
        if first {
            // 刷新成功后替换旧页；首屏失败仍可沿用原内容。树是按旧的那些建的，一起扔掉。
            s.thread_items.clear();
            s.thread_ents.clear();
            s.thread_removed.clear();
            s.thread_fold = None;
            s.thread_paging.pages = 0;
            reset_tree(s);
            // 楼主那条用服务端这次给的（计数、内容可能比列表里的新）。
            let mut root = row(s, &page.root, now, true);
            root.face = ui.get_thread_root().face;
            ui.set_thread_root(root);
            s.thread_root = Some(page.root.clone());
        }
        s.thread_paging.pages += 1;
        for r in &page.removed {
            s.thread_removed.insert(r.id, r.clone());
        }
        // 这一页没带混合卡时沿用上一页的折叠入口（基线 `if (data.hasMixedCards)`）。
        if page.has_mixed_cards {
            s.thread_fold = page.fold_card.clone();
        }
        let start = s.thread_items.row_count();
        for reply in &page.replies {
            let row = row(s, reply, now, true);
            s.thread_items.push(row);
            s.thread_ents.push(reply.clone());
        }
        ui.set_thread_phase(FeedPhase::Ready);
        ui.set_thread_footer(if s.thread_paging.end {
            FooterPhase::End
        } else {
            FooterPhase::Idle
        });
        let faces: Vec<(usize, String)> = page
            .replies
            .iter()
            .enumerate()
            .map(|(i, r)| (start + i, face_url(r)))
            .collect();
        load_faces(s, true, &faces);
        let roots = first.then_some(&page.root);
        load_images(s, roots.into_iter().chain(page.replies.iter()));
        if let Some(child) = s.thread_jump.take() {
            if let Some(index) = reply_jump::position(&s.thread_ents, child) {
                ui.set_thread_jump_offset(s.thread_items.placement(index));
                ui.set_thread_jump_pending(true);
            } else {
                crate::toast::show(&app, "未能定位目标回复，已显示主评论", false);
            }
        }
        fetch_progressed(s);
    });
}

// ─────────────────────────── 线程化（#1004） ───────────────────────────

/// 换楼、刷新：树与拉全楼的进度都作废。
fn reset_tree(s: &mut State) {
    s.tree = None;
    s.tree_shown = false;
    s.tree_dirty = false;
    s.tree_fetching = false;
    if let Some(app) = s.window.upgrade() {
        let ui = app.global::<ReplyFeed>();
        ui.set_thread_tree(false);
        ui.set_thread_fetching(false);
        ui.set_thread_progress(0.0);
        app.global::<crate::ReplyWrite>().set_thread_confirm(false);
    }
}

fn fetch_state(s: &State) -> ThreadFetchState {
    ThreadFetchState {
        built: s.tree.is_some(),
        fetching: s.tree_fetching,
        end: s.thread_paging.end,
        fold_pending: s.thread_fold.is_some(),
        count: s.thread_root.as_ref().map_or(-1, |r| r.count),
        pages_loaded: s.thread_paging.pages,
        loaded: s.thread_ents.len(),
    }
}

/// 分段点了「平铺」（`false`）或「树形」（`true`）。
fn show_tree(want: bool) {
    let action = with_state(|s| {
        s.thread?;
        if s.tree.is_some() {
            if want != s.tree_shown {
                set_tree_shown(s, want);
            }
            return None;
        }
        if !want {
            // 还没建好就点回平铺：不要树了，正在拉的也停下（基线没有这一手，
            // 拉起来只能等它拉完）。
            if s.tree_fetching
                && let Some(app) = s.window.upgrade()
            {
                stop_fetch(s, &app);
            }
            return None;
        }
        Some(reply_thread::toggle_action(&fetch_state(s)))
    })
    .flatten();
    match action {
        Some(ThreadToggle::Build) => {
            with_state(build_tree);
        }
        Some(ThreadToggle::Fetch) => start_fetch(),
        Some(ThreadToggle::Busy) => with_state(|s| {
            if let Some(app) = s.window.upgrade() {
                crate::toast::show(&app, "正在拉取评论，请稍后", false);
            }
        })
        .unwrap_or_default(),
        Some(ThreadToggle::Confirm) => with_state(|s| {
            if let Some(app) = s.window.upgrade() {
                app.global::<crate::ReplyWrite>().set_thread_confirm(true);
            }
        })
        .unwrap_or_default(),
        Some(ThreadToggle::Switch | ThreadToggle::Nothing) | None => {}
    }
}

/// 开始把整楼拉全（直接拉，或确认框点了「加载」）。
fn start_fetch() {
    let go = with_state(|s| {
        if s.thread.is_none() || s.tree.is_some() || s.tree_fetching {
            return false;
        }
        s.tree_fetching = true;
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<ReplyFeed>();
            ui.set_thread_progress(reply_thread::fetch_progress(&fetch_state(s)));
            ui.set_thread_fetching(true);
        }
        true
    })
    .unwrap_or(false);
    if go {
        let generation = with_state(|s| s.thread_generation).unwrap_or_default();
        fetch_round(generation);
    }
}

fn stop_fetch(s: &mut State, app: &AppWindow) {
    if s.tree_fetching {
        s.tree_fetching = false;
        app.global::<ReplyFeed>().set_thread_fetching(false);
    }
}

/// 拉全楼的一轮：下一页、折叠列表，或者齐了就建树。
fn fetch_round(generation: u64) {
    let round = with_state(|s| {
        if !s.tree_fetching || s.thread_generation != generation {
            return None;
        }
        if s.thread_paging.loading {
            // 一页已经在路上（滚到底自己翻的）：它回来时会接着排下一轮。
            return None;
        }
        Some(reply_thread::next_round(
            s.thread_paging.end,
            s.thread_fold.is_some(),
        ))
    })
    .flatten();
    match round {
        Some(ThreadRound::Page) => load_thread(false),
        Some(ThreadRound::Fold) => load_fold(),
        Some(ThreadRound::Build) => {
            with_state(build_tree);
        }
        None => {}
    }
}

/// 一轮回来了：报进度，齐了就建树，没齐隔一会儿再来一轮（基线
/// `_fetchNextReply` / `_createReplyTimer`）。
fn fetch_progressed(s: &mut State) {
    if !s.tree_fetching {
        return;
    }
    let state = fetch_state(s);
    if let Some(app) = s.window.upgrade() {
        app.global::<ReplyFeed>()
            .set_thread_progress(reply_thread::fetch_progress(&state));
    }
    if reply_thread::next_round(state.end, state.fold_pending) == ThreadRound::Build {
        build_tree(s);
        return;
    }
    let generation = s.thread_generation;
    slint::Timer::single_shot(
        std::time::Duration::from_millis(reply_thread::FETCH_ROUND_INTERVAL_MS),
        move || fetch_round(generation),
    );
}

/// 取楼中楼的折叠列表（基线 `loadFoldList`）。只取一页，回来就当折叠卡展开了。
fn load_fold() {
    let Some(job) = with_state(|s| {
        let fold = s.thread_fold.clone()?;
        if s.thread_paging.loading {
            return None;
        }
        s.thread_paging.loading = true;
        if let Some(app) = s.window.upgrade() {
            app.global::<ReplyFeed>()
                .set_thread_footer(FooterPhase::Loading);
        }
        Some((
            s.thread_generation,
            s.target,
            fold.pagination_offset,
            s.intro.clone(),
            s.rt.clone(),
            s.session.clone(),
        ))
    })
    .flatten() else {
        return;
    };
    let (generation, target, offset, intro, rt, session) = job;
    rt.spawn(async move {
        let result = async {
            let anon = session.get().await;
            let ctx = session.grpc_context(&anon);
            let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
            let filter = filter(intro)?;
            grpc_reply::fetch_fold_list(&transport, &ctx, &filter, target.oid, target.kind, &offset)
                .await
                .map_err(|e| e.to_string())
        }
        .await;
        let _ = slint::invoke_from_event_loop(move || fold_loaded(generation, result));
    });
}

fn fold_loaded(generation: u64, result: Result<ReplyFlatPage, String>) {
    with_state(|s| {
        if generation != s.thread_generation {
            return;
        }
        s.thread_paging.loading = false;
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let ui = app.global::<ReplyFeed>();
        let page = match result {
            Ok(page) => page,
            Err(e) => {
                eprintln!("[reply] 取折叠评论失败：{e}");
                stop_fetch(s, &app);
                // 楼本身已经翻到底，页脚回到「没有更多了」；页脚的重试只会翻页，
                // 不取折叠列表，留着错误也点不好。再点「树形」会再试一次。
                ui.set_thread_footer(FooterPhase::End);
                crate::toast::show(&app, &format!("加载折叠评论失败：{e}"), false);
                return;
            }
        };
        s.thread_fold = None;
        let now = clock();
        let start = s.thread_items.row_count();
        for reply in &page.replies {
            let row = row(s, reply, now, true);
            s.thread_items.push(row);
            s.thread_ents.push(reply.clone());
        }
        // 基线 `count.value += response.replies.length`。
        let added = i64::try_from(page.replies.len()).unwrap_or(0);
        if let Some(root) = s.thread_root.as_mut() {
            root.count += added;
        }
        ui.set_thread_footer(if s.thread_paging.end {
            FooterPhase::End
        } else {
            FooterPhase::Idle
        });
        let faces: Vec<(usize, String)> = page
            .replies
            .iter()
            .enumerate()
            .map(|(i, r)| (start + i, face_url(r)))
            .collect();
        load_faces(s, true, &faces);
        load_images(s, page.replies.iter());
        fetch_progressed(s);
    });
}

/// 齐了，建树并摆出来（基线 `buildTree`）。一条都没有就不建（PiliPlus `f61cdab35`）。
fn build_tree(s: &mut State) {
    if let Some(app) = s.window.upgrade() {
        stop_fetch(s, &app);
    }
    // 翻页时服务端偶尔重发同一条；树要求按 id 去重，行与实体一起删。
    let mut keep: Vec<usize> = (0..s.thread_ents.len()).collect();
    let ents = &s.thread_ents;
    reply_thread::dedup_by_id(&mut keep, |&i| ents[i].id);
    if keep.len() < s.thread_ents.len() {
        for i in (0..s.thread_ents.len()).rev() {
            if keep.binary_search(&i).is_err() {
                s.thread_ents.remove(i);
                s.thread_items.remove(i);
            }
        }
    }
    let Some(root_id) = s.thread else {
        return;
    };
    let fold_depth = i32::try_from(crate::store::current_settings().int("foldDepth")).unwrap_or(0);
    let Some(tree) = Tree::build(&s.thread_ents, &s.thread_removed, root_id, fold_depth) else {
        return;
    };
    s.tree = Some(tree);
    s.tree_dirty = false;
    set_tree_shown(s, true);
}

/// 在树形与平铺之间换（PiliPlus `f61cdab35`）。整列重画：行里的计数、赞踩都以
/// 实体为准，不必两边同步行。
fn set_tree_shown(s: &mut State, shown: bool) {
    if shown {
        if s.tree_dirty {
            // 平铺时发了 / 删了回复：重建。折叠态随之归位。
            let root_id = s.thread.unwrap_or_default();
            let fold_depth =
                i32::try_from(crate::store::current_settings().int("foldDepth")).unwrap_or(0);
            s.tree = Tree::build(&s.thread_ents, &s.thread_removed, root_id, fold_depth);
            s.tree_dirty = false;
            if s.tree.is_none() {
                // 平铺时删光了：没有可摆的树。
                s.tree_shown = false;
                if let Some(app) = s.window.upgrade() {
                    app.global::<ReplyFeed>().set_thread_tree(false);
                }
                return;
            }
        } else if let Some(tree) = s.tree.as_mut() {
            // 平铺时点的赞、改的计数带回树里。
            let by_id: HashMap<i64, &ReplyEntity> =
                s.thread_ents.iter().map(|e| (e.id, e)).collect();
            for node in &mut tree.nodes {
                if node.reason == ReplyRowReason::None
                    && let Some(e) = by_id.get(&node.ent.id)
                {
                    node.ent = (*e).clone();
                }
            }
        }
    }
    s.tree_shown = shown;
    let now = clock();
    let rows: Vec<ReplyRow> = if shown {
        let visible = s
            .tree
            .as_ref()
            .map(|t| t.visible().to_vec())
            .unwrap_or_default();
        visible.into_iter().map(|n| tree_row(s, n, now)).collect()
    } else {
        let ents = s.thread_ents.clone();
        ents.iter().map(|e| cached_row(s, e, now)).collect()
    };
    s.thread_items.set_vec(rows);
    load_missing_faces(s);
    if let Some(app) = s.window.upgrade() {
        let ui = app.global::<ReplyFeed>();
        ui.set_thread_jump_pending(false);
        ui.set_thread_tree(shown);
    }
}

/// 楼中楼的一行，头像从缓存里拿（没有的由 [`load_missing_faces`] 补）。
fn cached_row(s: &mut State, e: &ReplyEntity, now: (i64, i64)) -> ReplyRow {
    let mut r = row(s, e, now, true);
    if let Some(px) = s.covers.cached(r.face_url.as_str()) {
        r.face = Image::from_rgba8(px);
    }
    r
}

/// 树里第 `node` 个节点的一行。
fn tree_row(s: &mut State, node: usize, now: (i64, i64)) -> ReplyRow {
    let Some(n) = s.tree.as_ref().and_then(|t| t.nodes.get(node)).cloned() else {
        return ReplyRow::default();
    };
    let mut r = cached_row(s, &n.ent, now);
    r.indent = n.depth + 1;
    r.branch = !n.is_leaf();
    r.collapsed = n.collapsed;
    r.reason = match n.reason {
        ReplyRowReason::None => SharedString::new(),
        ReplyRowReason::Deleted => "已删除".into(),
        ReplyRowReason::Blocked => "已屏蔽".into(),
    };
    r
}

/// 整列重画后头像还空着的那些：按地址取，回来填进所有用它的行。
fn load_missing_faces(s: &State) {
    let mut urls = HashSet::new();
    for i in 0..s.thread_items.row_count() {
        if let Some(r) = s.thread_items.row_data(i)
            && !r.face_url.is_empty()
            && r.face.size().width == 0
        {
            urls.insert(r.face_url.to_string());
        }
    }
    let generation = s.thread_generation;
    for url in urls {
        let covers = s.covers.clone();
        s.rt.spawn(async move {
            if let Some(px) = covers.load(&url).await {
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| {
                        if s.thread_generation != generation {
                            return;
                        }
                        let image = Image::from_rgba8(px);
                        for i in 0..s.thread_items.row_count() {
                            if let Some(mut r) = s.thread_items.row_data(i)
                                && r.face_url.as_str() == url
                                && r.face.size().width == 0
                            {
                                r.face = image.clone();
                                s.thread_items.set_row_data(i, r);
                            }
                        }
                    });
                });
            }
        });
    }
}

/// 折叠 / 展开树里第 `index` 行（基线 `toggleCollapseTree`）。
fn collapse(index: i32) {
    with_state(|s| {
        if !s.tree_shown {
            return None;
        }
        let row = usize::try_from(index).ok()?;
        let splice = s.tree.as_mut()?.toggle(row)?;
        for _ in 0..splice.removed {
            s.thread_items.remove(splice.at);
        }
        let now = clock();
        for (k, n) in splice.inserted.iter().enumerate() {
            let r = tree_row(s, *n, now);
            s.thread_items.insert(splice.at + k, r);
        }
        redraw(s, 1, row);
        if !splice.inserted.is_empty() {
            load_missing_faces(s);
        }
        Some(())
    });
}

// ─────────────────────────── 一行 ───────────────────────────

fn clock() -> (i64, i64) {
    let now = chrono::Local::now();
    (now.timestamp(), i64::from(now.offset().local_minus_utc()))
}

fn face_url(r: &ReplyEntity) -> String {
    let face = r.member.face.as_str();
    if face.is_empty() {
        String::new()
    } else {
        image_url::thumbnail(face, FACE_QUALITY)
    }
}

/// 一条评论 → 一行。`in_thread`：楼中楼里的行不带预览。
fn row(s: &mut State, r: &ReplyEntity, now: (i64, i64), in_thread: bool) -> ReplyRow {
    let member = &r.member;
    let time = display_format::relative_date(r.ctime, now.0, now.1);
    let meta = match &r.control.location {
        Some(loc) if !loc.is_empty() => format!("{time} • {loc}"),
        _ => time,
    };
    let message = message_spans(s, r);
    let vote = r
        .control
        .vote_option
        .as_ref()
        .map(|v| {
            let side = match v.label_kind {
                1 => "红方",
                2 => "蓝方",
                _ => "投票",
            };
            format!("{side}  {}", v.desc)
        })
        .unwrap_or_default();
    let previews: Vec<ReplyPreview> = if in_thread {
        Vec::new()
    } else {
        r.replies
            .iter()
            .map(|child| {
                let spans = preview_spans(s, child);
                ReplyPreview {
                    text: text_model(s, spans),
                }
            })
            .collect()
    };
    let more = if !in_thread && r.count > 0 && (r.replies.len() as i64) < r.count {
        let up = if r.control.up_reply {
            "UP主等人 "
        } else {
            ""
        };
        format!("{up}共{}条回复", r.count)
    } else {
        String::new()
    };
    let space_link = link_span(s, Link::Space(r.mid), "").link;
    ReplyRow {
        name: member.name.clone().into(),
        space_link: space_link.into(),
        face: Image::default(),
        face_url: face_url(r).into(),
        level: i32::try_from(member.level).unwrap_or(0),
        vip: member.vip_status > 0 && member.vip_type == 2,
        up: r.mid != 0 && r.mid == s.up_mid,
        top: r.control.is_up_top,
        meta: meta.into(),
        message: text_model(s, message),
        like: if r.like > 0 {
            display_format::count(r.like).into()
        } else {
            SharedString::new()
        },
        action: i32::try_from(r.control.action).unwrap_or(0),
        vote: vote.into(),
        labels: r.control.card_labels.join("  ").into(),
        pictures: ModelRc::new(VecModel::from(pictures(s, r))),
        previews: ModelRc::new(VecModel::from(previews)),
        more: more.into(),
        expanded: false,
        // 树里的那几项由 `tree_row` 填（#1004）。
        indent: 0,
        branch: false,
        collapsed: 0,
        reason: SharedString::new(),
    }
}

/// 正文片段 → 界面模型；缓存里已有的表情图直接填上，其余等 [`paint_url`]。
fn text_model(s: &State, spans: Vec<Span>) -> ModelRc<crate::ReplyTextSpan> {
    reply_text::model_with_images(spans, |url| s.covers.cached(url).map(Image::from_rgba8))
}

fn pictures(s: &State, r: &ReplyEntity) -> Vec<ReplyPicture> {
    r.content
        .pictures
        .iter()
        .map(|p| {
            let url: SharedString = image_url::animated_thumbnail(&p.img_src, FACE_QUALITY).into();
            ReplyPicture {
                image: s
                    .covers
                    .cached(&url)
                    .map(Image::from_rgba8)
                    .unwrap_or_default(),
                gif: image_url::is_gif(&url),
                url,
                w: positive(p.img_width),
                h: positive(p.img_height),
            }
        })
        .collect()
}

/// 图床给的宽高缺失或为 0 时按 1（同基线 `ImageModel`）。
fn positive(v: f64) -> f32 {
    if v > 0.0 { v as f32 } else { 1.0 }
}

fn segments(s: &State, r: &ReplyEntity) -> Vec<ReplySegment> {
    let c = &r.content;
    let input = ReplyRichTextInput {
        message: c.message.clone(),
        emotes: c.emotes.clone(),
        topics: c.topics.clone(),
        at_name_to_mid: c.at_name_to_mid.clone(),
        urls: c.urls.clone(),
        vote: c.vote.clone(),
        note: c.note.clone(),
        is_note: r.control.is_note,
        is_note_v2: r.control.is_note_v2,
    };
    let settings = ReplyRichTextSettings {
        enable_word_re: s.word_re,
        video_duration_ms: s.duration_ms,
    };
    reply_richtext::segment(&input, &settings)
}

/// 长按菜单「复制全部 / 自由复制」的那段字（#726）：与界面同一份分词，
/// 拼法在 `bili_domain::copy_text::reply`。评论区还没装好时为 `None`。
pub fn copy_text(r: &ReplyEntity) -> Option<String> {
    with_state(|s| bili_domain::copy_text::reply(&segments(s, r))).flatten()
}

fn message_spans(s: &mut State, r: &ReplyEntity) -> Vec<Span> {
    let segments = segments(s, r);
    let mut out = Vec::new();
    if r.control.is_up_top {
        out.push(Span {
            text: "置顶 ".into(),
            bold: true,
            ..Span::default()
        });
    }
    append_segments(s, &segments, &mut out);
    out
}

/// 楼中楼预览：`昵称：正文`（基线 `_buildSubReplyItem`）。
fn preview_spans(s: &mut State, r: &ReplyEntity) -> Vec<Span> {
    let segments = segments(s, r);
    let mut out = Vec::new();
    let name = link_span(s, Link::Space(r.mid), &r.member.name);
    out.push(name);
    if r.mid != 0 && r.mid == s.up_mid {
        out.push(Span {
            text: " UP".into(),
            bold: true,
            ..Span::default()
        });
    }
    // 基线：直接回复楼主时是「：」，回复楼里别人时正文自带「回复 @xx :」。
    out.push(Span {
        text: if r.root == r.parent { "：" } else { " " }.into(),
        ..Span::default()
    });
    append_segments(s, &segments, &mut out);
    out
}

fn append_segments(s: &mut State, segments: &[ReplySegment], out: &mut Vec<Span>) {
    for seg in segments {
        if seg.kind == ReplySegmentKind::Emote
            && let Some(emote) = &seg.emote
            && !emote.display_url.is_empty()
        {
            out.push(Span::emote(
                image_url::animated_thumbnail(&emote.display_url, FACE_QUALITY),
                EMOTE_UNIT * emote.size.max(1) as f32,
            ));
            continue;
        }
        let target = match seg.kind {
            ReplySegmentKind::Text | ReplySegmentKind::Emote | ReplySegmentKind::Vote => None,
            ReplySegmentKind::Mention => {
                Some(seg.mid.map_or(Link::Unsupported("个人空间"), Link::Space))
            }
            ReplySegmentKind::Topic => seg.topic.clone().map(Link::Search),
            ReplySegmentKind::Timestamp => seg.seek_seconds.map(Link::Seek),
            ReplySegmentKind::Link | ReplySegmentKind::Note => match seg.action {
                ReplyTapAction::None => None,
                ReplyTapAction::Archive => Some(
                    bili_protocol::bvid::video_bvid_from_input(&seg.target)
                        .map_or(Link::Unsupported("这种稿件链接"), Link::Video),
                ),
                ReplyTapAction::Search => Some(Link::Search(seg.target.clone())),
                ReplyTapAction::Webview => Some(Link::Web(seg.target.clone())),
                ReplyTapAction::Article => Some(Link::Article(
                    bili_domain::article::ArticleKind::Read,
                    seg.target.clone(),
                )),
                ReplyTapAction::Opus => Some(Link::Article(
                    bili_domain::article::ArticleKind::Opus,
                    seg.target.clone(),
                )),
                ReplyTapAction::Scheme => Some(Link::Scheme(seg.target.clone())),
            },
        };
        match target {
            Some(t) => out.push(link_span(s, t, &seg.text)),
            None => out.push(Span {
                text: seg.text.clone(),
                ..Span::default()
            }),
        }
    }
}

fn link_span(s: &mut State, target: Link, text: &str) -> Span {
    let index = s.links.len();
    s.links.push(target);
    Span {
        text: text.into(),
        link: format!("kk:{index}"),
        ..Span::default()
    }
}

// ─────────────────────────── 点链接 ───────────────────────────

fn link(url: &str) {
    let Some(index) = url
        .strip_prefix("kk:")
        .and_then(|n| n.parse::<usize>().ok())
    else {
        return;
    };
    let Some((target, app)) =
        with_state(|s| Some((s.links.get(index)?.clone(), s.window.upgrade()?))).flatten()
    else {
        return;
    };
    match target {
        Link::Seek(secs) => crate::player::seek_to_ms(u64::try_from(secs).unwrap_or(0) * 1000),
        Link::Video(bvid) => crate::nav::open_video(&bvid),
        Link::Search(word) => {
            app.global::<crate::SearchFeed>()
                .set_result_keyword(word.clone().into());
            crate::nav::open_page(4);
            app.global::<crate::SearchResults>()
                .invoke_open(word.into());
        }
        Link::Space(mid) => crate::nav::open_space(mid),
        Link::Article(kind, id) => crate::article::open(kind, &id),
        Link::Web(url) => crate::link::handle_webview(&url, false),
        Link::Scheme(url) => crate::link::push_from_url(&url),
        Link::Unsupported(what) => eprintln!("[reply] {what}还没迁到 Slint，先不跳"),
    }
}

// ─────────────────────────── 表情与配图 ───────────────────────────

/// 取这几条评论（连同它们带出来的楼中楼预览）里的表情与配图。
fn load_images<'a>(s: &mut State, replies: impl Iterator<Item = &'a ReplyEntity>) {
    let mut urls = Vec::new();
    for r in replies {
        for r in std::iter::once(r).chain(r.replies.iter()) {
            let c = &r.content;
            urls.extend(
                c.emotes
                    .values()
                    .filter(|e| !e.display_url.is_empty())
                    .map(|e| image_url::animated_thumbnail(&e.display_url, FACE_QUALITY)),
            );
            urls.extend(
                c.pictures
                    .iter()
                    .map(|p| image_url::animated_thumbnail(&p.img_src, FACE_QUALITY)),
            );
        }
    }
    for url in urls {
        if s.covers.cached(&url).is_some() || !s.images_loading.insert(url.clone()) {
            continue;
        }
        let covers = s.covers.clone();
        s.rt.spawn(async move {
            let px = covers.load(&url).await;
            let _ = slint::invoke_from_event_loop(move || {
                with_state(|s| {
                    s.images_loading.remove(&url);
                    if let Some(px) = px {
                        paint_url(s, &url, &px);
                    }
                });
            });
        });
    }
}

/// 一张表情 / 配图回来了：填进所有用到它的地方。
fn paint_url(s: &State, url: &str, px: &Pixels) {
    let image = Image::from_rgba8(px.clone());
    for model in [&s.items, &s.thread_items] {
        for i in 0..model.row_count() {
            if let Some(r) = model.row_data(i) {
                paint_row(&r, url, &image);
            }
        }
    }
    if let Some(app) = s.window.upgrade() {
        paint_row(&app.global::<ReplyFeed>().get_thread_root(), url, &image);
    }
}

fn paint_row(row: &ReplyRow, url: &str, image: &Image) {
    reply_text::paint(&row.message, url, image);
    for p in row.previews.iter() {
        reply_text::paint(&p.text, url, image);
    }
    for i in 0..row.pictures.row_count() {
        if let Some(mut p) = row.pictures.row_data(i)
            && p.url.as_str() == url
        {
            p.image = image.clone();
            row.pictures.set_row_data(i, p);
        }
    }
}

// ─────────────────────────── 头像 ───────────────────────────

fn load_faces(s: &State, thread: bool, rows: &[(usize, String)]) {
    let generation = if thread {
        s.thread_generation
    } else {
        s.generation
    };
    for (row, url) in rows {
        if url.is_empty() {
            continue;
        }
        if let Some(px) = s.covers.cached(url) {
            set_face(s, thread, *row, url, &px);
            continue;
        }
        let covers = s.covers.clone();
        let (row, url) = (*row, url.clone());
        s.rt.spawn(async move {
            if let Some(px) = covers.load(&url).await {
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| {
                        let current = if thread {
                            s.thread_generation
                        } else {
                            s.generation
                        };
                        if current == generation {
                            set_face(s, thread, row, &url, &px);
                        }
                    });
                });
            }
        });
    }
    if thread {
        load_root_face(s);
    }
}

/// 楼中楼页顶部楼主的头像。开楼时列表那一行的头像可能还没回来，单独取。
fn load_root_face(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let root = app.global::<ReplyFeed>().get_thread_root();
    let url = root.face_url.to_string();
    if url.is_empty() || root.face.size().width > 0 {
        return;
    }
    let generation = s.thread_generation;
    let paint = move |s: &State, px: Pixels| {
        if s.thread_generation != generation {
            return;
        }
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<ReplyFeed>();
            let mut root = ui.get_thread_root();
            if root.face_url.as_str() == url {
                root.face = Image::from_rgba8(px);
                ui.set_thread_root(root);
            }
        }
    };
    let key = root.face_url.to_string();
    // 命中缓存时用手上的 `s`：调用方正借着 STATE（#373 的重入坑）。
    if let Some(px) = s.covers.cached(&key) {
        paint(s, px);
        return;
    }
    let covers = s.covers.clone();
    s.rt.spawn(async move {
        if let Some(px) = covers.load(&key).await {
            let _ = slint::invoke_from_event_loop(move || {
                with_state(|s| paint(s, px));
            });
        }
    });
}

fn set_face(s: &State, thread: bool, row: usize, url: &str, px: &Pixels) {
    let model = if thread { &s.thread_items } else { &s.items };
    if let Some(mut r) = model.row_data(row)
        && r.face_url.as_str() == url
    {
        r.face = Image::from_rgba8(px.clone());
        model.set_row_data(row, r);
    }
}

// ─────────────────────────── 写操作的接口（#386） ───────────────────────────
//
// `reply_write.rs` 只经这几个函数碰评论区的状态。`list`：0 根评论列表、
// 1 楼中楼、2 楼中楼顶部的楼主（与 `ReplyWrite` 的回调同义）。

/// 评论区的稿件与 UP 主，以及发请求要的东西。
pub(crate) struct Env {
    pub window: Weak<AppWindow>,
    pub rt: Handle,
    pub session: Arc<Session>,
    pub covers: Arc<Covers>,
    pub oid: i64,
    pub kind: i64,
    pub up_mid: i64,
}

pub(crate) fn env() -> Option<Env> {
    with_state(|s| Env {
        window: s.window.clone(),
        rt: s.rt.clone(),
        session: s.session.clone(),
        covers: s.covers.clone(),
        oid: s.target.oid,
        kind: s.target.kind,
        up_mid: s.up_mid,
    })
}

/// 树摆着时第 `row` 个可见行的节点（楼中楼 `list` 1 的行号就是它）。
fn tree_node(s: &State, row: usize) -> Option<usize> {
    if !s.tree_shown {
        return None;
    }
    s.tree.as_ref()?.node_at(row)
}

pub(crate) fn entity(list: i32, index: i32) -> Option<ReplyEntity> {
    with_state(|s| match list {
        0 => s.ents.get(usize::try_from(index).ok()?).cloned(),
        1 if s.tree_shown => {
            let n = tree_node(s, usize::try_from(index).ok()?)?;
            s.tree.as_ref()?.nodes.get(n).map(|n| n.ent.clone())
        }
        1 => s.thread_ents.get(usize::try_from(index).ok()?).cloned(),
        2 => s.thread_root.clone(),
        _ => None,
    })
    .flatten()
}

/// 界面上摆着的那一行（「保存评论」照原样摆进分享卡片，#659）。
pub(crate) fn shown_row(list: i32, index: i32) -> Option<ReplyRow> {
    with_state(|s| match list {
        0 => s.items.row_data(usize::try_from(index).ok()?),
        1 => s
            .thread_items
            .row_data(usize::try_from(index).ok()?)
            .map(card_row),
        2 => Some(s.window.upgrade()?.global::<ReplyFeed>().get_thread_root()),
        _ => None,
    })
    .flatten()
}

/// 进分享卡片的行不带树里的缩进与折叠（卡片照平铺的样子摆）。
fn card_row(mut r: ReplyRow) -> ReplyRow {
    r.indent = 0;
    r.branch = false;
    r.collapsed = 0;
    r
}

/// 「保存评论链」（#659，基线 `getParentChain`）：楼中楼第 `index` 条往上的
/// 回复链，补上楼主，自上而下的（行，实体）。挑哪几条在
/// `bili_core::save_card::parent_chain`。
pub(crate) fn thread_chain(index: i32) -> Option<Vec<(ReplyRow, ReplyEntity)>> {
    let index = usize::try_from(index).ok()?;
    with_state(|s| {
        // 树摆着时按可见序找：DFS 前序里祖先一定在前面，挑法与平铺一样。
        let ents: Vec<ReplyEntity> = match s.tree.as_ref().filter(|_| s.tree_shown) {
            Some(tree) => tree
                .visible()
                .iter()
                .map(|&n| tree.nodes[n].ent.clone())
                .collect(),
            None => s.thread_ents.clone(),
        };
        let ids: Vec<(i64, i64)> = ents.iter().map(|e| (e.id, e.parent)).collect();
        let first = s.thread_root.as_ref().map(|e| e.id);
        let root_row = s
            .window
            .upgrade()
            .map(|app| app.global::<ReplyFeed>().get_thread_root());
        let chain = bili_core::save_card::parent_chain(&ids, index, first);
        let mut out = Vec::with_capacity(chain.len());
        for item in chain {
            match item {
                bili_core::save_card::ChainItem::Row(i) => {
                    out.push((card_row(s.thread_items.row_data(i)?), ents.get(i)?.clone()));
                }
                bili_core::save_card::ChainItem::FirstFloor => {
                    out.push((root_row.clone()?, s.thread_root.clone()?));
                }
            }
        }
        (!out.is_empty()).then_some(out)
    })
    .flatten()
}

/// 有没有已置顶的根评论（新发的根评论插在它后面，基线 `hasUpTop`）。
fn has_up_top(s: &State) -> bool {
    s.ents.first().is_some_and(|r| r.control.is_up_top)
}

/// 重画一行，头像沿用旧的（头像图不随计数变）。
fn redraw(s: &mut State, list: i32, index: usize) {
    let now = clock();
    match list {
        1 if s.tree_shown => {
            let Some(node) = tree_node(s, index) else {
                return;
            };
            let old = s.thread_items.row_data(index);
            let mut r = tree_row(s, node, now);
            if let Some(old) = old
                && old.face.size().width > 0
            {
                r.face = old.face;
            }
            s.thread_items.set_row_data(index, r);
        }
        0 | 1 => {
            let (ents, items) = if list == 0 {
                (&s.ents, s.items.clone())
            } else {
                (&s.thread_ents, s.thread_items.clone())
            };
            let Some(ent) = ents.get(index).cloned() else {
                return;
            };
            let old = items.row_data(index);
            let mut r = row(s, &ent, now, list == 1);
            if let Some(old) = old {
                r.face = old.face;
                r.expanded = old.expanded;
            }
            items.set_row_data(index, r);
        }
        _ => {
            let Some(ent) = s.thread_root.clone() else {
                return;
            };
            let Some(app) = s.window.upgrade() else {
                return;
            };
            let ui = app.global::<ReplyFeed>();
            let mut r = row(s, &ent, now, true);
            r.face = ui.get_thread_root().face;
            ui.set_thread_root(r);
        }
    }
}

/// 改一条评论（赞踩计数、置顶标记）。楼主在根列表与楼中楼顶部各有一份，
/// 两边一起改。
pub(crate) fn update(list: i32, index: i32, f: impl Fn(&mut ReplyEntity)) {
    with_state(|s| {
        let Ok(i) = usize::try_from(index) else {
            return;
        };
        let rpid = match list {
            0 => s.ents.get_mut(i).map(|e| {
                f(e);
                e.id
            }),
            1 if s.tree_shown => {
                // 树里的节点与平铺的实体各一份：两边都改，切回平铺时不必再对。
                let node = tree_node(s, i);
                let tree = s.tree.as_mut();
                let id = node
                    .zip(tree)
                    .and_then(|(n, t)| t.nodes.get_mut(n))
                    .map(|n| {
                        f(&mut n.ent);
                        n.ent.id
                    });
                if let Some(id) = id
                    && let Some(e) = s.thread_ents.iter_mut().find(|e| e.id == id)
                {
                    f(e);
                }
                id
            }
            1 => s.thread_ents.get_mut(i).map(|e| {
                f(e);
                e.id
            }),
            _ => s.thread_root.as_mut().map(|e| {
                f(e);
                e.id
            }),
        };
        let Some(rpid) = rpid else {
            return;
        };
        if list == 2 {
            redraw(s, 2, 0);
            if let Some(j) = s.ents.iter().position(|e| e.id == rpid) {
                f(&mut s.ents[j]);
                redraw(s, 0, j);
            }
        } else {
            redraw(s, list, i);
            if list == 0 && s.thread_root.as_ref().is_some_and(|r| r.id == rpid) {
                if let Some(e) = s.thread_root.as_mut() {
                    f(e);
                }
                redraw(s, 2, 0);
            }
        }
    });
}

/// 删掉一条（删除成功、举报成功之后，基线 `onRemove`）。删的是楼主时关掉
/// 楼中楼、从根列表删；删的是楼里的一条时楼主的回复数减一。
pub(crate) fn remove(list: i32, index: i32) {
    with_state(|s| {
        let Ok(i) = usize::try_from(index) else {
            return;
        };
        let rpid = match list {
            0 if i < s.ents.len() => {
                s.items.remove(i);
                Some(s.ents.remove(i).id)
            }
            1 if s.tree_shown => {
                remove_in_tree(s, i);
                None
            }
            1 if i < s.thread_ents.len() => {
                s.thread_items.remove(i);
                s.thread_ents.remove(i);
                s.tree_dirty = true;
                if let Some(root) = s.thread_root.as_mut() {
                    root.count = (root.count - 1).max(0);
                }
                redraw(s, 2, 0);
                None
            }
            2 => s.thread_root.as_ref().map(|r| r.id),
            _ => None,
        };
        if list == 2
            && let Some(rpid) = rpid
        {
            close_thread_in(s);
            if let Some(j) = s.ents.iter().position(|e| e.id == rpid) {
                s.items.remove(j);
                s.ents.remove(j);
            }
        }
    });
}

/// 树里删一条（基线 `onRemoveByTreeNode`）：有后代的留「已删除」占位，叶子
/// 整行摘掉；平铺那份实体按 id 一起删。
fn remove_in_tree(s: &mut State, row: usize) {
    let Some(node) = tree_node(s, row) else {
        return;
    };
    let id = s
        .tree
        .as_ref()
        .and_then(|t| t.nodes.get(node))
        .map(|n| n.ent.id);
    match s.tree.as_mut().and_then(|t| t.remove(row)) {
        Some(Removal::Placeholder(r)) => redraw(s, 1, r),
        Some(Removal::Gone(r)) => {
            s.thread_items.remove(r);
        }
        None => return,
    }
    if let Some(id) = id
        && let Some(j) = s.thread_ents.iter().position(|e| e.id == id)
    {
        s.thread_ents.remove(j);
    }
    if let Some(root) = s.thread_root.as_mut() {
        root.count = (root.count - 1).max(0);
    }
    redraw(s, 2, 0);
}

/// 置顶 / 取消置顶成功之后（基线 `onToggleTop`）：置顶的那条挪到第一位、
/// 原来的第一条去掉置顶标记。只在根列表里发生。
pub(crate) fn set_top(index: i32, top: bool) {
    with_state(|s| {
        let Ok(i) = usize::try_from(index) else {
            return;
        };
        if i >= s.ents.len() {
            return;
        }
        s.ents[i].control.is_up_top = top;
        if top && i != 0 {
            s.ents[0].control.is_up_top = false;
            let e = s.ents.remove(i);
            s.ents.insert(0, e);
            let r = s.items.remove(i);
            s.items.insert(0, r);
            redraw(s, 0, 1);
        }
        redraw(s, 0, if top { 0 } else { i });
    });
}

/// 发出去的评论回来了，插进列表（基线 `onReply` 的回调）。`target` 是被
/// 回复的那条（`None` = 根评论）。
pub(crate) fn insert(reply: ReplyEntity, target: Option<(i32, i32)>) {
    with_state(|s| {
        let now = clock();
        match target {
            None => {
                let at = usize::from(has_up_top(s)).min(s.ents.len());
                let r = row(s, &reply, now, false);
                s.items.insert(at, r);
                s.ents.insert(at, reply.clone());
                load_images(s, std::iter::once(&reply));
                let faces = [(at, face_url(&reply))];
                load_faces(s, false, &faces);
                if let Some(app) = s.window.upgrade() {
                    app.global::<ReplyFeed>().set_phase(FeedPhase::Ready);
                }
            }
            // 在根列表里回复一条根评论：挂到它的预览里、回复数加一。
            Some((0, i)) => {
                let Ok(i) = usize::try_from(i) else {
                    return;
                };
                if let Some(e) = s.ents.get_mut(i) {
                    e.count += 1;
                    e.replies.push(reply.clone());
                    redraw(s, 0, i);
                    load_images(s, std::iter::once(&reply));
                }
            }
            // 树里：挂到被回复的那一行下面（基线 `onReplyByTreeNode`）。
            Some((list, i)) if s.tree_shown => insert_in_tree(s, reply, list, i),
            // 楼中楼里：接在楼的末尾，楼主回复数加一。
            Some(_) => {
                s.tree_dirty = true;
                let r = row(s, &reply, now, true);
                s.thread_items.push(r);
                s.thread_ents.push(reply.clone());
                let at = s.thread_items.row_count() - 1;
                if let Some(root) = s.thread_root.as_mut() {
                    root.count += 1;
                }
                if let Some(app) = s.window.upgrade() {
                    app.global::<ReplyFeed>().set_thread_phase(FeedPhase::Ready);
                }
                load_images(s, std::iter::once(&reply));
                let faces = [(at, face_url(&reply))];
                load_faces(s, true, &faces);
            }
        }
    });
}

fn insert_in_tree(s: &mut State, reply: ReplyEntity, list: i32, index: i32) {
    // 回复楼主（`list` 2）挂在楼主下，否则挂在第 `index` 个可见行下。
    let row = if list == 2 {
        None
    } else {
        match usize::try_from(index) {
            Ok(r) => Some(r),
            Err(_) => return,
        }
    };
    let target = row.and_then(|r| tree_node(s, r));
    if row.is_some() && target.is_none() {
        return;
    }
    let target_id = target
        .and_then(|n| s.tree.as_ref()?.nodes.get(n))
        .map(|n| n.ent.id);
    let Some(tree) = s.tree.as_mut() else {
        return;
    };
    let at = tree.append(row, reply.clone());
    let node = tree.nodes.len() - 1;
    // 平铺那份：基线插在被回复的那条后面；回复楼主时接在末尾。
    let flat_at = target_id
        .and_then(|id| s.thread_ents.iter().position(|e| e.id == id))
        .map_or(s.thread_ents.len(), |p| p + 1);
    s.thread_ents.insert(flat_at, reply.clone());
    if let Some(root) = s.thread_root.as_mut() {
        root.count += 1;
    }
    let now = clock();
    if let Some(at) = at {
        let r = tree_row(s, node, now);
        s.thread_items.insert(at, r);
    }
    // 父节点从叶子变成了能折叠的，或者折叠计数加了一。
    if let Some(r) = row {
        redraw(s, 1, r);
    }
    redraw(s, 2, 0);
    load_images(s, std::iter::once(&reply));
    load_missing_faces(s);
}

/// 某条评论现在在第几行（请求回来时行号可能已变）。
pub(crate) fn locate(list: i32, rpid: i64) -> Option<i32> {
    with_state(|s| {
        let pos = match list {
            0 => s.ents.iter().position(|e| e.id == rpid),
            1 if s.tree_shown => s.tree.as_ref().and_then(|t| t.row_of(rpid)),
            1 => s.thread_ents.iter().position(|e| e.id == rpid),
            _ => s.thread_root.as_ref().filter(|e| e.id == rpid).map(|_| 0),
        };
        pos.and_then(|p| i32::try_from(p).ok())
    })
    .flatten()
}
