//! Apple 播放渲染线程（ADR-017，#784）。系统显示时钟与 GL 上下文独立于 UI；
//! UI 只取 IOSurface、同步布局与设置。只在有新帧、弹幕动画、插帧时开启显示时钟。
#![allow(unsafe_code)]
use super::danmaku_gl::DanmakuGl;
use super::interp::InterpHost;
use super::mpv::MpvCore;
use super::pipeline::{self, Pipeline};
use super::{apple_import, apple_native as native, gl};
use player_interp::{Event as InterpEvent, Setting as InterpSetting, Status, Thermal};
use slint::wgpu_30::wgpu;
use std::ffi::{CStr, c_void};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

enum Msg {
    Player(Option<Arc<MpvCore>>),
    Inputs(Inputs),
    Force,
    Interp(InterpMsg),
    Suspend(bool, Sender<()>),
}
/// 每帧都要、但很少变的输入。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Inputs {
    /// 输出的物理像素（播放区尺寸 × 窗口缩放）。
    pub size: (u32, u32),
    /// 有片源（取流回来了，或直播地址给了）。
    pub has_source: bool,
    /// 放大类着色器挂在 mpv 上（插帧的槽要按窗口放大）。
    pub upscale_shaders: bool,
    /// 弹幕的显示条件（播放器就绪、画中画没要求藏）满足时的摆放参数。
    pub overlay: Option<OverlayParams>,
    pub draw_allowed: bool,
    pub max_fps: f32,
    pub pip_ready: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct OverlayParams {
    /// 逻辑 → 物理像素。
    pub scale: f32,
    /// 播放区（纹理）的逻辑高度；叠加层竖直居中于其中（见 `danmaku_overlay::place`）。
    pub surface_height: f32,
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

/// 图层要出的样子：第 `seq` 次请求，SurfaceView 的缓冲尺寸 `size`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LayerTarget {
    pub seq: u64,
    pub size: (u32, u32),
}

