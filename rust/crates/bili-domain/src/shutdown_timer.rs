//! 定时关闭（基线 `v0.1.0:lib/services/shutdown_timer_service.dart`，#648）。
//!
//! 规则全在这里：可选时长与自定义（时 / 分）、「额外等待视频播放完毕」、到点
//! 动作（暂停 / 退出应用）、提示与倒计时文案。宿主只管真正的计时器、问「现在
//! 是否在播」、执行暂停 / 退出、显示面板。
//!
//! 与基线一样，状态是进程级单例：离开视频页不取消，直播间和视频页共用一份。
//! 时间由宿主传进来（`now`），本模块不读时钟，测试里可以随意快进。

use std::time::{Duration, Instant};

/// 面板里固定的几档（分钟）。0 是「禁用」。基线 `scheduleTimeMinutes`。
pub const PRESET_MINUTES: [u32; 5] = [0, 15, 30, 45, 60];

/// 自定义选择器的小时上限（含）：基线时选择器 25 项（0–24）、分 60 项（0–59）。
pub const PICKER_MAX_HOURS: u32 = 24;
/// 自定义选择器的分钟上限（含）。
pub const PICKER_MAX_MINUTES: u32 = 59;

/// 等待播完时倒计时位置显示的文字（基线 `ShutdownMixin`）。
pub const WAITING_TEXT: &str = "当前播放结束后关闭";
/// 到点暂停后的提示。
pub const PAUSED_TOAST: &str = "定时时间已到，已暂停";
/// 选「禁用」后的提示。
pub const CANCELLED_TOAST: &str = "取消定时关闭";

/// 倒计时结束后做什么（基线 `_ShutdownType`，默认暂停）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShutdownAction {
    #[default]
    Pause,
    Exit,
}

impl ShutdownAction {
    /// 面板上的顺序。
    pub const ALL: [Self; 2] = [Self::Pause, Self::Exit];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Pause => "暂停视频",
            Self::Exit => "退出APP",
        }
    }
}

/// 分钟拆成（时, 分）。
#[must_use]
pub fn split_minutes(minutes: u32) -> (u32, u32) {
    (minutes / 60, minutes % 60)
}

/// 时长文案（基线 `_format`）：60 分钟写「60分钟」，其余按「x小时y分钟」省掉零项。
#[must_use]
pub fn format_minutes(minutes: u32) -> String {
    if minutes == 60 {
        return "60分钟".to_owned();
    }
    match split_minutes(minutes) {
        (h, m) if h > 0 && m > 0 => format!("{h}小时{m}分钟"),
        (h, _) if h > 0 => format!("{h}小时"),
        (_, m) => format!("{m}分钟"),
    }
}

/// 面板里一档的文字：0 是「禁用」。
#[must_use]
pub fn option_label(minutes: u32) -> String {
    if minutes == 0 {
        "禁用".to_owned()
    } else {
        format_minutes(minutes)
    }
}

/// 面板里列出的档位：固定几档加上当前的时长（自定义过的也列出来），去重升序。
#[must_use]
pub fn options(current: u32) -> Vec<u32> {
    let mut v: Vec<u32> = PRESET_MINUTES.to_vec();
    if !v.contains(&current) {
        v.push(current);
    }
    v.sort_unstable();
    v
}

/// 自定义选择器确认后的分钟数（越界的按上限截）。
#[must_use]
pub fn picked_minutes(hours: u32, minutes: u32) -> u32 {
    hours.min(PICKER_MAX_HOURS) * 60 + minutes.min(PICKER_MAX_MINUTES)
}

/// 选了一档之后：提示文字，以及（不是「禁用」时）宿主要开多长的计时器。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Started {
    pub toast: String,
    pub delay: Option<Duration>,
}

/// 计时器到点时宿主要做的事（基线 `_handleShutdown`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fired {
    /// 不在播、动作是暂停：什么也不做。
    Nothing,
    /// 在播且开了「额外等待」：等这一条播完再说（见 [`ShutdownTimer::on_completed`]）。
    Wait,
    /// 暂停播放并提示 [`PAUSED_TOAST`]。
    Pause,
    /// 退出应用（基线退出前先报一次「播完」心跳）。
    Exit,
}

/// 等待中播完时宿主要做的事（基线 `handleWaiting`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Completed {
    /// 不再接着播（不按播放顺序切下一条），提示 [`PAUSED_TOAST`]。
    Paused,
    /// 退出应用。
    Exit,
}

/// 倒计时位置显示什么（基线 `ShutdownMixin._updateCountdownText`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Countdown {
    /// 等这一条播完：显示 [`WAITING_TEXT`]。
    Waiting,
    /// 剩余整秒数（向下取整），宿主按播放器的时长格式显示。
    Remaining(u64),
}

