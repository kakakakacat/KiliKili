//! 设置页通用控件的取值规则（#615，对应 Flutter `lib/pages/setting/widgets/*`）。
//!
//! 控件长什么样留在宿主；这里只放「两端必须一致」的那部分：滑杆的吸附与
//! 精度、滑杆标签的格式、「选一个或自定义」的选项列表怎么拼、自定义数字怎么
//! 解析、有序多选的勾选顺序、滑杆的取值范围从设置项表的哪里来。

use super::{Constraint, SettingSpec};

/// 滑杆的范围：设置项表里的 `DoubleRange` / `IntRange`（与基线各处
/// `SliderDialog(min:, max:)` 一致，表就是照它抄的）。别的约束没有范围。
#[must_use]
#[allow(clippy::cast_precision_loss)] // 设置里的整数远小于 2^53
pub fn slider_bounds(spec: &SettingSpec) -> Option<(f64, f64)> {
    match spec.constraint {
        Constraint::DoubleRange { min, max } => Some((min, max)),
        Constraint::IntRange { min, max } => Some((min as f64, max as f64)),
        _ => None,
    }
}

/// 基线 `double.toPrecision(n)`：乘 10ⁿ 四舍五入再除回去。
#[must_use]
pub fn to_precision(v: f64, precise: u32) -> f64 {
    let m = 10_f64.powi(i32::try_from(precise).unwrap_or(i32::MAX));
    (v * m).round() / m
}

/// 拖动滑杆得到的值：先夹进范围，有 `divisions` 时吸附到最近的刻度（基线
/// Material `Slider` 的行为），再按精度取整（基线 `onChanged` 里的
/// `toPrecision(precise)`）。
#[must_use]
pub fn slider_value(raw: f64, min: f64, max: f64, divisions: Option<u32>, precise: u32) -> f64 {
    if !raw.is_finite() || max <= min {
        return min;
    }
    let mut v = raw.clamp(min, max);
    if let Some(n) = divisions.filter(|n| *n > 0) {
        let step = (max - min) / f64::from(n);
        v = (((v - min) / step).round() * step + min).clamp(min, max);
    }
    to_precision(v, precise)
}

/// 滑杆的标签（基线 `toStringAsFixed(precise)` + 后缀）。
#[must_use]
pub fn slider_label(v: f64, precise: u32, suffix: &str) -> String {
    format!("{v:.prec$}{suffix}", prec = precise as usize)
}

/// 「选一个或自定义」的选项（基线 `getVideoFilterSelectModel`）：预设档位里
/// 没有当前值时把它加进去，升序排好。「自定义」那一项由宿主接在最后。
#[must_use]
pub fn choice_list(presets: &[i64], current: i64) -> Vec<i64> {
    let mut out = presets.to_vec();
    if !out.contains(&current) {
        out.push(current);
    }
    out.sort_unstable();
    out
}

/// 自定义数字（基线输入框只收数字，确定时 `int.parse`）。空的、带别的字符的、
/// 超出 `i64` 的都不收。
#[must_use]
pub fn parse_custom_int(text: &str) -> Option<i64> {
    let t = text.trim();
    if t.is_empty() || !t.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    t.parse().ok()
}

