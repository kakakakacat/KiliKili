//! 播放器（RFC-0001 §7.2 模块 3，#370）：libmpv 渲染进 Slint，取流选流在 Rust。
//!
//! 分工：
//!
//! - `sys` / `mpv`：libmpv 的 dlopen 与 ADR-003 `PlayerPort` 适配器（由
//!   `spikes/slint-mpv` 收来）；
//! - `gl`：回调内的 GL 纹理；Apple 的 `gl_apple.rs` 则在渲染线程画 IOSurface，
//!   `apple_import.rs` 在 UI 线程零拷贝导入 Slint Metal（#784）；
//! - `gl_sync`：替 libmpv 0.41 删它每帧漏掉的 `GLsync`（#797）；
//! - `fetch`：取详情 / 取流（`bili_api`）；
//! - `interp`：插帧（#219）的宿主部分，规则在 `player_interp`；
//! - `danmaku_gl`：弹幕画进视频纹理（#789），条目与时钟在 `crate::danmaku`；
//! - `pipeline`：出帧流水线（mpv → 插帧 → 弹幕 → 输出端），不碰 Slint 与
//!   [`Core`]，ADR-017 决策一（#784）；
//! - `render_thread`（Apple 对应 `render_thread_apple.rs`，Windows / Linux 对应 `render_thread_desktop.rs`）/ `layer`：流水线搬到
//!   独立渲染线程，输出为共享缓冲或窗口下方的图层，ADR-017 决策三、四；
//! - 本文件：把 `ui/player.slint` 的 `Player` 全局接到上面几样上。选流规则
//!   全在 `bili_core::play_plan`，这里不做任何「挑哪一条」的决定。
//!
//! 线程：mpv 的事件泵在自己的线程上，事件经 `invoke_from_event_loop` 回 UI
//! 线程；取流在 tokio 上；Android 的出帧在渲染线程上，与 UI 线程只传值。所有状态（[`Core`]）只在 UI 线程上碰，放在
//! thread_local 里，渲染回调与 Slint 回调都从那里取。
//!
//! **一个窗口只能装一个渲染回调**（`set_rendering_notifier` 第二次调用返回
//! `AlreadySet`）。播放器在启动时就装上，别的模块以后要用 GL 回调得与这里合并。

#[cfg(any(target_os = "ios", target_os = "macos"))]
mod apple_import;
#[cfg(any(target_os = "ios", target_os = "macos"))]
mod apple_native;
pub mod audio_out;
mod danmaku_gl;
#[cfg(any(target_os = "windows", target_os = "linux"))]
mod desktop_context;
#[cfg(target_os = "android")]
mod egl_android;
mod failover;
mod fetch;
mod gesture;
#[cfg(not(any(target_os = "ios", target_os = "macos")))]
mod gl;
#[cfg(any(target_os = "ios", target_os = "macos"))]
#[path = "gl_apple.rs"]
mod gl;
#[cfg(any(target_os = "windows", target_os = "linux"))]
mod gl_desktop;
mod gl_sync;
mod heartbeat;
mod interp;
#[cfg(target_os = "ios")]
pub(crate) mod ios_media;
#[cfg(any(target_os = "android", target_os = "ios", target_os = "macos"))]
mod layer;
#[cfg(any(target_os = "windows", target_os = "linux"))]
#[path = "layer_desktop.rs"]
mod layer;
mod live_cc;
mod mpv;
mod online_subtitle;
mod pipeline;
#[cfg(target_os = "android")]
mod render_thread;
#[cfg(any(target_os = "ios", target_os = "macos"))]
#[path = "render_thread_apple.rs"]
mod render_thread;
#[cfg(any(target_os = "windows", target_os = "linux"))]
#[path = "render_thread_desktop.rs"]
mod render_thread;
pub(crate) mod resume;
pub mod shutdown;
mod steps;
pub mod subtitles;
mod sys;
mod upscale;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_core::cdn_failover::SourceCandidates;
use bili_core::live_subtitle::FlvAttempt;
use bili_core::media_select::VideoCodec;
use bili_core::play_plan::{self, PlayPlan, PlayPrefs};
use bili_domain::play_failure::PlayFailure;
use bili_domain::play_preview::{self, EndScreen, PreviewEndPrompt, PreviewReason};
use bili_domain::playback_speed;
use bili_domain::player::{
    EndOutcome, Lifecycle, MediaSource, PlaybackEvent, PlaybackState, PlayerCommand,
    PlayerEventSink, PlayerFailureKind, PlayerPort,
};
use bili_domain::player_upscale::{self, UpscaleLevel, UpscalePlan};
use bili_domain::playurl::PlayUrl;
use bili_domain::session::{GenerationGate, SessionId, Stamped};
use player_interp::{Event as InterpEvent, Setting as InterpSetting};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::session::{Session, api};
use crate::store::Store;
use crate::{AppWindow, Player, PlayerPhase, QualityItem};

use mpv::MpvPlayer;
use sys::MpvLib;

/// SurfaceView 的表面来去（`MainActivity` 经 `android_host` 的 JNI 转过来，Java UI 线程）。
#[cfg(target_os = "android")]
pub use render_thread::{layer_placed, surface_created, surface_destroyed, window_from_surface};

/// 调试日志（`KK_PLAYER_LOG=1`）：每秒打一行后端报告的位置，用来在拍不到
/// 画面时证明真的在播。
fn log_enabled() -> bool {
    std::env::var("KK_PLAYER_LOG").is_ok_and(|v| v == "1")
}

struct Core {
    #[cfg(target_os = "ios")]
    ios_media: ios_media::Media,
    app: slint::Weak<AppWindow>,
    rt: tokio::runtime::Handle,
    session: Arc<Session>,
    lib: Option<Result<Arc<MpvLib>, String>>,
    player: Option<MpvPlayer>,
    /// 出帧流水线：render context、视频纹理、插帧、弹幕的 GL 侧。
    pipe: pipeline::Pipeline<gl::VideoSurface>,
    /// 播放区的逻辑尺寸（Slint 报来的）。物理像素 [`Self::surface_size`] 在渲染
    /// 时按窗口当前的缩放算：窗口挪到缩放不同的屏上时逻辑尺寸不变、
    /// `changed width` 不触发，只在 Slint 里换算会漏掉这一下（#633 实测：
    /// 1.0 建窗、挪到 1.5 的屏，纹理停在 1600×900、由 Slint 拉到 2400×1350）。
    surface_logical: (f32, f32),
    gate: GenerationGate,
    /// render context 建好之前不能 `loadfile`（ADR-004 决策三），先存着。
    pending_open: Option<MediaSource>,
    /// 当前打开的视频；用来丢掉过期的取流结果，以及「重试」。
    target: Option<(String, i64)>,
    request: u64,
    /// 实际在播的分 P（`target` 里的 cid 可能是 0，取流后才知道），投屏用。
    playing_cid: i64,
    play: Option<PlayUrl>,
    plan: Option<PlayPlan>,
    prefs: PlayPrefs,
    position_ms: u64,
    duration_ms: u64,
    volume: f32,
    volume_before_mute: f32,
    store: Rc<Store>,
    /// 用户选的倍速（#399），记在本地存储里，下次打开沿用（基线
    /// `rememberedPlaybackSpeed`）。长按期间不变，松手回到它。
    speed: f64,
    /// 倍速档位（基线 `Pref.speedList`，倍速设置页 #619 可改）。
    speeds: Vec<f64>,
    /// 默认长按倍速（基线 `Pref.longPressSpeedDefault`）。
    long_press_speed: f64,
    /// 动态长按倍速：长按时按当前倍速翻倍（基线 `enableAutoLongPressSpeed`）。
    auto_long_press: bool,
    long_pressing: bool,
    last_log: std::time::Instant,
    /// 调试出图（`KK_PLAY_PAUSE_MS`）：播到这个位置暂停一次，让控制层露出来。
    debug_pause_at: Option<u64>,
    /// 调试（`KK_PLAY_SWITCH=n`）：播到 4 秒时切到清晰度菜单的第 n 项一次。
    debug_switch: Option<usize>,
    /// 这次取流回来后从哪里起播（毫秒）。未指定时查本机和取流进度。
    start_ms: Option<u64>,
    progress_key: Option<String>,
    suggest_part: bool,
    /// 这一次播完已经通知过（#433 播完换下一集）；离开「已播完」再复位。
    ended_notified: bool,
    /// 最近一次快照的播放状态（#864 判断「已播放结束」用）。
    last_state: PlaybackState,
    /// 这一次播完后的去向（#864）：`play_all::on_ended` 处理完才知道；离开
    /// 「已播完」复位为 `None`。
    end_outcome: Option<EndOutcome>,
    /// 这次取流时取流槽位有没有登录（#882，试看结束的提示用）。
    play_logged_in: bool,
    /// 这次取到的是试看片段时，为什么只给试看（#888）；不是试看为 `None`。
    preview_reason: Option<PreviewReason>,
    /// 从结束层 / 错误层点「登录」时的请求号（#888）：登录成功后还停在这一条
    /// 就自动重新取流，见 [`logged_in`]。
    login_request: Option<u64>,
    /// 直播模式（#566）：地址由 [`crate::live_room`] 选好直接给，没有 `plan`、
    /// 不能拖动、不变速、不开空降助手、不报播完。
    live: bool,
    live_cc: Option<(live_cc::Captions, FlvAttempt)>,
    live_cc_enabled: bool,
    /// 在播放器里手动切过的清晰度偏好（`VideoQualityPref::after_manual_pick`）。
    /// 基线记在播放器控制器的 `cacheVideoQa` 上、不写回设置；这里同样只记在
    /// 本次运行里，设置页改了画质 / HDR 开关时作废（[`quality_settings_changed`]）。
    manual_quality: Option<bili_core::quality::VideoQualityPref>,
    /// 上一次告诉直播间的「在播」（#567），只在变化时通知。
    live_playing: bool,
    /// 用户选的超分档位（#633），记在本地存储里。
    upscale: UpscaleLevel,
    /// 已经交给 mpv 的超分处理；`None` 表示还没交过（新建的播放器、刚换档），
    /// 下一次渲染一定重设。
    upscale_applied: Option<UpscalePlan>,
    /// 着色器目录：首次使用时释放文件（iOS 只定位 bundle）；外层 `None` 是还没试过。
    shader_dir: Option<Option<std::path::PathBuf>>,
    /// 离线播放（#652）在播的本地文件；网络视频、直播时为 `None`。
    local: Option<LocalSource>,
    /// 详情页登记的这条 BV 的取流线索（#867 / #888），见 [`DetailHint`]。
    detail_hint: Option<DetailHint>,
    /// 这一集的播放进度心跳（#917）；不发时为 `None`。
    heart: Option<heartbeat::Armed>,
    /// 最近一次交给 [`start`] 的媒体，表面重建后重开用（#448）。
    opened: Option<MediaSource>,
    /// 点播连不上时换线路。
    failover: failover::Watch,
    /// render context 随表面一起销毁过，下次建好后要重开 [`Self::opened`]：
    /// 只换回视频轨不出画面（ADR-004 Android 恢复配方，SPIKE-002 坑 5）。
    reopen: bool,
    /// 退后台时因「后台继续播放」关着而替用户暂停了，回前台要接着播。
    paused_for_background: bool,
    /// 上一次打开时设过音量均衡滤镜（`lavfi-complex` 是全局属性，下一次打开
    /// 不要时得清掉）。
    filter_set: bool,
    /// 上一次报给系统的「在播 + 视频尺寸」（常亮与画中画来源，#448），只在
    /// 变化时再报。
    reported_playing: (bool, Option<(u32, u32)>),
    /// 进画中画时是替用户切进全屏布局的，出来要切回去（#448）。
    pip_fullscreen: bool,
    /// 插帧（#219，设置记在本地存储里）开着时每秒一次：平台读数、刷新率请求、播放信息里的帧率。
    interp_timer: slint::Timer,
    /// 五端的出帧流水线在独立渲染线程上（ADR-017，#784；Android 从 API 26 起），
    /// [`Self::pipe`] 闲着。`None` 时走「回调内」。
    #[cfg(any(unix, windows))]
    thread: Option<layer::ThreadVideo>,
    /// 见 `player_upscale::single_pass_gpu`；只有 Windows / Linux 会查，别处恒假。
    single_pass_gpu: bool,
}

/// 流水线在哪条线程上，插帧与出帧的这几样都分两头走。
impl Core {
    /// 渲染线程在就把消息交给它，返回 `true`；否则调用方自己改 [`Self::pipe`]。
    fn interp_msg(&mut self, msg: impl FnOnce() -> InterpMsgKind) -> bool {
        #[cfg(any(unix, windows))]
        {
            if let Some(t) = self.thread.as_mut() {
                t.handle.interp(msg().into_thread());
                return true;
            }
        }
        let _ = msg;
        false
    }

    fn interp_setting(&self) -> InterpSetting {
        #[cfg(any(unix, windows))]
        {
            if let Some(t) = &self.thread {
                return t.handle.setting();
            }
        }
        self.pipe.interp.setting()
    }

    fn set_interp_setting(&mut self, setting: InterpSetting) {
        if !self.interp_msg(|| InterpMsgKind::Setting(setting)) {
            self.pipe.interp.set_setting(setting);
        }
    }

    fn interp_event(&mut self, event: InterpEvent) {
        if !self.interp_msg(|| InterpMsgKind::Event(event)) {
            let core = self.player.as_ref().map(|p| &***p);
            self.pipe.interp.on_event(event, core);
        }
    }

    /// 从不在播变成在播时返回 `true`（回调内要催一帧，连续重画才转得起来；
    /// 渲染线程自己会转）。
    fn set_interp_playing(&mut self, playing: bool) -> bool {
        if self.interp_msg(|| InterpMsgKind::Playing(playing)) {
            return false;
        }
        self.pipe.interp.set_playing(playing)
    }

    /// 新建了 mpv（`self.player` 已经是它）。
    fn interp_player_created(&mut self) {
        #[cfg(any(unix, windows))]
        {
            let core = self.player.as_ref().map(|p| Arc::clone(p.core()));
            if let Some(t) = self.thread.as_mut() {
                t.handle.interp(render_thread::InterpMsg::PlayerCreated);
                t.handle.set_player(core);
                return;
            }
        }
        self.pipe.interp.player_created();
    }

    fn set_interp_speed(&mut self, speed: f64) {
        if !self.interp_msg(|| InterpMsgKind::Speed(speed)) {
            self.pipe.interp.set_speed(speed);
        }
    }

