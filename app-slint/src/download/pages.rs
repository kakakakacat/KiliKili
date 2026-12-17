//! 离线缓存页、正在缓存页与离线缓存搜索页（#650，EPIC #357 模块 11），页号
//! [`OFFLINE_PAGE`] / [`DOWNLOADING_PAGE`] / [`SEARCH_PAGE`]；合集分 P 页与
//! 条目页（#651）在 [`parts`]，页号 [`SEASON_PAGE`] / [`ENTRIES_PAGE`]。
//!
//! 对应基线 `v0.1.0:lib/pages/download/download/*`（`DownloadPage` /
//! `DownloadController`、`SeasonInfoItem`、`PageInfoItem`）、
//! `v0.1.0:lib/pages/download/downloading/view.dart`、`v0.1.0:lib/pages/download/search/*` 与
//! 「其它设置」里的「缓存路径」（`_showDownPathDialog`）。分组、卡片种类、组内
//! 排序与搜索在 `bili_domain::download`，画质角标与大小的写法在 `bili_core`，
//! 顶上那一格画哪条、多选删除的接续规则在任务引擎（`bili_api::download::engine`）；
//! 这里只管什么时候读、把结果摆到界面上。
//!
//! - **列表**：引擎第一次装扫描结果时（[`super::ensure_loaded`]）一并拿到
//!   已完成列表（基线 `downloadList`，从新到旧）；下完一条插到最前面，删了就
//!   拿掉，换缓存路径后重读。
//! - **卡片**：合集卡、单条卡、分 P 卡三种（`CardKind`）。单条卡点开是离线
//!   播放（[`super::play`]，#652），合集卡 / 分 P 卡点开是合集分 P 页 / 条目页
//!   （[`parts`]）。长按 / 右键菜单：单条是条目菜单（删除、更新弹幕、空降
//!   片段、各项更新，`bili_domain::download_update::entry_menu`），合集 / 分 P
//!   是「删除」加五项更新；多选时顶栏多一个「更新」。
//! - **「⋮」**（基线 `moreBtn`）：查看详情页（稿件进详情页、停在这一 P；番剧 /
//!   课程进课程页 #919）、打开本地文件夹（桌面；移动端是复制缓存路径）、
//!   访问 UP 主。
//! - **正在缓存**：顶上一格画当前那条（没有就队首），点开进正在缓存页；那页
//!   点一条暂停 / 继续，长按删除，多选删除。
//! - **缓存路径**：设置页那一项（#624）没合入之前挂在本页「⋮」里，只在桌面
//!   有（同基线）：打开、复制、重置、设置新路径（系统文件夹对话框），改完重读
//!   已完成列表。
//! - **观看进度**：离线播放（#652）已记本地观看进度；基线卡片底部的进度条与
//!   删除时一并删进度这两处还没做（留下的进度按 cid 记，不影响别的条目）。
//!
//! 调试：`KK_NAV=…:offline` 打开离线缓存页，`offline-tap=n` / `offline-long=n` /
//! `offline-more=n` 点 / 长按第 n 张卡 / 点它的「⋮」，`offline-pick=k` 点选项框
//! 第 k 项，`offline-select`、`offline-ok` 进多选、点确认框的「确认」，
//! `offline-path` 打开缓存路径框；`downloading` 打开正在缓存页；
//! `offline-search=关键字` 打开搜索页并搜索；合集分 P 页 / 条目页与更新菜单
//! 的动作见 [`parts::debug_run`]。会真的删 / 改文件，配
//! `download-path=<临时目录>` 用。

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use bili_api::download::engine::TaskView;
use bili_api::download::entry_cid;
use bili_core::cache_rules::format_size;
use bili_core::download_plan::entry_quality_badge;
use bili_core::{display_format, image_url};
use bili_domain::download::{self as rules, CardKind, PageGroup, SeasonGroup};
use bili_domain::download_update::{EntryMenuItem, UpdateKind};
use bili_domain::settings::HostPlatform;
use bili_store::download::{self as disk, LocalEntry};
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use super::update;
use crate::covers::Covers;
use crate::slots::SlotList;
use crate::{
    AppWindow, CacheCard, Downloading, OfflineCache, OfflineEntries, OfflineSearch, OfflineSeason,
    SlotExtent,
};

/// 一份卡片网格（#938）：界面只实例化可见区附近的几张。列数与格高由界面按宽度算好
/// 报来，这里只是初值；行距、列距随档位变，算进格子自己的尺寸里，这里为 0。
fn card_list(publish: impl Fn(SlotExtent) + 'static) -> Rc<SlotList<CacheCard>> {
    let config = virtual_list::Config {
        sizing: virtual_list::Sizing::Fixed(240.),
        lanes: 2,
        spacing: 0.,
        cross_spacing: 0.,
        overscan: 300.,
    };
    Rc::new(SlotList::new(config, 1, |_: &CacheCard| 0, publish))
}

/// 建一份卡片网格并接到 `$global` 上（`items` / `slots` / `spots` / `extent` /
/// `arrange`，五个全局的形状一样，见 offline_cache.slint 的 `CacheGrid`）。
/// `arrange` 不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
macro_rules! bind_cards {
    ($app:expr, $global:ty) => {{
        let weak = $app.as_weak();
        let list = card_list(move |e| {
            if let Some(app) = weak.upgrade() {
                app.global::<$global>().set_extent(e);
            }
        });
        let ui = $app.global::<$global>();
        ui.set_items(list.source());
        ui.set_slots(list.rows(0));
        ui.set_spots(list.spots(0));
        let l = list.clone();
        ui.on_arrange(move |view, fresh| l.arrange(&view, fresh));
        list
    }};
}

mod parts;

/// 离线缓存页的页号（`app.slint` 的 `page`）。
pub const OFFLINE_PAGE: i32 = 90;
/// 正在缓存页。
pub const DOWNLOADING_PAGE: i32 = 91;
/// 离线缓存搜索页。
pub const SEARCH_PAGE: i32 = 92;
/// 合集分 P 页（#651）。
pub const SEASON_PAGE: i32 = 96;
/// 条目页：一个稿件 / 番剧的各条（#651）。
pub const ENTRIES_PAGE: i32 = 97;

/// 确认框等着的动作。
#[derive(Debug, Clone)]
enum Pending {
    /// 离线缓存页：删一项（合集 / 分 P 卡删整组目录，单条卡删条目）。
    Group(String),
    /// 离线缓存页多选删除。
    Groups,
    /// 正在缓存页：删一条。
    Task(i64),
    /// 正在缓存页多选删除。
    Tasks,
    /// 条目菜单的「删除」（基线 `DetailItem` 的 `onDelete`）：在第几页、条目
    /// 目录。
    Entry { page: i32, path: PathBuf },
    /// 搜索页多选删除。
    SearchSelected,
    /// 合集分 P 页：删一格（整个稿件目录，基线 `PageInfoItem` 的删除）。
    Page(String),
    /// 合集分 P 页多选删除。
    SeasonSelected,
    /// 条目页多选删除。
    EntriesSelected,
}

