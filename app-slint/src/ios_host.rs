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

use std::cell::Cell;
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::path::Path;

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
    fn kk_ios_pip_enqueue(pixbuf: *mut c_void);

    fn kk_ios_clipboard_set(text: *const c_char);
    fn kk_ios_clipboard_get() -> *mut c_char;
    fn kk_ios_share(text: *const c_char, file: *const c_char) -> c_int;
    fn kk_ios_save_image(path: *const c_char) -> c_int;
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
        // 回前台。
        2 | 3 => leave_background(),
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