    fn set_interp_refresh(&mut self, hz: Option<f32>) {
        if !self.interp_msg(|| InterpMsgKind::Refresh(hz)) {
            self.pipe.interp.set_display_refresh(hz);
        }
    }

    fn set_interp_thermal(&mut self, thermal: player_interp::Thermal) {
        if !self.interp_msg(|| InterpMsgKind::Thermal(thermal)) {
            self.pipe.interp.set_thermal(thermal);
        }
    }

    /// 渲染线程还没报过状态时为 `None`。
    fn interp_status(&self) -> Option<player_interp::Status> {
        #[cfg(any(unix, windows))]
        {
            if let Some(t) = &self.thread {
                return t.handle.status();
            }
        }
        Some(self.pipe.interp.status())
    }

    fn interp_wants_vsync(&self) -> bool {
        #[cfg(any(unix, windows))]
        {
            if let Some(t) = &self.thread {
                return t.handle.wants_vsync();
            }
        }
        self.pipe.interp.wants_vsync()
    }

    /// 即使 mpv 没报新帧也重画一次。
    fn force_render(&mut self) {
        #[cfg(any(unix, windows))]
        {
            if let Some(t) = &self.thread {
                t.handle.force_render();
                return;
            }
        }
        self.pipe.force_render = true;
    }

    /// 输出的物理像素。
    fn surface_size(&self) -> (u32, u32) {
        #[cfg(any(unix, windows))]
        {
            if let Some(t) = &self.thread {
                return t.handle.surface_size();
            }
        }
        self.pipe.surface_size
    }

    /// render context 建好了（之后才能 `loadfile`）。
    fn render_ready(&self) -> bool {
        #[cfg(any(unix, windows))]
        {
            if let Some(t) = &self.thread {
                return t.handle.render_ready();
            }
        }
        self.pipe.render.is_some()
    }
}

/// 交给插帧的消息（两头共用的写法，渲染线程那头转成 `render_thread::InterpMsg`）。
/// 各平台渲染线程读里面的值。
#[cfg_attr(not(any(unix, windows)), allow(dead_code))]
enum InterpMsgKind {
    Setting(InterpSetting),
    Event(InterpEvent),
    Playing(bool),
    Speed(f64),
    Refresh(Option<f32>),
    Thermal(player_interp::Thermal),
}

#[cfg(any(unix, windows))]
impl InterpMsgKind {
    fn into_thread(self) -> render_thread::InterpMsg {
        use render_thread::InterpMsg as M;
        match self {
            Self::Setting(s) => M::Setting(s),
            Self::Event(e) => M::Event(e),
            Self::Playing(p) => M::Playing(p),
            Self::Speed(s) => M::Speed(s),
            Self::Refresh(hz) => M::Refresh(hz),
            Self::Thermal(t) => M::Thermal(t),
        }
    }
}

/// 离线播放（#652，基线 `FileSource`）要开的本地文件。没有取流这一步：
/// 播放器按它直接开播，清晰度菜单为空（基线离线不能切清晰度）。
#[derive(Debug, Clone)]
pub struct LocalSource {
    pub title: String,
    pub cid: i64,
    pub media: MediaSource,
    /// 缓存时的清晰度（基线 `preferedVideoQuality`）。
    pub quality: i64,
    pub start_ms: Option<u64>,
    /// 音量均衡（`bili_core::playback::audio_normalization_filter`），交给
    /// mpv 的 `lavfi-complex`；不均衡为 `None`。
    pub audio_filter: Option<String>,
}

crate::ui_local::ui_local! {
    static CORE: RefCell<Option<Core>> = const { RefCell::new(None) };
}

fn with_core<R>(f: impl FnOnce(&mut Core) -> R) -> Option<R> {
    CORE.with(|cell| {
        let mut guard = cell.try_borrow_mut().ok()?;
        let c = guard.as_mut()?;
        let result = f(c);
        // 渲染线程（ADR-017）要的输入都从 Core 算：每处理完一件 UI 线程上的事
        // 对一遍，没变不发。放在这一个入口，免得哪处改了状态忘了同步。
        #[cfg(any(unix, windows))]
        layer::sync_inputs(c);
        Some(result)
    })
}

/// 装上 `Player` 的回调与窗口的渲染回调。启动时调用一次。
pub fn install(
    app: &AppWindow,
    rt: tokio::runtime::Handle,
    session: Arc<Session>,
    store: Rc<Store>,
) {
    let settings = store.settings();
    let speed = playback_speed::normalize(settings.double(KEY_SPEED))
        .unwrap_or(playback_speed::DEFAULT_PLAY_SPEED);
    let (speeds, long_press_speed, auto_long_press) = speed_prefs(&settings);
    let upscale = store
        .get::<String>(upscale::KEY_LEVEL)
        .map(|k| UpscaleLevel::from_key(&k))
        .unwrap_or_default();
    let interp_setting = store
        .get::<String>(interp::KEY_SETTING)
        .map(|k| InterpSetting::from_key(&k))
        .unwrap_or_default();
    CORE.with(|cell| {
        *cell.borrow_mut() = Some(Core {
            app: app.as_weak(),
            rt,
            session,
            lib: None,
            player: None,
            pipe: pipeline::Pipeline::new(
                interp::InterpHost::new(interp_setting),
                danmaku_gl::DanmakuGl::new(
                    {
                        let weak = app.as_weak();
                        Arc::new(move || {
                            let _ = weak.upgrade_in_event_loop(|app| app.window().request_redraw());
                        })
                    },
                    slint::fontique_012::shared_collection(),
                ),
            ),
            surface_logical: (0.0, 0.0),
            gate: GenerationGate::new(SessionId(1)),
            pending_open: None,
            target: None,
            request: 0,
            playing_cid: 0,
            play: None,
            plan: None,
            prefs: PlayPrefs::default(),
            position_ms: 0,
            duration_ms: 0,
            volume: 100.0,
            volume_before_mute: 100.0,
            store,
            speed,
            speeds,
            long_press_speed,
            auto_long_press,
            long_pressing: false,
            last_log: std::time::Instant::now(),
            debug_pause_at: None,
            debug_switch: None,
            start_ms: None,
            progress_key: None,
            suggest_part: false,
            ended_notified: false,
            last_state: PlaybackState::Idle,
            end_outcome: None,
            play_logged_in: false,
            preview_reason: None,
            login_request: None,
            live: false,
            live_cc: None,
            live_cc_enabled: false,
            live_playing: false,
            manual_quality: None,
            upscale,
            upscale_applied: None,
            shader_dir: None,
            local: None,
            detail_hint: None,
            heart: None,
            filter_set: false,
            #[cfg(target_os = "ios")]
            ios_media: ios_media::Media::default(),
            opened: None,
            failover: failover::Watch::default(),
            reopen: false,
            paused_for_background: false,
            reported_playing: (false, None),
            pip_fullscreen: false,
            interp_timer: slint::Timer::default(),
            #[cfg(any(unix, windows))]
            thread: layer::spawn(interp_setting),
            single_pass_gpu: false,
        });
    });

    let p = app.global::<Player>();
    p.on_open(|bvid, cid| open(bvid.to_string(), i64::from(cid), None, false));
    p.on_retry(|| {
        // 直播的「重试」是重新取流（基线底栏的刷新同 `queryLiveUrl`）。
        if with_core(|c| c.live) == Some(true) {
            crate::live_room::refresh();
        } else if with_core(|c| c.local.is_some()) == Some(true) {
            // 离线播放：按当前这条重开（#652）。
            crate::download::play::reopen();
        } else if let Some(Some((bvid, cid))) = with_core(|c| c.target.clone()) {
            open(bvid, cid, None, false);
        }
    });
    p.on_live_refresh(crate::live_room::refresh);
    // 取流失败提示「可能需要登录」（#867）与试看结束（#882）的登录入口；登录
    // 成功后自动重新取流（#888，见 `logged_in`）。
    p.on_login(login_from_player);
    p.on_live_routes(crate::live_room::show_routes);
    p.on_live_block(|| {
        if with_core(|c| c.live) == Some(true) {
            crate::live_room::dm_block::open();
        } else {
            crate::settings::dm_block::open();
        }
    });
    p.on_close(close);
    subtitles::install(app);
    p.on_controls_shown(subtitles::set_controls);
    p.on_safe_area_changed(subtitles::set_safe_area);
    // 底栏「字幕」菜单离线（#652）与在线（#822）共用，按这条视频是哪一种分派。
    p.on_select_subtitle(|i| {
        if with_core(|c| {
            if c.live {
                c.live_cc_enabled = i == 1;
                refresh_live_cc(c);
            }
            c.live
        }) == Some(true)
        {
            return;
        }
        if online_subtitle::active() {
            // 用户在菜单里的选择即全局开关（#863）：关闭记为关，选任一条记为开。
            with_core(|c| c.store.set_setting(online_subtitle::KEY_ENABLED, i != 0));
            online_subtitle::select(i);
        } else {
            crate::download::play::select_subtitle(i);
        }
    });
    p.on_toggle_pause(toggle_pause);
    p.on_seek(seek);
    p.on_step_seek(step_seek);
    p.on_set_volume(|v| set_volume(v, false));
    p.on_step_volume(|steps| {
        if let Some(v) = with_core(|c| c.volume + VOLUME_STEP * steps as f32) {
            set_volume(v, true);
        }
    });
    p.on_toggle_mute(|| {
        let target = with_core(|c| {
            if c.volume > 0.0 {
                c.volume_before_mute = c.volume;
                0.0
            } else {
                c.volume_before_mute.max(1.0)
            }
        });
        if let Some(v) = target {
            set_volume(v, true);
        }
    });
    p.on_select_quality(|i| {
        let i = usize::try_from(i).unwrap_or(usize::MAX);
        // 直播的画质表由直播间管（换画质要重新取流，基线 `changeQn`）。
        if with_core(|c| c.live) == Some(true) {
            crate::live_room::select_quality(i);
        } else {
            select_quality(i);
        }
    });
    p.on_toggle_fullscreen(toggle_fullscreen);
    p.on_select_speed(|i| {
        let picked = with_core(|c| c.speeds.get(usize::try_from(i).ok()?).copied()).flatten();
        if let Some(speed) = picked {
            set_speed(speed);
        }
    });
    p.on_step_speed(step_speed);
    p.on_long_press(long_press);
    p.on_restart_from_beginning(|| seek_to_ms(0));
    p.on_pan_start(gesture::pan_start);
    p.on_pan_move(gesture::pan_move);
    p.on_pan_end(gesture::pan_end);
    p.on_double_tap(gesture::double_tap);
    with_core(|c| show_speed(c, app));
    p.on_select_upscale(|i| {
        if let Some(level) = usize::try_from(i)
            .ok()
            .and_then(|i| UpscaleLevel::ALL.get(i).copied())
        {
            set_upscale(level);
        }
    });
    with_core(|c| show_upscale(c, app));
    p.on_select_interp(|i| {
        if let Some(setting) = usize::try_from(i)
            .ok()
            .and_then(|i| InterpSetting::ALL.get(i).copied())
        {
            set_interp(setting);
        }
    });
    with_core(|c| {
        show_interp(c, app);
        sync_interp_timer(c);
    });
    // 播放区在窗口里的位置（ADR-017：Android 据此定图层还是共享缓冲）。
    p.on_layer_geometry(|x, y, w, h, surface_y, surface_h, allowed| {
        #[cfg(any(unix, windows))]
        with_core(|c| layer::geometry(c, [x, y, w, h], [surface_y, surface_h], allowed));
        #[cfg(not(any(unix, windows)))]
        let _ = (x, y, w, h, surface_y, surface_h, allowed);
    });
    p.on_surface_resized(|w, h| {
        with_core(|c| {
            if (w, h) != c.surface_logical {
                c.surface_logical = (w, h);
                redraw(c);
            }
        });
    });

    if let Err(e) = install_rendering_notifier(app) {
        // 非 GL 渲染后端（例如软件渲染）：播放器打开时会报这一条。
        let message = format!("当前渲染后端不支持视频：{e}");
        with_core(|c| c.lib = Some(Err(message)));
    }
    apply_settings();
    shutdown::install(app);
}

/// `KK_PLAY=<bvid>`：启动后直接打开全窗口播放页（`KK_PLAY_CID` 指定分 P）。
pub fn debug_open_from_env(app: &AppWindow) {
    let Ok(bvid) = std::env::var("KK_PLAY") else {
        return;
    };
    let cid = std::env::var("KK_PLAY_CID")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let pause_at = std::env::var("KK_PLAY_PAUSE_MS")
        .ok()
        .and_then(|v| v.parse().ok());
    let switch = std::env::var("KK_PLAY_SWITCH")
        .ok()
        .and_then(|v| v.parse().ok());
    with_core(|c| {
        c.debug_pause_at = pause_at;
        c.debug_switch = switch;
    });
    app.set_player_open(true);
    app.global::<Player>().invoke_open(bvid.into(), cid);
    steps::schedule_from_env();
}

/// 执行一步 `KK_PLAY_STEPS`（见 [`steps`]）。在定时器回调里调，不在 `with_core` 里。
fn run_debug_step(step: steps::Step) {
    match step {
        steps::Step::Upscale(i) => match UpscaleLevel::ALL.get(i) {
            Some(level) => set_upscale(*level),
            None => eprintln!("[player] 没有第 {i} 档超分"),
        },
        steps::Step::Quality(i) => select_quality(i),
        steps::Step::Cid(cid) => {
            let bvid = with_core(|c| c.target.as_ref().map(|(b, _)| b.clone())).flatten();
            match bvid {
                Some(bvid) => play(&bvid, cid),
                None => eprintln!("[player] 没有在播的稿件，换不了分 P"),
            }
        }
        steps::Step::Fullscreen => toggle_fullscreen(),
        steps::Step::Pause => toggle_pause(),
        steps::Step::Probe(path) => {
            with_core(|c| {
                let video = c.player.as_ref().and_then(|p| p.video_size());
                println!(
                    "[player] 探针时：档位 {:?}，视频 {video:?}，播放区 {:?}，已交给 mpv {:?}",
                    c.upscale,
                    c.surface_size(),
                    c.upscale_applied
                );
                // 暂停时没有新帧，得强制画一帧探针才有机会读。
                c.force_render();
                redraw(c);
            });
            PROBE_NOW.with(|p| *p.borrow_mut() = Some(path));
        }
    }
}

