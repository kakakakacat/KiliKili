//! 直播间④（#569）：发弹幕、直播表情与点赞。
//!
//! 对应基线 `v0.1.0:lib/pages/live_room/send_danmaku/view.dart`（`LiveSendDmPanel`）、
//! `v0.1.0:lib/pages/live_emote/`（`LiveEmotePanel` 与它的控制器）和
//! `v0.1.0:lib/pages/live_room/controller.dart` 的 `onSendDanmaku` / `onAtUser` /
//! `onLikeTapDown` / `onLikeTapUp` / `onLike`。规则都在 Rust 业务 crate：
//!
//! - **拼装**：草稿（@ 段 + 正文）交给 `bili_core::live_message::assemble_send`
//!   （#565），@ 段的 mid 不是整数时不发（基线 `int.parse` 抛异常）。
//! - **发送**：`bili_api::live_write::send_msg_request`（#563，查询串 WBI 签名，
//!   主账号）。成功关面板、清草稿、提示「发送成功」；失败提示原文、草稿留着。
//! - **表情**：面板每次打开后第一次显示表情时取 `fetch_emoticons`（基线控制器
//!   随面板建、随面板删）。`pkg_type == 3` 的普通表情把 `emoji` 文本插进正文，
//!   其他（大表情）直接发表情弹幕：`dm_type = 1`、`emoticonOptions = "[object Object]"`
//!   （基线原样）。
//! - **点赞**：按下累加次数、取消计时；松开时若没有在等的计时就排一个 800ms 的，
//!   到点一次上报 `like_report_request`（「记录观看」槽位），提示「点赞成功」或
//!   原文，次数清零。
//! - **未登录**：发弹幕、点赞提示「账号未登录」（基线 `toastNotLogin`）。基线在
//!   调试版里放行（`kReleaseMode` / `kDebugMode`），这里同样只在 release 构建里拦。
//!
//! 草稿关面板不丢；换房间清空（基线控制器 `onClose`）。离开直播间时关面板、停
//! 点赞计时（同 `onClose` 的 `cancelLikeTimer`），草稿留着回来接着用。
//!
//! 已知差异：@ 段在 Slint 里显示成输入框前的一块，点它去掉（基线是富文本里的一段，
//! 退格删）；普通表情插在正文末尾、显示为 `[文本]`（基线插在光标处并显示成图）。
//!
//! 调试（`KK_NAV`）：`live-send` 打开面板，`live-send-emote` 直接打开表情面板，
//! `live-send-text=文本` 改草稿，`live-send-go` 发送，`live-emote-pack=n` 切到第 n 个
//! 表情包，`live-emote-pick=p,i` 点第 p 包第 i 个表情，`live-like=n` 连点 n 下，
//! `live-send-close` 关面板。

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::image_url;
use bili_core::live_message::{ComposeSegment, assemble_send};
use bili_domain::error::DomainError;
use bili_domain::live::LiveEmotePackage;
use bili_domain::live_danmaku::LiveDanmakuMessage;
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};

use super::{toast, window, with_state, write_context};
use crate::session::api;
use crate::slots::SlotList;
use crate::{AppWindow, LiveEmoteCell, LiveEmotePack, LiveSend};

/// 松开后多久上报点赞（基线 `Timer(const Duration(milliseconds: 800), onLike)`）。
const LIKE_DELAY: Duration = Duration::from_millis(800);

/// 表情弹幕的 `dm_type` 与 `emoticonOptions`（基线写死的值，原样照抄）。
const EMOTICON_DM_TYPE: i64 = 1;
const EMOTICON_OPTIONS: &str = "[object Object]";

/// 表情格的行距与列距，同 `live_send.slint` 的 `EmoteGrid` 算列数用的 8。
const EMOTE_GAP: f32 = 8.;

/// 表情格可见区上下各多摆多远，逻辑像素：约两行。
const EMOTE_OVERSCAN: f32 = 100.;

/// 普通表情包（插文字）的 `pkg_type`。
const PKG_TEXT: i64 = 3;

/// 基线 `kReleaseMode && !isLogin` / `kDebugMode || isLogin`：调试构建不拦未登录。
const LOGIN_GATE: bool = !cfg!(debug_assertions);

const NOT_LOGIN: &str = "账号未登录";

