//! 「复制全部 / 自由复制」要的纯文本（#726，RFC-0001 风险 R9 的降级方案）。
//!
//! Slint 没有跨多个 `Text` 的选择区，而评论、动态、专栏的正文都是按片段
//! 拼出来的（表情还是图），没法像基线 `SelectionArea` 那样拖选。降级方案是：
//! 长按 / 右键菜单给「复制」把整段写进剪贴板，「自由复制」把同一段字放进
//! 单个只读输入框里让用户自己选。两者用的是同一段字，规则在这里：
//!
//! - **表情**写成 `[名称]`：片段模型里表情段的 `text` 本来就是占位符原文
//!   （`[doge]`），这里只兜底补方括号；
//! - **链接**保留显示的文字（话题、@、视频标题……），不带跳转目标；
//! - **装饰**不进去：图文卡片末尾的「全文」、宿主自己加的「置顶 」前缀、
//!   列表项前的 🔗 图标（后两者本来就不在领域片段里）；
//! - 首尾空白去掉，去完是空串就返回 `None`（宿主据此不给菜单项）。
//!
//! 输入是各处已有的**领域片段**（评论 [`ReplySegment`]、动态 [`DynRichText`]、
//! 专栏 [`ArticleBlock`]），不是宿主的排版片段：宿主那份为了测宽把表情换成了
//! U+FFFC，名字已经丢了。私信沿用 [`crate::im_chat::copy_text`]（#557，规则
//! 相同：段落原文拼回去）。
//!
//! 刻意与基线不同的一处：基线评论的「复制全部」复制的是 `content.message`
//! 原文，链接是原始字面量（如 BV 号）；这里统一按「显示的文字」，与动态、
//! 专栏、自由复制里看到的一致（#726 范围里写定的规则）。

use crate::article::{ArticleBlock, ArticleBlockKind, ArticleNode, ArticleNodeKind};
use crate::dyn_card::DynCard;
use crate::dyn_rich::{DynRichAction, DynRichText, REDIRECT_TEXT};
use crate::reply_richtext::{ReplySegment, ReplySegmentKind};

/// 表情在纯文本里的样子：`[名称]`。已带方括号的原样返回，空串仍是空串。
#[must_use]
pub fn emote(raw: &str) -> String {
    let raw = raw.trim();
    if raw.is_empty() || (raw.starts_with('[') && raw.ends_with(']')) {
        raw.to_owned()
    } else {
        format!("[{raw}]")
    }
}

/// 收尾：去掉首尾空白，空了就是没有可复制的。
#[must_use]
pub fn plain(text: &str) -> Option<String> {
    let t = text.trim();
    (!t.is_empty()).then(|| t.to_owned())
}

/// 一条评论（`reply_richtext::segment` 的结果）。
#[must_use]
pub fn reply(segments: &[ReplySegment]) -> Option<String> {
    let mut out = String::new();
    for s in segments {
        if s.kind == ReplySegmentKind::Emote {
            out.push_str(&emote(&s.text));
        } else {
            out.push_str(&s.text);
        }
    }
    plain(&out)
}

/// 动态卡片的正文（[`DynCard::rich_text`]）。
#[must_use]
pub fn dyn_rich(rt: &DynRichText) -> Option<String> {
    let mut out = String::new();
    for s in &rt.segments {
        // 图文卡片末尾跳全文的「全文」是入口，不是正文。
        if matches!(s.action, DynRichAction::Opus(_)) && s.text.trim() == REDIRECT_TEXT {
            continue;
        }
        if s.emoji.is_some() {
            out.push_str(&emote(&s.text));
        } else {
            out.push_str(&s.text);
        }
    }
    plain(&out)
}

/// 一张动态卡片自己的正文；没有正文为 `None`（转发的原动态不算）。
#[must_use]
pub fn dyn_card(card: &DynCard) -> Option<String> {
    dyn_rich(&card.rich_text()?)
}

fn article_nodes(nodes: &[ArticleNode], out: &mut String) {
    for n in nodes {
        if n.kind == ArticleNodeKind::Emoji {
            out.push_str(&emote(&n.text));
        } else {
            out.push_str(&n.text);
        }
    }
}

