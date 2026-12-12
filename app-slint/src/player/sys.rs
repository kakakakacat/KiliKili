//! libmpv 的最小 FFI 面，**运行期 dlopen**，不在构建期链接（#370）。
//!
//! 由 `spikes/slint-mpv/src/mpv/sys.rs` 收来，只留产品用得到的符号，另加
//! `mpv_render_context_set_update_callback`（spike 靠 16 ms 定时器重画，产品
//! 改成有新帧才重画）。
//!
//! 为什么不用 libmpv2 / libmpv-sys：那两个在构建期找 libmpv（pkg-config 或
//! bindgen + libclang），CI 与没装 mpv 的开发机都编不过；dlopen 的话 macOS 上
//! `brew install mpv`、Windows 上放一个 dll 就能跑，找不到时宿主给出明确错误
//! 而不是起不来。代价是下面的声明要自己盯住：
//!
//! **改这个文件前先对着 `mpv/client.h` 与 `mpv/render_gl.h` 核一遍。** 结构体
//! 字段顺序错了不会编译失败，只会在运行时给出垃圾值或直接崩。

// FFI 本身就是 unsafe 的；整个文件只做声明与符号绑定。
#![allow(unsafe_code)]

use std::ffi::{CString, c_char, c_double, c_int, c_void};

#[repr(C)]
pub struct MpvHandle {
    _private: [u8; 0],
}

