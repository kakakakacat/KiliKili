//! 离线缓存的「更新」操作与附属资源的规则（#645，EPIC #357 模块 11）：
//! 更新弹幕 / 片段 / 合集信息 / 音量均衡 / 字幕与分段信息，单条与批量。
//!
//! 照抄的基线：`lib/services/download/download_service.dart` 的
//! `downloadDanmaku(isUpdate: true)`、`update*`、`_downloadSubtitle`，
//! `lib/pages/download/download_action_mixin.dart` 的分块并发与结果汇总，
//! `lib/models_new/video/video_play_info/subtitle.dart` 的本地字幕模型。
//!
//! 本模块不做 I/O：请求与落盘在 `bili_api::download::update`。

use crate::video::{UgcSeason, VideoType};

/// 批量更新时同时进行的条数（基线 `kUpdateConcurrency`）。
pub const UPDATE_CONCURRENCY: usize = 10;
/// 一次最多更新的条数（基线 `kMaxUpdateCount`）。
pub const MAX_UPDATE_COUNT: usize = 1000;

/// 更新菜单的一项（基线 `_showUpdateMenu` 的五项）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UpdateKind {
    /// 更新弹幕：不管 `danmaku.pb` 在不在都重新取。
    Danmaku,
    /// 更新片段：UGC 走 SponsorBlock，PGC 走取流的片头片尾。
    Segments,
    /// 更新合集信息：只有 UGC 有（PGC 直接算成功）。
    SeasonInfo,
    /// 更新音量均衡：取流时带 `voice_balance`。
    Volume,
    /// 更新字幕、分段信息（看点）：只有 UGC 有。
    PlayInfo,
}

impl UpdateKind {
    /// 菜单顺序（同基线）。文案在宿主。
    pub const MENU: [Self; 5] = [
        Self::Danmaku,
        Self::Segments,
        Self::SeasonInfo,
        Self::Volume,
        Self::PlayInfo,
    ];

    /// 调试入口与日志用的短名。
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Danmaku => "dm",
            Self::Segments => "seg",
            Self::SeasonInfo => "season",
            Self::Volume => "volume",
            Self::PlayInfo => "playinfo",
        }
    }

    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::MENU.into_iter().find(|k| k.key() == key)
    }

    /// 这一项对条目实际做什么（基线 `updateSegments` / `updateVolume` /
    /// `updateSeasonInfo` / `updatePlayInfo` 开头按 `pageData` 分流）。
    ///
    /// `is_ugc` 是条目有没有 `page_data`；`ep_from` 是番剧 / 课程条目
    /// `ep.from`（没有 `ep` 给 `None`）。
    #[must_use]
    pub fn route(self, is_ugc: bool, ep_from: Option<&str>) -> UpdateRoute {
        match self {
            Self::Danmaku => UpdateRoute::Danmaku,
            Self::Segments if is_ugc => UpdateRoute::SponsorBlock,
            Self::Volume if is_ugc => UpdateRoute::UgcVolume,
            Self::Segments | Self::Volume => match ep_from {
                Some(from) => UpdateRoute::PgcPlayUrl(pgc_video_type(from)),
                // 基线 `updatePgcSegmentsAndVolume`：没有 `ep` 直接失败。
                None => UpdateRoute::Fail,
            },
            Self::SeasonInfo if is_ugc => UpdateRoute::SeasonInfo,
            Self::PlayInfo if is_ugc => UpdateRoute::PlayInfo,
            // 基线 PGC 这两项什么都不做、算成功。
            Self::SeasonInfo | Self::PlayInfo => UpdateRoute::Nothing,
        }
    }

    /// 批量更新成功后要不要重新分组列表（基线只有合集信息会
    /// `refreshIfUpdated`：合集变了，离线缓存页的分组跟着变）。
    #[must_use]
    pub const fn regroups(self) -> bool {
        matches!(self, Self::SeasonInfo)
    }
}

/// [`UpdateKind::route`] 的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateRoute {
    /// 重取弹幕分段、覆盖 `danmaku.pb`。
    Danmaku,
    /// SponsorBlock 取片段，有片段才写回。
    SponsorBlock,
    /// 取流（PGC / 课程），片头片尾转片段、音量均衡，有才写回。
    PgcPlayUrl(VideoType),
    /// 取流（UGC），有音量均衡才写回。
    UgcVolume,
    /// 取详情，找到本稿件在合集里的位置后写回合集信息。
    SeasonInfo,
    /// 取播放信息：看点、字幕。
    PlayInfo,
    /// 不用做，算成功。
    Nothing,
    /// 做不了，算失败。
    Fail,
}

