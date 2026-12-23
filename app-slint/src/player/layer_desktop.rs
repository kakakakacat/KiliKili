//! Windows / Linux 的 UI 接线：导入共享纹理（#784）。没有原生系统图层。
//!
//! 画法有两种，每一帧现定：
//!
//! - 宿主页面声明播放区下面可以留空（`VideoPlayer.layer-ok`：全屏、竖屏详情页
//!   顶部、直播间全屏）且没有圆角时，在 `BeforeRendering` 里把视频与弹幕直接画进
//!   窗口，Slint 接着画上面的控件。播放区让开的办法与 Android 的系统图层相同
//!   （`Player.hole`），区别是「洞」里的画面就在同一个窗口里，所以不用等位置稳定。
//!   femtovg 在回调之前已经清过屏，也没有局部重画，每帧都要画一次；
//! - 其余情况交成 `Player.frame`，由 Slint 贴图（圆角、滚动裁切都归它）。
//!
//! 直接画省掉「合成进输出纹理」与「Slint 贴整屏纹理」两遍（#1049：平板 GPU 上
//! 每帧约省 8 ms）。
use super::render_thread::{Handle, Importer, Inputs, OverlayParams};
use super::{Core, physical_size};
use crate::{AppWindow, Player, PlayerPhase};
use slint::ComponentHandle;
use slint::winit_030::WinitWindowAccessor;

