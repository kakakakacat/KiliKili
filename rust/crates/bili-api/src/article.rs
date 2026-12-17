//! 图文 / 专栏详情的请求与正文解析（#487）。
//!
//! - 图文详情 `/x/polymer/web-dynamic/v1/opus/detail`（WBI）；
//! - 专栏详情 `/x/article/view`（WBI）。
//!
//! 段落 JSON 按 `serde_json::Value` 手工取字段，口径照抄基线
//! `v0.1.0:lib/models/dynamics/article_content_model.dart`：类型不符当没有，不让一个
//! 界面用不上的字段把整篇判成协议错误。模型与规则在 `bili_domain::article`。

use bili_domain::{
    article::{
        ArticleBlock, ArticleBlockKind, ArticleCode, ArticleGoods, ArticleLinkCard,
        ArticleListItem, ArticleNode, ArticleNodeKind, ArticlePic, ArticleTap, ArticleTapKind,
        ArticleView, LinkCardKind, OpusCollection, OpusDetail, font_level_size, gallery_urls,
        html_to_blocks, parse_word_color, rich_font_size, rich_tap, word_font_size,
    },
    dyn_card::DynStat,
    error::{DomainError, ErrorKind},
};
use serde_json::Value;

use crate::dyn_feed;
use crate::envelope::kind_for_code;
use crate::http::{HttpTransport, RequestContext};
use crate::request::PreparedRequest;

pub mod path {
    pub const OPUS_DETAIL: &str = "/x/polymer/web-dynamic/v1/opus/detail";
    pub const ARTICLE_VIEW: &str = "/x/article/view";
}

/// 图文详情要声明的特性开关（基线 `Constants.opusDetailFeatures`）。少了
/// `eva3Card*` 服务端就不下发新版链接卡。
pub const OPUS_DETAIL_FEATURES: &str = "onlyfansVote,onlyfansAssetsV2,onlyfansOpusCard,decorationCard,htmlNewStyle,ugcDelete,editable,opusPrivateVisible,opusTribeeApprovedThread,opusTribeeRejectThread,opusTribeeFeatured,opusTribeeModifyCategory,opusTribeeRemoveThread,opusTribeeCoin,tribeeEdit,avatarAutoTheme,avatarTypeOpus,sunflowerStyle,articleEnhance,cardsEnhance,eva3CardOpus,eva3CardVideo,eva3CardComment,eva3CardVote,eva3CardUser";

fn wbi_signed(
    path: &'static str,
    mut query: Vec<(String, String)>,
    mixin_key: &str,
    wts: i64,
) -> PreparedRequest {
    query.push(("wts".to_owned(), wts.to_string()));
    query.sort_by(|a, b| a.0.cmp(&b.0));
    let w_rid = bili_protocol::wbi::sign(&query, mixin_key);
    query.push(("w_rid".to_owned(), w_rid));
    PreparedRequest { path, query }
}

/// 图文详情请求（基线 `DynamicsHttp.opusDetail`）。
#[must_use]
pub fn opus_detail_request(opus_id: &str, mixin_key: &str, wts: i64) -> PreparedRequest {
    wbi_signed(
        path::OPUS_DETAIL,
        vec![
            ("timezone_offset".to_owned(), "-480".to_owned()),
            ("features".to_owned(), OPUS_DETAIL_FEATURES.to_owned()),
            ("id".to_owned(), opus_id.to_owned()),
        ],
        mixin_key,
        wts,
    )
}

/// 专栏详情请求（基线 `DynamicsHttp.articleView`）。
#[must_use]
pub fn article_view_request(cv_id: &str, mixin_key: &str, wts: i64) -> PreparedRequest {
    wbi_signed(
        path::ARTICLE_VIEW,
        vec![
            ("id".to_owned(), cv_id.to_owned()),
            ("gaia_source".to_owned(), "main_web".to_owned()),
            ("web_location".to_owned(), "333.976".to_owned()),
        ],
        mixin_key,
        wts,
    )
}

