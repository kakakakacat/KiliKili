//! 字幕外观与摆放（#889 步骤 1，#909）。
//!
//! 字幕改成自己画（#889）之后，外观由设置决定，规则照基线
//! `v0.1.0:lib/plugin/pl_player/controller.dart` 的 `subTitleStyle` /
//! `getSubConfig`，摆放照 `media_kit_video` 的 `SubtitleView`（底部居中，
//! 四周按 `padding` 让开）与 `v0.1.0:lib/plugin/pl_player/view/view.dart`
//! 的 `_adjustSubPaddingIfNeeded`（控件显示时把底边距临时抬到至少 70）。
//!
//! 这些设置在 mpv / libass 那条路上从来没被消费过（libass 用的是它自己的
//! 默认样式），#889 起才真正生效。
//!
//! 单位：逻辑像素（与弹幕叠加层同一套）；宿主乘窗口缩放再光栅化。

use bili_domain::settings::Settings;

/// 基线字号的基准（`16 * fontScale`）。
pub const BASE_FONT_SIZE: f32 = 16.0;
/// 基线 `TextStyle.height`：行高是字号的 1.5 倍。
pub const LINE_HEIGHT: f32 = 1.5;
/// 基线 `letterSpacing` 与 `wordSpacing`（逻辑像素）。
pub const LETTER_SPACING: f32 = 0.1;
pub const WORD_SPACING: f32 = 0.1;
/// 控件显示时底边距至少这么多（基线 `_adjustSubPaddingIfNeeded` 的
/// `minPadding`），免得字幕压在进度条和按钮上。
pub const CONTROLS_MIN_PADDING_B: f32 = 70.0;

/// 字幕的设置（开视频 / 改设置时读一次）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SubtitlePrefs {
    pub font_scale: f32,
    pub font_scale_fullscreen: f32,
    /// `FontWeight.values` 的下标，0–8。
    pub font_weight_index: u8,
    /// 黑底的不透明度；0 = 不画底、改为描边。
    pub bg_opacity: f32,
    pub stroke_width: f32,
    pub padding_h: f32,
    pub padding_b: f32,
}

impl SubtitlePrefs {
    /// 从设置读（键名是基线的存储键，含 `subtitleBgOpaticy` 这个错拼）。
    #[must_use]
    pub fn from_settings(s: &Settings) -> Self {
        Self {
            font_scale: s.double("subtitleFontScale") as f32,
            font_scale_fullscreen: s.double("subtitleFontScaleFS") as f32,
            font_weight_index: s.int("subtitleFontWeight").clamp(0, 8) as u8,
            bg_opacity: s.double("subtitleBgOpaticy") as f32,
            stroke_width: s.double("subtitleStrokeWidth") as f32,
            padding_h: s.int("subtitlePaddingH") as f32,
            padding_b: s.int("subtitlePaddingB") as f32,
        }
    }

    /// 这一刻的外观：全屏与否决定字号倍率，控件显示与否决定底边距。
    #[must_use]
    pub fn resolve(&self, fullscreen: bool, controls_visible: bool) -> SubtitleStyle {
        let scale = if fullscreen {
            self.font_scale_fullscreen
        } else {
            self.font_scale
        };
        let font_size = finite_positive(BASE_FONT_SIZE * scale).unwrap_or(BASE_FONT_SIZE);
        // 基线：不透明度为 0 时才描边（`strokeStyle` 只在没底色时给）。
        let bg = self.bg_opacity.clamp(0.0, 1.0);
        let (background_alpha, stroke_width) = if bg > 0.0 {
            (Some(bg), None)
        } else {
            (None, finite_positive(self.stroke_width))
        };
        let padding_b = non_negative(self.padding_b);
        SubtitleStyle {
            font_size,
            // `FontWeight.values[i]` 是 w100 … w900。
            font_weight: (u16::from(self.font_weight_index.min(8)) + 1) * 100,
            background_alpha,
            stroke_width,
            padding_h: non_negative(self.padding_h),
            padding_b: if controls_visible {
                padding_b.max(CONTROLS_MIN_PADDING_B)
            } else {
                padding_b
            },
        }
    }
}

/// 画一句字幕要的外观（逻辑像素）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SubtitleStyle {
    pub font_size: f32,
    /// CSS 字重（100–900）。
    pub font_weight: u16,
    /// 有底色时：每行文字后面一块黑底的不透明度（基线 `TextStyle.backgroundColor`）。
    pub background_alpha: Option<f32>,
    /// 没底色时：黑色描边的线宽。基线是 Flutter 的 `PaintingStyle.stroke`，
    /// 描边**居中**压在轮廓上、画在填充下面，所以露在字外面的只有一半。
    pub stroke_width: Option<f32>,
    pub padding_h: f32,
    pub padding_b: f32,
}

impl SubtitleStyle {
    /// 行高（逻辑像素）。
    #[must_use]
    pub fn line_height(&self) -> f32 {
        self.font_size * LINE_HEIGHT
    }

    /// 自动换行的宽度：播放区宽减去左右边距；太窄时至少给一个字号宽，
    /// 免得每个字一行或排不出来。
    #[must_use]
    pub fn wrap_width(&self, view_width: f32) -> f32 {
        (view_width - 2.0 * self.padding_h).max(self.font_size)
    }

