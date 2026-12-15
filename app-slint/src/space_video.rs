//! UP 主空间「投稿」标签：二级标签与视频 / 充电视频列表（#462，EPIC #352 模块 6）。
//!
//! 对应基线 `MemberContribute`（二级标签）与 `MemberVideo` /
//! `MemberVideoCtr`（列表）。规则都在 `bili_domain::space_rules`：二级标签要不要补
//! 「全部合集/列表」（`space_contribute_items`）、翻一页发哪些参数
//! （`space_archive_query`）、收到一页后的前翻 / 到底 / 条数
//! （`space_archive_outcome`）、「播放全部 / 继续播放」带什么（`space_play_all`）、
//! 卡片的进度与角标（`space_archive_progress` / `space_archive_badge`）。这里只管
//! 什么时候取、怎么摆。
//!
//! - **二级标签**：多于一项才画标签栏。实现「视频」（`video`）、「充电视频」
//!   （`charging_video`）与合集 / 系列（`season_video` / `series`，#463），以及
//!   「全部合集/列表」（`ugcSeason`，#463：合集与列表卡片网格，点开进单个合集 /
//!   列表的全量页 [`SEASON_PAGE`]）；专栏、图文、音频、漫画交给
//!   [`crate::space_posts`]（#464）。主页「查看更多」经 [`preselect`] 指定落到哪一项。
//! - **合集 / 列表**：排序是「默认 / 倒序」；合集一次给全，不翻页（基线
//!   `widget.type != .season` 才到底加载），「共N视频」取本页条数
//!   （`space_archive_outcome`）。播放全部带合集 / 列表 id（`space_play_all`）。
//! - **列表**：排序切换（视频：最新发布 / 最多播放；充电视频：默认 / 倒序）、到底
//!   加载；切到这个标签时才取。列表按（mid, 二级标签）缓存最近几份：从空间点进
//!   视频再返回，列表和位置都还在（基线 keep-alive）。
//! - **定位**：从视频页的 UP 主进来时带 `from_view_aid`（[`crate::nav::open_space_from`]）。
//!   那一条标题加粗、封面上写「上次观看」；右下角「定位至上次观看」：已加载就滚过去，
//!   否则以它为游标重取（带上它本身），之后可「加载上一页」。
//! - **播放全部 / 继续播放**：按 `space_play_all` 的参数交给 [`crate::play_all`]
//!   （`type = 1`，`biz_id` 是 UP 主 mid）。
//! - **点开一张**：普通视频进详情页；番剧进番剧详情播放页（#904），课堂进课堂页（#919）。长按存封面、
//!   右下角菜单没有做。
//!
//! 调试：`KK_NAV=…:space=<mid>,…:space-tab=n,…:space-video-sub=n|space-video-sort|
//! space-video-play|space-video-open=n|space-video-locate|space-video-prev|space-video-more`；
//! `space-from=<mid>-<aid>` 当作从视频页进来。「全部合集/列表」里 `space-video-open=n`
//! 点开第 n 个；单个合集 / 列表页 `space-video-detail-sort|-detail-play|-detail-open=n|
//! -detail-more`。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::space::{SpaceArchiveKind, SpaceArchiveOrder, SpaceArchiveSort};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::{display_format, image_url};
use bili_domain::space::{
    SpaceArchiveItem, SpaceArchivePage, SpaceEpisodicButton, SpaceSeasonSeries,
    SpaceSeasonSeriesPage, SpaceTab2Item,
};
use bili_domain::space_rules::{
    self, SpaceArchiveDirection, SpaceArchiveOrderBy, SpaceArchiveQuery, SpaceArchiveTab,
};
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::{Covers, Pixels};
use crate::retry::LoadError;
use crate::session::{Session, api};
use crate::slots::SlotList;
use crate::{AppWindow, FeedPhase, FooterPhase, SpaceSeason, SpaceVideo, SpaceVideoCard};

/// 单个合集 / 列表全量页的页号（`app.slint` 的 `page`）。
pub const SEASON_PAGE: i32 = 31;

/// 缓存几份列表（同 [`crate::space`] 缓存的人数）。
const CACHE: usize = 8;

/// 「全部合集/列表」二级标签（`space_contribute_items` 补的那一项）。
const GROUPS_PARAM: &str = "ugcSeason";

/// 「全部合集/列表」每页条数（基线 `RustSpace.seasonSeries` 的 `pageSize = 10`）。
const GROUPS_PAGE_SIZE: i64 = 10;

/// 列表摆在哪：投稿标签里，还是单个合集 / 列表的全量页。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    Tab,
    Detail,
}

/// 这里实现的二级标签。
fn tab_of(param: &str) -> Option<SpaceArchiveTab> {
    match param {
        "video" => Some(SpaceArchiveTab::Video),
        "charging_video" => Some(SpaceArchiveTab::Charging),
        "season_video" => Some(SpaceArchiveTab::Season),
        "series" => Some(SpaceArchiveTab::Series),
        _ => None,
    }
}

fn api_kind(tab: SpaceArchiveTab) -> SpaceArchiveKind {
    match tab {
        SpaceArchiveTab::Video => SpaceArchiveKind::Video,
        SpaceArchiveTab::Charging => SpaceArchiveKind::Charging,
        SpaceArchiveTab::Season => SpaceArchiveKind::Season,
        SpaceArchiveTab::Series => SpaceArchiveKind::Series,
        SpaceArchiveTab::Bangumi => SpaceArchiveKind::Bangumi,
        SpaceArchiveTab::Comic => SpaceArchiveKind::Comic,
    }
}

/// 排序按钮的字（基线 `ArchiveOrderTypeApp` / `ArchiveSortTypeApp` 的 label）。
fn sort_text(
    tab: SpaceArchiveTab,
    order: SpaceArchiveOrderBy,
    sort: SpaceArchiveDirection,
) -> &'static str {
    if tab == SpaceArchiveTab::Video {
        match order {
            SpaceArchiveOrderBy::Pubdate => "最新发布",
            SpaceArchiveOrderBy::Click => "最多播放",
        }
    } else {
        match sort {
            SpaceArchiveDirection::Desc => "默认",
            SpaceArchiveDirection::Asc => "倒序",
        }
    }
}

