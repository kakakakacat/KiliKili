//! 首页直播卡片「不感兴趣」（#576，EPIC #355 模块 9）。
//!
//! 对应基线 `v0.1.0:lib/pages/live/widgets/live_item_app.dart` 的
//! `_feedbackButton`：卡片带服务端下发的 `feedback` 时右下角有 ⋮，点开是
//! 一个对话框，每组反馈先列标题 + 副标题，下面一排理由；点理由关掉对话框，
//! 发 `bili_api::live_write::feedback_request`（「推荐」槽位、App 签名，
//! 基线 `RustLiveWrite.feedback`），成功提示「提交成功」，失败提示原因。
//!
//! 与基线一致的地方：提交成功后卡片**不**从列表里移除（基线只弹提示）；
//! 不先判登录（基线也不判，未登录时由接口报错、原样提示）。
//!
//! 与基线的差别：基线提交时是转圈的「正在提交」遮罩，这里是一条轻提示。
//!
//! 调试（`KK_NAV`）：`live-feedback=n` 点第 n 张卡的 ⋮，
//! `live-feedback-pick=组-理由` 点对话框里的理由，`live-feedback-close` 点「取消」。

use std::cell::RefCell;
use std::rc::Rc;

use bili_api::http::TransportConfig;
use bili_api::live_write;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::live::{LiveFeedback, LiveRoomCard};
use slint::{ComponentHandle, SharedString, VecModel};

use super::with_state;
use crate::feed_slots::FeedList;
use crate::session::api;
use crate::{LiveFeed, LiveFeedbackGroup};

/// 一张卡的房间号与它的反馈组，与列表模型同序（同 `LiveSel::covers`）。
pub(super) type Entry = (Option<i64>, Vec<LiveFeedback>);

pub(super) fn entry(card: &LiveRoomCard) -> Entry {
    (card.roomid, card.feedback.clone())
}

crate::ui_local::ui_local! {
    /// 对话框开着时，它对应的房间号与反馈组。
    static OPEN: RefCell<Option<(i64, Vec<LiveFeedback>)>> = const { RefCell::new(None) };
}

/// 按 `entries` 给列表里的卡片打上 ⋮（基线 `item.feedback.isEmpty ? null : …`）。
pub(super) fn mark(model: &FeedList, entries: &[Entry]) {
    for row in 0..model.row_count() {
        let Some(mut card) = model.row_data(row) else {
            continue;
        };
        let menu = entries.get(row).is_some_and(|(_, f)| !f.is_empty());
        if card.menu != menu {
            card.menu = menu;
            model.set_row_data(row, card);
        }
    }
}

pub(super) fn install(ui: &LiveFeed) {
    ui.on_open_feedback(open);
    ui.on_pick_feedback(pick);
    ui.on_close_feedback(close);
}

fn open(i: i32) {
    let Some(app) = super::window() else { return };
    let Some((room, groups)) = with_state(|s| {
        usize::try_from(i)
            .ok()
            .and_then(|i| s.live_sel.feedback.get(i).cloned())
    })
    .flatten() else {
        return;
    };
    let Some(room) = room.filter(|_| !groups.is_empty()) else {
        return;
    };
    let text = |s: &Option<String>| SharedString::from(s.as_deref().unwrap_or_default());
    let view: Vec<LiveFeedbackGroup> = groups
        .iter()
        .map(|g| LiveFeedbackGroup {
            title: text(&g.title),
            subtitle: text(&g.subtitle),
            reasons: Rc::new(VecModel::from(
                g.reasons.iter().map(|r| text(&r.name)).collect::<Vec<_>>(),
            ))
            .into(),
        })
        .collect();
    OPEN.set(Some((room, groups)));
    let ui = app.global::<LiveFeed>();
    ui.set_feedback_groups(Rc::new(VecModel::from(view)).into());
    ui.set_feedback_shown(true);
}

fn close() {
    OPEN.set(None);
    if let Some(app) = super::window() {
        app.global::<LiveFeed>().set_feedback_shown(false);
    }
}

fn pick(group: i32, reason: i32) {
    let picked = OPEN.with_borrow(|o| {
        let (room, groups) = o.as_ref()?;
        let r = groups
            .get(usize::try_from(group).ok()?)?
            .reasons
            .get(usize::try_from(reason).ok()?)?;
        // 基线 `r.id!` / `r.idType!`：缺了就提交不了。
        Some((*room, r.id?, r.id_type.clone()?))
    });
    close();
    let Some((room, id, id_type)) = picked else {
        return;
    };
    let Some((rt, session)) = with_state(|s| (s.rt.clone(), s.session.clone())) else {
        return;
    };
    toast("正在提交");
    rt.spawn(async move {
        let anon = session.get().await;
        let mut ctx = session.context(&anon, api::LIVE_FEEDBACK);
        bili_api::defaults::LIVE_BASE_URL.clone_into(&mut ctx.base_url);
        let ident =
            session.live_identity(&anon, api::LIVE_FEEDBACK, chrono::Local::now().timestamp());
        let transport = ReqwestTransport::new(TransportConfig::default());
        let prepared = live_write::feedback_request(room, id, &id_type, &ident);
        let result = live_write::send_feedback(&transport, &ctx, &prepared).await;
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok(()) => toast("提交成功"),
            Err(e) => toast(e.detail()),
        });
    });
}

fn toast(text: &str) {
    if let Some(app) = super::window() {
        crate::toast::show(&app, text, false);
    }
}

/// 调试（`KK_NAV`）。认得就返回 `true`。
pub fn debug_run(action: &str) -> bool {
    let Some(rest) = action.strip_prefix("live-feedback") else {
        return false;
    };
    if let Some(n) = rest.strip_prefix('=').and_then(|n| n.parse().ok()) {
        open(n);
    } else if let Some((g, r)) = rest.strip_prefix("-pick=").and_then(|p| p.split_once('-')) {
        if let (Ok(g), Ok(r)) = (g.parse(), r.parse()) {
            pick(g, r);
        }
    } else if rest == "-close" {
        close();
    } else {
        return false;
    }
    true
}