crate::ui_local::ui_local! {
    /// `KK_PLAY_STEPS` 的 `probe=路径`：下一次 AfterRendering 读回窗口写到这里。
    static PROBE_NOW: RefCell<Option<String>> = const { RefCell::new(None) };
}

// ------------------------------------------------------------ 渲染线程回到 UI 线程

/// 渲染线程出了新帧（共享缓冲模式）或图层就绪：Slint 画一帧。
#[cfg(any(unix, windows))]
fn thread_redraw() {
    with_core(|c| redraw(c));
}

/// 渲染线程上 render context 建好了。
#[cfg(any(unix, windows))]
fn thread_render_ready() {
    with_core(layer::render_ready);
}

/// 渲染线程上 render context 建不起来：同「回调内」那条路，播放器作废。
#[cfg(any(unix, windows))]
fn thread_render_failed(error: String) {
    with_core(|c| {
        fail(c, format!("mpv 渲染上下文建不起来：{error}"));
        c.player = None;
        if let Some(t) = c.thread.as_ref() {
            t.handle.set_player(None);
        }
        #[cfg(any(
            target_os = "ios",
            target_os = "macos",
            target_os = "windows",
            target_os = "linux"
        ))]
        layer::failed(c);
    });
}

/// 渲染线程上插帧「要不要每个 vsync 都画」变了：改向系统请求的刷新率。
#[cfg(any(unix, windows))]
fn thread_interp_changed() {
    with_core(|c| sync_interp_platform(c));
}

fn ui(c: &Core) -> Option<AppWindow> {
    c.app.upgrade()
}

fn redraw(c: &Core) {
    if let Some(app) = ui(c) {
        app.window().request_redraw();
    }
}

/// 详情页摆出详情时登记的取流线索。只记最近一条：取流时 BV 号对得上才用。
struct DetailHint {
    bvid: String,
    /// 番剧 / 影视的分集 id（番剧详情播放页 #903 登记）。普通视频详情带
    /// `redirect_url` 的，#904 起直接换成番剧页，不再从这里兜底（#867）。
    ep_id: Option<i64>,
    /// 详情的 `is_upower_exclusive`（#888）：试看时据此提示「充电专属」。
    upower_exclusive: Option<bool>,
    /// 番剧详情播放页（#903）的季 id：有它就直接按 PGC 取流。
    season_id: Option<i64>,
    /// 季类型（番剧 1、电影 2…），心跳的 `sub_type`（#917）。
    kind: Option<i64>,
    /// 课程（#919）那一讲的 aid：取流与心跳按课程走。
    pugv_aid: Option<i64>,
}

/// 详情页登记这条 BV 的取流线索（是否充电专属 #888）。必须在开播之前调。
pub fn note_detail(bvid: &str, upower_exclusive: Option<bool>) {
    with_core(|c| {
        c.detail_hint = Some(DetailHint {
            bvid: bvid.to_owned(),
            ep_id: None,
            upower_exclusive,
            season_id: None,
            kind: None,
            pugv_aid: None,
        });
    });
}

/// 番剧详情播放页（#903）登记这一集：取流直接走 PGC（`/ogv/player/playview`，
/// 基线 PGC 页的 `videoType == pgc`），带上分集与季 id；播放进度心跳（#917）也按
/// 它发，`kind` 是季类型。课程（#919）给 `pugv_aid`：按课程取流、按 aid 报心跳。
/// 必须在开播之前调。
pub fn note_pgc(bvid: &str, ep_id: i64, season_id: i64, kind: Option<i64>, pugv_aid: Option<i64>) {
    with_core(|c| {
        c.detail_hint = Some(DetailHint {
            bvid: bvid.to_owned(),
            ep_id: Some(ep_id),
            upower_exclusive: None,
            season_id: Some(season_id),
            kind,
            pugv_aid,
        });
    });
}

/// 别的页面（详情页，#373）开始播一条视频。`cid <= 0` 取第一 P。
pub fn play(bvid: &str, cid: i64) {
    open(bvid.to_owned(), cid, None, false);
}

/// 同 [`play`]，但从 `start_ms` 起播（观看记录续播，#422）。
pub fn play_at(bvid: &str, cid: i64, start_ms: Option<u64>, suggest_part: bool) {
    open(bvid.to_owned(), cid, start_ms, suggest_part);
}

/// 离线播放（#652）：直接播本地文件，不取流。弹幕、空降助手由调用方在这之后
/// 按本地数据打开（这里先停掉上一条的）。
pub fn play_local(src: LocalSource) {
    with_core(|c| {
        c.request += 1;
        stop_playback(c);
        c.target = None;
        c.start_ms = None;
        c.live = false;
        apply_speed(c);
        if let Some(app) = ui(c) {
            let p = app.global::<Player>();
            p.set_live(false);
            request_layout(&p);
            p.set_phase(PlayerPhase::Loading);
            p.set_error(SharedString::new());
            p.set_title(src.title.clone().into());
            p.set_qualities(ModelRc::default());
            p.set_quality_index(-1);
            p.set_frame(slint::Image::default());
        }
        c.playing_cid = src.cid;
        // 本地文件没有选流这一步；拿一个只有来源的选流结果占位，拖动、长按
        // 倍速等「已开播」的判断照常成立。
        c.plan = Some(PlayPlan {
            source: src.media.clone(),
            candidates: SourceCandidates::default(),
            quality: src.quality,
            codec: VideoCodec::Avc,
            audio_quality: None,
            options: Vec::new(),
        });
        let (media, start_ms) = (src.media.clone(), src.start_ms);
        c.local = Some(src);
        start_new(c, media, start_ms);
    });
}

/// 离线播放的进度（#652，基线 `cacheLocalProgress` 要的）：播到的位置与是否
/// 已播完。没在离线播放时为 `None`。
pub fn local_progress() -> Option<(u64, bool)> {
    with_core(|c| {
        c.local.as_ref()?;
        let ended = ui(c).is_some_and(|app| app.global::<Player>().get_ended());
        Some((c.position_ms, ended))
    })
    .flatten()
}

/// 播完后的去向（#864）：`play_all::on_ended` 按播放顺序 / 定时关闭处理完后
/// 汇报，停在末尾时播放区显示「已播放结束」。去向到达前状态已经离开「已播完」
/// （例如用户先拖了进度）就不记，免得下一次播完沿用旧的去向。
pub fn end_outcome(outcome: EndOutcome) {
    with_core(|c| {
        if c.last_state != PlaybackState::Ended {
            return;
        }
        c.end_outcome = Some(outcome);
        let (ended, preview_end) = end_screen(c);
        if let Some(app) = ui(c) {
            let p = app.global::<Player>();
            p.set_end_screen(ended);
            p.set_preview_end(preview_end);
        }
    });
}

/// 接着播（离线列表循环只有一条时，先跳到开头再播，基线
/// `seekTo(Duration.zero).whenComplete(play)`）。
pub fn resume() {
    with_core(|c| {
        if c.plan.is_some() {
            dispatch(c, PlayerCommand::Play);
        }
    });
}

/// 字幕菜单（离线 #652、在线 #822，基线 `subtitles`）：`titles` 是各条的名字，
/// 菜单第 0 项是「关闭」。换条时先清空。
pub fn set_subtitles(titles: &[String]) {
    with_core(|c| {
        if let Some(app) = ui(c) {
            let p = app.global::<Player>();
            let items: Vec<SharedString> = titles.iter().map(|t| t.as_str().into()).collect();
            p.set_subtitles(ModelRc::new(VecModel::from(items)));
            p.set_subtitle_index(0);
        }
    });
}

/// 换字幕（基线 `setSubtitle`）：`track` 为 `None` 时关掉；否则挂上这条、
/// 由出帧流水线自己画（#889，不再交给 mpv / libass），菜单停在 `index`（1 起）。
pub fn show_subtitle(index: i32, track: Option<Arc<bili_core::subtitle_track::SubtitleTrack>>) {
    let on = track.is_some();
    subtitles::show(track);
    with_core(|c| {
        if let Some(app) = ui(c) {
            app.global::<Player>()
                .set_subtitle_index(if on { index } else { 0 });
        }
    });
}

/// 截图前把系统图层交回 Slint，避免反馈截图或卡片出图缺少视频（ADR-017）。
pub(crate) fn prepare_snapshot() {
    #[cfg(any(unix, windows))]
    with_core(layer::prepare_snapshot);
}

/// 别的页面要求停播（离开详情页、换片前）。
pub fn stop() {
    close();
}

pub fn save_progress() {
    with_core(|c| resume::save(c));
}

/// 投屏要的：在播的视频、分 P 与清晰度，以及选 CDN 的偏好（#391）。
pub struct CastTarget {
    pub bvid: String,
    pub cid: i64,
    /// 当前清晰度（基线 `currentVideoQa.code`）。
    pub quality: i64,
    pub cdn: bili_core::cdn::CdnService,
}

/// 当前能投的那条；还没拿到流时为 `None`。
pub fn cast_target() -> Option<CastTarget> {
    with_core(|c| {
        let (bvid, _) = c.target.clone()?;
        let plan = c.plan.as_ref()?;
        Some(CastTarget {
            bvid,
            cid: c.playing_cid,
            quality: plan.quality,
            cdn: c.prefs.cdn,
        })
    })
    .flatten()
}

/// 发弹幕要的（#766）：在播的 cid、BV 号与此刻的进度（毫秒）。离线播放时
/// BV 号为 `None`（由调用方从离线条目补）；直播或还没开播时整个为 `None`。
pub fn shoot_target() -> Option<(i64, Option<String>, u64)> {
    with_core(|c| {
        if c.live || c.plan.is_none() {
            return None;
        }
        Some((
            c.playing_cid,
            c.target.as_ref().map(|(b, _)| b.clone()),
            c.position_ms,
        ))
    })
    .flatten()
}

/// 暂停本机播放（进投屏页时，基线 `didPushNext` 同样暂停）。已暂停或没在
/// 播时什么也不做。
pub fn pause() {
    // 音频页在播时一并暂停（定时关闭到点，#653；基线音频页把自己的
    // `onPause` 交给定时关闭）。
    crate::audio::pause();
    with_core(|c| {
        let Some(app) = ui(c) else { return };
        let p = app.global::<Player>();
        if p.get_phase() == PlayerPhase::Ready && !p.get_paused() && !p.get_ended() {
            dispatch(c, PlayerCommand::Pause);
        }
    });
}

/// 应用进出后台（Android 的 `Pause` / `Resume`，#448）。
///
/// - 没开「后台继续播放」（`continuePlayInBackground`）时，进后台若正在播就
///   暂停，回来再接着播；用户自己暂停的不动（基线 `didChangeAppLifecycleState`）。
/// - 不管开没开，进后台都要先关视频轨、回前台再开（`SetLifecycle`）：这一步
///   必须赶在表面销毁之前，否则 VO 一死 mpv 会把整条播放卸掉（ADR-004）。
// 只有移动端宿主报前后台（Android #448、iOS #449）；桌面最小化不算进后台
// （基线也只看移动端）。
#[cfg_attr(not(any(target_os = "android", target_os = "ios")), allow(dead_code))]
pub fn set_background(background: bool) {
    with_core(|c| {
        #[cfg(any(unix, windows))]
        layer::set_background(c, background);
        if c.player.is_none() {
            return;
        }
        if background {
            resume::save(c);
        }
        let lifecycle = if background {
            Lifecycle::Background
        } else {
            Lifecycle::Foreground
        };
        dispatch(c, PlayerCommand::SetLifecycle(lifecycle));
        let event = if background {
            InterpEvent::Background
        } else {
            InterpEvent::Foreground
        };
        c.interp_event(event);
        sync_interp_platform(c);
        if !background {
            redraw(c);
        }
        let Some(app) = ui(c) else { return };
        let p = app.global::<Player>();
        if background {
            let playing = p.get_phase() == PlayerPhase::Ready && !p.get_paused() && !p.get_ended();
            if playing && !c.store.settings().bool("continuePlayInBackground") {
                c.paused_for_background = true;
                dispatch(c, PlayerCommand::Pause);
            }
        } else if std::mem::take(&mut c.paused_for_background) {
            dispatch(c, PlayerCommand::Play);
        }
    });
}

/// 表面重建后的恢复配方（ADR-004）：记下的进度上重开同一个媒体。直播没有
/// 进度可回，从当前直播点开。
#[cfg(not(any(target_os = "ios", target_os = "macos")))]
fn reopen_after_surface_lost(c: &mut Core) {
    if !std::mem::take(&mut c.reopen) {
        return;
    }
    let Some(source) = c.opened.clone() else {
        return;
    };
    let at = (!c.live).then_some(c.position_ms);
    if log_enabled() {
        println!("[player] 表面重建，从 {at:?} 重开");
    }
    start(c, source, at);
}

/// 此刻是否在播（定时关闭到点时问，#648；基线 `playerStatus.isPlaying`）。
pub fn is_playing() -> bool {
    if crate::audio::is_playing() {
        return true;
    }
    with_core(|c| {
        ui(c).is_some_and(|app| {
            let p = app.global::<Player>();
            p.get_phase() == PlayerPhase::Ready && !p.get_paused() && !p.get_ended()
        })
    })
    .unwrap_or(false)
}

/// 直播间开始取流（#566）：停掉在播的，播放区进「加载中」、切到直播模式
/// （底栏没有进度条）。取到地址后调 [`play_live`]。
pub fn begin_live() {
    with_core(|c| {
        c.request += 1;
        stop_playback(c);
        c.target = None;
        c.start_ms = None;
        c.live = true;
        c.live_cc_enabled = false;
        apply_speed(c);
        if let Some(app) = ui(c) {
            let p = app.global::<Player>();
            p.set_live(true);
            p.set_live_quality(SharedString::new());
            request_layout(&p);
            p.set_phase(PlayerPhase::Loading);
            p.set_error(SharedString::new());
            p.set_qualities(ModelRc::default());
            p.set_quality_index(-1);
            p.set_frame(slint::Image::default());
        }
    });
}

/// 直播间选好了流（`bili_core::live_play`），直接播这个地址。不续播、不拖动
/// （基线 `setDataSource(isLive: true)`）。
pub fn play_live(url: String) {
    with_core(|c| {
        if !c.live {
            return;
        }
        stop_playback(c);
        if let Some(app) = ui(c) {
            let p = app.global::<Player>();
            p.set_phase(PlayerPhase::Loading);
            p.set_error(SharedString::new());
            p.set_frame(slint::Image::default());
        }
        start_new(c, MediaSource::Segments(vec![url.into()]), None);
        // 上面 stop_playback 清掉了弹幕；直播弹幕层按墙钟重新开始（#567）。
        crate::danmaku::live_open();
    });
}

