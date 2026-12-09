//! 视频发弹幕的规则（#766）。
//!
//! 对应基线 `v0.1.0:lib/pages/video/send_danmaku/view.dart`（`SendDanmakuPanel`）
//! 与 `v0.1.0:lib/http/danmaku.dart` 的 `shootDanmaku`：面板上能选的样式（模式、
//! 字号、颜色）、会员的渐变彩色、色板与自定义色、「带 UP 身份标识」，以及它们
//! 落到请求字段上的取值。请求本身在 `bili_api::danmaku_send`。
//!
//! 文案（「滚动」「顶部」「小」「标准」……）是宿主的事，这里只给取值与顺序。

use crate::danmaku::DanmakuColorful;

/// 正文最多多少个字符（基线 `LengthLimitingTextInputFormatter(100)`，按字符
/// 数而不是字节数）。
pub const MAX_CHARS: usize = 100;

/// 白色（基线默认色 `Colors.white`，也是渐变彩色时 `color` 字段的取值
/// `16777215`）。
pub const WHITE: u32 = 0x00FF_FFFF;

/// 固定色板（基线 `_colorList`，顺序即面板上的顺序）。
pub const PALETTE: [u32; 14] = [
    WHITE, 0xFE_0302, 0xFF_7204, 0xFF_AA02, 0xFF_D302, 0xFF_FF00, 0xA0_EE00, 0x00_CD00, 0x01_9899,
    0x42_66BE, 0x89_D5FF, 0xCC_0273, 0x22_2222, 0x9B_9B9B,
];

/// 「带 UP 身份标识」时 `checkbox_type` 的取值（基线注释：0 普通、4 带标识）。
pub const CHECKBOX_UP_BADGE: i64 = 4;

/// 弹幕模式（基线 `_buildPositionItem` 的三档）。高级 / 代码 / BAS 弹幕不在
/// 这里（#289）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DanmakuMode {
    #[default]
    Scroll,
    Top,
    Bottom,
}

impl DanmakuMode {
    /// 面板上的顺序：滚动、顶部、底部。
    pub const ALL: [Self; 3] = [Self::Scroll, Self::Top, Self::Bottom];

    /// 请求里的 `mode`：1 滚动、5 顶部、4 底部（与弹幕分段里的 `mode` 同一套）。
    #[must_use]
    pub const fn code(self) -> i32 {
        match self {
            Self::Scroll => 1,
            Self::Top => 5,
            Self::Bottom => 4,
        }
    }

    /// 由 `mode` 还原；不认识的取值按滚动（基线 `switch` 的 `_` 分支）。
    #[must_use]
    pub const fn from_code(code: i32) -> Self {
        match code {
            5 => Self::Top,
            4 => Self::Bottom,
            _ => Self::Scroll,
        }
    }
}

/// 字号（基线 `_buildFontSizeItem` 的两档）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FontSize {
    Small,
    #[default]
    Standard,
}

impl FontSize {
    /// 面板上的顺序：小、标准。
    pub const ALL: [Self; 2] = [Self::Small, Self::Standard];

    /// 请求里的 `fontsize`。
    #[must_use]
    pub const fn value(self) -> i32 {
        match self {
            Self::Small => 18,
            Self::Standard => 25,
        }
    }
}

/// 弹幕颜色：普通 RGB，或会员的渐变彩色（基线用 `Colors.transparent` 占位）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendColor {
    /// `0xRRGGBB`，高位忽略。
    Rgb(u32),
    Colorful,
}

impl Default for SendColor {
    fn default() -> Self {
        Self::Rgb(WHITE)
    }
}

impl SendColor {
    /// 请求里的 `color`：渐变彩色时固定白色（基线 `colorful ? 16777215 : color`），
    /// 其余去掉 alpha（基线 `toARGB32() & 0xFFFFFF`）。
    #[must_use]
    pub const fn wire_color(self) -> u32 {
        match self {
            Self::Rgb(rgb) => rgb & WHITE,
            Self::Colorful => WHITE,
        }
    }

    /// 请求里的 `colorful`：只有渐变彩色时出现，取 60001。
    #[must_use]
    pub fn wire_colorful(self) -> Option<i32> {
        matches!(self, Self::Colorful).then(|| i32::from(DanmakuColorful::VipGradualColor))
    }

    /// 发送成功后上屏用的颜色（基线 `isColorful ? Colors.white : color`）。
    #[must_use]
    pub const fn display_rgb(self) -> u32 {
        self.wire_color()
    }
}

/// 一次观看里记住的样式（基线 `VideoDetailController.dmConfig`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SendStyle {
    pub mode: DanmakuMode,
    pub font_size: FontSize,
    pub color: SendColor,
}

/// 面板上的颜色格（基线 `_buildColorPanel`）：固定色板，会员再加一格渐变彩色；
/// 当前色不在其中时（取色器挑的）补在末尾。取色器按钮不在这里，由宿主画在
/// 最后。
#[must_use]
pub fn swatches(current: SendColor, vip: bool) -> Vec<SendColor> {
    let mut list: Vec<SendColor> = PALETTE.iter().map(|&c| SendColor::Rgb(c)).collect();
    if vip {
        list.push(SendColor::Colorful);
    }
    let current = normalize(current);
    if !list.contains(&current) {
        list.push(current);
    }
    list
}

/// 比较前去掉 alpha，免得取色器给的 `0xFFxxxxxx` 与色板里的同色对不上。
const fn normalize(c: SendColor) -> SendColor {
    match c {
        SendColor::Rgb(rgb) => SendColor::Rgb(rgb & WHITE),
        SendColor::Colorful => SendColor::Colorful,
    }
}

