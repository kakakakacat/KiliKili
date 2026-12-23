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

use super::pipeline::Overlay;
use crate::danmaku_overlay::raster::Worker;
use crate::danmaku_overlay::{self as overlay, SpriteCache, SpriteKey, SpriteSize};
use crate::subtitle_overlay::{self as subtitle, Shown, SubtitleFeed, SubtitleKey};

/// 弹幕小图纹理总共最多占多少字节。一屏满弹幕（几百条、2–3 倍缩放）十几 MB，
/// 留出同内容马上又来的余量。
const BUDGET_BYTES: usize = 48 << 20;
/// 连续多少帧没画到就删（60 Hz 下约 5 秒）。
const IDLE_FRAMES: u64 = 300;
/// 字幕小图：同时只显示一句，留几句给来回 seek（#889）。
const SUBTITLE_BUDGET_BYTES: usize = 16 << 20;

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
uniform sampler2D portrait_mask;
uniform int mask_enabled;
uniform vec4 mask_rect;
in vec2 uv;
out vec4 o;
void main() {
    o = texture(tex, uv);
    if (mask_enabled != 0) {
        vec2 m = (gl_FragCoord.xy - mask_rect.xy) / mask_rect.zw;
        if (all(greaterThanEqual(m, vec2(0.0))) && all(lessThanEqual(m, vec2(1.0)))) {
            o *= texture(portrait_mask, m).a;
        }
    }
}
";

/// 小图纹理。拆层出帧时（[`DrawList`]）主窗口在另一个上下文里还在读它，所以按
/// 引用计数：缓存淘汰只是放进 `DanmakuGl::graveyard`，没人用了才真删。GL 允许别的
/// 上下文删掉正在用的纹理名，删早了主窗口再绑定就是空的，弹幕会整条消失。
type Sprite = Arc<glow::Texture>;

struct Gpu {
    gl: glow::Context,
    program: glow::Program,
    vao: glow::VertexArray,
    rect: Option<glow::UniformLocation>,
    tex: Option<glow::UniformLocation>,
    portrait_mask: Option<glow::UniformLocation>,
    mask_enabled: Option<glow::UniformLocation>,
    mask_rect: Option<glow::UniformLocation>,
}

/// 这一帧要贴的一张小图。
struct Quad {
    texture: Sprite,
    rect: overlay::Rect,
}

/// 一帧叠加层的备料：贴哪些小图、贴在哪（坐标相对 `size` 那么大的视频纹理）。
/// 可以在本线程贴进输出纹理（[`DanmakuGl::compose`]），也可以交给主窗口直接贴
/// 进窗口（[`WindowPainter`]，省掉一次整屏拷贝）。
pub(super) struct DrawList {
    size: (u32, u32),
    quads: Vec<Quad>,
    /// `quads` 里前几张是弹幕（要过人像遮罩），其余是字幕。
    danmaku: usize,
    mask: Option<(Sprite, (u32, u32))>,
}

/// 画到哪里。`viewport` 与 `scissor` 都是 GL 坐标（原点在左下）。
struct Target {
    fbo: Option<glow::Framebuffer>,
    viewport: [i32; 4],
    scissor: Option<[i32; 4]>,
    /// 视频纹理第 0 行是画面顶边。画进同样约定的纹理不翻，画进窗口要上下翻。
    flip: bool,
}

