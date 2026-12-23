//! `NativeMpvAdapter`：把 libmpv 包成 ADR-003 的 [`PlayerPort`]（#370）。
//!
//! 由 `spikes/slint-mpv/src/mpv/mod.rs` 收成产品代码：去掉了 spike 的统计线程
//! 与属性直读，留下契约实现、代际状态机与 GL 渲染侧。插帧（#219）要的帧信息
//! 与 mpv 时钟在 [`MpvRender`] 上，片源帧率由事件线程观察。
//!
//! ## 代际（照搬 spike，ADR-003「原生适配器的首批实测」）
//!
//! bump 代际的是调用方，而旧事件还在 mpv 的队列里。事件泵发出 Seek/Open 后
//! **继续用旧代际盖章**，直到 mpv 报 `PLAYBACK_RESTART`（seek）或
//! `FILE_LOADED`（open）才切到新代际，于是旧快照到达时会被
//! [`Stamped::accept`] 丢掉。
//!
//! ## ADR-004 决策三里落在这里的必做项
//!
//! - `BLOCK_FOR_TARGET_TIME = 0`（[`MpvRender::render`]）；
//! - 命令一律走 `*_async`，不从渲染线程发同步命令；
//! - render context 先于 `loadfile` 建好——由调用方保证（见 `player/mod.rs`
//!   的 `pending_open`），这里只提供两步；
//! - 分轨用 `edl://`（`bili_core::media_kit_port::media_uri`，与 v0.1.0 基线
//!   同一种拼法），不碰 `audio-files` 的 `:` 拆分问题。

// libmpv 的 C API 只能经 unsafe 调；每一处都写了 SAFETY 说明。
#![allow(unsafe_code)]

use std::ffi::{CString, c_char, c_int, c_void};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bili_domain::player::{
    Lifecycle, PlaybackEvent, PlaybackState, PlayerCommand, PlayerEventSink, PlayerFailureKind,
    PlayerPort, PlayerSnapshot, TrackId,
};
use bili_domain::player_upscale::UpscalePlan;
use bili_domain::session::{Generation, GenerationGate, SessionId, Stamped};

use super::sys::{
    self, MpvEvent, MpvEventProperty, MpvHandle, MpvLib, MpvRenderContext, cstr, event, format,
};

/// mpv handle 按官方文档是线程安全的，所以允许跨线程。
#[derive(Clone, Copy)]
struct HandlePtr(*mut MpvHandle);
// SAFETY: libmpv 的 client API 可从任意线程调用（client.h「Thread safety」）。
unsafe impl Send for HandlePtr {}
// SAFETY: 同上。
unsafe impl Sync for HandlePtr {}

#[derive(Debug)]
struct GenState {
    /// 事件泵当前盖的章。
    emit: Generation,
    /// 后端确认切换之后要切到的章。
    target: Generation,
    awaiting_restart: bool,
    awaiting_load: bool,
}

/// mpv 实例本身：句柄与几样跨线程只读的东西。[`MpvPlayer`]（UI 线程，发命令、
/// 收事件）与 [`MpvRender`]（渲染线程）各持一份 `Arc`，**最后一份放掉时才
/// `mpv_terminate_destroy`**：render context 必须先于 mpv 实例释放（render.h），
/// Android 上 render context 在独立渲染线程上（ADR-017），UI 线程丢掉播放器时
/// 渲染线程可能还没放手，靠引用计数排出先后，不靠两边互等。
pub struct MpvCore {
    pub(super) live_protocol: Option<Arc<super::live_cc::Protocol>>,
    lib: Arc<MpvLib>,
    handle: HandlePtr,
    /// 事件线程写、渲染线程读的视频属性。
    video: Arc<VideoWatch>,
}

impl Drop for MpvCore {
    fn drop(&mut self) {
        // SAFETY: 最后一份引用：事件泵已由 MpvPlayer::drop 停掉并 join，render
        // context 各自持有一份 Arc、此前已释放。
        unsafe { (self.lib.terminate_destroy)(self.handle.0) };
    }
}

