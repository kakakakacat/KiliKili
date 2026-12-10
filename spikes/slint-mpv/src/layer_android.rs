//! #784 / ADR-017 决策六的 spike（cargo feature `layer`）：视频在**独立渲染线程**上
//! 画进**系统图层**，UI 线程被人为占满时视频还能不能照常出帧。
//!
//! 形状（与 ADR-017 一一对应）：
//!
//! - 渲染线程：自己的 EGL 上下文（pbuffer，不绑窗口）+ 自己的 looper，由
//!   `AChoreographer_postFrameCallback64` 每个 vsync 叫醒；
//! - 流水线：mpv（mediacodec）→ Anime4K（mpv `glsl-shaders`）→ `player_interp`
//!   插帧，画进 AHardwareBuffer 支撑的 FBO；
//! - 输出：Java 侧（`java/.../LayerActivity.java`）建的 `SurfaceControl`，经
//!   `getRootSurfaceControl().buildReparentTransaction()` 挂在窗口下、z 序 −1；
//!   渲染线程拿 `new Surface(sc)` 建 EGL 窗口表面，`eglSwapBuffers` 交帧。
//!   第一版用的 `ASurfaceControl_createFromWindow` 在主窗口上**返回空**（主窗口的
//!   Surface 不带 SurfaceControl 句柄，见 LayerActivity.java 的注释），这是本 spike
//!   的第一条发现；
//! - Slint：窗口半透明（LayerActivity.onCreate 里 `setFormat(TRANSLUCENT)`），四周
//!   不透明、中间挖洞；洞上叠一条半透明控件条，证明 Slint 仍在视频之上；
//! - 负载：UI 线程上按 `busy=<忙 ms>/<周期 ms>` 周期性空转。
//!
//! 弹幕没有放进来：它在流水线里只是若干带纹理的四边形（#789），GPU 开销可以
//! 忽略，问不出本 spike 要问的东西。
//!
//! 参数从外部数据目录的 `args.txt` 读（一行，`key=value` 空格分隔），记录打进
//! logcat（tag `kk-layer`），驱动见 `layer-android.sh`。

use std::ffi::{CStr, c_char, c_int, c_void};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail, ensure};
use bili_domain::player::{
    MediaHeaders, MediaSource, PlaybackEvent, PlayerCommand, PlayerEventSink, PlayerPort,
};
use bili_domain::redact::Redacted;
use bili_domain::session::{GenerationGate, SessionId, Stamped};
use glow::HasContext;
use player_interp::{Interpolator, Plan, Presented, Setting};
use slint::ComponentHandle;

use crate::mpv;

