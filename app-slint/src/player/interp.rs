//! 插帧（#219）的宿主部分：把 `player_interp` 接到 mpv 与渲染回调上，平台
//! 读数（刷新率、温控）喂进去，文案留在这里。
//!
//! 插不插、插到多少、什么时候回退、`audio-delay` 给多少，全在
//! `player_interp`（AGENTS.md §2）。这里只做：
//!
//! - 渲染回调里按 `player_interp::engine` 模块文档的写法让 mpv 画进槽、合成；
//! - 生命周期（拖动、换片源、前后台、画中画、上下文重建）与倍速转成事件；
//! - 把 crate 要的 `audio-delay` 异步设给 mpv；
//! - 向系统请求刷新率、读温控（Android NDK、iOS `CADisplayLink`，平台调用
//!   本身在 `android_host` / `ios_host`）。
//!
//! 设置是「关闭」且 mpv 上没有残留的 `audio-delay` 时整个模块不参与出帧，
//! 走原来的「有新帧才画」（[`InterpHost::engaged`]）：插帧要求每个 vsync 都
//! 重画，关着的人不该为它多耗电。开着但当前在直通（回退、温控、片源已够快）
//! 时同样只在有新帧时画（[`InterpHost::paces_every_vsync`]，#890）。

use std::ffi::{CStr, c_void};
use std::time::{Duration, Instant};

use player_interp::engine::{SLOT_MAX_PIXELS, slot_size};
use player_interp::{
    Decision, DirectReason, Event, Interpolator, Plan, Presented, Setting, Status,
};

use super::mpv::{MpvCore, MpvRender};
use super::sys::frame_info;

/// 本地存储里的键。取值是 `Setting::key`。
pub(super) const KEY_SETTING: &str = "player.interp";

/// 一个 vsync 里最多收几张源帧：mpv 落后时一次追上，但不无限循环
/// （与 `spikes/slint-mpv` 的实验台相同）。
const MAX_SOURCES_PER_VSYNC: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GlState {
    /// 当前渲染上下文上还没建 GPU 侧（设置关着时不建：省掉着色器编译）。
    Detached,
    Attached,
    /// 建过、失败了（缺扩展、着色器编不过）。这个上下文上不再重试，直到
    /// 上下文重建。插帧整体退回直通，原因写在状态里。
    Failed,
}

pub(super) struct InterpHost {
    engine: Interpolator,
    gl: GlState,
    /// `begin_vsync` 的墙钟起点。
    clock: Instant,
    /// 最后一次设给 mpv 的 `audio-delay`（微秒）。
    applied_delay_us: i64,
    playing: bool,
    background: bool,
    /// 画中画里走原帧率，不用每个 vsync 都画。
    pip: bool,
    /// 视频显示尺寸（mpv 的 `dwidth` / `dheight`，事件线程观察）。
    video: (i32, i32),
    /// 渲染出错只打一次日志，免得每个 vsync 刷屏。
    error_logged: bool,
    /// iOS：上一帧之后 display link 来过（`on_display_tick`）。iOS 上 mpv 交帧、
    /// 弹幕动画等也会催 Slint 重画，屏幕又是 120 Hz，所以画的次数比 display
    /// link 多；只有 display link 之后的那一次算一个 vsync，其余是重复帧。
    tick_pending: bool,
    /// 上一个 vsync 的路线与合成时刻（mpv 时钟）。重复帧沿用它们：同一对、
    /// 同一相位，不推进节奏，也不算进回退控制器的帧间隔与耗时。
    last_plan: Option<Plan>,
    vsync_now: i64,
    /// 这一帧是重复帧。
    repeat: bool,
}

impl InterpHost {
    pub(super) fn new(setting: Setting) -> Self {
        let mut engine = Interpolator::new();
        engine.set_setting(setting);
        // #1046：仅 Windows 的跟随档从 60 向上取均匀档，其他平台保留原上限。
        #[cfg(target_os = "windows")]
        engine
            .controller_mut()
            .set_prefer_at_least_follow_target(true);
        Self {
            engine,
            gl: GlState::Detached,
            clock: Instant::now(),
            applied_delay_us: 0,
            playing: false,
            background: false,
            pip: false,
            video: (0, 0),
            error_logged: false,
            tick_pending: false,
            last_plan: None,
            vsync_now: 0,
            repeat: false,
        }
    }

    pub(super) fn setting(&self) -> Setting {
        self.engine.controller().setting()
    }

    pub(super) fn set_setting(&mut self, setting: Setting) {
        self.engine.set_setting(setting);
    }

    /// 要不要走插帧的出帧流程（包括「关闭」之后把 `audio-delay` 清回 0 的
    /// 那几帧）。
    pub(super) fn engaged(&self) -> bool {
        self.setting() != Setting::Off || self.applied_delay_us != 0
    }

