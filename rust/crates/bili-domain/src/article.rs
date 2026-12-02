//! 图文（opus）/ 专栏（cv）详情的正文块模型与页面判定（#487）。
//!
//! 对应基线：
//!
//! - `lib/models/dynamics/article_content_model.dart`（图文段落树，492 行）与
//!   `eva3_*.dart`（链接卡）——这里压成一套**块**：每段一个 [`ArticleBlock`]，
//!   段内文字一律是 [`ArticleNode`]，引用 / 列表的嵌套展平到块上；
//! - `lib/pages/article/widgets/html_render.dart`（老专栏 HTML 在界面层边解析
//!   边画）——改成 [`html_to_blocks`]，宿主只按块排版，不再碰 HTML；
//! - `lib/pages/article/widgets/opus_content.dart` 里的字号 / 颜色对比度 /
//!   「点开去哪」/ 代码高亮语言，和 `lib/pages/article/controller.dart` 里按
//!   id 类型走哪条接口、收藏 / 点赞走哪条写接口、何时上报历史。
//!
//! JSON 解析在 `bili_api::article`（领域层不派生 `Deserialize`）。

use serde::Serialize;

use crate::dyn_card::{DynAuthor, DynBlocked, DynCount, DynStat};
use crate::dynamic::ArticleInfo;

// ======================================== 块

/// 段落类型，对应 `para_type`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
pub enum ArticleBlockKind {
    /// 1：正文。
    Text,
    /// 2：图片（一张或多张）。
    Pic,
    /// 3：分割线（有图就是图片分割线）。
    Line,
    /// 4：引用。
    Quote,
    /// 5：列表。
    List,
    /// 6：链接卡。
    LinkCard,
    /// 7：代码。
    Code,
    /// 8：小标题。
    Heading,
    /// 未收录的段落类型，原值在 [`ArticleBlock::para_type`]。
    #[default]
    Unknown,
}

impl ArticleBlockKind {
    #[must_use]
    pub fn from_para_type(para_type: i64) -> Self {
        match para_type {
            1 => Self::Text,
            2 => Self::Pic,
            3 => Self::Line,
            4 => Self::Quote,
            5 => Self::List,
            6 => Self::LinkCard,
            7 => Self::Code,
            8 => Self::Heading,
            _ => Self::Unknown,
        }
    }
}

/// 一段正文。
///
/// 只有与 `kind` 相关的字段有值：
///
/// - `Text` / `Quote` / `Heading` / `Unknown`：`nodes`（引用的子段已展平，
///   基线也是把子段的节点直接拼在一起画）；
/// - `Pic`：`pics`；`Line`：`pics` 至多一张（空就画一条分隔线）；
/// - `List`：`list_items`；
/// - `LinkCard`：`link_card`；`Code`：`code`。
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct ArticleBlock {
    pub kind: ArticleBlockKind,
    /// 原始 `para_type`，未收录类型的提示要显示它。
    pub para_type: i64,
    /// 0 左 / 1 居中 / 2 右。
    pub align: i64,
    pub nodes: Vec<ArticleNode>,
    pub pics: Vec<ArticlePic>,
    pub list_items: Vec<ArticleListItem>,
    /// 列表是 `items` 形态（基线这种列表的富文本只画文字 + 链接，不画图标）。
    pub list_plain: bool,
    pub link_card: Option<ArticleLinkCard>,
    pub code: Option<ArticleCode>,
    /// 整块可点（老专栏 `ops` 里的卡片图）。
    pub tap: Option<ArticleTap>,
}

impl ArticleBlock {
    #[must_use]
    pub fn new(kind: ArticleBlockKind) -> Self {
        Self {
            kind,
            para_type: match kind {
                ArticleBlockKind::Text => 1,
                ArticleBlockKind::Pic => 2,
                ArticleBlockKind::Line => 3,
                ArticleBlockKind::Quote => 4,
                ArticleBlockKind::List => 5,
                ArticleBlockKind::LinkCard => 6,
                ArticleBlockKind::Code => 7,
                ArticleBlockKind::Heading => 8,
                ArticleBlockKind::Unknown => 0,
            },
            ..Self::default()
        }
    }
}