/// 定时关闭的状态（基线 `ShutdownTimerService`）。
#[derive(Clone, Debug, Default)]
pub struct ShutdownTimer {
    minutes: u32,
    action: ShutdownAction,
    wait_until_completed: bool,
    waiting: bool,
    deadline: Option<Instant>,
    /// 计时器开着、还没到点（基线 `_shutdownTimer.isActive`）。
    armed: bool,
}

impl ShutdownTimer {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 当前选中的时长（分钟）；面板里打勾的那一档。
    #[must_use]
    pub fn minutes(&self) -> u32 {
        self.minutes
    }

    #[must_use]
    pub fn action(&self) -> ShutdownAction {
        self.action
    }

    pub fn set_action(&mut self, action: ShutdownAction) {
        self.action = action;
    }

    #[must_use]
    pub fn wait_until_completed(&self) -> bool {
        self.wait_until_completed
    }

    pub fn toggle_wait_until_completed(&mut self) {
        self.wait_until_completed = !self.wait_until_completed;
    }

    /// 计时器开着、还没到点（视频菜单里「剩余 …」的显示条件）。
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.armed
    }

    /// 到点了但在等这一条播完。
    #[must_use]
    pub fn is_waiting(&self) -> bool {
        self.waiting
    }

    /// 打开面板。直播间没有「额外等待」，打开时把它关掉（基线同）。
    pub fn open_panel(&mut self, live: bool) {
        if live {
            self.wait_until_completed = false;
        }
    }

    fn reset(&mut self, minutes: u32) {
        self.deadline = None;
        self.armed = false;
        self.waiting = false;
        self.minutes = minutes;
    }

    /// 停掉计时、不再等播完，时长回到 0（基线 `reset()`：音频页关闭时调）。
    /// 动作与「额外等待」开关保留。
    pub fn cancel(&mut self) {
        self.reset(0);
    }

    /// 选了一档（含自定义确认）。0 是取消。宿主先停掉旧计时器，再按
    /// [`Started::delay`] 开新的，到点调 [`Self::fire`]。
    pub fn start(&mut self, minutes: u32, now: Instant) -> Started {
        self.reset(minutes);
        if minutes == 0 {
            return Started {
                toast: CANCELLED_TOAST.to_owned(),
                delay: None,
            };
        }
        let delay = Duration::from_secs(u64::from(minutes) * 60);
        self.deadline = Some(now + delay);
        self.armed = true;
        Started {
            toast: format!("设置 {} 后定时关闭", format_minutes(minutes)),
            delay: Some(delay),
        }
    }

    /// 计时器到点。`playing`：此刻是否在播（暂停 / 播完 / 没开播放器都不算）。
    pub fn fire(&mut self, playing: bool) -> Fired {
        if !self.armed {
            return Fired::Nothing;
        }
        self.armed = false;
        match self.action {
            ShutdownAction::Pause => {
                if !playing {
                    Fired::Nothing
                } else if self.wait_until_completed {
                    self.waiting = true;
                    Fired::Wait
                } else {
                    self.minutes = 0;
                    Fired::Pause
                }
            }
            ShutdownAction::Exit => {
                if self.wait_until_completed && playing {
                    self.waiting = true;
                    Fired::Wait
                } else {
                    Fired::Exit
                }
            }
        }
    }

    /// 一条播完时宿主先问这里：在等播完就返回要做的事，宿主做完不再按播放
    /// 顺序接着播；不在等返回 `None`，宿主照常处理。
    pub fn on_completed(&mut self) -> Option<Completed> {
        if !self.waiting {
            return None;
        }
        Some(match self.action {
            ShutdownAction::Pause => {
                self.waiting = false;
                self.minutes = 0;
                Completed::Paused
            }
            ShutdownAction::Exit => Completed::Exit,
        })
    }

    /// 倒计时位置的内容；`None` 时不显示（视频菜单里写「已结束」）。
    #[must_use]
    pub fn countdown(&self, now: Instant) -> Option<Countdown> {
        if self.waiting {
            return Some(Countdown::Waiting);
        }
        let deadline = self.deadline?;
        let remaining = deadline.checked_duration_since(now)?;
        if remaining.is_zero() {
            return None;
        }
        Some(Countdown::Remaining(remaining.as_secs()))
    }
}

#[cfg(test)]
mod cases {
    use super::*;

    #[test]
    fn format_matches_the_baseline() {
        assert_eq!(format_minutes(15), "15分钟");
        assert_eq!(format_minutes(60), "60分钟");
        assert_eq!(format_minutes(120), "2小时");
        assert_eq!(format_minutes(90), "1小时30分钟");
        assert_eq!(format_minutes(1), "1分钟");
        assert_eq!(option_label(0), "禁用");
        assert_eq!(option_label(45), "45分钟");
    }

