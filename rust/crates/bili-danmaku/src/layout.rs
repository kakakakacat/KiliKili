//! 轨道排布：一条弹幕放到哪一轨、从哪开始、怎么动、何时消失（issue #380）。
//!
//! ## 这个模块为什么存在
//!
//! Flutter 宿主的轨道排布在第三方包 `canvas_danmaku`（`DanmakuScreen` 的
//! `_handleNormalDanmaku` / `_scrollCanAddToTrack` / `_calcTracks`）里，
//! 是 Dart。Slint 宿主没有它，而「放哪一轨、挤不下丢不丢」是**策略**
//! （RFC-0001 §2.3），按 AGENTS.md §2 归 Rust。宿主只剩两件事：量（这里
//! 先估，见 [`estimate_width`]）和画（按 [`Placed`] 给的起点与速度做匀速
//! 运动）。
//!
//! 规则逐条对着 canvas_danmaku 0.2.6 写，与它不同的地方都写在对应函数上。
//!
//! ## 时钟
//!
//! 基线用墙钟（`Ticker`），暂停时停表，倍速时把时长除以倍速。这里改用
//! **视频进度**做时钟：暂停时进度不走、倍速时进度走得快，两件事自然成立，
//! 不用另外维护一个会和视频漂开的表。二者对用户的表现相同——基线的
//! 「时长 ÷ 倍速」按墙钟算，正好等于按视频进度算的原时长。

/// 弹幕类型。由 `DanmakuElem::mode` 决定，见 [`kind_of`]。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DanmakuKind {
    Scroll,
    Top,
    Bottom,
    /// 高级弹幕（mode 7，内容是 JSON 动画脚本）。本模块不排它。
    Special,
}

/// mode → 类型。与基线 `DmUtils.getPosition` 相同：4 底部、5 顶部、7 高级，
/// 其余（1/2/3 滚动、6 逆向、8 代码、9 BAS）一律当滚动。
#[must_use]
pub const fn kind_of(mode: i32) -> DanmakuKind {
    match mode {
        4 => DanmakuKind::Bottom,
        5 => DanmakuKind::Top,
        7 => DanmakuKind::Special,
        _ => DanmakuKind::Scroll,
    }
}

/// 排布参数。对应基线 `DanmakuOptions.get` 交给 `DanmakuOption` 的那些。
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutOptions {
    /// 逻辑像素。基线 = 15 × 字号缩放（全屏与非全屏各一档）。
    pub font_size: f32,
    /// 行高倍数，轨道高 = 字号 × 行高。
    pub line_height: f32,
    /// 显示区域占播放区高度的比例，0..=1。
    pub area: f32,
    /// 滚动弹幕从右边进到左边出的时长（视频毫秒）。
    pub duration_ms: f32,
    /// 顶部 / 底部弹幕停留时长（视频毫秒）。
    pub static_duration_ms: f32,
    /// 描边宽度，算进弹幕宽高。
    pub stroke_width: f32,
    pub hide_scroll: bool,
    pub hide_top: bool,
    pub hide_bottom: bool,
    pub hide_special: bool,
    /// 匀速：所有滚动弹幕速度相同（屏宽 / 时长），否则时长相同（长的跑得快）。
    pub fixed_velocity: bool,
    /// 海量模式：滚动弹幕挤不下时随机塞一轨（允许重叠）。
    pub massive: bool,
    /// 顶部 / 底部挤不下时改成滚动。
    pub static_to_scroll: bool,
    /// 区域为 100% 时少一轨，给字幕留位置。
    pub safe_area: bool,
    /// 屏蔽等级阈值：`weight` 低于它的不显示。
    pub weight_threshold: i32,
    /// 屏蔽彩色：一律画成白色。
    pub block_colorful: bool,
}

impl LayoutOptions {
    /// 基线的默认设置（`Pref.danmaku*` 的 defaultValue）。
    ///
    /// 字号缩放、字重按平台分两档（描边默认关，#757），`mobile` 选档；`fullscreen` 选
    /// 全屏那一档字号（基线 `notFullscreen` 的反面）。
    #[must_use]
    pub fn baseline(mobile: bool, fullscreen: bool) -> Self {
        let scale = match (mobile, fullscreen) {
            (true, false) => 1.0,
            (true, true) => 1.2,
            (false, false) => 1.4,
            (false, true) => 1.7,
        };
        Self {
            font_size: 15.0 * scale,
            line_height: 1.6,
            area: 0.5,
            duration_ms: 7_000.0,
            static_duration_ms: 4_000.0,
            // 不描边（#757 验收：黑色描边看着脏）。字段留着，以后做成弹幕设置项。
            stroke_width: 0.0,
            hide_scroll: false,
            hide_top: false,
            hide_bottom: false,
            hide_special: false,
            fixed_velocity: false,
            massive: false,
            static_to_scroll: false,
            safe_area: true,
            weight_threshold: 0,
            block_colorful: false,
        }
    }

