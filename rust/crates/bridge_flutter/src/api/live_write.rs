//! 直播写操作的 Dart 导出（#563）。
//!
//! 请求在 `bili_api::live_write`，举报理由表在 `bili_domain::live`，Slint
//! 宿主用的是同一套。这一层只负责把凭据递过去、把失败折成返回值。
//!
//! 上下文分三种，跟着接口的鉴权方式走：
//! - Cookie + csrf 的那几条用 [`VideoWriteContext`]（`base_url` 给直播主机）；
//! - 常用分区是 APP 签名的表单，再加 [`LiveAppIdentity`]（`access_key`）；
//! - 不感兴趣是 APP 签名的 GET，与只读接口同形，用 [`LiveContext`]。
//!
//! 账号由 Dart 按 `Api.*` 常量查接口表（点赞上报 `heartbeat`、不感兴趣
//! `recommend`、其余 `main`），这里不猜。

use std::time::{SystemTime, UNIX_EPOCH};

use bili_api::live_write::{self, LiveDmReportParams, LiveMsgParams, SuperChatReportParams};
use bili_api::request::PreparedWrite;
use bili_domain::error::DomainError;
use bili_domain::live as domain;
use flutter_rust_bridge::frb;

use crate::api::init;
use crate::api::live::{LiveAppIdentity, LiveContext, LiveShieldUser};
use crate::api::video_write::VideoWriteContext;
use crate::api::write::WriteResult;

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// 发一条直播弹幕（`Unsafe`，不重发）。
///
/// `mixin_key` 是 WBI 的混合密钥（Dart `WbiSign.getWbiKeys()`）。表情弹幕
/// 传 `dm_type = 1` 与 `emoticon_options`；@回复传 `reply_mid` 与那条弹幕的
/// id（`reply_dmid`），不回复传 0 与空串。
#[allow(clippy::too_many_arguments)]
pub async fn send_live_msg(
    context: VideoWriteContext,
    mixin_key: String,
    room_id: i64,
    msg: String,
    dm_type: Option<i64>,
    emoticon_options: Option<String>,
    reply_mid: i64,
    reply_dmid: String,
) -> WriteResult {
    let now = now_secs();
    let params = LiveMsgParams {
        room_id,
        msg,
        dm_type,
        emoticon_options,
        reply_mid,
        reply_dmid,
        rnd: now,
    };
    send(
        context,
        live_write::send_msg_request(&params, &mixin_key, now),
    )
    .await
}

/// 点赞上报（`Unsafe`）。`click_time` 是这一轮连点的次数，`uid` 是当前
/// 用户 mid，`anchor_id` 是主播 mid（未知传 `None`）。
///
/// csrf 取自 `context.csrf`（应是「记录观看」账号的），它被 WBI 签名覆盖，
/// 所以由请求构造放进表单而不是传输层后补。
pub async fn live_like_report(
    context: VideoWriteContext,
    mixin_key: String,
    click_time: i64,
    room_id: i64,
    uid: i64,
    anchor_id: Option<i64>,
) -> WriteResult {
    let csrf = context.csrf.clone().unwrap_or_default();
    let prepared = live_write::like_report_request(
        click_time,
        room_id,
        uid,
        anchor_id,
        &csrf,
        &mixin_key,
        now_secs(),
    );
    send(context, prepared).await
}

/// 添加屏蔽关键词。
pub async fn add_live_shield_keyword(context: VideoWriteContext, keyword: String) -> WriteResult {
    send(context, live_write::add_shield_keyword_request(&keyword)).await
}

/// 删除屏蔽关键词。
pub async fn del_live_shield_keyword(context: VideoWriteContext, keyword: String) -> WriteResult {
    send(context, live_write::del_shield_keyword_request(&keyword)).await
}

/// 屏蔽用户的回执。成功时 `data` 是服务端回显的那一条。
#[derive(Debug, Clone)]
pub struct LiveShieldUserResult {
    pub data: Option<LiveShieldUser>,
    pub error_kind: Option<String>,
    pub error_detail: Option<String>,
    pub error_code: Option<i64>,
}

/// 屏蔽一个用户。`uid` 收字符串：屏蔽页让用户直接输入，原样发出去。
pub async fn shield_live_user(
    context: VideoWriteContext,
    uid: String,
    room_id: i64,
) -> LiveShieldUserResult {
    let (ctx, transport) = context.split();
    let joined = init::runtime()
        .spawn(async move { live_write::send_shield_user(&transport, &ctx, &uid, room_id).await })
        .await;
    match flatten(joined) {
        Ok(u) => LiveShieldUserResult {
            data: Some(LiveShieldUser {
                uid: u.uid,
                uname: u.uname,
            }),
            error_kind: None,
            error_detail: None,
            error_code: None,
        },
        Err(e) => LiveShieldUserResult {
            data: None,
            error_kind: Some(e.kind().to_string()),
            error_detail: Some(e.detail().to_owned()),
            error_code: e.code(),
        },
    }
}

