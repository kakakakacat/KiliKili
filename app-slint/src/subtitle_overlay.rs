//! 字幕叠加层（#889）：与 GL、Slint 都无关的那部分。
//!
//! 在线 CC / AI 字幕和离线字幕原来转成 WebVTT 交给 mpv、由 libass 画，字体
//! 回退、彩色 emoji 都做不到（#861、#877）。现在和弹幕一样自己画：每句字幕
//! 在工作线程上光栅化成一张小图（`danmaku_overlay::raster::Rasterizer::draw_subtitle`，
//! 与弹幕、界面共用同一套字体回退），出帧流水线把它贴在视频与弹幕之上。
//!
//! 规则在 Rust crate：哪一刻显示哪一句、时钟外推（`bili_core::subtitle_track`），
//! 字号、字重、底色 / 描边、边距与摆放（`bili_core::subtitle_style`）。这里只放
//! 宿主画法要的值类型与纯函数：
//!
//! - [`SubtitleFeed`]：字幕宿主（`player/subtitles.rs`，UI 线程）交给出帧流水线的
//!   快照，只有值；渲染线程每个 vsync 按自己的时刻查当前句（[`SubtitleFeed::frame`]）；
//! - [`SubtitleKey`]：一张字幕小图由什么决定；
//! - [`subtitle_geometry`]：排好的各行 → 小图尺寸与排版原点；
//! - [`place`]：小图贴在目标纹理的哪里。

use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use bili_core::subtitle_style::SubtitleStyle;
use bili_core::subtitle_track::{SubtitleTrack, VideoClock};

use crate::danmaku_overlay::raster::{Bitmap, Job, Rasterizer};
use crate::danmaku_overlay::{Rect, SpriteSize};

/// `bili_core::subtitle_track::VideoClock` 吃单调毫秒：进程内第一次用到时
/// 定一个起点，各线程的 `Instant` 都按它换算（`Instant` 跨线程可比）。
#[must_use]
pub fn mono_ms(t: Instant) -> f64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    let epoch = *EPOCH.get_or_init(Instant::now);
    t.saturating_duration_since(epoch).as_secs_f64() * 1000.0
}

/// 字幕宿主交给出帧流水线的快照：挂着一条字幕时才有。
#[derive(Debug, Clone)]
pub struct SubtitleFeed {
    pub track: Arc<SubtitleTrack>,
    pub style: SubtitleStyle,
    pub clock: VideoClock,
    /// 叠加层（播放器可见区域）的逻辑尺寸，同弹幕的 `view-resized`。
    pub view: (f32, f32),
    /// 换条、换外观、seek 一次加一：静止时也据此重画一帧。
    pub revision: u64,
}

/// 这一刻要画的字幕。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub revision: u64,
    /// 当前显示的条目下标；空 = 这一刻没有字幕（两句之间、seek 后等新快照）。
    pub cues: Vec<usize>,
}

impl SubtitleFeed {
    /// `now` 这一刻显示哪几条。
    #[must_use]
    pub fn frame(&self, now: Instant) -> Shown {
        let cues = self.track.shown(self.clock.at(mono_ms(now)));
        Shown {
            revision: self.revision,
            cues,
        }
    }

    /// 时钟在走：显示内容会随时间变，要按 vsync 检查（不一定重画）。
    #[must_use]
    pub fn ticking(&self) -> bool {
        self.clock.playing() && !self.track.is_empty() && !self.track.is_still()
    }

    /// 从 `now` 起，显示内容多久之后变（按倍速换算成墙钟）；不会再变或时钟
    /// 停着时 `None`。「回调内」出帧据此定时重画，不必每个 vsync 整窗重画。
    #[must_use]
    pub fn next_change_in(&self, now: Instant) -> Option<std::time::Duration> {
        if !self.ticking() {
            return None;
        }
        let t = self.clock.at(mono_ms(now))?;
        let next = self.track.next_change(t)?;
        let rate = self.clock.rate().max(f64::EPSILON);
        let secs = ((next - t) / rate / 1000.0).max(0.0);
        std::time::Duration::try_from_secs_f64(secs).ok()
    }

    /// 两份快照画出来一样。
    fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.track, &other.track)
            && self.style == other.style
            && self.clock == other.clock
            && self.view.0.to_bits() == other.view.0.to_bits()
            && self.view.1.to_bits() == other.view.1.to_bits()
            && self.revision == other.revision
    }
}

