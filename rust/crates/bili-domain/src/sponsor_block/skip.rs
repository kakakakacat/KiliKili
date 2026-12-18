//! 片段跳过的判定（#387）：哪些片段生效、每条怎么跳、播放到哪一刻做什么。
//!
//! 原先在基线的 `BlockMixin`（`v0.1.0:lib/pages/sponsor_block/block_mixin.dart`），
//! 视频页与音频页共用。换宿主要整段重写，按 AGENTS.md §2 下沉到这里；两个
//! 宿主只做三件事：把设置读出来传进 [`SkipRules`]、按 [`SkipTracker::on_position`]
//! 的结果去 seek / 弹提示、把片段画到进度条上。
//!
//! 行为逐条照搬基线，包括几处看起来像疏漏的地方（下面各函数注明），因为
//! 用户已经习惯了它们，而且这次迁移不是改行为的时机。

use super::{SegmentSource, SkipSegment};

/// 一条片段的跳过方式。
///
/// 这是**本地设置**的取值，封闭，所以收成枚举（与模块文档里「协议里开放的
/// 字段不收枚举」不冲突）。[`Self::code`] 与基线 `SkipType` 的序号一致——
/// 设置里存的就是序号，宿主读出来原样传进来。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipMode {
    /// 每次进入片段都跳。
    AlwaysSkip,
    /// 本次打开视频只跳一次。
    SkipOnce,
    /// 不跳，弹一个「跳过」按钮让用户点。
    SkipManually,
    /// 只在进度条上标出来。
    ShowOnly,
}

impl SkipMode {
    /// 宿主设置里的序号 → 跳过方式。`4`（禁用）与未知值返回 `None`：禁用的
    /// 分类直接不进片段列表，见 [`plan_segments`]。
    #[must_use]
    pub fn from_code(code: u8) -> Option<Self> {
        Some(match code {
            0 => Self::AlwaysSkip,
            1 => Self::SkipOnce,
            2 => Self::SkipManually,
            3 => Self::ShowOnly,
            _ => return None,
        })
    }

    #[must_use]
    pub fn code(self) -> u8 {
        match self {
            Self::AlwaysSkip => 0,
            Self::SkipOnce => 1,
            Self::SkipManually => 2,
            Self::ShowOnly => 3,
        }
    }
}

/// 宿主传进来的跳过设置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkipRules {
    /// 只控制来自空降助手的片段，不影响番剧官方片段。
    pub sponsor_enabled: bool,
    /// 启用的分类及其跳过方式（基线 `Pref.blockSettings` 去掉「禁用」的那些）。
    /// 不在表里的分类——包括服务端新加、客户端还不认识的——一律丢弃。
    pub categories: Vec<(String, SkipMode)>,
    /// 短于这个时长的片段只显示不跳（基线 `Pref.blockLimit`，秒 → 毫秒）。
    pub min_length_ms: i64,
    /// 番剧官方片头片尾的方式（`Pref.pgcSkipType`）。禁用时不给片段，
    /// 否则不看空降助手分类与最短时长。
    pub pgc_mode: Option<SkipMode>,
}

/// 生效的一条片段。
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedSegment {
    pub source: SegmentSource,
    pub uuid: String,
    pub category: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub mode: SkipMode,
}

impl PlannedSegment {
    /// 官方片段没有第三方 UUID，不能参与空降助手投票或上报。
    #[must_use]
    pub fn sponsor_uuid(&self) -> Option<&str> {
        (self.source == SegmentSource::SponsorBlock && !self.uuid.is_empty())
            .then_some(self.uuid.as_str())
    }

    /// 起止相同（`(0, 0)`）表示「整个视频都属于这一类」，例如整片恰饭。基线
    /// 把这种片段的分类名拼进视频标签，进度条上不画、也不跳。
    #[must_use]
    pub fn is_whole_video(&self) -> bool {
        self.start_ms == self.end_ms
    }
}

