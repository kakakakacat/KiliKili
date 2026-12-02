//! 发布 / 编辑动态页与转发面板的判定（issue #497，EPIC #353 模块 7）。
//!
//! 请求体怎么拼在 [`crate::dyn_publish`]（#489）；这里是两个宿主的编辑页都要
//! 做、又不属于协议的那几样决定：
//!
//! - **编辑时还原编辑器**（基线 `dynamics_detail/view.dart` 的 `_onEdit`）：
//!   原动态正文节点各还原成哪种段（[`edit_items`]）、取哪段正文、标题 / 配图 /
//!   话题 / 仅自己可见从哪来（[`edit_seed`]），评论区已关时默认「关闭评论」
//!   （[`edit_reply_closed`]）；
//! - **定时发布**：默认时间、至少 6 分钟之后、最多 7 天（[`timer_pub_ok`]、
//!   [`timer_pub_default`]）；
//! - **能不能点发布**（[`can_publish`]）、标题与配图上限；
//! - **转发面板**：被转那条的预览取哪张图 / 哪段字（[`repost_preview`]）、
//!   转发一条转发时接在后面的原文（[`repost_source`]）、「同时评论」评到哪
//!   （[`repost_reply_target`]）；
//! - **纯文本编辑器的分段**（[`segment`]）：Slint 的输入框只有纯文本，宿主
//!   记下插进去的表情 / 原有的 @ 与投票（「记号」），发布时按记号把文本切回
//!   段落，交给 [`crate::dyn_publish::publish_contents`]。
//!
//! Flutter 的编辑页用 [`edit_items`]、[`edit_reply_closed`]、[`timer_pub_ok`]、
//! [`timer_pub_default`]（经 FRB）；卡片还是 Dart 模型，[`edit_seed`] 与转发
//! 面板那几样随 `DynamicItemModel` 删除时改接（见 `dynamics_repost/view.dart`
//! 的注释）。

use crate::dyn_card::{DynCard, DynImage, DynText, RichNodeType};
use crate::dyn_publish::{EditItem, EditKind, PubPic, RepostSource, RepostSourceNode};

/// 标题最多 20 字（基线 `LengthLimitingTextInputFormatter(20)`）。
pub const TITLE_MAX_CHARS: usize = 20;

/// 发布页最多 18 张图（基线 `CreateDynPanel.imageLengthLimit`）。
pub const PIC_LIMIT: usize = 18;

/// 定时发布至少选几分钟之后。
pub const TIMER_LEAD_MINUTES: i32 = 6;

/// 定时发布最晚选到今天之后第几天（基线 `lastDate: day + 7`）。
pub const TIMER_MAX_DAYS: i64 = 7;

/// 评论区已关时读评论会回的业务码（基线 `code == 12061 || code == 12002`）。
const REPLY_CLOSED_CODES: [i64; 2] = [12061, 12002];

// ─────────────────────────── 编辑时还原 ───────────────────────────

/// 还原出来的一段的种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeedKind {
    /// 普通文字。
    Text,
    /// BV / 话题 / 抽奖 / 查看图片：编辑器里是不可拆的一段，发布时按文字发
    /// （基线 `RichTextType.common`）。
    Common,
    At,
    Emoji,
    Vote,
}

impl SeedKind {
    /// 发布时按哪种段交（`Common` 按文字）。
    #[must_use]
    pub fn edit_kind(self) -> EditKind {
        match self {
            Self::Text | Self::Common => EditKind::Text,
            Self::At => EditKind::At,
            Self::Emoji => EditKind::Emoji,
            Self::Vote => EditKind::Vote,
        }
    }
}

/// 原动态正文的一个节点（宿主各自的卡片模型转过来）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceNode {
    /// `RICH_TEXT_NODE_TYPE_*` 原文。
    pub node_type: String,
    pub orig_text: Option<String>,
    pub rid: Option<String>,
    /// 表情图地址。
    pub emoji_url: Option<String>,
}

