//! iOS 胶水（#449）：`ios/bridge.m` 导出的 C 函数的安全包装，以及前后台、
//! 画中画回调的接线。只做平台调用，规则仍在 `rust/crates/`（AGENTS.md §2）。
//!
//! 前后台的时序沿用 SPIKE-004 §4 的结论：
//!
//! - 没进画中画就退后台时，iOS 会收回 VideoToolbox 会话，mpv 永久退回软解、
//!   还卡几秒。所以要在「将失去焦点」（`WillResignActive`）时就关视频轨，赶在
//!   会话失效之前（`player::set_background`）。
//! - 但画中画是在这段过渡期间才启动的：正在播视频（可能自动进小窗）时等到
//!   「进入后台」再看——进了小窗就什么都不做，没进才关视频轨。
//! - 后台、没有小窗时不许碰 GLES（`may_draw`）；小窗期间要画，靠
//!   `player::pip_pump` 自己出帧（Slint 在后台不重画）。

// FFI 本身就是 unsafe 的；这里只做声明与包装。
#![allow(unsafe_code)]

use std::cell::{Cell, RefCell};
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::path::{Path, PathBuf};

use slint::{ComponentHandle, Weak};

use crate::AppWindow;

unsafe extern "C" {
    fn kk_ios_app_state() -> c_int;
    pub(crate) fn kk_ios_cf_release(r: *mut c_void);
    fn kk_ios_free(p: *mut c_char);
    fn kk_ios_observe_lifecycle(f: extern "C" fn(c_int));

    pub(crate) fn kk_ios_mtl_texture(
        pixbuf: *mut c_void,
        device: *mut c_void,
        keep: *mut *mut c_void,
    ) -> *mut c_void;
    pub(crate) fn kk_ios_gl_init() -> c_int;
    pub(crate) fn kk_ios_gl_make_current() -> c_int;
    pub(crate) fn kk_ios_gl_proc(name: *const c_char) -> *mut c_void;
    pub(crate) fn kk_ios_gl_flush();
    pub(crate) fn kk_ios_target_create(w: c_int, h: c_int, fbo: *mut c_uint) -> *mut c_void;
    pub(crate) fn kk_ios_target_pixbuf(target: *mut c_void) -> *mut c_void;
    pub(crate) fn kk_ios_target_free(target: *mut c_void);

    fn kk_ios_pip_setup(playing: extern "C" fn(c_int), active: extern "C" fn(c_int)) -> c_int;
    fn kk_ios_pip_timeline(position: f64, duration: f64, paused: c_int);
    fn kk_ios_pip_active() -> c_int;
    fn kk_ios_pip_clear();
    fn kk_ios_pip_stop();
    fn kk_ios_pip_enqueue(pixbuf: *mut c_void);

    fn kk_ios_clipboard_set(text: *const c_char);
    fn kk_ios_clipboard_get() -> *mut c_char;
    fn kk_ios_share(text: *const c_char, file: *const c_char) -> c_int;
    fn kk_ios_save_image(path: *const c_char) -> c_int;

    fn kk_ios_set_idle_timer_disabled(disabled: c_int);
    fn kk_ios_request_orientation(mask: std::ffi::c_ulong);
    fn kk_ios_observe_safe_area(f: extern "C" fn(f64, f64, f64, f64));
    fn kk_ios_system_volume() -> f32;
    fn kk_ios_set_system_volume(volume: f32);
    fn kk_ios_observe_system_volume(f: extern "C" fn(f32));

    fn kk_ios_displaylink_set(rate: f32, tick: extern "C" fn(f64));
    fn kk_ios_screen_max_fps() -> c_int;
    fn kk_ios_thermal_state() -> c_int;

    fn kk_ios_pick(
        images: c_int,
        multiple: c_int,
        done: extern "C" fn(*const *const c_char, c_int),
    ) -> c_int;
    fn kk_ios_export(path: *const c_char, done: extern "C" fn(c_int)) -> c_int;
}

/// 主线程上的小状态。iOS 的 Slint 事件循环就在主线程上，回调也都在主线程。
struct Lifecycle {
    /// 已经替播放器做过「进后台」（关视频轨 / 按设置暂停）。
    backgrounded: Cell<bool>,
    /// 画中画控制器装好了没有（要等窗口有了根视图）。
    pip_ready: Cell<bool>,
}