struct Shared {
    tick: AtomicBool,
    interval: AtomicU64,
    dirty: AtomicBool,
    render_ready: AtomicBool,
    wants_vsync: AtomicBool,
    status: Mutex<Option<Status>>,
    latest: Mutex<Option<Arc<gl::Buffer>>>,
    ui_wants_frames: AtomicBool,
    redraw_pending: AtomicBool,
    layer_pending: AtomicBool,
    layer_enabled: AtomicBool,
}
impl Shared {
    fn wake(&self) {
        // SAFETY: 原生 run loop / source 在线程初始化握手后常驻，signal / wake 线程安全。
        unsafe { native::kk_apple_wake() };
    }
    fn request_redraw(&self) {
        if !self.redraw_pending.swap(true, Ordering::AcqRel) {
            let _ = slint::invoke_from_event_loop(super::thread_redraw);
        }
    }
}
static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();
// 停帧现场由 UI 日志读取，不必暂停真机调试器；只记录阶段与提交序号。
static DEBUG_STAGE: AtomicU64 = AtomicU64::new(0);
static DEBUG_FRAME: AtomicU64 = AtomicU64::new(0);
pub(super) fn diagnostic_stage(stage: u64) {
    DEBUG_STAGE.store(stage, Ordering::Relaxed);
}
pub(super) fn diagnostic() -> (u64, u64) {
    (
        DEBUG_STAGE.load(Ordering::Relaxed),
        DEBUG_FRAME.load(Ordering::Relaxed),
    )
}
extern "C" fn tick(interval: f64) {
    if let Some(s) = SHARED.get() {
        s.interval.store(interval.to_bits(), Ordering::Release);
        s.tick.store(true, Ordering::Release);
    }
}
pub(super) struct Handle {
    shared: Arc<Shared>,
    tx: Sender<Msg>,
    setting: InterpSetting,
    inputs: Option<Inputs>,
}
impl Handle {
    pub fn spawn(setting: InterpSetting) -> Result<Self, String> {
        let shared = Arc::new(Shared {
            tick: AtomicBool::new(false),
            interval: AtomicU64::new(0),
            dirty: AtomicBool::new(false),
            render_ready: AtomicBool::new(false),
            wants_vsync: AtomicBool::new(false),
            status: Mutex::new(None),
            latest: Mutex::new(None),
            ui_wants_frames: AtomicBool::new(true),
            redraw_pending: AtomicBool::new(false),
            layer_pending: AtomicBool::new(false),
            layer_enabled: AtomicBool::new(false),
        });
        SHARED
            .set(Arc::clone(&shared))
            .map_err(|_| "Apple 渲染线程已经启动")?;
        let (tx, rx) = std::sync::mpsc::channel();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let fonts = slint::fontique_012::shared_collection();
        let render_shared = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("kk-video-apple".into())
            .spawn(move || {
                let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    run(render_shared, rx, setting, fonts, ready_tx);
                }));
                if ran.is_err() {
                    let _ = slint::invoke_from_event_loop(|| {
                        super::thread_render_failed("Apple 渲染线程意外退出".into())
                    });
                }
            })
            .map_err(|e| e.to_string())?;
        ready_rx
            .recv_timeout(Duration::from_secs(3))
            .map_err(|e| e.to_string())??;
        let wake_shared = Arc::clone(&shared);
        crate::danmaku_overlay::install_feed(Box::new(move || {
            wake_shared.dirty.store(true, Ordering::Release);
            wake_shared.wake();
        }));
        Ok(Self {
            shared,
            tx,
            setting,
            inputs: None,
        })
    }
    fn send(&self, msg: Msg) {
        if self.tx.send(msg).is_ok() {
            self.shared.wake();
        }
    }
    pub fn set_player(&self, player: Option<Arc<MpvCore>>) {
        self.send(Msg::Player(player));
    }
    pub fn set_inputs(&mut self, inputs: Inputs) {
        if self.inputs != Some(inputs) {
            self.inputs = Some(inputs);
            self.send(Msg::Inputs(inputs));
        }
    }
    pub fn suspend(&self, on: bool) {
        // 退后台后不许再提交 GLES，等当前帧收尾再返回生命周期回调。
        let (tx, rx) = std::sync::mpsc::channel();
        self.send(Msg::Suspend(on, tx));
        if rx.recv_timeout(Duration::from_secs(2)).is_err() {
            eprintln!("[player] Apple 渲染线程未及时确认前后台切换");
        }
    }
    pub fn surface_size(&self) -> (u32, u32) {
        self.inputs.map_or((0, 0), |i| i.size)
    }
    pub fn force_render(&self) {
        self.send(Msg::Force);
    }
    pub fn interp(&mut self, msg: InterpMsg) {
        // 实际刷新率归本线程的显示时钟。UI 每秒读不到平台值会给 None，
        // 转发它会反复清空 crate 的去抖状态（iOS 不再有主线程 display link）。
        if matches!(msg, InterpMsg::Refresh(_)) {
            return;
        }
        if let InterpMsg::Setting(s) = msg {
            self.setting = s;
        }
        self.send(Msg::Interp(msg));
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
    pub fn set_layer(&mut self, target: Option<LayerTarget>) {
        self.shared
            .layer_enabled
            .store(target.is_some(), Ordering::Release);
        self.shared
            .layer_pending
            .store(target.is_some(), Ordering::Release);
        self.force_render();
    }
    pub fn layer_ready(&self, seq: u64) -> bool {
        // SAFETY: 就绪查询只来自 UI 线程，图层在主线程上安装并常驻。
        unsafe { native::kk_apple_layer_ready(seq) != 0 }
    }
    pub fn set_ui_wants_frames(&self, on: bool) {
        if !on {
            self.shared.layer_pending.store(false, Ordering::Release);
        }
        self.shared.ui_wants_frames.store(on, Ordering::Release);
    }
    pub fn redraw_taken(&self) {
        self.shared.redraw_pending.store(false, Ordering::Release);
    }
    pub fn importer(&self, device: wgpu::Device) -> Importer {
        Importer {
            shared: Arc::clone(&self.shared),
            device,
            held: None,
        }
    }
}
pub(super) struct Importer {
    shared: Arc<Shared>,
    device: wgpu::Device,
    held: Option<Arc<gl::Buffer>>,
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
        match apple_import::import(&self.device, frame.0 as *mut c_void) {
            Ok(image) => {
                self.held = Some(frame);
                Some(image)
            }
            Err(e) => {
                eprintln!("[player] 导入 IOSurface：{e}");
                None
            }
        }
    }
    pub fn release_held(&mut self) {
        self.held = None;
    }
    pub fn after_rendering(&mut self) {}
    pub fn teardown(&mut self) {
        self.held = None;
    }
}
struct Render {
    shared: Arc<Shared>,
    pipe: Pipeline<gl::VideoSurface>,
    player: Option<Arc<MpvCore>>,
    inputs: Option<Inputs>,
    status_at: Instant,
    wants_vsync: bool,
    render_failed: bool,
    suspended: bool,
}
impl Render {
    fn apply(&mut self, msg: Msg) {
        match msg {
            Msg::Player(core) => {
                // render context 先于 mpv 实例释放：MpvRender 自己持有一份 Arc。
                self.pipe.render = None;
                self.shared.render_ready.store(false, Ordering::Release);
                self.render_failed = false;
                self.player = core;
            }
            Msg::Inputs(inputs) => {
                self.suspended = !inputs.draw_allowed;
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
                    InterpMsg::Refresh(hz) => interp.set_display_refresh(hz),
                    InterpMsg::Thermal(t) => interp.set_thermal(t),
                }
                self.publish_status(true);
            }
            Msg::Suspend(on, ack) => {
                self.suspended = on;
                let _ = ack.send(());
            }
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

    fn draw(&mut self, loader: &dyn Fn(&CStr) -> *const c_void) -> Option<Arc<gl::Buffer>> {
        let inputs = self.inputs?;
        let (w, h) = inputs.size;
        if w == 0 || h == 0 || !inputs.has_source {
            return None;
        }
        let player = self.player.clone()?;
        let overlay = inputs.overlay.and_then(|o| {
            let feed = crate::danmaku_overlay::read_feed()?;
            let offset_y = if feed.view_height > 0.0 {
                (o.surface_height - feed.view_height) / 2.0
            } else {
                0.0
            };
            Some(pipeline::Overlay {
                scene: feed.scene(Instant::now()),
                scale: o.scale,
                offset_y,
            })
        });
        self.pipe.frame(pipeline::FrameInput {
            player: &player,
            overlay,
            upscale_shaders: inputs.upscale_shaders,
            loader,
        })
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

fn run(
    shared: Arc<Shared>,
    rx: Receiver<Msg>,
    setting: InterpSetting,
    fonts: slint::fontique_012::fontique::Collection,
    ready: Sender<Result<(), String>>,
) {
    let surface = match gl::VideoSurface::new() {
        Ok(s) => s,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    // SAFETY: 在渲染线程自己的 run loop 安装时钟，所有原生对象随线程常驻。
    if unsafe { native::kk_apple_clock_init(tick) } != 0 {
        let _ = ready.send(Err("Apple 显示时钟建不起来".into()));
        return;
    }
    let wake = Arc::clone(&shared);
    let danmaku = DanmakuGl::new(
        Arc::new(move || {
            wake.dirty.store(true, Ordering::Release);
            wake.wake();
        }),
        fonts,
    );
    let mut state = Render {
        shared,
        pipe: Pipeline::new(InterpHost::new(setting), danmaku),
        player: None,
        inputs: None,
        status_at: Instant::now(),
        wants_vsync: false,
        render_failed: false,
        suspended: false,
    };
    state.pipe.surface = Some(surface);
    let _ = ready.send(Ok(()));
    loop {
        diagnostic_stage(1);
        while let Ok(msg) = rx.try_recv() {
            state.apply(msg);
        }
        let allowed = !state.suspended && state.inputs.is_some_and(|i| i.draw_allowed);
        if allowed {
            diagnostic_stage(2);
            state.ensure_render(&gl::loader);
        }
        if allowed && state.shared.tick.swap(false, Ordering::AcqRel) {
            state.shared.dirty.store(false, Ordering::Release);
            let interval = f64::from_bits(state.shared.interval.load(Ordering::Acquire));
            if interval > 0.0 {
                state
                    .pipe
                    .interp
                    .set_display_refresh(Some((1.0 / interval) as f32));
            }
            state.pipe.interp.on_display_tick();
            state.pipe.danmaku.begin_frame();
            diagnostic_stage(3);
            let drawn = state.draw(&gl::loader);
            diagnostic_stage(4);
            let frame = drawn.or_else(|| {
                state
                    .shared
                    .layer_pending
                    .load(Ordering::Acquire)
                    .then(|| state.shared.latest.lock().ok()?.clone())
                    .flatten()
            });
            if let Some(frame) = frame {
                // SAFETY: frame 保有有效的 CVPixelBuffer，原生显示端自行 retain。
                if state.shared.layer_enabled.load(Ordering::Acquire) {
                    diagnostic_stage(5);
                    unsafe { native::kk_apple_present(frame.0 as *mut c_void) };
                }
                // 共享缓冲期间不再给独立层排队；保留它的最后一帧，等 Slint 的
                // 不透明帧盖上去，避免过早隐藏旧输出造成切换空白。
                #[cfg(target_os = "ios")]
                if state.inputs.is_some_and(|i| i.pip_ready) {
                    diagnostic_stage(6);
                    // SAFETY: UI 线程先建好 PiP 显示层；这里只交帧，不碰 UIKit。
                    unsafe { crate::ios_host::kk_ios_pip_enqueue(frame.0 as *mut c_void) };
                }
                DEBUG_FRAME.fetch_add(1, Ordering::Relaxed);
                if let Ok(mut latest) = state.shared.latest.lock() {
                    *latest = Some(frame);
                }
                if state.shared.ui_wants_frames.load(Ordering::Acquire) {
                    state.shared.request_redraw();
                }
            }
        }
        state.publish_status(false);
        let active = allowed
            && state.player.is_some()
            && state.inputs.is_some_and(|i| i.has_source)
            && (state.pipe.force_render
                || state.shared.dirty.load(Ordering::Acquire)
                || state.pipe.interp.wants_vsync()
                || state.pipe.danmaku.animating()
                || state.shared.layer_pending.load(Ordering::Acquire));
        let rate = if active {
            let max_fps = state.inputs.map_or(60.0, |i| i.max_fps);
            if state.pipe.interp.wants_vsync() {
                state
                    .pipe
                    .interp
                    .setting()
                    .display_link_rate(max_fps, player_interp::policy::FOLLOW_CAP_UNVERIFIED)
            } else {
                max_fps.min(60.0)
            }
        } else {
            0.0
        };
        // SAFETY: 这两个调用只在时钟所属线程执行；wait 会处理 CADisplayLink 与唤醒源。
        unsafe {
            diagnostic_stage(7);
            native::kk_apple_clock_set(rate);
            native::kk_apple_wait();
        }
    }
}

impl Drop for Render {
    fn drop(&mut self) {
        // SAFETY: 仍在时钟所属的渲染线程；异常退出前停止原生回调，不再唤醒旧 run loop。
        unsafe { native::kk_apple_clock_set(0.0) };
        self.pipe.detach_gl();
    }
}
