//! 设置搜索（#629，对应基线 `SettingsSearchPage`，
//! v0.1.0:lib/pages/settings_search/view.dart）的匹配规则与搜索范围。
//!
//! 标题、副标题是界面文案，由宿主按当前设置算好传进来（AGENTS.md §2）；这里只
//! 定「搜哪几个分类、按什么顺序、怎么算命中」：
//!
//! - **范围与顺序**（[`SEARCH_CATEGORIES`]）：基线把九个分类的设置项按
//!   「其它、弹幕、评论、动态、隐私、推荐流、音视频、播放器、外观」的顺序拼成
//!   一张表，不含 WebDAV 与关于（它们不是设置项列表）。
//! - **命中**（[`matches`]）：关键词与标题 / 副标题都转小写后做子串包含，标题或
//!   副标题任一命中即可。关键词**不去空白**（基线直接 `toLowerCase`），空关键词
//!   不出结果（基线 `value.isEmpty` 时清空列表）；不做拼音、不做分词。
//! - 没有副标题的项（基线 `PopupModel.effectiveSubtitle` 恒为 `null`）只按标题
//!   匹配，宿主传 `None`。

/// 参与搜索的分类，按结果里的先后排。数字是基线 `SettingType` 的下标：
/// 0 隐私、1 推荐流、2 音视频、3 播放器、4 弹幕、5 评论、6 动态、7 外观、8 其它
/// （9 WebDAV、10 关于不参与）。
pub const SEARCH_CATEGORIES: [usize; 9] = [8, 4, 5, 6, 0, 1, 2, 3, 7];

/// 一项设置是否命中关键词（基线 `onValueChanged` 里的 `where`）。
#[must_use]
pub fn matches(query: &str, title: &str, subtitle: Option<&str>) -> bool {
    if query.is_empty() {
        return false;
    }
    let q = query.to_lowercase();
    title.to_lowercase().contains(&q) || subtitle.is_some_and(|s| s.to_lowercase().contains(&q))
}

/// 在（标题, 副标题）列表里搜，返回命中项的下标，保持原顺序。
#[must_use]
pub fn search<'a, I>(query: &str, items: I) -> Vec<usize>
where
    I: IntoIterator<Item = (&'a str, Option<&'a str>)>,
{
    if query.is_empty() {
        return Vec::new();
    }
    items
        .into_iter()
        .enumerate()
        .filter(|(_, (title, subtitle))| matches(query, title, *subtitle))
        .map(|(i, _)| i)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_follows_baseline_and_skips_webdav_about() {
        assert_eq!(SEARCH_CATEGORIES, [8, 4, 5, 6, 0, 1, 2, 3, 7]);
        assert!(!SEARCH_CATEGORIES.contains(&9));
        assert!(!SEARCH_CATEGORIES.contains(&10));
    }

    #[test]
    fn empty_query_matches_nothing() {
        assert!(!matches("", "弹幕", Some("弹幕")));
        assert!(search("", [("弹幕", None)]).is_empty());
    }

    #[test]
    fn case_insensitive_substring() {
        assert!(matches("cdn", "CDN 设置", None));
        assert!(matches("Ssl", "允许不安全的 SSL 证书", None));
        assert!(matches("弹幕", "显示弹幕", None));
        assert!(!matches("弹幕", "字幕", None));
    }

    #[test]
    fn subtitle_counts_only_when_present() {
        assert!(matches(
            "单列",
            "动态页启用瀑布流",
            Some("关闭会显示为单列")
        ));
        assert!(!matches("单列", "动态页启用瀑布流", None));
    }

    #[test]
    fn whitespace_is_not_trimmed() {
        // 基线不 trim：带空格的关键词按原样包含。
        assert!(matches(" ", "CDN 设置", None));
        assert!(!matches(" cdn", "CDN设置", None));
    }

    #[test]
    fn search_keeps_order() {
        let items = [
            ("显示弹幕", None),
            ("字幕", Some("弹幕字幕")),
            ("画质", None),
            ("弹幕行高", None),
        ];
        assert_eq!(search("弹幕", items), [0, 1, 3]);
    }
}