    #[test]
    fn options_add_the_custom_duration_sorted() {
        assert_eq!(options(0), [0, 15, 30, 45, 60]);
        assert_eq!(options(30), [0, 15, 30, 45, 60]);
        assert_eq!(options(20), [0, 15, 20, 30, 45, 60]);
        assert_eq!(options(125), [0, 15, 30, 45, 60, 125]);
    }

    #[test]
    fn picker_bounds_and_split() {
        assert_eq!(picked_minutes(1, 30), 90);
        assert_eq!(picked_minutes(30, 99), 24 * 60 + 59);
        assert_eq!(split_minutes(90), (1, 30));
        assert_eq!(
            ShutdownAction::ALL.map(ShutdownAction::label),
            ["暂停视频", "退出APP"]
        );
    }

    #[test]
    fn start_and_cancel() {
        let now = Instant::now();
        let mut t = ShutdownTimer::new();
        let s = t.start(90, now);
        assert_eq!(s.toast, "设置 1小时30分钟 后定时关闭");
        assert_eq!(s.delay, Some(Duration::from_secs(5400)));
        assert!(t.is_active());
        assert_eq!(t.minutes(), 90);
        assert_eq!(
            t.countdown(now + Duration::from_millis(1500)),
            Some(Countdown::Remaining(5398))
        );
        let s = t.start(0, now);
        assert_eq!(s.toast, CANCELLED_TOAST);
        assert_eq!(s.delay, None);
        assert!(!t.is_active());
        assert_eq!(t.countdown(now), None);
    }

    #[test]
    fn pause_when_playing_clears_the_selection() {
        let now = Instant::now();
        let mut t = ShutdownTimer::new();
        t.start(15, now);
        assert_eq!(t.fire(true), Fired::Pause);
        assert_eq!(t.minutes(), 0);
        assert!(!t.is_active());
        // 到点后倒计时不再显示。
        assert_eq!(t.countdown(now + Duration::from_secs(900)), None);
    }

    #[test]
    fn pause_when_not_playing_keeps_the_selection() {
        let mut t = ShutdownTimer::new();
        t.start(15, Instant::now());
        assert_eq!(t.fire(false), Fired::Nothing);
        assert_eq!(t.minutes(), 15);
        assert!(!t.is_active());
    }

    #[test]
    fn wait_until_completed_then_pause() {
        let now = Instant::now();
        let mut t = ShutdownTimer::new();
        t.toggle_wait_until_completed();
        t.start(15, now);
        assert_eq!(t.fire(true), Fired::Wait);
        assert!(t.is_waiting());
        assert_eq!(t.countdown(now), Some(Countdown::Waiting));
        assert_eq!(t.on_completed(), Some(Completed::Paused));
        assert!(!t.is_waiting());
        assert_eq!(t.minutes(), 0);
        assert_eq!(t.on_completed(), None);
    }

    #[test]
    fn exit_waits_only_while_playing() {
        let mut t = ShutdownTimer::new();
        t.set_action(ShutdownAction::Exit);
        t.start(15, Instant::now());
        assert_eq!(t.fire(true), Fired::Exit);

        t.toggle_wait_until_completed();
        t.start(15, Instant::now());
        assert_eq!(t.fire(false), Fired::Exit);
        t.start(15, Instant::now());
        assert_eq!(t.fire(true), Fired::Wait);
        assert_eq!(t.on_completed(), Some(Completed::Exit));
    }

    #[test]
    fn live_panel_turns_off_waiting() {
        let mut t = ShutdownTimer::new();
        t.toggle_wait_until_completed();
        t.open_panel(false);
        assert!(t.wait_until_completed());
        t.open_panel(true);
        assert!(!t.wait_until_completed());
    }

    #[test]
    fn stale_fire_is_ignored() {
        let mut t = ShutdownTimer::new();
        assert_eq!(t.fire(true), Fired::Nothing);
    }

    #[test]
    fn cancel_keeps_the_action_and_wait_switch() {
        let now = Instant::now();
        let mut t = ShutdownTimer::new();
        t.set_action(ShutdownAction::Exit);
        t.toggle_wait_until_completed();
        t.start(15, now);
        assert_eq!(t.fire(true), Fired::Wait);
        t.cancel();
        assert!(!t.is_waiting());
        assert!(!t.is_active());
        assert_eq!(t.minutes(), 0);
        assert_eq!(t.countdown(now), None);
        assert_eq!(t.action(), ShutdownAction::Exit);
        assert!(t.wait_until_completed());
        assert_eq!(t.fire(true), Fired::Nothing);
    }
}