/// 按设置筛出生效的片段并定下每条的跳过方式。顺序保持接口返回的顺序。
///
/// - 终点早于起点时丢弃。官方片头片尾只看番剧设置（#278）。
/// - 空降助手照旧按启用表过滤；起止相同或短于最短时长时只显示。
#[must_use]
pub fn plan_segments(raw: &[SkipSegment], rules: &SkipRules) -> Vec<PlannedSegment> {
    raw.iter()
        .filter(|s| s.end_ms >= s.start_ms)
        .filter_map(|s| {
            let mode = match s.source {
                SegmentSource::PgcClip if matches!(s.category.as_str(), "intro" | "outro") => {
                    rules.pgc_mode?
                }
                SegmentSource::SponsorBlock if rules.sponsor_enabled => {
                    let (_, mode) = rules.categories.iter().find(|(c, _)| *c == s.category)?;
                    if s.start_ms == s.end_ms
                        || s.end_ms.saturating_sub(s.start_ms) < rules.min_length_ms
                    {
                        SkipMode::ShowOnly
                    } else {
                        *mode
                    }
                }
                _ => return None,
            };
            Some(PlannedSegment {
                source: s.source,
                uuid: s.uuid.clone(),
                category: s.category.clone(),
                start_ms: s.start_ms,
                end_ms: s.end_ms,
                mode,
            })
        })
        .collect()
}

/// 视频总时长：取接口返回的**第一条**片段（过滤前）带的时长，没有就用宿主
/// 给的取流时长。与基线 `list.first.videoDuration ?? timeLength` 一致。
#[must_use]
pub fn video_duration_ms(raw: &[SkipSegment], fallback_ms: Option<i64>) -> Option<f64> {
    #[allow(clippy::cast_precision_loss)]
    raw.first()
        .and_then(|s| s.video_duration_ms)
        .or_else(|| fallback_ms.map(|v| v as f64))
}

/// 进度条上的一段，两端是 `0.0..=1.0` 的比例。下标与 `segments` 一一对应。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProgressMark {
    pub start: f64,
    pub end: f64,
}

/// 每条片段在进度条上的比例，越界夹到 `[0, 1]`。
///
/// 时长缺失或非正时返回空表：基线此时会在 `timeLength!` 处抛异常、被外层
/// catch 吞掉，结果是进度条不画（但连带跳过也没启动）。这里只保留「不画」，
/// 跳过照常——刻意的偏差，后一半在基线里是副作用而不是设计。
#[must_use]
pub fn progress_marks(segments: &[PlannedSegment], duration_ms: Option<f64>) -> Vec<ProgressMark> {
    let Some(duration) = duration_ms.filter(|d| *d > 0.0) else {
        return Vec::new();
    };
    #[allow(clippy::cast_precision_loss)]
    segments
        .iter()
        .map(|s| ProgressMark {
            start: (s.start_ms as f64 / duration).clamp(0.0, 1.0),
            end: (s.end_ms as f64 / duration).clamp(0.0, 1.0),
        })
        .collect()
}

/// [`SkipTracker::on_position`] 要宿主做的事。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PositionAction {
    /// 什么都不做。
    None,
    /// seek 到这条片段的终点，并提示「已跳过」。
    Skip(usize),
    /// 弹出这条片段的手动跳过按钮。
    Prompt(usize),
}

/// 播放过程中的跳过状态：哪些片段这次已经跳过 / 提示过，上次看的是第几秒。
///
/// 宿主直接持有本结构，每收到一次播放位置就调 [`Self::on_position`]。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SkipTracker {
    /// 与片段列表一一对应。
    pub handled: Vec<bool>,
    /// 上次处理的整秒；同一秒内的位置更新直接忽略。
    pub last_sec: Option<i64>,
}

impl SkipTracker {
    #[must_use]
    pub fn new(len: usize) -> Self {
        Self {
            handled: vec![false; len],
            last_sec: None,
        }
    }