/// 还原出来的一段。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeedItem {
    pub kind: SeedKind,
    /// 编辑器里显示的文字（表情是 `[xxx]` 原文，宿主可换成占位符画图）。
    pub text: String,
    /// 只有表情给（`[xxx]`）；其余为 `None`，发布时按 `text` 算——@ 的段
    /// 因此会以 `@@昵称` 发出，基线如此（见 [`edit_items`]）。
    pub raw_text: Option<String>,
    /// @ 的 mid、投票 id、BV / 话题等节点的 rid。
    pub id: Option<String>,
    /// 表情图地址。
    pub emoji_url: Option<String>,
}

impl SeedItem {
    /// 交给 [`crate::dyn_publish::publish_contents`] 的段。
    #[must_use]
    pub fn to_edit_item(&self) -> EditItem {
        EditItem {
            kind: self.kind.edit_kind(),
            text: self.text.clone(),
            raw_text: self.raw_text.clone().unwrap_or_else(|| self.text.clone()),
            id: self.id.clone(),
        }
    }
}

/// 原动态正文节点 → 编辑器的段。对应基线 `_onEdit` 里的 `switch (e.type)`。
///
/// - 表情：一段表情，`raw_text` 是 `[xxx]`；
/// - @：一段 @，`id` 是 mid。基线没给 `rawText`，发布时取的是显示文字
///   （`@昵称`），于是正文节点是 `@@昵称`——照搬，改不改待所有者定；
/// - BV / 话题 / 抽奖 / 查看图片：不可拆的一段，按文字发；
/// - 投票：一段投票，`id` 是投票 id；
/// - 其余：文字。
///
/// 缺 `orig_text` 的节点跳过（基线在这里 `!` 抛错、整段还原中止）。
#[must_use]
pub fn edit_items(nodes: &[SourceNode]) -> Vec<SeedItem> {
    nodes
        .iter()
        .filter_map(|n| {
            let text = n.orig_text.clone()?;
            let (kind, raw_text, emoji_url) = match RichNodeType::parse(&n.node_type) {
                RichNodeType::Emoji => (SeedKind::Emoji, Some(text.clone()), n.emoji_url.clone()),
                RichNodeType::At => (SeedKind::At, None, None),
                RichNodeType::Bv
                | RichNodeType::Topic
                | RichNodeType::Lottery
                | RichNodeType::ViewPicture => (SeedKind::Common, None, None),
                RichNodeType::Vote => (SeedKind::Vote, None, None),
                _ => (SeedKind::Text, None, None),
            };
            let id = match kind {
                SeedKind::Text | SeedKind::Emoji => None,
                _ => n.rid.clone(),
            };
            Some(SeedItem {
                kind,
                text,
                raw_text,
                id,
                emoji_url,
            })
        })
        .collect()
}

/// 编辑时「评论设置」的初值：评论区已关（读评论回 12061 / 12002）时为
/// 「关闭评论」，否则「允许评论」。
#[must_use]
pub fn edit_reply_closed(reply_error_code: Option<i64>) -> bool {
    reply_error_code.is_some_and(|c| REPLY_CLOSED_CODES.contains(&c))
}

/// 编辑一条动态时编辑页的初值。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EditSeed {
    pub dyn_id: String,
    /// 被编辑的这条是转发时，它转的那条。
    pub repost_dyn_id: Option<String>,
    pub title: Option<String>,
    pub items: Vec<SeedItem>,
    /// 原有的网络图。
    pub pics: Vec<PubPic>,
    pub topic: Option<(i64, String)>,
    /// 仅自己可见（基线：作者行带角标文字即算）。
    pub private_pub: bool,
}

fn source_nodes(text: &DynText) -> Vec<SourceNode> {
    text.nodes
        .iter()
        .map(|n| SourceNode {
            node_type: n.type_name.clone().unwrap_or_default(),
            orig_text: n.orig_text.clone(),
            rid: n.rid.clone(),
            emoji_url: n.emoji.as_ref().and_then(|e| e.url.clone()),
        })
        .collect()
}

/// 动态里原有的一张图 → 发布要的描述（基线 `OpusPicModel.toJson`：地址取
/// `url`）。
#[must_use]
pub fn pub_pic(img: &DynImage) -> PubPic {
    PubPic {
        img_width: img.width,
        img_height: img.height,
        img_size: img.size,
        img_src: img.url.clone(),
    }
}