/// 专栏 / 图文的一段。图片、分割线、链接卡没有可复制的字，为 `None`。
///
/// 哪种段落取哪些字与宿主的摆法一致：列表每项一行、前面一个「• 」；
/// 未收录的段落类型只取文字节点（基线 default 分支只画它们）。
#[must_use]
pub fn article_block(b: &ArticleBlock) -> Option<String> {
    let mut out = String::new();
    match b.kind {
        ArticleBlockKind::Text | ArticleBlockKind::Quote | ArticleBlockKind::Heading => {
            article_nodes(&b.nodes, &mut out);
        }
        ArticleBlockKind::List => {
            for (i, item) in b.list_items.iter().enumerate() {
                if i > 0 {
                    out.push('\n');
                }
                out.push_str("• ");
                article_nodes(&item.nodes, &mut out);
            }
        }
        ArticleBlockKind::Code => {
            out = b
                .code
                .as_ref()
                .map(|c| c.content.clone())
                .unwrap_or_default();
        }
        ArticleBlockKind::Pic | ArticleBlockKind::Line | ArticleBlockKind::LinkCard => {
            return None;
        }
        ArticleBlockKind::Unknown => {
            let words: Vec<ArticleNode> = b
                .nodes
                .iter()
                .filter(|n| n.kind == ArticleNodeKind::Word)
                .cloned()
                .collect();
            article_nodes(&words, &mut out);
        }
    }
    plain(&out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::article::{ArticleCode, ArticleListItem};
    use crate::dyn_card::{
        DynContent, DynEmoji, DynMajor, DynOpus, DynText, MajorType, RichNode, RichNodeType,
    };
    use crate::reply_grpc::{ReplyEmote, ReplyUrl};
    use crate::reply_richtext::{self, ReplyRichTextInput, ReplyRichTextSettings};

    #[test]
    fn emote_gets_brackets_once() {
        assert_eq!(emote("[doge]"), "[doge]");
        assert_eq!(emote("doge"), "[doge]");
        assert_eq!(emote(" [笑哭] "), "[笑哭]");
        assert_eq!(emote(""), "");
    }

    #[test]
    fn plain_trims_and_drops_blank() {
        assert_eq!(plain("  一段\n"), Some("一段".to_owned()));
        assert_eq!(plain(" \n\t"), None);
    }

    #[test]
    fn reply_keeps_emote_names_and_link_text() {
        let mut emotes = HashMap::new();
        emotes.insert(
            "[doge]".to_owned(),
            ReplyEmote {
                size: 1,
                display_url: "https://i0.hdslb.com/e.png".to_owned(),
                jump_url: None,
            },
        );
        let mut urls = HashMap::new();
        urls.insert(
            "BV1xx411c7mD".to_owned(),
            ReplyUrl {
                title: "某个视频".to_owned(),
                ..ReplyUrl::default()
            },
        );
        let input = ReplyRichTextInput {
            message: "开头[doge]看 BV1xx411c7mD 吧 #话题# ".to_owned(),
            emotes,
            urls,
            topics: vec!["话题".to_owned()],
            ..ReplyRichTextInput::default()
        };
        let segs = reply_richtext::segment(&input, &ReplyRichTextSettings::default());
        assert!(segs.iter().any(|s| s.kind == ReplySegmentKind::Emote));
        assert_eq!(
            reply(&segs).unwrap(),
            "开头[doge]看 某个视频 吧 #话题#",
            "表情是 [名称]，链接是显示的标题，尾部空白去掉"
        );
        assert_eq!(reply(&[]), None);
    }

    fn node(kind: &str, text: &str, orig: &str) -> RichNode {
        RichNode {
            kind: RichNodeType::parse(kind),
            type_name: Some(kind.to_owned()),
            orig_text: Some(orig.to_owned()),
            text: Some(text.to_owned()),
            ..Default::default()
        }
    }

    #[test]
    fn dyn_card_text_with_emoji_and_links() {
        let mut emoji = node("RICH_TEXT_NODE_TYPE_EMOJI", "[热]", "[热]");
        emoji.emoji = Some(DynEmoji {
            url: Some("https://i0.hdslb.com/e.png".to_owned()),
            size: 1.0,
            jump_url: None,
        });
        let mut web = node("RICH_TEXT_NODE_TYPE_WEB", "网页标题", "https://a.b");
        web.jump_url = Some("https://a.b".to_owned());
        let card = DynCard {
            id_str: Some("1".to_owned()),
            content: Some(DynContent {
                desc: Some(DynText {
                    text: Some(String::new()),
                    nodes: vec![
                        node("RICH_TEXT_NODE_TYPE_TEXT", "", "今天好"),
                        emoji,
                        node("RICH_TEXT_NODE_TYPE_TEXT", "", "，看"),
                        web,
                    ],
                }),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(dyn_card(&card).unwrap(), "今天好[热]，看网页标题");
        assert_eq!(dyn_card(&DynCard::default()), None);
    }

    #[test]
    fn dyn_opus_drops_the_redirect_entry() {
        let card = DynCard {
            id_str: Some("9".to_owned()),
            content: Some(DynContent {
                major: Some(DynMajor {
                    kind: MajorType::Opus,
                    opus: Some(DynOpus {
                        title: Some("标题".to_owned()),
                        summary: Some(DynText {
                            text: Some(String::new()),
                            nodes: vec![node("RICH_TEXT_NODE_TYPE_TEXT", "", "摘要")],
                        }),
                        redirect: true,
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        };
        let rt = card.rich_text().unwrap();
        assert!(rt.segments.iter().any(|s| s.text.contains(REDIRECT_TEXT)));
        assert_eq!(dyn_card(&card).unwrap(), "标题\n摘要");
    }

    fn word(text: &str) -> ArticleNode {
        ArticleNode {
            text: text.to_owned(),
            ..ArticleNode::default()
        }
    }

    fn emoji(text: &str) -> ArticleNode {
        ArticleNode {
            kind: ArticleNodeKind::Emoji,
            text: text.to_owned(),
            emoji_url: Some("https://i0.hdslb.com/e.png".to_owned()),
            ..ArticleNode::default()
        }
    }

    #[test]
    fn article_blocks() {
        let mut text = ArticleBlock::new(ArticleBlockKind::Text);
        text.nodes = vec![
            word("第一段"),
            emoji("[doge]"),
            ArticleNode {
                kind: ArticleNodeKind::Rich,
                text: "链接".to_owned(),
                jump_url: Some("https://a.b".to_owned()),
                ..ArticleNode::default()
            },
        ];
        assert_eq!(article_block(&text).unwrap(), "第一段[doge]链接");

        let mut list = ArticleBlock::new(ArticleBlockKind::List);
        list.list_items = vec![
            ArticleListItem {
                level: 1,
                order: 1,
                nodes: vec![word("甲")],
            },
            ArticleListItem {
                level: 1,
                order: 2,
                nodes: vec![word("乙"), emoji("[笑]")],
            },
        ];
        assert_eq!(article_block(&list).unwrap(), "• 甲\n• 乙[笑]");

        let mut code = ArticleBlock::new(ArticleBlockKind::Code);
        code.code = Some(ArticleCode::new("fn main() {}\n".to_owned(), String::new()));
        assert_eq!(article_block(&code).unwrap(), "fn main() {}");

        let mut unknown = ArticleBlock::new(ArticleBlockKind::Unknown);
        unknown.nodes = vec![word("字"), emoji("[略]")];
        assert_eq!(
            article_block(&unknown).unwrap(),
            "字",
            "未收录类型只取文字节点"
        );

        let mut pic = ArticleBlock::new(ArticleBlockKind::Pic);
        pic.nodes = vec![word("不该有")];
        assert_eq!(article_block(&pic), None);
        assert_eq!(
            article_block(&ArticleBlock::new(ArticleBlockKind::Heading)),
            None
        );
    }
}
