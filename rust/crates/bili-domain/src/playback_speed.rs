//! 播放倍速规则，供任何宿主共用。

pub const MIN_SPEED: f64 = 0.25;
// mpv 默认的 scaletempo2 在 8× 以上静音；先把可听范围作为共同上限。
pub const MAX_SPEED: f64 = 8.0;
const STEP: f64 = 0.1;

/// 用户输入只保留两位小数，避免浮点误差传到播放器和持久化存储。
pub fn normalize(speed: f64) -> Option<f64> {
    if !speed.is_finite() || !(MIN_SPEED..=MAX_SPEED).contains(&speed) {
        return None;
    }
    Some((speed * 100.0).round() / 100.0)
}

pub fn step(current: f64, increase: bool) -> f64 {
    let current = normalize(current).unwrap_or(1.0);
    let delta = if increase { STEP } else { -STEP };
    ((current + delta).clamp(MIN_SPEED, MAX_SPEED) * 100.0).round() / 100.0
}

pub fn toggle_normal(current: f64, previous: f64) -> f64 {
    if normalize(current).unwrap_or(1.0) != 1.0 {
        1.0
    } else {
        normalize(previous)
            .filter(|speed| *speed != 1.0)
            .unwrap_or(1.0)
    }
}

pub fn long_press_target(current: f64, automatic: bool, configured: f64) -> f64 {
    let desired = if automatic {
        normalize(current).unwrap_or(1.0) * 2.0
    } else {
        configured
    };
    if !desired.is_finite() {
        return 1.0;
    }
    (desired.clamp(MIN_SPEED, MAX_SPEED) * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_and_step_boundaries() {
        assert_eq!(normalize(2.3), Some(2.3));
        assert_eq!(normalize(f64::NAN), None);
        assert_eq!(normalize(8.1), None);
        assert_eq!(step(2.3, true), 2.4);
        assert_eq!(step(MIN_SPEED, false), MIN_SPEED);
        assert_eq!(step(MAX_SPEED, true), MAX_SPEED);
    }

    #[test]
    fn normal_speed_toggle() {
        assert_eq!(toggle_normal(2.3, 1.5), 1.0);
        assert_eq!(toggle_normal(1.0, 2.3), 2.3);
        assert_eq!(toggle_normal(1.0, f64::NAN), 1.0);
    }

    #[test]
    fn long_press_respects_audio_range() {
        assert_eq!(long_press_target(4.5, true, 3.0), 8.0);
        assert_eq!(long_press_target(2.3, false, 3.0), 3.0);
    }
}
