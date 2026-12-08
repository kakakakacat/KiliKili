//! 离线缓存（下载）的条目规则（#643，EPIC #357 模块 11）。
//!
//! 照抄基线：
//! - 目录与文件名：`v0.1.0:lib/utils/path_utils.dart`、`DownloadService._getDownloadEntryDir`；
//! - 条目的派生值（`pageId`、`sortKey`、`showTitle`、`cid`）：
//!   `v0.1.0:lib/models_new/download/bili_download_entry_info.dart`；
//! - 列表分组：`v0.1.0:lib/pages/download/download/controller.dart` 的 `_loadList`；
//! - 合集内分组排序：`v0.1.0:lib/pages/download/page/view.dart` 的 `_sort`；
//! - 分 P 排序：`downloadEntrySort`；
//! - 离线缓存搜索：`v0.1.0:lib/pages/download/search/controller.dart`；
//! - 缓存路径的取舍：`v0.1.0:lib/main.dart` 的 `_initDownPath`。
//!
//! `entry.json` / `index.json` 的磁盘格式与读写在 `bili_store::download`；这里
//! 只放不碰文件系统的规则，输入是从条目借出来的 [`EntryFacts`]，分组结果用
//! 下标指回调用方的列表，宿主拿下标去取封面、标题、目录。

/// 默认下载根目录在应用支持目录下的名字（基线 `PathUtils.downloadDir`）。
pub const DOWNLOAD_DIR: &str = "download";
/// 条目描述文件（基线 `DownloadService._entryFile`）。
pub const ENTRY_FILE: &str = "entry.json";
/// 媒体描述文件，在 `<条目目录>/<type_tag>/` 下（基线 `_indexFile`）。
pub const INDEX_FILE: &str = "index.json";
/// `media_type == 1`（整段 mp4）的视频文件名（基线 `PathUtils.videoNameType1`）。
pub const VIDEO_NAME_TYPE1: &str = "0.mp4";
/// `media_type == 2`（DASH）的视频文件名（基线 `PathUtils.videoNameType2`）。
pub const VIDEO_NAME_TYPE2: &str = "video.m4s";
/// DASH 的音频文件名（基线 `PathUtils.audioNameType2`）。
pub const AUDIO_NAME_TYPE2: &str = "audio.m4s";
/// 条目目录下的封面（基线 `PathUtils.coverName`）。
pub const COVER_NAME: &str = "cover.jpg";
/// 条目目录下的弹幕（基线 `PathUtils.danmakuName`）。
pub const DANMAKU_NAME: &str = "danmaku.pb";
/// 条目目录下的字幕目录与扩展名（基线 `PathUtils.subtitleDir` / `subtitleExt`）。
pub const SUBTITLE_DIR: &str = "subtitles";
pub const SUBTITLE_EXT: &str = ".subtitle";

/// 「缓存路径」设置项的键（基线 `SettingBoxKey.downloadPath`，设置项表里是
/// 无默认值的字符串，见 `settings::table`）。没设或为空时用默认目录。
pub const DOWNLOAD_PATH_KEY: &str = "downloadPath";

/// 普通稿件的分 P 信息（`entry.json` 的 `page_data`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageFacts<'a> {
    pub cid: i64,
    pub page: i64,
    pub part: Option<&'a str>,
}

/// 番剧 / 课程的单集信息（`entry.json` 的 `ep`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EpFacts<'a> {
    pub episode_id: i64,
    pub sort_index: i64,
    pub index: &'a str,
    pub index_title: &'a str,
    pub show_title: Option<&'a str>,
}

/// 稿件所属合集（`entry.json` 的 `season_info`）。基线按 `id` 判同一个合集。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeasonFacts {
    pub id: i64,
    pub index: i64,
}

/// 规则要用到的条目字段，从磁盘模型借出来。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntryFacts<'a> {
    pub avid: i64,
    /// 番剧的 `season_id`（磁盘上可能是数字也可能是字符串，统一成字符串）。
    pub season_id: Option<&'a str>,
    pub title: &'a str,
    pub owner_name: Option<&'a str>,
    /// `source.cid`（番剧）。
    pub source_cid: Option<i64>,
    pub page: Option<PageFacts<'a>>,
    pub ep: Option<EpFacts<'a>>,
    pub season: Option<SeasonFacts>,
    pub time_update_stamp: i64,
}

