//! 桌面共享纹理输出。池只复用无人持有的块；写端完成后才发布，读端完成后才归还。
//! 不共享 framebuffer / VAO 等上下文私有对象，不把 Slint Image 送进渲染线程。
#![allow(unsafe_code)]
use super::danmaku_gl::Base;
use super::pipeline::Output;
use glow::HasContext;
use std::sync::Arc;

pub(super) struct Buffer {
    pub texture: glow::NativeTexture,
    pub size: (u32, u32),
}
pub(super) struct Surface {
    gl: glow::Context,
    fbo: glow::NativeFramebuffer,
    pool: Vec<Arc<Buffer>>,
    base: Option<Base>,
}
impl Surface {
    pub fn new(gl: glow::Context) -> Result<Self, String> {
        // SAFETY: 工作线程自己的上下文 current。
        let fbo = unsafe { gl.create_framebuffer()? };
        Ok(Self {
            gl,
            fbo,
            pool: Vec::new(),
            base: None,
        })
    }
    fn acquire(&mut self, size: (u32, u32)) -> Result<Arc<Buffer>, String> {
        // SAFETY: 只在所属 GL 线程调用；读端持有 Arc 到 GPU 完成之后。
        unsafe {
            self.pool.retain(|b| {
                if b.size != size && Arc::strong_count(b) == 1 {
                    self.gl.delete_texture(b.texture);
                    false
                } else {
                    true
                }
            });
            if let Some(b) = self
                .pool
                .iter()
                .find(|b| b.size == size && Arc::strong_count(b) == 1)
            {
                return Ok(Arc::clone(b));
            }
            if self.pool.len() >= 8 {
                return Err("共享纹理池暂时占满".into());
            }
            let texture = self.gl.create_texture()?;
            self.gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            self.gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                size.0 as i32,
                size.1 as i32,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
            for (key, value) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
            ] {
                self.gl
                    .tex_parameter_i32(glow::TEXTURE_2D, key, value as i32);
            }
            let buffer = Arc::new(Buffer { texture, size });
            self.pool.push(Arc::clone(&buffer));
            Ok(buffer)
        }
    }
}
impl Output for Surface {
    type Frame = Arc<Buffer>;
    fn draw(
        &mut self,
        width: u32,
        height: u32,
        paint: impl FnOnce(i32) -> Result<(), String>,
    ) -> Result<Self::Frame, String> {
        let frame = self.acquire((width, height))?;
        // SAFETY: 所有对象属于本上下文，共享纹理尚未发布。
        unsafe {
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.fbo));
            self.gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(frame.texture),
                0,
            );
            if self.gl.check_framebuffer_status(glow::FRAMEBUFFER) != glow::FRAMEBUFFER_COMPLETE {
                return Err("共享纹理 framebuffer 不完整".into());
            }
            paint(self.fbo.0.get() as i32)?;
            // 两个上下文没有隐含执行顺序；先选择明确完成的同步，后续性能轮次再测 fence。
            self.gl.finish();
        }
        Ok(frame)
    }
    fn draw_base(
        &mut self,
        width: u32,
        height: u32,
        paint: impl FnOnce(i32) -> Result<(), String>,
    ) -> Result<(), String> {
        // SAFETY: 本线程独占上下文；底图不会交给读端。
        unsafe {
            if self.base.as_ref().is_none_or(|b| b.size != (width, height)) {
                let fresh = Base::new(&self.gl, width as i32, height as i32)?;
                if let Some(old) = self.base.replace(fresh) {
                    old.delete(&self.gl);
                }
            }
            let fbo = self.base.as_ref().ok_or("底图创建失败")?.fbo;
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            paint(fbo.0.get() as i32)
        }
    }
    fn base_texture(&self) -> Option<glow::NativeTexture> {
        self.base.as_ref().map(|b| b.texture)
    }
    fn drop_base(&mut self) {
        if let Some(base) = self.base.take() {
            // SAFETY: 本线程自己的上下文 current，底图未交给 UI。
            unsafe {
                base.delete(&self.gl);
            }
        }
    }
    fn guarded<R>(&self, f: impl FnOnce() -> R) -> Option<R> {
        Some(f())
    }
}
impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: Reset / 退出握手先让 UI 完成读取，且本线程上下文仍 current。
        unsafe {
            self.gl.finish();
            self.gl.delete_framebuffer(self.fbo);
            for b in &self.pool {
                self.gl.delete_texture(b.texture);
            }
        }
        self.drop_base();
    }
}
