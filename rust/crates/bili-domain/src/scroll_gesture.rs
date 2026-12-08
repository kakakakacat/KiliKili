//! 列表滚动手势的平台规则（#724），供任何宿主共用。
//!
//! 基线是 Flutter 0.1.0 打在框架上的补丁 24（`lib/scripts/scroll_view.patch`，
//! `ScrollableState._isDyAllowed`）：竖向列表在视口底边 30 px 内按下的手指不
//! 启动拖动，给 Android / iOS 的全面屏手势（上滑回桌面、切应用）让路。补丁对
//! 所有平台生效，但 Flutter 桌面上鼠标本来就拖不动列表，实际只影响触屏，所以
//! 这里按触屏 / 非触屏分档。
//!
//! 宿主拿到这个高度后，再与平台报告的底部手势区 inset 取大者，从屏幕底边量起
//! （#724 的范围）；那一步只是坐标换算，留在宿主。

/// 屏幕底边不启动竖向拖动的高度（逻辑像素），基线 `_isDyAllowed` 的 30。
pub const BOTTOM_EDGE_GUARD: f64 = 30.0;

/// 竖向列表底边让给系统手势的高度（逻辑像素）。`touch` 是手机 / 触屏档；
/// 非触屏为 0（鼠标与滚轮不会和系统手势冲突）。
#[must_use]
pub fn bottom_edge_guard(touch: bool) -> f64 {
    if touch { BOTTOM_EDGE_GUARD } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touch_yields_baseline_30() {
        assert!((bottom_edge_guard(true) - 30.0).abs() < f64::EPSILON);
    }

    #[test]
    fn desktop_does_not_yield() {
        assert!(bottom_edge_guard(false).abs() < f64::EPSILON);
    }
}
