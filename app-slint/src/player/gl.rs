//! 视频画面的 GL 纹理：mpv 画进我们自己的纹理，再交给 Slint 当 `Image` 用。
//!
//! spike 的做法是窗口背景透明、mpv 直接画进 Slint 的整个 framebuffer，视频
//! 永远铺满窗口、垫在所有 UI 底下——验证够用，但产品里播放器要能嵌进详情页
//! 的一块区域，上下还有别的控件。所以改成 Slint 官方 `opengl_texture` 示例的
//! 形状：`BeforeRendering` 里把 mpv 画进一张纹理（尺寸 = 播放区的物理像素），
//! 用 `BorrowedOpenGLTextureBuilder` 包成 `Image`，元素树照常排版、叠控件。
//!
//! 两张纹理轮换：每次出新帧都换一个纹理 id，`Image` 属性必然变化，Slint 不会
//! 以为画面没变而跳过重画。
//!
//! 弹幕显示时（#789）视频先画进第三张「底图」（[`VideoSurface::draw_base`]），
//! 每帧再由 `danmaku_gl` 把底图连同弹幕合成进上面那两张：弹幕在动而视频没
//! 新帧时，不用让 mpv（和它的着色器链）重画。

// GL 调用只能经 unsafe；调用点全部在 Slint 的渲染回调里（上下文 current）。
#![allow(unsafe_code)]

use glow::HasContext;

use super::danmaku_gl::Base;
use super::mpv::MpvRender;

pub struct VideoSurface {
    gl: glow::Context,
    fbo: glow::NativeFramebuffer,
    textures: [glow::NativeTexture; 2],
    current: usize,
    size: (u32, u32),
    /// 弹幕显示时视频先画进这张（#789），用到时才建。
    base: Option<Base>,
}

impl VideoSurface {
    /// 在 `RenderingSetup` 里调用（GL 上下文 current）。
    pub fn new(gl: glow::Context) -> Result<Self, String> {
        // SAFETY: 渲染回调期间上下文 current。
        unsafe {
            let fbo = gl.create_framebuffer()?;
            let a = gl.create_texture()?;
            let b = gl.create_texture()?;
            Ok(Self {
                gl,
                fbo,
                textures: [a, b],
                current: 0,
                size: (0, 0),
                base: None,
            })
        }
    }

    /// 把 mpv 当前帧画进下一张纹理，返回包好的 `Image`。
    pub fn render(
        &mut self,
        render: &MpvRender,
        width: u32,
        height: u32,
        loader: &dyn Fn(&std::ffi::CStr) -> *const std::ffi::c_void,
    ) -> Result<slint::Image, String> {
        self.draw(width, height, |fbo| {
            render.render(fbo.unsigned_abs(), width, height, loader)
        })
    }