    /// 叠上弹幕设置页（#620）管的两项：行高（`danmakuLineHeight`）与「屏蔽
    /// 彩色」（`danmakuBlockType` 含 6，基线 `DanmakuOptions.blockColorful`）。
    /// 其余项（字号、区域、时长……）在播放器的弹幕面板里改，那块还没迁，
    /// 这里刻意不碰，免得半套设置生效。
    #[must_use]
    #[allow(clippy::cast_possible_truncation)] // 行高是 1.0 起的小数
    pub fn with_settings(mut self, s: &bili_domain::settings::Settings) -> Self {
        self.line_height = s.double("danmakuLineHeight") as f32;
        self.block_colorful = block_colorful(s);
        self
    }

    /// 基线字重档位（`FontWeight.values` 的下标，0 = w100）。
    #[must_use]
    pub const fn baseline_font_weight(mobile: bool) -> i32 {
        if mobile { 5 } else { 6 }
    }

    /// 一条轨道的高度（逻辑像素）。基线用 `TextPainter('弹幕')` 量，
    /// 结果就是字号 × 行高。
    #[must_use]
    pub fn track_height(&self) -> f32 {
        self.font_size * self.line_height
    }

    /// 屏蔽等级过滤。基线在渲染侧做（`e.weight < danmakuWeight` 跳过），
    /// 不在引擎里：阈值改了不用重新分桶。
    #[must_use]
    pub const fn admits_weight(&self, weight: i32) -> bool {
        weight >= self.weight_threshold
    }

    /// 画出来的颜色（`0xRRGGBB`）。屏蔽彩色时一律白色（基线同）。
    #[must_use]
    pub const fn display_color(&self, color: u32) -> u32 {
        if self.block_colorful {
            0x00FF_FFFF
        } else {
            color & 0x00FF_FFFF
        }
    }

    /// 这一类弹幕是否被「屏蔽类型」挡掉。
    #[must_use]
    pub const fn hides(&self, kind: DanmakuKind) -> bool {
        match kind {
            DanmakuKind::Scroll => self.hide_scroll,
            DanmakuKind::Top => self.hide_top,
            DanmakuKind::Bottom => self.hide_bottom,
            DanmakuKind::Special => self.hide_special,
        }
    }
}

/// 估一条弹幕的宽度（逻辑像素），含合并角标与描边。
///
/// **这是估算，不是测量。** 基线用 `Paragraph.maxIntrinsicWidth` 精确量；
/// Slint 不给宿主在排版前量字的接口，而轨道判定必须在创建元素之前做完。
/// 估法：全角（CJK、全角标点、表情等）记 1em，ASCII 记 0.55em（无衬线
/// 字体数字与字母的平均宽度），其余记 0.6em。偏差只影响「同一轨的下一条
/// 什么时候能进来」：估宽了，轨道略空；估窄了，同轨两条可能挨得略近。
/// 两者都不会让弹幕丢失或错位。
#[must_use]
pub fn estimate_width(text: &str, count: i32, font_size: f32, stroke_width: f32) -> f32 {
    let mut width = em_width(text) * font_size;
    if count > 1 {
        // 基线在正文前画 `(n)`，字号 0.6 倍。
        width += em_width(&format!("({count})")) * font_size * 0.6;
    }
    width + stroke_width
}

fn em_width(text: &str) -> f32 {
    text.chars()
        .map(|c| {
            if c.is_ascii() {
                if c.is_ascii_control() { 0.0 } else { 0.55 }
            } else if is_wide(c) {
                1.0
            } else {
                0.6
            }
        })
        .sum()
}

/// 东亚宽字符（近似 `EastAsianWidth` 的 W/F）与表情。
const fn is_wide(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x115F
        | 0x2E80..=0x303E
        | 0x3041..=0x33FF
        | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF
        | 0xA000..=0xA4CF
        | 0xAC00..=0xD7A3
        | 0xF900..=0xFAFF
        | 0xFE30..=0xFE4F
        | 0xFF00..=0xFF60
        | 0xFFE0..=0xFFE6
        | 0x1F300..=0x1FAFF
        | 0x20000..=0x3FFFD)
}

