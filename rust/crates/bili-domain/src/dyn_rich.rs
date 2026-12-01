//! 动态卡片正文：富文本节点 → 可直接摆的片段（#490）。
//!
//! 对应基线 `lib/pages/dynamics/widgets/rich_node_panel.dart` 的 `richNode`：
//! 哪段文字取 `orig_text` 还是 `text`、@ 前面补不补空格、话题点了搜什么、
//! 抽奖链接怎么拼、哪种节点算「正文链接被折叠」——这些是「换宿主不该
//! 重写一遍」的决定（AGENTS.md §2），放这里；宿主只按 [`DynRichAction`]
//! 导航、按 [`DynRichIcon`] 摆图标。
//!
//! Flutter 的卡片组件仍吃 Dart 的 `DynamicItemModel`（它另有详情、话题、
//! 空间动态等生产者，见 `dyn_feed_compat.dart`），拿不到 [`DynCard`]；
//! `richNode` 随那几个生产者迁完、卡片改吃 typed 模型时改接这里并删除
//! （#491 起的卡片切片）。在那之前两端各一份，本模块的测试按基线逐条钉住。

use serde::Serialize;

use crate::dyn_card::{DynCard, DynEmoji, DynImage, RichNode, RichNodeType};

/// 基线 `_linkFoldedText`：正文里的网页链接被服务端折叠后显示的字。
pub const LINK_FOLDED_TEXT: &str = "网页链接";

/// 基线 `DynamicOpusModel.redirectText`：图文卡片末尾跳全文的字。
pub const REDIRECT_TEXT: &str = "全文";

/// 片段前面的小图标（基线 `WidgetSpan(Icon(...))`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
pub enum DynRichIcon {
    #[default]
    None,
    /// 网页链接（`Icons.link`）。
    Link,
    /// 投票（`Icons.bar_chart_rounded`）。
    Vote,
    /// 抽奖（`Icons.redeem_rounded`）。
    Lottery,
    /// 商品（`Icons.shopping_bag_outlined`）。
    Goods,
    /// 稿件 / 番剧（`Icons.play_circle_outline_outlined`）。
    Play,
}

/// 点片段做什么。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub enum DynRichAction {
    #[default]
    None,
    /// UP 主空间。
    Space(i64),
    /// 搜索结果页（话题去掉两侧 `#`）。
    Search(String),
    /// 网页。
    Web(String),
    /// 投票弹框（投票 id）。
    Vote(i64),
    /// 视频详情（BV 号）。
    Video(String),
    /// 按动态 id 取图后看大图（基线 `RustDynamic.dynPic`）。
    ViewPicture(String),
    /// 图文全文（动态 id，基线 `ArticlePage.toArticlePage(type: opus)`）。
    Opus(String),
}

/// 正文的一段。
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct DynRichSegment {
    pub text: String,
    /// 图文标题（基线 `FontWeight.bold`）。
    pub bold: bool,
    /// 用主题色（基线给 `style` 的那些节点）；不一定可点。
    pub accent: bool,
    pub icon: DynRichIcon,
    /// 表情；此时 `text` 是表情的原文（如 `[doge]`）。
    pub emoji: Option<DynEmoji>,
    pub action: DynRichAction,
}

/// 一张卡片的正文。
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct DynRichText {
    pub segments: Vec<DynRichSegment>,
    /// 正文里有被折叠的网页链接：点卡片要按 id 重新取详情
    /// （[`crate::dyn_card::DynCard::open_input`] 的 `link_folded`）。
    pub link_folded: bool,
    /// 「查看图片」节点自带的图（基线在正文后另起一行摆九宫格）。
    pub pics: Vec<DynImage>,
}

fn plain(text: impl Into<String>) -> DynRichSegment {
    DynRichSegment {
        text: text.into(),
        ..Default::default()
    }
}

fn accent(text: impl Into<String>, icon: DynRichIcon, action: DynRichAction) -> DynRichSegment {
    DynRichSegment {
        text: text.into(),
        accent: true,
        icon,
        action,
        ..Default::default()
    }
}