    /// 插帧开着、在播、在前台：向系统请求插帧用的刷新率（Android
    /// `setFrameRate`、Apple display link 的帧率、桌面出帧定时器）。
    ///
    /// 它不随「这一刻在插帧还是直通」变：回退后每 30 秒起会试着升档，
    /// 刷新率跟着来回切的话，每次都要等平台读数去抖，屏幕也可能闪。逐 vsync
    /// 重画看的是 [`Self::paces_every_vsync`]。暂停时不要：没有新源帧，补不出
    /// 东西，白耗电。
    pub(super) fn wants_vsync(&self) -> bool {
        self.setting() != Setting::Off
            && self.playing
            && !self.background
            && !self.pip
            && self.gl != GlState::Failed
    }

    /// 要不要每个 vsync 都重画，即使 mpv 没交新帧（#890 第 4 条）。只有正在
    /// 插帧（或刷新率还没测出来）时要；回退、温控等直通状态下照「有新帧才画」，
    /// 到点升档时 crate 会把它改回 `true`。
    pub(super) fn paces_every_vsync(&self) -> bool {
        self.wants_vsync() && self.engine.wants_every_vsync()
    }

    /// 播放状态变了；从不在播变成在播时返回 `true`（调用方要催一帧，
    /// 连续重画才转得起来）。
    pub(super) fn set_playing(&mut self, playing: bool) -> bool {
        let started = playing && !self.playing;
        self.playing = playing;
        started
    }

    pub(super) fn on_event(&mut self, event: Event, player: Option<&MpvCore>) {
        match event {
            Event::Background => self.background = true,
            Event::Foreground => self.background = false,
            Event::PipEnter => self.pip = true,
            Event::PipExit => self.pip = false,
            _ => {}
        }
        self.engine.on_event(event);
        // 后台与画中画期间不走 `begin_vsync`（Android 后台没有表面，iOS 小窗
        // 走自己的出帧定时器），crate 来不及把延迟改回 0；这里直接清，回来
        // 之后由 crate 重新下发。
        if matches!(event, Event::Background | Event::PipEnter) {
            if self.applied_delay_us != 0 {
                if let Some(player) = player {
                    apply_delay(player, 0);
                }
                self.applied_delay_us = 0;
            }
            self.engine.resend_av_delay();
        }
    }

    /// 新建了 mpv：它的 `audio-delay` 是 0，不是 crate 以为的那个值。
    pub(super) fn player_created(&mut self) {
        self.applied_delay_us = 0;
        self.engine.resend_av_delay();
    }

    pub(super) fn set_speed(&mut self, speed: f64) {
        self.engine.set_speed(speed);
    }

    pub(super) fn set_display_refresh(&mut self, hz: Option<f32>) {
        self.engine.set_display_refresh(hz);
    }

    pub(super) fn set_thermal(&mut self, thermal: player_interp::Thermal) {
        self.engine.set_thermal(thermal);
    }

    pub(super) fn status(&self) -> Status {
        self.engine.status()
    }

    /// 设置开着、当前上下文上还没建 GPU 侧时建一次。调用方保证上下文是
    /// current 的，并且包在 `VideoSurface::guarded` 里（建的时候会改 GL 状态）。
    #[allow(unsafe_code)]
    pub(super) fn ensure_gl(&mut self, loader: &dyn Fn(&CStr) -> *const c_void) {
        if self.setting() == Setting::Off || self.gl != GlState::Detached {
            return;
        }
        // SAFETY: 见函数文档。
        match unsafe { self.engine.attach_gl(loader) } {
            Ok(()) => {
                self.gl = GlState::Attached;
                if let Some(gpu) = self.engine.gpu() {
                    eprintln!("[player] 插帧 GPU 侧已建：{}", gpu.renderer());
                }
            }
            Err(e) => {
                self.gl = GlState::Failed;
                eprintln!("[player] 插帧 GPU 侧建不起来，退回原帧率：{e}");
            }
        }
    }

    /// 渲染上下文要销毁了（上下文仍是 current 的）。环里的纹理随之释放，
    /// 新上下文上重新建，失败过的也再试一次。
    pub(super) fn detach_gl(&mut self) {
        if self.gl == GlState::Attached {
            self.engine.detach_gl();
        } else {
            self.engine.on_event(Event::ContextLost);
        }
        self.gl = GlState::Detached;
    }

    /// iOS 的 display link 刷新了一次：下一次重画算一个 vsync。
    #[cfg_attr(not(target_os = "ios"), allow(dead_code))]
    pub(super) fn on_display_tick(&mut self) {
        self.tick_pending = true;
    }

