//! 私信详情①：消息列表、各类消息卡片、翻页与已读（#556，EPIC #354 模块 8）。
//!
//! 对应基线 `WhisperDetailPage`（列表部分）、`WhisperDetailController`、
//! `ChatItem`。取数在 `bili_api::grpc_im::fetch_session_msgs`，已读在
//! `bili_api::msg::ack_session`；消息内容解析与点开去哪在 `bili_domain::im_content`
//! （#550），已读位点、翻页游标、撤回过滤、已撤回 / 自动回复判定在
//! `bili_domain::im`，时间在 `bili_core::display_format::chat_date`。这里只管
//! 什么时候取、把结果摆到界面上、按去向分发点击。
//!
//! - **入口**：消息页点私聊、「⋮」菜单的 UP 主小助手（没有对方 mid，不显示
//!   输入区，同基线）、UP 主空间的「私信」按钮（登录才响应）。压栈记对方 mid，
//!   返回到别人的私信详情时按记住的入口参数重开。
//! - **翻页与已读**：首屏不带游标；之后按上一页最老那条的 seqno 往前翻。首屏
//!   成功且有已读位点就标记已读，失败只提示。回到消息页时刷新会话列表（基线
//!   `onReturn`），未读随之清掉。
//! - **会话设置**（#558）在 [`super::setting`]。
//! - **还没迁移的去处**（点了提示）：看大图。番剧卡进番剧详情播放页（#904）。直播卡
//!   进直播间（#566）。
//! - **发送与消息菜单**（#557）在 [`send`]。
//!
//! 与基线不同：表情没有点按的大图提示；加载更多失败时顶上显示「加载失败，点击
//! 重试」（基线什么也不显示）。
//!
//! 调试：`KK_NAV=…:whisper-chat=<mid>` 打开和某人的私信，`whisper-chat-open=n[,k]`
//! 点第 n 条（第 k 个跳转 / 子卡），`whisper-chat-more` 加载更早的；
//! `KK_CHAT_FIXTURE=<json>`（`[{msg_type, content}]`，如
//! `rust/crates/bili-api/tests/fixtures/grpc_im/msg_contents.json`）不联网摆一页
//! （奇数条算自己发的）。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::{display_format, image_url};
use bili_domain::im::{ImMessage, ImMessagePage, MsgKind};
use bili_domain::im_content::{MsgTarget, MsgTargetKind, TextSegment, TextSegmentKind};
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::{Covers, Pixels};
use crate::reply_text::{self, Span};
use crate::retry::LoadError;
use crate::session::Session;
use crate::slots::SlotList;
mod send;

use crate::{AppWindow, ChatNotifyLine, ChatRow, ChatSubCard, FeedPhase, FooterPhase, WhisperChat};

/// 私信详情的页号（`app.slint` 的 `page`）。
pub const PAGE: i32 = 61;

/// 记住最近几个入口参数，返回到别人的私信详情时重开用。
const RECENT: usize = 8;

/// 表情边长：协议的倍数 × 22（基线 `seg.emoteSize * 22.0`）。
const EMOTE_UNIT: f32 = 22.;

/// 图片消息最宽 220（基线 `math.min(220.0, pic.width)`）。
const PIC_MAX: f64 = 220.;

/// 没量过的消息先按多高占位，逻辑像素（带时间的一行气泡大约这么高）。
const ROW_ESTIMATE: f32 = 80.;

/// 可见区上下各多摆多远，逻辑像素。
const ROW_OVERSCAN: f32 = 300.;

/// 相邻两条消息的间距（同改虚拟化之前那个 `VerticalLayout` 的 `spacing`）。
const ROW_SPACING: f32 = 12.;

/// 进私信详情带的参数（基线 `Get.arguments`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer {
    pub talker_id: i64,
    pub name: String,
    pub face: Option<String>,
    /// 对方 mid。没有时不显示输入区（UP 主小助手）。
    pub mid: Option<i64>,
    pub live: bool,
}