fn envelope_data(body: &str, what: &str) -> Result<Value, DomainError> {
    let mut value: Value = serde_json::from_str(body)
        .map_err(|_| DomainError::new(ErrorKind::Protocol, format!("{what}响应不是 JSON")))?;
    let code = value.get("code").and_then(Value::as_i64).unwrap_or(-1);
    if code != 0 {
        let detail = value
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        return Err(DomainError::with_code(kind_for_code(code), detail, code));
    }
    match value.get_mut("data").map(Value::take) {
        Some(data) if data.is_object() => Ok(data),
        _ => Err(DomainError::new(
            ErrorKind::Protocol,
            format!("{what}缺少 data"),
        )),
    }
}

/// 图文详情（不含除正文外的卡片模块，见 [`parse_opus_detail_raw`]）。
///
/// # Errors
/// 非 JSON、`code != 0`、`data` 不是对象。
pub fn parse_opus_detail(body: &str, opus_id: &str) -> Result<OpusDetail, DomainError> {
    parse_opus_detail_raw(body, opus_id).map(|(detail, _)| detail)
}

/// 图文详情，外加 `data` 的原始 JSON。
///
/// 原始 JSON 是迁移期的过渡适配留下的：当时作者 / 计数 / 头图 / 部落 /
/// 文集 / 屏蔽这几个模块和转发面板还在吃基线的 `DynamicItemModel`（#486 /
/// #488）。正文、标题、评论区 id、`fallback` 已在这里解完，Slint 只用这些。
///
/// # Errors
/// 同 [`parse_opus_detail`]。
pub fn parse_opus_detail_raw(
    body: &str,
    opus_id: &str,
) -> Result<(OpusDetail, String), DomainError> {
    let data = envelope_data(body, "图文详情")?;
    let raw = data.to_string();
    let item = data.get("item").cloned().unwrap_or(Value::Null);
    let basic = obj(&item, "basic");
    let mut detail = OpusDetail {
        fallback_id: obj(&data, "fallback").and_then(|f| string(f, "id")),
        id_str: string(&item, "id_str"),
        comment_type: basic.and_then(|b| int(b, "comment_type")),
        comment_id: basic
            .and_then(|b| string(b, "comment_id_str"))
            .and_then(|s| s.parse().ok()),
        ..OpusDetail::default()
    };
    for module in array(&item, "modules") {
        match module.get("module_type").and_then(Value::as_str) {
            Some("MODULE_TYPE_TITLE") => {
                detail.title = obj(module, "module_title").and_then(|t| string(t, "text"));
            }
            Some("MODULE_TYPE_TOP") => {
                detail.top_pics = obj(module, "module_top")
                    .and_then(|t| obj(t, "display"))
                    .and_then(|d| obj(d, "album"))
                    .map(|a| array(a, "pics").map(parse_pic).collect())
                    .unwrap_or_default();
            }
            Some("MODULE_TYPE_STAT") => {
                let stat = obj(module, "module_stat");
                detail.has_stat = stat.is_some();
                detail.stat = stat.map(|s| DynStat {
                    comment: obj(s, "comment").map(dyn_feed::parse_count),
                    forward: obj(s, "forward").map(dyn_feed::parse_count),
                    like: obj(s, "like").map(dyn_feed::parse_count),
                    favorite: obj(s, "favorite").map(dyn_feed::parse_count),
                });
            }
            Some("MODULE_TYPE_AUTHOR") => {
                detail.author = obj(module, "module_author").map(dyn_feed::parse_author);
            }
            Some("MODULE_TYPE_COLLECTION") => {
                detail.collection = obj(module, "module_collection").map(|c| OpusCollection {
                    id: int(c, "id"),
                    title: string(c, "title"),
                    name: string(c, "name"),
                    count: string(c, "count"),
                });
            }
            Some("MODULE_TYPE_BLOCKED") => {
                detail.blocked = obj(module, "module_blocked").map(dyn_feed::parse_blocked);
            }
            Some("MODULE_TYPE_CONTENT") => {
                detail.blocks = obj(module, "module_content")
                    .and_then(|c| c.get("paragraphs"))
                    .and_then(Value::as_array)
                    .map(|list| parse_paragraphs(list, opus_id));
            }
            _ => {}
        }
    }
    detail.gallery = detail
        .blocks
        .as_deref()
        .map(gallery_urls)
        .unwrap_or_default();
    Ok((detail, raw))
}

