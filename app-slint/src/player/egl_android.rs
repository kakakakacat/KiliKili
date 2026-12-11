//! Android 渲染线程（ADR-017，#784）要的 EGL / NDK 函数：运行时 dlsym，不在
//! 链接期引用。
//!
//! 为什么不直接链：`AHardwareBuffer_*` 是 API 26 起才有的符号，而应用的
//! minSdk 是 24。链接期引用了它，24–25 的机器上整个库都加载不起来；运行时找
//! 不到就说明这台机器走不了渲染线程，播放器照旧走「回调内」（ADR-017 决策三）。
//! `ndk` crate 的 `hardware_buffer` 要开 `api-level-26`，同样会把符号链死。
//!
//! 扩展函数（`eglCreateImageKHR` 等）照 EGL 的规矩经 `eglGetProcAddress` 取，
//! 并核对扩展串：`eglGetProcAddress` 对不支持的扩展也可能返回非空。

// 全是 FFI：每一处 unsafe 都只是调系统库，SAFETY 写在调用点。
#![allow(unsafe_code)]

use std::ffi::{CStr, c_char, c_int, c_long, c_void};
use std::sync::OnceLock;

pub(super) type Ptr = *mut c_void;

pub(super) const EGL_NONE: i32 = 0x3038;
pub(super) const EGL_TRUE: i32 = 1;
pub(super) const EGL_RENDERABLE_TYPE: i32 = 0x3040;
pub(super) const EGL_OPENGL_ES3_BIT: i32 = 0x40;
pub(super) const EGL_SURFACE_TYPE: i32 = 0x3033;
pub(super) const EGL_PBUFFER_BIT: i32 = 0x1;
pub(super) const EGL_WINDOW_BIT: i32 = 0x4;
pub(super) const EGL_RED_SIZE: i32 = 0x3024;
pub(super) const EGL_GREEN_SIZE: i32 = 0x3023;
pub(super) const EGL_BLUE_SIZE: i32 = 0x3022;
pub(super) const EGL_ALPHA_SIZE: i32 = 0x3021;
pub(super) const EGL_CONTEXT_CLIENT_VERSION: i32 = 0x3098;
pub(super) const EGL_WIDTH: i32 = 0x3057;
pub(super) const EGL_HEIGHT: i32 = 0x3056;
const EGL_EXTENSIONS: i32 = 0x3055;
pub(super) const EGL_NATIVE_BUFFER_ANDROID: u32 = 0x3140;
pub(super) const EGL_IMAGE_PRESERVED_KHR: i32 = 0x30D2;
pub(super) const EGL_SYNC_FENCE_KHR: u32 = 0x30F9;
pub(super) const EGL_SYNC_FLUSH_COMMANDS_BIT_KHR: i32 = 0x0001;
pub(super) const EGL_FOREVER_KHR: u64 = u64::MAX;

pub(super) const AHARDWAREBUFFER_FORMAT_R8G8B8A8_UNORM: u32 = 1;
pub(super) const AHARDWAREBUFFER_USAGE_GPU_SAMPLED_IMAGE: u64 = 1 << 8;
pub(super) const AHARDWAREBUFFER_USAGE_GPU_COLOR_OUTPUT: u64 = 1 << 9;

/// `AHardwareBuffer_Desc`（`android/hardware_buffer.h`）。
#[repr(C)]
#[derive(Default)]
pub(super) struct AHardwareBufferDesc {
    pub width: u32,
    pub height: u32,
    pub layers: u32,
    pub format: u32,
    pub usage: u64,
    pub stride: u32,
    pub rfu0: u32,
    pub rfu1: u64,
}

pub(super) type FrameCallback64 = unsafe extern "C" fn(i64, *mut c_void);
pub(super) type FrameCallback = unsafe extern "C" fn(c_long, *mut c_void);

#[allow(non_snake_case)]
pub(super) struct Egl {
    _android: libloading::Library,
    _egl: libloading::Library,
    gles: libloading::Library,

    pub ANativeWindow_fromSurface: unsafe extern "C" fn(Ptr, Ptr) -> Ptr,
    pub ANativeWindow_release: unsafe extern "C" fn(Ptr),
    pub ALooper_prepare: unsafe extern "C" fn(c_int) -> Ptr,
    pub ALooper_acquire: unsafe extern "C" fn(Ptr),
    pub ALooper_pollOnce: unsafe extern "C" fn(c_int, *mut c_int, *mut c_int, *mut Ptr) -> c_int,
    pub ALooper_wake: unsafe extern "C" fn(Ptr),
    pub AChoreographer_getInstance: unsafe extern "C" fn() -> Ptr,
    /// API 29 起；没有时用 [`Self::AChoreographer_postFrameCallback`]。
    pub AChoreographer_postFrameCallback64:
        Option<unsafe extern "C" fn(Ptr, FrameCallback64, *mut c_void)>,
    pub AChoreographer_postFrameCallback:
        Option<unsafe extern "C" fn(Ptr, FrameCallback, *mut c_void)>,
    pub AHardwareBuffer_allocate:
        unsafe extern "C" fn(*const AHardwareBufferDesc, *mut Ptr) -> c_int,
    pub AHardwareBuffer_release: unsafe extern "C" fn(Ptr),

