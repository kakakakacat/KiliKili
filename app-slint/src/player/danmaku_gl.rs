//! 弹幕的 GL 侧（#789，ADR-017 决策二）：在视频帧（含插帧合成结果）之后、
//! 同一张纹理里贴弹幕小图。
//!
//! 出帧流水线在弹幕显示时改成两步（`player/pipeline.rs`）：
//!
//! 1. 视频（mpv 直出或插帧合成）画进 `VideoSurface` 的**底图**纹理，只在有新帧
//!    时画——Anime4K 之类的着色器链不会因为弹幕在动而多跑；
//! 2. 每个要出图的 vsync：底图整张拷进交给 Slint 的那张纹理，再按这一刻的
//!    时钟贴弹幕（[`DanmakuGl::compose`]）。弹幕不参与插帧。
//!
//! 光栅化在工作线程（`danmaku_overlay::raster`），这里只上传纹理、贴四边形、
//! 管缓存（`danmaku_overlay::SpriteCache`）。位置与可见性是纯函数
//! （`danmaku_overlay::place`），有单测。
//!
//! GL 写法与插帧（`player_interp::gpu`）相同：同一份 GLSL 加 `#version` 头跑
//! GL 3.3 core / GLES 3.0，顶点由 `gl_VertexID` 算，不建顶点缓冲。

// GL 调用只能经 unsafe；调用点在渲染回调（或 iOS 上 mpv 的 EAGLContext）里，
// 上下文是 current 的。
#![allow(unsafe_code)]

use std::ffi::{CStr, c_void};
use std::sync::Arc;

use glow::HasContext;

use crate::danmaku_overlay::raster::Worker;
use crate::danmaku_overlay::{self as overlay, Scene, SpriteCache, SpriteKey, SpriteSize};

/// 弹幕小图纹理总共最多占多少字节。一屏满弹幕（几百条、2–3 倍缩放）十几 MB，
/// 留出同内容马上又来的余量。
const BUDGET_BYTES: usize = 48 << 20;
/// 连续多少帧没画到就删（60 Hz 下约 5 秒）。
const IDLE_FRAMES: u64 = 300;

const VERTEX: &str = r"
uniform vec4 rect;
out vec2 uv;
void main() {
    // 四个顶点的三角带：(0,0) (1,0) (0,1) (1,1)。
    vec2 p = vec2(float(gl_VertexID & 1), float(gl_VertexID >> 1));
    uv = p;
    gl_Position = vec4(mix(rect.xy, rect.zw, p), 0.0, 1.0);
}
";

const FRAGMENT: &str = r"
uniform sampler2D tex;
in vec2 uv;
out vec4 o;
void main() {
    o = texture(tex, uv);
}
";

struct Gpu {
    gl: glow::Context,
    program: glow::Program,
    vao: glow::VertexArray,
    rect: Option<glow::UniformLocation>,
    tex: Option<glow::UniformLocation>,
}

/// 这一帧要贴的一张小图。
struct Quad {
    texture: glow::Texture,
    rect: overlay::Rect,
}

pub(super) struct DanmakuGl {
    gpu: Option<Gpu>,
    /// 这个上下文上建过、失败了：不再重试，弹幕不画（视频照常）。
    failed: bool,
    cache: SpriteCache<SpriteKey, glow::Texture>,
    worker: Worker<SpriteKey>,
    frame: u64,
    /// 上一次合成贴了几张；从有到无时还要再合成一次，把残留擦掉。
    drawn: usize,
    /// 上一次合成时场景的版本号。
    revision: Option<u64>,
    /// 上一次合成时弹幕在动：要连续重画（`AfterRendering` 里看它）。
    animating: bool,
    /// 上一次合成的时刻（60 Hz 封顶用，见 `player::schedule_danmaku_redraw`）。
    composed_at: std::time::Instant,
}

impl DanmakuGl {
    /// `wake`：工作线程画好一批后调用（在工作线程上），让 UI 重画一帧。
    /// `collection`：UI 线程上取的 Slint 字体集合（见 `raster::Worker::new`）。
    pub(super) fn new(
        wake: Arc<dyn Fn() + Send + Sync>,
        collection: slint::fontique_012::fontique::Collection,
    ) -> Self {
        Self {
            gpu: None,
            failed: false,
            cache: SpriteCache::new(BUDGET_BYTES, IDLE_FRAMES),
            worker: Worker::new(wake, collection),
            frame: 0,
            drawn: 0,
            revision: None,
            animating: false,
            composed_at: std::time::Instant::now(),
        }
    }