/// 一份列表（某人的某个二级标签）。
#[derive(Debug, Clone)]
struct List {
    mid: i64,
    param: String,
    /// 二级标签的标题（播放全部的列表标题用）。
    title: Option<String>,
    tab: SpaceArchiveTab,
    /// 合集 / 列表 id（`season_video` / `series` 标签与全量页才有）。
    season_id: Option<i64>,
    series_id: Option<i64>,
    items: Vec<SpaceArchiveItem>,
    order: SpaceArchiveOrderBy,
    sort: SpaceArchiveDirection,
    count: Option<i64>,
    next: Option<i64>,
    /// 已翻过的页数（基线 `page`，首屏为 0，每成功一次加一）。
    page: i64,
    end: bool,
    episodic: Option<SpaceEpisodicButton>,
    has_prev: Option<bool>,
    /// 定位模式（基线 `isLocating`）：以 `from_view_aid` 为游标取过、或滚到过它。
    locating: bool,
    /// 首屏游标（定位时是 `from_view_aid`）。
    cursor: Option<String>,
    phase: FeedPhase,
    error: String,
    footer: FooterPhase,
    footer_error: String,
    /// 在飞的请求：0 无、1 刷新 / 往后、2 往前。
    loading: u8,
    generation: u64,
    started: bool,
}

impl List {
    fn new(mid: i64, item: &SpaceTab2Item, tab: SpaceArchiveTab) -> Self {
        Self {
            mid,
            param: list_key(item),
            title: item.title.clone(),
            tab,
            season_id: item.season_id,
            series_id: item.series_id,
            items: Vec::new(),
            order: SpaceArchiveOrderBy::Pubdate,
            sort: SpaceArchiveDirection::Desc,
            count: None,
            next: None,
            page: 0,
            end: false,
            episodic: None,
            has_prev: None,
            locating: false,
            cursor: None,
            phase: FeedPhase::Loading,
            error: String::new(),
            footer: FooterPhase::Idle,
            footer_error: String::new(),
            loading: 0,
            generation: 0,
            started: false,
        }
    }
}

/// 某人的「全部合集/列表」（基线 `SeasonSeriesController`）。
#[derive(Debug, Clone)]
struct Groups {
    mid: i64,
    /// 合集在前、列表在后（基线把两个数组拼成一条）。
    items: Vec<SpaceSeasonSeries>,
    /// 下一次要取的页（基线 `page`，从 1 起）。
    page: i64,
    end: bool,
    phase: FeedPhase,
    error: String,
    footer: FooterPhase,
    footer_error: String,
    loading: bool,
    generation: u64,
    started: bool,
}

impl Groups {
    fn new(mid: i64) -> Self {
        Self {
            mid,
            items: Vec::new(),
            page: 1,
            end: false,
            phase: FeedPhase::Loading,
            error: String::new(),
            footer: FooterPhase::Idle,
            footer_error: String::new(),
            loading: false,
            generation: 0,
            started: false,
        }
    }
}

/// 当前二级标签要开始取首屏时，取哪一种。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Start {
    List,
    Groups,
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    /// 当前这个人。
    mid: i64,
    /// 昵称（播放全部的列表标题）。
    name: String,
    from_view_aid: Option<String>,
    subs: Vec<SpaceTab2Item>,
    sub: usize,
    /// 主页「查看更多」指定的二级标签，下次摆出来时用掉。
    preselect: Option<usize>,
    /// 投稿标签现在是不是摆着的那个。
    active: bool,
    lists: Vec<List>,
    groups: Vec<Groups>,
    /// 投稿标签的网格（#938 虚拟化，见 [`crate::space::grid_slots`]）。
    cards: Rc<SlotList<SpaceVideoCard>>,
    /// 全量页摆的那份列表（mid, param）；param 形如 `season:<id>` / `detail-series:<id>`。
    /// 同一时间只有一份，返回到全量页时就是最后打开的那一份。
    detail: Option<(i64, String)>,
    /// 全量页那位 UP 主的昵称（播放全部的列表标题）。
    detail_name: String,
    detail_cards: Rc<SlotList<SpaceVideoCard>>,
    detail_token: i32,
    /// 每发一次请求加一（跨列表唯一）。
    generation: u64,
    jump_token: i32,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let ui = app.global::<SpaceVideo>();
    let weak = app.as_weak();
    let cards = crate::space::grid_slots(move |extent| {
        if let Some(app) = weak.upgrade() {
            app.global::<SpaceVideo>().set_slot_extent(extent);
        }
    });
    ui.set_items(cards.source());
    ui.set_slots(cards.rows(0));
    ui.set_spots(cards.spots(0));
    // 不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    ui.on_arrange({
        let cards = cards.clone();
        move |view, fresh| cards.arrange(&view, fresh)
    });
    ui.on_select_sub(select_sub);
    ui.on_sort(|| sort(Target::Tab));
    ui.on_play_all(|| play_all(Target::Tab));
    ui.on_clicked(|i| clicked(Target::Tab, i));
    ui.on_load_more(tab_load_more);
    ui.on_retry(|| retry(Target::Tab));
    ui.on_locate(locate);
    ui.on_load_prev(|| load(Target::Tab, Load::Previous));
    ui.on_refresh(tab_refresh);
    let detail = app.global::<SpaceSeason>();
    let weak = app.as_weak();
    let detail_cards = crate::space::grid_slots(move |extent| {
        if let Some(app) = weak.upgrade() {
            app.global::<SpaceSeason>().set_slot_extent(extent);
        }
    });
    detail.set_items(detail_cards.source());
    detail.set_slots(detail_cards.rows(0));
    detail.set_spots(detail_cards.spots(0));
    detail.on_arrange({
        let cards = detail_cards.clone();
        move |view, fresh| cards.arrange(&view, fresh)
    });
    detail.on_sort(|| sort(Target::Detail));
    detail.on_play_all(|| play_all(Target::Detail));
    detail.on_clicked(|i| clicked(Target::Detail, i));
    detail.on_load_more(|| load(Target::Detail, Load::Next));
    detail.on_retry(|| retry(Target::Detail));
    detail.on_refresh(|| load(Target::Detail, Load::Refresh));
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        mid: 0,
        name: String::new(),
        from_view_aid: None,
        subs: Vec::new(),
        sub: 0,
        preselect: None,
        active: false,
        lists: Vec::new(),
        groups: Vec::new(),
        cards,
        detail: None,
        detail_name: String::new(),
        detail_cards,
        detail_token: 0,
        generation: 0,
        jump_token: 0,
    }));
}

/// 空间页摆出来时（[`crate::space`] 的 `publish` 与切标签）调：这个人的投稿
/// 二级标签、投稿标签是不是当前标签。
pub struct Shown<'a> {
    pub mid: i64,
    pub name: Option<&'a str>,
    pub from_view_aid: Option<&'a str>,
    /// `tab2` 里 `contribute` 那一项的 `items`；没有投稿标签时为空。
    pub items: &'a [SpaceTab2Item],
    pub has_season_or_series: bool,
    pub active: bool,
}

pub fn show(shown: &Shown<'_>) {
    let start = with_state(|s| {
        let subs =
            space_rules::space_contribute_items(shown.items.to_vec(), shown.has_season_or_series);
        if s.mid != shown.mid {
            s.sub = 0;
        }
        s.mid = shown.mid;
        s.name = shown.name.unwrap_or_default().to_owned();
        s.from_view_aid = shown
            .from_view_aid
            .filter(|a| !a.is_empty())
            .map(str::to_owned);
        s.subs = subs;
        if let Some(i) = s.preselect.take() {
            s.sub = i;
        }
        if s.sub >= s.subs.len() {
            s.sub = 0;
        }
        s.active = shown.active;
        publish(s);
        if s.active { ensure_list(s) } else { None }
    })
    .flatten();
    begin(start);
}