/// 「删除 + 五项更新」菜单对着哪一项（基线 `SeasonInfoItem` / `PageInfoItem`
/// 的长按菜单）。
#[derive(Debug, Clone)]
enum GroupTarget {
    /// 离线缓存页的合集卡 / 分 P 卡（[`group_key`]）。
    Group(String),
    /// 合集分 P 页里不止一条的那格（`page_id`）。
    Page(String),
}

impl GroupTarget {
    fn page(&self) -> i32 {
        match self {
            Self::Group(_) => OFFLINE_PAGE,
            Self::Page(_) => SEASON_PAGE,
        }
    }
}

/// 选项框里是哪一种菜单。
#[derive(Debug, Clone)]
enum Options {
    /// 合集 / 分 P 的长按菜单。
    GroupMenu(GroupTarget),
    /// 单个条目的长按菜单（条目目录）。
    EntryMenu {
        page: i32,
        path: PathBuf,
        items: Vec<EntryMenuItem>,
    },
    /// 多选时顶栏「更新」弹出的五项。
    UpdateMenu(i32),
    /// 条目的「空降片段」框（只看，点哪项都是关）：在第几页、条目目录。
    Segments(i32, PathBuf),
    /// 某个条目的「⋮」（条目目录）。
    More {
        page: i32,
        path: PathBuf,
        actions: Vec<MoreAction>,
    },
    /// 缓存路径框。
    CachePath,
    /// 正在缓存页长按一条。
    Task(i64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MoreAction {
    Detail,
    OpenDir,
    CopyPath,
    Owner,
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    /// 已完成条目，从新到旧（基线 `downloadList`）。
    completed: Vec<LocalEntry>,
    loaded: bool,
    groups: Vec<SeasonGroup>,
    cards: Rc<SlotList<CacheCard>>,
    selecting: bool,
    /// 选中的项（[`group_key`]）。
    selected: HashSet<String>,
    /// 顶上那一格当前画的 cid。
    head_cid: Option<i64>,
    tasks: Vec<TaskView>,
    task_cards: Rc<SlotList<CacheCard>>,
    task_selecting: bool,
    task_selected: HashSet<i64>,
    /// 搜索结果（条目目录），保持列表顺序。
    results: Vec<PathBuf>,
    search_cards: Rc<SlotList<CacheCard>>,
    search_selecting: bool,
    search_selected: HashSet<PathBuf>,
    pending: Option<Pending>,
    options: Option<Options>,
    /// 合集分 P 页、条目页（#651）。
    season: Option<parts::SeasonView>,
    season_cards: Rc<SlotList<CacheCard>>,
    entries: Option<parts::EntriesView>,
    entry_cards: Rc<SlotList<CacheCard>>,
    /// 开着加载框的那次批量更新。
    busy: Option<parts::Busy>,
    /// 每份卡片（[`Which`]）重建一次加一，丢掉旧的封面。
    generations: [u64; 6],
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

/// 已下完的条目，从新到旧（离线播放的列表从这里取，#652）。
pub(super) fn completed_entries() -> Vec<LocalEntry> {
    with_state(|s| s.completed.clone()).unwrap_or_default()
}

fn window() -> Option<AppWindow> {
    with_state(|s| s.window.upgrade()).flatten()
}

fn toast(text: &str) {
    if let Some(app) = window() {
        crate::toast::show(&app, text, false);
    }
}

fn desktop() -> bool {
    !HostPlatform::current().mobile
}

pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>) {
    let cards = bind_cards!(app, OfflineCache);
    let task_cards = bind_cards!(app, Downloading);
    let search_cards = bind_cards!(app, OfflineSearch);

    let ui = app.global::<OfflineCache>();
    ui.set_desktop(desktop());
    ui.on_open(open);
    ui.on_search(|| {
        if let Some(app) = window() {
            app.invoke_open_page(SEARCH_PAGE);
        }
    });
    ui.on_toggle_select(|| {
        with_state(|s| {
            s.selecting = !s.selecting;
            s.selected.clear();
        });
        publish_groups();
    });
    ui.on_clicked(group_clicked);
    ui.on_long_pressed(group_long_pressed);
    ui.on_more(group_more);
    ui.on_head_clicked(|| {
        if let Some(app) = window() {
            app.invoke_open_page(DOWNLOADING_PAGE);
        }
    });
    ui.on_cache_path(|| show_options(Options::CachePath));
    ui.on_select_all(|| {
        with_state(|s| {
            s.selected = s.groups.iter().map(group_key).collect();
        });
        publish_groups();
    });
    ui.on_cancel_select(|| leave_select(OFFLINE_PAGE));
    ui.on_remove_selected(|| {
        if with_state(|s| s.selected.is_empty()).unwrap_or(true) {
            return;
        }
        ask(Pending::Groups);
    });
    ui.on_update(|| show_options(Options::UpdateMenu(OFFLINE_PAGE)));
    ui.on_confirm_accept(confirm_accept);
    ui.on_confirm_cancel(close_confirm);
    ui.on_option_picked(option_picked);
    ui.on_options_cancel(close_options);

    let ui = app.global::<Downloading>();
    ui.on_toggle_select(|| {
        with_state(|s| {
            s.task_selecting = !s.task_selecting;
            s.task_selected.clear();
        });
        publish_tasks(true);
    });
    ui.on_clicked(task_clicked);
    ui.on_long_pressed(|i| {
        let cid = with_state(|s| {
            if s.task_selecting {
                return None;
            }
            usize::try_from(i)
                .ok()
                .and_then(|i| s.tasks.get(i))
                .map(|t| t.cid)
        })
        .flatten();
        if let Some(cid) = cid {
            show_options(Options::Task(cid));
        }
    });
    ui.on_select_all(|| {
        with_state(|s| s.task_selected = s.tasks.iter().map(|t| t.cid).collect());
        publish_tasks(false);
    });
    ui.on_cancel_select(|| leave_select(DOWNLOADING_PAGE));
    ui.on_remove_selected(|| {
        if with_state(|s| s.task_selected.is_empty()).unwrap_or(true) {
            return;
        }
        ask(Pending::Tasks);
    });
    ui.on_confirm_accept(confirm_accept);
    ui.on_confirm_cancel(close_confirm);
    ui.on_option_picked(option_picked);
    ui.on_options_cancel(close_options);

    let ui = app.global::<OfflineSearch>();
    ui.on_submit(submit_search);
    ui.on_toggle_select(|| {
        // 基线：搜出结果之前点「多选」不响应。
        if !window().is_some_and(|app| app.global::<OfflineSearch>().get_searched()) {
            return;
        }
        with_state(|s| {
            s.search_selecting = !s.search_selecting;
            s.search_selected.clear();
        });
        publish_search();
    });
    ui.on_clicked(search_clicked);
    ui.on_long_pressed(|i| {
        let path = with_state(|s| {
            if s.search_selecting {
                return None;
            }
            usize::try_from(i)
                .ok()
                .and_then(|i| s.results.get(i))
                .cloned()
        })
        .flatten();
        if let Some(path) = path {
            show_entry_menu(SEARCH_PAGE, path);
        }
    });
    ui.on_more(|i| {
        let path = with_state(|s| {
            usize::try_from(i)
                .ok()
                .and_then(|i| s.results.get(i))
                .cloned()
        })
        .flatten();
        if let Some(path) = path {
            show_more(SEARCH_PAGE, path);
        }
    });
    ui.on_select_all(|| {
        with_state(|s| s.search_selected = s.results.iter().cloned().collect());
        publish_search();
    });
    ui.on_cancel_select(|| leave_select(SEARCH_PAGE));
    ui.on_remove_selected(|| {
        if with_state(|s| s.search_selected.is_empty()).unwrap_or(true) {
            return;
        }
        ask(Pending::SearchSelected);
    });
    ui.on_update(|| show_options(Options::UpdateMenu(SEARCH_PAGE)));
    ui.on_confirm_accept(confirm_accept);
    ui.on_confirm_cancel(close_confirm);
    ui.on_option_picked(option_picked);
    ui.on_options_cancel(close_options);

    let (season_cards, entry_cards) = parts::install(app);

    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        completed: Vec::new(),
        loaded: false,
        groups: Vec::new(),
        cards,
        selecting: false,
        selected: HashSet::new(),
        head_cid: None,
        tasks: Vec::new(),
        task_cards,
        task_selecting: false,
        task_selected: HashSet::new(),
        results: Vec::new(),
        search_cards,
        search_selecting: false,
        search_selected: HashSet::new(),
        pending: None,
        options: None,
        season: None,
        season_cards,
        entries: None,
        entry_cards,
        busy: None,
        generations: [0; 6],
    }));
}

