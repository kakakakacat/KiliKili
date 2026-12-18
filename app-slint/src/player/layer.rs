//! Android 渲染线程的 UI 线程这一侧（ADR-017 决策三、四，#784）：什么时候用
//! 图层、什么时候用共享缓冲，挖洞，以及把每帧的输入交给渲染线程。
//!
//! 线程那半在 `render_thread.rs`；这里只在 UI 线程上跑，可以碰 [`Core`] 与 Slint。
//!
//! ## 图层还是共享缓冲（决策三那张表的 Android 部分，见 `pipeline.rs` 模块文档）
//!
//! 播放区的位置与尺寸由 `VideoPlayer` 的 change handler 报上来（[`geometry`]）。
//! Slint 在 `draw_contents` 开头先跑 change handler、再调 `BeforeRendering`，所以
//! **这一帧的位置在这一帧画之前就到了**：位置一变，当帧就回到共享缓冲，图层
//! 来不及跟也不会错位地露出来。位置连续 [`SETTLE`] 没变、宿主页面声明这里能
//! 挖洞（`allowed`）时才请求图层：Java 把 SurfaceView 挪过去，渲染线程往上面
//! 出够帧（`render_thread` 的就绪条件），之后的 `BeforeRendering` 才挖洞。
//!
//! ## 挖洞（决策四）
//!
//! Skia 在 `BeforeRendering` 之前已经用窗口底色清过屏（`i-slint-renderer-skia`
//! 1.19 `render_components_to_canvas`：特意先清屏、再调回调，「让回调自己画
//! 背景」），这里把播放区那块再清成透明，Slint 接着画上面的控件；Android 上
//! Skia 不做局部重画（`use_partial_rendering` 恒假），每帧都是整窗，不会有没
//! 重画的控件被清掉。窗口格式由 `MainActivity` 改成半透明，系统合成器把窗口
//! 叠到 SurfaceView 上。挖洞期间播放区**下面**不能再有不透明的东西：
//! `VideoPlayer` 的黑底、详情页的占位（`PlayerSlot`）等都看 `Player.hole`。

use std::time::Duration;

use slint::ComponentHandle;

use super::render_thread::{Handle, Importer, Inputs, LayerTarget, OverlayParams};
use super::{Core, physical_size};
use crate::{AppWindow, Player, PlayerPhase};

/// 播放区位置多久不变才算稳定、改用图层。滚动、转场、全屏切换的动画帧
/// 间隔都在一帧左右，200 ms 内没再变基本就是停下了；再长，滚完之后要多等
/// 一会儿才脱离 UI 线程。
const SETTLE: Duration = Duration::from_millis(200);

/// 播放区在窗口里的位置（物理像素，左上原点）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Geometry {
    /// 可见的那块（挖洞的范围）：x, y, 宽, 高。
    hole: [i32; 4],
    /// 视频纹理的那块（SurfaceView 的位置与缓冲尺寸）。竖屏详情页的滚动头部
    /// 把播放器裁矮时，纹理保留展开尺寸、竖直居中，比可见那块高。
    surface: [i32; 4],
    /// 宿主页面声明这里可以挖洞（`VideoPlayer.layer-ok`）。
    allowed: bool,
}

/// 保留原始逻辑坐标，跨显示器变更缩放时重新换算，不能从已取整像素反推。
#[derive(Clone, Copy)]
struct Layout {
    rect: [f32; 4],
    surface: [f32; 2],
    allowed: bool,
}

pub(super) struct ThreadVideo {
    pub handle: Handle,
    /// Slint 的 GL 上下文在时才有（`RenderingSetup` 建、`RenderingTeardown` 删）。
    pub importer: Option<Importer>,
    geometry: Option<Geometry>,
    layout: Option<Layout>,
    scale: f32,
    /// 第 [`Self::seq`] 次图层请求时的位置；位置一变就清掉。
    target: Option<Geometry>,
    seq: u64,
    /// `Player.hole` 当前的值。
    hole: bool,
    background: bool,
    /// Java 那边的 SurfaceView 在显示。
    shown: bool,
    timer: slint::Timer,
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    layer_available: bool,
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    requested_at: Option<std::time::Instant>,
}