slint::slint! {
    export component LayerWindow inherits Window {
        // 挖洞的前提：窗口本身透明，不透明的部分由下面几块矩形自己画。
        background: transparent;
        in property <string> status;
        in property <bool> hole-open: true;
        callback hole(length, length, length, length);

        property <length> top: 48px;
        property <length> video-h: self.width * 9 / 16;

        init => { root.hole(0, root.top, root.width, root.video-h); }
        changed width => { root.hole(0, root.top, root.width, root.video-h); }
        changed height => { root.hole(0, root.top, root.width, root.video-h); }

        Rectangle { x: 0; y: 0; width: root.width; height: root.top; background: #202024; }
        // 对照：hole-open 为假时洞被填上，看得出图层确实在 Slint 之下。
        Rectangle {
            x: 0; y: root.top; width: root.width; height: root.video-h;
            background: root.hole-open ? transparent : #303040;
        }
        Rectangle {
            x: 0; y: root.top + root.video-h; width: root.width;
            height: root.height - root.top - root.video-h;
            background: #18181C;
        }
        // 叠在视频上的控件条（与产品的 ControlGroup 同色，不带模糊——ADR-017 决策五）。
        Rectangle {
            x: 16px; y: root.top + root.video-h - 48px;
            width: root.width - 32px; height: 36px;
            border-radius: 18px;
            background: #140F19A3;
            border-width: 1px;
            border-color: #FFFFFF2E;
            Text { text: "Slint 控件层（在视频之上）"; color: white; font-size: 14px; }
        }
        // 一直在动的方块：Slint 每帧都要重画（相当于现在弹幕 Timer 的效果），
        // UI 线程被占住时它会停，是「现有路径下视频也会停」的直观对照。
        Rectangle {
            x: Math.mod(animation-tick() / 1ms, 2000) / 2000 * (root.width - 60px);
            y: root.top + root.video-h + 24px;
            width: 60px; height: 60px;
            background: #FB7299;
        }
        Text {
            x: 12px; y: root.top + root.video-h + 100px;
            width: root.width - 24px;
            text: root.status;
            color: #E0E0E0;
            font-size: 13px;
            wrap: word-wrap;
        }
    }
}

// ---------------------------------------------------------------- 参数

#[derive(Debug, Clone)]
struct Args {
    video: String,
    shaders: Option<String>,
    interp: bool,
    /// UI 线程每 `busy_period` 毫秒空转 `busy_ms` 毫秒。
    busy_ms: u64,
    busy_period: u64,
    warmup: u64,
    phase: u64,
    /// 交给 SurfaceFlinger 前是否上下翻转（GL 的第 0 行在底，缓冲的第 0 行在顶）。
    flip: bool,
    hwdec: String,
    /// 一轮测完后是否退出（生命周期测试时不退）。
    exit: bool,
}

impl Args {
    fn parse(line: &str) -> Result<Self> {
        let mut a = Self {
            video: String::new(),
            shaders: None,
            interp: true,
            busy_ms: 200,
            busy_period: 500,
            warmup: 6,
            phase: 15,
            flip: true,
            hwdec: "mediacodec".to_owned(),
            exit: true,
        };
        for tok in line.split_whitespace() {
            let (k, v) = tok
                .split_once('=')
                .ok_or_else(|| anyhow!("参数要 key=value：{tok}"))?;
            match k {
                "video" => a.video = v.to_owned(),
                "shaders" => a.shaders = Some(v.to_owned()),
                "interp" => a.interp = v != "off",
                "busy" => {
                    let (b, p) = v.split_once('/').ok_or_else(|| anyhow!("busy=忙/周期"))?;
                    a.busy_ms = b.parse()?;
                    a.busy_period = p.parse()?;
                }
                "warmup" => a.warmup = v.parse()?,
                "phase" => a.phase = v.parse()?,
                "flip" => a.flip = v != "0",
                "hwdec" => a.hwdec = v.to_owned(),
                "exit" => a.exit = v != "0",
                _ => bail!("不认识的参数 {k}"),
            }
        }
        ensure!(!a.video.is_empty(), "缺 video=");
        Ok(a)
    }
}

// ---------------------------------------------------------------- EGL / NDK 符号

#[allow(non_snake_case)]
struct Egl {
    _android: libloading::Library,
    _egl: libloading::Library,
    gles: libloading::Library,
    ANativeWindow_fromSurface: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void,
    ANativeWindow_release: unsafe extern "C" fn(*mut c_void),
    eglDestroySurface: unsafe extern "C" fn(*mut c_void, *mut c_void) -> u32,
    ALooper_prepare: unsafe extern "C" fn(c_int) -> *mut c_void,
    ALooper_pollOnce:
        unsafe extern "C" fn(c_int, *mut c_int, *mut c_int, *mut *mut c_void) -> c_int,
    AChoreographer_getInstance: unsafe extern "C" fn() -> *mut c_void,
    AChoreographer_postFrameCallback64:
        unsafe extern "C" fn(*mut c_void, unsafe extern "C" fn(i64, *mut c_void), *mut c_void),
    eglGetDisplay: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    eglInitialize: unsafe extern "C" fn(*mut c_void, *mut i32, *mut i32) -> u32,
    eglChooseConfig:
        unsafe extern "C" fn(*mut c_void, *const i32, *mut *mut c_void, i32, *mut i32) -> u32,
    eglCreateContext:
        unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *const i32) -> *mut c_void,
    eglCreatePbufferSurface:
        unsafe extern "C" fn(*mut c_void, *mut c_void, *const i32) -> *mut c_void,
    eglCreateWindowSurface:
        unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *const i32) -> *mut c_void,
    eglMakeCurrent: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *mut c_void) -> u32,
    eglSwapBuffers: unsafe extern "C" fn(*mut c_void, *mut c_void) -> u32,
    eglSwapInterval: unsafe extern "C" fn(*mut c_void, i32) -> u32,
    eglGetProcAddress: unsafe extern "C" fn(*const c_char) -> *mut c_void,
    eglGetError: unsafe extern "C" fn() -> i32,
}

// SAFETY: 全是函数指针与库句柄，库在进程内常驻。
unsafe impl Send for Egl {}
unsafe impl Sync for Egl {}

impl Egl {
    fn load() -> Result<Self> {
        // SAFETY: 系统库，加载无副作用。
        let android = unsafe { libloading::Library::new("libandroid.so") }?;
        let egl = unsafe { libloading::Library::new("libEGL.so") }?;
        let gles = unsafe { libloading::Library::new("libGLESv3.so") }
            .or_else(|_| unsafe { libloading::Library::new("libGLESv2.so") })?;
        macro_rules! sym {
            ($lib:expr, $name:ident) => {
                // SAFETY: 签名按 NDK / EGL 头文件。
                *unsafe { $lib.get(concat!(stringify!($name), "\0").as_bytes()) }
                    .with_context(|| format!("缺符号 {}", stringify!($name)))?
            };
        }
        Ok(Self {
            ANativeWindow_fromSurface: sym!(android, ANativeWindow_fromSurface),
            ANativeWindow_release: sym!(android, ANativeWindow_release),
            eglDestroySurface: sym!(egl, eglDestroySurface),
            ALooper_prepare: sym!(android, ALooper_prepare),
            ALooper_pollOnce: sym!(android, ALooper_pollOnce),
            AChoreographer_getInstance: sym!(android, AChoreographer_getInstance),
            AChoreographer_postFrameCallback64: sym!(android, AChoreographer_postFrameCallback64),
            eglGetDisplay: sym!(egl, eglGetDisplay),
            eglInitialize: sym!(egl, eglInitialize),
            eglChooseConfig: sym!(egl, eglChooseConfig),
            eglCreateContext: sym!(egl, eglCreateContext),
            eglCreatePbufferSurface: sym!(egl, eglCreatePbufferSurface),
            eglCreateWindowSurface: sym!(egl, eglCreateWindowSurface),
            eglMakeCurrent: sym!(egl, eglMakeCurrent),
            eglSwapBuffers: sym!(egl, eglSwapBuffers),
            eglSwapInterval: sym!(egl, eglSwapInterval),
            eglGetProcAddress: sym!(egl, eglGetProcAddress),
            eglGetError: sym!(egl, eglGetError),
            _android: android,
            _egl: egl,
            gles,
        })
    }

