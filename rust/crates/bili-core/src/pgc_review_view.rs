//! 番剧点评页的展示与交互规则（#658）。
//!
//! 对应基线 `v0.1.0:lib/pages/pgc_review/*`（`PgcReviewController`、
//! `PgcReviewChildPage`、`PgcReviewPostPanel`）与
//! `v0.1.0:lib/models/common/pgc_review_type.dart`。那几处混着宿主换掉也得照做的
//! 规则，收在这里：
//!
//! - 两个标签的顺序（长评在前）、排序的取值与切换；
//! - 「N条点评」什么时候显示（长评按最新排时接口给的总数不可信，基线置空）；
//! - 什么时候算翻到底；
//! - 点赞 / 点踩成功之后本地计数怎么改（服务端不回传新状态）；
//! - 长按菜单有哪几项、谁能编辑 / 删除；
//! - 写短评面板：星星按横向位置换算成几颗、每档的名字、发给接口的分值
//!   （0–10，界面 0–5）、正文上限与能不能发；
//! - 举报、写长评两个网页地址。
//!
//! 取数与写操作本身在 `bili_api::pgc`（`fetch_reviews` / `review_*_request`），
//! 宿主只负责摆和调。

use bili_domain::pgc::{PgcReviewAuthor, PgcReviewStat};

use crate::display_format;

/// 点评种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReviewKind {
    /// 长评：点开进专栏，只能看赞数，不能点赞点踩、没有长按菜单。
    Long,
    /// 短评：可点赞 / 点踩，长按（桌面右键）出菜单。
    Short,
}

/// 标签栏从左到右的顺序（基线 `PgcReviewType.values`：长评在前）。
pub const TABS: [ReviewKind; 2] = [ReviewKind::Long, ReviewKind::Short];

impl ReviewKind {
    /// 标签上的字。
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Long => "长评",
            Self::Short => "短评",
        }
    }

    /// `bili_api::pgc::fetch_reviews` 的 `long` 参数。
    #[must_use]
    pub const fn is_long(self) -> bool {
        matches!(self, Self::Long)
    }
}

/// 排序（基线 `PgcReviewSortType`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ReviewSort {
    /// 默认（`sort=0`）。
    #[default]
    Default,
    /// 最新（`sort=1`）。
    Latest,
}

impl ReviewSort {
    /// 请求里的 `sort`。
    #[must_use]
    pub const fn value(self) -> i64 {
        match self {
            Self::Default => 0,
            Self::Latest => 1,
        }
    }

    /// 排序按钮上的字。
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Default => "默认",
            Self::Latest => "最新",
        }
    }

    /// 点一下排序按钮：两档来回切（基线 `queryBySort`）。
    #[must_use]
    pub const fn toggled(self) -> Self {
        match self {
            Self::Default => Self::Latest,
            Self::Latest => Self::Default,
        }
    }
}

/// 表头要显示的总数（基线 `getDataList`）：长评按「最新」排时接口给的总数
/// 不对应这个列表，基线置空、表头不写、也不拿它判到底。
#[must_use]
pub fn shown_count(kind: ReviewKind, sort: ReviewSort, count: Option<i64>) -> Option<i64> {
    if kind == ReviewKind::Long && sort == ReviewSort::Latest {
        None
    } else {
        count
    }
}

/// 表头左边的字：「1.2万条点评」；没有总数时空串（不画）。
#[must_use]
pub fn count_label(count: Option<i64>) -> String {
    count.map_or_else(String::new, |n| {
        format!("{}条点评", display_format::count(n))
    })
}

/// 取回一页之后是不是到底了。
///
/// - 这一页为空：到底（基线 `CommonListController` 的 `endIfNullOrEmpty`）；
/// - 有总数且已攒够：到底（基线 `checkIsEnd`）；
/// - 没有下一页游标：到底。**基线没有这一条**——游标为空时它下一次不带
///   `cursor`，等于从第一页重取一遍、把同样的条目再追加一次。这里按
///   `PgcReviewPage::next` 的文档（「为空表示没有下一页」）停下。
#[must_use]
pub fn is_end(page_len: usize, total_len: usize, count: Option<i64>, next: Option<&str>) -> bool {
    if page_len == 0 || next.is_none_or(str::is_empty) {
        return true;
    }
    count.is_some_and(|c| i64::try_from(total_len).is_ok_and(|n| n >= c))
}