    /// 每个 vsync 开头：喂 mpv 读数、定这一帧走哪条路。
    pub(super) fn begin(&mut self, player: &MpvCore) -> Plan {
        // iOS 由 display link 定节奏（见 `tick_pending`）；它停着（不在插帧）
        // 时没有 tick，每次重画照常算。
        let paced = cfg!(target_os = "ios") && self.paces_every_vsync();
        if !paced {
            self.last_plan = None;
        }
        self.repeat = false;
        if paced
            && !std::mem::take(&mut self.tick_pending)
            && let Some(plan) = self.last_plan
        {
            self.repeat = true;
            return plan;
        }
        if let Some((w, h)) = player.video_size() {
            self.video = (
                i32::try_from(w).unwrap_or(i32::MAX),
                i32::try_from(h).unwrap_or(i32::MAX),
            );
        }
        self.engine.set_source_fps_hint(player.container_fps());
        let wall_us = i64::try_from(self.clock.elapsed().as_micros()).unwrap_or(i64::MAX);
        let plan = self.engine.begin_vsync(wall_us);
        if paced {
            self.last_plan = Some(plan);
        }
        plan
    }

    /// 直通时 mpv 交了一张新帧：只记时间戳，用来估源帧率。
    pub(super) fn observe_direct(&mut self, render: &MpvRender) {
        let info = render.next_frame_info();
        if info.flags & frame_info::REDRAW == 0 {
            self.engine
                .observe_direct(info.target_time, render.time_us());
        }
    }

    /// 插帧路径的一帧：新源帧画进环，合成输出画进 `fbo`（`size` 是它的像素
    /// 尺寸）。`upscale_shaders`：mpv 上挂着放大类着色器（Anime4K），槽要按
    /// 窗口放大，否则它们不生效（`player_interp::engine::slot_size`）。
    pub(super) fn paint(
        &mut self,
        render: &MpvRender,
        fbo: i32,
        size: (u32, u32),
        upscale_shaders: bool,
        loader: &dyn Fn(&CStr) -> *const c_void,
    ) -> Result<(), String> {
        let out = (
            i32::try_from(size.0).unwrap_or(i32::MAX),
            i32::try_from(size.1).unwrap_or(i32::MAX),
        );
        let direct = || render.render(fbo.unsigned_abs(), size.0, size.1, loader);
        let now = render.time_us();
        // 重复帧按上一个 vsync 的时刻合成，出的是同一张画面。
        let present_now = if self.repeat { self.vsync_now } else { now };
        self.vsync_now = present_now;
        for _ in 0..MAX_SOURCES_PER_VSYNC {
            if !render.has_new_frame() {
                break;
            }
            if self.video.0 <= 0 || self.video.1 <= 0 {
                // 还不知道视频尺寸，槽没法分配：这一帧照直通画。
                return direct();
            }
            let info = render.next_frame_info();
            let redraw = info.flags & frame_info::REDRAW != 0;
            let slot = slot_size(self.video, out, upscale_shaders, SLOT_MAX_PIXELS);
            let target = match self.engine.source_target(slot, redraw) {
                Ok(t) => t,
                Err(e) => {
                    self.log_once(&format!("插帧的源帧槽分配失败：{e}"));
                    return direct();
                }
            };
            render.render(
                target.fbo.unsigned_abs(),
                target.width.unsigned_abs(),
                target.height.unsigned_abs(),
                loader,
            )?;
            self.engine.commit_source(target, info.target_time, now);
        }
        match self.engine.present(fbo, out, present_now) {
            Presented::Frame => Ok(()),
            // 环还空着（刚从直通切过来）：照直通画，不黑屏。
            Presented::Nothing => direct(),
        }
    }

    /// 每个 vsync 结尾：把这一帧插帧段的耗时交给回退控制器，延迟变了就设给 mpv。
    pub(super) fn end(&mut self, cost: Duration, player: &MpvCore) {
        if !self.repeat {
            self.engine
                .end_vsync(i64::try_from(cost.as_micros()).unwrap_or(i64::MAX));
        }
        if let Some(delay_us) = self.engine.take_av_delay_change() {
            if delay_us != self.applied_delay_us {
                apply_delay(player, delay_us);
            }
            self.applied_delay_us = delay_us;
        }
    }

    fn log_once(&mut self, message: &str) {
        if !std::mem::replace(&mut self.error_logged, true) {
            eprintln!("[player] {message}");
        }
    }
}

fn apply_delay(player: &MpvCore, delay_us: i64) {
    if let Err(e) = player.set_audio_delay(delay_us) {
        eprintln!("[player] 设 audio-delay 失败：{e}");
    }
}

/// 菜单里的显示名（文案留在宿主，AGENTS.md §2）。
pub(super) fn label(setting: Setting) -> &'static str {
    match setting {
        Setting::Off => "关闭",
        Setting::FollowDisplay => "跟随屏幕刷新率",
    }
}