/// 打开离线缓存页（「我的」入口、缓存面板「查看缓存」）：等引擎装好扫描结果
/// （基线 `waitForInitialization`）。
fn open() {
    let loaded = with_state(|s| s.loaded).unwrap_or(false);
    if !loaded {
        super::ensure_loaded(|| {
            // 这个平台没有下载目录、或扫描失败时也别一直转圈。
            with_state(|s| s.loaded = true);
            rebuild_groups();
            engine_changed();
        });
    }
    rebuild_groups();
    engine_changed();
}

/// 扫描结果里的已完成列表（引擎第一次装扫描结果、换缓存路径之后）。
pub fn set_completed(completed: Vec<LocalEntry>) {
    with_state(|s| {
        s.completed = completed;
        s.loaded = true;
        s.selected.clear();
        s.results
            .retain(|p| s.completed.iter().any(|e| &e.entry_dir == p));
        s.search_selected.clear();
    });
    rebuild_groups();
    rebuild_search();
}

/// 引擎下完一条（基线 `downloadList.insert(0, entry)`）。还没读过列表时不管，
/// 之后的扫描会带上它。
pub fn completed(local: LocalEntry) {
    let loaded = with_state(|s| {
        if !s.loaded {
            return false;
        }
        s.completed.retain(|e| e.entry_dir != local.entry_dir);
        s.completed.insert(0, local);
        true
    });
    if loaded == Some(true) {
        rebuild_groups();
    }
}

/// 引擎的队列、状态或进度变了：刷新顶上那一格与正在缓存页。
pub fn engine_changed() {
    let Some(engine) = super::engine() else {
        return;
    };
    let snap = engine.snapshot();
    let head = snap.headline().cloned();
    let same = with_state(|s| {
        let same = s.tasks.len() == snap.tasks.len()
            && s.tasks.iter().zip(&snap.tasks).all(|(a, b)| a.cid == b.cid);
        s.tasks = snap.tasks;
        let cids: HashSet<i64> = s.tasks.iter().map(|t| t.cid).collect();
        s.task_selected.retain(|c| cids.contains(c));
        if s.tasks.is_empty() {
            s.task_selecting = false;
        }
        same
    })
    .unwrap_or(false);
    publish_tasks(!same);
    publish_head(head.as_ref());
}

// ---- 卡片 ----

/// 一项的选择键：合集按合集 id，其余按 `page_id`（同基线找组的键）。
fn group_key(g: &SeasonGroup) -> String {
    g.season_id
        .map_or_else(|| format!("p{}", g.page_id), |id| format!("s{id}"))
}

/// 卡片封面从哪来。
enum CoverSrc {
    Url(String),
    File(PathBuf),
}

/// 条目卡（基线 `DetailItem`，`showTitle: true` 时标题取稿件标题）。
fn entry_card(e: &LocalEntry, meta: String, more: bool) -> (CacheCard, Option<CoverSrc>) {
    let info = &e.info;
    let secs = info.total_time_milli / 1000;
    let card = CacheCard {
        title: info.title.as_str().into(),
        up_name: info.owner_name.clone().unwrap_or_default().into(),
        duration: if secs == 0 {
            SharedString::new()
        } else {
            display_format::duration(secs).into()
        },
        badge: entry_quality_badge(info.video_quality, &info.quality_pithy_description).into(),
        badge_muted: true,
        count: SharedString::new(),
        meta: meta.into(),
        cover: Image::default(),
        checked: false,
        more,
        ..CacheCard::default()
    };
    // 基线：条目目录里有 `cover.jpg` 就用本地封面。
    let local = e.entry_dir.join(rules::COVER_NAME);
    let src = if local.is_file() {
        Some(CoverSrc::File(local))
    } else {
        net_cover(&info.cover)
    };
    (card, src)
}

fn net_cover(url: &str) -> Option<CoverSrc> {
    (!url.is_empty()).then(|| CoverSrc::Url(image_url::thumbnail(url, image_url::DEFAULT_QUALITY)))
}

fn total_size(entries: impl Iterator<Item = i64>) -> String {
    #[allow(clippy::cast_precision_loss)]
    let total = entries.sum::<i64>() as f64;
    format_size(total)
}

fn group_card(
    completed: &[LocalEntry],
    g: &SeasonGroup,
    checked: bool,
) -> (CacheCard, Option<CoverSrc>) {
    let page = &g.pages[0];
    let (mut card, src) = match g.card_kind() {
        CardKind::Entry => {
            let e = &completed[page.entries[0]];
            entry_card(e, total_size(std::iter::once(e.info.total_bytes)), true)
        }
        CardKind::Season => {
            let head = &completed[page.head];
            let season = head.info.season_info.as_ref();
            let card = CacheCard {
                title: season.map_or("", |s| s.title.as_str()).into(),
                up_name: season.map_or("", |s| s.uname.as_str()).into(),
                badge: "合集".into(),
                count: format!("{}个视频", g.entry_count()).into(),
                ..CacheCard::default()
            };
            (card, season.and_then(|s| net_cover(&s.cover)))
        }
        CardKind::Page => page_card(completed, page),
    };
    card.checked = checked;
    (card, src)
}