    /// 排好的字幕块（`block`：宽、高，逻辑像素）在播放区（`view`：宽、高）里
    /// 的左上角：在左右边距之间水平居中，底边贴着底边距（`SubtitleView` 的
    /// `Align(bottomCenter)` 套 `Padding`）。块比可用区域还高时顶边不越过
    /// 播放区顶部。
    #[must_use]
    pub fn place(&self, view: (f32, f32), block: (f32, f32)) -> (f32, f32) {
        let inner_left = self.padding_h;
        let inner_width = (view.0 - 2.0 * self.padding_h).max(0.0);
        let x = inner_left + (inner_width - block.0) / 2.0;
        let y = (view.1 - self.padding_b - block.1).max(0.0);
        (x, y)
    }
}

fn finite_positive(v: f32) -> Option<f32> {
    (v.is_finite() && v > 0.0).then_some(v)
}

fn non_negative(v: f32) -> f32 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

#[cfg(test)]
#[allow(clippy::float_cmp)]
mod tests {
    use super::*;
    use bili_domain::settings::HostPlatform;

    fn settings() -> Settings {
        Settings::new(HostPlatform {
            mobile: true,
            ios: false,
            android: true,
            tablet: false,
            debug: false,
        })
    }

    #[test]
    fn defaults_follow_the_baseline() {
        let prefs = SubtitlePrefs::from_settings(&settings());
        let s = prefs.resolve(false, false);
        assert_eq!(s.font_size, 16.0);
        assert_eq!(s.font_weight, 600, "默认下标 5 = w600");
        // 默认底色 0.67：画底，不描边。
        assert_eq!(s.background_alpha, Some(0.67));
        assert_eq!(s.stroke_width, None);
        assert_eq!((s.padding_h, s.padding_b), (24.0, 24.0));
        assert_eq!(s.line_height(), 24.0);
        // 全屏用另一档倍率（默认 1.5）。
        assert_eq!(prefs.resolve(true, false).font_size, 24.0);
    }

    #[test]
    fn zero_background_switches_to_stroke() {
        let mut s = settings();
        assert!(s.set("subtitleBgOpaticy", 0.0).is_ok());
        assert!(s.set("subtitleStrokeWidth", 3.0).is_ok());
        let style = SubtitlePrefs::from_settings(&s).resolve(false, false);
        assert_eq!(style.background_alpha, None);
        assert_eq!(style.stroke_width, Some(3.0));
        // 描边宽 0：什么都不画（只剩白字）。
        let mut s = settings();
        assert!(s.set("subtitleBgOpaticy", 0.0).is_ok());
        assert!(s.set("subtitleStrokeWidth", 0.0).is_ok());
        let style = SubtitlePrefs::from_settings(&s).resolve(false, false);
        assert_eq!((style.background_alpha, style.stroke_width), (None, None));
    }

    #[test]
    fn weight_index_maps_to_css_weight() {
        let mut p = SubtitlePrefs::from_settings(&settings());
        p.font_weight_index = 0;
        assert_eq!(p.resolve(false, false).font_weight, 100);
        p.font_weight_index = 8;
        assert_eq!(p.resolve(false, false).font_weight, 900);
        p.font_weight_index = 200;
        assert_eq!(p.resolve(false, false).font_weight, 900, "越界夹到 w900");
    }

    #[test]
    fn controls_raise_the_bottom_padding_to_at_least_seventy() {
        let mut p = SubtitlePrefs::from_settings(&settings());
        assert_eq!(p.resolve(false, true).padding_b, 70.0);
        assert_eq!(p.resolve(false, false).padding_b, 24.0);
        p.padding_b = 120.0;
        assert_eq!(p.resolve(false, true).padding_b, 120.0, "本来就够高时不动");
    }

    #[test]
    fn bad_values_fall_back() {
        let p = SubtitlePrefs {
            font_scale: f32::NAN,
            font_scale_fullscreen: -1.0,
            font_weight_index: 3,
            bg_opacity: 5.0,
            stroke_width: 2.0,
            padding_h: -10.0,
            padding_b: f32::INFINITY,
        };
        let s = p.resolve(false, false);
        assert_eq!(s.font_size, 16.0);
        assert_eq!(p.resolve(true, false).font_size, 16.0);
        assert_eq!(s.background_alpha, Some(1.0), "不透明度夹到 1");
        assert_eq!((s.padding_h, s.padding_b), (0.0, 0.0));
    }

    #[test]
    fn wraps_inside_the_side_padding() {
        let s = SubtitlePrefs::from_settings(&settings()).resolve(false, false);
        assert_eq!(s.wrap_width(400.0), 352.0);
        // 播放区比两边边距还窄：至少一个字宽。
        assert_eq!(s.wrap_width(30.0), 16.0);
    }

    #[test]
    fn block_sits_bottom_center() {
        let s = SubtitlePrefs::from_settings(&settings()).resolve(false, false);
        // 可用宽 352，块宽 100：左边 24 + 126。
        assert_eq!(s.place((400.0, 225.0), (100.0, 24.0)), (150.0, 177.0));
        // 控件显示：底边距 70。
        let up = SubtitlePrefs::from_settings(&settings()).resolve(false, true);
        assert_eq!(up.place((400.0, 225.0), (100.0, 24.0)), (150.0, 131.0));
        // 块比播放区还高：顶边贴顶。
        assert_eq!(s.place((400.0, 50.0), (100.0, 72.0)).1, 0.0);
    }
}