crate::ui_local::ui_local! {
    static STATE: Lifecycle = const {
        Lifecycle {
            backgrounded: Cell::new(false),
            pip_ready: Cell::new(false),
        }
    };
}

/// 启动时调用一次（UI 线程，事件循环开始之前）。
pub fn init() {
    // SAFETY: 回调是 'static 的 extern "C" fn；只在主线程上被调用。
    unsafe { kk_ios_observe_lifecycle(on_lifecycle) };
}

/// 系统音量，0..1（#757 第 8 项）。
pub fn system_volume() -> f32 {
    // SAFETY: 无参数，只读 AVAudioSession。
    unsafe { kk_ios_system_volume() }
}

pub fn set_system_volume(volume: f32) {
    // SAFETY: 按值传 f32；ObjC 那边转到主线程去改滑块。
    unsafe { kk_ios_set_system_volume(volume) };
}

/// 开始听系统音量变化（音量键等）。要在窗口建好之后调：ObjC 那边要把
/// MPVolumeView 挂进窗口。重复调只注册一次。
pub fn observe_system_volume() {
    // SAFETY: 回调是 'static 的 extern "C" fn，在主线程上被调。
    unsafe { kk_ios_observe_system_volume(on_system_volume) };
}

extern "C" fn on_system_volume(volume: f32) {
    let _ = slint::invoke_from_event_loop(move || crate::player::system_volume_changed(volume));
}

extern "C" fn on_lifecycle(event: c_int) {
    match event {
        // 将失去焦点：没在播视频（不会自动进小窗）就马上关视频轨。
        0 => {
            if !crate::player::wants_pip() {
                enter_background();
            }
        }
        // 已进后台：进了小窗就让它继续画，否则关视频轨。
        1 => {
            if !pip_active() {
                enter_background();
            }
        }
        // 将回前台：系统不会自己收起小窗（#757 第 33 项），要我们关掉，
        // 回到 app 内接着播。小窗只会由退后台自动开出（没有 app 内的手动入口），
        // 所以回前台时开着的小窗一定是这一路来的。放在「将回前台」而不是
        // 「已激活」：下拉控制中心再收起也会发「已激活」，那时不该碰小窗。
        2 => {
            pip_stop();
            leave_background();
        }
        3 => leave_background(),
        _ => {}
    }
}

fn enter_background() {
    if !STATE.with(|s| s.backgrounded.replace(true)) {
        crate::player::set_background(true);
    }
}

fn leave_background() {
    if STATE.with(|s| s.backgrounded.replace(false)) {
        crate::player::set_background(false);
    }
}

/// 现在能不能往 mpv 的 GLES 上下文里画：前台（含过渡态）或小窗开着。后台、
/// 没有小窗时 iOS 文档不许提交 GLES 命令（SPIKE-004 §3.2：iOS 27 实测没被杀，
/// 但不能当保证）。
#[must_use]
pub fn may_draw() -> bool {
    // SAFETY: 只读 UIApplication 的状态，主线程上调用。
    let state = unsafe { kk_ios_app_state() };
    state != 2 || pip_active()
}

// ------------------------------------------------------------------ 画中画

/// 有视频帧可送时装上画中画控制器（只装一次）。
pub fn pip_ensure() -> bool {
    if STATE.with(|s| s.pip_ready.get()) {
        return true;
    }
    // SAFETY: 回调是 'static 的 extern "C" fn；主线程上调用。
    let r = unsafe { kk_ios_pip_setup(on_pip_playing, on_pip_active) };
    if r == 0 {
        STATE.with(|s| s.pip_ready.set(true));
        true
    } else {
        // -1 窗口还没好，下一帧再试；-2 设备不支持，之后每帧都会再问一次，
        // 代价只是一次函数调用。
        false
    }
}

#[must_use]
pub fn pip_active() -> bool {
    // SAFETY: 只读控制器状态，主线程上调用。
    STATE.with(|s| s.pip_ready.get()) && unsafe { kk_ios_pip_active() } != 0
}

/// 把这一帧也送进画中画的显示层。
pub fn pip_enqueue(pixbuf: *mut c_void) {
    if pip_ensure() {
        // SAFETY: pixbuf 是常驻零拷贝目标里的 CVPixelBuffer，显示层自己 retain。
        unsafe { kk_ios_pip_enqueue(pixbuf) };
    }
}