/// 开始取当前二级标签的首屏。
fn begin(start: Option<Start>) {
    match start {
        Some(Start::List) => load(Target::Tab, Load::Refresh),
        Some(Start::Groups) => groups_load(true),
        None => {}
    }
}

/// 「网页投稿」该去哪（基线 `_toWebArchive`）：当前二级标签是合集 / 列表时
/// 返回它的（合集 id, 列表 id），否则 `(None, None)`（去投稿搜索）。
pub fn current_sub_ids() -> (Option<i64>, Option<i64>) {
    with_state(|s| {
        s.subs
            .get(s.sub)
            .map(|t| (t.season_id, t.series_id))
            .unwrap_or_default()
    })
    .unwrap_or_default()
}

/// 主页「查看更多」指定投稿页落到第 `i` 个二级标签（基线 `contributeInitialIndex`）。
/// 随后 [`crate::space::select_tab`] 切到投稿标签时用掉。
pub fn preselect(i: usize) {
    with_state(|s| s.preselect = Some(i));
}

/// 当前二级标签对应的列表；没有就建一份。返回要不要开始取首屏、取哪种。
fn ensure_list(s: &mut State) -> Option<Start> {
    let item = s.subs.get(s.sub).cloned()?;
    let mid = s.mid;
    if item.param.as_deref() == Some(GROUPS_PARAM) {
        if let Some(i) = s.groups.iter().position(|g| g.mid == mid) {
            let groups = s.groups.remove(i);
            let start = !groups.started;
            s.groups.push(groups);
            return start.then_some(Start::Groups);
        }
        s.groups.push(Groups::new(mid));
        if s.groups.len() > CACHE {
            s.groups.remove(0);
        }
        return Some(Start::Groups);
    }
    let tab = item.param.as_deref().and_then(tab_of)?;
    let param = list_key(&item);
    if let Some(i) = s
        .lists
        .iter()
        .position(|l| l.mid == mid && l.param == param)
    {
        // 挪到最后：最近用过的留得最久。
        let list = s.lists.remove(i);
        let start = !list.started;
        s.lists.push(list);
        return start.then_some(Start::List);
    }
    s.lists.push(List::new(mid, &item, tab));
    evict(s);
    Some(Start::List)
}

/// 二级标签对应列表的键：合集 / 列表的标签可以有好几个（`season_video` /
/// `series` 各一串），要带上 id 才分得开。
fn list_key(item: &SpaceTab2Item) -> String {
    let param = item.param.clone().unwrap_or_default();
    match (item.season_id, item.series_id) {
        (Some(id), _) | (None, Some(id)) => format!("{param}:{id}"),
        (None, None) => param,
    }
}

/// 超出缓存时丢最久没用的那份；全量页摆着的那份不丢。
fn evict(s: &mut State) {
    while s.lists.len() > CACHE {
        let detail = s.detail.clone();
        let Some(i) = s.lists.iter().position(|l| {
            detail
                .as_ref()
                .is_none_or(|(mid, param)| l.mid != *mid || l.param != *param)
        }) else {
            return;
        };
        s.lists.remove(i);
    }
}

/// 摆在 `target` 上的那份列表的（mid, param）。
fn key(s: &State, target: Target) -> Option<(i64, String)> {
    match target {
        Target::Tab => Some((s.mid, list_key(s.subs.get(s.sub)?))),
        Target::Detail => s.detail.clone(),
    }
}

fn current(s: &mut State, target: Target) -> Option<&mut List> {
    let (mid, param) = key(s, target)?;
    s.lists
        .iter_mut()
        .find(|l| l.mid == mid && l.param == param)
}

fn current_ref(s: &State, target: Target) -> Option<&List> {
    let (mid, param) = key(s, target)?;
    s.lists.iter().find(|l| l.mid == mid && l.param == param)
}

/// 投稿标签当前是不是「全部合集/列表」。
fn on_groups(s: &State) -> bool {
    s.subs
        .get(s.sub)
        .is_some_and(|t| t.param.as_deref() == Some(GROUPS_PARAM))
}

/// 投稿标签当前是不是专栏 / 图文 / 音频 / 漫画（#464）。
fn on_posts(s: &State) -> bool {
    s.subs
        .get(s.sub)
        .and_then(|t| t.param.as_deref())
        .and_then(crate::space_posts::kind_of)
        .is_some()
}

fn select_sub(i: i32) {
    let start = with_state(|s| {
        let i = usize::try_from(i).ok().filter(|i| *i < s.subs.len())?;
        s.sub = i;
        let start = ensure_list(s);
        publish(s);
        start
    })
    .flatten();
    begin(start);
}

/// 投稿标签下拉刷新：同到底加载按二级标签分给「全部合集/列表」、
/// [`crate::space_posts`] 或普通投稿列表。
fn tab_refresh() {
    if with_state(|s| on_groups(s)).unwrap_or(false) {
        groups_load(true);
    } else if with_state(|s| on_posts(s)).unwrap_or(false) {
        crate::space_posts::refresh();
    } else {
        load(Target::Tab, Load::Refresh);
    }
}

/// 投稿标签到底：「全部合集/列表」翻下一页，专栏 / 图文 / 音频 / 漫画交给
/// [`crate::space_posts`]，其余列表往后取。
fn tab_load_more() {
    if with_state(|s| on_groups(s)).unwrap_or(false) {
        groups_load(false);
    } else if with_state(|s| on_posts(s)).unwrap_or(false) {
        crate::space_posts::load_more();
    } else {
        load(Target::Tab, Load::Next);
    }
}

// ------------------------------------------------------------------ 取数

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Load {
    /// 首屏 / 刷新（清掉游标）。
    Refresh,
    /// 定位：以 `from_view_aid` 为游标重取首屏（带上它本身）。
    Locate,
    Next,
    Previous,
}

fn retry(target: Target) {
    if target == Target::Tab && with_state(|s| on_groups(s)).unwrap_or(false) {
        let fresh = with_state(|s| {
            let mid = s.mid;
            let g = s.groups.iter_mut().find(|g| g.mid == mid)?;
            if g.items.is_empty() {
                Some(true)
            } else {
                g.footer = FooterPhase::Idle;
                Some(false)
            }
        })
        .flatten()
        .unwrap_or(true);
        groups_load(fresh);
        return;
    }
    let fresh = with_state(|s| {
        let list = current(s, target)?;
        if list.items.is_empty() {
            Some(true)
        } else {
            list.footer = FooterPhase::Idle;
            Some(false)
        }
    })
    .flatten()
    .unwrap_or(true);
    if fresh {
        // 定位取失败时重试仍按定位取。
        let locating = with_state(|s| {
            current_ref(s, target).is_some_and(|l| l.locating && l.cursor.is_some())
        })
        .unwrap_or(false);
        load(
            target,
            if locating {
                Load::Locate
            } else {
                Load::Refresh
            },
        );
    } else {
        load(target, Load::Next);
    }
}