/// 起渲染线程；这台机器走不了时打一行原因，播放器走「回调内」。
pub(super) fn spawn(setting: player_interp::Setting) -> Option<ThreadVideo> {
    match Handle::spawn(setting) {
        Ok(handle) => {
            println!("[player] 视频走独立渲染线程（ADR-017）");
            Some(ThreadVideo {
                handle,
                importer: None,
                geometry: None,
                layout: None,
                scale: 1.0,
                target: None,
                seq: 0,
                hole: false,
                background: false,
                shown: false,
                timer: slint::Timer::default(),
                #[cfg(any(target_os = "ios", target_os = "macos"))]
                layer_available: false,
                #[cfg(any(target_os = "ios", target_os = "macos"))]
                requested_at: None,
            })
        }
        Err(e) => {
            #[cfg(target_os = "android")]
            println!("[player] 视频走渲染回调（独立渲染线程不可用：{e}）");
            #[cfg(any(target_os = "ios", target_os = "macos"))]
            eprintln!("[player] Apple 视频渲染线程不可用：{e}");
            None
        }
    }
}

/// 出图工具读窗口 framebuffer / 截整窗，图层里的视频不在那里面：一律共享缓冲
/// （ADR-017 决策三）。
fn force_buffer() -> bool {
    std::env::var_os("KK_PLAYER_PROBE").is_some()
        || std::env::var_os("KK_SCROLL").is_some()
        || std::env::var_os("KK_SNAPSHOT").is_some()
        || std::env::var("KK_PLAY_STEPS").is_ok_and(|v| {
            super::steps::parse(&v)
                .iter()
                .any(|(_, step)| matches!(step, super::steps::Step::Probe(_)))
        })
}

/// `Player.layer-geometry`：播放区的逻辑位置 `(x, y, 宽, 高)`、视频纹理的竖直
/// 范围 `(y, 高)`，以及宿主是否允许挖洞。
pub(super) fn geometry(c: &mut Core, rect: [f32; 4], surface: [f32; 2], allowed: bool) {
    let Some(app) = c.app.upgrade() else { return };
    let scale = app.window().scale_factor();
    let Some(t) = c.thread.as_mut() else { return };
    t.layout = Some(Layout {
        rect,
        surface,
        allowed,
    });
    let scale_changed = t.scale != scale;
    t.scale = scale;
    let px = |v: f32| (v * scale).round() as i32;
    let edges = |x: f32, y: f32, w: f32, h: f32| {
        let (x0, y0) = (px(x), px(y));
        [x0, y0, px(x + w) - x0, px(y + h) - y0]
    };
    let g = Geometry {
        hole: edges(rect[0], rect[1], rect[2], rect[3]),
        surface: edges(rect[0], surface[0], rect[2], surface[1]),
        allowed,
    };
    if t.geometry == Some(g) && !scale_changed {
        return;
    }
    t.geometry = Some(g);
    if t.target.take().is_some() {
        t.handle.set_layer(None);
    }
    rearm(t);
}

fn rescale(c: &mut Core, scale: f32) {
    let layout = c
        .thread
        .as_ref()
        .filter(|t| t.scale != scale)
        .and_then(|t| t.layout);
    if let Some(layout) = layout {
        // 缩放变化未必改变 Slint 逻辑布局，不会再次触发 geometry 回调；当帧先
        // 回共享缓冲，重新稳定后按新缩放设置系统层，避免跨屏时位置或裁切翻倍。
        geometry(c, layout.rect, layout.surface, layout.allowed);
    }
}

fn rearm(t: &mut ThreadVideo) {
    let usable = t
        .geometry
        .is_some_and(|g| g.allowed && g.surface[2] > 0 && g.surface[3] > 0);
    if !usable || t.background || force_buffer() {
        t.timer.stop();
        return;
    }
    // 重新计时：最后一次变化之后满 SETTLE 才算停下。
    t.timer.start(slint::TimerMode::SingleShot, SETTLE, || {
        super::with_core(settled);
    });
}

