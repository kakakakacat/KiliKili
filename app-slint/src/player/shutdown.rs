//! 定时关闭（#648）：把 `ui/shutdown.slint` 的 `Shutdown` 接到
//! `bili_domain::shutdown_timer` 上。规则全在 domain，这里只开计时器、问「在播
//! 吗」、执行暂停 / 退出、刷新面板。
//!
//! 入口在播放器顶栏（视频与直播间共用一个面板，`Player.live` 决定有没有「额外
//! 等待」）；播完时 [`crate::play_all::on_ended`] 先问 [`on_ended`]。
//!
//! 与基线的差异：基线「退出APP」前先报一次「播完」心跳，Slint 还没有心跳上报，
//! 直接退出。

use std::cell::RefCell;
use std::time::{Duration, Instant};

use bili_domain::shutdown_timer::{
    self, Completed, Countdown, Fired, ShutdownAction, ShutdownTimer,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::{AppWindow, Player, Shutdown};

struct State {
    app: slint::Weak<AppWindow>,
    timer: ShutdownTimer,
    /// 到点的计时器。
    deadline: slint::Timer,
    /// 面板开着时每秒刷新倒计时。
    tick: slint::Timer,
    /// 当前面板列出的档位（分钟），下标对应 `Shutdown.options`。
    options: Vec<u32>,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|cell| cell.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn install(app: &AppWindow) {
    STATE.with(|cell| {
        *cell.borrow_mut() = Some(State {
            app: app.as_weak(),
            timer: ShutdownTimer::new(),
            deadline: slint::Timer::default(),
            tick: slint::Timer::default(),
            options: Vec::new(),
        });
    });
    let g = app.global::<Shutdown>();
    let actions: Vec<SharedString> = ShutdownAction::ALL
        .iter()
        .map(|a| a.label().into())
        .collect();
    g.set_actions(ModelRc::new(VecModel::from(actions)));
    g.set_max_hours(i32::try_from(shutdown_timer::PICKER_MAX_HOURS).unwrap_or(24));
    g.set_max_minutes(i32::try_from(shutdown_timer::PICKER_MAX_MINUTES).unwrap_or(59));
    g.on_open(open);
    g.on_close(close);
    g.on_pick(|i| {
        let minutes = with_state(|s| s.options.get(usize::try_from(i).ok()?).copied()).flatten();
        if let Some(m) = minutes {
            // 选了预设就关面板（基线 `Navigator.pop`）。
            close();
            start(m);
        }
    });
    g.on_open_picker(|| {
        with_state(|s| {
            let Some(app) = s.app.upgrade() else { return };
            let (h, m) = shutdown_timer::split_minutes(s.timer.minutes());
            let g = app.global::<Shutdown>();
            g.set_picker_hours(i32::try_from(h).unwrap_or(0));
            g.set_picker_minutes(i32::try_from(m).unwrap_or(0));
            g.set_picker_open(true);
        });
    });
    g.on_picker_done(|ok| {
        let picked = with_state(|s| {
            let app = s.app.upgrade()?;
            let g = app.global::<Shutdown>();
            g.set_picker_open(false);
            ok.then(|| {
                shutdown_timer::picked_minutes(
                    u32::try_from(g.get_picker_hours()).unwrap_or(0),
                    u32::try_from(g.get_picker_minutes()).unwrap_or(0),
                )
            })
        })
        .flatten();
        // 自定义确认后面板不关，只刷新（基线同）。
        if let Some(m) = picked {
            start(m);
        }
    });
    g.on_toggle_wait(|| {
        with_state(|s| {
            s.timer.toggle_wait_until_completed();
            refresh(s);
        });
    });
    g.on_select_action(|i| {
        with_state(|s| {
            if let Some(a) = usize::try_from(i)
                .ok()
                .and_then(|i| ShutdownAction::ALL.get(i))
            {
                s.timer.set_action(*a);
                refresh(s);
            }
        });
    });
}

/// 打开面板（顶栏按钮）。
pub fn open() {
    with_state(|s| {
        let Some(app) = s.app.upgrade() else { return };
        let live = app.global::<Player>().get_live();
        s.timer.open_panel(live);
        let g = app.global::<Shutdown>();
        g.set_live(live);
        g.set_picker_open(false);
        g.set_panel_open(true);
        refresh(s);
        start_tick(s);
    });
}

/// 关面板。播放器关掉（离开详情页 / 直播间）时也调。
pub fn close() {
    with_state(|s| {
        s.tick.stop();
        if let Some(app) = s.app.upgrade() {
            let g = app.global::<Shutdown>();
            g.set_picker_open(false);
            g.set_panel_open(false);
        }
    });
}

/// 停掉计时（音频页关闭时，基线 `shutdownTimerService.reset()`，#653）。
/// 动作与「额外等待」开关保留，不弹提示。
pub fn reset() {
    with_state(|s| {
        s.deadline.stop();
        s.timer.cancel();
        refresh(s);
    });
}

fn start(minutes: u32) {
    let started = with_state(|s| {
        s.deadline.stop();
        let started = s.timer.start(minutes, Instant::now());
        if let Some(delay) = started.delay {
            s.deadline.start(slint::TimerMode::SingleShot, delay, fire);
        }
        refresh(s);
        if s.app
            .upgrade()
            .is_some_and(|a| a.global::<Shutdown>().get_panel_open())
        {
            start_tick(s);
        }
        started.toast
    });
    if let Some(text) = started {
        toast(&text);
    }
}

fn fire() {
    let playing = crate::player::is_playing();
    let Some(fired) = with_state(|s| {
        let fired = s.timer.fire(playing);
        refresh(s);
        fired
    }) else {
        return;
    };
    match fired {
        Fired::Nothing | Fired::Wait => {}
        Fired::Pause => {
            crate::player::pause();
            toast(shutdown_timer::PAUSED_TOAST);
        }
        Fired::Exit => exit_app(),
    }
}

/// 一条播完时先问这里（基线 `isWaiting` → `handleWaiting`）。返回 `true`：
/// 定时关闭接管了，不再按播放顺序接着播。
pub fn on_ended() -> bool {
    let Some(Some(done)) = with_state(|s| {
        let done = s.timer.on_completed();
        if done.is_some() {
            refresh(s);
        }
        done
    }) else {
        return false;
    };
    match done {
        Completed::Paused => toast(shutdown_timer::PAUSED_TOAST),
        Completed::Exit => exit_app(),
    }
    true
}

fn exit_app() {
    let _ = slint::quit_event_loop();
}

fn start_tick(s: &mut State) {
    s.tick
        .start(slint::TimerMode::Repeated, Duration::from_secs(1), || {
            with_state(refresh);
        });
}

fn refresh(s: &mut State) {
    let Some(app) = s.app.upgrade() else { return };
    let g = app.global::<Shutdown>();
    s.options = shutdown_timer::options(s.timer.minutes());
    let labels: Vec<SharedString> = s
        .options
        .iter()
        .map(|m| shutdown_timer::option_label(*m).into())
        .collect();
    g.set_options(ModelRc::new(VecModel::from(labels)));
    let selected = s.options.iter().position(|m| *m == s.timer.minutes());
    g.set_selected(selected.and_then(|i| i32::try_from(i).ok()).unwrap_or(-1));
    g.set_wait_until_completed(s.timer.wait_until_completed());
    let action = ShutdownAction::ALL
        .iter()
        .position(|a| *a == s.timer.action())
        .unwrap_or(0);
    g.set_action_index(i32::try_from(action).unwrap_or(0));
    g.set_countdown(countdown_text(s.timer.countdown(Instant::now())).into());
}

fn countdown_text(c: Option<Countdown>) -> String {
    match c {
        None => String::new(),
        Some(Countdown::Waiting) => shutdown_timer::WAITING_TEXT.to_owned(),
        Some(Countdown::Remaining(secs)) => {
            bili_core::display_format::duration(i64::try_from(secs).unwrap_or(i64::MAX))
        }
    }
}

fn toast(text: &str) {
    if let Some(Some(app)) = with_state(|s| s.app.upgrade()) {
        let raised = app.global::<Player>().get_fullscreen();
        crate::toast::show(&app, text, raised);
    }
}

/// 调试（`KK_NAV`）：`shutdown` 开面板、`shutdown=分钟` 直接设定、
/// `shutdown-fire` 当作到点、`shutdown-wait` 切「额外等待」、
/// `shutdown-action=n`、`shutdown-picker`、`shutdown-end` 当作播完。
pub fn debug_run(app: &AppWindow, action: &str) {
    let g = app.global::<Shutdown>();
    match action {
        "shutdown" => open(),
        "shutdown-fire" => fire(),
        "shutdown-wait" => g.invoke_toggle_wait(),
        "shutdown-picker" => g.invoke_open_picker(),
        "shutdown-end" => {
            eprintln!("[shutdown] on_ended = {}", on_ended());
        }
        _ => {
            if let Some(m) = action
                .strip_prefix("shutdown=")
                .and_then(|m| m.parse().ok())
            {
                start(m);
            } else if let Some(n) = action
                .strip_prefix("shutdown-action=")
                .and_then(|n| n.parse().ok())
            {
                g.invoke_select_action(n);
            }
        }
    }
}

#[cfg(test)]
mod cases {
    use super::*;

    #[test]
    fn countdown_uses_the_player_clock_format() {
        assert_eq!(countdown_text(None), "");
        assert_eq!(
            countdown_text(Some(Countdown::Waiting)),
            "当前播放结束后关闭"
        );
        assert_eq!(countdown_text(Some(Countdown::Remaining(65))), "01:05");
        assert_eq!(
            countdown_text(Some(Countdown::Remaining(3_725))),
            "01:02:05"
        );
    }
}
