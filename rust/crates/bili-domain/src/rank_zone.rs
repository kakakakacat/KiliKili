//! 首页「分区」标签的分区表（issue #340）。
//!
//! 基线是 Dart 的 `RankType` 枚举（`lib/models/common/rank_type.dart`）：
//! 21 个分区，每个要么是视频排行榜的 `rid`，要么是 PGC 排行榜的
//! `season_type`。它是「协议没规定、但两个宿主必须一致」的查表（AGENTS.md
//! §2），所以放在这里，Flutter 与 Slint 都读这一份。
//!
//! 名称随表一起放：它们和 id 一一对应，拆开就得在两个宿主里各维护一份
//! 「第 n 个分区叫什么」，那正是这张表要消掉的东西。

/// 一个分区从哪个排行榜取数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RankSource {
    /// 视频排行榜（`/x/web-interface/ranking/v2`），按 `rid` 分区；全站是 0。
    Video { rid: i64 },
    /// PGC 排行榜，按 `season_type` 分区。
    Pgc { season_type: i64 },
}

/// 分区表的一行。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RankZone {
    pub label: &'static str,
    pub source: RankSource,
}

const fn video(label: &'static str, rid: i64) -> RankZone {
    RankZone {
        label,
        source: RankSource::Video { rid },
    }
}

const fn pgc(label: &'static str, season_type: i64) -> RankZone {
    RankZone {
        label,
        source: RankSource::Pgc { season_type },
    }
}

/// 分区表，顺序即界面上的顺序。
pub const ZONES: [RankZone; 21] = [
    video("全站", 0),
    pgc("番剧", 1),
    pgc("国创", 4),
    video("动画", 1005),
    video("音乐", 1003),
    video("舞蹈", 1004),
    video("游戏", 1008),
    video("知识", 1010),
    video("科技", 1012),
    video("运动", 1018),
    video("汽车", 1013),
    video("美食", 1020),
    video("动物", 1024),
    video("鬼畜", 1007),
    video("时尚", 1014),
    video("娱乐", 1002),
    video("影视", 1001),
    pgc("记录", 3),
    pgc("电影", 2),
    pgc("剧集", 5),
    pgc("综艺", 7),
];

/// PGC 排行榜走哪条接口：番剧（`season_type == 1`）走
/// `/pgc/web/rank/list`，其余走 `/pgc/season/rank/web/list`。
///
/// 基线写在 `ZoneController.customGetData` 里（`season: seasonType != 1`）。
/// 两条接口的载荷键不同（`result` / `data`），选错了解析就是空列表。
#[must_use]
pub const fn pgc_rank_uses_season_api(season_type: i64) -> bool {
    season_type != 1
}

/// PGC 排行榜的统计区间（天）。基线 `RustPgc.rank` 的默认值，
/// 分区页从来不传别的值。
pub const PGC_RANK_DAY: i64 = 3;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_matches_the_dart_baseline() {
        // 逐行对照 `RankType`（基线，迁移前的 rank_type.dart）。
        let got: Vec<(&str, RankSource)> = ZONES.iter().map(|z| (z.label, z.source)).collect();
        let v = |rid| RankSource::Video { rid };
        let p = |season_type| RankSource::Pgc { season_type };
        assert_eq!(
            got,
            vec![
                ("全站", v(0)),
                ("番剧", p(1)),
                ("国创", p(4)),
                ("动画", v(1005)),
                ("音乐", v(1003)),
                ("舞蹈", v(1004)),
                ("游戏", v(1008)),
                ("知识", v(1010)),
                ("科技", v(1012)),
                ("运动", v(1018)),
                ("汽车", v(1013)),
                ("美食", v(1020)),
                ("动物", v(1024)),
                ("鬼畜", v(1007)),
                ("时尚", v(1014)),
                ("娱乐", v(1002)),
                ("影视", v(1001)),
                ("记录", p(3)),
                ("电影", p(2)),
                ("剧集", p(5)),
                ("综艺", p(7)),
            ]
        );
    }

    #[test]
    fn only_bangumi_uses_the_web_rank_api() {
        assert!(!pgc_rank_uses_season_api(1));
        for t in [2, 3, 4, 5, 7] {
            assert!(pgc_rank_uses_season_api(t), "season_type {t}");
        }
    }

    #[test]
    fn zones_are_unique() {
        // Flutter 用 `rid` + `seasonType` 拼成 GetX 的 tag，重了两个分区会
        // 共用一个控制器。
        for (i, a) in ZONES.iter().enumerate() {
            for b in &ZONES[i + 1..] {
                assert_ne!(a.source, b.source, "{} / {}", a.label, b.label);
            }
        }
    }
}
