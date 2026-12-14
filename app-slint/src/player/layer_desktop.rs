//! Windows / Linux 的 UI 接线：只导入共享纹理，保留现有圆角、控件与截图。
//! 本切片没有原生系统图层，不挖洞，也不启动图层位置稳定计时器（#784）。
use super::render_thread::{Handle, Importer, Inputs, OverlayParams};
use super::{Core, physical_size};
use crate::{AppWindow, Player, PlayerPhase};
use slint::ComponentHandle;
use slint::winit_030::WinitWindowAccessor;

pub(super) struct ThreadVideo {
    pub handle: Handle,
    importer: Option<Importer>,
    background: bool,
}
pub(super) fn spawn(setting: player_interp::Setting) -> Option<ThreadVideo> {
    match Handle::spawn(setting) {
        Ok(handle) => Some(ThreadVideo {
            handle,
            importer: None,
            background: false,
        }),
        Err(e) => {
            eprintln!("[player] 桌面渲染线程启动失败：{e}");
            None
        }
    }
}
pub(super) fn geometry(_c: &mut Core, _rect: [f32; 4], _surface: [f32; 2], _allowed: bool) {}
pub(super) fn sync_inputs(c: &mut Core) {
    let Some(app) = c.app.upgrade() else { return };
    let Some(t) = c.thread.as_mut() else { return };
    let scale = app.window().scale_factor();
    let p = app.global::<Player>();
    t.handle.set_inputs(Inputs {
        size: physical_size(c.surface_logical, scale),
        has_source: c.plan.is_some() || c.live,
        upscale_shaders: c.upscale_applied.is_some_and(|p| !p.shaders.is_empty()),
        overlay: (p.get_phase() == PlayerPhase::Ready && !p.get_pip_hide_danmaku()).then_some(
            OverlayParams {
                scale,
                surface_height: c.surface_logical.1,
            },
        ),
        draw_allowed: !t.background,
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
pub(super) fn setup(c: &mut Core, gl: glow::Context) {
    let Some(app) = c.app.upgrade() else { return };
    match super::desktop_context::Pending::capture(&app) {
        Ok(pending) => {
            if let Some(t) = c.thread.as_mut() {
                t.importer = Some(t.handle.importer(gl));
                t.handle.initialize(pending);
            }
        }
        Err(e) => {
            super::fail(c, format!("建不了桌面共享 GL 上下文：{e}"));
            failed(c);
        }
    }
}
pub(super) fn before_rendering(c: &mut Core, _app: &AppWindow) -> Option<slint::Image> {
    let t = c.thread.as_mut()?;
    t.handle.redraw_taken();
    t.importer.as_mut()?.take_latest()
}
pub(super) fn after_rendering(c: &mut Core) {
    if let Some(i) = c.thread.as_mut().and_then(|t| t.importer.as_mut()) {
        i.after_rendering();
    }
}
pub(super) fn teardown(c: &mut Core) {
    if let Some(app) = c.app.upgrade() {
        app.global::<Player>().set_frame(slint::Image::default());
    }
    if let Some(t) = c.thread.as_mut() {
        if let Some(mut i) = t.importer.take() {
            i.teardown();
        }
        t.handle.reset();
    }
}
pub(super) fn close(c: &mut Core) {
    if let Some(t) = c.thread.as_ref() {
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