    pub eglChooseConfig: unsafe extern "C" fn(Ptr, *const i32, *mut Ptr, i32, *mut i32) -> u32,
    pub eglCreateContext: unsafe extern "C" fn(Ptr, Ptr, Ptr, *const i32) -> Ptr,
    pub eglCreatePbufferSurface: unsafe extern "C" fn(Ptr, Ptr, *const i32) -> Ptr,
    pub eglCreateWindowSurface: unsafe extern "C" fn(Ptr, Ptr, Ptr, *const i32) -> Ptr,
    pub eglDestroySurface: unsafe extern "C" fn(Ptr, Ptr) -> u32,
    pub eglQuerySurface: unsafe extern "C" fn(Ptr, Ptr, i32, *mut i32) -> u32,
    pub eglMakeCurrent: unsafe extern "C" fn(Ptr, Ptr, Ptr, Ptr) -> u32,
    pub eglSwapBuffers: unsafe extern "C" fn(Ptr, Ptr) -> u32,
    pub eglSwapInterval: unsafe extern "C" fn(Ptr, i32) -> u32,
    pub eglGetProcAddress: unsafe extern "C" fn(*const c_char) -> Ptr,
    pub eglGetError: unsafe extern "C" fn() -> i32,

    // 扩展：EGL_ANDROID_get_native_client_buffer、EGL_KHR_image_base、
    // EGL_KHR_fence_sync（必需），EGL_KHR_wait_sync（可选：没有就在 CPU 上等）。
    pub eglGetNativeClientBufferANDROID: unsafe extern "C" fn(Ptr) -> Ptr,
    pub eglCreateImageKHR: unsafe extern "C" fn(Ptr, Ptr, u32, Ptr, *const i32) -> Ptr,
    pub eglDestroyImageKHR: unsafe extern "C" fn(Ptr, Ptr) -> u32,
    pub eglCreateSyncKHR: unsafe extern "C" fn(Ptr, u32, *const i32) -> Ptr,
    pub eglDestroySyncKHR: unsafe extern "C" fn(Ptr, Ptr) -> u32,
    pub eglClientWaitSyncKHR: unsafe extern "C" fn(Ptr, Ptr, i32, u64) -> i32,
    pub eglWaitSyncKHR: Option<unsafe extern "C" fn(Ptr, Ptr, i32) -> i32>,
    /// GL_OES_EGL_image。
    pub glEGLImageTargetTexture2DOES: unsafe extern "C" fn(u32, Ptr),

    /// 进程里唯一的 EGL 显示（`EGL_DEFAULT_DISPLAY`，已初始化）。Slint 的 Skia 也
    /// 在它上面：同一个显示上的 EGLImage 与同步对象才能跨上下文用。
    pub display: Ptr,
}

// SAFETY: 全是函数指针、库句柄与进程级的 EGL 显示，库在进程内常驻。
unsafe impl Send for Egl {}
// SAFETY: 同上；这些函数本身都可以在任意线程调用。
unsafe impl Sync for Egl {}

static EGL: OnceLock<Result<Egl, String>> = OnceLock::new();

/// 取进程级的符号表；第一次调用时加载。加载失败（API 26 以下、缺扩展）时
/// 返回原因，调用方据此走「回调内」。
pub(super) fn get() -> Result<&'static Egl, &'static str> {
    EGL.get_or_init(Egl::load).as_ref().map_err(String::as_str)
}

