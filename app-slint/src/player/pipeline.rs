//! 出帧流水线（ADR-017 决策一，#784）：给一个 GL 上下文和一个输出端，画出
//! 这一帧。不碰 Slint 的类型与 `Core`，以后搬到独立渲染线程上原样复用。
//!
//! 顺序（与抽出来之前完全相同，只是换了地方）：
//!
//! ```text
//! 每张源帧：mpv_render_context_render（Anime4K 在 mpv 着色器链里，跑一次）
//!   → 每个 vsync：player_interp 合成（关着时直通）
//!   → 每个 vsync：贴弹幕与字幕（#889，字幕在弹幕之上；都不参与插帧）
//!   → 交给输出端（[`Output`]）
//! ```
//!
//! 输出端按 ADR-017 决策三有三种：
//!
//! - **回调内**：`gl.rs` 的 `VideoSurface`，在 Slint 的渲染回调
//!   （UI 线程）里画进纹理、包成 `Image`；
//! - **共享缓冲**与**图层**：Android 的 `render_thread.rs`，流水线在独立渲染
//!   线程上画进 AHardwareBuffer（`AhbOutput`），再交给 Slint 贴图，或 blit 到
//!   窗口下方的 SurfaceView 上屏。两者每帧都先画进同一块缓冲，切换不用等。
//!
//! Apple 两端由 `render_thread_apple.rs` 在自己的 EAGL / CGL 上画 IOSurface；
//! `apple_import.rs` 导入 Slint Metal，或交给窗口 Metal 层下面的显示层。
//! Windows / Linux 由 `render_thread_desktop.rs` 在同配置的共享 GL 上下文出帧，
//! `gl_desktop.rs` 用有界纹理池交给 Slint；全程共享缓冲。
//! 共享缓冲仍需 UI 线程贴图；只有图层模式独立上屏。
//!
//! 什么场景用哪种（决策三的那张表；判定在 `layer.rs`）：
//!
//! | 场景 | 输出 |
//! |---|---|
//! | Windows / Linux | 共享纹理（出帧独立，最终贴图仍在 UI）。播放区下面可以留空时（条件同 Android 的图层）拆成视频与叠加层两份，UI 直接画进窗口，见 `layer_desktop.rs` 与 [`Pipeline::split_frame`] |
//! | Android API 24–25，或缺 `EGL_ANDROID_get_native_client_buffer` 等扩展 | 回调内（整段会话；没有 AHardwareBuffer 就没法跨线程交帧） |
//! | Android / Apple：播放区位置 / 尺寸 200 ms 内变过（滚动、转场、全屏切换、转屏、进出画中画） | 共享缓冲 |
//! | Android / Apple：宿主页面没声明可挖洞（`VideoPlayer.layer-ok`：详情页宽屏跟着占位滚、直播间非全屏），或播放区带圆角 | 共享缓冲 |
//! | Android / Apple：出图工具（`KK_PLAYER_PROBE` / `KK_SCROLL` / `KK_SNAPSHOT` / `KK_PLAY_STEPS` 中的 probe） | 共享缓冲 |
//! | Android：后台、SurfaceView 表面没建好、图层还没在新位置上出够帧 | 共享缓冲 |
//! | Android / Apple：其余（位置稳定，且宿主声明可挖洞：全屏、竖屏详情页顶部的播放器、直播间全屏） | 图层 |
//!
//! Apple 在后台无 PiP 时停止 GL；位置不稳、图层未就绪时仍用共享缓冲。
//! macOS 普通详情页的圆角播放器仍用共享缓冲，全屏走图层。
//!
//! 宿主截图入口先经 `prepare_snapshot` 切回共享缓冲，再调用 `Window::take_snapshot`。
//! Apple 探针是 Metal 离屏快照，不是实际窗口的 framebuffer 读回。
//!
//! 进来的只有值：mpv 播放器句柄（只读属性）、弹幕与字幕这一帧的快照（[`Overlay`]）、
//! 超分是否挂着放大类着色器。调用方负责 render context 的创建（它的
//! `on_update` 要通知宿主重画）与超分设置（要读宿主的存储）。

