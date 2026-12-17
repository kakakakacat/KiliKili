//! 弹幕叠加层（#789，ADR-017 决策二）：与 GL、Slint 都无关的那部分。
//!
//! 弹幕原来是 Slint 的 `Text` 元素，位置靠 UI 线程上 16 ms 的 `Timer` 推时钟，
//! 弹幕开着时 Slint 每 16 ms 整窗重画。现在改由播放出帧流水线画进视频纹理：
//! 每条弹幕在工作线程上光栅化成一张小图（[`raster`]），GL 侧只贴带纹理的
//! 四边形（`player/danmaku_gl.rs`）。这里放两边共用的值类型与纯函数：
//!
//! - [`Item`] / [`Style`] / [`Clock`]：弹幕宿主（`danmaku.rs`）交给流水线的快照，
//!   只有值，不含 Slint 类型——ADR-017 要把流水线搬到独立渲染线程，到时直接跨
//!   线程传；
//! - [`x_at`] / [`place`] / [`animating`]：画的那一刻每条弹幕在哪、要不要画、还要
//!   不要连续重画；
//! - [`SpriteCache`]：光栅化结果（GL 纹理）的缓存与淘汰。
//!
//! 放哪一轨、何时出现、速度、何时消失仍由 `bili_danmaku::layout` 算（规则在
//! `rust/crates/`）；这里只按「起点 − (时钟 − 出现时刻) × 速度」平移，这条公式
//! 原来写在 `danmaku.slint` 里，属于宿主的画法，所以留在 `app-slint`。

pub mod mask;
pub mod raster;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

/// 一条在屏上的弹幕。坐标是叠加层的逻辑像素（与 `bili_danmaku::layout` 同一套）。
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub text: Arc<str>,
    /// 合并条数角标，如 `(3)`；没有合并时为空。
    pub badge: Arc<str>,
    /// `0xRRGGBB`。
    pub rgb: u32,
    /// 出现时刻的左边位置与顶边。
    pub x: f32,
    pub y: f32,
    /// 向左的速度：像素 / 视频毫秒。静态弹幕为 0。
    pub speed: f32,
    /// 出现时刻与应当移除的时刻（视频毫秒）。
    pub start_ms: i64,
    pub end_ms: i64,
    /// 自己发的（#766）：画一圈绿框。
    pub self_send: bool,
}

/// 弹幕的字号、字重、描边（逻辑像素），开视频 / 进全屏时由设置定。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    pub font_size: f32,
    /// CSS 字重（100–900）。
    pub font_weight: u16,
    /// 0 = 不描边（#757 默认）。
    pub stroke_width: f32,
}

impl Default for Style {
    fn default() -> Self {
        // 与原 `danmaku.slint` 的属性默认值相同；开视频时会被设置覆盖。
        Self {
            font_size: 21.0,
            font_weight: 700,
            stroke_width: 0.0,
        }
    }
}

/// 视频时钟：最近一次校准时的进度与那一刻的单调时钟，加倍速与在播。
///
/// 画的那一刻按它外推（[`Clock::at`]），不再靠定时器推进。暂停时停在
/// `base_ms`，弹幕停住。
#[derive(Debug, Clone, Copy)]
pub struct Clock {
    pub base_ms: f64,
    pub base_at: Instant,
    pub rate: f64,
    pub playing: bool,
}

impl Clock {
    #[must_use]
    pub fn new(base_ms: f64) -> Self {
        Self {
            base_ms,
            base_at: Instant::now(),
            rate: 1.0,
            playing: false,
        }
    }

    /// `now` 时刻的视频进度（毫秒）。
    #[must_use]
    pub fn at(&self, now: Instant) -> f64 {
        if self.playing {
            let elapsed = now.saturating_duration_since(self.base_at).as_secs_f64();
            self.base_ms + elapsed * 1000.0 * self.rate
        } else {
            self.base_ms
        }
    }
}

/// 画一帧要的全部输入（宿主每帧给一份；`items` 是共享的，克隆不复制条目）。
#[derive(Debug, Clone)]
pub struct Scene {
    pub mask: Option<Arc<mask::Source>>,
    pub items: Arc<Vec<Item>>,
    pub style: Style,
    /// 画的这一刻的视频进度（毫秒）。
    pub now_ms: f64,
    /// 时钟在走：有活着的条目时要每个 vsync 都画。
    pub playing: bool,
    /// 条目或样式变一次加一：静止时也据此重画一帧。
    pub revision: u64,
}