/// 解除屏蔽一个用户。
pub async fn unshield_live_user(context: VideoWriteContext, uid: i64, room_id: i64) -> WriteResult {
    send(
        context,
        live_write::shield_user_request(&uid.to_string(), room_id, false),
    )
    .await
}

/// 举报一条直播弹幕（`Unsafe`）。`reason_id` 取 [`live_report_reasons`] 的码，
/// 文案由 Rust 按码补上。`id_str` / `ts` / `sign` 是那条弹幕带来的原值。
#[allow(clippy::too_many_arguments)]
pub async fn live_dm_report(
    context: VideoWriteContext,
    room_id: i64,
    mid: i64,
    msg: String,
    reason_id: i64,
    dm_type: i64,
    id_str: String,
    ts: String,
    sign: String,
) -> WriteResult {
    let params = LiveDmReportParams {
        room_id,
        mid,
        msg,
        reason_id,
        dm_type,
        id_str,
        ts,
        sign,
    };
    match live_write::dm_report_request(&params) {
        Ok(p) => send(context, p).await,
        Err(e) => WriteResult::failed(&e),
    }
}

/// 举报一条醒目留言（`Unsafe`）。`reason_id` 同 [`live_dm_report`]。
#[allow(clippy::too_many_arguments)]
pub async fn live_super_chat_report(
    context: VideoWriteContext,
    id: i64,
    room_id: i64,
    uid: i64,
    msg: String,
    reason_id: i64,
    ts: i64,
    token: String,
) -> WriteResult {
    let params = SuperChatReportParams {
        id,
        room_id,
        uid,
        msg,
        reason_id,
        ts,
        token,
    };
    match live_write::super_chat_report_request(&params) {
        Ok(p) => send(context, p).await,
        Err(e) => WriteResult::failed(&e),
    }
}

/// 保存「我的常用」分区。`tags` 是逗号分隔的分区 id。
pub async fn set_live_fav_tag(
    context: VideoWriteContext,
    identity: LiveAppIdentity,
    tags: String,
) -> WriteResult {
    let id = identity.into_api();
    send(context, live_write::set_fav_tag_request(&tags, &id)).await
}

/// 首页直播卡片「不感兴趣」。`id` / `id_type` 取自卡片的反馈理由。
pub async fn live_feedback(
    context: LiveContext,
    identity: LiveAppIdentity,
    room_id: i64,
    id: i64,
    id_type: String,
) -> WriteResult {
    let prepared = live_write::feedback_request(room_id, id, &id_type, &identity.into_api());
    let (ctx, transport) = context.split();
    let joined = init::runtime()
        .spawn(async move { live_write::send_feedback(&transport, &ctx, &prepared).await })
        .await;
    WriteResult::from_result(flatten(joined))
}

// ─────────────────────────── 规则 ───────────────────────────

/// 一个直播举报理由：`code` 是 `reason_id`。
#[derive(Debug, Clone)]
pub struct LiveReportReason {
    pub code: i64,
    pub label: String,
}

/// 直播弹幕 / 醒目留言的举报理由表，顺序即界面顺序。
#[frb(sync)]
pub fn live_report_reasons() -> Vec<LiveReportReason> {
    domain::live_report_reasons()
        .into_iter()
        .map(|r| LiveReportReason {
            code: r.code,
            label: r.label.to_owned(),
        })
        .collect()
}

/// 选了理由之后是否显示补充说明框（直播举报恒为否）。
#[frb(sync)]
pub fn live_report_with_content(reason: Option<i64>) -> bool {
    domain::live_report_with_content(reason)
}

// ─────────────────────────── 发送 ───────────────────────────

async fn send(context: VideoWriteContext, prepared: PreparedWrite) -> WriteResult {
    let (ctx, transport) = context.split();
    let joined = init::runtime()
        .spawn(async move { live_write::send(&transport, &ctx, &prepared).await })
        .await;
    WriteResult::from_result(flatten(joined))
}

fn flatten<T>(
    joined: Result<Result<T, DomainError>, tokio::task::JoinError>,
) -> Result<T, DomainError> {
    match joined {
        Ok(inner) => inner,
        Err(e) => Err(DomainError::new(
            bili_domain::error::ErrorKind::Network,
            format!("写操作任务未完成: {e}"),
        )),
    }
}