/// 主账号是不是大会员（基线 `Accounts.isMainVip`：`userInfoCache.vipStatus == 1`）。
#[must_use]
pub fn is_vip(vip_status: Option<i64>) -> bool {
    vip_status == Some(1)
}

/// 能不能发（基线 `enablePublish`：去掉首尾空白后不为空）。
#[must_use]
pub fn can_send(text: &str) -> bool {
    !text.trim().is_empty()
}

/// 超出 [`MAX_CHARS`] 时截断后的正文；没超出为 `None`（宿主据此决定要不要
/// 回写输入框）。
#[must_use]
pub fn clamp_text(text: &str) -> Option<String> {
    let mut chars = text.char_indices();
    let (cut, _) = chars.nth(MAX_CHARS)?;
    Some(text[..cut].to_owned())
}

/// 当前登录的账号是不是这个视频的 UP 主。只有 UP 主自己才有「带 UP 身份
/// 标识」可选。
#[must_use]
pub fn is_up(self_mid: Option<i64>, owner_mid: i64) -> bool {
    owner_mid > 0 && self_mid == Some(owner_mid)
}

/// 请求里的 `checkbox_type`：UP 主勾了「带 UP 身份标识」时为 4，其余情况不带
/// 这个字段（基线从没传过它，不勾时与基线的请求面逐字段一致）。
#[must_use]
pub fn checkbox_type(is_up: bool, with_badge: bool) -> Option<i64> {
    (is_up && with_badge).then_some(CHECKBOX_UP_BADGE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_codes_match_baseline() {
        let codes: Vec<i32> = DanmakuMode::ALL.iter().map(|m| m.code()).collect();
        assert_eq!(codes, [1, 5, 4]);
        for m in DanmakuMode::ALL {
            assert_eq!(DanmakuMode::from_code(m.code()), m);
        }
        // 不认识的按滚动。
        assert_eq!(DanmakuMode::from_code(7), DanmakuMode::Scroll);
        assert_eq!(DanmakuMode::default(), DanmakuMode::Scroll);
    }

    #[test]
    fn font_sizes_match_baseline() {
        let v: Vec<i32> = FontSize::ALL.iter().map(|f| f.value()).collect();
        assert_eq!(v, [18, 25]);
        assert_eq!(FontSize::default().value(), 25);
    }

    #[test]
    fn colorful_sends_white_and_60001() {
        assert_eq!(SendColor::Colorful.wire_color(), 16_777_215);
        assert_eq!(SendColor::Colorful.wire_colorful(), Some(60001));
        assert_eq!(SendColor::Colorful.display_rgb(), WHITE);
    }

    #[test]
    fn plain_color_drops_alpha_and_has_no_colorful() {
        let c = SendColor::Rgb(0xFFFE_0302);
        assert_eq!(c.wire_color(), 0xFE_0302);
        assert_eq!(c.wire_colorful(), None);
        assert_eq!(SendColor::default().wire_color(), WHITE);
    }

    #[test]
    fn swatches_add_colorful_for_vip_only() {
        let normal = swatches(SendColor::default(), false);
        assert_eq!(normal.len(), PALETTE.len());
        assert!(!normal.contains(&SendColor::Colorful));
        let vip = swatches(SendColor::default(), true);
        assert_eq!(vip.len(), PALETTE.len() + 1);
        assert_eq!(vip.last(), Some(&SendColor::Colorful));
    }

    #[test]
    fn custom_color_is_appended_once() {
        let list = swatches(SendColor::Rgb(0x12_3456), true);
        assert_eq!(list.len(), PALETTE.len() + 2);
        assert_eq!(list.last(), Some(&SendColor::Rgb(0x12_3456)));
        // 色板里有的（含带 alpha 的写法）不补。
        assert_eq!(
            swatches(SendColor::Rgb(0xFFFE_0302), false).len(),
            PALETTE.len()
        );
        // 不再是会员时，记住的渐变彩色作为自定义格补在末尾（基线同）。
        let list = swatches(SendColor::Colorful, false);
        assert_eq!(list.last(), Some(&SendColor::Colorful));
    }

    #[test]
    fn vip_status_one_only() {
        assert!(is_vip(Some(1)));
        assert!(!is_vip(Some(0)));
        assert!(!is_vip(Some(2)));
        assert!(!is_vip(None));
    }

    #[test]
    fn can_send_ignores_whitespace() {
        assert!(!can_send(""));
        assert!(!can_send(" \n\t "));
        assert!(can_send(" a "));
    }

    #[test]
    fn clamp_counts_chars_not_bytes() {
        let ok = "弹".repeat(MAX_CHARS);
        assert_eq!(clamp_text(&ok), None);
        let long = format!("{ok}幕a");
        assert_eq!(clamp_text(&long), Some(ok));
        assert_eq!(clamp_text(""), None);
    }

    #[test]
    fn up_badge_only_for_owner_who_asks() {
        assert!(is_up(Some(42), 42));
        assert!(!is_up(Some(42), 43));
        assert!(!is_up(None, 42));
        // 详情没回来（owner 0）时不认。
        assert!(!is_up(Some(0), 0));

        assert_eq!(checkbox_type(true, true), Some(4));
        assert_eq!(checkbox_type(true, false), None);
        assert_eq!(checkbox_type(false, true), None);
        assert_eq!(checkbox_type(false, false), None);
    }
}