/// 渲染线程（ADR-017，Android）读的弹幕源：条目、样式、时钟与叠加层高度。
/// 弹幕宿主（`danmaku.rs`，UI 线程）每次改完状态写一份，渲染线程每个 vsync
/// 按自己的时刻算出 [`Scene`]——时钟外推在渲染线程上做，不靠 UI 线程推。
#[derive(Debug, Clone)]
pub struct Feed {
    pub mask: Option<Arc<mask::Source>>,
    pub items: Arc<Vec<Item>>,
    pub style: Style,
    pub clock: Clock,
    pub revision: u64,
    /// 叠加层（播放器可见区域）的逻辑高度。
    pub view_height: f32,
}

impl Feed {
    /// `now` 这一刻要画的场景。只有 Android 渲染线程调。
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    #[must_use]
    pub fn scene(&self, now: Instant) -> Scene {
        Scene {
            mask: self.mask.clone(),
            items: Arc::clone(&self.items),
            style: self.style,
            now_ms: self.clock.at(now),
            playing: self.clock.playing,
            revision: self.revision,
        }
    }

    /// 两份快照画出来一样（条目同一份、样式与时钟都没变）。
    fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.items, &other.items)
            && self.style == other.style
            && self.revision == other.revision
            && self.view_height.to_bits() == other.view_height.to_bits()
            && self.clock.base_ms.to_bits() == other.clock.base_ms.to_bits()
            && self.clock.base_at == other.clock.base_at
            && self.clock.rate.to_bits() == other.clock.rate.to_bits()
            && self.clock.playing == other.clock.playing
    }
}

/// [`Feed`] 的交接处：UI 线程写、渲染线程读。没装（桌面、iOS、Android 走
/// 「回调内」时）就什么都不做，弹幕照旧由渲染回调按 `danmaku::scene` 取。
pub struct FeedSlot {
    feed: std::sync::Mutex<Option<Feed>>,
    /// 写进新的一份后叫醒渲染线程。
    wake: Box<dyn Fn() + Send + Sync>,
}

static FEED: std::sync::OnceLock<FeedSlot> = std::sync::OnceLock::new();

/// 渲染线程起来时装一次（只有 Android 有渲染线程）。
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn install_feed(wake: Box<dyn Fn() + Send + Sync>) {
    let _ = FEED.set(FeedSlot {
        feed: std::sync::Mutex::new(None),
        wake,
    });
}

/// 写一份新快照（`None` = 弹幕关着或没在播）；与上一份画出来一样就不叫醒。
pub fn publish_feed(feed: Option<Feed>) {
    let Some(slot) = FEED.get() else { return };
    let Ok(mut current) = slot.feed.lock() else {
        return;
    };
    let same = match (&*current, &feed) {
        (Some(a), Some(b)) => a.same(b),
        (None, None) => true,
        _ => false,
    };
    if same {
        return;
    }
    *current = feed;
    drop(current);
    (slot.wake)();
}

/// 渲染线程取当前的快照（只有 Android 有渲染线程）。
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[must_use]
pub fn read_feed() -> Option<Feed> {
    FEED.get()?.feed.lock().ok()?.clone()
}

/// 第 `item` 条在 `now_ms` 时刻的左边位置（逻辑像素）。
#[must_use]
pub fn x_at(item: &Item, now_ms: f64) -> f32 {
    let elapsed = now_ms - item.start_ms as f64;
    (f64::from(item.x) - elapsed * f64::from(item.speed)) as f32
}

/// 还没到移除时刻（`bili_danmaku::layout` 给的 `end_ms`）。
#[must_use]
pub fn alive(item: &Item, now_ms: f64) -> bool {
    now_ms < item.end_ms as f64
}

/// 时钟在走、且还有活着的条目：要连续重画。暂停或屏上没有弹幕时不连续重画。
#[must_use]
pub fn animating(scene: &Scene) -> bool {
    scene.playing && scene.items.iter().any(|i| alive(i, scene.now_ms))
}

/// 一张光栅化好的小图在叠加层里的摆法。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpriteSize {
    /// 位图的物理像素尺寸。
    pub width: u32,
    pub height: u32,
    /// 位图四周为描边留的边（物理像素）：位图左上角 = 条目左上角 − margin。
    pub margin: u32,
}

