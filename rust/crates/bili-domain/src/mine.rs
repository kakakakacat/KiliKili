//! 模块 5「我的」那几页夹在宿主里的判定（#420）。
//!
//! 接口早已在 Rust（`bili_api::{history, fav, relation, user, user_list}`），
//! 剩下的是「协议没规定、但两端必须一致」的决定：历史卡片的角标与进度、
//! 历史翻页游标、按总数判到底、收藏面板的计数与差集、快速收藏夹回退、
//! 收藏夹详情的点开去哪 / 角标 / 资源串 / 页码倒序与判到底（#424）、
//! 新建 / 编辑收藏夹的字段规则与两种排序的提交串（#425）、追番卡片的说明行与笔记删除用的 id（#426）、关注分组面板的过滤与提交。Flutter 与 Slint 两个宿主都用这里的结果，
//! 自己只管颜色、位置与文案。
//!
//! 每条规则都照搬基线（PiliPlus）当时的 Dart 写法，注释里写明出处，
//! 改规则时两端一起变。

use std::collections::HashSet;

use crate::fav::{FavMedia, FavNote, FavPgcItem};
use crate::user::{HistoryItem, HistoryPage, LaterItem, SubItem};

// ------------------------------------------------------------------ 历史

/// 历史卡片角标是哪一种。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryBadgeKind {
    /// 「已收藏」。文案由宿主给。
    Fav,
    /// 服务端给的 `badge` 文案（「番剧」「直播中」…）。
    Badge,
}

/// 历史卡片的角标。只给「哪一种、是否置灰、文案所需的值」，颜色与位置
/// 是宿主的事（位置随 [`HistoryProgressView::has_duration`] 变）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryBadge {
    pub kind: HistoryBadgeKind,
    /// [`HistoryBadgeKind::Badge`] 时是服务端文案，否则为 `None`。
    pub text: Option<String>,
    /// 置灰。「已收藏」恒置灰；直播条目未开播时 `badge` 置灰。
    pub muted: bool,
}

/// 历史卡片封面上的进度角标与进度条。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HistoryProgressView {
    /// 有时长（`duration` 非空非 0）。没有时长时不显示进度角标，
    /// 角标位置也不同。
    pub has_duration: bool,
    /// `progress == -1`：显示「已看完」，进度条满格。
    pub finished: bool,
    /// 画进度条：有时长且 `progress` 非空非 0。
    pub show_bar: bool,
    /// 进度条比例，`0..=1` 之外的值不截断（与基线一致）。`show_bar` 为
    /// 假时是 0。
    pub ratio: f64,
}

/// 点开一条历史去哪里。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryOpenKind {
    /// 专栏 / 文集（`business` 含 `article`）。id 见 [`HistoryItem::article_id`]。
    Article,
    /// 直播间，正在直播。
    Live,
    /// 直播间，未开播：宿主提示「直播未开播」，不跳转。
    LiveOffline,
    /// 番剧（按 `epid`）。
    Pgc,
    /// 课程（按 `uri`）。
    Cheese,
    /// 其余一律当普通稿件。
    Video,
}

impl HistoryItem {
    fn business(&self) -> &str {
        self.history.business.as_deref().unwrap_or_default()
    }

    /// 角标。基线 `HistoryItemModel.label`：「已收藏」优先于 `badge`；
    /// 直播条目没在播（`live_status != 1`）时 `badge` 置灰。
    #[must_use]
    pub fn badge_view(&self) -> Option<HistoryBadge> {
        if self.is_fav == Some(1) {
            return Some(HistoryBadge {
                kind: HistoryBadgeKind::Fav,
                text: None,
                muted: true,
            });
        }
        let badge = self.badge.as_deref().filter(|b| !b.is_empty())?;
        Some(HistoryBadge {
            kind: HistoryBadgeKind::Badge,
            text: Some(badge.to_owned()),
            muted: self.business() == "live" && self.live_status != Some(1),
        })
    }

    /// 进度角标与进度条。基线 `HistoryItemModel.progressIndicator` 与列表
    /// 卡片里内联的那一份。
    #[must_use]
    pub fn progress_view(&self) -> HistoryProgressView {
        let duration = self.duration.filter(|&d| d != 0);
        let has_duration = duration.is_some();
        let finished = self.is_finished();
        let progress = self.progress.filter(|&p| p != 0);
        let (show_bar, ratio) = match (progress, duration) {
            (Some(_), Some(_)) if finished => (true, 1.0),
            #[allow(clippy::cast_precision_loss)]
            (Some(p), Some(d)) => (true, p as f64 / d as f64),
            _ => (false, 0.0),
        };
        HistoryProgressView {
            has_duration,
            finished,
            show_bar,
            ratio,
        }
    }

    /// 已看完（`progress == -1`）。「删除已看记录」按它筛。
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.progress == Some(-1)
    }

    /// 删除接口认的 id：`${business}_${kid}`。同一列表里唯一，宿主也拿它
    /// 当多选的 id。
    #[must_use]
    pub fn del_id(&self) -> String {
        format!("{}_{}", self.business(), self.kid.unwrap_or_default())
    }

    /// 菜单里给不给「稍后再看」。基线：番剧、`badge == "番剧"`、分区名含
    /// 「动画」、直播、专栏都不给。
    #[must_use]
    pub fn can_watch_later(&self) -> bool {
        let business = self.business();
        business != "pgc"
            && self.badge.as_deref() != Some("番剧")
            && !self.tag_name.as_deref().is_some_and(|t| t.contains("动画"))
            && business != "live"
            && !business.contains("article")
    }

    /// 点开去哪里。基线 `onPushHistory` 的分支顺序：专栏 → 直播 → 番剧 →
    /// 课程 → 其余当稿件。
    #[must_use]
    pub fn open_kind(&self) -> HistoryOpenKind {
        match self.business() {
            b if b.contains("article") => HistoryOpenKind::Article,
            "live" if self.live_status == Some(1) => HistoryOpenKind::Live,
            "live" => HistoryOpenKind::LiveOffline,
            "pgc" => HistoryOpenKind::Pgc,
            "cheese" => HistoryOpenKind::Cheese,
            _ => HistoryOpenKind::Video,
        }
    }

    /// 专栏条目的跳转 id：文集（`article-list`）用 `cid`，其余用 `oid`。
    #[must_use]
    pub fn article_id(&self) -> Option<i64> {
        if self.business() == "article-list" {
            self.history.cid
        } else {
            self.history.oid
        }
    }
}