/// 文字节点的种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
pub enum ArticleNodeKind {
    /// 普通文字（`TEXT_NODE_TYPE_WORD` 及未知类型）。
    #[default]
    Word,
    /// 富文本（@、链接、投票、抽奖……），`rich_type` 是原文。
    Rich,
    /// 表情图。
    Emoji,
    /// LaTeX 公式，`text` 是公式源码。
    Formula,
}

/// 段内一个文字节点。
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct ArticleNode {
    pub kind: ArticleNodeKind,
    /// 文字 / 富文本显示文字 / 公式源码 / 表情原文（`[doge]`）。
    pub text: String,
    /// 字号（逻辑像素），已按基线的回退链算好，见 [`word_font_size`]。
    pub font_size: f64,
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
    /// 文字颜色 ARGB。宿主要先过 [`color_readable`]，看不清就不用。
    pub color: Option<u32>,
    /// `RICH_TEXT_NODE_TYPE_*` 原文；`None` 表示「只是一段链接」（老专栏的
    /// `<a>`），按富文本上色但不配图标。
    pub rich_type: Option<String>,
    pub jump_url: Option<String>,
    pub emoji_url: Option<String>,
    /// 表情边长倍数（基线 `20 × size`），缺省 1。
    pub emoji_size: f64,
    /// 点开去哪。
    pub tap: Option<ArticleTap>,
}

/// 图片。
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct ArticlePic {
    pub url: String,
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub size: Option<f64>,
    pub live_url: Option<String>,
    /// 长图（高 / 宽 > [`IMG_MAX_RATIO`]）：不做 Hero、加「长图」角标。
    pub is_long_pic: bool,
}

/// 基线 `Style.imgMaxRatio`。
pub const IMG_MAX_RATIO: f64 = 2.6;

impl ArticlePic {
    /// 由宽高算出 `is_long_pic`。
    #[must_use]
    pub fn new(url: String, width: Option<f64>, height: Option<f64>) -> Self {
        let is_long_pic = matches!((width, height), (Some(w), Some(h)) if h / w > IMG_MAX_RATIO);
        Self {
            url,
            width,
            height,
            is_long_pic,
            ..Self::default()
        }
    }
}

/// 列表的一项。
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct ArticleListItem {
    pub level: i64,
    pub order: i64,
    pub nodes: Vec<ArticleNode>,
}

/// 代码块。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct ArticleCode {
    pub content: String,
    pub lang: String,
    /// 交给高亮器自动识别的候选语言，见 [`code_languages`]。
    pub languages: Vec<String>,
}

impl ArticleCode {
    #[must_use]
    pub fn new(content: String, lang: String) -> Self {
        let languages = code_languages(&lang);
        Self {
            content,
            lang,
            languages,
        }
    }
}

/// 基线：`language-clike` → `[c, java]`，其余去掉 `language-` 与 `like`。
#[must_use]
pub fn code_languages(lang: &str) -> Vec<String> {
    if lang == "language-clike" {
        return vec!["c".to_owned(), "java".to_owned()];
    }
    vec![lang.replace("language-", "").replace("like", "")]
}

// ======================================== 链接卡

/// 链接卡种类，对应 `LINK_CARD_TYPE_*`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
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
    /// 未收录：基线在这里抛错、画红字。
    #[default]
    Unknown,
}

impl LinkCardKind {
    #[must_use]
    pub fn parse(raw: &str) -> Self {
        match raw {
            "LINK_CARD_TYPE_UGC" => Self::Ugc,
            "LINK_CARD_TYPE_ITEM_NULL" => Self::ItemNull,
            "LINK_CARD_TYPE_COMMON" => Self::Common,
            "LINK_CARD_TYPE_LIVE" => Self::Live,
            "LINK_CARD_TYPE_OPUS" => Self::Opus,
            "LINK_CARD_TYPE_VOTE" => Self::Vote,
            "LINK_CARD_TYPE_MUSIC" => Self::Music,
            "LINK_CARD_TYPE_GOODS" => Self::Goods,
            "LINK_CARD_TYPE_EVA3_VIDEO" => Self::Eva3Video,
            "LINK_CARD_TYPE_EVA3_OPUS" => Self::Eva3Opus,
            "LINK_CARD_TYPE_EVA3_USER" => Self::Eva3User,
            "LINK_CARD_TYPE_EVA3_TOY" => Self::Eva3Toy,
            "LINK_CARD_TYPE_EVA3_VOTE" => Self::Eva3Vote,
            "LINK_CARD_TYPE_EVA3_COMMENT" => Self::Eva3Comment,
            _ => Self::Unknown,
        }
    }

