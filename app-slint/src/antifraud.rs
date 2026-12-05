//! 发评 / 发动态反诈（#612，EPIC #356 模块 10）：评论发出去、动态发布 / 转发
//! 成功后，按设置过一会儿换无账号的视角再找一遍，结论弹窗告诉用户；评论菜单
//! 的「检查评论」、动态菜单的「检查动态」是手动的同一套。
//!
//! - 什么时候查、等多久、按什么顺序取、结论与文案：`bili_domain::antifraud`
//! - 请求（无账号 / 登录两种上下文、翻页）：`bili_api::antifraud`
//! - 这里：定时、发请求、弹窗（`ui/antifraud.slint`）、申诉（复制链接 + 系统
//!   浏览器打开申诉页）
//!
//! 与基线不同：申诉页基线是应用内网页，Slint 宿主没有，改用系统浏览器（同
//! `space_action` 的「网页举报」）；结论正文基线可选中复制，这里只显示。
//! 「使用『哔哩发评反诈』检查评论」要在 Android 上拉起第三方 App，平台胶水随
//! #448，在那之前只打一行日志（桌面上这个开关不生效，见
//! `Settings::bili_send_comm_antifraud`）。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::antifraud::{
    self as rules, DYN_CHECK_TITLE, DynSent, REPLY_CHECK_TITLE, ReplyCheckMode, ReplyCheckTarget,
    ReplyVerdict,
};
use bili_domain::reply_grpc::ReplyEntity;
use slint::{ComponentHandle, Weak};
use tokio::runtime::Handle;

use crate::session::Session;
use crate::store::Store;
use crate::{Antifraud, AppWindow};

/// 楼中楼接口（基线 `Api.replyReplyList`，接口表里是 `heartbeat` 槽位）。
const API_REPLY_REPLY: &str = "/x/v2/reply/reply";

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    store: Rc<Store>,
    /// 申诉前复制的东西（当前弹窗的）。
    appeal_copy: Option<String>,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|cell| cell.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn install(app: &AppWindow, rt: Handle, session: Arc<Session>, store: Rc<Store>) {
    STATE.with(|cell| {
        *cell.borrow_mut() = Some(State {
            window: app.as_weak(),
            rt,
            session,
            store,
            appeal_copy: None,
        });
    });
    let ui = app.global::<Antifraud>();
    ui.on_close(close);
    ui.on_appeal(appeal);
}

fn window() -> Option<AppWindow> {
    with_state(|s| s.window.upgrade()).flatten()
}

fn close() {
    if let Some(app) = window() {
        app.global::<Antifraud>().set_shown(false);
    }
}

/// 「申诉」：关框、复制稿件链接、打开申诉页（基线同顺序）。
fn appeal() {
    let Some(app) = window() else { return };
    close();
    if let Some(text) = with_state(|s| s.appeal_copy.clone()).flatten() {
        crate::share::copy_text(&app, &text, "已复制");
    }
    let url = rules::appeal_url(app.global::<crate::Theme>().get_dark());
    if let Err(e) = webbrowser::open(&url) {
        eprintln!("[antifraud] 打开申诉页失败：{e}");
    }
}

fn show(title: &str, text: &str, ban: bool, manual: bool, appeal_copy: Option<String>) {
    let Some(app) = window() else { return };
    with_state(|s| s.appeal_copy = appeal_copy);
    let ui = app.global::<Antifraud>();
    ui.set_title(title.into());
    ui.set_text(text.into());
    ui.set_ban(ban);
    ui.set_manual(manual);
    ui.set_shown(true);
}

fn toast(text: &str) {
    if let Some(app) = window() {
        crate::toast::show(&app, text, false);
    }
}

// ─────────────────────────── 评论 ───────────────────────────

/// 评论发送成功后（评论区、楼中楼）：按设置决定查不查。
pub fn reply_sent(reply: &ReplyEntity) {
    check_reply_with(reply, false);
}

/// 菜单「检查评论」。
pub fn check_reply(reply: &ReplyEntity) {
    check_reply_with(reply, true);
}

