//! 空间头部三个榜的判定（#467，EPIC #352 模块 6）：充电排行、大航海舰队与
//! 粉丝勋章墙。
//!
//! 两个宿主（Flutter `UpowerRankPage` / `MemberGuard` / `MedalWall` 与 Slint
//! `space_rank`）共用；接口在 `bili_api::space::{fetch_upower_rank,
//! fetch_member_guard}` 与 `bili_api::live::fetch_medal_wall`。这里只放「显示
//! 哪些档位、什么时候到底、前三名怎么拆、头像框用哪张、点了去哪」这类判定，
//! 颜色与排版留给宿主。

use crate::live::LiveMedalWallItem;
use crate::space::{GuardItem, MemberGuardPage, UpowerLevel, UpowerRank};

// ------------------------------------------------------------------ 充电排行

/// 充电排行每页条数（基线 `RustSpace.upowerRank` 的 `pageSize = 100`）。
///
/// 基线只取第一页（`getDataList` 里直接 `isEnd = true`），所以这也是一个
/// 档位最多显示的人数。
pub const UPOWER_RANK_PAGE_SIZE: i64 = 100;

/// 档位标签条上的档位（基线 `UpowerRankController.getDataList`）。
///
/// 只有不指定档位（`requested == None`）取回来的那一页才带 `level_info`，
/// 且多于一个档位才显示标签条；否则返回空。第 0 个标签显示的是这次取到的
/// 列表本身（基线 `tabBarView` 的第一页就是外层页面），其余各标签按自己的
/// `privilege_type` 另取。
#[must_use]
pub fn upower_rank_tabs(rank: &UpowerRank, requested: Option<i64>) -> &[UpowerLevel] {
    if requested.is_none() && rank.levels.len() > 1 {
        &rank.levels
    } else {
        &[]
    }
}

/// 档位标签上的字：「名字(人数)」，人数缺省为 0（基线
/// `'${e.name!}(${e.memberTotal ?? 0})'`）。
#[must_use]
pub fn upower_rank_tab_label(level: &UpowerLevel) -> String {
    format!(
        "{}({})",
        level.name.as_deref().unwrap_or_default(),
        level.member_total.unwrap_or(0)
    )
}

// ------------------------------------------------------------------ 大航海

/// 大航海名单每页条数（基线 `RustSpace.memberGuard` 的 `pageSize = 20`）。
pub const GUARD_PAGE_SIZE: i64 = 20;

/// 这一页之后还有没有（基线 `hasMore != 1` 即到底）。
#[must_use]
pub fn guard_is_end(page: &MemberGuardPage) -> bool {
    page.has_more != Some(1)
}

/// 第一页的前三名单独摆在顶上（基线 `customHandleResponse` 刷新时
/// `tops = list.take(3)`、再从列表里删掉）。返回前三名，`items` 留下其余的。
/// 只在第一页调。
#[must_use]
pub fn guard_split_tops(items: &mut Vec<GuardItem>) -> Vec<GuardItem> {
    let n = items.len().min(3);
    items.drain(..n).collect()
}

/// 舰长 / 提督 / 总督的头像框（基线 `BiliUtils.liveGuardPendant`）。等级缺省
/// 按舰长（基线 `item.guardLevel ?? 3`），不认识的等级不画框。
#[must_use]
pub fn guard_pendant(guard_level: Option<i64>) -> Option<&'static str> {
    match guard_level.unwrap_or(3) {
        1 => Some("https://i0.hdslb.com/bfs/live/a454275dea465ac15a03f121f0d7edaf96e30bcf.png"),
        2 => Some("https://i0.hdslb.com/bfs/live/3b46129e796df42ec7356fcba77c8a79d47db682.png"),
        3 => Some("https://i0.hdslb.com/bfs/live/80f732943cc3367029df65e267960d56736a82ee.png"),
        _ => None,
    }
}

// ------------------------------------------------------------------ 勋章墙

/// 勋章墙那一行的主播正在直播（`live_status == 1`）。
#[must_use]
pub fn medal_wall_living(item: &LiveMedalWallItem) -> bool {
    item.live_status == Some(1)
}

/// 勋章墙那一行正佩戴着（`wearing_status == 1`，右侧「佩戴中」）。
#[must_use]
pub fn medal_wall_wearing(item: &LiveMedalWallItem) -> bool {
    item.wearing_status == Some(1)
}

/// 头像上的认证角标（基线 `PendantAvatar.officialType`）：`official` 1 → 0
/// 个人、2 → 1 机构，其余不画。
#[must_use]
pub fn medal_wall_official_type(item: &LiveMedalWallItem) -> Option<i64> {
    match item.official {
        Some(1) => Some(0),
        Some(2) => Some(1),
        _ => None,
    }
}

/// 点勋章墙的一行去哪（基线 `MedalWall` 的 `onTap`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MedalWallOpen {
    /// 正在直播：按 `link` 走站内路由（进直播间）。
    Link(String),
    /// 进勋章主播的空间（`medal.ruid`）。
    Space(i64),
    /// 什么都没有，点了不响应。
    None,
}