/// 小数输入框（基线 `_showDecimalDialog`：输入只收数字和小数点，确定时
/// `double.parse`）。空的、带别的字符的、不止一个小数点的都不收。
#[must_use]
pub fn parse_decimal(text: &str) -> Option<f64> {
    let t = text.trim();
    if t.is_empty() || !t.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// 「弹幕行高」输入框的值（基线 `_showDmHeightDialog`：`max(1.0,
/// double.parse(text).toPrecision(1))`）。解析不了时 `None`（基线弹异常文案）。
#[must_use]
pub fn danmaku_line_height(text: &str) -> Option<f64> {
    parse_decimal(text).map(|v| to_precision(v, 1).max(1.0))
}

/// 小数在输入框里的初值，照 Dart `double.toString`：整数也带 `.0`（`4.0`）。
#[must_use]
pub fn decimal_text(v: f64) -> String {
    if v.is_finite() && v.fract() == 0.0 && v.abs() < 1e21 {
        format!("{v:.1}")
    } else {
        v.to_string()
    }
}

/// 有序多选点了第 `k` 项（基线 `OrderedMultiSelectDialog`）：没勾的接到最后，
/// 勾了的去掉、后面的序号往前挪。`order` 是按勾选先后排的项下标，项上显示的
/// 数字是它在 `order` 里的位置 + 1。
pub fn ordered_toggle(order: &mut Vec<usize>, k: usize) {
    if let Some(p) = order.iter().position(|x| *x == k) {
        order.remove(p);
    } else {
        order.push(k);
    }
}

/// 无序多选点了第 `k` 项（基线 `MultiSelectDialog`）。
pub fn multi_toggle(selected: &mut Vec<usize>, k: usize) {
    ordered_toggle(selected, k);
}

/// 「音量均衡」的「自定义参数」（基线 `AudioNormalization.custom` 存的 `'3'`
/// 是对话框里的选项值，选了之后存的是输入的参数串）。
pub const AUDIO_NORM_CUSTOM: &str = "3";

/// 「音量均衡」对话框的选项值（基线 `audioNormalization` 里的 `Set`）：
/// 禁用 `0`、dynaudnorm `1`、（不是兜底那一问时）loudnorm `2`、当前值（已有的
/// 不重复）、自定义 `3`，按插入顺序去重。
#[must_use]
pub fn audio_norm_choices(current: &str, fallback: bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |v: &str| {
        if !out.iter().any(|x| x == v) {
            out.push(v.to_owned());
        }
    };
    push("0");
    push("1");
    if !fallback {
        push("2");
    }
    push(current);
    push(AUDIO_NORM_CUSTOM);
    out
}

/// 自定义参数里有没有 loudnorm 段（基线 `loudnormRegExp = 'loudnorm=([^,]+)'`
/// 的 `hasMatch`）：有就接着问「服务器无 loudnorm 配置时使用」。
#[must_use]
pub fn has_loudnorm(param: &str) -> bool {
    const KEY: &str = "loudnorm=";
    param.match_indices(KEY).any(|(i, _)| {
        param[i + KEY.len()..]
            .chars()
            .next()
            .is_some_and(|c| c != ',')
    })
}

/// 选了「音量均衡」的哪一项之后要不要接着问兜底（基线：选了 loudnorm `2`，
/// 或主设置的自定义参数里带 loudnorm）。
#[must_use]
pub fn audio_norm_asks_fallback(value: &str, custom: bool, fallback: bool) -> bool {
    if custom {
        !fallback && has_loudnorm(value)
    } else {
        value == "2"
    }
}

/// 「首页标签页 / Navbar 编辑」页（基线 `BarSetPage.initState`）的初始列表：
/// 每项是（枚举下标, 勾没勾）。
///
/// - 没存过（`None`）：按枚举顺序全勾；
/// - 存过：勾的是存的那几项（存的是空列表时一个都不勾，同基线
///   `cache?.contains(e.index) ?? true`）；存的非空时按存的先后排，没存的排在
///   后面、彼此保持枚举顺序（基线按 `cacheIndex[index] ?? cacheIndex.length`
///   排序，同一下标存了两次以后一次为准）。认不出的下标忽略。
#[must_use]
pub fn bar_rows(stored: Option<&[i64]>, n: usize) -> Vec<(usize, bool)> {
    let pos = |i: usize| -> Option<usize> {
        let i = i64::try_from(i).ok()?;
        stored?.iter().rposition(|v| *v == i)
    };
    let mut rows: Vec<(usize, bool)> = (0..n)
        .map(|i| (i, stored.is_none() || pos(i).is_some()))
        .collect();
    if let Some(s) = stored
        && !s.is_empty()
    {
        // 基线没存的排在 `cacheIndex.length`，即所有存过的后面。
        rows.sort_by_key(|(i, _)| pos(*i).unwrap_or(usize::MAX));
    }
    rows
}

/// 「保存」时存的值（基线 `list.where((e) => e.second).map((e) => e.first.index)`）：
/// 勾了的按当前顺序。
#[must_use]
pub fn bar_saved(rows: &[(usize, bool)]) -> Vec<i64> {
    rows.iter()
        .filter(|(_, on)| *on)
        .filter_map(|(i, _)| i64::try_from(*i).ok())
        .collect()
}

/// 系统的横向滑动阈值（基线 `deviceTouchSlop`：平台没给 `physicalTouchSlop`
/// 时取 Flutter 的 `kTouchSlop`）。Slint 宿主取不到平台值，一律按它。
pub const DEVICE_TOUCH_SLOP: f64 = 18.0;

/// 「横向滑动阈值」的当前值（基线 `Pref.touchSlopH`，没存过是系统值 + 6）。
#[must_use]
pub fn touch_slop_h(s: &super::Settings) -> f64 {
    s.opt_double("touchSlopH")
        .unwrap_or(DEVICE_TOUCH_SLOP + 6.0)
}

/// 刷新滑动距离（基线 `refreshDragExtent = (displacement + kIndicatorSize) *
/// _kDragSizeFactorLimit`，指示器 49、系数 1.5）。
#[must_use]
pub fn refresh_drag_extent(displacement: f64) -> f64 {
    (displacement + 49.0) * 1.5
}

/// 代理端口输入框只收数字（基线 `FilteringTextInputFormatter.digitsOnly`）。
#[must_use]
pub fn digits_only(text: &str) -> String {
    text.chars().filter(char::is_ascii_digit).collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::float_cmp)]
