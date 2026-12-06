//! 播放器触屏手势的判定与换算（#401），供任何宿主共用。
//!
//! 宿主只负责收触点、做平台调用（调音量、调亮度、进出全屏）；手势归哪一类、
//! 像素换成多少秒 / 多少音量、何时算「取消进退」，都在这里定。规则取自
//! Flutter 0.1.0 的 `pl_player/view/view.dart`（`_onPanUpdate`、
//! `onDoubleTapDownMobile`、`_isPositionAllowed`），默认值取自 `Pref`。
//!
//! 坐标一律是播放区内的逻辑像素，原点在左上角。

/// 离播放区边缘这么近按下的手指不触发滑动手势（让给系统返回 / 下拉通知）。
/// Flutter `_kOffsetThreshold`。
pub const EDGE_GUARD: f64 = 25.0;

/// 累计位移的平方小于它时还不判定方向（Flutter `distanceSquared < 1`）。
const MIN_DISTANCE_SQUARED: f64 = 1.0;

/// 一个方向的位移要超过另一个方向的这么多倍，才算横滑 / 竖滑。
const DOMINANCE: f64 = 3.0;

/// 中间区域竖滑超过这么多像素，判定为上滑 / 下滑（进出全屏）。
const FULLSCREEN_SWIPE_THRESHOLD: f64 = 2.5;

/// 横滑一整个播放区宽度对应的秒数（`Pref.sliderDuration` 的默认值）。
pub const DEFAULT_SLIDER_DURATION: i64 = 90;

/// 手势的偏好设置。[`GesturePrefs::default`] 与 Flutter 的默认值一致；宿主按
/// 设置页（「播放器设置」#618）存的值用 [`GesturePrefs::from_settings`]。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GesturePrefs {
    /// 双击左 / 右四分之一快退 / 快进，中间暂停（`Pref.enableQuickDouble`）。
    /// 关掉时整块都是暂停 / 继续。
    pub quick_double: bool,
    /// 左右两侧竖滑调亮度 / 音量（`Pref.enableSlideVolumeBrightness`）。
    pub slide_volume_brightness: bool,
    /// 中间竖滑进出全屏（`Pref.enableSlideFS`）。
    pub slide_fullscreen: bool,
    /// 反转进出全屏的方向（`Pref.fullScreenGestureReverse`）：默认上滑进、
    /// 下滑出。
    pub fullscreen_reverse: bool,
    /// 横滑按视频时长的百分比算（`Pref.useRelativeSlide`），否则按秒数。
    pub relative_slide: bool,
    /// 横滑一个播放区宽度对应的秒数（绝对）或时长百分比（相对）
    /// （`Pref.sliderDuration`）。
    pub slider_duration: i64,
}

impl Default for GesturePrefs {
    fn default() -> Self {
        Self {
            quick_double: true,
            slide_volume_brightness: true,
            slide_fullscreen: true,
            fullscreen_reverse: false,
            relative_slide: false,
            slider_duration: DEFAULT_SLIDER_DURATION,
        }
    }
}

impl GesturePrefs {
    /// 按设置项表读（键名同基线 `SettingBoxKey`；`sliderDuration` 的键名是
    /// `sliderOffset`）。
    #[must_use]
    pub fn from_settings(s: &crate::settings::Settings) -> Self {
        Self {
            quick_double: s.bool("enableQuickDouble"),
            slide_volume_brightness: s.bool("enableSlideVolumeBrightness"),
            slide_fullscreen: s.bool("enableSlideFS"),
            fullscreen_reverse: s.bool("fullScreenGestureReverse"),
            relative_slide: s.bool("useRelativeSlide"),
            slider_duration: s.int("sliderOffset"),
        }
    }
}

/// 一次滑动归到哪一类。判定之后整次滑动都按这一类处理。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanKind {
    /// 横滑拖进度，松手 seek。
    Seek,
    /// 左侧竖滑调亮度。
    Brightness,
    /// 中间竖滑进出全屏。
    Fullscreen,
    /// 右侧竖滑调音量。
    Volume,
}