    /// 卡片是否固定 65 高（其余随内容）。
    #[must_use]
    pub fn fixed_height(self) -> bool {
        !matches!(
            self,
            Self::ItemNull | Self::Goods | Self::Eva3User | Self::Eva3Vote | Self::Eva3Comment
        )
    }
}

/// 链接卡。各种类共用几个「槽」，对应关系：
///
/// | 种类 | cover | title | desc1 | desc2 | desc3 | 其他 |
/// |---|---|---|---|---|---|---|
/// | Ugc | 封面 | 标题 | desc_second | | | |
/// | ItemNull | | 提示文字 | | | | `oid` |
/// | Common | 封面 | 标题 | desc1 | desc2 | | |
/// | Live | 封面 | 标题 | desc_first | desc_second | | `live_on` |
/// | Opus | 封面 | 标题 | | | | `author_name`、`view_count` |
/// | Vote | | desc | | | | `join_num` |
/// | Music | 封面 | 标题 | label | | | |
/// | Goods | | | | | | `goods` |
/// | Eva3Video | 封面 | 标题 | | | | `badge`=时长、`stat_texts` |
/// | Eva3Opus | 首图 | 标题 | 摘要 | | | `badge`、`author_name`、`view`、`reply` |
/// | Eva3User | 头像 | 昵称 | 粉丝 | 获赞 | 简介 | |
/// | Eva3Toy | 海报 | 标题 | UP 名 | 统计 | | |
/// | Eva3Vote | | 标题 | | | | `join_text` |
/// | Eva3Comment | | link_show_text | 评论原文 | | | |
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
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
    /// 整卡点开去哪；`None` 不可点（ItemNull、Goods 的单品各自可点）。
    pub tap: Option<ArticleTap>,
}

/// 商品卡里的一件。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct ArticleGoods {
    pub cover: Option<String>,
    pub name: Option<String>,
    pub brief: Option<String>,
    pub price: Option<String>,
    pub jump_url: Option<String>,
}

// ======================================== 点开去哪

/// 正文里可点的东西点开去哪。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
pub enum ArticleTapKind {
    /// 交给宿主的通用链接路由（基线 `PiliScheme.routePushFromUrl`）。
    #[default]
    Url,
    /// 应用内网页（基线 `/webview`）。
    Web,
    /// 个人空间，`value` 是 mid。
    Member,
    /// 投票弹窗，`value` 是投票 id。
    Vote,
    /// 专栏，`value` 是 cv 号（不带 `cv`）。
    Article,
    /// 视频，`value` 是 av / BV 号原文。
    Video,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct ArticleTap {
    pub kind: ArticleTapKind,
    pub value: String,
}

impl ArticleTap {
    #[must_use]
    pub fn new(kind: ArticleTapKind, value: impl Into<String>) -> Self {
        Self {
            kind,
            value: value.into(),
        }
    }

