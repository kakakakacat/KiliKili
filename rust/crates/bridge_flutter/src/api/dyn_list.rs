//! 转发列表、话题 feed / 折叠、@ 提及搜索的 FRB 导出（#488）。
//!
//! 规则在 `bili_domain::dyn_list`，请求与解析在 `bili_api::dyn_list`。

use bili_api::dyn_list;
use bili_domain::dyn_list as domain;
use bili_domain::error::{DomainError, ErrorKind};

use crate::api::{
    dynamic::{DynamicAuthor, DynamicReadContext},
    grpc::GrpcContext,
    init,
};

// ======================================== 转发列表

/// 见 `bili_domain::dyn_list::RepostNodeKind`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepostNodeKind {
    Text,
    Emote,
    Link,
    Vote,
    Pics,
}

/// 链接前面的小图标。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepostLinkIcon {
    None,
    Url,
    Play,
}

#[derive(Debug, Clone)]
pub struct RepostPic {
    pub src: String,
    pub width: i64,
    pub height: i64,
}

/// 转发正文的一段。字段按 [`RepostNodeKind`] 取用，其余是默认值。
#[derive(Debug, Clone)]
pub struct RepostNode {
    pub kind: RepostNodeKind,
    pub text: String,
    pub url: String,
    pub icon: RepostLinkIcon,
    /// 表情边长倍数（基线 × 20 逻辑像素）。
    pub emote_scale: f64,
    pub vote_id: i64,
    pub pics: Vec<RepostPic>,
}

#[derive(Debug, Clone)]
pub struct RepostItem {
    pub dyn_id_str: String,
    /// 为空时这一条画成空（基线如此），但仍占列表位置。
    pub author: Option<DynamicAuthor>,
    pub ptime_label_text: String,
    pub nodes: Vec<RepostNode>,
}

#[derive(Debug, Clone)]
pub struct RepostListPage {
    pub items: Vec<RepostItem>,
    pub offset: String,
    pub has_more: bool,
    pub total_count: i64,
}

#[derive(Debug, Clone)]
pub struct RepostListResult {
    pub data: Option<RepostListPage>,
    pub error_kind: Option<String>,
    pub error_detail: Option<String>,
    pub error_code: Option<i64>,
}

fn author(a: bili_domain::dynamic::DynamicAuthor) -> DynamicAuthor {
    DynamicAuthor {
        mid: a.mid,
        name: a.name,
        face: a.face,
        sign: a.sign,
        level: a.level,
        is_senior_member: a.is_senior_member,
        pendant_image: a.pendant_image,
        vip_status: a.vip_status,
        vip_type: a.vip_type,
        official_type: a.official_type,
    }
}

fn node(n: domain::RepostNode) -> RepostNode {
    RepostNode {
        kind: match n.kind {
            domain::RepostNodeKind::Text => RepostNodeKind::Text,
            domain::RepostNodeKind::Emote => RepostNodeKind::Emote,
            domain::RepostNodeKind::Link => RepostNodeKind::Link,
            domain::RepostNodeKind::Vote => RepostNodeKind::Vote,
            domain::RepostNodeKind::Pics => RepostNodeKind::Pics,
        },
        text: n.text,
        url: n.url,
        icon: match n.icon {
            domain::RepostLinkIcon::None => RepostLinkIcon::None,
            domain::RepostLinkIcon::Url => RepostLinkIcon::Url,
            domain::RepostLinkIcon::Play => RepostLinkIcon::Play,
        },
        emote_scale: n.emote_scale,
        vote_id: n.vote_id,
        pics: n
            .pics
            .into_iter()
            .map(|p| RepostPic {
                src: p.src,
                width: p.width,
                height: p.height,
            })
            .collect(),
    }
}

/// 动态转发列表一页（App gRPC `RepostList`）。`offset` 首页传 `None`，
/// 之后原样传回上一页的 `offset`。
pub async fn fetch_repost_list(
    context: GrpcContext,
    dynamic_id: String,
    offset: Option<String>,
) -> RepostListResult {
    let (ctx, transport) = context.split();
    let result = init::runtime()
        .spawn(async move {
            dyn_list::fetch_repost_list(&transport, &ctx, &dynamic_id, offset.as_deref()).await
        })
        .await
        .unwrap_or_else(|_| Err(unfinished("动态转发列表")));
    match result {
        Ok(page) => RepostListResult {
            data: Some(RepostListPage {
                items: page
                    .items
                    .into_iter()
                    .map(|item| RepostItem {
                        dyn_id_str: item.dyn_id_str,
                        author: item.author.map(author),
                        ptime_label_text: item.ptime_label_text,
                        nodes: item.nodes.into_iter().map(node).collect(),
                    })
                    .collect(),
                offset: page.offset,
                has_more: page.has_more,
                total_count: page.total_count,
            }),
            error_kind: None,
            error_detail: None,
            error_code: None,
        },
        Err(error) => RepostListResult {
            data: None,
            error_kind: Some(error.kind().to_string()),
            error_detail: Some(error.detail().into()),
            error_code: error.code(),
        },
    }
}

// ======================================== 话题 feed