struct Job {
    mid: i64,
    tab: SpaceArchiveTab,
    season_id: Option<i64>,
    series_id: Option<i64>,
    query: SpaceArchiveQuery,
    next: Option<i64>,
    param: String,
    generation: u64,
    rt: Handle,
    session: Arc<Session>,
}

fn load(target: Target, kind: Load) {
    let job = with_state(|s| {
        s.generation += 1;
        let generation = s.generation;
        // 定位只在投稿标签里有。
        let from_view_aid = match target {
            Target::Tab => s.from_view_aid.clone(),
            Target::Detail => None,
        };
        let list = current(s, target)?;
        let mid = list.mid;
        match kind {
            Load::Refresh | Load::Locate => {
                list.page = 0;
                list.next = None;
                list.end = false;
                list.footer = FooterPhase::Idle;
                list.locating = kind == Load::Locate;
                list.cursor = if kind == Load::Locate {
                    from_view_aid
                } else {
                    None
                };
                if list.items.is_empty() || kind == Load::Locate {
                    list.items.clear();
                    list.phase = FeedPhase::Loading;
                }
            }
            Load::Next => {
                // 合集一次给全，基线不到底加载（`widget.type != .season`）。
                if list.loading != 0
                    || list.tab == SpaceArchiveTab::Season
                    || list.end
                    || list.phase != FeedPhase::Ready
                    || list.footer != FooterPhase::Idle
                    || list.items.is_empty()
                {
                    return None;
                }
                list.footer = FooterPhase::Loading;
            }
            Load::Previous => {
                if list.loading != 0 || list.has_prev != Some(true) || !list.locating {
                    return None;
                }
            }
        }
        list.started = true;
        list.generation = generation;
        list.loading = if kind == Load::Previous { 2 } else { 1 };
        let first_page = matches!(kind, Load::Refresh | Load::Locate);
        let first_aid = list.items.first().and_then(|i| i.param.clone());
        let last_aid = if first_page {
            list.cursor.clone()
        } else {
            list.items.last().and_then(|i| i.param.clone())
        };
        let query = space_rules::space_archive_query(
            list.tab,
            kind == Load::Previous,
            list.locating,
            list.page,
            first_aid.as_deref(),
            last_aid.as_deref(),
            list.order,
            list.sort,
        );
        let job = Job {
            mid,
            tab: list.tab,
            season_id: list.season_id,
            series_id: list.series_id,
            query,
            next: list.next,
            param: list.param.clone(),
            generation,
            rt: s.rt.clone(),
            session: s.session.clone(),
        };
        publish_target(s, target);
        Some(job)
    })
    .flatten();
    let Some(job) = job else {
        return;
    };
    let Job {
        mid,
        tab,
        season_id,
        series_id,
        query,
        next,
        param,
        generation,
        rt,
        session,
    } = job;
    rt.spawn(async move {
        let sess = &session;
        let q = &query;
        let result = crate::retry::auto_retry(
            "投稿列表",
            kind != Load::Next && kind != Load::Previous,
            // 基线投稿页空首屏不重试（`customHandleResponse` 恒为真），只重试失败。
            |_: &SpaceArchivePage| false,
            || async move { fetch(sess, tab, mid, q, next, season_id, series_id).await },
        )
        .await;
        let _ =
            slint::invoke_from_event_loop(move || loaded(mid, &param, generation, kind, result));
    });
}

/// 取一页（基线 `RustSpace.spaceArchive`）：挂在 app 域上、APP 签名，不带 Web
/// cookie，凭主账号的 `access_key` 认人。
async fn fetch(
    session: &Session,
    tab: SpaceArchiveTab,
    mid: i64,
    q: &SpaceArchiveQuery,
    next: Option<i64>,
    season_id: Option<i64>,
    series_id: Option<i64>,
) -> Result<SpaceArchivePage, LoadError> {
    let anon = session.get().await;
    let account = session.main_account();
    let mut ctx = account
        .as_ref()
        .and_then(bili_api::account_request::web_context)
        .unwrap_or_else(|| Session::anonymous_context(&anon));
    bili_api::video_rcmd::APP_BASE_URL.clone_into(&mut ctx.base_url);
    ctx.cookie = None;
    let access_key = bili_api::account_request::access_key(account.as_ref());
    let transport = ReqwestTransport::new(TransportConfig::default());
    let order = q.order.map(|o| match o {
        SpaceArchiveOrderBy::Pubdate => SpaceArchiveOrder::Pubdate,
        SpaceArchiveOrderBy::Click => SpaceArchiveOrder::Click,
    });
    let sort = q.sort.map(|d| match d {
        SpaceArchiveDirection::Desc => SpaceArchiveSort::Desc,
        SpaceArchiveDirection::Asc => SpaceArchiveSort::Asc,
    });
    Ok(bili_api::space::fetch_space_archive(
        &transport,
        &ctx,
        api_kind(tab),
        Some(mid),
        q.aid.as_deref(),
        order,
        sort,
        q.page,
        next,
        season_id,
        series_id,
        Some(q.include_cursor),
        access_key.as_deref(),
        bili_api::defaults::APP_KEY,
        bili_api::defaults::APP_SEC,
        chrono::Utc::now().timestamp(),
    )
    .await?)
}

