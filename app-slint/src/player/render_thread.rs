//! Android 的播放渲染线程（ADR-017 决策三，#784）：出帧流水线（mpv → 插帧 →
//! 弹幕，`pipeline.rs`）搬到自己的线程、自己的 EGL 上下文上，Slint 的 UI 线程
//! 卡住时视频照常出帧。
//!
//! ## 输出
//!
//! 每一帧都画进一块 AHardwareBuffer（三块轮换，[`AhbOutput`]），再按 UI 线程定
//! 的模式交出去：
//!
//! - **共享缓冲**：放进交接处（[`Exchange`]），叫 Slint 重画；UI 线程在
//!   `BeforeRendering` 里把它包成纹理贴进播放区（[`Importer`]）。
//! - **图层**：同一块缓冲再 blit 到窗口下方那个 SurfaceView 的 EGL 表面、
//!   `eglSwapBuffers`，不叫 Slint；Slint 那边把播放区清成透明（挖洞）。
//!
//! 图层模式下也照样放进交接处（只是不叫 Slint）：播放器一动，UI 线程当帧
//! 就拿最新那块贴上，切回共享缓冲不黑一帧（ADR-017「先出新的、再撤旧的」）。
//! 多出来的是每帧一次整块 blit；换来的是两种模式共用一条出帧路径、切换不用
//! 等渲染线程。
//!
//! ## 同步
//!
//! 两个 EGL 上下文之间不共享对象，只共享 AHardwareBuffer（各自建 EGLImage）。
//! 写完一块插一道 EGL 栅栏交给读的一方，读完那一方再插一道还回来
//! （`EGL_KHR_fence_sync`，同一显示上的同步对象可以跨上下文等）。三块够用：
//! UI 拿着一块、交接处放着一块、渲染线程画第三块。
//!
//! ## 线程
//!
//! - 渲染线程：自己的 `ALooper` + `AChoreographer` 定节奏（与 UI 线程的
//!   vsync 无关），只在有活要干时才挂下一次帧回调（暂停、没弹幕时不空转）。
//!   **绝不等 UI 线程或 Java UI 线程**：它们会反过来等它（表面销毁的握手）。
//! - UI 线程：只经消息（[`Msg`]，全是值）指挥它，读几样共享的状态（插帧状态、
//!   render context 是否就绪、图层是否就绪）。`Core` 不出 UI 线程。
//! - Java UI 线程：SurfaceView 的表面来去经 [`surface_created`] 等交过来；
//!   `surfaceDestroyed` 要等渲染线程放掉表面才能返回（最多 500 ms）。
//!
//! 线程跟进程同生共死：起一次、不退出（进程结束时一起走）。

// 全是 EGL / NDK / GL 调用；每一处 unsafe 都写了 SAFETY。
#![allow(unsafe_code)]

use std::ffi::{CStr, c_long, c_void};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use glow::HasContext;
use player_interp::{Event as InterpEvent, Setting as InterpSetting, Status, Thermal};

use super::danmaku_gl::{Base, DanmakuGl};
use super::egl_android::{self as egl, Egl, Ptr};
use super::interp::InterpHost;
use super::mpv::MpvCore;
use super::pipeline::{self, Output, Pipeline};

/// 轮换的输出缓冲块数（见模块文档「同步」）。
const SLOTS: usize = 3;
/// 图层就绪要连续上屏几帧：第一帧可能还落在 SurfaceView 挪位之前。
const LAYER_READY_PRESENTS: u32 = 2;
/// `surfaceDestroyed` 最多等渲染线程多久（spike 同值）。
const RELEASE_TIMEOUT: Duration = Duration::from_millis(500);

// ---------------------------------------------------------------- 消息与共享状态