mod tests {
    use super::*;

    #[test]
    fn danmaku_line_height_rounds_and_floors_at_one() {
        assert_eq!(danmaku_line_height("1.66"), Some(1.7));
        assert_eq!(danmaku_line_height("0.5"), Some(1.0));
        assert_eq!(danmaku_line_height("2"), Some(2.0));
        assert_eq!(danmaku_line_height(""), None);
        assert_eq!(danmaku_line_height("abc"), None);
    }

    #[test]
    fn decimal_input_follows_baseline_formatter() {
        assert_eq!(parse_decimal("4"), Some(4.0));
        assert_eq!(parse_decimal(" 0.5 "), Some(0.5));
        assert_eq!(parse_decimal(".5"), Some(0.5));
        assert_eq!(parse_decimal(""), None);
        assert_eq!(parse_decimal("-1"), None);
        assert_eq!(parse_decimal("1.2.3"), None);
        assert_eq!(parse_decimal("1e3"), None);
        assert_eq!(decimal_text(4.0), "4.0");
        assert_eq!(decimal_text(16.5), "16.5");
        assert_eq!(digits_only(" 8a8-88 "), "8888");
        assert!((refresh_drag_extent(40.0) - 133.5).abs() < f64::EPSILON);
    }

    #[test]
    fn slider_snaps_to_divisions_then_precision() {
        // Toast 不透明度：0–1，10 档，一位小数。
        assert_eq!(slider_value(0.34, 0.0, 1.0, Some(10), 1), 0.3);
        assert_eq!(slider_value(0.36, 0.0, 1.0, Some(10), 1), 0.4);
        assert_eq!(slider_value(1.7, 0.0, 1.0, Some(10), 1), 1.0);
        // 列宽：150–500，35 档（每档 10）。
        assert_eq!(slider_value(244.0, 150.0, 500.0, Some(35), 1), 240.0);
        // 没有刻度时只按精度取整。
        assert_eq!(slider_value(0.456, 0.0, 1.0, None, 2), 0.46);
        assert_eq!(slider_value(f64::NAN, 0.0, 1.0, None, 1), 0.0);
    }

    #[test]
    fn slider_label_is_fixed_digits_with_suffix() {
        assert_eq!(slider_label(0.3, 1, ""), "0.3");
        assert_eq!(slider_label(240.0, 1, "dp"), "240.0dp");
        assert_eq!(slider_label(50.0, 0, "%"), "50%");
    }