/// [`SubtitleFeed`] 的交接处：UI 线程写，出帧那边（渲染线程或 UI 线程上的渲染
/// 回调）读。与弹幕的 `danmaku_overlay::FeedSlot` 不同，它总在：「回调内」出帧
/// 也从这里读，字幕宿主不用分两种情况。
static FEED: Mutex<Option<SubtitleFeed>> = Mutex::new(None);
/// 渲染线程起来时装的唤醒（写进新的一份后叫醒它）。
static WAKE: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// 渲染线程起来时装一次。
pub fn install_wake(wake: Box<dyn Fn() + Send + Sync>) {
    let _ = WAKE.set(wake);
}

/// 有渲染线程在读（装过唤醒）：「回调内」出帧时才要字幕宿主请 Slint 重画。
#[must_use]
pub fn wake_installed() -> bool {
    WAKE.get().is_some()
}

/// 写一份新快照（`None` = 没挂字幕）；与上一份画出来一样就不叫醒。返回
/// 有没有变（变了「回调内」出帧要请求重画）。
pub fn publish_feed(feed: Option<SubtitleFeed>) -> bool {
    let Ok(mut current) = FEED.lock() else {
        return false;
    };
    let same = match (&*current, &feed) {
        (Some(a), Some(b)) => a.same(b),
        (None, None) => true,
        _ => false,
    };
    if same {
        return false;
    }
    *current = feed;
    drop(current);
    if let Some(wake) = WAKE.get() {
        wake();
    }
    true
}

/// 出帧那边取当前的快照。
#[must_use]
pub fn read_feed() -> Option<SubtitleFeed> {
    FEED.lock().ok()?.clone()
}

/// 一张字幕小图由什么决定：文字、外观、换行宽度与窗口缩放都一样就共用。
/// 边距只影响摆放，不在键里（换行宽度已经把左右边距算进去了）。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SubtitleKey {
    pub text: Arc<str>,
    /// CSS 字重（100–900）。
    pub font_weight: u16,
    /// 下面都是 `f32::to_bits`（`f32` 不能当哈希键）。
    font_size: u32,
    background_alpha: Option<u32>,
    stroke_width: Option<u32>,
    wrap_width: u32,
    scale: u32,
}

impl SubtitleKey {
    /// `wrap_width`：逻辑像素（`SubtitleStyle::wrap_width`）；`scale`：逻辑 → 物理像素。
    #[must_use]
    pub fn new(text: Arc<str>, style: &SubtitleStyle, wrap_width: f32, scale: f32) -> Self {
        Self {
            text,
            font_weight: style.font_weight,
            font_size: style.font_size.to_bits(),
            background_alpha: style.background_alpha.map(f32::to_bits),
            stroke_width: style.stroke_width.map(f32::to_bits),
            wrap_width: wrap_width.to_bits(),
            scale: scale.to_bits(),
        }
    }

    #[must_use]
    pub fn font_size(&self) -> f32 {
        f32::from_bits(self.font_size)
    }

    #[must_use]
    pub fn background_alpha(&self) -> Option<f32> {
        self.background_alpha.map(f32::from_bits)
    }

    #[must_use]
    pub fn stroke_width(&self) -> Option<f32> {
        self.stroke_width.map(f32::from_bits)
    }

    #[must_use]
    pub fn wrap_width(&self) -> f32 {
        f32::from_bits(self.wrap_width)
    }

    #[must_use]
    pub fn scale(&self) -> f32 {
        f32::from_bits(self.scale)
    }
}

impl Job for SubtitleKey {
    const THREAD: &'static str = "subtitle-raster";
    fn draw(&self, raster: &mut Rasterizer) -> Option<Bitmap> {
        raster.draw_subtitle(self)
    }
}

/// 排好的一行在排版坐标里的范围（物理像素）：左右是看得见的内容（不含行尾
/// 挂出去的空白），上下是行框（行高 1.5 倍字号，底色就画这么高）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineBox {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
}

/// 小图的尺寸，以及排版坐标的 (0, 0) 落在小图的哪里。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SubtitleGeometry {
    pub size: SpriteSize,
    pub origin: (f32, f32),
}