/// 从观看记录点进稿件时停在第几 P（0 起）。`part_cids` 是详情里各 P 的
/// cid。基线 `onPushHistory`：记录带 cid 就用它；没有 cid 时按记录的
/// `page`（1 起）换出那一 P 的 cid（`ab2c(part: page)`）；都对不上时第一 P。
#[must_use]
pub fn resume_part(part_cids: &[Option<i64>], cid: Option<i64>, page: Option<i64>) -> usize {
    if let Some(cid) = cid
        && let Some(i) = part_cids.iter().position(|c| *c == Some(cid))
    {
        return i;
    }
    page.and_then(|p| usize::try_from(p - 1).ok())
        .filter(|&i| i < part_cids.len())
        .unwrap_or(0)
}

/// 历史翻页的下一页游标。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HistoryCursor {
    /// 本页是空页：到底了，`max` / `view_at` 都清空。
    pub is_end: bool,
    /// 下一页的 `max`：本页最后一条的 `oid`。
    pub max: Option<i64>,
    /// 下一页的 `view_at`：本页最后一条的观看时间。
    pub view_at: Option<i64>,
}

impl HistoryPage {
    /// 下一页游标。基线 `HistoryController.customHandleResponse`：取本页
    /// 最后一条的 `oid` / `view_at`，空页判到底。
    #[must_use]
    pub fn next_cursor(&self) -> HistoryCursor {
        self.list.last().map_or(
            HistoryCursor {
                is_end: true,
                ..Default::default()
            },
            |last| HistoryCursor {
                is_end: false,
                max: last.history.oid,
                view_at: last.view_at,
            },
        )
    }
}

// ------------------------------------------------------------ 稍后再看

/// 稍后再看卡片角标是哪一种（#421）。文案除 [`LaterBadgeKind::Pgc`] 外由宿主给。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaterBadgeKind {
    /// 「充电专属」，宿主用错误色。
    Charging,
    /// 「合作」。
    Cooperation,
    /// 番剧角标，文案是服务端的 `pgc_label`。
    Pgc,
    /// 「课堂」。
    Pugv,
}

/// 稍后再看卡片的角标。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaterBadge {
    pub kind: LaterBadgeKind,
    /// [`LaterBadgeKind::Pgc`] 时是服务端文案，否则为 `None`。
    pub text: Option<String>,
    /// 封面顶部有一行信息（时长或播放 / 弹幕数）：角标要让到它下面。
    /// 基线 `laterLabel` 的 `top` 54 / 6 就按它分。
    pub below_top_row: bool,
}

/// 稍后再看卡片封面上的进度角标与进度条。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LaterProgressView {
    /// 有进度（`progress` 与 `duration` 都非空非 0）：显示「看到哪」角标与进度条。
    pub has_progress: bool,
    /// `progress == -1`：角标是「已看完」，进度条满格。
    pub finished: bool,
    /// 进度条比例；`has_progress` 为假时是 0。
    pub ratio: f64,
    /// 没有进度、但有时长（`> 0`）：角标只显示时长。
    pub show_duration: bool,
}

/// 点开一条稍后再看去哪（#423）。基线 `onPushLater` 的分支顺序：课程 →
/// 番剧（有 `ep_id` 进分集，否则有 `redirect_url` 按链接进，都没有不动）→
/// 普通稿件。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaterOpenKind {
    /// 课程（`is_pugv`），按 `aid` 当 `season_id` 打开。
    Pugv,
    /// 番剧，按 `ep_id` 打开。
    PgcEpisode,
    /// 番剧，没有 `ep_id`，按 `redirect_url` 打开。
    PgcRedirect,
    /// 番剧但两者都没有：基线什么也不做。
    PgcUnavailable,
    /// 普通稿件，进详情页。
    Video,
}

impl LaterItem {
    /// 番剧条目按番剧排版：标题用季名、不显示 UP 主与播放数。基线
    /// `VideoCardHLater` 的 `isPgc && seasonTitle != null`。
    #[must_use]
    pub fn is_pgc_card(&self) -> bool {
        self.is_pgc == Some(true) && self.season_title.is_some()
    }

    /// 角标。基线 `laterLabel` 的优先级：充电专属 → 合作 → 番剧标签 → 课堂。
    #[must_use]
    pub fn badge_view(&self) -> Option<LaterBadge> {
        let below_top_row = self.duration.is_some_and(|d| d > 0)
            || (self.is_pgc != Some(true) && (self.view.is_some() || self.danmaku.is_some()));
        let (kind, text) = if self.is_charging {
            (LaterBadgeKind::Charging, None)
        } else if self.is_cooperation == Some(1) {
            (LaterBadgeKind::Cooperation, None)
        } else if let Some(label) = &self.pgc_label {
            (LaterBadgeKind::Pgc, Some(label.clone()))
        } else if self.is_pugv == Some(true) {
            (LaterBadgeKind::Pugv, None)
        } else {
            return None;
        };
        Some(LaterBadge {
            kind,
            text,
            below_top_row,
        })
    }

    /// 「播放全部」能不能从这一条起播（#433）：要有 cid，番剧条目不算
    /// （基线 `toViewPlayAll` 跳过 `cid == null || pgcLabel` 非空的）。
    #[must_use]
    pub fn starts_play_all(&self) -> bool {
        self.cid.is_some() && self.pgc_label.as_deref().is_none_or(str::is_empty)
    }

    /// 点开去哪。见 [`LaterOpenKind`]。
    #[must_use]
    pub fn open_kind(&self) -> LaterOpenKind {
        if self.is_pugv == Some(true) {
            LaterOpenKind::Pugv
        } else if self.is_pgc == Some(true) {
            if self.ep_id.is_some() {
                LaterOpenKind::PgcEpisode
            } else if self.redirect_url.as_deref().is_some_and(|u| !u.is_empty()) {
                LaterOpenKind::PgcRedirect
            } else {
                LaterOpenKind::PgcUnavailable
            }
        } else {
            LaterOpenKind::Video
        }
    }

    /// 进度角标与进度条。基线 `laterProgressIndicator` 与列表卡片里内联的那一份。
    #[must_use]
    pub fn progress_view(&self) -> LaterProgressView {
        let duration = self.duration.filter(|&d| d != 0);
        let progress = self.progress.filter(|&p| p != 0);
        match (progress, duration) {
            (Some(p), Some(d)) => LaterProgressView {
                has_progress: true,
                finished: p == -1,
                #[allow(clippy::cast_precision_loss)]
                ratio: if p == -1 { 1.0 } else { p as f64 / d as f64 },
                show_duration: false,
            },
            _ => LaterProgressView {
                has_progress: false,
                finished: false,
                ratio: 0.0,
                show_duration: self.duration.is_some_and(|d| d > 0),
            },
        }
    }
}

// ------------------------------------------------------------ 我的订阅