/// 番剧条目更新时取流的类型（基线 `switch (ep.from) { 'pugv' => .pugv,
/// _ => .pgc }`；与下载时不同，不看登录态）。
#[must_use]
pub fn pgc_video_type(ep_from: &str) -> VideoType {
    if ep_from == "pugv" {
        VideoType::Pugv
    } else {
        VideoType::Pgc
    }
}

/// 单个条目长按 / 右键菜单的一项（基线 `DetailItem` 的 `onLongPress`，#651）。
/// 文案在宿主。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryMenuItem {
    /// 删除（先确认「确定删除该视频？」）。
    Delete,
    /// 更新弹幕。
    Danmaku,
    /// 查看空降片段（条目有 `segments` 才有）。
    ShowSegments,
    /// 番剧 / 课程：更新空降、音量均衡（基线 `updatePgcSegmentsAndVolume`）。
    PgcSegmentsAndVolume,
    /// 稿件：更新合集信息（成功后重新分组）。
    SeasonInfo,
    /// 稿件：更新空降片段。
    UgcSegments,
    /// 稿件：更新音量均衡。
    UgcVolume,
    /// 更新字幕、分段信息。
    PlayInfo,
}

impl EntryMenuItem {
    /// 这一项走哪种更新；删除与查看片段不是更新。
    ///
    /// 番剧那一项基线直接调 `updatePgcSegmentsAndVolume`，这里交给
    /// [`UpdateKind::Segments`]：它对没有 `page_data` 的条目正是走取流写片头
    /// 片尾与音量均衡（[`UpdateKind::route`]），结果一样。
    #[must_use]
    pub const fn update_kind(self) -> Option<UpdateKind> {
        match self {
            Self::Delete | Self::ShowSegments => None,
            Self::Danmaku => Some(UpdateKind::Danmaku),
            Self::PgcSegmentsAndVolume | Self::UgcSegments => Some(UpdateKind::Segments),
            Self::SeasonInfo => Some(UpdateKind::SeasonInfo),
            Self::UgcVolume => Some(UpdateKind::Volume),
            Self::PlayInfo => Some(UpdateKind::PlayInfo),
        }
    }
}

/// 条目菜单有哪几项、什么顺序（基线 `DetailItem.onLongPress`）：删除、更新
/// 弹幕总在；有片段才有「空降片段」；下完的条目再按番剧 / 稿件分两套。
///
/// `has_segments` 是条目有没有 `segments`（空数组也算有），`completed` 是
/// `is_completed`，`is_pgc` 是条目有没有 `ep`。
#[must_use]
pub fn entry_menu(has_segments: bool, completed: bool, is_pgc: bool) -> Vec<EntryMenuItem> {
    let mut items = vec![EntryMenuItem::Delete, EntryMenuItem::Danmaku];
    if has_segments {
        items.push(EntryMenuItem::ShowSegments);
    }
    if completed {
        if is_pgc {
            items.push(EntryMenuItem::PgcSegmentsAndVolume);
        } else {
            items.extend([
                EntryMenuItem::SeasonInfo,
                EntryMenuItem::UgcSegments,
                EntryMenuItem::UgcVolume,
            ]);
        }
        items.push(EntryMenuItem::PlayInfo);
    }
    items
}

/// 批量更新前的数量检查（基线 `checkUpdateCount`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CountCheck {
    /// 可以更新。
    Ok,
    /// 一条都没选：什么也不做、不提示。
    Empty,
    /// 超过 [`MAX_UPDATE_COUNT`]：提示「数量超过1000」，不做。
    TooMany,
}

#[must_use]
pub const fn check_count(count: usize) -> CountCheck {
    match count {
        0 => CountCheck::Empty,
        n if n > MAX_UPDATE_COUNT => CountCheck::TooMany,
        _ => CountCheck::Ok,
    }
}

/// 批量更新的结论（基线 `toastUpdateResult` 的三种提示）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateSummary {
    /// 「已取消」：用户关了加载框，做完当前这一块就停。
    Cancelled,
    /// 「更新成功」：做了的每一条都成功。
    Success,
    /// 「更新失败」：至少一条失败（其余照样做完）。
    Failed,
}

#[must_use]
pub const fn summarize(cancelled: bool, all_ok: bool) -> UpdateSummary {
    if cancelled {
        UpdateSummary::Cancelled
    } else if all_ok {
        UpdateSummary::Success
    } else {
        UpdateSummary::Failed
    }
}

/// 稿件在合集里的序号（基线 `updateUgcSeasonInfo` 的双重循环：跨小节连续
/// 计数，按 `bvid` 找第一个）。
///
/// - `Err(())`：小节或某小节的分集是空值（基线强解包抛异常，算失败）；
/// - `Ok(None)`：不在合集里（基线算成功、不写回）。
#[allow(clippy::result_unit_err)]
pub fn season_index(season: &UgcSeason, bvid: &str) -> Result<Option<i64>, ()> {
    let sections = season.sections.as_ref().ok_or(())?;
    let mut index = 0;
    for section in sections {
        for episode in section.episodes.as_ref().ok_or(())? {
            if episode.bvid.as_deref() == Some(bvid) {
                return Ok(Some(index));
            }
            index += 1;
        }
    }
    Ok(None)
}