pub(super) struct DanmakuGl {
    gpu: Option<Gpu>,
    mask_texture: Option<(Arc<overlay::mask::Bitmap>, Sprite)>,
    /// 已经不用、但主窗口可能还在读的纹理（见 [`Sprite`]）。
    graveyard: Vec<Sprite>,
    /// 这个上下文上建过、失败了：不再重试，弹幕不画（视频照常）。
    failed: bool,
    cache: SpriteCache<SpriteKey, Sprite>,
    worker: Worker<SpriteKey>,
    /// 字幕（#889）：小图缓存与光栅化线程，和弹幕分开，长句排版不卡弹幕。
    subtitle_cache: SpriteCache<SubtitleKey, Sprite>,
    subtitle_worker: Worker<SubtitleKey>,
    /// 上一次合成时显示的字幕（`None` = 没挂字幕）与它的小图键。
    subtitle_shown: Option<Shown>,
    subtitle_key: Option<(Shown, u32, SubtitleKey)>,
    /// 这一帧的字幕时钟在走：显示内容会随时间变，渲染线程要按 vsync 检查。
    subtitle_ticking: bool,
    /// 「回调内」出帧：字幕下一次变化还有多久（定时重画用）。Apple 两端没有
    /// 「回调内」出帧，不读它。
    #[cfg_attr(any(target_os = "ios", target_os = "macos"), allow(dead_code))]
    subtitle_next: Option<std::time::Duration>,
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
            mask_texture: None,
            graveyard: Vec::new(),
            failed: false,
            cache: SpriteCache::new(BUDGET_BYTES, IDLE_FRAMES),
            worker: Worker::new(wake.clone(), collection.clone()),
            subtitle_cache: SpriteCache::new(SUBTITLE_BUDGET_BYTES, IDLE_FRAMES),
            subtitle_worker: Worker::new(wake, collection),
            subtitle_shown: None,
            subtitle_key: None,
            subtitle_ticking: false,
            subtitle_next: None,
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
        let gpu = unsafe {
            Gpu::new(glow::Context::from_loader_function_cstr(|name| {
                loader(name)
            }))
        };
        match gpu {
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

    /// 全部小图与遮罩移进待删列表。
    fn bury_all(&mut self) {
        self.graveyard.extend(self.cache.drain());
        self.graveyard.extend(self.subtitle_cache.drain());
        self.graveyard
            .extend(self.mask_texture.take().map(|(_, texture)| texture));
    }

    /// 删掉待删列表里没人再用的纹理。上下文 current。
    fn sweep(&mut self) {
        let Some(gpu) = &self.gpu else { return };
        self.graveyard.retain(|t| {
            let used = Arc::strong_count(t) > 1;
            if !used {
                // SAFETY: 纹理是在这个上下文上建的，只剩这一份引用。
                unsafe { gpu.gl.delete_texture(**t) };
            }
            used
        });
    }

    /// 上下文要销毁了（仍是 current 的）：纹理与程序一起删，新上下文上重建。
    /// 主窗口那边已经先撤回了它的帧（`layer_desktop::teardown`），这里不看引用数。
    pub(super) fn detach_gl(&mut self) {
        self.bury_all();
        let textures = std::mem::take(&mut self.graveyard);
        if let Some(gpu) = self.gpu.take() {
            // SAFETY: 对象都是在这个上下文上建的。
            unsafe {
                for t in textures {
                    gpu.gl.delete_texture(*t);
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
        self.bury_all();
        self.sweep();
        self.reset();
    }

    fn reset(&mut self) {
        self.drawn = 0;
        self.revision = None;
        self.animating = false;
        self.subtitle_shown = None;
        self.subtitle_key = None;
        self.subtitle_ticking = false;
        self.subtitle_next = None;
    }

    /// 每帧开头：这一帧若没走到合成（提前返回），就不再要求连续重画。
    pub(super) fn begin_frame(&mut self) {
        self.animating = false;
        self.subtitle_ticking = false;
        self.subtitle_next = None;
    }

    /// 这一帧要画的叠加层（流水线每帧开头交过来，不管最后合不合成）：记下
    /// 字幕时钟在不在走。
    pub(super) fn observe(&mut self, overlay: &Overlay) {
        let feed = overlay.subtitle.as_ref();
        self.subtitle_ticking = feed.is_some_and(SubtitleFeed::ticking);
        self.subtitle_next = feed.and_then(|f| f.next_change_in(overlay.now));
    }

    /// 还要接着按 vsync 出帧：弹幕在动，或字幕时钟在走（字幕不一定每帧都变，
    /// 但没有视频新帧时——静止画面——要靠这个才能按时换句；不变的那些帧
    /// `needs_compose` 返回 false，不做 GPU 工作）。
    pub(super) fn animating(&self) -> bool {
        self.animating || self.subtitle_ticking
    }

    /// 弹幕在动（「回调内」出帧的 60 Hz 封顶只管它）。
    #[cfg(not(any(target_os = "ios", target_os = "macos")))]
    pub(super) fn danmaku_animating(&self) -> bool {
        self.animating
    }

    /// 「回调内」出帧：字幕下一次换句还有多久。
    #[cfg(not(any(target_os = "ios", target_os = "macos")))]
    pub(super) fn subtitle_wake_in(&self) -> Option<std::time::Duration> {
        self.subtitle_next
    }

    /// 离上一次合成过了多久。
    #[cfg(not(any(target_os = "ios", target_os = "macos")))]
    pub(super) fn since_compose(&self) -> std::time::Duration {
        self.composed_at.elapsed()
    }

    /// 视频没有新帧时，这一帧还要不要重新合成。
    pub(super) fn needs_compose(&self, o: &Overlay) -> bool {
        let danmaku = match &o.scene {
            Some(scene) => {
                self.revision != Some(scene.revision)
                    || overlay::animating(scene)
                    || self.worker.has_ready()
                    || (self.drawn > 0
                        && !scene.items.iter().any(|i| overlay::alive(i, scene.now_ms)))
            }
            // 弹幕刚关（或画中画藏起）：上一帧还贴着的要擦掉。
            None => self.drawn > 0 || self.revision.is_some(),
        };
        let shown = o.subtitle.as_ref().map(|f| f.frame(o.now));
        danmaku || shown != self.subtitle_shown || self.subtitle_worker.has_ready()
    }

    /// 底图 `base` 拷进 `fbo`（`size` 像素），再贴这一刻的弹幕与字幕（字幕在
    /// 弹幕之上）。`o.scale`：逻辑 → 物理像素；`o.offset_y`：叠加层顶边在纹理里
    /// 的位置（逻辑像素，见 `danmaku_overlay::place`）。
    pub(super) fn compose(
        &mut self,
        fbo: i32,
        size: (u32, u32),
        base: glow::Texture,
        o: &Overlay,
    ) -> Result<(), String> {
        let list = self.prepare(size, o)?;
        let gpu = self.gpu.as_ref().ok_or("弹幕的 GL 侧还没建")?;
        let w = i32::try_from(size.0).map_err(|e| e.to_string())?;
        let h = i32::try_from(size.1).map_err(|e| e.to_string())?;
        let target = Target {
            fbo: id(fbo).map(glow::NativeFramebuffer),
            viewport: [0, 0, w, h],
            scissor: None,
            flip: false,
        };
        // SAFETY: 上下文 current，`fbo` 与 `base` 由 `VideoSurface` 建、尺寸一致。
        unsafe { gpu.draw(&target, base, size, Some(&list)) };
        Ok(())
    }

    /// 只备料不画：上传画好的小图、定这一刻贴哪些。上下文 current。
    pub(super) fn prepare(&mut self, size: (u32, u32), o: &Overlay) -> Result<DrawList, String> {
        self.sweep();
        let (scale, offset_y) = (o.scale, o.offset_y);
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
                    let texture = Arc::new(texture);
                    self.graveyard
                        .extend(self.cache.insert(key, texture, bitmap.size, frame));
                }
                Err(e) => eprintln!("[danmaku] 上传弹幕纹理失败：{e}"),
            }
        }
        for (key, bitmap) in self.subtitle_worker.take_ready() {
            // SAFETY: 上下文 current（调用方保证）。
            match unsafe { gpu.upload(&bitmap.pixels, bitmap.size) } {
                Ok(texture) => {
                    let texture = Arc::new(texture);
                    self.graveyard.extend(self.subtitle_cache.insert(
                        key,
                        texture,
                        bitmap.size,
                        frame,
                    ));
                }
                Err(e) => eprintln!("[subtitle] 上传字幕纹理失败：{e}"),
            }
        }
        let mask = o
            .scene
            .as_ref()
            .and_then(|scene| scene.mask.as_ref()?.frame(scene.now_ms));
        let mask = mask.filter(|b| {
            o.video_size
                .is_some_and(|video| bili_domain::danmaku_mask::compatible_aspect(b.size, video))
        });
        if let Some(bitmap) = &mask
            && self
                .mask_texture
                .as_ref()
                .is_none_or(|(previous, _)| !Arc::ptr_eq(previous, bitmap))
        {
            self.graveyard
                .extend(self.mask_texture.take().map(|(_, texture)| texture));
            // SAFETY: 后台给出的 RGBA 长度与位图尺寸一致。
            if let Ok(texture) = unsafe {
                gpu.upload(
                    &bitmap.pixels,
                    SpriteSize {
                        width: bitmap.size.0,
                        height: bitmap.size.1,
                        margin: 0,
                    },
                )
            } {
                self.mask_texture = Some((bitmap.clone(), Arc::new(texture)));
            }
        }
        let mask_texture = mask
            .as_ref()
            .and(self.mask_texture.as_ref())
            .and_then(|(_, texture)| o.video_size.map(|video| (Arc::clone(texture), video)));
        let mut quads = Vec::new();
        if let Some(scene) = &o.scene {
            for item in scene.items.iter() {
                if !overlay::alive(item, scene.now_ms) {
                    continue;
                }
                let key = SpriteKey::new(item, scene.style, scale);
                match self.cache.get(&key, frame) {
                    Some((texture, sprite)) => {
                        if let Some(rect) =
                            overlay::place(item, scene.now_ms, sprite, scale, offset_y, size)
                        {
                            let texture = Arc::clone(texture);
                            quads.push(Quad { texture, rect });
                        }
                    }
                    None => self.worker.request(&key),
                }
            }
        }
        let danmaku_quads = quads.len();
        // 字幕最后贴，压在弹幕上面。
        self.subtitle_shown = o.subtitle.as_ref().map(|feed| {
            let shown = feed.frame(o.now);
            if let Some(key) = subtitle_key_for(&mut self.subtitle_key, feed, &shown, scale) {
                match self.subtitle_cache.get(&key, frame) {
                    Some((texture, sprite)) => {
                        if let Some(rect) =
                            subtitle::place(&feed.style, feed.view, sprite, scale, offset_y)
                        {
                            let texture = Arc::clone(texture);
                            quads.push(Quad { texture, rect });
                        }
                    }
                    None => self.subtitle_worker.request(&key),
                }
            }
            shown
        });
        self.graveyard.extend(self.cache.evict(frame));
        self.graveyard.extend(self.subtitle_cache.evict(frame));
        self.drawn = danmaku_quads;
        self.revision = o.scene.as_ref().map(|s| s.revision);
        self.animating = o.scene.as_ref().is_some_and(overlay::animating);
        Ok(DrawList {
            size,
            quads,
            danmaku: danmaku_quads,
            mask: mask_texture,
        })
    }
}

/// 这一刻字幕小图的键；没有要显示的句子时 `None`。同一句（同版本、同几条、
/// 同缩放）复用上一次的键（`last`），不必每次合成都拼文字。
fn subtitle_key_for(
    last: &mut Option<(Shown, u32, SubtitleKey)>,
    feed: &SubtitleFeed,
    shown: &Shown,
    scale: f32,
) -> Option<SubtitleKey> {
    if shown.cues.is_empty() {
        return None;
    }
    if let Some((s, bits, key)) = last.as_ref()
        && s == shown
        && *bits == scale.to_bits()
    {
        return Some(key.clone());
    }
    let text = feed.track.text(&shown.cues);
    let key = SubtitleKey::new(
        text.into(),
        &feed.style,
        feed.style.wrap_width(feed.view.0),
        scale,
    );
    *last = Some((shown.clone(), scale.to_bits(), key.clone()));
    Some(key)
}

impl Gpu {
    /// # Safety
    /// GL 上下文 current，`gl` 是它的函数表。
    unsafe fn new(gl: glow::Context) -> Result<Self, String> {
        // SAFETY: 见函数文档。
        unsafe {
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
                portrait_mask: gl.get_uniform_location(program, "portrait_mask"),
                mask_enabled: gl.get_uniform_location(program, "mask_enabled"),
                mask_rect: gl.get_uniform_location(program, "mask_rect"),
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
    /// 上下文 current；`target` 的 framebuffer 完整。`size` 是视频纹理的像素尺寸，
    /// 小图坐标以它为准。
    unsafe fn draw(
        &self,
        target: &Target,
        base: glow::Texture,
        size: (u32, u32),
        list: Option<&DrawList>,
    ) {
        let gl = &self.gl;
        let [vx, vy, vw, vh] = target.viewport;
        let (fw, fh) = (size.0 as f32, size.1 as f32);
        let mask = list.and_then(|l| l.mask.as_ref());
        let sign = if target.flip { -1.0 } else { 1.0 };
        // SAFETY: 见函数文档。framebuffer、视口、当前纹理单元上的纹理绑定由
        // `VideoSurface::draw` 存还（Android 上连 Skia 缓存的整组状态）；这里另外
        // 存还自己改的程序、VAO、混合等，桌面 femtovg 不必替我们收拾。
        unsafe {
            let saved = DrawState::save(gl);
            gl.bind_framebuffer(glow::FRAMEBUFFER, target.fbo);
            gl.viewport(vx, vy, vw, vh);
            if let Some([x, y, w, h]) = target.scissor {
                gl.enable(glow::SCISSOR_TEST);
                gl.scissor(x, y, w, h);
            } else {
                gl.disable(glow::SCISSOR_TEST);
            }
            for cap in [glow::DEPTH_TEST, glow::STENCIL_TEST, glow::CULL_FACE] {
                gl.disable(cap);
            }
            gl.color_mask(true, true, true, true);
            gl.use_program(Some(self.program));
            gl.bind_vertex_array(Some(self.vao));
            gl.active_texture(glow::TEXTURE0);
            // mpv 会给纹理单元绑 sampler 对象，它优先于纹理自己的过滤参数。
            gl.bind_sampler(0, None);
            gl.uniform_1_i32(self.tex.as_ref(), 0);
            gl.uniform_1_i32(self.mask_enabled.as_ref(), 0);
            gl.uniform_1_i32(self.portrait_mask.as_ref(), 1);
            gl.active_texture(glow::TEXTURE1);
            gl.bind_sampler(1, None);
            gl.bind_texture(glow::TEXTURE_2D, mask.map(|(texture, _)| **texture));
            if let Some((_, video)) = mask {
                // mpv 当前按原比例居中加黑边；遮罩用同一 fit 映射，窗口变化每帧重算。
                let (sx, sy) = (vw as f32 / fw, vh as f32 / fh);
                let scale = (fw / video.0 as f32).min(fh / video.1 as f32);
                let mw = video.0 as f32 * scale;
                let mh = video.1 as f32 * scale;
                let top = (fh - mh) / 2.0 * sy;
                gl.uniform_4_f32(
                    self.mask_rect.as_ref(),
                    vx as f32 + (fw - mw) / 2.0 * sx,
                    // 上下翻时从视口顶边往下量，高度取负，着色器里的算式不用分支。
                    vy as f32 + if target.flip { vh as f32 - top } else { top },
                    mw * sx,
                    mh * sy * sign,
                );
            }
            gl.active_texture(glow::TEXTURE0);

            // 底图整张铺满，不混合。
            gl.disable(glow::BLEND);
            gl.bind_texture(glow::TEXTURE_2D, Some(base));
            gl.uniform_4_f32(self.rect.as_ref(), -1.0, -sign, 1.0, sign);
            gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);

            if let Some(list) = list.filter(|l| !l.quads.is_empty()) {
                // 小图是预乘 alpha。
                gl.enable(glow::BLEND);
                gl.blend_equation(glow::FUNC_ADD);
                gl.blend_func_separate(
                    glow::ONE,
                    glow::ONE_MINUS_SRC_ALPHA,
                    glow::ONE,
                    glow::ONE_MINUS_SRC_ALPHA,
                );
                for (index, q) in list.quads.iter().enumerate() {
                    gl.uniform_1_i32(
                        self.mask_enabled.as_ref(),
                        i32::from(mask.is_some() && index < list.danmaku),
                    );
                    // 纹理第 0 行是画面顶边（`gl.rs`），所以 y 向下就是 NDC 从 −1 往上。
                    let x0 = q.rect.x as f32 / fw * 2.0 - 1.0;
                    let y0 = q.rect.y as f32 / fh * 2.0 - 1.0;
                    let x1 = (q.rect.x as f32 + q.rect.width as f32) / fw * 2.0 - 1.0;
                    let y1 = (q.rect.y as f32 + q.rect.height as f32) / fh * 2.0 - 1.0;
                    gl.bind_texture(glow::TEXTURE_2D, Some(*q.texture));
                    gl.uniform_4_f32(self.rect.as_ref(), x0, y0 * sign, x1, y1 * sign);
                    gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
                }
            }
            saved.restore(gl);
        }
    }
}

/// 主窗口那一侧（只有 Windows / Linux 用）：在 Slint 画界面之前，把视频纹理与
/// 叠加层直接画进窗口。原来是「底图整屏拷进输出纹理 → Slint 再整屏贴进窗口」，
/// 平板的 GPU 上这两遍每帧要 10 ms 左右，弹幕因此滚不到屏幕刷新率。
#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(super) struct WindowPainter(Gpu);

#[cfg(any(target_os = "windows", target_os = "linux"))]
impl WindowPainter {
    /// 调用方保证 Slint 的上下文 current，`gl` 是它的函数表。
    pub(super) fn new(gl: glow::Context) -> Result<Self, String> {
        // SAFETY: 见函数文档。
        unsafe { Gpu::new(gl) }.map(Self)
    }

