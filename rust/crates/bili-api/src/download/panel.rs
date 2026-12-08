//! 视频详情页的缓存面板（#649，EPIC #357 模块 11）：列哪些行、每行怎么写、
//! 点一行或「缓存全部」建哪些任务。
//!
//! 基线：`v0.1.0:lib/pages/video/download_panel/view.dart`（`_buildItem`、
//! `_onDownload`）、`v0.1.0:lib/pages/video/controller.dart` 的 `onDownload`（列表
//! 从哪来、定位到哪一行）、`PagePanel` 的下载分支（合集里多 P 的那一条
//! 下面列出各 P）。
//!
//! 列表：有合集时是合集各小节的单集连起来，否则是分 P。合集里有多个 P 的
//! 那一集，下面跟着它的各 P（基线是一条横向的小卡片，宿主怎么摆自定）。
//!
//! 番剧 / 课程（基线 `downloadBangumi` 那一支）要等番剧详情页迁过来再接：
//! [`super::pgc_entry`] 已经在，这里先只有稿件。
//!
//! 档位：打开面板时宿主用 `Engine::panel_options` 取一次流，按
//! `bili_core::quality::download_options` 列出这个视频实际有的档位；取流
//! 失败退回 [`bili_core::quality::fallback_download_options`]。

use bili_core::display_format;
use bili_domain::video::{SeasonEpisode, VideoDetail, VideoPart};
use bili_store::download::SeasonInfo;

use super::UgcSeed;

/// 角标的配色（基线 `PBadgeType`）。宿主按它取颜色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadgeTone {
    Primary,
    Gray,
    Free,
    Error,
}

/// 单集或分 P 自带的角标配色（基线 `BaseEpisodeItem.badgeType`）。
#[must_use]
pub fn badge_tone(badge: &str) -> BadgeTone {
    match badge {
        "预告" => BadgeTone::Gray,
        "限免" => BadgeTone::Free,
        _ => BadgeTone::Primary,
    }
}

/// 一行的位置：列表第几项，合集多 P 的那一集下面的第几个 P。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKey {
    Item(usize),
    Part { item: usize, part: usize },
}

/// 面板上的一行，字已经写好。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanelRow {
    pub key: RowKey,
    pub cid: Option<i64>,
    pub title: String,
    /// 封面原图地址；没有时宿主不画封面（基线同）。分 P 小卡片没有封面。
    pub cover: Option<String>,
    /// 时长角标；没有或不是正数时为空。
    pub duration: String,
    /// 发布时间 `yyyy-MM-dd HH:mm`；没有时为空。
    pub date: String,
    /// 播放 / 弹幕数；`None` 不显示。
    pub view: Option<String>,
    pub danmaku: Option<String>,
    /// 右上角角标：充电专属优先，其次条目自带的。
    pub badge: Option<(String, BadgeTone)>,
    /// 合集里多 P 的那一集：点它不建任务，各 P 列在下面。
    pub has_parts: bool,
    /// 分 P 小卡片右下角的序号（1 起）；列表项为 0。
    pub number: usize,
}

/// 详情页里能缓存的那份列表。
#[derive(Debug, Clone, PartialEq)]
pub struct PanelList {
    pub rows: Vec<PanelRow>,
    /// 打开时定位并高亮的列表项在 `rows` 里的下标（基线 `index`：
    /// 合集按 `seasonCid`、分 P 按当前 cid）。
    pub current: Option<usize>,
}

enum Source<'a> {
    Pages(&'a [VideoPart]),
    Season(Vec<&'a SeasonEpisode>),
}

fn source(detail: &VideoDetail) -> Source<'_> {
    if let Some(sections) = detail
        .ugc_season
        .as_ref()
        .and_then(|s| s.sections.as_deref())
    {
        return Source::Season(
            sections
                .iter()
                .flat_map(|s| s.episodes.as_deref().unwrap_or_default())
                .collect(),
        );
    }
    Source::Pages(detail.pages.as_deref().unwrap_or_default())
}

