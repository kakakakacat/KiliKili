//! 首页「番剧」「影视」两个标签的参数与追番时间表的合并规则（issue #343）。
//!
//! 基线写在 Dart 的 `PgcController` 里：按标签写死的 `indexType`、追番列表
//! 的 `type`、时间表查哪几类与前后几天，以及把番剧、国创两条时间表并成一条
//! 的 `_mergeTimelines`。它们都是「协议没规定、但两个宿主必须一致」的决定
//! （AGENTS.md §2），所以放在这里，Flutter 与 Slint 都读这一份。
//!
//! 合并规则原先按 ADR-011 决策二当作「页面决策」留在 Dart；有了第二个宿主
//! 之后那条例外不再成立（两边要同一份合并结果），已在 ADR-011 撤销。

use crate::error::DomainError;
use crate::pgc::TimelineDay;

/// 首页的两个 PGC 标签。两者共用一个页面，只有这里列出的几处取值不同。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PgcHomeTab {
    /// 番剧。
    Bangumi,
    /// 影视。
    Cinema,
}

impl PgcHomeTab {
    /// 推荐网格（「番剧索引」入口）的 `index_type`：影视是 102，番剧不传。
    #[must_use]
    pub const fn index_type(self) -> Option<i64> {
        match self {
            Self::Bangumi => None,
            Self::Cinema => Some(102),
        }
    }

    /// 「最近追番 / 追剧」列表的 `type`（`/x/space/bangumi/follow/list`）：
    /// 番剧 1、影视 2。
    #[must_use]
    pub const fn follow_type(self) -> i64 {
        match self {
            Self::Bangumi => 1,
            Self::Cinema => 2,
        }
    }

    /// 有没有追番时间表。只有番剧有；用户能不能关掉它是宿主的设置项
    /// （Flutter 的 `Pref.showPgcTimeline`），不在这里。
    #[must_use]
    pub const fn has_timeline(self) -> bool {
        matches!(self, Self::Bangumi)
    }
}

/// 追番时间表要查的两类：番剧（1）与国创（4）。顺序有意义：合并时前者
/// 是「左边」，见 [`merge_timelines`]。
pub const TIMELINE_TYPES: [i64; 2] = [1, 4];

/// 时间表查今天之前几天。
pub const TIMELINE_DAYS_BEFORE: i64 = 6;

/// 时间表查今天之后几天。
pub const TIMELINE_DAYS_AFTER: i64 = 6;

/// 把两条时间表按天并成一条：同一天的剧集左边在前、右边在后。
///
/// 对齐规则沿用基线 `TimelineResult.addAll`：**按下标逐天比对，只在
/// `date_ts` 相同（且非空）时才合并**，否则保留左边那天原样；右边多出来的
/// 天丢掉。两次查询的天数理论上一致，但真对不上时错位拼接比少几集更糟。
#[must_use]
pub fn merge_timelines(left: Vec<TimelineDay>, right: Vec<TimelineDay>) -> Vec<TimelineDay> {
    let mut right = right.into_iter();
    left.into_iter()
        .map(|mut day| {
            if let Some(other) = right.next()
                && day.date_ts.is_some()
                && day.date_ts == other.date_ts
            {
                day.episodes.extend(other.episodes);
            }
            day
        })
        .collect()
}

