//! 触屏手势（#401）：双击暂停 / 继续，横滑拖进度，竖滑调音量、进出全屏。
//!
//! 只在触屏档（`Theme.touch`，`KK_TOUCH=1` 或 Android / iOS）由 `player.slint`
//! 送触点进来。哪一类手势、像素换成多少秒 / 多少音量都在
//! `bili_domain::player_gesture`，这里只记这次滑动的起点、调播放器、写提示。
//!
//! 左侧竖滑调亮度（所有者在 #940 的 PR 里要求，#952）：Android 改本应用窗口的
//! 亮度、离开播放页时恢复跟随系统（基线 `setApplicationScreenBrightness` /
//! `resetApplicationScreenBrightness`）；iOS 只能改系统亮度（基线同）。桌面没有
//! 调屏幕亮度的接口，`has_brightness` 为假，左侧和基线桌面一样调音量。

use std::cell::RefCell;

use bili_domain::player_gesture::{self, FullscreenSwipe, GesturePrefs, PanKind};
use slint::ComponentHandle;

use super::{clock, set_volume, toggle_fullscreen, toggle_pause, ui, with_core};
use crate::Player;

/// 平台有没有调屏幕亮度的接口（见模块文档）。
const HAS_BRIGHTNESS: bool = cfg!(any(target_os = "android", target_os = "ios"));

/// 当前屏幕亮度，0..1。
#[cfg(target_os = "android")]
fn read_brightness() -> Option<f64> {
    crate::android_host::window_brightness().map(f64::from)
}