/// 专栏详情。
///
/// # Errors
/// 非 JSON、`code != 0`、`data` 不是对象。
pub fn parse_article_view(body: &str, cv_id: &str) -> Result<ArticleView, DomainError> {
    let data = envelope_data(body, "专栏详情")?;
    let author = obj(&data, "author");
    let article_type = int(&data, "type");
    let paragraphs = obj(&data, "opus")
        .and_then(|o| obj(o, "content"))
        .and_then(|c| c.get("paragraphs"))
        .and_then(Value::as_array);
    // 大图浏览列表只收图文段落（同基线 `images()`）；ops / HTML 的图各自
    // 单张打开。
    let (blocks, gallery) = if let Some(list) = paragraphs {
        let blocks = parse_paragraphs(list, cv_id);
        let gallery = gallery_urls(&blocks);
        (Some(blocks), gallery)
    } else {
        let blocks = string(&data, "content").map(|content| {
            if article_type == Some(3) {
                ops_to_blocks(data.get("ops").and_then(Value::as_array))
            } else {
                html_to_blocks(&content)
            }
        });
        (blocks, Vec::new())
    };
    Ok(ArticleView {
        id: int(&data, "id"),
        title: string(&data, "title"),
        author_mid: author.and_then(|a| int(a, "mid")),
        author_name: author.and_then(|a| string(a, "name")),
        author_face: author.and_then(|a| string(a, "face")),
        publish_time: int(&data, "publish_time"),
        origin_image_urls: array(&data, "origin_image_urls")
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect(),
        article_type,
        dyn_id_str: string(&data, "dyn_id_str"),
        gallery,
        blocks,
    })
}

// ======================================== 段落

/// `paragraphs` → 正文块。`opus_id` 给抽奖节点拼结果页地址。
#[must_use]
pub fn parse_paragraphs(list: &[Value], opus_id: &str) -> Vec<ArticleBlock> {
    list.iter().map(|p| parse_paragraph(p, opus_id)).collect()
}

fn parse_paragraph(p: &Value, opus_id: &str) -> ArticleBlock {
    let para_type = int(p, "para_type").unwrap_or(0);
    let mut block = ArticleBlock {
        kind: ArticleBlockKind::from_para_type(para_type),
        para_type,
        align: int(p, "align").unwrap_or(0),
        ..ArticleBlock::default()
    };
    match block.kind {
        ArticleBlockKind::Pic => {
            block.pics = obj(p, "pic")
                .map(|pic| array(pic, "pics").map(parse_pic).collect())
                .unwrap_or_default();
        }
        ArticleBlockKind::Line => {
            block.pics = obj(p, "line")
                .and_then(|l| obj(l, "pic"))
                .map(parse_pic)
                .into_iter()
                .collect();
        }
        ArticleBlockKind::List => {
            if let Some(list) = obj(p, "list") {
                let children: Vec<&Value> = array(list, "children").collect();
                if children.is_empty() {
                    block.list_plain = true;
                    block.list_items = array(list, "items")
                        .map(|item| ArticleListItem {
                            level: int(item, "level").unwrap_or(0),
                            order: int(item, "order").unwrap_or(0),
                            nodes: parse_nodes(item, opus_id),
                        })
                        .collect();
                } else {
                    block.list_items = children
                        .into_iter()
                        .map(|child| ArticleListItem {
                            level: 0,
                            order: 0,
                            nodes: array(child, "children")
                                .filter_map(|c| obj(c, "text"))
                                .flat_map(|t| parse_nodes(t, opus_id))
                                .collect(),
                        })
                        .collect();
                }
            }
        }
        ArticleBlockKind::LinkCard => {
            block.link_card = obj(p, "link_card")
                .and_then(|l| obj(l, "card"))
                .and_then(parse_link_card);
        }
        ArticleBlockKind::Code => {
            block.code = obj(p, "code").map(|c| {
                ArticleCode::new(
                    string(c, "content").unwrap_or_default(),
                    string(c, "lang").unwrap_or_default(),
                )
            });
        }
        ArticleBlockKind::Heading => {
            block.nodes = obj(p, "heading")
                .map(|h| parse_nodes(h, opus_id))
                .unwrap_or_default();
        }
        ArticleBlockKind::Text | ArticleBlockKind::Quote | ArticleBlockKind::Unknown => {
            // 基线：有 `text` 用它，否则把引用子段的节点拼起来。
            block.nodes = if let Some(text) = obj(p, "text") {
                parse_nodes(text, opus_id)
            } else {
                obj(p, "blockquote")
                    .map(|q| {
                        array(q, "children")
                            .filter_map(|c| obj(c, "text"))
                            .flat_map(|t| parse_nodes(t, opus_id))
                            .collect()
                    })
                    .unwrap_or_default()
            };
        }
    }
    block
}

