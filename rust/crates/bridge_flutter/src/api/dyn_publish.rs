//! 发布 / 转发 / 编辑 / 删除动态与评论区开关的 Dart 导出（#489）。
//!
//! 请求在 `bili_api::dyn_publish`，请求体（正文节点、`scene`、`option`、
//! `upload_id`）在 `bili_domain::dyn_publish`，Slint 宿主以后用同一套。
//! 这一层只负责把凭据递过去、把失败折成返回值。上下文与视频页写操作同形
//! （[`VideoWriteContext`]：Cookie + csrf），账号由 Dart 按接口表给（全落主
//! 账号）。

use std::time::{SystemTime, UNIX_EPOCH};

use bili_api::dyn_publish::{self as api, EditSign};
use bili_domain::dyn_compose;
use bili_domain::dyn_pub_extra;
use bili_domain::dyn_publish as domain;
use bili_domain::error::{DomainError, ErrorKind};
use flutter_rust_bridge::frb;

use crate::api::init;
use crate::api::video_write::VideoWriteContext;
use crate::api::write::WriteResult;

/// 编辑器里一段内容的种类。宿主的「输入中」「普通」「公式」等都传 `Text`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DynEditKind {
    Text,
    At,
    Emoji,
    Vote,
}

/// 编辑器里的一段内容。
#[derive(Debug, Clone)]
pub struct DynEditItem {
    pub kind: DynEditKind,
    /// 显示的文字（文字段用它）。
    pub text: String,
    /// @ 的昵称（不带 `@`）、表情的 `[xxx]`、投票标题。
    pub raw_text: String,
    /// @ 的 mid、投票 id。
    pub id: Option<String>,
}

/// 被转发动态正文里的一个富文本节点。
#[derive(Debug, Clone)]
pub struct DynRepostNode {
    /// `RICH_TEXT_NODE_TYPE_*`。
    pub node_type: String,
    pub orig_text: String,
    pub rid: Option<String>,
}

/// 转发一条转发时，被转的那条动态的作者与正文。
#[derive(Debug, Clone)]
pub struct DynRepostSource {
    pub author_name: String,
    pub author_mid: i64,
    pub nodes: Vec<DynRepostNode>,
}

/// 评论区设置。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DynReplyOption {
    Allow,
    Close,
    Choose,
}

/// 一张图：刚上传好的，或编辑时原有的网络图。
#[derive(Debug, Clone)]
pub struct DynPubPic {
    pub img_width: Option<i64>,
    pub img_height: Option<i64>,
    /// 上传接口给的原值，不取整。
    pub img_size: Option<f64>,
    pub img_src: Option<String>,
}

/// 一次发布 / 转发 / 编辑的内容。
#[derive(Debug, Clone)]
pub struct DynPublishDraft {
    /// 编辑器的纯文本。编辑器里没有任何段时用它。
    pub text: String,
    pub items: Vec<DynEditItem>,
    /// 转发一条转发时接在正文后面的 `//@作者:原文`。
    pub repost_source: Option<DynRepostSource>,
    /// `None` 与空列表不同：空列表也算「带图」（基线 `pics != null`）。
    pub pics: Option<Vec<DynPubPic>>,
    pub title: Option<String>,
    pub topic_id: Option<i64>,
    pub topic_name: Option<String>,
    /// 仅自己可见。
    pub private_pub: bool,
    /// 定时发布的 Unix 秒。编辑时忽略。
    pub publish_time: Option<i64>,
    /// 发布页恒给，转发页给 `None`（整个 `option` 不带）。
    pub reply_option: Option<DynReplyOption>,
    /// 附加的预约 id。编辑时忽略。
    pub attach_reserve_id: Option<i64>,
}

/// 转发的目标。两样都没有就是发新动态。
#[derive(Debug, Clone)]
pub struct DynRepostTarget {
    pub dyn_id_str: Option<String>,
    pub rid: Option<i64>,
    pub dyn_type: Option<i64>,
}

/// 发布成功后的新动态 id。
#[derive(Debug, Clone)]
pub struct DynCreatedData {
    pub dyn_id: Option<i64>,
    pub dyn_id_str: Option<String>,
}

#[derive(Debug, Clone)]
pub struct DynCreateResult {
    pub data: Option<DynCreatedData>,
    pub error_kind: Option<String>,
    pub error_detail: Option<String>,
    pub error_code: Option<i64>,
}

