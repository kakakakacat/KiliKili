//! iOS 的视频画面（#449）：mpv 用自己的 GLES 上下文画进 IOSurface，同一块
//! IOSurface 包成 wgpu 纹理交给 Slint，全程不经过 CPU。由 SPIKE-004 实验台
//! （`spikes/slint-ios/src/zerocopy.rs`）收来。
//!
//! 与桌面 / Android 的 `gl.rs` 对外形状相同（`VideoSurface::render` 交回一张
//! `Image`），`player/pipeline.rs` 的出帧流程两边共用。不同之处：
//!
//! - iOS 上 Slint 没有 OpenGL 渲染器（Metal 上的 femtovg-wgpu），渲染回调给的是
//!   `GraphicsAPI::WGPU30`，没有 GL 上下文可借。mpv 0.39 在 iOS 上只有 GLES 的
//!   render API，所以另建一个 EAGLContext 专给 mpv 用（`ios/bridge.m`）。
//! - 三张常驻的零拷贝目标轮换：每帧换一张，`Image` 属性必然变化，Slint 不会
//!   以为画面没变；也不会写进 GPU 可能还在采样的那一张。
//! - 每一帧顺手送进画中画的显示层（SPIKE-004 §3）。
//! - 弹幕显示时（#789）视频先画进一张普通 GL 纹理当底图（[`VideoSurface::draw_base`]），
//!   再由 `danmaku_gl` 把底图连同弹幕合成进上面的目标。底图建在同一个
//!   EAGLContext 上，用 glow 管。

// Metal / CoreVideo 的对象只能经 FFI 拿；调用点全部在 UI（主）线程上。
#![allow(unsafe_code)]

use std::ffi::{CStr, c_int, c_uint, c_void};

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLDevice, MTLTexture, MTLTextureType};
use slint::wgpu_30::wgpu;

use super::danmaku_gl::Base;
use super::mpv::MpvRender;
use super::pipeline::Output;
use crate::ios_host as host;

const TARGETS: usize = 3;

struct Target {
    raw: *mut c_void,
    fbo: c_uint,
    pixbuf: *mut c_void,
    image: slint::Image,
}

pub struct VideoSurface {
    device: wgpu::Device,
    mtl_device: *mut c_void,
    targets: Vec<Target>,
    size: (u32, u32),
    next: usize,
    /// 底图用的 glow 函数表（同一个 EAGLContext），第一次要底图时建。
    gl: Option<glow::Context>,
    base: Option<Base>,
}

/// mpv 的 `get_proc_address`：OpenGLES.framework 已链进来，dlsym 找得到。
pub fn loader(name: &CStr) -> *const c_void {
    // SAFETY: name 是以 NUL 结尾的符号名。
    unsafe { host::kk_ios_gl_proc(name.as_ptr()) }.cast_const()
}

impl VideoSurface {
    /// 在 `RenderingSetup` 里用 Slint 的 wgpu 设备建。不是 Metal 后端时报错。
    pub fn new(device: wgpu::Device) -> Result<Self, String> {
        // SAFETY: 只读取 hal 设备的原始指针；`device` 被 self 持有，指针随之有效。
        let mtl_device = unsafe {
            let hal = device
                .as_hal::<wgpu::hal::api::Metal>()
                .ok_or("Slint 的 wgpu 设备不是 Metal 后端")?;
            let raw: &Retained<ProtocolObject<dyn MTLDevice>> = hal.raw_device();
            Retained::as_ptr(raw) as *mut c_void
        };
        // SAFETY: 只建上下文并设为当前，主线程上调用。
        match unsafe { host::kk_ios_gl_init() } {
            0 => {}
            code => return Err(format!("mpv 的 EAGLContext 建不起来（{code}）")),
        }
        Ok(Self {
            device,
            mtl_device,
            targets: Vec::new(),
            size: (0, 0),
            next: 0,
            gl: None,
            base: None,
        })
    }

    /// 让 mpv 的 GLES 上下文成为当前。建 render context、画、释放都要先调它。
    pub fn make_current(&self) -> bool {
        // SAFETY: 主线程上调用，上下文由 `new` 建好。
        unsafe { host::kk_ios_gl_make_current() == 0 }
    }