/// 各行包起来再四周留边：描边画在字外面，留出它的宽度，再多 1px 给抗锯齿。
/// 排版按整个换行宽度居中，这里把两边空着的部分裁掉，小图只有字那么宽。
/// 没有行、或每行都是空的时 `None`。
#[must_use]
pub fn subtitle_geometry(lines: &[LineBox], stroke: f32) -> Option<SubtitleGeometry> {
    let left = lines.iter().map(|l| l.left).fold(f32::INFINITY, f32::min);
    let right = lines
        .iter()
        .map(|l| l.right)
        .fold(f32::NEG_INFINITY, f32::max);
    let top = lines.iter().map(|l| l.top).fold(f32::INFINITY, f32::min);
    let bottom = lines
        .iter()
        .map(|l| l.bottom)
        .fold(f32::NEG_INFINITY, f32::max);
    let (w, h) = (right - left, bottom - top);
    if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
        return None;
    }
    let margin = stroke.max(0.0).ceil() as u32 + 1;
    let m = margin as f32;
    Some(SubtitleGeometry {
        size: SpriteSize {
            width: w.ceil() as u32 + 2 * margin,
            height: h.ceil() as u32 + 2 * margin,
            margin,
        },
        origin: (m - left, m - top),
    })
}

/// 字幕小图贴在目标纹理的哪里（物理像素，左上原点）。
///
/// - `view`：叠加层（播放器可见区域）的逻辑尺寸；`offset_y`：它的顶边在纹理里
///   的位置（逻辑像素，同 `danmaku_overlay::place`）。
/// - 字幕块的逻辑尺寸由小图减去留边、除以缩放得到，交给
///   `SubtitleStyle::place` 摆在底部居中；取整到物理像素（最近邻贴图不糊）。
#[must_use]
pub fn place(
    style: &SubtitleStyle,
    view: (f32, f32),
    sprite: SpriteSize,
    scale: f32,
    offset_y: f32,
) -> Option<Rect> {
    if sprite.width == 0 || sprite.height == 0 || !(scale.is_finite() && scale > 0.0) {
        return None;
    }
    let inner = |px: u32| px.saturating_sub(2 * sprite.margin) as f32 / scale;
    let (x, y) = style.place(view, (inner(sprite.width), inner(sprite.height)));
    let margin = i64::from(sprite.margin);
    let px = (f64::from(x) * f64::from(scale)).round() as i64 - margin;
    let py = (f64::from(y + offset_y) * f64::from(scale)).round() as i64 - margin;
    Some(Rect {
        x: i32::try_from(px).ok()?,
        y: i32::try_from(py).ok()?,
        width: sprite.width,
        height: sprite.height,
    })
}

#[cfg(test)]
#[allow(clippy::float_cmp, clippy::expect_used)] // 前提不成立时就该崩掉并指出原因
mod tests {
    use super::*;
    use bili_core::subtitle_style::SubtitlePrefs;
    use slint::fontique_012::fontique;
    use std::time::Duration;

    fn prefs() -> SubtitlePrefs {
        SubtitlePrefs {
            font_scale: 1.0,
            font_scale_fullscreen: 1.5,
            font_weight_index: 5,
            bg_opacity: 0.67,
            stroke_width: 2.0,
            padding_h: 24.0,
            padding_b: 24.0,
        }
    }

    fn line(left: f32, right: f32, top: f32, bottom: f32) -> LineBox {
        LineBox {
            left,
            right,
            top,
            bottom,
        }
    }

    #[test]
    fn geometry_crops_to_the_widest_line_and_keeps_a_margin() {
        // 两行居中在 300 宽里：短的那行两边空得多，裁掉以后按最宽那行算。
        let lines = [line(50.0, 250.0, 0.0, 24.0), line(100.0, 200.0, 24.0, 48.0)];
        let g = subtitle_geometry(&lines, 1.5).expect("有内容");
        // 描边 1.5 → 留 2 + 1 = 3。
        assert_eq!(g.size.margin, 3);
        assert_eq!((g.size.width, g.size.height), (206, 54));
        // 最左那行的左边落在留边处。
        assert_eq!(g.origin, (3.0 - 50.0, 3.0));
    }

    #[test]
    fn empty_layout_has_no_geometry() {
        assert!(subtitle_geometry(&[], 0.0).is_none());
        assert!(subtitle_geometry(&[line(10.0, 10.0, 0.0, 24.0)], 0.0).is_none());
    }