    /// GL 函数：先问 eglGetProcAddress，再 dlsym GLES 库。
    fn proc(&self, name: &CStr) -> *const c_void {
        // SAFETY: name 以 NUL 结尾。
        let p = unsafe { (self.eglGetProcAddress)(name.as_ptr()) };
        if !p.is_null() {
            return p.cast_const();
        }
        // SAFETY: 同上；找不到返回 null。
        unsafe { self.gles.get::<*const c_void>(name.to_bytes_with_nul()) }
            .map(|s| *s)
            .unwrap_or(std::ptr::null())
    }
}

const EGL_NONE: i32 = 0x3038;
const EGL_RENDERABLE_TYPE: i32 = 0x3040;
const EGL_OPENGL_ES3_BIT: i32 = 0x40;
const EGL_SURFACE_TYPE: i32 = 0x3033;
const EGL_PBUFFER_BIT: i32 = 0x1;
const EGL_WINDOW_BIT: i32 = 0x4;
const EGL_RED_SIZE: i32 = 0x3024;
const EGL_GREEN_SIZE: i32 = 0x3023;
const EGL_BLUE_SIZE: i32 = 0x3022;
const EGL_ALPHA_SIZE: i32 = 0x3021;
const EGL_CONTEXT_CLIENT_VERSION: i32 = 0x3098;
const EGL_WIDTH: i32 = 0x3057;
const EGL_HEIGHT: i32 = 0x3056;

// ---------------------------------------------------------------- UI ↔ 渲染线程

struct Shared {
    egl: Egl,
    java: JavaHandles,
    started: Instant,
    warmup: Duration,
    phase: Duration,
    stop: AtomicBool,
    /// 播放区（物理像素 x, y, w, h）；UI 线程写、渲染线程读。
    hole: Mutex<(i32, i32, i32, i32)>,
    /// 渲染线程每次 `eglSwapBuffers` 返回的间隔：(相位, ms)。
    swaps: Mutex<Vec<(u8, f64)>>,
    vsyncs: AtomicU64,
    submitted: AtomicU64,
    no_surface: AtomicU64,
    render_us_max: AtomicU64,
    swap_us_max: AtomicU64,
    interp_status: Mutex<String>,
    errors: Mutex<Vec<String>>,
    pip_events: AtomicI32,
}

impl Shared {
    /// 0 = 预热（不计），1 = 空闲，2 = UI 繁忙，3 = 结束。
    fn phase_of(&self, t: Instant) -> u8 {
        let e = t.duration_since(self.started);
        if e < self.warmup {
            0
        } else if e < self.warmup + self.phase {
            1
        } else if e < self.warmup + self.phase * 2 {
            2
        } else {
            3
        }
    }

    fn error(&self, msg: String) {
        log::warn!("{msg}");
        if let Ok(mut e) = self.errors.lock()
            && e.len() < 20
        {
            e.push(msg);
        }
    }
}

struct NullSink;
impl PlayerEventSink for NullSink {
    fn emit(&mut self, _event: Stamped<PlaybackEvent>) {}
}

// ---------------------------------------------------------------- 入口

#[unsafe(no_mangle)]
fn android_main(app: slint::android::AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("kk-layer"),
    );
    match run(app) {
        Ok(report) => {
            for line in report.lines() {
                log::info!("REPORT {line}");
            }
            log::info!("DONE");
        }
        Err(err) => log::error!("FAILED {err:#}"),
    }
}

static RENDER_READY: AtomicBool = AtomicBool::new(false);

