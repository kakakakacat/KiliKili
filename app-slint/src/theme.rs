//! 深色 / 浅色（RFC §7.2 模块 0「深色/浅色切换」，#347）。
//!
//! 三档：跟随系统、浅色、深色，与 Flutter 的 `ThemeType` 一样；「我的」页的主题按钮（#421）按
//! 跟随系统 → 浅色 → 深色 → 跟随系统 循环（Flutter 的 `nextThemeType` 也是
//! 这个循环，只是起点不同）。选择存在设置项 `themeMode` 里（#610），与基线
//! 一样存 `ThemeType` 的下标（0 浅色、1 深色、2 跟随系统）；Slint 的
//! `ThemeMode` 枚举顺序不同，读写时经 [`index`] / [`from_index`] 换算。
//!
//! 落到界面上靠 std-widgets 的 `Palette.color-scheme`：`theme.slint` 的配色和
//! 滚动条、输入框都读它。它默认绑在系统设置上，**一旦写过就不再自动跟随**。
//! 所以「跟随系统」时尽量不写它（启动时就是跟随系统的话一直不碰）；从手动档
//! 切回来时只能由我们照着系统当前的值写，之后系统再变，靠窗口的
//! `ThemeChanged` 事件（`window.rs` 转过来）跟着改。
//!
//! 配色（#623）：浅色、深色各一套，由 `bili_domain::color_scheme` 按「应用主题」
//! （`customColor` + `schemeVariant`）与「纯黑主题」算好写进 `Theme.light-colors`
//! / `dark-colors`（[`apply_colors`]），设置改了调 [`colors_changed`]。「动态取色」
//! Slint 还拿不到系统配色（Android 随 #448），开着也按指定颜色画，同基线取不到
//! 系统配色时的回退。
//!
//! 已知限制：Linux 上 winit 拿不到系统深浅色（X11 没有这个概念，桌面设置
//! 走 xdg portal），从手动档切回「跟随系统」后按浅色显示，重启后恢复跟随。

use std::cell::RefCell;
use std::rc::Rc;

use slint::language::ColorScheme;
#[cfg(not(target_os = "android"))]
use slint::winit_030::WinitWindowAccessor;
#[cfg(not(target_os = "android"))]
use slint::winit_030::winit::window::Theme as WinitTheme;

/// Android 不走 winit（#448）：系统深浅色由 Slint 的 android 后端直接喂给
/// 调色板，查不到时交给 std-widgets 自己判（同下面 Linux 的 `None`）。
#[cfg(target_os = "android")]
#[allow(dead_code)]
#[derive(Clone, Copy)]
enum WinitTheme {
    Light,
    Dark,
}
use slint::{ComponentHandle, Weak};

use bili_domain::color_scheme::{self, ColorScheme as Scheme};
use bili_domain::settings::Settings;

use crate::store::Store;
use crate::{AppWindow, Theme, ThemeColors, ThemeMode};

/// 主题档位的设置项（基线 `SettingBoxKey.themeMode`，存 `ThemeType` 下标）。
const KEY: &str = bili_domain::settings::keys::THEME_MODE;