/// 设置页改了画质或「HDR 优先」（#617）：之后打开的视频按设置，不再沿用
/// 播放器里手动切的那档。
/// 播放器设置（#618）里宿主要提前摆到界面上的几项：启动时与设置页改了之后各调
/// 一次。
pub fn apply_settings() {
    with_core(|c| {
        let settings = c.store.settings();
        if let Some(app) = ui(c) {
            app.global::<Player>()
                .set_keyboard_control(settings.bool("keyboardControl"));
        }
    });
}

pub fn quality_settings_changed() {
    with_core(|c| c.manual_quality = None);
}

fn open(bvid: String, cid: i64, start_ms: Option<u64>, suggest_part: bool) {
    let job = with_core(|c| {
        c.request += 1;
        // 播放偏好每次打开时按设置读（#617）；桌面恒按 Wi-Fi（基线桌面在
        // 控制器创建时读 `Pref.defaultVideoQa` 等，不看网络类型）。
        let settings = c.store.settings();
        c.prefs = bili_core::prefs::play_prefs(&settings, false);
        if let Some(q) = c.manual_quality {
            c.prefs.video_quality = q;
        }
        let (ep_id, upower_exclusive, season_id, pugv_aid) = c
            .detail_hint
            .as_ref()
            .filter(|h| h.bvid == bvid)
            .map_or((None, None, None, None), |h| {
                (h.ep_id, h.upower_exclusive, h.season_id, h.pugv_aid)
            });
        let pgc = c
            .detail_hint
            .as_ref()
            .filter(|h| h.bvid == bvid)
            .and_then(|h| {
                Some(heartbeat::PgcEpisode {
                    ep_id: h.ep_id?,
                    season_id: h.season_id?,
                    kind: h.kind,
                    pugv_aid: h.pugv_aid,
                })
            });
        stop_playback(c);
        c.heart = heartbeat::arm(c, &bvid, pgc.as_ref());
        c.target = Some((bvid.clone(), cid));
        c.start_ms = start_ms;
        c.progress_key = resume::account_key(c);
        c.suggest_part = suggest_part;
        c.live = false;
        apply_speed(c);
        if let Some(app) = ui(c) {
            let p = app.global::<Player>();
            p.set_live(false);
            request_layout(&p);
            p.set_phase(PlayerPhase::Loading);
            p.set_error(SharedString::new());
            p.set_title(SharedString::new());
            p.set_qualities(ModelRc::default());
            p.set_quality_index(-1);
            p.set_frame(slint::Image::default());
        }
        let hint = fetch::Hint {
            ep_id,
            upower_exclusive,
            season_id,
            pugv_aid,
        };
        (c.request, c.rt.clone(), c.session.clone(), hint)
    });
    let Some((request, rt, session, hint)) = job else {
        return;
    };
    rt.spawn(async move {
        let result = fetch::fetch(&session, &bvid, cid, hint).await;
        if result.is_err() {
            // 签名被拒时多半是跨天换了 key，下一次重试重新取（同其他模块）。
            session.invalidate();
        }
        let _ = slint::invoke_from_event_loop(move || fetched(request, result));
    });
}

fn fetched(request: u64, result: Result<fetch::Fetched, fetch::FetchError>) {
    with_core(|c| {
        if request != c.request {
            return;
        }
        let Some(app) = ui(c) else { return };
        let p = app.global::<Player>();
        let fetched = match result {
            Ok(f) => f,
            Err(e) => return fail_fetch(c, e),
        };
        if !fetched.title.is_empty() {
            p.set_title(fetched.title.into());
        }
        match play_plan::plan(&fetched.play, &c.prefs) {
            Ok(plan) => {
                crate::danmaku::open(fetched.cid);
                if let Some((bvid, _)) = &c.target {
                    crate::sponsor::open_with_official(
                        bvid,
                        fetched.cid,
                        fetched.play.time_length,
                        &fetched.official_clips,
                    );
                    // 在线 CC / AI 字幕（#822）。
                    online_subtitle::open(&c.rt, c.session.clone(), bvid.clone(), fetched.cid);
                }
                c.playing_cid = fetched.cid;
                heartbeat::set_cid(c, fetched.cid);
                c.play_logged_in = fetched.play_logged_in;
                // 「试看」角标（#882）与试看原因（#888），判定在
                // `bili_domain::play_preview`。
                c.preview_reason = if fetched.play.is_preview {
                    Some(play_preview::preview_reason(
                        fetched.upower_exclusive,
                        fetched.pgc_episode,
                    ))
                } else {
                    None
                };
                p.set_preview(play_preview::shows_badge(
                    fetched.play.is_preview,
                    c.live,
                    c.local.is_some(),
                ));
                p.set_preview_charge(c.preview_reason == Some(PreviewReason::Charge));
                let explicit = c.start_ms;
                let start_ms = resume::start(c, fetched.cid, &fetched.play);
                // 自动续播到上次的位置：进度条旁提示几秒（#969）。
                let notice = bili_domain::play_resume::resume_notice(explicit, start_ms)
                    .map(|ms| format!("已跳转到上次观看位置 {}", clock(ms)))
                    .unwrap_or_default();
                p.set_resume_hint(notice.into());
                c.play = Some(fetched.play);
                show_plan(c, &plan);
                let source = plan.source.clone();
                failover::plan(c, &plan);
                c.plan = Some(plan);
                start_new(c, source, start_ms);
            }
            Err(e) => fail(c, format!("选流失败：{e}")),
        }
    });
}

fn show_plan(c: &Core, plan: &PlayPlan) {
    let Some(app) = ui(c) else { return };
    let p = app.global::<Player>();
    let items: Vec<QualityItem> = plan
        .options
        .iter()
        .map(|o| QualityItem {
            label: o.label.clone().into(),
            available: o.available,
            vip: o.need_vip,
        })
        .collect();
    let index = plan
        .options
        .iter()
        .position(|o| o.quality == plan.quality)
        .and_then(|i| i32::try_from(i).ok())
        .unwrap_or(-1);
    p.set_qualities(ModelRc::new(VecModel::from(items)));
    p.set_quality_index(index);
}

fn fail(c: &mut Core, message: String) {
    show_error(c, &message, message.clone(), false);
}

/// 取流失败（#867）：分类由 `bili_domain::play_failure` 给，这里只管文案。
/// 认得出的类别给可读提示，原文只进日志；认不出的照旧摆诊断原文。
fn fail_fetch(c: &mut Core, e: fetch::FetchError) {
    let text = match e.failure {
        PlayFailure::NeedLogin => "该视频可能需要登录后观看".to_owned(),
        PlayFailure::Unavailable => {
            "该视频暂时无法播放（可能已被删除、仅限部分地区，或需要大会员 / 购买）".to_owned()
        }
        PlayFailure::ChargeOnly => "当前视频可能是专属视频，可能需包月充电观看".to_owned(),
        PlayFailure::Other => e.message.clone(),
    };
    show_error(c, &e.message, text, e.failure.offers_login());
}

fn show_error(c: &mut Core, log: &str, text: String, login: bool) {
    #[cfg(target_os = "ios")]
    ios_media::clear(c);
    eprintln!("[player] {log}");
    c.set_interp_playing(false);
    if let Some(app) = ui(c) {
        let p = app.global::<Player>();
        p.set_phase(PlayerPhase::Error);
        p.set_error(text.into());
        p.set_error_login(login);
    }
}

/// 加载 libmpv（只试一次，失败原因记住）。
fn library(c: &mut Core) -> Result<Arc<MpvLib>, String> {
    c.lib
        .get_or_insert_with(|| {
            MpvLib::load().map(Arc::new).inspect(|lib| {
                eprintln!(
                    "[player] libmpv {}（client API {}）",
                    lib.path,
                    lib.api_version()
                );
                #[cfg(target_os = "android")]
                if let Err(e) = crate::android_host::java_vm_ptr()
                    .ok_or_else(|| "JavaVM 未就绪".to_owned())
                    .and_then(|vm| lib.register_java_vm(vm))
                {
                    eprintln!("[player] JavaVM 没交给 FFmpeg，硬解会退到 -copy：{e}");
                }
            })
        })
        .clone()
}

/// 音频页的播放器（[`audio_out`]）与视频播放器共用同一份已加载的 libmpv。
fn shared_library() -> Result<Arc<MpvLib>, String> {
    with_core(library).unwrap_or_else(|| MpvLib::load().map(Arc::new))
}

/// 打开一条新的视频 / 直播 / 离线文件：开了就播。mpv 的 `pause` 是全局属性，
/// `loadfile` 不会复位——上一条被暂停过、或者播完停在末尾（`keep-open`）的话，
/// 下一条会停在第一帧等人点。切清晰度、表面重建后重开走 [`start`]，保持原来
/// 的播放 / 暂停状态。
fn start_new(c: &mut Core, source: MediaSource, start_ms: Option<u64>) {
    c.paused_for_background = false;
    start(c, source, start_ms);
    if c.opened.is_none() {
        return;
    }
    #[cfg(target_os = "ios")]
    if crate::ios_host::audio_only() && !c.store.settings().bool("continuePlayInBackground") {
        c.paused_for_background = true;
        dispatch(c, PlayerCommand::Pause);
        return;
    }
    dispatch(c, PlayerCommand::Play);
}

fn start(c: &mut Core, source: MediaSource, start_ms: Option<u64>) {
    #[cfg(any(
        target_os = "ios",
        target_os = "macos",
        target_os = "windows",
        target_os = "linux"
    ))]
    if c.thread.is_none() {
        return fail(c, "视频渲染线程不可用，请检查系统显示设备与日志".into());
    }
    let lib = match library(c) {
        Ok(lib) => lib,
        Err(e) => {
            return fail(
                c,
                format!(
                    "找不到 libmpv，无法播放。macOS 可 `brew install mpv`，或用环境变量 {} \
                     指定库文件。\n{e}",
                    sys::LIB_ENV
                ),
            );
        }
    };
    let settings = c.store.settings();
    if c.player.is_none() {
        let sink = Box::new(UiSink);
        // 硬解、视频同步等（#617）：同基线只在创建播放器时读。
        let mut options =
            bili_core::prefs::mpv_init_options(&settings, cfg!(target_os = "android"));
        // 调试（`KK_MPV_LOG=路径`）：mpv 自己的日志写进这个文件。着色器编不过、
        // 硬解退回软解这类事 mpv 只写日志、不报给调用方（#639 验超分时加）。
        if let Ok(path) = std::env::var("KK_MPV_LOG") {
            options.push(("log-file", path));
        }
        // iOS（#449）：VideoToolbox 默认吐 nv12，mpv 的 iOS 零拷贝 interop 采样第二个
        // 平面时 U、V 读反（肤色发绿，SPIKE-004 真机对照 AVPlayer 确认）。让它直接
        // 出 BGRA：单平面、仍是零拷贝。属后端选项的平台差异，留在宿主。
        if cfg!(target_os = "ios") {
            options.push(("hwdec-image-format", "bgra".to_owned()));
        }
        // 手机上 mpv 恒 100，音量交给系统（#757 第 8 项）；顺手把系统当前音量
        // 读进来，音量条一开始就对。
        let mpv_volume = if SYSTEM_VOLUME {
            if let Some(v) = read_system_volume() {
                c.volume = (v * 100.0).clamp(0.0, 100.0);
                if let Some(app) = ui(c) {
                    app.global::<Player>().set_volume(c.volume);
                }
            }
            100.0
        } else {
            c.volume
        };
        match MpvPlayer::new(lib, c.gate.clone(), mpv_volume, &options, sink) {
            Ok(player) => {
                c.player = Some(player);
                c.upscale_applied = None;
                c.interp_player_created();
            }
            Err(e) => return fail(c, format!("mpv 初始化失败：{e}")),
        }
    }
    #[cfg(target_os = "ios")]
    let ios_audio_only = crate::ios_host::audio_only();
    #[cfg(not(target_os = "ios"))]
    let ios_audio_only = false;
    // 只给正在打开的普通在线视频多留前向空间；不另发请求，也不等待缓存填满。
    // 直播、iOS 后台纯音频起播沿用基线；本地文件不缓冲（#617、#1041）。
    let mut buffer = if c.local.is_some() {
        vec![("cache", "no".to_owned())]
    } else if c.live || ios_audio_only {
        bili_core::prefs::buffer_options(&settings, c.live, effective_speed(c))
    } else {
        bili_core::prefs::online_video_buffer_options(&settings, effective_speed(c))
    };
    // 后台自动换集或取流结束时也沿用当前输出状态，不能等已经错过的生命周期通知。
    #[cfg(target_os = "ios")]
    if ios_audio_only {
        buffer.push(("vid", "no".to_owned()));
    }
    // 音量均衡（#652，目前只有离线播放带）：上一次设过、这次不要时清掉。
    let filter = c.local.as_ref().and_then(|l| l.audio_filter.clone());
    if filter.is_some() || c.filter_set {
        c.filter_set = filter.is_some();
        buffer.push(("lavfi-complex", filter.unwrap_or_default()));
    }
    if let Some(player) = c.player.as_mut() {
        player.set_next_start(start_ms);
        player.set_next_options(buffer);
    }
    c.opened = Some(source.clone());
    c.pending_open = Some(source);
    failover::opened(c, start_ms);
    c.force_render();
    // render context 已在：直接开；否则等它建好再开（回调内是下一次
    // BeforeRendering，渲染线程是它报回来的 `thread_render_ready`）。
    if c.render_ready() {
        flush_open(c);
    }
    redraw(c);
}

fn refresh_live_cc(c: &Core) {
    let Some(app) = ui(c) else { return };
    let p = app.global::<Player>();
    let Some((cc, _)) = &c.live_cc else { return };
    let Ok(mut timeline) = cc.lock() else { return };
    if !timeline.available() {
        return;
    }
    let text = if c.live_cc_enabled {
        timeline.at(c.position_ms)
    } else {
        ""
    };
    if p.get_subtitles().row_count() == 0 {
        p.set_subtitles(ModelRc::new(VecModel::from(vec![SharedString::from(
            "官方实时字幕",
        )])));
    }
    p.set_subtitle_index(i32::from(c.live_cc_enabled));
    // 由出帧流水线画（#921）；同一句重复报时宿主自己去重。
    subtitles::show_live(text);
}