/// 草稿里的 @ 段（基线 `RichTextItem` 的 at 项）。
#[derive(Clone)]
struct AtSegment {
    /// 「@昵称 」。
    label: String,
    /// 对方 mid 的十进制串（基线 `rawText`）。
    raw: String,
    /// 那条弹幕的 id（基线 `id`）。
    dmid: String,
}

#[derive(Default)]
struct SendState {
    at: Option<AtSegment>,
    sending: bool,
    /// 表情包：每次打开面板后第一次显示表情时取（基线控制器随面板建）。
    emote_generation: u64,
    emote_requested: bool,
    packages: Vec<LiveEmotePackage>,
    /// 每个包的格子模型（图回来后就地换上）。
    cells: Vec<Rc<VecModel<LiveEmoteCell>>>,
    packs: Option<Rc<VecModel<LiveEmotePack>>>,
    /// 当前这一包的表情格，只摆可见区附近的几格（#938）。换包时整包换进来。
    grid: Option<Rc<SlotList<LiveEmoteCell>>>,
    /// `grid` 里装的是第几包。
    grid_pack: Option<usize>,
    images: HashMap<String, Image>,
    pending: HashSet<String>,
    like_count: i32,
    like_timer: Option<slint::Timer>,
}

crate::ui_local::ui_local! {
    static SEND: RefCell<SendState> = RefCell::new(SendState::default());
}

fn with_send<R>(f: impl FnOnce(&mut SendState) -> R) -> Option<R> {
    SEND.with(|cell| cell.try_borrow_mut().ok().map(|mut s| f(&mut s)))
}

pub(super) fn install(app: &AppWindow) {
    let g = app.global::<LiveSend>();
    let packs = Rc::new(VecModel::<LiveEmotePack>::default());
    g.set_packs(ModelRc::from(packs.clone()));
    // 格高随包变（按包里第一个表情的宽高），由界面经 `fixed-size` 报来，这里的 40
    // 只是报来之前的占位。
    let weak = app.as_weak();
    let grid = Rc::new(SlotList::new(
        virtual_list::Config {
            sizing: virtual_list::Sizing::Fixed(40.),
            lanes: 1,
            spacing: EMOTE_GAP,
            cross_spacing: EMOTE_GAP,
            overscan: EMOTE_OVERSCAN,
        },
        1,
        |_: &LiveEmoteCell| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<LiveSend>().set_emote_extent(extent);
            }
        },
    ));
    g.set_emote_slots(grid.rows(0));
    g.set_emote_spots(grid.spots(0));
    // 不经 `with_send`：界面建槽位的途中就会调到。
    let arrange = grid.clone();
    g.on_emote_arrange(move |view, fresh| arrange.arrange(&view, fresh));
    with_send(|s| {
        s.packs = Some(packs);
        s.grid = Some(grid);
    });
    g.on_open_panel(open);
    g.on_close(close);
    g.on_edited(|text| update_can_send(&text));
    g.on_send(send_draft);
    g.on_clear(clear);
    g.on_remove_at(remove_at);
    g.on_emote_toggle(emote_toggle);
    g.on_emote_select(select_pack);
    g.on_emote_pick(|p, i| {
        emote_pick(
            usize::try_from(p).unwrap_or(usize::MAX),
            usize::try_from(i).unwrap_or(usize::MAX),
        );
    });
    g.on_emote_reload(|| {
        with_send(|s| s.emote_requested = false);
        ensure_emotes();
    });
    g.on_like_press(like_press);
    g.on_like_release(like_release);
}

fn logged_in() -> bool {
    with_state(|s| s.self_mid.is_some()).unwrap_or(false)
}

/// 草稿能不能发（基线 `enablePublish`：`rawText.trim().isNotEmpty`，@ 段的 rawText
/// 是 mid，所以有 @ 就算有内容）。
fn can_send(text: &str, has_at: bool) -> bool {
    has_at || !text.trim().is_empty()
}

fn update_can_send(text: &str) {
    let has_at = with_send(|s| s.at.is_some()).unwrap_or(false);
    if let Some(app) = window() {
        app.global::<LiveSend>()
            .set_can_send(can_send(text, has_at));
    }
}

fn refresh_draft_ui() {
    let at = with_send(|s| s.at.clone()).flatten();
    if let Some(app) = window() {
        let g = app.global::<LiveSend>();
        g.set_at_name(at.as_ref().map(|a| a.label.as_str()).unwrap_or("").into());
        g.set_can_send(can_send(&g.get_text(), at.is_some()));
    }
}

