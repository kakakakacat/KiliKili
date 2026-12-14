//! 字幕宿主（#889 步骤 3，#911）：UI 线程这一侧。
//!
//! 在线（#822，`online_subtitle.rs`）与离线（#652，`download/play.rs`）字幕
//! 选中一条后都交到这里（[`show`]），不再 `sub-add` 给 mpv。这里只维护「挂着
//! 哪条、外观、时钟」，每次变了把快照（`subtitle_overlay::SubtitleFeed`）交给
//! 出帧流水线；哪一刻显示哪一句由出帧那边按自己的时刻查（渲染线程每个
//! vsync 外推时钟，不靠 UI 线程推）。
//!
//! 规则都在 `bili_core`：时间轴与时钟（`subtitle_track`）、外观与摆放
//! （`subtitle_style`）。这里只是把播放器的事件转成对它们的调用：
//!
//! - 播放器快照 → [`on_progress`]（校准时钟）；
//! - seek → [`seeked`]（到 seek 之后的第一个快照前不显示，不残留旧字幕）；
//! - 倍速 → [`set_rate`]；全屏 → [`set_fullscreen`]（换字号档）；
//! - 控制层显隐 → [`set_controls`]（底边距抬到 ≥ 70）；
//! - 安全区 → [`set_safe_area`]（全屏时左右、底边距让开刘海 / 圆角 / Home 条）；
//! - 叠加层尺寸 → [`set_view`]（换行宽度与摆放）；
//! - 停播 / 换视频 → [`close`]。
//!
//! 直播官方实时字幕（#843、#921）也画在这里：哪一刻哪一句由
//! `bili_core::live_subtitle::Timeline` 在 UI 线程决定，结果经 [`show_live`]
//! 作为「常亮的一句」（`SubtitleTrack::still`）交过来，不走视频时钟。
//!
//! 外观设置（`subtitleFontScale` 等）在挂上一条时读一次，同基线「建播放器时
//! 读」的粒度：设置改了下一次挂字幕生效。

use std::cell::RefCell;
use std::sync::Arc;
use std::time::Instant;

use bili_core::subtitle_style::{SafeInsets, SubtitlePrefs};
use bili_core::subtitle_track::{SubtitleTrack, VideoClock};

use slint::ComponentHandle;

use crate::subtitle_overlay::{self, SubtitleFeed, mono_ms};
use crate::{AppWindow, Player};

struct State {
    app: Option<slint::Weak<AppWindow>>,
    track: Option<Arc<SubtitleTrack>>,
    /// 直播实时字幕现在挂着的那句（[`show_live`] 去重用）；点播时为空。
    live_text: String,
    clock: VideoClock,
    prefs: Option<SubtitlePrefs>,
    fullscreen: bool,
    /// 控制层显示中。默认按显示算：播放器没就绪时控制层总是显示的。
    controls: bool,
    view: (f32, f32),
    /// 系统安全区（左、右、下）；只在全屏时参与摆放。
    safe: SafeInsets,
    /// 换条、换外观、seek 一次加一（出帧那边据此在静止时也重画一帧）。
    revision: u64,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<State> = const {
        RefCell::new(State {
            app: None,
            track: None,
            live_text: String::new(),
            clock: VideoClock::new(),
            prefs: None,
            fullscreen: false,
            controls: true,
            view: (0.0, 0.0),
            safe: SafeInsets {
                left: 0.0,
                right: 0.0,
                bottom: 0.0,
            },
            revision: 0,
        })
    };
}

/// 改一下状态；`f` 返回 `true`（变了）时把新快照交给出帧流水线。
fn update(f: impl FnOnce(&mut State) -> bool) {
    let publish = STATE.with(|cell| {
        let mut s = cell.try_borrow_mut().ok()?;
        f(&mut s).then(|| (feed_of(&s), s.app.clone()))
    });
    let Some((feed, app)) = publish else { return };
    // 渲染线程（ADR-017）由交接处的唤醒叫醒；「回调内」出帧要请 Slint 重画。
    if subtitle_overlay::publish_feed(feed)
        && !subtitle_overlay::wake_installed()
        && let Some(app) = app.and_then(|w| w.upgrade())
    {
        app.window().request_redraw();
    }
}