/// 按下的位置能不能开始滑动手势：贴着播放区四边 [`EDGE_GUARD`] 以内的不行。
pub fn start_allowed(x: f64, y: f64, width: f64, height: f64) -> bool {
    x >= EDGE_GUARD && y >= EDGE_GUARD && x <= width - EDGE_GUARD && y <= height - EDGE_GUARD
}

/// 判定触屏滑动的类别。`dx` / `dy` 是从按下点算起的累计位移，`x` 是手指当前
/// 的横坐标。返回 `None` 表示还判不出来（位移太小、方向不明，或那一块的
/// 手势被关掉了），宿主下次移动时再问。
///
/// 竖滑按横坐标三等分：左亮度、中全屏、右音量。`has_brightness` 为假（桌面
/// 没有调屏幕亮度的接口）时左边也调音量，同 Flutter 桌面。
pub fn classify(
    dx: f64,
    dy: f64,
    x: f64,
    width: f64,
    prefs: &GesturePrefs,
    has_brightness: bool,
) -> Option<PanKind> {
    if dx * dx + dy * dy < MIN_DISTANCE_SQUARED {
        return None;
    }
    let (ax, ay) = (dx.abs(), dy.abs());
    if ax > DOMINANCE * ay {
        return Some(PanKind::Seek);
    }
    if ay <= DOMINANCE * ax {
        return None;
    }
    let section = width / 3.0;
    if x < section {
        if !prefs.slide_volume_brightness {
            return None;
        }
        Some(if has_brightness {
            PanKind::Brightness
        } else {
            PanKind::Volume
        })
    } else if x < section * 2.0 {
        prefs.slide_fullscreen.then_some(PanKind::Fullscreen)
    } else {
        prefs.slide_volume_brightness.then_some(PanKind::Volume)
    }
}

/// 触控板双指滑动的类别（Flutter `_onPointerPanZoomUpdate`）：横向拖进度，
/// 竖向一律调音量，不分区。
pub fn classify_trackpad(dx: f64, dy: f64) -> Option<PanKind> {
    if dx * dx + dy * dy < MIN_DISTANCE_SQUARED {
        return None;
    }
    let (ax, ay) = (dx.abs(), dy.abs());
    if ax > DOMINANCE * ay {
        Some(PanKind::Seek)
    } else if ay > DOMINANCE * ax {
        Some(PanKind::Volume)
    } else {
        None
    }
}

/// 横滑一个播放区宽度对应的毫秒数（Flutter `sliderScale`）。
pub fn slide_scale_ms(prefs: &GesturePrefs, duration_ms: i64) -> f64 {
    if prefs.relative_slide {
        duration_ms as f64 * prefs.slider_duration as f64 / 100.0
    } else {
        prefs.slider_duration as f64 * 1000.0
    }
}

/// 横滑 `dx` 像素后的目标位置（毫秒），落在 [0, 时长] 内。`current_ms` 是
/// 上一次算出的目标（第一次是当前播放位置）；宿主每次移动按增量调用。
pub fn seek_target_ms(
    current_ms: i64,
    dx: f64,
    width: f64,
    scale_ms: f64,
    duration_ms: i64,
) -> i64 {
    if width <= 0.0 {
        return current_ms.clamp(0, duration_ms.max(0));
    }
    let delta = (scale_ms * dx / width).round() as i64;
    current_ms
        .saturating_add(delta)
        .clamp(0, duration_ms.max(0))
}

/// 横滑时手指移到播放区顶部的左右角，表示「松开手指，取消进退」。
pub fn in_seek_cancel_zone(x: f64, y: f64, width: f64, height: f64) -> bool {
    y <= height * 0.125 && (x >= width * 0.875 || x <= width * 0.125)
}

