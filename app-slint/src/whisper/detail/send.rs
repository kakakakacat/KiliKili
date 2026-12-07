//! 私信详情②：发送文字 / 表情 / 图片、撤回与举报（#557，EPIC #354 模块 8）。
//!
//! 对应 Flutter `WhisperDetailPage` 的输入区、菜单与选图上传，
//! `WhisperDetailController.sendMsg` / `onReport`。规则在
//! `bili_domain::im_chat`（能否发送、菜单项、复制什么、举报理由表与说明、
//! `dev_id`、`imageType`），请求在 `bili_api::grpc_im::send_msg`（`content` 由
//! `bili_api::im_content::encode_*` 组）、`bili_api::upload::send_upload_bfs`、
//! `bili_api::msg::im_report`。这里只管什么时候发、把结果摆到界面上。
//!
//! - **发送**一次都不自动重试（`Unsafe`）；`dev_id` 每次点发送生成一次。正在
//!   发的时候再点直接忽略（基线 `_isSending`，文字、图片、撤回共用这一把锁）。
//!   成功后刷新列表、清空输入框、提示「发送成功」；失败提示服务端的错误。
//! - **图片**：桌面用系统文件对话框（`rfd`）选一张 → `biz=im` 上传（可取消，
//!   取消不提示）→ 组图片 `content` 发出去。
//! - **撤回**：自己发的那条；成功后那一条显示「已撤回」，不刷新列表。
//! - **举报**：对方发的那条；理由表同基线，「其他问题」要填说明。
//! - **复制**：文字消息的原文（#557 的范围，基线没有这一项）。
//!
//! 调试（`KK_NAV=…:whisper-chat-…`）：`-menu=n` 打开第 n 条的菜单，
//! `-report=n` 打开第 n 条的举报面板（选好「其他问题」），`-emote` 打开表情
//! 面板，`-draft=<文字>` 填输入框（不发送）。不提供发送、撤回、提交举报与选
//! 菜单项的调试入口——那些是真的会发出去的写操作。

use std::cell::RefCell;
use std::path::PathBuf;

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::im::{ImMessage, msg_type};
use bili_domain::im_chat::{self as rules, ChatAction};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use tokio::task::AbortHandle;

use super::{toast, window, with_state};
use crate::{ReportRow, WhisperChat};

/// 图片上传的 `biz`（基线 `beginBfs(path: path, biz: 'im')`，不带 category）。
const UPLOAD_BIZ: &str = "im";

#[derive(Default)]
struct Send {
    /// 正在发（基线 `_isSending`）。
    sending: bool,
    /// 上传中的任务（取消用）。
    upload: Option<AbortHandle>,
    /// 每次选图 / 取消 / 换人加一，丢掉过期的回调。
    upload_generation: u64,
    /// 菜单：第几条（`msgs` 下标）与各项。
    menu: Option<(usize, Vec<ChatAction>)>,
    /// 举报面板对着的那条：（被举报人, `msg_key`）。
    report: Option<(i64, i64)>,
    reporting: bool,
}

crate::ui_local::ui_local! {
    static SEND: RefCell<Send> = RefCell::new(Send::default());
}

fn with_send<R>(f: impl FnOnce(&mut Send) -> R) -> R {
    SEND.with_borrow_mut(f)
}

fn with_ui(f: impl FnOnce(&WhisperChat)) {
    if let Some(app) = window() {
        f(&app.global::<WhisperChat>());
    }
}

/// 接到窗口上（`detail::install` 调）。
pub(super) fn install(ui: &WhisperChat) {
    ui.on_edited(edited);
    ui.on_emote_toggle(emote_toggle);
    ui.on_emote_pick(emote_pick);
    ui.on_send(send_clicked);
    ui.on_cancel_busy(cancel_upload);
    ui.on_menu(open_menu);
    ui.on_menu_pick(menu_pick);
    ui.on_menu_close(close_menu);
    ui.on_report_select(report_select);
    ui.on_report_send(report_send);
    ui.on_report_close(close_report);
    let rows: Vec<ReportRow> = rules::report_reasons()
        .into_iter()
        .map(|r| ReportRow {
            header: false,
            text: r.label.into(),
            code: i32::try_from(r.code).unwrap_or(0),
        })
        .collect();
    ui.set_report_rows(ModelRc::new(VecModel::from(rows)));
}

