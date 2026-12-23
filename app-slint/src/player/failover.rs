//! 点播起播连不上时自动换官方备用线路（#1038 A）的宿主侧：计时、探测、重开。
//! 换不换、换哪条是规则，在 `bili_core::cdn_failover`。
//!
//! 只管有候选地址的点播，且只到放出画面为止。换线路只在这一次起播里有效，不改
//! 用户存的 CDN 设置。换视频、换分 P、换清晰度、停播都会作废还没回来的探测。

use std::time::{Duration, Instant};

use bili_core::cdn_failover::{Decision, Failover, OPEN_TIMEOUT, PROBE_TIMEOUT, Reach, Trouble};
use bili_core::play_plan::PlayPlan;
use bili_domain::player::{PlaybackState, PlayerCommand, PlayerFailureKind};

use super::{Core, dispatch, fail, failure_text, start, with_core};

#[derive(Default)]
pub(super) struct Watch {
    /// 正在起播、有别的线路可换时为 `Some`；放出画面后清掉。
    state: Option<Failover>,
    /// 这一档第一次打开的时刻，总耗时从这里算。
    since: Option<Instant>,
    /// 这次打开从哪里起播；画面出来之前重开要从这里重来。
    start_ms: Option<u64>,
    /// 这次打开已经放出过画面。
    shown: bool,
    /// 停表、重新计时就加一，迟到的探测结果据此丢掉。
    token: u64,
    timer: slint::Timer,
}

/// 选好流了：记下这一档的候选，换下上一档的。
pub(super) fn plan(c: &mut Core, plan: &PlayPlan) {
    cancel(c);
    c.failover.state = Failover::new(&plan.candidates);
    c.failover.since = Some(Instant::now());
}

/// 发起了一次打开。
pub(super) fn opened(c: &mut Core, start_ms: Option<u64>) {
    c.failover.start_ms = start_ms;
    c.failover.shown = false;
    wait(c);
}

/// 不再管这次起播：停表，还没回来的探测作废。
pub(super) fn stop(c: &mut Core) {
    cancel(c);
    c.failover.state = None;
}

/// 重开时该从哪里接着播。还没出过画面时播放器报的位置是 0，不能用。
pub(super) fn resume_at(c: &Core) -> Option<u64> {
    if c.failover.shown {
        Some(c.position_ms)
    } else {
        c.failover.start_ms
    }
}

/// 放出画面（或停在画面上）就算起播成功；之前的缓冲仍算在起播里。
pub(super) fn on_state(c: &mut Core, state: PlaybackState) {
    match state {
        PlaybackState::Playing | PlaybackState::Paused | PlaybackState::Ended => {
            c.failover.shown = true;
            stop(c);
        }
        PlaybackState::Buffering | PlaybackState::Opening | PlaybackState::Idle => {}
    }
}

/// 播放器报了失败。返回 `true`：先去探测线路，暂时不报错。
pub(super) fn on_failed(c: &mut Core, kind: PlayerFailureKind) -> bool {
    if c.failover.state.is_none() || Trouble::from_failure(kind).is_none() {
        stop(c);
        return false;
    }
    cancel(c);
    probe(c, Some(kind));
    true
}

fn cancel(c: &mut Core) {
    c.failover.timer.stop();
    c.failover.token = c.failover.token.wrapping_add(1);
}

fn wait(c: &mut Core) {
    cancel(c);
    if c.failover.state.is_none() {
        return;
    }
    c.failover
        .timer
        .start(slint::TimerMode::SingleShot, OPEN_TIMEOUT, || {
            with_core(|c| probe(c, None));
        });
}

/// 每个候选各要一个字节，同时进行，最慢的也不超过 [`PROBE_TIMEOUT`]。
/// `failed` 是播放器报的失败；只是等久了为 `None`。
fn probe(c: &mut Core, failed: Option<PlayerFailureKind>) {
    let Some(state) = &c.failover.state else {
        return;
    };
    let token = c.failover.token;
    let probes: Vec<_> = state
        .targets()
        .into_iter()
        .map(|url| {
            c.rt.spawn(async move {
                let reach = bili_api::cdn_speed::reach(&url, PROBE_TIMEOUT).await;
                (url, reach)
            })
        })
        .collect();
    c.rt.spawn(async move {
        let mut results = Vec::new();
        for probe in probes {
            if let Ok(result) = probe.await {
                results.push(result);
            }
        }
        let _ = slint::invoke_from_event_loop(move || {
            with_core(|c| probed(c, token, failed, &results));
        });
    });
}

fn probed(
    c: &mut Core,
    token: u64,
    failed: Option<PlayerFailureKind>,
    results: &[(String, Reach)],
) {
    if token != c.failover.token {
        return;
    }
    let trouble = failed
        .and_then(Trouble::from_failure)
        .unwrap_or(Trouble::Slow);
    let elapsed = c.failover.since.map_or(Duration::ZERO, |t| t.elapsed());
    let Some(state) = c.failover.state.as_mut() else {
        return;
    };
    let decision = state.decide(trouble, elapsed, |url| {
        results
            .iter()
            .find(|(u, _)| u == url)
            .map_or(Reach::Unreachable, |(_, reach)| *reach)
    });
    match decision {
        Decision::Wait => wait(c),
        Decision::Switch(source) => {
            let at = resume_at(c);
            eprintln!(
                "[player] 线路连不上（{trouble:?}，已等 {} ms），从 {} ms 换备用线路重开",
                elapsed.as_millis(),
                at.unwrap_or(0)
            );
            start(c, source, at);
        }
        Decision::LeaveToPlayer => {
            stop(c);
            // 播放器已经报过失败、只是等着探测结果的，这里补上那条提示。
            if let Some(kind) = failed {
                fail(
                    c,
                    format!("拉流 / 播放失败（播放器）：{}", failure_text(kind)),
                );
            }
        }
        Decision::Rejected(status) => give_up(
            c,
            format!("视频服务器拒绝了请求（HTTP {status}），请重试以重新获取播放地址"),
        ),
        Decision::Exhausted => give_up(
            c,
            "连不上视频服务器，备用线路也试过了。请检查网络后重试".to_owned(),
        ),
    }
}

/// 报错并停掉播放器：它还在连，不停的话迟到的快照会把错误层冲掉。
fn give_up(c: &mut Core, message: String) {
    stop(c);
    c.gate.bump();
    dispatch(c, PlayerCommand::Close);
    fail(c, message);
}