    /// 当前上下文上建 GPU 侧（建过就不再建）。调用方保证上下文 current，且包在
    /// `VideoSurface::guarded` 里。建不起来返回 `false`。
    pub(super) fn ensure_gl(&mut self, loader: &dyn Fn(&CStr) -> *const c_void) -> bool {
        if self.gpu.is_some() {
            return true;
        }
        if self.failed {
            return false;
        }
        // SAFETY: 见函数文档。
        match unsafe { Gpu::new(loader) } {
            Ok(gpu) => {
                self.gpu = Some(gpu);
                true
            }
            Err(e) => {
                eprintln!("[danmaku] GL 侧建不起来，弹幕不显示：{e}");
                self.failed = true;
                false
            }
        }
    }

    /// 上下文要销毁了（仍是 current 的）：纹理与程序一起删，新上下文上重建。
    pub(super) fn detach_gl(&mut self) {
        let textures = self.cache.drain();
        if let Some(gpu) = self.gpu.take() {
            // SAFETY: 对象都是在这个上下文上建的。
            unsafe {
                for t in textures {
                    gpu.gl.delete_texture(t);
                }
                gpu.gl.delete_program(gpu.program);
                gpu.gl.delete_vertex_array(gpu.vao);
            }
        }
        self.failed = false;
        self.reset();
    }

    /// 弹幕不显示了（关了、画中画藏弹幕、离开播放）：纹理留在缓存里没意义，
    /// 删掉。上下文 current。
    pub(super) fn release(&mut self) {
        let textures = self.cache.drain();
        if let Some(gpu) = &self.gpu {
            // SAFETY: 纹理都是在这个上下文上建的。
            unsafe {
                for t in textures {
                    gpu.gl.delete_texture(t);
                }
            }
        }
        self.reset();
    }

    fn reset(&mut self) {
        self.drawn = 0;
        self.revision = None;
        self.animating = false;
    }

    /// 每帧开头：这一帧若没走到合成（提前返回），就不再要求连续重画。
    pub(super) fn begin_frame(&mut self) {
        self.animating = false;
    }

    /// 这一帧合成时弹幕在动：还要接着重画。
    pub(super) fn animating(&self) -> bool {
        self.animating
    }

    /// 离上一次合成过了多久。
    #[cfg(not(any(target_os = "ios", target_os = "macos")))]
    pub(super) fn since_compose(&self) -> std::time::Duration {
        self.composed_at.elapsed()
    }

    /// 视频没有新帧时，这一帧还要不要重新合成。
    pub(super) fn needs_compose(&self, scene: &Scene) -> bool {
        self.revision != Some(scene.revision)
            || overlay::animating(scene)
            || self.worker.has_ready()
            || (self.drawn > 0 && !scene.items.iter().any(|i| overlay::alive(i, scene.now_ms)))
    }

    /// 底图 `base` 拷进 `fbo`（`size` 像素），再贴这一刻的弹幕。`scale`：逻辑 →
    /// 物理像素；`offset_y`：叠加层顶边在纹理里的位置（逻辑像素，见
    /// `danmaku_overlay::place`）。
    pub(super) fn compose(
        &mut self,
        fbo: i32,
        size: (u32, u32),
        base: glow::Texture,
        scene: &Scene,
        scale: f32,
        offset_y: f32,
    ) -> Result<(), String> {
        let Some(gpu) = self.gpu.as_ref() else {
            return Err("弹幕的 GL 侧还没建".to_owned());
        };
        self.frame += 1;
        self.composed_at = std::time::Instant::now();
        let frame = self.frame;
        for (key, bitmap) in self.worker.take_ready() {
            // SAFETY: 上下文 current（调用方保证）。
            match unsafe { gpu.upload(&bitmap.pixels, bitmap.size) } {
                Ok(texture) => {
                    if let Some(old) = self.cache.insert(key, texture, bitmap.size, frame) {
                        // SAFETY: 同上。
                        unsafe { gpu.gl.delete_texture(old) };
                    }
                }
                Err(e) => eprintln!("[danmaku] 上传弹幕纹理失败：{e}"),
            }
        }
        let mut quads = Vec::new();
        for item in scene.items.iter() {
            if !overlay::alive(item, scene.now_ms) {
                continue;
            }
            let key = SpriteKey::new(item, scene.style, scale);
            match self.cache.get(&key, frame) {
                Some((&texture, sprite)) => {
                    if let Some(rect) =
                        overlay::place(item, scene.now_ms, sprite, scale, offset_y, size)
                    {
                        quads.push(Quad { texture, rect });
                    }
                }
                None => self.worker.request(&key),
            }
        }
        // SAFETY: 上下文 current，`fbo` 与 `base` 由 `VideoSurface` 建、尺寸一致。
        let result = unsafe { gpu.draw(fbo, size, base, &quads) };
        for t in self.cache.evict(frame) {
            // SAFETY: 同上。
            unsafe { gpu.gl.delete_texture(t) };
        }
        self.drawn = quads.len();
        self.revision = Some(scene.revision);
        self.animating = overlay::animating(scene);
        result
    }
}