/// 订阅条目是哪一类（协议的 `type`）。宿主据此给「收藏夹」「合集」「其它(n)」
/// 的文案，并决定点开去收藏夹详情还是订阅详情（基线 `SubItemLabel.type2Label`
/// 与 `onPushSub`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubKind {
    /// `11`：收藏夹，点开进收藏夹详情。
    Fav,
    /// `21`：合集。
    Season,
    /// 其余，文案带上原始 `type`。
    Other,
}

impl SubItem {
    /// 这一项是哪一类。
    #[must_use]
    pub fn kind_view(&self) -> SubKind {
        match self.kind {
            Some(11) => SubKind::Fav,
            Some(21) => SubKind::Season,
            _ => SubKind::Other,
        }
    }

    /// 已失效（`state == 1`）：点开只提示「该…已失效」。
    #[must_use]
    pub fn is_invalid(&self) -> bool {
        self.state == Some(1)
    }
}

// ------------------------------------------------------------ 按总数判到底

/// 已加载条数达到服务端总数就判到底。稍后再看（`count`）与黑名单
/// （`total`）都这么判；总数未知（`None`）时不判到底。
#[must_use]
pub fn reached_total(loaded: usize, total: Option<i64>) -> bool {
    total.is_some_and(|t| i64::try_from(loaded).unwrap_or(i64::MAX) >= t)
}

// ------------------------------------------------------------ 收藏面板

/// 收藏夹属性位：基线 `BiliUtils.isPublicFav`——`attr & 1 == 0` 为公开。
#[must_use]
pub fn fav_folder_is_public(attr: i64) -> bool {
    attr & 1 == 0
}

/// 基线 `BiliUtils.isDefaultFav`：`attr & 2 == 0`。名字照搬基线，满额
/// 判定与编辑页的「默认收藏夹不能改名/删除」都按它。
#[must_use]
pub fn fav_folder_is_default(attr: i64) -> bool {
    attr & 2 == 0
}

/// 收藏夹已满：默认收藏夹 50000，其余 1000（基线 `isFavFolderFull`）。
#[must_use]
pub fn fav_folder_is_full(attr: i64, count: i64) -> bool {
    count
        >= if fav_folder_is_default(attr) {
            50_000
        } else {
            1_000
        }
}

/// 收藏面板一行该显示的内容数：服务端计数，加上本次勾选的增减。
#[must_use]
pub fn fav_display_count(media_count: i64, was_faved: bool, selected: bool) -> i64 {
    match (was_faved, selected) {
        (false, true) => media_count + 1,
        (true, false) => media_count - 1,
        _ => media_count,
    }
}

/// 收藏面板一行：显示计数与是否已满（已满且没勾的行不可点）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FavPanelRow {
    pub count: i64,
    /// 已满且本次没勾：置灰、不可点、文案带「(已满)」。
    pub full: bool,
    pub public: bool,
}

/// 收藏面板一行的状态。
#[must_use]
pub fn fav_panel_row(attr: i64, media_count: i64, was_faved: bool, selected: bool) -> FavPanelRow {
    let count = fav_display_count(media_count, was_faved, selected);
    FavPanelRow {
        count,
        full: fav_folder_is_full(attr, count) && !selected,
        public: fav_folder_is_public(attr),
    }
}

/// 收藏面板提交：加进哪些、移出哪些，以及提交后「已收藏」该是什么。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FavSubmit {
    pub add: Vec<i64>,
    pub del: Vec<i64>,
    /// 提交成功后的收藏状态。基线：有新加的，或者原来收藏的夹子没被全部
    /// 移出（原状态未知时按「仍收藏」算）。
    pub faved_after: bool,
}

/// 收藏面板「完成」时的差集。`folders` 是面板上的收藏夹顺序，结果按它排；
/// `faved` 是服务端说已在的夹子（`None` 表示没查到），`selected` 是勾选。
#[must_use]
pub fn fav_submit(folders: &[i64], faved: Option<&[i64]>, selected: &[i64]) -> FavSubmit {
    let faved_set: HashSet<i64> = faved.unwrap_or_default().iter().copied().collect();
    let selected: HashSet<i64> = selected.iter().copied().collect();
    let mut out = FavSubmit::default();
    for &id in folders {
        match (faved_set.contains(&id), selected.contains(&id)) {
            (false, true) => out.add.push(id),
            (true, false) => out.del.push(id),
            _ => {}
        }
    }
    out.faved_after = !out.add.is_empty() || faved.is_none_or(|_| faved_set.len() != out.del.len());
    out
}

/// 面板打开时服务端说已在哪些夹子：`fav_state == 1` 的那些。
#[must_use]
pub fn fav_faved_ids(folders: &[(i64, Option<i64>)]) -> Vec<i64> {
    folders
        .iter()
        .filter(|(_, state)| *state == Some(1))
        .map(|&(id, _)| id)
        .collect()
}

/// 快速收藏落到哪个夹子。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuickFavPick {
    /// 选中的夹子；列表为空时为 `None`。
    pub folder: Option<i64>,
    /// 记住的夹子已不在列表里：宿主应清掉那条记录。
    pub forget_remembered: bool,
}

/// 快速收藏夹回退（基线 `FavMixin.favFolderId`）：记住的夹子还在就用它，
/// 不在就清掉记录、取列表第一个。
#[must_use]
pub fn quick_fav_folder(folders: &[i64], remembered: Option<i64>) -> QuickFavPick {
    match remembered {
        Some(id) if folders.contains(&id) => QuickFavPick {
            folder: Some(id),
            forget_remembered: false,
        },
        Some(_) => QuickFavPick {
            folder: folders.first().copied(),
            forget_remembered: true,
        },
        None => QuickFavPick {
            folder: folders.first().copied(),
            forget_remembered: false,
        },
    }
}

// ------------------------------------------------------------ 收藏夹详情

/// 点开收藏夹里的一项去哪（#424）。基线 `FavVideoCardH._onTap` 的分支顺序：
/// 失效（`attr` 为 1 或 9）→ UP 主空间；音频（`type == 12`）→ 音频页；
/// 番剧（`type == 24`）→ 番剧页；其余按稿件进详情页。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FavMediaOpenKind {
    /// 已失效（1 其他原因删除、9 UP 主自己删除）：去 UP 主空间。
    Space,
    /// 音频，按 `id` 打开。
    Audio,
    /// 番剧，按 `ogv_season_id` + `id`（ep）打开。
    Pgc,
    /// 稿件。
    Video,
}

/// 收藏夹里一项的角标（基线 `type == 12 ? '音频' : ogv.type_name`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FavMediaBadge {
    /// 音频；文案由宿主给。
    Audio,
    /// 番剧的类型名（「番剧」「电影」…），服务端给的原文。
    Ogv(String),
}

