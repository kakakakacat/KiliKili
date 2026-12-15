//! 字幕时间轴与视频时钟（#889 步骤 1，#909）。
//!
//! 在线 CC / AI 字幕和离线字幕原来都转成 WebVTT 交给 mpv，由 libass 按播放
//! 进度挑句子、画出来。#889 改成和弹幕一样自己画：哪一刻显示哪一句、时钟
//! 怎么外推、seek 后什么时候才能再显示，这些不依赖界面框架的规则放在这里，
//! 宿主只按结果画（AGENTS.md §2）。
//!
//! - [`SubtitleTrack`]：一条字幕的全部条目，按时刻查当前要显示的句子；
//! - [`VideoClock`]：画的那一刻的视频进度。播放器的快照最多 40 ms 一个，
//!   直接拿来定位会一顿一顿、也跟不上倍速，所以按单调时钟外推，快照只用来
//!   校准。与弹幕宿主（`app-slint/src/danmaku.rs`）用的是同一种算法，阈值
//!   也一样。
//!
//! 时间单位：条目里是**秒**（服务端就是这么下发的，见 `SubtitleCue`），查询
//! 与时钟一律用**毫秒**——播放器快照、渲染线程的时刻都是毫秒，转换只在
//! [`SubtitleTrack::new`] 里做一次。

use bili_domain::subtitle::SubtitleCue;

/// 一条要显示的句子（已去掉首尾空白，非空）。
#[derive(Debug, Clone, PartialEq)]
struct Cue {
    from_ms: f64,
    to_ms: f64,
    text: String,
}

/// 一条字幕轨的全部条目。
///
/// 建好后只读；渲染线程每帧查一次，所以查找是二分加一小段回扫，不随条目
/// 数线性增长（长视频的字幕有几千条）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SubtitleTrack {
    /// 按开始时刻稳定排序。
    cues: Vec<Cue>,
    /// `reach[i]` = 前 `i + 1` 条里最晚的结束时刻：往回扫到它不超过查询时刻
    /// 就可以停，不必扫到头（有一条很长的句子盖住后面许多条时也对）。
    reach: Vec<f64>,
    /// 常亮的一句（[`Self::still`]）：与时钟无关，一直显示。
    still: bool,
}

impl SubtitleTrack {
    /// 由解析出来的条目建一条轨。
    ///
    /// - 内容按基线 `String.trim` 去首尾空白（含 BOM，与基线 `json2Vtt` 一致），
    ///   去完为空的不显示；
    /// - 结束不晚于开始的（坏数据）不显示，与 libass 对 VTT 的处理一致；
    /// - 服务端一般已按时间排好，但离线文件可能被改过，这里再稳定排一次。
    #[must_use]
    pub fn new(cues: &[SubtitleCue]) -> Self {
        let mut list: Vec<Cue> = cues
            .iter()
            .filter_map(|c| {
                let text = trim_like_baseline(&c.content);
                let (from_ms, to_ms) = (c.from * 1000.0, c.to * 1000.0);
                (!text.is_empty() && from_ms.is_finite() && to_ms.is_finite() && to_ms > from_ms)
                    .then(|| Cue {
                        from_ms,
                        to_ms,
                        text: text.to_owned(),
                    })
            })
            .collect();
        list.sort_by(|a, b| a.from_ms.total_cmp(&b.from_ms));
        let mut reach = Vec::with_capacity(list.len());
        let mut latest = f64::NEG_INFINITY;
        for c in &list {
            latest = latest.max(c.to_ms);
            reach.push(latest);
        }
        Self {
            cues: list,
            reach,
            still: false,
        }
    }