// 打开失败时可能尚无 FILE_LOADED，不能只等事件泵切换代际。按流实例丢弃旧通知。
fn live_read_failed(cc: live_cc::Captions) {
    with_core(|c| {
        if c.live_cc
            .as_ref()
            .is_some_and(|(current, _)| Arc::ptr_eq(current, &cc))
        {
            retry_live(c);
        }
    });
}

fn retry_live(c: &mut Core) -> bool {
    let Some(next) = c
        .live_cc
        .as_ref()
        .and_then(|(_, attempt)| attempt.after_failure())
    else {
        return false;
    };
    let Some(source) = c.opened.clone() else {
        return false;
    };
    c.pending_open = Some(source);
    open_source(c, next);
    true
}

fn flush_open(c: &mut Core) {
    open_source(c, FlvAttempt::Initial);
}

fn open_source(c: &mut Core, attempt: FlvAttempt) {
    let Some(source) = c.pending_open.take() else {
        return;
    };
    if c.live {
        c.live_cc = None;
        c.position_ms = 0;
        if let Some(app) = ui(c) {
            let p = app.global::<Player>();
            p.set_subtitles(ModelRc::default());
            p.set_subtitle_index(0);
        }
        subtitles::show_live("");
    }
    let Some(player) = c.player.as_mut() else {
        return;
    };
    let mut source = source;
    if c.live
        && attempt != FlvAttempt::Direct
        && let Some(protocol) = &player.core().live_protocol
    {
        let url = bili_core::media_kit_port::media_uri(&source);
        if bili_core::live_subtitle::supports(&url)
            && let Some((uri, cc)) = protocol.prepare(&c.rt, url)
        {
            c.live_cc = Some((cc, attempt));
            source = MediaSource::Segments(vec![uri.into()]);
        }
    }
    let generation = c.gate.bump();
    let command = PlayerCommand::Open {
        source,
        headers: bili_api::defaults::media_headers(),
    };
    if log_enabled() {
        println!("[player] Open 已下发 gen={generation:?}");
    }
    if let Err(e) = player.dispatch(Stamped::new(c.gate.session(), generation, command)) {
        return fail(c, format!("打开视频失败：{e}"));
    }
    // 切集、切清晰度、表面重建后重开：片源换了，帧率可能也换了。
    c.interp_event(InterpEvent::SourceChanged);
    // 新建的 mpv 是 1 倍；已有的也再下发一次，免得和界面上显示的对不上。
    apply_speed(c);
}

fn dispatch(c: &mut Core, command: PlayerCommand) {
    #[cfg(target_os = "ios")]
    if matches!(command, PlayerCommand::Play | PlayerCommand::Pause) {
        c.ios_media.cancel_interruption();
        if matches!(command, PlayerCommand::Play) && !ios_media::activate() {
            return;
        }
    }
    if matches!(command, PlayerCommand::Seek { .. }) {
        // 拖动之后的源帧和环里的不连续，不能在它们之间插值。
        c.interp_event(InterpEvent::Seek);
    }
    let stamp = Stamped::new(c.gate.session(), c.gate.current(), command);
    if let Some(player) = c.player.as_mut()
        && let Err(e) = player.dispatch(stamp)
    {
        eprintln!("[player] {e}");
    }
}

/// 播放区的结束态（#864「已播放结束」/ #882「试看结束」）：判定在
/// `bili_domain::play_preview::end_screen`，这里只换成界面的两个属性——
/// `end-screen` 与 `preview-end`（0 不显示，1 引导登录，2 提示大会员 / 购买，
/// 3 充电专属且引导登录，4 充电专属，#888）。
/// 用的是 `c.last_state`，调用前先把它更新到最新快照。
fn end_screen(c: &Core) -> (bool, i32) {
    match play_preview::end_screen(
        c.last_state,
        c.live,
        c.end_outcome,
        current_preview(c),
        c.play_logged_in,
    ) {
        EndScreen::None => (false, 0),
        EndScreen::Ended => (true, 0),
        EndScreen::PreviewEnded(PreviewEndPrompt::Login) => (false, 1),
        EndScreen::PreviewEnded(PreviewEndPrompt::VipOrPurchase) => (false, 2),
        EndScreen::PreviewEnded(PreviewEndPrompt::ChargeLogin) => (false, 3),
        EndScreen::PreviewEnded(PreviewEndPrompt::Charge) => (false, 4),
    }
}

/// 正在播的是不是在线取到的试看片段，是的话为什么只给试看（#882 / #888）。
fn current_preview(c: &Core) -> Option<PreviewReason> {
    let preview = c.local.is_none() && c.play.as_ref().is_some_and(|p| p.is_preview);
    if preview {
        Some(c.preview_reason.unwrap_or_default())
    } else {
        None
    }
}

/// 正在播的是不是试看片段（#888）：`play_all::on_ended` 据此让试看播完一律停住。
pub fn playing_preview() -> bool {
    with_core(|c| current_preview(c).is_some()).unwrap_or(false)
}

/// 从结束层 / 错误层点「登录」（#867 / #882）：记下是在哪一条上点的，再打开
/// 登录面板。
fn login_from_player(compact: bool) {
    with_core(|c| c.login_request = Some(c.request));
    crate::login::open_panel(compact);
}

/// 登录成功（`login::finish_account` 调，#888）：登录是从播放区这一条发起的、
/// 还停在这一条、取流槽位登录上了，就自动重新取流，不用再点「重试」。判定在
/// `bili_domain::play_preview::refetch_after_login`。
pub fn logged_in() {
    let target = with_core(|c| {
        let asked_for = c.login_request.take();
        let play_logged_in = c.session.account_for(api::PLAY_URL).is_some();
        if !play_preview::refetch_after_login(asked_for, c.request, play_logged_in) {
            return None;
        }
        if c.live || c.local.is_some() {
            return None;
        }
        c.target.clone()
    })
    .flatten();
    if let Some((bvid, cid)) = target {
        eprintln!("[player] 登录成功，重新取流 {bvid}");
        open(bvid, cid, None, false);
    }
}

/// 开播时让播放区重报尺寸与位置（#966）：[`close`] 清掉了它们，而停播、开播在
/// 同一个事件里时播放区不重建。放在开播而不是停播：停播后播放区可能正要拆掉，
/// 那时重报会把尺寸写回一个没在播的播放器。
fn request_layout(p: &Player) {
    p.set_layout_request(p.get_layout_request().wrapping_add(1));
}

fn stop_playback(c: &mut Core) {
    #[cfg(target_os = "ios")]
    ios_media::clear(c);
    // 换片、关闭前补发一次心跳（基线 `VideoDetailController.makeHeartBeat`）。
    heartbeat::disarm(c, c.last_state == PlaybackState::Ended);
    resume::save(c);
    c.progress_key = None;
    c.suggest_part = false;
    // 停播之后的快照会被丢掉（`plan` 已清），这里自己停掉连续重画。
    c.set_interp_playing(false);
    c.pending_open = None;
    c.opened = None;
    failover::stop(c);
    c.reopen = false;
    c.paused_for_background = false;
    c.live_playing = false;
    c.live_cc = None;
    if c.long_pressing {
        // 按着的时候换了视频 / 关了：松手事件可能不会再来，这里收回长按。
        c.long_pressing = false;
        apply_speed(c);
    }
    c.play = None;
    c.plan = None;
    c.local = None;
    c.position_ms = 0;
    c.duration_ms = 0;
    // 停播后的快照被丢掉，「已播放结束」（#864）在这里收起。
    c.last_state = PlaybackState::Idle;
    c.ended_notified = false;
    c.end_outcome = None;
    c.preview_reason = None;
    if let Some(app) = ui(c) {
        let p = app.global::<Player>();
        p.set_end_screen(false);
        p.set_preview(false);
        p.set_preview_charge(false);
        p.set_preview_end(0);
        p.set_subtitles(ModelRc::default());
        p.set_subtitle_index(0);
        // 换片、关闭：上一条的续播提示不带到下一条（#969）。
        p.set_resume_hint("".into());
    }
    crate::danmaku::close();
    crate::sponsor::close();
    online_subtitle::close();
    subtitles::close();
    if c.player.is_some() {
        c.gate.bump();
        dispatch(c, PlayerCommand::Close);
    }
}

fn close() {
    with_core(|c| {
        c.request += 1;
        stop_playback(c);
        c.target = None;
        c.live = false;
        c.pipe.surface_size = (0, 0);
        #[cfg(any(unix, windows))]
        layer::close(c);
        c.surface_logical = (0.0, 0.0);
        if let Some(app) = ui(c) {
            let p = app.global::<Player>();
            p.set_live(false);
            p.set_phase(PlayerPhase::Idle);
            p.set_frame(slint::Image::default());
            if p.get_fullscreen() {
                p.set_fullscreen(false);
                app.window().set_fullscreen(app.get_window_fullscreen());
                crate::danmaku::set_fullscreen(false);
                subtitles::set_fullscreen(false);
                if !std::mem::take(&mut c.pip_fullscreen) {
                    crate::system_ui::player_fullscreen(false, false, 0.0);
                }
            }
        }
        report_playing(c, false);
    });
    // 定时关闭面板随播放器收起；计时本身不停（基线是全局单例）。
    shutdown::close();
    // 停播后别让上滑回桌面自动弹出一个黑的小窗（#449）。
    #[cfg(target_os = "ios")]
    crate::ios_host::pip_clear();
}

fn toggle_pause() {
    with_core(|c| {
        let Some(app) = ui(c) else { return };
        let p = app.global::<Player>();
        if p.get_phase() != PlayerPhase::Ready {
            return;
        }
        if p.get_ended() && c.live {
            // 直播断流后再点：重新开播（没有「从头」）。
            dispatch(c, PlayerCommand::Play);
        } else if p.get_ended() {
            // 播完再点：从头播（基线同）。
            c.gate.bump();
            crate::danmaku::seeked();
            subtitles::seeked();
            dispatch(c, PlayerCommand::Seek { position_ms: 0 });
            dispatch(c, PlayerCommand::Play);
        } else if p.get_paused() {
            dispatch(c, PlayerCommand::Play);
        } else {
            dispatch(c, PlayerCommand::Pause);
        }
    });
}

fn seek(fraction: f32) {
    with_core(|c| {
        if c.duration_ms == 0 {
            return;
        }
        let position_ms = (f64::from(fraction.clamp(0.0, 1.0)) * c.duration_ms as f64) as u64;
        seek_now(c, position_ms);
    });
}

/// 跳到 `position_ms`：先把进度条和时间改到目标，再交给 mpv。
///
/// 界面不能等 mpv 回报：seek 一下发就 bump 了代际，mpv 在 `PLAYBACK_RESTART`
/// 之前发来的快照都带旧代际、会被丢掉（见 `mpv.rs` 的事件泵），这段时间里
/// 进度条若还显示旧值，拖进度条松手时就会先弹回原处、过一会儿再跳过去。
/// 这里提前写的值会被 seek 完成后的第一个快照覆盖，不会和真实位置长期不一致。
fn seek_now(c: &mut Core, position_ms: u64) {
    let position_ms = if c.duration_ms > 0 {
        position_ms.min(c.duration_ms)
    } else {
        position_ms
    };
    c.position_ms = position_ms;
    if let Some(app) = ui(c) {
        let p = app.global::<Player>();
        if c.duration_ms > 0 {
            p.set_progress((position_ms as f64 / c.duration_ms as f64) as f32);
        }
        p.set_position_text(clock(position_ms).into());
    }
    c.gate.bump();
    heartbeat::on_seek(c, position_ms);
    crate::danmaku::seeked();
    subtitles::seeked();
    dispatch(c, PlayerCommand::Seek { position_ms });
    #[cfg(target_os = "ios")]
    ios_media::publish(c, true);
}

/// 方向键快退快进一步的秒数（基线 `Pref.fastForBackwardDuration`，设置页
/// 「播放器设置」#618 的「双击快进/快退时长」）。基线在播放器创建时读，这里每步都读。
const KEY_SEEK_STEP: &str = "fastForBackwardDuration";

/// 方向键调音量一步：基线是 0..1 上的 0.1，这里音量是 0..100。
const VOLUME_STEP: f32 = 10.0;

/// 快退 / 快进 `steps` 步（负数后退），落在 [0, 时长] 内。
fn step_seek(steps: i32) {
    with_core(|c| {
        if c.plan.is_none() || c.duration_ms == 0 {
            return;
        }
        let step_ms = c.store.settings().int(KEY_SEEK_STEP).saturating_mul(1000);
        let Some(position_ms) = stepped_position(c.position_ms, c.duration_ms, step_ms, steps)
        else {
            return;
        };
        seek_now(c, position_ms);
    });
}

/// 快进到底时停在结尾，快退到头停在 0；已经在边上、位置不变时返回 `None`。
fn stepped_position(position_ms: u64, duration_ms: u64, step_ms: i64, steps: i32) -> Option<u64> {
    let delta = step_ms.saturating_mul(i64::from(steps));
    let current = i64::try_from(position_ms).unwrap_or(i64::MAX);
    let end = i64::try_from(duration_ms).unwrap_or(i64::MAX);
    let target = u64::try_from(current.saturating_add(delta).clamp(0, end)).unwrap_or(0);
    (target != position_ms).then_some(target)
}

/// 正在播 `bvid` 时的播放位置（毫秒），给精确分享用（#389）。没在播这一条、
/// 还没取到流时为 `None`。
pub fn position_ms(bvid: &str) -> Option<u64> {
    with_core(|c| {
        let playing = c.plan.is_some() && c.target.as_ref().is_some_and(|(b, _)| b == bvid);
        playing.then_some(c.position_ms)
    })
    .flatten()
}

/// 跳到某个位置（评论里的时间戳，#382）。
pub fn seek_to_ms(position_ms: u64) {
    // 音频页在前台时，空降助手的跳过落到音频播放器上（#653）。
    if crate::audio::seek_to_ms(position_ms) {
        return;
    }
    with_core(|c| {
        if c.plan.is_none() {
            return;
        }
        seek_now(c, position_ms);
    });
}

