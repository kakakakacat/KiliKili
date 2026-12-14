//! 从 Slint 当前 GL 上下文建同配置的共享上下文（#784）。不另选 GPU 或显示连接，
//! 否则同名纹理也不是同一对象。原生查询由已有 libloading 完成，生命周期交 glutin。
#![allow(unsafe_code)]
use glutin::config::{
    Api, AsRawConfig, Config, ConfigSurfaceTypes, ConfigTemplateBuilder, RawConfig,
};
use glutin::context::{
    AsRawContext, ContextApi, ContextAttributesBuilder, GlProfile, NotCurrentContext,
    PossiblyCurrentContext, RawContext, Version,
};
use glutin::display::{Display, DisplayApiPreference, GlDisplay};
use glutin::prelude::*;
use glutin::surface::{PbufferSurface, Surface, SurfaceAttributesBuilder};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use slint::ComponentHandle;
use slint::winit_030::WinitWindowAccessor;
use std::ffi::c_void;
use std::num::NonZeroU32;

struct Borrowed(RawContext);
impl AsRawContext for Borrowed {
    fn raw_context(&self) -> RawContext {
        self.0
    }
}

pub(super) struct Pending {
    display: Display,
    context: NotCurrentContext,
    surface: Surface<PbufferSurface>,
}
pub(super) struct Current {
    display: Display,
    context: PossiblyCurrentContext,
    // 必须晚于 context 释放。
    _surface: Surface<PbufferSurface>,
}
impl Pending {
    pub fn capture(app: &crate::AppWindow) -> Result<Self, String> {
        app.window()
            .with_winit_window(|w| {
                let display = w.display_handle().map_err(|e| e.to_string())?.as_raw();
                let window = w.window_handle().map_err(|e| e.to_string())?.as_raw();
                // SAFETY: RenderingSetup 中 Slint 上下文 current，窗口和显示连接仍有效。
                unsafe {
                    let (preference, shared, matches) = capture(window)?;
                    let display = Display::new(display, preference).map_err(|e| e.to_string())?;
                    let template = ConfigTemplateBuilder::new()
                        .with_api(if shared.1 { Api::GLES3 } else { Api::OPENGL })
                        .with_surface_type(ConfigSurfaceTypes::PBUFFER)
                        .with_alpha_size(0)
                        .with_depth_size(0)
                        .with_stencil_size(0)
                        .build();
                    let config = display
                        .find_configs(template)
                        .map_err(|e| e.to_string())?
                        .find(matches)
                        .ok_or("当前 GL 配置不支持共享 pbuffer")?;
                    let api = if shared.1 {
                        ContextApi::Gles(Some(Version::new(3, 0)))
                    } else {
                        ContextApi::OpenGl(Some(Version::new(3, 3)))
                    };
                    let attrs = ContextAttributesBuilder::new()
                        .with_sharing(&Borrowed(shared.0))
                        .with_context_api(api)
                        .with_profile(GlProfile::Core)
                        .build(None);
                    let context = display
                        .create_context(&config, &attrs)
                        .map_err(|e| e.to_string())?;
                    let one = NonZeroU32::MIN;
                    let attrs = SurfaceAttributesBuilder::<PbufferSurface>::new().build(one, one);
                    let surface = display
                        .create_pbuffer_surface(&config, &attrs)
                        .map_err(|e| e.to_string())?;
                    Ok(Self {
                        display,
                        context,
                        surface,
                    })
                }
            })
            .ok_or_else(|| "Slint 原生窗口不可用".to_owned())?
    }
    pub fn make_current(self) -> Result<Current, String> {
        let context = self
            .context
            .make_current(&self.surface)
            .map_err(|e| e.to_string())?;
        Ok(Current {
            display: self.display,
            context,
            _surface: self.surface,
        })
    }
}
impl Current {
    pub fn display(&self) -> Display {
        self.display.clone()
    }
}
impl Drop for Current {
    fn drop(&mut self) {
        let _ = self.context.make_not_current_in_place();
    }
}

type ConfigMatch = Box<dyn Fn(&Config) -> bool>;
type Captured = (DisplayApiPreference, (RawContext, bool), ConfigMatch);