/// 一行要取的图在哪。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Slot {
    Pic,
    Cover,
    Covers(usize),
    Sub(usize),
    Emote,
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    covers: Arc<Covers>,
    peer: Option<Peer>,
    recent: Vec<Peer>,
    /// 显示顺序：旧的在前（接口给的是新的在前）。
    msgs: Vec<ImMessage>,
    rows: Rc<SlotList<ChatRow>>,
    cursor: Option<i64>,
    end: bool,
    phase: FeedPhase,
    error: String,
    footer: FooterPhase,
    footer_error: String,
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

fn window() -> Option<AppWindow> {
    with_state(|s| s.window.upgrade()).flatten()
}

fn toast(text: &str) {
    if let Some(app) = window() {
        crate::toast::show(&app, text, false);
    }
}

fn not_migrated(what: &str) {
    toast(&format!("「{what}」还没迁移到这个版本"));
}

/// 接到窗口上（`whisper::install` 调）。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let ui = app.global::<WhisperChat>();
    let rows = slot_list(app);
    ui.set_items(rows.source());
    ui.set_bubble_slots(rows.rows(0));
    ui.set_bubble_spots(rows.spots(0));
    ui.set_card_slots(rows.rows(1));
    ui.set_card_spots(rows.spots(1));
    // 这两个不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    ui.on_arrange({
        let rows = rows.clone();
        move |view, fresh| rows.arrange(&view, fresh)
    });
    ui.on_sized({
        let rows = rows.clone();
        move |sized, fresh| rows.sized(&sized, fresh)
    });
    ui.on_face_clicked(face_clicked);
    // 会话设置（#558）。
    ui.on_settings(|| {
        if let Some(talker) = with_state(|s| s.peer.as_ref().map(|p| p.talker_id)).flatten() {
            super::setting::open(talker);
        }
    });
    ui.on_refresh(refresh);
    ui.on_load_more(|| load(false));
    ui.on_retry(retry);
    ui.on_open(open_item);
    // 消息正文里的链接：基线 `routePushFromUrl(seg.text)`。
    ui.on_link(|_, url| crate::link::push_from_url(url.as_str()));
    send::install(&ui);
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        session,
        covers,
        peer: None,
        recent: Vec::new(),
        msgs: Vec::new(),
        rows,
        cursor: None,
        end: false,
        phase: FeedPhase::Loading,
        error: String::new(),
        footer: FooterPhase::Idle,
        footer_error: String::new(),
        loading: false,
        generation: 0,
        scroll_token: 0,
    }));
}

/// 消息列表的数据与槽位（#938）。两池：气泡（正文、图片、分享卡、专栏卡）与占整行的
/// 卡片 / 提示条，见 `ChatSlots`。
fn slot_list(app: &AppWindow) -> Rc<SlotList<ChatRow>> {
    let weak = app.as_weak();
    Rc::new(SlotList::new(
        virtual_list::Config {
            spacing: ROW_SPACING,
            ..virtual_list::Config::measured(ROW_ESTIMATE, ROW_OVERSCAN)
        },
        2,
        |r: &ChatRow| usize::from(!(r.kind <= 2 || r.kind == 4)),
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<WhisperChat>().set_slot_extent(extent);
            }
        },
    ))
}

// ------------------------------------------------------------------ 打开

/// 进和某人的私信（压栈）。
pub fn open(peer: Peer) {
    let talker = peer.talker_id;
    show(peer);
    crate::nav::open_chat(talker);
    load(true);
}

/// 返回到私信详情：还是同一个人就原样留着，否则按记住的参数重开。
pub fn restore(talker_id: i64) {
    let peer = with_state(|s| {
        if s.peer.as_ref().is_some_and(|p| p.talker_id == talker_id) {
            return None;
        }
        s.recent.iter().find(|p| p.talker_id == talker_id).cloned()
    })
    .flatten();
    if let Some(peer) = peer {
        show(peer);
        load(true);
    }
}

