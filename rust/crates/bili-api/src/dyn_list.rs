//! 转发列表（App gRPC）、话题 feed / 折叠与 @ 提及搜索（#488）。
//!
//! 模型与规则在 `bili_domain::dyn_list`。
//!
//! ## 转发列表为什么手写 prost 消息、不走 proto-generator
//!
//! 同一个服务的 `LikeList` 已经是这么做的（见 [`crate::dynamic`]）：
//! `RepostListRsp.list` 是 `DynamicItem`，它的 `Module` 是一个四十多支的
//! oneof，每一支再往下拖一棵树。界面只读其中三支（作者、描述、opus 摘要）
//! 的十几个字段，生成器那条路要为此写二十来条裁剪规则并背上几个大枚举。
//! 这里只声明用得上的字段号，prost 对其余字段按未知字段跳过。
//!
//! 字段号取自基线 `v0.1.0:lib/grpc/bilibili/app/dynamic/v2.pbjson.dart`，fixture
//! 由基线编码器写出（`tool/fixture-gen/dyn_repost_fixture.dart`），两端
//! 对同一串字节的理解由 golden 测试钉住。

use bili_domain::{
    dyn_card::FEED_FEATURES,
    dyn_list::{
        MentionGroup, MentionUser, RepostItem, RepostLinkIcon, RepostListPage, RepostNode,
        RepostNodeKind, RepostPic, TopicCard, TopicFeedPage, TopicFoldCard, TopicSortOption,
    },
    dynamic::DynamicAuthor,
    error::{DomainError, ErrorKind},
};
use prost::Message;
use serde_json::Value;

use crate::dyn_feed::{array, int, obj, parse_card, string};
use crate::envelope::kind_for_code;
use crate::grpc;
use crate::http::{HttpTransport, RequestContext, RetryPolicy};
use crate::request::PreparedRequest;

pub mod path {
    /// 照抄基线 `v0.1.0:lib/grpc/url.dart` 的 `GrpcUrl.repostList`。
    pub const REPOST_LIST: &str = "/bilibili.app.dynamic.v2.Dynamic/RepostList";
    pub const TOPIC_FEED: &str = "/x/polymer/web-dynamic/v1/feed/topic";
    pub const TOPIC_FOLD: &str = "/x/topic/web/details/fold";
    pub const MENTION: &str = "/x/polymer/web-dynamic/v1/mention/search";
}

/// 话题 feed 每页条数，照抄基线。
pub const TOPIC_PAGE_SIZE: i64 = 20;

const WEB_LOCATION_MENTION: &str = "333.1365";

// ======================================== 转发列表（gRPC）

/// `RepostType.repost_general`。基线显式设置，不是默认的 `repost_hot`(0)。
const REPOST_GENERAL: i32 = 1;

#[derive(Clone, PartialEq, Message)]
struct RepostListReq {
    #[prost(string, optional, tag = "1")]
    dynamic_id: Option<String>,
    #[prost(int64, optional, tag = "2")]
    dyn_type: Option<i64>,
    #[prost(int64, optional, tag = "3")]
    rid: Option<i64>,
    #[prost(string, optional, tag = "4")]
    offset: Option<String>,
    #[prost(string, optional, tag = "5")]
    from: Option<String>,
    #[prost(int32, optional, tag = "6")]
    repost_type: Option<i32>,
}

#[derive(Clone, PartialEq, Message)]
struct RepostListRsp {
    #[prost(message, repeated, tag = "1")]
    list: Vec<DynamicItem>,
    #[prost(string, optional, tag = "2")]
    offset: Option<String>,
    #[prost(bool, optional, tag = "3")]
    has_more: Option<bool>,
    #[prost(int64, optional, tag = "4")]
    total_count: Option<i64>,
}

#[derive(Clone, PartialEq, Message)]
struct DynamicItem {
    #[prost(message, repeated, tag = "3")]
    modules: Vec<Module>,
    #[prost(message, optional, tag = "4")]
    extend: Option<Extend>,
}