/// 一条弹幕的放置结果。宿主照此画，不再做判断。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub track: usize,
    /// 顶边，相对播放区（逻辑像素）。
    pub y: f32,
    /// 出现时刻的左边位置。滚动弹幕 = 播放区宽；静态弹幕 = 居中位置。
    pub x: f32,
    /// 向左的速度（像素 / 视频毫秒）。静态弹幕为 0。
    pub speed: f32,
    /// 出现时刻（视频毫秒）。
    pub start_ms: i64,
    /// 应当移除的时刻（视频毫秒）。
    pub end_ms: i64,
    /// 是否按滚动处理（顶部 / 底部改滚动时也是 true）。
    pub scroll: bool,
}

#[derive(Debug, Clone, Copy)]
struct ScrollTail {
    start_ms: i64,
    width: f32,
    speed: f32,
}

/// 一个播放区的轨道状态。
///
/// 只记每轨**最后一条**滚动弹幕与每轨的静态占用：基线判断能否进轨时也
/// 只看 `lastOrNull`，前面的弹幕早已离开入口，不再影响新弹幕。
#[derive(Debug, Clone)]
pub struct Layout {
    options: LayoutOptions,
    view_width: f32,
    view_height: f32,
    scroll: Vec<Option<ScrollTail>>,
    /// 每轨静态弹幕的结束时刻。
    statics: Vec<Option<i64>>,
    /// 海量模式的随机轨。xorshift，种子固定，测试可复现。
    rng: u64,
}

impl Layout {
    #[must_use]
    pub fn new(options: LayoutOptions) -> Self {
        Self {
            options,
            view_width: 0.0,
            view_height: 0.0,
            scroll: Vec::new(),
            statics: Vec::new(),
            rng: 0x9E37_79B9_7F4A_7C15,
        }
    }

    #[must_use]
    pub const fn options(&self) -> &LayoutOptions {
        &self.options
    }

    #[must_use]
    pub fn track_count(&self) -> usize {
        self.scroll.len()
    }

    /// 换参数（例如进出全屏换字号）。轨道数随之重算，已在屏上的保留。
    pub fn set_options(&mut self, options: LayoutOptions) {
        self.options = options;
        self.recalc_tracks();
    }

    /// 播放区尺寸（逻辑像素）。基线 `_init`：宽变了只影响之后的弹幕，
    /// 高变了重算轨道数，多出来的轨直接丢。
    pub fn set_view(&mut self, width: f32, height: f32) {
        self.view_width = width.max(0.0);
        if (self.view_height - height).abs() > f32::EPSILON {
            self.view_height = height.max(0.0);
            self.recalc_tracks();
        }
    }

    /// 清屏（seek、切 P）。
    pub fn clear(&mut self) {
        self.scroll.iter_mut().for_each(|t| *t = None);
        self.statics.iter_mut().for_each(|t| *t = None);
    }

    /// 基线 `_calcTracks`。
    fn recalc_tracks(&mut self) {
        let track_height = self.options.track_height();
        let mut count = if track_height > 0.0 {
            // 截断取整即基线的 `~/`；高度为负或 NaN 时得 0。
            (self.view_height * self.options.area / track_height).max(0.0) as usize
        } else {
            0
        };
        if self.options.safe_area && (self.options.area - 1.0).abs() < f32::EPSILON {
            count = count.saturating_sub(1);
        }
        self.scroll.resize(count, None);
        self.statics.resize(count, None);
    }

    fn scroll_speed(&self, width: f32) -> f32 {
        let duration = self.options.duration_ms.max(1.0);
        if self.options.fixed_velocity {
            self.view_width / duration
        } else {
            (self.view_width + width) / duration
        }
    }

    /// 基线 `_scrollCanAddToTrack`。
    fn scroll_fits(&self, track: usize, now_ms: i64, width: f32) -> bool {
        let Some(tail) = self.scroll.get(track).copied().flatten() else {
            return true;
        };
        let w = self.view_width;
        let x = w - (now_ms - tail.start_ms) as f32 * tail.speed;
        let right = x + tail.width;
        // 先保证进屏时不重叠：上一条的尾巴还没完全进屏就不行。
        if w < right {
            return false;
        }
        // 再保证新弹幕（更长 = 更快）在上一条离屏前追不上它。
        if !self.options.fixed_velocity && tail.width < width && right * width > w * (w - x) {
            return false;
        }
        true
    }