/// 一个稿件 / 番剧的多条（基线 `PageInfoItem`）。
fn page_card(completed: &[LocalEntry], page: &PageGroup) -> (CacheCard, Option<CoverSrc>) {
    let head = &completed[page.head];
    let first = &completed[page.entries[0]];
    let card = CacheCard {
        title: head.info.title.as_str().into(),
        up_name: first.info.owner_name.clone().unwrap_or_default().into(),
        badge: head
            .info
            .ep
            .as_ref()
            .and_then(|ep| bili_domain::im_share::pgc_type_label(ep.season_type))
            .unwrap_or("")
            .into(),
        count: format!("{}个视频", page.entries.len()).into(),
        meta: total_size(page.entries.iter().map(|&i| completed[i].info.total_bytes)).into(),
        more: true,
        ..CacheCard::default()
    };
    (card, net_cover(&completed[page.cover].info.cover))
}

fn task_card(t: &TaskView, checked: bool) -> (CacheCard, Option<CoverSrc>) {
    let (mut card, src) = entry_card(&t.entry, t.status.message().to_owned(), false);
    card.checked = checked;
    apply_task_status(&mut card, t);
    (card, src)
}

fn apply_task_status(card: &mut CacheCard, task: &TaskView) {
    use bili_domain::download_task::DownloadStatus as Status;
    card.meta = task.status.message().into();
    let (action, tone) = match task.status {
        status if task.is_current && status.is_downloading() => ("暂停", 1),
        Status::Pause => ("继续", 0),
        status if status.is_failed() => ("重试", 2),
        _ => ("开始", 0),
    };
    card.task_action = action.into();
    card.task_tone = tone;
}

/// 封面：缓存命中立即贴，否则后台读，回来时按 `generation` 认领。
fn load_cover(s: &State, which: Which, i: usize, src: CoverSrc) {
    let generation = s.generations[which as usize];
    let covers = s.covers.clone();
    if let CoverSrc::Url(url) = &src
        && let Some(px) = covers.cached(url)
    {
        set_cover(s, which, i, Image::from_rgba8(px));
        return;
    }
    s.rt.spawn(async move {
        let px = match src {
            CoverSrc::Url(url) => covers.load(&url).await,
            CoverSrc::File(path) => covers.load_local(path).await,
        };
        if let Some(px) = px {
            let _ = slint::invoke_from_event_loop(move || {
                with_state(|s| {
                    if s.generations[which as usize] == generation {
                        set_cover(s, which, i, Image::from_rgba8(px));
                    }
                });
            });
        }
    });
}

#[derive(Debug, Clone, Copy)]
enum Which {
    Groups,
    Tasks,
    Search,
    Head,
    Season,
    Entries,
}

fn set_cover(s: &State, which: Which, i: usize, image: Image) {
    let model = match which {
        Which::Groups => &s.cards,
        Which::Tasks => &s.task_cards,
        Which::Search => &s.search_cards,
        Which::Season => &s.season_cards,
        Which::Entries => &s.entry_cards,
        Which::Head => {
            if let Some(app) = s.window.upgrade() {
                let ui = app.global::<OfflineCache>();
                let mut head = ui.get_head();
                head.cover = image;
                ui.set_head(head);
            }
            return;
        }
    };
    if let Some(mut data) = model.row_data(i) {
        data.cover = image;
        model.set_row_data(i, data);
    }
}

/// 按已完成列表重新分组、重建卡片（基线 `_loadList`）。
fn rebuild_groups() {
    with_state(|s| {
        let facts: Vec<_> = s.completed.iter().map(|e| e.info.facts()).collect();
        s.groups = rules::group(&facts);
        let keys: HashSet<String> = s.groups.iter().map(group_key).collect();
        s.selected.retain(|k| keys.contains(k));
        if s.groups.is_empty() {
            s.selecting = false;
        }
        s.generations[Which::Groups as usize] += 1;
        let mut srcs = Vec::new();
        let cards: Vec<CacheCard> = s
            .groups
            .iter()
            .enumerate()
            .map(|(i, g)| {
                let (card, src) = group_card(&s.completed, g, s.selected.contains(&group_key(g)));
                srcs.push((i, src));
                card
            })
            .collect();
        s.cards.set_vec(cards);
        for (i, src) in srcs {
            if let Some(src) = src {
                load_cover(s, Which::Groups, i, src);
            }
        }
    });
    publish_groups();
    // 合集分 P 页、条目页跟着列表变（基线两页都听 `flag` 重读）。
    parts::rebuild();
}

/// 只改勾选与开关（不重读封面）。
fn publish_groups() {
    with_state(|s| {
        for (i, g) in s.groups.iter().enumerate() {
            let checked = s.selected.contains(&group_key(g));
            if let Some(mut card) = s.cards.row_data(i)
                && card.checked != checked
            {
                card.checked = checked;
                s.cards.set_row_data(i, card);
            }
        }
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<OfflineCache>();
            ui.set_loading(!s.loaded);
            ui.set_selecting(s.selecting);
            ui.set_checked_count(i32::try_from(s.selected.len()).unwrap_or(i32::MAX));
        }
    });
}

fn publish_head(head: Option<&TaskView>) {
    with_state(|s| {
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let ui = app.global::<OfflineCache>();
        ui.set_queue_count(i32::try_from(s.tasks.len()).unwrap_or(i32::MAX));
        let Some(t) = head else {
            s.head_cid = None;
            return;
        };
        let (card, src) = task_card(t, false);
        if s.head_cid == Some(t.cid) {
            // 同一条：只换状态字，封面留着。
            let mut old = ui.get_head();
            apply_task_status(&mut old, t);
            ui.set_head(old);
            return;
        }
        s.head_cid = Some(t.cid);
        s.generations[Which::Head as usize] += 1;
        ui.set_head(card);
        if let Some(src) = src {
            load_cover(s, Which::Head, 0, src);
        }
    });
}

/// 正在缓存页的卡片。`rebuild` 时整份重建（队列变了），否则只换状态字与勾选。
fn publish_tasks(rebuild: bool) {
    with_state(|s| {
        if rebuild {
            s.generations[Which::Tasks as usize] += 1;
            let mut srcs = Vec::new();
            let cards: Vec<CacheCard> = s
                .tasks
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    let (card, src) = task_card(t, s.task_selected.contains(&t.cid));
                    srcs.push((i, src));
                    card
                })
                .collect();
            s.task_cards.set_vec(cards);
            for (i, src) in srcs {
                if let Some(src) = src {
                    load_cover(s, Which::Tasks, i, src);
                }
            }
        } else {
            for (i, t) in s.tasks.iter().enumerate() {
                if let Some(mut card) = s.task_cards.row_data(i) {
                    apply_task_status(&mut card, t);
                    card.checked = s.task_selected.contains(&t.cid);
                    s.task_cards.set_row_data(i, card);
                }
            }
        }
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<Downloading>();
            ui.set_selecting(s.task_selecting);
            ui.set_checked_count(i32::try_from(s.task_selected.len()).unwrap_or(i32::MAX));
        }
    });
}

