//! 「选择应用主题」页（#623，页号 [`PAGE`]；对应基线 `ColorSelectPage`，
//! `v0.1.0:lib/pages/setting/pages/color_select.dart` 与取色器 `SlideColorPicker`）。从
//! 外观设置的「应用主题」进来。
//!
//! 主题模式（单选框）、调色板风格（单选框，动态取色时不可点）、动态取色
//! （iOS 不显示）、色板（「自定义」+ 19 个预设，动态取色时收起）。点「自定义」
//! 开取色器：色块、十六进制输入、R / G / B 三条滑杆，「确定」存 ARGB。每格的
//! 配色按当前风格与深浅色由 `bili_domain::color_scheme` 算；选了之后
//! [`crate::theme::colors_changed`] 立刻重画全局配色。
//!
//! 与基线的差异：
//! - 动态取色：Slint 还读不到系统配色（Android 的 Material You 随 #448，桌面的
//!   强调色没有接），勾上时按基线「取不到」的分支提示「设备可能不支持动态取色」
//!   并存回关。
//! - 基线页面底部有一块首页预览（假的搜索栏、标签、卡片与底栏），没做。
//! - 调色板风格基线是行内弹出菜单，这里用单选框。
//!
//! 调试：`KK_NAV=…:settings-theme` 打开，`settings-theme-mode=k`、
//! `settings-theme-variant=k`、`settings-theme-swatch=i`（0 是「自定义」，会开
//! 取色器）、`settings-theme-rgb=RRGGBB`（取色器里填十六进制）、
//! `settings-theme-ok`、`settings-theme-dynamic`（会写设置，配 `KK_STORE` 用）。

use std::cell::RefCell;

use bili_domain::color_scheme::{self, PRESETS, VARIANTS};
use bili_domain::settings::Settings;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use super::{toast, window, with_state};
use crate::theme::rgb;
use crate::{AppWindow, ThemeSetting, ThemeSwatch};

/// 页号（`app.slint` 的 `page`）。
pub const PAGE: i32 = 93;

/// 基线 `ThemeType` 的名字，下标即 `themeMode` 存的值。
pub const MODES: [&str; 3] = ["浅色", "深色", "跟随系统"];

const IOS: bool = cfg!(target_os = "ios");

#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    None,
    Mode,
    Variant,
}

struct Local {
    choice: Choice,
    /// 取色器开着时当前的 RGB。
    picker: Option<u32>,
    /// 十六进制输入框里的字（可能还不满 6 位）。
    hex: String,
}

crate::ui_local::ui_local! {
    static LOCAL: RefCell<Local> = const {
        RefCell::new(Local {
            choice: Choice::None,
            picker: None,
            hex: String::new(),
        })
    };
}

pub fn install(app: &AppWindow) {
    let ui = app.global::<ThemeSetting>();
    ui.set_show_dynamic(!IOS);
    ui.on_tap_mode(|| set_choice(Choice::Mode));
    ui.on_tap_variant(|| {
        let dynamic = with_state(|s| s.store.settings().dynamic_color()).unwrap_or(false);
        if !dynamic {
            set_choice(Choice::Variant);
        }
    });
    ui.on_toggle_dynamic(toggle_dynamic);
    ui.on_pick_swatch(|i| {
        if let Ok(i) = usize::try_from(i) {
            pick_swatch(i);
        }
    });
    ui.on_choice_pick(|k| {
        if let Ok(k) = usize::try_from(k) {
            choice_pick(k);
        }
    });
    ui.on_choice_cancel(|| set_choice(Choice::None));
    ui.on_picker_channel(picker_channel);
    ui.on_picker_hex_edited(|t| picker_hex(&t));
    ui.on_picker_ok(picker_ok);
    ui.on_picker_cancel(close_picker);
}

/// 外观设置「应用主题」。
pub fn open() {
    LOCAL.with_borrow_mut(|l| {
        l.choice = Choice::None;
        l.picker = None;
    });
    publish();
    crate::nav::open_page(PAGE);
}

