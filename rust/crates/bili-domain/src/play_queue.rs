//! 「播放全部」与上一集 / 下一集的判定（#433），两个宿主共用。
//!
//! 基线（Flutter `UgcIntroController.nextPlay/prevPlay` 与
//! `VideoDetailController.getMediaList`）里这几段都是 Dart：
//!
//! - **播放列表翻页**：第一页从哪条开始（「继续播放」从点的那条起、带上它），
//!   往后 / 往前翻用列表两端那条的 `aid` 与 `type` 当游标，倒序时从头重取，
//!   已到服务端总数就不再翻。见 [`media_list_page`]。
//! - **下一集 / 上一集是谁**：分 P → 播放全部列表 → 合集，逐层找；当前层走到头
//!   且是分 P 时跳到下一层；跳过没有 cid 的条目；按「播放顺序」设置决定列表到头
//!   时停住、回到开头还是去播相关推荐。见 [`next_episode`] / [`prev_episode`]。
//!
//! 宿主只负责把三层的 cid 列表交进来、按结果去换集 / 加载下一页。

/// 播完之后怎么办（基线 `PlayRepeat`，顺序与它的下标一致，存储用下标）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayRepeat {
    /// 播完暂停（基线默认）。
    #[default]
    Pause,
    /// 顺序播放：到列表末尾停住。
    ListOrder,
    /// 单个循环。
    SingleCycle,
    /// 列表循环：到末尾回到开头。
    ListCycle,
    /// 自动连播：列表到头后播相关推荐。
    AutoPlayRelated,
}

impl PlayRepeat {
    pub const ALL: [Self; 5] = [
        Self::Pause,
        Self::ListOrder,
        Self::SingleCycle,
        Self::ListCycle,
        Self::AutoPlayRelated,
    ];

    /// 按存储的下标取；越界回到默认（播完暂停）。
    #[must_use]
    pub fn from_index(i: i64) -> Self {
        usize::try_from(i)
            .ok()
            .and_then(|i| Self::ALL.get(i).copied())
            .unwrap_or_default()
    }

    #[must_use]
    pub fn index(self) -> i64 {
        Self::ALL
            .iter()
            .position(|r| *r == self)
            .and_then(|i| i64::try_from(i).ok())
            .unwrap_or(0)
    }

    /// 播完时要不要去找下一集（基线 `onComplete`：单个循环自己重播，播完暂停
    /// 什么都不做，其余三种调 `nextPlay`）。
    #[must_use]
    pub fn advances_on_end(self) -> bool {
        matches!(
            self,
            Self::ListOrder | Self::ListCycle | Self::AutoPlayRelated
        )
    }
}

/// 换集用的三层列表。每层是条目的 cid（缺 cid 的条目为 `None`，会被跳过）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EpisodeLevels {
    /// 本视频的分 P（全部 pages；只有一 P 时不算分 P，基线 `hasParts`）。
    pub parts: Vec<Option<i64>>,
    /// 「播放全部」的列表；不是从播放全部进来时为 `None`。
    pub play_all: Option<Vec<Option<i64>>>,
    /// 合集展平后的条目；没有合集时为 `None`。
    pub season: Option<Vec<Option<i64>>>,
}

impl EpisodeLevels {
    fn has_parts(&self) -> bool {
        self.parts.len() > 1
    }

    /// 分 P 之后还有没有下一层（分 P 到头时是否跳过去）。
    fn has_outer(&self) -> bool {
        self.play_all.is_some() || self.season.is_some()
    }

    /// 按基线的优先级挑这一步用哪一层：分 P → 播放全部 → 合集。
    fn pick(&self, skip_part: bool) -> (Option<EpisodeLevel>, &[Option<i64>]) {
        if !skip_part && self.has_parts() {
            (Some(EpisodeLevel::Parts), &self.parts)
        } else if let Some(list) = &self.play_all {
            (Some(EpisodeLevel::PlayAll), list)
        } else if let Some(list) = &self.season {
            (Some(EpisodeLevel::Season), list)
        } else {
            (None, &[])
        }
    }
}

/// 换到哪一层。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EpisodeLevel {
    Parts,
    PlayAll,
    Season,
}

/// 找下一集 / 上一集的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EpisodeAction {
    /// 什么也不做（到头了，或者算出来的就是正在播的这一条）。
    Stay,
    /// 换到 `level` 的第 `index` 条。
    Play { level: EpisodeLevel, index: usize },
    /// 从头重播当前这一条（列表循环但没有列表）。
    Replay,
    /// 播相关推荐的第一条（自动连播）。
    PlayRelated,
}

