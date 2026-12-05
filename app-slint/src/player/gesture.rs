//! 触屏手势（#401）：双击暂停 / 快退快进，横滑拖进度，竖滑调音量、进出全屏。
//!
//! 只在触屏档（`Theme.touch`，`KK_TOUCH=1` 或 Android / iOS）由 `player.slint`
//! 送触点进来。哪一类手势、像素换成多少秒 / 多少音量都在
//! `bili_domain::player_gesture`，这里只记这次滑动的起点、调播放器、写提示。
//!
//! 亮度要调屏幕亮度的平台接口，桌面没有，Android / iOS 宿主还没做，所以
//! 现在 `has_brightness` 恒为假：左侧竖滑和 Flutter 桌面一样调音量。

use std::cell::RefCell;

use bili_domain::player_gesture::{self, DoubleTapAction, FullscreenSwipe, GesturePrefs, PanKind};
use slint::ComponentHandle;

use super::{clock, set_volume, step_seek, toggle_fullscreen, toggle_pause, ui, with_core};
use crate::Player;

/// 平台有没有调屏幕亮度的接口（见模块文档）。
const HAS_BRIGHTNESS: bool = false;

struct Pan {
    origin: (f64, f64),
    last: (f64, f64),
    size: (f64, f64),
    kind: Option<PanKind>,
    /// 横滑的目标位置；落进「取消进退」区后清空，松手不 seek。
    seek_ms: Option<i64>,
    /// 中间竖滑已经判过方向，本次滑动不再处理。
    settled: bool,
    /// 按下时读的手势设置（一次滑动里不变）。
    prefs: GesturePrefs,
}

crate::ui_local::ui_local! {
    static PAN: RefCell<Option<Pan>> = const { RefCell::new(None) };
}

/// 手势偏好：设置页「播放器设置」（#618）存的值。基线在播放器创建时读一次，
/// 这里每次按下 / 双击时读，改了设置下一次手势就生效。
fn prefs() -> GesturePrefs {
    GesturePrefs::from_settings(&crate::store::current_settings())
}

/// 手指按下。贴边按下的不算滑动（让给系统手势），同 Flutter 移动端。
pub(super) fn pan_start(x: f32, y: f32, width: f32, height: f32) {
    let (x, y, w, h) = (
        f64::from(x),
        f64::from(y),
        f64::from(width),
        f64::from(height),
    );
    let pan = player_gesture::start_allowed(x, y, w, h).then_some(Pan {
        origin: (x, y),
        last: (x, y),
        size: (w, h),
        kind: None,
        seek_ms: None,
        settled: false,
        prefs: prefs(),
    });
    PAN.with(|p| *p.borrow_mut() = pan);
}

/// 手指移动。返回这次按下是否已经算滑动（宿主据此取消长按、不当点按）。
pub(super) fn pan_move(x: f32, y: f32) -> bool {
    let (x, y) = (f64::from(x), f64::from(y));
    let Some(mut pan) = PAN.with(|p| p.borrow_mut().take()) else {
        return false;
    };
    let claimed = step(&mut pan, x, y);
    PAN.with(|p| *p.borrow_mut() = Some(pan));
    claimed
}

fn step(pan: &mut Pan, x: f64, y: f64) -> bool {
    let (w, h) = pan.size;
    let delta = (x - pan.last.0, y - pan.last.1);
    pan.last = (x, y);
    let Some(kind) = pan.kind else {
        let (dx, dy) = (x - pan.origin.0, y - pan.origin.1);
        pan.kind = player_gesture::classify(dx, dy, x, w, &pan.prefs, HAS_BRIGHTNESS);
        if pan.kind == Some(PanKind::Seek) {
            pan.seek_ms = with_core(|c| i64::try_from(c.position_ms).unwrap_or(0));
        }
        // 判定这一下只定类别，不动（同 Flutter：判出来的那次 update 直接 return）。
        return pan.kind.is_some();
    };
    match kind {
        PanKind::Seek => seek_move(pan, x, y, delta.0),
        PanKind::Volume => {
            let next = with_core(|c| {
                player_gesture::volume_after(f64::from(c.volume) / 100.0, delta.1, h, 1.0)
            });
            if let Some(v) = next {
                let volume = (v * 100.0) as f32;
                set_volume(volume, true);
                hint(&format!("音量 {}%", volume.round() as i32));
            }
        }
        PanKind::Fullscreen if !pan.settled => {
            let fullscreen =
                with_core(|c| ui(c).is_some_and(|a| a.global::<Player>().get_fullscreen()))
                    .unwrap_or(false);
            if let FullscreenSwipe::Settled { target } = player_gesture::fullscreen_swipe(
                y - pan.origin.1,
                fullscreen,
                pan.prefs.fullscreen_reverse,
            ) {
                pan.settled = true;
                if target.is_some() {
                    toggle_fullscreen();
                }
            }
        }
        // 亮度见模块文档；已判过方向的全屏滑动不再处理。
        PanKind::Fullscreen | PanKind::Brightness => {}
    }
    true
}

fn seek_move(pan: &mut Pan, x: f64, y: f64, dx: f64) {
    let (w, h) = pan.size;
    if player_gesture::in_seek_cancel_zone(x, y, w, h) {
        pan.seek_ms = None;
        hint("松开手指，取消进退");
        return;
    }
    let Some((position_ms, duration_ms)) = with_core(|c| {
        (
            i64::try_from(c.position_ms).unwrap_or(0),
            i64::try_from(c.duration_ms).unwrap_or(0),
        )
    }) else {
        return;
    };
    if duration_ms <= 0 {
        return;
    }
    // 离开取消区后从当前播放位置接着算（同 Flutter：`seekToPos ?? 当前位置`）。
    let current = pan.seek_ms.unwrap_or(position_ms);
    let scale = player_gesture::slide_scale_ms(&pan.prefs, duration_ms);
    let target = player_gesture::seek_target_ms(current, dx, w, scale, duration_ms);
    pan.seek_ms = Some(target);
    hint(&format!(
        "{} / {}",
        clock(u64::try_from(target).unwrap_or(0)),
        clock(u64::try_from(duration_ms).unwrap_or(0))
    ));
}

/// 手指抬起 / 取消：横滑松手才 seek（同进度条）。
pub(super) fn pan_end() {
    let Some(pan) = PAN.with(|p| p.borrow_mut().take()) else {
        return;
    };
    if pan.kind.is_some() {
        hint("");
    }
    if pan.kind == Some(PanKind::Seek)
        && let Some(target) = pan.seek_ms
    {
        super::seek_to_ms(u64::try_from(target).unwrap_or(0));
    }
}

/// 触屏双击：左四分之一快退、右四分之一快进，中间暂停 / 继续。
pub(super) fn double_tap(x: f32, width: f32) {
    match player_gesture::double_tap_action(f64::from(x), f64::from(width), &prefs()) {
        DoubleTapAction::Backward => step_seek(-1),
        DoubleTapAction::Forward => step_seek(1),
        DoubleTapAction::TogglePause => toggle_pause(),
    }
}

fn hint(text: &str) {
    with_core(|c| {
        if let Some(app) = ui(c) {
            app.global::<Player>().set_gesture_hint(text.into());
        }
    });
}