impl EntryFacts<'_> {
    /// 基线 `cid => source?.cid ?? pageData!.cid`。两样都没有的条目基线会崩，
    /// 这里给 `None`。
    #[must_use]
    pub fn cid(&self) -> Option<i64> {
        self.source_cid.or(self.page.map(|p| p.cid))
    }

    /// 同一稿件 / 同一部番剧的分组键（基线 `pageId => seasonId ?? avid`）。
    #[must_use]
    pub fn page_id(&self) -> String {
        self.season_id
            .map_or_else(|| self.avid.to_string(), str::to_owned)
    }

    /// 组内排序键（基线 `sortKey => ep?.sortIndex ?? pageData!.page`）。两样都
    /// 没有时基线会崩，这里取 0。
    #[must_use]
    pub fn sort_key(&self) -> i64 {
        self.ep
            .map(|e| e.sort_index)
            .or(self.page.map(|p| p.page))
            .unwrap_or(0)
    }

    /// 列表里显示的分 P / 单集标题（基线 `showTitle`）：有分 P 时取非空的分 P
    /// 名、否则稿件标题；番剧取 `show_title`，没有就拼「`index` `index_title`」。
    #[must_use]
    pub fn show_title(&self) -> String {
        if let Some(page) = self.page {
            return match page.part {
                Some(part) if !part.is_empty() => part.to_owned(),
                _ => self.title.to_owned(),
            };
        }
        if let Some(ep) = self.ep {
            return ep
                .show_title
                .map_or_else(|| format!("{} {}", ep.index, ep.index_title), str::to_owned);
        }
        self.title.to_owned()
    }

    /// 条目放在下载根目录下的哪两级目录：番剧 `s_<season_id>/<episode_id>`，
    /// 普通稿件 `<avid>/c_<cid>`（基线 `_getDownloadEntryDir`，番剧优先）。
    /// 两样都没有时基线会崩，这里给 `None`。
    #[must_use]
    pub fn dir_names(&self) -> Option<(String, String)> {
        if let Some(ep) = self.ep {
            // 基线拼的是 `'s_${entry.seasonId}'`，没有 season_id 时就是 `s_null`。
            let season = self.season_id.unwrap_or("null");
            return Some((format!("s_{season}"), ep.episode_id.to_string()));
        }
        self.page
            .map(|p| (self.avid.to_string(), format!("c_{}", p.cid)))
    }

    /// 离线缓存搜索（基线 `DownloadSearchController.customGetData`）：标题、
    /// 分 P 标题、UP 主名任一个忽略大小写包含关键词。
    #[must_use]
    pub fn matches(&self, keyword: &str) -> bool {
        let text = keyword.to_lowercase();
        self.title.to_lowercase().contains(&text)
            || self.show_title().to_lowercase().contains(&text)
            || self
                .owner_name
                .is_some_and(|n| n.to_lowercase().contains(&text))
    }
}

/// 已完成条目的列表顺序：按 `time_update_stamp` 从新到旧（基线
/// `_readDownloadList` 的排序）。返回下标。
#[must_use]
pub fn order_by_update(entries: &[EntryFacts<'_>]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..entries.len()).collect();
    order.sort_by(|&a, &b| {
        entries[b]
            .time_update_stamp
            .cmp(&entries[a].time_update_stamp)
    });
    order
}

/// 离线缓存搜索的结果，保持输入顺序。返回下标。
#[must_use]
pub fn search(entries: &[EntryFacts<'_>], keyword: &str) -> Vec<usize> {
    entries
        .iter()
        .enumerate()
        .filter(|(_, e)| e.matches(keyword))
        .map(|(i, _)| i)
        .collect()
}

/// 离线缓存页里的一格：同一稿件 / 同一部番剧的若干条目（基线
/// `DownloadPageInfo`）。下标都指回传给 [`group`] 的列表。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageGroup {
    pub page_id: String,
    /// 建组时的那一条：组的目录（`pageDirPath`）、标题、`season_type`、UP 主
    /// 都取它。
    pub head: usize,
    /// 封面取这一条（组内排序键更小的条目来了会换成它）。
    pub cover: usize,
    pub sort_key: i64,
    pub entries: Vec<usize>,
}

/// 离线缓存页的一项：有合集信息时是一个合集（可含多个稿件），否则就是一个
/// 稿件 / 番剧（基线 `DownloadSeasonInfo`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeasonGroup {
    pub page_id: String,
    /// 合集 id；`None` 表示这一项不是合集。
    pub season_id: Option<i64>,
    pub pages: Vec<PageGroup>,
}