#[cfg(target_os = "ios")]
fn read_brightness() -> Option<f64> {
    Some(f64::from(crate::ios_host::screen_brightness()))
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn read_brightness() -> Option<f64> {
    None
}

#[cfg(target_os = "android")]
fn write_brightness(value: f64) {
    crate::android_host::set_window_brightness(value as f32);
}

#[cfg(target_os = "ios")]
fn write_brightness(value: f64) {
    crate::ios_host::set_screen_brightness(value as f32);
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn write_brightness(_value: f64) {}

/// 离开播放页：Android 把窗口亮度还给系统（基线在最后一个播放器销毁时
/// `resetApplicationScreenBrightness`）。iOS 改的是系统亮度，基线不复原，这里也不。
#[cfg(target_os = "android")]
pub(super) fn reset_brightness() {
    if BRIGHTNESS_TOUCHED.with(|t| t.replace(false)) {
        crate::android_host::set_window_brightness(-1.0);
    }
}

#[cfg(not(target_os = "android"))]
pub(super) fn reset_brightness() {
    BRIGHTNESS_TOUCHED.with(|t| t.set(false));
}

struct Pan {
    origin: (f64, f64),
    last: (f64, f64),
    size: (f64, f64),
    kind: Option<PanKind>,
    /// 横滑的目标位置；落进「取消进退」区后清空，松手不 seek。
    seek_ms: Option<i64>,
    /// 中间竖滑已经判过方向，本次滑动不再处理。
    settled: bool,
    /// 亮度滑动的当前值（0..1），判出是亮度时读一次平台亮度，之后在这上面累加。
    brightness: Option<f64>,
    /// 音量滑动的当前值（0..1），同亮度：判出是音量时读一次，之后在这上面累加。
    ///
    /// 不能每次从 `Core.volume` 接着算（#969）：手机上写的是系统音量，系统按档位
    /// 取整（iOS 16 档、Android 15 档）后经音量回调写回 `Core.volume`，下一次
    /// 移动又从取整后的值起算，手指一点点挪，数字就在两档之间来回跳。
    volume: Option<f64>,
    /// 按下时读的手势设置（一次滑动里不变）。
    prefs: GesturePrefs,
}

crate::ui_local::ui_local! {
    static PAN: RefCell<Option<Pan>> = const { RefCell::new(None) };
    /// 这次进播放页之后调过亮度（离开时才需要复原，免得每次离开都发一次 JNI）。
    static BRIGHTNESS_TOUCHED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// 手势偏好：设置页「播放器设置」（#618）存的值。基线在播放器创建时读一次，
/// 这里每次按下时读，改了设置下一次手势就生效。
fn prefs() -> GesturePrefs {
    GesturePrefs::from_settings(&crate::store::current_settings())
}

/// 手指按下。贴边按下的不算滑动（让给系统手势），同基线移动端。
pub(super) fn pan_start(x: f32, y: f32, width: f32, height: f32) {
    let (x, y, w, h) = (
        f64::from(x),
        f64::from(y),
        f64::from(width),
        f64::from(height),
    );
    // 上一次滑动没收到抬起就来了新的按下（两指触摸之类，#969）：先把它挂着的提示
    // 收掉，不然提示就一直留在画面上。
    if PAN
        .with(|p| p.borrow_mut().take())
        .is_some_and(|old| old.kind.is_some())
    {
        hint("");
        hide_level();
    }
    let pan = player_gesture::start_allowed(x, y, w, h).then_some(Pan {
        origin: (x, y),
        last: (x, y),
        size: (w, h),
        kind: None,
        seek_ms: None,
        settled: false,
        brightness: None,
        volume: None,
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
        if pan.kind == Some(PanKind::Brightness) {
            pan.brightness = read_brightness();
            if let Some(b) = pan.brightness {
                level(true, b);
            }
        }
        if pan.kind == Some(PanKind::Volume) {
            pan.volume = with_core(|c| f64::from(c.volume) / 100.0);
            if let Some(v) = pan.volume {
                level(false, v);
            }
        }
        // 判定这一下只定类别，不动（同基线：判出来的那次 update 直接 return）。
        return pan.kind.is_some();
    };
    match kind {
        PanKind::Seek => seek_move(pan, x, y, delta.0),
        PanKind::Volume => {
            if let Some(current) = pan.volume {
                let next = player_gesture::volume_after(current, delta.1, h, 1.0);
                pan.volume = Some(next);
                set_volume((next * 100.0) as f32, true);
                level(false, next);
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
        PanKind::Brightness => {
            if let Some(current) = pan.brightness {
                let next = player_gesture::brightness_after(current, delta.1, h);
                pan.brightness = Some(next);
                write_brightness(next);
                BRIGHTNESS_TOUCHED.with(|t| t.set(true));
                level(true, next);
            }
        }
        // 已判过方向的全屏滑动不再处理。
        PanKind::Fullscreen => {}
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
    // 离开取消区后从当前播放位置接着算（同基线：`seekToPos ?? 当前位置`）。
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
        hide_level();
    }
    if pan.kind == Some(PanKind::Volume) {
        // 滑动期间没收系统的音量回调（见 [`volume_pan_active`]），松手后按系统
        // 实际取整后的值对一次，音量条与下一次滑动的起点才对得上。
        super::resync_system_volume();
    }
    if pan.kind == Some(PanKind::Seek)
        && let Some(target) = pan.seek_ms
    {
        super::seek_to_ms(u64::try_from(target).unwrap_or(0));
    }
}

/// 触屏双击：不论落在哪儿都只暂停 / 继续（#862 去掉了左右分区快退快进）。
pub(super) fn double_tap() {
    toggle_pause();
}

/// 正在竖滑调音量：这期间系统音量回调不写回 `Core.volume`（见 `Pan::volume`）。
pub(super) fn volume_pan_active() -> bool {
    PAN.with(|p| {
        p.borrow()
            .as_ref()
            .is_some_and(|pan| pan.kind == Some(PanKind::Volume))
    })
}

/// 竖滑时的竖直胶囊条（#969）：只画比例，不写数字。`brightness` 区分图标。
fn level(brightness: bool, value: f64) {
    with_core(|c| {
        if let Some(app) = ui(c) {
            let p = app.global::<Player>();
            p.set_level_brightness(brightness);
            p.set_level_value(value.clamp(0.0, 1.0) as f32);
            p.set_level_visible(true);
        }
    });
}

fn hide_level() {
    with_core(|c| {
        if let Some(app) = ui(c) {
            app.global::<Player>().set_level_visible(false);
        }
    });
}

fn hint(text: &str) {
    with_core(|c| {
        if let Some(app) = ui(c) {
            app.global::<Player>().set_gesture_hint(text.into());
        }
    });
}