fn feed_of(s: &State) -> Option<SubtitleFeed> {
    let track = s.track.clone()?;
    let prefs = s.prefs?;
    Some(SubtitleFeed {
        track,
        style: prefs.resolve_in(s.fullscreen, s.controls, s.safe),
        clock: s.clock,
        view: s.view,
        revision: s.revision,
    })
}

fn now() -> f64 {
    mono_ms(Instant::now())
}

/// 播放器装好时调一次。
pub fn install(app: &AppWindow) {
    // 安全区的初值：`sync-player-insets` 在窗口建好时就调过一次，那时这边的
    // 回调还没接上，所以这里自己读一次。
    let p = app.global::<Player>();
    let safe = SafeInsets {
        left: p.get_safe_left(),
        right: p.get_safe_right(),
        bottom: p.get_safe_bottom(),
    };
    STATE.with_borrow_mut(|s| {
        s.app = Some(app.as_weak());
        s.safe = safe;
    });
}

/// 挂上一条字幕（`None` = 关掉）。换条立即生效：旧的那句不会再画。
pub fn show(track: Option<Arc<SubtitleTrack>>) {
    update(|s| {
        if track.is_some() {
            s.prefs = Some(SubtitlePrefs::from_settings(
                &crate::store::current_settings(),
            ));
        }
        s.live_text.clear();
        s.track = track;
        s.revision = s.revision.wrapping_add(1);
        true
    });
}

/// 直播实时字幕现在这句（`""` = 不显示）。同一句重复报不重画；外观设置
/// 在从无到有时读一次（同 [`show`]）。
pub fn show_live(text: &str) {
    update(|s| {
        if s.live_text == text {
            return false;
        }
        if s.live_text.is_empty() || s.prefs.is_none() {
            s.prefs = Some(SubtitlePrefs::from_settings(
                &crate::store::current_settings(),
            ));
        }
        text.clone_into(&mut s.live_text);
        let track = SubtitleTrack::still(text);
        s.track = (!track.is_empty()).then(|| Arc::new(track));
        // 每句都是新的一条常亮轨，显示的下标总是 [0]，靠修订号让出帧那边重画。
        s.revision = s.revision.wrapping_add(1);
        true
    });
}

/// 停播、换视频：摘掉字幕，时钟回到没有位置的状态。
pub fn close() {
    update(|s| {
        s.track = None;
        s.live_text.clear();
        s.clock.reset();
        s.revision = s.revision.wrapping_add(1);
        true
    });
}

/// 播放器的一个快照（位置、在不在播）。没挂字幕时也校准，挂上时时钟已经对。
pub fn on_progress(position_ms: u64, playing: bool) {
    update(|s| s.clock.sync(position_ms as f64, playing, now()));
}

/// 发了 seek。
pub fn seeked() {
    update(|s| {
        s.clock.seeked();
        s.revision = s.revision.wrapping_add(1);
        true
    });
}

/// 倍速变了（#399）。
pub fn set_rate(rate: f64) {
    update(|s| {
        s.clock.set_rate(rate, now());
        true
    });
}

/// 进出全屏：字号换档（`subtitleFontScaleFS`）。
pub fn set_fullscreen(on: bool) {
    update(|s| std::mem::replace(&mut s.fullscreen, on) != on);
}

/// 控制层显隐（`Player.controls-shown`）。
pub fn set_controls(on: bool) {
    update(|s| std::mem::replace(&mut s.controls, on) != on);
}

/// 系统安全区变了（`Player.safe-area-changed`，逻辑像素）。
pub fn set_safe_area(left: f32, right: f32, bottom: f32) {
    let safe = SafeInsets {
        left,
        right,
        bottom,
    };
    update(|s| std::mem::replace(&mut s.safe, safe) != safe);
}

/// 叠加层（播放器可见区域）的逻辑尺寸变了（与弹幕的 `view-resized` 同一处报）。
pub fn set_view(width: f32, height: f32) {
    update(|s| std::mem::replace(&mut s.view, (width, height)) != (width, height));
}