fn parse_pic(v: &Value) -> ArticlePic {
    let mut pic = ArticlePic::new(
        string(v, "url").unwrap_or_default(),
        dimension(v, "width"),
        dimension(v, "height"),
    );
    pic.size = dimension(v, "size");
    pic.live_url = string(v, "live_url");
    pic
}

fn parse_nodes(text: &Value, opus_id: &str) -> Vec<ArticleNode> {
    array(text, "nodes")
        .map(|n| parse_node(n, opus_id))
        .collect()
}

/// `style` 存在时返回 `Some(font_level)`。
fn style_level(style: Option<&Value>) -> Option<Option<&str>> {
    style.map(|s| s.get("font_level").and_then(Value::as_str))
}

fn apply_style(node: &mut ArticleNode, style: Option<&Value>) {
    if let Some(s) = style {
        node.bold = s.get("bold").and_then(Value::as_bool).unwrap_or(false);
        node.italic = s.get("italic").and_then(Value::as_bool).unwrap_or(false);
        node.strikethrough = s
            .get("strikethrough")
            .and_then(Value::as_bool)
            .unwrap_or(false);
    }
}

fn parse_node(n: &Value, opus_id: &str) -> ArticleNode {
    let node_type = n.get("type").and_then(Value::as_str).unwrap_or_default();
    let mut node = ArticleNode {
        emoji_size: 1.0,
        ..ArticleNode::default()
    };
    match node_type {
        "TEXT_NODE_TYPE_RICH" if obj(n, "rich").is_some() => {
            let Some(rich) = obj(n, "rich") else {
                return node;
            };
            let rich_type = string(rich, "type").unwrap_or_default();
            let style = obj(rich, "style");
            node.text = string(rich, "text").unwrap_or_default();
            node.jump_url = string(rich, "jump_url");
            if rich_type == "RICH_TEXT_NODE_TYPE_EMOJI" {
                node.kind = ArticleNodeKind::Emoji;
                node.text = string(rich, "orig_text").unwrap_or_default();
                if let Some(emoji) = obj(rich, "emoji") {
                    node.emoji_url = non_empty(emoji, "webp_url")
                        .or_else(|| non_empty(emoji, "gif_url"))
                        .or_else(|| non_empty(emoji, "icon_url"));
                    node.emoji_size = emoji.get("size").and_then(Value::as_f64).unwrap_or(1.0);
                    node.jump_url = string(emoji, "jump_url");
                }
            } else {
                node.kind = ArticleNodeKind::Rich;
                node.tap = rich_tap(
                    &rich_type,
                    string(rich, "rid").as_deref(),
                    node.jump_url.as_deref(),
                    opus_id,
                );
            }
            node.font_size = rich_font_size(style_level(style));
            apply_style(&mut node, style);
            node.rich_type = Some(rich_type);
        }
        "TEXT_NODE_TYPE_FORMULA" if obj(n, "formula").is_some() => {
            node.kind = ArticleNodeKind::Formula;
            node.text = obj(n, "formula")
                .and_then(|f| string(f, "latex_content"))
                .unwrap_or_default();
            node.font_size = 16.0;
        }
        // 带 `link` 的文字链接（`show_text` + `link` + `style`）：按「只是一段链接」
        // 画（富文本色、不配图标），点了走通用链接路由。基线没有这一支，读不到
        // `word` 就成了空节点；上游 `cf9f08fb6` 补上（#1002）。
        _ if obj(n, "link").is_some() => {
            let Some(link) = obj(n, "link") else {
                return node;
            };
            let style = obj(link, "style");
            node.kind = ArticleNodeKind::Rich;
            node.text = string(link, "show_text").unwrap_or_default();
            node.jump_url = string(link, "link");
            node.tap = node
                .jump_url
                .as_deref()
                .map(|u| ArticleTap::new(ArticleTapKind::Url, u));
            node.font_size = font_level_size(style.and_then(|s| s.get("font_level")?.as_str()));
            apply_style(&mut node, style);
        }
        _ => {
            // 基线 default 分支：只看 `word`（没有就是一个空节点）。
            let word = obj(n, "word");
            let style = word.and_then(|w| obj(w, "style"));
            node.text = word.and_then(|w| string(w, "words")).unwrap_or_default();
            node.font_size = word_font_size(
                style_level(style),
                word.and_then(|w| w.get("font_size"))
                    .and_then(Value::as_f64),
                word.and_then(|w| w.get("font_level"))
                    .and_then(Value::as_str),
            );
            // 颜色兼容 `var(--x, #rrggbb)`，并读深色配色（上游 `cf9f08fb6`，#1002）。
            let color_of = |key| {
                word.and_then(|w| w.get(key))
                    .and_then(Value::as_str)
                    .and_then(parse_word_color)
            };
            node.color = color_of("color");
            node.dark_color = color_of("dark_color");
            apply_style(&mut node, style);
        }
    }
    node
}