pub struct MpvPlayer {
    core: Arc<MpvCore>,
    gate: GenerationGate,
    gen_state: Arc<Mutex<GenState>>,
    stop: Arc<AtomicBool>,
    pump: Option<std::thread::JoinHandle<()>>,
    /// 下一次 `Open` 从哪里开始播（毫秒）。切清晰度续播用，见 [`Self::set_next_start`]。
    next_start: Option<u64>,
    /// 下一次 `Open` 前要设的属性（缓冲），见 [`Self::set_next_options`]。
    next_options: Vec<(&'static str, String)>,
    /// 初始化后 mpv 的 `scale` / `cscale` 原值：超分关掉时还原成它们，
    /// 不在这里写死某个 mpv 版本的默认值。
    default_scalers: (String, String),
    /// [`SINGLE_PASS`] 里各选项的原值；这个 libmpv 没有的选项不在里面。
    single_pass_defaults: Vec<(&'static str, String)>,
}

impl MpvCore {
    /// 在渲染线程上建 render context。必须在 GL 上下文 current 时调用。
    ///
    /// `on_update` 由 mpv 的线程在「有新帧」时调用，**里面不许调任何 mpv 函数**
    /// （render.h 的要求），只该转去 UI 线程请求重画。
    pub fn create_render(
        self: &Arc<Self>,
        loader: &dyn Fn(&std::ffi::CStr) -> *const c_void,
        on_update: Box<dyn Fn() + Send + Sync>,
    ) -> Result<MpvRender, String> {
        MpvRender::new(Arc::clone(self), loader, on_update)
    }

    /// 视频的显示尺寸（含画面比例与旋转）；还没拿到时为 `None`。
    pub fn video_size(&self) -> Option<(u32, u32)> {
        let packed = self.video.size.load(Ordering::Acquire);
        let (w, h) = ((packed >> 32) as u32, packed as u32);
        (w > 0 && h > 0).then_some((w, h))
    }

    /// 片源的显示旋转角度；未知属性不伪装成零度。
    pub fn video_rotation(&self) -> Option<u32> {
        let rotation = self.video.rotation.load(Ordering::Acquire);
        (rotation != u32::MAX).then_some(rotation)
    }

    /// 片源帧率（媒体时间，与倍速无关）；还没拿到或换片源后尚未更新时为 `None`。
    pub fn container_fps(&self) -> Option<f32> {
        let milli = self.video.fps.load(Ordering::Acquire);
        (milli > 0).then(|| milli as f32 / 1000.0)
    }

    /// 插帧（#219）推迟了画面，声音跟着推迟同样多（微秒，媒体时间）。
    /// 异步写，渲染回调里可以调。同 [`Self::set_volume`]，是后端旋钮，不进契约。
    pub fn set_audio_delay(&self, delay_us: i64) -> Result<(), String> {
        self.set_property_string("audio-delay", &format!("{:.6}", delay_us as f64 / 1e6))
    }

    /// 写属性，同样走异步版本。
    pub(super) fn set_property_string(&self, name: &str, value: &str) -> Result<(), String> {
        let k = cstr(name)?;
        let v = cstr(value)?;
        let mut value_ptr: *const c_char = v.as_ptr();
        // SAFETY: STRING 格式的 data 是 `char**`；异步版在返回前拷走值。
        let code = unsafe {
            (self.lib.set_property_async)(
                self.handle.0,
                0,
                k.as_ptr(),
                format::STRING,
                (&raw mut value_ptr).cast::<c_void>(),
            )
        };
        self.lib.check(code, &format!("设置 mpv 属性 {name}"))
    }
}

impl std::ops::Deref for MpvPlayer {
    type Target = Arc<MpvCore>;

    fn deref(&self) -> &Arc<MpvCore> {
        &self.core
    }
}

impl MpvPlayer {
    /// 跨线程共享的那一半（渲染线程、插帧读属性用；只有 Android 有渲染线程）。
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn core(&self) -> &Arc<MpvCore> {
        &self.core
    }

    /// `options` 是按设置算好的初始化选项（`hwdec` 等，见
    /// `bili_core::prefs::mpv_init_options`），排在固定选项之后、可覆盖它们。
    pub fn new(
        lib: Arc<MpvLib>,
        gate: GenerationGate,
        volume: f32,
        options: &[(&'static str, String)],
        sink: Box<dyn PlayerEventSink>,
    ) -> Result<Self, String> {
        // SAFETY: 无参数；返回空指针时下面就报错返回。
        let handle = unsafe { (lib.create)() };
        if handle.is_null() {
            return Err("mpv_create 返回空指针".to_owned());
        }
        // init 失败时 Self 没建成、Drop 不会跑，handle 由 init 自己销毁。
        Self::init(lib, HandlePtr(handle), gate, volume, options, sink)
    }

    fn init(
        lib: Arc<MpvLib>,
        handle: HandlePtr,
        gate: GenerationGate,
        volume: f32,
        extra: &[(&'static str, String)],
        sink: Box<dyn PlayerEventSink>,
    ) -> Result<Self, String> {
        let destroy = |lib: &MpvLib, err: String| {
            // SAFETY: handle 来自 mpv_create，且尚未交给任何其他所有者。
            unsafe { (lib.terminate_destroy)(handle.0) };
            err
        };
        // 必须在 initialize 之前设：render API 要求 vo=libmpv。
        // `hwdec` 默认沿用基线桌面默认（`HwDecType.kHwdec` 在非 Android 上是
        // `auto`），设置里的值在 `extra` 里覆盖它。
        let fixed: [(&str, String); 7] = [
            ("vo", "libmpv".to_owned()),
            ("hwdec", "auto".to_owned()),
            ("terminal", "no".to_owned()),
            ("idle", "yes".to_owned()),
            // 播完停在最后一帧（报 Ended），不卸掉文件。
            ("keep-open", "yes".to_owned()),
            ("osd-level", "0".to_owned()),
            ("volume", format!("{volume:.0}")),
        ];
        for (key, value) in fixed.iter().chain(extra) {
            let set = || -> Result<(), String> {
                let k = cstr(key)?;
                let v = cstr(value)?;
                // SAFETY: handle 有效，k/v 在调用期间存活。
                let code = unsafe { (lib.set_option_string)(handle.0, k.as_ptr(), v.as_ptr()) };
                lib.check(code, &format!("设置 mpv 选项 {key}"))
            };
            set().map_err(|e| destroy(&lib, e))?;
        }
        // SAFETY: handle 有效且尚未初始化。
        let code = unsafe { (lib.initialize)(handle.0) };
        lib.check(code, "mpv_initialize")
            .map_err(|e| destroy(&lib, e))?;

        for (id, name, fmt) in OBSERVED {
            let observe = || -> Result<(), String> {
                let n = cstr(name)?;
                // SAFETY: handle 已初始化，n 在调用期间存活。
                let code = unsafe { (lib.observe_property)(handle.0, *id, n.as_ptr(), *fmt) };
                lib.check(code, &format!("observe_property {name}"))
            };
            observe().map_err(|e| destroy(&lib, e))?;
        }

        let generation = gate.current();
        let gen_state = Arc::new(Mutex::new(GenState {
            emit: generation,
            target: generation,
            awaiting_restart: false,
            awaiting_load: false,
        }));
        let default_scalers = (
            get_property_text(&lib, handle, "scale").unwrap_or_else(|| "lanczos".to_owned()),
            get_property_text(&lib, handle, "cscale").unwrap_or_else(|| "lanczos".to_owned()),
        );
        let single_pass_defaults = SINGLE_PASS
            .iter()
            .filter_map(|(name, _)| Some((*name, get_property_text(&lib, handle, name)?)))
            .collect();
        let stop = Arc::new(AtomicBool::new(false));
        let video = Arc::new(VideoWatch::default());
        let pump = {
            let pump_lib = Arc::clone(&lib);
            let gen_state = Arc::clone(&gen_state);
            let stop = Arc::clone(&stop);
            let video = Arc::clone(&video);
            let session = gate.session();
            std::thread::Builder::new()
                .name("mpv-events".to_owned())
                .spawn(move || {
                    let mut sink = sink;
                    pump_events(
                        &pump_lib,
                        handle,
                        session,
                        &gen_state,
                        &stop,
                        &video,
                        sink.as_mut(),
                    );
                })
                .map_err(|e| destroy(&lib, format!("起不来 mpv 事件线程：{e}")))?
        };

        // SAFETY: MpvCore 的 Drop 先 terminate_destroy，随后才释放协议上下文。
        let live_protocol = unsafe { super::live_cc::Protocol::register(&lib, handle.0) };
        Ok(Self {
            core: Arc::new(MpvCore {
                lib,
                handle,
                video,
                live_protocol,
            }),
            gate,
            gen_state,
            stop,
            pump: Some(pump),
            next_start: None,
            next_options: Vec::new(),
            default_scalers,
            single_pass_defaults,
        })
    }

    /// 下一次 `Open` 从 `ms` 处开始（`None` 从头）。
    ///
    /// 契约的 `Open` 不带起播位置；切清晰度时先 Open 再 Seek 会先闪一下第 0 秒
    /// 的画面。mpv 的做法是 `loadfile` 前设 `start`，属于后端的具体用法，所以
    /// 作为适配器自己的方法而不是往契约里加字段（spike 的 #210 切清晰度同样
    /// 这么做）。
    pub fn set_next_start(&mut self, ms: Option<u64>) {
        self.next_start = ms;
    }

    /// 下一次 `Open` 之前设这些属性（缓冲大小 / 时长，基线作为 `loadfile` 的
    /// 附加选项传）。同 [`Self::set_next_start`]，是适配器自己的方法。
    pub fn set_next_options(&mut self, options: Vec<(&'static str, String)>) {
        self.next_options = options;
    }

    /// 音量 0–100。ADR-003 的命令集没有音量：它不是 Rust 编排需要知道的播放
    /// 状态，只是平台播放器的一个旋钮，所以不进契约。
    pub fn set_volume(&self, volume: f32) -> Result<(), String> {
        self.set_property_string("volume", &format!("{:.0}", volume.clamp(0.0, 100.0)))
    }

    /// 发命令。**一律走异步版本**：同步的 `mpv_command` 等核心处理完，而核心
    /// 有时在等渲染线程画完一帧；调用点（UI 回调、渲染回调）就在渲染线程上，
    /// 两边互等会冻死窗口（ADR-004 决策三）。
    fn command(&self, args: &[&str]) -> Result<(), String> {
        let owned: Vec<CString> = args
            .iter()
            .map(|a| cstr(a))
            .collect::<Result<Vec<_>, _>>()?;
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        // SAFETY: 参数数组以 NULL 结尾，异步版在返回前拷走参数。
        let code = unsafe { (self.lib.command_async)(self.handle.0, 0, ptrs.as_mut_ptr()) };
        self.lib
            .check(code, &format!("mpv 命令 {}", args.first().unwrap_or(&"")))
    }

    /// 超分（#633）：按 [`UpscalePlan`] 改缩放算法与着色器链。`shader_dir` 是
    /// 着色器文件所在目录；`None`（写不出文件）时只换缩放算法。
    ///
    /// 和音量一样是后端旋钮，不进 ADR-003 的命令集。mpv 收到后自己重编着色器、
    /// 请求重画。
    pub fn apply_upscale(
        &self,
        plan: UpscalePlan,
        shader_dir: Option<&std::path::Path>,
    ) -> Result<(), String> {
        let (scale, cscale) = if plan.hq_scaler {
            (HQ_SCALER, HQ_SCALER)
        } else {
            (
                self.default_scalers.0.as_str(),
                self.default_scalers.1.as_str(),
            )
        };
        self.set_property_string("scale", scale)?;
        self.set_property_string("cscale", cscale)?;
        let single = plan.exact && std::env::var("KK_X_FAST").map_or(true, |v| v != "0");
        eprintln!("[player] 单遍={single}");
        for (name, default) in &self.single_pass_defaults {
            let value = if single {
                single_pass_value(name)
            } else {
                default
            };
            self.set_property_string(name, value)?;
        }
        if single {
            self.set_property_string("scale", "bilinear")?;
            self.set_property_string("cscale", "bilinear")?;
        }
        let shaders = match shader_dir {
            Some(dir) => plan
                .shaders
                .iter()
                .map(|f| dir.join(f).to_string_lossy().into_owned())
                .collect::<Vec<_>>(),
            None => Vec::new(),
        };
        // mpv 的路径列表在 Windows 上用 `;` 分隔，其余平台用 `:`。
        let separator = if cfg!(windows) { ";" } else { ":" };
        self.set_property_string("glsl-shaders", &shaders.join(separator))
    }

    fn mark(&self, f: impl FnOnce(&mut GenState)) {
        if let Ok(mut state) = self.gen_state.lock() {
            state.target = self.gate.current();
            f(&mut state);
        }
    }
}

impl Drop for MpvPlayer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        // SAFETY: handle 仍有效；叫醒阻塞在 wait_event 上的事件泵。
        unsafe { (self.lib.wakeup)(self.handle.0) };
        if let Some(pump) = self.pump.take() {
            let _ = pump.join();
        }
        // mpv 实例随 `core` 的最后一份引用销毁（见 [`MpvCore`]）。
    }
}

impl PlayerPort for MpvPlayer {
    type Error = String;

    fn dispatch(&mut self, command: Stamped<PlayerCommand>) -> Result<(), String> {
        // 过期命令直接丢：调用方 bump 过闸门之后，在途的旧命令不该再生效。
        let Some(command) = command.accept(&self.gate) else {
            return Ok(());
        };
        match command {
            PlayerCommand::Open { source, headers } => {
                self.set_property_string("user-agent", &headers.user_agent)?;
                self.set_property_string("referrer", &headers.referer)?;
                let start = self.next_start.take().map_or_else(
                    || "none".to_owned(),
                    |ms| format!("{:.3}", ms as f64 / 1000.0),
                );
                self.set_property_string("start", &start)?;
                for (key, value) in std::mem::take(&mut self.next_options) {
                    self.set_property_string(key, &value)?;
                }
                self.mark(|s| s.awaiting_load = true);
                let url = bili_core::media_kit_port::media_uri(&source);
                self.command(&["loadfile", &url, "replace"])
            }
            PlayerCommand::Play => self.set_property_string("pause", "no"),
            PlayerCommand::Pause => self.set_property_string("pause", "yes"),
            PlayerCommand::Seek { position_ms } => {
                self.mark(|s| s.awaiting_restart = true);
                let secs = position_ms as f64 / 1000.0;
                self.command(&["seek", &format!("{secs:.3}"), "absolute"])
            }
            PlayerCommand::SetSpeed(speed) => {
                self.set_property_string("speed", &format!("{speed:.3}"))
            }
            PlayerCommand::SelectTracks { video, audio } => {
                if let Some(TrackId(id)) = video {
                    self.set_property_string("vid", &id.to_string())?;
                }
                if let Some(TrackId(id)) = audio {
                    self.set_property_string("aid", &id.to_string())?;
                }
                Ok(())
            }
            // 表面就是 Slint 的 GL 上下文，attach/detach 由 render context 的生死
            // 代表。Android 表面重建后的恢复配方在 `mod.rs`（重开并 seek，#448）。
            PlayerCommand::AttachSurface(_) | PlayerCommand::DetachSurface => Ok(()),
            PlayerCommand::SetLifecycle(lifecycle) => {
                let background = matches!(lifecycle, Lifecycle::Background);
                self.set_property_string("vid", if background { "no" } else { "auto" })
            }
            PlayerCommand::Close => self.command(&["stop"]),
        }
    }
}

/// 渲染线程要的视频属性。渲染线程上不同步取 mpv 属性（#218 §5 坑 1），
/// 由事件线程观察后写进来。
#[derive(Debug)]
struct VideoWatch {
    rotation: AtomicU32,
    /// 显示尺寸（`dwidth` 高 32 位、`dheight` 低 32 位），超分（#633）与插帧用。
    size: AtomicU64,
    /// 片源帧率 `container-fps`（千分之一 fps，0 = 不知道），插帧（#219）定档用。
    fps: AtomicU32,
}

impl Default for VideoWatch {
    fn default() -> Self {
        Self {
            size: AtomicU64::new(0),
            fps: AtomicU32::new(0),
            rotation: AtomicU32::new(u32::MAX),
        }
    }
}

/// 观察的属性：(userdata, 名字, 格式)。
const OBSERVED: &[(u64, &str, c_int)] = &[
    (1, "time-pos", format::DOUBLE),
    (2, "duration", format::DOUBLE),
    (3, "pause", format::FLAG),
    (4, "core-idle", format::FLAG),
    (5, "paused-for-cache", format::FLAG),
    (6, "eof-reached", format::FLAG),
    (7, "speed", format::DOUBLE),
    (8, "vid", format::INT64),
    (9, "aid", format::INT64),
    // 只为诊断日志（`KK_PLAYER_LOG=1`）：实际用上的硬解与 VO 是否已配置。
    (10, "hwdec-current", format::STRING),
    (11, "vo-configured", format::FLAG),
    // 超分（#633）按视频显示尺寸判断要不要放大。
    (12, "dwidth", format::INT64),
    (13, "dheight", format::INT64),
    // 插帧（#219）按片源帧率定档。
    (14, "container-fps", format::DOUBLE),
    (15, "video-params/rotate", format::INT64),
];

#[derive(Debug, Default, Clone, Copy)]
struct Observed {
    position_ms: u64,
    duration_ms: Option<u64>,
    paused: bool,
    core_idle: bool,
    cache_pause: bool,
    eof: bool,
    speed: f32,
    loaded: bool,
    vid: Option<i64>,
    aid: Option<i64>,
    dwidth: i64,
    dheight: i64,
    container_fps: f64,
    rotation: Option<u32>,
}

impl Observed {
    fn packed_video_size(self) -> u64 {
        let w = u64::try_from(self.dwidth)
            .unwrap_or(0)
            .min(u64::from(u32::MAX));
        let h = u64::try_from(self.dheight)
            .unwrap_or(0)
            .min(u64::from(u32::MAX));
        (w << 32) | h
    }

    fn milli_fps(self) -> u32 {
        if self.container_fps.is_finite() && self.container_fps > 0.0 {
            (self.container_fps * 1000.0)
                .round()
                .min(f64::from(u32::MAX)) as u32
        } else {
            0
        }
    }

    fn snapshot(self) -> PlayerSnapshot {
        let state = if !self.loaded {
            PlaybackState::Opening
        } else if self.eof {
            PlaybackState::Ended
        } else if self.paused {
            PlaybackState::Paused
        } else if self.cache_pause || self.core_idle {
            // core-idle 为真而 pause 为假：后端在等数据或在 seek。
            PlaybackState::Buffering
        } else {
            PlaybackState::Playing
        };
        PlayerSnapshot {
            position_ms: self.position_ms,
            duration_ms: self.duration_ms,
            state,
            speed: if self.speed > 0.0 { self.speed } else { 1.0 },
            video_track: self.vid.map(TrackId),
            audio_track: self.aid.map(TrackId),
        }
    }
}

/// 超分档位用的高质量缩放算法（mpv `profile=high-quality` 的 `scale`）。
#[cfg(not(target_os = "android"))]
const HQ_SCALER: &str = "ewa_lanczossharp";
/// Android 上不用 EWA（圆形核）缩放：Adreno 740（GLES 3.2）上 360P 放大到
/// 全屏时 `ewa_lanczossharp` 出现横竖网格接缝（#636 实测），桌面 GL 与 Mesa
/// 的 GLES 上都正常。换成可分离的 `spline36`。属后端选项的平台差异，留在宿主。
#[cfg(target_os = "android")]
const HQ_SCALER: &str = "spline36";

/// 片源与播放区像素一一对应（[`UpscalePlan::exact`]）时改成这些值，mpv 就自动
/// 走一遍画完的路径（`gpu-dumb-mode=auto` 的条件）。默认值下它要把两个色度平面
/// 合并、放大（横竖各一遍）、转 RGB、再加抖动画到目标，共五遍整屏或半屏贴图。
///
/// 1:1 时亮度不缩放，这几项只对缩放有意义，所以唯一的画面差别是色度从 lanczos
/// 放大变成双线性放大。
const SINGLE_PASS: [(&str, &str); 4] = [
    ("dscale", "bilinear"),
    ("correct-downscaling", "no"),
    ("linear-downscaling", "no"),
    ("sigmoid-upscaling", "no"),
];

fn single_pass_value(name: &str) -> &'static str {
    SINGLE_PASS
        .iter()
        .find(|(n, _)| *n == name)
        .map_or("no", |(_, v)| *v)
}

/// 同步读一个字符串属性。**只在初始化阶段用**（还没有 render context，不会
/// 与渲染线程互等）；之后一律异步。
fn get_property_text(lib: &MpvLib, handle: HandlePtr, name: &str) -> Option<String> {
    let n = cstr(name).ok()?;
    // SAFETY: handle 已初始化，n 在调用期间存活；返回值由 mpv 分配、用 mpv_free 释放。
    unsafe {
        let raw = (lib.get_property_string)(handle.0, n.as_ptr());
        if raw.is_null() {
            return None;
        }
        let text = std::ffi::CStr::from_ptr(raw).to_string_lossy().into_owned();
        (lib.free)(raw.cast::<c_void>());
        Some(text)
    }
}

/// 事件泵。高频的 time-pos 在这里**合并**成最多每 40 ms 一个快照，
/// 不逐帧过桥（ADR-003「适配器不得每帧一次调用」）。
fn pump_events(
    lib: &MpvLib,
    handle: HandlePtr,
    session: SessionId,
    gen_state: &Mutex<GenState>,
    stop: &AtomicBool,
    video: &VideoWatch,
    sink: &mut dyn PlayerEventSink,
) {
    let mut observed = Observed::default();
    let mut dirty = false;
    // 正在打开（START_FILE 之后、FILE_LOADED 之前）的文件属于哪一代。
    let mut starting: Option<Generation> = None;
    let mut last_emit = Instant::now()
        .checked_sub(Duration::from_secs(1))
        .unwrap_or_else(Instant::now);
    let emit = |sink: &mut dyn PlayerEventSink, event: PlaybackEvent, generation: Generation| {
        sink.emit(Stamped::new(session, generation, event));
    };

    while !stop.load(Ordering::Acquire) {
        // SAFETY: handle 在 MpvPlayer 存活期间有效，Drop 先停泵再销毁。
        let raw = unsafe { (lib.wait_event)(handle.0, 0.05) };
        if raw.is_null() {
            continue;
        }
        // SAFETY: wait_event 返回的指针在下一次 wait_event 之前有效。
        let event: MpvEvent = unsafe { *raw };
        let Ok(generation) = gen_state.lock().map(|s| s.emit) else {
            break;
        };

        match event.event_id {
            event::NONE => {}
            event::SHUTDOWN => {
                emit(sink, PlaybackEvent::Closed, generation);
                break;
            }
            event::START_FILE => {
                starting = gen_state.lock().ok().map(|s| s.target);
                observed.loaded = false;
                // FILE_LOADED 可能早于新 time-pos，旧时钟会一次耗尽重连后的预取字幕。
                observed.position_ms = 0;
                // 属性「不可用」时 apply_property 保留旧值，新文件的帧率没报上来
                // 之前别让插帧拿上一个文件的帧率定档。
                observed.container_fps = 0.0;
                video.fps.store(0, Ordering::Release);
                observed.rotation = None;
                observed.dwidth = 0;
                observed.dheight = 0;
                video.size.store(0, Ordering::Release);
                video.rotation.store(u32::MAX, Ordering::Release);
                dirty = true;
            }
            event::FILE_LOADED => {
                starting = None;
                observed.loaded = true;
                observed.eof = false;
                dirty = true;
                if let Some(promoted) = promote(gen_state, Trigger::Load) {
                    emit(sink, PlaybackEvent::Snapshot(observed.snapshot()), promoted);
                    last_emit = Instant::now();
                    dirty = false;
                }
            }
            event::PLAYBACK_RESTART => {
                if let Some(promoted) = promote(gen_state, Trigger::Restart) {
                    emit(
                        sink,
                        PlaybackEvent::SeekCompleted {
                            position_ms: observed.position_ms,
                        },
                        promoted,
                    );
                    emit(sink, PlaybackEvent::Snapshot(observed.snapshot()), promoted);
                    last_emit = Instant::now();
                    dirty = false;
                }
            }
            event::END_FILE => {
                // 还没打开成功就失败的，不会有 FILE_LOADED 来切代际：按旧代际发出去
                // 会被当成过期事件丢掉，界面一直停在「加载中」。只在这之后没有再
                // 打开别的时才切，免得把上一个文件的失败算到新文件头上。
                let opening = starting.take();
                let failed_in = || {
                    let current = gen_state.lock().ok().map(|s| s.target);
                    opening
                        .filter(|g| current == Some(*g))
                        .and_then(|_| promote(gen_state, Trigger::Load))
                        .unwrap_or(generation)
                };
                // SAFETY: END_FILE 的 data 指向 mpv_event_end_file。
                match unsafe { end_file_reason(event.data) } {
                    Some((4, code)) => {
                        // CDN 拉流的 HTTP 状态 mpv 只写进日志（ffmpeg 的
                        // 「HTTP error 403」），END_FILE 只带错误码；两样都记下来。
                        eprintln!(
                            "[player] mpv 播放失败（拉流 / 解码）：{}（{code}）",
                            lib.error_text(code)
                        );
                        emit(sink, PlaybackEvent::Failed(failure_kind(code)), failed_in());
                    }
                    Some((0, _)) => {
                        observed.eof = true;
                        emit(
                            sink,
                            PlaybackEvent::Snapshot(observed.snapshot()),
                            generation,
                        );
                    }
                    _ => {}
                }
            }
            event::COMMAND_REPLY | event::SET_PROPERTY_REPLY => {
                // 命令本身失败（属性名打错之类）和播放失败不是一回事，只记日志。
                if event.error < 0 {
                    eprintln!("[player] mpv 异步命令失败：{}", lib.error_text(event.error));
                }
            }
            event::PROPERTY_CHANGE => {
                apply_property(&mut observed, event.reply_userdata, event.data);
                video
                    .size
                    .store(observed.packed_video_size(), Ordering::Release);
                video.fps.store(observed.milli_fps(), Ordering::Release);
                video
                    .rotation
                    .store(observed.rotation.unwrap_or(u32::MAX), Ordering::Release);
                dirty = true;
            }
            _ => {}
        }

        if dirty && last_emit.elapsed() >= Duration::from_millis(40) {
            emit(
                sink,
                PlaybackEvent::Snapshot(observed.snapshot()),
                generation,
            );
            last_emit = Instant::now();
            dirty = false;
        }
    }
}

enum Trigger {
    Load,
    Restart,
}

/// 后端确认切换之后，把事件泵的章切到 target。没在等就返回 `None`。
fn promote(gen_state: &Mutex<GenState>, trigger: Trigger) -> Option<Generation> {
    let mut state = gen_state.lock().ok()?;
    let waiting = match trigger {
        Trigger::Load => std::mem::take(&mut state.awaiting_load),
        Trigger::Restart => std::mem::take(&mut state.awaiting_restart),
    };
    if !waiting {
        return None;
    }
    state.emit = state.target;
    Some(state.emit)
}

fn apply_property(observed: &mut Observed, id: u64, data: *mut c_void) {
    if data.is_null() {
        return;
    }
    // SAFETY: PROPERTY_CHANGE 的 data 指向 mpv_event_property。
    let property: MpvEventProperty = unsafe { *data.cast::<MpvEventProperty>() };
    if property.data.is_null() {
        if id == 15 {
            observed.rotation = None;
        }
        // 其他属性不可用时保留旧值，清零会让 UI 闪一下；旋转未知必须禁用遮罩。
        return;
    }
    // SAFETY: 下面每个分支都先核对了 format，按对应 C 类型读。
    unsafe {
        match (id, property.format) {
            (1, format::DOUBLE) => {
                let secs = *property.data.cast::<f64>();
                if secs.is_finite() && secs >= 0.0 {
                    observed.position_ms = (secs * 1000.0) as u64;
                }
            }
            (2, format::DOUBLE) => {
                let secs = *property.data.cast::<f64>();
                observed.duration_ms =
                    (secs.is_finite() && secs > 0.0).then_some((secs * 1000.0) as u64);
            }
            (3, format::FLAG) => observed.paused = *property.data.cast::<c_int>() != 0,
            (4, format::FLAG) => observed.core_idle = *property.data.cast::<c_int>() != 0,
            (5, format::FLAG) => observed.cache_pause = *property.data.cast::<c_int>() != 0,
            (6, format::FLAG) => observed.eof = *property.data.cast::<c_int>() != 0,
            (7, format::DOUBLE) => observed.speed = *property.data.cast::<f64>() as f32,
            (8, format::INT64) => observed.vid = Some(*property.data.cast::<i64>()),
            (9, format::INT64) => observed.aid = Some(*property.data.cast::<i64>()),
            (12, format::INT64) => observed.dwidth = *property.data.cast::<i64>(),
            (13, format::INT64) => observed.dheight = *property.data.cast::<i64>(),
            (14, format::DOUBLE) => observed.container_fps = *property.data.cast::<f64>(),
            (15, format::INT64) => {
                observed.rotation = u32::try_from(*property.data.cast::<i64>()).ok()
            }
            (10, format::STRING) => {
                let text = *property.data.cast::<*const c_char>();
                // Android 上没法设环境变量，而硬解有没有静默退到 -copy 只有
                // 这一行能看出来（SPIKE-002 坑 1），那边总是打。只在变化时来。
                let wanted = super::log_enabled() || cfg!(target_os = "android");
                if !text.is_null() && wanted {
                    let text = std::ffi::CStr::from_ptr(text).to_string_lossy();
                    println!("[player] hwdec-current={text}");
                }
            }
            (11, format::FLAG) if super::log_enabled() => {
                println!(
                    "[player] vo-configured={}",
                    *property.data.cast::<c_int>() != 0
                );
            }
            _ => {}
        }
    }
}

/// `mpv_event_end_file` 的前两个字段：reason 与 error。
unsafe fn end_file_reason(data: *mut c_void) -> Option<(c_int, c_int)> {
    if data.is_null() {
        return None;
    }
    #[repr(C)]
    struct EndFileHead {
        reason: c_int,
        error: c_int,
    }
    // SAFETY: 调用方保证 data 指向 mpv_event_end_file，其前两个字段如上。
    let head = unsafe { &*data.cast::<EndFileHead>() };
    Some((head.reason, head.error))
}

/// mpv 错误码 → 契约里的失败类别（与 `bili_core::media_kit_port::failure_code`
/// 同一张表）。
fn failure_kind(code: c_int) -> PlayerFailureKind {
    bili_core::media_kit_port::failure_code(code)
}

/// GL 渲染侧。与 [`MpvPlayer`] 分开，因为它**只能**在渲染线程上用。
pub struct MpvRender {
    /// 持有一份，mpv 实例就活到 render context 释放之后（见 [`MpvCore`]）。
    /// 时钟（`mpv_get_time_us`，插帧 #219）也从它取。
    core: Arc<MpvCore>,
    ctx: *mut MpvRenderContext,
    /// 交给 mpv 的回调上下文；必须活到回调被注销之后。
    _on_update: Box<Box<dyn Fn() + Send + Sync>>,
}

// 传给 mpv 的 get_proc_address 蹦床。Slint 只在渲染回调期间借出 loader，而 mpv
// 可能在 create 之后继续解析函数，所以用线程局部存当前有效的 loader，回调结束
// 时清掉——宁可返回 null 让 mpv 报错，也不留悬垂指针。
crate::ui_local::ui_local! {
    static LOADER: std::cell::Cell<*const c_void> =
        const { std::cell::Cell::new(std::ptr::null()) };
}

type LoaderRef<'a> = &'a dyn Fn(&std::ffi::CStr) -> *const c_void;

struct LoaderGuard;

impl LoaderGuard {
    fn new(holder: *const LoaderRef<'_>) -> Self {
        LOADER.with(|slot| slot.set(holder.cast::<c_void>()));
        Self
    }
}

impl Drop for LoaderGuard {
    fn drop(&mut self) {
        LOADER.with(|slot| slot.set(std::ptr::null()));
    }
}

unsafe extern "C" fn get_proc_address(_ctx: *mut c_void, name: *const c_char) -> *mut c_void {
    let holder = LOADER.with(std::cell::Cell::get);
    if holder.is_null() || name.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: holder 由 LoaderGuard 设置，guard 存活期间指向有效的 LoaderRef。
    let loader = unsafe { *holder.cast::<LoaderRef<'_>>() };
    // SAFETY: mpv 传来的是以 NUL 结尾的函数名。
    let name = unsafe { std::ffi::CStr::from_ptr(name) };
    // mpv 0.41 每帧漏一个 GLsync（#797），同步对象的三个函数换成替身。
    if let Some(shim) = super::gl_sync::intercept(name, loader) {
        return shim;
    }
    loader(name).cast_mut()
}

unsafe extern "C" fn on_render_update(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    // SAFETY: ctx 是 MpvRender 持有的 Box<Box<dyn Fn>>，注销回调前一直有效。
    let callback = unsafe { &*ctx.cast::<Box<dyn Fn() + Send + Sync>>() };
    callback();
}

impl MpvRender {
    fn new(
        core: Arc<MpvCore>,
        loader: &dyn Fn(&std::ffi::CStr) -> *const c_void,
        on_update: Box<dyn Fn() + Send + Sync>,
    ) -> Result<Self, String> {
        let (lib, handle) = (&core.lib, core.handle);
        let holder: LoaderRef<'_> = loader;
        let _guard = LoaderGuard::new(&raw const holder);

        let api = cstr("opengl")?;
        let mut init = sys::MpvOpenglInitParams {
            get_proc_address: Some(get_proc_address),
            get_proc_address_ctx: std::ptr::null_mut(),
        };
        let mut params = [
            sys::MpvRenderParam {
                type_: sys::render_param::API_TYPE,
                data: api.as_ptr().cast::<c_void>().cast_mut(),
            },
            sys::MpvRenderParam {
                type_: sys::render_param::OPENGL_INIT_PARAMS,
                data: (&raw mut init).cast::<c_void>(),
            },
            sys::MpvRenderParam {
                type_: sys::render_param::INVALID,
                data: std::ptr::null_mut(),
            },
        ];
        let mut ctx: *mut MpvRenderContext = std::ptr::null_mut();
        // SAFETY: 调用方在 GL 上下文 current 的渲染回调里调用；参数数组以
        // INVALID 结尾，api/init 在调用期间存活。
        let code =
            unsafe { (lib.render_context_create)(&raw mut ctx, handle.0, params.as_mut_ptr()) };
        lib.check(code, "mpv_render_context_create")?;

        let on_update = Box::new(on_update);
        let cb_ctx = (&raw const *on_update).cast_mut().cast::<c_void>();
        // SAFETY: ctx 刚建好；cb_ctx 指向的 Box 随 Self 存活，Drop 时先注销。
        unsafe { (lib.render_context_set_update_callback)(ctx, Some(on_render_update), cb_ctx) };
        Ok(Self {
            ctx,
            core,
            _on_update: on_update,
        })
    }

    /// 有没有新帧等着画（顺带满足 render.h「update 回调之后要调 update」）。
    pub fn has_new_frame(&self) -> bool {
        // SAFETY: ctx 有效，只在渲染线程上调用。
        let flags = unsafe { (self.core.lib.render_context_update)(self.ctx) };
        flags & sys::RENDER_UPDATE_FRAME != 0
    }

    /// 下一张要画的帧的信息（[`Self::has_new_frame`] 之后、[`Self::render`]
    /// 之前取）。取不到时给默认值：`target_time` 为 0，插帧按「现在」算。
    pub fn next_frame_info(&self) -> sys::MpvRenderFrameInfo {
        let mut info = sys::MpvRenderFrameInfo::default();
        let param = sys::MpvRenderParam {
            type_: sys::render_param::NEXT_FRAME_INFO,
            data: (&raw mut info).cast::<c_void>(),
        };
        // SAFETY: ctx 有效，只在渲染线程上调用；info 在调用期间存活。
        let code = unsafe { (self.core.lib.render_context_get_info)(self.ctx, param) };
        if code < 0 {
            return sys::MpvRenderFrameInfo::default();
        }
        info
    }

    /// mpv 的时钟（微秒），源帧的 `target_time` 在这条轴上。
    pub fn time_us(&self) -> i64 {
        // SAFETY: handle 在 render context 存活期间有效，见字段说明。
        unsafe { (self.core.lib.get_time_us)(self.core.handle.0) }
    }

    /// 把当前帧画进给定的 FBO。调用方保证 GL 上下文 current、`fbo` 可用。
    pub fn render(
        &self,
        fbo: u32,
        width: u32,
        height: u32,
        loader: &dyn Fn(&std::ffi::CStr) -> *const c_void,
    ) -> Result<(), String> {
        let holder: LoaderRef<'_> = loader;
        let _guard = LoaderGuard::new(&raw const holder);
        let mut target = sys::MpvOpenglFbo {
            fbo: c_int::try_from(fbo).unwrap_or(0),
            w: c_int::try_from(width).unwrap_or(0),
            h: c_int::try_from(height).unwrap_or(0),
            internal_format: 0,
        };
        // 画进自己的纹理、不翻转，出来的纹理第 0 行就是画面顶边，Slint 按默认的
        // 左上原点（`BorrowedOpenGLTextureOrigin::TopLeft`）用即可。实测
        // （macOS / femtovg）：标成 BottomLeft 时画面上下颠倒。spike 画进窗口的
        // 默认 framebuffer 时要 `flip_y = true`，两者不矛盾。
        let mut flip: c_int = 0;
        // 不给这个参数时 mpv 会阻塞到该帧的目标显示时刻，UI 线程被视频帧率
        // 拖住（ADR-004 决策三，Windows dryrun 坑 3）。
        let mut block: c_int = 0;
        let mut params = [
            sys::MpvRenderParam {
                type_: sys::render_param::OPENGL_FBO,
                data: (&raw mut target).cast::<c_void>(),
            },
            sys::MpvRenderParam {
                type_: sys::render_param::FLIP_Y,
                data: (&raw mut flip).cast::<c_void>(),
            },
            sys::MpvRenderParam {
                type_: sys::render_param::BLOCK_FOR_TARGET_TIME,
                data: (&raw mut block).cast::<c_void>(),
            },
            sys::MpvRenderParam {
                type_: sys::render_param::INVALID,
                data: std::ptr::null_mut(),
            },
        ];
        // SAFETY: 见函数文档；参数数组以 INVALID 结尾。
        let code = unsafe { (self.core.lib.render_context_render)(self.ctx, params.as_mut_ptr()) };
        self.core.lib.check(code, "mpv_render_context_render")
    }
}

impl Drop for MpvRender {
    fn drop(&mut self) {
        // SAFETY: 先注销回调再释放；须在 GL 上下文仍在时调用（RenderingTeardown）。
        unsafe {
            (self.core.lib.render_context_set_update_callback)(
                self.ctx,
                None,
                std::ptr::null_mut(),
            );
            (self.core.lib.render_context_free)(self.ctx);
        }
        // mpv 释放时不删它的 vsync fence（#797），剩下的由我们删。
        super::gl_sync::release_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffering_is_not_paused() {
        let observed = Observed {
            loaded: true,
            core_idle: true,
            ..Observed::default()
        };
        assert_eq!(observed.snapshot().state, PlaybackState::Buffering);
    }

    #[test]
    fn pause_wins_over_core_idle() {
        let observed = Observed {
            loaded: true,
            core_idle: true,
            paused: true,
            ..Observed::default()
        };
        assert_eq!(observed.snapshot().state, PlaybackState::Paused);
    }

    #[test]
    fn nothing_is_opening_until_the_file_is_loaded() {
        assert_eq!(Observed::default().snapshot().state, PlaybackState::Opening);
    }

    #[test]
    fn the_stamp_only_advances_once_the_backend_confirms() {
        let gate = GenerationGate::new(SessionId(7));
        let old = gate.current();
        let state = Mutex::new(GenState {
            emit: old,
            target: old,
            awaiting_restart: false,
            awaiting_load: false,
        });
        let target = gate.bump();
        if let Ok(mut guard) = state.lock() {
            guard.target = target;
            guard.awaiting_restart = true;
        }
        let stale = Stamped::new(gate.session(), old, PlaybackEvent::Closed);
        assert!(stale.accept(&gate).is_none());
        assert_eq!(promote(&state, Trigger::Restart), Some(target));
        assert_eq!(promote(&state, Trigger::Restart), None);
    }
}