impl Gpu {
    /// # Safety
    /// GL 上下文 current，`loader` 解析的是它的函数。
    unsafe fn new(loader: &dyn Fn(&CStr) -> *const c_void) -> Result<Self, String> {
        // SAFETY: 见函数文档。
        unsafe {
            let gl = glow::Context::from_loader_function_cstr(|name| loader(name));
            let header = player_interp::shaders::header(gl.version().is_embedded);
            let program = gl.create_program()?;
            let mut shaders = Vec::new();
            for (kind, source) in [
                (glow::VERTEX_SHADER, VERTEX),
                (glow::FRAGMENT_SHADER, FRAGMENT),
            ] {
                let shader = gl.create_shader(kind)?;
                gl.shader_source(shader, &format!("{header}{source}"));
                gl.compile_shader(shader);
                if !gl.get_shader_compile_status(shader) {
                    let log = gl.get_shader_info_log(shader);
                    gl.delete_shader(shader);
                    gl.delete_program(program);
                    return Err(format!("弹幕着色器编译失败：{log}"));
                }
                gl.attach_shader(program, shader);
                shaders.push(shader);
            }
            gl.link_program(program);
            for shader in shaders {
                gl.detach_shader(program, shader);
                gl.delete_shader(shader);
            }
            if !gl.get_program_link_status(program) {
                let log = gl.get_program_info_log(program);
                gl.delete_program(program);
                return Err(format!("弹幕着色器链接失败：{log}"));
            }
            let vao = gl.create_vertex_array()?;
            Ok(Self {
                rect: gl.get_uniform_location(program, "rect"),
                tex: gl.get_uniform_location(program, "tex"),
                gl,
                program,
                vao,
            })
        }
    }

