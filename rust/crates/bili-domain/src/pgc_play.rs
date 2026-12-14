//! 番剧 / 影视详情播放页的规则（#902，#883 第 1 步）。
//!
//! 对照基线 `v0.1.0:lib/services/rust/pgc_detail_compat.dart`（`findEpisode` 等
//! 扩展方法）与 `v0.1.0:lib/pages/video/introduction/pgc/`（简介面板、分集横条）。
//! 基线把这些写在 Dart 里，换宿主就得重写一遍，按 AGENTS.md §2 搬到这里；
//! 界面上的字面量（「追番」「第N话」……）仍由宿主写，这里只给出选哪一个、
//! 用哪个字段。
//!
//! 详情的数据结构在 [`crate::pgc::PgcSeasonDetail`]。

use crate::pgc::{PgcEpisode, PgcSeasonDetail};

/// 一集在详情里的位置。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EpisodePos {
    /// `None` 是正片；`Some(i)` 是第 `i` 组花絮（`sections[i]`）。
    pub section: Option<usize>,
    /// 在那一组里的下标。
    pub index: usize,
}

/// 某一组分集：正片或第 `section` 组花絮。下标越界给空。
#[must_use]
pub fn episodes(detail: &PgcSeasonDetail, section: Option<usize>) -> &[PgcEpisode] {
    match section {
        None => &detail.episodes,
        Some(i) => detail
            .sections
            .get(i)
            .map_or(&[][..], |s| s.episodes.as_slice()),
    }
}

/// 按位置取一集。
#[must_use]
pub fn episode_at(detail: &PgcSeasonDetail, pos: EpisodePos) -> Option<&PgcEpisode> {
    episodes(detail, pos.section).get(pos.index)
}

/// 定位要播的那一集（基线 `PgcSeasonDetailX.findEpisode`），回退顺序逐条照搬：
///
/// 1. 不给 `ep_id` 时用上次看到的那一集（`user_status.progress.last_ep_id`）；
/// 2. 仍然没有，就取正片第一集，正片为空再取第一组花絮的第一集；
/// 3. 给了 `ep_id` 但正片与花絮里都找不到，**同样**回退到第 2 步——这不是
///    遗漏：`ep_id` 可能来自一条已经下架的分享链接，此时打开第一集比停在
///    空白页合理。
///
/// 返回 `None` 只有一种情况：正片与第一组花絮都是空的（基线提示「剧集为空」）。
#[must_use]
pub fn find_episode(detail: &PgcSeasonDetail, ep_id: Option<i64>) -> Option<EpisodePos> {
    let ep_id = ep_id.or_else(|| detail.user_status.as_ref().and_then(|u| u.last_ep_id));
    if let Some(ep_id) = ep_id {
        if let Some(index) = detail.episodes.iter().position(|e| e.ep_id == Some(ep_id)) {
            return Some(EpisodePos {
                section: None,
                index,
            });
        }
        for (s, section) in detail.sections.iter().enumerate() {
            if let Some(index) = section.episodes.iter().position(|e| e.ep_id == Some(ep_id)) {
                return Some(EpisodePos {
                    section: Some(s),
                    index,
                });
            }
        }
    }
    first_available(detail)
}

/// 课程（#919，基线 `PageUtils.viewPugv`）定位哪一讲：给了 `aid` 按 aid 找；否则
/// 按 `ep_id ?? 上次看到的` 找分集 id；都找不到播第一讲。课程没有花絮。没有
/// 分集时 `None`（基线提示「资源加载失败」）。
#[must_use]
pub fn find_pugv_episode(
    detail: &PgcSeasonDetail,
    aid: Option<i64>,
    ep_id: Option<i64>,
) -> Option<EpisodePos> {
    if detail.episodes.is_empty() {
        return None;
    }
    let found = if let Some(aid) = aid {
        detail.episodes.iter().position(|e| e.aid == Some(aid))
    } else {
        ep_id
            .or_else(|| detail.user_status.as_ref().and_then(|u| u.last_ep_id))
            .and_then(|id| {
                detail
                    .episodes
                    .iter()
                    .position(|e| e.id.or(e.ep_id) == Some(id))
            })
    };
    Some(EpisodePos {
        section: None,
        index: found.unwrap_or(0),
    })
}

fn first_available(detail: &PgcSeasonDetail) -> Option<EpisodePos> {
    if !detail.episodes.is_empty() {
        return Some(EpisodePos {
            section: None,
            index: 0,
        });
    }
    detail
        .sections
        .first()
        .filter(|s| !s.episodes.is_empty())
        .map(|_| EpisodePos {
            section: Some(0),
            index: 0,
        })
}

/// 多季切换条要不要出（基线 `hasSeasons`：**多于一季**才出，只有本季时不出）。
#[must_use]
pub fn has_seasons(detail: &PgcSeasonDetail) -> bool {
    detail.seasons.len() > 1
}

