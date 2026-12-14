//! 详情页横条（分 P 选集、合集）每一项的封面（#894）。
//!
//! 「用哪张图、缺了退到哪张、滑到哪里该补哪几项」是宿主无关的决定，换宿主
//! 不该重写（AGENTS.md §2）。返回的地址都已按 [`image_url::thumbnail`] 缩过。

use std::ops::Range;

use crate::image_url;

/// 按顺序排好的候选地址：空串跳过、重复去掉，各自缩成缩略图。宿主先取第
/// 一张，取不到（失败）再依次退下去。
fn candidates<'a>(sources: impl IntoIterator<Item = Option<&'a str>>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for src in sources.into_iter().flatten() {
        let src = src.trim();
        if src.is_empty() {
            continue;
        }
        let url = image_url::thumbnail(src, image_url::DEFAULT_QUALITY);
        if !out.contains(&url) {
            out.push(url);
        }
    }
    out
}

/// 分 P 的封面候选：该 P 的首帧（详情接口 `pages[].first_frame`），缺失或
/// 取不到时退到稿件封面。
#[must_use]
pub fn part_candidates(first_frame: Option<&str>, archive_pic: Option<&str>) -> Vec<String> {
    candidates([first_frame, archive_pic])
}

/// 合集一集的封面候选：该集稿件自己的封面（`arc.pic`），再退到该集首帧
/// （`page.first_frame`），最后退到合集封面。不退到当前稿件的封面——那是
/// 另一集的图，放在这一集上会误导。
#[must_use]
pub fn episode_candidates(
    arc_pic: Option<&str>,
    first_frame: Option<&str>,
    season_cover: Option<&str>,
) -> Vec<String> {
    candidates([arc_pic, first_frame, season_cover])
}

/// 可见区左右各至少多取几项（滑动时提前补上，避免露出占位底色）。
const MIN_MARGIN: usize = 6;

/// 横条上可见第 `first`～`last` 项（含两端，可能越界或为负）时该取封面的
/// 行：可见区再往两边各扩一屏（至少 [`MIN_MARGIN`] 项），截在 `0..len` 内。
/// 只按可见区取，长合集不会一次下完整个列表。
#[must_use]
pub fn rows_to_load(len: usize, first: i64, last: i64) -> Range<usize> {
    if len == 0 {
        return 0..0;
    }
    let (first, last) = if first <= last {
        (first, last)
    } else {
        (last, first)
    };
    let span = usize::try_from(last - first + 1).unwrap_or(1);
    let margin = i64::try_from(span.max(MIN_MARGIN)).unwrap_or(i64::MAX);
    let clamp = |v: i64| usize::try_from(v.max(0)).unwrap_or(0).min(len);
    let start = clamp(first.saturating_sub(margin));
    let end = clamp(last.saturating_add(margin).saturating_add(1));
    if start >= end {
        // 整段都在列表外（宽度还没定、数据刚换）：退到最靠近的那头。
        let edge = if first < 0 { 0 } else { len - 1 };
        return edge..edge + 1;
    }
    start..end
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn part_prefers_first_frame_then_archive() {
        let c = part_candidates(Some("http://i0/f.jpg"), Some("http://i0/p.jpg"));
        assert_eq!(c.len(), 2);
        assert!(c[0].starts_with("https://i0/f.jpg@"));
        assert!(c[1].starts_with("https://i0/p.jpg@"));
    }

    #[test]
    fn empty_and_duplicate_sources_are_skipped() {
        assert_eq!(
            part_candidates(Some(""), Some("http://i0/p.jpg")),
            part_candidates(None, Some("http://i0/p.jpg"))
        );
        assert_eq!(
            part_candidates(Some("http://i0/p.jpg"), Some("http://i0/p.jpg")).len(),
            1
        );
        assert!(part_candidates(None, Some("  ")).is_empty());
    }

    #[test]
    fn episode_order() {
        let c = episode_candidates(Some("http://a"), Some("http://f"), Some("http://s"));
        assert!(c[0].starts_with("https://a"));
        assert!(c[1].starts_with("https://f"));
        assert!(c[2].starts_with("https://s"));
        let c = episode_candidates(None, None, Some("http://s"));
        assert_eq!(c.len(), 1);
    }

    #[test]
    fn window_expands_by_screen_and_clamps() {
        // 可见 3 项，往两边各扩 6（下限）。
        assert_eq!(rows_to_load(100, 50, 52), 44..59);
        // 可见 10 项，各扩 10。
        assert_eq!(rows_to_load(100, 40, 49), 30..60);
        assert_eq!(rows_to_load(100, 0, 2), 0..9);
        assert_eq!(rows_to_load(100, 97, 99), 91..100);
        assert_eq!(rows_to_load(5, 0, 2), 0..5);
    }

    #[test]
    fn window_out_of_range_or_empty() {
        assert_eq!(rows_to_load(0, 0, 3), 0..0);
        assert_eq!(rows_to_load(10, -30, -20), 0..1);
        assert_eq!(rows_to_load(10, 40, 50), 9..10);
        // 两端颠倒时照样按区间算。
        assert_eq!(rows_to_load(100, 52, 50), 44..59);
    }
}