/// 点整行：直播中进直播间，否则进主播空间。直播中时点头像也进空间，见
/// [`medal_wall_avatar_open`]。
#[must_use]
pub fn medal_wall_open(item: &LiveMedalWallItem) -> MedalWallOpen {
    if medal_wall_living(item)
        && let Some(link) = item.link.as_ref().filter(|l| !l.is_empty())
    {
        return MedalWallOpen::Link(link.clone());
    }
    medal_wall_avatar_open(item)
}

/// 点头像：进勋章主播的空间。
#[must_use]
pub fn medal_wall_avatar_open(item: &LiveMedalWallItem) -> MedalWallOpen {
    match item.medal.as_ref().and_then(|m| m.ruid) {
        Some(ruid) if ruid > 0 => MedalWallOpen::Space(ruid),
        _ => MedalWallOpen::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::LiveMedal;

    fn level(t: i64, name: &str, total: Option<i64>) -> UpowerLevel {
        UpowerLevel {
            privilege_type: Some(t),
            name: Some(name.to_owned()),
            member_total: total,
        }
    }

    #[test]
    fn upower_tabs_only_for_the_unfiltered_page_with_several_levels() {
        let rank = UpowerRank {
            levels: vec![level(10, "全部", Some(3)), level(20, "高档", None)],
            ..UpowerRank::default()
        };
        assert_eq!(upower_rank_tabs(&rank, None).len(), 2);
        assert!(upower_rank_tabs(&rank, Some(20)).is_empty());
        let one = UpowerRank {
            levels: vec![level(10, "全部", Some(3))],
            ..UpowerRank::default()
        };
        assert!(upower_rank_tabs(&one, None).is_empty());
        assert_eq!(upower_rank_tab_label(&rank.levels[0]), "全部(3)");
        assert_eq!(upower_rank_tab_label(&rank.levels[1]), "高档(0)");
    }

    #[test]
    fn guard_paging_and_tops() {
        let page = |has_more| MemberGuardPage {
            has_more,
            items: Vec::new(),
        };
        assert!(!guard_is_end(&page(Some(1))));
        assert!(guard_is_end(&page(Some(0))));
        assert!(guard_is_end(&page(None)));

        let mk = |uid| GuardItem {
            uid: Some(uid),
            ..GuardItem::default()
        };
        let mut items: Vec<_> = (1..=5).map(mk).collect();
        let tops = guard_split_tops(&mut items);
        assert_eq!(
            tops.iter().map(|g| g.uid).collect::<Vec<_>>(),
            [Some(1), Some(2), Some(3)]
        );
        assert_eq!(
            items.iter().map(|g| g.uid).collect::<Vec<_>>(),
            [Some(4), Some(5)]
        );
        let mut two: Vec<_> = (1..=2).map(mk).collect();
        assert_eq!(guard_split_tops(&mut two).len(), 2);
        assert!(two.is_empty());
    }

    #[test]
    fn guard_pendants_default_to_captain() {
        assert!(guard_pendant(Some(1)).is_some_and(|u| u.contains("a454275d")));
        assert!(guard_pendant(Some(2)).is_some_and(|u| u.contains("3b46129e")));
        assert_eq!(guard_pendant(None), guard_pendant(Some(3)));
        assert_eq!(guard_pendant(Some(9)), None);
    }

    fn wall_item(live: Option<i64>, link: Option<&str>, ruid: Option<i64>) -> LiveMedalWallItem {
        LiveMedalWallItem {
            wearing_status: Some(1),
            target_name: None,
            target_icon: None,
            link: link.map(str::to_owned),
            live_status: live,
            official: Some(2),
            medal: Some(LiveMedal {
                name: None,
                level: None,
                id: None,
                ruid,
                color_start: None,
                color_text: None,
            }),
        }
    }

    #[test]
    fn medal_wall_rows() {
        let living = wall_item(Some(1), Some("https://live.bilibili.com/1"), Some(9));
        assert!(medal_wall_living(&living));
        assert!(medal_wall_wearing(&living));
        assert_eq!(medal_wall_official_type(&living), Some(1));
        assert_eq!(
            medal_wall_open(&living),
            MedalWallOpen::Link("https://live.bilibili.com/1".to_owned())
        );
        assert_eq!(medal_wall_avatar_open(&living), MedalWallOpen::Space(9));

        let idle = wall_item(Some(0), Some("https://live.bilibili.com/1"), Some(9));
        assert_eq!(medal_wall_open(&idle), MedalWallOpen::Space(9));
        let nothing = wall_item(None, None, None);
        assert_eq!(medal_wall_open(&nothing), MedalWallOpen::None);
        assert_eq!(
            medal_wall_official_type(&LiveMedalWallItem {
                official: Some(0),
                ..nothing
            }),
            None
        );
    }
}
