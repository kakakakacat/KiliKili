//! Windows / Linux 的共享 GL 渲染线程（#784）。系统合成仍由 Slint 执行，
//! 出帧、超分、插帧与弹幕脱离 UI；后台无输入时不空转。定时器依据显示刷新率，
//! 不冒充独立系统 vsync；原生窗口图层仍是后续工作。
#![allow(unsafe_code)]
use super::danmaku_gl::{DanmakuGl, WindowPainter};
use super::gl_desktop as gl;
use super::interp::InterpHost;
use super::mpv::MpvCore;
use super::pipeline::{self, Pipeline};
use glow::HasContext;
use glutin::display::GlDisplay;
use player_interp::{Event as InterpEvent, Setting as InterpSetting, Status, Thermal};
use std::ffi::{CStr, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

enum Msg {
    Init(super::desktop_context::Pending),
    Reset(Sender<()>),
    Player(Option<Arc<MpvCore>>),
    Inputs(Inputs),
    Force,
    Interp(InterpMsg),
    Suspend(bool),
    Wake,
    Stop,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Inputs {
    pub size: (u32, u32),
    pub has_source: bool,
    pub upscale_shaders: bool,
    pub overlay: Option<OverlayParams>,
    pub draw_allowed: bool,
    pub refresh_hz: Option<f32>,
    /// 视频与弹幕分开交，由主窗口直接画进窗口（`layer_desktop.rs`）。
    pub split: bool,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct OverlayParams {
    pub scale: f32,
    pub surface_height: f32,
    /// 画弹幕（画中画要求藏弹幕时不画）；字幕不受它管（#889）。
    pub danmaku: bool,
}
pub(super) enum InterpMsg {
    Setting(InterpSetting),
    Event(InterpEvent),
    Playing(bool),
    PlayerCreated,
    Speed(f64),
    Refresh(Option<f32>),
    Thermal(Thermal),
}
struct Shared {
    dirty: AtomicBool,
    render_ready: AtomicBool,
    wants_vsync: AtomicBool,
    status: Mutex<Option<Status>>,
    latest: Mutex<Option<Arc<gl::Frame>>>,
    redraw_pending: AtomicBool,
    tx: Sender<Msg>,
}
impl Shared {
    fn wake(&self) {
        if !self.dirty.swap(true, Ordering::AcqRel) {
            let _ = self.tx.send(Msg::Wake);
        }
    }
    fn request_redraw(&self) {
        if !self.redraw_pending.swap(true, Ordering::AcqRel) {
            let _ = slint::invoke_from_event_loop(super::thread_redraw);
        }
    }
}
pub(super) struct Handle {
    shared: Arc<Shared>,
    setting: InterpSetting,
    inputs: Option<Inputs>,
}
impl Handle {
    pub fn spawn(setting: InterpSetting) -> Result<Self, String> {
        let (tx, rx) = std::sync::mpsc::channel();
        let shared = Arc::new(Shared {
            dirty: AtomicBool::new(false),
            render_ready: AtomicBool::new(false),
            wants_vsync: AtomicBool::new(false),
            status: Mutex::new(None),
            latest: Mutex::new(None),
            redraw_pending: AtomicBool::new(false),
            tx,
        });
        let fonts = slint::fontique_012::shared_collection();
        let worker = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("kk-video-desktop".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    run(worker, rx, setting, fonts)
                }));
                if result.is_err() {
                    let _ = slint::invoke_from_event_loop(|| {
                        super::thread_render_failed("桌面渲染线程意外退出".into())
                    });
                }
            })
            .map_err(|e| e.to_string())?;
        let feed = Arc::clone(&shared);
        crate::danmaku_overlay::install_feed(Box::new(move || feed.wake()));
        let subtitle = Arc::clone(&shared);
        crate::subtitle_overlay::install_wake(Box::new(move || subtitle.wake()));
        Ok(Self {
            shared,
            setting,
            inputs: None,
        })
    }
    fn send(&self, msg: Msg) {
        let _ = self.shared.tx.send(msg);
    }
    pub fn initialize(&self, pending: super::desktop_context::Pending) {
        self.send(Msg::Init(pending));
    }
    pub fn reset(&self) {
        let (tx, rx) = std::sync::mpsc::channel();
        // 原生显示连接属于 UI 窗口。必须先等工作线程释放上下文，才能允许 Slint 销毁连接。
        if self.shared.tx.send(Msg::Reset(tx)).is_ok() {
            let _ = rx.recv();
        }
    }
    pub fn set_player(&self, p: Option<Arc<MpvCore>>) {
        self.send(Msg::Player(p));
    }
    pub fn set_inputs(&mut self, i: Inputs) {
        if self.inputs != Some(i) {
            self.inputs = Some(i);
            self.send(Msg::Inputs(i));
        }
    }
    pub fn suspend(&self, on: bool) {
        self.send(Msg::Suspend(on));
    }
    pub fn surface_size(&self) -> (u32, u32) {
        self.inputs.map_or((0, 0), |i| i.size)
    }
    pub fn force_render(&self) {
        self.send(Msg::Force);
    }
    pub fn interp(&mut self, m: InterpMsg) {
        // 桌面刷新率来自窗口当前显示器；UI 的通用轮询没有读数，不能用 None 清掉它。
        if matches!(m, InterpMsg::Refresh(_)) {
            return;
        }
        if let InterpMsg::Setting(s) = m {
            self.setting = s;
        }
        self.send(Msg::Interp(m));
    }
    pub fn setting(&self) -> InterpSetting {
        self.setting
    }
    pub fn status(&self) -> Option<Status> {
        *self.shared.status.lock().ok()?
    }
    pub fn wants_vsync(&self) -> bool {
        self.shared.wants_vsync.load(Ordering::Acquire)
    }
    pub fn render_ready(&self) -> bool {
        self.shared.render_ready.load(Ordering::Acquire)
    }
    pub fn redraw_taken(&self) {
        self.shared.redraw_pending.store(false, Ordering::Release);
    }
    pub fn importer(&self, gl: glow::Context, painter: Option<WindowPainter>) -> Importer {
        Importer {
            shared: Arc::clone(&self.shared),
            gl,
            painter,
            held: None,
            retired: Vec::new(),
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // UI 已经通过 Reset 撤回共享纹理并释放显示连接上的上下文，退出剩余的消息泵，
        // 避免永久持有 mpv / 弹幕工作线程。崩溃路径的接收端已断开时发送会直接失败。
        self.send(Msg::Stop);
    }
}