    #[test]
    fn place_puts_the_block_bottom_center() {
        let style = prefs().resolve(false, false);
        // 物理 2 倍：小图 206×54、留边 3 → 逻辑块 100×24。
        let sprite = SpriteSize {
            width: 206,
            height: 54,
            margin: 3,
        };
        let r = place(&style, (400.0, 225.0), sprite, 2.0, 0.0).expect("能摆");
        // 逻辑 (150, 177) → 物理 (300, 354) − 留边。
        assert_eq!((r.x, r.y), (297, 351));
        // 叠加层被裁矮、在纹理里下移 10：跟着下移。
        let r = place(&style, (400.0, 225.0), sprite, 2.0, 10.0).expect("能摆");
        assert_eq!(r.y, 371);
        // 控件显示时底边距 70。
        let up = prefs().resolve(false, true);
        let r = place(&up, (400.0, 225.0), sprite, 2.0, 0.0).expect("能摆");
        assert_eq!(r.y, (131 * 2) - 3);
    }

    #[test]
    fn key_round_trips_the_style() {
        let style = prefs().resolve(true, false);
        let key = SubtitleKey::new("字幕".into(), &style, 352.0, 2.0);
        assert_eq!(key.font_size(), 24.0);
        assert_eq!(key.background_alpha(), Some(0.67));
        assert_eq!(key.stroke_width(), None);
        assert_eq!((key.wrap_width(), key.scale()), (352.0, 2.0));
        // 缩放不同就是不同的图。
        assert_ne!(key, SubtitleKey::new("字幕".into(), &style, 352.0, 3.0));
    }

    fn feed(clock: VideoClock) -> SubtitleFeed {
        use bili_domain::subtitle::SubtitleCue;
        let cue = |from: f64, to: f64, content: &str| SubtitleCue {
            from,
            to,
            content: content.to_owned(),
        };
        SubtitleFeed {
            track: Arc::new(SubtitleTrack::new(&[
                cue(1.0, 2.0, "一"),
                cue(3.0, 4.0, "二"),
            ])),
            style: prefs().resolve(false, false),
            clock,
            view: (400.0, 225.0),
            revision: 7,
        }
    }

    #[test]
    fn feed_picks_the_cue_at_the_render_moment() {
        let start = Instant::now();
        let base = mono_ms(start);
        let mut clock = VideoClock::new();
        // 还没有快照：什么都不画，也不用按 vsync 检查。
        let f = feed(clock);
        assert!(f.frame(start).cues.is_empty());
        assert!(!f.ticking());
        assert_eq!(f.next_change_in(start), None);
        clock.sync(500.0, true, base);
        let f = feed(clock);
        assert!(f.ticking());
        assert!(f.frame(start).cues.is_empty());
        assert_eq!(f.frame(start).revision, 7);
        // 渲染线程自己外推：600 ms 后到 1.1 s，是第一句。
        let later = start + Duration::from_millis(600);
        assert_eq!(f.frame(later).cues, vec![0]);
        // 下一次变化：0.5 s 处离第一句开始还有 0.5 s。
        let wait = f.next_change_in(start).expect("会变");
        assert!((wait.as_secs_f64() - 0.5).abs() < 1e-3, "{wait:?}");
    }

    #[test]
    fn still_feed_shows_without_a_clock() {
        // 直播实时字幕（#921）：时钟从没校准过也画，且不按 vsync 检查。
        let start = Instant::now();
        let mut f = feed(VideoClock::new());
        f.track = Arc::new(SubtitleTrack::still("现在这句"));
        assert_eq!(f.frame(start).cues, vec![0]);
        assert!(!f.ticking());
        assert_eq!(f.next_change_in(start), None);
    }

    #[test]
    fn feed_respects_rate_pause_and_seek() {
        let start = Instant::now();
        let base = mono_ms(start);
        let mut clock = VideoClock::new();
        clock.sync(500.0, true, base);
        clock.set_rate(2.0, base);
        let f = feed(clock);
        // 两倍速：0.5 s 的视频距离只要 0.25 s 墙钟。
        let wait = f.next_change_in(start).expect("会变");
        assert!((wait.as_secs_f64() - 0.25).abs() < 1e-3, "{wait:?}");
        assert_eq!(f.frame(start + Duration::from_millis(300)).cues, vec![0]);
        // 暂停：停在原处，不再按 vsync 检查。
        clock.sync(1500.0, false, base);
        let f = feed(clock);
        assert!(!f.ticking());
        assert_eq!(f.next_change_in(start), None);
        assert_eq!(f.frame(start + Duration::from_secs(10)).cues, vec![0]);
        // seek：新快照到之前不画旧句子。
        clock.seeked();
        assert!(feed(clock).frame(start).cues.is_empty());
        clock.sync(3500.0, false, base);
        assert_eq!(feed(clock).frame(start).cues, vec![1]);
    }