#[repr(C)]
pub struct MpvRenderContext {
    _private: [u8; 0],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MpvEvent {
    pub event_id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MpvEventProperty {
    pub name: *const c_char,
    pub format: c_int,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct MpvRenderParam {
    pub type_: c_int,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct MpvOpenglInitParams {
    pub get_proc_address:
        Option<unsafe extern "C" fn(ctx: *mut c_void, name: *const c_char) -> *mut c_void>,
    pub get_proc_address_ctx: *mut c_void,
}

#[repr(C)]
pub struct MpvOpenglFbo {
    pub fbo: c_int,
    pub w: c_int,
    pub h: c_int,
    pub internal_format: c_int,
}

pub mod format {
    use std::ffi::c_int;
    pub const STRING: c_int = 1;
    pub const FLAG: c_int = 3;
    pub const INT64: c_int = 4;
    pub const DOUBLE: c_int = 5;
}

pub mod event {
    use std::ffi::c_int;
    pub const NONE: c_int = 0;
    pub const SHUTDOWN: c_int = 1;
    pub const SET_PROPERTY_REPLY: c_int = 4;
    pub const COMMAND_REPLY: c_int = 5;
    pub const START_FILE: c_int = 6;
    pub const END_FILE: c_int = 7;
    pub const FILE_LOADED: c_int = 8;
    pub const PLAYBACK_RESTART: c_int = 21;
    pub const PROPERTY_CHANGE: c_int = 22;
}

pub mod render_param {
    use std::ffi::c_int;
    pub const INVALID: c_int = 0;
    pub const API_TYPE: c_int = 1;
    pub const OPENGL_INIT_PARAMS: c_int = 2;
    pub const OPENGL_FBO: c_int = 3;
    pub const FLIP_Y: c_int = 4;
    pub const NEXT_FRAME_INFO: c_int = 11;
    pub const BLOCK_FOR_TARGET_TIME: c_int = 12;
}

/// `mpv_render_frame_info`（render.h）。`NEXT_FRAME_INFO` 经
/// `mpv_render_context_get_info` 取回，说的是**下一张**要画的帧（插帧 #219
/// 拿它的 `target_time` 排源帧）。
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct MpvRenderFrameInfo {
    pub flags: u64,
    /// render.h 说与 `mpv_get_time_us` 同为微秒；mpv 0.37 起实测是纳秒。
    /// 量级由 `player_interp::sched::normalize_target_time` 判，这里原样交。
    pub target_time: i64,
}

/// `mpv_render_frame_info_flag`。
pub mod frame_info {
    /// 重画（暂停中改参数之类），不是新的一帧。
    pub const REDRAW: u64 = 1 << 1;
}

/// `mpv_render_context_update` 的返回位：有新帧要画。
pub const RENDER_UPDATE_FRAME: u64 = 1;

type FnCreate = unsafe extern "C" fn() -> *mut MpvHandle;
type FnInitialize = unsafe extern "C" fn(*mut MpvHandle) -> c_int;
type FnTerminateDestroy = unsafe extern "C" fn(*mut MpvHandle);
type FnSetOptionString =
    unsafe extern "C" fn(*mut MpvHandle, *const c_char, *const c_char) -> c_int;
type FnCommandAsync = unsafe extern "C" fn(*mut MpvHandle, u64, *mut *const c_char) -> c_int;
type FnSetPropertyAsync =
    unsafe extern "C" fn(*mut MpvHandle, u64, *const c_char, c_int, *mut c_void) -> c_int;
type FnObserveProperty = unsafe extern "C" fn(*mut MpvHandle, u64, *const c_char, c_int) -> c_int;
type FnWaitEvent = unsafe extern "C" fn(*mut MpvHandle, c_double) -> *mut MpvEvent;
type FnWakeup = unsafe extern "C" fn(*mut MpvHandle);
type FnErrorString = unsafe extern "C" fn(c_int) -> *const c_char;
type FnClientApiVersion = unsafe extern "C" fn() -> u64;
type FnGetPropertyString = unsafe extern "C" fn(*mut MpvHandle, *const c_char) -> *mut c_char;
type FnFree = unsafe extern "C" fn(*mut c_void);
type FnRenderContextCreate =
    unsafe extern "C" fn(*mut *mut MpvRenderContext, *mut MpvHandle, *mut MpvRenderParam) -> c_int;
type FnRenderContextRender =
    unsafe extern "C" fn(*mut MpvRenderContext, *mut MpvRenderParam) -> c_int;
type FnRenderContextUpdate = unsafe extern "C" fn(*mut MpvRenderContext) -> u64;
type FnRenderContextFree = unsafe extern "C" fn(*mut MpvRenderContext);
type FnRenderContextGetInfo = unsafe extern "C" fn(*mut MpvRenderContext, MpvRenderParam) -> c_int;
type FnGetTimeUs = unsafe extern "C" fn(*mut MpvHandle) -> i64;
pub type RenderUpdateFn = unsafe extern "C" fn(*mut c_void);
type FnRenderContextSetUpdateCallback =
    unsafe extern "C" fn(*mut MpvRenderContext, Option<RenderUpdateFn>, *mut c_void);

pub struct MpvLib {
    pub(super) stream_cb_add_ro: Option<super::live_cc::Register>,
    pub create: FnCreate,
    pub initialize: FnInitialize,
    pub terminate_destroy: FnTerminateDestroy,
    pub set_option_string: FnSetOptionString,
    pub set_property_async: FnSetPropertyAsync,
    pub command_async: FnCommandAsync,
    pub observe_property: FnObserveProperty,
    pub wait_event: FnWaitEvent,
    pub wakeup: FnWakeup,
    pub error_string: FnErrorString,
    pub client_api_version: FnClientApiVersion,
    pub get_property_string: FnGetPropertyString,
    pub free: FnFree,
    pub render_context_create: FnRenderContextCreate,
    pub render_context_render: FnRenderContextRender,
    pub render_context_update: FnRenderContextUpdate,
    pub render_context_free: FnRenderContextFree,
    pub render_context_set_update_callback: FnRenderContextSetUpdateCallback,
    pub render_context_get_info: FnRenderContextGetInfo,
    pub get_time_us: FnGetTimeUs,
    /// 必须活到最后一个函数指针不再被调用为止。
    _lib: libloading::Library,
    pub path: String,
}

/// 查找 libmpv 时用的环境变量（与 spike 同名）。
pub const LIB_ENV: &str = "KILIKILI_MPV_LIB";

/// 各平台的默认文件名。
#[must_use]
pub fn default_names() -> &'static [&'static str] {
    if cfg!(windows) {
        // 安装包把 libmpv-2.dll 放在 kilikili.exe 旁边（#450），LoadLibrary
        // 先搜可执行文件所在目录，不用写绝对路径。
        &["libmpv-2.dll", "mpv-2.dll", "libmpv.dll", "mpv-1.dll"]
    } else if cfg!(target_os = "macos") {
        // 第一项是安装包里随带的那份（#450，`mac.yml` 把 media_kit 的 libmpv
        // 框架放进 KiliKili.app/Contents/Frameworks）。它依赖的 FFmpeg 等框架
        // 写的是 `@rpath/…`，由 `build.rs` 给可执行文件加的 rpath 解析。
        // 开发时跑的是 target/ 下的裸二进制，这一项找不到，往下落到 Homebrew。
        //
        // Homebrew 的 mpv 装在 /opt/homebrew/lib（Apple Silicon）或
        // /usr/local/lib（Intel），dlopen 默认不翻这两个目录，所以列上绝对路径。
        &[
            "@executable_path/../Frameworks/Mpv.framework/Mpv",
            "libmpv.2.dylib",
            "libmpv.dylib",
            "/opt/homebrew/lib/libmpv.2.dylib",
            "/usr/local/lib/libmpv.2.dylib",
        ]
    } else if cfg!(target_os = "android") {
        // APK 里只带这一个名字（`android-build.sh` 从 media_kit 的 jar 取），
        // 动态链接器在应用的 lib 目录里找得到它。
        &["libmpv.so"]
    } else if cfg!(target_os = "ios") {
        // App 里嵌着 media_kit 的 Mpv.framework（`ios/project.yml`，#449），
        // 可执行文件的 rpath 含 `@executable_path/Frameworks`。
        &[
            "@rpath/Mpv.framework/Mpv",
            "@executable_path/Frameworks/Mpv.framework/Mpv",
        ]
    } else {
        // deb / rpm 靠包依赖装系统的 libmpv；AppImage 与 tar.gz 把它放进包里的
        // usr/lib，可执行文件的 RUNPATH（linuxdeploy 写的 `$ORIGIN/../lib`）
        // 对这里的 dlopen 同样生效（#450）。
        &["libmpv.so.2", "libmpv.so.1", "libmpv.so"]
    }
}

/// 候选列表：设了 [`LIB_ENV`] 就只试它，否则按 [`default_names`]。
#[must_use]
pub fn candidates(explicit: Option<&str>) -> Vec<String> {
    match explicit.filter(|s| !s.is_empty()) {
        Some(path) => vec![path.to_owned()],
        None => default_names().iter().map(|s| (*s).to_owned()).collect(),
    }
}

impl MpvLib {
    /// 按候选名依次 dlopen；全部失败就把每一条失败原因都报出来——「找不到
    /// libmpv」而不说找过哪些名字，是最浪费时间的一类错误信息。
    pub fn load() -> Result<Self, String> {
        let explicit = std::env::var(LIB_ENV).ok();
        Self::load_from(&candidates(explicit.as_deref()))
    }

    fn load_from(names: &[String]) -> Result<Self, String> {
        let mut failures = Vec::new();
        for name in names {
            let name = name.clone();
            // SAFETY: 加载动态库会执行其初始化代码；libmpv 是用户显式安装或
            // 指定的库，这是 dlopen 方案本身接受的前提。
            match unsafe { libloading::Library::new(&name) } {
                Ok(lib) => {
                    // SAFETY: 符号签名按 mpv/client.h 声明，见模块文档。
                    return unsafe { Self::bind(lib, name) };
                }
                Err(err) => failures.push(format!("{name}: {err}")),
            }
        }
        Err(failures.join("\n"))
    }

    unsafe fn bind(lib: libloading::Library, path: String) -> Result<Self, String> {
        macro_rules! sym {
            ($name:literal) => {
                *unsafe { lib.get(concat!($name, "\0").as_bytes()) }
                    .map_err(|e| format!("{path} 里没有符号 {}：{e}", $name))?
            };
        }
        Ok(Self {
            // 可选扩展缺失时仍能走普通 URL 播放。
            stream_cb_add_ro: unsafe { lib.get(b"mpv_stream_cb_add_ro\0") }
                .ok()
                .map(|s| *s),
            create: sym!("mpv_create"),
            initialize: sym!("mpv_initialize"),
            terminate_destroy: sym!("mpv_terminate_destroy"),
            set_option_string: sym!("mpv_set_option_string"),
            set_property_async: sym!("mpv_set_property_async"),
            command_async: sym!("mpv_command_async"),
            observe_property: sym!("mpv_observe_property"),
            wait_event: sym!("mpv_wait_event"),
            wakeup: sym!("mpv_wakeup"),
            error_string: sym!("mpv_error_string"),
            client_api_version: sym!("mpv_client_api_version"),
            get_property_string: sym!("mpv_get_property_string"),
            free: sym!("mpv_free"),
            render_context_create: sym!("mpv_render_context_create"),
            render_context_render: sym!("mpv_render_context_render"),
            render_context_update: sym!("mpv_render_context_update"),
            render_context_free: sym!("mpv_render_context_free"),
            render_context_set_update_callback: sym!("mpv_render_context_set_update_callback"),
            render_context_get_info: sym!("mpv_render_context_get_info"),
            get_time_us: sym!("mpv_get_time_us"),
            _lib: lib,
            path,
        })
    }

    /// 把 JavaVM 交给 libmpv 里静态链进去的 FFmpeg（`av_jni_set_java_vm`）。
    /// 不交的话 `hwdec=mediacodec` 静默退到 `mediacodec-copy`，画面照出、
    /// 只是多一次拷贝（SPIKE-002 坑 1）。要在创建第一个 mpv 之前调用。
    #[cfg(target_os = "android")]
    pub fn register_java_vm(&self, vm: *mut c_void) -> Result<(), String> {
        type SetJavaVm = unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int;
        if vm.is_null() {
            return Err("没有 JavaVM".to_owned());
        }
        // SAFETY: 签名按 libavcodec/jni.h；符号随库一起活到进程结束。
        let set: SetJavaVm = *unsafe { self._lib.get(b"av_jni_set_java_vm\0") }
            .map_err(|e| format!("{} 里没有符号 av_jni_set_java_vm：{e}", self.path))?;
        // SAFETY: `vm` 是 android-activity 给出的进程级 JavaVM，始终有效。
        match unsafe { set(vm, std::ptr::null_mut()) } {
            0 => Ok(()),
            code => Err(format!("av_jni_set_java_vm 返回 {code}")),
        }
    }

    #[must_use]
    pub fn api_version(&self) -> String {
        // SAFETY: 无参数的纯查询。
        let raw = unsafe { (self.client_api_version)() };
        format!("{}.{}", raw >> 16, raw & 0xFFFF)
    }

    /// 把 mpv 的错误码翻成可读文本。
    #[must_use]
    pub fn error_text(&self, code: c_int) -> String {
        // SAFETY: mpv_error_string 对任何码都返回静态串或空指针。
        let ptr = unsafe { (self.error_string)(code) };
        if ptr.is_null() {
            return format!("mpv 错误 {code}");
        }
        // SAFETY: 非空时是以 NUL 结尾的静态串。
        unsafe { std::ffi::CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned()
    }

    pub fn check(&self, code: c_int, what: &str) -> Result<(), String> {
        if code < 0 {
            return Err(format!("{what} 失败：{}", self.error_text(code)));
        }
        Ok(())
    }
}

/// 把 `&str` 转成以 NUL 结尾的 C 串。
pub fn cstr(value: &str) -> Result<CString, String> {
    CString::new(value).map_err(|_| "字符串里有 NUL，不能传给 mpv".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_path_is_the_only_candidate() {
        assert_eq!(candidates(Some("/x/libmpv.so")), vec!["/x/libmpv.so"]);
    }

    #[test]
    fn empty_env_falls_back_to_defaults() {
        assert_eq!(candidates(Some("")).len(), default_names().len());
    }

    #[test]
    fn a_missing_library_reports_every_attempt() {
        let err = MpvLib::load_from(&["/nonexistent/a.so".into(), "/nonexistent/b.so".into()])
            .err()
            .unwrap_or_default();
        assert!(err.contains("/nonexistent/a.so"), "{err}");
        assert!(err.contains("/nonexistent/b.so"), "{err}");
    }
}