/// 换了一个人：清输入区、关掉菜单与举报面板、停掉上传（新页面基线也是空的）。
pub(super) fn reset(ui: &WhisperChat) {
    let upload = with_send(|s| {
        s.upload_generation += 1;
        s.menu = None;
        s.report = None;
        s.reporting = false;
        s.upload.take()
    });
    if let Some(job) = upload {
        job.abort();
    }
    ui.set_draft(SharedString::new());
    ui.set_can_publish(false);
    ui.set_emote_open(false);
    ui.set_menu_items(ModelRc::default());
    ui.set_report_open(false);
    ui.set_reporting(false);
    // 发送中的遮罩留到那次发送回来（发送不能取消）。
    if !with_send(|s| s.sending) {
        set_busy(ui, "", false);
    }
}

fn set_busy(ui: &WhisperChat, text: &str, cancel: bool) {
    ui.set_busy_text(text.into());
    ui.set_busy_cancel(cancel);
}

/// 返回键：先关菜单 / 举报面板，上传中就取消上传。
pub(super) fn overlay_open() -> bool {
    let busy = window().is_some_and(|app| app.global::<WhisperChat>().get_busy_text() != "");
    busy || with_send(|s| s.menu.is_some() || s.report.is_some())
}

pub(super) fn close_overlay() {
    if with_send(|s| s.menu.is_some()) {
        close_menu();
    } else if with_send(|s| s.report.is_some()) {
        close_report();
    } else {
        // 发送中的遮罩不能关（发出去的收不回来），返回键在这里吞掉。
        cancel_upload();
    }
}

// ------------------------------------------------------------------ 输入区

fn edited() {
    with_ui(|ui| ui.set_can_publish(rules::can_send_text(&ui.get_draft())));
}

fn emote_toggle() {
    let mut open = false;
    with_ui(|ui| {
        open = !ui.get_emote_open();
        ui.set_emote_open(open);
    });
    if open {
        crate::reply_write::load_emotes();
    }
}

/// 点了一个表情：接在正文末尾（Slint 的 TextEdit 拿不到光标位置），并且
/// 一定能发（基线 `onInsertText` 直接置 `enablePublish = true`）。
fn emote_pick(pack: i32, index: i32) {
    let Some(text) = crate::reply_write::emote_text(pack, index).filter(|t| !t.is_empty()) else {
        return;
    };
    with_ui(|ui| {
        let mut draft = ui.get_draft().to_string();
        draft.push_str(&text);
        ui.set_draft(draft.into());
        ui.set_can_publish(true);
    });
}

/// 右边的按钮：能发就发文字，否则选图（基线同一个按钮，按 `enablePublish` 分）。
fn send_clicked() {
    let Some(app) = window() else {
        return;
    };
    let ui = app.global::<WhisperChat>();
    if ui.get_can_publish() {
        let text = ui.get_draft().to_string();
        send(
            bili_api::im_content::encode_text(&text),
            msg_type::TEXT,
            Done::Sent,
        );
    } else {
        pick_image();
    }
}

// ------------------------------------------------------------------ 发送

/// 发完之后做什么。
#[derive(Debug, Clone, Copy)]
enum Done {
    /// 文字 / 图片：刷新、清空输入框、提示「发送成功」。
    Sent,
    /// 撤回了 `msg_key` 那条：标成已撤回、提示「撤回成功」。
    Revoked(i64),
}

/// 发一条（基线 `sendMsg`）。一次都不重试；`dev_id` 在这里生成一次。
fn send(content: String, msg_type: i32, done: Done) {
    if with_send(|s| std::mem::replace(&mut s.sending, true)) {
        return;
    }
    let job = with_state(|s| {
        let me = s.session.main_account().and_then(|a| a.mid());
        let receiver = s.peer.as_ref().and_then(|p| p.mid);
        Some((
            me,
            receiver?,
            s.peer.as_ref()?.talker_id,
            s.rt.clone(),
            s.session.clone(),
        ))
    })
    .flatten();
    let Some((me, receiver, talker, rt, session)) = job else {
        with_send(|s| s.sending = false);
        with_ui(|ui| set_busy(ui, "", false));
        return;
    };
    let Some(sender) = me else {
        with_send(|s| s.sending = false);
        with_ui(|ui| set_busy(ui, "", false));
        toast("请先登录");
        return;
    };
    let mut bytes = [0_u8; 16];
    if let Err(e) = getrandom::fill(&mut bytes) {
        eprintln!("[chat] 取随机数失败：{e}");
    }
    let dev_id = rules::dev_id(bytes);
    rt.spawn(async move {
        let anon = session.get().await;
        let ctx = session.grpc_context(&anon);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let msg = bili_api::grpc_im::OutgoingMessage {
            sender_uid: sender,
            receiver_id: receiver,
            msg_type,
            content: &content,
            timestamp: chrono::Utc::now().timestamp(),
            dev_id: &dev_id,
        };
        let result = bili_api::grpc_im::send_msg(&transport, &ctx, &msg).await;
        let _ = slint::invoke_from_event_loop(move || sent(talker, done, result));
    });
}