/// [`next_episode`] 的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EpisodeStep {
    pub action: EpisodeAction,
    /// 播放全部列表正播到倒数第二条：宿主该去加载下一页了（基线在找下一集
    /// 时顺手触发，与是否换集无关）。
    pub load_more: bool,
}

/// 找下一集。
///
/// - `current_cid`：正在播的 cid。
/// - `season_cid`：本视频在外层列表里的那个 cid（基线 `seasonCid`：分 P 倒序时
///   是最后一 P，否则是稿件的默认 cid）。分 P 到头跳到外层时按它定位。
/// - `show_related`：相关推荐是否在显示（自动连播要它）。
#[must_use]
pub fn next_episode(
    levels: &EpisodeLevels,
    current_cid: i64,
    season_cid: Option<i64>,
    repeat: PlayRepeat,
    show_related: bool,
) -> EpisodeStep {
    next_inner(levels, current_cid, season_cid, repeat, show_related, false)
}

fn next_inner(
    levels: &EpisodeLevels,
    current_cid: i64,
    season_cid: Option<i64>,
    repeat: PlayRepeat,
    show_related: bool,
    skip_part: bool,
) -> EpisodeStep {
    let stay = |load_more| EpisodeStep {
        action: EpisodeAction::Stay,
        load_more,
    };
    let (level, episodes) = levels.pick(skip_part);
    let Some(level) = level.filter(|_| !episodes.is_empty()) else {
        let action = match repeat {
            PlayRepeat::ListCycle => EpisodeAction::Replay,
            PlayRepeat::AutoPlayRelated if show_related => EpisodeAction::PlayRelated,
            _ => EpisodeAction::Stay,
        };
        return EpisodeStep {
            action,
            load_more: false,
        };
    };
    let is_part = level == EpisodeLevel::Parts;
    let target = if skip_part {
        season_cid
    } else {
        Some(current_cid)
    };
    let current = episodes.iter().position(|c| *c == target);
    let load_more = level == EpisodeLevel::PlayAll
        && episodes.len() >= 2
        && current == Some(episodes.len() - 2);
    let mut next = current.map_or(0, |i| i + 1);
    if next >= episodes.len() {
        if is_part && levels.has_outer() {
            return next_inner(levels, current_cid, season_cid, repeat, show_related, true);
        }
        match repeat {
            PlayRepeat::ListCycle => next = 0,
            PlayRepeat::AutoPlayRelated if show_related => {
                return EpisodeStep {
                    action: EpisodeAction::PlayRelated,
                    load_more,
                };
            }
            _ => return stay(load_more),
        }
    }
    while episodes[next].is_none() {
        next += 1;
        if next >= episodes.len() {
            return stay(load_more);
        }
    }
    if episodes[next] == Some(current_cid) {
        return stay(load_more);
    }
    EpisodeStep {
        action: EpisodeAction::Play { level, index: next },
        load_more,
    }
}

/// 找上一集。参数同 [`next_episode`]；上一集不会去播相关推荐，也不触发翻页。
#[must_use]
pub fn prev_episode(
    levels: &EpisodeLevels,
    current_cid: i64,
    season_cid: Option<i64>,
    repeat: PlayRepeat,
) -> EpisodeAction {
    prev_inner(levels, current_cid, season_cid, repeat, false)
}

fn prev_inner(
    levels: &EpisodeLevels,
    current_cid: i64,
    season_cid: Option<i64>,
    repeat: PlayRepeat,
    skip_part: bool,
) -> EpisodeAction {
    let (level, episodes) = levels.pick(skip_part);
    let Some(level) = level.filter(|_| !episodes.is_empty()) else {
        return EpisodeAction::Stay;
    };
    let target = if skip_part {
        season_cid
    } else {
        Some(current_cid)
    };
    let mut prev = match episodes.iter().position(|c| *c == target) {
        Some(i) if i > 0 => i - 1,
        _ => {
            if level == EpisodeLevel::Parts && levels.has_outer() {
                return prev_inner(levels, current_cid, season_cid, repeat, true);
            }
            if repeat != PlayRepeat::ListCycle {
                return EpisodeAction::Stay;
            }
            episodes.len() - 1
        }
    };
    while episodes[prev].is_none() {
        if prev == 0 {
            return EpisodeAction::Stay;
        }
        prev -= 1;
    }
    if episodes[prev] == Some(current_cid) {
        return EpisodeAction::Stay;
    }
    EpisodeAction::Play { level, index: prev }
}