/// 编辑一条动态时编辑页的初值（基线 `_onEdit`）。
///
/// 正文：先取 `desc` 的节点，没有再取图文摘要的节点；都没有节点时退回
/// 纯文字（`desc.text`，再图文摘要的 `text`），空串就是空编辑器。没有 id
/// 的卡片编辑不了，返回 `None`。
#[must_use]
pub fn edit_seed(card: &DynCard) -> Option<EditSeed> {
    let dyn_id = card.id_str.clone()?;
    let content = card.content.as_ref();
    let desc = content.and_then(|c| c.desc.as_ref());
    let opus = content
        .and_then(|c| c.major.as_ref())
        .and_then(|m| m.opus.as_ref());
    let summary = opus.and_then(|o| o.summary.as_ref());
    let with_nodes = [desc, summary]
        .into_iter()
        .flatten()
        .find(|t| !t.nodes.is_empty());
    let items = if let Some(t) = with_nodes {
        edit_items(&source_nodes(t))
    } else {
        let text = desc
            .and_then(|d| d.text.clone())
            .or_else(|| summary.and_then(|s| s.text.clone()))
            .unwrap_or_default();
        if text.is_empty() {
            Vec::new()
        } else {
            vec![SeedItem {
                kind: SeedKind::Text,
                text,
                raw_text: None,
                id: None,
                emoji_url: None,
            }]
        }
    };
    let topic = content
        .and_then(|c| c.topic.as_ref())
        .and_then(|t| Some((t.id?, t.name.clone()?)));
    Some(EditSeed {
        dyn_id,
        repost_dyn_id: card.orig.as_ref().and_then(|o| o.id_str.clone()),
        title: opus.and_then(|o| o.title.clone()),
        items,
        pics: opus
            .map(|o| o.pics.iter().map(pub_pic).collect())
            .unwrap_or_default(),
        topic,
        private_pub: card.author.as_ref().is_some_and(|a| a.badge_text.is_some()),
    })
}

// ─────────────────────────── 定时发布 / 发布按钮 ───────────────────────────

/// 选时间时的默认值：现在往后 6 分钟（时、分；跨整点进位，跨零点回到 0 时，
/// 基线同）。
#[must_use]
pub fn timer_pub_default(now_hour: i32, now_minute: i32) -> (i32, i32) {
    let minute = now_minute + TIMER_LEAD_MINUTES;
    if minute >= 60 {
        ((now_hour + 1) % 24, minute % 60)
    } else {
        (now_hour, minute)
    }
}

/// 选好的时间能不能用。只有选的是今天才查：时比现在早、或同一小时里分钟
/// 不到现在 + 6，都不行（基线按时、分分开比，跨整点时会放过不足 6 分钟的
/// 时间，照搬）。日期范围（今天起 [`TIMER_MAX_DAYS`] 天内）由日期选择器
/// 限住。
#[must_use]
pub fn timer_pub_ok(
    same_day: bool,
    now_hour: i32,
    now_minute: i32,
    hour: i32,
    minute: i32,
) -> bool {
    if !same_day {
        return true;
    }
    hour > now_hour || (hour == now_hour && minute >= now_minute + TIMER_LEAD_MINUTES)
}

/// 选的日期能不能用：今天起 [`TIMER_MAX_DAYS`] 天内（`days_from_today` 是选的
/// 日期减今天的天数）。基线由日期选择器的 `firstDate` / `lastDate` 限住，
/// 选不出范围外的日期；选择器限不住的宿主（Slint）用它判。
#[must_use]
pub fn timer_pub_date_ok(days_from_today: i64) -> bool {
    (0..=TIMER_MAX_DAYS).contains(&days_from_today)
}

/// 发布按钮可不可以点：正文去掉首尾空白后不空，或者有图。
#[must_use]
pub fn can_publish(text: &str, pic_count: usize) -> bool {
    !text.trim().is_empty() || pic_count > 0
}

/// 标题截到上限（按字符）。
#[must_use]
pub fn clamp_title(title: &str) -> String {
    title.chars().take(TITLE_MAX_CHARS).collect()
}