    /// 让 `paint` 往下一张纹理的 FBO 里画（mpv 直接画，或插帧 #219 合成），
    /// 返回包好的 `Image`。`paint` 失败时这张纹理不交出去。
    pub fn draw(
        &mut self,
        width: u32,
        height: u32,
        paint: impl FnOnce(i32) -> Result<(), String>,
    ) -> Result<slint::Image, String> {
        let next = 1 - self.current;
        let texture = self.textures[next];
        let w = i32::try_from(width).map_err(|e| e.to_string())?;
        let h = i32::try_from(height).map_err(|e| e.to_string())?;
        let (fbo, textures, resize) = (self.fbo, self.textures, self.size != (width, height));
        self.with_saved_state(|gl| {
            // SAFETY: 渲染回调期间上下文 current；所有对象都由本结构创建。
            unsafe {
                if resize {
                    for tex in textures {
                        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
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
                        for (k, v) in [
                            (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                            (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                            (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                            (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
                        ] {
                            gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
                        }
                    }
                }
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
                gl.framebuffer_texture_2d(
                    glow::FRAMEBUFFER,
                    glow::COLOR_ATTACHMENT0,
                    glow::TEXTURE_2D,
                    Some(texture),
                    0,
                );
                let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
                if status != glow::FRAMEBUFFER_COMPLETE {
                    return Err(format!("视频纹理的 framebuffer 不完整：0x{status:x}"));
                }
            }
            paint(i32::try_from(fbo.0.get()).unwrap_or(0))
        })?;
        self.size = (width, height);
        self.current = next;
        // SAFETY: 纹理由本结构创建、活到 RenderingTeardown，尺寸与上面分配的一致。
        Ok(unsafe {
            slint::BorrowedOpenGLTextureBuilder::new_gl_2d_rgba_texture(
                texture.0,
                (width, height).into(),
            )
        }
        .build())
    }

    /// 让 `paint` 往底图的 FBO 里画（#789：弹幕显示时视频先画这里）。尺寸变了
    /// 就重新分配。
    pub fn draw_base(
        &mut self,
        width: u32,
        height: u32,
        paint: impl FnOnce(i32) -> Result<(), String>,
    ) -> Result<(), String> {
        let w = i32::try_from(width).map_err(|e| e.to_string())?;
        let h = i32::try_from(height).map_err(|e| e.to_string())?;
        if self.base.as_ref().is_none_or(|b| b.size != (width, height)) {
            let fresh = self.with_saved_state(|gl| {
                // SAFETY: 渲染回调期间上下文 current。
                unsafe { Base::new(gl, w, h) }
            })?;
            if let Some(old) = self.base.replace(fresh) {
                // SAFETY: 同上；旧底图由本结构创建。
                unsafe { old.delete(&self.gl) };
            }
        }
        let Some(fbo) = self.base.as_ref().map(|b| b.fbo) else {
            return Err("底图没建起来".to_owned());
        };
        self.with_saved_state(|gl| {
            // SAFETY: 渲染回调期间上下文 current；fbo 由本结构创建。
            unsafe { gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo)) };
            paint(i32::try_from(fbo.0.get()).unwrap_or(0))
        })
    }

    /// 底图的纹理（还没画过时 `None`）。
    pub fn base_texture(&self) -> Option<glow::NativeTexture> {
        self.base.as_ref().map(|b| b.texture)
    }

    /// 弹幕不显示了：底图用不着，释放。
    pub fn drop_base(&mut self) {
        if let Some(old) = self.base.take() {
            // SAFETY: 渲染回调期间上下文 current；底图由本结构创建。
            unsafe { old.delete(&self.gl) };
        }
    }

    /// 在 Slint 的 GL 状态保护下跑 `f`（插帧 #219 建 GPU 侧时用）。形状同
    /// `gl_ios.rs`：那边上下文可能设不成当前，所以返回 `Option`；这里总是 `Some`。
    pub fn guarded<R>(&self, f: impl FnOnce() -> R) -> Option<R> {
        Some(self.with_saved_state(|_| f()))
    }

    /// mpv 与插帧的 GPU 侧都会改 framebuffer、viewport、纹理绑定，而且画完
    /// 不还原；femtovg 接着画 UI 时假定它们没被动过。Android 的 Skia 还缓存着
    /// 更多状态，见 [`SkiaState`]。
    fn with_saved_state<R>(&self, f: impl FnOnce(&glow::Context) -> R) -> R {
        let gl = &self.gl;
        // SAFETY: 渲染回调期间上下文 current；只读写绑定点与视口。
        unsafe {
            #[cfg(target_os = "android")]
            let skia_state = SkiaState::save(gl);
            let saved_draw = gl.get_parameter_i32(glow::DRAW_FRAMEBUFFER_BINDING);
            let saved_read = gl.get_parameter_i32(glow::READ_FRAMEBUFFER_BINDING);
            let saved_texture = gl.get_parameter_i32(glow::TEXTURE_BINDING_2D);
            let mut saved_viewport = [0i32; 4];
            gl.get_parameter_i32_slice(glow::VIEWPORT, &mut saved_viewport);

            let result = f(gl);

            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, native_fbo(saved_draw));
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, native_fbo(saved_read));
            gl.bind_texture(glow::TEXTURE_2D, native_texture(saved_texture));
            gl.viewport(
                saved_viewport[0],
                saved_viewport[1],
                saved_viewport[2],
                saved_viewport[3],
            );
            #[cfg(target_os = "android")]
            skia_state.restore(gl);
            result
        }
    }
}

impl Drop for VideoSurface {
    fn drop(&mut self) {
        // SAFETY: 在 RenderingTeardown 里 drop，上下文仍在。
        unsafe {
            self.gl.delete_framebuffer(self.fbo);
            for tex in self.textures {
                self.gl.delete_texture(tex);
            }
            if let Some(base) = self.base.take() {
                base.delete(&self.gl);
            }
        }
    }
}