struct State {
    window: Weak<AppWindow>,
    store: Rc<Store>,
    mode: ThemeMode,
    /// 写过 `Palette.color-scheme`，它已经不再自动跟随系统。
    overridden: bool,
    /// 视频详情页按设计稿固定用深色（#700）：在那一页时盖过档位。
    force_dark: bool,
    /// 进入强制深色之前界面是不是深色。「跟随系统」又查不到系统值时（Android、
    /// Linux）离开详情页按它还原，否则调色板一旦被写过就回不到系统那一档。
    dark_before: bool,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// 读出上次选的档位并接上按钮。必须在 UI 线程、窗口显示之前调。
pub fn install(app: &AppWindow, store: Rc<Store>) {
    let mode = from_index(store.settings().int(KEY));
    let theme = app.global::<Theme>();
    theme.set_mode(mode);
    apply_colors(app, &store.settings());
    crate::settings::font_pick::apply_app_font(app, &store);
    theme.on_cycle_mode(cycle);
    let mut state = State {
        window: app.as_weak(),
        store,
        mode,
        overridden: false,
        force_dark: false,
        dark_before: false,
    };
    apply(&mut state, None);
    STATE.set(Some(state));
}

/// 系统深浅色变了（窗口的 `ThemeChanged`）。只有「跟随系统」且调色板已经
/// 被我们写过时才要管：没写过的话它自己会跟着变。
/// 只有桌面的 `window.rs` 转发这个事件；iOS 也走 winit 但没装那个过滤器。
#[cfg(not(target_os = "android"))]
#[cfg_attr(target_os = "ios", allow(dead_code))]
pub fn system_changed(theme: WinitTheme) {
    STATE.with_borrow_mut(|s| {
        if let Some(s) = s.as_mut()
            && s.mode == ThemeMode::System
            && s.overridden
        {
            apply(s, Some(theme));
        }
    });
}

/// 换页了（src/nav.rs 调）：视频详情页按设计规格 v1.0 固定深色（#700，设计稿
/// 的 Watch 画板显式用 Dark 模式），离开时回到原来的档位。
pub fn page_shown(p: i32) {
    STATE.with_borrow_mut(|s| {
        let Some(s) = s.as_mut() else { return };
        let force = p == crate::nav::VIDEO_PAGE;
        if force == s.force_dark {
            return;
        }
        if force {
            s.dark_before = s
                .window
                .upgrade()
                .is_some_and(|app| app.global::<Theme>().get_dark());
        }
        s.force_dark = force;
        apply(s, None);
    });
}

fn cycle() {
    STATE.with_borrow_mut(|s| {
        let Some(s) = s.as_mut() else { return };
        s.mode = next(s.mode);
        s.store.set_setting(KEY, index(s.mode));
        if let Some(app) = s.window.upgrade() {
            app.global::<Theme>().set_mode(s.mode);
        }
        apply(s, None);
    });
}

/// 设置页改了主题档位（#615）：按存储重读并应用。
pub fn reload() {
    STATE.with_borrow_mut(|s| {
        let Some(s) = s.as_mut() else { return };
        s.mode = from_index(s.store.settings().int(KEY));
        if let Some(app) = s.window.upgrade() {
            app.global::<Theme>().set_mode(s.mode);
        }
        apply(s, None);
    });
}

/// 设置页改了应用主题 / 调色板风格 / 纯黑主题（#623）：重算配色。
pub fn colors_changed() {
    STATE.with_borrow(|s| {
        if let Some(s) = s.as_ref()
            && let Some(app) = s.window.upgrade()
        {
            apply_colors(&app, &s.store.settings());
        }
    });
}

/// 按设置算浅色、深色两套配色写进 `Theme`（基线 `MyApp.getAllTheme`）。
pub fn apply_colors(app: &AppWindow, settings: &Settings) {
    let seed = color_scheme::seed_color(settings.int("customColor"));
    let variant =
        usize::try_from(settings.int("schemeVariant")).unwrap_or(color_scheme::DEFAULT_VARIANT);
    let light = color_scheme::from_seed(seed, variant, false);
    let mut dark = color_scheme::from_seed(seed, variant, true);
    // 基线 `isDark && Pref.isPureBlackTheme ? darkenTheme(theme) : theme`。
    if settings.bool("isPureBlackTheme") {
        dark = color_scheme::pure_black(&dark);
    }
    let theme = app.global::<Theme>();
    theme.set_light_colors(colors(&light));
    theme.set_dark_colors(colors(&dark));
}

pub fn rgb(c: u32) -> slint::Color {
    slint::Color::from_argb_encoded(0xFF00_0000 | c)
}

fn colors(c: &Scheme) -> ThemeColors {
    ThemeColors {
        primary: rgb(c.primary),
        on_primary: rgb(c.on_primary),
        primary_container: rgb(c.primary_container),
        secondary_container: rgb(c.secondary_container),
        on_secondary_container: rgb(c.on_secondary_container),
        tertiary: rgb(c.tertiary),
        surface: rgb(c.surface),
        on_surface: rgb(c.on_surface),
        on_surface_variant: rgb(c.on_surface_variant),
        outline: rgb(c.outline),
        surface_container_low: rgb(c.surface_container_low),
        surface_container: rgb(c.surface_container),
        surface_container_lowest: rgb(c.surface_container_lowest),
        outline_variant: rgb(c.outline_variant),
        surface_container_highest: rgb(c.surface_container_highest),
        on_inverse_surface: rgb(c.on_inverse_surface),
        error: rgb(c.error),
        on_error: rgb(c.on_error),
    }
}

/// 当前档位下界面是不是深色（色板按它取浅 / 深色配色，基线 `theme.brightness`）。
pub fn is_dark() -> bool {
    STATE.with_borrow(|s| {
        s.as_ref()
            .and_then(|s| s.window.upgrade())
            .is_some_and(|app| app.global::<Theme>().get_dark())
    })
}

/// 把档位写到调色板。`system` 是刚收到的系统值；`None` 时现查窗口。
fn apply(s: &mut State, system: Option<WinitTheme>) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    if s.force_dark {
        s.overridden = true;
        app.invoke_set_color_scheme(ColorScheme::Dark);
        return;
    }
    let scheme = match s.mode {
        ThemeMode::Light => ColorScheme::Light,
        ThemeMode::Dark => ColorScheme::Dark,
        _ => {
            if !s.overridden {
                // 调色板还绑在系统上，不用管。
                return;
            }
            #[cfg(not(target_os = "android"))]
            let system = system.or_else(|| app.window().with_winit_window(|w| w.theme()).flatten());
            match system {
                Some(WinitTheme::Dark) => ColorScheme::Dark,
                Some(WinitTheme::Light) => ColorScheme::Light,
                // 查不到（Android、Linux）而刚离开强制深色的详情页：回到进去之前
                // 的样子（之后系统再切要等下次启动才跟上）。
                None if s.dark_before => ColorScheme::Dark,
                // 其余查不到的（Linux）：交给 std-widgets 自己判，我们的配色按浅色。
                None => ColorScheme::Unknown,
            }
        }
    };
    s.overridden = true;
    app.invoke_set_color_scheme(scheme);
}

fn next(mode: ThemeMode) -> ThemeMode {
    match mode {
        ThemeMode::System => ThemeMode::Light,
        ThemeMode::Light => ThemeMode::Dark,
        _ => ThemeMode::System,
    }
}

/// 基线 `ThemeType` 的下标：0 浅色、1 深色、2 跟随系统。
fn index(mode: ThemeMode) -> i64 {
    match mode {
        ThemeMode::Light => 0,
        ThemeMode::Dark => 1,
        _ => 2,
    }
}

fn from_index(i: i64) -> ThemeMode {
    match i {
        0 => ThemeMode::Light,
        1 => ThemeMode::Dark,
        _ => ThemeMode::System,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cycling_visits_every_mode_and_comes_back() {
        let mut mode = ThemeMode::System;
        let mut seen = Vec::new();
        for _ in 0..3 {
            mode = next(mode);
            seen.push(mode);
        }
        assert_eq!(seen, [ThemeMode::Light, ThemeMode::Dark, ThemeMode::System]);
    }

    #[test]
    fn stored_indices_round_trip() {
        for mode in [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark] {
            assert_eq!(from_index(index(mode)), mode);
        }
        assert_eq!(from_index(7), ThemeMode::System);
    }
}