fn loaded(
    mid: i64,
    param: &str,
    generation: u64,
    kind: Load,
    result: Result<SpaceArchivePage, LoadError>,
) {
    with_state(|s| {
        let Some(list) = s
            .lists
            .iter_mut()
            .find(|l| l.mid == mid && l.param == param)
        else {
            return;
        };
        if list.generation != generation {
            return;
        }
        list.loading = 0;
        let mut jump = None;
        match result {
            Ok(p) => {
                let outcome = space_rules::space_archive_outcome(
                    list.tab,
                    list.page == 0,
                    kind == Load::Previous,
                    p.has_next,
                    p.has_prev,
                    p.next,
                    i64::try_from(p.items.len()).unwrap_or(0),
                    p.count,
                );
                if let Some(has_prev) = outcome.has_prev {
                    list.has_prev = Some(has_prev);
                }
                if outcome.reached_end {
                    list.end = true;
                }
                list.count = outcome.count;
                list.episodic = p.episodic_button;
                list.next = p.next;
                let added = p.items.len();
                match kind {
                    Load::Refresh | Load::Locate => {
                        list.items = p.items;
                        // 定位取回来：滚到列表开头（那一条就在开头）。
                        if kind == Load::Locate {
                            jump = Some(-1);
                        }
                    }
                    Load::Next => list.items.extend(p.items),
                    Load::Previous => {
                        list.items.splice(0..0, p.items);
                        // 保持原来看着的那张不动（基线 `_loadPrevAndKeepPos`）。
                        if added > 0 {
                            jump = Some(i32::try_from(added).unwrap_or(0));
                        }
                    }
                }
                list.page += 1;
                list.phase = FeedPhase::Ready;
                list.error.clear();
                list.footer = if list.end && !list.items.is_empty() {
                    FooterPhase::End
                } else {
                    FooterPhase::Idle
                };
            }
            Err(e) => match kind {
                Load::Refresh | Load::Locate => {
                    if list.items.is_empty() {
                        list.phase = FeedPhase::Error;
                        list.error = e.message;
                    }
                }
                Load::Next => {
                    list.footer = FooterPhase::Error;
                    list.footer_error = e.message;
                }
                Load::Previous => {
                    eprintln!("[space-video] 加载上一页失败：{}", e.message);
                }
            },
        }
        let here = Some((mid, param.to_owned()));
        if key(s, Target::Tab) == here {
            publish(s);
            if let Some(i) = jump {
                jump_to(s, i);
            }
        }
        if key(s, Target::Detail) == here {
            publish_detail(s);
        }
    });
}

// ------------------------------------------------------------------ 全部合集 / 列表

/// 取「全部合集/列表」一页（基线 `SeasonSeriesController`）。`fresh` 从第 1 页起。
fn groups_load(fresh: bool) {
    let job = with_state(|s| {
        s.generation += 1;
        let generation = s.generation;
        let mid = s.mid;
        let g = s.groups.iter_mut().find(|g| g.mid == mid)?;
        if fresh {
            g.page = 1;
            g.end = false;
            g.footer = FooterPhase::Idle;
            if g.items.is_empty() {
                g.phase = FeedPhase::Loading;
            }
        } else if g.loading
            || g.end
            || g.phase != FeedPhase::Ready
            || g.footer != FooterPhase::Idle
            || g.items.is_empty()
        {
            return None;
        } else {
            g.footer = FooterPhase::Loading;
        }
        g.started = true;
        g.loading = true;
        g.generation = generation;
        let page = g.page;
        let job = (mid, page, generation, s.rt.clone(), s.session.clone());
        publish(s);
        Some(job)
    })
    .flatten();
    let Some((mid, page, generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let sess = &session;
        let result = crate::retry::auto_retry(
            "合集和列表",
            fresh,
            |p: &SpaceSeasonSeriesPage| p.seasons.is_empty() && p.series.is_empty(),
            || async move { fetch_groups(sess, mid, page).await },
        )
        .await;
        let _ =
            slint::invoke_from_event_loop(move || groups_loaded(mid, generation, fresh, result));
    });
}

/// 基线 `RustSpace.seasonSeries`：Web 接口，主账号。
async fn fetch_groups(
    session: &Session,
    mid: i64,
    page: i64,
) -> Result<SpaceSeasonSeriesPage, LoadError> {
    let anon = session.get().await;
    let ctx = session.context(&anon, api::SEASON_SERIES);
    let transport = ReqwestTransport::new(TransportConfig::default());
    Ok(bili_api::space::fetch_season_series(&transport, &ctx, mid, page, GROUPS_PAGE_SIZE).await?)
}

fn groups_loaded(
    mid: i64,
    generation: u64,
    fresh: bool,
    result: Result<SpaceSeasonSeriesPage, LoadError>,
) {
    with_state(|s| {
        let Some(g) = s.groups.iter_mut().find(|g| g.mid == mid) else {
            return;
        };
        if g.generation != generation {
            return;
        }
        g.loading = false;
        match result {
            Ok(p) => {
                let empty = p.seasons.is_empty() && p.series.is_empty();
                let items = p.seasons.into_iter().chain(p.series);
                if fresh {
                    g.items = items.collect();
                } else {
                    g.items.extend(items);
                }
                // 空页即到底；否则按总数判（`mine::reached_total`，基线 `checkIsEnd`）。
                g.end = empty || bili_domain::mine::reached_total(g.items.len(), p.total);
                g.page += 1;
                g.phase = FeedPhase::Ready;
                g.error.clear();
                g.footer = if g.end && !g.items.is_empty() {
                    FooterPhase::End
                } else {
                    FooterPhase::Idle
                };
            }
            Err(e) => {
                if fresh && g.items.is_empty() {
                    g.phase = FeedPhase::Error;
                    g.error = e.message;
                } else {
                    g.footer = FooterPhase::Error;
                    g.footer_error = e.message;
                }
            }
        }
        if s.mid == mid && on_groups(s) {
            publish(s);
        }
    });
}

/// 点开一个合集 / 列表：全量页（基线 `MemberVideo(type: season / series)` 套
/// 一个标题栏）。合集与列表靠哪个 id 有值区分。
fn open_detail(mid: i64, group: &SpaceSeasonSeries, up_name: &str) {
    // 键形如 `season:<id>` / `detail-series:<id>`（`list_key`），与投稿标签里的
    // `season_video:<id>` / `series:<id>` 分开放：这里每次打开都重建。
    let (tab, kind) = match (group.season_id, group.series_id) {
        (Some(_), _) => (SpaceArchiveTab::Season, "season"),
        (None, Some(_)) => (SpaceArchiveTab::Series, "detail-series"),
        (None, None) => return,
    };
    let opened = with_state(|s| {
        // 每次打开都从头取（基线每次 `Get.to` 一个新页面）。
        let item = SpaceTab2Item {
            title: group.name.clone(),
            param: Some(kind.to_owned()),
            season_id: group.season_id,
            series_id: group.series_id.filter(|_| group.season_id.is_none()),
            ..SpaceTab2Item::default()
        };
        let param = list_key(&item);
        s.lists.retain(|l| l.mid != mid || l.param != param);
        s.lists.push(List::new(mid, &item, tab));
        s.detail = Some((mid, param));
        evict(s);
        up_name.clone_into(&mut s.detail_name);
        s.detail_cards.set_vec(Vec::new());
        s.detail_token = s.detail_token.wrapping_add(1);
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<SpaceSeason>();
            ui.set_title(group.name.clone().unwrap_or_default().into());
            ui.set_scroll_token(s.detail_token);
        }
        publish_detail(s);
    });
    if opened.is_some() {
        crate::nav::open_page(SEASON_PAGE);
        load(Target::Detail, Load::Refresh);
    }
}

// ------------------------------------------------------------------ 摆放