// ─────────────────────────── 面板 ───────────────────────────

/// 打开发弹幕面板（基线 `onSendDanmaku`）。`from_emote` 为真时直接打开表情面板、
/// 不聚焦输入框。
pub(super) fn open(from_emote: bool) {
    if LOGIN_GATE && !logged_in() {
        toast(NOT_LOGIN);
        return;
    }
    let Some(app) = window() else { return };
    let g = app.global::<LiveSend>();
    if g.get_open() {
        return;
    }
    // 表情控制器随面板建：这次打开后第一次显示表情时重取。
    with_send(|s| {
        s.emote_requested = false;
        s.emote_generation += 1;
    });
    g.set_emote_open(from_emote);
    g.set_open(true);
    refresh_draft_ui();
    // 上游 `onSendDanmaku` 每次打开面板都 `getUserMedal()`：别处换过佩戴也能对上。
    super::medal::refresh(None);
    if from_emote {
        ensure_emotes();
    }
}

/// 关面板，草稿留着（基线 `onSave` 把编辑框里的段存回 `savedDanmaku`）。
pub(super) fn close() {
    if let Some(app) = window() {
        let g = app.global::<LiveSend>();
        g.set_open(false);
        g.set_emote_open(false);
    }
}

fn clear() {
    with_send(|s| s.at = None);
    if let Some(app) = window() {
        app.global::<LiveSend>().set_text(SharedString::new());
    }
    refresh_draft_ui();
}

fn remove_at() {
    with_send(|s| s.at = None);
    refresh_draft_ui();
}

/// 「@TA」（基线 `onAtUser`）：草稿换成只有一个 @ 段，然后打开面板。
pub(super) fn at_user(msg: &LiveDanmakuMessage) {
    with_send(|s| {
        s.at = Some(AtSegment {
            label: format!("@{} ", msg.name),
            raw: msg.mid.to_string(),
            dmid: msg.id.clone(),
        });
    });
    if let Some(app) = window() {
        app.global::<LiveSend>().set_text(SharedString::new());
    }
    refresh_draft_ui();
    open(false);
}

/// 换房间：清草稿、表情、点赞（基线控制器 `onClose`）。
pub(super) fn reset() {
    with_send(|s| {
        s.at = None;
        s.sending = false;
        s.emote_generation += 1;
        s.emote_requested = false;
        s.packages.clear();
        s.cells.clear();
        if let Some(p) = &s.packs {
            p.clear();
        }
        if let Some(grid) = &s.grid {
            grid.clear();
        }
        s.grid_pack = None;
        s.like_count = 0;
        s.like_timer = None;
    });
    if let Some(app) = window() {
        let g = app.global::<LiveSend>();
        g.set_text(SharedString::new());
        g.set_sending(false);
        g.set_like_count(0);
    }
    close();
    refresh_draft_ui();
}

/// 离开直播间：关面板、停点赞计时（基线 `cancelLikeTimer`），草稿留着。
pub(super) fn leave() {
    with_send(|s| {
        s.like_count = 0;
        s.like_timer = None;
    });
    if let Some(app) = window() {
        app.global::<LiveSend>().set_like_count(0);
    }
    close();
}

/// 返回键先关面板。
pub(super) fn close_top() -> bool {
    let open = window().is_some_and(|app| app.global::<LiveSend>().get_open());
    if open {
        close();
    }
    open
}

// ─────────────────────────── 发送 ───────────────────────────

/// 发草稿（基线 `onCustomPublish` 在 `message == null` 时的分支）。
fn send_draft() {
    let Some(app) = window() else { return };
    let text = app.global::<LiveSend>().get_text().to_string();
    let at = with_send(|s| s.at.clone()).flatten();
    let mut segments = Vec::with_capacity(2);
    if let Some(a) = &at {
        segments.push(ComposeSegment::At {
            raw: &a.raw,
            dmid: &a.dmid,
        });
    }
    segments.push(ComposeSegment::Text(&text));
    let Some(draft) = assemble_send(&segments) else {
        return;
    };
    post(Outgoing {
        msg: draft.msg,
        dm_type: None,
        emoticon_options: None,
        reply_mid: draft.reply_mid,
        reply_dmid: draft.reply_dmid,
    });
}