    /// 一张小图建成纹理（预乘 RGBA，最近邻）。
    ///
    /// # Safety
    /// 上下文 current。
    unsafe fn upload(&self, pixels: &[u8], size: SpriteSize) -> Result<glow::Texture, String> {
        let gl = &self.gl;
        let w = i32::try_from(size.width).map_err(|e| e.to_string())?;
        let h = i32::try_from(size.height).map_err(|e| e.to_string())?;
        // SAFETY: 见函数文档；`pixels` 恰好 w×h×4 字节（`raster::Bitmap`）。
        unsafe {
            let saved = UnpackState::save(gl);
            let texture = gl.create_texture()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            for (k, v) in [
                (glow::TEXTURE_MIN_FILTER, glow::NEAREST),
                (glow::TEXTURE_MAG_FILTER, glow::NEAREST),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
            }
            gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, None);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                w,
                h,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(pixels)),
            );
            saved.restore(gl);
            Ok(texture)
        }
    }

    /// # Safety
    /// 上下文 current；`fbo` 完整、尺寸为 `size`。
    unsafe fn draw(
        &self,
        fbo: i32,
        size: (u32, u32),
        base: glow::Texture,
        quads: &[Quad],
    ) -> Result<(), String> {
        let gl = &self.gl;
        let w = i32::try_from(size.0).map_err(|e| e.to_string())?;
        let h = i32::try_from(size.1).map_err(|e| e.to_string())?;
        let fbo = u32::try_from(fbo)
            .ok()
            .and_then(std::num::NonZeroU32::new)
            .map(glow::NativeFramebuffer);
        // SAFETY: 见函数文档。framebuffer、视口、当前纹理单元上的纹理绑定由
        // `VideoSurface::draw` 存还（Android 上连 Skia 缓存的整组状态）；这里另外
        // 存还自己改的程序、VAO、混合等，桌面 femtovg 不必替我们收拾。
        unsafe {
            let saved = DrawState::save(gl);
            gl.bind_framebuffer(glow::FRAMEBUFFER, fbo);
            gl.viewport(0, 0, w, h);
            for cap in [
                glow::SCISSOR_TEST,
                glow::DEPTH_TEST,
                glow::STENCIL_TEST,
                glow::CULL_FACE,
            ] {
                gl.disable(cap);
            }
            gl.color_mask(true, true, true, true);
            gl.use_program(Some(self.program));
            gl.bind_vertex_array(Some(self.vao));
            gl.active_texture(glow::TEXTURE0);
            // mpv 会给纹理单元绑 sampler 对象，它优先于纹理自己的过滤参数。
            gl.bind_sampler(0, None);
            gl.uniform_1_i32(self.tex.as_ref(), 0);

            // 底图整张铺满，不混合。
            gl.disable(glow::BLEND);
            gl.bind_texture(glow::TEXTURE_2D, Some(base));
            gl.uniform_4_f32(self.rect.as_ref(), -1.0, -1.0, 1.0, 1.0);
            gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);

            if !quads.is_empty() {
                // 小图是预乘 alpha。
                gl.enable(glow::BLEND);
                gl.blend_equation(glow::FUNC_ADD);
                gl.blend_func_separate(
                    glow::ONE,
                    glow::ONE_MINUS_SRC_ALPHA,
                    glow::ONE,
                    glow::ONE_MINUS_SRC_ALPHA,
                );
                let (fw, fh) = (size.0 as f32, size.1 as f32);
                for q in quads {
                    // 纹理第 0 行是画面顶边（`gl.rs`），所以 y 向下就是 NDC 从 −1 往上。
                    let x0 = q.rect.x as f32 / fw * 2.0 - 1.0;
                    let y0 = q.rect.y as f32 / fh * 2.0 - 1.0;
                    let x1 = (q.rect.x as f32 + q.rect.width as f32) / fw * 2.0 - 1.0;
                    let y1 = (q.rect.y as f32 + q.rect.height as f32) / fh * 2.0 - 1.0;
                    gl.bind_texture(glow::TEXTURE_2D, Some(q.texture));
                    gl.uniform_4_f32(self.rect.as_ref(), x0, y0, x1, y1);
                    gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
                }
            }
            saved.restore(gl);
        }
        Ok(())
    }
}

/// 底图（`VideoSurface::draw_base`）：纹理、挂着它的 framebuffer、尺寸。
/// 桌面 / Android（`gl.rs`）与 iOS（`gl_apple.rs`）共用。
pub(super) struct Base {
    pub(super) texture: glow::NativeTexture,
    pub(super) fbo: glow::NativeFramebuffer,
    pub(super) size: (u32, u32),
}

impl Base {
    /// # Safety
    /// 上下文 current；调用方存还绑定。
    pub(super) unsafe fn new(gl: &glow::Context, w: i32, h: i32) -> Result<Self, String> {
        // SAFETY: 见函数文档。
        unsafe {
            let texture = gl.create_texture()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                w,
                h,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
            // 底图按原尺寸拷进输出纹理，最近邻即可。
            for (k, v) in [
                (glow::TEXTURE_MIN_FILTER, glow::NEAREST),
                (glow::TEXTURE_MAG_FILTER, glow::NEAREST),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
            }
            let fbo = gl.create_framebuffer()?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(texture),
                0,
            );
            let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            let base = Self {
                texture,
                fbo,
                size: (w.unsigned_abs(), h.unsigned_abs()),
            };
            if status != glow::FRAMEBUFFER_COMPLETE {
                base.delete(gl);
                return Err(format!("底图的 framebuffer 不完整：0x{status:x}"));
            }
            Ok(base)
        }
    }

    /// # Safety
    /// 上下文 current。
    pub(super) unsafe fn delete(self, gl: &glow::Context) {
        // SAFETY: 见函数文档。
        unsafe {
            gl.delete_framebuffer(self.fbo);
            gl.delete_texture(self.texture);
        }
    }
}