/// 记住的倍速（基线 `VideoBoxKey.rememberedPlaybackSpeed`）。
const KEY_SPEED: &str = bili_domain::settings::keys::REMEMBERED_PLAYBACK_SPEED;
/// 倍速档位（基线 `VideoBoxKey.speedsList`）。
pub const KEY_SPEEDS: &str = "speedsList";
/// 默认长按倍速（基线 `VideoBoxKey.longPressSpeedDefault`）。
pub const KEY_LONG_PRESS_SPEED: &str = "longPressSpeedDefault";
/// 动态长按倍速（基线 `SettingBoxKey.enableAutoLongPressSpeed`）。
pub const KEY_AUTO_LONG_PRESS: &str = "enableAutoLongPressSpeed";

/// 用户选了一个超分档位：记下来，下一帧按它重设。
fn set_upscale(level: UpscaleLevel) {
    with_core(|c| {
        c.upscale = level;
        c.store.set(upscale::KEY_LEVEL, &level.key());
        c.upscale_applied = None;
        c.force_render();
        redraw(c);
        if let Some(app) = ui(c) {
            show_upscale(c, &app);
        }
    });
}

fn show_upscale(c: &Core, app: &AppWindow) {
    let p = app.global::<Player>();
    let labels: Vec<SharedString> = UpscaleLevel::ALL
        .iter()
        .map(|l| upscale::label(*l).into())
        .collect();
    p.set_upscale_labels(ModelRc::new(VecModel::from(labels)));
    let index = UpscaleLevel::ALL.iter().position(|l| *l == c.upscale);
    p.set_upscale_index(index.and_then(|i| i32::try_from(i).ok()).unwrap_or(-1));
}

/// 按当前档位、视频显示尺寸与播放区尺寸，算出该做的超分处理；与上次交给
/// mpv 的不同才重设（播放区尺寸每帧都在，但只有跨过门槛时结果才会变）。
/// 直播不做（#633 只管点播）。
fn sync_upscale(c: &mut Core) {
    let Some(video) = c.player.as_ref().map(|p| p.video_size()) else {
        return;
    };
    let video = video.unwrap_or((0, 0));
    let level = if c.live { UpscaleLevel::Off } else { c.upscale };
    let mut wanted = player_upscale::plan(level, video, c.surface_size());
    wanted.single_pass &= c.single_pass_gpu;
    if c.upscale_applied == Some(wanted) {
        return;
    }
    if !wanted.shaders.is_empty() && c.shader_dir.is_none() {
        c.shader_dir = Some(upscale::ensure_shader_dir(
            c.store.sibling(upscale::DIR_NAME),
        ));
    }
    let dir = if wanted.shaders.is_empty() {
        None
    } else {
        c.shader_dir.as_ref().and_then(|d| d.as_deref())
    };
    if log_enabled() {
        println!(
            "[player] 超分 {level:?}：视频 {video:?} → 播放区 {:?}，高质量缩放={}，着色器 {} 个",
            c.surface_size(),
            wanted.hq_scaler,
            if dir.is_some() {
                wanted.shaders.len()
            } else {
                0
            },
        );
    }
    let Some(player) = c.player.as_ref() else {
        return;
    };
    match player.apply_upscale(wanted, dir) {
        Ok(()) => {
            c.upscale_applied = Some(wanted);
            // 插帧的降档是在旧负载下判的，作废重来（#949）。放在这里而不是
            // `set_upscale`：进出全屏跨过着色器门槛时负载同样会变。
            c.interp_event(InterpEvent::RenderLoadChanged);
            c.force_render();
        }
        Err(e) => eprintln!("[player] 超分设置失败：{e}"),
    }
}

/// 实际该给播放器的倍速：长按中是长按倍速，否则是用户选的。
fn set_interp(setting: InterpSetting) {
    with_core(|c| {
        c.set_interp_setting(setting);
        c.store.set(interp::KEY_SETTING, &setting.key());
        if let Some(app) = ui(c) {
            show_interp(c, &app);
        }
        sync_interp_timer(c);
        sync_interp_platform(c);
        redraw(c);
    });
}

fn show_interp(c: &Core, app: &AppWindow) {
    let p = app.global::<Player>();
    let labels: Vec<SharedString> = InterpSetting::ALL
        .iter()
        .map(|s| interp::label(*s).into())
        .collect();
    p.set_interp_labels(ModelRc::new(VecModel::from(labels)));
    let setting = c.interp_setting();
    let index = InterpSetting::ALL.iter().position(|s| *s == setting);
    p.set_interp_index(index.and_then(|i| i32::try_from(i).ok()).unwrap_or(-1));
    p.set_interp_short(interp::short_label(setting).into());
    let status = c.interp_status();
    p.set_interp_status(
        status
            .map(|s| interp::status_text(&s))
            .unwrap_or_default()
            .into(),
    );
}

/// 插帧开着时每秒跑一次 [`interp_tick`]；关了就停（「关闭」的人不为它多一个定时器）。
fn sync_interp_timer(c: &Core) {
    if c.interp_setting() == InterpSetting::Off {
        c.interp_timer.stop();
    } else if !c.interp_timer.running() {
        c.interp_timer.start(
            slint::TimerMode::Repeated,
            std::time::Duration::from_secs(1),
            || {
                with_core(interp_tick);
            },
        );
    }
}

/// 平台读数喂给插帧、按档位请求刷新率、刷新播放信息里的帧率。
fn interp_tick(c: &mut Core) {
    let platform_hz = interp::platform_refresh_hz();
    c.set_interp_refresh(platform_hz);
    if let Some(thermal) = interp::platform_thermal() {
        c.set_interp_thermal(thermal);
    }
    sync_interp_platform(c);
    let Some(status) = c.interp_status() else {
        return;
    };
    // `KK_INTERP_LOG=1`：每秒打一行插帧状态，真机排查节奏用（iOS 由
    // `devicectl device process launch --console` 带环境变量启动后看）。
    crate::ui_local::ui_local! {
        static LOG: bool = std::env::var_os("KK_INTERP_LOG").is_some();
    }
    if LOG.with(|l| *l) && status.setting != player_interp::Setting::Off {
        eprintln!(
            "[interp] {} | 平台刷新率 {platform_hz:?} | {status:?}",
            interp::status_text(&status)
        );
    }
    if let Some(app) = ui(c) {
        app.global::<Player>()
            .set_interp_status(interp::status_text(&status).into());
    }
}

/// 向系统请求（或撤销）刷新率。平台层只在取值变了时才真正调系统 API。
fn sync_interp_platform(c: &Core) {
    interp::platform_request_rate(
        c.interp_setting(),
        player_interp::policy::FOLLOW_CAP_UNVERIFIED,
        c.interp_wants_vsync(),
    );
}

fn effective_speed(c: &Core) -> f64 {
    if c.live {
        // 直播恒为 1 倍（基线 `isLive ? 1.0 : _desiredPlaybackSpeed`）。
        1.0
    } else if c.long_pressing {
        playback_speed::long_press_target(c.speed, c.auto_long_press, c.long_press_speed)
    } else {
        c.speed
    }
}

fn apply_speed(c: &mut Core) {
    let speed = effective_speed(c);
    crate::danmaku::set_rate(speed);
    subtitles::set_rate(speed);
    c.set_interp_speed(speed);
    #[cfg(target_os = "ios")]
    ios_media::publish(c, false);
    if c.player.is_some() {
        dispatch(c, PlayerCommand::SetSpeed(speed as f32));
    }
    if let Some(app) = ui(c) {
        show_speed(c, &app);
    }
}

fn show_speed(c: &Core, app: &AppWindow) {
    let speed = effective_speed(c);
    let p = app.global::<Player>();
    let labels: Vec<SharedString> = c
        .speeds
        .iter()
        .map(|s| playback_speed::label(*s).into())
        .collect();
    p.set_speed_labels(ModelRc::new(VecModel::from(labels)));
    let index = c.speeds.iter().position(|s| *s == speed);
    p.set_speed_index(index.and_then(|i| i32::try_from(i).ok()).unwrap_or(-1));
    p.set_speed_text(playback_speed::label(speed).into());
    p.set_long_pressing(c.long_pressing);
}

/// 倍速档位、默认长按倍速与动态长按倍速（基线 `PlPlayerController` 的
/// `speedList` / `longPressSpeed` / `enableAutoLongPressSpeed`）。
fn speed_prefs(s: &bili_domain::settings::Settings) -> (Vec<f64>, f64, bool) {
    let speeds = s
        .double_list(KEY_SPEEDS)
        .unwrap_or_else(|| playback_speed::DEFAULT_SPEEDS.to_vec());
    (
        speeds,
        s.double(KEY_LONG_PRESS_SPEED),
        s.bool(KEY_AUTO_LONG_PRESS),
    )
}

/// 倍速设置页（#619）改了档位 / 默认倍速 / 长按倍速：重读并摆到菜单上。
/// 基线的播放器控制器在打开视频页时读这些值；Slint 的播放器常驻，改了就重读，
/// 「设为默认倍速」同时改了记住的倍速，这里也跟着换（正在播的视频会立刻变速）。
pub fn speed_settings_changed() {
    with_core(|c| {
        let settings = c.store.settings();
        (c.speeds, c.long_press_speed, c.auto_long_press) = speed_prefs(&settings);
        c.speed = playback_speed::normalize(settings.double(KEY_SPEED))
            .unwrap_or(playback_speed::DEFAULT_PLAY_SPEED);
        apply_speed(c);
    });
}

/// 用户选了一个倍速：生效并记下来。
fn set_speed(speed: f64) {
    with_core(|c| {
        let Some(speed) = playback_speed::normalize(speed) else {
            return;
        };
        c.speed = speed;
        c.store.set_setting(KEY_SPEED, speed);
        apply_speed(c);
    });
}

/// `,` / `.`：换到相邻档位，提示新倍速（基线 `_stepPlaybackSpeed` 的 toast）。
fn step_speed(direction: i32) {
    let Some((next, current)) = with_core(|c| {
        (
            playback_speed::step_in_list(c.speed, &c.speeds, direction > 0),
            c.speed,
        )
    }) else {
        return;
    };
    if let Some(speed) = next {
        set_speed(speed);
    }
    let shown = next.unwrap_or(current);
    with_core(|c| {
        if let Some(app) = ui(c) {
            let raised = app.global::<Player>().get_fullscreen();
            crate::toast::show(
                &app,
                &format!("{}x播放", playback_speed::label(shown)),
                raised,
            );
        }
    });
}

/// 长按画面（基线 `setLongPressStatus`）：只在播放中开始，松手回到用户倍速。
fn long_press(on: bool) {
    with_core(|c| {
        if on == c.long_pressing || c.plan.is_none() {
            return;
        }
        // 直播恒为 1 倍（`effective_speed`），长按没有可调的，也不出「1.0倍速中」（#969）。
        if on && c.live {
            return;
        }
        if on {
            let playing = ui(c).is_some_and(|app| {
                let p = app.global::<Player>();
                p.get_phase() == PlayerPhase::Ready && !p.get_paused() && !p.get_ended()
            });
            if !playing {
                return;
            }
        }
        c.long_pressing = on;
        apply_speed(c);
    });
}

/// 手机上音量条、音量手势、静音调的是系统媒体音量（#757 第 8 项，同基线的
/// FlutterVolumeController），mpv 自己固定 100；桌面仍调 mpv 的音量（基线同）。
/// 调系统音量是平台调用，留在宿主（AGENTS.md §2）。
const SYSTEM_VOLUME: bool = cfg!(any(target_os = "android", target_os = "ios"));

#[cfg(target_os = "android")]
fn read_system_volume() -> Option<f32> {
    crate::android_host::system_volume()
}