// ─────────────────────────── 转发面板 ───────────────────────────

/// 转发面板上被转那条的预览。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RepostPreview {
    pub pic: Option<String>,
    pub text: String,
    /// 作者昵称（面板上显示成 `@昵称`）；空时不显示。
    pub uname: Option<String>,
}

/// 被转那条的预览（基线 `_RepostPanelState.initState`）。
///
/// 图：稿件封面 → 番剧封面 → 图文第一张图；字：图文摘要 → 稿件标题 →
/// 番剧标题 → 正文；都没有就空串。
#[must_use]
pub fn repost_preview(card: &DynCard) -> RepostPreview {
    let content = card.content.as_ref();
    let major = content.and_then(|c| c.major.as_ref());
    let archive = major.and_then(|m| m.archive.as_ref());
    let pgc = major.and_then(|m| m.pgc.as_ref());
    let opus = major.and_then(|m| m.opus.as_ref());
    let pic = archive
        .and_then(|a| a.cover.clone())
        .or_else(|| pgc.and_then(|p| p.cover.clone()))
        .or_else(|| {
            opus.and_then(|o| o.pics.first())
                .and_then(|p| p.url.clone())
        });
    let text = opus
        .and_then(|o| o.summary.as_ref())
        .and_then(|s| s.text.clone())
        .or_else(|| archive.and_then(|a| a.title.clone()))
        .or_else(|| pgc.and_then(|p| p.title.clone()))
        .or_else(|| {
            content
                .and_then(|c| c.desc.as_ref())
                .and_then(|d| d.text.clone())
        })
        .unwrap_or_default();
    RepostPreview {
        pic,
        text,
        uname: card.author.as_ref().and_then(|a| a.name.clone()),
    }
}

/// 转发一条**转发**时，接在正文后面的原文出处（基线 `_repostSource`）：只有
/// 被转的这条本身带 `orig` 时才接，缺作者或正文时不接。
#[must_use]
pub fn repost_source(card: &DynCard) -> Option<RepostSource> {
    card.orig.as_ref()?;
    let author = card.author.as_ref()?;
    let desc = card.content.as_ref()?.desc.as_ref()?;
    Some(RepostSource {
        author_name: author.name.clone()?,
        author_mid: author.mid?,
        nodes: desc
            .nodes
            .iter()
            .map(|n| RepostSourceNode {
                node_type: n.type_name.clone().unwrap_or_default(),
                orig_text: n.orig_text.clone().unwrap_or_default(),
                rid: n.rid.clone(),
            })
            .collect(),
    })
}

/// 「同时评论」评到哪：被转那条的评论区 `(oid, type)`（基线
/// `item.basic?.replyInfo`）。没有时面板不显示这个勾选框。
#[must_use]
pub fn repost_reply_target(card: &DynCard) -> Option<(i64, i64)> {
    let basic = card.basic.as_ref()?;
    let oid = basic.comment_id_str.as_deref()?.parse().ok()?;
    Some((oid, basic.comment_type?))
}

/// 「同时评论」要不要发：勾上了且正文不空（基线 `editController.items` 非空）。
#[must_use]
pub fn repost_also_reply(checked: bool, text: &str) -> bool {
    checked && !text.is_empty()
}

// ─────────────────────────── 纯文本编辑器分段 ───────────────────────────

/// 纯文本里一段不可拆的内容：插进去的表情、编辑时原有的 @ / 投票等。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    /// 在文本里的样子（如 `[doge]`、`@昵称`）。
    pub text: String,
    pub item: EditItem,
}

/// 按记号把纯文本切回编辑器段落。
///
/// 从左往右扫，每个位置取**最长**的那个记号；记号之间的文字合成一段文字。
/// 文本为空时返回空列表（发布时退回纯文字节点）。记号文字为空的忽略。
#[must_use]
pub fn segment(text: &str, tokens: &[Token]) -> Vec<EditItem> {
    let mut out = Vec::new();
    let mut plain = String::new();
    let mut rest = text;
    while let Some(ch) = rest.chars().next() {
        let hit = tokens
            .iter()
            .filter(|t| !t.text.is_empty() && rest.starts_with(t.text.as_str()))
            .max_by_key(|t| t.text.len());
        if let Some(t) = hit {
            if !plain.is_empty() {
                out.push(text_item(std::mem::take(&mut plain)));
            }
            out.push(t.item.clone());
            rest = &rest[t.text.len()..];
        } else {
            plain.push(ch);
            rest = &rest[ch.len_utf8()..];
        }
    }
    if !plain.is_empty() {
        out.push(text_item(plain));
    }
    out
}