/// 把一份列表的状态写到 `SpaceVideo` / `SpaceSeason` 上（两个 global 的属性同名）。
macro_rules! fill_list {
    ($ui:expr, $list:expr) => {{
        let ui = $ui;
        let list: &List = $list;
        ui.set_phase(list.phase);
        // 只算首屏 / 刷新（`loading == 1` 且不在翻下一页），「加载上一页」有自己的状态。
        ui.set_refreshing(list.loading == 1 && list.footer != FooterPhase::Loading);
        ui.set_error(list.error.as_str().into());
        ui.set_footer(list.footer);
        ui.set_footer_error(list.footer_error.as_str().into());
        ui.set_count_text(
            list.count
                .map(|c| format!("共{c}视频"))
                .unwrap_or_default()
                .into(),
        );
        ui.set_play_text(
            list.episodic
                .as_ref()
                .filter(|b| b.uri.as_ref().is_some_and(|u| !u.is_empty()))
                .map(|b| b.text.clone().unwrap_or_else(|| "播放全部".to_owned()))
                .unwrap_or_default()
                .into(),
        );
        ui.set_sort_text(sort_text(list.tab, list.order, list.sort).into());
    }};
}

fn publish_target(s: &State, target: Target) {
    match target {
        Target::Tab => publish(s),
        Target::Detail => publish_detail(s),
    }
}

fn publish(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    // 专栏 / 图文 / 音频 / 漫画（#464）：只在要摆的那份变了时才重摆。
    crate::space_posts::show(s.mid, s.subs.get(s.sub).filter(|_| on_posts(s)), s.active);
    let ui = app.global::<SpaceVideo>();
    let titles: Vec<SharedString> = s
        .subs
        .iter()
        .map(|t| t.title.clone().unwrap_or_default().into())
        .collect();
    ui.set_subs(ModelRc::new(VecModel::from(titles)));
    ui.set_sub(i32::try_from(s.sub).unwrap_or(0));
    if on_groups(s) {
        publish_groups(s, &ui);
        return;
    }
    ui.set_groups(false);
    let list = current_ref(s, Target::Tab);
    ui.set_supported(list.is_some());
    let Some(list) = list else {
        s.cards.set_vec(Vec::new());
        ui.set_locate_shown(false);
        ui.set_prev_shown(false);
        return;
    };
    fill_list!(&ui, list);
    let video = list.tab == SpaceArchiveTab::Video;
    ui.set_locate_shown(
        s.active
            && video
            && s.from_view_aid.is_some()
            && !list.locating
            && list.phase == FeedPhase::Ready,
    );
    ui.set_prev_shown(list.locating && list.has_prev == Some(true));
    ui.set_prev_loading(list.loading == 2);

    let (now, offset) = clock();
    let from = s.from_view_aid.as_deref().filter(|_| video);
    let cards: Vec<SpaceVideoCard> = list
        .items
        .iter()
        .map(|i| card(i, from, now, offset))
        .collect();
    let from = sync_cards(&s.cards, cards);
    load_covers(s, Target::Tab, from);
}

/// 「全部合集/列表」：卡片也用投稿卡的样子摆在同一个网格里，顶部那一行不画。
fn publish_groups(s: &State, ui: &SpaceVideo<'_>) {
    ui.set_groups(true);
    ui.set_supported(true);
    ui.set_locate_shown(false);
    ui.set_prev_shown(false);
    ui.set_count_text(SharedString::new());
    ui.set_play_text(SharedString::new());
    ui.set_sort_text(SharedString::new());
    let Some(g) = s.groups.iter().find(|g| g.mid == s.mid) else {
        ui.set_phase(FeedPhase::Loading);
        s.cards.set_vec(Vec::new());
        return;
    };
    ui.set_phase(g.phase);
    ui.set_refreshing(g.loading && g.footer != FooterPhase::Loading);
    ui.set_error(g.error.as_str().into());
    ui.set_footer(g.footer);
    ui.set_footer_error(g.footer_error.as_str().into());
    let (now, offset) = clock();
    let cards: Vec<SpaceVideoCard> = g.items.iter().map(|i| group_card(i, now, offset)).collect();
    let from = sync_cards(&s.cards, cards);
    load_covers(s, Target::Tab, from);
}

/// 单个合集 / 列表的全量页。
fn publish_detail(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<SpaceSeason>();
    let Some(list) = current_ref(s, Target::Detail) else {
        ui.set_phase(FeedPhase::Loading);
        s.detail_cards.set_vec(Vec::new());
        return;
    };
    fill_list!(&ui, list);
    let (now, offset) = clock();
    let cards: Vec<SpaceVideoCard> = list
        .items
        .iter()
        .map(|i| card(i, None, now, offset))
        .collect();
    let from = sync_cards(&s.detail_cards, cards);
    load_covers(s, Target::Detail, from);
}

/// 换上新的一组卡，返回要从第几行起取封面。同一列表只是往后接时不整表替换，
/// 免得已贴上的封面闪一下。
fn sync_cards(model: &SlotList<SpaceVideoCard>, cards: Vec<SpaceVideoCard>) -> usize {
    let old = model.row_count();
    let same_prefix = old <= cards.len()
        && (0..old).all(|r| {
            model
                .row_data(r)
                .is_some_and(|c| c.cover_url == cards[r].cover_url && c.title == cards[r].title)
        });
    if same_prefix && old > 0 {
        let mut tail = Vec::new();
        for (r, c) in cards.into_iter().enumerate() {
            if r < old {
                if let Some(mut cur) = model.row_data(r)
                    && cur.current != c.current
                {
                    cur.current = c.current;
                    model.set_row_data(r, cur);
                }
            } else {
                tail.push(c);
            }
        }
        // 一次接上：逐条 `push` 的话每条都要重排一遍。
        model.extend(tail);
        old
    } else {
        model.set_vec(cards);
        0
    }
}

fn jump_to(s: &mut State, index: i32) {
    s.jump_token = s.jump_token.wrapping_add(1);
    if let Some(app) = s.window.upgrade() {
        let ui = app.global::<SpaceVideo>();
        // 那一张所在行在网格里的位置，按虚拟化核心的排法算（#938）。网格占位常驻于投稿
        // 标签里，列数早已报过来。
        let y = usize::try_from(index).map_or(0., |i| s.cards.placement(i));
        ui.set_jump_y(y);
        ui.set_jump_index(index);
        ui.set_jump_token(s.jump_token);
    }
}

fn clock() -> (i64, i64) {
    let now = chrono::Local::now();
    (now.timestamp(), i64::from(now.offset().local_minus_utc()))
}

