//! 轨道排布：一条弹幕放到哪一轨、从哪开始、怎么动、何时消失（issue #380）。
//!
//! ## 这个模块为什么存在
//!
//! 基线的轨道排布在第三方包 `canvas_danmaku`（`DanmakuScreen` 的
//! `_handleNormalDanmaku` / `_scrollCanAddToTrack` / `_calcTracks`）里，
//! 属于基线。Slint 宿主没有它，而「放哪一轨、挤不下丢不丢」是**策略**
//! （RFC-0001 §2.3），按 AGENTS.md §2 归 Rust。宿主只剩两件事：量（按画的
//! 那套排版量出真实宽度交进来；量不出时才用 [`estimate_width`] 估）和画（按
//! [`Placed`] 给的起点与速度做匀速运动）。
//!
//! 宽度必须是**画出来的**宽度：同轨前后两条会不会叠，全靠它判断。#866 的
//! 重叠就是宿主一直按字数估宽、而画的时候按真实字形排版，两者对不上——
//! 英文、数字、全角符号偏多的弹幕估窄了，后一条按「前一条尾巴已进屏」放进
//! 来时其实还压着前一条。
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
    /// 逻辑像素。[`base_font_size`] × 用户的倍率（全屏与非全屏各一项）。
    pub font_size: f32,
    /// CSS 字重（100–900）。
    pub font_weight: u16,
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
    /// 同一轨前后两条滚动弹幕之间至少留的空（逻辑像素）。基线没有这一项
    /// （它的宽度是精确量的，挨着也不叠）；这里留一点，吸收量宽与按物理
    /// 像素取整画的误差（#866）。
    pub scroll_gap: f32,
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

/// 播放区（弹幕实际显示的那一块，逻辑像素）该用多大的字。
///
/// 只看大小与方向，不看平台、是不是触屏、是不是全屏（#1049）。基线按平台分档、乘在
/// 15px 上；平板跑的是桌面系统却拿在手里看，按平台分怎么都不对。
///
/// 短边决定字号，取值照着原来各处的观感连起来，中间线性过渡：
///
/// | 短边 | 字号 | 原来的场景 |
/// | --- | --- | --- |
/// | 220 | 15 | 手机竖屏小窗 |
/// | 390 | 18 | 手机横屏全屏 |
/// | 560 | 21 | 桌面窗口 |
/// | 1080 | 25.5 | 桌面全屏 |
///
/// 竖着的画面一行放不下几个字，高宽比到 3:2 时减一成。结果落在 12～30，按半像素取整：
/// 尺寸差一点点时字号不变，文字贴图不用重画。没有尺寸时给 15。
#[must_use]
pub fn base_font_size(width: f32, height: f32) -> f32 {
    let short = width.min(height);
    if !short.is_finite() || short <= 0.0 {
        return 15.0;
    }
    let size = if short <= 560.0 {
        15.0 + (short - 220.0) * 3.0 / 170.0
    } else {
        21.0 + (short - 560.0) * 4.5 / 520.0
    };
    let tall = ((height / width - 1.0) / 0.5).clamp(0.0, 1.0);
    ((size * (1.0 - 0.1 * tall)).clamp(12.0, 30.0) * 2.0).round() / 2.0
}