    /// 非空链接才可点。
    #[must_use]
    pub fn url(url: Option<&str>) -> Option<Self> {
        url.filter(|u| !u.is_empty())
            .map(|u| Self::new(ArticleTapKind::Url, u))
    }
}

/// 富文本节点点开去哪（基线 `_node2Widget` 的 `onTap`）。
///
/// `opus_id` 用于抽奖结果页。
#[must_use]
pub fn rich_tap(
    rich_type: &str,
    rid: Option<&str>,
    jump_url: Option<&str>,
    opus_id: &str,
) -> Option<ArticleTap> {
    match rich_type {
        "RICH_TEXT_NODE_TYPE_AT" => rid.map(|mid| ArticleTap::new(ArticleTapKind::Member, mid)),
        "RICH_TEXT_NODE_TYPE_VOTE" => rid
            .and_then(|r| r.parse::<i64>().ok())
            .map(|id| ArticleTap::new(ArticleTapKind::Vote, id.to_string())),
        "RICH_TEXT_NODE_TYPE_LOTTERY" => Some(ArticleTap::new(
            ArticleTapKind::Web,
            format!("https://www.bilibili.com/h5/lottery/result?business_id={opus_id}"),
        )),
        // 基线这里不判空串，空串交给路由去报错；保持一致。
        _ => jump_url.map(|u| ArticleTap::new(ArticleTapKind::Url, u)),
    }
}

// ======================================== 字号与颜色

/// 基线 `_fontLevel2Size`。
#[must_use]
pub fn font_level_size(font_level: Option<&str>) -> f64 {
    match font_level {
        Some("small") => 13.0,
        Some("xxLarge") => 24.0,
        _ => 16.0,
    }
}

/// 文字节点的最终字号，照抄基线 `_getStyle(style, fontSize: word.effectiveFontSize)`：
///
/// 有 `style` 时**一律**用 `style.font_level` 的档位（哪怕 `word.font_size`
/// 有值——基线就是这么写的，`Style.fontSize` 永不为空）；没有 `style` 才看
/// `word.font_size`（非 0），再回退到 `word.font_level`。
#[must_use]
pub fn word_font_size(
    style_font_level: Option<Option<&str>>,
    font_size: Option<f64>,
    font_level: Option<&str>,
) -> f64 {
    if let Some(level) = style_font_level {
        return font_level_size(level);
    }
    font_size
        .filter(|s| *s != 0.0)
        .unwrap_or_else(|| font_level_size(font_level))
}

/// 富文本节点的字号：有 `style` 用其档位，否则 16。
#[must_use]
pub fn rich_font_size(style_font_level: Option<Option<&str>>) -> f64 {
    style_font_level.map_or(16.0, font_level_size)
}

/// `#rrggbb` → 不透明 ARGB（基线 `ColourUtils.parse2Int`，只收 `#` 开头）。
#[must_use]
pub fn parse_hex_color(raw: &str) -> Option<u32> {
    let hex = raw.strip_prefix('#')?;
    let value = u32::from_str_radix(hex, 16).ok()?;
    Some(0xFF00_0000 | value)
}

/// 基线 `Color.computeLuminance`（WCAG 相对亮度）。
#[must_use]
pub fn relative_luminance(argb: u32) -> f64 {
    fn linear(channel: u32) -> f64 {
        let c = f64::from(channel & 0xFF) / 255.0;
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * linear(argb >> 16) + 0.7152 * linear(argb >> 8) + 0.0722 * linear(argb)
}

/// 作者给文字指定的颜色在当前背景上是否看得清（基线 `_getSpan`：
/// 亮者 > 3 × 暗者 + 0.1，近似 WCAG AA 的 3:1）。看不清就用默认色。
#[must_use]
pub fn color_readable(color: u32, surface: u32) -> bool {
    let a = relative_luminance(color);
    let b = relative_luminance(surface);
    let (max, min) = if a < b { (b, a) } else { (a, b) };
    max > 3.0 * min + 0.1
}

// ======================================== 页面判定

/// 详情页的两种 id。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
pub enum ArticleKind {
    /// 图文，`/opus/{id}`，评论区类型 11。
    #[default]
    Opus,
    /// 专栏，`/read/cv{id}`，评论区类型 12。
    Read,
}

impl ArticleKind {
    /// 评论区类型（基线 `ArticleType.replyType`）。
    #[must_use]
    pub fn reply_type(self) -> i64 {
        match self {
            Self::Opus => 11,
            Self::Read => 12,
        }
    }

    /// 网页地址（分享、浏览器打开）。
    #[must_use]
    pub fn page_url(self, id: &str) -> String {
        match self {
            Self::Opus => format!("https://www.bilibili.com/opus/{id}"),
            Self::Read => format!("https://www.bilibili.com/read/cv{id}"),
        }
    }
}

/// 专栏先探一次跳转：`/read/cv{id}/` 会被重定向到图文时改走图文。
///
/// 返回要去探的地址；宿主拿到最终地址后交给 [`redirect_opus_id`]。
#[must_use]
pub fn read_probe_url(cv_id: &str) -> String {
    format!("https://www.bilibili.com/read/cv{cv_id}/")
}

/// 跳转后的地址里第一段 `/数字`（基线 `PiliScheme.uriDigitRegExp`）。
#[must_use]
pub fn redirect_opus_id(url: &str) -> Option<String> {
    let bytes = url.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'/' {
            let start = i + 1;
            let mut end = start;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            if end > start {
                return Some(url[start..end].to_owned());
            }
        }
        i += 1;
    }
    None
}

/// 评论区 / 转发用的来源 id：专栏评论（类型 12）是 `cv{comment_id}`，其余用
/// 页面 id。
#[must_use]
pub fn source_id(comment_type: i64, comment_id: i64, id: &str) -> String {
    if comment_type == 12 {
        format!("cv{comment_id}")
    } else {
        id.to_owned()
    }
}

/// 收藏该走哪条写接口。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ArticleFavPlan {
    /// `true`：专栏收藏接口（`fav` 为目标状态）；`false`：图文社区动作接口。
    pub use_article_api: bool,
    /// 目标状态。
    pub fav: bool,
    /// 图文社区动作：3 收藏 / 4 取消。
    pub community_action: i32,
}