#[derive(Debug, Clone)]
pub struct TopicSortOption {
    pub sort_by: i32,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct TopicFoldCard {
    pub count: Option<i64>,
    pub desc: String,
}

/// 话题 feed 的一张卡。宿主按「动态卡 → 折叠卡 → 显示 `topic_type`」
/// 的顺序判（同基线）。
#[derive(Debug, Clone)]
pub struct TopicFeedCard {
    pub dynamic_id_str: Option<String>,
    /// 动态卡的原始 JSON。**过渡用**：Flutter 卡片组件还在吃
    /// `DynamicItemModel`，同 `DynFeedItem.raw_json`，随它一起删。
    pub dynamic_raw_json: Option<String>,
    pub fold: Option<TopicFoldCard>,
    pub topic_type: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TopicFeedPage {
    pub cards: Vec<TopicFeedCard>,
    /// 下一页游标，原样传回。
    pub offset: Option<String>,
    pub is_end: bool,
    /// 排序项；为空时不画排序条。
    pub sort_options: Vec<TopicSortOption>,
    /// 下一次请求用的排序（基线每页都拿 `show_sort_by` 覆盖，缺了回到 0）。
    pub sort_by: i32,
}

/// `page` 为空表示服务端没给 `topic_card_list`：成功，但没有这一页
/// （基线 `Success(null)`）。
#[derive(Debug, Clone)]
pub struct TopicFeedData {
    pub page: Option<TopicFeedPage>,
}

#[derive(Debug, Clone)]
pub struct TopicFeedResult {
    pub data: Option<TopicFeedData>,
    pub error_kind: Option<String>,
    pub error_detail: Option<String>,
    pub error_code: Option<i64>,
}

fn topic_result(result: Result<dyn_list::TopicFeedRaw, DomainError>) -> TopicFeedResult {
    match result {
        Ok(raw) => TopicFeedResult {
            data: Some(TopicFeedData {
                page: raw.page.map(|page| TopicFeedPage {
                    cards: page
                        .cards
                        .into_iter()
                        .zip(raw.raw_dynamics)
                        .map(|(card, raw_json)| TopicFeedCard {
                            dynamic_id_str: card.dynamic.and_then(|d| d.id_str),
                            dynamic_raw_json: raw_json,
                            fold: card.fold.map(|f| TopicFoldCard {
                                count: f.count,
                                desc: f.desc,
                            }),
                            topic_type: card.topic_type,
                        })
                        .collect(),
                    offset: page.offset,
                    is_end: page.is_end,
                    sort_options: page
                        .sort_options
                        .into_iter()
                        .map(|o| TopicSortOption {
                            sort_by: o.sort_by,
                            name: o.name,
                        })
                        .collect(),
                    sort_by: page.sort_by,
                }),
            }),
            error_kind: None,
            error_detail: None,
            error_code: None,
        },
        Err(error) => TopicFeedResult {
            data: None,
            error_kind: Some(error.kind().to_string()),
            error_detail: Some(error.detail().into()),
            error_code: error.code(),
        },
    }
}

/// 话题 feed 一页（`/x/polymer/web-dynamic/v1/feed/topic`）。`offset`
/// 首屏传 `None`；刷新时基线传空串，照传。
pub async fn topic_feed(
    context: DynamicReadContext,
    topic_id: String,
    sort_by: i32,
    offset: Option<String>,
) -> TopicFeedResult {
    let (ctx, transport) = context.into_request();
    let result = init::runtime()
        .spawn(async move {
            dyn_list::fetch_topic_feed(&transport, &ctx, &topic_id, sort_by, offset.as_deref())
                .await
        })
        .await
        .unwrap_or_else(|_| Err(unfinished("话题动态")));
    topic_result(result)
}

/// 话题的折叠内容（`/x/topic/web/details/fold`）。宿主拿它替换掉列表
/// 末尾那张折叠卡。
pub async fn topic_fold(
    context: DynamicReadContext,
    topic_id: String,
    sort_by: i32,
) -> TopicFeedResult {
    let (ctx, transport) = context.into_request();
    let result = init::runtime()
        .spawn(
            async move { dyn_list::fetch_topic_fold(&transport, &ctx, &topic_id, sort_by).await },
        )
        .await
        .unwrap_or_else(|_| Err(unfinished("话题折叠内容")));
    topic_result(result)
}

// ======================================== @ 提及搜索

#[derive(Debug, Clone)]
pub struct MentionUser {
    pub uid: String,
    pub name: String,
    pub face: String,
    pub fans: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct MentionGroup {
    pub name: String,
    pub users: Vec<MentionUser>,
}

#[derive(Debug, Clone)]
pub struct MentionResult {
    pub data: Option<Vec<MentionGroup>>,
    pub error_kind: Option<String>,
    pub error_detail: Option<String>,
    pub error_code: Option<i64>,
}

/// @ 提及搜索（要登录）。`keyword` 为空时服务端返回默认分组。
pub async fn mention_search(context: DynamicReadContext, keyword: String) -> MentionResult {
    let (ctx, transport) = context.into_request();
    let result = init::runtime()
        .spawn(async move { dyn_list::fetch_mention(&transport, &ctx, &keyword).await })
        .await
        .unwrap_or_else(|_| Err(unfinished("@ 搜索")));
    match result {
        Ok(groups) => MentionResult {
            data: Some(
                groups
                    .into_iter()
                    .map(|g| MentionGroup {
                        name: g.name,
                        users: g
                            .users
                            .into_iter()
                            .map(|u| MentionUser {
                                uid: u.uid,
                                name: u.name,
                                face: u.face,
                                fans: u.fans,
                            })
                            .collect(),
                    })
                    .collect(),
            ),
            error_kind: None,
            error_detail: None,
            error_code: None,
        },
        Err(error) => MentionResult {
            data: None,
            error_kind: Some(error.kind().to_string()),
            error_detail: Some(error.detail().into()),
            error_code: error.code(),
        },
    }
}

fn unfinished(what: &str) -> DomainError {
    DomainError::new(ErrorKind::Protocol, format!("{what}工作任务未完成"))
}