/// 小窗的进度条与暂停状态（秒）。
pub fn pip_timeline(position_s: f64, duration_s: f64, paused: bool) {
    if STATE.with(|s| s.pip_ready.get()) {
        // SAFETY: 主线程上调用。
        unsafe { kk_ios_pip_timeline(position_s, duration_s, c_int::from(paused)) };
    }
}

/// 停播时清空显示层，免得退到桌面时弹出一个黑的小窗。
pub fn pip_clear() {
    if STATE.with(|s| s.pip_ready.get()) {
        // SAFETY: 主线程上调用。
        unsafe { kk_ios_pip_clear() };
    }
}

/// 收起小窗（不清显示层）。关掉后 `on_pip_active(0)` 会照常回调。
fn pip_stop() {
    if pip_active() {
        // SAFETY: 主线程上调用（前后台通知在主队列上派发）。
        unsafe { kk_ios_pip_stop() };
    }
}

extern "C" fn on_pip_playing(playing: c_int) {
    crate::player::pip_set_playing(playing != 0);
}

extern "C" fn on_pip_active(active: c_int) {
    let active = active != 0;
    crate::player::pip_changed(active);
    // 在后台关掉小窗（点 ×）：等于现在才真正进后台。
    if !active {
        // SAFETY: 只读 UIApplication 的状态。
        let state = unsafe { kk_ios_app_state() };
        if state == 2 {
            enter_background();
        }
    }
}

// ------------------------------------------------------------------ 插帧（#219）

crate::ui_local::ui_local! {
    /// display link 最近一次报的帧间隔（秒），0 = 还没有。只在主线程上碰。
    static LINK_INTERVAL: Cell<f64> = const { Cell::new(0.0) };
    /// 上一次设给 display link 的速率（`None` = 停着），没变就不再调。
    static LINK_RATE: Cell<Option<u32>> = const { Cell::new(None) };
}

/// 起停插帧用的 `CADisplayLink`：`Some(速率)` 起（或改速率），`None` 停。
/// 速率由 `player_interp::Setting::display_link_rate` 算；ProMotion 还要
/// Info.plist 的 `CADisableMinimumFrameDurationOnPhone`（`ios/project.yml`）。
pub fn set_display_link(rate: Option<f32>) {
    let key = rate.map(f32::to_bits);
    if LINK_RATE.with(Cell::get) == key {
        return;
    }
    LINK_RATE.with(|r| r.set(key));
    if rate.is_none() {
        LINK_INTERVAL.with(|i| i.set(0.0));
    }
    // SAFETY: 主线程上调用；回调是 'static 的 extern "C" fn。
    unsafe { kk_ios_displaylink_set(rate.unwrap_or(0.0), on_display_tick) };
}

/// display link 的实际刷新率（系统最终给的，不一定是请求的）。停着时 `None`。
pub fn display_link_hz() -> Option<f32> {
    let interval = LINK_INTERVAL.with(Cell::get);
    (interval > 0.0).then(|| (1.0 / interval) as f32)
}

/// 屏幕的最高刷新率（ProMotion 机型 120）。
pub fn screen_max_fps() -> f32 {
    // SAFETY: 只读 UIScreen。
    unsafe { kk_ios_screen_max_fps() as f32 }
}

/// `ProcessInfo.thermalState` 的原始值（换算在
/// `player_interp::Thermal::from_ios_state`）。
pub fn thermal_state() -> i32 {
    // SAFETY: 只读 NSProcessInfo。
    unsafe { kk_ios_thermal_state() }
}

extern "C" fn on_display_tick(interval: f64) {
    LINK_INTERVAL.with(|i| i.set(interval));
    crate::player::display_tick();
}

// ------------------------------------------------------------------ 剪贴板、分享、相册

fn c_string(s: &str) -> Result<CString, String> {
    CString::new(s).map_err(|_| "文本里有 NUL 字符".to_owned())
}

pub fn set_clipboard(text: &str) -> Result<(), String> {
    let text = c_string(text)?;
    // SAFETY: text 在调用期间有效，ObjC 那边自己复制。
    unsafe { kk_ios_clipboard_set(text.as_ptr()) };
    Ok(())
}