impl LayoutOptions {
    /// 这么大的播放区、这份设置下的参数。`fullscreen` 选哪一档字号倍率
    /// （`danmakuFontScaleFS` / `danmakuFontScale`）。
    ///
    /// 读字号倍率、描边（`strokeWidth`）、字重（`fontWeight`）、行高
    /// （`danmakuLineHeight`）与「屏蔽彩色」（`danmakuBlockType` 含 6）。其余项
    /// （区域、时长……）在播放器的弹幕面板里改，那块还没迁，仍是基线的默认值。
    #[must_use]
    #[allow(clippy::cast_possible_truncation)] // 都是个位数的小数
    pub fn new(
        (width, height): (f32, f32),
        fullscreen: bool,
        s: &bili_domain::settings::Settings,
    ) -> Self {
        let number = |key, low, high| {
            let v = s.double(key) as f32;
            // 存储与备份里的值不设范围，坏值不能让字大到占满屏或小到看不见。
            if v.is_finite() {
                v.clamp(low, high)
            } else {
                low
            }
        };
        let scale = number(
            if fullscreen {
                "danmakuFontScaleFS"
            } else {
                "danmakuFontScale"
            },
            0.5,
            2.5,
        );
        let font_size = base_font_size(width, height) * scale;
        Self {
            font_size,
            // 设置存的是 `FontWeight.values` 的下标（0 = w100）。
            font_weight: u16::try_from((s.int("fontWeight").clamp(0, 8) + 1) * 100).unwrap_or(600),
            line_height: s.double("danmakuLineHeight") as f32,
            area: 0.5,
            duration_ms: 7_000.0,
            static_duration_ms: 4_000.0,
            stroke_width: number("strokeWidth", 0.0, 5.0),
            // 四分之一个字宽。
            scroll_gap: font_size * 0.25,
            hide_scroll: false,
            hide_top: false,
            hide_bottom: false,
            hide_special: false,
            fixed_velocity: false,
            massive: false,
            static_to_scroll: false,
            safe_area: true,
            weight_threshold: 0,
            block_colorful: block_colorful(s),
        }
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
/// **这是估算，不是测量，只在宿主量不出时兜底。** 基线用
/// `Paragraph.maxIntrinsicWidth` 精确量；宿主应当用画弹幕的同一套排版量好
/// 再交给 [`Layout::place`]（#866）。估窄了同轨两条会叠，所以这里宁宽勿窄：
/// 全角（CJK、全角标点、表情）与 U+2010..U+2BFF 的符号（省略号、引号、箭头、
/// ★♪ 等，常由汉字字体回退画成全角）记 1em，ASCII 记 0.6em（粗体无衬线
/// 字母与数字的平均宽度），零宽字符（ZWJ、变体选择符）记 0，其余记 0.6em。
/// 估宽了只是轨道略空。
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
                if c.is_ascii_control() { 0.0 } else { 0.6 }
            } else if is_zero_width(c) {
                0.0
            } else if is_wide(c) {
                1.0
            } else {
                0.6
            }
        })
        .sum()
}

/// 零宽：零宽空格、ZWJ / ZWNJ、方向标记、变体选择符。
const fn is_zero_width(c: char) -> bool {
    matches!(c as u32, 0x200B..=0x200F | 0xFE00..=0xFE0F)
}

/// 东亚宽字符（近似 `EastAsianWidth` 的 W/F）、常被画成全角的符号与表情。
const fn is_wide(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x115F
        | 0x2010..=0x2BFF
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
    /// 出现时刻的左边位置。记下来而不是拿当前屏宽推：屏宽中途变了（转屏、
    /// 改窗口大小）也能算对它现在在哪。
    x: f32,
    start_ms: i64,
    width: f32,
    speed: f32,
}

/// 换字号前的一条轨道：上面的弹幕还按旧字号留在屏上，走完之前新弹幕要让开。
#[derive(Debug, Clone, Copy)]
struct OldTrack {
    top: f32,
    bottom: f32,
    scroll: Option<ScrollTail>,
    static_end: Option<i64>,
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
    /// 换轨道高度之前的轨道，见 [`OldTrack`]。
    old: Vec<OldTrack>,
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
            old: Vec::new(),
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

    /// 换参数（例如播放区变了、换字号）。轨道数随之重算，已在屏上的保留在原来的
    /// 位置，新弹幕绕开它们。
    pub fn set_options(&mut self, options: LayoutOptions) {
        let height = self.options.track_height();
        if (height - options.track_height()).abs() > f32::EPSILON {
            for (i, (scroll, static_end)) in self.scroll.iter().zip(&self.statics).enumerate() {
                if scroll.is_some() || static_end.is_some() {
                    self.old.push(OldTrack {
                        top: i as f32 * height,
                        bottom: (i + 1) as f32 * height,
                        scroll: *scroll,
                        static_end: *static_end,
                    });
                }
            }
            self.scroll.clear();
            self.statics.clear();
        }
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
        self.old.clear();
    }