    /// 把 mpv 当前帧画进下一张目标，返回包好的 `Image`。
    pub fn render(
        &mut self,
        render: &MpvRender,
        width: u32,
        height: u32,
        _loader: &dyn Fn(&CStr) -> *const c_void,
    ) -> Result<slint::Image, String> {
        // 画进自己的目标、不翻转：第 0 行就是画面顶边（同 `gl.rs`）。
        self.draw(width, height, |fbo| {
            render.render(fbo.unsigned_abs(), width, height, &loader)
        })
    }
}

impl Output for VideoSurface {
    type Frame = slint::Image;

    /// 让 `paint` 往下一张目标的 FBO 里画（mpv 直接画，或插帧 #219 合成），
    /// 返回包好的 `Image`。形状同 `gl.rs` 的 `VideoSurface::draw`。
    fn draw(
        &mut self,
        width: u32,
        height: u32,
        paint: impl FnOnce(i32) -> Result<(), String>,
    ) -> Result<slint::Image, String> {
        if !self.make_current() {
            return Err("mpv 的 EAGLContext 设不成当前".to_owned());
        }
        self.ensure_targets(width, height)?;
        let target = &self.targets[self.next % TARGETS];
        paint(i32::try_from(target.fbo).unwrap_or(0))?;
        // SAFETY: 上下文是当前的。
        unsafe { host::kk_ios_gl_flush() };
        host::pip_enqueue(target.pixbuf);
        let image = target.image.clone();
        self.next = self.next.wrapping_add(1);
        Ok(image)
    }

    /// 让 `paint` 往底图的 FBO 里画（#789）。形状同 `gl.rs`。
    fn draw_base(
        &mut self,
        width: u32,
        height: u32,
        paint: impl FnOnce(i32) -> Result<(), String>,
    ) -> Result<(), String> {
        if !self.make_current() {
            return Err("mpv 的 EAGLContext 设不成当前".to_owned());
        }
        let w = c_int::try_from(width).map_err(|e| e.to_string())?;
        let h = c_int::try_from(height).map_err(|e| e.to_string())?;
        // SAFETY: EAGLContext 是当前的；`loader` 解析的就是它的函数。
        let gl = self.gl.get_or_insert_with(|| unsafe {
            glow::Context::from_loader_function_cstr(|n| loader(n))
        });
        if self.base.as_ref().is_none_or(|b| b.size != (width, height)) {
            // SAFETY: 同上。这个上下文只有 mpv、插帧与弹幕在用，不用存还绑定。
            let fresh = unsafe { Base::new(gl, w, h) }?;
            if let Some(old) = self.base.replace(fresh) {
                // SAFETY: 同上；旧底图由本结构创建。
                unsafe { old.delete(gl) };
            }
        }
        let Some(fbo) = self.base.as_ref().map(|b| b.fbo) else {
            return Err("底图没建起来".to_owned());
        };
        paint(i32::try_from(fbo.0.get()).unwrap_or(0))
    }

    /// 底图的纹理（还没画过时 `None`）。
    fn base_texture(&self) -> Option<glow::NativeTexture> {
        self.base.as_ref().map(|b| b.texture)
    }

    /// 弹幕不显示了：底图用不着，释放（上下文已由调用方设为当前）。
    fn drop_base(&mut self) {
        if let (Some(old), Some(gl)) = (self.base.take(), self.gl.as_ref()) {
            // SAFETY: 见函数文档；底图由本结构创建。
            unsafe { old.delete(gl) };
        }
    }

    /// 在 mpv 的 EAGLContext 上跑 `f`（插帧的 GPU 侧 #219 也建在这个上下文里）。
    /// 与 `gl.rs` 不同，这个上下文只有 mpv 和插帧在用，Slint 画在 Metal 上，
    /// 不用存还 GL 状态。上下文设不成当前时返回 `None`。
    fn guarded<R>(&self, f: impl FnOnce() -> R) -> Option<R> {
        self.make_current().then(f)
    }
}