#[derive(Clone, PartialEq, Message)]
struct Extend {
    #[prost(string, optional, tag = "1")]
    dyn_id_str: Option<String>,
    #[prost(message, optional, tag = "20")]
    opus_summary: Option<ModuleOpusSummary>,
}

/// `Module` 的 `module_item` 是 oneof；只声明用得上的三支，按普通可选
/// 字段解码（一条消息里本来只会出现其中一支）。
#[derive(Clone, PartialEq, Message)]
struct Module {
    #[prost(int32, optional, tag = "1")]
    module_type: Option<i32>,
    #[prost(message, optional, tag = "2")]
    module_author: Option<ModuleAuthor>,
    #[prost(message, optional, tag = "4")]
    module_desc: Option<ModuleDesc>,
    #[prost(message, optional, tag = "30")]
    module_opus_summary: Option<ModuleOpusSummary>,
}

/// `DynModuleType` 里用得上的三个值。
const MODULE_AUTHOR: i32 = 1;
const MODULE_DESC: i32 = 3;
const MODULE_OPUS_SUMMARY: i32 = 30;

#[derive(Clone, PartialEq, Message)]
struct ModuleAuthor {
    #[prost(string, optional, tag = "2")]
    ptime_label_text: Option<String>,
    #[prost(message, optional, tag = "3")]
    author: Option<UserInfo>,
}

#[derive(Clone, PartialEq, Message)]
struct UserInfo {
    #[prost(int64, optional, tag = "1")]
    mid: Option<i64>,
    #[prost(string, optional, tag = "2")]
    name: Option<String>,
    #[prost(string, optional, tag = "3")]
    face: Option<String>,
    #[prost(message, optional, tag = "4")]
    official: Option<OfficialVerify>,
    #[prost(message, optional, tag = "5")]
    vip: Option<VipInfo>,
    #[prost(message, optional, tag = "8")]
    pendant: Option<UserPendant>,
    #[prost(int32, optional, tag = "10")]
    level: Option<i32>,
    #[prost(string, optional, tag = "11")]
    sign: Option<String>,
    #[prost(int32, optional, tag = "15")]
    is_senior_member: Option<i32>,
}

#[derive(Clone, PartialEq, Message)]
struct OfficialVerify {
    #[prost(int32, optional, tag = "1")]
    r#type: Option<i32>,
}

#[derive(Clone, PartialEq, Message)]
struct VipInfo {
    #[prost(int32, optional, tag = "1")]
    r#type: Option<i32>,
    #[prost(int32, optional, tag = "2")]
    status: Option<i32>,
}

#[derive(Clone, PartialEq, Message)]
struct UserPendant {
    #[prost(string, optional, tag = "3")]
    image: Option<String>,
}

#[derive(Clone, PartialEq, Message)]
struct ModuleDesc {
    #[prost(message, repeated, tag = "1")]
    desc: Vec<Description>,
}

#[derive(Clone, PartialEq, Message)]
struct Description {
    #[prost(string, optional, tag = "1")]
    text: Option<String>,
    #[prost(int32, optional, tag = "2")]
    r#type: Option<i32>,
    #[prost(string, optional, tag = "3")]
    uri: Option<String>,
    #[prost(int32, optional, tag = "11")]
    emoji_size: Option<i32>,
}

/// `DescType.desc_type_emoji`。
const DESC_TYPE_EMOJI: i32 = 9;

#[derive(Clone, PartialEq, Message)]
struct ModuleOpusSummary {
    #[prost(message, optional, tag = "2")]
    summary: Option<Paragraph>,
}

#[derive(Clone, PartialEq, Message)]
struct Paragraph {
    #[prost(message, optional, tag = "3")]
    text: Option<TextParagraph>,
}

#[derive(Clone, PartialEq, Message)]
struct TextParagraph {
    #[prost(message, repeated, tag = "1")]
    nodes: Vec<TextNode>,
}