/// 位置停下来了：请求图层。
fn settled(c: &mut Core) {
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    let scale = app_scale(c);
    let Some(t) = c.thread.as_mut() else { return };
    let Some(g) = t.geometry else { return };
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    if !t.layer_available {
        return;
    }
    if !g.allowed || t.background || t.target == Some(g) {
        return;
    }
    let (Ok(w), Ok(h)) = (u32::try_from(g.surface[2]), u32::try_from(g.surface[3])) else {
        return;
    };
    t.seq += 1;
    t.target = Some(g);
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    {
        t.requested_at = Some(std::time::Instant::now());
    }
    t.shown = true;
    if super::log_enabled() {
        println!(
            "[player] 请求视频图层 seq={} surface={:?}",
            t.seq, g.surface
        );
    }
    #[cfg(target_os = "android")]
    crate::android_host::set_video_layer(t.seq, g.surface);
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    apple_set_layer(t.seq, g.surface, scale);
    t.handle.set_layer(Some(LayerTarget {
        seq: t.seq,
        size: (w, h),
    }));
}

/// 进出后台。后台时 SurfaceView 的表面会被系统收走，回来后重新请求一次。
pub(super) fn set_background(c: &mut Core, background: bool) {
    let Some(t) = c.thread.as_mut() else { return };
    t.background = background;
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    t.handle.suspend(background);
    // 播放时后台音频时钟仍在走；重新挂层不能用退后台前的旧画面充当首帧。
    // 暂停时位置不变，保留静帧，避免回来只剩黑屏。
    #[cfg(target_os = "ios")]
    if background
        && matches!(
            c.last_state,
            super::PlaybackState::Playing | super::PlaybackState::Buffering
        )
    {
        t.handle.clear_latest();
    }
    if background {
        t.timer.stop();
        if t.target.take().is_some() {
            t.handle.set_layer(None);
        }
    } else {
        rearm(t);
    }
}

/// PiP 或系统媒体界面回到原窗口时，直接复用最新几何，不等稳定布局的计时器。
#[cfg(target_os = "ios")]
pub(super) fn restore_ios_output(c: &mut Core) {
    if force_buffer() {
        return;
    }
    if let Some(t) = c.thread.as_mut() {
        if t.background {
            return;
        }
        t.timer.stop();
    }
    settled(c);
}

/// 播放器关了：收起 SurfaceView。
pub(super) fn close(c: &mut Core) {
    let Some(t) = c.thread.as_mut() else { return };
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    {
        t.handle.suspend(true);
        t.handle.clear_latest();
    }
    t.timer.stop();
    t.geometry = None;
    t.layout = None;
    if t.target.take().is_some() {
        t.handle.set_layer(None);
    }
    if std::mem::take(&mut t.shown) {
        #[cfg(target_os = "android")]
        crate::android_host::hide_video_layer();
        #[cfg(any(target_os = "ios", target_os = "macos"))]
        apple_set_layer(0, [0; 4], 1.0);
    }
}

/// 每次处理完 UI 线程上的事（`with_core` 之后）把渲染线程要的输入对一遍；
/// 没变就不发。
pub(super) fn sync_inputs(c: &mut Core) {
    #[cfg(target_os = "ios")]
    super::pip_timeline(c);
    let Some(app) = c.app.upgrade() else { return };
    let scale = app.window().scale_factor();
    rescale(c, scale);
    let Some(t) = c.thread.as_mut() else { return };
    let p = app.global::<Player>();
    #[cfg(target_os = "ios")]
    if t.handle.render_ready() {
        crate::ios_host::pip_ensure();
    }
    let shown = p.get_phase() == PlayerPhase::Ready;
    // 画中画只藏弹幕，字幕照画（#889：字幕画进输出帧，小窗里也要看得到）。
    let danmaku = !p.get_pip_hide_danmaku();
    #[cfg(target_os = "ios")]
    let danmaku = danmaku && !crate::ios_host::pip_active();
    t.handle.set_inputs(Inputs {
        #[cfg(target_os = "macos")]
        draw_allowed: !t.background,
        #[cfg(target_os = "ios")]
        draw_allowed: !t.background && crate::ios_host::may_draw(),
        #[cfg(target_os = "ios")]
        max_fps: crate::ios_host::screen_max_fps(),
        #[cfg(target_os = "macos")]
        max_fps: 120.0,
        #[cfg(target_os = "ios")]
        pip_ready: crate::ios_host::pip_ensure(),
        #[cfg(target_os = "macos")]
        pip_ready: false,
        size: physical_size(c.surface_logical, scale),
        has_source: c.plan.is_some() || c.live,
        upscale_shaders: c.upscale_applied.is_some_and(|p| !p.shaders.is_empty()),
        overlay: shown.then_some(OverlayParams {
            scale,
            surface_height: c.surface_logical.1,
            danmaku,
        }),
    });
    if t.handle.render_ready() {
        super::sync_upscale(c);
    }
}