// ======================================== 链接卡

fn parse_link_card(card: &Value) -> Option<ArticleLinkCard> {
    let card_type = string(card, "type")?;
    let kind = LinkCardKind::parse(&card_type);
    let mut out = ArticleLinkCard {
        kind,
        oid: string(card, "oid"),
        card_type,
        ..ArticleLinkCard::default()
    };
    let info = |key: &str| obj(card, key).and_then(|c| obj(c, "info"));
    let mut url: Option<String> = None;
    match kind {
        LinkCardKind::Ugc => {
            if let Some(c) = obj(card, "ugc") {
                out.cover = string(c, "cover");
                out.title = string(c, "title");
                out.desc1 = string(c, "desc_second");
                url = string(c, "jump_url");
            }
        }
        LinkCardKind::ItemNull => {
            out.title = obj(card, "item_null").and_then(|c| string(c, "text"));
        }
        LinkCardKind::Common => {
            if let Some(c) = obj(card, "common") {
                out.cover = string(c, "cover");
                out.title = string(c, "title");
                out.desc1 = string(c, "desc1");
                out.desc2 = string(c, "desc2");
                url = string(c, "jump_url");
            }
        }
        LinkCardKind::Live => {
            if let Some(c) = obj(card, "live") {
                out.cover = string(c, "cover");
                out.title = string(c, "title");
                out.desc1 = string(c, "desc_first");
                out.desc2 = string(c, "desc_second");
                out.live_on = int(c, "live_state") == Some(1);
                url = string(c, "jump_url");
            }
        }
        LinkCardKind::Opus => {
            if let Some(c) = obj(card, "opus") {
                out.cover = string(c, "cover");
                out.title = string(c, "title");
                out.author_name = obj(c, "author").and_then(|a| string(a, "name"));
                out.view_count = obj(c, "stat").and_then(|s| int(s, "view"));
                url = string(c, "jump_url");
            }
        }
        LinkCardKind::Vote => {
            let vote = obj(card, "vote");
            out.title = vote.and_then(|v| string(v, "desc"));
            out.join_num = Some(vote.and_then(|v| int(v, "join_num")).unwrap_or(0));
            let id = vote
                .and_then(|v| int(v, "vote_id"))
                .or_else(|| out.oid.as_deref().and_then(|o| o.parse().ok()));
            out.tap = id.map(|id| ArticleTap::new(ArticleTapKind::Vote, id.to_string()));
        }
        LinkCardKind::Music => {
            if let Some(c) = obj(card, "music") {
                out.cover = string(c, "cover");
                out.title = string(c, "title");
                out.desc1 = string(c, "label");
                url = string(c, "jump_url");
            }
        }
        LinkCardKind::Goods => {
            out.goods = obj(card, "goods")
                .map(|g| {
                    array(g, "items")
                        .map(|e| ArticleGoods {
                            cover: string(e, "cover"),
                            name: string(e, "name"),
                            brief: string(e, "brief"),
                            price: string(e, "price"),
                            jump_url: string(e, "jump_url"),
                        })
                        .collect()
                })
                .unwrap_or_default();
        }
        LinkCardKind::Eva3Video => {
            if let Some(i) = info("eva3_video") {
                out.cover = string(i, "cover");
                out.title = string(i, "title");
                out.badge = obj(i, "video_ts").and_then(|t| string(t, "duration_text"));
                out.stat_texts = array(i, "stat_infos")
                    .filter_map(|s| string(s, "text"))
                    .collect();
                url = string(i, "jump_url");
            }
        }
        LinkCardKind::Eva3Opus => {
            if let Some(i) = info("eva3_opus") {
                out.cover = array(i, "pics").next().and_then(|p| non_empty(p, "src"));
                out.title = string(i, "title");
                out.desc1 = non_empty(i, "content");
                out.badge = string(i, "badge");
                out.author_name = string(i, "author_name");
                out.view = string(i, "view");
                out.reply = string(i, "reply");
                url = string(i, "jump_url");
            }
        }
        LinkCardKind::Eva3User => {
            if let Some(i) = info("eva3_user") {
                let user = obj(i, "user");
                out.cover = user.and_then(|u| string(u, "face"));
                out.title = user.and_then(|u| string(u, "name"));
                out.desc1 = string(i, "follower");
                out.desc2 = string(i, "like");
                out.desc3 = string(i, "desc");
                out.tap = user
                    .and_then(|u| string(u, "mid"))
                    .map(|mid| ArticleTap::new(ArticleTapKind::Member, mid));
            }
        }
        LinkCardKind::Eva3Toy => {
            if let Some(i) = info("eva3_toy") {
                out.cover = string(i, "poster");
                out.title = string(i, "title");
                out.desc1 = obj(i, "up").and_then(|u| string(u, "name"));
                out.desc2 = string(i, "stat_text");
                url = string(i, "jump_uri");
            }
        }
        LinkCardKind::Eva3Vote => {
            if let Some(i) = info("eva3_vote") {
                out.title = string(i, "title");
                out.join_text = string(i, "join_num");
                out.tap = string(i, "vote_id")
                    .and_then(|id| id.parse::<i64>().ok())
                    .map(|id| ArticleTap::new(ArticleTapKind::Vote, id.to_string()));
            }
        }
        LinkCardKind::Eva3Comment => {
            if let Some(c) = obj(card, "eva3_comment") {
                let i = obj(c, "info");
                out.title = i.and_then(|i| string(i, "link_show_text"));
                out.desc1 = i
                    .and_then(|i| obj(i, "source"))
                    .and_then(|s| string(s, "desc"));
                url = string(c, "resource_url");
            }
        }
        LinkCardKind::Unknown => {}
    }
    if out.tap.is_none() {
        out.tap = ArticleTap::url(url.as_deref());
    }
    Some(out)
}

