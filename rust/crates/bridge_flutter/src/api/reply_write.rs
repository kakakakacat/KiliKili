//! 评论区写操作的 Dart 导出（#386）。
//!
//! 请求在 `bili_api::reply_write`，规则（赞踩之后的本地状态、菜单项、举报
//! 理由表、回复前缀）在 `bili_domain::reply_action`，Slint 宿主用的是同一套。
//! 这一层只负责把凭据递过去、把失败折成返回值。上下文与视频页写操作同形
//! （[`VideoWriteContext`]：Cookie + 表单里的 csrf）。

use bili_api::reply_write::{self, ReplyAddParams};
use bili_domain::error::DomainError;
use bili_domain::reply_action::{self, ReplyVote};
use flutter_rust_bridge::frb;

use crate::api::init;
use crate::api::reply_grpc::{ReplyEntity, entity_from};
use crate::api::video_write::VideoWriteContext;
use crate::api::write::WriteResult;

/// 评论点赞（`like = true`）或取消。`like` 是目标状态，用
/// [`reply_vote_after_like`] 之前的那份状态算（`action != 1`）。
pub async fn like_reply(
    context: VideoWriteContext,
    reply_type: i64,
    oid: i64,
    rpid: i64,
    like: bool,
) -> WriteResult {
    send(
        context,
        reply_write::like_request(reply_type, oid, rpid, like),
    )
    .await
}

/// 评论点踩（`hate = true`）或取消。
pub async fn hate_reply(
    context: VideoWriteContext,
    reply_type: i64,
    oid: i64,
    rpid: i64,
    hate: bool,
) -> WriteResult {
    send(
        context,
        reply_write::hate_request(reply_type, oid, rpid, hate),
    )
    .await
}

/// UP 主置顶（`top = true`）或取消置顶。
pub async fn reply_top(
    context: VideoWriteContext,
    reply_type: i64,
    oid: i64,
    rpid: i64,
    top: bool,
) -> WriteResult {
    send(
        context,
        reply_write::top_request(reply_type, oid, rpid, top),
    )
    .await
}

/// 举报一条评论。`Unsafe`：传输层不重发，失败由用户决定要不要再举报。
pub async fn reply_report(
    context: VideoWriteContext,
    oid: i64,
    rpid: i64,
    reason: i64,
    content: Option<String>,
    ban_uid: bool,
) -> WriteResult {
    send(
        context,
        reply_write::report_request(oid, rpid, reason, content.as_deref(), ban_uid),
    )
    .await
}

/// 发评论时 @ 到的一个人。
#[derive(Debug, Clone)]
pub struct ReplyAtUser {
    pub name: String,
    pub mid: i64,
}

/// 发评论的回执。成功时 `data` 是服务端回的那条评论；评论发出去了但那条
/// 解析不了时 `data` 与 `error_kind` 都为空（基线同样算成功）。
#[derive(Debug, Clone)]
pub struct ReplyAddResult {
    pub data: Option<ReplyEntity>,
    pub error_kind: Option<String>,
    pub error_detail: Option<String>,
    pub error_code: Option<i64>,
}

/// 发一条评论（`Unsafe`，不重发）。
///
/// `reply_to` 是被回复的那条评论的作者昵称与它的 `root`：回复楼里别人时
/// 正文前要加「回复 @xx :」（[`reply_action::reply_message`]）。`pictures_json`
/// 是已上传配图的 JSON 数组原文。
#[allow(clippy::too_many_arguments)]
pub async fn reply_add(
    context: VideoWriteContext,
    reply_type: i64,
    oid: i64,
    root: i64,
    parent: i64,
    message: String,
    reply_to_name: Option<String>,
    reply_to_root: i64,
    at_users: Vec<ReplyAtUser>,
    pictures_json: Option<String>,
    sync_to_dynamic: bool,
) -> ReplyAddResult {
    let message = reply_action::reply_message(
        &message,
        reply_to_name.as_deref().map(|n| (n, reply_to_root)),
    );
    let params = ReplyAddParams {
        kind: reply_type,
        oid,
        root,
        parent,
        message,
        at_name_to_mid: at_users.into_iter().map(|u| (u.name, u.mid)).collect(),
        pictures_json,
        sync_to_dynamic,
    };
    let (ctx, transport) = context.split();
    let joined = init::runtime()
        .spawn(async move { reply_write::send_add(&transport, &ctx, &params).await })
        .await;
    match flatten(joined) {
        Ok(reply) => ReplyAddResult {
            data: reply.map(entity_from),
            error_kind: None,
            error_detail: None,
            error_code: None,
        },
        Err(e) => ReplyAddResult {
            data: None,
            error_kind: Some(e.kind().to_string()),
            error_detail: Some(e.detail().to_owned()),
            error_code: e.code(),
        },
    }
}

