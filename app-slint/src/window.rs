//! 桌面窗口管理（RFC §7.2 模块 0「桌面快捷键与窗口管理」，#347）。
//!
//! - **记住位置、大小、是否最大化**：存在本地存储的 `window` 键，下次按原样
//!   打开。全屏、最小化时不记（全屏是临时状态，最小化时 Windows 报的位置是
//!   -32000）；最大化时只记「最大化」，还原尺寸沿用上一次的，否则下次取消
//!   最大化会还原成满屏大小。上次的屏幕拔掉了、窗口落到所有屏幕之外时，
//!   挪回主屏居中。
//! - **F11 窗口全屏**：与播放器全屏分开记（`AppWindow.window-fullscreen`），
//!   退出播放器全屏时窗口回到这个状态（`player/mod.rs`）。
//! - **winit 事件**：Slint 一个窗口只能挂一个 winit 事件过滤器，所以鼠标侧键
//!   返回（#359）、系统深浅色变化（`theme.rs`）、窗口挪动都从这里分发。
//!
//! - **自绘标题栏**（#816）：Windows 去掉系统边框，窗口按钮、拖动、改大小由
//!   `ui/title_bar.slint` 画、交回系统做；macOS 透明标题栏、内容铺满，红黄绿
//!   仍是系统的。Linux 各桌面环境的标题栏差异大，不动。
//!
//! 调试出图（`KK_WINDOW_POS` / `KK_WINDOW_SIZE` / `KK_SNAPSHOT`）时既不读也不写，
//! 免得出图窗口的尺寸覆盖了平时用的。

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use slint::winit_030::winit::event::{ElementState, MouseButton, WindowEvent};
use slint::winit_030::winit::window::{ResizeDirection, WindowAttributes};
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::{ComponentHandle, LogicalSize, PhysicalPosition, Weak};

use crate::store::Store;
use crate::{AppWindow, MediaAnimation, Player};

/// 顶上要不要留自绘标题栏的窄条（#816）。
pub const CUSTOM_FRAME: bool = cfg!(any(target_os = "windows", target_os = "macos"));

/// 窗口创建前的标题栏属性（#816）。事后再改会先闪一下系统标题栏。
pub fn frame_attributes(attrs: WindowAttributes) -> WindowAttributes {
    #[cfg(target_os = "windows")]
    {
        use slint::winit_030::winit::platform::windows::{
            CornerPreference, WindowAttributesExtWindows,
        };
        // 去掉边框后 winit 默认连阴影也去掉，窗口贴在桌面上像一张纸；圆角是
        // Windows 11 给普通窗口的样子（Windows 10 忽略这一项）。
        attrs
            .with_decorations(false)
            .with_undecorated_shadow(true)
            .with_corner_preference(CornerPreference::Round)
    }
    #[cfg(target_os = "macos")]
    {
        use slint::winit_030::winit::platform::macos::WindowAttributesExtMacOS;
        attrs
            .with_titlebar_transparent(true)
            .with_fullsize_content_view(true)
            .with_title_hidden(true)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    attrs
}

/// `ui/title_bar.slint` 的 `ResizeFrame` 给的方向编号。
fn resize_direction(dir: i32) -> Option<ResizeDirection> {
    Some(match dir {
        0 => ResizeDirection::East,
        1 => ResizeDirection::North,
        2 => ResizeDirection::NorthEast,
        3 => ResizeDirection::NorthWest,
        4 => ResizeDirection::South,
        5 => ResizeDirection::SouthEast,
        6 => ResizeDirection::SouthWest,
        7 => ResizeDirection::West,
        _ => return None,
    })
}

/// 窗口几何是宿主自己的状态（基线的 `windowSize` 等也不进设置项表，#610）。
const KEY: &str = "window";

/// 窗口至少要有这么大一块（物理像素，宽高各）落在某块屏幕上，才算「看得见」：
/// 露出一条标题栏能拖回来就行。
const MIN_VISIBLE: i64 = 64;

/// 位置是物理像素（多屏时各屏缩放不同，逻辑坐标对不上）；尺寸是逻辑像素
/// （换到缩放不同的屏上，界面看起来一样大）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Geometry {
    x: i32,
    y: i32,
    width: f32,
    height: f32,
    maximized: bool,
}

impl Geometry {
    fn sane(&self) -> bool {
        self.width.is_finite() && self.height.is_finite() && self.width > 0.0 && self.height > 0.0
    }
}