fn episode_parts(ep: &SeasonEpisode) -> &[VideoPart] {
    ep.pages.as_deref().unwrap_or_default()
}

fn has_parts(ep: &SeasonEpisode) -> bool {
    episode_parts(ep).len() > 1
}

fn duration_text(secs: Option<i64>) -> String {
    secs.filter(|d| *d > 0)
        .map(display_format::duration)
        .unwrap_or_default()
}

fn date_text(time: Option<i64>, utc_offset_secs: i64) -> String {
    time.map(|t| display_format::full_date(t, utc_offset_secs))
        .unwrap_or_default()
}

fn own_badge(badge: Option<&str>) -> Option<(String, BadgeTone)> {
    badge
        .filter(|b| !b.is_empty())
        .map(|b| (b.to_owned(), badge_tone(b)))
}

/// 列出面板的行。`target_cid` 是要定位的那一条：有合集时传稿件的 cid
/// （基线 `seasonCid`），否则传正在播的分 P 的 cid。
#[must_use]
pub fn rows(detail: &VideoDetail, target_cid: Option<i64>, utc_offset_secs: i64) -> PanelList {
    let mut rows = Vec::new();
    let mut current = None;
    match source(detail) {
        Source::Pages(pages) => {
            for (i, p) in pages.iter().enumerate() {
                if current.is_none() && p.cid.is_some() && p.cid == target_cid {
                    current = Some(rows.len());
                }
                rows.push(PanelRow {
                    key: RowKey::Item(i),
                    cid: p.cid,
                    title: p
                        .part
                        .clone()
                        .or_else(|| detail.title.clone())
                        .unwrap_or_default(),
                    cover: p
                        .first_frame
                        .clone()
                        .or_else(|| detail.pic.clone())
                        .filter(|c| !c.is_empty()),
                    duration: duration_text(p.duration),
                    date: date_text(p.ctime, utc_offset_secs),
                    view: None,
                    danmaku: None,
                    badge: own_badge(p.badge.as_deref()),
                    has_parts: false,
                    number: 0,
                });
            }
        }
        Source::Season(episodes) => {
            for (i, ep) in episodes.iter().enumerate() {
                if current.is_none() && ep.cid.is_some() && ep.cid == target_cid {
                    current = Some(rows.len());
                }
                let arc = ep.arc.as_ref();
                let stat = arc.and_then(|a| a.stat.as_ref());
                let badge = if ep.attribute == Some(8) {
                    Some(("充电专属".to_owned(), BadgeTone::Error))
                } else {
                    own_badge(ep.badge.as_deref())
                };
                let parts = has_parts(ep);
                rows.push(PanelRow {
                    key: RowKey::Item(i),
                    cid: ep.cid,
                    title: ep.title.clone().unwrap_or_default(),
                    cover: arc.and_then(|a| a.pic.clone()).filter(|c| !c.is_empty()),
                    duration: duration_text(arc.and_then(|a| a.duration)),
                    date: date_text(arc.and_then(|a| a.pubdate), utc_offset_secs),
                    view: stat.and_then(|s| s.view).map(display_format::count),
                    danmaku: stat.and_then(|s| s.danmaku).map(display_format::count),
                    badge,
                    has_parts: parts,
                    number: 0,
                });
                if parts {
                    for (j, p) in episode_parts(ep).iter().enumerate() {
                        rows.push(PanelRow {
                            key: RowKey::Part { item: i, part: j },
                            cid: p.cid,
                            title: p.part.clone().unwrap_or_default(),
                            cover: None,
                            duration: String::new(),
                            date: String::new(),
                            view: None,
                            danmaku: None,
                            badge: None,
                            has_parts: false,
                            number: j + 1,
                        });
                    }
                }
            }
        }
    }
    PanelList { rows, current }
}