/// 剪贴板里的文字；没有文字时为空串。
pub fn clipboard_text() -> Result<String, String> {
    // SAFETY: 返回 malloc 的 UTF-8 串或 NULL，用 kk_ios_free 释放。
    unsafe {
        let raw = kk_ios_clipboard_get();
        if raw.is_null() {
            return Ok(String::new());
        }
        let text = CStr::from_ptr(raw).to_string_lossy().into_owned();
        kk_ios_free(raw);
        Ok(text)
    }
}

/// 系统分享面板：文字。
pub fn share_text(text: &str) -> Result<(), String> {
    let text = c_string(text)?;
    // SAFETY: 参数在调用期间有效。
    match unsafe { kk_ios_share(text.as_ptr(), std::ptr::null()) } {
        0 => Ok(()),
        code => Err(format!("弹不出分享面板（{code}）")),
    }
}

/// 系统分享面板：一个本地文件。分享面板异步读文件，调用方不要马上删它。
pub fn share_file(path: &Path) -> Result<(), String> {
    let path = c_string(&path.to_string_lossy())?;
    // SAFETY: 参数在调用期间有效。
    match unsafe { kk_ios_share(std::ptr::null(), path.as_ptr()) } {
        0 => Ok(()),
        code => Err(format!("弹不出分享面板（{code}）")),
    }
}

/// 存进系统相册。图片在调用期间整份读进内存，返回后可以删临时文件。
pub fn save_image_to_gallery(path: &Path) -> Result<(), String> {
    let path = c_string(&path.to_string_lossy())?;
    // SAFETY: 参数在调用期间有效。
    match unsafe { kk_ios_save_image(path.as_ptr()) } {
        0 => Ok(()),
        _ => Err("读不出要保存的图片".to_owned()),
    }
}

// ------------------------------------------------------------------ 常亮、系统栏、方向

crate::ui_local::ui_local! {
    static APP: RefCell<Option<Weak<AppWindow>>> = const { RefCell::new(None) };
}

/// 窗口建好后调一次：状态栏与方向要经 winit 的视图控制器改，得拿到窗口。
pub fn install(app: &AppWindow) {
    APP.set(Some(app.as_weak()));
    // 安全区由这里听 UIKit 自己给（#813），不用 Slint 的 `safe-area-insets`：
    // 后者在转屏后停在竖屏的旧值（原因见 bridge.m 的 `KkSafeAreaProbe`）。
    // SAFETY: 回调是 'static 的 extern "C" fn，在主线程上被调；窗口还没建好时
    // ObjC 那边自己稍后重试。
    unsafe { kk_ios_observe_safe_area(on_safe_area) };
}

extern "C" fn on_safe_area(top: f64, left: f64, bottom: f64, right: f64) {
    // 回调可能落在 UIKit 布局过程中，推到事件循环里再改 Slint 属性。
    let _ = slint::invoke_from_event_loop(move || {
        let Some(app) = APP.with_borrow(|w| w.as_ref().and_then(Weak::upgrade)) else {
            return;
        };
        app.set_host_inset_top(top as f32);
        app.set_host_inset_left(left as f32);
        app.set_host_inset_bottom(bottom as f32);
        app.set_host_inset_right(right as f32);
        app.set_host_safe_area(true);
    });
}

fn with_winit_window(f: impl FnOnce(&slint::winit_030::winit::window::Window)) {
    use slint::winit_030::WinitWindowAccessor;
    let Some(app) = APP.with_borrow(|w| w.as_ref().and_then(Weak::upgrade)) else {
        return;
    };
    app.window().with_winit_window(f);
}

/// 播放时屏幕常亮。
pub fn set_keep_screen_on(on: bool) {
    // SAFETY: 只改 UIApplication 的一个属性，主线程上调用。
    unsafe { kk_ios_set_idle_timer_disabled(c_int::from(on)) };
}

/// 播放器全屏时藏状态栏与 Home 指示条（Android 是藏系统栏）。
pub fn set_system_bars_hidden(hidden: bool) {
    use slint::winit_030::winit::platform::ios::WindowExtIOS;
    with_winit_window(|w| {
        w.set_prefers_status_bar_hidden(hidden);
        w.set_prefers_home_indicator_hidden(hidden);
    });
}