/// 目标纹理上的一个矩形（物理像素，左上原点）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// 第 `item` 条这一刻画在目标纹理的哪里；已过移除时刻或整个落在纹理外时
/// 不画（`None`）。
///
/// - `scale`：逻辑 → 物理像素（窗口缩放）。
/// - `offset_y`：叠加层顶边在纹理里的位置（逻辑像素）。详情页的滚动头部会把
///   播放器裁矮，而纹理保留展开尺寸、竖直居中（`player.slint`），叠加层却是
///   裁过的那块，两者顶边差半个高度差。
/// - 位置取整到物理像素：小图按最近邻贴，字形不被拉糊；代价是滚动时每帧
///   最多半个像素的取整误差（高分屏上看不出）。
#[must_use]
pub fn place(
    item: &Item,
    now_ms: f64,
    sprite: SpriteSize,
    scale: f32,
    offset_y: f32,
    target: (u32, u32),
) -> Option<Rect> {
    if !alive(item, now_ms) || sprite.width == 0 || sprite.height == 0 {
        return None;
    }
    let margin = i64::from(sprite.margin);
    let x = (f64::from(x_at(item, now_ms)) * f64::from(scale)).round() as i64 - margin;
    let y = (f64::from(item.y + offset_y) * f64::from(scale)).round() as i64 - margin;
    let (w, h) = (i64::from(sprite.width), i64::from(sprite.height));
    if x >= i64::from(target.0) || y >= i64::from(target.1) || x + w <= 0 || y + h <= 0 {
        return None;
    }
    Some(Rect {
        x: i32::try_from(x).ok()?,
        y: i32::try_from(y).ok()?,
        width: sprite.width,
        height: sprite.height,
    })
}

/// 一张小图由什么决定：内容、颜色、样式与缩放都一样的弹幕共用一张。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpriteKey {
    pub text: Arc<str>,
    pub badge: Arc<str>,
    pub rgb: u32,
    pub self_send: bool,
    pub font_weight: u16,
    /// 下面三个是 `f32::to_bits`（`f32` 不能当哈希键）。
    font_size: u32,
    stroke_width: u32,
    scale: u32,
}

impl SpriteKey {
    #[must_use]
    pub fn new(item: &Item, style: Style, scale: f32) -> Self {
        Self {
            text: item.text.clone(),
            badge: item.badge.clone(),
            rgb: item.rgb,
            self_send: item.self_send,
            font_weight: style.font_weight,
            font_size: style.font_size.to_bits(),
            stroke_width: style.stroke_width.to_bits(),
            scale: scale.to_bits(),
        }
    }

    #[must_use]
    pub fn font_size(&self) -> f32 {
        f32::from_bits(self.font_size)
    }

    #[must_use]
    pub fn stroke_width(&self) -> f32 {
        f32::from_bits(self.stroke_width)
    }

    #[must_use]
    pub fn scale(&self) -> f32 {
        f32::from_bits(self.scale)
    }
}

struct Entry<T> {
    value: T,
    size: SpriteSize,
    last_used: u64,
}

/// 小图（GL 纹理）的缓存。`K` 是小图的键（弹幕 [`SpriteKey`]、字幕
/// `subtitle_overlay::SubtitleKey`），`T` 是纹理句柄，缓存本身不碰 GL：淘汰
/// 出来的句柄交回调用方删。
///
/// 淘汰按「多少帧没用到」与总字节数两条：弹幕移出屏幕后它的图很快没用了，
/// 但同样的内容（刷屏的「哈哈哈」）常常马上又来，留一小段时间能省掉重新光栅化。
pub struct SpriteCache<K, T> {
    entries: HashMap<K, Entry<T>>,
    bytes: usize,
    budget: usize,
    idle_frames: u64,
}

impl<K: Clone + Eq + std::hash::Hash, T> SpriteCache<K, T> {
    /// `budget`：纹理总字节数上限；`idle_frames`：连续多少帧没画到就删。
    #[must_use]
    pub fn new(budget: usize, idle_frames: u64) -> Self {
        Self {
            entries: HashMap::new(),
            bytes: 0,
            budget,
            idle_frames,
        }
    }

    /// 取一张，并记下第 `frame` 帧用到了它。
    pub fn get(&mut self, key: &K, frame: u64) -> Option<(&T, SpriteSize)> {
        let entry = self.entries.get_mut(key)?;
        entry.last_used = frame;
        Some((&entry.value, entry.size))
    }

    #[cfg(test)]
    #[must_use]
    pub fn contains(&self, key: &K) -> bool {
        self.entries.contains_key(key)
    }

    /// 放进一张；同键已有的那张交回（要删）。
    pub fn insert(&mut self, key: K, value: T, size: SpriteSize, frame: u64) -> Option<T> {
        self.bytes += bytes_of(size);
        let old = self.entries.insert(
            key,
            Entry {
                value,
                size,
                last_used: frame,
            },
        )?;
        self.bytes -= bytes_of(old.size);
        Some(old.value)
    }