    /// 常亮的一句（#889 步骤 5，#921）：直播实时字幕哪一刻显示哪一句由
    /// [`crate::live_subtitle::Timeline`] 在 UI 线程按播放进度决定，交到出帧
    /// 流水线的只是「现在这句」。它不看视频时钟（直播不给字幕宿主报进度），
    /// 也不会自己到点消失——换句、清空都由宿主换一条轨。
    ///
    /// 去空白同 [`Self::new`]；去完为空时是空轨（什么都不显示）。
    #[must_use]
    pub fn still(text: &str) -> Self {
        let text = trim_like_baseline(text);
        if text.is_empty() {
            return Self::default();
        }
        Self {
            cues: vec![Cue {
                from_ms: f64::NEG_INFINITY,
                to_ms: f64::INFINITY,
                text: text.to_owned(),
            }],
            reach: vec![f64::INFINITY],
            still: true,
        }
    }

    /// 是 [`Self::still`] 建的：显示内容不随时间变，不必按 vsync 检查。
    #[must_use]
    pub fn is_still(&self) -> bool {
        self.still
    }

    /// 时钟读数为 `clock_ms`（`None` = 时钟还不能用：没快照或刚 seek）时要
    /// 显示的条目。常亮的轨不看时钟；其余同 [`Self::active`]，时钟不能用时
    /// 什么都不显示。
    #[must_use]
    pub fn shown(&self, clock_ms: Option<f64>) -> Vec<usize> {
        if self.still {
            return (0..self.cues.len()).collect();
        }
        clock_ms.map(|t| self.active(t)).unwrap_or_default()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.cues.is_empty()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.cues.len()
    }

    /// `t_ms` 这一刻要显示的条目下标（按开始时刻先后），区间左闭右开：
    /// 到了结束时刻就不显示。没有时为空。
    #[must_use]
    pub fn active(&self, t_ms: f64) -> Vec<usize> {
        if !t_ms.is_finite() {
            return Vec::new();
        }
        // 开始时刻 ≤ t 的都在 `..end` 里。
        let end = self.cues.partition_point(|c| c.from_ms <= t_ms);
        let mut out = Vec::new();
        for i in (0..end).rev() {
            if self.reach[i] <= t_ms {
                break;
            }
            if self.cues[i].to_ms > t_ms {
                out.push(i);
            }
        }
        out.reverse();
        out
    }

    /// 几条同时显示时的文字：按开始先后、每条一行（libass 对重叠的 VTT 条目
    /// 也是叠成多行）。
    #[must_use]
    pub fn text(&self, indices: &[usize]) -> String {
        let mut out = String::new();
        for &i in indices {
            let Some(c) = self.cues.get(i) else { continue };
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&c.text);
        }
        out
    }

    /// `t_ms` 之后显示内容下一次变化的时刻（有句子到点结束或开始）；之后
    /// 再没有变化时 `None`。渲染线程据此知道静止多久之后要再合成一次。
    #[must_use]
    pub fn next_change(&self, t_ms: f64) -> Option<f64> {
        if !t_ms.is_finite() || self.still {
            return None;
        }
        let end = self.cues.partition_point(|c| c.from_ms <= t_ms);
        let mut next = self.cues.get(end).map(|c| c.from_ms);
        for &i in &self.active(t_ms) {
            let to = self.cues[i].to_ms;
            next = Some(next.map_or(to, |n: f64| n.min(to)));
        }
        next
    }
}

/// 基线 `String.trim` 的空白：Unicode `White_Space` **加上** U+FEFF（BOM）；Rust 的
/// `char::is_whitespace` 只有前者。字幕文件以 BOM 开头并不稀奇，漏掉它会让第一
/// 句前面多一个不可见字符。
fn trim_like_baseline(value: &str) -> &str {
    value.trim_matches(|c: char| c.is_whitespace() || c == '\u{FEFF}')
}

/// 外推时钟与播放器报告的进度差多少才校准（毫秒）。快照本身就有最多 40 ms
/// 的合并延迟，阈值要比它大一截，否则每个快照都会把时钟往回拽。与弹幕的
/// `RESYNC_MS` 相同。
pub const RESYNC_MS: f64 = 150.0;

