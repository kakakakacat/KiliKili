//! 发布 / 转发 / 编辑动态的请求体组装（issue #489，EPIC #353 模块 7）。
//!
//! 基线在 `v0.1.0:lib/http/dynamics.dart` 的 `createDynamic` / `editDyn` 里就地拼
//! `dyn_req`，正文节点在 `common_rich_text_pub_page.dart` 的
//! `getRichContent` 与转发页的 `getRepostContent` 里拼。这几样都是
//! 「协议没写死、两端必须一致」的决定，收在这里：
//!
//! - 正文节点：编辑器里的文字 / @ / 表情 / 投票各拼成什么 `type`、`biz_id`，
//!   @ 与投票后面补一个空格节点（[`rich_nodes`]）；
//! - 转发一条转发时正文后面追加的 `//@作者:原文`（[`repost_nodes`]）；
//! - `scene`：转发稿件 5、转发动态 4、带图 2、纯文字 1（[`scene`]）；
//! - `option` 的三样：仅自己可见、定时发布、关评论 / 精选评论
//!   （[`PublishOption`]）；
//! - `upload_id`：`{mid}_{秒}_{四位随机数}`，转发稿件时 mid 位写 0
//!   （[`upload_id`]）。
//!
//! 拼成 JSON（`dyn_req`、`web_repost_src`、`attach_card`）与接口本身（路径、
//! 查询串、csrf 位置、WBI 签名）在 `bili_api::dyn_publish`——本 crate 不依赖
//! serde_json。

use serde::Serialize;

/// `dyn_req.content.contents` 里的一个节点。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ContentNode {
    pub raw_text: String,
    /// 1 文字、2 @、4 投票、9 表情。
    #[serde(rename = "type")]
    pub node_type: i32,
    pub biz_id: String,
}

impl ContentNode {
    /// 纯文字节点（`type` 1、`biz_id` 空）。
    #[must_use]
    pub fn text(raw: impl Into<String>) -> Self {
        Self {
            raw_text: raw.into(),
            node_type: 1,
            biz_id: String::new(),
        }
    }
}

/// 编辑器里一段内容的种类。宿主自己的「输入中」「普通」「公式」等都按文字算。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditKind {
    Text,
    At,
    Emoji,
    Vote,
}

/// 编辑器里的一段内容。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditItem {
    pub kind: EditKind,
    /// 显示的文字（文字段用它）。
    pub text: String,
    /// 原文：@ 的昵称（不带 `@`）、表情的 `[xxx]`、投票标题。
    pub raw_text: String,
    /// @ 的 mid、投票 id。
    pub id: Option<String>,
}

/// 编辑器内容 → 正文节点。对应基线 `getRichContent`。
#[must_use]
pub fn rich_nodes(items: &[EditItem]) -> Vec<ContentNode> {
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item.kind {
            EditKind::Text => out.push(ContentNode::text(item.text.clone())),
            EditKind::At => {
                out.push(ContentNode {
                    raw_text: format!("@{}", item.raw_text),
                    node_type: 2,
                    biz_id: item.id.clone().unwrap_or_default(),
                });
                out.push(ContentNode::text(" "));
            }
            EditKind::Emoji => out.push(ContentNode {
                raw_text: item.raw_text.clone(),
                node_type: 9,
                biz_id: String::new(),
            }),
            EditKind::Vote => {
                out.push(ContentNode {
                    raw_text: item.raw_text.clone(),
                    node_type: 4,
                    biz_id: item.id.clone().unwrap_or_default(),
                });
                out.push(ContentNode::text(" "));
            }
        }
    }
    out
}

/// 被转发动态正文里的一个富文本节点（`desc.rich_text_nodes`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepostSourceNode {
    /// `RICH_TEXT_NODE_TYPE_*`。
    pub node_type: String,
    pub orig_text: String,
    pub rid: Option<String>,
}

/// 被转发的那条动态（它本身也是一条转发时才有意义）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepostSource {
    pub author_name: String,
    pub author_mid: i64,
    pub nodes: Vec<RepostSourceNode>,
}