impl Egl {
    fn load() -> Result<Self, String> {
        // SAFETY: 系统库，加载无副作用。
        let android =
            unsafe { libloading::Library::new("libandroid.so") }.map_err(|e| e.to_string())?;
        // SAFETY: 同上。
        let egl = unsafe { libloading::Library::new("libEGL.so") }.map_err(|e| e.to_string())?;
        // SAFETY: 同上。
        let gles = unsafe { libloading::Library::new("libGLESv3.so") }
            .or_else(|_| unsafe { libloading::Library::new("libGLESv2.so") })
            .map_err(|e| e.to_string())?;
        macro_rules! sym {
            ($lib:expr, $name:ident) => {
                // SAFETY: 签名按 NDK / EGL 头文件。
                *unsafe { $lib.get(concat!(stringify!($name), "\0").as_bytes()) }
                    .map_err(|_| format!("缺符号 {}", stringify!($name)))?
            };
        }
        macro_rules! opt {
            ($lib:expr, $name:ident) => {
                // SAFETY: 同上；找不到就是 None。
                unsafe { $lib.get(concat!(stringify!($name), "\0").as_bytes()) }
                    .ok()
                    .map(|s| *s)
            };
        }
        let get_proc: unsafe extern "C" fn(*const c_char) -> Ptr = sym!(egl, eglGetProcAddress);
        macro_rules! ext {
            ($name:ident) => {{
                // SAFETY: 名字以 NUL 结尾。
                let p = unsafe { get_proc(concat!(stringify!($name), "\0").as_ptr().cast()) };
                if p.is_null() {
                    return Err(format!("缺扩展函数 {}", stringify!($name)));
                }
                // SAFETY: 签名按 EGL / GLES 扩展规范；指针非空。
                unsafe { std::mem::transmute::<Ptr, _>(p) }
            }};
        }
        let get_display: unsafe extern "C" fn(Ptr) -> Ptr = sym!(egl, eglGetDisplay);
        let initialize: unsafe extern "C" fn(Ptr, *mut i32, *mut i32) -> u32 =
            sym!(egl, eglInitialize);
        let query_string: unsafe extern "C" fn(Ptr, i32) -> *const c_char =
            sym!(egl, eglQueryString);
        // SAFETY: 默认显示；重复 eglInitialize 无害（引用计数）。
        let display = unsafe { get_display(std::ptr::null_mut()) };
        if display.is_null() {
            return Err("eglGetDisplay 返回空".to_owned());
        }
        let (mut major, mut minor) = (0, 0);
        // SAFETY: display 有效，两个出参是本地变量。
        if unsafe { initialize(display, &raw mut major, &raw mut minor) } == 0 {
            return Err("eglInitialize 失败".to_owned());
        }
        // SAFETY: display 已初始化；返回的串由 EGL 持有。
        let extensions = unsafe {
            let raw = query_string(display, EGL_EXTENSIONS);
            if raw.is_null() {
                String::new()
            } else {
                CStr::from_ptr(raw).to_string_lossy().into_owned()
            }
        };
        let has = |name: &str| extensions.split_ascii_whitespace().any(|e| e == name);
        for needed in [
            "EGL_ANDROID_get_native_client_buffer",
            "EGL_ANDROID_image_native_buffer",
            "EGL_KHR_image_base",
            "EGL_KHR_fence_sync",
        ] {
            if !has(needed) {
                return Err(format!("缺 EGL 扩展 {needed}"));
            }
        }
        let wait_sync = has("EGL_KHR_wait_sync");
        Ok(Self {
            ANativeWindow_fromSurface: sym!(android, ANativeWindow_fromSurface),
            ANativeWindow_release: sym!(android, ANativeWindow_release),
            ALooper_prepare: sym!(android, ALooper_prepare),
            ALooper_acquire: sym!(android, ALooper_acquire),
            ALooper_pollOnce: sym!(android, ALooper_pollOnce),
            ALooper_wake: sym!(android, ALooper_wake),
            AChoreographer_getInstance: sym!(android, AChoreographer_getInstance),
            AChoreographer_postFrameCallback64: opt!(android, AChoreographer_postFrameCallback64),
            AChoreographer_postFrameCallback: opt!(android, AChoreographer_postFrameCallback),
            AHardwareBuffer_allocate: sym!(android, AHardwareBuffer_allocate),
            AHardwareBuffer_release: sym!(android, AHardwareBuffer_release),
            eglChooseConfig: sym!(egl, eglChooseConfig),
            eglCreateContext: sym!(egl, eglCreateContext),
            eglCreatePbufferSurface: sym!(egl, eglCreatePbufferSurface),
            eglCreateWindowSurface: sym!(egl, eglCreateWindowSurface),
            eglDestroySurface: sym!(egl, eglDestroySurface),
            eglQuerySurface: sym!(egl, eglQuerySurface),
            eglMakeCurrent: sym!(egl, eglMakeCurrent),
            eglSwapBuffers: sym!(egl, eglSwapBuffers),
            eglSwapInterval: sym!(egl, eglSwapInterval),
            eglGetProcAddress: get_proc,
            eglGetError: sym!(egl, eglGetError),
            eglGetNativeClientBufferANDROID: ext!(eglGetNativeClientBufferANDROID),
            eglCreateImageKHR: ext!(eglCreateImageKHR),
            eglDestroyImageKHR: ext!(eglDestroyImageKHR),
            eglCreateSyncKHR: ext!(eglCreateSyncKHR),
            eglDestroySyncKHR: ext!(eglDestroySyncKHR),
            eglClientWaitSyncKHR: ext!(eglClientWaitSyncKHR),
            eglWaitSyncKHR: if wait_sync {
                Some(ext!(eglWaitSyncKHR))
            } else {
                None
            },
            glEGLImageTargetTexture2DOES: ext!(glEGLImageTargetTexture2DOES),
            display,
            _android: android,
            _egl: egl,
            gles,
        })
        .and_then(|egl: Self| {
            if egl.AChoreographer_postFrameCallback64.is_none()
                && egl.AChoreographer_postFrameCallback.is_none()
            {
                return Err("缺 AChoreographer_postFrameCallback".to_owned());
            }
            Ok(egl)
        })
    }