/// Android 上 Slint 用 Skia 画界面。Skia 记着它以为的 GL 状态、只在变化时才
/// 重新设置，而 Slint 在渲染回调之后不让它重置（`GrDirectContext::resetContext`），
/// mpv 画完又不还原。#448 真机实测：开播后界面上每个字都垫着黑块（混合被关、
/// 或者纹理单元上换了纹理，Skia 都察觉不到）。所以把 Skia 依赖、mpv 会碰的
/// 状态整组存下、画完还原。桌面的 femtovg 不需要，见 `VideoSurface::with_saved_state`。
#[cfg(target_os = "android")]
struct SkiaState {
    program: i32,
    vertex_array: i32,
    array_buffer: i32,
    element_buffer: i32,
    unpack_buffer: i32,
    active_texture: i32,
    /// 每个纹理单元：(2D 纹理, 外部纹理, 采样器)。
    units: Vec<(i32, i32, i32)>,
    caps: Vec<(u32, bool)>,
    blend_func: [i32; 4],
    blend_equation: [i32; 2],
    scissor: [i32; 4],
    pixel_store: Vec<(u32, i32)>,
    /// Skia 也缓存清屏色：mpv 用黑色清自己的纹理后不还原，Skia 以为还是窗口
    /// 底色，结果整个窗口底色（包括状态栏那一条）都被清成黑的（#448 真机）。
    clear_color: [f32; 4],
    clear_stencil: i32,
}

/// `GL_OES_EGL_image_external`：mediacodec 出来的帧是这种纹理。
#[cfg(target_os = "android")]
const TEXTURE_EXTERNAL_OES: u32 = 0x8D65;
#[cfg(target_os = "android")]
const TEXTURE_BINDING_EXTERNAL_OES: u32 = 0x8D67;

#[cfg(target_os = "android")]
impl SkiaState {
    unsafe fn save(gl: &glow::Context) -> Self {
        // SAFETY: 调用方保证上下文 current。
        unsafe {
            let active_texture = gl.get_parameter_i32(glow::ACTIVE_TEXTURE);
            let count = gl
                .get_parameter_i32(glow::MAX_COMBINED_TEXTURE_IMAGE_UNITS)
                .clamp(1, 16);
            let units = (0..count)
                .map(|i| {
                    gl.active_texture(glow::TEXTURE0 + i.unsigned_abs());
                    (
                        gl.get_parameter_i32(glow::TEXTURE_BINDING_2D),
                        gl.get_parameter_i32(TEXTURE_BINDING_EXTERNAL_OES),
                        gl.get_parameter_i32(glow::SAMPLER_BINDING),
                    )
                })
                .collect();
            gl.active_texture(active_texture.unsigned_abs());
            let caps = [
                glow::BLEND,
                glow::SCISSOR_TEST,
                glow::CULL_FACE,
                glow::DEPTH_TEST,
                glow::STENCIL_TEST,
                glow::DITHER,
            ]
            .into_iter()
            .map(|cap| (cap, gl.is_enabled(cap)))
            .collect();
            let mut scissor = [0; 4];
            gl.get_parameter_i32_slice(glow::SCISSOR_BOX, &mut scissor);
            let pixel_store = [
                glow::UNPACK_ALIGNMENT,
                glow::UNPACK_ROW_LENGTH,
                glow::PACK_ALIGNMENT,
                glow::PACK_ROW_LENGTH,
            ]
            .into_iter()
            .map(|p| (p, gl.get_parameter_i32(p)))
            .collect();
            Self {
                program: gl.get_parameter_i32(glow::CURRENT_PROGRAM),
                vertex_array: gl.get_parameter_i32(glow::VERTEX_ARRAY_BINDING),
                array_buffer: gl.get_parameter_i32(glow::ARRAY_BUFFER_BINDING),
                element_buffer: gl.get_parameter_i32(glow::ELEMENT_ARRAY_BUFFER_BINDING),
                unpack_buffer: gl.get_parameter_i32(glow::PIXEL_UNPACK_BUFFER_BINDING),
                active_texture,
                units,
                caps,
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
                scissor,
                pixel_store,
                clear_color: {
                    let mut c = [0.0; 4];
                    gl.get_parameter_f32_slice(glow::COLOR_CLEAR_VALUE, &mut c);
                    c
                },
                clear_stencil: gl.get_parameter_i32(glow::STENCIL_CLEAR_VALUE),
            }
        }
    }