#[allow(clippy::too_many_lines)]
fn run(app: slint::android::AndroidApp) -> Result<String> {
    let dir = app.external_data_path().context("拿不到外部数据目录")?;
    std::env::set_current_dir(&dir)?;
    let line = std::fs::read_to_string(dir.join("args.txt")).context("没有 args.txt")?;
    let line = line.trim().to_owned();
    log::info!("ARGS {line}");
    let args = Args::parse(&line)?;

    let java = JavaHandles {
        vm: app.vm_as_ptr(),
        activity: app.activity_as_ptr(),
    };
    if let Err(err) = register_java_vm(java.vm) {
        log::warn!("av_jni_set_java_vm 失败：{err:#}");
    }

    let shared = Arc::new(Shared {
        egl: Egl::load()?,
        java,
        started: Instant::now(),
        warmup: Duration::from_secs(args.warmup),
        phase: Duration::from_secs(args.phase),
        stop: AtomicBool::new(false),
        hole: Mutex::new((0, 0, 0, 0)),
        swaps: Mutex::new(Vec::new()),
        vsyncs: AtomicU64::new(0),
        submitted: AtomicU64::new(0),
        no_surface: AtomicU64::new(0),
        render_us_max: AtomicU64::new(0),
        swap_us_max: AtomicU64::new(0),
        interp_status: Mutex::new(String::new()),
        errors: Mutex::new(Vec::new()),
        pip_events: AtomicI32::new(0),
    });

    // mpv
    let lib = Arc::new(mpv::sys::MpvLib::load(None)?);
    let mut extra = vec![("video-sync".to_owned(), "audio".to_owned())];
    if let Some(s) = &args.shaders {
        extra.push(("glsl-shaders".to_owned(), s.clone()));
    }
    let config = mpv::MpvConfig {
        hwdec: args.hwdec.clone(),
        loop_file: true,
        extra,
        ..Default::default()
    };
    let gate = GenerationGate::new(SessionId(1));
    let player = Arc::new(Mutex::new(mpv::MpvPlayer::new(
        Arc::clone(&lib),
        &config,
        gate.clone(),
        Box::new(NullSink),
    )?));
    let size_watch = player
        .lock()
        .map_err(|_| anyhow!("锁"))?
        .spawn_size_watcher();

    slint::android::init(app.clone()).map_err(|e| anyhow!("slint android init：{e}"))?;
    let ui = LayerWindow::new().context("建不了窗口")?;

    // 播放区：逻辑像素 → 物理像素，交给 Java 建 / 挪子图层。
    {
        let shared = Arc::clone(&shared);
        let weak = ui.as_weak();
        let mut created = false;
        ui.on_hole(move |x, y, w, h| {
            let scale = weak.upgrade().map_or(1.0, |u| u.window().scale_factor());
            let r = (
                (x * scale).round() as i32,
                (y * scale).round() as i32,
                (w * scale).round() as i32,
                (h * scale).round() as i32,
            );
            log::info!("HOLE {r:?}");
            if r.2 <= 0 || r.3 <= 0 {
                return;
            }
            if let Ok(mut hole) = shared.hole.lock() {
                *hole = r;
            }
            let method = if created {
                "setVideoGeometry"
            } else {
                "createVideoLayer"
            };
            created = true;
            if let Err(err) = call_layer(shared.java, method, r) {
                shared.error(format!("{method}：{err:#}"));
            }
        });
    }

    // 渲染线程
    let render_thread = {
        let shared = Arc::clone(&shared);
        let player = Arc::clone(&player);
        let args = args.clone();
        std::thread::Builder::new()
            .name("kk-video".to_owned())
            .spawn(move || {
                if let Err(err) = render_main(&shared, &player, &size_watch, &args) {
                    shared.error(format!("渲染线程退出：{err:#}"));
                }
            })?
    };

    // UI 线程的计时器：负载注入、命令通道、状态、结束。
    let ui_gaps: std::rc::Rc<std::cell::RefCell<Vec<(u8, f64)>>> = Default::default();
    let opened = std::rc::Rc::new(std::cell::Cell::new(false));
    let tick = slint::Timer::default();
    {
        let shared = Arc::clone(&shared);
        let weak = ui.as_weak();
        let app = app.clone();
        let player = Arc::clone(&player);
        let gate = gate.clone();
        let args = args.clone();
        let ui_gaps = std::rc::Rc::clone(&ui_gaps);
        let mut last_tick = Instant::now();
        let mut last_busy = Instant::now();
        let mut last_status = Instant::now();
        let mut last_cmd = Instant::now();
        let mut window_ptr = 0usize;
        let mut done = false;
        let cmd_path = dir.join("cmd.txt");
        tick.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(16),
            move || {
                let now = Instant::now();
                let phase = shared.phase_of(now);
                ui_gaps
                    .borrow_mut()
                    .push((phase, now.duration_since(last_tick).as_secs_f64() * 1e3));
                last_tick = now;

                let ptr = app.native_window().map_or(0, |w| w.ptr().as_ptr() as usize);
                if ptr != window_ptr {
                    log::info!("WINDOW {window_ptr:#x} → {ptr:#x}");
                    window_ptr = ptr;
                }

                // render context 在渲染线程上建好之前不能 loadfile（ADR-004 决策三）。
                if !opened.get() && RENDER_READY.load(Ordering::Acquire) {
                    opened.set(true);
                    if let Err(err) = open(&player, &gate, &args.video) {
                        shared.error(format!("开播失败：{err:#}"));
                    }
                }

                // 负载：UI 线程空转。
                if phase == 2
                    && now.duration_since(last_busy) >= Duration::from_millis(args.busy_period)
                {
                    last_busy = now;
                    let until = now + Duration::from_millis(args.busy_ms);
                    while Instant::now() < until {
                        std::hint::spin_loop();
                    }
                }

                if now.duration_since(last_cmd) >= Duration::from_millis(250) {
                    last_cmd = now;
                    if let Ok(cmd) = std::fs::read_to_string(&cmd_path)
                        && !cmd.trim().is_empty()
                    {
                        let _ = std::fs::write(&cmd_path, "");
                        let cmd = cmd.trim().to_owned();
                        log::info!("CMD {cmd}");
                        if let Some(ui) = weak.upgrade() {
                            handle_cmd(&cmd, &ui, &shared);
                        }
                    }
                }

                if now.duration_since(last_status) >= Duration::from_millis(500) {
                    last_status = now;
                    let text = format!(
                        "#784 layer spike · {} · 相位 {}\nvsync {} 交帧 {} 无表面 {} 渲染最长 {} µs swap 最长 {} µs\n{}",
                        if args.interp { "插帧 60" } else { "直通" },
                        ["预热", "空闲", "UI 繁忙", "结束"][usize::from(phase)],
                        shared.vsyncs.load(Ordering::Relaxed),
                        shared.submitted.load(Ordering::Relaxed),
                        shared.no_surface.load(Ordering::Relaxed),
                        shared.render_us_max.load(Ordering::Relaxed),
                        shared.swap_us_max.load(Ordering::Relaxed),
                        shared.interp_status.lock().map(|s| s.clone()).unwrap_or_default(),
                    );
                    if let Some(ui) = weak.upgrade() {
                        ui.set_status(text.into());
                    }
                    if phase == 3 && args.exit && !done {
                        done = true;
                        let _ = slint::quit_event_loop();
                    }
                }
            },
        );
    }

    ui.run().map_err(|e| anyhow!("事件循环：{e}"))?;
    drop(tick);

    let hwdec = player
        .lock()
        .ok()
        .and_then(|p| p.property_string("hwdec-current"))
        .unwrap_or_default();
    let layer_error = java_string_field(java, "layerError").unwrap_or_default();
    let report = report(&shared, &args, &ui_gaps.borrow(), &hwdec, &layer_error);
    shared.stop.store(true, Ordering::Release);
    let _ = render_thread.join();
    Ok(report)
}

