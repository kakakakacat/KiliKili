//! 由种子色生成整套配色（#623，对应 Flutter `Color.asColorSchemeSeed`，即
//! flex_seed_scheme 5.0.1 的 `SeedColorScheme.fromSeeds`，与「纯黑主题」的
//! `ThemeUtils.darkenTheme`）。
//!
//! 设置里存的是 `customColor`（[`PRESETS`] 的下标，或自定义的 ARGB）与
//! `schemeVariant`（[`VARIANTS`] 的下标，基线 `FlexSchemeVariant`，默认
//! `material3Legacy`）。宿主只拿 [`ColorScheme`] 的结果画界面。
//!
//! 两类调色板风格：
//!
//! - 前 9 种（`isFlutterScheme`）是 Material 的 DynamicScheme（spec 2021，标准
//!   对比度），用 `material-colors` crate（MCU 的 Rust 移植）算。基线传了
//!   `useExpressiveOnContainerColors: false`，浅色下 on*Container 取色调 10；
//!   该 crate 的 spec 2021 固定取 30，这里按基线改回 10（见 [`dynamic`]）。
//! - 后 12 种是 flex_seed_scheme 自己的 `FlexTones`：每个角色取哪个色调、各
//!   色板的彩度怎么定，照搬它的表（[`flex_tones`]），色板取色同样走 HCT。
//!
//! 刻意不自己写 HCT：色彩空间换算与 DynamicScheme 的对比度求解是成熟库的事，
//! 手写一份很难与 Flutter 逐位一致。

use material_colors::color::Rgb;
use material_colors::dynamic_color::{DynamicScheme, Variant};
use material_colors::hct::Hct;

/// 色板（基线 `colorThemeTypes`）：种子色（RGB）与名字。`customColor` 小于
/// 它的长度时是下标，否则是自定义颜色的 ARGB。
pub const PRESETS: [(u32, &str); 19] = [
    (0x5C_B6_7B, "绿色（原默认）"),
    (0xFB_72_99, "经典粉（默认）"),
    (0xF4_43_36, "红色"),
    (0xFF_98_00, "橙色"),
    (0xFF_C1_07, "琥珀色"),
    (0xFF_EB_3B, "黄色"),
    (0xCD_DC_39, "酸橙色"),
    (0x8B_C3_4A, "浅绿色"),
    (0x4C_AF_50, "绿色"),
    (0x00_96_88, "青色"),
    (0x00_BC_D4, "蓝绿色"),
    (0x03_A9_F4, "浅蓝色"),
    (0x21_96_F3, "蓝色"),
    (0x3F_51_B5, "靛蓝色"),
    (0x9C_27_B0, "紫色"),
    (0x67_3A_B7, "深紫色"),
    (0x60_7D_8B, "蓝灰色"),
    (0x79_55_48, "棕色"),
    (0x9E_9E_9E, "灰色"),
];

/// 调色板风格的名字（基线 `FlexSchemeVariant.variantName`），下标即存的值。
pub const VARIANTS: [&str; 21] = [
    "Tonal spot",
    "Fidelity",
    "Monochrome",
    "Neutral",
    "Vibrant",
    "Expressive",
    "Content",
    "Rainbow",
    "Fruit salad",
    "Material-3",
    "Material-3 legacy",
    "Soft",
    "Vivid",
    "Vivid surfaces",
    "High contrast",
    "Ultra contrast",
    "Jolly",
    "Vivid background",
    "One hue",
    "Candy pop",
    "Chroma",
];

/// 默认风格 `material3Legacy` 的下标（基线 `Pref.schemeVariant` 的默认值）。
pub const DEFAULT_VARIANT: usize = 10;

/// `customColor` 对应的种子色（RGB，基线
/// `colorThemeTypes.elementAtOrNull(customColor)?.color ?? Color(customColor)`）。
#[must_use]
pub fn seed_color(custom_color: i64) -> u32 {
    usize::try_from(custom_color)
        .ok()
        .and_then(|i| PRESETS.get(i))
        .map_or_else(
            // 自定义颜色存的是 ARGB（`toARGB32`），只取 RGB。
            || u32::try_from(custom_color & 0xFF_FF_FF).unwrap_or(0),
            |p| p.0,
        )
}

/// 当前选的是不是「自定义」那一格（基线颜色页 `currentColor > colorThemeTypes.length`）。
#[must_use]
pub fn is_custom(custom_color: i64) -> bool {
    usize::try_from(custom_color).map_or(true, |i| i > PRESETS.len())
}