    /// 播放位置变化时调用。照搬基线 `_onPosChanged`：
    ///
    /// - 只在整秒变化时判定一次（秒用向下取整，负数不会出现）。
    /// - 按列表顺序找**第一条**包含当前位置的片段，处理后停止。
    /// - 在命中之前经过的「手动跳过」片段，标记清掉，下次进入会再提示；
    ///   命中之后的片段不清——基线 `break` 在前，保持一致。
    pub fn on_position(&mut self, segments: &[PlannedSegment], position_ms: i64) -> PositionAction {
        self.handled.resize(segments.len(), false);
        let sec = position_ms.div_euclid(1000);
        if self.last_sec == Some(sec) {
            return PositionAction::None;
        }
        self.last_sec = Some(sec);
        for (i, s) in segments.iter().enumerate() {
            if position_ms >= s.start_ms && position_ms < s.end_ms {
                return match s.mode {
                    SkipMode::AlwaysSkip => PositionAction::Skip(i),
                    SkipMode::SkipOnce if !self.handled[i] => {
                        self.handled[i] = true;
                        PositionAction::Skip(i)
                    }
                    SkipMode::SkipManually if !self.handled[i] => {
                        self.handled[i] = true;
                        PositionAction::Prompt(i)
                    }
                    _ => PositionAction::None,
                };
            }
            if s.mode == SkipMode::SkipManually {
                self.handled[i] = false;
            }
        }
        PositionAction::None
    }