/// 一条要发的弹幕（基线 `RustLiveWrite.sendMsg` 的参数）。
struct Outgoing {
    msg: String,
    dm_type: Option<i64>,
    emoticon_options: Option<String>,
    reply_mid: i64,
    reply_dmid: String,
}

fn post(out: Outgoing) {
    // 基线 `onPublishThrottle`：发送中不再发。
    if with_send(|s| std::mem::replace(&mut s.sending, true)).unwrap_or(true) {
        return;
    }
    let job = with_state(|s| {
        Some((
            write_context(s, api::LIVE_SEND_MSG)?,
            s.rt.clone(),
            s.session.clone(),
            s.room_id,
            s.generation,
        ))
    })
    .flatten();
    let Some((ctx, rt, session, room_id, generation)) = job else {
        with_send(|s| s.sending = false);
        toast(NOT_LOGIN);
        return;
    };
    if let Some(app) = window() {
        app.global::<LiveSend>().set_sending(true);
    }
    rt.spawn(async move {
        let anon = session.get().await;
        let result = match anon.mixin_key.as_deref() {
            None | Some("") => Err("WBI 密钥获取失败，请稍后重试".to_owned()),
            Some(key) => {
                let now = chrono::Local::now().timestamp();
                let params = bili_api::live_write::LiveMsgParams {
                    room_id,
                    msg: out.msg,
                    dm_type: out.dm_type,
                    emoticon_options: out.emoticon_options,
                    reply_mid: out.reply_mid,
                    reply_dmid: out.reply_dmid,
                    rnd: now,
                };
                let prepared = bili_api::live_write::send_msg_request(&params, key, now);
                let transport = ReqwestTransport::new(TransportConfig::default());
                bili_api::live_write::send(&transport, &ctx, &prepared)
                    .await
                    .map_err(|e: DomainError| e.detail().to_owned())
            }
        };
        let _ = slint::invoke_from_event_loop(move || on_sent(generation, result));
    });
}

fn on_sent(generation: u64, result: Result<(), String>) {
    with_send(|s| s.sending = false);
    if let Some(app) = window() {
        app.global::<LiveSend>().set_sending(false);
    }
    // 换了房间：结果不再作数（面板与草稿已随换房间清掉）。
    if with_state(|s| s.generation != generation).unwrap_or(true) {
        return;
    }
    match result {
        Ok(()) => {
            close();
            clear();
            toast("发送成功");
        }
        Err(e) => toast(&e),
    }
}

// ─────────────────────────── 表情 ───────────────────────────

fn emote_toggle() {
    let Some(app) = window() else { return };
    let g = app.global::<LiveSend>();
    let on = !g.get_emote_open();
    g.set_emote_open(on);
    if on {
        ensure_emotes();
    }
}

/// 取表情包（基线 `LiveEmotePanelController.queryData`）。这次打开面板已经取过就不重取。
fn ensure_emotes() {
    let first = with_send(|s| !std::mem::replace(&mut s.emote_requested, true)).unwrap_or(false);
    if !first {
        return;
    }
    let Some(generation) = with_send(|s| {
        s.emote_generation += 1;
        s.emote_generation
    }) else {
        return;
    };
    let job = with_state(|s| (s.rt.clone(), s.session.clone(), s.room_id));
    let Some((rt, session, room_id)) = job else {
        return;
    };
    if let Some(app) = window() {
        let g = app.global::<LiveSend>();
        g.set_emote_phase(0);
        g.set_emote_error(SharedString::new());
    }
    rt.spawn(async move {
        let anon = session.get().await;
        let mut ctx = session.context(&anon, api::LIVE_EMOTICONS);
        bili_api::defaults::LIVE_BASE_URL.clone_into(&mut ctx.base_url);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result = bili_api::live::fetch_emoticons(&transport, &ctx, room_id).await;
        let _ = slint::invoke_from_event_loop(move || on_emotes(generation, result));
    });
}

/// 一个表情包的格子尺寸（基线 `LiveEmotePanel`：按包里第一个表情的宽高，
/// `fac = max(1, 边 / 80)`，格子 `fac × 40`、图 `fac × 38`）。
/// 返回 (格宽, 格高, 图宽, 图高)。
fn pack_metrics(pkg: &LiveEmotePackage) -> (f32, f32, f32, f32) {
    let fac = |v: Option<i64>| {
        #[allow(clippy::cast_precision_loss)] // 表情尺寸是几百以内的像素
        v.map_or(1.0, |v| (v as f32 / 80.0).max(1.0))
    };
    let first = pkg.emoticons.first();
    let w = fac(first.and_then(|e| e.width));
    let h = fac(first.and_then(|e| e.height));
    (w * 40.0, h * 40.0, w * 38.0, h * 38.0)
}