// ------------------------------------------------------------- 播放列表翻页

/// 这次要取播放列表的哪一段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaListLoad {
    /// 往后翻一页（列表为空时就是第一页）。
    Next,
    /// 往前翻一页（「继续播放」时列表前面还有）。
    Previous,
    /// 换了正序 / 倒序：从头重取，整表替换。
    Reverse,
}

/// 列表里一条的游标：`aid` 与 `type`（ugc 2、pgc 24）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MediaListAnchor {
    pub aid: Option<i64>,
    pub kind: Option<i64>,
}

/// 播放列表一页请求里随位置变的那几项；其余（`type`、`biz_id`、`desc`、
/// `sort_field`、`ps`）宿主按来源填。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MediaListPage {
    pub oid: Option<i64>,
    pub otype: Option<i64>,
    /// 真＝往前翻。
    pub direction: bool,
    pub with_current: bool,
}

/// 算这一页的请求；返回 `None` 表示已经取满服务端总数、不用再翻。
///
/// - `first` / `last`：已加载列表两端的条目；列表为空时都传 `None`。
/// - `count`：服务端总数（进来时带的）。
/// - `continue_from`：「继续播放」时点的那一条的 aid——第一页从它开始并带上
///   它；从「播放全部」按钮进来时为 `None`，从列表开头取。
#[must_use]
pub fn media_list_page(
    load: MediaListLoad,
    loaded: usize,
    first: Option<MediaListAnchor>,
    last: Option<MediaListAnchor>,
    count: Option<i64>,
    continue_from: Option<i64>,
) -> Option<MediaListPage> {
    let reached = count.is_some_and(|c| i64::try_from(loaded).unwrap_or(i64::MAX) >= c);
    if load != MediaListLoad::Reverse && reached {
        return None;
    }
    let empty = loaded == 0;
    let anchor = match load {
        MediaListLoad::Reverse => None,
        _ if empty => None,
        MediaListLoad::Previous => first,
        MediaListLoad::Next => last,
    };
    let oid = match load {
        MediaListLoad::Reverse => None,
        _ if empty => continue_from,
        _ => anchor.and_then(|a| a.aid),
    };
    Some(MediaListPage {
        oid,
        otype: anchor.and_then(|a| a.kind),
        direction: load == MediaListLoad::Previous,
        with_current: empty && continue_from.is_some(),
    })
}

/// 播放列表来源的 `type`（基线 `SourceType.mediaType`）。
pub mod media_type {
    /// UP 主投稿（空间「播放全部」，#462），`biz_id` 是 UP 主 mid。
    pub const ARCHIVE: i64 = 1;
    /// 稍后再看，`biz_id` 是自己的 mid。
    pub const WATCH_LATER: i64 = 2;
    /// 收藏夹，`biz_id` 是收藏夹 id。
    pub const FAV: i64 = 3;
}

/// 基线只允许从稍后再看、自己的收藏夹移除；最后一条保留。
#[must_use]
pub fn can_remove_media_list_item(media_type: i64, is_owner: bool, loaded: usize) -> bool {
    loaded > 1
        && (media_type == media_type::WATCH_LATER || (media_type == media_type::FAV && is_owner))
}

/// 播放列表一页的条数（基线写死 20）。
pub const MEDIA_LIST_PAGE_SIZE: i64 = 20;

/// 播放列表排序字段（基线默认 1）。
pub const MEDIA_LIST_SORT_FIELD: i64 = 1;

/// 当前视频在合集里的位置（#398）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeasonPosition {
    /// 所在小节的下标。
    pub section: usize,
    /// 在小节里的下标（合集标题行「第几集 / 共几集」的「第几」减一）。
    pub index: usize,
    /// 小节的集数（「共几集」）。
    pub section_len: usize,
    /// 在展平后的整个合集里的下标（横条高亮、滚到这一项）。
    pub flat: usize,
}