/// 底栏按钮上的短名。
pub(super) fn short_label(setting: Setting) -> &'static str {
    match setting {
        Setting::Off => "",
        Setting::FollowDisplay => "跟随",
    }
}

/// 播放信息里的那一行：「目标 60 FPS · 当前 30 FPS」，没在插帧时补上原因。
/// 关闭时为空串（界面不显示）。
pub(super) fn status_text(st: &Status) -> String {
    let Some(target) = st.requested_fps else {
        return String::new();
    };
    let current = st
        .output_fps
        .or(st.source_fps)
        .map_or_else(|| "当前 —".to_owned(), |v| format!("当前 {v:.0} FPS"));
    let line = format!("目标 {target:.0} FPS · {current}");
    match st.decision {
        Decision::Interp(_) => line,
        Decision::Direct(reason) => match reason_text(reason) {
            Some(why) => format!("{line}（{why}）"),
            None => line,
        },
    }
}

fn reason_text(reason: DirectReason) -> Option<&'static str> {
    Some(match reason {
        DirectReason::Off => return None,
        DirectReason::Measuring => "正在测帧率",
        DirectReason::SourceFastEnough => "片源已达到目标",
        DirectReason::DisplayCannotPresent => "当前刷新率下无法均匀呈现",
        DirectReason::Fallback => "掉帧，已回到原帧率",
        DirectReason::Thermal => "设备发热，已回到原帧率",
        DirectReason::Pip => "小窗中",
        DirectReason::Background => "后台",
        DirectReason::GpuUnavailable => "显卡不支持",
    })
}

// ------------------------------------------------------------------ 平台读数

/// 平台报告的屏幕刷新率（Android 刷新率回调、iOS display link 的帧间隔）。
/// 桌面没有：crate 按 vsync 间隔测。
pub(super) fn platform_refresh_hz() -> Option<f32> {
    #[cfg(target_os = "android")]
    {
        crate::android_host::display_refresh_hz()
    }
    #[cfg(target_os = "ios")]
    {
        // 实际刷新率由独立渲染线程每个 tick 直接喂给插帧引擎。
        None
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        None
    }
}

/// 平台温控读数。桌面没有。
pub(super) fn platform_thermal() -> Option<player_interp::Thermal> {
    #[cfg(target_os = "android")]
    {
        crate::android_host::thermal_status().and_then(player_interp::Thermal::from_android_status)
    }
    #[cfg(target_os = "ios")]
    {
        player_interp::Thermal::from_ios_state(crate::ios_host::thermal_state())
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        None
    }
}

/// 按档位向系统请求刷新率。`active` 为假（没在播、关着、在后台）时撤销请求，
/// 交还系统默认策略。桌面不请求。
pub(super) fn platform_request_rate(setting: Setting, follow_cap: f32, active: bool) {
    #[cfg(target_os = "android")]
    {
        let _ = follow_cap;
        let rate = if active {
            setting.preferred_display_rate()
        } else {
            None
        };
        crate::android_host::request_frame_rate(rate);
    }
    #[cfg(target_os = "ios")]
    {
        // Apple 渲染线程自己管理 CADisplayLink，不再让主线程参与出帧节奏。
        let _ = (setting, follow_cap, active);
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let _ = (setting, follow_cap, active);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use player_interp::{Cadence, Thermal};

    fn status(requested: Option<f32>, output: Option<f32>, decision: Decision) -> Status {
        Status {
            setting: Setting::FollowDisplay,
            requested_fps: requested,
            display_hz: Some(60.0),
            source_fps: Some(30.0),
            output_fps: output,
            decision,
            thermal: Thermal::Nominal,
            av_delay_us: 0,
            pairs_measured: 0,
            dup_pairs: 0,
        }
    }

    #[test]
    fn status_line_names_target_and_current() {
        let st = status(
            Some(60.0),
            Some(60.0),
            Decision::Interp(Cadence {
                fps: 60.0,
                divisor: 1,
            }),
        );
        assert_eq!(status_text(&st), "目标 60 FPS · 当前 60 FPS");
    }

    #[test]
    fn direct_says_why_and_falls_back_to_source_rate() {
        let st = status(Some(60.0), None, Decision::Direct(DirectReason::Fallback));
        assert_eq!(
            status_text(&st),
            "目标 60 FPS · 当前 30 FPS（掉帧，已回到原帧率）"
        );
    }

    #[test]
    fn off_shows_nothing() {
        let st = status(None, None, Decision::Direct(DirectReason::Off));
        assert_eq!(status_text(&st), "");
    }

    #[test]
    fn every_setting_has_a_label() {
        for s in Setting::ALL {
            assert!(!label(s).is_empty());
        }
    }
}