// ---- 离线缓存页 ----

fn group_at(i: i32) -> Option<(String, CardKind)> {
    with_state(|s| {
        let g = s.groups.get(usize::try_from(i).ok()?)?;
        Some((group_key(g), g.card_kind()))
    })
    .flatten()
}

/// 第 i 项的第一条（单条卡就是那一条）的条目目录。
fn group_first_entry(i: i32) -> Option<PathBuf> {
    with_state(|s| {
        let g = s.groups.get(usize::try_from(i).ok()?)?;
        let first = *g.pages.first()?.entries.first()?;
        Some(s.completed.get(first)?.entry_dir.clone())
    })
    .flatten()
}

fn group_clicked(i: i32) {
    let Some((key, kind)) = group_at(i) else {
        return;
    };
    let selecting = with_state(|s| {
        if s.selecting && !s.selected.remove(&key) {
            s.selected.insert(key.clone());
        }
        s.selecting
    })
    .unwrap_or(false);
    if selecting {
        publish_groups();
        return;
    }
    match kind {
        CardKind::Entry => {
            if let Some(path) = group_first_entry(i) {
                crate::nav::open_offline(&path);
            }
        }
        CardKind::Season => {
            // 合集分 P 页（基线 `DownloadPagePage`，标题是合集名）。
            let season = with_state(|s| {
                let g = s.groups.iter().find(|g| group_key(g) == key)?;
                let head = &s.completed[g.pages.first()?.head];
                let title = head.info.season_info.as_ref().map(|x| x.title.clone());
                Some((g.season_id?, title.unwrap_or_default()))
            })
            .flatten();
            if let Some((id, title)) = season {
                parts::open_season(id, title);
            }
        }
        CardKind::Page => {
            // 条目页（基线 `DownloadDetailPage`，标题是这一格的标题）。
            let page = with_state(|s| {
                let g = s.groups.iter().find(|g| group_key(g) == key)?;
                let page = g.pages.first()?;
                Some((
                    page.page_id.clone(),
                    s.completed[page.head].info.title.clone(),
                ))
            })
            .flatten();
            if let Some((page_id, title)) = page {
                parts::open_entries(page_id, title);
            }
        }
    }
}

fn group_long_pressed(i: i32) {
    if with_state(|s| s.selecting).unwrap_or(true) {
        return;
    }
    let Some((key, kind)) = group_at(i) else {
        return;
    };
    if kind == CardKind::Entry {
        if let Some(path) = group_first_entry(i) {
            show_entry_menu(OFFLINE_PAGE, path);
        }
    } else {
        show_options(Options::GroupMenu(GroupTarget::Group(key)));
    }
}

/// 卡片「⋮」：单条卡是那一条，分 P 卡是第一条（基线 `entries.first.moreBtn`）。
fn group_more(i: i32) {
    if let Some(path) = group_first_entry(i) {
        show_more(OFFLINE_PAGE, path);
    }
}

/// 一项包含的（稿件目录, 条目）——删除用。
fn group_parts(s: &State, key: &str) -> Option<(CardKind, Vec<PathBuf>, Vec<LocalEntry>)> {
    let g = s.groups.iter().find(|g| group_key(g) == key)?;
    let dirs = g
        .pages
        .iter()
        .map(|p| s.completed[p.head].page_dir.clone())
        .collect();
    let entries = g
        .pages
        .iter()
        .flat_map(|p| p.entries.iter().map(|&i| s.completed[i].clone()))
        .collect();
    Some((g.card_kind(), dirs, entries))
}

/// 删已完成的：单条删条目目录（稿件目录只剩它时连稿件目录一起删，基线
/// `deleteDownload`），其余删整个稿件目录（基线 `deletePage`）。先从列表里拿掉，
/// 磁盘在后台删。
fn delete_completed(parts: Vec<(CardKind, Vec<PathBuf>, Vec<LocalEntry>)>) {
    let mut cids = Vec::new();
    let mut jobs: Vec<Box<dyn FnOnce() + Send>> = Vec::new();
    let mut gone_dirs: HashSet<PathBuf> = HashSet::new();
    let mut gone_entries: HashSet<PathBuf> = HashSet::new();
    for (kind, dirs, entries) in parts {
        cids.extend(entries.iter().filter_map(|e| entry_cid(&e.info)));
        if kind == CardKind::Entry {
            for e in entries {
                gone_entries.insert(e.entry_dir.clone());
                jobs.push(Box::new(move || {
                    if let Err(err) = disk::delete_entry(&e.page_dir, &e.entry_dir) {
                        eprintln!("[download] 删缓存条目失败：{err}");
                    }
                }));
            }
        } else {
            for dir in dirs {
                gone_dirs.insert(dir.clone());
                jobs.push(Box::new(move || {
                    if let Err(err) = disk::delete_page(&dir) {
                        eprintln!("[download] 删缓存目录失败：{err}");
                    }
                }));
            }
        }
    }
    remove_from_list(&gone_dirs, &gone_entries, cids);
    if let Some(rt) = with_state(|s| s.rt.clone()) {
        rt.spawn_blocking(move || {
            for job in jobs {
                job();
            }
        });
    }
}

fn remove_from_list(dirs: &HashSet<PathBuf>, entries: &HashSet<PathBuf>, cids: Vec<i64>) {
    with_state(|s| {
        s.completed
            .retain(|e| !dirs.contains(&e.page_dir) && !entries.contains(&e.entry_dir));
        s.results
            .retain(|p| s.completed.iter().any(|e| &e.entry_dir == p));
        s.search_selected.retain(|p| s.results.contains(p));
        if s.results.is_empty() {
            s.search_selecting = false;
        }
    });
    if let Some(engine) = super::engine() {
        engine.forget_completed(cids);
    }
    rebuild_groups();
    rebuild_search();
}

// ---- 正在缓存页 ----

fn task_clicked(i: i32) {
    let Some((cid, selecting)) = with_state(|s| {
        let cid = s.tasks.get(usize::try_from(i).ok()?)?.cid;
        if s.task_selecting && !s.task_selected.remove(&cid) {
            s.task_selected.insert(cid);
        }
        Some((cid, s.task_selecting))
    })
    .flatten() else {
        return;
    };
    if selecting {
        publish_tasks(false);
    } else if let Some(engine) = super::engine() {
        // 基线 `DetailItem` 的点按：在下的暂停，其余开始。
        engine.toggle(cid);
    }
}

