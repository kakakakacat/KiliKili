//! 字体设置与屏幕帧率的取值规则（#623，对应 Flutter
//! `lib/pages/setting/pages/font_setting.dart`、`lib/utils/font_utils.dart` 与
//! `lib/pages/setting/pages/display_mode.dart`）。配色在 [`crate::color_scheme`]。

/// 字体设置。
pub mod font {
    /// 基线 `FontWeight.normal.index`：`appFontWeightV2` 没存时的字重档。
    pub const NORMAL_WEIGHT: i64 = 3;
    /// 字重档的上限（`FontWeight.values` 共 9 档，w100–w900）。
    pub const MAX_WEIGHT: i64 = 8;
    /// 字号倍数的范围与档数（基线 `Slider(min: 0.85, max: 1.6, divisions: 15)`）。
    pub const SCALE_MIN: f64 = 0.85;
    pub const SCALE_MAX: f64 = 1.6;
    pub const SCALE_DIVISIONS: u32 = 15;
    /// 自定义字体存成的文件名（基线 `FontUtils.kFontName`）。
    pub const CUSTOM_FONT_FILE: &str = "customFont.otf";
    /// 能导入的扩展名（基线 `FontUtils._kFontExts`）。
    pub const EXTENSIONS: [&str; 3] = ["ttf", "ttc", "otf"];

    /// `appFont` 存的是不是导入的字体（基线 `_isCutsomFont`：名字里带 `/`）。
    #[must_use]
    pub fn is_custom(name: &str) -> bool {
        name.contains('/')
    }

    /// 导入字体的名字（基线 `'$now/${basenameWithoutExtension(file.name)}'`）。
    #[must_use]
    pub fn custom_name(now_ms: i64, file_stem: &str) -> String {
        format!("{now_ms}/{file_stem}")
    }

    /// 列表与「字体：」后面显示的名字：导入的只显示文件名部分；没选显示「默认」。
    #[must_use]
    pub fn display_name(name: Option<&str>) -> String {
        match name {
            None => "默认".to_owned(),
            Some(n) if is_custom(n) => n.rsplit('/').next().unwrap_or(n).to_owned(),
            Some(n) => n.to_owned(),
        }
    }

    /// 字重档 → CSS 字重（基线 `FontWeight.values[i]`：w100 起每档 +100）。
    #[must_use]
    pub fn css_weight(index: i64) -> i32 {
        let i = index.clamp(0, MAX_WEIGHT);
        // 0–8，转换不会溢出。
        i32::try_from(i + 1).unwrap_or(4) * 100
    }

    /// 字重滑杆的标签（基线 `'w${(_selectedWeight + 1) * 100}'`）。
    #[must_use]
    pub fn weight_label(index: i64) -> String {
        format!("w{}", css_weight(index))
    }

    /// 字号滑杆吸附到档位并保留两位（基线 `value.toPrecision(2)`）。
    #[must_use]
    pub fn snap_scale(v: f64) -> f64 {
        let step = (SCALE_MAX - SCALE_MIN) / f64::from(SCALE_DIVISIONS);
        let v = v.clamp(SCALE_MIN, SCALE_MAX);
        let snapped = SCALE_MIN + ((v - SCALE_MIN) / step).round() * step;
        (snapped * 100.0).round() / 100.0
    }

    /// 字号滑杆的标签（基线 `_selectedScale == 1.0 ? '默认' : toStringAsFixed(2)`）。
    #[must_use]
    pub fn scale_label(scale: f64) -> String {
        if (scale - 1.0).abs() < f64::EPSILON {
            "默认".to_owned()
        } else {
            format!("{scale:.2}")
        }
    }

    /// 系统字体列表：去掉隐藏族（macOS 以 `.` 开头）、去重、按名字排。基线按
    /// 平台各自枚举（fontconfig / DirectWrite / Android 字体目录），顺序是系统给的；
    /// 这里统一排序，方便找。
    #[must_use]
    pub fn system_list<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<String> {
        let mut out: Vec<String> = names
            .into_iter()
            .filter(|n| !n.is_empty() && !n.starts_with('.'))
            .map(str::to_owned)
            .collect();
        out.sort_by_key(|n| n.to_lowercase());
        out.dedup();
        out
    }
}