// ======================================== 老专栏 ops（type 3）

/// `ops`（Quill delta）→ 正文块：文字一段一块；卡片插图（`article-card` /
/// `video-card` / `vote-card` …）成图片块，点开去对应的专栏 / 视频 / 投票。
#[must_use]
pub fn ops_to_blocks(ops: Option<&Vec<Value>>) -> Vec<ArticleBlock> {
    let Some(ops) = ops else {
        return Vec::new();
    };
    ops.iter().filter_map(op_block).collect()
}

const OP_CARD_KEYS: &[&str] = &[
    "article-card",
    "live-card",
    "goods-card",
    "video-card",
    "mall-card",
    "vote-card",
];

fn op_block(op: &Value) -> Option<ArticleBlock> {
    let clazz = obj(op, "attributes").and_then(|a| string(a, "class"));
    match op.get("insert") {
        Some(Value::String(text)) => {
            let mut block = ArticleBlock::new(ArticleBlockKind::Text);
            block.nodes.push(ArticleNode {
                text: text.clone(),
                font_size: 16.0,
                emoji_size: 1.0,
                ..ArticleNode::default()
            });
            Some(block)
        }
        Some(insert @ Value::Object(_)) => {
            let card = OP_CARD_KEYS.iter().find_map(|k| obj(insert, k))?;
            let url = non_empty(card, "url")?;
            let id = non_empty(card, "id");
            let mut block = ArticleBlock::new(ArticleBlockKind::Pic);
            block.pics.push(ArticlePic::new(
                url,
                card.get("width").and_then(Value::as_f64),
                card.get("height").and_then(Value::as_f64),
            ));
            block.tap = match (clazz.as_deref(), id) {
                (Some("article-card card"), Some(id)) => Some(ArticleTap::new(
                    ArticleTapKind::Article,
                    id.get(2..).unwrap_or_default(),
                )),
                (Some("video-card card"), Some(id)) => {
                    Some(ArticleTap::new(ArticleTapKind::Video, id))
                }
                (Some("vote-card card"), Some(id)) => id
                    .parse::<i64>()
                    .ok()
                    .map(|id| ArticleTap::new(ArticleTapKind::Vote, id.to_string())),
                _ => None,
            };
            Some(block)
        }
        _ => None,
    }
}