/// 两次时间表请求（[`TIMELINE_TYPES`] 的顺序）的结果合成首页要显示的那一条。
///
/// - 两条都有数据：[`merge_timelines`]；
/// - 只有一条有数据（另一条失败或为空）：用有数据的那条；
/// - 都没有数据：有一条成功就返回空表，两条都失败才返回错误（取左边的）。
///
/// 与基线的两处不同，都是基线的疏漏：基线是 `list1 ?? list2`，于是番剧
/// 成功但为空、国创有数据时显示空表；两条都失败时给的是「成功、无数据」，
/// 页面上那个点击重试的错误态从来走不到。
///
/// # Errors
/// 两条都失败时返回左边的错误。
pub fn combine_timelines(
    left: Result<Vec<TimelineDay>, DomainError>,
    right: Result<Vec<TimelineDay>, DomainError>,
) -> Result<Vec<TimelineDay>, DomainError> {
    match (left, right) {
        (Ok(l), Ok(r)) if !l.is_empty() && !r.is_empty() => Ok(merge_timelines(l, r)),
        (Ok(l), _) if !l.is_empty() => Ok(l),
        (_, Ok(r)) if !r.is_empty() => Ok(r),
        (Ok(l), _) => Ok(l),
        (Err(_), Ok(r)) => Ok(r),
        (Err(e), Err(_)) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pgc::TimelineEpisode;

    fn ep(title: &str) -> TimelineEpisode {
        TimelineEpisode {
            cover: None,
            episode_id: None,
            follow: None,
            pub_index: None,
            pub_time: None,
            season_id: None,
            title: Some(title.to_owned()),
        }
    }

    fn day(ts: Option<i64>, titles: &[&str]) -> TimelineDay {
        TimelineDay {
            date: ts.map(|t| t.to_string()),
            date_ts: ts,
            day_of_week: Some(1),
            episodes: titles.iter().map(|t| ep(t)).collect(),
            is_today: Some(0),
        }
    }

    fn titles(d: &TimelineDay) -> Vec<&str> {
        d.episodes
            .iter()
            .filter_map(|e| e.title.as_deref())
            .collect()
    }

    #[test]
    fn tab_parameters_match_the_baseline() {
        assert_eq!(PgcHomeTab::Bangumi.index_type(), None);
        assert_eq!(PgcHomeTab::Cinema.index_type(), Some(102));
        assert_eq!(PgcHomeTab::Bangumi.follow_type(), 1);
        assert_eq!(PgcHomeTab::Cinema.follow_type(), 2);
        assert!(PgcHomeTab::Bangumi.has_timeline());
        assert!(!PgcHomeTab::Cinema.has_timeline());
        assert_eq!(TIMELINE_TYPES, [1, 4]);
        assert_eq!((TIMELINE_DAYS_BEFORE, TIMELINE_DAYS_AFTER), (6, 6));
    }

    #[test]
    fn same_day_episodes_are_appended_left_first() {
        let out = merge_timelines(
            vec![day(Some(1), &["a"]), day(Some(2), &["b"])],
            vec![day(Some(1), &["x"]), day(Some(2), &["y", "z"])],
        );
        assert_eq!(out.len(), 2);
        assert_eq!(titles(&out[0]), ["a", "x"]);
        assert_eq!(titles(&out[1]), ["b", "y", "z"]);
    }

    #[test]
    fn misaligned_or_missing_dates_keep_the_left_day() {
        let out = merge_timelines(
            vec![
                day(Some(1), &["a"]),
                day(None, &["b"]),
                day(Some(3), &["c"]),
            ],
            vec![day(Some(9), &["x"]), day(None, &["y"])],
        );
        assert_eq!(titles(&out[0]), ["a"], "date_ts 不同不合并");
        assert_eq!(titles(&out[1]), ["b"], "date_ts 都为空也不合并");
        assert_eq!(titles(&out[2]), ["c"], "右边短了，左边原样");
    }

    #[test]
    fn extra_right_days_are_dropped() {
        let out = merge_timelines(
            vec![day(Some(1), &["a"])],
            vec![day(Some(1), &["x"]), day(Some(2), &["y"])],
        );
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn combine_falls_back_to_whichever_side_has_days() {
        let err = || Err(DomainError::new(crate::error::ErrorKind::Network, "断网"));
        let one = || vec![day(Some(1), &["a"])];

        let both = combine_timelines(Ok(one()), Ok(vec![day(Some(1), &["x"])]));
        assert_eq!(both.map(|d| titles(&d[0]).len()).ok(), Some(2));

        assert_eq!(combine_timelines(Ok(one()), err()).ok(), Some(one()));
        assert_eq!(combine_timelines(err(), Ok(one())).ok(), Some(one()));
        assert_eq!(
            combine_timelines(Ok(vec![]), Ok(one())).ok(),
            Some(one()),
            "左边为空、右边有数据时用右边"
        );
        assert_eq!(combine_timelines(Ok(vec![]), err()).ok(), Some(vec![]));
        assert!(combine_timelines(err(), err()).is_err());
    }
}