impl FavMedia {
    /// 「播放全部」能不能从这一条起播（#433）：要有稿件第一 P 的 cid
    /// （基线 `toViewPlayAll` 跳过 `ugcFirstCid == null` 的）。
    #[must_use]
    pub fn starts_play_all(&self) -> bool {
        self.ugc_first_cid.is_some()
    }

    /// 已失效：`attr` 为 1（其他原因删除）或 9（UP 主自己删除）。
    #[must_use]
    pub fn is_invalid(&self) -> bool {
        matches!(self.attr, Some(1 | 9))
    }

    /// 番剧项（`type == 24`）：封面顶部不显示播放 / 弹幕数，标题下显示简介。
    #[must_use]
    pub fn is_ogv(&self) -> bool {
        self.kind == Some(24)
    }

    /// 点开去哪。见 [`FavMediaOpenKind`]。
    #[must_use]
    pub fn open_kind(&self) -> FavMediaOpenKind {
        if self.is_invalid() {
            FavMediaOpenKind::Space
        } else {
            match self.kind {
                Some(12) => FavMediaOpenKind::Audio,
                Some(24) => FavMediaOpenKind::Pgc,
                _ => FavMediaOpenKind::Video,
            }
        }
    }

    /// 角标。空串不算。
    #[must_use]
    pub fn badge(&self) -> Option<FavMediaBadge> {
        if self.kind == Some(12) {
            return Some(FavMediaBadge::Audio);
        }
        self.ogv_type_name
            .as_deref()
            .filter(|t| !t.is_empty())
            .map(|t| FavMediaBadge::Ogv(t.to_owned()))
    }

    /// 写接口认的资源串 `id:type`（取消收藏、复制、移动都用它）。
    #[must_use]
    pub fn resource(&self) -> String {
        format!("{}:{}", self.id.unwrap_or(0), self.kind.unwrap_or(0))
    }
}

/// 取消收藏（批量）的 `resources`：各项的 [`FavMedia::resource`] 按给的
/// 顺序逗号连接（基线 `onRemove`）。
#[must_use]
pub fn fav_resources<S: AsRef<str>>(resources: &[S]) -> String {
    resources
        .iter()
        .map(AsRef::as_ref)
        .collect::<Vec<_>>()
        .join(",")
}

/// 复制 / 移动的 `resources`：**倒序**连接，照搬基线
/// `allChecked.toList().reversed`。为什么倒着发没有记载（多半是服务端按收到
/// 的顺序逐条插进目标收藏夹），没验证过就别改成正序——改错了不报错，只是
/// 目标收藏夹里的顺序反了。
#[must_use]
pub fn fav_move_resources<S: AsRef<str>>(resources: &[S]) -> String {
    resources
        .iter()
        .rev()
        .map(AsRef::as_ref)
        .collect::<Vec<_>>()
        .join(",")
}

/// 「页码倒序」时从哪一页开始（基线 `PageOrderMixin`：`(count / ps).ceil()`）。
/// 正序从 1 开始。
#[must_use]
pub fn page_order_first_page(page_desc: bool, count: i64, ps: i64) -> i64 {
    if page_desc && ps > 0 {
        ((count + ps - 1) / ps).max(1)
    } else {
        1
    }
}

/// 取完一页之后的下一页：倒序往前翻，正序往后翻。
#[must_use]
pub fn page_order_next(page_desc: bool, page: i64) -> i64 {
    if page_desc { page - 1 } else { page + 1 }
}

/// 收藏夹详情取完第 `page` 页后是否到底（基线 `FavDetailController` 的
/// `getDataList` + `checkIsEnd`）：倒序取到第 1 页；正序服务端说
/// `has_more == false`；或者已加载条数达到内容数。空页另由调用方判。
#[must_use]
pub fn fav_detail_reached_end(
    page_desc: bool,
    page: i64,
    has_more: Option<bool>,
    loaded: usize,
    media_count: i64,
) -> bool {
    let by_page = if page_desc {
        page <= 1
    } else {
        has_more == Some(false)
    };
    by_page || i64::try_from(loaded).unwrap_or(i64::MAX) >= media_count
}

/// 订阅的合集详情取完第 `page` 页后是否到底（基线 `SubDetailController.checkIsEnd`）：
/// 倒序取到第 1 页；正序已加载条数达到合集的视频数（视频数未知时不判到底）。
/// 空页另由调用方判。与 [`fav_detail_reached_end`] 不同，这条接口不回
/// `has_more`。
#[must_use]
pub fn sub_detail_reached_end(
    page_desc: bool,
    page: i64,
    loaded: usize,
    media_count: Option<i64>,
) -> bool {
    if page_desc {
        page <= 1
    } else {
        reached_total(loaded, media_count)
    }
}

/// 进订阅的合集详情时是否按页码倒序（基线 `SubDetailController.onInit`：
/// 列表页带来的视频数不为 0 就倒序，从最后一页往前翻）。
#[must_use]
pub fn sub_detail_starts_desc(media_count: Option<i64>) -> bool {
    media_count.unwrap_or(0) != 0
}

// ------------------------------------------------------------ 收藏夹编辑与排序（#425）

/// 收藏夹名称最多几个字（基线 `LengthLimitingTextInputFormatter(20)`）。
pub const FAV_TITLE_MAX_CHARS: usize = 20;
/// 收藏夹简介最多几个字（基线 `LengthLimitingTextInputFormatter(200)`）。
pub const FAV_INTRO_MAX_CHARS: usize = 200;
/// 内容超过这么多的收藏夹不让排序（基线 `onSort`：`mediaCount > 1000`）。
pub const FAV_SORT_MAX_COUNT: i64 = 1000;

/// 新建 / 编辑页哪些字段能动。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FavEditFields {
    /// 显示「封面」一行。
    pub cover: bool,
    /// 名称可改。
    pub title_editable: bool,
    /// 显示「简介」一行。
    pub intro: bool,
}

/// 新建（`attr == None`）或编辑某个收藏夹时的字段：默认收藏夹不能换封面、
/// 不能改名、没有简介，只能切公开 / 私密（基线 `CreateFavPage._buildBody`）。
#[must_use]
pub fn fav_edit_fields(attr: Option<i64>) -> FavEditFields {
    let default = attr.is_some_and(fav_folder_is_default);
    FavEditFields {
        cover: !default,
        title_editable: !default,
        intro: !default,
    }
}

/// 新建 / 编辑提交前的校验失败原因。文案由宿主给。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FavEditInvalid {
    /// 名称为空（基线「名称不能为空」）。
    EmptyTitle,
}