/// 星星点亮几颗（0–5）。`score` 已经是折半后的值（`PgcReviewItem::score`）。
#[must_use]
pub fn stars(score: i64) -> i64 {
    score.clamp(0, 5)
}

/// 当前用户点过赞没有。
#[must_use]
pub fn liked(stat: Option<&PgcReviewStat>) -> bool {
    stat.and_then(|s| s.liked) == Some(1)
}

/// 当前用户点过踩没有。
#[must_use]
pub fn disliked(stat: Option<&PgcReviewStat>) -> bool {
    stat.and_then(|s| s.disliked) == Some(1)
}

/// 赞数的字（缺失按 0，基线 `numFormat(stat?.likes ?? 0)`）。
#[must_use]
pub fn likes_label(stat: Option<&PgcReviewStat>) -> String {
    display_format::count(stat.and_then(|s| s.likes).unwrap_or(0))
}

/// 点赞接口成功之后的本地状态（基线 `onLike`）。
///
/// 接口不回传新状态，所以按点之前的样子推：原来赞过就是取消赞（赞数减一，
/// 踩保持），否则是点赞（赞数加一，同时取消踩）。
#[must_use]
pub fn after_like(stat: Option<&PgcReviewStat>) -> PgcReviewStat {
    let was_liked = liked(stat);
    let likes = stat.and_then(|s| s.likes).unwrap_or(0);
    PgcReviewStat {
        liked: Some(if was_liked { 0 } else { 1 }),
        likes: Some(if was_liked { likes - 1 } else { likes + 1 }),
        disliked: if was_liked {
            stat.and_then(|s| s.disliked)
        } else {
            Some(0)
        },
    }
}

/// 点踩接口成功之后的本地状态（基线 `onDislike`）。
///
/// 原来踩过就是取消踩（赞保持）；否则是点踩，同时取消赞、原来赞过的话赞数
/// 减一。赞数缺失时保持缺失（基线 `likes != null` 才减）。
#[must_use]
pub fn after_dislike(stat: Option<&PgcReviewStat>) -> PgcReviewStat {
    let was_disliked = disliked(stat);
    let was_liked = liked(stat);
    let likes = stat.and_then(|s| s.likes);
    PgcReviewStat {
        disliked: Some(if was_disliked { 0 } else { 1 }),
        liked: if was_disliked {
            stat.and_then(|s| s.liked)
        } else {
            Some(0)
        },
        likes: if !was_disliked && was_liked {
            likes.map(|n| n - 1)
        } else {
            likes
        },
    }
}

/// 昵称用大会员色（基线 `vipStatus > 0 && vipType == 2`，即年度大会员）。
#[must_use]
pub fn vip_name(author: &PgcReviewAuthor) -> bool {
    author.vip_status > 0 && author.vip_type == Some(2)
}

/// 长按菜单的一项。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuItem {
    /// 编辑自己的短评（打开写短评面板，带原来的评分与正文）。
    Edit,
    /// 删除自己的短评（先确认）。
    Delete,
    /// 举报（网页，见 [`report_url`]）。
    Report,
}

/// 一条点评的长按菜单（基线 `showMore`）：只有短评有；作者是当前主账号时
/// 先给「编辑」「删除」，最后一律「举报」。
///
/// `me` 是当前主账号的 mid，未登录为 `None`（基线未登录时 `Accounts.main.mid`
/// 是 0，与任何作者都不相等，效果一样）。
#[must_use]
pub fn menu(kind: ReviewKind, author_mid: Option<i64>, me: Option<i64>) -> Vec<MenuItem> {
    if kind == ReviewKind::Long {
        return Vec::new();
    }
    let own = me.is_some_and(|m| m != 0 && author_mid == Some(m));
    let mut items = Vec::with_capacity(3);
    if own {
        items.push(MenuItem::Edit);
        items.push(MenuItem::Delete);
    }
    items.push(MenuItem::Report);
    items
}

/// 举报一条短评的网页（基线 `/webview` 的那个地址）。
#[must_use]
pub fn report_url(review_id: i64, media_id: i64) -> String {
    format!(
        "https://www.bilibili.com/appeal/?reviewId={review_id}&type=shortComment&mediaId={media_id}"
    )
}

/// 写长评的网页（基线 `member.bilibili.com/article-text/mobile`，`theme`
/// 跟着深浅色走）。
#[must_use]
pub fn long_review_url(media_id: i64, dark: bool) -> String {
    format!(
        "https://member.bilibili.com/article-text/mobile?theme={}&media_id={media_id}",
        u8::from(dark)
    )
}