#[cfg(target_os = "ios")]
fn read_system_volume() -> Option<f32> {
    // 第一次开播时才开始听：要等窗口建好，MPVolumeView 才挂得上去。
    crate::ios_host::observe_system_volume();
    Some(crate::ios_host::system_volume())
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn read_system_volume() -> Option<f32> {
    None
}

#[cfg(target_os = "android")]
fn write_system_volume(volume: f32) {
    crate::android_host::set_system_volume(volume);
}

#[cfg(target_os = "ios")]
fn write_system_volume(volume: f32) {
    crate::ios_host::set_system_volume(volume);
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn write_system_volume(_volume: f32) {}

/// 离开播放页（视频详情、直播间）时调：左侧竖滑改过的窗口亮度还给系统（#952）。
pub fn reset_brightness() {
    gesture::reset_brightness();
}

/// 系统音量在别处变了（音量键、控制中心），0..1：只刷新音量条，不再写回。
#[cfg_attr(not(any(target_os = "android", target_os = "ios")), allow(dead_code))]
pub fn system_volume_changed(volume: f32) {
    // 竖滑调音量时自己写的值会被系统取整后回调回来，这期间不收（#969，见
    // `gesture::Pan::volume`）；松手后 `resync_system_volume` 对一次。
    if gesture::volume_pan_active() {
        return;
    }
    with_core(|c| {
        c.volume = (volume * 100.0).clamp(0.0, 100.0);
        if let Some(app) = ui(c) {
            app.global::<Player>().set_volume(c.volume);
        }
    });
}

/// 竖滑调完音量：按系统实际的音量（已按档位取整）刷新一次。桌面调的是 mpv，
/// 不取整，不用对。
fn resync_system_volume() {
    if !SYSTEM_VOLUME {
        return;
    }
    if let Some(v) = read_system_volume() {
        system_volume_changed(v);
    }
}

fn set_volume(volume: f32, update_ui: bool) {
    with_core(|c| {
        c.volume = volume.clamp(0.0, 100.0);
        if SYSTEM_VOLUME {
            write_system_volume(c.volume / 100.0);
        } else if let Some(player) = c.player.as_ref()
            && let Err(e) = player.set_volume(c.volume)
        {
            eprintln!("[player] {e}");
        }
        if update_ui && let Some(app) = ui(c) {
            app.global::<Player>().set_volume(c.volume);
        }
    });
}

fn select_quality(index: usize) {
    with_core(|c| {
        let (Some(play), Some(plan)) = (c.play.as_ref(), c.plan.as_ref()) else {
            return;
        };
        let Some(option) = plan.options.get(index) else {
            return;
        };
        let codec: VideoCodec = plan.codec;
        let quality = option.quality;
        match play_plan::switch_quality(play, &c.prefs, quality, codec) {
            Ok(next) => {
                if log_enabled() {
                    println!(
                        "[player] 切清晰度 {} → {}，从 {}ms 续播",
                        plan.quality, next.quality, c.position_ms
                    );
                }
                // 基线切画质会改 `cacheVideoQa`：之后打开的视频也按这一档（规则见
                // `VideoQualityPref::after_manual_pick`）。基线不写回设置，这里同样
                // 只记在本次运行（#617）。
                c.prefs.video_quality = c.prefs.video_quality.after_manual_pick(quality);
                c.manual_quality = Some(c.prefs.video_quality);
                show_plan(c, &next);
                let source = next.source.clone();
                let resume = failover::resume_at(c);
                failover::plan(c, &next);
                c.plan = Some(next);
                start(c, source, resume);
            }
            Err(e) => eprintln!("[player] 切清晰度失败：{e}"),
        }
    });
}

fn toggle_fullscreen() {
    with_core(|c| {
        let Some(app) = ui(c) else { return };
        let p = app.global::<Player>();
        let on = !p.get_fullscreen();
        p.set_fullscreen(on);
        // 退出播放器全屏时，窗口回到 F11 定的状态（#347）。
        app.window()
            .set_fullscreen(on || app.get_window_fullscreen());
        crate::danmaku::set_fullscreen(on);
        subtitles::set_fullscreen(on);
        // 移动端：系统栏与屏幕方向（#448）。画中画里的全屏只是布局，不碰系统。
        c.pip_fullscreen = false;
        let video = c.player.as_ref().and_then(|p| p.video_size());
        let vertical = video.is_some_and(|(w, h)| h > w);
        let size = app.window().size();
        let (long, short) = (
            size.width.max(size.height),
            size.width.min(size.height).max(1),
        );
        crate::system_ui::player_fullscreen(on, vertical, f64::from(long) / f64::from(short));
    });
}

/// 进出画中画（#448，Android）：小窗里只该有画面——切到全屏布局、收起控制层，
/// 开了「画中画不加载弹幕」时藏弹幕；出来时把替用户切的全屏切回去。
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn set_pip(on: bool) {
    with_core(|c| {
        let Some(app) = ui(c) else { return };
        let p = app.global::<Player>();
        if p.get_pip() == on {
            return;
        }
        p.set_pip(on);
        p.set_pip_hide_danmaku(on && c.store.settings().bool("pipNoDanmaku"));
        // 画中画走原帧率（#219）：Android 小窗太小，不值得补帧。
        let event = if on {
            InterpEvent::PipEnter
        } else {
            InterpEvent::PipExit
        };
        c.interp_event(event);
        if on && !p.get_fullscreen() {
            c.pip_fullscreen = true;
            p.set_fullscreen(true);
            crate::danmaku::set_fullscreen(true);
            subtitles::set_fullscreen(true);
        } else if !on && std::mem::take(&mut c.pip_fullscreen) {
            p.set_fullscreen(false);
            crate::danmaku::set_fullscreen(false);
            subtitles::set_fullscreen(false);
        }
    });
}

/// 在播与否、视频尺寸变了才报给系统（常亮、画中画来源，#448）。
fn report_playing(c: &mut Core, playing: bool) {
    let size = c.player.as_ref().and_then(|p| p.video_size());
    let now = (playing, size.filter(|_| playing));
    if c.reported_playing != now {
        c.reported_playing = now;
        crate::system_ui::playing_changed(now.0, now.1);
    }
}

/// 事件从 mpv 的线程转回 UI 线程。
struct UiSink;

impl PlayerEventSink for UiSink {
    fn emit(&mut self, event: Stamped<PlaybackEvent>) {
        let _ = slint::invoke_from_event_loop(move || {
            with_core(|c| on_event(c, event));
        });
    }
}

fn on_event(c: &mut Core, event: Stamped<PlaybackEvent>) {
    if log_enabled() && !matches!(event.value, PlaybackEvent::Snapshot(_)) {
        println!(
            "[player] 事件 {:?} gen={:?} 当前={:?}",
            event.value,
            event.generation,
            c.gate.current()
        );
    }
    let Some(event) = event.accept(&c.gate) else {
        return;
    };
    let Some(app) = ui(c) else { return };
    let p = app.global::<Player>();
    match event {
        PlaybackEvent::Snapshot(s) => {
            if c.plan.is_none() && !c.live {
                // 已关闭 / 正在取下一条：stop 之后的残余快照不该把界面拉回来。
                return;
            }
            // 直播连接也可能正常 EOF，等 mpv 放完缓存再恢复。
            if c.live && s.state == PlaybackState::Ended && retry_live(c) {
                return;
            }
            c.position_ms = s.position_ms;
            c.duration_ms = s.duration_ms.unwrap_or(c.duration_ms);
            if s.state != PlaybackState::Opening && s.state != PlaybackState::Idle {
                p.set_phase(PlayerPhase::Ready);
            }
            p.set_paused(s.state == PlaybackState::Paused);
            p.set_buffering(s.state == PlaybackState::Buffering);
            p.set_ended(s.state == PlaybackState::Ended);
            if c.set_interp_playing(s.state == PlaybackState::Playing) {
                // 连续重画要有第一帧来带。
                redraw(c);
            }
            report_playing(
                c,
                matches!(s.state, PlaybackState::Playing | PlaybackState::Buffering),
            );
            // 播完一次只通知一次（#433）：怎么接着播由 `play_all::on_ended` 按
            // 「播放顺序」判。在 with_core 里面，推到下一轮事件循环。
            if c.live {
                // 直播没有「播完换下一集」。播放 / 暂停驱动弹幕长连接与弹幕层
                // （#567，基线 `playerListener`）；缓冲不算暂停（基线的
                // `PlayerStatus` 没有缓冲态）。在 with_core 里面，推到下一轮。
                refresh_live_cc(c);
                let playing = matches!(s.state, PlaybackState::Playing | PlaybackState::Buffering);
                if playing != c.live_playing {
                    c.live_playing = playing;
                    slint::Timer::single_shot(std::time::Duration::ZERO, move || {
                        crate::live_room::on_player_state(playing);
                    });
                }
            } else if s.state == PlaybackState::Ended {
                if !c.ended_notified {
                    c.ended_notified = true;
                    heartbeat::on_completed(c);
                    resume::save(c);
                    slint::Timer::single_shot(std::time::Duration::ZERO, crate::play_all::on_ended);
                }
            } else if s.state != PlaybackState::Idle {
                c.ended_notified = false;
            }
            if !c.live {
                let both = |st: PlaybackState| {
                    matches!(st, PlaybackState::Playing | PlaybackState::Paused)
                };
                let toggled = both(c.last_state) && both(s.state) && c.last_state != s.state;
                heartbeat::on_snapshot(
                    c,
                    s.position_ms,
                    s.state == PlaybackState::Playing,
                    s.state == PlaybackState::Paused,
                    toggled,
                );
            }
            failover::on_state(c, s.state);
            // 「已播放结束」（#864）：离开「已播完」就忘掉上一次的去向。
            c.last_state = s.state;
            #[cfg(target_os = "ios")]
            ios_media::publish(c, false);
            if s.state != PlaybackState::Ended {
                c.end_outcome = None;
            }
            let (ended, preview_end) = end_screen(c);
            p.set_end_screen(ended);
            p.set_preview_end(preview_end);
            let progress = if c.duration_ms > 0 {
                (c.position_ms as f64 / c.duration_ms as f64) as f32
            } else {
                0.0
            };
            p.set_progress(progress.clamp(0.0, 1.0));
            p.set_position_text(clock(c.position_ms).into());
            // 起播 / 切清晰度重开时进度会先报 0，不拿它驱动弹幕时钟。
            if !c.live && s.state != PlaybackState::Opening && s.state != PlaybackState::Idle {
                crate::danmaku::on_progress(s.position_ms, s.state == PlaybackState::Playing);
                subtitles::on_progress(s.position_ms, s.state == PlaybackState::Playing);
                crate::sponsor::on_progress(s.position_ms, c.duration_ms);
            }
            p.set_duration_text(clock(c.duration_ms).into());
            if s.state == PlaybackState::Playing
                && c.debug_pause_at.is_some_and(|at| s.position_ms >= at)
            {
                c.debug_pause_at = None;
                dispatch(c, PlayerCommand::Pause);
            }
            if s.state == PlaybackState::Playing
                && s.position_ms >= 4000
                && let Some(i) = c.debug_switch.take()
            {
                // 在 with_core 里面，不能直接重入；下一轮事件循环再切。
                slint::Timer::single_shot(std::time::Duration::ZERO, move || select_quality(i));
            }
            if log_enabled() && c.last_log.elapsed() >= std::time::Duration::from_secs(1) {
                c.last_log = std::time::Instant::now();
                println!(
                    "[player] state={:?} time-pos={}ms duration={}ms",
                    s.state, s.position_ms, c.duration_ms
                );
            }
        }
        PlaybackEvent::Failed(kind) => {
            if c.live && retry_live(c) {
                return;
            }
            if failover::on_failed(c, kind) {
                return;
            }
            if c.plan.is_some() || c.live {
                fail(
                    c,
                    format!("拉流 / 播放失败（播放器）：{}", failure_text(kind)),
                );
            }
        }
        PlaybackEvent::SeekCompleted { .. }
        | PlaybackEvent::SurfaceLost
        | PlaybackEvent::Closed => {}
    }
}

/// 失败类别 → 文案（文案留在宿主，AGENTS.md §2）。
fn failure_text(kind: PlayerFailureKind) -> &'static str {
    match kind {
        PlayerFailureKind::Network => "网络错误，视频加载失败",
        PlayerFailureKind::AccessDenied => "视频地址被拒绝访问（403），可能已过期",
        PlayerFailureKind::Decode => "视频解码失败",
        PlayerFailureKind::UnsupportedSource => "不支持的视频格式",
        PlayerFailureKind::Backend | PlayerFailureKind::Cancelled => "播放器出错",
    }
}

/// 进度时间。规则在 `bili_core::display_format::duration`。
fn clock(ms: u64) -> String {
    bili_core::display_format::duration(i64::try_from(ms / 1000).unwrap_or(i64::MAX))
}

#[cfg(not(any(target_os = "ios", target_os = "macos")))]
fn install_rendering_notifier(app: &AppWindow) -> Result<(), String> {
    let weak = app.as_weak();
    app.window()
        .set_rendering_notifier(move |state, api| {
            let slint::GraphicsAPI::NativeOpenGL { get_proc_address } = api else {
                return;
            };
            let loader = |name: &std::ffi::CStr| get_proc_address(name);
            match state {
                slint::RenderingState::RenderingSetup => {
                    with_core(|c| {
                        // SAFETY 见 gl.rs：渲染回调期间上下文 current。
                        let gl = new_glow(&loader);
                        #[cfg(any(unix, windows))]
                        {
                            if c.thread.is_some() {
                                #[cfg(target_os = "android")]
                                layer::setup(c, gl);
                                #[cfg(not(target_os = "android"))]
                                layer::setup(c, gl, new_glow(&loader));
                                return;
                            }
                        }
                        match gl::VideoSurface::new(gl) {
                            Ok(s) => c.pipe.surface = Some(s),
                            Err(e) => eprintln!("[player] 建不了视频纹理：{e}"),
                        }
                    });
                }
                slint::RenderingState::BeforeRendering => {
                    let frame = with_core(|c| {
                        #[cfg(any(unix, windows))]
                        {
                            if c.thread.is_some() {
                                return weak
                                    .upgrade()
                                    .and_then(|app| layer::before_rendering(c, &app));
                            }
                        }
                        before_rendering(c, &loader, &weak)
                    })
                    .flatten();
                    if let (Some(frame), Some(app)) = (frame, weak.upgrade()) {
                        app.global::<Player>().set_frame(frame);
                    }
                }
                slint::RenderingState::AfterRendering => {
                    probe_after_rendering(&loader, &weak);
                    // 渲染线程（ADR-017）自己定节奏：插帧与弹幕都不再要 Slint 连续重画。
                    #[cfg(any(unix, windows))]
                    {
                        let threaded = with_core(|c| {
                            layer::after_rendering(c);
                            c.thread.is_some()
                        });
                        if threaded == Some(true) {
                            return;
                        }
                    }
                    // 插帧（#219）的输出节奏跟屏幕刷新走：在播时每个 vsync 都画。
                    // iOS 除外：节奏交给 display link（`display_tick`）。这里再连续
                    // 重画会按 ProMotion 的 120 Hz 出帧，而 crate 按 display link
                    // 的 60 Hz 算节奏，60 档实测出到 90–110 张/秒。
                    if cfg!(not(target_os = "ios"))
                        && with_core(|c| c.pipe.interp.paces_every_vsync()) == Some(true)
                        && let Some(app) = weak.upgrade()
                    {
                        app.window().request_redraw();
                    } else {
                        schedule_danmaku_redraw(&weak);
                    }
                }
                slint::RenderingState::RenderingTeardown => {
                    // render context 与纹理都必须在 GL 上下文还在时释放。
                    with_core(|c| {
                        // 渲染线程的 render context 在它自己的上下文上，不受影响；
                        // 只删 Slint 这边包共享缓冲的纹理，回来不用重开视频。
                        #[cfg(any(unix, windows))]
                        {
                            if c.thread.is_some() {
                                layer::teardown(c);
                                return;
                            }
                        }
                        // Android 退后台时表面跟着销毁，回来要重开（#448）；
                        // 桌面只在关窗时走到这里，不用管。
                        let had_render = c.pipe.detach_gl();
                        c.reopen = cfg!(target_os = "android") && had_render;
                    });
                }
                _ => {}
            }
        })
        .map_err(|e| e.to_string())
}

/// Apple 的 Slint Metal 设备只负责导入共享缓冲，GL 出帧在独立线程。
#[cfg(any(target_os = "ios", target_os = "macos"))]
fn install_rendering_notifier(app: &AppWindow) -> Result<(), String> {
    let weak = app.as_weak();
    app.window()
        .set_rendering_notifier(move |state, api| match state {
            slint::RenderingState::RenderingSetup => {
                let slint::GraphicsAPI::WGPU30 { device, .. } = api else {
                    return;
                };
                with_core(|c| layer::setup(c, device.clone()));
            }
            slint::RenderingState::BeforeRendering => {
                let Some(app) = weak.upgrade() else {
                    return;
                };
                if let Some(frame) = with_core(|c| layer::before_rendering(c, &app)).flatten() {
                    app.global::<Player>().set_frame(frame);
                }
            }
            slint::RenderingState::AfterRendering => {
                with_core(layer::after_rendering);
                schedule_apple_probe(&weak);
            }
            slint::RenderingState::RenderingTeardown => {
                with_core(layer::teardown);
            }
            _ => {}
        })
        .map_err(|e| e.to_string())
}

/// Metal 没有 GL framebuffer 可读，出图工具改用同设备的离屏快照。
/// 计时器把 readback 放到渲染回调之外，避免重入渲染器。
#[cfg(any(target_os = "ios", target_os = "macos"))]
fn schedule_apple_probe(weak: &slint::Weak<AppWindow>) {
    crate::ui_local::ui_local! {
        static START: std::time::Instant = std::time::Instant::now();
        static DONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    let step = PROBE_NOW.with(|p| p.borrow_mut().take());
    let path = step.or_else(|| {
        let path = std::env::var("KK_PLAYER_PROBE").ok()?;
        let ms = std::env::var("KK_PLAYER_PROBE_MS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(8000);
        if DONE.with(std::cell::Cell::get)
            || START.with(|t| t.elapsed()) < std::time::Duration::from_millis(ms)
        {
            return None;
        }
        DONE.with(|done| done.set(true));
        Some(path)
    });
    let Some(path) = path else {
        return;
    };
    let weak = weak.clone();
    slint::Timer::single_shot(std::time::Duration::ZERO, move || {
        let Some(app) = weak.upgrade() else {
            return;
        };
        prepare_snapshot();
        match app.window().take_snapshot() {
            Ok(pixels) => {
                let result = image::RgbaImage::from_raw(
                    pixels.width(),
                    pixels.height(),
                    pixels.as_bytes().to_vec(),
                )
                .ok_or_else(|| "快照缓冲尺寸不对".to_owned())
                .and_then(|image| image.save(&path).map_err(|e| e.to_string()));
                match result {
                    Ok(()) => println!("PROBE Metal 离屏快照已写 {path}"),
                    Err(e) => eprintln!("PROBE 失败：{e}"),
                }
            }
            Err(e) => eprintln!("PROBE 失败：{e}"),
        }
    });
}

/// 弹幕在动时自己要的重画最多每秒 60 次（#789）。
///
/// 为什么封顶：90 / 120 Hz 的屏上按 vsync 连续重画，整窗（Slint 的界面连同
/// 视频合成）每秒要画 120 次，比原来 16 ms 定时器的 60 次多一倍，耗电；弹幕
/// 是匀速平移，60 次已经够顺。所有者 2026-12-10 定。插帧开着时不走这里：
/// 节奏归插帧，弹幕只是跟着它那一帧合成。别的原因（界面动画、视频新帧）
/// 引起的重画照常合成弹幕，不受这个上限约束。
#[cfg(not(any(target_os = "ios", target_os = "macos")))]
const DANMAKU_FRAME: std::time::Duration = std::time::Duration::from_micros(16_667);

/// 「回调内」出帧的下一次重画：弹幕在动时按上面的 60 Hz；字幕（#889）不连续
/// 重画，只挂一个定时器，到下一次换句时重画一帧。
#[cfg(not(any(target_os = "ios", target_os = "macos")))]
fn schedule_danmaku_redraw(weak: &slint::Weak<AppWindow>) {
    crate::ui_local::ui_local! {
        static TIMER: slint::Timer = slint::Timer::default();
        /// 定时器到点的时刻：新算出的更早时要重挂（字幕挂了几秒后的一次，
        /// 弹幕这时开始动，不能等那几秒）。
        static DUE: std::cell::Cell<Option<std::time::Instant>> =
            const { std::cell::Cell::new(None) };
    }
    let Some(wait) = with_core(|c| {
        let d = &c.pipe.danmaku;
        if d.danmaku_animating() {
            Some(DANMAKU_FRAME.saturating_sub(d.since_compose()))
        } else {
            d.subtitle_wake_in()
        }
    })
    .flatten() else {
        return;
    };
    let weak = weak.clone();
    if wait.is_zero() {
        if let Some(app) = weak.upgrade() {
            app.window().request_redraw();
        }
        return;
    }
    let due = std::time::Instant::now() + wait;
    TIMER.with(|t| {
        let earlier = DUE.get().is_none_or(|d| due < d);
        if !t.running() || earlier {
            DUE.set(Some(due));
            t.start(slint::TimerMode::SingleShot, wait, move || {
                DUE.set(None);
                if let Some(app) = weak.upgrade() {
                    app.window().request_redraw();
                }
            });
        }
    });
}

/// `KK_PLAYER_PROBE=路径`：开播 `KK_PLAYER_PROBE_MS`（默认 8000）毫秒后，在
/// AfterRendering 读回窗口 framebuffer 一次（见 `gl::probe_window`）。iOS 没有
/// GL 的窗口 framebuffer 可读，不支持。
#[cfg(not(any(target_os = "ios", target_os = "macos")))]
fn probe_after_rendering(
    loader: &dyn Fn(&std::ffi::CStr) -> *const std::ffi::c_void,
    weak: &slint::Weak<AppWindow>,
) {
    crate::ui_local::ui_local! {
        static STARTED: std::time::Instant = std::time::Instant::now();
        static DONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    if let Some(path) = PROBE_NOW.with(|p| p.borrow_mut().take()) {
        write_probe(loader, weak, &path);
        return;
    }
    let Ok(path) = std::env::var("KK_PLAYER_PROBE") else {
        return;
    };
    let after = std::env::var("KK_PLAYER_PROBE_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(8000);
    let due = STARTED.with(|t| t.elapsed() >= std::time::Duration::from_millis(after));
    if !due || DONE.with(std::cell::Cell::get) {
        if !due && let Some(app) = weak.upgrade() {
            // 画面静止时没有新帧，没人请求重画；探针要等到点就得自己催。
            app.window().request_redraw();
        }
        return;
    }
    DONE.with(|d| d.set(true));
    write_probe(loader, weak, &path);
}

#[cfg(not(any(target_os = "ios", target_os = "macos")))]
fn write_probe(
    loader: &dyn Fn(&std::ffi::CStr) -> *const std::ffi::c_void,
    weak: &slint::Weak<AppWindow>,
    path: &str,
) {
    let Some(app) = weak.upgrade() else { return };
    let size = app.window().size();
    match gl::probe_window(loader, size.width, size.height, path) {
        Ok(lit) => println!(
            "PROBE 窗口 framebuffer 已写 {path} ({}x{})，非黑像素 {:.1}%",
            size.width,
            size.height,
            lit * 100.0
        ),
        Err(e) => eprintln!("PROBE 失败：{e}"),
    }
}

#[cfg(not(any(target_os = "ios", target_os = "macos")))]
#[allow(unsafe_code)]
fn new_glow(loader: &dyn Fn(&std::ffi::CStr) -> *const std::ffi::c_void) -> glow::Context {
    // SAFETY: 只在对应 GL 上下文 current 时调用（UI 回调或独立工作线程），loader 属于该上下文。
    unsafe { glow::Context::from_loader_function_cstr(|name| loader(name)) }
}

/// 逻辑尺寸 × 缩放 → 物理像素（四舍五入；负数、NaN 当 0）。
fn physical_size((w, h): (f32, f32), scale: f32) -> (u32, u32) {
    let px = |v: f32| {
        let v = (v * scale).round();
        if v.is_finite() && v > 0.0 {
            v as u32
        } else {
            0
        }
    };
    (px(w), px(h))
}

#[cfg(not(any(target_os = "ios", target_os = "macos")))]
fn before_rendering(
    c: &mut Core,
    loader: &dyn Fn(&std::ffi::CStr) -> *const std::ffi::c_void,
    weak: &slint::Weak<AppWindow>,
) -> Option<slint::Image> {
    // 这一帧没合成弹幕（提前返回）时不再连续重画。
    c.pipe.danmaku.begin_frame();
    if let Some(app) = weak.upgrade() {
        c.pipe.set_size(physical_size(
            c.surface_logical,
            app.window().scale_factor(),
        ));
    }
    let player = c.player.as_ref()?;
    if c.pipe.render.is_none() {
        let weak = weak.clone();
        let on_update = Box::new(move || {
            let weak = weak.clone();
            let _ = weak.upgrade_in_event_loop(|app| app.window().request_redraw());
        });
        let created = player.create_render(loader, on_update);
        match created {
            Ok(render) => {
                if log_enabled() {
                    println!("[player] render context 已建");
                }
                c.pipe.render = Some(render);
                // #637：新渲染上下文不能沿用旧上下文的已应用缓存。
                c.upscale_applied = None;
                reopen_after_surface_lost(c);
            }
            Err(e) => {
                fail(c, format!("mpv 渲染上下文建不起来：{e}"));
                c.player = None;
                return None;
            }
        }
    }
    flush_open(c);
    sync_upscale(c);

    // iOS 的 IOSurface 也必须用播放区物理像素（#637），不能退回源尺寸：
    // 否则 mpv 内 Anime4K 的 OUTPUT 放大条件永远不成立。
    let (w, h) = c.pipe.surface_size;
    if w == 0 || h == 0 || (c.plan.is_none() && !c.live) {
        return None;
    }
    let overlay = danmaku_overlay(c, weak);
    let upscale_shaders = c.upscale_applied.is_some_and(|p| !p.shaders.is_empty());
    let player = c.player.as_ref()?;
    c.pipe.frame(pipeline::FrameInput {
        player,
        overlay,
        upscale_shaders,
        loader,
    })
}

/// 弹幕或字幕显示中就给出这一帧的快照（#789、#889）。弹幕的条件与原
/// `DanmakuLayer` 相同：播放器就绪、画中画没要求藏弹幕、弹幕开着；字幕只要
/// 播放器就绪、挂着一条（画中画藏弹幕时字幕照画）。
#[cfg(not(any(target_os = "ios", target_os = "macos")))]
fn danmaku_overlay(c: &Core, weak: &slint::Weak<AppWindow>) -> Option<pipeline::Overlay> {
    let app = weak.upgrade()?;
    let p = app.global::<Player>();
    if p.get_phase() != PlayerPhase::Ready {
        return None;
    }
    let now = std::time::Instant::now();
    let danmaku = if p.get_pip_hide_danmaku() {
        None
    } else {
        crate::danmaku::scene(now)
    };
    pipeline::Overlay::new(
        danmaku,
        crate::subtitle_overlay::read_feed(),
        now,
        app.window().scale_factor(),
        c.surface_logical.1,
    )
}

// ------------------------------------------------------------------ iOS 画中画（#449）

/// UIKit 确认激活后，让 `with_core` 对齐渲染线程的可绘制状态（#1023）。
/// 不动 mpv 的轨道或播放状态；暂停时仍可用进后台前保留的画面。
#[cfg(target_os = "ios")]
pub(crate) fn refresh_ios_video() {
    with_core(|c| {
        if c.player.is_some() {
            redraw(c);
        }
    });
}

/// 现在在放视频（失去焦点时可能自动进小窗）：前后台切换要等进了后台再判断。
#[cfg(target_os = "ios")]
pub fn wants_pip() -> bool {
    with_core(|c| {
        c.store.settings().bool("autoPiP")
            && c.render_ready()
            && ui(c).is_some_and(|app| {
                let p = app.global::<Player>();
                p.get_phase() == PlayerPhase::Ready && !p.get_paused() && !p.get_ended()
            })
    })
    .unwrap_or(false)
}

/// 小窗上的播放 / 暂停按钮。
#[cfg(target_os = "ios")]
pub fn pip_set_playing(playing: bool) {
    with_core(|c| {
        let command = if playing {
            PlayerCommand::Play
        } else {
            PlayerCommand::Pause
        };
        dispatch(c, command);
    });
}

/// 小窗开了 / 关了：渲染线程继续出帧，PiP 按原帧率显示。
#[cfg(target_os = "ios")]
pub fn pip_changed(active: bool) {
    // 小窗走原帧率（#219），由渲染线程继续出帧，不经过插帧。
    with_core(|c| {
        let event = if active {
            InterpEvent::PipEnter
        } else {
            InterpEvent::PipExit
        };
        c.interp_event(event);
        sync_interp_platform(c);
    });
}

/// 不重开或拖动媒体，只恢复同一播放器的可见输出。
#[cfg(target_os = "ios")]
pub(crate) fn restore_ios_output() -> bool {
    with_core(|c| {
        if c.opened.is_none() {
            return false;
        }
        // 同一 mpv 时钟；这里只重绑当前几何及请求有效帧，不发 Play / Seek / Open。
        layer::restore_ios_output(c);
        c.force_render();
        redraw(c);
        true
    })
    .unwrap_or(false)
}

#[cfg(target_os = "ios")]
fn pip_timeline(c: &Core) {
    let paused = ui(c).is_none_or(|app| {
        let p = app.global::<Player>();
        p.get_paused() || p.get_ended()
    });
    let duration = if c.live {
        0.0
    } else {
        c.duration_ms as f64 / 1000.0
    };
    crate::ios_host::pip_timeline(c.position_ms as f64 / 1000.0, duration, paused);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_size_follows_window_scale() {
        assert_eq!(physical_size((1600.0, 900.0), 1.5), (2400, 1350));
        assert_eq!(physical_size((333.3, 187.5), 2.75), (917, 516));
        assert_eq!(physical_size((0.0, -4.0), 1.0), (0, 0));
        assert_eq!(physical_size((f32::NAN, 10.0), 1.0), (0, 10));
    }

    #[test]
    fn arrow_seek_stays_inside_the_video() {
        assert_eq!(stepped_position(30_000, 60_000, 10_000, 1), Some(40_000));
        assert_eq!(stepped_position(30_000, 60_000, 10_000, -1), Some(20_000));
        assert_eq!(stepped_position(55_000, 60_000, 10_000, 1), Some(60_000));
        assert_eq!(stepped_position(4_000, 60_000, 10_000, -1), Some(0));
        assert_eq!(stepped_position(0, 60_000, 10_000, -1), None);
        assert_eq!(stepped_position(60_000, 60_000, 10_000, 1), None);
    }

    #[test]
    fn clock_uses_the_shared_duration_format() {
        assert_eq!(clock(65_000), bili_core::display_format::duration(65));
    }

    #[test]
    fn every_failure_kind_has_text() {
        for kind in [
            PlayerFailureKind::Network,
            PlayerFailureKind::AccessDenied,
            PlayerFailureKind::Decode,
            PlayerFailureKind::UnsupportedSource,
            PlayerFailureKind::Backend,
            PlayerFailureKind::Cancelled,
        ] {
            assert!(!failure_text(kind).is_empty());
        }
    }
}