/// 屏幕帧率（Android 的显示模式，基线 flutter_displaymode 的 `DisplayMode`）。
pub mod display {
    /// 一个显示模式。`id == 0` 且其余为 0 是「自动」。
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct DisplayMode {
        pub id: i32,
        pub width: i32,
        pub height: i32,
        pub refresh_rate: f64,
    }

    /// 基线 `DisplayMode.auto`。
    pub const AUTO: DisplayMode = DisplayMode {
        id: 0,
        width: 0,
        height: 0,
        refresh_rate: 0.0,
    };

    impl DisplayMode {
        /// 存进 `displayMode` 的字符串（基线 `toString()`：
        /// `'#$id ${width}x$height @ ${refreshRate.toInt()}Hz'`）。
        #[must_use]
        pub fn key(&self) -> String {
            // 刷新率只取整数部分（基线 `toInt()`）。
            #[allow(clippy::cast_possible_truncation)]
            let hz = self.refresh_rate.trunc() as i64;
            format!("#{} {}x{} @ {hz}Hz", self.id, self.width, self.height)
        }

        /// 基线 `==`：只比宽、高与刷新率，不比 id。
        #[must_use]
        pub fn same(&self, other: &Self) -> bool {
            self.width == other.width
                && self.height == other.height
                && (self.refresh_rate - other.refresh_rate).abs() < f64::EPSILON
        }

        /// 列表里显示的名字：自动显示「自动」，系统当前用的那个后面标「  [系统]」。
        #[must_use]
        pub fn label(&self, active: Option<&Self>) -> String {
            if self.same(&AUTO) {
                return "自动".to_owned();
            }
            let sys = if active.is_some_and(|a| a.same(self)) {
                "  [系统]"
            } else {
                ""
            };
            format!("{}{sys}", self.key())
        }
    }

    /// 存过的值对应哪一个（基线 `modes.firstWhereOrNull((e) => e.toString() == value)`，
    /// 找不到按自动）。
    #[must_use]
    pub fn preferred(stored: Option<&str>, modes: &[DisplayMode]) -> DisplayMode {
        stored
            .and_then(|v| modes.iter().find(|m| m.key() == v))
            .copied()
            .unwrap_or(AUTO)
    }
}

#[cfg(test)]
mod tests {
    use super::display::{AUTO, DisplayMode, preferred};
    use super::font;

    #[test]
    fn font_names_follow_baseline() {
        assert!(font::is_custom("1700000000000/MyFont"));
        assert!(!font::is_custom("PingFang SC"));
        assert_eq!(font::custom_name(17, "MyFont"), "17/MyFont");
        assert_eq!(font::display_name(Some("17/MyFont")), "MyFont");
        assert_eq!(font::display_name(Some("Arial")), "Arial");
        assert_eq!(font::display_name(None), "默认");
    }

    #[test]
    fn weight_and_scale() {
        assert_eq!(font::css_weight(font::NORMAL_WEIGHT), 400);
        assert_eq!(font::css_weight(0), 100);
        assert_eq!(font::css_weight(99), 900);
        assert_eq!(font::weight_label(8), "w900");
        assert!((font::snap_scale(1.02) - 1.0).abs() < 1e-9);
        assert!((font::snap_scale(0.9) - 0.9).abs() < 1e-9);
        assert!((font::snap_scale(9.0) - 1.6).abs() < 1e-9);
        assert_eq!(font::scale_label(1.0), "默认");
        assert_eq!(font::scale_label(1.15), "1.15");
    }

    #[test]
    fn system_list_sorts_and_hides_dot_families() {
        let l = font::system_list([".SF NS", "b", "A", "", "b"]);
        assert_eq!(l, ["A", "b"]);
    }

    #[test]
    fn display_mode_key_and_lookup() {
        let m = DisplayMode {
            id: 2,
            width: 1080,
            height: 2400,
            refresh_rate: 120.0,
        };
        assert_eq!(m.key(), "#2 1080x2400 @ 120Hz");
        assert_eq!(AUTO.key(), "#0 0x0 @ 0Hz");
        assert_eq!(AUTO.label(None), "自动");
        assert_eq!(m.label(Some(&m)), "#2 1080x2400 @ 120Hz  [系统]");
        let modes = [AUTO, m];
        assert_eq!(preferred(Some("#2 1080x2400 @ 120Hz"), &modes), m);
        assert_eq!(preferred(Some("#9 1x1 @ 1Hz"), &modes), AUTO);
        assert_eq!(preferred(None, &modes), AUTO);
    }
}