/// UI 线程 → 渲染线程。全是值（ADR-017 决策一）。
pub(super) enum Msg {
    /// 播放器建好（或没了）。render context 在渲染线程上建，建好后经
    /// [`super::thread_render_ready`] 告诉 UI 线程可以 `loadfile` 了。
    Player(Option<Arc<MpvCore>>),
    Inputs(Inputs),
    /// 即使 mpv 没报新帧也重画一次（换片源、超分换档等）。
    Force,
    Interp(InterpMsg),
    /// 图层模式的目标（`None` = 只出共享缓冲）。
    Layer(Option<LayerTarget>),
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
    /// 播放器就绪时叠加层（弹幕、字幕）的摆放参数；弹幕另看 `danmaku`。
    pub overlay: Option<OverlayParams>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct OverlayParams {
    /// 逻辑 → 物理像素。
    pub scale: f32,
    /// 播放区（纹理）的逻辑高度；叠加层竖直居中于其中（见 `danmaku_overlay::place`）。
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

/// 图层要出的样子：第 `seq` 次请求，SurfaceView 的缓冲尺寸 `size`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LayerTarget {
    pub seq: u64,
    pub size: (u32, u32),
}

/// 交出去给 UI 线程的一帧。
struct Published {
    key: u64,
    buffer: Ptr,
    size: (u32, u32),
    /// 写完时插的栅栏；读之前要等。
    fence: Ptr,
}

/// 共享缓冲的交接处。
#[derive(Default)]
struct Exchange {
    /// 最新画好、UI 还没拿走的一块。
    latest: Option<Published>,
    /// UI 用完还回来的：(块, 读完时插的栅栏，可能为空)。
    released: Vec<(u64, Ptr)>,
    /// 渲染线程销毁了的块（尺寸变了）：UI 删掉自己那边的 EGLImage。
    dead: Vec<u64>,
}

// SAFETY: 里面的指针是 AHardwareBuffer 与 EGL 同步对象，都可跨线程用。
unsafe impl Send for Exchange {}

/// SurfaceView 的表面（Java UI 线程写、渲染线程取走）。
struct WindowSlot {
    /// 每次建 / 毁加一。
    generation: u64,
    /// 新建的 ANativeWindow（已 acquire），渲染线程取走后置空。
    window: Ptr,
    /// 渲染线程已放手到哪一代（`surfaceDestroyed` 等它追上）。
    released: u64,
}

// SAFETY: ANativeWindow 可跨线程传递（引用计数对象）。
unsafe impl Send for WindowSlot {}

struct Shared {
    egl: &'static Egl,
    /// 渲染线程的 looper，别的线程据此叫醒它。
    looper: AtomicPtr<c_void>,
    window: Mutex<WindowSlot>,
    window_released: Condvar,
    /// Java 已把 SurfaceView 挪到位的那次请求（`nativeVideoLayerPlaced`）。
    placed: AtomicU64,
    /// mpv 报了新帧（`on_update`，mpv 的线程上调）。
    mpv_update: AtomicBool,
    /// 弹幕快照换了，或工作线程画好了一批小图。
    danmaku_update: AtomicBool,
    render_ready: AtomicBool,
    wants_vsync: AtomicBool,
    status: Mutex<Option<Status>>,
    exchange: Mutex<Exchange>,
    /// UI 在用共享缓冲（没挖洞）：出了新帧要叫 Slint 重画。
    ui_wants_frames: AtomicBool,
    /// 已经叫过 Slint 重画、它还没来取：别再叫（每帧一次 `invoke_from_event_loop`
    /// 堆起来没意义）。
    redraw_pending: AtomicBool,
    /// 图层已就绪的请求号（0 = 没就绪）。
    layer_ready: AtomicU64,
}

impl Shared {
    fn wake(&self) {
        let looper = self.looper.load(Ordering::Acquire);
        if !looper.is_null() {
            // SAFETY: looper 已 acquire、随线程常驻；ALooper_wake 线程安全。
            unsafe { (self.egl.ALooper_wake)(looper) };
        }
    }

    fn request_redraw(&self) {
        if self.redraw_pending.swap(true, Ordering::AcqRel) {
            return;
        }
        let _ = slint::invoke_from_event_loop(super::thread_redraw);
    }
}

static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();

// ---------------------------------------------------------------- UI 线程这一侧

/// UI 线程拿着的句柄：发消息、读共享状态。
pub(super) struct Handle {
    shared: Arc<Shared>,
    tx: Sender<Msg>,
    /// 插帧档位的 UI 侧副本（菜单要读，不必问渲染线程）。
    setting: InterpSetting,
    inputs: Option<Inputs>,
    layer: Option<LayerTarget>,
}

impl Handle {
    /// 起渲染线程。这台机器走不了（API 26 以下、缺 EGL 扩展）时给出原因，
    /// 调用方走「回调内」。
    pub(super) fn spawn(setting: InterpSetting) -> Result<Self, String> {
        if SHARED.get().is_some() {
            return Err("渲染线程已经起过".to_owned());
        }
        let egl = egl::get().map_err(ToOwned::to_owned)?;
        let shared = Arc::new(Shared {
            egl,
            looper: AtomicPtr::new(std::ptr::null_mut()),
            window: Mutex::new(WindowSlot {
                generation: 0,
                window: std::ptr::null_mut(),
                released: 0,
            }),
            window_released: Condvar::new(),
            placed: AtomicU64::new(0),
            mpv_update: AtomicBool::new(false),
            danmaku_update: AtomicBool::new(false),
            render_ready: AtomicBool::new(false),
            wants_vsync: AtomicBool::new(false),
            status: Mutex::new(None),
            exchange: Mutex::new(Exchange::default()),
            ui_wants_frames: AtomicBool::new(true),
            redraw_pending: AtomicBool::new(false),
            layer_ready: AtomicU64::new(0),
        });
        let (tx, rx) = std::sync::mpsc::channel();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        // 弹幕排版用的字体集合只能在 UI 线程上取（读的是当前线程的 Slint 全局
        // 上下文；在渲染线程上调会 panic「platform was initialized in another
        // thread」，渲染线程当场死掉，见 `raster::Rasterizer::new`）。
        let fonts = slint::fontique_012::shared_collection();
        {
            let shared = Arc::clone(&shared);
            std::thread::Builder::new()
                .name("kk-video".to_owned())
                .spawn(move || {
                    // 线程 panic 了 UI 那边不会知道，播放器会一直停在「加载中」：
                    // 至少报一句失败（panic 本身的信息默认钩子已经打进日志）。
                    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        run(&shared, &rx, setting, fonts, &ready_tx);
                    }));
                    if ran.is_err() {
                        let _ = slint::invoke_from_event_loop(|| {
                            super::thread_render_failed("渲染线程意外退出".to_owned());
                        });
                    }
                })
                .map_err(|e| format!("起不来渲染线程：{e}"))?;
        }
        // 等它建好 EGL 上下文：建不起来就退回「回调内」，不留半个渲染线程。
        match ready_rx.recv_timeout(Duration::from_secs(2)) {
            Ok(Ok(())) => {}
            Ok(Err(e)) => return Err(e),
            Err(_) => return Err("渲染线程没有回音".to_owned()),
        }
        let _ = SHARED.set(Arc::clone(&shared));
        {
            let shared = Arc::clone(&shared);
            crate::danmaku_overlay::install_feed(Box::new(move || {
                shared.danmaku_update.store(true, Ordering::Release);
                shared.wake();
            }));
        }
        {
            // 字幕换条、换外观、seek（#889）同样要叫醒渲染线程重合成一帧。
            let shared = Arc::clone(&shared);
            crate::subtitle_overlay::install_wake(Box::new(move || {
                shared.danmaku_update.store(true, Ordering::Release);
                shared.wake();
            }));
        }
        Ok(Self {
            shared,
            tx,
            setting,
            inputs: None,
            layer: None,
        })
    }

    fn send(&self, msg: Msg) {
        if self.tx.send(msg).is_ok() {
            self.shared.wake();
        }
    }

    pub(super) fn set_player(&self, core: Option<Arc<MpvCore>>) {
        self.send(Msg::Player(core));
    }

    pub(super) fn set_inputs(&mut self, inputs: Inputs) {
        if self.inputs != Some(inputs) {
            self.inputs = Some(inputs);
            self.send(Msg::Inputs(inputs));
        }
    }

    pub(super) fn surface_size(&self) -> (u32, u32) {
        self.inputs.map_or((0, 0), |i| i.size)
    }

    pub(super) fn force_render(&self) {
        self.send(Msg::Force);
    }

    pub(super) fn interp(&mut self, msg: InterpMsg) {
        if let InterpMsg::Setting(s) = msg {
            self.setting = s;
        }
        self.send(Msg::Interp(msg));
    }

    pub(super) fn setting(&self) -> InterpSetting {
        self.setting
    }

    pub(super) fn status(&self) -> Option<Status> {
        *self.shared.status.lock().ok()?
    }

    pub(super) fn wants_vsync(&self) -> bool {
        self.shared.wants_vsync.load(Ordering::Acquire)
    }

    pub(super) fn render_ready(&self) -> bool {
        self.shared.render_ready.load(Ordering::Acquire)
    }

    pub(super) fn set_layer(&mut self, target: Option<LayerTarget>) {
        if self.layer != target {
            self.layer = target;
            self.send(Msg::Layer(target));
        }
    }

    /// 第 `seq` 次图层请求已经上屏够了帧，可以挖洞。
    pub(super) fn layer_ready(&self, seq: u64) -> bool {
        seq != 0 && self.shared.layer_ready.load(Ordering::Acquire) == seq
    }

    /// UI 现在要不要共享缓冲的新帧（没挖洞时要）。
    pub(super) fn set_ui_wants_frames(&self, on: bool) {
        self.shared.ui_wants_frames.store(on, Ordering::Release);
    }

    /// Slint 开始画这一帧了：之后出的新帧要再叫它一次。
    pub(super) fn redraw_taken(&self) {
        self.shared.redraw_pending.store(false, Ordering::Release);
    }

    pub(super) fn importer(&self, gl: glow::Context) -> Importer {
        Importer {
            shared: Arc::clone(&self.shared),
            gl,
            images: std::collections::HashMap::new(),
            held: None,
            to_release: Vec::new(),
        }
    }
}