/// 界面用到的配色角色（RGB，`0xRRGGBB`），名字同 Flutter `ColorScheme`。
#[allow(missing_docs)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ColorScheme {
    pub primary: u32,
    pub on_primary: u32,
    pub primary_container: u32,
    pub on_primary_container: u32,
    pub secondary: u32,
    pub on_secondary: u32,
    pub secondary_container: u32,
    pub on_secondary_container: u32,
    pub tertiary: u32,
    pub on_tertiary: u32,
    pub tertiary_container: u32,
    pub on_tertiary_container: u32,
    pub error: u32,
    pub on_error: u32,
    pub error_container: u32,
    pub on_error_container: u32,
    pub surface: u32,
    pub on_surface: u32,
    pub on_surface_variant: u32,
    pub surface_container_lowest: u32,
    pub surface_container_low: u32,
    pub surface_container: u32,
    pub surface_container_high: u32,
    pub surface_container_highest: u32,
    pub outline: u32,
    pub outline_variant: u32,
    pub shadow: u32,
    pub inverse_surface: u32,
    pub on_inverse_surface: u32,
    pub inverse_primary: u32,
    pub surface_tint: u32,
}

/// 由种子色（RGB）、风格下标与深浅色生成配色。下标越界按默认风格。
#[must_use]
pub fn from_seed(seed: u32, variant: usize, dark: bool) -> ColorScheme {
    let variant = if variant < VARIANTS.len() {
        variant
    } else {
        DEFAULT_VARIANT
    };
    match dynamic_variant(variant) {
        Some(v) => dynamic(seed, v, dark),
        None => flex(seed, &flex_tones(variant, dark)),
    }
}

/// 纯黑主题（基线 `ThemeUtils.darkenTheme` 里对 `colorScheme` 的改动）：只用于
/// 深色。
#[must_use]
pub fn pure_black(c: &ColorScheme) -> ColorScheme {
    ColorScheme {
        primary: darken(c.primary, 0.1),
        on_primary: darken(c.on_primary, 0.1),
        primary_container: darken(c.primary_container, 0.1),
        on_primary_container: darken(c.on_primary_container, 0.1),
        inverse_primary: darken(c.inverse_primary, 0.1),
        secondary: darken(c.secondary, 0.05),
        on_secondary: darken(c.on_secondary, 0.05),
        secondary_container: darken(c.secondary_container, 0.05),
        on_secondary_container: darken(c.on_secondary_container, 0.05),
        error: darken(c.error, 0.05),
        surface: 0,
        on_surface: darken(c.on_surface, 0.15),
        surface_tint: darken(c.surface_tint, 0.5),
        inverse_surface: darken(c.inverse_surface, 0.5),
        on_inverse_surface: darken(c.on_inverse_surface, 0.5),
        surface_container: darken(c.surface_container, 0.5),
        surface_container_high: darken(c.surface_container_high, 0.5),
        surface_container_highest: darken(c.surface_container_highest, 0.4),
        ..*c
    }
}

/// 基线 `Color.darken`：`Color.lerp(this, Colors.black, amount)`，每个分量按
/// 浮点插值后四舍五入。
#[must_use]
pub fn darken(rgb: u32, amount: f64) -> u32 {
    let ch = |shift: u32| {
        let v = f64::from((rgb >> shift) & 0xFF) * (1.0 - amount);
        // 0–255 之内，截断安全。
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let v = v.round().clamp(0.0, 255.0) as u32;
        v << shift
    };
    ch(16) | ch(8) | ch(0)
}

fn dynamic_variant(variant: usize) -> Option<Variant> {
    Some(match variant {
        0 => Variant::TonalSpot,
        1 => Variant::Fidelity,
        2 => Variant::Monochrome,
        3 => Variant::Neutral,
        4 => Variant::Vibrant,
        5 => Variant::Expressive,
        6 => Variant::Content,
        7 => Variant::Rainbow,
        8 => Variant::FruitSalad,
        _ => return None,
    })
}