    fn static_fits(&self, track: usize, now_ms: i64) -> bool {
        self.statics
            .get(track)
            .copied()
            .flatten()
            .is_none_or(|end| end <= now_ms)
    }

    fn put_scroll(&mut self, track: usize, now_ms: i64, width: f32) -> Placed {
        let speed = self.scroll_speed(width);
        if let Some(slot) = self.scroll.get_mut(track) {
            *slot = Some(ScrollTail {
                start_ms: now_ms,
                width,
                speed,
            });
        }
        // 走完「屏宽 + 自身宽」的时刻。匀速时比 `duration` 长。
        let travel = if speed > 0.0 {
            ((self.view_width + width) / speed).ceil() as i64
        } else {
            0
        };
        Placed {
            track,
            y: track as f32 * self.options.track_height(),
            x: self.view_width,
            speed,
            start_ms: now_ms,
            end_ms: now_ms + travel,
            scroll: true,
        }
    }

    fn put_static(&mut self, track: usize, now_ms: i64, width: f32) -> Placed {
        let end_ms = now_ms + self.options.static_duration_ms as i64;
        if let Some(slot) = self.statics.get_mut(track) {
            *slot = Some(end_ms);
        }
        Placed {
            track,
            y: track as f32 * self.options.track_height(),
            x: (self.view_width - width) / 2.0,
            speed: 0.0,
            start_ms: now_ms,
            end_ms,
            scroll: false,
        }
    }

    fn random_track(&mut self) -> usize {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng = x;
        (x % self.scroll.len().max(1) as u64) as usize
    }

    /// 给一条弹幕找位置。`None` = 丢弃（被屏蔽、挤不下或播放区还没尺寸）。
    ///
    /// 对应基线 `_addDanmaku` + `_handleNormalDanmaku`。`self_send` 的弹幕
    /// 挤不下时硬塞第 0 轨（基线同：自己发的必须看得见）。
    pub fn place(
        &mut self,
        now_ms: i64,
        kind: DanmakuKind,
        width: f32,
        self_send: bool,
    ) -> Option<Placed> {
        if self.scroll.is_empty() || self.view_width <= 0.0 || self.options.hides(kind) {
            return None;
        }
        let tracks = self.scroll.len();
        match kind {
            DanmakuKind::Special => None,
            DanmakuKind::Scroll => {
                if let Some(track) = (0..tracks).find(|&i| self.scroll_fits(i, now_ms, width)) {
                    return Some(self.put_scroll(track, now_ms, width));
                }
                if self_send {
                    return Some(self.put_scroll(0, now_ms, width));
                }
                if self.options.massive {
                    let track = self.random_track();
                    return Some(self.put_scroll(track, now_ms, width));
                }
                None
            }
            DanmakuKind::Top | DanmakuKind::Bottom => {
                // 基线：开了「静态转滚动」时，比屏还宽的静态弹幕直接改滚动。
                let too_wide = self.options.static_to_scroll && width > self.view_width;
                if !too_wide {
                    let order = |i: usize| {
                        if kind == DanmakuKind::Bottom {
                            tracks - 1 - i
                        } else {
                            i
                        }
                    };
                    if let Some(track) = (0..tracks)
                        .map(order)
                        .find(|&i| self.static_fits(i, now_ms))
                    {
                        return Some(self.put_static(track, now_ms, width));
                    }
                    if self_send {
                        // 基线这里塞的是滚动轨 0，静态的自己发弹幕挤不下时也飘过去。
                        return Some(self.put_scroll(0, now_ms, width));
                    }
                }
                if self.options.static_to_scroll && !self.options.hide_scroll {
                    return self.place(now_ms, DanmakuKind::Scroll, width, self_send);
                }
                None
            }
        }
    }
}