/// 播放信息里的一条字幕（基线 `Subtitle`，来自播放信息或 `DmView`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalSubtitle {
    pub id: Option<i64>,
    pub lan: String,
    /// 展示名；AI 字幕已带「（AI）」后缀（只有播放信息那一路会补）。
    pub lan_doc: Option<String>,
    /// `1` 是 AI 生成。
    pub kind: Option<i64>,
    pub is_ai: bool,
    /// 字幕文件地址（只用来下载，不写进 `entry.json`）。
    pub url: Option<String>,
}

impl LocalSubtitle {
    /// 播放信息那一路（基线 `VideoPageCompat._subtitle`）：`type == 1` 是
    /// AI，语言名后补「（AI）」。
    ///
    /// 服务端没给 `lan_doc` 时基线的字符串插值会写出 `"null"`，这里照抄：
    /// 它会写进用户的 `entry.json`，与 Flutter 0.1.0 留下的数据保持一致。
    #[must_use]
    pub fn from_play_info(
        id: Option<i64>,
        lan: Option<&str>,
        lan_doc: Option<&str>,
        url: Option<&str>,
        kind: Option<i64>,
    ) -> Self {
        let is_ai = kind == Some(1);
        Self {
            id,
            lan: lan.unwrap_or_default().to_owned(),
            lan_doc: Some(format!(
                "{}{}",
                lan_doc.unwrap_or("null"),
                if is_ai { "（AI）" } else { "" }
            )),
            kind,
            is_ai,
            url: url.map(str::to_owned),
        }
    }

    /// `DmView` 那一路（基线 `RustDmView.fetchSubtitles`）：原样，不补后缀。
    #[must_use]
    pub fn from_dm_view(s: &crate::subtitle::Subtitle) -> Self {
        Self {
            id: Some(s.id),
            lan: s.lan.clone(),
            lan_doc: Some(s.lan_doc.clone()),
            kind: Some(i64::from(s.subtitle_type)),
            is_ai: s.is_ai,
            url: Some(s.subtitle_url.clone()),
        }
    }

    /// 本地文件名（基线 `toPath`：`subtitles/<id>.subtitle`，`id` 为空时
    /// 是 `null.subtitle`）。
    #[must_use]
    pub fn file_name(&self) -> String {
        match self.id {
            Some(id) => format!("{id}{}", crate::download::SUBTITLE_EXT),
            None => format!("null{}", crate::download::SUBTITLE_EXT),
        }
    }
}

/// 按基线 `Subtitle.compareTo` 排序（含 `zh` 的在前，其次非 AI 在前，
/// 其余保持原顺序）。与 [`crate::subtitle::sort_like_baseline`] 同一规则。
pub fn sort_subtitles(subtitles: &mut [LocalSubtitle]) {
    subtitles.sort_by_key(|s| (!s.lan.contains("zh"), s.is_ai));
}

/// 字幕从哪一路取（基线 `updatePlayInfo`）：播放信息给了字幕列表（哪怕是
/// 空的）就用它；没给且主账号未登录时改问 `DmView`；否则没有字幕。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubtitleSource {
    PlayInfo,
    DmView,
    None,
}

