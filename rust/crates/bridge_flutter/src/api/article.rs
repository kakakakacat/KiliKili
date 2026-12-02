//! 图文 / 专栏详情与正文块的 FRB 导出（#487）。
//!
//! 模型与规则在 `bili_domain::article`，请求与解析在 `bili_api::article`。

use bili_api::article;
use bili_domain::article as domain;
use bili_domain::error::{DomainError, ErrorKind};
use flutter_rust_bridge::frb;

use crate::api::{dynamic::DynamicReadContext, init};

// ======================================== 正文块

/// 段落类型（`bili_domain::article::ArticleBlockKind`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArticleBlockKind {
    Text,
    Pic,
    Line,
    Quote,
    List,
    LinkCard,
    Code,
    Heading,
    Unknown,
}

impl From<domain::ArticleBlockKind> for ArticleBlockKind {
    fn from(kind: domain::ArticleBlockKind) -> Self {
        use domain::ArticleBlockKind as K;
        match kind {
            K::Text => Self::Text,
            K::Pic => Self::Pic,
            K::Line => Self::Line,
            K::Quote => Self::Quote,
            K::List => Self::List,
            K::LinkCard => Self::LinkCard,
            K::Code => Self::Code,
            K::Heading => Self::Heading,
            K::Unknown => Self::Unknown,
        }
    }
}

/// 文字节点种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArticleNodeKind {
    Word,
    Rich,
    Emoji,
    Formula,
}

impl From<domain::ArticleNodeKind> for ArticleNodeKind {
    fn from(kind: domain::ArticleNodeKind) -> Self {
        use domain::ArticleNodeKind as K;
        match kind {
            K::Word => Self::Word,
            K::Rich => Self::Rich,
            K::Emoji => Self::Emoji,
            K::Formula => Self::Formula,
        }
    }
}

/// 点开去哪的种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArticleTapKind {
    /// 通用链接路由。
    Url,
    /// 应用内网页。
    Web,
    /// 个人空间（mid）。
    Member,
    /// 投票弹窗（投票 id）。
    Vote,
    /// 专栏（cv 号，不带 `cv`）。
    Article,
    /// 视频（av / BV 原文）。
    Video,
}