/// 多季切换条上当前是第几季（基线 `seasons.indexWhere(seasonId)`）。找不到
/// 为 `None`（基线 -1，不高亮任何一项）。
#[must_use]
pub fn season_index(detail: &PgcSeasonDetail, season_id: i64) -> Option<usize> {
    detail
        .seasons
        .iter()
        .position(|s| s.season_id == Some(season_id))
}

/// 追番按钮上的名词（基线 `pgcType`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FollowNoun {
    /// 「追番」：番剧（`type` 1）与国创（`type` 4）。
    Bangumi,
    /// 「追剧」：电影、纪录片、电视剧、综艺等其余类型。
    Drama,
}

/// 按季度的 `type` 选「追番」还是「追剧」。缺 `type` 按追剧（基线同：
/// `kind == 1 || kind == 4` 不成立）。
#[must_use]
pub const fn follow_noun(kind: Option<i64>) -> FollowNoun {
    match kind {
        Some(1 | 4) => FollowNoun::Bangumi,
        _ => FollowNoun::Drama,
    }
}

/// 分集卡第一行（基线 `item.title ?? '第${index + 1}话'`）：没有 `title`
/// 时给 `None`，宿主按 `index + 1` 写「第N话」。空串算有（基线 `??` 只认 null）。
#[must_use]
pub fn episode_title(ep: &PgcEpisode) -> Option<&str> {
    ep.title.as_deref()
}

/// 分集卡第二行（基线：`long_title` 非空才有这一行）。
#[must_use]
pub fn episode_subtitle(ep: &PgcEpisode) -> Option<&str> {
    ep.long_title.as_deref().filter(|t| !t.is_empty())
}

/// 横条标题行的「正在播放：…」（基线 `longTitle ?? title`，只认 null）。
#[must_use]
pub fn playing_title(ep: &PgcEpisode) -> Option<&str> {
    ep.long_title.as_deref().or(ep.title.as_deref())
}

/// 分集横条标题行右侧那句（基线 `EpisodePanel` 的按钮文字）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateLabel {
    /// 连载中：「连载中，更新至第N话」（`numeric`）或「连载中，更新至{title}」。
    Serial { title: String, numeric: bool },
    /// 原样显示 `new_ep.desc`（已完结等）。
    Desc(String),
    /// 什么都没给：「查看全部」。
    ViewAll,
}

/// 基线：`new_ep.desc` 含「连载」时写「连载中，更新至…」——`new_ep.title`
/// 是纯数字就写成「第N话」；否则原样显示 `desc`，没有 `desc` 显示「查看全部」。
///
/// 基线在连载分支里对 `new_ep.title` 用了 `!`，缺失会抛；这里缺失时退回原样
/// 显示 `desc`，不让一个字段缺失把整块弄崩。
#[must_use]
pub fn update_label(new_ep_desc: Option<&str>, new_ep_title: Option<&str>) -> UpdateLabel {
    match (new_ep_desc, new_ep_title) {
        (Some(desc), Some(title)) if desc.contains("连载") => UpdateLabel::Serial {
            title: title.to_owned(),
            numeric: is_numeric(title),
        },
        (Some(desc), _) => UpdateLabel::Desc(desc.to_owned()),
        (None, _) => UpdateLabel::ViewAll,
    }
}

/// 基线 `Utils.isStringNumeric`：能按数字解析（`num.tryParse`）。
fn is_numeric(s: &str) -> bool {
    let s = s.trim();
    !s.is_empty() && s.parse::<f64>().is_ok_and(f64::is_finite)
}

/// 分集角标「会员」（基线 `item.badge == '会员'`）。
const VIP_BADGE: &str = "会员";

/// 点一集时要不要提示「需要大会员」（基线：角标是「会员」且取流账号不是
/// 大会员）。只是提示，照样换集——基线同，试看由取流结果决定。
#[must_use]
pub fn needs_vip_hint(ep: &PgcEpisode, is_vip: bool) -> bool {
    !is_vip && ep.badge.as_deref() == Some(VIP_BADGE)
}

/// 取流账号是不是大会员（基线 `Accounts.isVideoVip`：取流账号就是主账号时看
/// 主账号的大会员，另设了取流账号时一律当作是）。`main` / `video` 是两个账号的
/// mid，没登录为 `None`。
#[must_use]
pub fn video_vip(main: Option<i64>, video: Option<i64>, main_vip: bool) -> bool {
    if main == video { main_vip } else { true }
}

/// 番剧分享至动态的 `dyn_type`（基线 PGC `actionShareVideo`：番剧 4097、电影
/// 4098、纪录片 4101、国创 4100、电视剧 / 综艺 4099，其余 -1）。
#[must_use]
pub fn repost_dyn_type(kind: Option<i64>) -> i64 {
    match kind {
        Some(1) => 4097,
        Some(2) => 4098,
        Some(3) => 4101,
        Some(4) => 4100,
        Some(5 | 7) => 4099,
        _ => -1,
    }
}