    /// GL 函数：先问 eglGetProcAddress，再 dlsym GLES 库（核心函数在有的驱动上
    /// eglGetProcAddress 不给）。
    pub(super) fn proc(&self, name: &CStr) -> *const c_void {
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

    pub(super) fn error(&self) -> i32 {
        // SAFETY: 无参。
        unsafe { (self.eglGetError)() }
    }

    /// 在当前上下文的命令流里插一道栅栏并提交（别的线程要等它，必须 flush）。
    /// 失败时返回空指针，等的一方当作「不用等」。
    pub(super) fn fence(&self, gl: &glow::Context) -> Ptr {
        use glow::HasContext;
        // SAFETY: 调用方保证有 current 的上下文；属性表只有 EGL_NONE。
        let sync = unsafe {
            (self.eglCreateSyncKHR)(self.display, EGL_SYNC_FENCE_KHR, [EGL_NONE].as_ptr())
        };
        // SAFETY: 同上。
        unsafe { gl.flush() };
        sync
    }

    /// 当前上下文等 `sync` 之前的命令做完（GPU 侧等；没有 EGL_KHR_wait_sync 时
    /// 在 CPU 上等），然后销毁它。空指针直接返回。
    pub(super) fn wait_and_destroy(&self, sync: Ptr) {
        if sync.is_null() {
            return;
        }
        // SAFETY: sync 来自同一显示上的 eglCreateSyncKHR，只在这里销毁一次。
        unsafe {
            match self.eglWaitSyncKHR {
                Some(wait) => {
                    wait(self.display, sync, 0);
                }
                None => {
                    (self.eglClientWaitSyncKHR)(
                        self.display,
                        sync,
                        EGL_SYNC_FLUSH_COMMANDS_BIT_KHR,
                        EGL_FOREVER_KHR,
                    );
                }
            }
            (self.eglDestroySyncKHR)(self.display, sync);
        }
    }

    /// 不等，只销毁。
    pub(super) fn destroy_sync(&self, sync: Ptr) {
        if !sync.is_null() {
            // SAFETY: 同上。
            unsafe { (self.eglDestroySyncKHR)(self.display, sync) };
        }
    }

    /// 把一块 AHardwareBuffer 包成当前上下文里的 2D 纹理（GL_OES_EGL_image）。
    /// 返回 (EGLImage, 纹理)。调用方保证上下文 current，并负责存还纹理绑定。
    pub(super) fn import(
        &self,
        gl: &glow::Context,
        buffer: Ptr,
    ) -> Result<(Ptr, glow::NativeTexture), String> {
        use glow::HasContext;
        // SAFETY: buffer 是活着的 AHardwareBuffer；属性表以 EGL_NONE 结尾。
        let image = unsafe {
            let client = (self.eglGetNativeClientBufferANDROID)(buffer);
            if client.is_null() {
                return Err(format!(
                    "eglGetNativeClientBufferANDROID 失败 0x{:x}",
                    self.error()
                ));
            }
            (self.eglCreateImageKHR)(
                self.display,
                std::ptr::null_mut(),
                EGL_NATIVE_BUFFER_ANDROID,
                client,
                [EGL_IMAGE_PRESERVED_KHR, EGL_TRUE, EGL_NONE].as_ptr(),
            )
        };
        if image.is_null() {
            return Err(format!("eglCreateImageKHR 失败 0x{:x}", self.error()));
        }
        // SAFETY: 上下文 current；image 刚建好。
        unsafe {
            let texture = match gl.create_texture() {
                Ok(t) => t,
                Err(e) => {
                    (self.eglDestroyImageKHR)(self.display, image);
                    return Err(e);
                }
            };
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            (self.glEGLImageTargetTexture2DOES)(glow::TEXTURE_2D, image);
            for (k, v) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
            }
            Ok((image, texture))
        }
    }

    /// [`Self::import`] 的反操作。上下文 current。
    pub(super) fn drop_import(&self, gl: &glow::Context, image: Ptr, texture: glow::NativeTexture) {
        use glow::HasContext;
        // SAFETY: 两者都由 import 在当前上下文 / 同一显示上建。
        unsafe {
            gl.delete_texture(texture);
            (self.eglDestroyImageKHR)(self.display, image);
        }
    }
}