/// 画的那一刻的视频进度。
///
/// 时刻一律是调用方给的**单调时钟毫秒**（宿主拿进程内固定的 `Instant` 起点
/// 换算），这里不读系统时钟，便于单测，也能在任何线程上用。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VideoClock {
    /// 最近一次校准时的视频进度与那一刻的单调时钟。
    base_ms: f64,
    base_at: f64,
    /// 倍速（#399）：字幕跟着画面一起快 / 慢。
    rate: f64,
    playing: bool,
    /// 刚 seek、还没收到 seek 之后的快照：此时外推出来的是旧位置，不能拿来
    /// 挑句子（会闪一下旧字幕）。
    awaiting_seek: bool,
    /// 还没收到过任何快照（刚开视频）。
    synced: bool,
}

impl Default for VideoClock {
    fn default() -> Self {
        Self::new()
    }
}

impl VideoClock {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            base_ms: 0.0,
            base_at: 0.0,
            rate: 1.0,
            playing: false,
            awaiting_seek: false,
            synced: false,
        }
    }

    /// `now` 时刻的视频进度（毫秒）。还没有可信的位置（没收到快照、或 seek
    /// 之后还没收到新快照）时 `None`：这时不显示字幕。
    #[must_use]
    pub fn at(&self, now: f64) -> Option<f64> {
        if !self.synced || self.awaiting_seek {
            return None;
        }
        if !self.playing {
            return Some(self.base_ms);
        }
        let elapsed = (now - self.base_at).max(0.0);
        Some(self.base_ms + elapsed * self.rate)
    }

    /// 当前倍速（换算「视频里还有多久」到墙钟用）。
    #[must_use]
    pub fn rate(&self) -> f64 {
        self.rate
    }

    /// 在播：静止时不用为字幕连续重画。
    #[must_use]
    pub fn playing(&self) -> bool {
        self.playing && self.synced && !self.awaiting_seek
    }

    /// 播放器的一个快照（位置、是否在播）。返回时钟有没有被改动——改了要把
    /// 新的快照交给渲染线程。
    ///
    /// 校准规则：第一次、seek 之后、播放 / 暂停切换时直接对齐；暂停中位置
    /// 变了（逐帧、暂停时 seek）对齐；在播时外推值与报告值差超过
    /// [`RESYNC_MS`] 才对齐，否则保持连续。
    pub fn sync(&mut self, reported_ms: f64, playing: bool, now: f64) -> bool {
        let rebase = !self.synced
            || self.awaiting_seek
            || playing != self.playing
            || if playing {
                self.at(now)
                    .is_none_or(|t| (t - reported_ms).abs() > RESYNC_MS)
            } else {
                self.base_ms.to_bits() != reported_ms.to_bits()
            };
        if !rebase {
            return false;
        }
        self.base_ms = reported_ms;
        self.base_at = now;
        self.playing = playing;
        self.awaiting_seek = false;
        self.synced = true;
        true
    }

    /// 倍速变了：先按旧倍速结算到 `now`，再换倍速，位置不跳。
    pub fn set_rate(&mut self, rate: f64, now: f64) {
        if let Some(t) = self.at(now) {
            self.base_ms = t;
        }
        self.base_at = now;
        self.rate = if rate.is_finite() && rate > 0.0 {
            rate
        } else {
            1.0
        };
    }

    /// 发了 seek：到下一个快照之前不报位置（宿主的快照有代际，seek 之前的
    /// 旧快照会被丢掉，下一个到达的就是新位置）。
    pub fn seeked(&mut self) {
        self.awaiting_seek = true;
    }

    /// 换视频、停播：回到没有位置的状态，倍速保留（倍速是播放器的，不随视频重置）。
    pub fn reset(&mut self) {
        *self = Self {
            rate: self.rate,
            ..Self::new()
        };
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp)]
mod tests {
    use super::*;

    fn cue(from: f64, to: f64, content: &str) -> SubtitleCue {
        SubtitleCue {
            from,
            to,
            content: content.to_owned(),
        }
    }

    fn track() -> SubtitleTrack {
        SubtitleTrack::new(&[
            cue(1.0, 2.0, "一"),
            cue(2.0, 3.5, "二"),
            cue(5.0, 6.0, "三"),
        ])
    }