/// 允许的屏幕方向。iPhone 不给倒置竖屏（同 Info.plist）。
#[derive(Clone, Copy)]
pub enum Orientation {
    Portrait,
    Landscape,
    Any,
}

pub fn set_orientation(o: Orientation) {
    use slint::winit_030::winit::platform::ios::{ValidOrientations, WindowExtIOS};
    // UIInterfaceOrientationMask：Portrait = 1 << 1，LandscapeLeft = 1 << 4，
    // LandscapeRight = 1 << 3。
    let (valid, mask) = match o {
        Orientation::Portrait => (ValidOrientations::Portrait, 1 << 1),
        Orientation::Landscape => (ValidOrientations::Landscape, (1 << 3) | (1 << 4)),
        Orientation::Any => (
            ValidOrientations::LandscapeAndPortrait,
            (1 << 1) | (1 << 3) | (1 << 4),
        ),
    };
    with_winit_window(|w| w.set_valid_orientations(valid));
    // SAFETY: 主线程上调用；winit 在主线程上是同步改的，此时控制器已是新值。
    unsafe { kk_ios_request_orientation(mask) };
}

// ------------------------------------------------------------------ 选文件、存文件

type PickDone = Box<dyn FnOnce(Option<Vec<PathBuf>>)>;
type ExportDone = Box<dyn FnOnce(SaveStatus)>;

// 同一时间只有一个选择器（bridge.m 也只留一个），一个回调槽就够，同 Android。
crate::ui_local::ui_local! {
    static PICK_DONE: RefCell<Option<PickDone>> = const { RefCell::new(None) };
    static EXPORT_DONE: RefCell<Option<ExportDone>> = const { RefCell::new(None) };
}

/// 选文件：`images` 时从相册选，否则从文件 App 选。取消时回 `None`。
pub fn pick(images: bool, multiple: bool, done: impl FnOnce(Option<Vec<PathBuf>>) + 'static) {
    PICK_DONE.set(Some(Box::new(done)));
    // SAFETY: 回调是 'static 的 extern "C" fn；主线程上调用。
    let r = unsafe { kk_ios_pick(c_int::from(images), c_int::from(multiple), on_picked) };
    if r != 0 {
        eprintln!("[ios] 弹不出选择器（{r}）");
        if let Some(done) = PICK_DONE.take() {
            done(None);
        }
    }
}

extern "C" fn on_picked(paths: *const *const c_char, count: c_int) {
    let picked = usize::try_from(count).ok().map(|n| {
        (0..n)
            .map(|i| {
                // SAFETY: bridge.m 保证 `paths` 有 `count` 个有效的 C 字符串，
                // 在这次回调期间有效；这里当场拷走。
                let p = unsafe { CStr::from_ptr(*paths.add(i)) };
                PathBuf::from(p.to_string_lossy().into_owned())
            })
            .collect::<Vec<_>>()
    });
    let Some(done) = PICK_DONE.take() else { return };
    // UIKit 的代理回调不在 Slint 的事件处理里，推到事件循环的下一轮再改界面。
    slint::Timer::single_shot(std::time::Duration::ZERO, move || done(picked));
}

/// [`export`] 的结果。
pub enum SaveStatus {
    Saved,
    Cancelled,
    Failed(String),
}

/// 「存储到文件」：把写好的 `path` 交给文件 App，用户选位置。
pub fn export(path: &Path, done: impl FnOnce(SaveStatus) + 'static) {
    let c = match c_string(&path.to_string_lossy()) {
        Ok(c) => c,
        Err(e) => return done(SaveStatus::Failed(e)),
    };
    EXPORT_DONE.set(Some(Box::new(done)));
    // SAFETY: 参数在调用期间有效；回调是 'static 的 extern "C" fn。
    let r = unsafe { kk_ios_export(c.as_ptr(), on_exported) };
    if r != 0
        && let Some(done) = EXPORT_DONE.take()
    {
        done(SaveStatus::Failed(format!("弹不出存储面板（{r}）")));
    }
}

extern "C" fn on_exported(status: c_int) {
    let Some(done) = EXPORT_DONE.take() else {
        return;
    };
    let status = match status {
        0 => SaveStatus::Saved,
        1 => SaveStatus::Cancelled,
        _ => SaveStatus::Failed("存储失败".to_owned()),
    };
    slint::Timer::single_shot(std::time::Duration::ZERO, move || done(status));
}
