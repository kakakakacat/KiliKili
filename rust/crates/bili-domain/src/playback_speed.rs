//! 播放倍速规则，供任何宿主共用。

pub const MIN_SPEED: f64 = 0.25;
// mpv 默认的 scaletempo2 在 8× 以上静音；先把可听范围作为共同上限。
pub const MAX_SPEED: f64 = 8.0;
const STEP: f64 = 0.1;

/// 倍速菜单的默认档位（Flutter `Pref.speedList` 的默认值）。用户自定义的档位
/// 由宿主存储，没有存过时用这一张。
pub const DEFAULT_SPEEDS: [f64; 8] = [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 3.0];
/// 默认倍速（Flutter `Pref.playSpeedDefault` 的默认值）。
pub const DEFAULT_PLAY_SPEED: f64 = 1.0;
/// 长按临时倍速（Flutter `Pref.longPressSpeedDefault` 的默认值）。
pub const DEFAULT_LONG_PRESS_SPEED: f64 = 3.0;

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

/// 在档位表里换到相邻一档（桌面 `,` / `.` 快捷键）：`increase` 取比当前大的
/// 最小一档，否则取比当前小的最大一档；已在两端时为 `None`。档位表不要求有序。
pub fn step_in_list(current: f64, speeds: &[f64], increase: bool) -> Option<f64> {
    let candidates = speeds.iter().copied().filter(|s| s.is_finite());
    if increase {
        candidates.filter(|s| *s > current).reduce(f64::min)
    } else {
        candidates.filter(|s| *s < current).reduce(f64::max)
    }
}

/// 倍速的显示数字，与 Flutter 的 `double.toString()` 一致：整数也带一位小数
/// （`1.0`、`3.0`），其余按最短表示（`0.75`、`1.25`）。宿主自己拼「X」「倍速中」。
pub fn label(speed: f64) -> String {
    if speed.fract() == 0.0 {
        format!("{speed:.1}")
    } else {
        format!("{speed}")
    }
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
    fn list_step_picks_neighbour_tier() {
        let speeds = DEFAULT_SPEEDS;
        assert_eq!(step_in_list(1.0, &speeds, true), Some(1.25));
        assert_eq!(step_in_list(1.0, &speeds, false), Some(0.75));
        // 不在档位上（输入过 1.1）：就近换到上下档。
        assert_eq!(step_in_list(1.1, &speeds, true), Some(1.25));
        assert_eq!(step_in_list(1.1, &speeds, false), Some(1.0));
        assert_eq!(step_in_list(3.0, &speeds, true), None);
        assert_eq!(step_in_list(0.5, &speeds, false), None);
        // 用户存的档位可能无序。
        assert_eq!(step_in_list(1.0, &[3.0, 0.5, 2.0], true), Some(2.0));
        assert_eq!(step_in_list(1.0, &[], true), None);
    }

    #[test]
    fn label_matches_dart_double_to_string() {
        let labels: Vec<_> = DEFAULT_SPEEDS.iter().map(|s| label(*s)).collect();
        assert_eq!(
            labels,
            ["0.5", "0.75", "1.0", "1.25", "1.5", "1.75", "2.0", "3.0"]
        );
        assert_eq!(label(2.3), "2.3");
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
