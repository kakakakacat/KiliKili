//! 动态的三张「列表」：转发列表、话题 feed、@ 提及搜索（#488）。
//!
//! 对应基线：
//!
//! - 转发列表：`lib/grpc/dyn.dart` 的 `DynGrpc.repostList`（App gRPC
//!   `RepostList`），条目怎么画在 `lib/pages/common/dyn/repost_list/widgets/item.dart`；
//! - 话题 feed / 折叠：`lib/http/dynamics.dart` 的 `topicFeed` / `topicFold`，
//!   排序与到底判定在 `lib/pages/dynamics_topic/controller.dart`；
//! - @ 提及搜索：`lib/http/dynamics.dart` 的 `dynMention`。
//!
//! 这里只放模型与「两端必须一致」的决定；请求与解析在
//! `bili_api::dyn_list`。

use serde::Serialize;

use crate::dyn_card::DynCard;
use crate::dynamic::DynamicAuthor;

// ======================================== 转发列表

/// 转发条目正文里的一段。
///
/// 基线把「摘要（opus 富文本）优先、否则用旧版描述」与每种节点怎么画
/// 都写在 widget 里；这里把**分类**做完，宿主只管按 [`Self::kind`] 画。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RepostNodeKind {
    /// 纯文字。
    #[default]
    Text,
    /// 表情：`url` 是图，`text` 是表情的原文（如 `[doge]`），
    /// `emote_scale` 是边长倍数（基线 × 20 逻辑像素）。
    Emote,
    /// 可点的链接：`url` 交给宿主的路由（基线
    /// `PiliScheme.routePushFromUrl`），`icon` 决定前面画什么图标。
    Link,
    /// 投票：`text` 是投票标题（宿主自己加「投票：」前缀），`vote_id` 打开投票弹窗。
    Vote,
    /// 转发带的图：画在新的一行（宿主负责换行）。
    Pics,
}

/// 链接前面的小图标。只有这两种在基线里有图标。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RepostLinkIcon {
    #[default]
    None,
    /// 网页链接（`LinkNodeType.URL`）。
    Url,
    /// 番剧（`OGV_SS` / `OGV_EP`）。
    Play,
}

/// 转发图。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RepostPic {
    pub src: String,
    pub width: i64,
    pub height: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RepostNode {
    pub kind: RepostNodeKind,
    pub text: String,
    pub url: String,
    pub icon: RepostLinkIcon,
    /// 表情边长倍数。基线：有 `emoji_size` 就用它（哪怕是 0），没有就是 1。
    pub emote_scale: f64,
    /// 投票 id。基线 `int.tryParse(bizId) ?? -1`。
    pub vote_id: i64,
    pub pics: Vec<RepostPic>,
}

impl RepostNode {
    #[must_use]
    pub fn text(text: String) -> Self {
        Self {
            kind: RepostNodeKind::Text,
            text,
            url: String::new(),
            icon: RepostLinkIcon::None,
            emote_scale: 1.0,
            vote_id: 0,
            pics: Vec::new(),
        }
    }
}

/// 一条转发。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RepostItem {
    /// 点开去的动态 id（`extend.dyn_id_str`）。
    pub dyn_id_str: String,
    /// 没有 `module_author` 的条目基线画成空（`SizedBox.shrink`），但仍占
    /// 列表的一个位置（「滚到最后一条就翻页」按位置判），所以不在这里滤掉。
    pub author: Option<DynamicAuthor>,
    pub ptime_label_text: String,
    /// 正文。摘要与描述都没有时为空。
    pub nodes: Vec<RepostNode>,
}

/// 转发列表一页。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RepostListPage {
    pub items: Vec<RepostItem>,
    /// 下一页游标，原样传回。
    pub offset: String,
    pub has_more: bool,
    pub total_count: i64,
}

// ======================================== 话题 feed

/// 话题页的一个排序项。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TopicSortOption {
    pub sort_by: i32,
    pub name: String,
}

/// 「查看折叠内容」那张卡。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TopicFoldCard {
    pub count: Option<i64>,
    pub desc: String,
}

/// 话题 feed 的一张卡。基线按「动态卡 → 折叠卡 → 显示 `topic_type`」
/// 的顺序判，所以三者都留着。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TopicCard {
    /// 动态卡，解析口径与关注动态流相同（`dyn_card`）。话题 feed 不过滤
    /// （基线不过滤），也不判折叠。
    pub dynamic: Option<DynCard>,
    pub fold: Option<TopicFoldCard>,
    pub topic_type: Option<String>,
}