fn dynamic(seed: u32, variant: Variant, dark: bool) -> ColorScheme {
    let s = DynamicScheme::by_variant(Rgb::from_u32(seed), &variant, dark, None);
    let u = |c: Rgb| c.as_u32();
    let mut out = ColorScheme {
        primary: u(s.primary()),
        on_primary: u(s.on_primary()),
        primary_container: u(s.primary_container()),
        on_primary_container: u(s.on_primary_container()),
        secondary: u(s.secondary()),
        on_secondary: u(s.on_secondary()),
        secondary_container: u(s.secondary_container()),
        on_secondary_container: u(s.on_secondary_container()),
        tertiary: u(s.tertiary()),
        on_tertiary: u(s.on_tertiary()),
        tertiary_container: u(s.tertiary_container()),
        on_tertiary_container: u(s.on_tertiary_container()),
        error: u(s.error()),
        on_error: u(s.on_error()),
        error_container: u(s.error_container()),
        on_error_container: u(s.on_error_container()),
        surface: u(s.surface()),
        on_surface: u(s.on_surface()),
        on_surface_variant: u(s.on_surface_variant()),
        surface_container_lowest: u(s.surface_container_lowest()),
        surface_container_low: u(s.surface_container_low()),
        surface_container: u(s.surface_container()),
        surface_container_high: u(s.surface_container_high()),
        surface_container_highest: u(s.surface_container_highest()),
        outline: u(s.outline()),
        outline_variant: u(s.outline_variant()),
        shadow: u(s.shadow()),
        inverse_surface: u(s.inverse_surface()),
        on_inverse_surface: u(s.inverse_on_surface()),
        inverse_primary: u(s.inverse_primary()),
        // 基线（与 Flutter `ColorScheme.fromSeed` 一致）surfaceTint 取 primary。
        surface_tint: u(s.primary()),
    };
    // 基线 `useExpressiveOnContainerColors: false`：浅色下 on*Container 取色调
    // 10 而不是 30。Fidelity / Content 按对比度求色调、Monochrome 另有规则，
    // 不受这个开关影响（错误色除外）。
    if !dark {
        let special = matches!(
            variant,
            Variant::Fidelity | Variant::Content | Variant::Monochrome
        );
        if !special {
            out.on_primary_container = u(s.primary_palette.tone(10));
            out.on_secondary_container = u(s.secondary_palette.tone(10));
            out.on_tertiary_container = u(s.tertiary_palette.tone(10));
        }
        out.on_error_container = u(s.error_palette.tone(10));
    }
    out
}

/// flex_seed_scheme 的 `FlexTones`：各角色的色调与各色板的彩度规则。
#[derive(Debug, Clone, Copy)]
struct Tones {
    primary: u8,
    on_primary: u8,
    primary_container: u8,
    on_primary_container: u8,
    secondary: u8,
    on_secondary: u8,
    secondary_container: u8,
    on_secondary_container: u8,
    tertiary: u8,
    on_tertiary: u8,
    tertiary_container: u8,
    on_tertiary_container: u8,
    error: u8,
    on_error: u8,
    error_container: u8,
    on_error_container: u8,
    surface: u8,
    surface_container_lowest: u8,
    surface_container_low: u8,
    surface_container: u8,
    surface_container_high: u8,
    surface_container_highest: u8,
    on_surface: u8,
    on_surface_variant: u8,
    inverse_surface: u8,
    on_inverse_surface: u8,
    inverse_primary: u8,
    surface_tint: u8,
    outline: u8,
    outline_variant: u8,
    shadow: u8,
    // 彩度：`None` 表示用种子色自己的彩度。
    primary_chroma: Option<f64>,
    /// `None` 时按 48（`FlexCorePalette.fromSeeds` 的默认）。
    primary_min_chroma: Option<f64>,
    secondary_chroma: Option<f64>,
    secondary_min_chroma: f64,
    tertiary_chroma: Option<f64>,
    tertiary_min_chroma: f64,
    tertiary_hue_rotation: f64,
    neutral_chroma: f64,
    neutral_variant_chroma: f64,
}

/// `FlexTones.light()` 的默认值。
const LIGHT: Tones = Tones {
    primary: 40,
    on_primary: 100,
    primary_container: 90,
    on_primary_container: 10,
    secondary: 40,
    on_secondary: 100,
    secondary_container: 90,
    on_secondary_container: 10,
    tertiary: 40,
    on_tertiary: 100,
    tertiary_container: 90,
    on_tertiary_container: 10,
    error: 40,
    on_error: 100,
    error_container: 90,
    on_error_container: 10,
    surface: 98,
    surface_container_lowest: 100,
    surface_container_low: 96,
    surface_container: 94,
    surface_container_high: 92,
    surface_container_highest: 90,
    on_surface: 10,
    on_surface_variant: 30,
    inverse_surface: 20,
    on_inverse_surface: 95,
    inverse_primary: 80,
    surface_tint: 40,
    outline: 50,
    outline_variant: 80,
    shadow: 0,
    primary_chroma: None,
    primary_min_chroma: None,
    secondary_chroma: None,
    secondary_min_chroma: 0.0,
    tertiary_chroma: None,
    tertiary_min_chroma: 0.0,
    tertiary_hue_rotation: 60.0,
    neutral_chroma: 6.0,
    neutral_variant_chroma: 8.0,
};