fn sent(talker: i64, done: Done, result: Result<(), DomainError>) {
    with_send(|s| s.sending = false);
    with_ui(|ui| set_busy(ui, "", false));
    let same =
        with_state(|s| s.peer.as_ref().is_some_and(|p| p.talker_id == talker)).unwrap_or(false);
    if let Err(e) = result {
        toast(e.detail());
        return;
    }
    match done {
        Done::Sent => {
            if same {
                with_ui(|ui| {
                    ui.set_draft(SharedString::new());
                    ui.set_can_publish(false);
                });
                super::refresh();
            }
            toast("发送成功");
        }
        Done::Revoked(key) => {
            if same {
                mark_revoked(key);
            }
            toast("撤回成功");
        }
    }
}

/// 撤回成功：那一条 `msg_status` 置 1，行上显示「已撤回」。
fn mark_revoked(key: i64) {
    with_state(|s| {
        let Some(i) = s.msgs.iter().position(|m| m.msg_key == key) else {
            return;
        };
        s.msgs[i].msg_status = 1;
        if let Some(mut r) = s.rows.row_data(i) {
            r.revoked = s.msgs[i].revoked();
            s.rows.set_row_data(i, r);
        }
    });
}

// ------------------------------------------------------------------ 图片

fn pick_image() {
    crate::file_dialog::pick_file("选择图片", crate::file_dialog::IMAGES, send_image);
}

/// 上传一张图再发出去（基线：`showLoading('正在上传图片')` → `awaitBfs` →
/// `showLoading('正在发送')` → `sendMsg`）。
fn send_image(path: PathBuf) {
    if with_send(|s| s.sending || s.upload.is_some()) {
        return;
    }
    let Some((rt, session)) = with_state(|s| (s.rt.clone(), s.session.clone())) else {
        return;
    };
    with_ui(|ui| set_busy(ui, "正在上传图片", true));
    let generation = with_send(|s| {
        s.upload_generation += 1;
        s.upload_generation
    });
    let handle = rt.spawn(async move {
        let result = async {
            let ctx = super::super::web_context(&session)?;
            let transport = ReqwestTransport::new(TransportConfig::default());
            let p = path.to_string_lossy().into_owned();
            bili_api::upload::send_upload_bfs(&transport, &ctx, &p, None, Some(UPLOAD_BIZ)).await
        }
        .await;
        let image_type = rules::picture_image_type(&path.to_string_lossy());
        let content = result.map(|img| {
            bili_api::im_content::encode_picture(
                &img.url, img.width, img.height, image_type, img.size,
            )
        });
        let _ = slint::invoke_from_event_loop(move || uploaded(generation, content));
    });
    with_send(|s| s.upload = Some(handle.abort_handle()));
}

fn uploaded(generation: u64, content: Result<String, DomainError>) {
    let current = with_send(|s| {
        if s.upload_generation != generation {
            return false;
        }
        s.upload = None;
        true
    });
    if !current {
        return;
    }
    match content {
        Ok(content) => {
            with_ui(|ui| set_busy(ui, "正在发送", false));
            send(content, msg_type::PIC, Done::Sent);
        }
        Err(e) => {
            with_ui(|ui| set_busy(ui, "", false));
            if e.kind() != ErrorKind::Cancelled {
                toast(e.detail());
            }
        }
    }
}

/// 上传中点「取消」：停掉，不提示（基线 `isCancelled` 不 toast）。
fn cancel_upload() {
    let job = with_send(|s| {
        let job = s.upload.take();
        if job.is_some() {
            s.upload_generation += 1;
        }
        job
    });
    if let Some(job) = job {
        job.abort();
        with_ui(|ui| set_busy(ui, "", false));
    }
}

// ------------------------------------------------------------------ 菜单

fn label(a: ChatAction) -> &'static str {
    match a {
        ChatAction::Copy => "复制",
        ChatAction::FreeCopy => "自由复制",
        ChatAction::Revoke => "撤回",
        ChatAction::Report => "举报",
    }
}

fn open_menu(row: i32) {
    let actions = with_state(|s| {
        let i = usize::try_from(row).ok()?;
        let m = s.msgs.get(i)?;
        let me = s.session.main_account().and_then(|a| a.mid());
        Some((i, rules::chat_actions(m, me)))
    })
    .flatten();
    let Some((i, actions)) = actions else {
        return;
    };
    let labels: Vec<SharedString> = actions.iter().map(|a| label(*a).into()).collect();
    with_send(|s| s.menu = Some((i, actions)));
    with_ui(|ui| ui.set_menu_items(ModelRc::new(VecModel::from(labels))));
}

