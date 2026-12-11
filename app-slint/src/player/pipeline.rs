//! 出帧流水线（ADR-017 决策一，#784）：给一个 GL 上下文和一个输出端，画出
//! 这一帧。不碰 Slint 的类型与 `Core`，以后搬到独立渲染线程上原样复用。
//!
//! 顺序（与抽出来之前完全相同，只是换了地方）：
//!
//! ```text
//! 每张源帧：mpv_render_context_render（Anime4K 在 mpv 着色器链里，跑一次）
//!   → 每个 vsync：player_interp 合成（关着时直通）
//!   → 每个 vsync：贴弹幕（不参与插帧）
//!   → 交给输出端（[`Target`]）
//! ```
//!
//! 输出端按 ADR-017 决策三有三种；现在只有「回调内」一种：`gl.rs` /
//! `gl_ios.rs` 的 `VideoSurface`，画进纹理、包成 Slint 的 `Image`。图层与共享
//! 缓冲以后各实现一份 [`Target`]。
//!
//! 什么场景必须回退到哪种输出（决策三的那张表）在图层落地时写在这里；现在
//! 五端都只走「回调内」，没有回退。
//!
//! 进来的只有值：mpv 播放器句柄（只读属性）、弹幕这一帧的快照（[`Overlay`]）、
//! 超分是否挂着放大类着色器。调用方负责 render context 的创建（它的
//! `on_update` 要通知宿主重画）与超分设置（要读宿主的存储）。

use std::ffi::{CStr, c_void};

use player_interp::Plan as InterpPlan;

use super::danmaku_gl::DanmakuGl;
use super::interp::InterpHost;
use super::mpv::{MpvPlayer, MpvRender};

/// GL 函数解析（当前上下文的 `getProcAddress`）。
pub(super) type Loader<'a> = &'a dyn Fn(&CStr) -> *const c_void;

/// 输出端：两张轮换的输出纹理加一张底图（弹幕显示时视频先画底图）。
pub(super) trait Target {
    /// 画好的一帧交给宿主的样子（「回调内」是 Slint 的 `Image`）。
    type Frame;

    /// 让 `paint` 往下一张输出的 FBO 里画，成功则交出这一帧。
    fn draw(
        &mut self,
        width: u32,
        height: u32,
        paint: impl FnOnce(i32) -> Result<(), String>,
    ) -> Result<Self::Frame, String>;

    /// 让 `paint` 往底图的 FBO 里画；尺寸变了就重新分配。
    fn draw_base(
        &mut self,
        width: u32,
        height: u32,
        paint: impl FnOnce(i32) -> Result<(), String>,
    ) -> Result<(), String>;

    /// 底图的纹理（还没画过时 `None`）。
    fn base_texture(&self) -> Option<glow::NativeTexture>;

    /// 弹幕不显示了：底图用不着，释放。
    fn drop_base(&mut self);

    /// 在输出端的 GL 状态保护下跑 `f`；上下文设不成当前时 `None`。
    fn guarded<R>(&self, f: impl FnOnce() -> R) -> Option<R>;
}

/// 这一帧要画的弹幕（#789）。
pub(super) struct Overlay {
    pub scene: crate::danmaku_overlay::Scene,
    /// 逻辑 → 物理像素。
    pub scale: f32,
    /// 叠加层顶边在纹理里的位置（逻辑像素，见 `danmaku_overlay::place`）。
    pub offset_y: f32,
}

/// 流水线自己的状态：GL 上的对象，以及跨帧的出帧判断。
pub(super) struct Pipeline<T> {
    pub render: Option<MpvRender>,
    pub surface: Option<T>,
    /// 输出的物理像素（播放区尺寸 × 窗口缩放）。
    pub surface_size: (u32, u32),
    /// 尺寸变了或刚开新视频，即使 mpv 没报新帧也要重画一次。
    pub force_render: bool,
    /// 插帧（#219）。
    pub interp: InterpHost,
    /// 弹幕的 GL 侧（#789）。
    pub danmaku: DanmakuGl,
    /// 上一帧视频走的是「先画底图、再与弹幕合成」（弹幕显示中）。变了要让
    /// mpv 重画一次：底图或输出纹理里还是切换前的内容。
    pub danmaku_layered: bool,
}

/// 一帧的输入。
pub(super) struct FrameInput<'a> {
    pub player: &'a MpvPlayer,
    /// 弹幕显示中就给这一帧的快照（播放器就绪、画中画没要求藏、弹幕开着）。
    pub overlay: Option<Overlay>,
    /// 放大类着色器（Anime4K）挂在 mpv 上：插帧的槽要按窗口放大才能让它们生效。
    pub upscale_shaders: bool,
    pub loader: Loader<'a>,
}

impl<T: Target> Pipeline<T> {
    pub(super) fn new(interp: InterpHost, danmaku: DanmakuGl) -> Self {
        Self {
            render: None,
            surface: None,
            surface_size: (0, 0),
            force_render: false,
            interp,
            danmaku,
            danmaku_layered: false,
        }
    }

    /// 输出尺寸；变了就要强制重画一次。
    pub(super) fn set_size(&mut self, size: (u32, u32)) {
        if size != self.surface_size {
            self.surface_size = size;
            self.force_render = true;
        }
    }