/// 竖滑 `dy` 像素（向下为正）后的音量。音量按 0..1 算，`max` 是上限
/// （Flutter 允许放大到 1 以上）。滑过半个播放区高度调满一整格。
pub fn volume_after(volume: f64, dy: f64, height: f64, max: f64) -> f64 {
    if height <= 0.0 {
        return volume.clamp(0.0, max);
    }
    (volume - dy / (height * 0.5)).clamp(0.0, max)
}

/// 竖滑 `dy` 像素（向下为正）后的亮度（0..1）。滑过三个播放区高度调满。
pub fn brightness_after(brightness: f64, dy: f64, height: f64) -> f64 {
    if height <= 0.0 {
        return brightness.clamp(0.0, 1.0);
    }
    (brightness - dy / (height * 3.0)).clamp(0.0, 1.0)
}

/// 中间竖滑的结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FullscreenSwipe {
    /// 位移还不够，继续等。
    Pending,
    /// 已判定方向，本次滑动结束前不再处理。`target` 是要切到的全屏状态，
    /// `None` 表示已经是那个状态、不用动。
    Settled { target: Option<bool> },
}

/// 中间竖滑：`cumulative_dy` 是从按下点算起的竖向位移（向下为正）。默认上滑
/// 进全屏、下滑退出；`reverse` 时反过来。
pub fn fullscreen_swipe(cumulative_dy: f64, fullscreen: bool, reverse: bool) -> FullscreenSwipe {
    let up = if cumulative_dy > FULLSCREEN_SWIPE_THRESHOLD {
        false
    } else if cumulative_dy < -FULLSCREEN_SWIPE_THRESHOLD {
        true
    } else {
        return FullscreenSwipe::Pending;
    };
    // 上滑（不反转）想要全屏；反转时下滑想要全屏。
    let want = up != reverse;
    FullscreenSwipe::Settled {
        target: (want != fullscreen).then_some(want),
    }
}

/// 手机端单击 / 双击的判定窗口（毫秒）：第一次抬手后这么久内再按下算双击，
/// 过了窗口才算单击。Flutter `_kMobileDoubleTapTimeout`，比框架默认的 300 ms
/// 短，单击（显隐控制层）不至于迟钝。
pub const MOBILE_DOUBLE_TAP_TIMEOUT_MS: u64 = 180;

/// 桌面的判定窗口（毫秒），Flutter `kDoubleTapTimeout`。
pub const DESKTOP_DOUBLE_TAP_TIMEOUT_MS: u64 = 300;

/// 播放器单击 / 双击的判定窗口（毫秒，#723）。`mobile` 是手机 / 触屏档
/// （基线按 `PlatformUtils.isMobile` 分）。宿主读它来定计时器。
pub fn double_tap_timeout_ms(mobile: bool) -> u64 {
    if mobile {
        MOBILE_DOUBLE_TAP_TIMEOUT_MS
    } else {
        DESKTOP_DOUBLE_TAP_TIMEOUT_MS
    }
}

/// 双击落在哪一块。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoubleTapAction {
    /// 快退一步（`Pref.fastForBackwardDuration`）。
    Backward,
    /// 暂停 / 继续。
    TogglePause,
    /// 快进一步。
    Forward,
}