#[cfg(target_os = "windows")]
unsafe fn capture(window: raw_window_handle::RawWindowHandle) -> Result<Captured, String> {
    // SAFETY: 系统 DLL 的 ABI 固定；库在配置筛选闭包里持有，直到创建完毕。
    unsafe {
        let gl = libloading::Library::new("opengl32.dll").map_err(|e| e.to_string())?;
        let gdi = libloading::Library::new("gdi32.dll").map_err(|e| e.to_string())?;
        let context = gl
            .get::<unsafe extern "system" fn() -> *const c_void>(b"wglGetCurrentContext\0")
            .map_err(|e| e.to_string())?();
        let dc = gl
            .get::<unsafe extern "system" fn() -> *const c_void>(b"wglGetCurrentDC\0")
            .map_err(|e| e.to_string())?();
        if context.is_null() || dc.is_null() {
            return Err("Slint 没有当前 WGL 上下文".into());
        }
        let format = gdi
            .get::<unsafe extern "system" fn(*const c_void) -> i32>(b"GetPixelFormat\0")
            .map_err(|e| e.to_string())?(dc);
        Ok((
            DisplayApiPreference::Wgl(Some(window)),
            (RawContext::Wgl(context), false),
            Box::new(move |c| c.raw_config() == RawConfig::Wgl(format)),
        ))
    }
}

#[cfg(target_os = "linux")]
unsafe fn capture(_window: raw_window_handle::RawWindowHandle) -> Result<Captured, String> {
    // EGL 覆盖 Wayland 与 EGL/X11；GLX 只能在它确实是当前 API 时使用。
    unsafe {
        if let Ok(egl) = libloading::Library::new("libEGL.so.1") {
            let get = egl
                .get::<unsafe extern "C" fn() -> *const c_void>(b"eglGetCurrentContext\0")
                .map_err(|e| e.to_string())?;
            let ctx = get();
            if !ctx.is_null() {
                let display = egl
                    .get::<unsafe extern "C" fn() -> *const c_void>(b"eglGetCurrentDisplay\0")
                    .map_err(|e| e.to_string())?();
                let query = *egl.get::<unsafe extern "C" fn(*const c_void,*const c_void,i32,*mut i32)->u32>(b"eglQueryContext\0").map_err(|e| e.to_string())?;
                let attr = *egl.get::<unsafe extern "C" fn(*const c_void,*const c_void,i32,*mut i32)->u32>(b"eglGetConfigAttrib\0").map_err(|e| e.to_string())?;
                let mut id = 0;
                let mut api = 0;
                if query(display, ctx, 0x3028, &mut id) == 0
                    || query(display, ctx, 0x3097, &mut api) == 0
                {
                    return Err("查询 EGL 共享配置失败".into());
                }
                return Ok((
                    DisplayApiPreference::Egl,
                    (RawContext::Egl(ctx), api == 0x30A0),
                    Box::new(move |c| {
                        let _keep = &egl;
                        if let RawConfig::Egl(config) = c.raw_config() {
                            let mut value = 0;
                            attr(display, config, 0x3028, &mut value) != 0 && value == id
                        } else {
                            false
                        }
                    }),
                ));
            }
        }
        let glx = libloading::Library::new("libGLX.so.0")
            .or_else(|_| libloading::Library::new("libGL.so.1"))
            .map_err(|e| e.to_string())?;
        let ctx = glx
            .get::<unsafe extern "C" fn() -> *const c_void>(b"glXGetCurrentContext\0")
            .map_err(|e| e.to_string())?();
        let display = glx
            .get::<unsafe extern "C" fn() -> *const c_void>(b"glXGetCurrentDisplay\0")
            .map_err(|e| e.to_string())?();
        if ctx.is_null() || display.is_null() {
            return Err("Slint 没有当前 EGL / GLX 上下文".into());
        }
        let query = *glx
            .get::<unsafe extern "C" fn(*const c_void, *const c_void, i32, *mut i32) -> i32>(
                b"glXQueryContext\0",
            )
            .map_err(|e| e.to_string())?;
        let attr = *glx
            .get::<unsafe extern "C" fn(*const c_void, *const c_void, i32, *mut i32) -> i32>(
                b"glXGetFBConfigAttrib\0",
            )
            .map_err(|e| e.to_string())?;
        let mut id = 0;
        if query(display, ctx, 0x8013, &mut id) != 0 {
            return Err("查询 GLX 共享配置失败".into());
        }
        let register = Box::new(slint::winit_030::winit::platform::x11::register_xlib_error_hook);
        Ok((
            DisplayApiPreference::Glx(register),
            (RawContext::Glx(ctx), false),
            Box::new(move |c| {
                let _keep = &glx;
                if let RawConfig::Glx(config) = c.raw_config() {
                    let mut value = 0;
                    attr(display, config, 0x8013, &mut value) == 0 && value == id
                } else {
                    false
                }
            }),
        ))
    }
}
