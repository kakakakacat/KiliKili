//! 倍速规则的同步导出；存储和播放器调用由宿主完成。

use bili_domain::playback_speed;
use flutter_rust_bridge::frb;

#[frb(sync)]
pub fn normalize_playback_speed(speed: f64) -> Option<f64> {
    playback_speed::normalize(speed)
}

#[frb(sync)]
pub fn step_playback_speed_rule(current: f64, increase: bool) -> f64 {
    playback_speed::step(current, increase)
}

#[frb(sync)]
pub fn toggle_normal_speed_rule(current: f64, previous: f64) -> f64 {
    playback_speed::toggle_normal(current, previous)
}

#[frb(sync)]
pub fn long_press_speed_rule(current: f64, automatic: bool, configured: f64) -> f64 {
    playback_speed::long_press_target(current, automatic, configured)
}

/// 倍速菜单的默认档位；用户没存过自定义档位时用它。
#[frb(sync)]
pub fn default_playback_speeds() -> Vec<f64> {
    playback_speed::DEFAULT_SPEEDS.to_vec()
}

#[frb(sync)]
pub fn default_play_speed() -> f64 {
    playback_speed::DEFAULT_PLAY_SPEED
}

#[frb(sync)]
pub fn default_long_press_speed() -> f64 {
    playback_speed::DEFAULT_LONG_PRESS_SPEED
}

/// 档位表里的相邻一档；已在两端时为 null。
#[frb(sync)]
pub fn step_speed_in_list(current: f64, speeds: Vec<f64>, increase: bool) -> Option<f64> {
    playback_speed::step_in_list(current, &speeds, increase)
}
