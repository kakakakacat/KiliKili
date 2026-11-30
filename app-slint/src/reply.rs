//! 视频详情页的评论区（#382，EPIC #349 模块 3）。
//!
//! 规则都在 Rust 业务 crate 里，这里只是宿主的活：何时发请求、结果怎么摆。
//!
//! - 取数：`bili_api::grpc_reply::fetch_main_list` / `fetch_detail_list`
//!   （App gRPC；过滤、UP 置顶合并、整页被滤空时自动翻页都在里面）
//! - 过滤规则：`bili_domain::reply_filter`，取值用基线默认（全关，设置随模块 10）
//! - 正文分词：`bili_domain::reply_richtext::segment`
//! - 时间与计数：`bili_core::display_format`
//!
//! 正文用 Slint 的 `StyledText` 画：分词结果在 [`markup`] 里拼成 CommonMark，
//! 可点的段写成 `kk:N` 链接，N 是 [`State::links`] 的下标——链接的目标（视频、
//! 搜索词、跳转秒数）不必编码进 URL，也就不必关心它们里面的括号和空格。
//! 这一步是基线 `_buildMessage` 里拼 `InlineSpan` 的那一半，属于宿主。
//!
//! 带表情的正文 `StyledText` 画不了（不能行内放图，#385）：先拼成
//! [`inline_flow::Span`] 序列，交给 [`inline_flow::layout`] 按正文宽度排好，
//! 界面按坐标摆。宽度由界面经 `ReplyFeed.resize` 报上来，变了就重排。配图是
//! 缩略图九宫格；表情与配图都走 `covers.rs` 的图片缓存，图回来后按地址填进
//! 所有用到它的行（[`paint_url`]）。
//!
//! 未登录（与详情页同）：发评论、点赞、举报等写操作随模块 4 之后。
//!
//! 线程模型同 `detail.rs`：状态只在 UI 线程上动，跨线程只传 `Send` 的数据。

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::grpc_reply::{self, ReplyMode};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::{display_format, image_url};
use bili_domain::reply_filter::{ReplyFilter, ReplyFilterSettings};
use bili_domain::reply_grpc::{ReplyDetailPage, ReplyEntity, ReplyMainPage};
use bili_domain::reply_richtext::{
    self, ReplyRichTextInput, ReplyRichTextSettings, ReplySegment, ReplySegmentKind, ReplyTapAction,
};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::{Covers, Pixels};
use crate::inline_flow::{self, Flow, PieceKind, Span};
use crate::session::Session;
use crate::{
    AppWindow, FeedPhase, FlowPiece, FooterPhase, ReplyFeed, ReplyPicture, ReplyPreview, ReplyRow,
};

/// 视频稿件的评论区类型（基线 `ReplyType.video`）。
const KIND_VIDEO: i64 = 1;

/// 头像、表情、配图的缩略图质量（同详情页 UP 主头像）。
const FACE_QUALITY: u32 = image_url::DEFAULT_QUALITY;

/// 正文字号（`reply_list.slint` 里 StyledText 的 `default-font-size`）。
const FONT_SIZE: f32 = 14.0;

/// 表情边长的基准：`size` 为 1 时 20 逻辑像素（基线 `emote.size * 20.0`）。
const EMOTE_UNIT: f32 = 20.0;

/// 楼中楼预览最多几行（`reply_list.slint` 里预览的 `max-lines`）。
const PREVIEW_LINES: usize = 2;

/// 预览块比正文窄的量：左右 `padding: 8px`。
const PREVIEW_INSET: f32 = 16.0;

/// 界面还没报宽度时先按这个排，报上来再重排。
const FALLBACK_WIDTH: f32 = 480.0;

/// 正文里一个可点的地方点下去干什么。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Link {
    /// 跳到播放进度（秒）。
    Seek(i64),
    /// 打开视频详情。
    Video(String),
    /// 打开搜索结果。
    Search(String),
    /// 需要还没迁过来的页面（个人空间、网页、专栏……），先不处理。
    Unsupported(&'static str),
}