/// `FlexTones.dark()` 的默认值。
const DARK: Tones = Tones {
    primary: 80,
    on_primary: 20,
    primary_container: 30,
    on_primary_container: 90,
    secondary: 80,
    on_secondary: 20,
    secondary_container: 30,
    on_secondary_container: 90,
    tertiary: 80,
    on_tertiary: 20,
    tertiary_container: 30,
    on_tertiary_container: 90,
    error: 80,
    on_error: 20,
    error_container: 30,
    on_error_container: 90,
    surface: 6,
    surface_container_lowest: 4,
    surface_container_low: 10,
    surface_container: 12,
    surface_container_high: 17,
    surface_container_highest: 22,
    on_surface: 90,
    on_surface_variant: 80,
    inverse_surface: 90,
    on_inverse_surface: 20,
    inverse_primary: 40,
    surface_tint: 80,
    outline: 60,
    outline_variant: 30,
    ..LIGHT
};

/// 基线 `FlexTones.<variant>(brightness)`（flex_tones.dart）。只填与
/// `light()` / `dark()` 默认值不同的项。
#[allow(clippy::too_many_lines)] // 一张表，拆开反而难对照基线
fn flex_tones(variant: usize, dark: bool) -> Tones {
    let base = if dark { DARK } else { LIGHT };
    match (variant, dark) {
        // material：与 Flutter 3.22 之前 `ColorScheme.fromSeed` 的 Material 3 对齐。
        (9, _) => Tones {
            primary_chroma: Some(36.0),
            primary_min_chroma: Some(36.0),
            secondary_chroma: Some(16.0),
            tertiary_chroma: Some(24.0),
            ..base
        },
        // material3Legacy（默认）。
        (10, _) => Tones {
            surface: if dark { 10 } else { 99 },
            primary_chroma: Some(48.0),
            primary_min_chroma: Some(48.0),
            secondary_chroma: Some(16.0),
            tertiary_chroma: Some(24.0),
            neutral_chroma: 4.0,
            ..base
        },
        // soft
        (11, _) => Tones {
            primary_chroma: Some(30.0),
            primary_min_chroma: Some(0.0),
            secondary_chroma: Some(14.0),
            tertiary_chroma: Some(20.0),
            ..base
        },
        // vivid
        (12, false) => Tones {
            primary: 30,
            surface_tint: 30,
            surface: 98,
            primary_min_chroma: Some(50.0),
            ..base
        },
        (12, true) => Tones {
            on_primary: 10,
            primary_container: 20,
            primary_min_chroma: Some(50.0),
            ..base
        },
        // vividSurfaces / vividBackground（后者只多改了 surface）。
        (13 | 17, false) => Tones {
            primary: 30,
            on_primary: 98,
            on_secondary: 98,
            on_tertiary: 98,
            on_error: 98,
            surface: if variant == 17 { 100 } else { base.surface },
            on_surface_variant: 20,
            inverse_surface: 30,
            surface_tint: 30,
            primary_min_chroma: Some(50.0),
            neutral_chroma: 5.0,
            neutral_variant_chroma: 10.0,
            ..base
        },
        (13 | 17, true) => Tones {
            on_primary: 10,
            on_secondary: 10,
            on_tertiary: 10,
            primary_container: 20,
            surface: if variant == 17 { 5 } else { base.surface },
            on_surface_variant: 95,
            inverse_surface: 95,
            primary_min_chroma: Some(50.0),
            neutral_chroma: 5.0,
            neutral_variant_chroma: 10.0,
            ..base
        },
        // highContrast
        (14, false) => Tones {
            primary: 30,
            tertiary: 30,
            tertiary_container: 95,
            error_container: 95,
            surface_tint: 30,
            surface: 99,
            primary_min_chroma: Some(65.0),
            secondary_min_chroma: 55.0,
            tertiary_min_chroma: 55.0,
            ..base
        },
        (14, true) => Tones {
            on_primary: 10,
            on_secondary: 10,
            on_tertiary: 10,
            on_error: 10,
            primary_container: 20,
            secondary_container: 20,
            tertiary_container: 20,
            error_container: 20,
            on_error_container: 90,
            surface: 4,
            on_surface: 96,
            surface_container_lowest: 0,
            surface_container_low: 6,
            primary_min_chroma: Some(65.0),
            secondary_min_chroma: 55.0,
            tertiary_min_chroma: 55.0,
            ..base
        },
        // ultraContrast
        (15, false) => Tones {
            primary: 20,
            on_primary_container: 5,
            on_secondary_container: 5,
            tertiary: 30,
            tertiary_container: 95,
            on_tertiary_container: 5,
            error_container: 95,
            on_error_container: 5,
            surface: 100,
            surface_container_low: 98,
            surface_container: 96,
            on_surface: 0,
            on_surface_variant: 6,
            on_inverse_surface: 99,
            inverse_primary: 90,
            outline: 40,
            outline_variant: 70,
            surface_tint: 30,
            primary_min_chroma: Some(60.0),
            secondary_min_chroma: 70.0,
            tertiary_min_chroma: 65.0,
            neutral_chroma: 3.0,
            neutral_variant_chroma: 6.0,
            ..base
        },
        (15, true) => Tones {
            primary: 90,
            on_primary: 2,
            on_primary_container: 98,
            secondary: 95,
            on_secondary: 2,
            on_secondary_container: 98,
            tertiary: 95,
            on_tertiary: 2,
            on_tertiary_container: 98,
            on_error: 2,
            on_error_container: 98,
            surface: 2,
            surface_container_lowest: 0,
            surface_container_low: 6,
            on_surface: 99,
            on_surface_variant: 95,
            on_inverse_surface: 10,
            outline: 80,
            outline_variant: 50,
            surface_tint: 95,
            primary_min_chroma: Some(60.0),
            secondary_min_chroma: 70.0,
            tertiary_min_chroma: 65.0,
            neutral_chroma: 3.0,
            neutral_variant_chroma: 6.0,
            ..base
        },
        // jolly
        (16, false) => Tones {
            primary: 30,
            on_primary: 99,
            secondary: 50,
            on_secondary: 99,
            secondary_container: 95,
            on_tertiary: 99,
            on_error: 99,
            surface_tint: 30,
            tertiary_chroma: Some(40.0),
            primary_min_chroma: Some(55.0),
            secondary_min_chroma: 40.0,
            neutral_chroma: 6.0,
            neutral_variant_chroma: 10.0,
            ..base
        },
        (16, true) => Tones {
            on_primary: 10,
            secondary: 90,
            on_secondary: 10,
            secondary_container: 20,
            on_tertiary: 10,
            on_error: 10,
            tertiary_chroma: Some(40.0),
            primary_min_chroma: Some(55.0),
            secondary_min_chroma: 40.0,
            neutral_chroma: 6.0,
            neutral_variant_chroma: 10.0,
            ..base
        },
        // oneHue
        (18, false) => Tones {
            secondary_container: 95,
            tertiary: 30,
            tertiary_container: 80,
            primary_min_chroma: Some(55.0),
            secondary_chroma: Some(26.0),
            tertiary_chroma: Some(36.0),
            tertiary_hue_rotation: 0.0,
            ..base
        },
        (18, true) => Tones {
            tertiary: 90,
            tertiary_container: 40,
            on_tertiary_container: 95,
            primary_min_chroma: Some(55.0),
            secondary_chroma: Some(26.0),
            tertiary_chroma: Some(36.0),
            tertiary_hue_rotation: 0.0,
            ..base
        },
        // candyPop / chroma：浅色只差 secondary、surface 与彩度。
        (19 | 20, false) => {
            let candy = variant == 19;
            Tones {
                primary: 40,
                primary_container: 80,
                on_primary_container: 4,
                secondary: if candy { 60 } else { 50 },
                secondary_container: 92,
                on_secondary_container: 10,
                tertiary: 50,
                tertiary_container: 95,
                on_tertiary_container: 6,
                surface: if candy { 100 } else { 99 },
                on_surface: if candy { 6 } else { 4 },
                on_surface_variant: 10,
                on_inverse_surface: 98,
                inverse_primary: 90,
                outline: 30,
                outline_variant: 70,
                surface_tint: 30,
                primary_min_chroma: Some(if candy { 60.0 } else { 0.0 }),
                secondary_min_chroma: if candy { 44.0 } else { 0.0 },
                tertiary_min_chroma: if candy { 50.0 } else { 0.0 },
                neutral_chroma: 2.0,
                neutral_variant_chroma: 4.0,
                ..base
            }
        }
        (19 | 20, true) => {
            let candy = variant == 19;
            Tones {
                primary: 80,
                on_primary: 12,
                primary_container: 40,
                on_primary_container: 97,
                secondary: 70,
                on_secondary: 4,
                secondary_container: 50,
                on_secondary_container: 96,
                tertiary: 87,
                on_tertiary: 5,
                on_tertiary_container: 92,
                on_error: 6,
                on_error_container: 95,
                surface: if candy { 6 } else { 4 },
                surface_container_lowest: if candy {
                    base.surface_container_lowest
                } else {
                    2
                },
                surface_container_low: if candy { base.surface_container_low } else { 6 },
                on_surface: 95,
                on_surface_variant: 90,
                on_inverse_surface: 10,
                outline: 60,
                outline_variant: 40,
                surface_tint: 95,
                primary_min_chroma: Some(if candy { 60.0 } else { 0.0 }),
                secondary_min_chroma: if candy { 44.0 } else { 0.0 },
                tertiary_min_chroma: if candy { 50.0 } else { 0.0 },
                neutral_chroma: if candy { 2.0 } else { 3.0 },
                neutral_variant_chroma: if candy { 4.0 } else { 6.0 },
                ..base
            }
        }
        _ => base,
    }
}