#[derive(Clone, PartialEq, Message)]
struct TextNode {
    #[prost(int32, optional, tag = "1")]
    node_type: Option<i32>,
    #[prost(string, optional, tag = "2")]
    raw_text: Option<String>,
    #[prost(message, optional, tag = "4")]
    emote: Option<EmoteNode>,
    #[prost(message, optional, tag = "5")]
    link: Option<LinkNode>,
}

/// `TextNode.TextNodeType.EMOTE`。
const NODE_EMOTE: i32 = 2;

#[derive(Clone, PartialEq, Message)]
struct WordNode {
    #[prost(string, optional, tag = "1")]
    words: Option<String>,
}

#[derive(Clone, PartialEq, Message)]
struct EmoteNode {
    #[prost(message, optional, tag = "1")]
    raw_text: Option<WordNode>,
    #[prost(string, optional, tag = "2")]
    emote_url: Option<String>,
    #[prost(message, optional, tag = "3")]
    emote_width: Option<EmoteSize>,
}

#[derive(Clone, PartialEq, Message)]
struct EmoteSize {
    #[prost(int32, optional, tag = "2")]
    emoji_size: Option<i32>,
}

#[derive(Clone, PartialEq, Message)]
struct LinkNode {
    #[prost(message, optional, tag = "1")]
    show_text: Option<WordNode>,
    #[prost(string, optional, tag = "2")]
    link: Option<String>,
    #[prost(int32, optional, tag = "6")]
    link_type_enum: Option<i32>,
    #[prost(string, optional, tag = "7")]
    biz_id: Option<String>,
    #[prost(message, optional, tag = "12")]
    link_pics: Option<MdlDynDraw>,
}

/// `LinkNodeType` 里有分支的几个值。
mod link_type {
    pub const VOTE: i32 = 3;
    pub const OGV_SS: i32 = 8;
    pub const OGV_EP: i32 = 9;
    pub const URL: i32 = 16;
    pub const REPOST_PIC_URL: i32 = 32;
    pub const REPOST_PIC_DYN_URL: i32 = 33;
}

#[derive(Clone, PartialEq, Message)]
struct MdlDynDraw {
    #[prost(message, repeated, tag = "1")]
    items: Vec<MdlDynDrawItem>,
}

#[derive(Clone, PartialEq, Message)]
struct MdlDynDrawItem {
    #[prost(string, optional, tag = "1")]
    src: Option<String>,
    #[prost(int64, optional, tag = "2")]
    width: Option<i64>,
    #[prost(int64, optional, tag = "3")]
    height: Option<i64>,
}

/// 转发列表请求体。`dyn_type` / `rid` / `from` 基线不设，不传的字段整个
/// 缺席；`offset` 首页不设，空串同样不设。
#[must_use]
pub fn repost_list_request(dynamic_id: &str, offset: Option<&str>) -> Vec<u8> {
    RepostListReq {
        dynamic_id: Some(dynamic_id.to_owned()),
        dyn_type: None,
        rid: None,
        // 基线把上一页的 `offset` 原样塞回；proto3 不编码空串，所以空串
        // 等于不设。
        offset: offset.filter(|o| !o.is_empty()).map(str::to_owned),
        from: None,
        repost_type: Some(REPOST_GENERAL),
    }
    .encode_to_vec()
}

/// # Errors
/// protobuf 消息损坏时返回协议错误。
pub fn parse_repost_list(bytes: &[u8]) -> Result<RepostListPage, DomainError> {
    let reply = RepostListRsp::decode(bytes)
        .map_err(|_| DomainError::new(ErrorKind::Protocol, "动态转发列表 protobuf 解码失败"))?;
    Ok(RepostListPage {
        items: reply.list.into_iter().map(repost_item).collect(),
        offset: reply.offset.unwrap_or_default(),
        has_more: reply.has_more.unwrap_or_default(),
        total_count: reply.total_count.unwrap_or_default(),
    })
}

