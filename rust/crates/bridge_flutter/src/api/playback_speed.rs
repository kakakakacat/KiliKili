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
