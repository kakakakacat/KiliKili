//! Apple 渲染线程的输出：mpv / 插帧 / 弹幕画进 IOSurface（#784）。
//! 帧一旦交出去便不再写，由 CVPixelBufferPool 等所有显示端放手后再复用。
#![allow(unsafe_code)]
use super::{apple_native as native, danmaku_gl::Base, pipeline::Output};
use glow::HasContext;
use std::ffi::{CStr, c_void};
use std::sync::Arc;

/// 只含可跨线程引用的 CVPixelBuffer；GL 的 FBO 和纹理不出渲染线程。
pub(super) struct Buffer(pub usize);
impl Drop for Buffer {
    fn drop(&mut self) {
        // SAFETY: target_create 产生的 +1 引用由 draw 转交，只释放一次。
        unsafe { native::kk_apple_cf_release(self.0 as *mut c_void) };
    }
}
pub(super) fn loader(name: &CStr) -> *const c_void {
    // SAFETY: 系统 OpenGL / OpenGLES 已链接，符号名以 NUL 结尾。
    unsafe { native::kk_apple_gl_proc(name.as_ptr()).cast_const() }
}
pub(super) struct VideoSurface {
    gl: glow::Context,
    base: Option<Base>,
}
impl VideoSurface {
    pub(super) fn new() -> Result<Self, String> {
        // SAFETY: 只在唯一的渲染线程初始化并使用上下文。
        if unsafe { native::kk_apple_gl_init() } != 0 {
            return Err("Apple 播放 GL 上下文建不起来".into());
        }
        // SAFETY: 上面的上下文 current。
        Ok(Self {
            gl: unsafe { glow::Context::from_loader_function_cstr(loader) },
            base: None,
        })
    }
}
impl Output for VideoSurface {
    type Frame = Arc<Buffer>;
    fn draw(
        &mut self,
        width: u32,
        height: u32,
        paint: impl FnOnce(i32) -> Result<(), String>,
    ) -> Result<Self::Frame, String> {
        let w = i32::try_from(width).map_err(|e| e.to_string())?;
        let h = i32::try_from(height).map_err(|e| e.to_string())?;
        let mut fbo = 0;
        // SAFETY: 渲染线程的 GL 上下文 current，出参在调用期间有效。
        let target = unsafe { native::kk_apple_target_create(w, h, &raw mut fbo) };
        if target.is_null() {
            return Err("IOSurface 池暂无可用的输出缓冲".into());
        }
        super::render_thread::diagnostic_stage(8);
        let drawn = paint(i32::try_from(fbo).unwrap_or(0));
        // 两种 API 跨线程交接前明确等 GL 写完。不能用固定三帧距离代替同步；
        // 后续若改为 GPU fence，须同时验证 Metal 与显示层两种读端。
        // SAFETY: 上下文 current，target 有效；保留 pixbuf 后释放 GL 侧对象。
        let frame = unsafe {
            super::render_thread::diagnostic_stage(9);
            self.gl.finish();
            super::render_thread::diagnostic_stage(10);
            let pb = native::kk_apple_target_pixbuf(target);
            unsafe extern "C" {
                fn CFRetain(p: *const c_void) -> *const c_void;
            }
            CFRetain(pb);
            native::kk_apple_target_free(target);
            Arc::new(Buffer(pb as usize))
        };
        drawn.map(|()| frame)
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
            // SAFETY: 当前上下文独占；旧底图也由这里分配。
            let fresh = unsafe { Base::new(&self.gl, w, h) }?;
            if let Some(old) = self.base.replace(fresh) {
                unsafe { old.delete(&self.gl) };
            }
        }
        let base = self.base.as_ref().ok_or("弹幕底图没建好")?;
        paint(i32::try_from(base.fbo.0.get()).unwrap_or(0))
    }
    fn base_texture(&self) -> Option<glow::NativeTexture> {
        self.base.as_ref().map(|b| b.texture)
    }
    fn drop_base(&mut self) {
        if let Some(base) = self.base.take() {
            // SAFETY: 当前上下文独占，base 由本结构分配。
            unsafe { base.delete(&self.gl) };
        }
    }
    fn guarded<R>(&self, f: impl FnOnce() -> R) -> Option<R> {
        // SAFETY: 只在渲染线程调用，不与 UI 共用上下文。
        (unsafe { native::kk_apple_gl_make_current() } == 0).then(f)
    }
}
impl Drop for VideoSurface {
    fn drop(&mut self) {
        self.drop_base();
    }
}