/// 稿件详情拼出的合集信息（基线 `VideoDetailData.seasonInfo`：合集的 id /
/// 标题 / 封面与 UP 的 mid / 名字缺一个就是空值）。
#[must_use]
pub fn season_info(detail: &VideoDetail, index: i64) -> Option<SeasonInfo> {
    let season = detail.ugc_season.as_ref()?;
    let owner = detail.owner.as_ref()?;
    Some(SeasonInfo {
        index,
        id: season.id?,
        title: season.title.clone()?,
        cover: season.cover.clone()?,
        mid: owner.mid?,
        uname: owner.name.clone()?,
    })
}

/// 点一行（或「缓存全部」逐项）没建任务的原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Skip {
    /// 这一行没有 cid（基线提示「null cid」）。
    NoCid,
    /// 已缓存或已在队列里。
    Cached,
    /// 合集里多 P 的那一集：要点下面的各 P。
    HasParts,
    /// 缺建任务必需的字段（aid、BV 号、分 P）。基线这里会抛异常、提示
    /// 异常文字，这里给一句说明。
    Missing(&'static str),
}

fn ugc_seed(
    detail: &VideoDetail,
    page: &VideoPart,
    parent: Option<&SeasonEpisode>,
    index_in_season: usize,
) -> Result<UgcSeed, Skip> {
    let cid = page.cid.ok_or(Skip::NoCid)?;
    let season_info = season_info(detail, i64::try_from(index_in_season).unwrap_or(0));
    // 基线 `downloadVideo`：有父级（合集单集）时字段取单集的，否则取稿件的。
    let seed = if let Some(ep) = parent {
        let arc = ep.arc.as_ref();
        let author = arc.and_then(|a| a.author.as_ref());
        UgcSeed {
            cid,
            page: page.page.unwrap_or(1),
            from: page.from.clone(),
            part: page.part.clone(),
            vid: page.vid.clone(),
            duration_secs: page.duration.unwrap_or(0),
            title: ep.title.clone().ok_or(Skip::Missing("单集没有标题"))?,
            cover: arc
                .and_then(|a| a.pic.clone())
                .ok_or(Skip::Missing("单集没有封面"))?,
            avid: ep.aid.ok_or(Skip::Missing("单集没有 aid"))?,
            bvid: ep.bvid.clone().ok_or(Skip::Missing("单集没有 BV 号"))?,
            danmaku_count: arc
                .and_then(|a| a.stat.as_ref())
                .and_then(|s| s.danmaku)
                .unwrap_or(0),
            owner_id: author.and_then(|a| a.mid),
            owner_name: author.and_then(|a| a.name.clone()),
            season_info,
        }
    } else {
        let owner = detail.owner.as_ref();
        UgcSeed {
            cid,
            page: page.page.unwrap_or(1),
            from: page.from.clone(),
            part: page.part.clone(),
            vid: page.vid.clone(),
            duration_secs: page.duration.unwrap_or(0),
            title: detail.title.clone().ok_or(Skip::Missing("稿件没有标题"))?,
            cover: detail.pic.clone().ok_or(Skip::Missing("稿件没有封面"))?,
            avid: detail.aid.ok_or(Skip::Missing("稿件没有 aid"))?,
            bvid: detail.bvid.clone().ok_or(Skip::Missing("稿件没有 BV 号"))?,
            danmaku_count: detail.stat.as_ref().and_then(|s| s.danmaku).unwrap_or(0),
            owner_id: owner.and_then(|o| o.mid),
            owner_name: owner.and_then(|o| o.name.clone()),
            season_info,
        }
    };
    Ok(seed)
}