/// UP 主空间的「私信」按钮（基线 `UserInfoCard`：登录了才响应）。
pub fn open_from_space(mid: i64, name: String, face: Option<String>, live: bool) {
    let on = with_state(|s| s.session.main_account().is_some()).unwrap_or(false);
    if !on {
        return;
    }
    open(Peer {
        talker_id: mid,
        name,
        face,
        mid: Some(mid),
        live,
    });
}

/// 换成这个人：清列表、摆顶栏、取头像。
fn show(peer: Peer) {
    with_state(|s| {
        reset(s);
        s.recent.retain(|p| p.talker_id != peer.talker_id);
        s.recent.push(peer.clone());
        if s.recent.len() > RECENT {
            s.recent.remove(0);
        }
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<WhisperChat>();
            send::reset(&ui);
            ui.set_name(peer.name.as_str().into());
            ui.set_face(Image::default());
            ui.set_live(peer.live);
            ui.set_can_send(peer.mid.is_some());
        }
        let face = thumb(peer.face.as_deref());
        s.peer = Some(peer);
        publish(s);
        if face.is_empty() {
            return;
        }
        if let Some(px) = s.covers.cached(&face) {
            put_face(s, px);
            return;
        }
        let (covers, talker) = (s.covers.clone(), s.peer.as_ref().map(|p| p.talker_id));
        s.rt.spawn(async move {
            if let Some(px) = covers.load(&face).await {
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| {
                        if s.peer.as_ref().map(|p| p.talker_id) == talker {
                            put_face(s, px);
                        }
                    });
                });
            }
        });
    });
}

fn put_face(s: &State, px: Pixels) {
    if let Some(app) = s.window.upgrade() {
        app.global::<WhisperChat>().set_face(Image::from_rgba8(px));
    }
}

fn reset(s: &mut State) {
    s.generation += 1;
    s.scroll_token = s.scroll_token.wrapping_add(1);
    s.msgs.clear();
    s.rows.clear();
    s.cursor = None;
    s.end = false;
    s.phase = FeedPhase::Loading;
    s.error.clear();
    s.footer = FooterPhase::Idle;
    s.footer_error.clear();
    s.loading = false;
}

fn refresh() {
    let on = with_state(|s| {
        if s.peer.is_none() {
            return false;
        }
        reset(s);
        publish(s);
        true
    })
    .unwrap_or(false);
    if on {
        load(true);
    }
}

fn retry() {
    let fresh = with_state(|s| {
        if s.phase == FeedPhase::Ready && !s.msgs.is_empty() {
            s.footer = FooterPhase::Idle;
            false
        } else {
            true
        }
    })
    .unwrap_or(true);
    if fresh {
        refresh();
    } else {
        load(false);
    }
}

fn publish(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<WhisperChat>();
    ui.set_phase(s.phase);
    ui.set_error(s.error.as_str().into());
    ui.set_footer(s.footer);
    ui.set_footer_error(s.footer_error.as_str().into());
    ui.set_scroll_token(s.scroll_token);
}

// ------------------------------------------------------------------ 取数

fn load(fresh: bool) {
    let job = with_state(|s| {
        let talker = s.peer.as_ref()?.talker_id;
        if s.loading {
            return None;
        }
        if !fresh && (s.end || s.phase != FeedPhase::Ready || s.footer != FooterPhase::Idle) {
            return None;
        }
        s.loading = true;
        if !fresh {
            s.footer = FooterPhase::Loading;
        }
        publish(s);
        let cursor = if fresh { None } else { s.cursor };
        Some((
            talker,
            cursor,
            s.generation,
            s.rt.clone(),
            s.session.clone(),
        ))
    })
    .flatten();
    let Some((talker, cursor, generation, rt, session)) = job else {
        return;
    };
    if let Some(page) = fixture_page() {
        loaded(generation, fresh, Ok(page));
        return;
    }
    rt.spawn(async move {
        let result = crate::retry::auto_retry(
            "私信消息",
            fresh,
            |p: &ImMessagePage| p.messages.iter().all(|m| m.kind == MsgKind::DrawBack),
            || {
                let session = session.clone();
                async move {
                    let anon = session.get().await;
                    let ctx = session.grpc_context(&anon);
                    let transport = ReqwestTransport::new(TransportConfig::default());
                    Ok::<_, LoadError>(
                        bili_api::grpc_im::fetch_session_msgs(&transport, &ctx, talker, cursor)
                            .await?,
                    )
                }
            },
        )
        .await;
        // 首屏按最新那条标记已读（基线 `customGetData`，与翻页游标分开）。
        if cursor.is_none()
            && let Ok(seqno) = result.as_ref().map(ImMessagePage::read_seqno)
            && let Some(seqno) = seqno
        {
            ack(session.clone(), talker, seqno).await;
        }
        let _ = slint::invoke_from_event_loop(move || loaded(generation, fresh, result));
    });
}