/// 一列评论（根评论列表或一楼的楼中楼）的翻页状态。
#[derive(Debug, Default)]
struct Paging {
    next: String,
    end: bool,
    loading: bool,
}

/// 一行的正文源（排版前），宽度变了据此重排。只记带表情的。
#[derive(Debug, Clone, Default)]
struct RowSrc {
    message: Option<Vec<Span>>,
    previews: Vec<Option<Vec<Span>>>,
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    /// 当前稿件；0 = 还没摆出来。
    aid: i64,
    up_mid: i64,
    /// 当前稿件时长（毫秒），决定时间戳能不能点（`ReplyRichTextSettings`）。
    duration_ms: Option<i64>,
    mode: ReplyMode,
    /// 评论标签第一次显示时才取第一页。
    started: bool,
    generation: u64,
    main: Paging,
    items: Rc<VecModel<ReplyRow>>,
    /// 与 `items` 一一对应的 rpid（`int` 装不下）与楼中楼总数。
    ids: Vec<(i64, i64)>,
    /// 正在看的那一楼：根评论 rpid。
    thread: Option<i64>,
    thread_generation: u64,
    thread_paging: Paging,
    thread_items: Rc<VecModel<ReplyRow>>,
    links: Vec<Link>,
    /// 正文宽度（逻辑像素），0 = 界面还没报。
    width: f32,
    /// 与 `items` / `thread_items` / 楼主那一行一一对应的正文源。
    main_src: Vec<RowSrc>,
    thread_src: Vec<RowSrc>,
    root_src: RowSrc,
    /// 正在下载的表情 / 配图地址，同一张只取一次。
    images_loading: HashSet<String>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|cell| {
        let mut guard = cell.try_borrow_mut().ok()?;
        guard.as_mut().map(f)
    })
}

pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let items = Rc::new(VecModel::<ReplyRow>::default());
    let thread_items = Rc::new(VecModel::<ReplyRow>::default());
    let ui = app.global::<ReplyFeed>();
    ui.set_items(ModelRc::from(items.clone()));
    ui.set_thread_items(ModelRc::from(thread_items.clone()));
    ui.on_activate(activate);
    ui.on_set_hot(set_hot);
    ui.on_more(more);
    ui.on_retry(retry);
    ui.on_open_thread(open_thread);
    ui.on_close_thread(close_thread);
    ui.on_thread_more(thread_more);
    ui.on_link(|url| link(url.as_str()));
    ui.on_resize(resize);
    if std::env::var("KK_DETAIL_TAB").is_ok_and(|v| v == "1") {
        ui.set_active(true);
    }
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        aid: 0,
        up_mid: 0,
        duration_ms: None,
        mode: ReplyMode::Hot,
        started: false,
        generation: 0,
        main: Paging::default(),
        items,
        ids: Vec::new(),
        thread: None,
        thread_generation: 0,
        thread_paging: Paging::default(),
        thread_items,
        links: Vec::new(),
        width: 0.0,
        main_src: Vec::new(),
        thread_src: Vec::new(),
        root_src: RowSrc::default(),
        images_loading: HashSet::new(),
    }));
}