    /// 第 `frame` 帧画完后调用：删掉闲置太久的，再按最久没用先删压到预算内
    /// （这一帧用到的不删，哪怕超预算）。返回要删的句柄。
    pub fn evict(&mut self, frame: u64) -> Vec<T> {
        let idle = self.idle_frames;
        let mut stale: Vec<K> = self
            .entries
            .iter()
            .filter(|(_, e)| frame.saturating_sub(e.last_used) > idle)
            .map(|(k, _)| k.clone())
            .collect();
        let mut out = Vec::new();
        for key in stale.drain(..) {
            if let Some(e) = self.remove(&key) {
                out.push(e);
            }
        }
        if self.bytes > self.budget {
            let mut order: Vec<(u64, K)> = self
                .entries
                .iter()
                .filter(|(_, e)| e.last_used < frame)
                .map(|(k, e)| (e.last_used, k.clone()))
                .collect();
            order.sort_by_key(|(used, _)| *used);
            for (_, key) in order {
                if self.bytes <= self.budget {
                    break;
                }
                if let Some(e) = self.remove(&key) {
                    out.push(e);
                }
            }
        }
        out
    }

    /// 全部交回（上下文要销毁、弹幕关了、换了缩放）。
    pub fn drain(&mut self) -> Vec<T> {
        self.bytes = 0;
        self.entries.drain().map(|(_, e)| e.value).collect()
    }

    #[cfg(test)]
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    fn remove(&mut self, key: &K) -> Option<T> {
        let e = self.entries.remove(key)?;
        self.bytes -= bytes_of(e.size);
        Some(e.value)
    }
}

fn bytes_of(size: SpriteSize) -> usize {
    size.width as usize * size.height as usize * 4
}

#[cfg(test)]
#[allow(clippy::expect_used)] // 前提不成立时就该崩掉并指出原因
mod tests {
    use super::*;
    use std::time::Duration;

    fn item(x: f32, speed: f32, start_ms: i64, end_ms: i64) -> Item {
        Item {
            text: "弹幕".into(),
            badge: "".into(),
            rgb: 0xff_ff_ff,
            x,
            y: 10.0,
            speed,
            start_ms,
            end_ms,
            self_send: false,
        }
    }

    fn key(text: &str) -> SpriteKey {
        let mut i = item(0.0, 0.0, 0, 1);
        i.text = text.into();
        SpriteKey::new(&i, Style::default(), 2.0)
    }

    const SPRITE: SpriteSize = SpriteSize {
        width: 100,
        height: 40,
        margin: 2,
    };

    #[test]
    fn scrolling_item_moves_left_with_the_clock() {
        let i = item(800.0, 0.2, 1000, 9000);
        assert!((x_at(&i, 1000.0) - 800.0).abs() < 1e-4);
        assert!((x_at(&i, 2000.0) - 600.0).abs() < 1e-4);
        // 静态弹幕不动。
        let s = item(300.0, 0.0, 1000, 5000);
        assert!((x_at(&s, 4000.0) - 300.0).abs() < 1e-4);
    }

    #[test]
    fn placement_scales_offsets_and_snaps_to_pixels() {
        let i = item(100.0, 0.1, 0, 10_000);
        // t=5ms：x = 100 - 0.5 = 99.5 → ×2 = 199 − 边 2 = 197；y = (10+5)×2 − 2 = 28。
        let r = place(&i, 5.0, SPRITE, 2.0, 5.0, (1920, 1080)).expect("在纹理内");
        assert_eq!((r.x, r.y, r.width, r.height), (197, 28, 100, 40));
    }

    #[test]
    fn items_outside_the_target_or_past_their_end_are_skipped() {
        // 还在右边外面。
        let right = item(1000.0, 0.1, 0, 10_000);
        assert!(place(&right, 0.0, SPRITE, 1.0, 0.0, (800, 450)).is_none());
        // 已经整个移出左边。
        let gone = item(10.0, 1.0, 0, 10_000);
        assert!(place(&gone, 500.0, SPRITE, 1.0, 0.0, (800, 450)).is_none());
        // 部分在屏上：画。
        assert!(place(&gone, 50.0, SPRITE, 1.0, 0.0, (800, 450)).is_some());
        // 到了移除时刻：不画，哪怕还在屏上。
        let ended = item(100.0, 0.0, 0, 1000);
        assert!(place(&ended, 999.0, SPRITE, 1.0, 0.0, (800, 450)).is_some());
        assert!(place(&ended, 1000.0, SPRITE, 1.0, 0.0, (800, 450)).is_none());
        // 空图不画。
        let empty = SpriteSize {
            width: 0,
            height: 0,
            margin: 0,
        };
        assert!(place(&ended, 0.0, empty, 1.0, 0.0, (800, 450)).is_none());
    }