fn delete_task(cid: i64) {
    let Some(engine) = super::engine() else {
        return;
    };
    // 基线：删当前且正在下载的那条时接着下一条。
    let next = with_state(|s| {
        s.tasks.iter().any(|t| {
            t.cid == cid
                && t.is_current
                && t.status == bili_domain::download_task::DownloadStatus::Downloading
        })
    })
    .unwrap_or(false);
    engine.delete(cid, next);
}

// ---- 搜索页 ----

fn submit_search() {
    let Some(app) = window() else {
        return;
    };
    let ui = app.global::<OfflineSearch>();
    let keyword = ui.get_keyword().to_string();
    // 基线 `CommonSearchController.onRefresh`：空关键字不搜。
    if keyword.is_empty() {
        return;
    }
    with_state(|s| {
        let facts: Vec<_> = s.completed.iter().map(|e| e.info.facts()).collect();
        s.results = rules::search(&facts, &keyword)
            .into_iter()
            .map(|i| s.completed[i].entry_dir.clone())
            .collect();
        s.search_selected.clear();
        s.search_selecting = false;
    });
    ui.set_searched(true);
    rebuild_search();
}

fn rebuild_search() {
    with_state(|s| {
        s.generations[Which::Search as usize] += 1;
        let mut srcs = Vec::new();
        let cards: Vec<CacheCard> = s
            .results
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let e = s.completed.iter().find(|e| &e.entry_dir == p)?;
                let (mut card, src) =
                    entry_card(e, total_size(std::iter::once(e.info.total_bytes)), true);
                card.checked = s.search_selected.contains(p);
                srcs.push((i, src));
                Some(card)
            })
            .collect();
        s.search_cards.set_vec(cards);
        for (i, src) in srcs {
            if let Some(src) = src {
                load_cover(s, Which::Search, i, src);
            }
        }
    });
    publish_search();
}

fn publish_search() {
    with_state(|s| {
        for (i, p) in s.results.iter().enumerate() {
            let checked = s.search_selected.contains(p);
            if let Some(mut card) = s.search_cards.row_data(i)
                && card.checked != checked
            {
                card.checked = checked;
                s.search_cards.set_row_data(i, card);
            }
        }
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<OfflineSearch>();
            ui.set_selecting(s.search_selecting);
            ui.set_checked_count(i32::try_from(s.search_selected.len()).unwrap_or(i32::MAX));
        }
    });
}

fn search_clicked(i: i32) {
    let selecting = with_state(|s| {
        let p = s.results.get(usize::try_from(i).ok()?)?.clone();
        if s.search_selecting && !s.search_selected.remove(&p) {
            s.search_selected.insert(p);
        }
        Some(s.search_selecting)
    })
    .flatten();
    match selecting {
        Some(true) => publish_search(),
        Some(false) => {
            let path = with_state(|s| s.results.get(usize::try_from(i).ok()?).cloned()).flatten();
            if let Some(path) = path {
                crate::nav::open_offline(&path);
            }
        }
        None => {}
    }
}

fn entries_at(paths: &[PathBuf]) -> Vec<(CardKind, Vec<PathBuf>, Vec<LocalEntry>)> {
    with_state(|s| {
        paths
            .iter()
            .filter_map(|p| s.completed.iter().find(|e| &e.entry_dir == p).cloned())
            .map(|e| (CardKind::Entry, Vec::new(), vec![e]))
            .collect()
    })
    .unwrap_or_default()
}

// ---- 「⋮」菜单 ----

fn show_more(page: i32, path: PathBuf) {
    let actions = with_state(|s| {
        let e = s.completed.iter().find(|e| e.entry_dir == path)?;
        let mut actions = vec![MoreAction::Detail];
        actions.push(if desktop() {
            MoreAction::OpenDir
        } else {
            MoreAction::CopyPath
        });
        if e.info.owner_id.is_some() {
            actions.push(MoreAction::Owner);
        }
        Some(actions)
    })
    .flatten();
    if let Some(actions) = actions {
        show_options(Options::More {
            page,
            path,
            actions,
        });
    }
}

/// 条目的长按菜单（基线 `DetailItem` 的 `onLongPress`）：有哪几项看条目。
fn show_entry_menu(page: i32, path: PathBuf) {
    let items = with_state(|s| {
        let e = s.completed.iter().find(|e| e.entry_dir == path)?;
        Some(bili_domain::download_update::entry_menu(
            bili_api::download::local_segments(&e.info).is_some(),
            e.info.is_completed,
            e.info.ep.is_some(),
        ))
    })
    .flatten();
    if let Some(items) = items {
        show_options(Options::EntryMenu { page, path, items });
    }
}

fn more_action(path: &Path, action: MoreAction) {
    let Some(e) =
        with_state(|s| s.completed.iter().find(|e| e.entry_dir == path).cloned()).flatten()
    else {
        return;
    };
    match action {
        MoreAction::Detail => {
            // 基线：番剧进番剧详情播放页（#904）、课程进课程页（#919），
            // 稿件进详情页、停在这一 P。
            if let Some(ep) = &e.info.ep {
                if bili_domain::download_update::pgc_video_type(&ep.from)
                    == bili_domain::video::VideoType::Pugv
                {
                    crate::nav::open_pugv(
                        e.info.season_id.as_deref().and_then(|s| s.parse().ok()),
                        Some(ep.episode_id),
                        None,
                        None,
                    );
                } else {
                    crate::nav::open_pgc(
                        e.info.season_id.as_deref().and_then(|s| s.parse().ok()),
                        Some(ep.episode_id),
                        None,
                    );
                }
                return;
            }
            crate::nav::open_video_at(
                &e.info.bvid,
                crate::detail::Resume {
                    cid: entry_cid(&e.info),
                    page: None,
                    start_ms: None,
                },
            );
        }
        MoreAction::OpenDir => open_dir(&e.entry_dir),
        MoreAction::CopyPath => copy(&e.entry_dir.display().to_string()),
        MoreAction::Owner => {
            if let Some(mid) = e.info.owner_id {
                crate::nav::open_space(mid);
            }
        }
    }
}

fn copy(text: &str) {
    if let Some(app) = window() {
        crate::share::copy_text(&app, text, "已复制");
    }
}

/// 用系统文件管理器打开目录（基线 `PathUtils.openDir`）。
fn open_dir(path: &Path) {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(target_os = "windows") {
        "explorer"
    } else {
        "xdg-open"
    };
    if let Err(e) = std::process::Command::new(program).arg(path).spawn() {
        eprintln!("[download] 打开目录失败：{e}");
        toast("打开失败");
    }
}

// ---- 缓存路径 ----