/// UI 线程上、Slint 的 GL 上下文里：把共享缓冲包成纹理交给 Slint。
pub(super) struct Importer {
    shared: Arc<Shared>,
    gl: glow::Context,
    /// 块 → (EGLImage, 纹理)。
    images: std::collections::HashMap<u64, (Ptr, glow::NativeTexture)>,
    /// Slint 正在显示的那一块。
    held: Option<u64>,
    /// 这一帧画完要还回去的块（`AfterRendering` 里插栅栏还）。
    to_release: Vec<u64>,
}

impl Importer {
    /// Slint 的上下文（挖洞时用）。
    pub(super) fn gl(&self) -> &glow::Context {
        &self.gl
    }

    /// `BeforeRendering`：有新帧就拿走、包成 `Image`。上下文 current。
    pub(super) fn take_latest(&mut self) -> Option<slint::Image> {
        let egl = self.shared.egl;
        let (latest, dead) = {
            let mut ex = self.shared.exchange.lock().ok()?;
            (ex.latest.take(), std::mem::take(&mut ex.dead))
        };
        let gl = &self.gl;
        let images = &mut self.images;
        super::gl::with_slint_state(gl, |gl| {
            for key in dead {
                if let Some((image, texture)) = images.remove(&key) {
                    egl.drop_import(gl, image, texture);
                }
            }
        });
        let published = latest?;
        let texture = match self.images.get(&published.key) {
            Some(&(_, texture)) => Some(texture),
            None => {
                let imported =
                    super::gl::with_slint_state(gl, |gl| egl.import(gl, published.buffer));
                match imported {
                    Ok((image, texture)) => {
                        self.images.insert(published.key, (image, texture));
                        Some(texture)
                    }
                    Err(e) => {
                        eprintln!("[player] 共享缓冲包不成纹理：{e}");
                        None
                    }
                }
            }
        };
        // 等渲染线程写完（GPU 侧等，不卡 UI 线程）。
        egl.wait_and_destroy(published.fence);
        if let Some(old) = self.held.replace(published.key) {
            self.to_release.push(old);
        }
        let texture = texture?;
        // SAFETY: 纹理由本结构在 Slint 的上下文里建，活到块被还回去之后；尺寸
        // 与缓冲一致。
        Some(
            unsafe {
                slint::BorrowedOpenGLTextureBuilder::new_gl_2d_rgba_texture(
                    texture.0,
                    published.size.into(),
                )
            }
            .build(),
        )
    }

    /// 挖洞了：手里那块用不着，这一帧画完还回去。
    pub(super) fn release_held(&mut self) {
        if let Some(old) = self.held.take() {
            self.to_release.push(old);
        }
    }