/// 评论区开关的结果。成功时 `toast` 是服务端给的提示（可能没有）。
#[derive(Debug, Clone)]
pub struct ReplySubjectModifyResult {
    pub toast: Option<String>,
    pub error_kind: Option<String>,
    pub error_detail: Option<String>,
    pub error_code: Option<i64>,
}

fn edit_item(item: DynEditItem) -> domain::EditItem {
    domain::EditItem {
        kind: match item.kind {
            DynEditKind::Text => domain::EditKind::Text,
            DynEditKind::At => domain::EditKind::At,
            DynEditKind::Emoji => domain::EditKind::Emoji,
            DynEditKind::Vote => domain::EditKind::Vote,
        },
        text: item.text,
        raw_text: item.raw_text,
        id: item.id,
    }
}

fn repost_source(source: DynRepostSource) -> domain::RepostSource {
    domain::RepostSource {
        author_name: source.author_name,
        author_mid: source.author_mid,
        nodes: source
            .nodes
            .into_iter()
            .map(|n| domain::RepostSourceNode {
                node_type: n.node_type,
                orig_text: n.orig_text,
                rid: n.rid,
            })
            .collect(),
    }
}

fn to_draft(d: DynPublishDraft, editing: bool) -> domain::DynDraft {
    let items: Vec<domain::EditItem> = d.items.into_iter().map(edit_item).collect();
    let source = d.repost_source.map(repost_source);
    domain::DynDraft {
        contents: domain::publish_contents(&d.text, &items, source.as_ref()),
        title: d.title,
        pics: d.pics.map(|pics| {
            pics.into_iter()
                .map(|p| domain::PubPic {
                    img_width: p.img_width,
                    img_height: p.img_height,
                    img_size: p.img_size,
                    img_src: p.img_src,
                })
                .collect()
        }),
        option: domain::PublishOption {
            private_pub: d.private_pub.then_some(1),
            timer_pub_time: if editing { None } else { d.publish_time },
            reply_option: d.reply_option.map(|o| match o {
                DynReplyOption::Allow => domain::ReplyOption::Allow,
                DynReplyOption::Close => domain::ReplyOption::Close,
                DynReplyOption::Choose => domain::ReplyOption::Choose,
            }),
        },
        topic: d.topic_id.map(|id| (id, d.topic_name.unwrap_or_default())),
        attach_reserve_id: if editing { None } else { d.attach_reserve_id },
    }
}

/// 当前 Unix 秒与一个 `upload_id` 随机数种子。
fn clock() -> (i64, u32) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    (
        i64::try_from(now.as_secs()).unwrap_or_default(),
        now.subsec_nanos(),
    )
}

fn flatten<T>(
    joined: Result<Result<T, DomainError>, tokio::task::JoinError>,
) -> Result<T, DomainError> {
    match joined {
        Ok(inner) => inner,
        Err(e) => Err(DomainError::new(
            ErrorKind::Network,
            format!("写操作任务未完成: {e}"),
        )),
    }
}

/// 发新动态或转发。`mid` 是主账号 mid。
pub async fn create_dynamic(
    context: VideoWriteContext,
    mid: i64,
    draft: DynPublishDraft,
    repost: Option<DynRepostTarget>,
) -> DynCreateResult {
    let target = repost.map_or_else(domain::RepostTarget::default, |r| domain::RepostTarget {
        dyn_id_str: r.dyn_id_str,
        rid: r.rid,
        dyn_type: r.dyn_type,
    });
    let (now, seed) = clock();
    let upload_id = domain::upload_id(mid, target.rid.is_some(), now, seed);
    let prepared = api::create_request(&to_draft(draft, false), &target, &upload_id);
    let (ctx, transport) = context.split();
    let joined = init::runtime()
        .spawn(async move { api::send_create(&transport, &ctx, &prepared).await })
        .await;
    match flatten(joined) {
        Ok(c) => DynCreateResult {
            data: Some(DynCreatedData {
                dyn_id: c.dyn_id,
                dyn_id_str: c.dyn_id_str,
            }),
            error_kind: None,
            error_detail: None,
            error_code: None,
        },
        Err(e) => DynCreateResult {
            data: None,
            error_kind: Some(e.kind().to_string()),
            error_detail: Some(e.detail().to_owned()),
            error_code: e.code(),
        },
    }
}

