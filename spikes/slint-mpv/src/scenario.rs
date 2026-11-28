//! 脚本化实验流程。
//!
//! 为什么不靠人按键：实验记录要可比。手动跑两次，暂停时长、seek 位置、
//! 截图时机都不一样，两份数字摆在一起没法说明问题。脚本跑出来的两份
//! （比如 macOS 与 Windows）才能逐行对照。
//!
//! 人工交互并没有被取消——不带 `--scripted` 就是手动模式，键位见 README。

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// 打开媒体并开始播放。
    Open,
    Play,
    Pause,
    /// 绝对位置（毫秒）。
    Seek(u64),
    Fullscreen(bool),
    /// 逻辑像素。
    Resize(u32, u32),
    /// 下一帧渲染完成后截图。
    Shot(&'static str),
    /// 记一次当前位置，供「暂停是否真的冻结了位置」判定。
    SamplePosition(&'static str),
    /// 倍速，单位是百分之一（200 = 2×）。用整数是为了让 `Action` 保持 `Eq`。
    Speed(u32),
    /// 切清晰度：从当前位置换到 `--video2` / `--audio2`（#210）。
    SwitchSource,
    Quit,
}

#[derive(Debug, Clone, Copy)]
pub struct Step {
    pub at_ms: u64,
    pub action: Action,
    /// 写进记录的「预期」。
    pub note: &'static str,
}

/// 默认脚本。时间点取得宽松：每一步都要留出后端真正完成的时间，
/// 掐得太紧测的就是「命令发出后 50ms 内有没有生效」，那不是本 spike 的问题。
#[must_use]
pub fn default_script(seek_target_ms: u64) -> Vec<Step> {
    vec![
        Step {
            at_ms: 0,
            action: Action::Open,
            note: "打开 DASH 音视频并播放",
        },
        Step {
            at_ms: 3_000,
            action: Action::Shot("01-playing"),
            note: "播放中：视频在下、弹幕在上、HUD 在最上",
        },
        Step {
            at_ms: 5_000,
            action: Action::Pause,
            note: "暂停",
        },
        Step {
            at_ms: 5_400,
            action: Action::SamplePosition("pause-a"),
            note: "暂停后第一次取位置",
        },
        Step {
            at_ms: 6_800,
            action: Action::SamplePosition("pause-b"),
            note: "1.4 秒后位置应当不变（弹幕也应静止）",
        },
        Step {
            at_ms: 7_000,
            action: Action::Shot("02-paused"),
            note: "暂停画面",
        },
        Step {
            at_ms: 7_500,
            action: Action::Play,
            note: "恢复播放",
        },
        Step {
            at_ms: 10_000,
            action: Action::Seek(seek_target_ms),
            note: "跳转；应收到 SeekCompleted，旧代际事件被丢弃",
        },
        Step {
            at_ms: 12_000,
            action: Action::Shot("03-after-seek"),
            note: "跳转后：不应残留跳转前的弹幕",
        },
        Step {
            at_ms: 13_000,
            action: Action::Fullscreen(true),
            note: "进入全屏",
        },
        Step {
            at_ms: 15_500,
            action: Action::Shot("04-fullscreen"),
            note: "全屏下视频与弹幕都应跟着铺满",
        },
        Step {
            at_ms: 16_500,
            action: Action::Fullscreen(false),
            note: "退出全屏",
        },
        Step {
            at_ms: 18_000,
            action: Action::Resize(960, 540),
            note: "缩小窗口",
        },
        Step {
            at_ms: 20_000,
            action: Action::Shot("05-resized"),
            note: "缩放后视频与弹幕的布局",
        },
        Step {
            at_ms: 21_000,
            action: Action::Resize(1280, 720),
            note: "恢复窗口尺寸",
        },
        Step {
            at_ms: 24_000,
            action: Action::Shot("06-final"),
            note: "收尾画面",
        },
        Step {
            at_ms: 25_000,
            action: Action::Quit,
            note: "写记录并退出",
        },
    ]
}

/// #210 补测脚本，时间线照 iOS 那一轮（`docs/m0/spikes/2026-11-24-adr004-measurements.md`
/// §2.1）排，三端才能逐行对照：seek → 2× → 1× → 切清晰度 → 再 seek。
///
/// 刻意**不含全屏与缩放**：那两项 SPIKE-001 已经验过，而这一轮是跟别的程序共用
/// 一台机器跑的，全屏会去抢别的屏、抢焦点。
#[must_use]
pub fn adr004_script(seek_target_ms: u64) -> Vec<Step> {
    vec![
        Step {
            at_ms: 0,
            action: Action::Open,
            note: "打开 DASH 音视频并播放",
        },
        Step {
            at_ms: 4_000,
            action: Action::Shot("01-playing"),
            note: "起播后：画面、颜色",
        },
        Step {
            at_ms: 6_000,
            action: Action::Pause,
            note: "暂停",
        },
        Step {
            at_ms: 6_400,
            action: Action::SamplePosition("pause-a"),
            note: "暂停后第一次取位置",
        },
        Step {
            at_ms: 7_800,
            action: Action::SamplePosition("pause-b"),
            note: "1.4 秒后位置应当不变",
        },
        Step {
            at_ms: 8_000,
            action: Action::Play,
            note: "恢复播放",
        },
        Step {
            at_ms: 10_000,
            action: Action::Seek(seek_target_ms),
            note: "跳转；应收到 SeekCompleted",
        },
        Step {
            at_ms: 13_000,
            action: Action::Shot("02-after-seek"),
            note: "跳转后画面",
        },
        Step {
            at_ms: 16_000,
            action: Action::Speed(200),
            note: "2 倍速：位置应以约 2× 推进，音画差不变",
        },
        Step {
            at_ms: 24_000,
            action: Action::Speed(100),
            note: "回到 1 倍速",
        },
        Step {
            at_ms: 28_000,
            action: Action::SwitchSource,
            note: "切清晰度：从当前位置换到第二组源",
        },
        Step {
            at_ms: 32_000,
            action: Action::Shot("03-after-switch"),
            note: "切清晰度后画面",
        },
        Step {
            at_ms: 36_000,
            action: Action::Seek(SECOND_SEEK_MS),
            note: "往回跳转",
        },
        Step {
            at_ms: 40_000,
            action: Action::Shot("04-final"),
            note: "收尾画面",
        },
        Step {
            at_ms: 42_000,
            action: Action::Quit,
            note: "写记录并退出",
        },
    ]
}

/// `adr004_script` 第二次 seek 的目标。与 iOS 那一轮相同。
pub const SECOND_SEEK_MS: u64 = 10_000;

#[cfg(test)]
mod tests {
    use super::*;

    fn scripts() -> [Vec<Step>; 2] {
        [default_script(30_000), adr004_script(60_000)]
    }

    #[test]
    fn the_script_is_ordered_and_terminates() {
        for script in scripts() {
            assert_ordered_and_terminates(&script);
        }
    }

    fn assert_ordered_and_terminates(script: &[Step]) {
        assert!(
            script.windows(2).all(|w| w[0].at_ms <= w[1].at_ms),
            "脚本的时间点必须单调不减，否则执行器会跳过步骤"
        );
        assert_eq!(
            script.last().map(|s| s.action),
            Some(Action::Quit),
            "脚本必须以 Quit 结尾，否则 --scripted 不会自己退出"
        );
    }

    #[test]
    fn the_pause_window_is_long_enough_to_detect_drift() {
        for script in scripts() {
            assert_pause_window(&script);
        }
    }

    fn assert_pause_window(script: &[Step]) {
        let sample_times: Vec<u64> = script
            .iter()
            .filter(|s| matches!(s.action, Action::SamplePosition(_)))
            .map(|s| s.at_ms)
            .collect();
        assert_eq!(sample_times.len(), 2);
        // 间隔太短的话，就算位置在偷偷推进也看不出来。
        assert!(sample_times[1] - sample_times[0] >= 1_000);
    }

    #[test]
    fn every_shot_has_a_distinct_name() {
        for script in scripts() {
            assert_distinct_shots(&script);
        }
    }

    fn assert_distinct_shots(script: &[Step]) {
        let mut names: Vec<&str> = script
            .iter()
            .filter_map(|s| match s.action {
                Action::Shot(name) => Some(name),
                _ => None,
            })
            .collect();
        let total = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), total, "截图重名会互相覆盖");
    }

    #[test]
    fn the_speed_window_is_long_enough_to_measure_the_rate() {
        // 每秒采一次位置；2× 那段至少要留 6 秒，扣掉切换后 2 秒的过渡还剩 4 个点。
        let script = adr004_script(60_000);
        let at = |speed| {
            script
                .iter()
                .find(|s| s.action == Action::Speed(speed))
                .map(|s| s.at_ms)
        };
        let (Some(fast), Some(normal)) = (at(200), at(100)) else {
            panic!("adr004 脚本必须先 2× 再 1×");
        };
        assert!(normal > fast && normal - fast >= 6_000);
    }
}