    /// `AfterRendering`：要还的块插一道栅栏还回去。上下文 current。
    pub(super) fn after_rendering(&mut self) {
        if self.to_release.is_empty() {
            return;
        }
        let egl = self.shared.egl;
        let released: Vec<(u64, Ptr)> = self
            .to_release
            .drain(..)
            .map(|key| (key, egl.fence(&self.gl)))
            .collect();
        if let Ok(mut ex) = self.shared.exchange.lock() {
            ex.released.extend(released);
        }
        self.shared.wake();
    }

    /// `RenderingTeardown`：Slint 的上下文要没了（仍 current）。纹理全删，手里
    /// 的块不带栅栏还回去（上下文一销毁，它的命令也就不会再读了）。
    pub(super) fn teardown(&mut self) {
        let egl = self.shared.egl;
        let gl = &self.gl;
        for (_, (image, texture)) in self.images.drain() {
            egl.drop_import(gl, image, texture);
        }
        let mut released: Vec<(u64, Ptr)> = self
            .to_release
            .drain(..)
            .map(|k| (k, std::ptr::null_mut()))
            .collect();
        if let Some(held) = self.held.take() {
            released.push((held, std::ptr::null_mut()));
        }
        if let Ok(mut ex) = self.shared.exchange.lock() {
            ex.released.extend(released);
        }
        self.shared.wake();
    }
}

// ---------------------------------------------------------------- Java UI 线程这一侧

/// `SurfaceHolder.Callback.surfaceCreated`（Java UI 线程）。
///
/// # Safety
/// `window` 是 [`window_from_surface`] 给的（已 acquire、可为空），所有权交给这里。
pub unsafe fn surface_created(window: Ptr) {
    let Some(shared) = SHARED.get() else {
        release_window(window);
        return;
    };
    if let Ok(mut slot) = shared.window.lock() {
        if !slot.window.is_null() {
            // 渲染线程还没取走上一个：用不着了。
            // SAFETY: 由上一次 surface_created 交来、尚未交出。
            unsafe { (shared.egl.ANativeWindow_release)(slot.window) };
        }
        slot.window = window;
        slot.generation += 1;
    }
    shared.wake();
}

/// `surfaceDestroyed`（Java UI 线程）：等渲染线程放掉 EGL 表面才返回——返回
/// 之后就不许再往这个表面画（spike 记录的握手）。
pub fn surface_destroyed() {
    let Some(shared) = SHARED.get() else { return };
    let Ok(mut slot) = shared.window.lock() else {
        return;
    };
    if !slot.window.is_null() {
        // SAFETY: 同上。
        unsafe { (shared.egl.ANativeWindow_release)(slot.window) };
        slot.window = std::ptr::null_mut();
    }
    slot.generation += 1;
    let generation = slot.generation;
    shared.wake();
    let deadline = Instant::now() + RELEASE_TIMEOUT;
    while slot.released < generation {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            eprintln!("[player] 视频图层销毁时渲染线程 500 ms 内没放手");
            break;
        }
        match shared.window_released.wait_timeout(slot, left) {
            Ok((guard, _)) => slot = guard,
            Err(_) => return,
        }
    }
}

/// Java 把 SurfaceView 挪到第 `seq` 次请求的位置了。
pub fn layer_placed(seq: u64) {
    let Some(shared) = SHARED.get() else { return };
    shared.placed.fetch_max(seq, Ordering::AcqRel);
    shared.wake();
}

fn release_window(window: Ptr) {
    if window.is_null() {
        return;
    }
    if let Ok(egl) = egl::get() {
        // SAFETY: 调用方交来的、已 acquire 的窗口。
        unsafe { (egl.ANativeWindow_release)(window) };
    }
}

/// 取 Java 的 `Surface` 对应的 ANativeWindow（已 acquire）。
///
/// # Safety
/// `env` 与 `surface` 是这次 JNI 调用里有效的 `JNIEnv*` 与 `jobject`。
pub unsafe fn window_from_surface(env: *mut c_void, surface: *mut c_void) -> Ptr {
    match egl::get() {
        // SAFETY: env 与 surface 是这次 JNI 调用里有效的指针。
        Ok(egl) => unsafe { (egl.ANativeWindow_fromSurface)(env, surface) },
        Err(_) => std::ptr::null_mut(),
    }
}

// ---------------------------------------------------------------- 渲染线程

struct Vsync {
    fired: AtomicBool,
}

unsafe extern "C" fn on_vsync64(_frame_ns: i64, data: *mut c_void) {
    // SAFETY: data 指向渲染线程栈上的 Vsync，线程常驻；回调只在本线程的 pollOnce 里跑。
    unsafe { &*data.cast::<Vsync>() }
        .fired
        .store(true, Ordering::Release);
}

unsafe extern "C" fn on_vsync(_frame_ns: c_long, data: *mut c_void) {
    // SAFETY: 同上。
    unsafe { &*data.cast::<Vsync>() }
        .fired
        .store(true, Ordering::Release);
}

struct Gl {
    display: Ptr,
    config: Ptr,
    context: Ptr,
    pbuffer: Ptr,
}