pub(super) struct Importer {
    shared: Arc<Shared>,
    gl: glow::Context,
    painter: Option<WindowPainter>,
    held: Option<Arc<gl::Frame>>,
    /// 换下来的帧，连同「最后读它的那次绘制」的栅栏（还没插上时 `None`）。
    retired: Vec<(Arc<gl::Frame>, Option<glow::Fence>)>,
}
impl Importer {
    pub fn take_latest(&mut self) -> Option<slint::Image> {
        let frame = self.shared.latest.lock().ok()?.clone()?;
        if self
            .held
            .as_ref()
            .is_some_and(|old| Arc::ptr_eq(old, &frame))
        {
            return None;
        }
        // SAFETY: 先让本上下文的 GPU 队列等写端的栅栏（不卡 CPU）；重新绑定让共享
        // 对象的修改对读上下文可见。
        let image = super::gl::with_slint_state(&self.gl, |gl| unsafe {
            if let Some(fence) = &frame.fence {
                gl.wait_sync(fence.0, 0, glow::TIMEOUT_IGNORED);
            }
            gl.bind_texture(glow::TEXTURE_2D, Some(frame.video.texture));
            slint::BorrowedOpenGLTextureBuilder::new_gl_2d_rgba_texture(
                frame.video.texture.0,
                frame.video.size.into(),
            )
            .build()
        });
        if let Some(old) = self.held.replace(frame) {
            self.retired.push((old, None));
        }
        Some(image)
    }
    pub fn can_paint(&self) -> bool {
        self.painter.is_some()
    }
    /// 把手上这一帧直接画进窗口；画不了时返回 `false`。
    pub fn paint(&self, surface: [i32; 4], clip: [i32; 4], window_height: i32) -> bool {
        let (Some(painter), Some(frame)) = (&self.painter, &self.held) else {
            return false;
        };
        painter.paint(
            frame.video.texture,
            frame.video.size,
            frame.overlay.as_ref(),
            surface,
            clip,
            window_height,
        );
        true
    }
    pub fn after_rendering(&mut self) {
        // SAFETY: Slint current；旧帧可能还有上一次绘制在读，等栅栏过了才归还纹理池。
        // 只问不等：在这里 finish 会让主线程干等整条 GPU 队列。
        unsafe {
            if !gl::trial("KK_X_FENCE") {
                if !self.retired.is_empty() {
                    self.gl.finish();
                    self.retired.clear();
                }
                return;
            }
            for (_, fence) in &mut self.retired {
                if fence.is_none() {
                    // 命令随后由交换缓冲一起提交。
                    *fence = self.gl.fence_sync(glow::SYNC_GPU_COMMANDS_COMPLETE, 0).ok();
                    if fence.is_none() {
                        self.gl.finish();
                    }
                }
            }
            let gl = &self.gl;
            self.retired.retain(|(_, fence)| {
                let Some(fence) = *fence else { return false };
                let waiting = gl.client_wait_sync(fence, 0, 0) == glow::TIMEOUT_EXPIRED;
                if !waiting {
                    gl.delete_sync(fence);
                }
                waiting
            });
        }
    }
    pub fn teardown(&mut self) {
        // SAFETY: RenderingTeardown 中读端上下文仍 current。
        unsafe {
            self.gl.finish();
            for (_, fence) in self.retired.drain(..) {
                if let Some(fence) = fence {
                    self.gl.delete_sync(fence);
                }
            }
        }
        if let Some(painter) = self.painter.take() {
            painter.delete();
        }
        self.held = None;
    }
}
struct Render {
    shared: Arc<Shared>,
    pipe: Pipeline<gl::Surface>,
    player: Option<Arc<MpvCore>>,
    inputs: Option<Inputs>,
    status_at: Instant,
    wants_vsync: bool,
    render_failed: bool,
    suspended: bool,
    current: Option<super::desktop_context::Current>,
    refresh_hz: f32,
    stopping: bool,
    /// 拆层出帧时最近一张视频：只有弹幕在动时配着新的叠加层再交一次。
    video: Option<Arc<gl::Buffer>>,
}
impl Render {
    fn apply(&mut self, msg: Msg) {
        match msg {
            Msg::Init(pending) => {
                match pending.make_current().and_then(|current| {
                    let gl = super::new_glow(&|name| current.display().get_proc_address(name));
                    let surface = gl::Surface::new(gl)?;
                    self.current = Some(current);
                    self.pipe.surface = Some(surface);
                    Ok(())
                }) {
                    Ok(()) => self.render_failed = false,
                    Err(e) => {
                        let _ =
                            slint::invoke_from_event_loop(move || super::thread_render_failed(e));
                    }
                }
            }
            Msg::Reset(ack) => {
                self.video = None;
                self.pipe.detach_gl();
                self.shared.render_ready.store(false, Ordering::Release);
                if let Ok(mut latest) = self.shared.latest.lock() {
                    *latest = None;
                }
                self.current = None;
                self.render_failed = false;
                let _ = ack.send(());
            }
            Msg::Wake => {}
            Msg::Stop => self.stopping = true,
            Msg::Player(core) => {
                self.video = None;
                // render context 先于 mpv 实例释放：MpvRender 自己持有一份 Arc。
                self.pipe.render = None;
                self.shared.render_ready.store(false, Ordering::Release);
                self.render_failed = false;
                self.player = core;
            }
            Msg::Inputs(inputs) => {
                self.suspended = !inputs.draw_allowed;
                self.refresh_hz = inputs.refresh_hz.unwrap_or(60.0);
                self.pipe.interp.set_display_refresh(inputs.refresh_hz);
                self.pipe.set_size(inputs.size);
                self.pipe.force_render = true;
                self.inputs = Some(inputs);
            }
            Msg::Force => self.pipe.force_render = true,
            Msg::Interp(m) => {
                self.pipe.force_render = true;
                let player = self.player.as_deref();
                let interp = &mut self.pipe.interp;
                match m {
                    InterpMsg::Setting(s) => interp.set_setting(s),
                    InterpMsg::Event(e) => interp.on_event(e, player),
                    InterpMsg::Playing(p) => {
                        interp.set_playing(p);
                    }
                    InterpMsg::PlayerCreated => interp.player_created(),
                    InterpMsg::Speed(s) => interp.set_speed(s),
                    InterpMsg::Refresh(hz) => {
                        self.refresh_hz = hz.filter(|v| v.is_finite() && *v > 0.0).unwrap_or(60.0);
                        interp.set_display_refresh(hz);
                    }
                    InterpMsg::Thermal(t) => interp.set_thermal(t),
                }
                self.publish_status(true);
            }
            Msg::Suspend(on) => self.suspended = on,
        }
    }
    fn ensure_render(&mut self, loader: &dyn Fn(&CStr) -> *const c_void) {
        if self.pipe.render.is_some() || self.render_failed {
            return;
        }
        let Some(core) = self.player.as_ref() else {
            return;
        };
        let on_update = {
            let shared = Arc::clone(&self.shared);
            // mpv 的线程上调，里面不许调 mpv 函数（render.h）。
            Box::new(move || {
                shared.dirty.store(true, Ordering::Release);
                shared.wake();
            })
        };
        match core.create_render(loader, on_update) {
            Ok(render) => {
                self.pipe.render = Some(render);
                self.pipe.force_render = true;
                self.shared.render_ready.store(true, Ordering::Release);
                let _ = slint::invoke_from_event_loop(super::thread_render_ready);
            }
            Err(e) => {
                self.render_failed = true;
                let _ = slint::invoke_from_event_loop(move || super::thread_render_failed(e));
            }
        }
    }