/// 表情图的地址（基线 `NetworkImgLayer(type: emote, quality: pkgType == 3 ? 1 : 80)`，
/// 质量再与全局图片质量取大）。
fn emote_url(raw: &str, pkg_type: Option<i64>) -> String {
    let q = if pkg_type == Some(PKG_TEXT) { 1 } else { 80 };
    image_url::thumbnail(raw, q.max(image_url::DEFAULT_QUALITY))
}

fn on_emotes(generation: u64, result: Result<Vec<LiveEmotePackage>, DomainError>) {
    if with_send(|s| s.emote_generation != generation).unwrap_or(true) {
        return;
    }
    let Some(app) = window() else { return };
    let g = app.global::<LiveSend>();
    let list = match result {
        Ok(list) => list,
        Err(e) => {
            g.set_emote_phase(2);
            g.set_emote_error(e.detail().into());
            with_send(|s| s.emote_requested = false);
            return;
        }
    };
    if list.is_empty() {
        // 基线 `response.isNotEmpty ? … : _errorWidget()`。
        g.set_emote_phase(2);
        g.set_emote_error("没有数据".into());
        with_send(|s| s.emote_requested = false);
        return;
    }
    let mut to_load = Vec::new();
    with_send(|s| {
        s.cells.clear();
        let Some(packs) = s.packs.clone() else { return };
        packs.clear();
        for pkg in &list {
            let (cell_w, cell_h, img_w, img_h) = pack_metrics(pkg);
            let cells: Vec<LiveEmoteCell> = pkg
                .emoticons
                .iter()
                .map(|e| {
                    let url = e
                        .url
                        .as_deref()
                        .filter(|u| !u.is_empty())
                        .map(|u| emote_url(u, pkg.pkg_type))
                        .unwrap_or_default();
                    LiveEmoteCell {
                        image: s.images.get(&url).cloned().unwrap_or_default(),
                        url: url.into(),
                    }
                })
                .collect();
            to_load.extend(cells.iter().map(|c| c.url.to_string()));
            let icon_url = pkg
                .current_cover
                .as_deref()
                .filter(|u| !u.is_empty())
                .map(|u| emote_url(u, None))
                .unwrap_or_default();
            to_load.push(icon_url.clone());
            let cells = Rc::new(VecModel::from(cells));
            packs.push(LiveEmotePack {
                icon: s.images.get(&icon_url).cloned().unwrap_or_default(),
                icon_url: icon_url.into(),
                cell_w,
                cell_h,
                img_w,
                img_h,
                items: ModelRc::from(cells.clone()),
            });
            s.cells.push(cells);
        }
        s.packages = list;
    });
    select_pack(0);
    g.set_emote_phase(1);
    for url in to_load {
        load_image(url);
    }
}

/// 换到第 `pack` 包：界面的 `pack` 与表情格一起换。
fn select_pack(pack: i32) {
    let Some(app) = window() else { return };
    app.global::<LiveSend>().set_pack(pack);
    let picked = with_send(|s| {
        let p = usize::try_from(pack).ok().filter(|p| *p < s.cells.len());
        s.grid_pack = p;
        let cells = p.map(|p| s.cells[p].iter().collect::<Vec<_>>());
        Some((s.grid.clone()?, cells))
    })
    .flatten();
    if let Some((grid, cells)) = picked {
        grid.set_vec(cells.unwrap_or_default());
    }
}

fn load_image(url: String) {
    if url.is_empty() {
        return;
    }
    let go = with_send(|s| !s.images.contains_key(&url) && s.pending.insert(url.clone()))
        .unwrap_or(false);
    if !go {
        return;
    }
    let Some((rt, covers)) = with_state(|s| (s.rt.clone(), s.covers.clone())) else {
        return;
    };
    rt.spawn(async move {
        let px = covers.load(&url).await;
        let _ = slint::invoke_from_event_loop(move || {
            with_send(|s| {
                s.pending.remove(&url);
                let Some(px) = px else { return };
                let image = Image::from_rgba8(px);
                paint(s, &url, &image);
                s.images.insert(url, image);
            });
        });
    });
}