/// 「屏蔽彩色」开没开（基线 `blockTypes.contains(6)`）。直播间的弹幕
/// （`bili_core::live_message::DanmakuEntryOptions::block_colorful`）也看它。
#[must_use]
pub fn block_colorful(s: &bili_domain::settings::Settings) -> bool {
    s.int_list("danmakuBlockType")
        .is_some_and(|types| types.contains(&6))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::float_cmp)]
    fn settings_override_line_height_and_colorful() {
        use bili_domain::settings::{HostPlatform, SettingValue, Settings};
        let mut s = Settings::new(HostPlatform::current());
        let o = LayoutOptions::baseline(false, false).with_settings(&s);
        assert_eq!(o, LayoutOptions::baseline(false, false));
        assert!(s.set("danmakuLineHeight", 2.0).is_ok());
        assert!(
            s.set("danmakuBlockType", SettingValue::IntList(vec![2, 6]))
                .is_ok()
        );
        let o = LayoutOptions::baseline(false, false).with_settings(&s);
        assert_eq!(o.line_height, 2.0);
        assert!(o.block_colorful);
        assert!(block_colorful(&s));
    }

    fn options() -> LayoutOptions {
        LayoutOptions {
            font_size: 10.0,
            line_height: 2.0,
            area: 1.0,
            safe_area: false,
            duration_ms: 1_000.0,
            static_duration_ms: 500.0,
            stroke_width: 0.0,
            ..LayoutOptions::baseline(false, false)
        }
    }

    /// 宽 100、高 60 → 轨高 20 → 3 轨。
    fn layout(options: LayoutOptions) -> Layout {
        let mut l = Layout::new(options);
        l.set_view(100.0, 60.0);
        l
    }

    #[test]
    fn mode_maps_like_the_baseline() {
        assert_eq!(kind_of(1), DanmakuKind::Scroll);
        assert_eq!(kind_of(4), DanmakuKind::Bottom);
        assert_eq!(kind_of(5), DanmakuKind::Top);
        assert_eq!(kind_of(7), DanmakuKind::Special);
        assert_eq!(kind_of(9), DanmakuKind::Scroll);
    }

    #[test]
    fn track_count_follows_area_and_safe_area() {
        assert_eq!(layout(options()).track_count(), 3);
        let half = LayoutOptions {
            area: 0.5,
            ..options()
        };
        assert_eq!(layout(half).track_count(), 1);
        let safe = LayoutOptions {
            safe_area: true,
            ..options()
        };
        assert_eq!(layout(safe).track_count(), 2, "全屏区域时给字幕留一轨");
    }

    #[test]
    fn no_size_no_placement() {
        let mut l = Layout::new(options());
        assert!(l.place(0, DanmakuKind::Scroll, 10.0, false).is_none());
    }

    #[test]
    fn scroll_waits_until_the_tail_has_entered() {
        let mut l = layout(options());
        let a = l.place(0, DanmakuKind::Scroll, 50.0, false).expect("空轨");
        assert_eq!((a.track, a.x, a.y), (0, 100.0, 0.0));
        // 速度 (100+50)/1000 = 0.15px/ms；300ms 后尾巴在 100-45+50=105 > 100，还没进完。
        let b = l
            .place(300, DanmakuKind::Scroll, 50.0, false)
            .expect("换轨");
        assert_eq!(b.track, 1);
        // 400ms 后尾巴在 90，同宽不会追上，可进 0 轨。
        let c = l
            .place(400, DanmakuKind::Scroll, 50.0, false)
            .expect("回 0 轨");
        assert_eq!(c.track, 0);
    }

    #[test]
    fn a_longer_one_must_not_catch_up() {
        let mut l = layout(options());
        l.place(0, DanmakuKind::Scroll, 10.0, false);
        // 短的速度 0.11；200ms 后 x=78、尾 88，已进屏。但新的宽 80 速度 0.18，
        // 88×80 = 7040 > 100×22 = 2200，离屏前会追上，不能进 0 轨。
        let p = l
            .place(200, DanmakuKind::Scroll, 80.0, false)
            .expect("换轨");
        assert_eq!(p.track, 1);
        // 匀速时速度相同，追不上，可以进 0 轨。
        let mut fixed = layout(LayoutOptions {
            fixed_velocity: true,
            ..options()
        });
        fixed.place(0, DanmakuKind::Scroll, 10.0, false);
        let p = fixed
            .place(200, DanmakuKind::Scroll, 80.0, false)
            .expect("同轨");
        assert_eq!(p.track, 0);
    }

    #[test]
    fn full_screen_drops_unless_self_or_massive() {
        let mut l = layout(options());
        for _ in 0..3 {
            l.place(0, DanmakuKind::Scroll, 50.0, false)
                .expect("有空轨");
        }
        assert!(l.place(0, DanmakuKind::Scroll, 50.0, false).is_none());
        let mine = l.place(0, DanmakuKind::Scroll, 50.0, true).expect("自己的");
        assert_eq!(mine.track, 0);

        let mut m = layout(LayoutOptions {
            massive: true,
            ..options()
        });
        for _ in 0..10 {
            assert!(m.place(0, DanmakuKind::Scroll, 50.0, false).is_some());
        }
    }

    #[test]
    fn scroll_timing() {
        let mut l = layout(options());
        let p = l
            .place(1_000, DanmakuKind::Scroll, 50.0, false)
            .expect("空轨");
        assert!((p.speed - 0.15).abs() < 1e-6);
        assert_eq!(p.end_ms, 2_000, "时长固定：走完屏宽 + 自身宽恰好 duration");
        let mut fixed = layout(LayoutOptions {
            fixed_velocity: true,
            ..options()
        });
        let p = fixed
            .place(0, DanmakuKind::Scroll, 50.0, false)
            .expect("空轨");
        assert!((p.speed - 0.1).abs() < 1e-6);
        assert_eq!(p.end_ms, 1_500);
    }

    #[test]
    fn top_fills_from_top_and_bottom_from_bottom() {
        let mut l = layout(options());
        let t = l.place(0, DanmakuKind::Top, 40.0, false).expect("顶");
        assert_eq!((t.track, t.x, t.speed), (0, 30.0, 0.0));
        assert_eq!(t.end_ms, 500);
        let b = l.place(0, DanmakuKind::Bottom, 40.0, false).expect("底");
        assert_eq!(b.track, 2);
        let t2 = l.place(0, DanmakuKind::Top, 40.0, false).expect("顶二");
        assert_eq!(t2.track, 1);
        assert!(
            l.place(0, DanmakuKind::Top, 40.0, false).is_none(),
            "三轨都占了"
        );
        // 到点后腾出来。
        assert_eq!(
            l.place(500, DanmakuKind::Top, 40.0, false)
                .expect("腾出")
                .track,
            0
        );
    }

    #[test]
    fn static_to_scroll() {
        let mut l = layout(LayoutOptions {
            static_to_scroll: true,
            ..options()
        });
        let wide = l.place(0, DanmakuKind::Top, 150.0, false).expect("改滚动");
        assert!(wide.scroll);
        for _ in 0..3 {
            l.place(0, DanmakuKind::Top, 10.0, false);
        }
        let spill = l
            .place(0, DanmakuKind::Top, 10.0, false)
            .expect("挤不下改滚动");
        assert!(spill.scroll);
    }

    #[test]
    fn hidden_kinds_and_special_are_dropped() {
        let mut l = layout(LayoutOptions {
            hide_top: true,
            ..options()
        });
        assert!(l.place(0, DanmakuKind::Top, 10.0, false).is_none());
        assert!(l.place(0, DanmakuKind::Special, 10.0, false).is_none());
        assert!(l.place(0, DanmakuKind::Bottom, 10.0, false).is_some());
    }

    #[test]
    fn clear_frees_every_track() {
        let mut l = layout(options());
        for _ in 0..3 {
            l.place(0, DanmakuKind::Scroll, 50.0, false);
        }
        l.clear();
        assert_eq!(
            l.place(0, DanmakuKind::Scroll, 50.0, false)
                .expect("清屏后")
                .track,
            0
        );
    }

    #[test]
    fn shrinking_drops_extra_tracks() {
        let mut l = layout(options());
        l.set_view(100.0, 20.0);
        assert_eq!(l.track_count(), 1);
    }

    #[test]
    fn weight_and_colour() {
        let o = LayoutOptions {
            weight_threshold: 3,
            ..options()
        };
        assert!(!o.admits_weight(2));
        assert!(o.admits_weight(3));
        assert_eq!(o.display_color(0xFF12_3456), 0x12_3456);
        let white = LayoutOptions {
            block_colorful: true,
            ..options()
        };
        assert_eq!(white.display_color(0x12_3456), 0xFF_FFFF);
    }

    #[test]
    fn width_estimate() {
        assert!((estimate_width("弹幕", 0, 10.0, 0.0) - 20.0).abs() < 1e-4);
        assert!((estimate_width("ab", 0, 10.0, 0.0) - 11.0).abs() < 1e-4);
        // `(3)` 三个 ASCII × 0.55 × 6px = 9.9，加描边 2。
        assert!((estimate_width("弹", 3, 10.0, 2.0) - (10.0 + 9.9 + 2.0)).abs() < 1e-4);
        assert!((estimate_width("😀", 0, 10.0, 0.0) - 10.0).abs() < 1e-4);
    }
}