pub(super) struct ThreadVideo {
    pub handle: Handle,
    importer: Option<Importer>,
    background: bool,
    /// 播放区可见范围、视频纹理的竖直范围（逻辑坐标），宿主允许直接画时才有。
    direct: Option<([f32; 4], [f32; 2])>,
}
pub(super) fn spawn(setting: player_interp::Setting) -> Option<ThreadVideo> {
    match Handle::spawn(setting) {
        Ok(handle) => Some(ThreadVideo {
            handle,
            importer: None,
            background: false,
            direct: None,
        }),
        Err(e) => {
            eprintln!("[player] 桌面渲染线程启动失败：{e}");
            None
        }
    }
}
pub(super) fn geometry(c: &mut Core, rect: [f32; 4], surface: [f32; 2], allowed: bool) {
    if let Some(t) = c.thread.as_mut() {
        t.direct = allowed.then_some((rect, surface));
    }
}
pub(super) fn sync_inputs(c: &mut Core) {
    let Some(app) = c.app.upgrade() else { return };
    let Some(t) = c.thread.as_mut() else { return };
    let scale = app.window().scale_factor();
    let p = app.global::<Player>();
    t.handle.set_inputs(Inputs {
        size: physical_size(c.surface_logical, scale),
        has_source: c.plan.is_some() || c.live,
        upscale_shaders: c.upscale_applied.is_some_and(|p| !p.shaders.is_empty()),
        overlay: (p.get_phase() == PlayerPhase::Ready).then_some(OverlayParams {
            scale,
            surface_height: c.surface_logical.1,
            danmaku: !p.get_pip_hide_danmaku(),
        }),
        draw_allowed: !t.background,
        split: t.direct.is_some() && t.importer.as_ref().is_some_and(Importer::can_paint),
        refresh_hz: app
            .window()
            .with_winit_window(|w| {
                w.current_monitor()
                    .and_then(|m| m.refresh_rate_millihertz())
                    .map(|hz| hz as f32 / 1000.0)
            })
            .flatten(),
    });
    if t.handle.render_ready() {
        super::sync_upscale(c);
    }
}
/// `paint_gl`：同一个上下文的另一份函数表，给直接画进窗口的那套程序用。
pub(super) fn setup(c: &mut Core, gl: glow::Context, paint_gl: glow::Context) {
    let Some(app) = c.app.upgrade() else { return };
    match super::desktop_context::Pending::capture(&app) {
        Ok(pending) => {
            c.single_pass_gpu = super::gl_desktop::single_pass_gpu(&gl);
            if let Some(t) = c.thread.as_mut() {
                let painter = super::danmaku_gl::WindowPainter::new(paint_gl)
                    .map_err(|e| eprintln!("[player] 不能直接画进窗口，改由界面贴图：{e}"))
                    .ok();
                t.importer = Some(t.handle.importer(gl, painter));
                t.handle.initialize(pending);
            }
        }
        Err(e) => {
            super::fail(c, format!("建不了桌面共享 GL 上下文：{e}"));
            failed(c);
        }
    }
}
pub(super) fn before_rendering(c: &mut Core, app: &AppWindow) -> Option<slint::Image> {
    let t = c.thread.as_mut()?;
    t.handle.redraw_taken();
    let importer = t.importer.as_mut()?;
    // 直接画的时候也照样更新 `Player.frame`（那时它不显示）：播放区一不满足条件
    // 就立刻有图可贴；别处把它清空（换视频、关闭）也当作「没有画面」。
    let image = importer.take_latest();
    let p = app.global::<Player>();
    let shown = image.is_some() || p.get_frame().size().width > 0;
    let direct = t.direct.filter(|_| shown).is_some_and(|(rect, surface)| {
        let scale = app.window().scale_factor();
        let (clip, surface) = window_rects(rect, surface, scale);
        let height = i32::try_from(app.window().size().height).unwrap_or(0);
        let painted = importer.paint(surface, clip, height);
        if painted {
            // 洞的位置给窗口底色与晕染绕开用（逻辑像素）。
            p.set_hole_x(clip[0] as f32 / scale);
            p.set_hole_y(clip[1] as f32 / scale);
            p.set_hole_width(clip[2] as f32 / scale);
            p.set_hole_height(clip[3] as f32 / scale);
        }
        painted
    });
    if p.get_hole() != direct {
        if super::log_enabled() {
            println!("[player] 视频直接画进窗口={direct}");
        }
        p.set_hole(direct);
    }
    image
}
/// 逻辑坐标的可见范围与视频纹理竖直范围 → 窗口物理像素（左上原点）的
/// `[x, y, 宽, 高]`：先可见的那块，再整张纹理铺的那块。按边取整，相邻两块不留缝。
fn window_rects([x, y, w, h]: [f32; 4], [sy, sh]: [f32; 2], scale: f32) -> ([i32; 4], [i32; 4]) {
    let px = |v: f32| (v * scale).round() as i32;
    let edges = |y: f32, h: f32| [px(x), px(y), px(x + w) - px(x), px(y + h) - px(y)];
    (edges(y, h), edges(sy, sh))
}
pub(super) fn after_rendering(c: &mut Core) {
    if let Some(i) = c.thread.as_mut().and_then(|t| t.importer.as_mut()) {
        i.after_rendering();
    }
}
pub(super) fn teardown(c: &mut Core) {
    if let Some(app) = c.app.upgrade() {
        app.global::<Player>().set_frame(slint::Image::default());
        app.global::<Player>().set_hole(false);
    }
    if let Some(t) = c.thread.as_mut() {
        if let Some(mut i) = t.importer.take() {
            i.teardown();
        }
        t.handle.reset();
    }
}
pub(super) fn close(c: &mut Core) {
    if let Some(app) = c.app.upgrade() {
        app.global::<Player>().set_hole(false);
    }
    if let Some(t) = c.thread.as_mut() {
        // 下次打开时播放区会重新报位置。
        t.direct = None;
        t.handle.suspend(true);
    }
}
pub(super) fn set_background(c: &mut Core, on: bool) {
    if let Some(t) = c.thread.as_mut() {
        t.background = on;
        t.handle.suspend(on);
    }
}
pub(super) fn render_ready(c: &mut Core) {
    c.upscale_applied = None;
    super::flush_open(c);
    super::sync_upscale(c);
}
pub(super) fn failed(c: &mut Core) {
    // 工作线程自身异常时已经释放自己的 GL；初始化失败时仍需 Reset 释放可能的旧输出。
    teardown(c);
    c.thread = None;
}
pub(super) fn prepare_snapshot(_c: &mut Core) {}

#[cfg(test)]
mod tests {
    use super::window_rects;

    #[test]
    fn window_rects_round_edges_not_sizes() {
        // 全屏：可见范围与纹理相同。
        assert_eq!(
            window_rects([0.0, 0.0, 576.0, 332.1], [0.0, 332.1], 10.0 / 3.0),
            ([0, 0, 1920, 1107], [0, 0, 1920, 1107])
        );
        // 竖屏滚动头部把播放器裁矮：纹理保持展开尺寸，上下各多出一截。
        assert_eq!(
            window_rects([0.0, 100.0, 360.0, 100.0], [50.0, 200.0], 2.0),
            ([0, 200, 720, 200], [0, 100, 720, 400])
        );
    }
}