/// `RenderingSetup`：Slint 的 GL 上下文建好了。
#[cfg(target_os = "android")]
pub(super) fn setup(c: &mut Core, gl: glow::Context) {
    if let Some(t) = c.thread.as_mut() {
        t.importer = Some(t.handle.importer(gl));
    }
}

/// `RenderingTeardown`：Slint 的 GL 上下文要没了（仍 current）。
pub(super) fn teardown(c: &mut Core) {
    if let Some(t) = c.thread.as_mut()
        && let Some(mut importer) = t.importer.take()
    {
        importer.teardown();
    }
}

/// `BeforeRendering`：定这一帧挖不挖洞；不挖就拿共享缓冲里最新的一帧。
pub(super) fn before_rendering(c: &mut Core, app: &AppWindow) -> Option<slint::Image> {
    rescale(c, app.window().scale_factor());
    let t = c.thread.as_mut()?;
    t.handle.redraw_taken();
    let hole = t.target.is_some() && t.target == t.geometry && t.handle.layer_ready(t.seq);
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    if !hole
        && t.target.is_some()
        && t.requested_at
            .is_some_and(|at| at.elapsed() >= Duration::from_secs(2))
    {
        // 显示队列失败不能让暂停的视频永久重复提交、催 UI 重画；当前表面改用共享缓冲。
        t.target = None;
        t.layer_available = false;
        t.handle.set_layer(None);
        apple_set_layer(0, [0; 4], 1.0);
        eprintln!("[player] 系统视频图层未就绪，使用共享缓冲");
    }
    let p = app.global::<Player>();
    if hole {
        t.handle.set_ui_wants_frames(false);
        let importer = t.importer.as_mut()?;
        if let Some(g) = t.target {
            #[cfg(target_os = "android")]
            let height = i32::try_from(app.window().size().height).unwrap_or(0);
            #[cfg(target_os = "android")]
            clear_hole(importer.gl(), g.hole, height);
            #[cfg(not(target_os = "android"))]
            let _ = g;
        }
        if !t.hole {
            if super::log_enabled() {
                println!("[player] 视频切到系统图层 seq={}", t.seq);
            }
            t.hole = true;
            importer.release_held();
            if let Some(g) = t.target {
                // 洞的位置给垫在整窗底下的 `CanvasWash` 绕开用（逻辑像素）。
                let scale = app.window().scale_factor();
                let [x, y, w, h] = g.hole.map(|v| v as f32 / scale);
                p.set_hole_x(x);
                p.set_hole_y(y);
                p.set_hole_width(w);
                p.set_hole_height(h);
            }
            p.set_hole(true);
            p.set_frame(slint::Image::default());
        }
        return None;
    }
    t.handle.set_ui_wants_frames(true);
    if t.hole {
        if super::log_enabled() {
            println!("[player] 视频切回共享缓冲");
        }
        t.hole = false;
        p.set_hole(false);
    }
    t.importer.as_mut()?.take_latest()
}

/// `AfterRendering`：这一帧用完的共享缓冲还回去。
pub(super) fn after_rendering(c: &mut Core) {
    if let Some(importer) = c.thread.as_mut().and_then(|t| t.importer.as_mut()) {
        importer.after_rendering();
    }
}