/// 转发一条转发时，正文后面接的 `//@作者:原文`。对应基线 `getRepostContent`：
/// 表情保持表情、@ 保持 @（带 mid），其余一律按文字。
#[must_use]
pub fn repost_nodes(source: &RepostSource) -> Vec<ContentNode> {
    let mut out = vec![
        ContentNode::text("//"),
        ContentNode {
            raw_text: format!("@{}", source.author_name),
            node_type: 2,
            biz_id: source.author_mid.to_string(),
        },
        ContentNode::text(":"),
    ];
    out.extend(source.nodes.iter().map(|n| match n.node_type.as_str() {
        "RICH_TEXT_NODE_TYPE_EMOJI" => ContentNode {
            raw_text: n.orig_text.clone(),
            node_type: 9,
            biz_id: String::new(),
        },
        "RICH_TEXT_NODE_TYPE_AT" => ContentNode {
            raw_text: n.orig_text.clone(),
            node_type: 2,
            biz_id: n.rid.clone().unwrap_or_default(),
        },
        _ => ContentNode::text(n.orig_text.clone()),
    }));
    out
}

/// 发布要的整串正文节点。
///
/// 编辑器里有内容时用 [`rich_nodes`]；没有时退回一个纯文字节点（基线
/// `rawText: editController.text`，空编辑器就是空串）。转发一条转发时再把
/// [`repost_nodes`] 接在后面。
#[must_use]
pub fn publish_contents(
    text: &str,
    items: &[EditItem],
    repost: Option<&RepostSource>,
) -> Vec<ContentNode> {
    let mut out = if items.is_empty() {
        vec![ContentNode::text(text)]
    } else {
        rich_nodes(items)
    };
    if let Some(source) = repost {
        out.extend(repost_nodes(source));
    }
    out
}

/// 评论区设置。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyOption {
    /// 允许评论：`option` 里不写任何评论相关的键。
    Allow,
    /// `close_comment: 1`。
    Close,
    /// `up_choose_comment: 1`（精选评论）。
    Choose,
}

/// `dyn_req.option`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PublishOption {
    /// 仅自己可见时为 1。
    pub private_pub: Option<i32>,
    /// 定时发布的 Unix 秒。编辑接口不认，编辑时恒为 `None`。
    pub timer_pub_time: Option<i64>,
    /// 发布页恒给（默认 [`ReplyOption::Allow`]），转发页不给。
    pub reply_option: Option<ReplyOption>,
}

/// 转发的目标。两样都没有就是发新动态。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RepostTarget {
    /// 转发动态时的动态 id。
    pub dyn_id_str: Option<String>,
    /// 转发稿件（视频等）时的 `rid` 与 `dyn_type`。
    pub rid: Option<i64>,
    pub dyn_type: Option<i64>,
}

impl RepostTarget {
    #[must_use]
    pub fn is_repost(&self) -> bool {
        self.dyn_id_str.is_some() || self.rid.is_some()
    }
}

/// `scene`：转发稿件 5 > 转发动态 4 > 带图 2 > 纯文字 1。
///
/// 「带图」看的是**有没有给 `pics`**，空列表也算（基线 `pics != null`）。
#[must_use]
pub fn scene(repost_rid: bool, repost_dyn: bool, has_pics: bool) -> i32 {
    if repost_rid {
        5
    } else if repost_dyn {
        4
    } else if has_pics {
        2
    } else {
        1
    }
}

/// `upload_id`：`{mid}_{Unix 秒}_{1000..=9999 的随机数}`。转发稿件时 mid 位
/// 写 0（基线 `rid != null ? 0 : mid`）。`nonce` 由调用方给，保持纯函数。
#[must_use]
pub fn upload_id(mid: i64, repost_rid: bool, now_secs: i64, nonce: u32) -> String {
    let mid = if repost_rid { 0 } else { mid };
    format!("{mid}_{now_secs}_{}", upload_nonce(nonce))
}

/// 把任意 `u32` 折进基线 `Random.nextInt(9000) + 1000` 的值域。
#[must_use]
pub fn upload_nonce(seed: u32) -> u32 {
    1000 + seed % 9000
}

/// 发布页上传好的一张图（或编辑时原有的网络图）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PubPic {
    pub img_width: Option<i64>,
    pub img_height: Option<i64>,
    /// 原样回传上传接口给的值（可能是小数），不取整。
    pub img_size: Option<f64>,
    pub img_src: Option<String>,
}