/// 点了一行（基线 `_onDownload(isFromList: true)` 与 `PagePanel` 的
/// `onDownload`）：返回要建的那一个任务。`cached` 判断某个 cid 是否已缓存
/// 或在队列里。
///
/// # Errors
/// 不建任务的原因（[`Skip`]）。
pub fn seed_for(
    detail: &VideoDetail,
    key: RowKey,
    cached: impl Fn(i64) -> bool,
) -> Result<UgcSeed, Skip> {
    match (source(detail), key) {
        (Source::Pages(pages), RowKey::Item(i)) => {
            let page = pages.get(i).ok_or(Skip::NoCid)?;
            let cid = page.cid.ok_or(Skip::NoCid)?;
            if cached(cid) {
                return Err(Skip::Cached);
            }
            ugc_seed(detail, page, None, i)
        }
        (Source::Season(episodes), RowKey::Item(i)) => {
            let ep = episodes.get(i).ok_or(Skip::NoCid)?;
            let cid = ep.cid.ok_or(Skip::NoCid)?;
            if cached(cid) {
                return Err(Skip::Cached);
            }
            if has_parts(ep) {
                return Err(Skip::HasParts);
            }
            let page = episode_parts(ep)
                .first()
                .ok_or(Skip::Missing("单集没有分 P"))?;
            ugc_seed(detail, page, Some(ep), i)
        }
        (Source::Season(episodes), RowKey::Part { item, part }) => {
            let ep = episodes.get(item).ok_or(Skip::NoCid)?;
            let page = episode_parts(ep).get(part).ok_or(Skip::NoCid)?;
            let cid = page.cid.ok_or(Skip::NoCid)?;
            if cached(cid) {
                return Err(Skip::Cached);
            }
            ugc_seed(detail, page, Some(ep), item)
        }
        (Source::Pages(_), RowKey::Part { .. }) => Err(Skip::NoCid),
    }
}

/// 「缓存全部」（基线 `_onDownload(isDownloadAll: true)` 逐项）：按列表顺序
/// 列出要建的任务，合集里多 P 的那一集展开成各 P。跳过的项与原因一并返回
/// （基线只对异常提示，宿主同样只提示 [`Skip::Missing`]）。
#[must_use]
pub fn seeds_for_all(
    detail: &VideoDetail,
    cached: impl Fn(i64) -> bool,
) -> (Vec<UgcSeed>, Vec<Skip>) {
    let mut seeds: Vec<UgcSeed> = Vec::new();
    let mut skipped = Vec::new();
    let seen = |seeds: &[UgcSeed], cid: i64| cached(cid) || seeds.iter().any(|s| s.cid == cid);
    let mut push = |seed: Result<UgcSeed, Skip>, seeds: &mut Vec<UgcSeed>| match seed {
        Ok(s) => seeds.push(s),
        Err(e) => skipped.push(e),
    };
    match source(detail) {
        Source::Pages(pages) => {
            for (i, page) in pages.iter().enumerate() {
                let seed = match page.cid {
                    None => Err(Skip::NoCid),
                    Some(cid) if seen(&seeds, cid) => Err(Skip::Cached),
                    Some(_) => ugc_seed(detail, page, None, i),
                };
                push(seed, &mut seeds);
            }
        }
        Source::Season(episodes) => {
            for (i, ep) in episodes.iter().enumerate() {
                let Some(cid) = ep.cid else {
                    push(Err(Skip::NoCid), &mut seeds);
                    continue;
                };
                // 基线先看单集的 cid 在不在已缓存里，在就整集跳过（多 P 的也是）。
                if seen(&seeds, cid) {
                    push(Err(Skip::Cached), &mut seeds);
                    continue;
                }
                if has_parts(ep) {
                    for page in episode_parts(ep) {
                        let seed = match page.cid {
                            None => Err(Skip::NoCid),
                            Some(c) if seen(&seeds, c) => Err(Skip::Cached),
                            Some(_) => ugc_seed(detail, page, Some(ep), i),
                        };
                        push(seed, &mut seeds);
                    }
                    continue;
                }
                let seed = episode_parts(ep)
                    .first()
                    .ok_or(Skip::Missing("单集没有分 P"))
                    .and_then(|page| ugc_seed(detail, page, Some(ep), i));
                push(seed, &mut seeds);
            }
        }
    }
    (seeds, skipped)
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]
mod cases;
