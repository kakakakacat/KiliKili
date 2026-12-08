//! 移动端播放器进出全屏时把屏幕锁到哪个方向（#448）。
//!
//! 基线 `PlPlayerController.changeOrientation` / `resetScreenRotation`
//! （`v0.1.0:lib/plugin/pl_player/controller.dart`）。「哪种全屏方向设置、竖屏视频、
//! 屏幕长宽比」到「锁竖屏 / 锁横屏 / 不动」的查表是换宿主也不该变的规则，
//! 放在这里（AGENTS.md §2）；宿主只负责把结果交给系统（Android 的
//! `setRequestedOrientation`）。
//!
//! 与基线不同：基线横屏分左右（跟着重力传感器上次报的方向），这里只给
//! 「横屏」，左右交给系统的 `SENSOR_LANDSCAPE` 按重力选。

/// 基线判「宽屏」的长宽比阈值 `kScreenRatio`。
pub const SCREEN_RATIO: f64 = 1.2;

/// 要系统锁定的方向。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Orientation {
    /// 不改当前设置。
    Unchanged,
    /// 只许竖屏（基线 `portraitUpMode`）。
    Portrait,
    /// 只许横屏，左右随重力（基线 `landscapeLeftMode` / `landscapeRightMode`）。
    Landscape,
    /// 四个方向都许（基线 `fullMode`）。
    Any,
}

/// 设置项 `fullScreenMode` 的取值（基线 `FullScreenMode` 的下标）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FullScreenMode {
    /// 按视频方向（默认）。
    Auto,
    /// 不改变当前方向。
    None,
    /// 强制竖屏。
    Vertical,
    /// 强制横屏。
    Horizontal,
    /// 屏幕长宽比 < [`SCREEN_RATIO`] 或竖屏视频时竖屏，否则横屏。
    Ratio,
    /// 忽略系统方向锁定，强制按重力转屏（仅安卓）。
    Gravity,
}

impl FullScreenMode {
    /// 越界的下标按默认 [`FullScreenMode::Auto`] 算。
    pub fn from_index(i: i64) -> Self {
        match i {
            1 => Self::None,
            2 => Self::Vertical,
            3 => Self::Horizontal,
            4 => Self::Ratio,
            5 => Self::Gravity,
            _ => Self::Auto,
        }
    }
}

/// 进全屏时的方向（基线 `changeOrientation`，`orientation == null` 那条路）。
///
/// `screen_ratio` 是屏幕长边比短边（基线 `screenRatio`）。
pub fn enter_fullscreen(
    mode: FullScreenMode,
    vertical_video: bool,
    screen_ratio: f64,
) -> Orientation {
    match mode {
        FullScreenMode::None | FullScreenMode::Gravity => Orientation::Unchanged,
        FullScreenMode::Vertical => Orientation::Portrait,
        FullScreenMode::Auto if vertical_video => Orientation::Portrait,
        FullScreenMode::Ratio if vertical_video || screen_ratio < SCREEN_RATIO => {
            Orientation::Portrait
        }
        FullScreenMode::Auto | FullScreenMode::Ratio | FullScreenMode::Horizontal => {
            Orientation::Landscape
        }
    }
}

/// 退出全屏时的方向（基线 `triggerFullScreen(status: false)`：「不改变当前
/// 方向」时什么也不做，否则 `resetScreenRotation`）。
pub fn exit_fullscreen(mode: FullScreenMode, horizontal_screen: bool) -> Orientation {
    if mode == FullScreenMode::None {
        Orientation::Unchanged
    } else {
        idle(horizontal_screen)
    }
}

/// 不在全屏时的方向（基线 `resetScreenRotation`，启动时也按它设）：开了
/// 「横屏适配」四向都许，否则锁竖屏。
pub fn idle(horizontal_screen: bool) -> Orientation {
    if horizontal_screen {
        Orientation::Any
    } else {
        Orientation::Portrait
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enter_follows_baseline_table() {
        use FullScreenMode as M;
        use Orientation as O;
        let cases = [
            (M::Auto, false, 2.0, O::Landscape),
            (M::Auto, true, 2.0, O::Portrait),
            (M::None, false, 2.0, O::Unchanged),
            (M::Gravity, true, 2.0, O::Unchanged),
            (M::Vertical, false, 2.0, O::Portrait),
            (M::Horizontal, true, 2.0, O::Landscape),
            (M::Ratio, false, 1.1, O::Portrait),
            (M::Ratio, true, 2.0, O::Portrait),
            (M::Ratio, false, 1.2, O::Landscape),
        ];
        for (mode, vertical, ratio, want) in cases {
            assert_eq!(
                enter_fullscreen(mode, vertical, ratio),
                want,
                "{mode:?} {vertical} {ratio}"
            );
        }
    }

    #[test]
    fn exit_keeps_orientation_only_for_none() {
        assert_eq!(
            exit_fullscreen(FullScreenMode::None, false),
            Orientation::Unchanged
        );
        assert_eq!(
            exit_fullscreen(FullScreenMode::Auto, false),
            Orientation::Portrait
        );
        assert_eq!(
            exit_fullscreen(FullScreenMode::Gravity, true),
            Orientation::Any
        );
    }

    #[test]
    fn mode_index_out_of_range_is_auto() {
        assert_eq!(FullScreenMode::from_index(5), FullScreenMode::Gravity);
        assert_eq!(FullScreenMode::from_index(9), FullScreenMode::Auto);
        assert_eq!(FullScreenMode::from_index(-1), FullScreenMode::Auto);
    }
}
