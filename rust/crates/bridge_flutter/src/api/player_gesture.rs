//! 播放器触屏手势规则的同步导出（#401）；收触点、调音量 / 亮度 / 全屏由宿主做。

use bili_domain::player_gesture::{self, DoubleTapAction, FullscreenSwipe, GesturePrefs, PanKind};
use flutter_rust_bridge::frb;

/// 一次滑动的类别。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerPanKind {
    Seek,
    Brightness,
    Fullscreen,
    Volume,
}

impl From<PanKind> for PlayerPanKind {
    fn from(kind: PanKind) -> Self {
        match kind {
            PanKind::Seek => Self::Seek,
            PanKind::Brightness => Self::Brightness,
            PanKind::Fullscreen => Self::Fullscreen,
            PanKind::Volume => Self::Volume,
        }
    }
}

/// 双击要做的事。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerDoubleTapAction {
    Backward,
    TogglePause,
    Forward,
}

/// 中间竖滑的结果：`settled` 为假时继续等；为真时本次滑动不再处理，
/// `target` 是要切到的全屏状态（null 表示不用动）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerFullscreenSwipe {
    pub settled: bool,
    pub target: Option<bool>,
}

/// 按下的位置能不能开始滑动手势（贴边的让给系统手势）。
#[frb(sync)]
pub fn player_pan_start_allowed(x: f64, y: f64, width: f64, height: f64) -> bool {
    player_gesture::start_allowed(x, y, width, height)
}

/// 触屏滑动的类别；null 表示还判不出来。`dx` / `dy` 是累计位移，`x` 是手指
/// 当前横坐标。`has_brightness` 为假（桌面）时左侧也调音量。
#[frb(sync)]
pub fn classify_player_pan(
    dx: f64,
    dy: f64,
    x: f64,
    width: f64,
    slide_volume_brightness: bool,
    slide_fullscreen: bool,
    has_brightness: bool,
) -> Option<PlayerPanKind> {
    let prefs = GesturePrefs {
        slide_volume_brightness,
        slide_fullscreen,
        ..GesturePrefs::default()
    };
    player_gesture::classify(dx, dy, x, width, &prefs, has_brightness).map(Into::into)
}

/// 触控板双指滑动的类别（横向进度、竖向音量）；null 表示还判不出来。
#[frb(sync)]
pub fn classify_player_trackpad_pan(dx: f64, dy: f64) -> Option<PlayerPanKind> {
    player_gesture::classify_trackpad(dx, dy).map(Into::into)
}

/// 横滑一个播放区宽度对应的毫秒数。
#[frb(sync)]
pub fn player_slide_scale_ms(relative: bool, slider_duration: i64, duration_ms: i64) -> f64 {
    let prefs = GesturePrefs {
        relative_slide: relative,
        slider_duration,
        ..GesturePrefs::default()
    };
    player_gesture::slide_scale_ms(&prefs, duration_ms)
}

/// 横滑 `dx` 像素后的目标位置（毫秒），落在 [0, 时长] 内。
#[frb(sync)]
pub fn player_seek_target_ms(
    current_ms: i64,
    dx: f64,
    width: f64,
    scale_ms: f64,
    duration_ms: i64,
) -> i64 {
    player_gesture::seek_target_ms(current_ms, dx, width, scale_ms, duration_ms)
}

/// 横滑时手指是否在「松开手指，取消进退」区（顶部左右角）。
#[frb(sync)]
pub fn player_in_seek_cancel_zone(x: f64, y: f64, width: f64, height: f64) -> bool {
    player_gesture::in_seek_cancel_zone(x, y, width, height)
}

/// 竖滑 `dy` 像素（向下为正）后的音量（0..max）。
#[frb(sync)]
pub fn player_volume_after_pan(volume: f64, dy: f64, height: f64, max: f64) -> f64 {
    player_gesture::volume_after(volume, dy, height, max)
}

/// 竖滑 `dy` 像素（向下为正）后的亮度（0..1）。
#[frb(sync)]
pub fn player_brightness_after_pan(brightness: f64, dy: f64, height: f64) -> f64 {
    player_gesture::brightness_after(brightness, dy, height)
}

/// 中间竖滑：`cumulative_dy` 是从按下点算起的竖向位移。
#[frb(sync)]
pub fn player_fullscreen_swipe(
    cumulative_dy: f64,
    fullscreen: bool,
    reverse: bool,
) -> PlayerFullscreenSwipe {
    match player_gesture::fullscreen_swipe(cumulative_dy, fullscreen, reverse) {
        FullscreenSwipe::Pending => PlayerFullscreenSwipe {
            settled: false,
            target: None,
        },
        FullscreenSwipe::Settled { target } => PlayerFullscreenSwipe {
            settled: true,
            target,
        },
    }
}

/// 触屏双击落在 `x` 时要做的事。
#[frb(sync)]
pub fn player_double_tap_action(x: f64, width: f64, quick_double: bool) -> PlayerDoubleTapAction {
    let prefs = GesturePrefs {
        quick_double,
        ..GesturePrefs::default()
    };
    match player_gesture::double_tap_action(x, width, &prefs) {
        DoubleTapAction::Backward => PlayerDoubleTapAction::Backward,
        DoubleTapAction::TogglePause => PlayerDoubleTapAction::TogglePause,
        DoubleTapAction::Forward => PlayerDoubleTapAction::Forward,
    }
}