fn non_empty(s: Option<&String>) -> Option<&String> {
    s.filter(|s| !s.is_empty())
}

fn web(url: Option<&String>) -> DynRichAction {
    url.map_or(DynRichAction::None, |u| DynRichAction::Web(u.clone()))
}

/// 话题 `#xxx#` → 搜索词 `xxx`（基线 `substring(1, length - 1)`，按字符）。
fn topic_keyword(orig: &str) -> String {
    let chars: Vec<char> = orig.chars().collect();
    if chars.len() < 2 {
        return String::new();
    }
    chars[1..chars.len() - 1].iter().collect()
}

impl DynCard {
    /// 卡片正文（基线 `richNode`）。`None` 表示不摆正文。
    ///
    /// 取哪份节点同基线：有 `desc` 用 `desc`（没有节点时整段纯文本）；
    /// 否则用图文的 `summary`，标题加粗放最前（没有节点时只摆标题）。
    #[must_use]
    pub fn rich_text(&self) -> Option<DynRichText> {
        let content = self.content.as_ref()?;
        let opus = content.major.as_ref().and_then(|m| m.opus.as_ref());
        let mut out = DynRichText::default();
        let nodes: &[RichNode] = if let Some(desc) = &content.desc {
            if desc.nodes.is_empty() {
                out.segments
                    .push(plain(desc.text.clone().unwrap_or_default()));
                return Some(out);
            }
            &desc.nodes
        } else if let Some(opus) = opus {
            let nodes = opus.summary.as_ref().map_or(&[][..], |s| &s.nodes[..]);
            if let Some(title) = non_empty(opus.title.as_ref()) {
                let text = if nodes.is_empty() {
                    title.clone()
                } else {
                    format!("{title}\n")
                };
                out.segments.push(DynRichSegment {
                    text,
                    bold: true,
                    ..Default::default()
                });
                if nodes.is_empty() {
                    return Some(out);
                }
            }
            nodes
        } else {
            &[]
        };
        if nodes.is_empty() {
            return None;
        }
        for node in nodes {
            self.push_node(node, &mut out);
        }
        if opus.is_some_and(|o| o.redirect) {
            out.segments.push(accent(
                format!("\n{REDIRECT_TEXT}"),
                DynRichIcon::None,
                self.id_str
                    .clone()
                    .map_or(DynRichAction::None, DynRichAction::Opus),
            ));
        }
        Some(out)
    }

