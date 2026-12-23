//! 桌面共享纹理输出。池只复用无人持有的块；写端完成后才发布，读端完成后才归还。
//! 不共享 framebuffer / VAO 等上下文私有对象，不把 Slint Image 送进渲染线程。
#![allow(unsafe_code)]
use super::danmaku_gl::Base;
use super::pipeline::Output;
use glow::HasContext;
use std::sync::Arc;

/// 临时诊断开关（KK_X_*=0 关掉某一项），只在试验版里有。
pub(super) fn trial(name: &str) -> bool {
    std::env::var(name).map_or(true, |v| v != "0")
}

pub(super) struct Buffer {
    pub texture: glow::NativeTexture,
    pub size: (u32, u32),
}
/// 写端提交完命令后插的栅栏，读端让自己的 GPU 队列等它（`Importer`）。
///
/// 不在写端 `glFinish`：那要等整条 GPU 队列（主窗口、系统合成器的活都在里面），
/// 平板上一等十几毫秒，下一拍弹幕就迟了。
pub(super) struct Fence(pub glow::Fence);
// SAFETY: GLsync 是共享组里的对象名，不是线程私有内存；GL 允许在共享组的任何
// 上下文里等待、删除它。
unsafe impl Send for Fence {}
// SAFETY: 同上；这里只读这个名字。
unsafe impl Sync for Fence {}

/// 交给主窗口的一帧。
pub(super) struct Frame {
    pub video: Arc<Buffer>,
    /// 拆层出帧时的弹幕与字幕；合成进视频纹理时是 `None`。
    pub overlay: Option<super::danmaku_gl::DrawList>,
    /// 读之前要等的写端命令。没有新的 GPU 工作时沿用上一个（可能还没等过）。
    pub fence: Option<Arc<Fence>>,
}

pub(super) struct Surface {
    gl: glow::Context,
    fbo: glow::NativeFramebuffer,
    pool: Vec<Arc<Buffer>>,
    base: Option<Base>,
    fence: Option<Arc<Fence>>,
    /// 换下来的栅栏：读端可能正要等，没人引用了才删。
    old_fences: Vec<Arc<Fence>>,
    /// 画完就地等 GPU 做完。插帧靠出帧耗时判断机器吃不吃得消，不等就量不到。
    pub finish_in_draw: bool,
    clear: bool,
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
            fence: None,
            old_fences: Vec::new(),
            finish_in_draw: false,
            clear: trial("KK_X_CLEAR"),
        })
    }
    /// 把本线程到此为止的命令提交给 GPU，返回读端要等的栅栏。
    pub fn submit(&mut self) -> Option<Arc<Fence>> {
        // SAFETY: 工作线程自己的上下文 current；栅栏只剩一份引用时才删。
        unsafe {
            if !trial("KK_X_FENCE") {
                self.gl.finish();
                return None;
            }
            match self.gl.fence_sync(glow::SYNC_GPU_COMMANDS_COMPLETE, 0) {
                Ok(fence) => {
                    // 栅栏自己也要送到 GPU，否则别的上下文会一直等下去。
                    self.gl.flush();
                    let old = self.fence.replace(Arc::new(Fence(fence)));
                    self.old_fences.extend(old);
                }
                Err(e) => {
                    eprintln!("[player] 建不了 GL 栅栏，改为等待完成：{e}");
                    self.gl.finish();
                    self.old_fences.extend(self.fence.take());
                }
            }
            self.old_fences.retain(|f| {
                let used = Arc::strong_count(f) > 1;
                if !used {
                    self.gl.delete_sync(f.0);
                }
                used
            });
        }
        self.fence.clone()
    }
    /// 整张都要重画：先清一遍，瓦片式 GPU 就不必把旧内容读回片上缓存。
    unsafe fn discard(&self) {
        if !self.clear {
            return;
        }
        // SAFETY: 调用方绑好了自己的 framebuffer。
        unsafe {
            self.gl.disable(glow::SCISSOR_TEST);
            self.gl.color_mask(true, true, true, true);
            self.gl.clear_color(0.0, 0.0, 0.0, 1.0);
            self.gl.clear(glow::COLOR_BUFFER_BIT);
        }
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
            self.discard();
            paint(self.fbo.0.get() as i32)?;
            if self.finish_in_draw {
                self.gl.finish();
            }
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
            self.discard();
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
            for f in self.old_fences.drain(..).chain(self.fence.take()) {
                self.gl.delete_sync(f.0);
            }
        }
        self.drop_base();
    }
}