/// 详情页摆出了一条视频。同一条再摆一次（刷新、返回）不清空。
pub fn open(aid: i64, up_mid: i64, duration_ms: Option<i64>, count: &str) {
    let active = with_state(|s| {
        if let Some(app) = s.window.upgrade() {
            app.global::<ReplyFeed>().set_count(count.into());
        }
        if s.aid == aid {
            return false;
        }
        s.aid = aid;
        s.up_mid = up_mid;
        s.duration_ms = duration_ms;
        s.started = false;
        reset_main(s);
        // 评论标签正开着（从一条视频的评论区点进另一条）：直接取。
        let active = s
            .window
            .upgrade()
            .is_some_and(|app| app.global::<ReplyFeed>().get_active());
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

fn reset_main(s: &mut State) {
    s.generation += 1;
    s.main = Paging::default();
    s.items.set_vec(Vec::new());
    s.ids.clear();
    s.main_src.clear();
    s.links.clear();
    close_thread_in(s);
    if let Some(app) = s.window.upgrade() {
        let ui = app.global::<ReplyFeed>();
        ui.set_phase(FeedPhase::Loading);
        ui.set_footer(FooterPhase::Idle);
        ui.set_scroll_token(ui.get_scroll_token().wrapping_add(1));
    }
}

/// 评论标签显示出来了。
fn activate() {
    let start = with_state(|s| {
        if s.started || s.aid == 0 {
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

/// 首屏失败或页脚失败后的重试。
fn retry() {
    let first = with_state(|s| s.ids.is_empty()).unwrap_or(true);
    load_main(first);
}

fn filter() -> Result<ReplyFilter, String> {
    ReplyFilter::compile(&ReplyFilterSettings::default()).map_err(|e| e.to_string())
}

fn load_main(first: bool) {
    let Some(job) = with_state(|s| {
        if s.aid == 0 || s.main.loading || (!first && s.main.end) {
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
            s.aid,
            s.mode,
            offset,
            s.rt.clone(),
            s.session.clone(),
        ))
    })
    .flatten() else {
        return;
    };
    let (generation, aid, mode, offset, rt, session) = job;
    rt.spawn(async move {
        let result = async {
            let anon = session.get().await;
            let ctx = Session::grpc_context(&anon);
            let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
            grpc_reply::fetch_main_list(
                &transport,
                &ctx,
                &filter()?,
                aid,
                KIND_VIDEO,
                None,
                mode,
                offset.as_deref(),
                offset.is_none(),
            )
            .await
            .map_err(|e| e.to_string())
        }
        .await;
        let _ = slint::invoke_from_event_loop(move || main_loaded(generation, first, result));
    });
}

fn main_loaded(generation: u64, first: bool, result: Result<ReplyMainPage, String>) {
    with_state(|s| {
        if generation != s.generation {
            return;
        }
        s.main.loading = false;
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let ui = app.global::<ReplyFeed>();
        let page = match result {
            Ok(page) => page,
            Err(e) => {
                eprintln!("[reply] 取评论失败：{e}");
                if first {
                    ui.set_phase(FeedPhase::Error);
                    ui.set_error(e.into());
                } else {
                    ui.set_footer(FooterPhase::Error);
                    ui.set_footer_error(e.into());
                }
                return;
            }
        };
        s.main.next = page.next_offset;
        s.main.end = page.is_end || s.main.next.is_empty();
        let now = clock();
        let start = s.items.row_count();
        for reply in &page.replies {
            let (row, src) = row(s, reply, now, false);
            s.items.push(row);
            s.ids.push((reply.id, reply.count));
            s.main_src.push(src);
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
    });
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
    if index < 0 {
        if with_state(|s| s.thread.is_some()).unwrap_or(false) {
            load_thread(true);
        }
        return;
    }
    let opened = with_state(|s| {
        let (rpid, _) = *s.ids.get(usize::try_from(index).ok()?)?;
        let root = s.items.row_data(usize::try_from(index).ok()?)?;
        s.root_src = s
            .main_src
            .get(usize::try_from(index).ok()?)
            .cloned()
            .unwrap_or_default();
        s.thread = Some(rpid);
        s.thread_generation += 1;
        s.thread_paging = Paging::default();
        s.thread_items.set_vec(Vec::new());
        s.thread_src.clear();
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

fn close_thread_in(s: &mut State) {
    s.thread = None;
    s.thread_generation += 1;
    s.thread_paging = Paging::default();
    s.thread_items.set_vec(Vec::new());
    s.thread_src.clear();
    s.root_src = RowSrc::default();
    if let Some(app) = s.window.upgrade() {
        app.global::<ReplyFeed>().set_thread_open(false);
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
            s.aid,
            root,
            s.mode,
            offset,
            s.rt.clone(),
            s.session.clone(),
        ))
    })
    .flatten() else {
        return;
    };
    let (generation, aid, root, mode, offset, rt, session) = job;
    rt.spawn(async move {
        let result = async {
            let anon = session.get().await;
            let ctx = Session::grpc_context(&anon);
            let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
            grpc_reply::fetch_detail_list(
                &transport,
                &ctx,
                &filter()?,
                aid,
                KIND_VIDEO,
                root,
                0,
                mode,
                offset.as_deref(),
            )
            .await
            .map_err(|e| e.to_string())
        }
        .await;
        let _ = slint::invoke_from_event_loop(move || thread_loaded(generation, first, result));
    });
}

fn thread_loaded(generation: u64, first: bool, result: Result<ReplyDetailPage, String>) {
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
                eprintln!("[reply] 取楼中楼失败：{e}");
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
            // 楼主那条用服务端这次给的（计数、内容可能比列表里的新）。
            let (mut root, src) = row(s, &page.root, now, true);
            root.face = ui.get_thread_root().face;
            ui.set_thread_root(root);
            s.root_src = src;
        }
        let start = s.thread_items.row_count();
        for reply in &page.replies {
            let (row, src) = row(s, reply, now, true);
            s.thread_items.push(row);
            s.thread_src.push(src);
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

/// 一条评论 → 一行（及其正文源）。`in_thread`：楼中楼里的行不带预览。
fn row(s: &mut State, r: &ReplyEntity, now: (i64, i64), in_thread: bool) -> (ReplyRow, RowSrc) {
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
    let preview_spans: Vec<Vec<Span>> = if in_thread {
        Vec::new()
    } else {
        r.replies
            .iter()
            .map(|child| preview_spans(s, child))
            .collect()
    };
    let width = s.text_width();
    let previews: Vec<ReplyPreview> = preview_spans
        .iter()
        .map(|spans| preview(s, spans, width))
        .collect();
    let (message_text, message_flow) = body(&message, width, None);
    let pictures: Vec<ReplyPicture> = r
        .content
        .pictures
        .iter()
        .map(|p| {
            let url: SharedString = image_url::thumbnail(&p.img_src, FACE_QUALITY).into();
            ReplyPicture {
                image: s
                    .covers
                    .cached(&url)
                    .map(Image::from_rgba8)
                    .unwrap_or_default(),
                url,
                w: positive(p.img_width),
                h: positive(p.img_height),
            }
        })
        .collect();
    let src = RowSrc {
        message: inline_flow::has_emote(&message).then_some(message),
        previews: preview_spans
            .into_iter()
            .map(|p| inline_flow::has_emote(&p).then_some(p))
            .collect(),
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
    let row = ReplyRow {
        name: member.name.clone().into(),
        face: Image::default(),
        face_url: face_url(r).into(),
        level: i32::try_from(member.level).unwrap_or(0),
        vip: member.vip_status > 0 && member.vip_type == 2,
        up: r.mid != 0 && r.mid == s.up_mid,
        top: r.control.is_up_top,
        meta: meta.into(),
        message: message_text,
        flow: pieces(s, &message_flow),
        flow_height: message_flow.height,
        like: if r.like > 0 {
            display_format::count(r.like).into()
        } else {
            SharedString::new()
        },
        vote: vote.into(),
        labels: r.control.card_labels.join("  ").into(),
        pictures: ModelRc::new(VecModel::from(pictures)),
        previews: ModelRc::new(VecModel::from(previews)),
        more: more.into(),
    };
    (row, src)
}

/// 图床给的宽高缺失或为 0 时按 1（同 Flutter `ImageModel`）。
fn positive(v: f64) -> f32 {
    if v > 0.0 { v as f32 } else { 1.0 }
}

/// 正文：不带表情 → 整块 StyledText；带表情 → 排好的块（StyledText 留空）。
fn body(spans: &[Span], width: f32, max_lines: Option<usize>) -> (slint::StyledText, Flow) {
    if inline_flow::has_emote(spans) {
        (
            slint::StyledText::default(),
            inline_flow::layout(spans, FONT_SIZE, width, max_lines),
        )
    } else {
        (styled(&inline_flow::markdown(spans)), Flow::default())
    }
}

fn preview(s: &State, spans: &[Span], width: f32) -> ReplyPreview {
    let (text, flow) = body(spans, width - PREVIEW_INSET, Some(PREVIEW_LINES));
    ReplyPreview {
        text,
        flow: pieces(s, &flow),
        flow_height: flow.height,
    }
}

/// 排好的块 → 界面模型。表情图在缓存里就直接填上，否则等 [`paint_url`]。
fn pieces(s: &State, flow: &Flow) -> ModelRc<FlowPiece> {
    if flow.pieces.is_empty() {
        return ModelRc::default();
    }
    let rows: Vec<FlowPiece> = flow
        .pieces
        .iter()
        .map(|p| {
            let (text, url) = match &p.kind {
                PieceKind::Text(md) => (styled(md), SharedString::new()),
                PieceKind::Emote(url) => (slint::StyledText::default(), url.as_str().into()),
            };
            FlowPiece {
                x: p.x,
                y: p.y,
                w: p.w,
                h: p.h,
                emote: if url.is_empty() {
                    Image::default()
                } else {
                    s.covers
                        .cached(&url)
                        .map(Image::from_rgba8)
                        .unwrap_or_default()
                },
                text,
                url,
            }
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

impl State {
    fn text_width(&self) -> f32 {
        if self.width > 0.0 {
            self.width
        } else {
            FALLBACK_WIDTH
        }
    }
}

fn styled(markdown: &str) -> slint::StyledText {
    slint::StyledText::from_markdown(markdown).unwrap_or_else(|e| {
        // 转义之后不该出错；万一出错，宁可丢掉样式也不丢正文。
        eprintln!("[reply] 正文标记解析失败，退回纯文本：{e}");
        slint::StyledText::from_plain_text(markdown)
    })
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
        // 基线 `Pref.enableWordRe` 默认关。
        enable_word_re: false,
        video_duration_ms: s.duration_ms,
    };
    reply_richtext::segment(&input, &settings)
}

fn plain(text: &str) -> Span {
    Span::Text {
        text: text.to_owned(),
        link: None,
        bold: false,
    }
}

fn bold(text: &str) -> Span {
    Span::Text {
        text: text.to_owned(),
        link: None,
        bold: true,
    }
}

fn message_spans(s: &mut State, r: &ReplyEntity) -> Vec<Span> {
    let segments = segments(s, r);
    let mut out = Vec::new();
    if r.control.is_up_top {
        out.push(bold("置顶"));
        out.push(plain(" "));
    }
    append_segments(s, &segments, &mut out);
    out
}

/// 楼中楼预览：`昵称：正文`（基线 `_buildSubReplyItem`）。
fn preview_spans(s: &mut State, r: &ReplyEntity) -> Vec<Span> {
    let segments = segments(s, r);
    let mut out = vec![link_span(s, Link::Unsupported("个人空间"), &r.member.name)];
    if r.mid != 0 && r.mid == s.up_mid {
        out.push(plain(" "));
        out.push(bold("UP"));
    }
    // 基线：直接回复楼主时是「：」，回复楼里别人时正文自带「回复 @xx :」。
    out.push(plain(if r.root == r.parent { "：" } else { " " }));
    append_segments(s, &segments, &mut out);
    out
}

fn append_segments(s: &mut State, segments: &[ReplySegment], out: &mut Vec<Span>) {
    for seg in segments {
        if seg.kind == ReplySegmentKind::Emote
            && let Some(emote) = &seg.emote
            && !emote.display_url.is_empty()
        {
            let size = EMOTE_UNIT * emote.size.max(1) as f32;
            out.push(Span::Emote {
                url: image_url::thumbnail(&emote.display_url, FACE_QUALITY),
                size,
            });
            continue;
        }
        let target = match seg.kind {
            ReplySegmentKind::Text | ReplySegmentKind::Emote | ReplySegmentKind::Vote => None,
            ReplySegmentKind::Mention => Some(Link::Unsupported("个人空间")),
            ReplySegmentKind::Topic => seg.topic.clone().map(Link::Search),
            ReplySegmentKind::Timestamp => seg.seek_seconds.map(Link::Seek),
            ReplySegmentKind::Link | ReplySegmentKind::Note => match seg.action {
                ReplyTapAction::None => None,
                ReplyTapAction::Archive => Some(
                    bili_protocol::bvid::video_bvid_from_input(&seg.target)
                        .map_or(Link::Unsupported("这种稿件链接"), Link::Video),
                ),
                ReplyTapAction::Search => Some(Link::Search(seg.target.clone())),
                ReplyTapAction::Webview => Some(Link::Unsupported("网页")),
                ReplyTapAction::Article => Some(Link::Unsupported("专栏")),
                ReplyTapAction::Opus => Some(Link::Unsupported("图文动态")),
                ReplyTapAction::Scheme => Some(Link::Unsupported("站内跳转")),
            },
        };
        match target {
            Some(t) => out.push(link_span(s, t, &seg.text)),
            None => out.push(plain(&seg.text)),
        }
    }
}

fn link_span(s: &mut State, target: Link, text: &str) -> Span {
    let index = s.links.len();
    s.links.push(target);
    Span::Text {
        text: text.to_owned(),
        link: Some(index),
        bold: false,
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
        Link::Unsupported(what) => eprintln!("[reply] {what}还没迁到 Slint，先不跳"),
    }
}

// ─────────────────────────── 重排 ───────────────────────────

/// 界面报来正文宽度。变了才重排（只排带表情的行）。
fn resize(width: f32) {
    with_state(|s| {
        if width <= 0.0 || (width - s.width).abs() < 0.5 {
            return;
        }
        s.width = width;
        for (model, src) in [(&s.items, &s.main_src), (&s.thread_items, &s.thread_src)] {
            for (i, src) in src.iter().enumerate() {
                if let Some(mut r) = model.row_data(i)
                    && relayout_row(s, &mut r, src)
                {
                    model.set_row_data(i, r);
                }
            }
        }
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<ReplyFeed>();
            let mut root = ui.get_thread_root();
            if relayout_row(s, &mut root, &s.root_src) {
                ui.set_thread_root(root);
            }
        }
    });
}

/// 按当前宽度重排一行；正文本身变了（要换掉这一行）时返回 `true`。预览就地改。
fn relayout_row(s: &State, row: &mut ReplyRow, src: &RowSrc) -> bool {
    let width = s.text_width();
    for (i, spans) in src.previews.iter().enumerate() {
        if let Some(spans) = spans {
            row.previews.set_row_data(i, preview(s, spans, width));
        }
    }
    let Some(spans) = &src.message else {
        return false;
    };
    let flow = inline_flow::layout(spans, FONT_SIZE, width, None);
    row.flow = pieces(s, &flow);
    row.flow_height = flow.height;
    true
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
                    .map(|e| image_url::thumbnail(&e.display_url, FACE_QUALITY)),
            );
            urls.extend(
                c.pictures
                    .iter()
                    .map(|p| image_url::thumbnail(&p.img_src, FACE_QUALITY)),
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
    paint_pieces(&row.flow, url, image);
    for p in row.previews.iter() {
        paint_pieces(&p.flow, url, image);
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

fn paint_pieces(model: &ModelRc<FlowPiece>, url: &str, image: &Image) {
    for i in 0..model.row_count() {
        if let Some(mut p) = model.row_data(i)
            && p.url.as_str() == url
        {
            p.emote = image.clone();
            model.set_row_data(i, p);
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