fn cache_path_action(k: i32) {
    let Some(current) = super::root().map(|r| r.path) else {
        toast("这个平台还没有下载目录");
        return;
    };
    match k {
        0 => open_dir(&current),
        1 => copy(&current.display().to_string()),
        2 => {
            // 已经是默认目录就什么也不做（基线同）。
            if super::default_root().as_deref() == Some(current.as_path()) {
                return;
            }
            super::reset_root();
            super::reload_completed();
        }
        3 => {
            let Some(picked) = crate::file_dialog::pick_folder("选择缓存路径", Some(&current))
            else {
                return;
            };
            if picked == current {
                return;
            }
            super::set_custom_root(&picked.display().to_string());
            super::reload_completed();
        }
        _ => {}
    }
}

// ---- 选项框与确认框 ----

fn show_options(options: Options) {
    let mut subs: Vec<String> = Vec::new();
    let (page, title, items): (i32, String, Vec<String>) = match &options {
        Options::Task(_) => (DOWNLOADING_PAGE, String::new(), vec!["删除".to_owned()]),
        Options::EntryMenu { page, items, .. } => (
            *page,
            String::new(),
            items
                .iter()
                .map(|&i| update::entry_label(i).to_owned())
                .collect(),
        ),
        Options::GroupMenu(target) => (
            target.page(),
            String::new(),
            std::iter::once("删除")
                .chain(UpdateKind::MENU.into_iter().map(update::label))
                .map(str::to_owned)
                .collect(),
        ),
        Options::UpdateMenu(page) => (
            *page,
            String::new(),
            UpdateKind::MENU
                .into_iter()
                .map(|k| update::label(k).to_owned())
                .collect(),
        ),
        Options::Segments(page, path) => {
            let (items, lines) = parts::segment_lines(path);
            // 一段都没有时基线弹的是空框；空的选项框画不出来，干脆不弹。
            if items.is_empty() {
                return;
            }
            subs = lines;
            (*page, String::new(), items)
        }
        Options::More {
            page,
            path,
            actions,
        } => {
            let owner = with_state(|s| {
                s.completed
                    .iter()
                    .find(|e| &e.entry_dir == path)
                    .and_then(|e| e.info.owner_name.clone())
            })
            .flatten();
            let items = actions
                .iter()
                .map(|a| match a {
                    MoreAction::Detail => "查看详情页".to_owned(),
                    MoreAction::OpenDir => "打开本地文件夹".to_owned(),
                    MoreAction::CopyPath => "复制缓存路径".to_owned(),
                    MoreAction::Owner => match &owner {
                        Some(name) => format!("访问：{name}"),
                        None => "访问用户主页".to_owned(),
                    },
                })
                .collect();
            (*page, String::new(), items)
        }
        Options::CachePath => {
            let path = super::root().map_or_else(String::new, |r| r.path.display().to_string());
            (
                OFFLINE_PAGE,
                format!("缓存路径\n{path}"),
                ["打开", "复制", "重置", "设置新路径"]
                    .map(str::to_owned)
                    .to_vec(),
            )
        }
    };
    with_state(|s| s.options = Some(options));
    let Some(app) = window() else {
        return;
    };
    let model = |v: Vec<String>| {
        ModelRc::new(VecModel::from(
            v.into_iter().map(SharedString::from).collect::<Vec<_>>(),
        ))
    };
    let (items, subs) = (model(items), model(subs));
    // 先写第二行再写选项：选项一有内容框就出来。
    match page {
        DOWNLOADING_PAGE => app.global::<Downloading>().set_options(items),
        SEARCH_PAGE => {
            let ui = app.global::<OfflineSearch>();
            ui.set_options_title(title.into());
            ui.set_options_subs(subs);
            ui.set_options(items);
        }
        SEASON_PAGE => {
            let ui = app.global::<OfflineSeason>();
            ui.set_options_subs(subs);
            ui.set_options(items);
        }
        ENTRIES_PAGE => {
            let ui = app.global::<OfflineEntries>();
            ui.set_options_subs(subs);
            ui.set_options(items);
        }
        _ => {
            let ui = app.global::<OfflineCache>();
            ui.set_options_title(title.into());
            ui.set_options_subs(subs);
            ui.set_options(items);
        }
    }
}

fn close_options() {
    with_state(|s| s.options = None);
    if let Some(app) = window() {
        let empty = ModelRc::new(VecModel::<SharedString>::default());
        app.global::<OfflineCache>().set_options(empty.clone());
        app.global::<Downloading>().set_options(empty.clone());
        app.global::<OfflineSearch>().set_options(empty.clone());
        app.global::<OfflineSeason>().set_options(empty.clone());
        app.global::<OfflineEntries>().set_options(empty);
    }
}

fn option_picked(k: i32) {
    let Some(options) = with_state(|s| s.options.take()).flatten() else {
        return;
    };
    close_options();
    let k = usize::try_from(k).ok();
    match options {
        Options::Task(cid) => ask(Pending::Task(cid)),
        Options::EntryMenu { page, path, items } => match k.and_then(|k| items.get(k)) {
            Some(EntryMenuItem::Delete) => ask(Pending::Entry { page, path }),
            Some(EntryMenuItem::ShowSegments) => show_options(Options::Segments(page, path)),
            Some(&item) => {
                if let Some(kind) = item.update_kind() {
                    parts::update_entry(kind, &path);
                }
            }
            None => {}
        },
        Options::GroupMenu(target) => match k {
            Some(0) => match target {
                GroupTarget::Group(key) => ask(Pending::Group(key)),
                GroupTarget::Page(page_id) => ask(Pending::Page(page_id)),
            },
            Some(k) => {
                if let Some(&kind) = UpdateKind::MENU.get(k - 1) {
                    parts::update_group(kind, &target);
                }
            }
            None => {}
        },
        Options::UpdateMenu(page) => {
            if let Some(&kind) = k.and_then(|k| UpdateKind::MENU.get(k)) {
                parts::update_selected(kind, page);
            }
        }
        Options::Segments(..) => {}
        Options::More { path, actions, .. } => {
            if let Some(&a) = k.and_then(|k| actions.get(k)) {
                more_action(&path, a);
            }
        }
        Options::CachePath => {
            if let Some(k) = k.and_then(|k| i32::try_from(k).ok()) {
                cache_path_action(k);
            }
        }
    }
}