    fn push_node(&self, n: &RichNode, out: &mut DynRichText) {
        let text = n.text.clone().unwrap_or_default();
        let orig = n.orig_text.clone().unwrap_or_default();
        let jump = n.jump_url.as_ref();
        let seg = match n.kind {
            RichNodeType::Text => {
                if orig == LINK_FOLDED_TEXT {
                    out.link_folded = true;
                }
                plain(orig)
            }
            RichNodeType::Emoji if n.emoji.is_some() => DynRichSegment {
                text: orig,
                emoji: n.emoji.clone(),
                ..Default::default()
            },
            RichNodeType::At => {
                let space = if out.segments.is_empty() { "" } else { " " };
                accent(
                    format!("{space}{text}"),
                    DynRichIcon::None,
                    n.rid
                        .as_deref()
                        .and_then(|r| r.parse().ok())
                        .map_or(DynRichAction::None, DynRichAction::Space),
                )
            }
            RichNodeType::Topic => {
                let keyword = topic_keyword(&orig);
                accent(orig, DynRichIcon::None, DynRichAction::Search(keyword))
            }
            RichNodeType::Web => {
                let link = non_empty(jump);
                if link.is_none() {
                    out.link_folded = true;
                }
                accent(text, DynRichIcon::Link, web(link))
            }
            RichNodeType::Vote => accent(
                format!("投票：{text}"),
                DynRichIcon::Vote,
                n.rid
                    .as_deref()
                    .and_then(|r| r.parse().ok())
                    .map_or(DynRichAction::None, DynRichAction::Vote),
            ),
            RichNodeType::Lottery => accent(
                format!("{orig} "),
                DynRichIcon::Lottery,
                DynRichAction::Web(format!(
                    "https://www.bilibili.com/h5/lottery/result?business_id={}",
                    self.id_str.as_deref().unwrap_or_default()
                )),
            ),
            RichNodeType::Goods => accent(format!("{text} "), DynRichIcon::Goods, web(jump)),
            RichNodeType::Bv => accent(
                format!("{text} "),
                DynRichIcon::Play,
                n.rid
                    .clone()
                    .map_or(DynRichAction::None, DynRichAction::Video),
            ),
            RichNodeType::ViewPicture if !n.pics.is_empty() => {
                out.pics.extend(n.pics.iter().cloned());
                plain("\n")
            }
            RichNodeType::ViewPicture => accent(
                text,
                DynRichIcon::None,
                n.rid
                    .clone()
                    .map_or(DynRichAction::None, DynRichAction::ViewPicture),
            ),
            RichNodeType::OgvSeason => accent(text, DynRichIcon::Play, web(jump)),
            _ => accent(text, DynRichIcon::None, web(jump)),
        };
        out.segments.push(seg);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::dyn_card::{DynContent, DynMajor, DynOpus, DynText, MajorType};

    fn node(kind: &str, text: &str, orig: &str) -> RichNode {
        RichNode {
            kind: RichNodeType::parse(kind),
            type_name: Some(kind.to_owned()),
            orig_text: Some(orig.to_owned()),
            text: Some(text.to_owned()),
            ..Default::default()
        }
    }

    fn with_desc(nodes: Vec<RichNode>, text: &str) -> DynCard {
        DynCard {
            id_str: Some("100".to_owned()),
            content: Some(DynContent {
                desc: Some(DynText {
                    text: Some(text.to_owned()),
                    nodes,
                }),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn desc_without_nodes_is_one_plain_run() {
        let rt = with_desc(vec![], "整段").rich_text().unwrap();
        assert_eq!(rt.segments, vec![plain("整段")]);
        assert!(DynCard::default().rich_text().is_none());
    }

    #[test]
    fn nodes_follow_the_baseline() {
        let mut at = node("RICH_TEXT_NODE_TYPE_AT", "@某人", "@某人");
        at.rid = Some("42".to_owned());
        let mut bv = node("RICH_TEXT_NODE_TYPE_BV", "视频标题", "BV1xx");
        bv.rid = Some("BV1xx".to_owned());
        let mut vote = node("RICH_TEXT_NODE_TYPE_VOTE", "选哪个", "");
        vote.rid = Some("7".to_owned());
        let mut web_ok = node("RICH_TEXT_NODE_TYPE_WEB", "链接", "");
        web_ok.jump_url = Some("https://a.b".to_owned());
        let card = with_desc(
            vec![
                at.clone(),
                node("RICH_TEXT_NODE_TYPE_TEXT", "x", "你好"),
                at,
                node("RICH_TEXT_NODE_TYPE_TOPIC", "#话题#", "#话题#"),
                bv,
                vote,
                node("RICH_TEXT_NODE_TYPE_LOTTERY", "", "互动抽奖"),
                web_ok,
            ],
            "",
        );
        let rt = card.rich_text().unwrap();
        let s = &rt.segments;
        assert_eq!(s[0].text, "@某人", "开头的 @ 不补空格");
        assert_eq!(s[0].action, DynRichAction::Space(42));
        assert_eq!(s[1], plain("你好"), "文字取 orig_text");
        assert_eq!(s[2].text, " @某人");
        assert_eq!(s[3].action, DynRichAction::Search("话题".to_owned()));
        assert_eq!(s[4].text, "视频标题 ");
        assert_eq!(s[4].icon, DynRichIcon::Play);
        assert_eq!(s[4].action, DynRichAction::Video("BV1xx".to_owned()));
        assert_eq!(s[5].text, "投票：选哪个");
        assert_eq!(s[5].action, DynRichAction::Vote(7));
        assert_eq!(
            s[6].action,
            DynRichAction::Web(
                "https://www.bilibili.com/h5/lottery/result?business_id=100".to_owned()
            )
        );
        assert_eq!(s[6].text, "互动抽奖 ");
        assert_eq!(s[7].action, DynRichAction::Web("https://a.b".to_owned()));
        assert!(!rt.link_folded);
    }

    #[test]
    fn folded_links_are_flagged() {
        let rt = with_desc(vec![node("RICH_TEXT_NODE_TYPE_TEXT", "", "网页链接")], "")
            .rich_text()
            .unwrap();
        assert!(rt.link_folded);
        let rt = with_desc(vec![node("RICH_TEXT_NODE_TYPE_WEB", "网页链接", "")], "")
            .rich_text()
            .unwrap();
        assert!(rt.link_folded, "没有 jump_url 的网页节点");
        assert_eq!(rt.segments[0].action, DynRichAction::None);
        assert_eq!(rt.segments[0].icon, DynRichIcon::Link);
    }

    #[test]
    fn emoji_without_payload_falls_back_to_accent_text() {
        let mut e = node("RICH_TEXT_NODE_TYPE_EMOJI", "[doge]", "[doge]");
        let rt = with_desc(vec![e.clone()], "").rich_text().unwrap();
        assert!(rt.segments[0].accent && rt.segments[0].emoji.is_none());
        e.emoji = Some(DynEmoji {
            url: Some("u".to_owned()),
            size: 1.0,
            jump_url: None,
        });
        let rt = with_desc(vec![e], "").rich_text().unwrap();
        assert_eq!(rt.segments[0].text, "[doge]");
        assert!(rt.segments[0].emoji.is_some() && !rt.segments[0].accent);
    }

    #[test]
    fn view_picture_with_pics_moves_them_below() {
        let mut v = node("RICH_TEXT_NODE_TYPE_VIEW_PICTURE", "查看图片", "");
        v.pics = vec![DynImage {
            src: Some("p".to_owned()),
            ..Default::default()
        }];
        let rt = with_desc(vec![v.clone()], "").rich_text().unwrap();
        assert_eq!(rt.segments[0], plain("\n"));
        assert_eq!(rt.pics.len(), 1);
        v.pics.clear();
        v.rid = Some("9".to_owned());
        let rt = with_desc(vec![v], "").rich_text().unwrap();
        assert_eq!(
            rt.segments[0].action,
            DynRichAction::ViewPicture("9".to_owned())
        );
    }

    fn opus_card(title: Option<&str>, nodes: Vec<RichNode>, redirect: bool) -> DynCard {
        DynCard {
            id_str: Some("5".to_owned()),
            content: Some(DynContent {
                major: Some(DynMajor {
                    kind: MajorType::Opus,
                    opus: Some(DynOpus {
                        title: title.map(str::to_owned),
                        summary: Some(DynText { text: None, nodes }),
                        redirect,
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn opus_title_and_full_text() {
        let rt = opus_card(Some("标题"), vec![], true).rich_text().unwrap();
        assert_eq!(
            rt.segments.len(),
            1,
            "只有标题时不带「全文」（基线提前返回）"
        );
        assert_eq!(rt.segments[0].text, "标题");
        assert!(rt.segments[0].bold);

        let body = vec![node("RICH_TEXT_NODE_TYPE_TEXT", "", "正文")];
        let rt = opus_card(Some("标题"), body.clone(), true)
            .rich_text()
            .unwrap();
        assert_eq!(rt.segments[0].text, "标题\n");
        assert_eq!(rt.segments[1].text, "正文");
        assert_eq!(rt.segments[2].text, "\n全文");
        assert_eq!(rt.segments[2].action, DynRichAction::Opus("5".to_owned()));

        assert!(opus_card(None, vec![], false).rich_text().is_none());
        let rt = opus_card(None, body, false).rich_text().unwrap();
        assert_eq!(rt.segments.len(), 1);
    }
}