impl VideoSurface {
    fn ensure_targets(&mut self, width: u32, height: u32) -> Result<(), String> {
        if self.size == (width, height) && self.targets.len() == TARGETS {
            return Ok(());
        }
        self.free_targets();
        let w = c_int::try_from(width).map_err(|e| e.to_string())?;
        let h = c_int::try_from(height).map_err(|e| e.to_string())?;
        for _ in 0..TARGETS {
            let mut fbo: c_uint = 0;
            // SAFETY: EAGLContext 是当前的；目标由 `free_targets` 释放。
            let raw = unsafe { host::kk_ios_target_create(w, h, &raw mut fbo) };
            if raw.is_null() {
                self.free_targets();
                return Err("零拷贝目标建不起来".to_owned());
            }
            // SAFETY: raw 有效；pixbuf 随目标存活。
            let pixbuf = unsafe { host::kk_ios_target_pixbuf(raw) };
            match self.import(pixbuf) {
                Ok(image) => self.targets.push(Target {
                    raw,
                    fbo,
                    pixbuf,
                    image,
                }),
                Err(e) => {
                    // SAFETY: 刚建的目标，还没交给任何人。
                    unsafe { host::kk_ios_target_free(raw) };
                    self.free_targets();
                    return Err(e);
                }
            }
        }
        self.size = (width, height);
        Ok(())
    }

    fn free_targets(&mut self) {
        for t in self.targets.drain(..) {
            // SAFETY: 调用方保证上下文是当前的。`Image` 里的 wgpu 纹理自己
            // retain 着 CVPixelBuffer，Slint 还在画的那一帧不受影响。
            unsafe { host::kk_ios_target_free(t.raw) };
        }
        self.size = (0, 0);
    }

    /// 把一张 BGRA 的 CVPixelBuffer 包成 Slint 能画的 Image，不拷贝像素。
    fn import(&self, pixbuf: *mut c_void) -> Result<slint::Image, String> {
        let mut keep = std::ptr::null_mut();
        // SAFETY: pixbuf 是有效的 CVPixelBufferRef；返回值是 +1 的 id<MTLTexture>。
        let raw = unsafe { host::kk_ios_mtl_texture(pixbuf, self.mtl_device, &raw mut keep) };
        // SAFETY: 同上，所有权转给 Retained。
        let raw: Retained<ProtocolObject<dyn MTLTexture>> =
            unsafe { Retained::from_raw(raw.cast()) }
                .ok_or("IOSurface 上的 MTLTexture 建不出来")?;
        let (width, height) = (
            u32::try_from(raw.width()).map_err(|e| e.to_string())?,
            u32::try_from(raw.height()).map_err(|e| e.to_string())?,
        );
        // CVPixelBuffer 必须活到 GPU 不再用这张纹理为止：交给 wgpu 的 drop
        // 回调，wgpu-core 会等提交完成才真正销毁。
        let keep = keep as usize;
        let on_drop: wgpu::hal::DropCallback = Box::new(move || {
            // SAFETY: keep 是 `kk_ios_mtl_texture` 交出来的 +1 引用，只释放这一次。
            unsafe { host::kk_ios_cf_release(keep as *mut c_void) }
        });
        // raw 是 IOSurface 上的 RGBA8Unorm + B↔R swizzle 视图（见 bridge.m
        // `kk_ios_mtl_texture`），格式与这里声明的一致。
        // SAFETY: raw 是 2D、单层、单 mip 的纹理，尺寸与 copy_size 一致。
        let hal_texture = unsafe {
            wgpu::hal::metal::Device::texture_from_raw(
                raw,
                wgpu::TextureFormat::Rgba8Unorm,
                MTLTextureType::Type2D,
                1,
                1,
                wgpu::hal::CopyExtent {
                    width,
                    height,
                    depth: 1,
                },
                Some(on_drop),
            )
        };
        let desc = wgpu::TextureDescriptor {
            label: Some("mpv-iosurface"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            // RENDER_ATTACHMENT 只为过 Slint 的检查；我们只采样它。
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        };
        // SAFETY: hal_texture 来自同一个 Metal 设备，desc 与它的真实属性一致。
        let texture = unsafe {
            self.device
                .create_texture_from_hal::<wgpu::hal::api::Metal>(
                    hal_texture,
                    &desc,
                    wgpu::TextureUses::RESOURCE,
                )
        };
        slint::Image::try_from(texture).map_err(|e| format!("Image::try_from：{e:?}"))
    }
}

impl Drop for VideoSurface {
    fn drop(&mut self) {
        if self.make_current() {
            self.free_targets();
            self.drop_base();
        }
    }
}