/// 离线缓存页的一项画成哪种卡片（基线 `DownloadPage` 网格的 itemBuilder）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardKind {
    /// 合集卡（`SeasonInfoItem`）：有合集信息且不止一格，点开进合集分 P 页。
    Season,
    /// 单条视频（`DetailItem`）：只有一格、格里只有一条，点开直接播放。
    Entry,
    /// 一个稿件 / 番剧的多条（`PageInfoItem`），画第一格，点开进分 P 页。
    Page,
}

impl SeasonGroup {
    /// 这一项一共几个条目（合集卡片上的「N个视频」）。
    #[must_use]
    pub fn entry_count(&self) -> usize {
        self.pages.iter().map(|p| p.entries.len()).sum()
    }

    /// 这一项画成哪种卡片（判断顺序同基线：先看合集，再看是不是只有一条）。
    #[must_use]
    pub fn card_kind(&self) -> CardKind {
        if self.season_id.is_some() && self.pages.len() > 1 {
            CardKind::Season
        } else if self.pages.len() == 1 && self.pages[0].entries.len() == 1 {
            CardKind::Entry
        } else {
            CardKind::Page
        }
    }
}

/// 把已完成条目分组成离线缓存页的列表（基线 `DownloadController._loadList`）。
/// `entries` 按列表顺序给（通常是 [`order_by_update`] 排过的），结果保持
/// 每组第一次出现的先后。
///
/// 照抄基线的几处细节：
/// - 有合集信息的条目按合集 id 找组；没有的按 `page_id` 找组——这时也会找到
///   `page_id` 相同的合集组；
/// - 合集里新开的格子，排序键取合集信息的 `index`（不是条目自己的排序键）；
/// - 同一格里排序键更小的条目会换掉封面与排序键。
#[must_use]
pub fn group(entries: &[EntryFacts<'_>]) -> Vec<SeasonGroup> {
    let mut list: Vec<SeasonGroup> = Vec::new();
    for (i, entry) in entries.iter().enumerate() {
        let page_id = entry.page_id();
        let season = entry.season;
        let found = match season {
            Some(s) => list.iter_mut().find(|g| g.season_id == Some(s.id)),
            None => list.iter_mut().find(|g| g.page_id == page_id),
        };
        if let Some(group) = found {
            if let Some(page) = group.pages.iter_mut().find(|p| p.page_id == page_id) {
                let key = entry.sort_key();
                if key < page.sort_key {
                    page.cover = i;
                    page.sort_key = key;
                }
                page.entries.push(i);
            } else {
                // 基线这里是 `seasonInfo!.index`：能走到这里的一定有合集信息
                // （按 page_id 找到的组里必有同 page_id 的格子）。
                let key = season.map_or_else(|| entry.sort_key(), |s| s.index);
                group.pages.push(new_page(page_id, i, key));
            }
        } else {
            let key = season.map_or_else(|| entry.sort_key(), |s| s.index);
            list.push(SeasonGroup {
                page_id: page_id.clone(),
                season_id: season.map(|s| s.id),
                pages: vec![new_page(page_id, i, key)],
            });
        }
    }
    list
}

fn new_page(page_id: String, i: usize, sort_key: i64) -> PageGroup {
    PageGroup {
        page_id,
        head: i,
        cover: i,
        sort_key,
        entries: vec![i],
    }
}

/// 合集页里各格的顺序（基线 `DownloadPagePage._sort`）：排序键从小到大，
/// 相同时第一条的 avid 大的在前。
pub fn sort_pages(pages: &mut [PageGroup], entries: &[EntryFacts<'_>]) {
    let first_avid = |p: &PageGroup| p.entries.first().map_or(0, |&i| entries[i].avid);
    pages.sort_by(|a, b| {
        a.sort_key
            .cmp(&b.sort_key)
            .then_with(|| first_avid(b).cmp(&first_avid(a)))
    });
}

/// 分 P 页里条目的顺序（基线 `downloadEntrySort`）：排序键从小到大。
pub fn sort_entries(indices: &mut [usize], entries: &[EntryFacts<'_>]) {
    indices.sort_by_key(|&i| entries[i].sort_key());
}

/// 下载根目录取哪一个（基线 `_initDownPath`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RootChoice<'a> {
    /// 用户设的路径；宿主建不出来时退回默认目录并删掉这项设置。
    Custom(&'a str),
    /// 默认目录：桌面与 iOS 是 `<应用支持目录>/download`，Android 是
    /// `<外部存储私有目录>/download`（取不到时同桌面）。由宿主按平台给。
    Default,
}

/// 只有桌面认「缓存路径」设置（基线设置页只在桌面显示这一项，移动端即使
/// 存了值也不读）；空字符串当没设。
#[must_use]
pub fn root_choice(desktop: bool, custom: Option<&str>) -> RootChoice<'_> {
    match custom {
        Some(path) if desktop && !path.is_empty() => RootChoice::Custom(path),
        _ => RootChoice::Default,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ugc<'a>(avid: i64, cid: i64, page: i64, time: i64) -> EntryFacts<'a> {
        EntryFacts {
            avid,
            season_id: None,
            title: "稿件",
            owner_name: Some("UP"),
            source_cid: None,
            page: Some(PageFacts {
                cid,
                page,
                part: Some(""),
            }),
            ep: None,
            season: None,
            time_update_stamp: time,
        }
    }

    fn pgc<'a>(season_id: &'a str, ep_id: i64, sort_index: i64, time: i64) -> EntryFacts<'a> {
        EntryFacts {
            avid: 100 + ep_id,
            season_id: Some(season_id),
            title: "番剧",
            owner_name: None,
            source_cid: Some(1000 + ep_id),
            page: None,
            ep: Some(EpFacts {
                episode_id: ep_id,
                sort_index,
                index: "1",
                index_title: "开端",
                show_title: None,
            }),
            season: None,
            time_update_stamp: time,
        }
    }

    #[test]
    fn derived_values_follow_the_baseline() {
        let e = ugc(7, 70, 3, 0);
        assert_eq!(e.cid(), Some(70));
        assert_eq!(e.page_id(), "7");
        assert_eq!(e.sort_key(), 3);
        assert_eq!(e.show_title(), "稿件", "空的分 P 名退回稿件标题");
        assert_eq!(e.dir_names(), Some(("7".into(), "c_70".into())));

        let p = pgc("33", 5, 2, 0);
        assert_eq!(p.cid(), Some(1005), "番剧取 source.cid");
        assert_eq!(p.page_id(), "33");
        assert_eq!(p.sort_key(), 2);
        assert_eq!(p.show_title(), "1 开端");
        assert_eq!(p.dir_names(), Some(("s_33".into(), "5".into())));

        let named = EntryFacts {
            page: Some(PageFacts {
                cid: 1,
                page: 1,
                part: Some("P1 名"),
            }),
            ..e
        };
        assert_eq!(named.show_title(), "P1 名");
        let bare = EntryFacts { page: None, ..e };
        assert_eq!(bare.cid(), None);
        assert_eq!(bare.sort_key(), 0);
        assert_eq!(bare.dir_names(), None);
        assert_eq!(bare.show_title(), "稿件");
    }

    #[test]
    fn search_ignores_case_on_title_part_and_owner() {
        let mut a = ugc(1, 1, 1, 0);
        a.title = "Hello World";
        let mut b = ugc(2, 2, 1, 0);
        b.page = Some(PageFacts {
            cid: 2,
            page: 1,
            part: Some("第二P ABC"),
        });
        let mut c = ugc(3, 3, 1, 0);
        c.owner_name = Some("SomeUp");
        let list = [a, b, c];
        assert_eq!(search(&list, "WORLD"), vec![0]);
        assert_eq!(search(&list, "abc"), vec![1]);
        assert_eq!(search(&list, "someup"), vec![2]);
        assert_eq!(search(&list, ""), vec![0, 1, 2]);
    }

    #[test]
    fn list_is_newest_first() {
        let list = [ugc(1, 1, 1, 10), ugc(2, 2, 1, 30), ugc(3, 3, 1, 20)];
        assert_eq!(order_by_update(&list), vec![1, 2, 0]);
    }

    #[test]
    fn grouping_matches_the_baseline() {
        let season = SeasonFacts { id: 9, index: 4 };
        let mut s1 = ugc(11, 110, 1, 0);
        s1.season = Some(season);
        let mut s2 = ugc(12, 120, 1, 0);
        s2.season = Some(SeasonFacts { id: 9, index: 1 });
        let mut s1_p2 = ugc(11, 111, 2, 0);
        s1_p2.season = Some(season);
        let list = [
            s1,
            pgc("33", 5, 3, 0),
            ugc(20, 200, 2, 0),
            s2,
            pgc("33", 6, 1, 0),
            ugc(20, 201, 1, 0),
            s1_p2,
        ];
        let groups = group(&list);
        assert_eq!(groups.len(), 3);

        let g = &groups[0];
        assert_eq!(g.season_id, Some(9));
        assert_eq!(g.pages.len(), 2);
        assert_eq!(g.pages[0].page_id, "11");
        assert_eq!(
            g.pages[0].sort_key, 2,
            "建格时取合集 index 4，分 P 2 来了换成 2"
        );
        assert_eq!(g.pages[0].entries, vec![0, 6]);
        assert_eq!(g.pages[0].cover, 6, "分 P 2 的排序键 2 小于 4，换封面");
        assert_eq!(g.pages[1].page_id, "12");
        assert_eq!(g.pages[1].sort_key, 1);
        assert_eq!(g.entry_count(), 3);

        let p = &groups[1];
        assert_eq!(p.season_id, None);
        assert_eq!(p.pages[0].entries, vec![1, 4]);
        assert_eq!(p.pages[0].sort_key, 1);
        assert_eq!(p.pages[0].cover, 4);
        assert_eq!(p.pages[0].head, 1);

        let u = &groups[2];
        assert_eq!(u.pages[0].entries, vec![2, 5]);
        assert_eq!(u.pages[0].sort_key, 1);
        assert_eq!(u.pages[0].cover, 5);
    }

    #[test]
    fn entry_without_season_joins_a_season_group_with_the_same_page_id() {
        let mut s = ugc(11, 110, 1, 0);
        s.season = Some(SeasonFacts { id: 9, index: 4 });
        let plain = ugc(11, 111, 2, 0);
        let groups = group(&[s, plain]);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].pages[0].entries, vec![0, 1]);
    }

    #[test]
    fn page_and_entry_sorting() {
        let list = [ugc(1, 1, 3, 0), ugc(5, 2, 1, 0), ugc(9, 3, 2, 0)];
        let mut pages = vec![
            new_page("1".into(), 0, 2),
            new_page("5".into(), 1, 2),
            new_page("9".into(), 2, 1),
        ];
        sort_pages(&mut pages, &list);
        let order: Vec<_> = pages.iter().map(|p| p.head).collect();
        assert_eq!(order, vec![2, 1, 0], "键相同 avid 大的在前");

        let mut idx = vec![0, 1, 2];
        sort_entries(&mut idx, &list);
        assert_eq!(idx, vec![1, 2, 0]);
    }

    #[test]
    fn card_kind_follows_the_item_builder() {
        // 单条稿件：单条卡。
        let single = [ugc(1, 11, 1, 10)];
        assert_eq!(group(&single)[0].card_kind(), CardKind::Entry);
        // 同一稿件两 P：分 P 卡。
        let parts = [ugc(1, 11, 1, 10), ugc(1, 12, 2, 9)];
        assert_eq!(group(&parts)[0].card_kind(), CardKind::Page);
        // 合集里两个稿件：合集卡。
        let season = SeasonFacts { id: 7, index: 0 };
        let mut a = ugc(1, 11, 1, 10);
        a.season = Some(season);
        let mut b = ugc(2, 21, 1, 9);
        b.season = Some(SeasonFacts { id: 7, index: 1 });
        assert_eq!(group(&[a, b])[0].card_kind(), CardKind::Season);
        // 有合集信息但只下了一个稿件的一条：仍是单条卡（基线先看格数）。
        assert_eq!(group(&[a])[0].card_kind(), CardKind::Entry);
    }

    #[test]
    fn root_choice_only_on_desktop() {
        assert_eq!(root_choice(true, Some("/x")), RootChoice::Custom("/x"));
        assert_eq!(root_choice(true, Some("")), RootChoice::Default);
        assert_eq!(root_choice(true, None), RootChoice::Default);
        assert_eq!(root_choice(false, Some("/x")), RootChoice::Default);
    }

    #[test]
    fn download_path_key_is_in_the_settings_table() {
        assert!(crate::settings::spec(DOWNLOAD_PATH_KEY).is_some());
    }
}