    #[test]
    fn finds_the_cue_at_a_time_half_open() {
        let t = track();
        assert!(t.active(0.0).is_empty());
        assert!(t.active(999.0).is_empty());
        assert_eq!(t.active(1000.0), vec![0], "开始时刻就显示");
        assert_eq!(t.active(1999.0), vec![0]);
        assert_eq!(
            t.active(2000.0),
            vec![1],
            "结束时刻换下一句，不同时显示两句"
        );
        assert!(t.active(3500.0).is_empty(), "结束时刻不再显示");
        assert!(t.active(4000.0).is_empty(), "两句之间空着");
        assert_eq!(t.active(5500.0), vec![2]);
        assert!(t.active(6000.0).is_empty());
        assert!(t.active(1.0e9).is_empty());
        assert!(t.active(f64::NAN).is_empty());
    }

    #[test]
    fn overlapping_cues_stack_in_start_order() {
        // 一条长句盖住后面几条：回扫不能在第一条不重叠的地方就停。
        let t = SubtitleTrack::new(&[
            cue(0.0, 10.0, "长句"),
            cue(1.0, 2.0, "甲"),
            cue(3.0, 4.0, "乙"),
        ]);
        assert_eq!(t.active(3500.0), vec![0, 2]);
        assert_eq!(t.text(&t.active(3500.0)), "长句\n乙");
        assert_eq!(t.active(2500.0), vec![0]);
        assert_eq!(t.text(&t.active(2500.0)), "长句");
    }

    #[test]
    fn unsorted_input_is_sorted_and_bad_entries_dropped() {
        let t = SubtitleTrack::new(&[
            cue(5.0, 6.0, "后"),
            cue(1.0, 2.0, "  \u{FEFF}前 \n"),
            cue(3.0, 3.0, "零长"),
            cue(4.0, 3.0, "倒着"),
            cue(7.0, 8.0, "   "),
            cue(f64::NAN, 9.0, "坏"),
        ]);
        assert_eq!(t.len(), 2);
        assert_eq!(t.text(&t.active(1500.0)), "前", "首尾空白与 BOM 去掉");
        assert_eq!(t.text(&t.active(5500.0)), "后");
        assert!(t.active(7500.0).is_empty(), "空白内容不显示");
    }

    #[test]
    fn empty_track_shows_nothing() {
        let t = SubtitleTrack::new(&[]);
        assert!(t.is_empty());
        assert!(t.active(0.0).is_empty());
        assert_eq!(t.next_change(0.0), None);
        assert_eq!(t.text(&[]), "");
    }

    #[test]
    fn next_change_is_the_nearest_start_or_end() {
        let t = track();
        assert_eq!(t.next_change(0.0), Some(1000.0));
        assert_eq!(t.next_change(1500.0), Some(2000.0));
        assert_eq!(t.next_change(2000.0), Some(3500.0));
        assert_eq!(t.next_change(4000.0), Some(5000.0));
        assert_eq!(t.next_change(5500.0), Some(6000.0));
        assert_eq!(t.next_change(6000.0), None);
    }

    #[test]
    fn clock_has_no_position_before_the_first_snapshot() {
        let mut c = VideoClock::new();
        assert_eq!(c.at(0.0), None);
        assert!(c.sync(1000.0, true, 50.0));
        assert_eq!(c.at(50.0), Some(1000.0));
        assert_eq!(c.at(550.0), Some(1500.0));
        // 早于基点的时刻（别的线程取的）不倒退。
        assert_eq!(c.at(40.0), Some(1000.0));
    }

    #[test]
    fn clock_only_resyncs_past_the_threshold_while_playing() {
        let mut c = VideoClock::new();
        c.sync(0.0, true, 0.0);
        // 快照晚到 40 ms：差在阈值内，保持连续。
        assert!(!c.sync(960.0, true, 1000.0));
        assert_eq!(c.at(1000.0), Some(1000.0));
        // 卡顿后落后 300 ms：对齐。
        assert!(c.sync(1700.0, true, 2000.0));
        assert_eq!(c.at(2000.0), Some(1700.0));
    }