/// 一条转发。口径逐条照抄基线 `DynRepostItem.build`：
///
/// - 摘要先看 `extend.opus_summary`，没有再取**第一个** opus 摘要模块；
///   作者与描述取**最后一个**（基线是循环里直接赋值）；
/// - 按模块的 `module_type` 认，不看 oneof 实际是哪一支——基线 protobuf 库
///   对没设的子消息返回空实例，所以「类型对、内容缺」的模块在基线里是一个
///   空作者 / 空描述，这里同样当成空的；
/// - 有摘要就只画摘要（哪怕摘要是空的），否则画描述。
fn repost_item(item: DynamicItem) -> RepostItem {
    let extend = item.extend.unwrap_or_default();
    let mut summary = extend.opus_summary;
    let mut author = None;
    let mut desc = None;
    for module in item.modules {
        match module.module_type.unwrap_or_default() {
            MODULE_AUTHOR => author = Some(module.module_author.unwrap_or_default()),
            MODULE_OPUS_SUMMARY => {
                if summary.is_none() {
                    summary = Some(module.module_opus_summary.unwrap_or_default());
                }
            }
            MODULE_DESC => desc = Some(module.module_desc.unwrap_or_default()),
            _ => {}
        }
    }
    let nodes = if let Some(summary) = summary {
        summary
            .summary
            .and_then(|p| p.text)
            .map(|t| t.nodes.into_iter().map(summary_node).collect())
            .unwrap_or_default()
    } else if let Some(desc) = desc {
        desc.desc.into_iter().map(desc_node).collect()
    } else {
        Vec::new()
    };
    let ptime_label_text = author
        .as_ref()
        .and_then(|a| a.ptime_label_text.clone())
        .unwrap_or_default();
    RepostItem {
        dyn_id_str: extend.dyn_id_str.unwrap_or_default(),
        author: author.map(|a| repost_author(a.author.unwrap_or_default())),
        ptime_label_text,
        nodes,
    }
}