/// 按 `season_cid`（基线 `seasonCid`：分 P 倒序时取最后一 P 的 cid，否则稿件
/// 的 cid）在合集里定位当前视频。`sections` 是每个小节各集的 cid。
///
/// 照搬基线 `UgcIntroController` 的查找：每个小节取第一个命中的，后面小节
/// 再命中会覆盖前面的（Dart 只 `break` 了内层循环）。找不到返回 `None`。
#[must_use]
pub fn season_position(
    sections: &[Vec<Option<i64>>],
    season_cid: Option<i64>,
) -> Option<SeasonPosition> {
    let cid = season_cid?;
    let mut found = None;
    let mut offset = 0;
    for (section, eps) in sections.iter().enumerate() {
        if let Some(index) = eps.iter().position(|c| *c == Some(cid)) {
            found = Some(SeasonPosition {
                section,
                index,
                section_len: eps.len(),
                flat: offset + index,
            });
        }
        offset += eps.len();
    }
    found
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn removal_requires_an_owned_source_and_multiple_loaded_items() {
        for count in [0, 1, 2, 20] {
            for owner in [false, true] {
                assert_eq!(
                    can_remove_media_list_item(media_type::WATCH_LATER, owner, count),
                    count > 1
                );
                assert_eq!(
                    can_remove_media_list_item(media_type::FAV, owner, count),
                    count > 1 && owner
                );
                assert!(!can_remove_media_list_item(
                    media_type::ARCHIVE,
                    owner,
                    count
                ));
                assert!(!can_remove_media_list_item(99, owner, count));
            }
        }
    }

    #[test]
    fn season_position_counts_within_its_section() {
        let sections = vec![vec![Some(1), Some(2)], vec![Some(3), None, Some(5)]];
        assert_eq!(
            season_position(&sections, Some(5)),
            Some(SeasonPosition {
                section: 1,
                index: 2,
                section_len: 3,
                flat: 4,
            })
        );
        assert_eq!(season_position(&sections, Some(9)), None);
        assert_eq!(season_position(&sections, None), None);
    }

    #[test]
    fn season_position_later_section_wins_like_baseline() {
        let sections = vec![vec![Some(7), Some(7)], vec![Some(8), Some(7)]];
        let p = season_position(&sections, Some(7)).expect("命中");
        assert_eq!((p.section, p.index, p.flat), (1, 1, 3));
    }

    fn levels(parts: &[i64], play_all: Option<&[Option<i64>]>) -> EpisodeLevels {
        EpisodeLevels {
            parts: parts.iter().map(|c| Some(*c)).collect(),
            play_all: play_all.map(<[_]>::to_vec),
            season: None,
        }
    }

    fn play(level: EpisodeLevel, index: usize) -> EpisodeAction {
        EpisodeAction::Play { level, index }
    }

    #[test]
    fn repeat_index_round_trips_and_defaults_to_pause() {
        for r in PlayRepeat::ALL {
            assert_eq!(PlayRepeat::from_index(r.index()), r);
        }
        assert_eq!(PlayRepeat::from_index(9), PlayRepeat::Pause);
        assert_eq!(PlayRepeat::from_index(-1), PlayRepeat::Pause);
        assert!(!PlayRepeat::Pause.advances_on_end());
        assert!(!PlayRepeat::SingleCycle.advances_on_end());
        assert!(PlayRepeat::ListOrder.advances_on_end());
    }

    #[test]
    fn next_walks_the_play_all_list_and_skips_missing_cids() {
        let list = [Some(10), None, Some(30), Some(40)];
        let l = levels(&[], Some(&list));
        let s = next_episode(&l, 10, Some(10), PlayRepeat::ListOrder, false);
        assert_eq!(s.action, play(EpisodeLevel::PlayAll, 2), "跳过没有 cid 的");
        assert!(!s.load_more);
        let s = next_episode(&l, 30, Some(30), PlayRepeat::ListOrder, false);
        assert_eq!(s.action, play(EpisodeLevel::PlayAll, 3));
        assert!(s.load_more, "播到倒数第二条时翻页");
        let s = next_episode(&l, 40, Some(40), PlayRepeat::ListOrder, false);
        assert_eq!(s.action, EpisodeAction::Stay, "顺序播放到末尾停住");
        let s = next_episode(&l, 40, Some(40), PlayRepeat::ListCycle, false);
        assert_eq!(s.action, play(EpisodeLevel::PlayAll, 0));
        let s = next_episode(&l, 40, Some(40), PlayRepeat::AutoPlayRelated, true);
        assert_eq!(s.action, EpisodeAction::PlayRelated);
    }

    #[test]
    fn parts_come_first_then_jump_to_the_play_all_list() {
        let list = [Some(1), Some(50), Some(60)];
        let l = levels(&[1, 2], Some(&list));
        let s = next_episode(&l, 1, Some(1), PlayRepeat::ListOrder, false);
        assert_eq!(s.action, play(EpisodeLevel::Parts, 1));
        let s = next_episode(&l, 2, Some(1), PlayRepeat::ListOrder, false);
        assert_eq!(
            s.action,
            play(EpisodeLevel::PlayAll, 1),
            "分 P 到头按 season_cid 在外层定位"
        );
        assert_eq!(
            prev_episode(&l, 1, Some(1), PlayRepeat::ListOrder),
            EpisodeAction::Stay,
            "外层也在开头"
        );
        assert_eq!(
            prev_episode(&l, 50, Some(50), PlayRepeat::ListOrder),
            play(EpisodeLevel::PlayAll, 0)
        );
    }

    #[test]
    fn single_part_is_not_a_level_and_nothing_means_replay_or_related() {
        let l = levels(&[7], None);
        let s = next_episode(&l, 7, Some(7), PlayRepeat::ListCycle, false);
        assert_eq!(s.action, EpisodeAction::Replay);
        let s = next_episode(&l, 7, Some(7), PlayRepeat::AutoPlayRelated, false);
        assert_eq!(s.action, EpisodeAction::Stay, "相关推荐没显示时不连播");
        let s = next_episode(&l, 7, Some(7), PlayRepeat::AutoPlayRelated, true);
        assert_eq!(s.action, EpisodeAction::PlayRelated);
        assert_eq!(
            prev_episode(&l, 7, Some(7), PlayRepeat::ListCycle),
            EpisodeAction::Stay
        );
    }

    #[test]
    fn season_is_used_when_not_playing_all() {
        let l = EpisodeLevels {
            parts: Vec::new(),
            play_all: None,
            season: Some(vec![Some(1), Some(2)]),
        };
        let s = next_episode(&l, 1, Some(1), PlayRepeat::ListOrder, false);
        assert_eq!(s.action, play(EpisodeLevel::Season, 1));
        assert!(!s.load_more, "只有播放全部会翻页");
        assert_eq!(
            prev_episode(&l, 1, Some(1), PlayRepeat::ListCycle),
            play(EpisodeLevel::Season, 1),
            "列表循环往前绕到末尾"
        );
    }

    #[test]
    fn current_not_in_list_starts_from_the_head() {
        let list = [Some(5), Some(6)];
        let l = levels(&[], Some(&list));
        let s = next_episode(&l, 99, Some(99), PlayRepeat::ListOrder, false);
        assert_eq!(s.action, play(EpisodeLevel::PlayAll, 0));
    }

    #[test]
    fn first_page_starts_at_the_clicked_item_when_continuing() {
        let p = media_list_page(MediaListLoad::Next, 0, None, None, Some(40), Some(123))
            .expect("应取第一页");
        assert_eq!(
            p,
            MediaListPage {
                oid: Some(123),
                otype: None,
                direction: false,
                with_current: true,
            }
        );
        let p = media_list_page(MediaListLoad::Next, 0, None, None, Some(40), None)
            .expect("应取第一页");
        assert_eq!(p.oid, None);
        assert!(!p.with_current);
    }

    #[test]
    fn later_pages_anchor_on_the_list_ends() {
        let first = MediaListAnchor {
            aid: Some(1),
            kind: Some(2),
        };
        let last = MediaListAnchor {
            aid: Some(9),
            kind: Some(24),
        };
        let next = media_list_page(
            MediaListLoad::Next,
            20,
            Some(first),
            Some(last),
            Some(40),
            Some(1),
        )
        .expect("还没取满");
        assert_eq!(
            (next.oid, next.otype, next.direction),
            (Some(9), Some(24), false)
        );
        assert!(!next.with_current);
        let prev = media_list_page(
            MediaListLoad::Previous,
            20,
            Some(first),
            Some(last),
            Some(40),
            Some(1),
        )
        .expect("还没取满");
        assert_eq!(
            (prev.oid, prev.otype, prev.direction),
            (Some(1), Some(2), true)
        );
    }

    #[test]
    fn reaching_the_count_stops_paging_but_reverse_still_reloads() {
        let a = Some(MediaListAnchor::default());
        assert_eq!(
            media_list_page(MediaListLoad::Next, 40, a, a, Some(40), None),
            None
        );
        let r = media_list_page(MediaListLoad::Reverse, 40, a, a, Some(40), Some(5))
            .expect("倒序总是重取");
        assert_eq!(
            r,
            MediaListPage {
                oid: None,
                otype: None,
                direction: false,
                with_current: false,
            }
        );
        assert!(media_list_page(MediaListLoad::Next, 40, a, a, None, None).is_some());
    }
}