/// 标记已读；失败只提示（基线 `ackSessionMsg` 的 `res.toast()`）。
async fn ack(session: Arc<Session>, talker: i64, seqno: i64) {
    let result = async {
        let (ctx, csrf, mixin, wts) = super::signed(&session).await?;
        let transport = ReqwestTransport::new(TransportConfig::default());
        bili_api::msg::ack_session(&transport, &ctx, talker, seqno, &csrf, &mixin, wts).await
    }
    .await;
    if let Err(e) = result {
        let msg = e.detail().to_owned();
        let _ = slint::invoke_from_event_loop(move || toast(&msg));
    }
}

fn loaded(generation: u64, fresh: bool, result: Result<ImMessagePage, LoadError>) {
    with_state(|s| {
        if s.generation != generation {
            return;
        }
        s.loading = false;
        match result {
            Ok(page) => {
                // 游标在滤掉撤回之前取；空页沿用旧游标（基线 `customHandleResponse`）。
                if let Some(c) = page.cursor() {
                    s.cursor = Some(c);
                }
                if !page.has_more {
                    s.end = true;
                }
                if fresh {
                    s.msgs.clear();
                    s.rows.clear();
                }
                let mut visible = page.into_visible();
                if visible.is_empty() {
                    s.end = true;
                }
                // 接口新的在前，显示旧的在前；更早的一页插到最前面。
                visible.reverse();
                let me = s.session.main_account().and_then(|a| a.mid());
                let (now, off) = clock();
                let rows: Vec<ChatRow> = visible.iter().map(|m| row(m, me, now, off)).collect();
                let added = rows.len();
                // 插在最前、看着的那条不动（翻页时用户正停在顶上附近）。
                s.rows.prepend(rows);
                visible.append(&mut s.msgs);
                s.msgs = visible;
                s.phase = FeedPhase::Ready;
                s.error.clear();
                s.footer = FooterPhase::Idle;
                load_images(s, 0..added);
            }
            Err(e) => {
                if fresh || s.msgs.is_empty() {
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

fn clock() -> (i64, i64) {
    let now = chrono::Local::now();
    (now.timestamp(), i64::from(now.offset().local_minus_utc()))
}

fn thumb(url: Option<&str>) -> String {
    url.filter(|u| !u.is_empty())
        .map(|u| image_url::thumbnail(u, image_url::DEFAULT_QUALITY))
        .unwrap_or_default()
}

// ------------------------------------------------------------------ 一行

fn spans(segments: &[TextSegment]) -> Vec<Span> {
    segments
        .iter()
        .map(|seg| match seg.kind {
            TextSegmentKind::Plain => Span {
                text: seg.text.clone(),
                ..Span::default()
            },
            TextSegmentKind::Link => Span {
                text: seg.text.clone(),
                link: seg.text.clone(),
                ..Span::default()
            },
            TextSegmentKind::Emote => {
                #[allow(clippy::cast_precision_loss)]
                let size = seg.emote_size as f32 * EMOTE_UNIT;
                Span::emote(seg.emote_url.clone().unwrap_or_default(), size)
            }
        })
        .collect()
}

/// 基线 `ImMsgKind` 的枚举名（兜底文案里显示）。
fn kind_name(kind: MsgKind) -> &'static str {
    match kind {
        MsgKind::Text => "text",
        MsgKind::Picture => "picture",
        MsgKind::DrawBack => "drawBack",
        MsgKind::ShareV2 => "shareV2",
        MsgKind::NotifyMsg => "notifyMsg",
        MsgKind::VideoCard => "videoCard",
        MsgKind::ArticleCard => "articleCard",
        MsgKind::PictureCard => "pictureCard",
        MsgKind::CommonShareCard => "commonShareCard",
        MsgKind::TipMessage => "tipMessage",
        MsgKind::Unnamed16 => "unnamed16",
        MsgKind::Unsupported => "unsupported",
    }
}

/// 兜底：原样显示 `content`（粗体），解析失败时附上种类与错误（基线 `def`）。
fn fallback(m: &ImMessage, err: Option<&str>) -> Vec<Span> {
    let mut text = m.content.clone();
    if let Some(err) = err {
        text.push_str(&format!(
            "\n\ntype: {}({})\nerr: {err}",
            kind_name(m.kind),
            m.msg_type
        ));
    }
    vec![Span {
        text,
        bold: true,
        ..Span::default()
    }]
}

/// 一条消息 → 一行（基线 `ChatItem`）。图后面再填。
fn row(m: &ImMessage, me: Option<i64>, now: i64, off: i64) -> ChatRow {
    let body = &m.body;
    let mut r = ChatRow {
        time: display_format::chat_date(m.timestamp, now, off).into(),
        owner: me == Some(m.sender_uid),
        revoked: m.revoked(),
        auto_reply: m.auto_reply(),
        ..ChatRow::default()
    };
    let text = |r: &mut ChatRow, v: Vec<Span>| r.text = reply_text::model(v);
    if body.fallback {
        text(&mut r, fallback(m, body.error.as_deref()));
        return r;
    }
    match m.kind {
        MsgKind::Text => text(&mut r, spans(&body.text)),
        MsgKind::Picture => {
            if let Some(p) = &body.picture {
                r.kind = 1;
                let w = PIC_MAX.min(p.width);
                let ratio = if p.width > 0. { p.height / p.width } else { 1. };
                #[allow(clippy::cast_possible_truncation)]
                {
                    r.pic_w = w.max(0.) as f32;
                    r.pic_h = (w * ratio).max(0.) as f32;
                }
            }
        }
        MsgKind::ShareV2 | MsgKind::CommonShareCard => {
            if let Some(c) = &body.card {
                r.kind = 2;
                r.has_title = true;
                r.title = c.title.clone().unwrap_or_default().into();
                // 直播分享卡（14）基线不画 headline。
                if m.kind == MsgKind::ShareV2 {
                    r.headline = c.headline.clone().unwrap_or_default().into();
                }
                r.subtitle = c.subtitle.clone().unwrap_or_default().into();
            }
        }
        MsgKind::VideoCard => {
            if let Some(c) = &body.card {
                r.kind = 3;
                r.title = c.title.clone().unwrap_or_default().into();
                r.invalid = c.invalid;
                r.duration = c.duration.clone().unwrap_or_default().into();
                text(&mut r, spans(&c.attach));
            }
        }
        MsgKind::ArticleCard => {
            if let Some(c) = &body.card {
                r.kind = 4;
                r.covers = ModelRc::new(VecModel::from(vec![Image::default(); c.covers.len()]));
                r.has_title = c.title.is_some();
                r.title = c.title.clone().unwrap_or_default().into();
                r.summary = c.summary.clone().unwrap_or_default().into();
            }
        }
        MsgKind::NotifyMsg => {
            if let Some(n) = &body.notify {
                r.kind = 5;
                r.title = n.title.as_str().into();
                r.notify_text = n.text.clone().unwrap_or_default().into();
                let lines: Vec<ChatNotifyLine> = n
                    .modules
                    .iter()
                    .map(|l| ChatNotifyLine {
                        title: l.title.as_str().into(),
                        detail: l.detail.as_str().into(),
                    })
                    .collect();
                r.notify_lines = ModelRc::new(VecModel::from(lines));
                let jumps: Vec<slint::SharedString> = n
                    .jumps
                    .iter()
                    .map(|j| j.text.as_deref().unwrap_or("查看详情").into())
                    .collect();
                r.jumps = ModelRc::new(VecModel::from(jumps));
            }
        }
        MsgKind::PictureCard => {
            if body.picture_card.is_some() {
                r.kind = 6;
            }
        }
        MsgKind::TipMessage => {
            if let Some(t) = &body.tip {
                r.kind = 7;
                r.tip = t.as_str().into();
            }
        }
        MsgKind::Unnamed16 => {
            if let Some(c) = &body.multi_card {
                r.kind = 8;
                r.title = c.main_title.as_str().into();
                let subs: Vec<ChatSubCard> = c
                    .sub_cards
                    .iter()
                    .map(|sub| ChatSubCard {
                        cover: Image::default(),
                        field1: sub.field1.as_str().into(),
                        field2: sub.field2.as_str().into(),
                        field3: sub.field3.as_str().into(),
                    })
                    .collect();
                r.subs = ModelRc::new(VecModel::from(subs));
            }
        }
        // 撤回与不支持的种类走兜底（基线 `def(textColor)`，不带错误）。
        MsgKind::DrawBack | MsgKind::Unsupported => text(&mut r, fallback(m, None)),
    }
    // 有内容却没对上分支（缺了该有的那一块）：同兜底。
    if r.kind == 0 && r.text.row_count() == 0 {
        text(&mut r, fallback(m, None));
    }
    r
}

/// 一条消息要取的图：（地址, 放在哪）。
fn images(m: &ImMessage) -> Vec<(String, Slot)> {
    let body = &m.body;
    let mut out = Vec::new();
    if body.fallback {
        return out;
    }
    let emotes = |segs: &[TextSegment], out: &mut Vec<(String, Slot)>| {
        for seg in segs {
            if let Some(url) = seg.emote_url.as_ref().filter(|u| !u.is_empty())
                && !out.iter().any(|(u, _)| u == url)
            {
                out.push((url.clone(), Slot::Emote));
            }
        }
    };
    match m.kind {
        MsgKind::Text => emotes(&body.text, &mut out),
        MsgKind::Picture => {
            if let Some(p) = &body.picture {
                out.push((thumb(Some(&p.url)), Slot::Pic));
            }
        }
        MsgKind::ShareV2 | MsgKind::CommonShareCard => {
            if let Some(c) = &body.card {
                out.push((thumb(c.cover.as_deref()), Slot::Cover));
            }
        }
        MsgKind::VideoCard => {
            if let Some(c) = &body.card {
                out.push((thumb(c.cover.as_deref()), Slot::Cover));
                emotes(&c.attach, &mut out);
            }
        }
        MsgKind::ArticleCard => {
            if let Some(c) = &body.card {
                for (i, u) in c.covers.iter().enumerate() {
                    out.push((thumb(Some(u)), Slot::Covers(i)));
                }
            }
        }
        MsgKind::PictureCard => {
            if let Some(c) = &body.picture_card {
                out.push((thumb(c.pic_url.as_deref()), Slot::Pic));
            }
        }
        MsgKind::Unnamed16 => {
            if let Some(c) = &body.multi_card {
                for (i, sub) in c.sub_cards.iter().enumerate() {
                    out.push((thumb(sub.cover.as_deref()), Slot::Sub(i)));
                }
            }
        }
        _ => {}
    }
    out.retain(|(u, _)| !u.is_empty());
    out
}

/// 取 `range` 这几行的图。缓存命中时直接用手上已借的 state 摆（重入坑）。
fn load_images(s: &State, range: std::ops::Range<usize>) {
    let generation = s.generation;
    for i in range {
        let Some(m) = s.msgs.get(i) else { continue };
        let key = m.msg_key;
        for (url, slot) in images(m) {
            if let Some(px) = s.covers.cached(&url) {
                put_image(s, key, &url, &slot, px);
                continue;
            }
            let covers = s.covers.clone();
            s.rt.spawn(async move {
                if let Some(px) = covers.load(&url).await {
                    let _ = slint::invoke_from_event_loop(move || {
                        with_state(|s| {
                            if s.generation == generation {
                                put_image(s, key, &url, &slot, px);
                            }
                        });
                    });
                }
            });
        }
    }
}

/// 按 msg_key 找行（翻页往前插会挪下标）。
fn put_image(s: &State, key: i64, url: &str, slot: &Slot, px: Pixels) {
    let Some(i) = s.msgs.iter().position(|m| m.msg_key == key) else {
        return;
    };
    let Some(mut r) = s.rows.row_data(i) else {
        return;
    };
    let (w, h) = (px.width(), px.height());
    let image = Image::from_rgba8(px);
    match slot {
        Slot::Pic => {
            r.pic = image;
            if r.kind == 6 && w > 0 {
                #[allow(clippy::cast_precision_loss)]
                {
                    r.pic_ratio = h as f32 / w as f32;
                }
            }
        }
        Slot::Cover => r.cover = image,
        Slot::Covers(k) => {
            r.covers.set_row_data(*k, image);
            return;
        }
        Slot::Sub(k) => {
            if let Some(mut sub) = r.subs.row_data(*k) {
                sub.cover = image;
                r.subs.set_row_data(*k, sub);
            }
            return;
        }
        Slot::Emote => {
            reply_text::paint(&r.text, url, &image);
            return;
        }
    }
    s.rows.set_row_data(i, r);
}

// ------------------------------------------------------------------ 点开

fn face_clicked() {
    if let Some(mid) = with_state(|s| s.peer.as_ref().and_then(|p| p.mid)).flatten() {
        crate::nav::open_space(mid);
    }
}

/// 第 `i` 行（第 `k` 个跳转 / 子卡，-1 是整张卡）去哪。
fn target_of(m: &ImMessage, k: i32) -> Option<MsgTarget> {
    let body = &m.body;
    let k = usize::try_from(k).ok();
    match m.kind {
        MsgKind::Picture => body.picture.as_ref().map(|p| p.target.clone()),
        MsgKind::ShareV2 | MsgKind::CommonShareCard | MsgKind::VideoCard | MsgKind::ArticleCard => {
            body.card.as_ref().map(|c| c.target.clone())
        }
        MsgKind::NotifyMsg => body
            .notify
            .as_ref()
            .and_then(|n| n.jumps.get(k?))
            .map(|j| j.target.clone()),
        MsgKind::PictureCard => body.picture_card.as_ref().map(|c| c.target.clone()),
        MsgKind::Unnamed16 => body
            .multi_card
            .as_ref()
            .and_then(|c| c.sub_cards.get(k?))
            .map(|c| c.target.clone()),
        _ => None,
    }
}

fn open_item(i: i32, k: i32) {
    let target = with_state(|s| {
        let m = s.msgs.get(usize::try_from(i).ok()?)?;
        target_of(m, k)
    })
    .flatten();
    if let Some(t) = target {
        open_target(&t);
    }
}

/// 按 Rust 给的去向分发（基线 `ChatItem.openTarget`）。
fn open_target(t: &MsgTarget) {
    match t.kind {
        MsgTargetKind::None => {}
        // 基线 bvid 缺时只提示一句 "null"。
        MsgTargetKind::Video => match t.bvid.as_deref() {
            Some(bvid) => crate::nav::open_video(bvid),
            None => toast("null"),
        },
        MsgTargetKind::Dynamic => {
            if let Some(id) = &t.id {
                crate::dyn_detail::open_id(id);
            }
        }
        MsgTargetKind::DynamicRid => {
            if let Some(rid) = t.id.as_deref().and_then(|v| v.parse().ok()) {
                crate::dyn_detail::open_rid(rid, 2);
            }
        }
        MsgTargetKind::Article => {
            if let Some(id) = &t.id {
                crate::article::open(bili_domain::article::ArticleKind::Read, id);
            }
        }
        // 基线 `viewPgc(epId: content['id'])`（#904）。
        MsgTargetKind::Pgc => crate::nav::open_pgc(None, t.num_id, None),
        MsgTargetKind::LiveRoom => {
            if let Some(room) = t.num_id {
                crate::live_room::open_live_room(room);
            }
        }
        MsgTargetKind::Scheme => crate::link::push_opt(t.url.as_deref()),
        // 基线 `handleWebview`。
        MsgTargetKind::Web => {
            toast("未匹配到 BV 号");
            crate::link::handle_webview_opt(t.url.as_deref());
        }
        MsgTargetKind::Image => not_migrated("看大图"),
        MsgTargetKind::UnsupportedShare => toast(&format!(
            "unsupported source type: {}",
            t.source.as_deref().unwrap_or("null")
        )),
    }
}

// ------------------------------------------------------------------ 调试

/// `KK_CHAT_FIXTURE`：不联网摆一页（只首屏，且只在调试构建里认）。
fn fixture_page() -> Option<ImMessagePage> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let path = std::env::var("KK_CHAT_FIXTURE").ok()?;
    let text = std::fs::read_to_string(&path)
        .map_err(|e| eprintln!("[chat] 读不到 {path}：{e}"))
        .ok()?;
    let cases: Vec<serde_json::Value> = serde_json::from_str(&text)
        .map_err(|e| eprintln!("[chat] {path} 不是 JSON 数组：{e}"))
        .ok()?;
    let me = with_state(|s| s.session.main_account().and_then(|a| a.mid()))
        .flatten()
        .unwrap_or(1);
    let segmenter = bili_domain::im_content::TextSegmenter::new(&[]);
    let now = chrono::Utc::now().timestamp();
    let n = i64::try_from(cases.len()).unwrap_or(0);
    let messages = cases
        .iter()
        .zip(0_i64..)
        .map(|(c, i)| {
            let msg_type = c["msg_type"]
                .as_i64()
                .and_then(|v| i32::try_from(v).ok())
                .unwrap_or(1);
            let content = c["content"].as_str().unwrap_or_default().to_owned();
            let kind = bili_domain::im::msg_kind(msg_type);
            ImMessage {
                sender_uid: if i % 2 == 1 { me } else { 2 },
                msg_type,
                kind,
                msg_key: i + 1,
                msg_seqno: n - i,
                timestamp: now - i * 40_000,
                body: bili_api::im_content::parse_body(kind, &content, &segmenter),
                content,
                ..ImMessage::default()
            }
        })
        .collect();
    Some(ImMessagePage {
        messages,
        has_more: false,
        ..ImMessagePage::default()
    })
}

/// `whisper-chat…` 调试动作（`rest` 是去掉 `whisper-chat` 之后的部分）。
pub fn debug_run(rest: &str) {
    if let Some(v) = rest.strip_prefix('=') {
        let Ok(mid) = v.trim().parse::<i64>() else {
            return;
        };
        open(Peer {
            talker_id: mid,
            name: format!("UID {mid}"),
            face: None,
            mid: Some(mid),
            live: false,
        });
    } else if rest == "-more" {
        load(false);
    } else if let Some(v) = rest.strip_prefix("-open=") {
        let mut it = v.split(',').filter_map(|x| x.trim().parse::<i32>().ok());
        if let Some(i) = it.next() {
            open_item(i, it.next().unwrap_or(-1));
        }
    } else if !send::debug_run(rest) {
        eprintln!("[chat] 不认识的调试动作：whisper-chat{rest}");
    }
}

/// 返回键先关的叠层（菜单、举报面板、上传 / 发送遮罩），见 [`send`]。
pub fn overlay_open() -> bool {
    send::overlay_open()
}

pub fn close_overlay() {
    send::close_overlay();
}