/// 触屏双击（Flutter `onDoubleTapDownMobile` + `doubleTapFuc`）：开了
/// `quick_double` 时左四分之一快退、右四分之一快进，中间暂停 / 继续；关了
/// 整块都是暂停 / 继续。
pub fn double_tap_action(x: f64, width: f64, prefs: &GesturePrefs) -> DoubleTapAction {
    if !prefs.quick_double {
        return DoubleTapAction::TogglePause;
    }
    let section = width / 4.0;
    if x < section {
        DoubleTapAction::Backward
    } else if x < section * 3.0 {
        DoubleTapAction::TogglePause
    } else {
        DoubleTapAction::Forward
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: f64 = 600.0;
    const H: f64 = 340.0;

    fn prefs() -> GesturePrefs {
        GesturePrefs::default()
    }

    #[test]
    fn prefs_from_default_settings_match_default() {
        use crate::settings::{HostPlatform, Settings};
        let mut s = Settings::new(HostPlatform::current());
        assert_eq!(GesturePrefs::from_settings(&s), GesturePrefs::default());
        s.set("enableQuickDouble", false).ok();
        s.set("fullScreenGestureReverse", true).ok();
        s.set("useRelativeSlide", true).ok();
        s.set("sliderOffset", 50_i64).ok();
        let p = GesturePrefs::from_settings(&s);
        assert!(!p.quick_double && p.fullscreen_reverse && p.relative_slide);
        assert_eq!(p.slider_duration, 50);
    }

    #[test]
    fn edges_do_not_start_a_pan() {
        assert!(start_allowed(300.0, 170.0, W, H));
        assert!(!start_allowed(10.0, 170.0, W, H));
        assert!(!start_allowed(300.0, 10.0, W, H));
        assert!(!start_allowed(590.0, 170.0, W, H));
        assert!(!start_allowed(300.0, 330.0, W, H));
        assert!(start_allowed(25.0, 25.0, W, H));
    }

    #[test]
    fn tiny_or_diagonal_moves_stay_undecided() {
        assert_eq!(classify(0.5, 0.5, 300.0, W, &prefs(), true), None);
        assert_eq!(classify(10.0, 10.0, 300.0, W, &prefs(), true), None);
        // 正好 3 倍不算（Flutter 用严格大于）。
        assert_eq!(classify(30.0, 10.0, 300.0, W, &prefs(), true), None);
    }

    #[test]
    fn horizontal_is_seek_anywhere() {
        assert_eq!(
            classify(31.0, 10.0, 10.0, W, &prefs(), true),
            Some(PanKind::Seek)
        );
        assert_eq!(
            classify(-40.0, 2.0, 590.0, W, &prefs(), false),
            Some(PanKind::Seek)
        );
    }

    #[test]
    fn vertical_splits_into_thirds() {
        let p = prefs();
        assert_eq!(
            classify(0.0, 20.0, 100.0, W, &p, true),
            Some(PanKind::Brightness)
        );
        assert_eq!(
            classify(0.0, 20.0, 300.0, W, &p, true),
            Some(PanKind::Fullscreen)
        );
        assert_eq!(
            classify(0.0, -20.0, 500.0, W, &p, true),
            Some(PanKind::Volume)
        );
        // 边界：x == 宽度 / 3 归中间，x == 2/3 归右边。
        assert_eq!(
            classify(0.0, 20.0, 200.0, W, &p, true),
            Some(PanKind::Fullscreen)
        );
        assert_eq!(
            classify(0.0, 20.0, 400.0, W, &p, true),
            Some(PanKind::Volume)
        );
    }

    #[test]
    fn no_brightness_api_means_left_side_is_volume() {
        assert_eq!(
            classify(0.0, 20.0, 100.0, W, &prefs(), false),
            Some(PanKind::Volume)
        );
    }

    #[test]
    fn disabled_zones_stay_undecided() {
        let p = GesturePrefs {
            slide_volume_brightness: false,
            slide_fullscreen: false,
            ..prefs()
        };
        assert_eq!(classify(0.0, 20.0, 100.0, W, &p, true), None);
        assert_eq!(classify(0.0, 20.0, 300.0, W, &p, true), None);
        assert_eq!(classify(0.0, 20.0, 500.0, W, &p, true), None);
        assert_eq!(classify(40.0, 0.0, 500.0, W, &p, true), Some(PanKind::Seek));
    }

    #[test]
    fn trackpad_has_no_zones() {
        assert_eq!(classify_trackpad(0.0, 20.0), Some(PanKind::Volume));
        assert_eq!(classify_trackpad(20.0, 0.0), Some(PanKind::Seek));
        assert_eq!(classify_trackpad(10.0, 10.0), None);
        assert_eq!(classify_trackpad(0.5, 0.0), None);
    }

    #[test]
    fn slide_scale_follows_prefs() {
        assert_eq!(slide_scale_ms(&prefs(), 600_000), 90_000.0);
        let relative = GesturePrefs {
            relative_slide: true,
            ..prefs()
        };
        assert_eq!(slide_scale_ms(&relative, 600_000), 540_000.0);
    }

    #[test]
    fn seek_target_scales_and_clamps() {
        // 滑过三分之一宽度 = 30 秒。
        assert_eq!(seek_target_ms(10_000, 200.0, W, 90_000.0, 600_000), 40_000);
        assert_eq!(seek_target_ms(10_000, -200.0, W, 90_000.0, 600_000), 0);
        assert_eq!(
            seek_target_ms(590_000, 200.0, W, 90_000.0, 600_000),
            600_000
        );
        assert_eq!(seek_target_ms(1_000, 1.0, W, 90_000.0, 600_000), 1_150);
        assert_eq!(seek_target_ms(1_000, 1.0, 0.0, 90_000.0, 600_000), 1_000);
    }

    #[test]
    fn cancel_zone_is_the_top_corners() {
        assert!(in_seek_cancel_zone(10.0, 10.0, W, H));
        assert!(in_seek_cancel_zone(590.0, 40.0, W, H));
        assert!(!in_seek_cancel_zone(300.0, 10.0, W, H));
        assert!(!in_seek_cancel_zone(10.0, 100.0, W, H));
    }

    #[test]
    fn volume_and_brightness_move_against_dy() {
        // 上滑半个高度：音量 +1。
        assert_eq!(volume_after(0.2, -170.0, H, 1.0), 1.0);
        assert!((volume_after(0.5, 34.0, H, 1.0) - 0.3).abs() < 1e-9);
        assert_eq!(volume_after(0.5, -1000.0, H, 2.0), 2.0);
        assert_eq!(volume_after(0.5, 1000.0, H, 1.0), 0.0);
        assert!((brightness_after(0.5, -102.0, H) - 0.6).abs() < 1e-9);
        assert_eq!(brightness_after(0.5, 5000.0, H), 0.0);
    }

    #[test]
    fn fullscreen_swipe_follows_direction() {
        assert_eq!(
            fullscreen_swipe(2.0, false, false),
            FullscreenSwipe::Pending
        );
        assert_eq!(
            fullscreen_swipe(-3.0, false, false),
            FullscreenSwipe::Settled { target: Some(true) }
        );
        assert_eq!(
            fullscreen_swipe(-3.0, true, false),
            FullscreenSwipe::Settled { target: None }
        );
        assert_eq!(
            fullscreen_swipe(3.0, true, false),
            FullscreenSwipe::Settled {
                target: Some(false)
            }
        );
        assert_eq!(
            fullscreen_swipe(3.0, false, false),
            FullscreenSwipe::Settled { target: None }
        );
        // 反转：下滑进、上滑出。
        assert_eq!(
            fullscreen_swipe(3.0, false, true),
            FullscreenSwipe::Settled { target: Some(true) }
        );
        assert_eq!(
            fullscreen_swipe(-3.0, true, true),
            FullscreenSwipe::Settled {
                target: Some(false)
            }
        );
    }

    #[test]
    fn double_tap_quarters() {
        let p = prefs();
        assert_eq!(double_tap_action(100.0, W, &p), DoubleTapAction::Backward);
        assert_eq!(
            double_tap_action(150.0, W, &p),
            DoubleTapAction::TogglePause
        );
        assert_eq!(
            double_tap_action(449.0, W, &p),
            DoubleTapAction::TogglePause
        );
        assert_eq!(double_tap_action(450.0, W, &p), DoubleTapAction::Forward);
        let off = GesturePrefs {
            quick_double: false,
            ..p
        };
        assert_eq!(
            double_tap_action(10.0, W, &off),
            DoubleTapAction::TogglePause
        );
    }

    #[test]
    fn double_tap_timeout_by_platform() {
        assert_eq!(double_tap_timeout_ms(true), 180);
        assert_eq!(double_tap_timeout_ms(false), 300);
    }
}