/// 外观设置「应用主题」的副标题（基线 `'当前主题：${dynamicColor ? '动态取色' : '指定颜色'}'`）。
pub fn subtitle(s: &Settings) -> String {
    format!(
        "当前主题：{}",
        if s.dynamic_color() {
            "动态取色"
        } else {
            "指定颜色"
        }
    )
}

fn mode_index(s: &Settings) -> usize {
    usize::try_from(s.int("themeMode")).map_or(2, |i| i.min(2))
}

fn variant_index(s: &Settings) -> usize {
    usize::try_from(s.int("schemeVariant"))
        .ok()
        .filter(|i| *i < VARIANTS.len())
        .unwrap_or(color_scheme::DEFAULT_VARIANT)
}

fn set_choice(c: Choice) {
    LOCAL.with_borrow_mut(|l| l.choice = c);
    publish();
}

fn swatch(seed: u32, variant: usize, dark: bool, label: &str, selected: bool) -> ThemeSwatch {
    let c = color_scheme::from_seed(seed, variant, dark);
    ThemeSwatch {
        label: label.into(),
        primary: rgb(c.primary),
        tertiary: rgb(c.tertiary),
        container: rgb(c.primary_container),
        background: rgb(c.on_inverse_surface),
        check_background: rgb(c.surface_container),
        selected,
    }
}

fn publish() {
    let Some(settings) = with_state(|s| s.store.settings()) else {
        return;
    };
    let Some(app) = window() else {
        return;
    };
    let ui = app.global::<ThemeSetting>();
    let dark = crate::theme::is_dark();
    let variant = variant_index(&settings);
    let current = settings.int("customColor");
    ui.set_mode_subtitle(format!("当前模式：{}", MODES[mode_index(&settings)]).into());
    ui.set_variant_label(VARIANTS[variant].into());
    ui.set_dynamic(settings.dynamic_color());
    let mut swatches = vec![swatch(
        color_scheme::seed_color(current),
        variant,
        dark,
        "自定义",
        color_scheme::is_custom(current),
    )];
    swatches.extend(PRESETS.iter().enumerate().map(|(i, (seed, label))| {
        swatch(
            *seed,
            variant,
            dark,
            label,
            i64::try_from(i).is_ok_and(|i| i == current),
        )
    }));
    ui.set_swatches(ModelRc::new(VecModel::from(swatches)));
    let (choice, picker, hex) = LOCAL.with_borrow(|l| (l.choice, l.picker, l.hex.clone()));
    let (title, options, selected): (&str, &[&str], usize) = match choice {
        Choice::None => ("", &[], 0),
        Choice::Mode => ("主题模式", &MODES, mode_index(&settings)),
        Choice::Variant => ("调色板风格", &VARIANTS, variant),
    };
    ui.set_choice_open(choice != Choice::None);
    ui.set_choice_title(title.into());
    ui.set_choice_options(ModelRc::new(VecModel::from(
        options
            .iter()
            .map(|o| SharedString::from(*o))
            .collect::<Vec<_>>(),
    )));
    ui.set_choice_selected(i32::try_from(selected).unwrap_or(-1));
    ui.set_picker_open(picker.is_some());
    if let Some(c) = picker {
        ui.set_picker_color(rgb(c));
        let byte = |shift: u32| i32::try_from((c >> shift) & 0xFF).unwrap_or(0);
        ui.set_picker_r(byte(16));
        ui.set_picker_g(byte(8));
        ui.set_picker_b(byte(0));
        ui.set_picker_hex(hex.into());
    }
}

fn choice_pick(k: usize) {
    let choice = LOCAL.with_borrow_mut(|l| std::mem::replace(&mut l.choice, Choice::None));
    let Ok(v) = i64::try_from(k) else { return };
    match choice {
        Choice::Mode
            if k < MODES.len()
                && with_state(|s| s.store.set_setting("themeMode", v)) == Some(true) =>
        {
            crate::theme::reload();
        }
        Choice::Variant
            if k < VARIANTS.len()
                && with_state(|s| s.store.set_setting("schemeVariant", v)) == Some(true) =>
        {
            crate::theme::colors_changed();
        }
        _ => {}
    }
    publish();
}