fn init_egl(egl: &Egl) -> Result<Gl, String> {
    let display = egl.display;
    let attrs = [
        egl::EGL_RENDERABLE_TYPE,
        egl::EGL_OPENGL_ES3_BIT,
        egl::EGL_SURFACE_TYPE,
        egl::EGL_PBUFFER_BIT | egl::EGL_WINDOW_BIT,
        egl::EGL_RED_SIZE,
        8,
        egl::EGL_GREEN_SIZE,
        8,
        egl::EGL_BLUE_SIZE,
        8,
        egl::EGL_ALPHA_SIZE,
        8,
        egl::EGL_NONE,
    ];
    let mut config = std::ptr::null_mut();
    let mut count = 0;
    // SAFETY: 标准 EGL 初始化；指针都在本函数内有效。
    unsafe {
        if (egl.eglChooseConfig)(display, attrs.as_ptr(), &raw mut config, 1, &raw mut count) == 0
            || count == 0
        {
            return Err(format!("eglChooseConfig 失败 0x{:x}", egl.error()));
        }
        let context = (egl.eglCreateContext)(
            display,
            config,
            std::ptr::null_mut(),
            [egl::EGL_CONTEXT_CLIENT_VERSION, 3, egl::EGL_NONE].as_ptr(),
        );
        if context.is_null() {
            return Err(format!("eglCreateContext 失败 0x{:x}", egl.error()));
        }
        // 视频表面没到手前（以及图层没开时）挂一个 1×1 的 pbuffer：render context
        // 要在 `loadfile` 之前建好（ADR-004 决策三），不能等表面。
        let pbuffer = (egl.eglCreatePbufferSurface)(
            display,
            config,
            [egl::EGL_WIDTH, 1, egl::EGL_HEIGHT, 1, egl::EGL_NONE].as_ptr(),
        );
        if pbuffer.is_null() {
            return Err(format!("eglCreatePbufferSurface 失败 0x{:x}", egl.error()));
        }
        if (egl.eglMakeCurrent)(display, pbuffer, pbuffer, context) == 0 {
            return Err(format!("eglMakeCurrent 失败 0x{:x}", egl.error()));
        }
        Ok(Gl {
            display,
            config,
            context,
            pbuffer,
        })
    }
}

/// 渲染线程尽量排在 UI 线程前面（`THREAD_PRIORITY_DISPLAY`）。spike 里 UI
/// 线程繁忙时视频偶尔丢一个 vsync，成因未定，这是最便宜的一条缓解；系统
/// 不让设也不影响功能。
fn raise_priority() {
    // SAFETY: gettid / setpriority 只作用于本线程。
    let code = unsafe { libc::setpriority(libc::PRIO_PROCESS, libc::gettid() as libc::id_t, -4) };
    if code != 0 {
        eprintln!("[player] 渲染线程提不了优先级（不影响播放）");
    }
}