    #[test]
    fn only_a_running_clock_with_live_items_animates() {
        let mut scene = Scene {
            mask: None,
            items: Arc::new(vec![item(100.0, 0.1, 0, 1000)]),
            style: Style::default(),
            now_ms: 500.0,
            playing: true,
            revision: 0,
        };
        assert!(animating(&scene));
        scene.playing = false;
        assert!(!animating(&scene), "暂停时不连续重画");
        scene.playing = true;
        scene.now_ms = 1000.0;
        assert!(!animating(&scene), "条目都到点了");
        scene.items = Arc::new(Vec::new());
        assert!(!animating(&scene), "没有弹幕");
    }

    #[test]
    fn clock_extrapolates_only_while_playing() {
        let mut c = Clock::new(1000.0);
        let later = c.base_at + Duration::from_millis(500);
        assert!((c.at(later) - 1000.0).abs() < 1e-9);
        c.playing = true;
        assert!((c.at(later) - 1500.0).abs() < 1e-6);
        c.rate = 2.0;
        assert!((c.at(later) - 2000.0).abs() < 1e-6);
        // 早于基点的时刻（不同线程取的 Instant）不倒退。
        assert!((c.at(c.base_at - Duration::from_millis(5)) - 1000.0).abs() < 1e-9);
    }

    #[test]
    fn same_content_and_style_share_a_sprite() {
        let a = item(0.0, 0.1, 0, 1);
        let mut b = item(500.0, 0.3, 99, 2000);
        assert_eq!(
            SpriteKey::new(&a, Style::default(), 2.0),
            SpriteKey::new(&b, Style::default(), 2.0)
        );
        b.rgb = 0xff_00_00;
        assert_ne!(
            SpriteKey::new(&a, Style::default(), 2.0),
            SpriteKey::new(&b, Style::default(), 2.0)
        );
        assert_ne!(
            SpriteKey::new(&a, Style::default(), 2.0),
            SpriteKey::new(&a, Style::default(), 3.0)
        );
    }

    #[test]
    fn cache_evicts_idle_sprites() {
        let mut cache = SpriteCache::new(usize::MAX, 10);
        assert!(cache.insert(key("a"), 1, SPRITE, 0).is_none());
        cache.insert(key("b"), 2, SPRITE, 0);
        assert_eq!(cache.bytes(), 2 * 100 * 40 * 4);
        // 第 5 帧用了 a。
        assert!(cache.get(&key("a"), 5).is_some());
        assert!(cache.evict(10).is_empty());
        // 第 11 帧：b 闲了 11 帧，删；a 只闲了 6 帧，留。
        assert_eq!(cache.evict(11), vec![2]);
        assert!(cache.contains(&key("a")));
        assert_eq!(cache.bytes(), 100 * 40 * 4);
    }

    #[test]
    fn cache_over_budget_drops_least_recently_used_but_not_this_frame() {
        let one = 100 * 40 * 4;
        let mut cache = SpriteCache::new(2 * one, 1000);
        cache.insert(key("a"), 1, SPRITE, 1);
        cache.insert(key("b"), 2, SPRITE, 2);
        cache.insert(key("c"), 3, SPRITE, 3);
        cache.insert(key("d"), 4, SPRITE, 3);
        // 超了两张：先删最久没用的 a、b；c、d 是这一帧用的，不删。
        let mut out = cache.evict(3);
        out.sort_unstable();
        assert_eq!(out, vec![1, 2]);
        assert_eq!(cache.len(), 2);
        // 这一帧用到的全留着，哪怕仍超预算。
        cache.insert(key("e"), 5, SPRITE, 3);
        assert!(cache.evict(3).is_empty());
        assert_eq!(cache.bytes(), 3 * one);
    }

    #[test]
    fn replacing_a_sprite_returns_the_old_handle() {
        let mut cache = SpriteCache::new(usize::MAX, 10);
        cache.insert(key("a"), 1, SPRITE, 0);
        assert_eq!(cache.insert(key("a"), 2, SPRITE, 0), Some(1));
        assert_eq!(cache.bytes(), 100 * 40 * 4);
        let mut all = cache.drain();
        all.sort_unstable();
        assert_eq!(all, vec![2]);
        assert_eq!(cache.bytes(), 0);
    }
}