/// 话题 feed（或折叠内容）一页。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TopicFeedPage {
    pub cards: Vec<TopicCard>,
    pub offset: Option<String>,
    /// 到底了。基线只在 `has_more == false` 时判到底，缺字段不算。
    pub is_end: bool,
    /// 排序项；响应没给排序配置时为空（界面不画排序条）。
    pub sort_options: Vec<TopicSortOption>,
    /// 下一次请求用的排序。基线每页都拿 `show_sort_by` 覆盖当前排序，
    /// 缺了就回到 0——照抄，不「顺手」保留上一次的选择。
    pub sort_by: i32,
}

impl TopicFeedPage {
    /// `has_more` → 到底判定。
    #[must_use]
    pub fn is_end(has_more: Option<bool>) -> bool {
        has_more == Some(false)
    }

    /// `show_sort_by` → 下一次请求的排序。
    #[must_use]
    pub fn next_sort_by(show_sort_by: Option<i32>) -> i32 {
        show_sort_by.unwrap_or(0)
    }
}

/// 认话题链接（基线 `PiliScheme` 的两支）：
///
/// - `bilibili://m.bilibili.com/topic-detail?topic_id=…`（`bilibili_m` 那支只看
///   有没有 `topic_id`）；
/// - `*.bilibili.com` 下第一段路径（`mobile` / `h5` / `v` 开头时取第二段）是
///   `topic` 或 `topic-detail` 且带 `topic_id`，如
///   `https://m.bilibili.com/topic-detail?topic_id=1`、
///   `https://www.bilibili.com/v/topic/detail?topic_id=1`。
///
/// 返回 `topic_id` 原文（基线原样当字符串传给话题页）；其余链接给 `None`。
#[must_use]
pub fn topic_link(url: &str) -> Option<String> {
    let url = url.trim();
    let (rest, scheme) = if let Some(r) = url.strip_prefix("bilibili://") {
        (r, true)
    } else {
        let r = url
            .strip_prefix("https://")
            .or_else(|| url.strip_prefix("http://"))
            .or_else(|| url.strip_prefix("//"))?;
        (r, false)
    };
    let (before_hash, _) = rest.split_once('#').unwrap_or((rest, ""));
    let (head, query) = before_hash.split_once('?').unwrap_or((before_hash, ""));
    let (host, path) = head.split_once('/').unwrap_or((head, ""));
    let host = host.to_ascii_lowercase();
    if scheme {
        if host != "m.bilibili.com" {
            return None;
        }
    } else {
        if !(host == "bilibili.com" || host.ends_with(".bilibili.com")) {
            return None;
        }
        let mut segs = path.split('/').filter(|s| !s.is_empty());
        let first = segs.next()?;
        let area = if matches!(first, "mobile" | "h5" | "v") {
            segs.next()?
        } else {
            first
        };
        if !matches!(area, "topic" | "topic-detail") {
            return None;
        }
    }
    query
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .find(|(k, _)| *k == "topic_id")
        .map(|(_, v)| v.to_owned())
        .filter(|v| !v.is_empty())
}

// ======================================== @ 提及搜索

/// 可 @ 的一个人。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MentionUser {
    pub uid: String,
    pub name: String,
    pub face: String,
    pub fans: Option<i64>,
}

/// 一组（「最近 @ 过」「我的关注」「其他」之类，组名由服务端给）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MentionGroup {
    pub name: String,
    /// 空组照样保留：基线把空组画成空（不画组名），而「整页为空」的判定
    /// 看的是组数，不是人数。
    pub users: Vec<MentionUser>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn end_only_when_has_more_is_false() {
        assert!(TopicFeedPage::is_end(Some(false)));
        assert!(!TopicFeedPage::is_end(Some(true)));
        assert!(!TopicFeedPage::is_end(None));
    }

    #[test]
    fn sort_falls_back_to_zero() {
        assert_eq!(TopicFeedPage::next_sort_by(Some(2)), 2);
        assert_eq!(TopicFeedPage::next_sort_by(None), 0);
    }

    #[test]
    fn topic_links() {
        let id = topic_link;
        assert_eq!(
            id("https://m.bilibili.com/topic-detail?topic_id=1028161&frommodule=H5").as_deref(),
            Some("1028161")
        );
        assert_eq!(
            id("https://www.bilibili.com/v/topic/detail?topic_id=42").as_deref(),
            Some("42")
        );
        assert_eq!(
            id("bilibili://m.bilibili.com/topic-detail?topic_id=7&h5awaken=x").as_deref(),
            Some("7")
        );
        assert_eq!(
            id("//m.bilibili.com/topic-detail?topic_id=9").as_deref(),
            Some("9")
        );
        assert_eq!(id("https://m.bilibili.com/topic-detail"), None);
        assert_eq!(id("https://www.bilibili.com/video/BV1?topic_id=1"), None);
        assert_eq!(id("https://example.com/topic-detail?topic_id=1"), None);
        assert_eq!(id("bilibili://space/1?topic_id=1"), None);
    }
}