/// 提交前校验。基线只判 `isEmpty`，**不 trim**：全是空格的名称照发，让
/// 服务端回错——改成 trim 会让两端行为不同。
#[must_use]
pub fn fav_edit_check(title: &str) -> Option<FavEditInvalid> {
    title.is_empty().then_some(FavEditInvalid::EmptyTitle)
}

/// 输入框的长度上限：超出的部分截掉（按 Unicode 标量计；基线 Flutter 按
/// 字素簇计，只有带组合符的 emoji 会有出入，服务端另有校验）。
#[must_use]
pub fn fav_edit_clamp(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

/// 接口的 `privacy`：公开 0、私密 1。
#[must_use]
pub fn fav_privacy(is_public: bool) -> i64 {
    i64::from(!is_public)
}

/// 收藏夹内容能不能排序：内容数不超过 [`FAV_SORT_MAX_COUNT`]。
#[must_use]
pub fn fav_sort_allowed(media_count: i64) -> bool {
    media_count <= FAV_SORT_MAX_COUNT
}

/// 收藏夹排序里第 `from` 项能不能挪到第 `to` 项：第一个（默认收藏夹）不动、
/// 也不能被别的挤下去（基线 `FavFolderSortPage.onReorderItem`）。
#[must_use]
pub fn fav_folder_reorder_allowed(from: usize, to: usize) -> bool {
    from != 0 && to != 0
}

/// 收藏夹排序的 `sort`：全部 id 按目标顺序逗号连接。
#[must_use]
pub fn fav_folder_sort_payload(ids: &[i64]) -> String {
    ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",")
}

/// 收藏夹内容排序的一步：把 `items[from]` 挪到 `to`（挪完之后的下标），
/// 返回这一步的操作串 `前一项id:前一项type:本项id:本项type`，挪到最前时
/// 前一项是 `0:0`。`items` 是挪之前的 `(id, type)`。
///
/// 基线 `FavSortPage.onReorderItem`：往前挪，前一项是原列表的 `to - 1`；
/// 往后挪，前一项是原列表的 `to`（本项拿走后它前移了一位）。整次排序把每一步
/// 的串按顺序逗号连接后提交，服务端逐步重放，所以**不能**只发最终顺序。
/// 缺 id / type 的按 0 发（基线会拼出 `null`，同样被服务端拒）。下标越界或
/// 原地不动时返回空。
#[must_use]
pub fn fav_sort_op(items: &[(Option<i64>, Option<i64>)], from: usize, to: usize) -> Option<String> {
    if from == to || from >= items.len() || to >= items.len() {
        return None;
    }
    let prev = if from > to {
        to.checked_sub(1).map(|i| items[i])
    } else {
        Some(items[to])
    };
    let (id, kind) = items[from];
    let (pid, pkind) = prev.map_or((0, 0), |(i, k)| (i.unwrap_or(0), k.unwrap_or(0)));
    Some(format!(
        "{pid}:{pkind}:{}:{}",
        id.unwrap_or(0),
        kind.unwrap_or(0)
    ))
}

// ------------------------------------------------------------ 收藏页其余标签（#426）

impl FavPgcItem {
    /// 追番 / 追剧卡片封面底部那一行（基线 `FavPgcCard`）：最新一集、
    /// 未完结时的更新时间、观看进度，空的跳过，「 · 」连接；全空时为空串
    /// （宿主据此不画这一行）。
    #[must_use]
    pub fn meta(&self) -> String {
        let renewal = if self.is_finish == Some(0) {
            self.renewal_time.as_deref()
        } else {
            None
        };
        [
            self.new_ep_index_show.as_deref(),
            renewal,
            self.progress.as_deref(),
        ]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
    }
}

impl FavNote {
    /// 删除这条笔记用的 id（基线 `FavNoteController.idOf`）：公开笔记用
    /// `cvid`，未发布的用 `note_id`，都没有时退到 `web_url`（只为多选时
    /// 不撞 id；拿它去删会被服务端拒）。取错的表现是删不掉而不是报错。
    #[must_use]
    pub fn del_id(&self, published: bool) -> String {
        let id = if published {
            self.cvid.as_deref()
        } else {
            self.note_id.as_deref()
        };
        id.or(self.web_url.as_deref())
            .unwrap_or_default()
            .to_owned()
    }
}

// ------------------------------------------------------------ 关注分组面板

/// 「设置关注分组」面板的分组：去掉「默认分组」（`tagid == 0`，只去第一个，
/// 与基线 `removeFirstWhere` 一致）。
#[must_use]
pub fn group_panel_tags<T>(mut tags: Vec<T>, tagid: impl Fn(&T) -> Option<i64>) -> Vec<T> {
    if let Some(i) = tags.iter().position(|t| tagid(t) == Some(0)) {
        tags.remove(i);
    }
    tags
}

/// 勾选 / 取消一个分组之后组内人数：勾上 +1，取消 −1。
#[must_use]
pub fn group_count_after_toggle(count: i64, checked_now: bool) -> i64 {
    if checked_now { count + 1 } else { count - 1 }
}

/// 分组面板提交。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupSubmit {
    /// 接口的 `tagids`：勾选按顺序逗号连接；一个都没勾时是 `"0"`（默认分组）。
    pub tag_ids: String,
    /// 一个都没勾：按钮文案是「保存至默认分组」。
    pub to_default: bool,
}

/// 分组面板提交参数。
#[must_use]
pub fn group_submit(selected: &[i64]) -> GroupSubmit {
    if selected.is_empty() {
        return GroupSubmit {
            tag_ids: "0".to_owned(),
            to_default: true,
        };
    }
    GroupSubmit {
        tag_ids: selected
            .iter()
            .map(i64::to_string)
            .collect::<Vec<_>>()
            .join(","),
        to_default: false,
    }
}