/// 编辑动态。`repost_dyn_id` 是被编辑的这条转发所转的原动态；`mixin_key`
/// 与 `wts` 用于查询串的 WBI 签名（csrf 在签名里，取自 `context.csrf`）。
pub async fn edit_dynamic(
    context: VideoWriteContext,
    mid: i64,
    dyn_id: String,
    repost_dyn_id: Option<String>,
    draft: DynPublishDraft,
    mixin_key: String,
    wts: i64,
) -> WriteResult {
    let (_, seed) = clock();
    let upload_id = domain::upload_id(mid, false, wts, seed);
    let csrf = context.csrf.clone().unwrap_or_default();
    let prepared = api::edit_request(
        &to_draft(draft, true),
        &dyn_id,
        repost_dyn_id.as_deref(),
        &upload_id,
        &EditSign {
            csrf: &csrf,
            mixin_key: &mixin_key,
            wts,
        },
    );
    send(context, prepared).await
}

/// 删除动态。
pub async fn remove_dynamic(context: VideoWriteContext, dyn_id_str: String) -> WriteResult {
    send(context, api::remove_request(&dyn_id_str)).await
}

/// 评论区开关 / 精选（动态详情「互动设置」）。
pub async fn reply_subject_modify(
    context: VideoWriteContext,
    oid: i64,
    reply_type: i64,
    action: i64,
) -> ReplySubjectModifyResult {
    let (ctx, transport) = context.split();
    let joined = init::runtime()
        .spawn(async move {
            api::send_reply_subject_modify(&transport, &ctx, oid, reply_type, action).await
        })
        .await;
    match flatten(joined) {
        Ok(toast) => ReplySubjectModifyResult {
            toast,
            error_kind: None,
            error_detail: None,
            error_code: None,
        },
        Err(e) => ReplySubjectModifyResult {
            toast: None,
            error_kind: Some(e.kind().to_string()),
            error_detail: Some(e.detail().to_owned()),
            error_code: e.code(),
        },
    }
}

async fn send(
    context: VideoWriteContext,
    prepared: bili_api::request::PreparedWrite,
) -> WriteResult {
    let (ctx, transport) = context.split();
    let joined = init::runtime()
        .spawn(async move { api::send(&transport, &ctx, &prepared).await })
        .await;
    WriteResult::from_result(flatten(joined))
}

// ─────────────────────────── 编辑页的判定（#497） ───────────────────────────

/// 编辑时还原出来的一段的种类（`Common`：BV / 话题 / 抽奖 / 查看图片，按文字发）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DynSeedKind {
    Text,
    Common,
    At,
    Emoji,
    Vote,
}

/// 原动态正文的一个节点。
#[derive(Debug, Clone)]
pub struct DynEditSourceNode {
    /// `RICH_TEXT_NODE_TYPE_*`。
    pub node_type: String,
    pub orig_text: Option<String>,
    pub rid: Option<String>,
    pub emoji_url: Option<String>,
}

/// 还原出来的一段（规则见 `bili_domain::dyn_compose::edit_items`）。
#[derive(Debug, Clone)]
pub struct DynEditSeedItem {
    pub kind: DynSeedKind,
    pub text: String,
    /// 只有表情给（`[xxx]`）。
    pub raw_text: Option<String>,
    pub id: Option<String>,
    pub emoji_url: Option<String>,
}

/// 编辑动态时，原动态正文节点 → 编辑器的段。
#[frb(sync)]
#[must_use]
pub fn dyn_edit_seed_items(nodes: Vec<DynEditSourceNode>) -> Vec<DynEditSeedItem> {
    let nodes: Vec<dyn_compose::SourceNode> = nodes
        .into_iter()
        .map(|n| dyn_compose::SourceNode {
            node_type: n.node_type,
            orig_text: n.orig_text,
            rid: n.rid,
            emoji_url: n.emoji_url,
        })
        .collect();
    dyn_compose::edit_items(&nodes)
        .into_iter()
        .map(|s| DynEditSeedItem {
            kind: match s.kind {
                dyn_compose::SeedKind::Text => DynSeedKind::Text,
                dyn_compose::SeedKind::Common => DynSeedKind::Common,
                dyn_compose::SeedKind::At => DynSeedKind::At,
                dyn_compose::SeedKind::Emoji => DynSeedKind::Emoji,
                dyn_compose::SeedKind::Vote => DynSeedKind::Vote,
            },
            text: s.text,
            raw_text: s.raw_text,
            id: s.id,
            emoji_url: s.emoji_url,
        })
        .collect()
}