/// 一张卡（基线 `VideoCardHMemberVideo`）。
fn card(
    i: &SpaceArchiveItem,
    from_view_aid: Option<&str>,
    now: i64,
    offset: i64,
) -> SpaceVideoCard {
    let count = |n: Option<i64>| n.map(display_format::count).unwrap_or_default();
    let progress = space_rules::space_archive_progress(i);
    let duration = match progress {
        Some(p) if p.finished => "已看完".to_owned(),
        Some(p) => format!(
            "{}/{}",
            display_format::duration(p.progress),
            display_format::duration(p.duration)
        ),
        None if i.duration > 0 => display_format::duration(i.duration),
        None => String::new(),
    };
    let badge = space_rules::space_archive_badge(i);
    #[allow(clippy::cast_precision_loss)] // 秒数远小于 2^24
    let ratio = progress.map_or(0.0, |p| p.progress as f32 / p.duration as f32);
    SpaceVideoCard {
        title: i.title.clone().unwrap_or_default().into(),
        view: count(i.play).into(),
        danmaku: count(i.danmaku).into(),
        duration: duration.into(),
        badge_error: badge.as_ref().is_some_and(|b| b.charging),
        badge: badge.map(|b| b.text).unwrap_or_default().into(),
        show_bar: progress.is_some(),
        ratio,
        current: from_view_aid.is_some_and(|a| i.param.as_deref() == Some(a)),
        date: match i.season_mtime {
            Some(t) => display_format::relative_date(t, now, offset),
            None => i.publish_time_text.clone().unwrap_or_default(),
        }
        .into(),
        cover: Image::default(),
        cover_url: i
            .cover
            .as_deref()
            .filter(|u| !u.is_empty())
            .map(|u| image_url::thumbnail(u, image_url::DEFAULT_QUALITY))
            .unwrap_or_default()
            .into(),
    }
}

/// 「全部合集/列表」的一张卡（基线 `SeasonSeriesCard`：封面、名字、右上角
/// 「合集: N」/「列表: N」、日期）。角标这里放在右下角（投稿卡的位置）。
fn group_card(g: &SpaceSeasonSeries, now: i64, offset: i64) -> SpaceVideoCard {
    let kind = if g.season_id.is_some() {
        "合集"
    } else {
        "列表"
    };
    SpaceVideoCard {
        title: g.name.clone().unwrap_or_default().into(),
        // 基线直接插值 `${meta.total}`，没有时写出「null」。
        badge: format!(
            "{kind}: {}",
            g.total.map_or_else(|| "null".to_owned(), |n| n.to_string())
        )
        .into(),
        date: g
            .ptime
            .map(|t| display_format::relative_date(t, now, offset))
            .unwrap_or_default()
            .into(),
        cover_url: g
            .cover
            .as_deref()
            .filter(|u| !u.is_empty())
            .map(|u| image_url::thumbnail(u, image_url::DEFAULT_QUALITY))
            .unwrap_or_default()
            .into(),
        ..SpaceVideoCard::default()
    }
}

fn load_covers(s: &State, target: Target, from: usize) {
    let model = match target {
        Target::Tab => &s.cards,
        Target::Detail => &s.detail_cards,
    };
    for row in from..model.row_count() {
        let Some(url) = model
            .row_data(row)
            .map(|c| c.cover_url.to_string())
            .filter(|u| !u.is_empty())
        else {
            continue;
        };
        if let Some(px) = s.covers.cached(&url) {
            put(s, target, row, &url, px);
            continue;
        }
        let covers = s.covers.clone();
        s.rt.spawn(async move {
            if let Some(px) = covers.load(&url).await {
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| put(s, target, row, &url, px));
                });
            }
        });
    }
}

/// 贴图：按地址认领（列表换了、行挪了都不会贴错）。
fn put(s: &State, target: Target, row: usize, url: &str, px: Pixels) {
    let model = match target {
        Target::Tab => &s.cards,
        Target::Detail => &s.detail_cards,
    };
    if let Some(mut card) = model.row_data(row)
        && card.cover_url.as_str() == url
    {
        card.cover = Image::from_rgba8(px);
        model.set_row_data(row, card);
    }
}

// ------------------------------------------------------------------ 点击

/// 切排序（基线 `queryBySort`）：视频换「最新发布 / 最多播放」并退出定位，其余换
/// 正 / 倒序；从头重取。
fn sort(target: Target) {
    let ok = with_state(|s| {
        let list = current(s, target)?;
        if list.loading != 0 {
            return None;
        }
        if list.tab == SpaceArchiveTab::Video {
            list.order = match list.order {
                SpaceArchiveOrderBy::Pubdate => SpaceArchiveOrderBy::Click,
                SpaceArchiveOrderBy::Click => SpaceArchiveOrderBy::Pubdate,
            };
        } else {
            list.sort = match list.sort {
                SpaceArchiveDirection::Desc => SpaceArchiveDirection::Asc,
                SpaceArchiveDirection::Asc => SpaceArchiveDirection::Desc,
            };
        }
        // 基线 `onReload`：整页回到加载中。
        list.items.clear();
        list.has_prev = None;
        Some(())
    })
    .flatten();
    if ok.is_some() {
        load(target, Load::Refresh);
    }
}

/// 「定位至上次观看」：已加载就滚过去，否则以它为游标重取。
fn locate() {
    let found = with_state(|s| {
        let aid = s.from_view_aid.clone()?;
        let list = current(s, Target::Tab)?;
        if list.loading != 0 {
            return None;
        }
        let i = list
            .items
            .iter()
            .position(|i| i.param.as_deref() == Some(aid.as_str()));
        if let Some(i) = i {
            list.locating = true;
            publish(s);
            jump_to(s, i32::try_from(i).unwrap_or(0));
        }
        Some(i.is_some())
    })
    .flatten();
    if found == Some(false) {
        load(Target::Tab, Load::Locate);
    }
}

/// 「播放全部 / 继续播放」（基线 `toViewPlayAll`）。
fn play_all(target: Target) {
    let job = with_state(|s| {
        let name = match target {
            Target::Tab => s.name.clone(),
            Target::Detail => s.detail_name.clone(),
        };
        let list = current_ref(s, target)?;
        let mid = list.mid;
        let button = list.episodic.as_ref()?;
        let with_cid: Vec<bool> = list.items.iter().map(|i| i.cid.is_some()).collect();
        let plan = space_rules::space_play_all(
            list.tab,
            button.text.as_deref(),
            button.uri.as_deref(),
            mid,
            list.season_id,
            list.series_id,
            list.order,
            list.sort,
            list.count,
            &with_cid,
        )?;
        let title = format!(
            "{name}: {}",
            list.title
                .clone()
                .or_else(|| button.text.clone())
                .unwrap_or_else(|| "播放全部".to_owned())
        );
        let (bvid, continue_from) = if plan.is_continue {
            let oid = plan.oid?;
            (bili_protocol::bvid::av_to_bv(oid)?, Some(oid))
        } else {
            let item = list.items.get(usize::try_from(plan.index?).ok()?)?;
            (item.bvid.clone()?, None)
        };
        Some((
            crate::play_all::Source {
                title,
                media_type: plan
                    .media_type
                    .unwrap_or(bili_domain::play_queue::media_type::ARCHIVE),
                biz_id: plan.media_id,
                desc: plan.desc,
                count: plan.count,
                continue_from,
                is_owner: false,
                sort_field: plan.sort_field,
            },
            bvid,
        ))
    })
    .flatten();
    if let Some((source, bvid)) = job {
        crate::play_all::start(source, &bvid);
    }
}