    #[test]
    fn pause_stops_the_clock_and_resume_rebases() {
        let mut c = VideoClock::new();
        c.sync(0.0, true, 0.0);
        assert!(c.sync(1000.0, false, 1000.0));
        assert!(!c.playing());
        assert_eq!(c.at(5000.0), Some(1000.0), "暂停时停住");
        assert!(!c.sync(1000.0, false, 6000.0), "暂停中同一位置不算变化");
        assert!(c.sync(1040.0, false, 6100.0), "暂停中逐帧要跟上");
        assert!(c.sync(1040.0, true, 9000.0));
        assert_eq!(c.at(9500.0), Some(1540.0));
    }

    #[test]
    fn rate_change_settles_before_switching() {
        let mut c = VideoClock::new();
        c.sync(0.0, true, 0.0);
        c.set_rate(2.0, 1000.0);
        assert_eq!(c.at(1000.0), Some(1000.0), "换倍速不跳");
        assert_eq!(c.at(1500.0), Some(2000.0));
        c.set_rate(0.5, 2000.0);
        assert_eq!(c.at(3000.0), Some(3500.0));
        c.set_rate(f64::NAN, 3000.0);
        assert_eq!(c.at(4000.0), Some(4500.0), "非法倍速当 1");
    }

    #[test]
    fn rate_is_applied_before_the_first_snapshot() {
        let mut c = VideoClock::new();
        c.set_rate(2.0, 0.0);
        c.sync(0.0, true, 100.0);
        assert_eq!(c.at(600.0), Some(1000.0));
    }

    #[test]
    fn seek_hides_until_the_next_snapshot() {
        let mut c = VideoClock::new();
        c.sync(10_000.0, true, 0.0);
        c.seeked();
        assert_eq!(c.at(10.0), None, "seek 之后不拿旧位置挑句子");
        assert!(!c.playing());
        // 下一个快照就是新位置，哪怕差在阈值内也直接对齐。
        assert!(c.sync(10_050.0, true, 20.0));
        assert_eq!(c.at(20.0), Some(10_050.0));
    }

    #[test]
    fn reset_forgets_the_position_but_keeps_the_rate() {
        let mut c = VideoClock::new();
        c.set_rate(1.5, 0.0);
        c.sync(5000.0, true, 0.0);
        c.reset();
        assert_eq!(c.at(0.0), None);
        c.sync(0.0, true, 0.0);
        assert_eq!(c.at(1000.0), Some(1500.0));
    }

    #[test]
    fn track_and_clock_together_leave_no_stale_cue_after_seek() {
        let t = track();
        let mut c = VideoClock::new();
        c.sync(1500.0, true, 0.0);
        let shown = |c: &VideoClock, now| c.at(now).map(|ms| t.text(&t.active(ms)));
        assert_eq!(shown(&c, 0.0).as_deref(), Some("一"));
        c.seeked();
        assert_eq!(shown(&c, 10.0), None);
        c.sync(5200.0, true, 30.0);
        assert_eq!(shown(&c, 30.0).as_deref(), Some("三"));
    }

    #[test]
    fn still_track_ignores_the_clock() {
        let t = SubtitleTrack::still("\u{FEFF} 现在这句 ");
        assert!(t.is_still());
        assert_eq!(t.len(), 1);
        // 时钟不能用（直播不报进度）时也显示。
        assert_eq!(t.shown(None), vec![0]);
        assert_eq!(t.shown(Some(-5.0)), vec![0]);
        assert_eq!(t.shown(Some(1.0e12)), vec![0]);
        assert_eq!(t.text(&t.shown(None)), "现在这句");
        // 不会自己到点变。
        assert_eq!(t.next_change(0.0), None);
        // 空白：空轨。
        let empty = SubtitleTrack::still(" \n ");
        assert!(empty.is_empty() && !empty.is_still());
        assert!(empty.shown(None).is_empty());
    }

    #[test]
    fn timed_track_needs_the_clock() {
        let t = track();
        assert!(!t.is_still());
        assert!(t.shown(None).is_empty());
        assert_eq!(t.shown(Some(1500.0)), t.active(1500.0));
    }
}