struct State {
    store: Rc<Store>,
    remember: bool,
    loaded: Option<Geometry>,
    current: Option<Geometry>,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// 按上次的样子摆好窗口、接上 F11 与 winit 事件。必须在 UI 线程、窗口显示
/// 之前调（尺寸和位置要在窗口创建前定）。
pub fn install(app: &AppWindow, store: Rc<Store>) {
    let remember = ["KK_WINDOW_POS", "KK_WINDOW_SIZE", "KK_SNAPSHOT"]
        .iter()
        .all(|k| std::env::var_os(k).is_none());
    let loaded = remember
        .then(|| store.get::<Geometry>(KEY))
        .flatten()
        .filter(Geometry::sane);
    if let Some(g) = loaded {
        let w = app.window();
        w.set_size(LogicalSize::new(g.width, g.height));
        w.set_position(PhysicalPosition::new(g.x, g.y));
        if g.maximized {
            w.set_maximized(true);
        }
        // 窗口要等事件循环跑起来才真正创建，那之后才查得到有哪些屏幕。
        let weak = app.as_weak();
        slint::Timer::single_shot(Duration::ZERO, move || keep_on_screen(&weak));
    }
    STATE.set(Some(State {
        store,
        remember,
        loaded,
        current: loaded,
    }));

    let weak = app.as_weak();
    app.on_toggle_window_fullscreen(move || {
        let Some(app) = weak.upgrade() else { return };
        let on = !app.get_window_fullscreen();
        app.set_window_fullscreen(on);
        app.window().set_fullscreen(on);
    });

    install_caption(app);
    #[cfg(windows)]
    install_windows_tab_motion(app);
    install_events(app);
}

#[cfg(windows)]
fn install_windows_tab_motion(app: &AppWindow) {
    sync_windows_tab_motion(app);
    let weak = app.as_weak();
    // 真实底栏切换前再读一次：即使设置在后台改动而窗口一直有焦点，也不会用旧值。
    app.on_refresh_windows_tab_motion(move || {
        if let Some(app) = weak.upgrade() {
            sync_windows_tab_motion(&app);
        }
    });
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn sync_windows_tab_motion(app: &AppWindow) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
    };
    let mut enabled = 0i32;
    // SAFETY: SPI_GETCLIENTAREAANIMATION 只在调用期间写一个 Win32 BOOL（i32）；
    // 其余参数按该查询 API 的约定为零，不修改系统设置。
    let success = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            std::ptr::from_mut(&mut enabled).cast(),
            0,
        )
    };
    apply_windows_tab_motion(app, success, enabled);
}

/// 非零 BOOL 为 true；读取失败则保留上次成功的偏好，不把未写的输出当成设置。
#[cfg(any(windows, test))]
pub(crate) fn apply_windows_tab_motion(app: &AppWindow, success: i32, enabled: i32) {
    if success != 0 {
        app.invoke_set_windows_tab_animation_enabled(enabled != 0);
    }
}

/// 自绘标题栏的回调（#816）。拖动与改大小交给系统（Windows 上走的是系统
/// 标题栏同一条路，贴边吸附照旧），只能在鼠标按下的那一下调。
fn install_caption(app: &AppWindow) {
    app.set_custom_frame(CUSTOM_FRAME);
    app.set_caption_buttons(cfg!(target_os = "windows"));
    app.on_caption_drag({
        let weak = app.as_weak();
        move || {
            let Some(app) = weak.upgrade() else { return };
            app.window().with_winit_window(|w| {
                let _ = w.drag_window();
            });
        }
    });
    app.on_caption_resize({
        let weak = app.as_weak();
        move |dir| {
            let Some(app) = weak.upgrade() else { return };
            let Some(dir) = resize_direction(dir) else {
                return;
            };
            app.window().with_winit_window(|w| {
                let _ = w.drag_resize_window(dir);
            });
        }
    });
    app.on_caption_minimize({
        let weak = app.as_weak();
        move || {
            if let Some(app) = weak.upgrade() {
                app.window().set_minimized(true);
            }
        }
    });
    app.on_caption_toggle_maximize({
        let weak = app.as_weak();
        move || {
            let Some(app) = weak.upgrade() else { return };
            let w = app.window();
            // 全屏时窄条收起、点不到；这里再挡一次，免得双击把全屏窗口「还原」。
            if !w.is_fullscreen() {
                w.set_maximized(!w.is_maximized());
            }
        }
    });
    app.on_caption_close({
        let weak = app.as_weak();
        move || {
            let Some(app) = weak.upgrade() else { return };
            // 与点系统关闭键一样：先记下窗口的样子，再关窗；最后一个窗口关了
            // 事件循环就结束，`run()` 收尾时落盘（见 `save`）。
            track(app.window());
            let _ = app.hide();
        }
    });
}