/// 点开第 `i` 张（基线 `VideoCardHMemberVideo._open`）：番剧 / 课堂按 `uri` 进
/// 番剧页（#904）、课堂页（#919），其余要有 BV 号与 cid 才进详情页。
fn clicked(target: Target, i: i32) {
    if target == Target::Tab {
        let group = with_state(|s| {
            if !on_groups(s) {
                return None;
            }
            let g = s.groups.iter().find(|g| g.mid == s.mid)?;
            let item = g.items.get(usize::try_from(i).ok()?)?.clone();
            Some((s.mid, item, s.name.clone()))
        })
        .flatten();
        if let Some((mid, item, name)) = group {
            open_detail(mid, &item, &name);
            return;
        }
    }
    let Some(item) = with_state(|s| {
        let list = current_ref(s, target)?;
        list.items.get(usize::try_from(i).ok()?).cloned()
    })
    .flatten() else {
        return;
    };
    let pgc = item.is_pgc == Some(true) || item.is_pugv == Some(true);
    // 基线 `viewPgcFromUri(uri, isPgc:)`（#904）：番剧进番剧页，课堂进课堂页（#919）。
    if pgc && let Some(uri) = item.uri.as_deref().filter(|u| !u.is_empty()) {
        if item.is_pgc == Some(true) {
            if crate::nav::open_pgc_uri(uri, None) {
                return;
            }
        } else if crate::nav::open_pugv_uri(uri, None, None) {
            // 基线 `viewPgcFromUri(uri, isPgc: false)`（#919）。
            return;
        }
    }
    if let (Some(bvid), Some(_)) = (item.bvid.as_deref(), item.cid) {
        crate::nav::open_video(bvid);
    }
}

// ------------------------------------------------------------------ 调试

/// `KK_NAV` 的 `space-video…`（`rest` 是去掉 `space-video` 之后的部分）。
pub fn debug_run(rest: &str) -> bool {
    let (target, rest) = match rest.strip_prefix("-detail") {
        Some(r) => (Target::Detail, r),
        None => (Target::Tab, rest),
    };
    if let Some(n) = rest.strip_prefix("-sub=").and_then(|n| n.parse().ok()) {
        select_sub(n);
    } else if let Some(n) = rest.strip_prefix("-open=").and_then(|n| n.parse().ok()) {
        clicked(target, n);
    } else {
        match rest {
            "-sort" => sort(target),
            "-play" => play_all(target),
            "-locate" => locate(),
            "-prev" => load(Target::Tab, Load::Previous),
            "-more" if target == Target::Tab => tab_load_more(),
            "-more" => load(Target::Detail, Load::Next),
            _ => return false,
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use bili_domain::space::SpaceArchiveHistory;

    #[test]
    fn sort_labels_follow_the_baseline() {
        let v = SpaceArchiveTab::Video;
        let c = SpaceArchiveTab::Charging;
        assert_eq!(
            sort_text(v, SpaceArchiveOrderBy::Pubdate, SpaceArchiveDirection::Asc),
            "最新发布"
        );
        assert_eq!(
            sort_text(v, SpaceArchiveOrderBy::Click, SpaceArchiveDirection::Desc),
            "最多播放"
        );
        assert_eq!(
            sort_text(c, SpaceArchiveOrderBy::Click, SpaceArchiveDirection::Desc),
            "默认"
        );
        assert_eq!(
            sort_text(c, SpaceArchiveOrderBy::Pubdate, SpaceArchiveDirection::Asc),
            "倒序"
        );
    }

    #[test]
    fn archive_lists_here() {
        assert_eq!(tab_of("video"), Some(SpaceArchiveTab::Video));
        assert_eq!(tab_of("charging_video"), Some(SpaceArchiveTab::Charging));
        assert_eq!(tab_of("season_video"), Some(SpaceArchiveTab::Season));
        assert_eq!(tab_of("series"), Some(SpaceArchiveTab::Series));
        assert_eq!(tab_of("opus"), None);
        // 「全部合集/列表」是卡片网格，不是投稿列表。
        assert_eq!(tab_of(GROUPS_PARAM), None);
    }

    #[test]
    fn season_and_series_tabs_are_keyed_by_id() {
        let item = |param: &str, season: Option<i64>, series: Option<i64>| SpaceTab2Item {
            param: Some(param.to_owned()),
            season_id: season,
            series_id: series,
            ..SpaceTab2Item::default()
        };
        assert_eq!(list_key(&item("video", None, None)), "video");
        assert_eq!(
            list_key(&item("season_video", Some(1), None)),
            "season_video:1"
        );
        assert_ne!(
            list_key(&item("season_video", Some(1), None)),
            list_key(&item("season_video", Some(2), None))
        );
        assert_eq!(list_key(&item("series", None, Some(3))), "series:3");
    }

    #[test]
    fn group_card_says_season_or_series() {
        let season = SpaceSeasonSeries {
            name: Some("合集名".to_owned()),
            total: Some(12),
            season_id: Some(1),
            ..SpaceSeasonSeries::default()
        };
        let c = group_card(&season, 0, 0);
        assert_eq!(c.title.as_str(), "合集名");
        assert_eq!(c.badge.as_str(), "合集: 12");
        let series = SpaceSeasonSeries {
            series_id: Some(2),
            ..SpaceSeasonSeries::default()
        };
        assert_eq!(group_card(&series, 0, 0).badge.as_str(), "列表: null");
    }

    #[test]
    fn card_shows_progress_badge_and_current() {
        let item = SpaceArchiveItem {
            title: Some("t".to_owned()),
            param: Some("123".to_owned()),
            duration: 120,
            badges: vec!["充电专属".to_owned()],
            history: Some(SpaceArchiveHistory {
                progress: Some(30),
                duration: Some(60),
            }),
            publish_time_text: Some("3天前".to_owned()),
            ..SpaceArchiveItem::default()
        };
        let c = card(&item, Some("123"), 0, 0);
        assert_eq!(c.duration.as_str(), "00:30/01:00");
        assert!(c.show_bar);
        assert!((c.ratio - 0.5).abs() < f32::EPSILON);
        assert_eq!(c.badge.as_str(), "充电专属");
        assert!(c.badge_error);
        assert!(c.current);
        assert_eq!(c.date.as_str(), "3天前");

        let plain = SpaceArchiveItem {
            duration: -1,
            ..SpaceArchiveItem::default()
        };
        let c = card(&plain, Some("123"), 0, 0);
        assert_eq!(c.duration.as_str(), "");
        assert!(!c.show_bar && !c.current);
    }
}