/// 「设置关注分组」保存成功后交给调用方的结果码（基线
/// `RequestUtils.actionRelationMod`：新分组里有特别关注 `-10` 就是
/// [`crate::user_list::MOD_SPECIAL_ADDED`]，否则 [`crate::user_list::MOD_FOLLOWED`]）。
/// 关注列表据此切这一行的状态。
#[must_use]
pub fn group_save_mod(selected: &[i64]) -> i64 {
    if selected.contains(&-10) {
        crate::user_list::MOD_SPECIAL_ADDED
    } else {
        crate::user_list::MOD_FOLLOWED
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn fav_media_open_kind_follows_baseline_order() {
        let m = |attr, kind| FavMedia {
            attr,
            kind,
            ..FavMedia::default()
        };
        assert_eq!(m(Some(9), Some(2)).open_kind(), FavMediaOpenKind::Space);
        assert_eq!(m(Some(1), Some(24)).open_kind(), FavMediaOpenKind::Space);
        assert_eq!(m(Some(0), Some(12)).open_kind(), FavMediaOpenKind::Audio);
        assert_eq!(m(None, Some(24)).open_kind(), FavMediaOpenKind::Pgc);
        assert_eq!(m(Some(16), Some(2)).open_kind(), FavMediaOpenKind::Video);
        assert!(m(Some(9), None).is_invalid());
        assert!(!m(Some(16), None).is_invalid());
    }

    #[test]
    fn fav_media_badge_prefers_audio_then_ogv_name() {
        let audio = FavMedia {
            kind: Some(12),
            ogv_type_name: Some("番剧".to_owned()),
            ..FavMedia::default()
        };
        assert_eq!(audio.badge(), Some(FavMediaBadge::Audio));
        let ogv = FavMedia {
            kind: Some(24),
            ogv_type_name: Some("电影".to_owned()),
            ..FavMedia::default()
        };
        assert_eq!(ogv.badge(), Some(FavMediaBadge::Ogv("电影".to_owned())));
        let empty = FavMedia {
            kind: Some(2),
            ogv_type_name: Some(String::new()),
            ..FavMedia::default()
        };
        assert_eq!(empty.badge(), None);
    }

    #[test]
    fn fav_resources_keep_and_reverse_order() {
        let a = FavMedia {
            id: Some(1),
            kind: Some(2),
            ..FavMedia::default()
        };
        let b = FavMedia {
            id: Some(3),
            kind: Some(24),
            ..FavMedia::default()
        };
        let r = [a.resource(), b.resource()];
        assert_eq!(fav_resources(&r), "1:2,3:24");
        assert_eq!(fav_move_resources(&r), "3:24,1:2");
    }

    #[test]
    fn page_order_walks_backwards_when_desc() {
        assert_eq!(page_order_first_page(false, 95, 20), 1);
        assert_eq!(page_order_first_page(true, 95, 20), 5);
        assert_eq!(page_order_first_page(true, 100, 20), 5);
        assert_eq!(page_order_first_page(true, 0, 20), 1);
        assert_eq!(page_order_next(true, 5), 4);
        assert_eq!(page_order_next(false, 5), 6);
    }

    #[test]
    fn fav_detail_end_rules() {
        assert!(fav_detail_reached_end(true, 1, Some(true), 3, 100));
        assert!(!fav_detail_reached_end(true, 2, Some(false), 3, 100));
        assert!(fav_detail_reached_end(false, 2, Some(false), 3, 100));
        assert!(!fav_detail_reached_end(false, 2, Some(true), 3, 100));
        assert!(fav_detail_reached_end(false, 2, None, 100, 100));
    }

    #[test]
    fn sub_detail_end_by_page_or_count() {
        // 倒序：取到第 1 页才到底，与条数无关。
        assert!(sub_detail_reached_end(true, 1, 3, Some(100)));
        assert!(!sub_detail_reached_end(true, 2, 100, Some(100)));
        // 正序：条数够了到底；视频数未知不判到底。
        assert!(sub_detail_reached_end(false, 5, 100, Some(100)));
        assert!(!sub_detail_reached_end(false, 5, 99, Some(100)));
        assert!(!sub_detail_reached_end(false, 5, 99, None));
        assert!(sub_detail_starts_desc(Some(3)));
        assert!(!sub_detail_starts_desc(Some(0)));
        assert!(!sub_detail_starts_desc(None));
    }
    use crate::user::HistoryRef;

    fn later() -> LaterItem {
        LaterItem::default()
    }

    #[test]
    fn resume_part_prefers_cid_then_page() {
        let parts = [Some(11), Some(22), Some(33)];
        assert_eq!(resume_part(&parts, Some(33), Some(1)), 2);
        assert_eq!(resume_part(&parts, None, Some(2)), 1);
        assert_eq!(resume_part(&parts, Some(99), Some(3)), 2);
        assert_eq!(resume_part(&parts, None, Some(9)), 0);
        assert_eq!(resume_part(&parts, None, Some(0)), 0);
        assert_eq!(resume_part(&[], Some(1), Some(1)), 0);
    }

    #[test]
    fn later_badge_follows_baseline_priority() {
        assert_eq!(later().badge_view(), None);
        let mut i = later();
        i.is_pugv = Some(true);
        i.pgc_label = Some("番剧".to_owned());
        i.is_cooperation = Some(1);
        i.is_charging = true;
        assert_eq!(i.badge_view().unwrap().kind, LaterBadgeKind::Charging);
        i.is_charging = false;
        assert_eq!(i.badge_view().unwrap().kind, LaterBadgeKind::Cooperation);
        i.is_cooperation = None;
        let b = i.badge_view().unwrap();
        assert_eq!(
            (b.kind, b.text.as_deref()),
            (LaterBadgeKind::Pgc, Some("番剧"))
        );
        i.pgc_label = None;
        assert_eq!(i.badge_view().unwrap().kind, LaterBadgeKind::Pugv);
    }

    #[test]
    fn later_badge_moves_below_the_top_row() {
        let mut i = later();
        i.is_pugv = Some(true);
        assert!(!i.badge_view().unwrap().below_top_row);
        i.view = Some(3);
        assert!(i.badge_view().unwrap().below_top_row);
        // 番剧不显示播放数，那一行不在。
        i.is_pgc = Some(true);
        assert!(!i.badge_view().unwrap().below_top_row);
        i.duration = Some(60);
        assert!(i.badge_view().unwrap().below_top_row);
    }

    #[test]
    fn later_progress_matches_baseline() {
        let mut i = later();
        let v = i.progress_view();
        assert!(!v.has_progress && !v.show_duration);
        i.duration = Some(100);
        assert!(i.progress_view().show_duration);
        i.progress = Some(25);
        let v = i.progress_view();
        assert!(v.has_progress && !v.finished && !v.show_duration);
        assert!((v.ratio - 0.25).abs() < f64::EPSILON);
        i.progress = Some(-1);
        let v = i.progress_view();
        assert!(v.finished && (v.ratio - 1.0).abs() < f64::EPSILON);
        // 进度为 0 当作没看过。
        i.progress = Some(0);
        assert!(!i.progress_view().has_progress);
    }

    #[test]
    fn later_open_kind_follows_baseline_order() {
        let mut l = later();
        assert_eq!(l.open_kind(), LaterOpenKind::Video);
        l.is_pgc = Some(true);
        assert_eq!(l.open_kind(), LaterOpenKind::PgcUnavailable);
        l.redirect_url = Some(String::new());
        assert_eq!(l.open_kind(), LaterOpenKind::PgcUnavailable);
        l.redirect_url = Some("https://example.invalid/ep".to_owned());
        assert_eq!(l.open_kind(), LaterOpenKind::PgcRedirect);
        l.ep_id = Some(1);
        assert_eq!(l.open_kind(), LaterOpenKind::PgcEpisode);
        // 课程优先于番剧。
        l.is_pugv = Some(true);
        assert_eq!(l.open_kind(), LaterOpenKind::Pugv);
    }

    #[test]
    fn later_pgc_card_needs_a_season_title() {
        let mut i = later();
        i.is_pgc = Some(true);
        assert!(!i.is_pgc_card());
        i.season_title = Some("季".to_owned());
        assert!(i.is_pgc_card());
    }

    #[test]
    fn sub_kind_and_invalid() {
        let mut s = SubItem::default();
        assert_eq!(s.kind_view(), SubKind::Other);
        s.kind = Some(11);
        assert_eq!(s.kind_view(), SubKind::Fav);
        s.kind = Some(21);
        assert_eq!(s.kind_view(), SubKind::Season);
        assert!(!s.is_invalid());
        s.state = Some(1);
        assert!(s.is_invalid());
    }

    fn item(business: &str) -> HistoryItem {
        HistoryItem {
            history: HistoryRef {
                business: Some(business.to_owned()),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn badge_prefers_fav_and_mutes_offline_live() {
        let mut it = item("archive");
        it.badge = Some("番剧".into());
        it.is_fav = Some(1);
        assert_eq!(
            it.badge_view(),
            Some(HistoryBadge {
                kind: HistoryBadgeKind::Fav,
                text: None,
                muted: true
            })
        );
        it.is_fav = Some(0);
        assert_eq!(
            it.badge_view(),
            Some(HistoryBadge {
                kind: HistoryBadgeKind::Badge,
                text: Some("番剧".into()),
                muted: false
            })
        );

        let mut live = item("live");
        live.badge = Some("直播中".into());
        live.live_status = Some(0);
        assert!(live.badge_view().is_some_and(|b| b.muted));
        live.live_status = Some(1);
        assert!(live.badge_view().is_some_and(|b| !b.muted));

        live.badge = Some(String::new());
        assert_eq!(live.badge_view(), None);
        live.badge = None;
        assert_eq!(live.badge_view(), None);
    }

    #[test]
    fn progress_view_rules() {
        let mut it = item("archive");
        it.duration = Some(200);
        it.progress = Some(50);
        let v = it.progress_view();
        assert!(v.has_duration && v.show_bar && !v.finished);
        assert!((v.ratio - 0.25).abs() < 1e-9);

        it.progress = Some(-1);
        let v = it.progress_view();
        assert!(v.finished && v.show_bar);
        assert!((v.ratio - 1.0).abs() < 1e-9);

        it.progress = Some(0);
        let v = it.progress_view();
        assert!(v.has_duration && !v.show_bar);

        it.progress = Some(30);
        it.duration = Some(0);
        let v = it.progress_view();
        assert!(!v.has_duration && !v.show_bar);
        it.duration = None;
        assert!(!it.progress_view().has_duration);
    }

    #[test]
    fn del_id_and_finished() {
        let mut it = item("archive");
        it.kid = Some(42);
        assert_eq!(it.del_id(), "archive_42");
        assert!(!it.is_finished());
        it.progress = Some(-1);
        assert!(it.is_finished());
    }

    #[test]
    fn watch_later_menu() {
        assert!(item("archive").can_watch_later());
        assert!(!item("pgc").can_watch_later());
        assert!(!item("live").can_watch_later());
        assert!(!item("article").can_watch_later());
        assert!(!item("article-list").can_watch_later());
        let mut it = item("archive");
        it.badge = Some("番剧".into());
        assert!(!it.can_watch_later());
        let mut it = item("archive");
        it.tag_name = Some("日常动画".into());
        assert!(!it.can_watch_later());
    }

    #[test]
    fn open_kind_and_article_id() {
        let mut a = item("article-list");
        a.history.cid = Some(7);
        a.history.oid = Some(8);
        assert_eq!(a.open_kind(), HistoryOpenKind::Article);
        assert_eq!(a.article_id(), Some(7));
        a.history.business = Some("article".into());
        assert_eq!(a.article_id(), Some(8));

        let mut live = item("live");
        assert_eq!(live.open_kind(), HistoryOpenKind::LiveOffline);
        live.live_status = Some(1);
        assert_eq!(live.open_kind(), HistoryOpenKind::Live);
        assert_eq!(item("pgc").open_kind(), HistoryOpenKind::Pgc);
        assert_eq!(item("cheese").open_kind(), HistoryOpenKind::Cheese);
        assert_eq!(item("archive").open_kind(), HistoryOpenKind::Video);
        assert_eq!(HistoryItem::default().open_kind(), HistoryOpenKind::Video);
    }

    #[test]
    fn cursor_from_last_item() {
        let empty = HistoryPage::default();
        assert_eq!(
            empty.next_cursor(),
            HistoryCursor {
                is_end: true,
                max: None,
                view_at: None
            }
        );
        let mut a = item("archive");
        a.history.oid = Some(1);
        a.view_at = Some(100);
        let mut b = item("archive");
        b.history.oid = Some(2);
        b.view_at = Some(90);
        let page = HistoryPage {
            tabs: vec![],
            list: vec![a, b],
        };
        assert_eq!(
            page.next_cursor(),
            HistoryCursor {
                is_end: false,
                max: Some(2),
                view_at: Some(90)
            }
        );
    }

    #[test]
    fn end_by_total() {
        assert!(reached_total(20, Some(20)));
        assert!(reached_total(21, Some(20)));
        assert!(!reached_total(19, Some(20)));
        assert!(reached_total(0, Some(0)));
        assert!(!reached_total(100, None));
    }

    #[test]
    fn fav_attr_and_full() {
        assert!(fav_folder_is_public(0));
        assert!(!fav_folder_is_public(1));
        assert!(fav_folder_is_default(0));
        assert!(!fav_folder_is_default(2));
        assert!(fav_folder_is_full(0, 50_000));
        assert!(!fav_folder_is_full(0, 49_999));
        assert!(fav_folder_is_full(2, 1_000));
        assert!(!fav_folder_is_full(2, 999));
    }

    #[test]
    fn fav_panel_counts() {
        assert_eq!(fav_display_count(10, false, true), 11);
        assert_eq!(fav_display_count(10, true, false), 9);
        assert_eq!(fav_display_count(10, true, true), 10);
        assert_eq!(fav_display_count(10, false, false), 10);
        // 已满的夹子勾上了就不再算满（可以取消）。
        let row = fav_panel_row(2, 999, false, true);
        assert_eq!((row.count, row.full), (1_000, false));
        let row = fav_panel_row(2, 1_000, false, false);
        assert!(row.full);
        assert!(row.public);
    }

    #[test]
    fn fav_submit_diff() {
        let folders = [1, 2, 3, 4];
        let s = fav_submit(&folders, Some(&[1, 2]), &[2, 3]);
        assert_eq!((s.add, s.del, s.faved_after), (vec![3], vec![1], true));
        // 全部移出、没有新加：取消收藏。
        let s = fav_submit(&folders, Some(&[1, 2]), &[]);
        assert_eq!((s.add.len(), s.del, s.faved_after), (0, vec![1, 2], false));
        // 部分移出：仍收藏。
        let s = fav_submit(&folders, Some(&[1, 2]), &[1]);
        assert!(s.faved_after);
        // 原状态未知：按仍收藏算（基线 `null != n`）。
        let s = fav_submit(&folders, None, &[]);
        assert!(s.faved_after);
        assert_eq!(
            fav_faved_ids(&[(1, Some(1)), (2, Some(0)), (3, None)]),
            vec![1]
        );
    }

    #[test]
    fn quick_fav_fallback() {
        assert_eq!(
            quick_fav_folder(&[5, 6], Some(6)),
            QuickFavPick {
                folder: Some(6),
                forget_remembered: false
            }
        );
        assert_eq!(
            quick_fav_folder(&[5, 6], Some(9)),
            QuickFavPick {
                folder: Some(5),
                forget_remembered: true
            }
        );
        assert_eq!(
            quick_fav_folder(&[5, 6], None),
            QuickFavPick {
                folder: Some(5),
                forget_remembered: false
            }
        );
        assert_eq!(quick_fav_folder(&[], None).folder, None);
    }

    #[test]
    fn group_panel_rules() {
        let tags = vec![Some(0), Some(3), Some(0), Some(4)];
        assert_eq!(
            group_panel_tags(tags, |t| *t),
            vec![Some(3), Some(0), Some(4)]
        );
        assert_eq!(group_count_after_toggle(3, true), 4);
        assert_eq!(group_count_after_toggle(3, false), 2);
        assert_eq!(
            group_submit(&[]),
            GroupSubmit {
                tag_ids: "0".into(),
                to_default: true
            }
        );
        assert_eq!(group_submit(&[5, 2]).tag_ids, "5,2");
        assert!(!group_submit(&[5]).to_default);
        assert_eq!(group_save_mod(&[3, -10]), -10);
        assert_eq!(group_save_mod(&[3]), 2);
        assert_eq!(group_save_mod(&[]), 2);
    }

    #[test]
    fn fav_edit_fields_lock_default_folder() {
        let all = FavEditFields {
            cover: true,
            title_editable: true,
            intro: true,
        };
        assert_eq!(fav_edit_fields(None), all);
        // attr & 2 == 0 是默认收藏夹。
        assert_eq!(
            fav_edit_fields(Some(1)),
            FavEditFields {
                cover: false,
                title_editable: false,
                intro: false,
            }
        );
        assert_eq!(fav_edit_fields(Some(2)), all);
    }

    #[test]
    fn fav_edit_check_and_clamp() {
        assert_eq!(fav_edit_check(""), Some(FavEditInvalid::EmptyTitle));
        assert_eq!(fav_edit_check(" "), None);
        assert_eq!(fav_edit_clamp("一二三四五", 3), "一二三");
        assert_eq!(fav_edit_clamp("ab", FAV_TITLE_MAX_CHARS), "ab");
        assert_eq!(fav_privacy(true), 0);
        assert_eq!(fav_privacy(false), 1);
    }

    #[test]
    fn fav_sort_limits() {
        assert!(fav_sort_allowed(1000));
        assert!(!fav_sort_allowed(1001));
        assert!(!fav_folder_reorder_allowed(0, 2));
        assert!(!fav_folder_reorder_allowed(2, 0));
        assert!(fav_folder_reorder_allowed(1, 2));
        assert_eq!(fav_folder_sort_payload(&[3, 1, 2]), "3,1,2");
        assert_eq!(fav_folder_sort_payload(&[]), "");
    }

    #[test]
    fn fav_sort_op_names_the_item_it_lands_after() {
        let items = [
            (Some(10), Some(2)),
            (Some(11), Some(2)),
            (Some(12), Some(12)),
            (None, None),
        ];
        // 往前挪到最前：前一项是 0:0。
        assert_eq!(fav_sort_op(&items, 2, 0).as_deref(), Some("0:0:12:12"));
        // 往前挪一位：落在原列表 to-1 之后。
        assert_eq!(fav_sort_op(&items, 2, 1).as_deref(), Some("10:2:12:12"));
        // 往后挪：落在原列表 to 之后。
        assert_eq!(fav_sort_op(&items, 0, 1).as_deref(), Some("11:2:10:2"));
        assert_eq!(fav_sort_op(&items, 0, 3).as_deref(), Some("0:0:10:2"));
        assert_eq!(fav_sort_op(&items, 1, 1), None);
        assert_eq!(fav_sort_op(&items, 1, 4), None);
    }

    #[test]
    fn pgc_meta_joins_episode_renewal_and_progress() {
        let item = FavPgcItem {
            is_finish: Some(0),
            new_ep_index_show: Some("更新至第12话".to_owned()),
            renewal_time: Some("每周六更新".to_owned()),
            progress: Some("看到第3话".to_owned()),
            ..Default::default()
        };
        assert_eq!(item.meta(), "更新至第12话 · 每周六更新 · 看到第3话");
        // 完结了不显示更新时间；空串跳过。
        let item = FavPgcItem {
            is_finish: Some(1),
            new_ep_index_show: Some(String::new()),
            ..item
        };
        assert_eq!(item.meta(), "看到第3话");
        // 未知是否完结（None）也不显示更新时间（基线 `isFinish == 0`）。
        let item = FavPgcItem {
            renewal_time: Some("每周六更新".to_owned()),
            ..Default::default()
        };
        assert_eq!(item.meta(), "");
    }

    #[test]
    fn note_del_id_follows_published() {
        let note = FavNote {
            cvid: Some("11".to_owned()),
            note_id: Some("22".to_owned()),
            web_url: Some("https://x".to_owned()),
            ..Default::default()
        };
        assert_eq!(note.del_id(true), "11");
        assert_eq!(note.del_id(false), "22");
        let note = FavNote {
            web_url: Some("https://x".to_owned()),
            ..Default::default()
        };
        assert_eq!(note.del_id(true), "https://x");
        assert_eq!(FavNote::default().del_id(false), "");
    }
}
