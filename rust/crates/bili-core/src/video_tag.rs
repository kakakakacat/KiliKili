//! 视频简介下方的标签行（#655）：标签上写什么、点了去哪。
//!
//! 对应基线 `v0.1.0:lib/pages/video/introduction/ugc/view.dart` 的 `_buildTags`：
//!
//! - `bgm`：标签名里的第一个「发现」换成「♫ BGM：」，点了进音乐详情；
//! - `topic`：前面加 `#`，点了进话题页；
//! - 其余：原样，点了按标签名搜索。
//!
//! 没有名字的标签不画（基线 `tagName!` 会抛错）；`bgm` 缺 `music_id`、`topic`
//! 缺 `tag_id` 时照样画，只是点了没反应（基线同样是 `!`，这里不让它崩）。

use bili_domain::user::VideoTag;

/// 点标签干什么。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TagTap {
    /// 音乐（BGM）详情，带 `music_id`。
    Music(String),
    /// 话题页，带话题 id。
    Topic(i64),
    /// 按这个词搜索。
    Search(String),
}

/// 一枚标签。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagChip {
    pub label: String,
    /// `None`：点了没反应。
    pub tap: Option<TagTap>,
}

/// 排出一枚标签；没有名字时为 `None`。
#[must_use]
pub fn chip(tag: &VideoTag) -> Option<TagChip> {
    let name = tag.tag_name.as_deref()?;
    Some(match tag.tag_type.as_deref() {
        Some("bgm") => TagChip {
            label: name.replacen("发现", "♫ BGM：", 1),
            tap: tag
                .music_id
                .clone()
                .filter(|m| !m.is_empty())
                .map(TagTap::Music),
        },
        Some("topic") => TagChip {
            label: format!("#{name}"),
            tap: tag.tag_id.map(TagTap::Topic),
        },
        _ => TagChip {
            label: name.to_owned(),
            tap: Some(TagTap::Search(name.to_owned())),
        },
    })
}

/// 整行标签，顺序同接口。
#[must_use]
pub fn chips(tags: &[VideoTag]) -> Vec<TagChip> {
    tags.iter().filter_map(chip).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(kind: &str, name: Option<&str>, id: Option<i64>, music: Option<&str>) -> VideoTag {
        VideoTag {
            tag_id: id,
            tag_name: name.map(str::to_owned),
            tag_type: Some(kind.to_owned()),
            music_id: music.map(str::to_owned),
        }
    }

    #[test]
    fn bgm_topic_and_plain_tags() {
        let list = chips(&[
            tag("bgm", Some("发现《某曲》"), None, Some("MA1")),
            tag("topic", Some("话题"), Some(7), None),
            tag("old_channel", Some("鬼畜"), Some(3), None),
            tag("old_channel", None, Some(4), None),
        ]);
        assert_eq!(list.len(), 3, "没名字的不画");
        assert_eq!(list[0].label, "♫ BGM：《某曲》");
        assert_eq!(list[0].tap, Some(TagTap::Music("MA1".to_owned())));
        assert_eq!(list[1].label, "#话题");
        assert_eq!(list[1].tap, Some(TagTap::Topic(7)));
        assert_eq!(list[2].tap, Some(TagTap::Search("鬼畜".to_owned())));
    }

    #[test]
    fn only_the_first_discover_is_replaced() {
        let c = chip(&tag("bgm", Some("发现发现"), None, None)).unwrap_or_else(|| unreachable!());
        assert_eq!(c.label, "♫ BGM：发现");
        assert_eq!(c.tap, None, "缺 music_id 点了没反应");
    }
}