use std::ffi::{CStr, c_void};

use player_interp::Plan as InterpPlan;

use super::danmaku_gl::DanmakuGl;
use super::interp::InterpHost;
use super::mpv::{MpvCore, MpvRender};

/// GL 函数解析（当前上下文的 `getProcAddress`）。
pub(super) type Loader<'a> = &'a dyn Fn(&CStr) -> *const c_void;

/// 输出端：两张轮换的输出纹理加一张底图（弹幕显示时视频先画底图）。
pub(super) trait Output {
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

/// 这一帧要画的叠加层：弹幕（#789）与字幕（#889）。两者至少有一个。
pub(super) struct Overlay {
    /// 未知或旋转片源不应用服务端轮廓，避免错误坐标覆盖。
    pub video_size: Option<(u32, u32)>,
    /// 弹幕；关着或画中画要求藏弹幕时 `None`。
    pub scene: Option<crate::danmaku_overlay::Scene>,
    /// 字幕；没挂字幕时 `None`。画中画藏弹幕时字幕照画。
    pub subtitle: Option<crate::subtitle_overlay::SubtitleFeed>,
    /// 画的这一刻（字幕按它查当前句）。
    pub now: std::time::Instant,
    /// 逻辑 → 物理像素。
    pub scale: f32,
    /// 叠加层顶边在纹理里的位置（逻辑像素，见 `danmaku_overlay::place`）。
    pub offset_y: f32,
}

impl Overlay {
    /// 弹幕快照（连同叠加层的逻辑高度）与字幕快照拼成这一帧的叠加层；两者
    /// 都没有时 `None`（视频直接画进输出纹理）。`surface_height`：播放区（纹理）
    /// 的逻辑高度，叠加层竖直居中于其中。
    pub(super) fn new(
        danmaku: Option<(crate::danmaku_overlay::Scene, f32)>,
        subtitle: Option<crate::subtitle_overlay::SubtitleFeed>,
        now: std::time::Instant,
        scale: f32,
        surface_height: f32,
    ) -> Option<Self> {
        if danmaku.is_none() && subtitle.is_none() {
            return None;
        }
        let view_height = danmaku
            .as_ref()
            .map(|(_, h)| *h)
            .or_else(|| subtitle.as_ref().map(|f| f.view.1))
            .unwrap_or(0.0);
        let offset_y = if view_height > 0.0 {
            (surface_height - view_height) / 2.0
        } else {
            0.0
        };
        Some(Self {
            video_size: None,
            scene: danmaku.map(|(s, _)| s),
            subtitle,
            now,
            scale,
            offset_y,
        })
    }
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
    /// 正在拆层出帧且叠加层有内容（[`Pipeline::split_frame`]）。
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    danmaku_split: bool,
}

/// 拆层出帧的一帧：视频没有新画面时 `video` 是 `None`，沿用上一张。
#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(super) struct Split<F> {
    pub video: Option<F>,
    pub overlay: Option<super::danmaku_gl::DrawList>,
}

/// 一帧的输入。
pub(super) struct FrameInput<'a> {
    pub player: &'a MpvCore,
    /// 弹幕显示中就给这一帧的快照（播放器就绪、画中画没要求藏、弹幕开着）。
    pub overlay: Option<Overlay>,
    /// 放大类着色器（Anime4K）挂在 mpv 上：插帧的槽要按窗口放大才能让它们生效。
    pub upscale_shaders: bool,
    pub loader: Loader<'a>,
}

