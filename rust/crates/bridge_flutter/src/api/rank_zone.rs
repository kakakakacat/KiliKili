//! 分区表的 Dart 导出（#340）。表本身在 `bili_domain::rank_zone`。

use bili_domain::rank_zone::{self as domain, RankSource};
use flutter_rust_bridge::frb;

/// 分区表的一行。`rid` 与 `season_type` 恰有一个非空：前者走视频排行榜，
/// 后者走 PGC 排行榜。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RankZoneInfo {
    pub label: String,
    pub rid: Option<i64>,
    pub season_type: Option<i64>,
    /// 仅 PGC 分区有意义：真走 season 变体，假走 web 变体（传给
    /// `fetch_pgc_rank` 的 `season`）。
    pub pgc_season_api: bool,
    /// PGC 排行榜的统计区间（天），传给 `fetch_pgc_rank` 的 `day`。
    pub pgc_day: i64,
}

/// 分区表，顺序即界面上的顺序。纯查表，同步调用。
#[frb(sync)]
#[must_use]
pub fn rank_zones() -> Vec<RankZoneInfo> {
    domain::ZONES
        .iter()
        .map(|z| {
            let (rid, season_type) = match z.source {
                RankSource::Video { rid } => (Some(rid), None),
                RankSource::Pgc { season_type } => (None, Some(season_type)),
            };
            RankZoneInfo {
                label: z.label.to_owned(),
                rid,
                season_type,
                pgc_season_api: season_type.is_some_and(domain::pgc_rank_uses_season_api),
                pgc_day: domain::PGC_RANK_DAY,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exactly_one_source_per_zone() {
        let zones = rank_zones();
        assert_eq!(zones.len(), 21);
        for z in &zones {
            assert!(z.rid.is_some() ^ z.season_type.is_some(), "{}", z.label);
        }
        let bangumi = zones
            .iter()
            .find(|z| z.label == "番剧")
            .map(|z| z.pgc_season_api);
        assert_eq!(bangumi, Some(false));
    }
}