/// 动态取色（基线 `_onChanged`）。打开时要先拿到系统配色，Slint 现在拿不到，
/// 走基线 `initPlatformState` 失败的分支：提示并存回关。
fn toggle_dynamic() {
    let on = with_state(|s| s.store.settings().dynamic_color()).unwrap_or(false);
    if !on {
        toast("设备可能不支持动态取色");
    }
    with_state(|s| s.store.set_setting("dynamicColor", false));
    crate::theme::colors_changed();
    publish();
}

fn pick_swatch(i: usize) {
    if i == 0 {
        let current = with_state(|s| s.store.settings().int("customColor")).unwrap_or(1);
        let c = color_scheme::seed_color(current);
        LOCAL.with_borrow_mut(|l| {
            l.picker = Some(c);
            l.hex = hex(c);
        });
        publish();
        return;
    }
    let Ok(v) = i64::try_from(i - 1) else { return };
    if with_state(|s| s.store.set_setting("customColor", v)) == Some(true) {
        crate::theme::colors_changed();
    }
    publish();
}

fn hex(c: u32) -> String {
    format!("{c:06X}")
}

/// 拖 R / G / B 滑杆（基线 `_rgb.setByte`），输入框跟着改。
fn picker_channel(which: i32, v: i32) {
    let shift = match which {
        0 => 16,
        1 => 8,
        _ => 0,
    };
    let v = u32::try_from(v.clamp(0, 255)).unwrap_or(0);
    LOCAL.with_borrow_mut(|l| {
        if let Some(c) = l.picker.as_mut() {
            *c = (*c & !(0xFF << shift)) | (v << shift);
            l.hex = hex(*c);
        }
    });
    publish();
}

/// 十六进制输入（基线：只收 0-9a-f、最多 6 位、转大写，满 6 位才换颜色）。
fn picker_hex(text: &str) {
    let clean: String = text
        .chars()
        .filter(char::is_ascii_hexdigit)
        .take(6)
        .collect::<String>()
        .to_ascii_uppercase();
    LOCAL.with_borrow_mut(|l| {
        if l.picker.is_none() {
            return;
        }
        if clean.len() == 6 {
            l.picker = u32::from_str_radix(&clean, 16).ok().or(l.picker);
        }
        l.hex = clean;
    });
    publish();
}

fn picker_ok() {
    let Some(c) = LOCAL.with_borrow_mut(|l| l.picker.take()) else {
        return;
    };
    // 基线存 `color.toARGB32()`（不透明）。
    let argb = i64::from(0xFF00_0000 | c);
    if with_state(|s| s.store.set_setting("customColor", argb)) == Some(true) {
        crate::theme::colors_changed();
    }
    publish();
}

fn close_picker() {
    LOCAL.with_borrow_mut(|l| l.picker = None);
    publish();
}

/// 调试（`KK_NAV` 的 `settings-theme…`），见模块文档。
pub fn debug_run(rest: &str) -> bool {
    let num = |p: &str| rest.strip_prefix(p).and_then(|n| n.parse::<usize>().ok());
    if rest.is_empty() {
        open();
    } else if let Some(k) = num("-mode=") {
        set_choice(Choice::Mode);
        choice_pick(k);
    } else if let Some(k) = num("-variant=") {
        set_choice(Choice::Variant);
        choice_pick(k);
    } else if let Some(i) = num("-swatch=") {
        pick_swatch(i);
    } else if let Some(h) = rest.strip_prefix("-rgb=") {
        picker_hex(h);
    } else if rest == "-ok" {
        picker_ok();
    } else if rest == "-dynamic" {
        toggle_dynamic();
    } else {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use bili_domain::settings::HostPlatform;

    #[test]
    fn subtitles_follow_baseline() {
        let s = Settings::new(HostPlatform::current());
        assert_eq!(subtitle(&s), "当前主题：指定颜色");
        assert_eq!(MODES[mode_index(&s)], "跟随系统");
        assert_eq!(VARIANTS[variant_index(&s)], "Material-3 legacy");
        assert_eq!(hex(0x0A_0B_0C), "0A0B0C");
    }
}