    /// 与第 `track` 轨上下有重叠的旧轨道。
    fn old_over(&self, track: usize) -> impl Iterator<Item = &OldTrack> {
        let top = track as f32 * self.options.track_height();
        let bottom = top + self.options.track_height();
        self.old
            .iter()
            .filter(move |o| o.top < bottom && o.bottom > top)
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

    /// 基线 `_scrollCanAddToTrack`，多留 [`LayoutOptions::scroll_gap`] 的空。
    ///
    /// 新弹幕从屏宽 `w` 处以速度 `v` 出发，这一轨最后一条此刻右端在 `right`、
    /// 速度 `v0`。两条间距 = 新的左端 − 旧的右端，随时间线性变化：
    ///
    /// 1. 出发那一刻间距 = `w − right`，要不小于 `gap`（旧的尾巴已进屏且留了空）；
    /// 2. 新的更快（`v > v0`）时间距一直缩小，到旧的整条离屏（右端到 0，
    ///    用时 `right / v0`）时最小，那时新的左端 `w − v·right/v0` 也要不小于
    ///    `gap`，即 `right·v ≤ (w − gap)·v0`。离屏之后不再相干。
    ///
    /// `gap = 0` 时第 2 条与基线的 `right·width > w·(w − x)` 是同一个不等式
    /// （把两边的速度代进去化简即得）；写成速度的形式，匀速与否、屏宽中途
    /// 变没变都不用分情况。前面更早的弹幕不用看：每一条都追不上它的前一条，
    /// 新的追不上最后一条，也就追不上更前面的。
    fn scroll_fits(&self, track: usize, now_ms: i64, width: f32) -> bool {
        self.scroll
            .get(track)
            .copied()
            .flatten()
            .into_iter()
            .chain(self.old_over(track).filter_map(|o| o.scroll))
            .all(|tail| self.clears(tail, now_ms, width))
    }

    /// 宽 `width` 的新弹幕此刻从右边出发，一路都碰不到 `tail`。
    fn clears(&self, tail: ScrollTail, now_ms: i64, width: f32) -> bool {
        let w = self.view_width;
        let gap = self.options.scroll_gap.max(0.0);
        let right = tail.x - (now_ms - tail.start_ms) as f32 * tail.speed + tail.width;
        if right + gap > w {
            return false;
        }
        let speed = self.scroll_speed(width);
        // 新的不比旧的快，或旧的已离屏，就追不上。
        speed <= tail.speed || right <= 0.0 || right * speed <= (w - gap) * tail.speed
    }

    fn static_fits(&self, track: usize, now_ms: i64) -> bool {
        self.statics
            .get(track)
            .copied()
            .flatten()
            .into_iter()
            .chain(self.old_over(track).filter_map(|o| o.static_end))
            .all(|end| end <= now_ms)
    }

    fn put_scroll(&mut self, track: usize, now_ms: i64, width: f32) -> Placed {
        let speed = self.scroll_speed(width);
        if let Some(slot) = self.scroll.get_mut(track) {
            *slot = Some(ScrollTail {
                x: self.view_width,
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
        // 旧轨道上的都走完了就忘掉。
        self.old.retain(|o| {
            o.static_end.is_some_and(|end| end > now_ms)
                || o.scroll
                    .is_some_and(|t| t.x - (now_ms - t.start_ms) as f32 * t.speed + t.width > 0.0)
        });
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
    fn settings_take_effect() {
        use bili_domain::settings::{HostPlatform, SettingValue, Settings};
        let mut s = Settings::new(HostPlatform::current());
        let options = |s: &Settings, full| LayoutOptions::new((390.0, 220.0), full, s);
        let o = options(&s, false);
        assert_eq!(
            (o.font_size, o.font_weight, o.stroke_width),
            (15.0, 600, 0.0)
        );
        assert_eq!(o, options(&s, true), "默认倍率全屏与否都一样");
        assert!(s.set("danmakuLineHeight", 2.0).is_ok());
        assert!(
            s.set("danmakuBlockType", SettingValue::IntList(vec![2, 6]))
                .is_ok()
        );
        assert!(s.set("danmakuFontScale", 2.0).is_ok());
        assert!(s.set("danmakuFontScaleFS", 0.8).is_ok());
        assert!(s.set("strokeWidth", 1.5).is_ok());
        assert!(s.set("fontWeight", 6).is_ok());
        let o = options(&s, false);
        assert_eq!(o.line_height, 2.0);
        assert!(o.block_colorful);
        assert_eq!(
            (o.font_size, o.font_weight, o.stroke_width),
            (30.0, 700, 1.5)
        );
        assert_eq!(options(&s, true).font_size, 12.0);
        // 离谱的值夹住。
        assert!(s.set("danmakuFontScale", 99.0).is_ok());
        assert_eq!(options(&s, false).font_size, 37.5);
        assert!(block_colorful(&s));
    }

    fn default_settings() -> bili_domain::settings::Settings {
        bili_domain::settings::Settings::new(bili_domain::settings::HostPlatform::current())
    }

    /// 各处的字号（#1049）。右边注释是改之前的值。
    #[test]
    #[allow(clippy::float_cmp)]
    fn font_size_follows_the_picture_not_the_platform() {
        for (name, width, height, size) in [
            ("手机竖屏小窗", 390.0, 219.0, 15.0),   // 15
            ("手机横屏全屏", 844.0, 390.0, 18.0),   // 18
            ("手机竖屏全屏", 390.0, 844.0, 16.0),   // 18
            ("平板竖屏小窗", 360.0, 202.0, 14.5),   // 21
            ("平板横屏全屏", 576.0, 336.0, 17.0),   // 25.5
            ("平板竖屏全屏", 360.0, 552.0, 15.5),   // 25.5
            ("桌面窗口", 996.0, 560.0, 21.0),       // 21
            ("桌面全屏", 1920.0, 1080.0, 25.5),     // 25.5
            ("桌面 4K 全屏", 3840.0, 2160.0, 30.0), // 25.5
            ("画中画", 160.0, 90.0, 12.5),          // 15 / 21
            ("还没有尺寸", 0.0, 0.0, 15.0),
        ] {
            assert_eq!(base_font_size(width, height), size, "{name}");
        }
        // 越大的画面字不会反而变小，拖动窗口时也不会突然变一大截。
        let mut last = base_font_size(160.0, 90.0);
        for h in 91..2400 {
            let h = h as f32;
            let now = base_font_size(h * 16.0 / 9.0, h);
            assert!(now >= last && now - last <= 0.5, "高 {h}");
            last = now;
        }
    }

    /// 换字号时屏上的旧弹幕留在原处，新弹幕绕开它们，走完后轨道照常用。
    #[test]
    fn changing_the_font_size_keeps_clear_of_what_is_on_screen() {
        let mut l = layout(options());
        // 旧轨高 20：滚动占第 0 轨（0～20），静态占第 0 轨。
        l.place(0, DanmakuKind::Scroll, 50.0, false).expect("滚动");
        l.place(0, DanmakuKind::Top, 50.0, false).expect("顶部");
        l.set_options(LayoutOptions {
            font_size: 7.5,
            ..options()
        });
        // 新轨高 15：第 0、1 轨都压着旧的那一轨，第 2 轨才空。
        assert_eq!(l.track_count(), 4);
        for kind in [DanmakuKind::Scroll, DanmakuKind::Top] {
            let placed = l.place(1, kind, 50.0, false).expect("放得下");
            assert_eq!(placed.track, 2, "{kind:?}");
        }
        // 旧的走完（滚动 1000ms，静态 500ms）后第 0 轨又能用了。
        for kind in [DanmakuKind::Scroll, DanmakuKind::Top] {
            let placed = l.place(1_100, kind, 50.0, false).expect("放得下");
            assert_eq!(placed.track, 0, "{kind:?}");
        }
        assert!(l.old.is_empty());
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
            scroll_gap: 0.0,
            ..LayoutOptions::new((0.0, 0.0), false, &default_settings())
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
        // 88×0.18 = 15.84 > 100×0.11 = 11（`right·v > (w − gap)·v0`），离屏前会追上，不能进 0 轨。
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
        assert!((estimate_width("ab", 0, 10.0, 0.0) - 12.0).abs() < 1e-4);
        // `(3)` 三个 ASCII × 0.6 × 6px = 10.8，加描边 2。
        assert!((estimate_width("弹", 3, 10.0, 2.0) - (10.0 + 10.8 + 2.0)).abs() < 1e-4);
        assert!((estimate_width("😀", 0, 10.0, 0.0) - 10.0).abs() < 1e-4);
        // 省略号、星号按全角估；ZWJ 与变体选择符不占宽（#866）。
        assert!((estimate_width("…★", 0, 10.0, 0.0) - 20.0).abs() < 1e-4);
        assert!((estimate_width("❤\u{fe0f}\u{200d}", 0, 10.0, 0.0) - 10.0).abs() < 1e-4);
    }

    /// 把 `place` 交出的每一条按匀速走一遍，逐毫秒检查同一轨里任意两条的
    /// 间距：在两条都还没整条离屏的时候，后一条的左端不能越过前一条的右端
    /// 再减去 `gap`。
    fn assert_no_overlap(placed: &[(Placed, f32)], gap: f32, view_width: f32) {
        let end = placed.iter().map(|(p, _)| p.end_ms).max().unwrap_or(0);
        for (i, (a, aw)) in placed.iter().enumerate() {
            for (b, _) in placed.iter().skip(i + 1) {
                if a.track != b.track {
                    continue;
                }
                for t in b.start_ms..=end {
                    let a_left = a.x - (t - a.start_ms) as f32 * a.speed;
                    let a_right = a_left + aw;
                    let b_left = b.x - (t - b.start_ms) as f32 * b.speed;
                    if a_right <= 0.0 || b_left >= view_width {
                        continue;
                    }
                    assert!(
                        b_left + 1e-3 >= a_right + gap,
                        "第 {} 轨 t={t}：后一条左端 {b_left} 压到前一条右端 {a_right}（要留 {gap}）",
                        a.track
                    );
                }
            }
        }
    }

    #[test]
    fn dense_mixed_widths_never_overlap_in_a_track() {
        // #866：长短混杂、一拨一拨密集地来，同轨前后两条始终不叠，且留出间距。
        for (gap, fixed) in [(0.0, false), (4.0, false), (4.0, true)] {
            let mut l = layout(LayoutOptions {
                scroll_gap: gap,
                fixed_velocity: fixed,
                ..options()
            });
            let widths = [10.0, 80.0, 35.0, 5.0, 60.0, 120.0, 20.0, 45.0];
            let mut placed = Vec::new();
            for step in 0..40_i64 {
                let now = step * 37;
                for (k, w) in widths.iter().enumerate() {
                    if (step as usize + k).is_multiple_of(3)
                        && let Some(p) = l.place(now, DanmakuKind::Scroll, *w, false)
                    {
                        placed.push((p, *w));
                    }
                }
            }
            assert!(placed.len() > 10, "样本太少，测不出东西");
            assert_no_overlap(&placed, gap, 100.0);
        }
    }

    #[test]
    fn gap_delays_the_next_one() {
        let mut l = layout(LayoutOptions {
            scroll_gap: 10.0,
            ..options()
        });
        l.place(0, DanmakuKind::Scroll, 50.0, false);
        // 速度 0.15：400ms 后尾巴在 90，离入口只有 10，刚好够；同宽追不上。
        assert_eq!(
            l.place(400, DanmakuKind::Scroll, 50.0, false)
                .expect("留够了空")
                .track,
            0
        );
        let mut l = layout(LayoutOptions {
            scroll_gap: 10.0,
            ..options()
        });
        l.place(0, DanmakuKind::Scroll, 50.0, false);
        // 380ms 后尾巴在 93，只空出 7，不够 10：换轨。
        assert_eq!(
            l.place(380, DanmakuKind::Scroll, 50.0, false)
                .expect("换轨")
                .track,
            1
        );
    }

    #[test]
    fn tail_position_survives_a_width_change() {
        let mut l = layout(options());
        // 在 100 宽时放下，速度 0.15。
        l.place(0, DanmakuKind::Scroll, 50.0, false);
        // 屏宽变成 200：那条的尾巴在 t=300 时实际在 100 − 45 + 50 = 105，
        // 已经进了新的屏宽、还空出 95；按新屏宽错推会以为它在 205、还没进屏。
        l.set_view(200.0, 60.0);
        assert_eq!(
            l.place(300, DanmakuKind::Scroll, 50.0, false)
                .expect("同轨")
                .track,
            0
        );
    }
}