/// 收藏按钮按下时的写操作（`is_fav` 是当前状态）。
#[must_use]
pub fn fav_plan(kind: ArticleKind, is_fav: bool) -> ArticleFavPlan {
    ArticleFavPlan {
        use_article_api: kind == ArticleKind::Read,
        fav: !is_fav,
        community_action: if is_fav { 4 } else { 3 },
    }
}

/// 点赞按钮按下时 `thumb` 的 `up`：1 点赞 / 2 取消。
#[must_use]
pub fn like_up(is_like: bool) -> i32 {
    if is_like { 2 } else { 1 }
}

/// 历史上报的业务类型（专栏 / 图文都是 5）。
pub const HISTORY_TYPE: i32 = 5;

/// 正文加载成功后是否上报阅读历史。
#[must_use]
pub fn should_report_history(loaded: bool, heartbeat_login: bool, history_pause: bool) -> bool {
    loaded && heartbeat_login && !history_pause
}

/// 图文的计数：详情自带 `module_stat` 就用它，否则补拉专栏信息
/// （`/x/article/viewinfo`）。只在显示底栏时才需要。
#[must_use]
pub fn needs_article_info(show_action_bar: bool, has_module_stat: bool) -> bool {
    show_action_bar && !has_module_stat
}

/// 大图浏览要用的图片列表：所有图片段里每段的**第一张**（基线 `images()`）。
#[must_use]
pub fn gallery_urls(blocks: &[ArticleBlock]) -> Vec<String> {
    blocks
        .iter()
        .filter(|b| b.kind == ArticleBlockKind::Pic)
        .filter_map(|b| b.pics.first().map(|p| p.url.clone()))
        .collect()
}

/// 专栏补拉的计数（`/x/article/viewinfo`）换成详情页底栏用的计数
/// （基线 `getArticleInfo`）：评论 = reply、转发 = share、收藏带状态。
///
/// 「已点赞」照抄基线：拿 like 的**计数**与 1 相比。看着像 bug，但它是
/// 上游的行为，两端一致（#150 / #495）。
#[must_use]
pub fn stat_from_info(info: &ArticleInfo) -> DynStat {
    let stats = info.stats.as_ref();
    let count = |n: Option<i64>| DynCount {
        count: n,
        status: None,
    };
    let like = stats.and_then(|s| s.like);
    DynStat {
        comment: Some(count(stats.and_then(|s| s.reply))),
        forward: Some(count(stats.and_then(|s| s.share))),
        like: Some(DynCount {
            count: like,
            status: Some(like == Some(1)),
        }),
        favorite: Some(DynCount {
            count: stats.and_then(|s| s.favorite),
            status: info.favorite,
        }),
    }
}

/// 要打开的一篇：种类 + id。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArticleTarget {
    pub kind: ArticleKind,
    pub id: String,
}