fn paint(s: &SendState, url: &str, image: &Image) {
    if let Some(packs) = &s.packs {
        for i in 0..packs.row_count() {
            if let Some(mut p) = packs.row_data(i)
                && p.icon_url == url
            {
                p.icon = image.clone();
                packs.set_row_data(i, p);
            }
        }
    }
    for (p, cells) in s.cells.iter().enumerate() {
        let grid = s.grid.as_ref().filter(|_| s.grid_pack == Some(p));
        for i in 0..cells.row_count() {
            if let Some(mut c) = cells.row_data(i)
                && c.url == url
            {
                c.image = image.clone();
                cells.set_row_data(i, c.clone());
                if let Some(grid) = grid {
                    grid.set_row_data(i, c);
                }
            }
        }
    }
}

/// 点了第 `p` 包第 `i` 个表情（基线 `onTap`）：普通表情插进正文，其余直接发。
fn emote_pick(p: usize, i: usize) {
    let picked = with_send(|s| {
        let pkg = s.packages.get(p)?;
        let e = pkg.emoticons.get(i)?;
        Some((pkg.pkg_type, e.emoji.clone(), e.emoticon_unique.clone()))
    })
    .flatten();
    let Some((pkg_type, emoji, unique)) = picked else {
        return;
    };
    if pkg_type == Some(PKG_TEXT) {
        // 基线 `onChooseEmote`：插入一段 emoji，`rawText` 是 `emote.emoji`。
        let Some(emoji) = emoji else { return };
        let Some(app) = window() else { return };
        let g = app.global::<LiveSend>();
        let text = format!("{}{emoji}", g.get_text());
        g.set_text(text.as_str().into());
        update_can_send(&text);
    } else if let Some(unique) = unique {
        // 基线 `onSendEmoticonUnique`。
        post(Outgoing {
            msg: unique,
            dm_type: Some(EMOTICON_DM_TYPE),
            emoticon_options: Some(EMOTICON_OPTIONS.to_owned()),
            reply_mid: 0,
            reply_dmid: String::new(),
        });
    }
}

// ─────────────────────────── 点赞 ───────────────────────────

fn set_like_count(n: i32) {
    with_send(|s| s.like_count = n);
    if let Some(app) = window() {
        app.global::<LiveSend>().set_like_count(n);
    }
}

/// 按下（基线 `onLikeTapDown`）：取消在等的上报，次数加一。
fn like_press() {
    if LOGIN_GATE && !logged_in() {
        return;
    }
    let n = with_send(|s| {
        s.like_timer = None;
        s.like_count += 1;
        s.like_count
    })
    .unwrap_or(0);
    set_like_count(n);
}

/// 松开 / 取消（基线 `onLikeTapUp`）：没有在等的上报就排一个 800ms 的。
/// 未登录时基线只在「点击」时提示（`onTap: toastNotLogin`），取消不提示。
fn like_release(cancel: bool) {
    if LOGIN_GATE && !logged_in() {
        if !cancel {
            toast(NOT_LOGIN);
        }
        return;
    }
    with_send(|s| {
        if s.like_timer.is_none() {
            let timer = slint::Timer::default();
            timer.start(slint::TimerMode::SingleShot, LIKE_DELAY, || {
                // 回调里不能借 SEND（计时器就放在里面）：下一轮事件循环再处理。
                let _ = slint::invoke_from_event_loop(on_like);
            });
            s.like_timer = Some(timer);
        }
    });
}