/// 分集角标的配色档（基线 `EpisodePanel`：「会员」是大会员图标，「限免」用
/// 限免色，「预告」用次要色，其余用主色）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadgeTone {
    Vip,
    Free,
    Trailer,
    Accent,
}

/// 角标文字 → 配色档；没有角标为 `None`。
#[must_use]
pub fn badge_tone(badge: Option<&str>) -> Option<BadgeTone> {
    match badge.filter(|b| !b.is_empty())? {
        VIP_BADGE => Some(BadgeTone::Vip),
        "限免" => Some(BadgeTone::Free),
        "预告" => Some(BadgeTone::Trailer),
        _ => Some(BadgeTone::Accent),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pgc::{PgcSeasonBrief, PgcSection, PgcUserStatus};

    fn ep(ep_id: i64) -> PgcEpisode {
        PgcEpisode {
            id: None,
            aid: Some(ep_id * 10),
            cid: Some(ep_id * 100),
            ep_id: Some(ep_id),
            bvid: None,
            badge: None,
            title: None,
            cover: None,
            width: None,
            height: None,
            duration: None,
            from: None,
            link: None,
            long_title: None,
            pub_time: None,
            share_copy: None,
            share_url: None,
            show_title: None,
            play: None,
        }
    }

    fn detail(main: &[i64], sections: &[&[i64]], last: Option<i64>) -> PgcSeasonDetail {
        PgcSeasonDetail {
            actors: None,
            areas: Vec::new(),
            cover: None,
            episodes: main.iter().copied().map(ep).collect(),
            evaluate: None,
            media_id: None,
            new_ep_desc: None,
            new_ep_title: None,
            pub_time_show: None,
            rating_score: None,
            season_id: Some(1),
            season_title: None,
            sections: sections
                .iter()
                .map(|s| PgcSection {
                    title: None,
                    episodes: s.iter().copied().map(ep).collect(),
                })
                .collect(),
            stat: None,
            subtitle: None,
            title: None,
            kind: None,
            up: None,
            user_status: last.map(|l| PgcUserStatus {
                favored: None,
                last_ep_id: Some(l),
            }),
            cooperators: Vec::new(),
            brief_images: Vec::new(),
            seasons: Vec::new(),
        }
    }

    const fn main(index: usize) -> Option<EpisodePos> {
        Some(EpisodePos {
            section: None,
            index,
        })
    }

    #[test]
    fn finds_the_given_episode_in_main_then_sections() {
        let d = detail(&[1, 2, 3], &[&[7, 8]], None);
        assert_eq!(find_episode(&d, Some(2)), main(1));
        assert_eq!(
            find_episode(&d, Some(8)),
            Some(EpisodePos {
                section: Some(0),
                index: 1
            })
        );
    }

    #[test]
    fn without_ep_id_uses_last_watched() {
        let d = detail(&[1, 2, 3], &[], Some(3));
        assert_eq!(find_episode(&d, None), main(2));
        // 给了 ep_id 就不看进度。
        assert_eq!(find_episode(&d, Some(1)), main(0));
    }

    #[test]
    fn unknown_ep_falls_back_to_first() {
        let d = detail(&[1, 2], &[&[7]], Some(9));
        assert_eq!(find_episode(&d, Some(404)), main(0));
        assert_eq!(find_episode(&d, None), main(0));
    }

    #[test]
    fn empty_main_falls_back_to_first_section() {
        let d = detail(&[], &[&[7, 8]], None);
        assert_eq!(
            find_episode(&d, None),
            Some(EpisodePos {
                section: Some(0),
                index: 0
            })
        );
        assert_eq!(find_episode(&detail(&[], &[], None), None), None);
        assert_eq!(find_episode(&detail(&[], &[&[]], None), None), None);
    }

    #[test]
    fn episodes_by_section() {
        let d = detail(&[1], &[&[7, 8]], None);
        assert_eq!(episodes(&d, None).len(), 1);
        assert_eq!(episodes(&d, Some(0)).len(), 2);
        assert!(episodes(&d, Some(5)).is_empty());
        let pos = EpisodePos {
            section: Some(0),
            index: 1,
        };
        assert_eq!(episode_at(&d, pos).and_then(|e| e.ep_id), Some(8));
    }

    #[test]
    fn seasons_strip_needs_more_than_one() {
        let mut d = detail(&[1], &[], None);
        let brief = |id| PgcSeasonBrief {
            media_id: None,
            season_id: Some(id),
            season_title: None,
        };
        d.seasons = vec![brief(1)];
        assert!(!has_seasons(&d));
        d.seasons.push(brief(2));
        assert!(has_seasons(&d));
        assert_eq!(season_index(&d, 2), Some(1));
        assert_eq!(season_index(&d, 3), None);
    }

    #[test]
    fn follow_noun_by_type() {
        assert_eq!(follow_noun(Some(1)), FollowNoun::Bangumi);
        assert_eq!(follow_noun(Some(4)), FollowNoun::Bangumi);
        for k in [Some(2), Some(3), Some(5), Some(7), None] {
            assert_eq!(follow_noun(k), FollowNoun::Drama);
        }
    }

    #[test]
    fn titles_fall_back_like_the_baseline() {
        let mut e = ep(1);
        assert_eq!(episode_title(&e), None);
        assert_eq!(playing_title(&e), None);
        e.title = Some("3".into());
        assert_eq!(playing_title(&e), Some("3"));
        assert_eq!(episode_subtitle(&e), None);
        e.long_title = Some(String::new());
        assert_eq!(episode_subtitle(&e), None, "空的长标题不占第二行");
        // `??` 只认 null：空串的长标题照样顶掉 title。
        assert_eq!(playing_title(&e), Some(""));
        e.long_title = Some("重逢".into());
        assert_eq!(episode_subtitle(&e), Some("重逢"));
        assert_eq!(playing_title(&e), Some("重逢"));
    }

    #[test]
    fn update_label_cases() {
        assert_eq!(
            update_label(Some("连载中, 每周六更新"), Some("12")),
            UpdateLabel::Serial {
                title: "12".into(),
                numeric: true
            }
        );
        assert_eq!(
            update_label(Some("连载中"), Some("SP")),
            UpdateLabel::Serial {
                title: "SP".into(),
                numeric: false
            }
        );
        assert_eq!(
            update_label(Some("已完结, 全12话"), Some("12")),
            UpdateLabel::Desc("已完结, 全12话".into())
        );
        assert_eq!(
            update_label(Some("连载中"), None),
            UpdateLabel::Desc("连载中".into())
        );
        assert_eq!(update_label(None, Some("3")), UpdateLabel::ViewAll);
    }

    #[test]
    fn vip_hint_only_for_vip_badge_when_not_vip() {
        let mut e = ep(1);
        assert!(!needs_vip_hint(&e, false));
        e.badge = Some("会员".into());
        assert!(needs_vip_hint(&e, false));
        assert!(!needs_vip_hint(&e, true));
        e.badge = Some("限免".into());
        assert!(!needs_vip_hint(&e, false));
    }

    #[test]
    fn badge_tones() {
        assert_eq!(badge_tone(None), None);
        assert_eq!(badge_tone(Some("")), None);
        assert_eq!(badge_tone(Some("会员")), Some(BadgeTone::Vip));
        assert_eq!(badge_tone(Some("限免")), Some(BadgeTone::Free));
        assert_eq!(badge_tone(Some("预告")), Some(BadgeTone::Trailer));
        assert_eq!(badge_tone(Some("独家")), Some(BadgeTone::Accent));
    }

    #[test]
    fn video_vip_follows_the_main_account_only_when_shared() {
        assert!(video_vip(Some(1), Some(1), true));
        assert!(!video_vip(Some(1), Some(1), false));
        assert!(!video_vip(None, None, false));
        assert!(video_vip(Some(1), Some(2), false));
    }

    #[test]
    fn repost_dyn_type_table() {
        assert_eq!(repost_dyn_type(Some(1)), 4097);
        assert_eq!(repost_dyn_type(Some(2)), 4098);
        assert_eq!(repost_dyn_type(Some(3)), 4101);
        assert_eq!(repost_dyn_type(Some(4)), 4100);
        assert_eq!(repost_dyn_type(Some(5)), 4099);
        assert_eq!(repost_dyn_type(Some(7)), 4099);
        assert_eq!(repost_dyn_type(Some(6)), -1);
        assert_eq!(repost_dyn_type(None), -1);
    }

    #[test]
    fn pugv_episode_by_aid_then_ep_then_first() {
        let d = detail(&[1, 2, 3], &[], Some(3));
        // ep(n) 的 aid 是 n*10。
        assert_eq!(
            find_pugv_episode(&d, Some(20), Some(3)).map(|p| p.index),
            Some(1)
        );
        // 给了 aid 却找不到：第一讲（基线不再看 ep_id）。
        assert_eq!(
            find_pugv_episode(&d, Some(99), Some(3)).map(|p| p.index),
            Some(0)
        );
        assert_eq!(
            find_pugv_episode(&d, None, Some(2)).map(|p| p.index),
            Some(1)
        );
        // 没给：上次看到的。
        assert_eq!(find_pugv_episode(&d, None, None).map(|p| p.index), Some(2));
        assert_eq!(find_pugv_episode(&detail(&[], &[], None), None, None), None);
    }
}