/// 文集里点一篇去哪（基线 `ArticleListItem.onTap`）：有动态 id 就按图文
/// 打开，否则按专栏 cv 号。两样都没有不可点。
#[must_use]
pub fn list_item_target(dyn_id_str: Option<&str>, id: Option<i64>) -> Option<ArticleTarget> {
    match dyn_id_str {
        Some(dyn_id) => Some(ArticleTarget {
            kind: ArticleKind::Opus,
            id: dyn_id.to_owned(),
        }),
        None => id.map(|id| ArticleTarget {
            kind: ArticleKind::Read,
            id: id.to_string(),
        }),
    }
}

/// 链接里认出来的专栏 / 图文 / 文集（Slint 宿主的链接路由用）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum ArticleLink {
    /// 专栏 cv 号（不带 `cv`）。
    Read(String),
    /// 图文 / 动态 id：基线 `_onPushDynDetail` 按动态详情打开（评论区类型
    /// 12 再转图文页）。
    Opus(String),
    /// 文集 id。
    List(String),
}

fn leading_digits(s: &str) -> Option<&str> {
    let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    (end > 0).then(|| &s[..end])
}

/// 认链接（基线 `PiliScheme.routePush` 的 `article` / `read` / `opus` 三支）：
///
/// - `bilibili://article/{cv}`；
/// - `*.bilibili.com/read/…rl{id}`（路径含 `readlist`）是文集，其余
///   `/read/…cv{id}` 是专栏；
/// - `*.bilibili.com/opus/{id}`、`bilibili://opus/{id}`。
///
/// 其余链接（以及认不出 id 的）给 `None`，交回宿主的通用路由。Flutter 的
/// `PiliScheme` 整体随链接路由单下沉，这里先只收这三种。
#[must_use]
pub fn link_target(url: &str) -> Option<ArticleLink> {
    let url = url.trim();
    if let Some(rest) = url.strip_prefix("bilibili://article/") {
        return leading_digits(rest).map(|d| ArticleLink::Read(d.to_owned()));
    }
    if let Some(rest) = url.strip_prefix("bilibili://opus/") {
        let rest = rest.strip_prefix("detail/").unwrap_or(rest);
        return leading_digits(rest).map(|d| ArticleLink::Opus(d.to_owned()));
    }
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .or_else(|| url.strip_prefix("//"))?;
    let (host, path) = rest.split_at(rest.find('/')?);
    if !(host == "bilibili.com" || host.ends_with(".bilibili.com")) {
        return None;
    }
    let path = path.split(['?', '#']).next().unwrap_or(path);
    let lower = path.to_ascii_lowercase();
    if let Some(read) = lower.strip_prefix("/read/") {
        if read.contains("readlist") {
            let at = read.find("/rl").map(|i| i + 3)?;
            return leading_digits(&read[at..]).map(|d| ArticleLink::List(d.to_owned()));
        }
        let at = read.find("cv").map(|i| i + 2)?;
        return leading_digits(&read[at..]).map(|d| ArticleLink::Read(d.to_owned()));
    }
    if let Some(opus) = lower.strip_prefix("/opus/") {
        return leading_digits(opus).map(|d| ArticleLink::Opus(d.to_owned()));
    }
    None
}

/// 文集网页地址（文集页「浏览器打开」，基线 `/read/mobile-readlist/rl{id}`）。
#[must_use]
pub fn article_list_url(id: &str) -> String {
    format!("https://www.bilibili.com/read/mobile-readlist/rl{id}")
}

// ======================================== 详情

/// 图文所属文集（`MODULE_TYPE_COLLECTION`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct OpusCollection {
    pub id: Option<i64>,
    pub title: Option<String>,
    pub name: Option<String>,
    /// 服务端给好的「第 N 篇 / 共 M 篇」之类的字，原样显示。
    pub count: Option<String>,
}

