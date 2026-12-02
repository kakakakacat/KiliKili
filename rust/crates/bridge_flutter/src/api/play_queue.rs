//! 「播放全部」与上一集 / 下一集判定的 Dart 导出（#433）。规则本身在
//! `bili_domain::play_queue`，Slint 直接调它。

use bili_domain::play_queue as domain;
use flutter_rust_bridge::frb;

/// 换集用到的层。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EpisodeLevel {
    Parts,
    PlayAll,
    Season,
}

/// 换集要做的事。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EpisodeActionKind {
    /// 什么也不做。
    Stay,
    /// 换到 `level` 的第 `index` 条。
    Play,
    /// 从头重播当前这一条。
    Replay,
    /// 播相关推荐第一条。
    PlayRelated,
}

/// 找下一集 / 上一集的结果。`level` / `index` 只在 `kind == Play` 时有值。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EpisodeStep {
    pub kind: EpisodeActionKind,
    pub level: Option<EpisodeLevel>,
    pub index: Option<u32>,
    /// 播放全部列表该加载下一页了。
    pub load_more: bool,
}

fn levels(
    parts: Vec<Option<i64>>,
    play_all: Option<Vec<Option<i64>>>,
    season: Option<Vec<Option<i64>>>,
) -> domain::EpisodeLevels {
    domain::EpisodeLevels {
        parts,
        play_all,
        season,
    }
}

fn step(action: domain::EpisodeAction, load_more: bool) -> EpisodeStep {
    let (kind, level, index) = match action {
        domain::EpisodeAction::Stay => (EpisodeActionKind::Stay, None, None),
        domain::EpisodeAction::Replay => (EpisodeActionKind::Replay, None, None),
        domain::EpisodeAction::PlayRelated => (EpisodeActionKind::PlayRelated, None, None),
        domain::EpisodeAction::Play { level, index } => (
            EpisodeActionKind::Play,
            Some(match level {
                domain::EpisodeLevel::Parts => EpisodeLevel::Parts,
                domain::EpisodeLevel::PlayAll => EpisodeLevel::PlayAll,
                domain::EpisodeLevel::Season => EpisodeLevel::Season,
            }),
            u32::try_from(index).ok(),
        ),
    };
    EpisodeStep {
        kind,
        level,
        index,
        load_more,
    }
}

/// 找下一集。`parts` 传本视频全部分 P 的 cid；`play_all` 只在播放全部时传；
/// `season` 只在有合集时传（展平）。`repeat` 是 `PlayRepeat` 的下标。
#[frb(sync)]
#[must_use]
pub fn next_episode_rule(
    parts: Vec<Option<i64>>,
    play_all: Option<Vec<Option<i64>>>,
    season: Option<Vec<Option<i64>>>,
    current_cid: i64,
    season_cid: Option<i64>,
    repeat: i64,
    show_related: bool,
) -> EpisodeStep {
    let s = domain::next_episode(
        &levels(parts, play_all, season),
        current_cid,
        season_cid,
        domain::PlayRepeat::from_index(repeat),
        show_related,
    );
    step(s.action, s.load_more)
}

/// 找上一集。参数同 [`next_episode_rule`]。
#[frb(sync)]
#[must_use]
pub fn prev_episode_rule(
    parts: Vec<Option<i64>>,
    play_all: Option<Vec<Option<i64>>>,
    season: Option<Vec<Option<i64>>>,
    current_cid: i64,
    season_cid: Option<i64>,
    repeat: i64,
) -> EpisodeStep {
    let a = domain::prev_episode(
        &levels(parts, play_all, season),
        current_cid,
        season_cid,
        domain::PlayRepeat::from_index(repeat),
    );
    step(a, false)
}

/// 播放列表这一页随位置变的请求参数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MediaListPage {
    pub oid: Option<i64>,
    pub otype: Option<i64>,
    pub direction: bool,
    pub with_current: bool,
}

/// 播放列表要取哪一段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaListLoad {
    Next,
    Previous,
    Reverse,
}

/// 算播放列表这一页的请求；返回空表示已取满总数、不用再翻。
/// `first_*` / `last_*` 是已加载列表两端那条的 aid 与 type（列表空时传空）。
#[frb(sync)]
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn media_list_page_rule(
    load: MediaListLoad,
    loaded: u32,
    first_aid: Option<i64>,
    first_type: Option<i64>,
    last_aid: Option<i64>,
    last_type: Option<i64>,
    count: Option<i64>,
    continue_from: Option<i64>,
) -> Option<MediaListPage> {
    let load = match load {
        MediaListLoad::Next => domain::MediaListLoad::Next,
        MediaListLoad::Previous => domain::MediaListLoad::Previous,
        MediaListLoad::Reverse => domain::MediaListLoad::Reverse,
    };
    let anchor = |aid, kind| domain::MediaListAnchor { aid, kind };
    let loaded = usize::try_from(loaded).unwrap_or(usize::MAX);
    let (first, last) = if loaded == 0 {
        (None, None)
    } else {
        (
            Some(anchor(first_aid, first_type)),
            Some(anchor(last_aid, last_type)),
        )
    };
    domain::media_list_page(load, loaded, first, last, count, continue_from).map(|p| {
        MediaListPage {
            oid: p.oid,
            otype: p.otype,
            direction: p.direction,
            with_current: p.with_current,
        }
    })
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn forwards_to_the_domain_rule() {
        let s = next_episode_rule(
            Vec::new(),
            Some(vec![Some(1), Some(2)]),
            None,
            1,
            Some(1),
            1,
            false,
        );
        assert_eq!(s.kind, EpisodeActionKind::Play);
        assert_eq!((s.level, s.index), (Some(EpisodeLevel::PlayAll), Some(1)));
        let p = prev_episode_rule(
            Vec::new(),
            Some(vec![Some(1), Some(2)]),
            None,
            1,
            Some(1),
            0,
        );
        assert_eq!(p.kind, EpisodeActionKind::Stay);
        let page = media_list_page_rule(
            MediaListLoad::Next,
            0,
            None,
            None,
            None,
            None,
            Some(3),
            Some(9),
        )
        .expect("第一页");
        assert!(page.with_current);
        assert_eq!(page.oid, Some(9));
    }
}

/// 当前视频在合集里的位置（#398）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeasonPosition {
    /// 所在小节的下标。
    pub section: u32,
    /// 在小节里的下标。
    pub index: u32,
    /// 小节的集数。
    pub section_len: u32,
    /// 在展平后的整个合集里的下标。
    pub flat: u32,
}

/// 按 `season_cid` 在合集里定位当前视频；`sections` 是每个小节各集的 cid。
/// 找不到返回空。
#[frb(sync)]
#[must_use]
pub fn season_position_rule(
    sections: Vec<Vec<Option<i64>>>,
    season_cid: Option<i64>,
) -> Option<SeasonPosition> {
    let p = domain::season_position(&sections, season_cid)?;
    let u = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    Some(SeasonPosition {
        section: u(p.section),
        index: u(p.index),
        section_len: u(p.section_len),
        flat: u(p.flat),
    })
}