/// 把最后记下的样子落盘。事件循环结束后调：macOS 上 ⌘Q 退出不一定有
/// `CloseRequested`，所以平时挪动就记在内存里，到这里统一写一次。
pub fn save() {
    STATE.with_borrow(|s| {
        let Some(s) = s.as_ref() else { return };
        if s.remember
            && let Some(g) = s.current
            && s.current != s.loaded
        {
            s.store.set(KEY, &g);
        }
    });
}

/// 忘掉记下的窗口几何（关于页「重置所有设置」两档都清，#627；基线窗口大小存在
/// `setting` 箱里）。当前的样子当作「已存」，退出时不再写回；之后再挪动、改大小
/// 才重新记。
pub fn forget() {
    STATE.with_borrow_mut(|s| {
        let Some(s) = s.as_mut() else { return };
        s.store.remove(KEY);
        s.loaded = s.current;
    });
}

fn install_events(app: &AppWindow) {
    let weak = app.as_weak();
    let focused = Cell::new(true);
    let occluded = Cell::new(false);
    app.window()
        .on_winit_window_event(move |window, event| match event {
            // 动图暂停（#725）：失焦也算「后台」。Wayland 上 winit 既报不了
            // `Occluded` 也查不到最小化，失焦是三端都有的唯一信号；代价是并排
            // 看着另一个窗口时动图停在静帧，刻意接受（省电优先，点回来就继续）。
            WindowEvent::Focused(_) | WindowEvent::Occluded(_) => {
                match event {
                    WindowEvent::Focused(on) => focused.set(*on),
                    WindowEvent::Occluded(on) => occluded.set(*on),
                    _ => unreachable!(),
                }
                if let Some(app) = weak.upgrade() {
                    app.global::<MediaAnimation>()
                        .set_foreground(focused.get() && !occluded.get() && !window.is_minimized());
                    // 从系统设置回到窗口时同步；不增加定时器，也不每帧查询。
                    #[cfg(windows)]
                    if matches!(event, WindowEvent::Focused(true)) {
                        sync_windows_tab_motion(&app);
                    }
                }
                EventResult::Propagate
            }
            // 鼠标侧键「后退」= 返回栈退一层（#359 / #369）。在 winit 层截：
            // Slint 的 `TouchArea` 会把各个键的按下都吃掉，侧键按在卡片上就
            // 传不到外层，在 `.slint` 里接不全。
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Back,
                ..
            } => match weak.upgrade() {
                Some(app) if !crate::nav::at_home() => {
                    app.invoke_back();
                    EventResult::PreventDefault
                }
                _ => EventResult::Propagate,
            },
            WindowEvent::ThemeChanged(theme) => {
                crate::theme::system_changed(*theme);
                EventResult::Propagate
            }
            WindowEvent::Resized(_) => {
                // 用系统的方式（macOS 绿灯、双击标题栏）进出全屏时，F11 的状态
                // 跟着同步；播放器全屏期间不算。
                if let Some(app) = weak.upgrade()
                    && !app.global::<Player>().get_fullscreen()
                {
                    app.set_window_fullscreen(window.is_fullscreen());
                }
                if let Some(app) = weak.upgrade() {
                    app.set_window_maximized(window.is_maximized());
                }
                track(window);
                EventResult::Propagate
            }
            WindowEvent::Moved(_) | WindowEvent::CloseRequested => {
                track(window);
                EventResult::Propagate
            }
            _ => EventResult::Propagate,
        });
}

fn track(window: &slint::Window) {
    STATE.with_borrow_mut(|s| {
        let Some(s) = s.as_mut() else { return };
        if !s.remember || window.is_fullscreen() || window.is_minimized() {
            return;
        }
        if window.is_maximized() {
            // 还原尺寸沿用上一次的；从没记过时只好记下最大化后的尺寸。
            s.current = Some(match s.current {
                Some(g) => Geometry {
                    maximized: true,
                    ..g
                },
                None => current_geometry(window, true),
            });
            return;
        }
        s.current = Some(current_geometry(window, false));
    });
}