fn close_menu() {
    with_send(|s| s.menu = None);
    with_ui(|ui| ui.set_menu_items(ModelRc::default()));
}

fn menu_pick(k: i32) {
    let picked = with_send(|s| {
        let (i, actions) = s.menu.take()?;
        Some((i, *actions.get(usize::try_from(k).ok()?)?))
    });
    with_ui(|ui| ui.set_menu_items(ModelRc::default()));
    let Some((i, action)) = picked else {
        return;
    };
    let Some(m) = with_state(|s| s.msgs.get(i).cloned()).flatten() else {
        return;
    };
    match action {
        ChatAction::Copy => {
            if let (Some(text), Some(app)) = (rules::copy_text(&m), window()) {
                crate::text_copy::copy(&app, &text);
            }
        }
        // 自由复制（#726）：同一段字放进只读输入框。
        ChatAction::FreeCopy => {
            if let (Some(text), Some(app)) = (rules::copy_text(&m), window()) {
                crate::text_copy::free(&app, &text);
            }
        }
        ChatAction::Revoke => revoke(&m),
        ChatAction::Report => open_report(&m),
    }
}

fn revoke(m: &ImMessage) {
    send(
        bili_api::im_content::encode_draw_back(m.msg_key),
        msg_type::DRAW_BACK,
        Done::Revoked(m.msg_key),
    );
}

// ------------------------------------------------------------------ 举报

fn open_report(m: &ImMessage) {
    with_send(|s| {
        s.report = Some((m.sender_uid, m.msg_key));
        s.reporting = false;
    });
    with_ui(|ui| {
        ui.set_report_reason(-1);
        ui.set_report_with_content(false);
        ui.set_report_content_required(false);
        ui.set_report_content(SharedString::new());
        ui.set_reporting(false);
        ui.set_report_open(true);
    });
}

fn close_report() {
    with_send(|s| s.report = None);
    with_ui(|ui| ui.set_report_open(false));
}

fn report_select(code: i32) {
    let reason = Some(i64::from(code));
    with_ui(|ui| {
        ui.set_report_reason(code);
        ui.set_report_with_content(rules::report_with_content(reason));
        ui.set_report_content_required(rules::report_content_required(reason));
    });
}

fn report_send() {
    let Some((accused, key)) = with_send(|s| if s.reporting { None } else { s.report }) else {
        return;
    };
    let Some(app) = window() else {
        return;
    };
    let ui = app.global::<WhisperChat>();
    let reason = ui.get_report_reason();
    if reason < 0 {
        return;
    }
    let Some(desc) = rules::report_desc(i64::from(reason), &ui.get_report_content()) else {
        return;
    };
    let Some((rt, session)) = with_state(|s| (s.rt.clone(), s.session.clone())) else {
        return;
    };
    with_send(|s| s.reporting = true);
    ui.set_reporting(true);
    let (comment, extra) = bili_api::msg::im_msg_report_fields(key);
    rt.spawn(async move {
        let result = async {
            let ctx = super::super::vc_context(&session)?;
            let transport = ReqwestTransport::new(TransportConfig::default());
            bili_api::msg::im_report(
                &transport,
                &ctx,
                accused,
                i64::from(reason),
                &desc,
                &comment,
                &extra,
            )
            .await
        }
        .await;
        let _ = slint::invoke_from_event_loop(move || reported(key, result));
    });
}

fn reported(key: i64, result: Result<(), DomainError>) {
    let current = with_send(|s| {
        s.reporting = false;
        s.report.is_some_and(|(_, k)| k == key)
    });
    with_ui(|ui| ui.set_reporting(false));
    match result {
        Ok(()) => {
            if current {
                close_report();
            }
            toast("举报成功");
        }
        Err(e) => toast(e.detail()),
    }
}

// ------------------------------------------------------------------ 调试

/// `whisper-chat-…` 里属于发送这一半的动作。认得就返回 `true`。
pub(super) fn debug_run(rest: &str) -> bool {
    let num = |v: &str| v.trim().parse::<i32>().ok();
    if rest == "-emote" {
        with_ui(|ui| ui.set_emote_open(false));
        emote_toggle();
    } else if let Some(v) = rest.strip_prefix("-draft=") {
        with_ui(|ui| ui.set_draft(v.into()));
        edited();
    } else if let Some(n) = rest.strip_prefix("-menu=").and_then(num) {
        open_menu(n);
    } else if let Some(n) = rest.strip_prefix("-report=").and_then(num) {
        if let Some(m) = with_state(|s| s.msgs.get(usize::try_from(n).ok()?).cloned()).flatten() {
            open_report(&m);
            report_select(0);
        }
    } else {
        return false;
    }
    true
}