/// 编辑时评论设置的初值是否为「关闭评论」（读评论区回的业务码）。
#[frb(sync)]
#[must_use]
pub fn dyn_edit_reply_closed(reply_error_code: Option<i64>) -> bool {
    dyn_compose::edit_reply_closed(reply_error_code)
}

/// 时、分。
#[derive(Debug, Clone, Copy)]
pub struct DynClock {
    pub hour: i32,
    pub minute: i32,
}

/// 定时发布选时间时的默认值（现在往后 6 分钟）。
#[frb(sync)]
#[must_use]
pub fn dyn_timer_pub_default(now_hour: i32, now_minute: i32) -> DynClock {
    let (hour, minute) = dyn_compose::timer_pub_default(now_hour, now_minute);
    DynClock { hour, minute }
}

/// 定时发布选的时间能不能用（`same_day`：选的是不是今天）。
#[frb(sync)]
#[must_use]
pub fn dyn_timer_pub_ok(
    same_day: bool,
    now_hour: i32,
    now_minute: i32,
    hour: i32,
    minute: i32,
) -> bool {
    dyn_compose::timer_pub_ok(same_day, now_hour, now_minute, hour, minute)
}

// ─────────────────── 投票 / 预约页的判定（#498） ───────────────────

/// 投票 / 预约页输入框的上限（规则见 `bili_domain::dyn_pub_extra`）。
#[derive(Debug, Clone, Copy)]
pub struct DynExtraLimits {
    pub vote_title: u32,
    pub vote_desc: u32,
    pub vote_option: u32,
    pub vote_options_max: u32,
    pub reserve_title: u32,
    /// 截止 / 开播时间最晚选到今天之后第几天。
    pub pick_max_days: i64,
}

#[frb(sync)]
#[must_use]
pub fn dyn_extra_limits() -> DynExtraLimits {
    let l = dyn_pub_extra::limits();
    let n = |v: usize| u32::try_from(v).unwrap_or(u32::MAX);
    DynExtraLimits {
        vote_title: n(l.vote_title),
        vote_desc: n(l.vote_desc),
        vote_option: n(l.vote_option),
        vote_options_max: n(l.vote_options_max),
        reserve_title: n(l.reserve_title),
        pick_max_days: l.pick_max_days,
    }
}

/// 投票页上的一个选项（只要判定用的两样）。
#[derive(Debug, Clone)]
pub struct DynVoteOptionInput {
    pub desc: String,
    pub img_url: String,
}

/// 「发起投票」可不可以点。
#[frb(sync)]
#[must_use]
pub fn dyn_vote_can_create(
    title: String,
    image_vote: bool,
    options: Vec<DynVoteOptionInput>,
) -> bool {
    let options: Vec<dyn_pub_extra::VoteOptionDraft> = options
        .into_iter()
        .map(|o| dyn_pub_extra::VoteOptionDraft {
            desc: o.desc,
            img_url: o.img_url,
            ..dyn_pub_extra::VoteOptionDraft::default()
        })
        .collect();
    dyn_pub_extra::vote_can_create(&title, image_vote, &options)
}

/// 还能不能「添加选项」（`len` 是现有选项数）。
#[frb(sync)]
#[must_use]
pub fn dyn_vote_can_add(len: u32) -> bool {
    dyn_pub_extra::vote_can_add(usize::try_from(len).unwrap_or(usize::MAX))
}

/// 选项能不能删。
#[frb(sync)]
#[must_use]
pub fn dyn_vote_can_remove(len: u32) -> bool {
    dyn_pub_extra::vote_can_remove(usize::try_from(len).unwrap_or(usize::MAX))
}

/// 删掉一个选项后「最多选几项」。
#[frb(sync)]
#[must_use]
pub fn dyn_vote_choice_after_remove(choice_cnt: i32, remaining: u32) -> i32 {
    dyn_pub_extra::vote_choice_after_remove(
        choice_cnt,
        usize::try_from(remaining).unwrap_or(usize::MAX),
    )
}

/// 选好的截止 / 开播时间能不能用（Unix 秒）。
#[frb(sync)]
#[must_use]
pub fn dyn_pick_time_ok(target_secs: i64, now_secs: i64) -> bool {
    dyn_pub_extra::pick_time_ok(target_secs, now_secs)
}

/// 「添加预约」可不可以点。
#[frb(sync)]
#[must_use]
pub fn dyn_reserve_can_create(title: String) -> bool {
    dyn_pub_extra::reserve_can_create(&title)
}