    /// GL 上下文要销毁了（仍可设为当前）：render context、纹理、插帧与弹幕的
    /// GPU 侧一起放掉。返回 render context 原来在不在（在的话视频要重开）。
    pub(super) fn detach_gl(&mut self) -> bool {
        self.interp.detach_gl();
        self.danmaku.detach_gl();
        self.danmaku_layered = false;
        let had_render = self.render.take().is_some();
        self.surface = None;
        had_render
    }

    /// 画这一帧。调用方已确认 render context 在、播放区尺寸非零、有片源；
    /// 没有新东西可画时 `None`。
    pub(super) fn frame(&mut self, input: FrameInput<'_>) -> Option<T::Frame> {
        let overlay = self.sync_layered(input.overlay, input.loader);
        if self.interp.engaged() {
            return self.interp_frame(
                input.player,
                input.loader,
                input.upscale_shaders,
                overlay.as_ref(),
            );
        }
        let (w, h) = self.surface_size;
        let render = self.render.as_ref()?;
        let new_frame = render.has_new_frame();
        let video = new_frame || std::mem::take(&mut self.force_render);
        let surface = self.surface.as_mut()?;
        let loader = input.loader;
        let Some(overlay) = overlay else {
            if !video {
                return None;
            }
            return logged(
                surface.draw(w, h, |fbo| render.render(fbo.unsigned_abs(), w, h, loader)),
            );
        };
        if video {
            logged(surface.draw_base(w, h, |fbo| render.render(fbo.unsigned_abs(), w, h, loader)))?;
        } else if !self.danmaku.needs_compose(&overlay.scene) {
            return None;
        }
        compose(surface, &mut self.danmaku, &overlay, (w, h))
    }

    /// 弹幕显示与否变了时切换出帧方式（见 [`Self::danmaku_layered`]）；返回
    /// 这一帧真要贴的弹幕（GL 侧建不起来时不贴，视频照常）。
    fn sync_layered(&mut self, overlay: Option<Overlay>, loader: Loader<'_>) -> Option<Overlay> {
        let surface = self.surface.as_mut()?;
        let danmaku = &mut self.danmaku;
        let layered =
            overlay.is_some() && surface.guarded(|| danmaku.ensure_gl(loader)) == Some(true);
        if layered != self.danmaku_layered {
            self.danmaku_layered = layered;
            self.force_render = true;
            if !layered {
                surface.guarded(|| danmaku.release());
                surface.drop_base();
            }
        }
        overlay.filter(|_| layered)
    }

    /// 插帧开着时的一帧（`player_interp::engine` 模块文档的写法）。
    fn interp_frame(
        &mut self,
        player: &MpvPlayer,
        loader: Loader<'_>,
        upscale_shaders: bool,
        overlay: Option<&Overlay>,
    ) -> Option<T::Frame> {
        let started = std::time::Instant::now();
        let size = self.surface_size;
        let (Some(render), Some(surface)) = (self.render.as_ref(), self.surface.as_mut()) else {
            return None;
        };
        let interp = &mut self.interp;
        surface.guarded(|| interp.ensure_gl(loader));
        let plan = interp.begin(player);
        let force = std::mem::take(&mut self.force_render);
        // 弹幕显示中（#789）：视频（直通或合成）先画进底图，弹幕在插帧之后再贴，
        // 不参与插帧。`Ok(None)` = 画进了底图，还没出图。
        let layered = overlay.is_some();
        let paint = |surface: &mut T,
                     f: &mut dyn FnMut(i32) -> Result<(), String>|
         -> Result<Option<T::Frame>, String> {
            if layered {
                surface.draw_base(size.0, size.1, f).map(|()| None)
            } else {
                surface.draw(size.0, size.1, f).map(Some)
            }
        };
        let drawn = match plan {
            InterpPlan::Direct => {
                let new_frame = render.has_new_frame();
                if new_frame {
                    interp.observe_direct(render);
                }
                (new_frame || force).then(|| {
                    paint(surface, &mut |fbo| {
                        render.render(fbo.unsigned_abs(), size.0, size.1, loader)
                    })
                })
            }
            InterpPlan::Interp => Some(paint(surface, &mut |fbo| {
                interp.paint(render, fbo, size, upscale_shaders, loader)
            })),
        };
        interp.end(started.elapsed(), player);
        let video = match drawn {
            Some(Err(e)) => {
                eprintln!("[player] {e}");
                return None;
            }
            Some(Ok(Some(frame))) => return Some(frame),
            Some(Ok(None)) => true,
            None => false,
        };
        let overlay = overlay?;
        if !video && !self.danmaku.needs_compose(&overlay.scene) {
            return None;
        }
        compose(self.surface.as_mut()?, &mut self.danmaku, overlay, size)
    }
}

fn logged<R>(result: Result<R, String>) -> Option<R> {
    result.map_err(|e| eprintln!("[player] {e}")).ok()
}

/// 底图连同弹幕合成进下一张输出纹理。
fn compose<T: Target>(
    surface: &mut T,
    danmaku: &mut DanmakuGl,
    overlay: &Overlay,
    size: (u32, u32),
) -> Option<T::Frame> {
    let base = surface.base_texture()?;
    logged(surface.draw(size.0, size.1, |fbo| {
        danmaku.compose(
            fbo,
            size,
            base,
            &overlay.scene,
            overlay.scale,
            overlay.offset_y,
        )
    }))
}