    #[test]
    fn choice_list_keeps_custom_value_sorted() {
        assert_eq!(choice_list(&[0, 30, 60], 30), vec![0, 30, 60]);
        assert_eq!(choice_list(&[0, 30, 60], 45), vec![0, 30, 45, 60]);
        assert_eq!(choice_list(&[5, 10, 15], 99), vec![5, 10, 15, 99]);
    }

    #[test]
    fn custom_int_takes_digits_only() {
        assert_eq!(parse_custom_int("42"), Some(42));
        assert_eq!(parse_custom_int(" 7 "), Some(7));
        assert_eq!(parse_custom_int(""), None);
        assert_eq!(parse_custom_int("-1"), None);
        assert_eq!(parse_custom_int("1.5"), None);
        assert_eq!(parse_custom_int("99999999999999999999"), None);
    }

    #[test]
    fn ordered_toggle_renumbers() {
        let mut o = vec![2, 0];
        ordered_toggle(&mut o, 1);
        assert_eq!(o, vec![2, 0, 1]);
        ordered_toggle(&mut o, 2);
        assert_eq!(o, vec![0, 1]);
    }

    #[test]
    fn audio_norm_choices_follow_baseline_set() {
        assert_eq!(audio_norm_choices("0", false), ["0", "1", "2", "3"]);
        assert_eq!(audio_norm_choices("2", true), ["0", "1", "2", "3"]);
        assert_eq!(audio_norm_choices("0", true), ["0", "1", "3"]);
        assert_eq!(
            audio_norm_choices("dynaudnorm=g=3", false),
            ["0", "1", "2", "dynaudnorm=g=3", "3"]
        );
        assert!(has_loudnorm("loudnorm=I=-16"));
        assert!(has_loudnorm("x,loudnorm=I"));
        assert!(!has_loudnorm("loudnorm="));
        assert!(!has_loudnorm("loudnorm=,x"));
        assert!(!has_loudnorm("dynaudnorm"));
        assert!(audio_norm_asks_fallback("2", false, false));
        assert!(audio_norm_asks_fallback("2", false, true));
        assert!(!audio_norm_asks_fallback("1", false, false));
        assert!(audio_norm_asks_fallback("loudnorm=I=-16", true, false));
        assert!(!audio_norm_asks_fallback("loudnorm=I=-16", true, true));
    }

    #[test]
    fn bounds_come_from_the_table() {
        let sp = super::super::spec("defaultToastOp").unwrap();
        assert_eq!(slider_bounds(sp), Some((0.0, 1.0)));
        let sp = super::super::spec("themeMode").unwrap();
        assert_eq!(slider_bounds(sp), None);
    }

    #[test]
    fn custom_filter_values_are_writable() {
        // 预设档位之外的自定义值要写得进去（基线「自定义」），负数不行。
        let mut s = super::super::Settings::new(super::super::HostPlatform::current());
        for key in [
            "minDurationForRcmd",
            "minPlayForRcmd",
            "minLikeRatioForRecommend",
            "fastForBackwardDuration",
            "sliderOffset",
        ] {
            assert!(s.set(key, 45_i64).is_ok(), "{key}");
            assert!(s.set(key, -1_i64).is_err(), "{key}");
        }
    }
    #[test]
    fn bar_rows_follow_baseline() {
        assert_eq!(bar_rows(None, 3), vec![(0, true), (1, true), (2, true)]);
        assert_eq!(
            bar_rows(Some(&[]), 3),
            vec![(0, false), (1, false), (2, false)]
        );
        assert_eq!(
            bar_rows(Some(&[2, 0, 9]), 4),
            vec![(2, true), (0, true), (1, false), (3, false)]
        );
        assert_eq!(bar_saved(&[(2, true), (0, false), (1, true)]), vec![2, 1]);
    }

    #[test]
    fn touch_slop_defaults_to_device_plus_six() {
        let mut s = super::super::Settings::new(super::super::HostPlatform::current());
        assert!((touch_slop_h(&s) - 24.0).abs() < f64::EPSILON);
        assert!(s.set("touchSlopH", 10.5).is_ok());
        assert!((touch_slop_h(&s) - 10.5).abs() < f64::EPSILON);
    }
}