/// 把窗口 framebuffer 上播放区那块清成透明（GL 的原点在左下）。
#[cfg(target_os = "android")]
#[allow(unsafe_code)]
fn clear_hole(gl: &glow::Context, [x, y, w, h]: [i32; 4], window_height: i32) {
    use glow::HasContext;
    if w <= 0 || h <= 0 {
        return;
    }
    super::gl::with_slint_state(gl, |gl| {
        // SAFETY: 渲染回调里，Slint 的上下文 current、窗口 framebuffer 绑着；
        // 剪裁、清屏色由 `with_slint_state` 存还。
        unsafe {
            gl.enable(glow::SCISSOR_TEST);
            gl.scissor(x, window_height - y - h, w, h);
            gl.color_mask(true, true, true, true);
            gl.clear_color(0.0, 0.0, 0.0, 0.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
        }
    });
}

/// 渲染线程说 render context 建好了：这之后才能 `loadfile`（ADR-004 决策三）。
pub(super) fn render_ready(c: &mut Core) {
    // #637：新 render context 不能沿用旧上下文的已应用缓存。
    c.upscale_applied = None;
    super::flush_open(c);
    super::sync_upscale(c);
}

#[cfg(any(target_os = "ios", target_os = "macos"))]
fn app_scale(c: &Core) -> f32 {
    c.app
        .upgrade()
        .map_or(1.0, |app| app.window().scale_factor())
}

#[cfg(any(target_os = "ios", target_os = "macos"))]
#[allow(unsafe_code)]
fn apple_set_layer(seq: u64, rect: [i32; 4], scale: f32) {
    let [x, y, w, h] = rect.map(|v| v as f32 / scale);
    // SAFETY: 几何更新只在 UI 线程，参数均按值传递。
    unsafe { super::apple_native::kk_apple_layer_set(seq, x, y, w, h) };
}

#[cfg(any(target_os = "ios", target_os = "macos"))]
#[allow(unsafe_code)]
pub(super) fn setup(c: &mut Core, device: slint::wgpu_30::wgpu::Device) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use slint::winit_030::WinitWindowAccessor;
    let Some(app) = c.app.upgrade() else {
        return;
    };
    let mut available = false;
    app.window().with_winit_window(|w| {
        let Ok(handle) = w.window_handle() else {
            return;
        };
        let view = match handle.as_raw() {
            RawWindowHandle::AppKit(h) => h.ns_view.as_ptr(),
            RawWindowHandle::UiKit(h) => h.ui_view.as_ptr(),
            _ => return,
        };
        // SAFETY: 句柄属于当前窗口；原生层只在 UI 线程挂树。
        available = unsafe { super::apple_native::kk_apple_layer_setup(view) } == 0;
        if !available {
            eprintln!("[player] 找不到 Metal 图层，使用共享缓冲");
        }
    });
    if let Some(t) = c.thread.as_mut() {
        t.importer = Some(t.handle.importer(device));
        t.layer_available = available;
        rearm(t);
    } else {
        super::fail(c, "Apple 视频渲染线程不可用，请查看日志".into());
    }
}

/// 线程退出后不能再向死的句柄发请求，也不能留下透明洞和最后一张视频。
#[cfg(any(target_os = "ios", target_os = "macos"))]
pub(super) fn failed(c: &mut Core) {
    apple_set_layer(0, [0; 4], 1.0);
    c.thread = None;
    if let Some(app) = c.app.upgrade() {
        app.global::<Player>().set_hole(false);
        app.global::<Player>().set_frame(slint::Image::default());
    }
}

/// 宿主截图入口先撤掉洞；随后 take_snapshot 的渲染回调会取最新共享缓冲。
/// 截图是同步的，恢复图层的稳定计时只会在截图返回后继续派发。
pub(super) fn prepare_snapshot(c: &mut Core) {
    let Some(app) = c.app.upgrade() else {
        return;
    };
    let Some(t) = c.thread.as_mut() else {
        return;
    };
    if t.target.take().is_some() {
        t.handle.set_layer(None);
    }
    t.hole = false;
    app.global::<Player>().set_hole(false);
    t.handle.set_ui_wants_frames(true);
    rearm(t);
}
