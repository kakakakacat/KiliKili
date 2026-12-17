//! 详情页横条（分 P 选集、合集）每一项的封面（#894；缺首帧用快照补，#898）。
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

/// 只有一张封面的条目（播放全部的列表项、番剧分集）的候选，给选集面板用
/// （#969）：缩成缩略图，空串为空表。
#[must_use]
pub fn single_candidate(cover: Option<&str>) -> Vec<String> {
    candidates([cover])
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

/// 分 P 缺首帧时要不要拿视频快照补（#898）：首帧缺失或为空才补。
#[must_use]
pub fn part_needs_shot(first_frame: Option<&str>) -> bool {
    first_frame.is_none_or(|f| f.trim().is_empty())
}

/// 雪碧图里裁一格的像素框。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// 从视频快照（`/x/player/videoshot`）第一张雪碧图里裁哪一格当分 P 封面
/// （#898），返回像素框；参数不成立时为 `None`。
///
/// - 只用第一张图，免得为一张封面下好几张雪碧图。
/// - 取全片约 1/10 处那一格（落在第一张图里），避开开头常见的黑场或片头。
/// - 格子尺寸优先用接口给的 `img_x_size` / `img_y_size`，没有就按图宽高
///   平分；裁剪框截在图内。
#[must_use]
pub fn shot_cover_tile(
    image_width: u32,
    image_height: u32,
    cols: i64,
    rows: i64,
    tile_width: f64,
    tile_height: f64,
    total_tiles: usize,
) -> Option<TileRect> {
    let cols = u32::try_from(cols).ok().filter(|c| *c > 0)?;
    let rows = u32::try_from(rows).ok().filter(|r| *r > 0)?;
    if image_width == 0 || image_height == 0 {
        return None;
    }
    let size = |given: f64, whole: u32, parts: u32| -> u32 {
        if given.is_finite() && given >= 1.0 && given <= f64::from(whole) {
            // 已检查在 1..=whole 之间，转换不会截断出界。
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let v = given.round() as u32;
            v.max(1)
        } else {
            (whole / parts).max(1)
        }
    };
    let width = size(tile_width, image_width, cols);
    let height = size(tile_height, image_height, rows);
    // 第一张图里实际放得下的格数（图可能没铺满所有行）。
    let fit_cols = (image_width / width).clamp(1, cols);
    let fit_rows = (image_height / height).clamp(1, rows);
    let per_sheet = fit_cols * fit_rows;
    let want = u32::try_from(total_tiles / 10).unwrap_or(u32::MAX);
    let index = want.min(per_sheet - 1);
    Some(TileRect {
        x: (index % fit_cols) * width,
        y: (index / fit_cols) * height,
        width,
        height,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_candidate_skips_blank() {
        assert!(single_candidate(None).is_empty());
        assert!(single_candidate(Some("  ")).is_empty());
        let one = single_candidate(Some("https://i0.hdslb.com/a.jpg"));
        assert_eq!(one.len(), 1);
        assert_eq!(
            one[0],
            image_url::thumbnail("https://i0.hdslb.com/a.jpg", image_url::DEFAULT_QUALITY)
        );
    }

    #[test]
    fn needs_shot_only_without_first_frame() {
        assert!(part_needs_shot(None));
        assert!(part_needs_shot(Some(" ")));
        assert!(!part_needs_shot(Some("http://f")));
    }

    fn rect(x: u32, y: u32, width: u32, height: u32) -> Option<TileRect> {
        Some(TileRect {
            x,
            y,
            width,
            height,
        })
    }

    #[test]
    fn tile_at_a_tenth_of_the_video() {
        // 10×10 格、每格 160×90；共 100 格时取第 10 格（第 2 行第 1 列）。
        assert_eq!(
            shot_cover_tile(1600, 900, 10, 10, 160.0, 90.0, 100),
            rect(0, 90, 160, 90)
        );
        // 很短的视频取第 0 格。
        assert_eq!(
            shot_cover_tile(1600, 900, 10, 10, 160.0, 90.0, 5),
            rect(0, 0, 160, 90)
        );
    }

    #[test]
    fn tile_stays_in_the_first_sheet() {
        // 共 500 格（5 张图），1/10 处是第 50 格；只铺了 3 行的图截到最后一格。
        assert_eq!(
            shot_cover_tile(1600, 270, 10, 10, 160.0, 90.0, 500),
            rect(1440, 180, 160, 90)
        );
    }

    #[test]
    fn tile_size_falls_back_to_even_split() {
        assert_eq!(
            shot_cover_tile(800, 450, 10, 10, 0.0, f64::NAN, 0),
            rect(0, 0, 80, 45)
        );
        assert!(shot_cover_tile(0, 450, 10, 10, 0.0, 0.0, 0).is_none());
        assert!(shot_cover_tile(800, 450, 0, 10, 0.0, 0.0, 0).is_none());
    }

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