    fn draw(&mut self, loader: &dyn Fn(&CStr) -> *const c_void) -> Option<Arc<gl::Frame>> {
        let inputs = self.inputs?;
        let (w, h) = inputs.size;
        if w == 0 || h == 0 || !inputs.has_source {
            return None;
        }
        let player = self.player.clone()?;
        let overlay = inputs.overlay.and_then(|o| {
            let now = Instant::now();
            let danmaku = o
                .danmaku
                .then(crate::danmaku_overlay::read_feed)
                .flatten()
                .map(|feed| (feed.scene(now), feed.view_height));
            pipeline::Overlay::new(
                danmaku,
                crate::subtitle_overlay::read_feed(),
                now,
                o.scale,
                o.surface_height,
            )
        });
        if let Some(surface) = self.pipe.surface.as_mut() {
            // 叠加层另画时插帧原来就只量提交耗时，保持不变，免得降档门槛跟着动。
            surface.finish_in_draw = self.pipe.interp.engaged() && overlay.is_none();
        }
        let input = pipeline::FrameInput {
            player: &player,
            overlay,
            upscale_shaders: inputs.upscale_shaders,
            loader,
        };
        let (video, overlay) = if inputs.split {
            let split = self.pipe.split_frame(input)?;
            if split.video.is_some() {
                self.video = split.video;
            }
            (self.video.clone()?, split.overlay)
        } else {
            self.video = None;
            (self.pipe.frame(input)?, None)
        };
        let fence = self.pipe.surface.as_mut()?.submit();
        Some(Arc::new(gl::Frame {
            video,
            overlay,
            fence,
        }))
    }