#[must_use]
pub const fn subtitle_source(play_info_has_list: bool, main_logged_in: bool) -> SubtitleSource {
    if play_info_has_list {
        SubtitleSource::PlayInfo
    } else if !main_logged_in {
        SubtitleSource::DmView
    } else {
        SubtitleSource::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video::{SeasonEpisode, SeasonSection};

    #[test]
    fn entry_menu_follows_detail_item() {
        use EntryMenuItem as M;
        assert_eq!(
            entry_menu(true, true, false),
            [
                M::Delete,
                M::Danmaku,
                M::ShowSegments,
                M::SeasonInfo,
                M::UgcSegments,
                M::UgcVolume,
                M::PlayInfo
            ]
        );
        assert_eq!(
            entry_menu(false, true, true),
            [M::Delete, M::Danmaku, M::PgcSegmentsAndVolume, M::PlayInfo]
        );
        assert_eq!(entry_menu(false, false, false), [M::Delete, M::Danmaku]);
        assert_eq!(
            M::PgcSegmentsAndVolume
                .update_kind()
                .map(|k| k.route(false, Some("pgc"))),
            Some(UpdateRoute::PgcPlayUrl(VideoType::Pgc))
        );
        assert_eq!(M::ShowSegments.update_kind(), None);
    }

    #[test]
    fn routes_follow_page_data() {
        use UpdateRoute as R;
        assert_eq!(UpdateKind::Danmaku.route(false, None), R::Danmaku);
        assert_eq!(UpdateKind::Segments.route(true, None), R::SponsorBlock);
        assert_eq!(
            UpdateKind::Segments.route(false, Some("bangumi")),
            R::PgcPlayUrl(VideoType::Pgc)
        );
        assert_eq!(
            UpdateKind::Volume.route(false, Some("pugv")),
            R::PgcPlayUrl(VideoType::Pugv)
        );
        assert_eq!(UpdateKind::Volume.route(false, None), R::Fail);
        assert_eq!(UpdateKind::Volume.route(true, None), R::UgcVolume);
        assert_eq!(UpdateKind::SeasonInfo.route(true, None), R::SeasonInfo);
        assert_eq!(
            UpdateKind::SeasonInfo.route(false, Some("bangumi")),
            R::Nothing
        );
        assert_eq!(UpdateKind::PlayInfo.route(true, None), R::PlayInfo);
        assert_eq!(UpdateKind::PlayInfo.route(false, None), R::Nothing);
        assert!(UpdateKind::SeasonInfo.regroups());
        assert!(!UpdateKind::Danmaku.regroups());
        for k in UpdateKind::MENU {
            assert_eq!(UpdateKind::from_key(k.key()), Some(k));
        }
    }

    #[test]
    fn count_and_summary_like_mixin() {
        assert_eq!(check_count(0), CountCheck::Empty);
        assert_eq!(check_count(1), CountCheck::Ok);
        assert_eq!(check_count(1000), CountCheck::Ok);
        assert_eq!(check_count(1001), CountCheck::TooMany);
        assert_eq!(summarize(true, false), UpdateSummary::Cancelled);
        assert_eq!(summarize(true, true), UpdateSummary::Cancelled);
        assert_eq!(summarize(false, true), UpdateSummary::Success);
        assert_eq!(summarize(false, false), UpdateSummary::Failed);
    }

    fn ep(bvid: &str) -> SeasonEpisode {
        SeasonEpisode {
            season_id: None,
            section_id: None,
            id: None,
            aid: None,
            bvid: Some(bvid.to_owned()),
            cid: None,
            title: None,
            attribute: None,
            badge: None,
            arc: None,
            page: None,
            pages: None,
        }
    }

    fn section(episodes: Option<Vec<SeasonEpisode>>) -> SeasonSection {
        SeasonSection {
            season_id: None,
            id: None,
            title: None,
            r#type: None,
            episodes,
        }
    }

    #[test]
    fn season_index_counts_across_sections() {
        let season = UgcSeason {
            id: Some(1),
            title: None,
            cover: None,
            mid: None,
            sections: Some(vec![
                section(Some(vec![ep("BV1"), ep("BV2")])),
                section(Some(vec![ep("BV3")])),
            ]),
        };
        assert_eq!(season_index(&season, "BV3"), Ok(Some(2)));
        assert_eq!(season_index(&season, "BV1"), Ok(Some(0)));
        assert_eq!(season_index(&season, "BV9"), Ok(None));
        let broken = UgcSeason {
            sections: Some(vec![section(None)]),
            ..season.clone()
        };
        assert_eq!(season_index(&broken, "BV1"), Err(()));
        let none = UgcSeason {
            sections: None,
            ..season
        };
        assert_eq!(season_index(&none, "BV1"), Err(()));
    }

    #[test]
    fn subtitles_like_baseline() {
        let ai = LocalSubtitle::from_play_info(Some(2), Some("ai-zh"), Some("中文"), None, Some(1));
        assert_eq!(ai.lan_doc.as_deref(), Some("中文（AI）"));
        assert!(ai.is_ai);
        let missing = LocalSubtitle::from_play_info(None, None, None, None, None);
        assert_eq!(missing.lan, "");
        assert_eq!(missing.lan_doc.as_deref(), Some("null"));
        assert_eq!(missing.file_name(), "null.subtitle");
        assert_eq!(ai.file_name(), "2.subtitle");

        let en =
            LocalSubtitle::from_play_info(Some(3), Some("en-US"), Some("English"), None, Some(0));
        let zh = LocalSubtitle::from_play_info(Some(4), Some("zh-CN"), Some("中文"), None, Some(0));
        let mut list = vec![en.clone(), ai.clone(), zh.clone()];
        sort_subtitles(&mut list);
        assert_eq!(list, vec![zh, ai, en]);

        assert_eq!(subtitle_source(true, true), SubtitleSource::PlayInfo);
        assert_eq!(subtitle_source(true, false), SubtitleSource::PlayInfo);
        assert_eq!(subtitle_source(false, false), SubtitleSource::DmView);
        assert_eq!(subtitle_source(false, true), SubtitleSource::None);
    }
}