/// 图文详情（`/x/polymer/web-dynamic/v1/opus/detail`）。
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct OpusDetail {
    /// 有值：这篇其实是专栏，改按这个 cv 号走专栏接口（基线 `fallback.id`）。
    pub fallback_id: Option<String>,
    pub id_str: Option<String>,
    pub comment_type: Option<i64>,
    pub comment_id: Option<i64>,
    /// `MODULE_TYPE_TITLE`。
    pub title: Option<String>,
    /// 带 `MODULE_TYPE_STAT`（否则计数要补拉专栏信息）。
    pub has_stat: bool,
    /// `MODULE_TYPE_TOP` 的头图轮播。
    pub top_pics: Vec<ArticlePic>,
    /// `MODULE_TYPE_CONTENT` 的段落；没有这个模块是 `None`（页面改画
    /// `MODULE_TYPE_BLOCKED`）。
    pub blocks: Option<Vec<ArticleBlock>>,
    /// 大图浏览的图片列表，见 [`gallery_urls`]。
    pub gallery: Vec<String>,
    /// `MODULE_TYPE_AUTHOR`（作者行：头像、昵称、发布时间）。
    pub author: Option<DynAuthor>,
    /// `MODULE_TYPE_STAT`（底栏计数与点赞 / 收藏状态）。
    pub stat: Option<DynStat>,
    /// `MODULE_TYPE_COLLECTION`。
    pub collection: Option<OpusCollection>,
    /// `MODULE_TYPE_BLOCKED`（没有正文时的提示）。
    pub blocked: Option<DynBlocked>,
}

/// 专栏详情（`/x/article/view`）。
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct ArticleView {
    pub id: Option<i64>,
    pub title: Option<String>,
    pub author_mid: Option<i64>,
    pub author_name: Option<String>,
    pub author_face: Option<String>,
    pub publish_time: Option<i64>,
    pub origin_image_urls: Vec<String>,
    pub article_type: Option<i64>,
    pub dyn_id_str: Option<String>,
    /// 正文：有 `opus.content.paragraphs` 用它；否则 `type == 3` 用 `ops`，
    /// 其余把 `content` 当 HTML 转（[`html_to_blocks`]）；都没有是 `None`。
    pub blocks: Option<Vec<ArticleBlock>>,
    pub gallery: Vec<String>,
}

// ======================================== 老专栏 HTML → 块

mod html;