/// 上传纹理前后存还的像素解包状态（Android 的 Skia 也缓存它们）。
struct UnpackState {
    buffer: i32,
    alignment: i32,
    row_length: i32,
    texture: i32,
}

impl UnpackState {
    unsafe fn save(gl: &glow::Context) -> Self {
        // SAFETY: 调用方保证上下文 current。
        unsafe {
            Self {
                buffer: gl.get_parameter_i32(glow::PIXEL_UNPACK_BUFFER_BINDING),
                alignment: gl.get_parameter_i32(glow::UNPACK_ALIGNMENT),
                row_length: gl.get_parameter_i32(glow::UNPACK_ROW_LENGTH),
                texture: gl.get_parameter_i32(glow::TEXTURE_BINDING_2D),
            }
        }
    }

    unsafe fn restore(&self, gl: &glow::Context) {
        // SAFETY: 同上；名字是刚从同一上下文读的。
        unsafe {
            gl.bind_buffer(
                glow::PIXEL_UNPACK_BUFFER,
                id(self.buffer).map(glow::NativeBuffer),
            );
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, self.alignment);
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, self.row_length);
            gl.bind_texture(glow::TEXTURE_2D, id(self.texture).map(glow::NativeTexture));
        }
    }
}

/// 贴图前后存还的状态（只限这里改的）。
struct DrawState {
    program: i32,
    vao: i32,
    active_texture: i32,
    sampler: i32,
    /// 0 号纹理单元上的纹理（`VideoSurface::draw` 只存还当前单元的）。
    texture0: i32,
    blend: bool,
    blend_func: [i32; 4],
    blend_equation: [i32; 2],
}

impl DrawState {
    unsafe fn save(gl: &glow::Context) -> Self {
        // SAFETY: 调用方保证上下文 current。
        unsafe {
            let active_texture = gl.get_parameter_i32(glow::ACTIVE_TEXTURE);
            gl.active_texture(glow::TEXTURE0);
            let sampler = gl.get_parameter_i32(glow::SAMPLER_BINDING);
            let texture0 = gl.get_parameter_i32(glow::TEXTURE_BINDING_2D);
            gl.active_texture(active_texture.unsigned_abs());
            Self {
                program: gl.get_parameter_i32(glow::CURRENT_PROGRAM),
                vao: gl.get_parameter_i32(glow::VERTEX_ARRAY_BINDING),
                active_texture,
                sampler,
                texture0,
                blend: gl.is_enabled(glow::BLEND),
                blend_func: [
                    gl.get_parameter_i32(glow::BLEND_SRC_RGB),
                    gl.get_parameter_i32(glow::BLEND_DST_RGB),
                    gl.get_parameter_i32(glow::BLEND_SRC_ALPHA),
                    gl.get_parameter_i32(glow::BLEND_DST_ALPHA),
                ],
                blend_equation: [
                    gl.get_parameter_i32(glow::BLEND_EQUATION_RGB),
                    gl.get_parameter_i32(glow::BLEND_EQUATION_ALPHA),
                ],
            }
        }
    }

    unsafe fn restore(&self, gl: &glow::Context) {
        // SAFETY: 同上；名字是刚从同一上下文读的。
        unsafe {
            gl.use_program(id(self.program).map(glow::NativeProgram));
            gl.bind_vertex_array(id(self.vao).map(glow::NativeVertexArray));
            gl.bind_sampler(0, id(self.sampler).map(glow::NativeSampler));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, id(self.texture0).map(glow::NativeTexture));
            gl.active_texture(self.active_texture.unsigned_abs());
            if self.blend {
                gl.enable(glow::BLEND);
            } else {
                gl.disable(glow::BLEND);
            }
            let [src_rgb, dst_rgb, src_a, dst_a] = self.blend_func.map(i32::unsigned_abs);
            gl.blend_func_separate(src_rgb, dst_rgb, src_a, dst_a);
            let [eq_rgb, eq_a] = self.blend_equation.map(i32::unsigned_abs);
            gl.blend_equation_separate(eq_rgb, eq_a);
        }
    }
}

fn id(v: i32) -> Option<std::num::NonZeroU32> {
    u32::try_from(v).ok().and_then(std::num::NonZeroU32::new)
}