fn text_item(text: String) -> EditItem {
    EditItem {
        kind: EditKind::Text,
        raw_text: text.clone(),
        text,
        id: None,
    }
}

/// 表情记号（插进正文的 `[xxx]`）。
#[must_use]
pub fn emote_token(text: &str) -> Token {
    Token {
        text: text.to_owned(),
        item: EditItem {
            kind: EditKind::Emoji,
            text: text.to_owned(),
            raw_text: text.to_owned(),
            id: None,
        },
    }
}

/// 编辑时还原出来的非文字段作记号（文字段不需要）。
#[must_use]
pub fn seed_tokens(items: &[SeedItem]) -> Vec<Token> {
    items
        .iter()
        .filter(|s| s.kind != SeedKind::Text)
        .map(|s| Token {
            text: s.text.clone(),
            item: s.to_edit_item(),
        })
        .collect()
}

/// 编辑器初始文本：各段文字连起来。
#[must_use]
pub fn seed_text(items: &[SeedItem]) -> String {
    items.iter().map(|s| s.text.as_str()).collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::dyn_card::{
        DynArchive, DynAuthor, DynBasic, DynContent, DynEmoji, DynMajor, DynOpus, DynTopic,
        RichNode,
    };

    fn node(t: &str, text: &str, rid: Option<&str>) -> SourceNode {
        SourceNode {
            node_type: t.to_owned(),
            orig_text: Some(text.to_owned()),
            rid: rid.map(str::to_owned),
            emoji_url: None,
        }
    }

    #[test]
    fn edit_items_map_node_types_like_baseline() {
        let mut emoji = node("RICH_TEXT_NODE_TYPE_EMOJI", "[doge]", Some("1"));
        emoji.emoji_url = Some("https://e/doge.png".to_owned());
        let got = edit_items(&[
            node("RICH_TEXT_NODE_TYPE_TEXT", "你好", Some("x")),
            emoji,
            node("RICH_TEXT_NODE_TYPE_AT", "@张三", Some("42")),
            node("RICH_TEXT_NODE_TYPE_BV", "BV1xx", Some("BV1xx")),
            node("RICH_TEXT_NODE_TYPE_TOPIC", "#话题#", Some("8")),
            node("RICH_TEXT_NODE_TYPE_VOTE", "投票", Some("7")),
            node("RICH_TEXT_NODE_TYPE_WEB", "网页链接", Some("u")),
            SourceNode {
                node_type: "RICH_TEXT_NODE_TYPE_TEXT".to_owned(),
                orig_text: None,
                rid: None,
                emoji_url: None,
            },
        ]);
        let kinds: Vec<_> = got.iter().map(|s| s.kind).collect();
        assert_eq!(
            kinds,
            vec![
                SeedKind::Text,
                SeedKind::Emoji,
                SeedKind::At,
                SeedKind::Common,
                SeedKind::Common,
                SeedKind::Vote,
                SeedKind::Text,
            ]
        );
        assert_eq!(got[0].id, None);
        assert_eq!(got[1].raw_text.as_deref(), Some("[doge]"));
        assert_eq!(got[1].emoji_url.as_deref(), Some("https://e/doge.png"));
        assert_eq!(got[2].id.as_deref(), Some("42"));
        // 基线：@ 段没有 rawText，发布时按显示文字拼成 `@@张三`。
        assert_eq!(got[2].to_edit_item().raw_text, "@张三");
        assert_eq!(got[3].to_edit_item().kind, EditKind::Text);
        assert_eq!(got[5].id.as_deref(), Some("7"));
    }

    #[test]
    fn reply_closed_codes() {
        assert!(edit_reply_closed(Some(12061)));
        assert!(edit_reply_closed(Some(12002)));
        assert!(!edit_reply_closed(Some(-404)));
        assert!(!edit_reply_closed(None));
    }

    fn text(t: &str, nodes: Vec<RichNode>) -> DynText {
        DynText {
            text: Some(t.to_owned()),
            nodes,
        }
    }

    fn rich(kind: &str, t: &str) -> RichNode {
        RichNode {
            kind: RichNodeType::parse(kind),
            type_name: Some(kind.to_owned()),
            orig_text: Some(t.to_owned()),
            ..RichNode::default()
        }
    }

    fn opus_card() -> DynCard {
        DynCard {
            id_str: Some("100".to_owned()),
            author: Some(DynAuthor {
                name: Some("作者".to_owned()),
                mid: Some(9),
                badge_text: Some("仅自己可见".to_owned()),
                ..DynAuthor::default()
            }),
            content: Some(DynContent {
                desc: None,
                major: Some(DynMajor {
                    opus: Some(DynOpus {
                        title: Some("标题".to_owned()),
                        summary: Some(text("摘要", vec![rich("RICH_TEXT_NODE_TYPE_TEXT", "摘要")])),
                        pics: vec![DynImage {
                            width: Some(10),
                            height: Some(20),
                            url: Some("https://i/a.jpg".to_owned()),
                            src: Some("ignored".to_owned()),
                            size: Some(1.5),
                            ..DynImage::default()
                        }],
                        ..DynOpus::default()
                    }),
                    ..DynMajor::default()
                }),
                topic: Some(DynTopic {
                    id: Some(5),
                    name: Some("话题".to_owned()),
                    jump_url: None,
                }),
                ..DynContent::default()
            }),
            ..DynCard::default()
        }
    }

    #[test]
    fn edit_seed_from_opus() {
        let seed = edit_seed(&opus_card()).unwrap();
        assert_eq!(seed.dyn_id, "100");
        assert_eq!(seed.repost_dyn_id, None);
        assert_eq!(seed.title.as_deref(), Some("标题"));
        assert_eq!(seed_text(&seed.items), "摘要");
        assert_eq!(seed.topic, Some((5, "话题".to_owned())));
        assert!(seed.private_pub);
        assert_eq!(
            seed.pics,
            vec![PubPic {
                img_width: Some(10),
                img_height: Some(20),
                img_size: Some(1.5),
                img_src: Some("https://i/a.jpg".to_owned()),
            }]
        );
    }

    #[test]
    fn edit_seed_prefers_desc_nodes_and_falls_back_to_text() {
        let mut card = opus_card();
        let content = card.content.as_mut().unwrap();
        content.desc = Some(text(
            "正文",
            vec![
                rich("RICH_TEXT_NODE_TYPE_TEXT", "正文"),
                RichNode {
                    emoji: Some(DynEmoji {
                        url: Some("u".to_owned()),
                        ..DynEmoji::default()
                    }),
                    ..rich("RICH_TEXT_NODE_TYPE_EMOJI", "[笑]")
                },
            ],
        ));
        card.orig = Some(Box::new(DynCard {
            id_str: Some("1".to_owned()),
            ..DynCard::default()
        }));
        let seed = edit_seed(&card).unwrap();
        assert_eq!(seed_text(&seed.items), "正文[笑]");
        assert_eq!(seed.repost_dyn_id.as_deref(), Some("1"));
        assert_eq!(seed_tokens(&seed.items).len(), 1);

        // 都没有节点：退回 desc 的纯文字。
        let content = card.content.as_mut().unwrap();
        content.desc = Some(text("只有字", Vec::new()));
        content.major = None;
        let seed = edit_seed(&card).unwrap();
        assert_eq!(seed.items.len(), 1);
        assert_eq!(seed.items[0].text, "只有字");
        assert!(seed.pics.is_empty());

        card.id_str = None;
        assert!(edit_seed(&card).is_none());
    }

    #[test]
    fn timer_rules_match_baseline() {
        assert_eq!(timer_pub_default(13, 10), (13, 16));
        assert_eq!(timer_pub_default(13, 58), (14, 4));
        assert_eq!(timer_pub_default(23, 55), (0, 1));

        assert!(timer_pub_ok(false, 13, 10, 0, 0));
        assert!(!timer_pub_ok(true, 13, 10, 12, 59));
        assert!(!timer_pub_ok(true, 13, 10, 13, 15));
        assert!(timer_pub_ok(true, 13, 10, 13, 16));
        assert!(timer_pub_ok(true, 13, 58, 14, 0));

        assert!(timer_pub_date_ok(0));
        assert!(timer_pub_date_ok(7));
        assert!(!timer_pub_date_ok(8));
        assert!(!timer_pub_date_ok(-1));
    }

    #[test]
    fn publish_button_and_title() {
        assert!(!can_publish("  \n", 0));
        assert!(can_publish("  \n", 1));
        assert!(can_publish(" a ", 0));
        assert_eq!(clamp_title(&"字".repeat(25)).chars().count(), 20);
    }

    #[test]
    fn repost_preview_fallbacks() {
        let card = opus_card();
        let p = repost_preview(&card);
        assert_eq!(p.pic.as_deref(), Some("https://i/a.jpg"));
        assert_eq!(p.text, "摘要");
        assert_eq!(p.uname.as_deref(), Some("作者"));

        let video = DynCard {
            content: Some(DynContent {
                major: Some(DynMajor {
                    archive: Some(DynArchive {
                        cover: Some("c".to_owned()),
                        title: Some("视频".to_owned()),
                        ..DynArchive::default()
                    }),
                    ..DynMajor::default()
                }),
                desc: Some(text("正文", Vec::new())),
                ..DynContent::default()
            }),
            ..DynCard::default()
        };
        let p = repost_preview(&video);
        assert_eq!(p.pic.as_deref(), Some("c"));
        assert_eq!(p.text, "视频");
        assert_eq!(p.uname, None);

        assert_eq!(repost_preview(&DynCard::default()).text, "");
    }

    #[test]
    fn repost_source_only_for_reposts() {
        let mut card = opus_card();
        assert!(repost_source(&card).is_none());
        card.orig = Some(Box::default());
        // 没有 desc：不接。
        assert!(repost_source(&card).is_none());
        card.content.as_mut().unwrap().desc =
            Some(text("x", vec![rich("RICH_TEXT_NODE_TYPE_AT", "@王五")]));
        let s = repost_source(&card).unwrap();
        assert_eq!(s.author_name, "作者");
        assert_eq!(s.author_mid, 9);
        assert_eq!(s.nodes[0].node_type, "RICH_TEXT_NODE_TYPE_AT");
    }

    #[test]
    fn reply_target_and_also_reply() {
        let mut card = DynCard::default();
        assert_eq!(repost_reply_target(&card), None);
        card.basic = Some(DynBasic {
            comment_id_str: Some("123".to_owned()),
            comment_type: Some(17),
            rid_str: None,
        });
        assert_eq!(repost_reply_target(&card), Some((123, 17)));
        assert!(repost_also_reply(true, "a"));
        assert!(!repost_also_reply(true, ""));
        assert!(!repost_also_reply(false, "a"));
    }

    #[test]
    fn segment_by_longest_token() {
        let tokens = vec![
            emote_token("[doge]"),
            emote_token("[doge_金箍]"),
            Token {
                text: "@张三".to_owned(),
                item: EditItem {
                    kind: EditKind::At,
                    text: "@张三".to_owned(),
                    raw_text: "@张三".to_owned(),
                    id: Some("42".to_owned()),
                },
            },
            emote_token(""),
        ];
        let got = segment("嗨[doge][doge_金箍]@张三 好", &tokens);
        let kinds: Vec<_> = got.iter().map(|i| (i.kind, i.text.as_str())).collect();
        assert_eq!(
            kinds,
            vec![
                (EditKind::Text, "嗨"),
                (EditKind::Emoji, "[doge]"),
                (EditKind::Emoji, "[doge_金箍]"),
                (EditKind::At, "@张三"),
                (EditKind::Text, " 好"),
            ]
        );
        assert!(segment("", &tokens).is_empty());
        assert_eq!(segment("[未知]", &tokens).len(), 1);
    }
}