pub use html::html_to_blocks;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_size_follows_baseline_fallbacks() {
        // 有 style：一律按 style 的档位，忽略 word.font_size。
        assert!((word_font_size(Some(None), Some(20.0), None) - 16.0).abs() < f64::EPSILON);
        assert!(
            (word_font_size(Some(Some("small")), Some(20.0), None) - 13.0).abs() < f64::EPSILON
        );
        // 无 style：font_size（非 0）→ font_level。
        assert!((word_font_size(None, Some(20.0), None) - 20.0).abs() < f64::EPSILON);
        assert!((word_font_size(None, Some(0.0), Some("xxLarge")) - 24.0).abs() < f64::EPSILON);
        assert!((rich_font_size(None) - 16.0).abs() < f64::EPSILON);
    }

    #[test]
    fn color_contrast_threshold() {
        let white = 0xFFFF_FFFF;
        let black = 0xFF00_0000;
        assert!(color_readable(black, white));
        assert!(color_readable(white, black));
        // 浅黄在白底上看不清。
        assert!(!color_readable(0xFFFF_FF99, white));
        assert_eq!(parse_hex_color("#ff0000"), Some(0xFFFF_0000));
        assert_eq!(parse_hex_color("ff0000"), None);
    }

    #[test]
    fn code_language_candidates() {
        assert_eq!(code_languages("language-clike"), vec!["c", "java"]);
        assert_eq!(code_languages("language-javascript"), vec!["javascript"]);
        assert_eq!(code_languages("language-golike"), vec!["go"]);
    }

    #[test]
    fn rich_taps() {
        assert_eq!(
            rich_tap("RICH_TEXT_NODE_TYPE_AT", Some("42"), None, "1"),
            Some(ArticleTap::new(ArticleTapKind::Member, "42"))
        );
        assert_eq!(
            rich_tap("RICH_TEXT_NODE_TYPE_VOTE", Some("x"), None, "1"),
            None
        );
        assert_eq!(
            rich_tap("RICH_TEXT_NODE_TYPE_LOTTERY", None, None, "9")
                .map(|t| t.value)
                .as_deref(),
            Some("https://www.bilibili.com/h5/lottery/result?business_id=9")
        );
        assert_eq!(
            rich_tap("RICH_TEXT_NODE_TYPE_WEB", None, Some("https://a"), "1").map(|t| t.kind),
            Some(ArticleTapKind::Url)
        );
    }

    #[test]
    fn page_decisions() {
        assert_eq!(ArticleKind::Read.reply_type(), 12);
        assert_eq!(ArticleKind::Opus.reply_type(), 11);
        assert_eq!(
            ArticleKind::Read.page_url("7"),
            "https://www.bilibili.com/read/cv7"
        );
        assert_eq!(
            redirect_opus_id("https://www.bilibili.com/opus/123456?x=1").as_deref(),
            Some("123456")
        );
        assert_eq!(redirect_opus_id("https://www.bilibili.com/read/cv1"), None);
        assert_eq!(source_id(12, 7, "x"), "cv7");
        assert_eq!(source_id(11, 7, "x"), "x");
        let plan = fav_plan(ArticleKind::Opus, true);
        assert!(!plan.use_article_api && !plan.fav && plan.community_action == 4);
        let plan = fav_plan(ArticleKind::Read, false);
        assert!(plan.use_article_api && plan.fav);
        assert_eq!(like_up(true), 2);
        assert!(should_report_history(true, true, false));
        assert!(!should_report_history(true, true, true));
        assert!(needs_article_info(true, false));
        assert!(!needs_article_info(true, true));
    }

    #[test]
    fn list_targets_and_info_stat() {
        assert_eq!(
            list_item_target(Some("9"), Some(1)),
            Some(ArticleTarget {
                kind: ArticleKind::Opus,
                id: "9".to_owned()
            })
        );
        assert_eq!(
            list_item_target(None, Some(1)).map(|t| (t.kind, t.id)),
            Some((ArticleKind::Read, "1".to_owned()))
        );
        assert_eq!(list_item_target(None, None), None);
        assert_eq!(
            link_target("bilibili://article/40679479?jump_opus=1"),
            Some(ArticleLink::Read("40679479".to_owned()))
        );
        assert_eq!(
            link_target("https://www.bilibili.com/read/cv123/?a=1"),
            Some(ArticleLink::Read("123".to_owned()))
        );
        assert_eq!(
            link_target("https://www.bilibili.com/read/mobile-readlist/rl77"),
            Some(ArticleLink::List("77".to_owned()))
        );
        assert_eq!(
            link_target("//m.bilibili.com/opus/99"),
            Some(ArticleLink::Opus("99".to_owned()))
        );
        assert_eq!(link_target("https://example.com/read/cv1"), None);
        assert_eq!(link_target("https://www.bilibili.com/video/BV1"), None);
        assert_eq!(
            article_list_url("5"),
            "https://www.bilibili.com/read/mobile-readlist/rl5"
        );
        let info = ArticleInfo {
            favorite: Some(true),
            title: None,
            origin_image_urls: Vec::new(),
            stats: Some(crate::dynamic::ArticleStats {
                favorite: Some(3),
                like: Some(1),
                reply: Some(4),
                share: Some(5),
            }),
        };
        let stat = stat_from_info(&info);
        assert_eq!(stat.like.as_ref().and_then(|l| l.status), Some(true));
        assert_eq!(stat.comment.and_then(|c| c.count), Some(4));
        assert_eq!(stat.forward.and_then(|c| c.count), Some(5));
        assert_eq!(stat.favorite.and_then(|c| c.status), Some(true));
    }

    #[test]
    fn long_pic_and_gallery() {
        let long = ArticlePic::new("a".into(), Some(100.0), Some(300.0));
        assert!(long.is_long_pic);
        let mut b = ArticleBlock::new(ArticleBlockKind::Pic);
        b.pics = vec![long, ArticlePic::new("b".into(), None, None)];
        let mut line = ArticleBlock::new(ArticleBlockKind::Line);
        line.pics = vec![ArticlePic::new("c".into(), None, None)];
        assert_eq!(gallery_urls(&[b, line]), vec!["a"]);
    }
}