impl From<domain::ArticleTapKind> for ArticleTapKind {
    fn from(kind: domain::ArticleTapKind) -> Self {
        use domain::ArticleTapKind as K;
        match kind {
            K::Url => Self::Url,
            K::Web => Self::Web,
            K::Member => Self::Member,
            K::Vote => Self::Vote,
            K::Article => Self::Article,
            K::Video => Self::Video,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ArticleTap {
    pub kind: ArticleTapKind,
    pub value: String,
}

impl From<domain::ArticleTap> for ArticleTap {
    fn from(t: domain::ArticleTap) -> Self {
        Self {
            kind: t.kind.into(),
            value: t.value,
        }
    }
}

/// 段内文字节点（字段说明见 `bili_domain::article::ArticleNode`）。
#[derive(Debug, Clone)]
pub struct ArticleNode {
    pub kind: ArticleNodeKind,
    pub text: String,
    pub font_size: f64,
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
    /// ARGB；先过 [`article_color_readable`]。
    pub color: Option<u32>,
    pub rich_type: Option<String>,
    pub jump_url: Option<String>,
    pub emoji_url: Option<String>,
    pub emoji_size: f64,
    pub tap: Option<ArticleTap>,
}

impl From<domain::ArticleNode> for ArticleNode {
    fn from(n: domain::ArticleNode) -> Self {
        Self {
            kind: n.kind.into(),
            text: n.text,
            font_size: n.font_size,
            bold: n.bold,
            italic: n.italic,
            strikethrough: n.strikethrough,
            color: n.color,
            rich_type: n.rich_type,
            jump_url: n.jump_url,
            emoji_url: n.emoji_url,
            emoji_size: n.emoji_size,
            tap: n.tap.map(Into::into),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ArticlePic {
    pub url: String,
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub size: Option<f64>,
    pub live_url: Option<String>,
    pub is_long_pic: bool,
}

impl From<domain::ArticlePic> for ArticlePic {
    fn from(p: domain::ArticlePic) -> Self {
        Self {
            url: p.url,
            width: p.width,
            height: p.height,
            size: p.size,
            live_url: p.live_url,
            is_long_pic: p.is_long_pic,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ArticleListItem {
    pub level: i64,
    pub order: i64,
    pub nodes: Vec<ArticleNode>,
}

#[derive(Debug, Clone)]
pub struct ArticleCode {
    pub content: String,
    pub lang: String,
    pub languages: Vec<String>,
}

/// 链接卡种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkCardKind {
    Ugc,
    ItemNull,
    Common,
    Live,
    Opus,
    Vote,
    Music,
    Goods,
    Eva3Video,
    Eva3Opus,
    Eva3User,
    Eva3Toy,
    Eva3Vote,
    Eva3Comment,
    Unknown,
}

impl From<domain::LinkCardKind> for LinkCardKind {
    fn from(kind: domain::LinkCardKind) -> Self {
        use domain::LinkCardKind as K;
        match kind {
            K::Ugc => Self::Ugc,
            K::ItemNull => Self::ItemNull,
            K::Common => Self::Common,
            K::Live => Self::Live,
            K::Opus => Self::Opus,
            K::Vote => Self::Vote,
            K::Music => Self::Music,
            K::Goods => Self::Goods,
            K::Eva3Video => Self::Eva3Video,
            K::Eva3Opus => Self::Eva3Opus,
            K::Eva3User => Self::Eva3User,
            K::Eva3Toy => Self::Eva3Toy,
            K::Eva3Vote => Self::Eva3Vote,
            K::Eva3Comment => Self::Eva3Comment,
            K::Unknown => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ArticleGoods {
    pub cover: Option<String>,
    pub name: Option<String>,
    pub brief: Option<String>,
    pub price: Option<String>,
    pub jump_url: Option<String>,
}

/// 链接卡；各种类用哪几个槽见 `bili_domain::article::ArticleLinkCard`。
#[derive(Debug, Clone)]
pub struct ArticleLinkCard {
    pub kind: LinkCardKind,
    pub card_type: String,
    pub oid: Option<String>,
    pub cover: Option<String>,
    pub title: Option<String>,
    pub desc1: Option<String>,
    pub desc2: Option<String>,
    pub desc3: Option<String>,
    pub badge: Option<String>,
    pub live_on: bool,
    pub author_name: Option<String>,
    pub view_count: Option<i64>,
    pub view: Option<String>,
    pub reply: Option<String>,
    pub join_num: Option<i64>,
    pub join_text: Option<String>,
    pub stat_texts: Vec<String>,
    pub goods: Vec<ArticleGoods>,
    /// 整卡固定 65 高。
    pub fixed_height: bool,
    pub tap: Option<ArticleTap>,
}

impl From<domain::ArticleLinkCard> for ArticleLinkCard {
    fn from(c: domain::ArticleLinkCard) -> Self {
        Self {
            fixed_height: c.kind.fixed_height(),
            kind: c.kind.into(),
            card_type: c.card_type,
            oid: c.oid,
            cover: c.cover,
            title: c.title,
            desc1: c.desc1,
            desc2: c.desc2,
            desc3: c.desc3,
            badge: c.badge,
            live_on: c.live_on,
            author_name: c.author_name,
            view_count: c.view_count,
            view: c.view,
            reply: c.reply,
            join_num: c.join_num,
            join_text: c.join_text,
            stat_texts: c.stat_texts,
            goods: c
                .goods
                .into_iter()
                .map(|g| ArticleGoods {
                    cover: g.cover,
                    name: g.name,
                    brief: g.brief,
                    price: g.price,
                    jump_url: g.jump_url,
                })
                .collect(),
            tap: c.tap.map(Into::into),
        }
    }
}

/// 一段正文（字段说明见 `bili_domain::article::ArticleBlock`）。
#[derive(Debug, Clone)]
pub struct ArticleBlock {
    pub kind: ArticleBlockKind,
    pub para_type: i64,
    pub align: i64,
    pub nodes: Vec<ArticleNode>,
    pub pics: Vec<ArticlePic>,
    pub list_items: Vec<ArticleListItem>,
    pub list_plain: bool,
    pub link_card: Option<ArticleLinkCard>,
    pub code: Option<ArticleCode>,
    pub tap: Option<ArticleTap>,
}

fn nodes(list: Vec<domain::ArticleNode>) -> Vec<ArticleNode> {
    list.into_iter().map(Into::into).collect()
}

impl From<domain::ArticleBlock> for ArticleBlock {
    fn from(b: domain::ArticleBlock) -> Self {
        Self {
            kind: b.kind.into(),
            para_type: b.para_type,
            align: b.align,
            nodes: nodes(b.nodes),
            pics: b.pics.into_iter().map(Into::into).collect(),
            list_items: b
                .list_items
                .into_iter()
                .map(|i| ArticleListItem {
                    level: i.level,
                    order: i.order,
                    nodes: nodes(i.nodes),
                })
                .collect(),
            list_plain: b.list_plain,
            link_card: b.link_card.map(Into::into),
            code: b.code.map(|c| ArticleCode {
                content: c.content,
                lang: c.lang,
                languages: c.languages,
            }),
            tap: b.tap.map(Into::into),
        }
    }
}

fn blocks(list: Option<Vec<domain::ArticleBlock>>) -> Option<Vec<ArticleBlock>> {
    list.map(|l| l.into_iter().map(Into::into).collect())
}

// ======================================== 详情

/// 图文详情。
#[derive(Debug, Clone)]
pub struct OpusDetailData {
    /// 有值：改按这个 cv 号走专栏。
    pub fallback_id: Option<String>,
    pub id_str: Option<String>,
    pub comment_type: Option<i64>,
    pub comment_id: Option<i64>,
    pub title: Option<String>,
    pub has_stat: bool,
    /// 头图轮播。
    pub top_pics: Vec<ArticlePic>,
    /// 正文；`None` 表示没有正文模块（页面改画屏蔽提示）。
    pub blocks: Option<Vec<ArticleBlock>>,
    pub gallery: Vec<String>,
    /// 作者（`MODULE_TYPE_AUTHOR`，#495）。
    pub author_mid: Option<i64>,
    pub author_name: Option<String>,
    pub author_face: Option<String>,
    pub author_pub_ts: Option<i64>,
    /// 底栏计数（`MODULE_TYPE_STAT`，#495）。
    pub stat: Option<ArticleStatData>,
    /// 所属文集（`MODULE_TYPE_COLLECTION`，#495）。
    pub collection: Option<OpusCollectionData>,
    /// `data` 的原始 JSON。**过渡用**：部落 / 屏蔽模块与转发面板还在吃 Dart
    /// 的 `DynamicItemModel`，随 #486 / #488 的卡片模型迁完删。
    pub raw_json: String,
}

/// 详情页底栏的一个计数。
#[derive(Debug, Clone, Copy)]
pub struct ArticleCountData {
    pub count: Option<i64>,
    pub status: Option<bool>,
}

/// 详情页底栏的计数（`bili_domain::dyn_card::DynStat`）。
#[derive(Debug, Clone, Copy)]
pub struct ArticleStatData {
    pub comment: Option<ArticleCountData>,
    pub forward: Option<ArticleCountData>,
    pub like: Option<ArticleCountData>,
    pub favorite: Option<ArticleCountData>,
}

impl From<bili_domain::dyn_card::DynStat> for ArticleStatData {
    fn from(s: bili_domain::dyn_card::DynStat) -> Self {
        let c = |c: Option<bili_domain::dyn_card::DynCount>| {
            c.map(|c| ArticleCountData {
                count: c.count,
                status: c.status,
            })
        };
        Self {
            comment: c(s.comment),
            forward: c(s.forward),
            like: c(s.like),
            favorite: c(s.favorite),
        }
    }
}

/// 图文所属文集。
#[derive(Debug, Clone)]
pub struct OpusCollectionData {
    pub id: Option<i64>,
    pub title: Option<String>,
    pub name: Option<String>,
    pub count: Option<String>,
}

/// 要打开的一篇（`bili_domain::article::ArticleTarget`）。
#[derive(Debug, Clone)]
pub struct ArticleTargetData {
    pub kind: ArticleKind,
    pub id: String,
}

#[derive(Debug, Clone)]
pub struct OpusDetailResult {
    pub data: Option<OpusDetailData>,
    pub error_kind: Option<String>,
    pub error_detail: Option<String>,
    pub error_code: Option<i64>,
}

/// 专栏详情。
#[derive(Debug, Clone)]
pub struct ArticleViewData {
    pub id: Option<i64>,
    pub title: Option<String>,
    pub author_mid: Option<i64>,
    pub author_name: Option<String>,
    pub author_face: Option<String>,
    pub publish_time: Option<i64>,
    pub origin_image_urls: Vec<String>,
    pub article_type: Option<i64>,
    pub dyn_id_str: Option<String>,
    /// 正文（图文段落 / `ops` / HTML 已统一成块）；`None` 表示没有正文。
    pub blocks: Option<Vec<ArticleBlock>>,
    pub gallery: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ArticleViewResult {
    pub data: Option<ArticleViewData>,
    pub error_kind: Option<String>,
    pub error_detail: Option<String>,
    pub error_code: Option<i64>,
}

fn split(context: DynamicReadContext) -> (String, i64, DynamicReadContext) {
    (context.mixin_key.clone(), context.wts, context)
}

/// 图文详情（`/x/polymer/web-dynamic/v1/opus/detail`，WBI）。
pub async fn opus_detail(context: DynamicReadContext, opus_id: String) -> OpusDetailResult {
    let (mixin_key, wts, context) = split(context);
    let (ctx, transport) = context.into_request();
    let result = init::runtime()
        .spawn(async move {
            article::fetch_opus_detail(&transport, &ctx, &opus_id, &mixin_key, wts).await
        })
        .await
        .unwrap_or_else(|_| {
            Err(DomainError::new(
                ErrorKind::Protocol,
                "图文详情工作任务未完成",
            ))
        });
    match result {
        Ok((d, raw_json)) => OpusDetailResult {
            data: Some(OpusDetailData {
                author_mid: d.author.as_ref().and_then(|a| a.mid),
                author_name: d.author.as_ref().and_then(|a| a.name.clone()),
                author_face: d.author.as_ref().and_then(|a| a.face.clone()),
                author_pub_ts: d.author.as_ref().and_then(|a| a.pub_ts),
                stat: d.stat.map(Into::into),
                collection: d.collection.map(|c| OpusCollectionData {
                    id: c.id,
                    title: c.title,
                    name: c.name,
                    count: c.count,
                }),
                fallback_id: d.fallback_id,
                id_str: d.id_str,
                comment_type: d.comment_type,
                comment_id: d.comment_id,
                title: d.title,
                has_stat: d.has_stat,
                top_pics: d.top_pics.into_iter().map(Into::into).collect(),
                blocks: blocks(d.blocks),
                gallery: d.gallery,
                raw_json,
            }),
            error_kind: None,
            error_detail: None,
            error_code: None,
        },
        Err(error) => OpusDetailResult {
            data: None,
            error_kind: Some(error.kind().to_string()),
            error_detail: Some(error.detail().into()),
            error_code: error.code(),
        },
    }
}

/// 专栏详情（`/x/article/view`，WBI）。
pub async fn article_view(context: DynamicReadContext, cv_id: String) -> ArticleViewResult {
    let (mixin_key, wts, context) = split(context);
    let (ctx, transport) = context.into_request();
    let result = init::runtime()
        .spawn(async move {
            article::fetch_article_view(&transport, &ctx, &cv_id, &mixin_key, wts).await
        })
        .await
        .unwrap_or_else(|_| {
            Err(DomainError::new(
                ErrorKind::Protocol,
                "专栏详情工作任务未完成",
            ))
        });
    match result {
        Ok(v) => ArticleViewResult {
            data: Some(ArticleViewData {
                id: v.id,
                title: v.title,
                author_mid: v.author_mid,
                author_name: v.author_name,
                author_face: v.author_face,
                publish_time: v.publish_time,
                origin_image_urls: v.origin_image_urls,
                article_type: v.article_type,
                dyn_id_str: v.dyn_id_str,
                blocks: blocks(v.blocks),
                gallery: v.gallery,
            }),
            error_kind: None,
            error_detail: None,
            error_code: None,
        },
        Err(error) => ArticleViewResult {
            data: None,
            error_kind: Some(error.kind().to_string()),
            error_detail: Some(error.detail().into()),
            error_code: error.code(),
        },
    }
}

// ======================================== 页面判定

/// 详情页的两种 id。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArticleKind {
    Opus,
    Read,
}

impl From<ArticleKind> for domain::ArticleKind {
    fn from(kind: ArticleKind) -> Self {
        match kind {
            ArticleKind::Opus => Self::Opus,
            ArticleKind::Read => Self::Read,
        }
    }
}

/// 收藏走哪条写接口（`bili_domain::article::ArticleFavPlan`）。
#[derive(Debug, Clone, Copy)]
pub struct ArticleFavPlan {
    pub use_article_api: bool,
    pub fav: bool,
    pub community_action: i32,
}

/// 作者指定的文字颜色在当前背景上是否看得清（ARGB）。
#[frb(sync)]
#[must_use]
pub fn article_color_readable(color: u32, surface: u32) -> bool {
    domain::color_readable(color, surface)
}

/// 网页地址（分享、浏览器打开）。
#[frb(sync)]
#[must_use]
pub fn article_page_url(kind: ArticleKind, id: String) -> String {
    domain::ArticleKind::from(kind).page_url(&id)
}

/// 评论区类型：图文 11、专栏 12。
#[frb(sync)]
#[must_use]
pub fn article_reply_type(kind: ArticleKind) -> i64 {
    domain::ArticleKind::from(kind).reply_type()
}

/// 专栏开页前要探的跳转地址（会被重定向到图文时改走图文）。
#[frb(sync)]
#[must_use]
pub fn article_read_probe_url(cv_id: String) -> String {
    domain::read_probe_url(&cv_id)
}

/// 跳转后的地址里取图文 id。
#[frb(sync)]
#[must_use]
pub fn article_redirect_opus_id(url: String) -> Option<String> {
    domain::redirect_opus_id(&url)
}

/// 评论区 / 转发用的来源 id。
#[frb(sync)]
#[must_use]
pub fn article_source_id(comment_type: i64, comment_id: i64, id: String) -> String {
    domain::source_id(comment_type, comment_id, &id)
}

/// 收藏按钮按下时的写操作（`is_fav` 是当前状态）。
#[frb(sync)]
#[must_use]
pub fn article_fav_plan(kind: ArticleKind, is_fav: bool) -> ArticleFavPlan {
    let plan = domain::fav_plan(kind.into(), is_fav);
    ArticleFavPlan {
        use_article_api: plan.use_article_api,
        fav: plan.fav,
        community_action: plan.community_action,
    }
}

/// 点赞按钮按下时 `thumb` 的 `up`。
#[frb(sync)]
#[must_use]
pub fn article_like_up(is_like: bool) -> i32 {
    domain::like_up(is_like)
}

/// 历史上报的业务类型。
#[frb(sync)]
#[must_use]
pub fn article_history_type() -> i32 {
    domain::HISTORY_TYPE
}

/// 正文加载成功后是否上报阅读历史。
#[frb(sync)]
#[must_use]
pub fn article_should_report_history(
    loaded: bool,
    heartbeat_login: bool,
    history_pause: bool,
) -> bool {
    domain::should_report_history(loaded, heartbeat_login, history_pause)
}

/// 图文计数是否要补拉专栏信息。
#[frb(sync)]
#[must_use]
pub fn article_needs_info(show_action_bar: bool, has_module_stat: bool) -> bool {
    domain::needs_article_info(show_action_bar, has_module_stat)
}

/// 专栏补拉的计数换成底栏计数（「已点赞」照抄基线的计数 == 1，见
/// `bili_domain::article::stat_from_info`）。
#[frb(sync)]
#[must_use]
pub fn article_info_stat(info: crate::api::dynamic::ArticleInfoData) -> ArticleStatData {
    let info = bili_domain::dynamic::ArticleInfo {
        favorite: info.favorite,
        title: info.title,
        origin_image_urls: info.origin_image_urls,
        stats: info.stats.map(|s| bili_domain::dynamic::ArticleStats {
            favorite: s.favorite,
            like: s.like,
            reply: s.reply,
            share: s.share,
        }),
    };
    domain::stat_from_info(&info).into()
}

/// 文集里点一篇去哪：有动态 id 按图文，否则按专栏 cv 号；都没有为 `None`。
#[frb(sync)]
#[must_use]
pub fn article_list_item_target(
    dyn_id_str: Option<String>,
    id: Option<i64>,
) -> Option<ArticleTargetData> {
    domain::list_item_target(dyn_id_str.as_deref(), id).map(|t| ArticleTargetData {
        kind: match t.kind {
            domain::ArticleKind::Opus => ArticleKind::Opus,
            domain::ArticleKind::Read => ArticleKind::Read,
        },
        id: t.id,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn decisions_pass_through() {
        assert_eq!(article_reply_type(ArticleKind::Read), 12);
        assert_eq!(
            article_redirect_opus_id("https://www.bilibili.com/opus/5".into()).as_deref(),
            Some("5")
        );
        let plan = article_fav_plan(ArticleKind::Opus, false);
        assert!(!plan.use_article_api && plan.community_action == 3);
        assert!(article_color_readable(0xFF00_0000, 0xFFFF_FFFF));
    }

    #[test]
    fn block_conversion_keeps_fields() {
        let mut b = domain::ArticleBlock::new(domain::ArticleBlockKind::LinkCard);
        b.link_card = Some(domain::ArticleLinkCard {
            kind: domain::LinkCardKind::Goods,
            ..Default::default()
        });
        let out: ArticleBlock = b.into();
        assert_eq!(out.kind, ArticleBlockKind::LinkCard);
        assert_eq!(out.para_type, 6);
        let card = out.link_card.unwrap();
        assert_eq!(card.kind, LinkCardKind::Goods);
        assert!(!card.fixed_height);
    }
}