    /// 起播时从哪里开始：连着开头的可跳片段一口气跳过。照搬基线
    /// `getFirstSegment`：
    ///
    /// - 按起点排序后依次看（基线是**原地**排序，之后 [`Self::on_position`]
    ///   也按排序后的顺序走，所以本函数同样原地重排 `segments` 与标记）。
    /// - 起止相同的跳过不看；起点距当前起播点不足 100ms 的，若是「总是跳过」
    ///   或尚未跳过的「跳过一次」，就把起播点推到它的终点，并记为已跳过。
    /// - 遇到第一条离起播点 ≥100ms 的片段就停。
    ///
    /// 返回新的起播点（没有推动就是 `None`）与被跳过的片段下标（排序后的
    /// 下标，宿主据此提示「已跳过」）。
    pub fn first_segment(
        &mut self,
        segments: &mut [PlannedSegment],
        start_ms: i64,
    ) -> (Option<i64>, Vec<usize>) {
        self.handled.resize(segments.len(), false);
        let mut order: Vec<usize> = (0..segments.len()).collect();
        order.sort_by_key(|&i| segments[i].start_ms);
        let sorted: Vec<PlannedSegment> = order.iter().map(|&i| segments[i].clone()).collect();
        let handled: Vec<bool> = order.iter().map(|&i| self.handled[i]).collect();
        segments.clone_from_slice(&sorted);
        self.handled = handled;

        let mut pos = start_ms;
        let mut skipped = Vec::new();
        for (i, s) in segments.iter().enumerate() {
            if s.start_ms == s.end_ms {
                continue;
            }
            if s.start_ms - pos >= 100 {
                break;
            }
            let skip = match s.mode {
                SkipMode::AlwaysSkip => true,
                SkipMode::SkipOnce => !self.handled[i],
                _ => false,
            };
            if skip {
                skipped.push(i);
                self.handled[i] = true;
                pos = pos.max(s.end_ms);
            }
        }
        ((pos != 0).then_some(pos), skipped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(category: &str, start_ms: i64, end_ms: i64) -> SkipSegment {
        SkipSegment {
            source: SegmentSource::SponsorBlock,
            uuid: format!("{category}-{start_ms}"),
            category: category.to_owned(),
            action_type: Some("skip".to_owned()),
            start_ms,
            end_ms,
            video_duration_ms: None,
            votes: None,
            cid: None,
        }
    }

    fn rules(categories: &[(&str, SkipMode)]) -> SkipRules {
        SkipRules {
            sponsor_enabled: true,
            categories: categories
                .iter()
                .map(|(c, m)| ((*c).to_owned(), *m))
                .collect(),
            min_length_ms: 0,
            pgc_mode: None,
        }
    }

    fn seg(start_ms: i64, end_ms: i64, mode: SkipMode) -> PlannedSegment {
        PlannedSegment {
            source: SegmentSource::SponsorBlock,
            uuid: String::new(),
            category: "sponsor".to_owned(),
            start_ms,
            end_ms,
            mode,
        }
    }

    #[test]
    fn mode_code_matches_baseline_skip_type_index() {
        for code in 0..4 {
            assert_eq!(SkipMode::from_code(code).map(SkipMode::code), Some(code));
        }
        assert_eq!(SkipMode::from_code(4), None, "4 是「禁用」");
    }

    #[test]
    fn plan_drops_unknown_and_reversed_and_demotes_short() {
        let raw = [
            raw("sponsor", 0, 10_000),
            raw("brand_new_category", 0, 10_000),
            raw("intro", 5_000, 4_000),
            raw("outro", 20_000, 20_500),
            raw("sponsor", 0, 0),
        ];
        let mut r = rules(&[
            ("sponsor", SkipMode::AlwaysSkip),
            ("intro", SkipMode::AlwaysSkip),
            ("outro", SkipMode::SkipOnce),
        ]);
        r.min_length_ms = 1_000;
        let planned = plan_segments(&raw, &r);
        let got: Vec<_> = planned.iter().map(|p| (p.start_ms, p.mode)).collect();
        assert_eq!(
            got,
            [
                (0, SkipMode::AlwaysSkip),
                (20_000, SkipMode::ShowOnly),
                (0, SkipMode::ShowOnly),
            ]
        );
        assert!(planned[2].is_whole_video());
    }

    #[test]
    fn official_clips_use_the_episode_setting_independently() {
        let official = |category, start, end| SkipSegment {
            source: SegmentSource::PgcClip,
            ..raw(category, start, end)
        };
        let raw = [
            raw("intro", 0, 500),
            official("intro", 0, 500),
            raw("outro", 1_000, 2_000),
            official("outro", 1_000, 2_000),
            official("sponsor", 4_000, 6_000),
            official("intro", 6_000, 4_000),
        ];
        let mut r = rules(&[("outro", SkipMode::AlwaysSkip)]);
        r.min_length_ms = 10_000;
        r.pgc_mode = Some(SkipMode::SkipOnce);
        let planned = plan_segments(&raw, &r);
        assert_eq!(
            planned.iter().map(|p| p.mode).collect::<Vec<_>>(),
            [SkipMode::SkipOnce, SkipMode::ShowOnly, SkipMode::SkipOnce],
        );
        assert_eq!(planned[0].sponsor_uuid(), None);
        assert!(planned[1].sponsor_uuid().is_some());
        assert_eq!(planned[2].sponsor_uuid(), None);

        r.sponsor_enabled = false;
        let mut planned = plan_segments(&raw, &r);
        assert_eq!(planned.len(), 2);
        let mut tracker = SkipTracker::default();
        assert_eq!(tracker.first_segment(&mut planned, 0).0, Some(500));
        assert_eq!(
            tracker.on_position(&planned, 1_100),
            PositionAction::Skip(1)
        );
        assert_eq!(tracker.on_position(&planned, 600), PositionAction::None);
        assert_eq!(tracker.on_position(&planned, 1_100), PositionAction::None);

        r.pgc_mode = Some(SkipMode::SkipManually);
        let planned = plan_segments(&raw, &r);
        assert_eq!(
            SkipTracker::default().on_position(&planned, 1_100),
            PositionAction::Prompt(1),
        );

        r.pgc_mode = None;
        r.sponsor_enabled = true;
        let planned = plan_segments(&raw, &r);
        assert_eq!(planned.len(), 1);
        assert_eq!(planned[0].source, SegmentSource::SponsorBlock);
    }

    #[test]
    fn duration_prefers_first_raw_segment() {
        let mut a = raw("x", 0, 1);
        a.video_duration_ms = Some(60_000.0);
        assert_eq!(
            video_duration_ms(&[a, raw("y", 0, 1)], Some(1)),
            Some(60_000.0)
        );
        assert_eq!(video_duration_ms(&[raw("y", 0, 1)], Some(5)), Some(5.0));
        assert_eq!(video_duration_ms(&[], None), None);
    }

    #[test]
    fn marks_are_clamped_and_empty_without_duration() {
        let segs = [
            seg(-10, 30_000, SkipMode::SkipOnce),
            seg(50_000, 90_000, SkipMode::SkipOnce),
        ];
        let marks = progress_marks(&segs, Some(60_000.0));
        assert_eq!(
            marks[0],
            ProgressMark {
                start: 0.0,
                end: 0.5
            }
        );
        assert_eq!(marks[1].end, 1.0);
        assert!(progress_marks(&segs, None).is_empty());
        assert!(progress_marks(&segs, Some(0.0)).is_empty());
    }

    #[test]
    fn skip_once_fires_once_always_skip_every_time() {
        let segs = [
            seg(10_000, 20_000, SkipMode::SkipOnce),
            seg(30_000, 40_000, SkipMode::AlwaysSkip),
        ];
        let mut t = SkipTracker::new(segs.len());
        assert_eq!(t.on_position(&segs, 10_100), PositionAction::Skip(0));
        assert_eq!(t.on_position(&segs, 10_900), PositionAction::None, "同一秒");
        assert_eq!(
            t.on_position(&segs, 11_000),
            PositionAction::None,
            "已跳过一次"
        );
        assert_eq!(t.on_position(&segs, 30_000), PositionAction::Skip(1));
        assert_eq!(t.on_position(&segs, 31_000), PositionAction::Skip(1));
        assert_eq!(
            t.on_position(&segs, 40_000),
            PositionAction::None,
            "终点不含"
        );
    }

    #[test]
    fn manual_prompt_rearms_after_leaving() {
        let segs = [
            seg(10_000, 20_000, SkipMode::SkipManually),
            seg(30_000, 40_000, SkipMode::ShowOnly),
        ];
        let mut t = SkipTracker::new(segs.len());
        assert_eq!(t.on_position(&segs, 10_000), PositionAction::Prompt(0));
        assert_eq!(t.on_position(&segs, 11_000), PositionAction::None);
        assert_eq!(t.on_position(&segs, 25_000), PositionAction::None);
        assert_eq!(
            t.on_position(&segs, 12_000),
            PositionAction::Prompt(0),
            "离开后重新提示"
        );
        assert_eq!(t.on_position(&segs, 35_000), PositionAction::None, "仅显示");
    }

    #[test]
    fn first_segment_chains_leading_segments_and_sorts_in_place() {
        let mut segs = vec![
            seg(9_000, 15_000, SkipMode::SkipOnce),
            seg(0, 0, SkipMode::AlwaysSkip),
            seg(50, 9_050, SkipMode::AlwaysSkip),
            seg(16_000, 20_000, SkipMode::AlwaysSkip),
        ];
        let mut t = SkipTracker::new(segs.len());
        let (pos, skipped) = t.first_segment(&mut segs, 0);
        assert_eq!(pos, Some(15_000));
        assert_eq!(skipped, [1, 2], "排序后的下标；(0,0) 不跳");
        assert_eq!(segs[1].start_ms, 50);
        assert_eq!(t.handled, [false, true, true, false]);
        // 跳过一次的那条已记下，播放中再进入不会再跳；总是跳过的照跳。
        assert_eq!(t.on_position(&segs, 9_500), PositionAction::None);
        assert_eq!(t.on_position(&segs, 100), PositionAction::Skip(1));
    }

    #[test]
    fn first_segment_none_when_nothing_at_start() {
        let mut segs = vec![seg(5_000, 6_000, SkipMode::AlwaysSkip)];
        let mut t = SkipTracker::new(1);
        assert_eq!(t.first_segment(&mut segs, 0), (None, vec![]));
        assert_eq!(t.first_segment(&mut segs, 4_950), (Some(6_000), vec![0]));
    }
}