    unsafe fn restore(&self, gl: &glow::Context) {
        let id = |v: i32| u32::try_from(v).ok().and_then(std::num::NonZeroU32::new);
        // SAFETY: 调用方保证上下文 current；名字都是刚才从同一上下文读出来的。
        unsafe {
            gl.use_program(id(self.program).map(glow::NativeProgram));
            gl.bind_vertex_array(id(self.vertex_array).map(glow::NativeVertexArray));
            gl.bind_buffer(
                glow::ARRAY_BUFFER,
                id(self.array_buffer).map(glow::NativeBuffer),
            );
            gl.bind_buffer(
                glow::ELEMENT_ARRAY_BUFFER,
                id(self.element_buffer).map(glow::NativeBuffer),
            );
            gl.bind_buffer(
                glow::PIXEL_UNPACK_BUFFER,
                id(self.unpack_buffer).map(glow::NativeBuffer),
            );
            for (unit, &(tex, external, sampler)) in (0u32..).zip(&self.units) {
                gl.active_texture(glow::TEXTURE0 + unit);
                gl.bind_texture(glow::TEXTURE_2D, id(tex).map(glow::NativeTexture));
                gl.bind_texture(TEXTURE_EXTERNAL_OES, id(external).map(glow::NativeTexture));
                gl.bind_sampler(unit, id(sampler).map(glow::NativeSampler));
            }
            gl.active_texture(self.active_texture.unsigned_abs());
            for &(cap, on) in &self.caps {
                if on {
                    gl.enable(cap);
                } else {
                    gl.disable(cap);
                }
            }
            let [src_rgb, dst_rgb, src_a, dst_a] = self.blend_func.map(i32::unsigned_abs);
            gl.blend_func_separate(src_rgb, dst_rgb, src_a, dst_a);
            let [eq_rgb, eq_a] = self.blend_equation.map(i32::unsigned_abs);
            gl.blend_equation_separate(eq_rgb, eq_a);
            let [x, y, w, h] = self.scissor;
            gl.scissor(x, y, w, h);
            for &(param, value) in &self.pixel_store {
                gl.pixel_store_i32(param, value);
            }
            let [r, g, b, a] = self.clear_color;
            gl.clear_color(r, g, b, a);
            gl.clear_stencil(self.clear_stencil);
        }
    }
}

fn native_fbo(id: i32) -> Option<glow::NativeFramebuffer> {
    u32::try_from(id)
        .ok()
        .and_then(std::num::NonZeroU32::new)
        .map(glow::NativeFramebuffer)
}

fn native_texture(id: i32) -> Option<glow::NativeTexture> {
    u32::try_from(id)
        .ok()
        .and_then(std::num::NonZeroU32::new)
        .map(glow::NativeTexture)
}

/// 诊断（`KK_PLAYER_PROBE=路径`）：把**真正交给窗口**的那一帧从当前 framebuffer
/// 读回来存成 PNG，并返回非黑像素占比。`take_snapshot` 可能走另一条渲染路径，
/// 不能证明窗口上看得到画面；这里读的是 `AfterRendering` 时窗口自己的 framebuffer。
pub fn probe_window(
    loader: &dyn Fn(&std::ffi::CStr) -> *const std::ffi::c_void,
    width: u32,
    height: u32,
    path: &str,
) -> Result<f32, String> {
    // SAFETY: 只在 AfterRendering 回调里调用，上下文 current，绑定的是窗口 framebuffer。
    let gl = unsafe { glow::Context::from_loader_function_cstr(|name| loader(name)) };
    let w = i32::try_from(width).map_err(|e| e.to_string())?;
    let h = i32::try_from(height).map_err(|e| e.to_string())?;
    let mut pixels = vec![0u8; width as usize * height as usize * 4];
    // SAFETY: 缓冲区大小正好 w*h*4。
    unsafe {
        gl.read_pixels(
            0,
            0,
            w,
            h,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelPackData::Slice(Some(&mut pixels)),
        );
    }
    let row = width as usize * 4;
    let mut flipped = Vec::with_capacity(pixels.len());
    for y in (0..height as usize).rev() {
        flipped.extend_from_slice(&pixels[y * row..(y + 1) * row]);
    }
    let lit = flipped
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[0] > 24 || p[1] > 24 || p[2] > 24)
        .count();
    image::RgbaImage::from_raw(width, height, flipped)
        .ok_or_else(|| "像素缓冲尺寸不对".to_owned())?
        .save(path)
        .map_err(|e| e.to_string())?;
    Ok(lit as f32 / (width as f32 * height as f32))
}
