//! 播放进度心跳什么时候发、发多少（基线 `PlPlayerController.makeHeartBeat` 与
//! `VideoDetailController.makeHeartBeat`，#917）。
//!
//! 接口是 `bili_api::video_write::heart_beat_request`；没登录（心跳账号）或开了
//! 「暂停观看历史」时整个不发，由宿主先判（基线 `enableHeart`）。这里只有「这一下
//! 要不要发、`played_time` 填几」：
//!
//! - **播放中**：秒数每变一次问一次，离上次发出满 5 秒才发（[`Beat::Playing`]）。
//! - **播放 / 暂停切换**：满 2 秒才发（[`Beat::Status`]）。暂停那一下按基线不发——
//!   基线判「已暂停且不是手动」时直接返回，而切到暂停时状态已经是暂停。
//! - **播完**：发 -1（[`Beat::Completed`]）。
//! - **离开 / 换集**（手动）：没播完就发当前秒数，离片尾不到 1 秒算播完发 -1
//!   （[`leave_progress`]）；暂停中也发。
//! - 拖动进度后从拖到的位置重新计（[`HeartBeat::seeked`]）；换片清零。
//!
//! 秒数为 0 时都不发（基线 `progress == 0` 直接返回）。

/// 这一下是因为什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Beat {
    /// 播放位置的秒数变了。
    Playing,
    /// 播放 / 暂停切换。
    Status,
    /// 播完，或离开 / 换集时的手动补发（基线 `HeartBeatType.completed`）。
    Completed,
}

/// 一条视频的心跳节流（基线 `_heartDuration`）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HeartBeat {
    /// 上次发出（或拖动到）的秒数。
    last: i64,
}

impl HeartBeat {
    /// 问一下要不要发。`progress` 是秒数（播完是 -1），`paused` 是此刻已暂停，
    /// `manual` 是离开 / 换集时的补发（不看暂停）。要发就返回 `played_time`。
    pub fn beat(&mut self, beat: Beat, progress: i64, paused: bool, manual: bool) -> Option<i64> {
        if progress == 0 || (paused && !manual) {
            return None;
        }
        let gap = match beat {
            Beat::Playing => 5,
            Beat::Status => 2,
            Beat::Completed => return Some(progress),
        };
        if progress - self.last >= gap {
            self.last = progress;
            return Some(progress);
        }
        None
    }

    /// 拖动进度到 `seconds`（基线 `seekTo` 里 `_heartDuration = position.inSeconds`）。
    pub fn seeked(&mut self, seconds: i64) {
        self.last = seconds;
    }
}

/// 离开 / 换集时补发的秒数（基线 `VideoDetailController.makeHeartBeat`）：离片尾
/// 不到 1 秒算播完（-1），否则是已播秒数。已经播完（播完那一下发过了）时不补发，
/// 返回 `None`；`duration_ms` 不知道时按已播秒数。
#[must_use]
pub fn leave_progress(position_ms: u64, duration_ms: Option<u64>, completed: bool) -> Option<i64> {
    if completed {
        return None;
    }
    let seconds = i64::try_from(position_ms / 1000).unwrap_or(i64::MAX);
    match duration_ms {
        Some(d) if d.abs_diff(position_ms) <= 1000 => Some(-1),
        _ => Some(seconds),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playing_beats_every_five_seconds() {
        let mut h = HeartBeat::default();
        assert_eq!(h.beat(Beat::Playing, 1, false, false), None);
        assert_eq!(h.beat(Beat::Playing, 4, false, false), None);
        assert_eq!(h.beat(Beat::Playing, 5, false, false), Some(5));
        assert_eq!(h.beat(Beat::Playing, 9, false, false), None);
        assert_eq!(h.beat(Beat::Playing, 10, false, false), Some(10));
    }

    #[test]
    fn status_beats_after_two_seconds_and_never_while_paused() {
        let mut h = HeartBeat::default();
        h.seeked(10);
        assert_eq!(h.beat(Beat::Status, 11, false, false), None);
        assert_eq!(h.beat(Beat::Status, 12, false, false), Some(12));
        // 切到暂停那一下已是暂停态：不发。
        assert_eq!(h.beat(Beat::Status, 30, true, false), None);
    }

    #[test]
    fn zero_seconds_never_beats() {
        let mut h = HeartBeat::default();
        assert_eq!(h.beat(Beat::Completed, 0, false, true), None);
        assert_eq!(h.beat(Beat::Status, 0, false, false), None);
    }

    #[test]
    fn completed_and_manual_beats_always_go_out() {
        let mut h = HeartBeat::default();
        assert_eq!(h.beat(Beat::Completed, -1, false, false), Some(-1));
        // 手动补发不看暂停，也不受节流。
        h.seeked(100);
        assert_eq!(h.beat(Beat::Completed, 101, true, true), Some(101));
    }

    #[test]
    fn seeking_backwards_restarts_the_count() {
        let mut h = HeartBeat::default();
        assert_eq!(h.beat(Beat::Playing, 100, false, false), Some(100));
        h.seeked(20);
        assert_eq!(h.beat(Beat::Playing, 25, false, false), Some(25));
    }

    #[test]
    fn leave_progress_rounds_the_tail_to_finished() {
        assert_eq!(leave_progress(61_500, Some(120_000), false), Some(61));
        assert_eq!(leave_progress(119_200, Some(120_000), false), Some(-1));
        assert_eq!(leave_progress(5_000, None, false), Some(5));
        assert_eq!(leave_progress(119_200, Some(120_000), true), None);
    }
}