fn handle_cmd(cmd: &str, ui: &LayerWindow, shared: &Shared) {
    let mut parts = cmd.split_whitespace();
    match parts.next() {
        Some("pip") => match pip_enter(shared.java) {
            Ok(()) => {
                shared.pip_events.fetch_add(1, Ordering::Relaxed);
                log::info!("PIP 已请求");
            }
            Err(err) => shared.error(format!("PiP：{err:#}")),
        },
        Some("hole") => ui.set_hole_open(parts.next() != Some("off")),
        Some("note") => log::info!("NOTE {}", cmd.trim_start_matches("note").trim()),
        Some("quit") => {
            let _ = slint::quit_event_loop();
        }
        other => log::warn!("不认识的命令 {other:?}"),
    }
}

fn open(player: &Arc<Mutex<mpv::MpvPlayer>>, gate: &GenerationGate, path: &str) -> Result<()> {
    let generation = gate.current();
    let mut player = player.lock().map_err(|_| anyhow!("锁"))?;
    player.dispatch(Stamped::new(
        gate.session(),
        generation,
        PlayerCommand::Open {
            source: MediaSource::Segments(vec![Redacted::new(path.to_owned())]),
            headers: MediaHeaders {
                user_agent: String::new(),
                referer: String::new(),
            },
        },
    ))?;
    player.dispatch(Stamped::new(
        gate.session(),
        generation,
        PlayerCommand::Play,
    ))?;
    Ok(())
}

// ---------------------------------------------------------------- 渲染线程

struct Vsync {
    pending: AtomicBool,
    frame_ns: std::sync::atomic::AtomicI64,
}

unsafe extern "C" fn on_vsync(frame_ns: i64, data: *mut c_void) {
    // SAFETY: data 是渲染线程栈上的 Vsync，线程活着它就活着。
    let v = unsafe { &*data.cast::<Vsync>() };
    v.frame_ns.store(frame_ns, Ordering::Release);
    v.pending.store(true, Ordering::Release);
}