/// 一次发布 / 编辑的内容。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DynDraft {
    pub contents: Vec<ContentNode>,
    /// 空串等同于不给（基线 `title.isNotEmpty`）。
    pub title: Option<String>,
    pub pics: Option<Vec<PubPic>>,
    pub option: PublishOption,
    pub topic: Option<(i64, String)>,
    /// 附加的预约 id。
    pub attach_reserve_id: Option<i64>,
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use serde_json::json;

    fn item(kind: EditKind, text: &str, raw: &str, id: Option<&str>) -> EditItem {
        EditItem {
            kind,
            text: text.to_owned(),
            raw_text: raw.to_owned(),
            id: id.map(str::to_owned),
        }
    }

    #[test]
    fn rich_nodes_match_baseline_types_and_spacers() {
        let nodes = rich_nodes(&[
            item(EditKind::Text, "你好 ", "你好 ", None),
            item(EditKind::At, "@张三 ", "张三", Some("42")),
            item(EditKind::Emoji, "[doge]", "[doge]", None),
            item(EditKind::Vote, "投票", "选哪个", Some("7")),
        ]);
        assert_eq!(
            serde_json::to_value(&nodes).unwrap(),
            json!([
                {"raw_text": "你好 ", "type": 1, "biz_id": ""},
                {"raw_text": "@张三", "type": 2, "biz_id": "42"},
                {"raw_text": " ", "type": 1, "biz_id": ""},
                {"raw_text": "[doge]", "type": 9, "biz_id": ""},
                {"raw_text": "选哪个", "type": 4, "biz_id": "7"},
                {"raw_text": " ", "type": 1, "biz_id": ""},
            ])
        );
    }

    fn source() -> RepostSource {
        RepostSource {
            author_name: "李四".to_owned(),
            author_mid: 99,
            nodes: vec![
                RepostSourceNode {
                    node_type: "RICH_TEXT_NODE_TYPE_TEXT".to_owned(),
                    orig_text: "原文".to_owned(),
                    rid: None,
                },
                RepostSourceNode {
                    node_type: "RICH_TEXT_NODE_TYPE_EMOJI".to_owned(),
                    orig_text: "[笑]".to_owned(),
                    rid: None,
                },
                RepostSourceNode {
                    node_type: "RICH_TEXT_NODE_TYPE_AT".to_owned(),
                    orig_text: "@王五".to_owned(),
                    rid: Some("5".to_owned()),
                },
                RepostSourceNode {
                    node_type: "RICH_TEXT_NODE_TYPE_TOPIC".to_owned(),
                    orig_text: "#话题#".to_owned(),
                    rid: Some("8".to_owned()),
                },
            ],
        }
    }

    #[test]
    fn repost_nodes_prefix_author_and_keep_emoji_and_at() {
        assert_eq!(
            serde_json::to_value(repost_nodes(&source())).unwrap(),
            json!([
                {"raw_text": "//", "type": 1, "biz_id": ""},
                {"raw_text": "@李四", "type": 2, "biz_id": "99"},
                {"raw_text": ":", "type": 1, "biz_id": ""},
                {"raw_text": "原文", "type": 1, "biz_id": ""},
                {"raw_text": "[笑]", "type": 9, "biz_id": ""},
                {"raw_text": "@王五", "type": 2, "biz_id": "5"},
                {"raw_text": "#话题#", "type": 1, "biz_id": ""},
            ])
        );
    }

    #[test]
    fn publish_contents_falls_back_to_plain_text_and_appends_repost() {
        let plain = publish_contents("", &[], None);
        assert_eq!(plain, vec![ContentNode::text("")]);

        let with_repost = publish_contents("", &[], Some(&source()));
        assert_eq!(with_repost.len(), 1 + 7);
        assert_eq!(with_repost[0], ContentNode::text(""));
        assert_eq!(with_repost[1].raw_text, "//");

        let rich = publish_contents(
            "忽略",
            &[item(EditKind::Text, "嗨", "嗨", None)],
            Some(&source()),
        );
        assert_eq!(rich[0], ContentNode::text("嗨"));
        assert_eq!(rich.len(), 1 + 7);
    }

    #[test]
    fn scene_priority() {
        assert_eq!(scene(true, true, true), 5);
        assert_eq!(scene(false, true, true), 4);
        assert_eq!(scene(false, false, true), 2);
        assert_eq!(scene(false, false, false), 1);
    }

    #[test]
    fn upload_id_shape() {
        assert_eq!(
            upload_id(123, false, 1_700_000_000, 0),
            "123_1700000000_1000"
        );
        assert_eq!(
            upload_id(123, true, 1_700_000_000, 8999),
            "0_1700000000_9999"
        );
        assert_eq!(upload_nonce(9000), 1000);
        for seed in [0, 1, 8999, 9000, u32::MAX] {
            assert!((1000..=9999).contains(&upload_nonce(seed)));
        }
    }
}