fn ask(pending: Pending) {
    let text = match &pending {
        Pending::Group(key) => {
            let kind = with_state(|s| {
                s.groups
                    .iter()
                    .find(|g| &group_key(g) == key)
                    .map(SeasonGroup::card_kind)
            })
            .flatten();
            if kind == Some(CardKind::Entry) {
                "确定删除该视频？"
            } else {
                "确定删除？"
            }
        }
        Pending::Page(_) => "确定删除？",
        Pending::Task(_) | Pending::Entry { .. } => "确定删除该视频？",
        Pending::Groups
        | Pending::Tasks
        | Pending::SearchSelected
        | Pending::SeasonSelected
        | Pending::EntriesSelected => "确定删除选中视频？",
    };
    let page = match pending {
        Pending::Task(_) | Pending::Tasks => DOWNLOADING_PAGE,
        Pending::SearchSelected => SEARCH_PAGE,
        Pending::Page(_) | Pending::SeasonSelected => SEASON_PAGE,
        Pending::EntriesSelected => ENTRIES_PAGE,
        Pending::Entry { page, .. } => page,
        Pending::Group(_) | Pending::Groups => OFFLINE_PAGE,
    };
    with_state(|s| s.pending = Some(pending));
    if let Some(app) = window() {
        match page {
            DOWNLOADING_PAGE => app.global::<Downloading>().set_confirm_text(text.into()),
            SEARCH_PAGE => app.global::<OfflineSearch>().set_confirm_text(text.into()),
            SEASON_PAGE => app.global::<OfflineSeason>().set_confirm_text(text.into()),
            ENTRIES_PAGE => app.global::<OfflineEntries>().set_confirm_text(text.into()),
            _ => app.global::<OfflineCache>().set_confirm_text(text.into()),
        }
    }
}

fn close_confirm() {
    with_state(|s| s.pending = None);
    if let Some(app) = window() {
        app.global::<OfflineCache>()
            .set_confirm_text(SharedString::new());
        app.global::<Downloading>()
            .set_confirm_text(SharedString::new());
        app.global::<OfflineSearch>()
            .set_confirm_text(SharedString::new());
        app.global::<OfflineSeason>()
            .set_confirm_text(SharedString::new());
        app.global::<OfflineEntries>()
            .set_confirm_text(SharedString::new());
    }
}

fn confirm_accept() {
    let Some(pending) = with_state(|s| s.pending.take()).flatten() else {
        return;
    };
    close_confirm();
    match pending {
        Pending::Group(key) => {
            if let Some(parts) = with_state(|s| group_parts(s, &key)).flatten() {
                delete_completed(vec![parts]);
            }
        }
        Pending::Groups => {
            // 基线多选删除：选中的每一项都删整组目录（`deletePage`）。
            let parts = with_state(|s| {
                s.groups
                    .iter()
                    .filter(|g| s.selected.contains(&group_key(g)))
                    .filter_map(|g| group_parts(s, &group_key(g)))
                    .map(|(_, dirs, entries)| (CardKind::Page, dirs, entries))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
            with_state(|s| {
                s.selecting = false;
                s.selected.clear();
            });
            delete_completed(parts);
        }
        Pending::Task(cid) => delete_task(cid),
        Pending::Tasks => {
            let cids = with_state(|s| {
                let cids: Vec<i64> = s
                    .tasks
                    .iter()
                    .map(|t| t.cid)
                    .filter(|c| s.task_selected.contains(c))
                    .collect();
                s.task_selecting = false;
                s.task_selected.clear();
                cids
            })
            .unwrap_or_default();
            publish_tasks(false);
            if let Some(engine) = super::engine() {
                engine.delete_many(cids);
            }
        }
        Pending::Entry { page, path } => {
            if page == ENTRIES_PAGE {
                parts::delete_on_entries_page(&path);
            } else {
                delete_completed(entries_at(&[path]));
            }
        }
        Pending::SearchSelected => {
            let paths = with_state(|s| {
                let paths: Vec<PathBuf> = s
                    .results
                    .iter()
                    .filter(|p| s.search_selected.contains(*p))
                    .cloned()
                    .collect();
                s.search_selecting = false;
                s.search_selected.clear();
                paths
            })
            .unwrap_or_default();
            delete_completed(entries_at(&paths));
        }
        Pending::Page(page_id) => parts::delete_pages(&[page_id]),
        Pending::SeasonSelected => parts::delete_selected_pages(),
        Pending::EntriesSelected => parts::delete_selected_entries(),
    }
}

fn leave_select(page: i32) {
    with_state(|s| match page {
        DOWNLOADING_PAGE => {
            s.task_selecting = false;
            s.task_selected.clear();
        }
        SEARCH_PAGE => {
            s.search_selecting = false;
            s.search_selected.clear();
        }
        SEASON_PAGE | ENTRIES_PAGE => parts::clear_select(s, page),
        _ => {
            s.selecting = false;
            s.selected.clear();
        }
    });
    match page {
        DOWNLOADING_PAGE => publish_tasks(false),
        SEARCH_PAGE => publish_search(),
        SEASON_PAGE | ENTRIES_PAGE => parts::publish(page),
        _ => publish_groups(),
    }
}

/// 返回键：先关加载框（= 取消那次更新）、选项框 / 确认框，再退出多选（基线
/// `popScope`）。吃掉了返回 true。
pub fn close_top(page: i32) -> bool {
    if parts::cancel_update() {
        return true;
    }
    if with_state(|s| s.options.is_some()).unwrap_or(false) {
        close_options();
        return true;
    }
    if with_state(|s| s.pending.is_some()).unwrap_or(false) {
        close_confirm();
        return true;
    }
    let selecting = with_state(|s| match page {
        OFFLINE_PAGE => s.selecting,
        DOWNLOADING_PAGE => s.task_selecting,
        SEARCH_PAGE => s.search_selecting,
        SEASON_PAGE | ENTRIES_PAGE => parts::selecting(s, page),
        _ => false,
    })
    .unwrap_or(false);
    if selecting {
        leave_select(page);
    }
    selecting
}

// ---- 调试 ----

/// `KK_NAV` 的 `offline…` / `downloading`（`rest` 是去掉 `offline` 之后的部分）。
pub fn debug_run(action: &str) {
    let Some(app) = window() else {
        return;
    };
    let n = |s: &str| s.parse::<i32>().ok();
    if action == "downloading" {
        app.invoke_open_page(DOWNLOADING_PAGE);
        return;
    }
    let Some(rest) = action.strip_prefix("offline") else {
        return;
    };
    if rest.is_empty() {
        app.invoke_open_page(OFFLINE_PAGE);
    } else if let Some(k) = rest.strip_prefix("-search=") {
        app.invoke_open_page(SEARCH_PAGE);
        app.global::<OfflineSearch>().set_keyword(k.into());
        submit_search();
    } else if let Some(i) = rest.strip_prefix("-tap=").and_then(n) {
        group_clicked(i);
    } else if let Some(i) = rest.strip_prefix("-long=").and_then(n) {
        group_long_pressed(i);
    } else if let Some(i) = rest.strip_prefix("-more=").and_then(n) {
        group_more(i);
    } else if let Some(k) = rest.strip_prefix("-pick=").and_then(n) {
        option_picked(k);
    } else if rest == "-select" {
        with_state(|s| s.selecting = true);
        publish_groups();
    } else if rest == "-ok" {
        confirm_accept();
    } else if rest == "-path" {
        show_options(Options::CachePath);
    } else if !parts::debug_run(rest) && !super::play::debug_run(rest) {
        eprintln!("[download] 不认识的动作 offline{rest}");
    }
}