#[allow(clippy::too_many_lines)]
fn render_main(
    shared: &Arc<Shared>,
    player: &Arc<Mutex<mpv::MpvPlayer>>,
    size_watch: &Arc<mpv::SizeWatch>,
    args: &Args,
) -> Result<()> {
    let egl = &shared.egl;
    // ---- EGL：自己的上下文；视频表面到手前先挂一个 pbuffer。
    // SAFETY: 标准 EGL 初始化；指针都在本函数内有效。
    let (dpy, cfg, ctx, pbuf) = unsafe {
        let dpy = (egl.eglGetDisplay)(std::ptr::null_mut());
        ensure!(!dpy.is_null(), "eglGetDisplay");
        let (mut maj, mut min) = (0, 0);
        ensure!(
            (egl.eglInitialize)(dpy, &mut maj, &mut min) != 0,
            "eglInitialize"
        );
        let attrs = [
            EGL_RENDERABLE_TYPE,
            EGL_OPENGL_ES3_BIT,
            EGL_SURFACE_TYPE,
            EGL_PBUFFER_BIT | EGL_WINDOW_BIT,
            EGL_RED_SIZE,
            8,
            EGL_GREEN_SIZE,
            8,
            EGL_BLUE_SIZE,
            8,
            EGL_ALPHA_SIZE,
            8,
            EGL_NONE,
        ];
        let mut cfg = std::ptr::null_mut();
        let mut n = 0;
        ensure!(
            (egl.eglChooseConfig)(dpy, attrs.as_ptr(), &mut cfg, 1, &mut n) != 0 && n > 0,
            "eglChooseConfig"
        );
        let cattrs = [EGL_CONTEXT_CLIENT_VERSION, 3, EGL_NONE];
        let ctx = (egl.eglCreateContext)(dpy, cfg, std::ptr::null_mut(), cattrs.as_ptr());
        ensure!(
            !ctx.is_null(),
            "eglCreateContext 0x{:x}",
            (egl.eglGetError)()
        );
        let pattrs = [EGL_WIDTH, 16, EGL_HEIGHT, 16, EGL_NONE];
        let pbuf = (egl.eglCreatePbufferSurface)(dpy, cfg, pattrs.as_ptr());
        ensure!(!pbuf.is_null(), "eglCreatePbufferSurface");
        ensure!(
            (egl.eglMakeCurrent)(dpy, pbuf, pbuf, ctx) != 0,
            "eglMakeCurrent"
        );
        (dpy, cfg, ctx, pbuf)
    };
    let loader = |name: &CStr| egl.proc(name);
    // SAFETY: 上下文 current。
    let gl = unsafe { glow::Context::from_loader_function_cstr(|n| loader(n)) };
    // SAFETY: 上下文 current。
    let renderer = unsafe { gl.get_parameter_string(glow::RENDERER) };
    log::info!("渲染线程 GL：{renderer}");

    // ---- mpv render context（必须在 loadfile 之前）。
    // SAFETY: 上下文 current，loader 解析得到 GL 函数。
    let render = unsafe {
        player
            .lock()
            .map_err(|_| anyhow!("锁"))?
            .create_render(&loader)?
    };
    RENDER_READY.store(true, Ordering::Release);

    // ---- 插帧
    let mut engine = args.interp.then(|| {
        let mut e = Interpolator::new();
        e.set_setting(Setting::Fps60);
        e
    });
    if let Some(e) = engine.as_mut() {
        // SAFETY: 上下文 current。
        if let Err(err) = unsafe { e.attach_gl(&loader) } {
            shared.error(format!("插帧 GPU 侧：{err}"));
            engine = None;
        }
    }
    let upscale = args
        .shaders
        .as_deref()
        .is_some_and(|s| s.contains("Upscale"));

    // ---- looper + choreographer：渲染线程自己的 vsync，与 UI 线程无关。
    // SAFETY: 本线程第一次 prepare。
    unsafe { (egl.ALooper_prepare)(0) };
    // SAFETY: 本线程有 looper 了。
    let chor = unsafe { (egl.AChoreographer_getInstance)() };
    ensure!(!chor.is_null(), "AChoreographer_getInstance 为空");
    let vsync = Vsync {
        pending: AtomicBool::new(false),
        frame_ns: std::sync::atomic::AtomicI64::new(0),
    };
    let vsync_ptr = (&raw const vsync).cast_mut().cast::<c_void>();
    // SAFETY: vsync 活到本函数结束；回调只在本线程的 pollOnce 里跑。
    unsafe { (egl.AChoreographer_postFrameCallback64)(chor, on_vsync, vsync_ptr) };

    let mut win_surface: *mut c_void = std::ptr::null_mut();
    let mut native_win: *mut c_void = std::ptr::null_mut();
    let mut seen_gen = 0i32;
    let mut last_swap: Option<Instant> = None;
    let mut last_status = Instant::now();

    while !shared.stop.load(Ordering::Acquire) {
        // SAFETY: 本线程的 looper；回调在里面派发。
        unsafe {
            (egl.ALooper_pollOnce)(
                100,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if !vsync.pending.swap(false, Ordering::AcqRel) {
            continue;
        }
        // SAFETY: 同上。
        unsafe { (egl.AChoreographer_postFrameCallback64)(chor, on_vsync, vsync_ptr) };
        shared.vsyncs.fetch_add(1, Ordering::Relaxed);
        let frame_ns = vsync.frame_ns.load(Ordering::Acquire);
        let started = Instant::now();

        // ---- 视频表面：SurfaceView 建好 / 销毁时代号会变。
        let java_gen = java_int_field(shared.java, "surfaceGen").unwrap_or(seen_gen);
        if java_gen != seen_gen {
            seen_gen = java_gen;
            if !win_surface.is_null() {
                // SAFETY: 先换回 pbuffer，再销毁旧表面、放掉窗口。
                unsafe {
                    (egl.eglMakeCurrent)(dpy, pbuf, pbuf, ctx);
                    (egl.eglDestroySurface)(dpy, win_surface);
                    (egl.ANativeWindow_release)(native_win);
                }
                win_surface = std::ptr::null_mut();
                native_win = std::ptr::null_mut();
                last_swap = None;
                log::info!("视频表面已放手（第 {java_gen} 代）");
            }
            if let Err(err) = java_set_int_field(shared.java, "releasedGen", java_gen) {
                shared.error(format!("写 releasedGen：{err:#}"));
            }
        }
        if win_surface.is_null() {
            match java_surface_window(shared.java, egl) {
                Ok(Some(win)) => {
                    native_win = win;
                    // SAFETY: win 来自 ANativeWindow_fromSurface（已 acquire）。
                    let s =
                        unsafe { (egl.eglCreateWindowSurface)(dpy, cfg, win, [EGL_NONE].as_ptr()) };
                    if s.is_null() {
                        // SAFETY: 无参。
                        let code = unsafe { (egl.eglGetError)() };
                        shared.error(format!("eglCreateWindowSurface 0x{code:x}"));
                        bail!("视频表面建不起来");
                    }
                    // SAFETY: 新表面与已有上下文同一 config。
                    unsafe {
                        (egl.eglMakeCurrent)(dpy, s, s, ctx);
                        // 节奏由 choreographer 定，swap 不再等 vsync。
                        (egl.eglSwapInterval)(dpy, 0);
                    }
                    win_surface = s;
                    log::info!("视频表面已接上（EGL 窗口表面）");
                }
                Ok(None) => {
                    shared.no_surface.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
                Err(err) => {
                    shared.error(format!("取视频表面：{err:#}"));
                    continue;
                }
            }
        }
        let (_, _, w, h) = shared.hole.lock().map(|h| *h).unwrap_or_default();
        if w <= 0 || h <= 0 {
            continue;
        }
        let size = (w, h);
        let fbo = 0;

        // ---- 流水线：mpv(+Anime4K) → 插帧，画进窗口表面的默认帧缓冲。
        let now = player.lock().map(|p| p.time_us()).unwrap_or(0);
        let drew = match engine.as_mut() {
            Some(e) => {
                let plan = e.begin_vsync(frame_ns / 1000);
                let vw = size_watch.0.load(Ordering::Acquire) as i32;
                let vh = size_watch.1.load(Ordering::Acquire) as i32;
                let fps = size_watch.2.load(Ordering::Acquire);
                e.set_source_fps_hint((fps > 0).then_some(fps as f32 / 1000.0));
                let r = match plan {
                    Plan::Direct => {
                        if render.update_flags() & mpv::sys::RENDER_UPDATE_FRAME != 0 {
                            let info = render.next_frame_info().unwrap_or_default();
                            if info.flags & mpv::sys::frame_info::REDRAW == 0 {
                                e.observe_direct(info.target_time, now);
                            }
                        }
                        // SAFETY: 上下文 current。
                        unsafe { render.render(fbo, w, h, args.flip, &loader) }.map(|()| true)
                    }
                    Plan::Interp => (|| {
                        for _ in 0..8 {
                            if render.update_flags() & mpv::sys::RENDER_UPDATE_FRAME == 0 {
                                break;
                            }
                            let info = render.next_frame_info().unwrap_or_default();
                            if vw <= 0 || vh <= 0 {
                                break;
                            }
                            let redraw = info.flags & mpv::sys::frame_info::REDRAW != 0;
                            let slot_size = player_interp::engine::slot_size(
                                (vw, vh),
                                size,
                                upscale,
                                player_interp::engine::SLOT_MAX_PIXELS,
                            );
                            let slot = e.source_target(slot_size, redraw)?;
                            // SAFETY: 同上。
                            unsafe {
                                render.render(slot.fbo, slot.width, slot.height, args.flip, &loader)
                            }?;
                            e.commit_source(slot, info.target_time, now);
                        }
                        match e.present(fbo, size, now) {
                            Presented::Frame => Ok(true),
                            // SAFETY: 同上。
                            Presented::Nothing => {
                                unsafe { render.render(fbo, w, h, args.flip, &loader) }
                                    .map(|()| true)
                            }
                        }
                    })(),
                };
                e.end_vsync(started.elapsed().as_micros() as i64);
                if let Some(delay) = e.take_av_delay_change()
                    && let Ok(p) = player.lock()
                {
                    let _ = p.debug_set_property("audio-delay", &format!("{}", delay as f64 / 1e6));
                }
                if last_status.elapsed() >= Duration::from_millis(500)
                    && let Ok(mut s) = shared.interp_status.lock()
                {
                    let st = e.status();
                    *s = format!(
                        "插帧 {:?} 输出 {:?} 片源 {:?} 屏 {:?}",
                        st.decision, st.output_fps, st.source_fps, st.display_hz
                    );
                }
                r
            }
            None => {
                if render.update_flags() & mpv::sys::RENDER_UPDATE_FRAME != 0 {
                    // SAFETY: 同上。
                    unsafe { render.render(fbo, w, h, args.flip, &loader) }.map(|()| true)
                } else {
                    Ok(false)
                }
            }
        };
        if last_status.elapsed() >= Duration::from_millis(500) {
            last_status = Instant::now();
        }
        let drew = match drew {
            Ok(d) => d,
            Err(err) => {
                shared.error(format!("出帧：{err:#}"));
                false
            }
        };
        shared
            .render_us_max
            .fetch_max(started.elapsed().as_micros() as u64, Ordering::Relaxed);
        if !drew {
            continue;
        }
        let swap_started = Instant::now();
        // SAFETY: 表面与上下文 current。
        if unsafe { (egl.eglSwapBuffers)(dpy, win_surface) } == 0 {
            // SAFETY: 无参。
            let code = unsafe { (egl.eglGetError)() };
            shared.error(format!("eglSwapBuffers 0x{code:x}"));
            continue;
        }
        let done = Instant::now();
        shared.swap_us_max.fetch_max(
            done.duration_since(swap_started).as_micros() as u64,
            Ordering::Relaxed,
        );
        if let Some(prev) = last_swap
            && let Ok(mut s) = shared.swaps.lock()
        {
            s.push((
                shared.phase_of(done),
                done.duration_since(prev).as_secs_f64() * 1e3,
            ));
        }
        last_swap = Some(done);
        shared.submitted.fetch_add(1, Ordering::Relaxed);
    }
    Ok(())
}

// ---------------------------------------------------------------- 报告

fn pct(v: &mut [f64], p: f64) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(f64::total_cmp);
    let i = ((v.len() - 1) as f64 * p).round() as usize;
    v[i]
}

fn summary(samples: &[(u8, f64)], phase: u8, target: f64) -> String {
    let mut v: Vec<f64> = samples
        .iter()
        .filter(|(p, _)| *p == phase)
        .map(|(_, x)| *x)
        .collect();
    let n = v.len();
    if n == 0 {
        return "（无样本）".to_owned();
    }
    let over = v.iter().filter(|x| **x > target * 1.5).count();
    format!(
        "n={n} · p50 {:.2} · p95 {:.2} · p99 {:.2} · max {:.2} ms · >1.5×目标 {over}",
        pct(&mut v, 0.5),
        pct(&mut v, 0.95),
        pct(&mut v, 0.99),
        pct(&mut v, 1.0),
    )
}

fn report(
    shared: &Shared,
    args: &Args,
    ui_gaps: &[(u8, f64)],
    hwdec: &str,
    layer_error: &str,
) -> String {
    let swaps = shared.swaps.lock().map(|s| s.clone()).unwrap_or_default();
    // 插帧 60：目标 16.67 ms；直通按 30 fps 片源 33.3 ms。
    let target = if args.interp {
        1000.0 / 60.0
    } else {
        1000.0 / 30.0
    };
    let errors = shared
        .errors
        .lock()
        .map(|e| e.join(" | "))
        .unwrap_or_default();
    format!(
        "## #784 layer spike\n\
         - 参数：`{args:?}`\n\
         - hwdec-current={hwdec} · Java 侧 layerError={layer_error:?} · PiP 请求 {}\n\
         - vsync {} · 交帧 {} · 无表面 {} · 渲染线程单帧最长 {} µs · swap 最长 {} µs\n\
         - 目标帧间隔 {target:.2} ms，通过线 p95 ≤ {:.2} ms\n\
         | 相位 | 视频：渲染线程交帧间隔（eglSwapBuffers） | UI 线程 16 ms 计时器间隔（现有路径的代理） |\n\
         |---|---|---|\n\
         | 空闲 | {} | {} |\n\
         | UI 繁忙（{}ms/{}ms） | {} | {} |\n\
         - 错误：{errors}",
        shared.pip_events.load(Ordering::Relaxed),
        shared.vsyncs.load(Ordering::Relaxed),
        shared.submitted.load(Ordering::Relaxed),
        shared.no_surface.load(Ordering::Relaxed),
        shared.render_us_max.load(Ordering::Relaxed),
        shared.swap_us_max.load(Ordering::Relaxed),
        target * 1.5,
        summary(&swaps, 1, target),
        summary(ui_gaps, 1, 16.67),
        args.busy_ms,
        args.busy_period,
        summary(&swaps, 2, target),
        summary(ui_gaps, 2, 16.67),
    )
}

// ---------------------------------------------------------------- JNI

#[derive(Clone, Copy)]
struct JavaHandles {
    vm: *mut c_void,
    activity: *mut c_void,
}

// SAFETY: JavaVM 跨线程用（各线程自己 attach）；activity 是全局引用。
unsafe impl Send for JavaHandles {}
unsafe impl Sync for JavaHandles {}

fn with_env<T>(
    h: JavaHandles,
    f: impl FnOnce(&mut jni::Env<'_>, &jni::objects::JObject<'_>) -> Result<T>,
) -> Result<T> {
    ensure!(
        !h.vm.is_null() && !h.activity.is_null(),
        "没有 JavaVM / Activity"
    );
    // SAFETY: 指针来自 android-activity。
    let vm = unsafe { jni::JavaVM::from_raw(h.vm.cast()) };
    vm.attach_current_thread(|env| {
        // SAFETY: 只借用全局引用，不接管。
        let activity = unsafe { jni::objects::JObject::from_raw(env, h.activity.cast()) };
        f(env, &activity)
    })
}

/// LayerActivity.createVideoLayer / setVideoGeometry(x, y, w, h)。
fn call_layer(h: JavaHandles, method: &str, r: (i32, i32, i32, i32)) -> Result<()> {
    use jni::{JValue, jni_sig, jni_str};
    with_env(h, |env, activity| {
        let args = [
            JValue::Int(r.0),
            JValue::Int(r.1),
            JValue::Int(r.2),
            JValue::Int(r.3),
        ];
        if method == "createVideoLayer" {
            env.call_method(
                activity,
                jni_str!("createVideoLayer"),
                jni_sig!("(IIII)V"),
                &args,
            )?;
        } else {
            env.call_method(
                activity,
                jni_str!("setVideoGeometry"),
                jni_sig!("(IIII)V"),
                &args,
            )?;
        }
        Ok(())
    })
}

/// 读 LayerActivity.videoSurface，有就转成 ANativeWindow。
fn java_surface_window(h: JavaHandles, egl: &Egl) -> Result<Option<*mut c_void>> {
    use jni::{jni_sig, jni_str};
    with_env(h, |env, activity| {
        let surface = env
            .get_field(
                activity,
                jni_str!("videoSurface"),
                jni_sig!("Landroid/view/Surface;"),
            )?
            .l()?;
        if surface.is_null() {
            return Ok(None);
        }
        // SAFETY: env 与 surface 在本次 attach 内有效；返回的窗口已 acquire。
        let win = unsafe {
            (egl.ANativeWindow_fromSurface)(env.get_raw().cast(), surface.as_raw().cast())
        };
        Ok((!win.is_null()).then_some(win))
    })
}

fn java_int_field(h: JavaHandles, name: &str) -> Result<i32> {
    use jni::{jni_sig, jni_str};
    with_env(h, |env, activity| {
        let v = match name {
            "surfaceGen" => env.get_field(activity, jni_str!("surfaceGen"), jni_sig!("I"))?,
            _ => env.get_field(activity, jni_str!("releasedGen"), jni_sig!("I"))?,
        };
        Ok(v.i()?)
    })
}

fn java_set_int_field(h: JavaHandles, name: &str, value: i32) -> Result<()> {
    use jni::{JValue, jni_sig, jni_str};
    let _ = name;
    with_env(h, |env, activity| {
        env.set_field(
            activity,
            jni_str!("releasedGen"),
            jni_sig!("I"),
            JValue::Int(value),
        )?;
        Ok(())
    })
}

fn java_string_field(h: JavaHandles, name: &str) -> Result<String> {
    use jni::{jni_sig, jni_str};
    let _ = name;
    with_env(h, |env, activity| {
        let v = env
            .get_field(
                activity,
                jni_str!("layerError"),
                jni_sig!("Ljava/lang/String;"),
            )?
            .l()?;
        if v.is_null() {
            return Ok(String::new());
        }
        let s = jni::objects::JString::cast_local(env, v)?;
        Ok(s.to_string())
    })
}

fn pip_enter(h: JavaHandles) -> Result<()> {
    use jni::{jni_sig, jni_str};
    with_env(h, |env, activity| {
        env.call_method(
            activity,
            jni_str!("enterPictureInPictureMode"),
            jni_sig!(() -> void),
            &[],
        )?;
        Ok(())
    })
}

fn register_java_vm(vm: *mut c_void) -> Result<()> {
    ensure!(!vm.is_null(), "没有 JavaVM");
    type SetJavaVm = unsafe extern "C" fn(*mut c_void, *mut c_void) -> i32;
    // SAFETY: libmpv.so 随包。
    let lib = unsafe { libloading::Library::new("libmpv.so") }?;
    // SAFETY: 签名按 libavcodec/jni.h。
    let set: libloading::Symbol<'_, SetJavaVm> = unsafe { lib.get(b"av_jni_set_java_vm\0") }?;
    // SAFETY: vm 有效。
    let code = unsafe { set(vm, std::ptr::null_mut()) };
    ensure!(code == 0, "av_jni_set_java_vm 返回 {code}");
    std::mem::forget(lib);
    Ok(())
}