/// 到点上报（基线 `onLike`）。计时器留着不清（基线同），下一次按下时才取消。
fn on_like() {
    let count = with_send(|s| s.like_count).unwrap_or(0);
    let job = with_state(|s| {
        s.self_mid.map(|mid| {
            (
                s.rt.clone(),
                s.session.clone(),
                s.room_id,
                mid,
                s.h5.as_ref().and_then(|h| h.uid),
            )
        })
    })
    .flatten();
    let Some((rt, session, room_id, uid, anchor)) = job else {
        set_like_count(0);
        return;
    };
    if count <= 0 {
        return;
    }
    rt.spawn(async move {
        let anon = session.get().await;
        let result = match anon.mixin_key.as_deref() {
            None | Some("") => Err("WBI 密钥获取失败，请稍后重试".to_owned()),
            Some(key) => {
                let mut ctx = session.context(&anon, api::LIVE_LIKE_REPORT);
                bili_api::defaults::LIVE_BASE_URL.clone_into(&mut ctx.base_url);
                let csrf = ctx
                    .csrf
                    .as_ref()
                    .map(|c| c.expose().clone())
                    .unwrap_or_default();
                let prepared = bili_api::live_write::like_report_request(
                    i64::from(count),
                    room_id,
                    uid,
                    anchor,
                    &csrf,
                    key,
                    chrono::Local::now().timestamp(),
                );
                let transport = ReqwestTransport::new(TransportConfig::default());
                bili_api::live_write::send(&transport, &ctx, &prepared)
                    .await
                    .map_err(|e: DomainError| e.detail().to_owned())
            }
        };
        let _ = slint::invoke_from_event_loop(move || {
            match result {
                Ok(()) => toast("点赞成功"),
                Err(e) => toast(&e),
            }
            set_like_count(0);
        });
    });
}

// ─────────────────────────── 调试 ───────────────────────────

/// `KK_NAV` 的发弹幕动作；认得就返回真。
pub(super) fn debug_run(app: &AppWindow, action: &str) -> bool {
    let g = app.global::<LiveSend>();
    if action == "live-send" {
        open(false);
    } else if action == "live-send-emote" {
        open(true);
    } else if action == "live-send-close" {
        close();
    } else if action == "live-send-go" {
        send_draft();
    } else if let Some(t) = action.strip_prefix("live-send-text=") {
        g.set_text(t.into());
        update_can_send(t);
    } else if let Some(n) = action
        .strip_prefix("live-emote-pack=")
        .and_then(|n| n.parse().ok())
    {
        select_pack(n);
    } else if let Some((p, i)) = action
        .strip_prefix("live-emote-pick=")
        .and_then(|v| v.split_once(','))
        .and_then(|(p, i)| Some((p.parse().ok()?, i.parse().ok()?)))
    {
        emote_pick(p, i);
    } else if let Some(n) = action
        .strip_prefix("live-like=")
        .and_then(|n| n.parse::<u32>().ok())
    {
        for _ in 0..n {
            like_press();
            like_release(false);
        }
    } else {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use bili_domain::live::LiveEmoticon;

    fn emote(w: Option<i64>, h: Option<i64>) -> LiveEmoticon {
        LiveEmoticon {
            emoji: Some("[dog]".into()),
            url: Some("https://i0.hdslb.com/a.png".into()),
            width: w,
            height: h,
            emoticon_unique: Some("u".into()),
        }
    }

    #[test]
    fn pack_metrics_follow_first_emote() {
        let pkg = |e: Vec<LiveEmoticon>| LiveEmotePackage {
            emoticons: e,
            pkg_type: Some(3),
            current_cover: None,
        };
        // 小于 80 或缺省按 1 倍。
        assert_eq!(pack_metrics(&pkg(vec![])), (40.0, 40.0, 38.0, 38.0));
        assert_eq!(
            pack_metrics(&pkg(vec![emote(Some(20), None)])),
            (40.0, 40.0, 38.0, 38.0)
        );
        // 大表情 162×162 → 2.025 倍；只看第一个。
        let (w, h, iw, ih) = pack_metrics(&pkg(vec![
            emote(Some(162), Some(120)),
            emote(Some(20), Some(20)),
        ]));
        assert!((w - 81.0).abs() < 1e-3 && (h - 60.0).abs() < 1e-3);
        assert!((iw - 76.95).abs() < 1e-3 && (ih - 57.0).abs() < 1e-3);
    }

    #[test]
    fn can_send_counts_at_as_content() {
        assert!(!can_send("  ", false));
        assert!(can_send("  ", true));
        assert!(can_send(" a ", false));
    }

    #[test]
    fn emote_url_quality() {
        assert_eq!(
            emote_url("https://i0.hdslb.com/a.png", Some(PKG_TEXT)),
            format!(
                "https://i0.hdslb.com/a.png@{}q.webp",
                image_url::DEFAULT_QUALITY
            )
        );
        assert_eq!(
            emote_url("https://i0.hdslb.com/a.png", Some(5)),
            "https://i0.hdslb.com/a.png@80q.webp"
        );
    }
}