fn current_geometry(window: &slint::Window, maximized: bool) -> Geometry {
    let pos = window.position();
    let size = window.size().to_logical(window.scale_factor());
    Geometry {
        x: pos.x,
        y: pos.y,
        width: size.width,
        height: size.height,
        maximized,
    }
}

/// 窗口落在所有屏幕之外时挪回主屏居中。
fn keep_on_screen(weak: &Weak<AppWindow>) {
    let Some(app) = weak.upgrade() else { return };
    app.window().with_winit_window(|w| {
        let Ok(pos) = w.outer_position() else { return };
        let size = w.outer_size();
        let window = Rect::new(pos.x, pos.y, size.width, size.height);
        let monitors: Vec<_> = w
            .available_monitors()
            .map(|m| {
                let (p, s) = (m.position(), m.size());
                Rect::new(p.x, p.y, s.width, s.height)
            })
            .collect();
        // 一块屏幕都报不出来（某些 Wayland 合成器）：没法判断，保持原样。
        if monitors.is_empty() || visible_on_some(window, &monitors) {
            return;
        }
        let Some(target) = w
            .primary_monitor()
            .map(|m| {
                let (p, s) = (m.position(), m.size());
                Rect::new(p.x, p.y, s.width, s.height)
            })
            .or_else(|| monitors.first().copied())
        else {
            return;
        };
        let (x, y) = centered(window, target);
        w.set_outer_position(slint::winit_030::winit::dpi::PhysicalPosition::new(x, y));
    });
}

#[derive(Debug, Clone, Copy)]
struct Rect {
    x: i64,
    y: i64,
    w: i64,
    h: i64,
}

impl Rect {
    fn new(x: i32, y: i32, w: u32, h: u32) -> Self {
        Self {
            x: i64::from(x),
            y: i64::from(y),
            w: i64::from(w),
            h: i64::from(h),
        }
    }
}

fn visible_on_some(window: Rect, monitors: &[Rect]) -> bool {
    monitors.iter().any(|m| {
        let w = (window.x + window.w).min(m.x + m.w) - window.x.max(m.x);
        let h = (window.y + window.h).min(m.y + m.h) - window.y.max(m.y);
        w >= MIN_VISIBLE && h >= MIN_VISIBLE
    })
}

/// 窗口在屏幕里居中的左上角；窗口比屏幕大时贴左上角，保证标题栏露出来。
fn centered(window: Rect, screen: Rect) -> (i32, i32) {
    let x = screen.x + ((screen.w - window.w) / 2).max(0);
    let y = screen.y + ((screen.h - window.h) / 2).max(0);
    (i32::try_from(x).unwrap_or(0), i32::try_from(y).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect {
        x: 0,
        y: 0,
        w: 1920,
        h: 1080,
    };
    // 主屏右边的第二块屏。
    const RIGHT: Rect = Rect {
        x: 1920,
        y: 0,
        w: 2560,
        h: 1440,
    };

    #[test]
    fn a_window_on_a_disconnected_screen_is_not_visible() {
        let on_right = Rect::new(2200, 100, 1100, 760);
        assert!(visible_on_some(on_right, &[SCREEN, RIGHT]));
        assert!(!visible_on_some(on_right, &[SCREEN]));
    }

    #[test]
    fn a_sliver_at_the_edge_does_not_count() {
        // 只露出 20 像素宽，抓不住。
        let mostly_off = Rect::new(1900, 100, 1100, 760);
        assert!(!visible_on_some(mostly_off, &[SCREEN]));
        let enough = Rect::new(1800, 100, 1100, 760);
        assert!(visible_on_some(enough, &[SCREEN]));
    }

    #[test]
    fn centering_keeps_the_title_bar_on_screen() {
        assert_eq!(centered(Rect::new(0, 0, 1100, 760), SCREEN), (410, 160));
        assert_eq!(centered(Rect::new(0, 0, 3000, 2000), SCREEN), (0, 0));
        assert_eq!(centered(Rect::new(0, 0, 560, 440), RIGHT), (2920, 500));
    }

    #[test]
    fn geometry_round_trips_through_the_store_format() {
        let g = Geometry {
            x: -1200,
            y: 40,
            width: 1100.0,
            height: 760.0,
            maximized: true,
        };
        let back: Option<Geometry> = serde_json::to_value(g)
            .ok()
            .and_then(|v| serde_json::from_value(v).ok());
        assert_eq!(back, Some(g));
        assert!(!Geometry { width: 0.0, ..g }.sane());
    }
}