    /// 插帧状态给 UI（播放信息那一行）；`wants_vsync` 变了要让 UI 改向系统请求
    /// 的刷新率。
    fn publish_status(&mut self, now: bool) {
        let wants = self.pipe.interp.wants_vsync();
        if wants != self.wants_vsync {
            self.wants_vsync = wants;
            self.shared.wants_vsync.store(wants, Ordering::Release);
            let _ = slint::invoke_from_event_loop(super::thread_interp_changed);
        }
        if now || self.status_at.elapsed() >= Duration::from_millis(500) {
            self.status_at = Instant::now();
            if let Ok(mut s) = self.shared.status.lock() {
                *s = Some(self.pipe.interp.status());
            }
        }
    }
}

// Windows 默认等待粒度可能超过一个刷新周期。仅在插帧连续出帧时
// 提高本进程的计时精度，暂停、后台及线程退出时配对释放（#1030）。
#[cfg(windows)]
mod timer {
    #[link(name = "winmm")]
    unsafe extern "system" {
        fn timeBeginPeriod(ms: u32) -> u32;
        fn timeEndPeriod(ms: u32) -> u32;
    }

    pub(super) struct Precision(bool);

    impl Precision {
        pub(super) fn request() -> Self {
            // SAFETY: WinMM 接收毫秒值，无外部指针；仅成功时需要归还。
            Self(unsafe { timeBeginPeriod(1) } == 0)
        }
    }