    /// `surface`：视频纹理铺在窗口的哪里；`clip`：其中看得见的那块。都是
    /// 左上原点的物理像素 `[x, y, 宽, 高]`。只在 `BeforeRendering` 里调用。
    pub(super) fn paint(
        &self,
        base: glow::Texture,
        size: (u32, u32),
        list: Option<&DrawList>,
        surface: [i32; 4],
        clip: [i32; 4],
        window_height: i32,
    ) {
        // 尺寸刚变时叠加层可能还是按旧尺寸排的，这一帧先不贴。
        let list = list.filter(|l| l.size == size);
        let flip = |[x, y, w, h]: [i32; 4]| [x, window_height - y - h, w, h];
        super::gl::with_slint_state(&self.0.gl, |gl| {
            // SAFETY: 渲染回调期间上下文 current，此刻绑着的就是窗口的 framebuffer。
            unsafe {
                let target = Target {
                    fbo: id(gl.get_parameter_i32(glow::DRAW_FRAMEBUFFER_BINDING))
                        .map(glow::NativeFramebuffer),
                    viewport: flip(surface),
                    scissor: Some(flip(clip)),
                    flip: true,
                };
                self.0.draw(&target, base, size, list);
            }
        });
    }

    /// 上下文 current；`RenderingTeardown` 里调用。
    pub(super) fn delete(self) {
        // SAFETY: 见函数文档。
        unsafe {
            self.0.gl.delete_program(self.0.program);
            self.0.gl.delete_vertex_array(self.0.vao);
        }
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
    texture1: i32,
    sampler1: i32,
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
            gl.active_texture(glow::TEXTURE1);
            let texture1 = gl.get_parameter_i32(glow::TEXTURE_BINDING_2D);
            let sampler1 = gl.get_parameter_i32(glow::SAMPLER_BINDING);
            gl.active_texture(active_texture.unsigned_abs());
            Self {
                program: gl.get_parameter_i32(glow::CURRENT_PROGRAM),
                vao: gl.get_parameter_i32(glow::VERTEX_ARRAY_BINDING),
                active_texture,
                sampler,
                texture0,
                texture1,
                sampler1,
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
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, id(self.texture1).map(glow::NativeTexture));
            gl.bind_sampler(1, id(self.sampler1).map(glow::NativeSampler));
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