/// `FlexSeedScheme._tones` + `FlexCorePalette.fromSeeds`（只有主种子色）。
fn flex(seed: u32, t: &Tones) -> ColorScheme {
    let hct = Hct::new(Rgb::from_u32(seed));
    let hue = hct.get_hue();
    let chroma = hct.get_chroma();
    let primary_chroma = t
        .primary_chroma
        .unwrap_or(chroma)
        .max(t.primary_min_chroma.unwrap_or(48.0));
    let secondary_chroma = t
        .secondary_chroma
        .unwrap_or(chroma)
        .max(t.secondary_min_chroma);
    let tertiary_chroma = t
        .tertiary_chroma
        .unwrap_or(chroma)
        .max(t.tertiary_min_chroma);
    let tertiary_hue = (hue + t.tertiary_hue_rotation).rem_euclid(360.0);
    let pal = |h: f64, c: f64| move |tone: u8| Rgb::from(Hct::from(h, c, f64::from(tone))).as_u32();
    let p = pal(hue, primary_chroma);
    let s = pal(hue, secondary_chroma);
    let te = pal(tertiary_hue, tertiary_chroma);
    let n = pal(hue, t.neutral_chroma);
    let nv = pal(hue, t.neutral_variant_chroma);
    let e = pal(25.0, 84.0);
    ColorScheme {
        primary: p(t.primary),
        on_primary: p(t.on_primary),
        primary_container: p(t.primary_container),
        on_primary_container: p(t.on_primary_container),
        secondary: s(t.secondary),
        on_secondary: s(t.on_secondary),
        secondary_container: s(t.secondary_container),
        on_secondary_container: s(t.on_secondary_container),
        tertiary: te(t.tertiary),
        on_tertiary: te(t.on_tertiary),
        tertiary_container: te(t.tertiary_container),
        on_tertiary_container: te(t.on_tertiary_container),
        error: e(t.error),
        on_error: e(t.on_error),
        error_container: e(t.error_container),
        on_error_container: e(t.on_error_container),
        surface: n(t.surface),
        on_surface: n(t.on_surface),
        on_surface_variant: nv(t.on_surface_variant),
        surface_container_lowest: n(t.surface_container_lowest),
        surface_container_low: n(t.surface_container_low),
        surface_container: n(t.surface_container),
        surface_container_high: n(t.surface_container_high),
        surface_container_highest: n(t.surface_container_highest),
        outline: nv(t.outline),
        outline_variant: nv(t.outline_variant),
        shadow: n(t.shadow),
        inverse_surface: n(t.inverse_surface),
        on_inverse_surface: n(t.on_inverse_surface),
        inverse_primary: p(t.inverse_primary),
        surface_tint: p(t.surface_tint),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seed_color_follows_baseline() {
        assert_eq!(seed_color(1), 0xFB_72_99);
        assert_eq!(seed_color(0), 0x5C_B6_7B);
        // 自定义颜色存 ARGB。
        assert_eq!(seed_color(0xFF_12_34_56), 0x12_34_56);
        assert!(!is_custom(1));
        assert!(!is_custom(19));
        assert!(is_custom(0xFF_12_34_56));
    }

    #[test]
    fn tonal_spot_pink_matches_material_reference() {
        // theme.slint 原先手抄的是「经典粉」在 Material 3 tonal spot 下的值
        // （primary 浅 #8B4A60 / 深 #FFB1C6，surface #FFF8F8 / #191113），用来
        // 核对 HCT 管线没接错（手抄值本身有几个单位的误差）。
        let light = from_seed(seed_color(1), 0, false);
        let dark = from_seed(seed_color(1), 0, true);
        let near = |a: u32, b: u32| {
            [16, 8, 0]
                .iter()
                .all(|s| ((a >> s) & 0xFF).abs_diff((b >> s) & 0xFF) <= 6)
        };
        assert!(near(light.primary, 0x8B_4A_60), "{:06X}", light.primary);
        assert!(near(dark.primary, 0xFF_B1_C6), "{:06X}", dark.primary);
        assert!(near(light.surface, 0xFF_F8_F8), "{:06X}", light.surface);
        assert!(near(dark.surface, 0x19_11_13), "{:06X}", dark.surface);
    }

    #[test]
    fn default_variant_is_material3_legacy() {
        // 基线默认 `material3Legacy`：primary 彩度至少 48，比 tonal spot 更艳；
        // surface 取色调 99 / 10。
        let light = from_seed(seed_color(1), DEFAULT_VARIANT, false);
        let dark = from_seed(seed_color(1), DEFAULT_VARIANT, true);
        let hct = |c: u32| Hct::new(Rgb::from_u32(c));
        assert!(hct(light.primary).get_chroma() > 44.0);
        assert!((hct(light.primary).get_tone() - 40.0).abs() < 1.0);
        assert!((hct(dark.primary).get_tone() - 80.0).abs() < 1.0);
        assert!((hct(light.surface).get_tone() - 99.0).abs() < 1.0);
        assert!((hct(dark.surface).get_tone() - 10.0).abs() < 1.0);
        assert_eq!(light.on_primary, 0xFF_FF_FF);
        assert_eq!(light.surface_container_lowest, 0xFF_FF_FF);
        assert_eq!(light.shadow, 0);
    }

    #[test]
    fn every_variant_builds_and_out_of_range_falls_back() {
        for v in 0..VARIANTS.len() {
            for dark in [false, true] {
                let s = from_seed(0x21_96_F3, v, dark);
                // 深色的 surface 比浅色暗。
                let lum = |c: u32| (c >> 16 & 0xFF) + (c >> 8 & 0xFF) + (c & 0xFF);
                if dark {
                    assert!(lum(s.surface) < 200, "{v}");
                } else {
                    assert!(lum(s.surface) > 600, "{v}");
                }
            }
        }
        assert_eq!(
            from_seed(0x21_96_F3, 99, false),
            from_seed(0x21_96_F3, DEFAULT_VARIANT, false)
        );
    }

    #[test]
    fn tonal_spot_uses_non_expressive_on_containers() {
        let s = from_seed(0xFB_72_99, 0, false);
        let on = Hct::new(Rgb::from_u32(s.on_primary_container)).get_tone();
        assert!((on - 10.0).abs() < 1.5, "{on}");
    }

    #[test]
    fn pure_black_darkens_like_baseline() {
        assert_eq!(darken(0xFF_FF_FF, 0.5), 0x80_80_80);
        assert_eq!(darken(0x64_C8_0A, 0.1), 0x5A_B4_09);
        let s = from_seed(0xFB_72_99, DEFAULT_VARIANT, true);
        let b = pure_black(&s);
        assert_eq!(b.surface, 0);
        assert_eq!(b.primary, darken(s.primary, 0.1));
        assert_eq!(
            b.surface_container_highest,
            darken(s.surface_container_highest, 0.4)
        );
        // 没改的角色原样保留。
        assert_eq!(b.tertiary, s.tertiary);
        assert_eq!(b.surface_container_low, s.surface_container_low);
    }
}