    impl Drop for Precision {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: 与本实例申请的周期相同，且只释放一次。
                unsafe { timeEndPeriod(1) };
            }
        }
    }
}

// 沿用刷新节拍，让绘制和唤醒延迟占用本周期的预算（#1030）。
// 拖慢一整帧或暂停后从本次开画重新计时，避免连续追赶过期帧。
fn next_deadline(previous: Instant, started: Instant, period: Duration) -> Instant {
    let next = previous + period;
    if next <= started {
        started + period
    } else {
        next
    }
}

fn run(
    shared: Arc<Shared>,
    rx: Receiver<Msg>,
    setting: InterpSetting,
    fonts: slint::fontique_012::fontique::Collection,
) {
    let wake = Arc::clone(&shared);
    let danmaku = DanmakuGl::new(Arc::new(move || wake.wake()), fonts);
    let mut state = Render {
        shared,
        pipe: Pipeline::new(InterpHost::new(setting), danmaku),
        player: None,
        inputs: None,
        status_at: Instant::now(),
        wants_vsync: false,
        render_failed: false,
        suspended: false,
        current: None,
        refresh_hz: 60.0,
        stopping: false,
        video: None,
    };
    #[cfg(windows)]
    let mut precision = None;
    let mut deadline = Instant::now();
    loop {
        while let Ok(msg) = rx.try_recv() {
            state.apply(msg);
        }
        if state.stopping {
            break;
        }
        // 当前上下文只在所属线程中访问；loader 的借用不跨消息处理与重建。
        if let Some(display) = state.current.as_ref().map(|c| c.display()) {
            let loader = |name: &CStr| display.get_proc_address(name);
            state.ensure_render(&loader);
            let allowed =
                !state.suspended && state.inputs.is_some_and(|i| i.draw_allowed && i.has_source);
            let started = Instant::now();
            if allowed && started >= deadline {
                state.shared.dirty.store(false, Ordering::Release);
                state.pipe.interp.on_display_tick();
                state.pipe.danmaku.begin_frame();
                if let Some(frame) = state.draw(&loader) {
                    if let Ok(mut latest) = state.shared.latest.lock() {
                        *latest = Some(frame);
                    }
                    state.shared.request_redraw();
                }
                let hz = if state.pipe.interp.wants_vsync() {
                    state.refresh_hz
                } else {
                    state.refresh_hz.min(60.0)
                };
                let period = Duration::from_secs_f64(1.0 / f64::from(hz.clamp(24.0, 240.0)));
                deadline = next_deadline(deadline, started, period);
            }
        }
        state.publish_status(false);
        let active = state.current.is_some()
            && !state.suspended
            && state.player.is_some()
            && state.inputs.is_some_and(|i| i.draw_allowed && i.has_source)
            && (state.pipe.force_render
                || state.shared.dirty.load(Ordering::Acquire)
                || state.pipe.interp.paces_every_vsync()
                || state.pipe.danmaku.animating());
        #[cfg(windows)]
        {
            if active && state.pipe.interp.paces_every_vsync() {
                precision.get_or_insert_with(timer::Precision::request);
            } else {
                precision = None;
            }
        }
        let msg = if active {
            rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .ok()
        } else {
            rx.recv().ok()
        };
        if let Some(msg) = msg {
            state.apply(msg);
        }
    }
}
impl Drop for Render {
    fn drop(&mut self) {
        self.pipe.detach_gl();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_frame_pacing_absorbs_jitter_and_skips_backlog() {
        let start = Instant::now();
        let period = Duration::from_micros(6944);
        let late = start + Duration::from_millis(1);
        let next = next_deadline(start, late, period);
        assert_eq!(next, start + period);
        let finished = late + Duration::from_millis(4);
        assert_eq!(next - finished, Duration::from_micros(1944));

        let resumed = start + Duration::from_secs(2);
        assert_eq!(next_deadline(next, resumed, period), resumed + period);
        assert_eq!(
            next_deadline(start, start + period, period),
            start + period * 2
        );
    }
}