    fn raster() -> Rasterizer {
        // 测试线程上没有 Slint 平台，直接用系统字体建集合（同弹幕的单测）。
        Rasterizer::new(fontique::Collection::new(fontique::CollectionOptions {
            shared: true,
            system_fonts: true,
        }))
    }

    fn draw(raster: &mut Rasterizer, text: &str, wrap: f32, bg: bool) -> Option<Bitmap> {
        let mut p = prefs();
        if !bg {
            p.bg_opacity = 0.0;
        }
        let style = p.resolve(false, false);
        raster.draw_subtitle(&SubtitleKey::new(text.into(), &style, wrap, 1.0))
    }

    fn lit(bitmap: &Bitmap) -> bool {
        bitmap.pixels.as_chunks::<4>().0.iter().any(|p| p[3] > 0)
    }

    #[test]
    fn blank_text_draws_nothing() {
        let mut r = raster();
        assert!(draw(&mut r, "", 300.0, true).is_none());
        assert!(draw(&mut r, " \n ", 300.0, true).is_none());
    }

    #[test]
    fn long_lines_wrap_and_explicit_breaks_stack() {
        let mut r = raster();
        // CI 容器里可能没有字体：排不出来就跳过（同弹幕的单测）。
        let Some(one) = draw(&mut r, "short", 1000.0, true) else {
            return;
        };
        let long = "a long subtitle line that will not fit in a narrow box";
        let wrapped = draw(&mut r, long, 120.0, true).expect("同一套字体排得出来");
        assert!(
            wrapped.size.height > one.size.height,
            "折成多行后更高：{} vs {}",
            wrapped.size.height,
            one.size.height
        );
        // 不超过换行宽度（加两边留边）。
        assert!(wrapped.size.width <= 120 + 2 * wrapped.size.margin + 1);
        let two = draw(&mut r, "first\nsecond", 1000.0, true).expect("排得出来");
        assert!(two.size.height > one.size.height, "显式换行是两行");
        assert_eq!(
            wrapped.pixels.len(),
            wrapped.size.width as usize * wrapped.size.height as usize * 4
        );
    }

    #[test]
    fn background_and_stroke_modes_both_draw() {
        let mut r = raster();
        let Some(bg) = draw(&mut r, "Subtitle", 1000.0, true) else {
            return;
        };
        assert!(lit(&bg));
        // 有底色时整块都不透明（四角也在底里），只差留边那一圈。
        let m = bg.size.margin as usize;
        let w = bg.size.width as usize;
        let corner = (m * w + m) * 4;
        assert!(bg.pixels[corner + 3] > 0, "底色铺满行框");
        let stroked = draw(&mut r, "Subtitle", 1000.0, false).expect("排得出来");
        assert!(lit(&stroked));
        // 描边 2 → 露在外面 1 → 留 1 + 1。
        assert_eq!(stroked.size.margin, 2);
    }

    #[test]
    fn complex_scripts_and_emoji_draw_pixels_when_fonts_exist() {
        let mut r = raster();
        // 阿拉伯文（从右到左）、印地语（天城文连字）、泰文（上下标组合）、彩色 emoji。
        // 机器上缺哪种字体时回退字体可能只给出空白的缺字形，所以这里只验证
        // 排得出、画得出、尺寸自洽、不崩；字形对不对由所有者在五端目测。
        for sample in [
            "مرحبا بالعالم",
            "नमस्ते दुनिया",
            "สวัสดีชาวโลก",
            "😀🎉",
            "中文 English 日本語 한국어 Русский",
        ] {
            if let Some(bitmap) = draw(&mut r, sample, 400.0, false) {
                assert_eq!(
                    bitmap.pixels.len(),
                    bitmap.size.width as usize * bitmap.size.height as usize * 4
                );
            }
        }
    }
}