fn check_reply_with(reply: &ReplyEntity, is_manual: bool) {
    let Some(settings) = with_state(|s| s.store.settings()) else {
        return;
    };
    match rules::reply_check_mode(&settings, is_manual) {
        None => {}
        Some(ReplyCheckMode::External) => {
            // 基线 `PiliAndroidHelper.biliSendCommAntifraud`，失败只打日志。
            eprintln!("[antifraud] 「哔哩发评反诈」要拉起 Android 第三方 App，平台胶水随 #448");
        }
        Some(ReplyCheckMode::Builtin) => {
            let target = ReplyCheckTarget {
                oid: reply.oid,
                kind: reply.kind,
                id: reply.id,
                root: reply.root,
                message: reply.content.message.clone(),
            };
            if is_manual {
                run_reply_check(target, true);
            } else {
                slint::Timer::single_shot(rules::REPLY_CHECK_DELAY, move || {
                    run_reply_check(target, false);
                });
            }
        }
    }
}

fn run_reply_check(target: ReplyCheckTarget, is_manual: bool) {
    let Some((rt, session)) = with_state(|s| (s.rt.clone(), s.session.clone())) else {
        return;
    };
    rt.spawn(async move {
        let anon = session.get().await;
        let login = session.context(&anon, API_REPLY_REPLY);
        let csrf = session
            .main_account()
            .and_then(|a| a.identity())
            .and_then(|i| i.csrf)
            .map(bili_domain::redact::Redacted::into_inner);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let verdict = bili_api::antifraud::check_reply(
            &transport,
            &login,
            csrf.as_deref(),
            target.clone(),
            is_manual,
        )
        .await;
        let _ = slint::invoke_from_event_loop(move || {
            if let ReplyVerdict::MainListFailed { .. } = verdict {
                toast(&verdict.message(&target));
                return;
            }
            let copy = verdict
                .is_ban()
                .then(|| bili_api::antifraud::reply_appeal_copy(target.kind, target.oid))
                .flatten();
            show(
                REPLY_CHECK_TITLE,
                &verdict.message(&target),
                verdict.is_ban(),
                is_manual,
                copy,
            );
        });
    });
}

// ─────────────────────────── 动态 ───────────────────────────

/// 动态发布 / 转发成功后：按设置决定查不查。`text` 是发出去的正文。
pub fn dyn_sent(id: String, sent: DynSent, text: String) {
    let Some(settings) = with_state(|s| s.store.settings()) else {
        return;
    };
    if !rules::should_check_dyn(&settings, sent) {
        return;
    }
    slint::Timer::single_shot(rules::DYN_CHECK_DELAY, move || {
        run_dyn_check(id, Some(text), false);
    });
}

/// 动态菜单「检查动态」（基线 `checkCreatedDyn(isManual: true)`，没有正文）。
pub fn check_dyn(id: &str) {
    run_dyn_check(id.to_owned(), None, true);
}

fn run_dyn_check(id: String, text: Option<String>, is_manual: bool) {
    let Some(rt) = with_state(|s| s.rt.clone()) else {
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let visible = bili_api::antifraud::check_dyn(&transport, &id).await;
        let _ = slint::invoke_from_event_loop(move || {
            show(
                DYN_CHECK_TITLE,
                &rules::dyn_check_message(visible, text.as_deref()),
                !visible,
                is_manual,
                (!visible).then(|| rules::opus_url(&id)),
            );
        });
    });
}

/// 调试（`KK_NAV=…:antifraud=dyn|reply|ban`）：直接弹一个结论框出图，不发请求。
pub fn debug_run(action: &str) {
    let target = ReplyCheckTarget {
        oid: 170_001,
        kind: 1,
        id: 1,
        root: 0,
        message: "调试评论".to_owned(),
    };
    match action {
        "dyn" => show(
            DYN_CHECK_TITLE,
            &rules::dyn_check_message(true, Some("调试动态")),
            false,
            false,
            None,
        ),
        "ban" => show(
            REPLY_CHECK_TITLE,
            &ReplyVerdict::ShadowBan.message(&target),
            true,
            false,
            bili_api::antifraud::reply_appeal_copy(1, 170_001),
        ),
        _ => show(
            REPLY_CHECK_TITLE,
            &ReplyVerdict::Suspicious.message(&target),
            false,
            true,
            None,
        ),
    }
}

#[cfg(test)]
mod tests {
    use bili_domain::account::{AccountType, RequestAccount, request_account};

    /// 楼中楼按接口表走「心跳」槽位（基线 `RustReply.replyReplyList` 的
    /// `AccountType.heartbeat`）。
    #[test]
    fn floor_uses_the_heartbeat_slot() {
        assert_eq!(
            request_account(super::API_REPLY_REPLY),
            RequestAccount::Slot(AccountType::Heartbeat)
        );
    }
}