// ─────────────────────────── 规则 ───────────────────────────

/// 一条评论的赞踩状态（镜像 [`ReplyVote`]）。`action`：0 未操作、1 已赞、2 已踩。
#[derive(Debug, Clone, Copy)]
pub struct ReplyVoteState {
    pub action: i64,
    pub like: i64,
}

fn vote(s: ReplyVoteState) -> ReplyVote {
    ReplyVote {
        action: s.action,
        like: s.like,
    }
}

fn state(v: ReplyVote) -> ReplyVoteState {
    ReplyVoteState {
        action: v.action,
        like: v.like,
    }
}

/// 点赞请求成功之后的本地状态。
#[frb(sync)]
pub fn reply_vote_after_like(current: ReplyVoteState) -> ReplyVoteState {
    state(vote(current).after_like())
}

/// 点踩请求成功之后的本地状态。
#[frb(sync)]
pub fn reply_vote_after_dislike(current: ReplyVoteState) -> ReplyVoteState {
    state(vote(current).after_dislike())
}

/// 长按菜单里与身份有关的几项（镜像 [`reply_action::ReplyMenu`]）。
#[derive(Debug, Clone, Copy)]
pub struct ReplyMenuFlags {
    pub delete: bool,
    pub report: bool,
    pub block: bool,
    pub top: bool,
}

/// 菜单项。`root_list`：根评论列表里的一条（不是楼中楼、不是预览里的子评论）。
#[frb(sync)]
pub fn reply_menu(
    viewer_mid: i64,
    up_mid: i64,
    author_mid: i64,
    root_list: bool,
) -> ReplyMenuFlags {
    let m = reply_action::reply_menu(viewer_mid, up_mid, author_mid, root_list);
    ReplyMenuFlags {
        delete: m.delete,
        report: m.report,
        block: m.block,
        top: m.top,
    }
}

/// 举报理由的一组。
#[derive(Debug, Clone)]
pub struct ReplyReportGroup {
    pub title: String,
    pub reasons: Vec<ReplyReportReason>,
}

#[derive(Debug, Clone)]
pub struct ReplyReportReason {
    pub code: i64,
    pub label: String,
}

/// 评论的举报理由表，顺序即界面顺序。
#[frb(sync)]
pub fn comment_report_groups() -> Vec<ReplyReportGroup> {
    reply_action::comment_report_groups()
        .into_iter()
        .map(|g| ReplyReportGroup {
            title: g.title.to_owned(),
            reasons: g
                .reasons
                .into_iter()
                .map(|r| ReplyReportReason {
                    code: r.code,
                    label: r.label.to_owned(),
                })
                .collect(),
        })
        .collect()
}

/// 选了理由之后是否显示补充说明。
#[frb(sync)]
pub fn comment_report_with_content(reason: Option<i64>) -> bool {
    reply_action::report_with_content(reason)
}

/// 补充说明是否必填。
#[frb(sync)]
pub fn comment_report_content_required(reason: Option<i64>) -> bool {
    reply_action::report_content_required(reason)
}

// ─────────────────────────── 发送 ───────────────────────────

async fn send(
    context: VideoWriteContext,
    prepared: bili_api::request::PreparedWrite,
) -> WriteResult {
    let (ctx, transport) = context.split();
    let joined = init::runtime()
        .spawn(async move { reply_write::send(&transport, &ctx, &prepared).await })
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