// ======================================== 取数

/// 取图文详情（连同 `data` 的原始 JSON，见 [`parse_opus_detail_raw`]）。
///
/// # Errors
/// 传输、信封或结构错误。
pub async fn fetch_opus_detail<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    opus_id: &str,
    mixin_key: &str,
    wts: i64,
) -> Result<(OpusDetail, String), DomainError> {
    let req = opus_detail_request(opus_id, mixin_key, wts);
    let body = crate::client::send(transport, ctx, &req).await?;
    parse_opus_detail_raw(&body, opus_id)
}

/// 取专栏详情。
///
/// # Errors
/// 传输、信封或结构错误。
pub async fn fetch_article_view<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    cv_id: &str,
    mixin_key: &str,
    wts: i64,
) -> Result<ArticleView, DomainError> {
    let req = article_view_request(cv_id, mixin_key, wts);
    let body = crate::client::send(transport, ctx, &req).await?;
    parse_article_view(&body, cv_id)
}

// ======================================== 取值小工具

fn obj<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v.get(key).filter(|x| x.is_object())
}

fn array<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    v.get(key)
        .and_then(Value::as_array)
        .map(|a| a.iter())
        .into_iter()
        .flatten()
}

fn string(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn non_empty(v: &Value, key: &str) -> Option<String> {
    string(v, key).filter(|s| !s.is_empty())
}

/// 基线 `safeToInt`：整数、整数串、浮点（截断）都收。
fn int(v: &Value, key: &str) -> Option<i64> {
    match v.get(key)? {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

/// 基线 `parseDimension`：正数才算。
fn dimension(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(Value::as_f64).filter(|x| *x > 0.0)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_wbi_signed_with_baseline_params() {
        let req = opus_detail_request("123", "k", 1);
        assert_eq!(req.path, path::OPUS_DETAIL);
        let keys: Vec<&str> = req.query.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(
            keys,
            vec!["features", "id", "timezone_offset", "wts", "w_rid"]
        );
        let req = article_view_request("9", "k", 1);
        let keys: Vec<&str> = req.query.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(
            keys,
            vec!["gaia_source", "id", "web_location", "wts", "w_rid"]
        );
    }

    #[test]
    fn link_nodes_and_word_colors() {
        // #1002：`link` 节点（上游 `cf9f08fb6`），以及 `var()` 颜色与深色配色。
        let link = parse_node(
            &serde_json::json!({
                "type": "TEXT_NODE_TYPE_WORD",
                "link": {
                    "show_text": "点这里",
                    "link": "https://www.bilibili.com/video/BV1xx411c7mD",
                    "style": {"font_level": "small", "bold": true}
                }
            }),
            "1",
        );
        assert_eq!(link.kind, ArticleNodeKind::Rich);
        assert_eq!(link.text, "点这里");
        assert_eq!(link.rich_type, None, "只是一段链接，不配图标");
        assert_eq!(
            link.tap,
            Some(ArticleTap::new(
                ArticleTapKind::Url,
                "https://www.bilibili.com/video/BV1xx411c7mD"
            ))
        );
        assert_eq!(link.font_size, font_level_size(Some("small")));
        assert!(link.bold);

        let word = parse_node(
            &serde_json::json!({
                "type": "TEXT_NODE_TYPE_WORD",
                "word": {
                    "words": "红字",
                    "color": "var(--Re6, #E23D3D)",
                    "dark_color": "#FF6699"
                }
            }),
            "1",
        );
        assert_eq!(word.color, Some(0xFFE2_3D3D));
        assert_eq!(word.dark_color, Some(0xFFFF_6699));
    }

    #[test]
    fn error_envelope() {
        let err = parse_opus_detail(r#"{"code":4128002,"message":"内容不见了"}"#, "1").unwrap_err();
        assert_eq!(err.code(), Some(4_128_002));
        assert_eq!(err.detail(), "内容不见了");
        assert!(parse_article_view("x", "1").is_err());
    }

    #[test]
    fn opus_fallback_and_missing_content() {
        let detail = parse_opus_detail(
            r#"{"code":0,"data":{"item":{"modules":[]},"fallback":{"id":"42","type":2}}}"#,
            "1",
        )
        .unwrap();
        assert_eq!(detail.fallback_id.as_deref(), Some("42"));
        assert!(detail.blocks.is_none());
    }

    #[test]
    fn opus_author_stat_collection_blocked() {
        let detail = parse_opus_detail(
            r#"{"code":0,"data":{"item":{"modules":[
              {"module_type":"MODULE_TYPE_AUTHOR","module_author":{"mid":7,"name":"n","face":"f","pub_ts":100}},
              {"module_type":"MODULE_TYPE_STAT","module_stat":{"comment":{"count":3},"like":{"count":5,"status":true},"favorite":{"count":2,"status":false}}},
              {"module_type":"MODULE_TYPE_COLLECTION","module_collection":{"id":"11","title":"t","name":"文集","count":"第1篇"}},
              {"module_type":"MODULE_TYPE_BLOCKED","module_blocked":{"title":"x","hint_message":"y"}}
            ]}}}"#,
            "1",
        )
        .unwrap();
        let author = detail.author.unwrap();
        assert_eq!((author.mid, author.pub_ts), (Some(7), Some(100)));
        let stat = detail.stat.unwrap();
        assert!(detail.has_stat);
        assert_eq!(stat.like.and_then(|l| l.status), Some(true));
        assert_eq!(stat.comment.and_then(|c| c.count), Some(3));
        assert!(stat.forward.is_none());
        let c = detail.collection.unwrap();
        assert_eq!((c.id, c.count.as_deref()), (Some(11), Some("第1篇")));
        assert_eq!(detail.blocked.unwrap().hint_message.as_deref(), Some("y"));
    }

    #[test]
    fn ops_cards_and_text() {
        let ops: Vec<Value> = serde_json::from_str(
            r#"[{"insert":"一段\n"},
                {"insert":{"article-card":{"id":"cv123","url":"//i0.hdslb.com/c.png","width":100,"height":50}},"attributes":{"class":"article-card card"}},
                {"insert":{"vote-card":{"id":"77","url":"//i0.hdslb.com/v.png"}},"attributes":{"class":"vote-card card"}},
                {"insert":{"video-card":{"id":"","url":""}},"attributes":{"class":"video-card card"}}]"#,
        )
        .unwrap();
        let blocks = ops_to_blocks(Some(&ops));
        assert_eq!(blocks.len(), 3);
        assert_eq!(blocks[0].nodes[0].text, "一段\n");
        assert_eq!(
            blocks[1].tap,
            Some(ArticleTap::new(ArticleTapKind::Article, "123"))
        );
        assert_eq!(
            blocks[2].tap,
            Some(ArticleTap::new(ArticleTapKind::Vote, "77"))
        );
    }
}