fn repost_author(user: UserInfo) -> DynamicAuthor {
    DynamicAuthor {
        mid: user.mid.unwrap_or_default(),
        name: user.name.unwrap_or_default(),
        face: user.face.unwrap_or_default(),
        sign: user.sign.unwrap_or_default(),
        level: user.level.unwrap_or_default(),
        is_senior_member: user.is_senior_member.unwrap_or_default() == 1,
        pendant_image: user.pendant.map(|p| p.image.unwrap_or_default()),
        vip_status: user.vip.as_ref().map(|v| v.status.unwrap_or_default()),
        vip_type: user.vip.map(|v| v.r#type.unwrap_or_default()),
        official_type: user.official.map(|o| o.r#type.unwrap_or_default()),
    }
}

/// opus 摘要的一个节点。基线 `_parseSummary`。
fn summary_node(node: TextNode) -> RepostNode {
    let raw_text = node.raw_text.unwrap_or_default();
    if node.node_type == Some(NODE_EMOTE)
        && let Some(emote) = node.emote
    {
        return RepostNode {
            kind: RepostNodeKind::Emote,
            text: emote.raw_text.and_then(|w| w.words).unwrap_or_default(),
            url: emote.emote_url.unwrap_or_default(),
            emote_scale: emote_scale(emote.emote_width.map(|w| w.emoji_size)),
            ..RepostNode::text(String::new())
        };
    }
    let Some(link) = node.link else {
        return RepostNode::text(raw_text);
    };
    let link_type = link.link_type_enum.unwrap_or_default();
    if matches!(
        link_type,
        link_type::REPOST_PIC_URL | link_type::REPOST_PIC_DYN_URL
    ) && let Some(pics) = link.link_pics
    {
        return RepostNode {
            kind: RepostNodeKind::Pics,
            pics: pics
                .items
                .into_iter()
                .map(|p| RepostPic {
                    src: p.src.unwrap_or_default(),
                    width: p.width.unwrap_or_default(),
                    height: p.height.unwrap_or_default(),
                })
                .collect(),
            ..RepostNode::text(String::new())
        };
    }
    if link_type == link_type::VOTE
        && let Some(biz_id) = link.biz_id
    {
        return RepostNode {
            kind: RepostNodeKind::Vote,
            vote_id: biz_id.parse().unwrap_or(-1),
            ..RepostNode::text(raw_text)
        };
    }
    let icon = match link_type {
        link_type::URL => RepostLinkIcon::Url,
        link_type::OGV_SS | link_type::OGV_EP => RepostLinkIcon::Play,
        _ => RepostLinkIcon::None,
    };
    RepostNode {
        kind: RepostNodeKind::Link,
        icon,
        url: link.link.unwrap_or_default(),
        ..RepostNode::text(
            link.show_text
                .map_or(raw_text, |w| w.words.unwrap_or_default()),
        )
    }
}

/// 旧版描述的一段。基线 `_parseDesc`。
fn desc_node(desc: Description) -> RepostNode {
    let text = desc.text.unwrap_or_default();
    if desc.r#type == Some(DESC_TYPE_EMOJI) {
        return RepostNode {
            kind: RepostNodeKind::Emote,
            url: desc.uri.unwrap_or_default(),
            emote_scale: emote_scale(Some(desc.emoji_size)),
            ..RepostNode::text(text)
        };
    }
    match desc.uri {
        Some(uri) => RepostNode {
            kind: RepostNodeKind::Link,
            url: uri,
            ..RepostNode::text(text)
        },
        None => RepostNode::text(text),
    }
}

/// 表情边长倍数：有 `emoji_size` 就用（0 也算有），没有就是 1。外层
/// `Option` 是「尺寸消息在不在」，基线对不在的子消息读到的是空实例，
/// 同样落到 1。
fn emote_scale(size: Option<Option<i32>>) -> f64 {
    f64::from(size.flatten().unwrap_or(1))
}

/// # Errors
/// 传输、gRPC 状态或 protobuf 解析失败时返回分类错误。
pub async fn fetch_repost_list<T: HttpTransport>(
    transport: &T,
    context: &RequestContext,
    dynamic_id: &str,
    offset: Option<&str>,
) -> Result<RepostListPage, DomainError> {
    let bytes = grpc::unary(
        transport,
        context,
        path::REPOST_LIST,
        &repost_list_request(dynamic_id, offset),
        RetryPolicy::Read,
    )
    .await?;
    parse_repost_list(&bytes)
}

// ======================================== 话题 feed

/// 话题 feed 一页。`offset` 为 `None` 时不发（首屏）；刷新时基线传空串，
/// 空串照发。
#[must_use]
pub fn topic_feed_request(topic_id: &str, sort_by: i32, offset: Option<&str>) -> PreparedRequest {
    let mut query = vec![
        ("topic_id".to_owned(), topic_id.to_owned()),
        ("sort_by".to_owned(), sort_by.to_string()),
    ];
    if let Some(offset) = offset {
        query.push(("offset".to_owned(), offset.to_owned()));
    }
    query.push(("page_size".to_owned(), TOPIC_PAGE_SIZE.to_string()));
    query.push(("source".to_owned(), "Web".to_owned()));
    query.push(("features".to_owned(), FEED_FEATURES.to_owned()));
    PreparedRequest {
        path: path::TOPIC_FEED,
        query,
    }
}

/// 「查看折叠内容」。
#[must_use]
pub fn topic_fold_request(topic_id: &str, sort_by: i32) -> PreparedRequest {
    PreparedRequest {
        path: path::TOPIC_FOLD,
        query: vec![
            ("topic_id".to_owned(), topic_id.to_owned()),
            ("sort_by".to_owned(), sort_by.to_string()),
        ],
    }
}

/// 话题 feed 一页，外加每张动态卡的原始 JSON（与 `page.cards` 一一对应，
/// 不是动态卡的位置为 `None`）。原始 JSON 的来历同
/// [`crate::dyn_feed::DynFeedRaw`]：迁移期的过渡适配，现在没有读者。
#[derive(Debug, Clone, Default)]
pub struct TopicFeedRaw {
    pub page: Option<TopicFeedPage>,
    pub raw_dynamics: Vec<Option<String>>,
}

/// 话题 feed 与折叠内容的响应形状相同：`data.topic_card_list`。
///
/// `data` 或 `topic_card_list` 缺失时是**成功但没有这一页**（`page` 为
/// `None`），同基线 `Success(null)`——界面按空列表处理，不报错。
///
/// # Errors
/// 非 JSON、`code != 0`（透出服务端 message）。
pub fn parse_topic_feed(body: &str) -> Result<TopicFeedRaw, DomainError> {
    let value: Value = serde_json::from_str(body)
        .map_err(|_| DomainError::new(ErrorKind::Protocol, "话题动态响应不是 JSON"))?;
    check_code(&value)?;
    let Some(list) = value.get("data").and_then(|d| obj(d, "topic_card_list")) else {
        return Ok(TopicFeedRaw::default());
    };
    let rows: Vec<&Value> = array(list, "items").collect();
    let sort = obj(list, "topic_sort_by_conf");
    let page = TopicFeedPage {
        cards: rows
            .iter()
            .map(|row| TopicCard {
                dynamic: obj(row, "dynamic_card_item").map(parse_card),
                fold: obj(row, "fold_card_item").map(|f| TopicFoldCard {
                    count: int(f, "fold_count"),
                    desc: string(f, "fold_desc").unwrap_or_default(),
                }),
                topic_type: string(row, "topic_type"),
            })
            .collect(),
        offset: string(list, "offset"),
        is_end: TopicFeedPage::is_end(list.get("has_more").and_then(Value::as_bool)),
        // 基线对 `sort_by` / `sort_name` 直接用 `!`，缺一个就在点击或绘制
        // 时抛；这里整项丢掉，比让排序条崩掉更合理。
        sort_options: sort
            .map(|s| {
                array(s, "all_sort_by")
                    .filter_map(|o| {
                        Some(TopicSortOption {
                            sort_by: i32::try_from(int(o, "sort_by")?).ok()?,
                            name: string(o, "sort_name")?,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default(),
        sort_by: TopicFeedPage::next_sort_by(
            sort.and_then(|s| int(s, "show_sort_by"))
                .and_then(|v| i32::try_from(v).ok()),
        ),
    };
    Ok(TopicFeedRaw {
        page: Some(page),
        raw_dynamics: rows
            .iter()
            .map(|row| obj(row, "dynamic_card_item").map(Value::to_string))
            .collect(),
    })
}

/// # Errors
/// 传输或解析错误。
pub async fn fetch_topic_feed<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    topic_id: &str,
    sort_by: i32,
    offset: Option<&str>,
) -> Result<TopicFeedRaw, DomainError> {
    let request = topic_feed_request(topic_id, sort_by, offset);
    let body = crate::client::send(transport, ctx, &request).await?;
    parse_topic_feed(&body)
}

/// # Errors
/// 传输或解析错误。
pub async fn fetch_topic_fold<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    topic_id: &str,
    sort_by: i32,
) -> Result<TopicFeedRaw, DomainError> {
    let request = topic_fold_request(topic_id, sort_by);
    let body = crate::client::send(transport, ctx, &request).await?;
    parse_topic_feed(&body)
}

// ======================================== @ 提及搜索

/// 空关键字不发 `keyword`（基线 `if (keyword.isNotEmpty)`）：服务端据此
/// 返回「最近 @ 过 / 我的关注」的默认分组。
#[must_use]
pub fn mention_request(keyword: &str) -> PreparedRequest {
    let mut query = Vec::with_capacity(2);
    if !keyword.is_empty() {
        query.push(("keyword".to_owned(), keyword.to_owned()));
    }
    query.push(("web_location".to_owned(), WEB_LOCATION_MENTION.to_owned()));
    PreparedRequest {
        path: path::MENTION,
        query,
    }
}

/// 分组结果。
///
/// # Errors
/// 非 JSON、`code != 0`（透出服务端 message）、`data` 不是对象（基线在
/// 这里会抛）。
pub fn parse_mention(body: &str) -> Result<Vec<MentionGroup>, DomainError> {
    let value: Value = serde_json::from_str(body)
        .map_err(|_| DomainError::new(ErrorKind::Protocol, "@ 搜索响应不是 JSON"))?;
    check_code(&value)?;
    let data = obj(&value, "data")
        .ok_or_else(|| DomainError::new(ErrorKind::Protocol, "@ 搜索缺少 data"))?;
    Ok(array(data, "groups")
        .map(|g| MentionGroup {
            name: string(g, "group_name").unwrap_or_default(),
            users: array(g, "items")
                .map(|u| MentionUser {
                    // uid 是字符串；万一给了数字也收下，`@` 插入的是它的文本。
                    uid: string(u, "uid")
                        .or_else(|| int(u, "uid").map(|v| v.to_string()))
                        .unwrap_or_default(),
                    name: string(u, "name").unwrap_or_default(),
                    face: string(u, "face").unwrap_or_default(),
                    fans: int(u, "fans"),
                })
                .collect(),
        })
        .collect())
}

/// # Errors
/// 传输或解析错误。
pub async fn fetch_mention<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    keyword: &str,
) -> Result<Vec<MentionGroup>, DomainError> {
    let request = mention_request(keyword);
    let body = crate::client::send(transport, ctx, &request).await?;
    parse_mention(&body)
}

fn check_code(value: &Value) -> Result<(), DomainError> {
    let code = value.get("code").and_then(Value::as_i64).unwrap_or(-1);
    if code == 0 {
        return Ok(());
    }
    let detail = value
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    Err(DomainError::with_code(kind_for_code(code), detail, code))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn repost_request_sets_general_and_omits_absent_fields() {
        let first = RepostListReq::decode(repost_list_request("123", None).as_slice()).unwrap();
        assert_eq!(first.dynamic_id.as_deref(), Some("123"));
        assert_eq!(first.repost_type, Some(REPOST_GENERAL));
        assert_eq!(first.offset, None);
        assert_eq!(first.dyn_type, None);
        assert_eq!(first.rid, None);
        assert_eq!(first.from, None);
        let next =
            RepostListReq::decode(repost_list_request("123", Some("abc")).as_slice()).unwrap();
        assert_eq!(next.offset.as_deref(), Some("abc"));
        let empty = RepostListReq::decode(repost_list_request("123", Some("")).as_slice()).unwrap();
        assert_eq!(empty.offset, None);
    }

    #[test]
    fn topic_feed_query_keeps_empty_offset() {
        let first = topic_feed_request("7", 0, None);
        assert!(!first.query.iter().any(|(k, _)| k == "offset"));
        let refresh = topic_feed_request("7", 2, Some(""));
        assert!(
            refresh
                .query
                .contains(&("offset".to_owned(), String::new()))
        );
        assert!(
            refresh
                .query
                .contains(&("sort_by".to_owned(), "2".to_owned()))
        );
        assert!(
            refresh
                .query
                .contains(&("page_size".to_owned(), "20".to_owned()))
        );
        assert!(
            refresh
                .query
                .contains(&("source".to_owned(), "Web".to_owned()))
        );
    }

    #[test]
    fn mention_query_omits_empty_keyword() {
        assert!(
            !mention_request("")
                .query
                .iter()
                .any(|(k, _)| k == "keyword")
        );
        assert!(
            mention_request("ab")
                .query
                .contains(&("keyword".to_owned(), "ab".to_owned()))
        );
    }

    #[test]
    fn topic_feed_without_list_is_success_without_page() {
        let raw = parse_topic_feed(r#"{"code":0,"data":null}"#).unwrap();
        assert!(raw.page.is_none());
        let raw = parse_topic_feed(r#"{"code":0,"data":{}}"#).unwrap();
        assert!(raw.page.is_none());
    }

    #[test]
    fn topic_feed_error_passes_message() {
        let err = parse_topic_feed(r#"{"code":-400,"message":"请求错误"}"#).unwrap_err();
        assert_eq!(err.detail(), "请求错误");
        assert_eq!(err.code(), Some(-400));
    }

    #[test]
    fn mention_without_data_is_protocol_error() {
        assert!(parse_mention(r#"{"code":0,"data":null}"#).is_err());
    }
}