/// 写短评面板一颗星的宽度（基线 50 号图标，`dx ~/ 50`）。
pub const STAR_WIDTH: f64 = 50.0;

/// 写短评面板：按在星星一排里的横向位置换算成几颗（1–5，基线
/// `(dx ~/ 50).clamp(0, 4) + 1`）。`star_width` 是宿主实际画的一颗星宽。
#[must_use]
pub fn score_at(dx: f64, star_width: f64) -> i64 {
    if !dx.is_finite() || star_width <= 0.0 {
        return 1;
    }
    // 截断后夹到 0..=4：`as` 对越界与负数饱和，再夹一次就不会出 0–4 之外的值。
    #[allow(clippy::cast_possible_truncation)]
    let index = (dx / star_width).floor() as i64;
    index.clamp(0, 4) + 1
}

/// 星星下面那行字（基线 `switch (score)`）；0 是还没评分。
#[must_use]
pub const fn score_label(stars: i64) -> &'static str {
    match stars {
        1 => "很差",
        2 => "较差",
        3 => "还行",
        4 => "很好",
        5 => "佳作",
        _ => "轻触评分",
    }
}

/// 发给接口的分值：界面 1–5 颗星，接口 2–10（基线 `_score.value * 2`）。
#[must_use]
pub const fn post_score(stars: i64) -> i64 {
    stars * 2
}

/// 短评正文上限（基线 `TextField(maxLength: 100)`）。
pub const CONTENT_MAX: usize = 100;

/// 把正文截到上限以内（按字符数；基线的 `maxLength` 按字形簇计，中文与常见
/// 符号两者相同，组合表情会有出入）。
#[must_use]
pub fn clamp_content(text: &str) -> String {
    text.chars().take(CONTENT_MAX).collect()
}

/// 输入框右下角的计数「12/100」。
#[must_use]
pub fn content_counter(text: &str) -> String {
    format!("{}/{CONTENT_MAX}", text.chars().count())
}