impl<T: Output> Pipeline<T> {
    pub(super) fn new(interp: InterpHost, danmaku: DanmakuGl) -> Self {
        Self {
            render: None,
            surface: None,
            surface_size: (0, 0),
            force_render: false,
            interp,
            danmaku,
            danmaku_layered: false,
            #[cfg(any(target_os = "windows", target_os = "linux"))]
            danmaku_split: false,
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
        let mut overlay = input.overlay;
        if let Some(o) = &mut overlay {
            o.video_size = bili_domain::danmaku_mask::supported_video_size(
                input.player.video_size(),
                input.player.video_rotation(),
            );
        }
        let overlay = self.sync_layered(overlay, input.loader);
        #[cfg(any(target_os = "windows", target_os = "linux"))]
        {
            self.danmaku_split = false;
        }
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
        } else if !self.danmaku.needs_compose(&overlay) {
            return None;
        }
        compose(surface, &mut self.danmaku, &overlay, (w, h))
    }

    /// 视频与叠加层分开交：视频直接画进输出纹理，叠加层只备料，由宿主贴进窗口
    /// （`danmaku_gl::WindowPainter`）。比 [`Self::frame`] 每次少一遍整屏拷贝；
    /// 只有弹幕在动时本线程不做任何 GPU 工作。没有新东西时 `None`。
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    pub(super) fn split_frame(&mut self, input: FrameInput<'_>) -> Option<Split<T::Frame>> {
        let FrameInput {
            player,
            mut overlay,
            upscale_shaders,
            loader,
        } = input;
        if let Some(o) = &mut overlay {
            o.video_size = bili_domain::danmaku_mask::supported_video_size(
                player.video_size(),
                player.video_rotation(),
            );
            self.danmaku.observe(o);
        }
        if std::mem::take(&mut self.danmaku_layered) {
            // 从合成方式换过来：视频在底图里，输出纹理要重画一张。小图照用。
            self.surface.as_mut()?.drop_base();
            self.force_render = true;
        }
        let overlay = overlay.filter(|_| self.danmaku.ensure_gl(loader));
        let split = overlay.is_some();
        let changed = split != self.danmaku_split;
        self.danmaku_split = split;
        if changed && !split {
            self.danmaku.release();
        }
        let size = self.surface_size;
        let video = if self.interp.engaged() {
            self.interp_frame(player, loader, upscale_shaders, None)
        } else {
            let render = self.render.as_ref()?;
            let new_frame = render.has_new_frame();
            let surface = self.surface.as_mut()?;
            if new_frame || std::mem::take(&mut self.force_render) {
                logged(surface.draw(size.0, size.1, |fbo| {
                    render.render(fbo.unsigned_abs(), size.0, size.1, loader)
                }))
            } else {
                None
            }
        };
        let moved = overlay
            .as_ref()
            .is_some_and(|o| self.danmaku.needs_compose(o));
        if video.is_none() && !moved && !changed {
            return None;
        }
        // 视频换了一张也要重新备料：交出去的每一帧都带着自己的叠加层。
        let overlay = overlay.and_then(|o| logged(self.danmaku.prepare(size, &o)));
        Some(Split { video, overlay })
    }

    /// 弹幕显示与否变了时切换出帧方式（见 [`Self::danmaku_layered`]）；返回
    /// 这一帧真要贴的弹幕（GL 侧建不起来时不贴，视频照常）。
    fn sync_layered(&mut self, overlay: Option<Overlay>, loader: Loader<'_>) -> Option<Overlay> {
        let surface = self.surface.as_mut()?;
        let danmaku = &mut self.danmaku;
        if let Some(o) = &overlay {
            danmaku.observe(o);
        }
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
        player: &MpvCore,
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
        if !video && !self.danmaku.needs_compose(overlay) {
            return None;
        }
        compose(self.surface.as_mut()?, &mut self.danmaku, overlay, size)
    }
}

fn logged<R>(result: Result<R, String>) -> Option<R> {
    result.map_err(|e| eprintln!("[player] {e}")).ok()
}

/// 底图连同弹幕合成进下一张输出纹理。
fn compose<T: Output>(
    surface: &mut T,
    danmaku: &mut DanmakuGl,
    overlay: &Overlay,
    size: (u32, u32),
) -> Option<T::Frame> {
    let base = surface.base_texture()?;
    logged(surface.draw(size.0, size.1, |fbo| {
        danmaku.compose(fbo, size, base, overlay)
    }))
}