fn run(
    shared: &Arc<Shared>,
    rx: &Receiver<Msg>,
    setting: InterpSetting,
    fonts: slint::fontique_012::fontique::Collection,
    ready: &Sender<Result<(), String>>,
) {
    let egl = shared.egl;
    let gl_handles = match init_egl(egl) {
        Ok(g) => g,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    raise_priority();
    let loader = |name: &CStr| egl.proc(name);
    // SAFETY: 上下文 current，loader 解析它的函数。
    let new_gl = || unsafe { glow::Context::from_loader_function_cstr(|n| loader(n)) };

    // SAFETY: 本线程第一次 prepare；looper 随线程常驻，acquire 一份给别的线程叫醒用。
    let looper = unsafe { (egl.ALooper_prepare)(0) };
    // SAFETY: 同上。
    unsafe { (egl.ALooper_acquire)(looper) };
    shared.looper.store(looper, Ordering::Release);
    // SAFETY: 本线程已有 looper。
    let choreographer = unsafe { (egl.AChoreographer_getInstance)() };
    if choreographer.is_null() {
        let _ = ready.send(Err("AChoreographer_getInstance 为空".to_owned()));
        return;
    }
    let _ = ready.send(Ok(()));

    let danmaku_wake: Arc<dyn Fn() + Send + Sync> = {
        let shared = Arc::clone(shared);
        Arc::new(move || {
            shared.danmaku_update.store(true, Ordering::Release);
            shared.wake();
        })
    };
    let mut state = Render {
        shared: Arc::clone(shared),
        gl: gl_handles,
        pipe: Pipeline::new(
            InterpHost::new(setting),
            DanmakuGl::new(danmaku_wake, fonts),
        ),
        player: None,
        inputs: None,
        layer: None,
        window: None,
        window_generation: 0,
        presents: 0,
        last: None,
        status_at: Instant::now(),
        wants_vsync: false,
        render_failed: false,
    };
    state.pipe.surface = Some(AhbOutput::new(new_gl(), egl, Arc::clone(shared)));

    let vsync = Vsync {
        fired: AtomicBool::new(false),
    };
    let vsync_ptr = (&raw const vsync).cast_mut().cast::<c_void>();
    let mut callback_pending = false;
    loop {
        // SAFETY: 本线程的 looper；帧回调在里面派发。
        unsafe {
            (egl.ALooper_pollOnce)(
                -1,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        while let Ok(msg) = rx.try_recv() {
            state.apply(msg);
        }
        state.sync_window();
        if vsync.fired.swap(false, Ordering::AcqRel) {
            callback_pending = false;
            state.frame(&loader);
        }
        if !callback_pending && state.needs_frame() {
            callback_pending = true;
            // SAFETY: vsync 活到线程结束（线程不退出）；回调只在本线程的 pollOnce 里跑。
            unsafe {
                match (
                    egl.AChoreographer_postFrameCallback64,
                    egl.AChoreographer_postFrameCallback,
                ) {
                    (Some(post), _) => post(choreographer, on_vsync64, vsync_ptr),
                    (None, Some(post)) => post(choreographer, on_vsync, vsync_ptr),
                    (None, None) => callback_pending = false,
                }
            }
        }
    }
}

/// 视频图层的 EGL 窗口表面。
struct LayerWindow {
    native: Ptr,
    surface: Ptr,
}

struct Render {
    shared: Arc<Shared>,
    gl: Gl,
    pipe: Pipeline<AhbOutput>,
    player: Option<Arc<MpvCore>>,
    inputs: Option<Inputs>,
    layer: Option<LayerTarget>,
    window: Option<LayerWindow>,
    window_generation: u64,
    /// 当前图层请求下、表面到位之后已经上屏了几帧。
    presents: u32,
    /// 最近画好的那一块（图层就绪前没新帧时拿它补上屏）。
    last: Option<u64>,
    status_at: Instant,
    wants_vsync: bool,
    /// 这个播放器上 render context 建不起来：不再每帧重试。
    render_failed: bool,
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
                self.pipe.set_size(inputs.size);
                self.inputs = Some(inputs);
            }
            Msg::Force => self.pipe.force_render = true,
            Msg::Interp(m) => {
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
            Msg::Layer(target) => {
                if target != self.layer {
                    self.layer = target;
                    self.presents = 0;
                    self.shared.layer_ready.store(0, Ordering::Release);
                }
            }
        }
    }

    /// SurfaceView 的表面换了代：放掉旧的 EGL 表面，接上新的。
    fn sync_window(&mut self) {
        let egl = self.shared.egl;
        let Ok(mut slot) = self.shared.window.lock() else {
            return;
        };
        if slot.generation == self.window_generation {
            return;
        }
        self.window_generation = slot.generation;
        if let Some(old) = self.window.take() {
            // SAFETY: 先换回 pbuffer，再销毁旧表面、放掉窗口。
            unsafe {
                (egl.eglMakeCurrent)(
                    self.gl.display,
                    self.gl.pbuffer,
                    self.gl.pbuffer,
                    self.gl.context,
                );
                (egl.eglDestroySurface)(self.gl.display, old.surface);
                (egl.ANativeWindow_release)(old.native);
            }
        }
        self.presents = 0;
        self.shared.layer_ready.store(0, Ordering::Release);
        let native = std::mem::replace(&mut slot.window, std::ptr::null_mut());
        if !native.is_null() {
            // SAFETY: native 已 acquire；与上下文同一 config。
            let surface = unsafe {
                (egl.eglCreateWindowSurface)(
                    self.gl.display,
                    self.gl.config,
                    native,
                    [egl::EGL_NONE].as_ptr(),
                )
            };
            if surface.is_null() {
                eprintln!("[player] 视频图层的 EGL 表面建不起来 0x{:x}", egl.error());
                // SAFETY: 同上。
                unsafe { (egl.ANativeWindow_release)(native) };
            } else {
                // SAFETY: 新表面与上下文同一 config。
                unsafe {
                    (egl.eglMakeCurrent)(self.gl.display, surface, surface, self.gl.context);
                    // 节奏由 choreographer 定，swap 不再等 vsync。
                    (egl.eglSwapInterval)(self.gl.display, 0);
                }
                self.window = Some(LayerWindow { native, surface });
            }
        }
        slot.released = slot.generation;
        self.shared.window_released.notify_all();
    }

    fn needs_frame(&self) -> bool {
        let pending_render =
            self.player.is_some() && self.pipe.render.is_none() && !self.render_failed;
        let layer_pending = self.layer.is_some()
            && self.window.is_some()
            && self.last.is_some()
            && self.presents < LAYER_READY_PRESENTS;
        pending_render
            || self.shared.mpv_update.load(Ordering::Acquire)
            || self.pipe.force_render
            || self.shared.danmaku_update.load(Ordering::Acquire)
            || self.pipe.interp.paces_every_vsync()
            || self.pipe.danmaku.animating()
            || layer_pending
            || self
                .pipe
                .surface
                .as_ref()
                .is_some_and(AhbOutput::has_released)
    }

    fn frame(&mut self, loader: &dyn Fn(&CStr) -> *const c_void) {
        if let Some(out) = self.pipe.surface.as_mut() {
            out.collect();
        }
        self.ensure_render(loader);
        self.shared.mpv_update.store(false, Ordering::Release);
        self.shared.danmaku_update.store(false, Ordering::Release);
        self.pipe.danmaku.begin_frame();
        let drawn = self.draw(loader);
        if let Some(key) = drawn {
            self.last = Some(key);
            if let Some(out) = self.pipe.surface.as_mut() {
                out.publish(key);
            }
            if self.shared.ui_wants_frames.load(Ordering::Acquire) {
                self.shared.request_redraw();
            }
        }
        self.present(drawn);
        self.publish_status(false);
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
                shared.mpv_update.store(true, Ordering::Release);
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

    fn draw(&mut self, loader: &dyn Fn(&CStr) -> *const c_void) -> Option<u64> {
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
        self.pipe.frame(pipeline::FrameInput {
            player: &player,
            overlay,
            upscale_shaders: inputs.upscale_shaders,
            loader,
        })
    }

    /// 图层模式：把这一帧（没有新帧时，就绪前补上最近那一帧）blit 到 SurfaceView
    /// 的表面上屏。
    fn present(&mut self, drawn: Option<u64>) {
        let Some(target) = self.layer else { return };
        let Some(window) = self.window.as_ref() else {
            return;
        };
        let key = match drawn {
            Some(k) => k,
            None if self.presents < LAYER_READY_PRESENTS => match self.last {
                Some(k) => k,
                None => return,
            },
            None => return,
        };
        let egl = self.shared.egl;
        let (mut sw, mut sh) = (0, 0);
        // SAFETY: 表面有效；出参是本地变量。
        unsafe {
            (egl.eglQuerySurface)(self.gl.display, window.surface, egl::EGL_WIDTH, &raw mut sw);
            (egl.eglQuerySurface)(
                self.gl.display,
                window.surface,
                egl::EGL_HEIGHT,
                &raw mut sh,
            );
        }
        let Some(out) = self.pipe.surface.as_ref() else {
            return;
        };
        if let Err(e) = out.blit_to_window(key, (sw, sh)) {
            eprintln!("[player] 视频图层上屏失败：{e}");
            return;
        }
        // SAFETY: 表面与上下文 current（sync_window 里设的）。
        if unsafe { (egl.eglSwapBuffers)(self.gl.display, window.surface) } == 0 {
            eprintln!("[player] eglSwapBuffers 失败 0x{:x}", egl.error());
            return;
        }
        // 就绪的条件：Java 已把 SurfaceView 挪到这次请求的位置，缓冲尺寸也对上了，
        // 之后又上屏了够数的帧。
        let placed = self.shared.placed.load(Ordering::Acquire) >= target.seq;
        let sized = u32::try_from(sw).ok() == Some(target.size.0)
            && u32::try_from(sh).ok() == Some(target.size.1);
        if placed && sized && self.presents < LAYER_READY_PRESENTS {
            self.presents += 1;
            if self.presents == LAYER_READY_PRESENTS {
                self.shared.layer_ready.store(target.seq, Ordering::Release);
                let _ = slint::invoke_from_event_loop(super::thread_redraw);
            }
        }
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

// ---------------------------------------------------------------- 输出：AHardwareBuffer 轮换

#[derive(Debug, Clone, Copy, PartialEq)]
enum SlotState {
    /// 空着；带着 UI 读完时插的栅栏（可能为空）。
    Free(Ptr),
    Drawing,
    /// 在交接处等 UI 来拿。
    Latest,
    /// UI 拿走了（可能正贴着）。
    Ui,
}

struct Slot {
    key: u64,
    buffer: Ptr,
    image: Ptr,
    texture: glow::NativeTexture,
    fbo: glow::NativeFramebuffer,
    size: (u32, u32),
    state: SlotState,
}

/// 流水线的输出端：画进 AHardwareBuffer。
struct AhbOutput {
    gl: glow::Context,
    egl: &'static Egl,
    shared: Arc<Shared>,
    slots: Vec<Slot>,
    next_key: u64,
    base: Option<Base>,
}

impl AhbOutput {
    fn new(gl: glow::Context, egl: &'static Egl, shared: Arc<Shared>) -> Self {
        Self {
            gl,
            egl,
            shared,
            slots: Vec::new(),
            next_key: 1,
            base: None,
        }
    }

    fn has_released(&self) -> bool {
        self.shared
            .exchange
            .lock()
            .is_ok_and(|ex| !ex.released.is_empty())
    }

    /// 收回 UI 还回来的块；UI 从交接处拿走的标成 `Ui`。
    fn collect(&mut self) {
        let Ok(mut ex) = self.shared.exchange.lock() else {
            return;
        };
        let latest = ex.latest.as_ref().map(|p| p.key);
        for slot in &mut self.slots {
            if slot.state == SlotState::Latest && latest != Some(slot.key) {
                slot.state = SlotState::Ui;
            }
        }
        for (key, fence) in std::mem::take(&mut ex.released) {
            match self.slots.iter_mut().find(|s| s.key == key) {
                Some(slot) => slot.state = SlotState::Free(fence),
                None => self.egl.destroy_sync(fence),
            }
        }
    }

    /// 画好的这块放进交接处；交接处原来那块 UI 没拿，直接回到空闲。
    fn publish(&mut self, key: u64) {
        let Some(index) = self.slots.iter().position(|s| s.key == key) else {
            return;
        };
        let fence = self.egl.fence(&self.gl);
        let published = Published {
            key,
            buffer: self.slots[index].buffer,
            size: self.slots[index].size,
            fence,
        };
        let replaced = match self.shared.exchange.lock() {
            Ok(mut ex) => ex.latest.replace(published),
            Err(_) => {
                self.egl.destroy_sync(fence);
                return;
            }
        };
        self.slots[index].state = SlotState::Latest;
        if let Some(old) = replaced {
            self.egl.destroy_sync(old.fence);
            if let Some(slot) = self.slots.iter_mut().find(|s| s.key == old.key) {
                // 只有本线程写过、读过它（blit），同一上下文里按序执行，不用栅栏。
                slot.state = SlotState::Free(std::ptr::null_mut());
            }
        }
    }

    /// 挑一块空闲的、尺寸对的；没有就新建（尺寸不对的空闲块先销毁）。
    fn acquire(&mut self, size: (u32, u32)) -> Result<usize, String> {
        if let Some(i) = self
            .slots
            .iter()
            .position(|s| matches!(s.state, SlotState::Free(_)) && s.size == size)
        {
            return Ok(i);
        }
        if let Some(i) = self
            .slots
            .iter()
            .position(|s| matches!(s.state, SlotState::Free(_)))
        {
            let slot = self.slots.swap_remove(i);
            self.destroy(slot);
        }
        if self.slots.len() >= SLOTS {
            return Err("没有空闲的输出缓冲".to_owned());
        }
        let slot = self.allocate(size)?;
        self.slots.push(slot);
        Ok(self.slots.len() - 1)
    }

    fn allocate(&mut self, size: (u32, u32)) -> Result<Slot, String> {
        let egl = self.egl;
        let desc = egl::AHardwareBufferDesc {
            width: size.0,
            height: size.1,
            layers: 1,
            format: egl::AHARDWAREBUFFER_FORMAT_R8G8B8A8_UNORM,
            usage: egl::AHARDWAREBUFFER_USAGE_GPU_SAMPLED_IMAGE
                | egl::AHARDWAREBUFFER_USAGE_GPU_COLOR_OUTPUT,
            ..Default::default()
        };
        let mut buffer = std::ptr::null_mut();
        // SAFETY: desc 与出参都是本地变量。
        let code = unsafe { (egl.AHardwareBuffer_allocate)(&raw const desc, &raw mut buffer) };
        if code != 0 || buffer.is_null() {
            return Err(format!("AHardwareBuffer_allocate 失败（{code}）"));
        }
        let gl = &self.gl;
        let (image, texture) = match egl.import(gl, buffer) {
            Ok(v) => v,
            Err(e) => {
                // SAFETY: 刚分配、还没交给任何人。
                unsafe { (egl.AHardwareBuffer_release)(buffer) };
                return Err(e);
            }
        };
        // SAFETY: 上下文 current；对象都刚建好。
        let fbo = unsafe {
            let fbo = match gl.create_framebuffer() {
                Ok(f) => f,
                Err(e) => {
                    egl.drop_import(gl, image, texture);
                    (egl.AHardwareBuffer_release)(buffer);
                    return Err(e);
                }
            };
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(texture),
                0,
            );
            let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            if status != glow::FRAMEBUFFER_COMPLETE {
                gl.delete_framebuffer(fbo);
                egl.drop_import(gl, image, texture);
                (egl.AHardwareBuffer_release)(buffer);
                return Err(format!("输出缓冲的 framebuffer 不完整：0x{status:x}"));
            }
            fbo
        };
        let key = self.next_key;
        self.next_key += 1;
        Ok(Slot {
            key,
            buffer,
            image,
            texture,
            fbo,
            size,
            state: SlotState::Free(std::ptr::null_mut()),
        })
    }

    fn destroy(&mut self, slot: Slot) {
        let egl = self.egl;
        if let SlotState::Free(fence) = slot.state {
            egl.wait_and_destroy(fence);
        }
        // SAFETY: 上下文 current；对象都由 allocate 建。
        unsafe { self.gl.delete_framebuffer(slot.fbo) };
        egl.drop_import(&self.gl, slot.image, slot.texture);
        // SAFETY: 本线程那份引用；UI 那边的 EGLImage 各自持有自己的引用。
        unsafe { (egl.AHardwareBuffer_release)(slot.buffer) };
        if let Ok(mut ex) = self.shared.exchange.lock() {
            ex.dead.push(slot.key);
        }
    }

    /// 第 `key` 块 blit 到当前的窗口表面（默认 framebuffer，左下原点，所以
    /// 上下翻一下；尺寸不同时线性缩放）。
    fn blit_to_window(&self, key: u64, (w, h): (i32, i32)) -> Result<(), String> {
        let slot = self
            .slots
            .iter()
            .find(|s| s.key == key)
            .ok_or("要上屏的那块已经不在了")?;
        let (sw, sh) = (
            i32::try_from(slot.size.0).map_err(|e| e.to_string())?,
            i32::try_from(slot.size.1).map_err(|e| e.to_string())?,
        );
        let gl = &self.gl;
        // SAFETY: 上下文 current，窗口表面是 draw surface。
        unsafe {
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(slot.fbo));
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, None);
            gl.disable(glow::SCISSOR_TEST);
            gl.viewport(0, 0, w, h);
            gl.blit_framebuffer(
                0,
                0,
                sw,
                sh,
                0,
                h,
                w,
                0,
                glow::COLOR_BUFFER_BIT,
                if (sw, sh) == (w, h) {
                    glow::NEAREST
                } else {
                    glow::LINEAR
                },
            );
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        }
        Ok(())
    }
}

impl Output for AhbOutput {
    type Frame = u64;

    fn draw(
        &mut self,
        width: u32,
        height: u32,
        paint: impl FnOnce(i32) -> Result<(), String>,
    ) -> Result<u64, String> {
        let index = self.acquire((width, height))?;
        if let SlotState::Free(fence) = self.slots[index].state {
            // UI 读完之前不能往里写（GPU 侧等）。
            self.egl.wait_and_destroy(fence);
        }
        self.slots[index].state = SlotState::Drawing;
        let fbo = self.slots[index].fbo;
        // SAFETY: 上下文 current；fbo 由本结构建。
        unsafe { self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo)) };
        match paint(i32::try_from(fbo.0.get()).unwrap_or(0)) {
            Ok(()) => Ok(self.slots[index].key),
            Err(e) => {
                self.slots[index].state = SlotState::Free(std::ptr::null_mut());
                Err(e)
            }
        }
    }

    fn draw_base(
        &mut self,
        width: u32,
        height: u32,
        paint: impl FnOnce(i32) -> Result<(), String>,
    ) -> Result<(), String> {
        let w = i32::try_from(width).map_err(|e| e.to_string())?;
        let h = i32::try_from(height).map_err(|e| e.to_string())?;
        if self.base.as_ref().is_none_or(|b| b.size != (width, height)) {
            // SAFETY: 上下文 current。
            let fresh = unsafe { Base::new(&self.gl, w, h) }?;
            if let Some(old) = self.base.replace(fresh) {
                // SAFETY: 同上；旧底图由本结构建。
                unsafe { old.delete(&self.gl) };
            }
        }
        let Some(fbo) = self.base.as_ref().map(|b| b.fbo) else {
            return Err("底图没建起来".to_owned());
        };
        // SAFETY: 上下文 current。
        unsafe { self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo)) };
        paint(i32::try_from(fbo.0.get()).unwrap_or(0))
    }

    fn base_texture(&self) -> Option<glow::NativeTexture> {
        self.base.as_ref().map(|b| b.texture)
    }

    fn drop_base(&mut self) {
        if let Some(old) = self.base.take() {
            // SAFETY: 上下文 current；底图由本结构建。
            unsafe { old.delete(&self.gl) };
        }
    }

    /// 自己的上下文、一直 current，没有别人的 GL 状态要护着。
    fn guarded<R>(&self, f: impl FnOnce() -> R) -> Option<R> {
        Some(f())
    }
}