/// 「发布 / 编辑」按钮能不能点（基线 `_enablePost`）：编辑一开始就能点；
/// 新写的要先点过星星。
#[must_use]
pub const fn can_post(modify: bool, scored: bool) -> bool {
    modify || scored
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stat(liked: Option<i64>, disliked: Option<i64>, likes: Option<i64>) -> PgcReviewStat {
        PgcReviewStat {
            disliked,
            liked,
            likes,
        }
    }

    #[test]
    fn tabs_put_long_first() {
        assert_eq!(TABS, [ReviewKind::Long, ReviewKind::Short]);
        assert_eq!(TABS.map(ReviewKind::label), ["长评", "短评"]);
        assert!(ReviewKind::Long.is_long());
        assert!(!ReviewKind::Short.is_long());
    }

    #[test]
    fn sort_toggles_between_two_values() {
        assert_eq!(ReviewSort::default(), ReviewSort::Default);
        assert_eq!(ReviewSort::Default.value(), 0);
        assert_eq!(ReviewSort::Latest.value(), 1);
        assert_eq!(ReviewSort::Default.toggled(), ReviewSort::Latest);
        assert_eq!(ReviewSort::Latest.toggled(), ReviewSort::Default);
        assert_eq!(ReviewSort::Latest.label(), "最新");
    }

    #[test]
    fn long_latest_hides_count() {
        let c = Some(5);
        assert_eq!(shown_count(ReviewKind::Long, ReviewSort::Latest, c), None);
        assert_eq!(shown_count(ReviewKind::Long, ReviewSort::Default, c), c);
        assert_eq!(shown_count(ReviewKind::Short, ReviewSort::Latest, c), c);
        assert_eq!(count_label(None), "");
        assert_eq!(count_label(Some(12_345)), "1.2万条点评");
        assert_eq!(count_label(Some(7)), "7条点评");
    }

    #[test]
    fn end_rules() {
        // 空页到底。
        assert!(is_end(0, 20, None, Some("c")));
        // 没有游标到底。
        assert!(is_end(20, 20, None, None));
        assert!(is_end(20, 20, None, Some("")));
        // 攒够总数到底。
        assert!(is_end(20, 40, Some(40), Some("c")));
        assert!(!is_end(20, 39, Some(40), Some("c")));
        // 没有总数、有游标：继续。
        assert!(!is_end(20, 400, None, Some("c")));
    }

    #[test]
    fn stars_are_clamped() {
        assert_eq!(stars(-1), 0);
        assert_eq!(stars(3), 3);
        assert_eq!(stars(9), 5);
    }

    #[test]
    fn like_toggles_and_clears_dislike() {
        // 点赞：赞数加一、取消踩。
        let s = after_like(Some(&stat(Some(0), Some(1), Some(10))));
        assert_eq!(s, stat(Some(1), Some(0), Some(11)));
        // 取消赞：赞数减一、踩保持。
        let s = after_like(Some(&stat(Some(1), None, Some(10))));
        assert_eq!(s, stat(Some(0), None, Some(9)));
        // 没有计数：按 0 起算。
        let s = after_like(None);
        assert_eq!(s, stat(Some(1), Some(0), Some(1)));
        assert_eq!(likes_label(None), "0");
    }

    #[test]
    fn dislike_clears_like_and_takes_back_its_count() {
        // 赞过再点踩：取消赞、赞数减一。
        let s = after_dislike(Some(&stat(Some(1), Some(0), Some(10))));
        assert_eq!(s, stat(Some(0), Some(1), Some(9)));
        // 没赞过点踩：赞数不动。
        let s = after_dislike(Some(&stat(Some(0), Some(0), Some(10))));
        assert_eq!(s, stat(Some(0), Some(1), Some(10)));
        // 取消踩：赞保持。
        let s = after_dislike(Some(&stat(Some(0), Some(1), Some(10))));
        assert_eq!(s, stat(Some(0), Some(0), Some(10)));
        // 赞数缺失保持缺失。
        let s = after_dislike(Some(&stat(Some(1), None, None)));
        assert_eq!(s, stat(Some(0), Some(1), None));
    }

    #[test]
    fn vip_color_only_for_annual() {
        let mut a = PgcReviewAuthor {
            avatar: None,
            level: Some(5),
            mid: Some(1),
            uname: None,
            vip_type: Some(2),
            vip_status: 1,
        };
        assert!(vip_name(&a));
        a.vip_type = Some(1);
        assert!(!vip_name(&a));
        a.vip_type = Some(2);
        a.vip_status = 0;
        assert!(!vip_name(&a));
    }

    #[test]
    fn menu_items() {
        assert!(menu(ReviewKind::Long, Some(1), Some(1)).is_empty());
        assert_eq!(
            menu(ReviewKind::Short, Some(1), Some(1)),
            [MenuItem::Edit, MenuItem::Delete, MenuItem::Report]
        );
        assert_eq!(
            menu(ReviewKind::Short, Some(2), Some(1)),
            [MenuItem::Report]
        );
        assert_eq!(menu(ReviewKind::Short, Some(1), None), [MenuItem::Report]);
        assert_eq!(menu(ReviewKind::Short, None, None), [MenuItem::Report]);
    }

    #[test]
    fn urls() {
        assert_eq!(
            report_url(7, 9),
            "https://www.bilibili.com/appeal/?reviewId=7&type=shortComment&mediaId=9"
        );
        assert_eq!(
            long_review_url(9, true),
            "https://member.bilibili.com/article-text/mobile?theme=1&media_id=9"
        );
        assert!(long_review_url(9, false).contains("theme=0&"));
    }

    #[test]
    fn score_from_position() {
        assert_eq!(score_at(-10.0, STAR_WIDTH), 1);
        assert_eq!(score_at(0.0, STAR_WIDTH), 1);
        assert_eq!(score_at(49.9, STAR_WIDTH), 1);
        assert_eq!(score_at(50.0, STAR_WIDTH), 2);
        assert_eq!(score_at(249.0, STAR_WIDTH), 5);
        assert_eq!(score_at(1000.0, STAR_WIDTH), 5);
        assert_eq!(score_at(f64::NAN, STAR_WIDTH), 1);
        assert_eq!(score_at(10.0, 0.0), 1);
    }

    #[test]
    fn score_labels_and_post_value() {
        assert_eq!(score_label(0), "轻触评分");
        assert_eq!(score_label(1), "很差");
        assert_eq!(score_label(5), "佳作");
        assert_eq!(post_score(4), 8);
    }

    #[test]
    fn content_limit() {
        let long: String = "好".repeat(120);
        assert_eq!(clamp_content(&long).chars().count(), CONTENT_MAX);
        assert_eq!(clamp_content("abc"), "abc");
        assert_eq!(content_counter("好看"), "2/100");
        assert!(can_post(true, false));
        assert!(!can_post(false, false));
        assert!(can_post(false, true));
    }
}
