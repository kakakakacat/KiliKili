//! 合集分 P 页与条目页（#651），以及各页的「更新」：长按菜单里的单条 / 整组
//! 更新、多选时顶栏的「更新」与加载框。
//!
//! 对应基线 `v0.1.0:lib/pages/download/page/view.dart`（`DownloadPagePage`：一个
//! 合集里的各稿件，只有一条的画条目卡、多条的画分 P 卡）、
//! `v0.1.0:lib/pages/download/detail/view.dart`（`DownloadDetailPage`：一个稿件 / 番剧
//! 的各条，标题用 `showTitle`）、`detail/widgets/item.dart`（`DetailItem` 的
//! 长按菜单与「空降片段」框）和 `download_action_mixin.dart`（更新菜单、
//! 数量检查、分块并发、结论提示）。
//!
//! 两页的内容都从父模块的分组结果（`State::groups`）里取：组内排序
//! `bili_domain::download::{sort_pages, sort_entries}`，条目菜单有哪几项
//! `bili_domain::download_update::entry_menu`，更新本身在
//! `bili_api::download::update`。列表一变（删除、下完一条、合集信息更新）父
//! 模块重建分组后调 [`rebuild`]，同基线两页听 `flag` 重读。
//!
//! 点条目是离线播放（`super::super::play`，#652）。与基线的差别：卡片底部的
//! 本地观看进度条与删除时清进度没做；加载框多一个「取消」按钮
//! （基线只能按返回键关）；「更新」菜单是居中的选项框（基线贴着按钮弹出）。
//!
//! 调试（接在 `KK_NAV=…:offline` 之后，对着当前页）：`offline-sub-tap=n` /
//! `offline-sub-long=n` / `offline-sub-more=n` 点 / 长按第 n 张卡 / 点「⋮」，
//! `offline-sub-select` 进多选，`offline-update` 打开多选顶栏的「更新」菜单
//! （离线缓存页、搜索页也认），`offline-cancel` 关加载框（取消）。

use std::cell::Cell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bili_api::download::local_segments;
use bili_api::download::update::BatchOutcome;
use bili_core::display_format::timestamp_ms;
use bili_domain::download::{self as rules, PageGroup};
use bili_domain::download_update::{UpdateKind, UpdateSummary};
use bili_store::download::LocalEntry;
use slint::{ComponentHandle, Model, ModelRc, VecModel};

use super::update::{self, NotStarted};
use super::{
    CardKind, ENTRIES_PAGE, GroupTarget, OFFLINE_PAGE, Options, Pending, SEARCH_PAGE, SEASON_PAGE,
    State, Which, ask, close_confirm, close_options, confirm_accept, delete_completed, entries_at,
    entry_card, group_key, group_parts, leave_select, load_cover, option_picked, page_card,
    rebuild_groups, rebuild_search, show_entry_menu, show_more, show_options, toast, total_size,
    window, with_state,
};
use crate::{AppWindow, CacheCard, OfflineEntries, OfflineSeason, OfflineUpdate};

/// 合集分 P 页（基线 `DownloadPagePage`）。
pub(super) struct SeasonView {
    season_id: i64,
    title: String,
    /// 排过序的各格（下标指回 `State::completed`，随 [`rebuild`] 重算）。
    pages: Vec<PageGroup>,
    selecting: bool,
    /// 选中的格（`page_id`）。
    selected: HashSet<String>,
}

/// 条目页（基线 `DownloadDetailPage`）。
pub(super) struct EntriesView {
    page_id: String,
    title: String,
    /// 排过序的条目（下标指回 `State::completed`，随 [`rebuild`] 重算）。
    entries: Vec<usize>,
    selecting: bool,
    /// 选中的条目（条目目录）。
    selected: HashSet<PathBuf>,
}

/// 开着加载框的那次批量更新。
pub(super) struct Busy {
    id: u64,
    cancel: Arc<AtomicBool>,
    page: i32,
    /// 从多选顶栏起的：取消时一并退出多选（基线 `onDismiss` 里的
    /// `handleSelect()`）。
    from_select: bool,
}

crate::ui_local::ui_local! {
    static NEXT_UPDATE: Cell<u64> = const { Cell::new(0) };
}

fn index(i: i32) -> Option<usize> {
    usize::try_from(i).ok()
}

pub(super) fn install(app: &AppWindow) -> (Rc<VecModel<CacheCard>>, Rc<VecModel<CacheCard>>) {
    let season_cards = Rc::new(VecModel::default());
    let entry_cards = Rc::new(VecModel::default());

    let ui = app.global::<OfflineSeason>();
    ui.set_items(ModelRc::from(season_cards.clone()));
    ui.on_toggle_select(|| toggle_select(SEASON_PAGE));
    ui.on_clicked(season_clicked);
    ui.on_long_pressed(season_long_pressed);
    ui.on_more(season_more);
    ui.on_select_all(|| {
        with_state(|s| {
            if let Some(v) = s.season.as_mut() {
                v.selected = v.pages.iter().map(|p| p.page_id.clone()).collect();
            }
        });
        publish(SEASON_PAGE);
    });
    ui.on_cancel_select(|| leave_select(SEASON_PAGE));
    ui.on_remove_selected(|| {
        if with_state(|s| s.season.as_ref().is_some_and(|v| !v.selected.is_empty())) == Some(true) {
            ask(Pending::SeasonSelected);
        }
    });
    ui.on_update(|| show_options(Options::UpdateMenu(SEASON_PAGE)));
    ui.on_confirm_accept(confirm_accept);
    ui.on_confirm_cancel(close_confirm);
    ui.on_option_picked(option_picked);
    ui.on_options_cancel(close_options);

    let ui = app.global::<OfflineEntries>();
    ui.set_items(ModelRc::from(entry_cards.clone()));
    ui.on_toggle_select(|| toggle_select(ENTRIES_PAGE));
    ui.on_clicked(entries_clicked);
    ui.on_long_pressed(|i| {
        if let Some(path) = entry_at(i, true) {
            show_entry_menu(ENTRIES_PAGE, path);
        }
    });
    ui.on_more(|i| {
        if let Some(path) = entry_at(i, false) {
            show_more(ENTRIES_PAGE, path);
        }
    });
    ui.on_select_all(|| {
        with_state(|s| {
            let State {
                entries, completed, ..
            } = s;
            if let Some(v) = entries.as_mut() {
                v.selected = v
                    .entries
                    .iter()
                    .map(|&i| completed[i].entry_dir.clone())
                    .collect();
            }
        });
        publish(ENTRIES_PAGE);
    });
    ui.on_cancel_select(|| leave_select(ENTRIES_PAGE));
    ui.on_remove_selected(|| {
        if with_state(|s| s.entries.as_ref().is_some_and(|v| !v.selected.is_empty())) == Some(true)
        {
            ask(Pending::EntriesSelected);
        }
    });
    ui.on_update(|| show_options(Options::UpdateMenu(ENTRIES_PAGE)));
    ui.on_confirm_accept(confirm_accept);
    ui.on_confirm_cancel(close_confirm);
    ui.on_option_picked(option_picked);
    ui.on_options_cancel(close_options);

    app.global::<OfflineUpdate>().on_cancel(|| {
        cancel_update();
    });

    (season_cards, entry_cards)
}

// ---- 打开与重建 ----

/// 打开合集分 P 页（离线缓存页点合集卡）。
pub(super) fn open_season(season_id: i64, title: String) {
    with_state(|s| {
        s.season = Some(SeasonView {
            season_id,
            title,
            pages: Vec::new(),
            selecting: false,
            selected: HashSet::new(),
        });
    });
    rebuild_season();
    if let Some(app) = window() {
        app.invoke_open_page(SEASON_PAGE);
    }
}

/// 打开条目页（离线缓存页 / 合集分 P 页点分 P 卡）。
pub(super) fn open_entries(page_id: String, title: String) {
    with_state(|s| {
        s.entries = Some(EntriesView {
            page_id,
            title,
            entries: Vec::new(),
            selecting: false,
            selected: HashSet::new(),
        });
    });
    rebuild_entries();
    if let Some(app) = window() {
        app.invoke_open_page(ENTRIES_PAGE);
    }
}

/// 分组变了：两页按新分组重读（基线 `_loadList`）。
pub(super) fn rebuild() {
    rebuild_season();
    rebuild_entries();
}

/// 合集分 P 页的一格：只有一条画条目卡（基线 `DetailItem`，`showTitle: true`），
/// 否则画分 P 卡。
fn season_card(completed: &[LocalEntry], page: &PageGroup) -> (CacheCard, Option<super::CoverSrc>) {
    if let [only] = page.entries.as_slice() {
        let e = &completed[*only];
        entry_card(e, total_size(std::iter::once(e.info.total_bytes)), true)
    } else {
        page_card(completed, page)
    }
}

fn rebuild_season() {
    let shown = with_state(|s| {
        let id = s.season.as_ref()?.season_id;
        let facts: Vec<_> = s.completed.iter().map(|e| e.info.facts()).collect();
        // 基线按合集信息找那一项；找不到（整个合集删光了）就是空列表。
        let mut pages = s
            .groups
            .iter()
            .find(|g| g.season_id == Some(id))
            .map(|g| g.pages.clone())
            .unwrap_or_default();
        rules::sort_pages(&mut pages, &facts);
        drop(facts);
        let view = s.season.as_mut()?;
        let ids: HashSet<&str> = pages.iter().map(|p| p.page_id.as_str()).collect();
        view.selected.retain(|k| ids.contains(k.as_str()));
        if pages.is_empty() {
            view.selecting = false;
        }
        s.generations[Which::Season as usize] += 1;
        let mut srcs = Vec::new();
        let cards: Vec<CacheCard> = pages
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let (card, src) = season_card(&s.completed, p);
                srcs.push((i, src));
                card
            })
            .collect();
        if let Some(view) = s.season.as_mut() {
            view.pages = pages;
        }
        s.season_cards.set_vec(cards);
        for (i, src) in srcs {
            if let Some(src) = src {
                load_cover(s, Which::Season, i, src);
            }
        }
        Some(())
    })
    .flatten();
    if shown.is_some() {
        publish(SEASON_PAGE);
    }
}

fn rebuild_entries() {
    let shown = with_state(|s| {
        let page_id = s.entries.as_ref()?.page_id.clone();
        let facts: Vec<_> = s.completed.iter().map(|e| e.info.facts()).collect();
        // 基线把所有组的各格都找一遍，最后找到的为准。
        let mut entries = s
            .groups
            .iter()
            .flat_map(|g| &g.pages)
            .rfind(|p| p.page_id == page_id)
            .map(|p| p.entries.clone())
            .unwrap_or_default();
        rules::sort_entries(&mut entries, &facts);
        let titles: Vec<String> = entries.iter().map(|&i| facts[i].show_title()).collect();
        drop(facts);
        s.generations[Which::Entries as usize] += 1;
        let mut srcs = Vec::new();
        let cards: Vec<CacheCard> = entries
            .iter()
            .zip(titles)
            .enumerate()
            .map(|(n, (&i, title))| {
                let e = &s.completed[i];
                // `showTitle: false`：标题用条目自己的（分 P 名 / 番剧集名）。
                let (mut card, src) =
                    entry_card(e, total_size(std::iter::once(e.info.total_bytes)), true);
                card.title = title.into();
                srcs.push((n, src));
                card
            })
            .collect();
        let dirs: HashSet<PathBuf> = entries
            .iter()
            .map(|&i| s.completed[i].entry_dir.clone())
            .collect();
        let view = s.entries.as_mut()?;
        view.selected.retain(|p| dirs.contains(p));
        if entries.is_empty() {
            view.selecting = false;
        }
        view.entries = entries;
        s.entry_cards.set_vec(cards);
        for (i, src) in srcs {
            if let Some(src) = src {
                load_cover(s, Which::Entries, i, src);
            }
        }
        Some(())
    })
    .flatten();
    if shown.is_some() {
        publish(ENTRIES_PAGE);
    }
}

/// 只改勾选、多选开关与标题（不重读封面）。
pub(super) fn publish(page: i32) {
    with_state(|s| {
        let Some(app) = s.window.upgrade() else {
            return;
        };
        if page == SEASON_PAGE {
            let Some(v) = s.season.as_ref() else {
                return;
            };
            for (i, p) in v.pages.iter().enumerate() {
                set_checked(&s.season_cards, i, v.selected.contains(&p.page_id));
            }
            let ui = app.global::<OfflineSeason>();
            ui.set_title(v.title.as_str().into());
            ui.set_selecting(v.selecting);
            ui.set_checked_count(i32::try_from(v.selected.len()).unwrap_or(i32::MAX));
        } else if page == ENTRIES_PAGE {
            let Some(v) = s.entries.as_ref() else {
                return;
            };
            for (n, &i) in v.entries.iter().enumerate() {
                let checked = v.selected.contains(&s.completed[i].entry_dir);
                set_checked(&s.entry_cards, n, checked);
            }
            let ui = app.global::<OfflineEntries>();
            ui.set_title(v.title.as_str().into());
            ui.set_selecting(v.selecting);
            ui.set_checked_count(i32::try_from(v.selected.len()).unwrap_or(i32::MAX));
        }
    });
}

fn set_checked(model: &VecModel<CacheCard>, i: usize, checked: bool) {
    if let Some(mut card) = model.row_data(i)
        && card.checked != checked
    {
        card.checked = checked;
        model.set_row_data(i, card);
    }
}

// ---- 多选 ----

fn toggle_select(page: i32) {
    with_state(|s| {
        if page == SEASON_PAGE {
            if let Some(v) = s.season.as_mut() {
                v.selecting = !v.selecting;
                v.selected.clear();
            }
        } else if let Some(v) = s.entries.as_mut() {
            v.selecting = !v.selecting;
            v.selected.clear();
        }
    });
    publish(page);
}

pub(super) fn clear_select(s: &mut State, page: i32) {
    if page == SEASON_PAGE {
        if let Some(v) = s.season.as_mut() {
            v.selecting = false;
            v.selected.clear();
        }
    } else if let Some(v) = s.entries.as_mut() {
        v.selecting = false;
        v.selected.clear();
    }
}

pub(super) fn selecting(s: &State, page: i32) -> bool {
    if page == SEASON_PAGE {
        s.season.as_ref().is_some_and(|v| v.selecting)
    } else {
        s.entries.as_ref().is_some_and(|v| v.selecting)
    }
}

// ---- 合集分 P 页 ----

/// 第 i 格的 `page_id`、条数与第一条的目录。
fn season_page_at(i: i32) -> Option<(String, usize, PathBuf)> {
    with_state(|s| {
        let p = s.season.as_ref()?.pages.get(index(i)?)?;
        let first = s.completed.get(*p.entries.first()?)?;
        Some((p.page_id.clone(), p.entries.len(), first.entry_dir.clone()))
    })
    .flatten()
}

fn season_clicked(i: i32) {
    let Some((page_id, count, _)) = season_page_at(i) else {
        return;
    };
    let selecting = with_state(|s| {
        let v = s.season.as_mut()?;
        if v.selecting && !v.selected.remove(&page_id) {
            v.selected.insert(page_id.clone());
        }
        Some(v.selecting)
    })
    .flatten()
    .unwrap_or(false);
    if selecting {
        publish(SEASON_PAGE);
    } else if count == 1 {
        if let Some((_, _, path)) = season_page_at(i) {
            crate::nav::open_offline(&path);
        }
    } else {
        // 基线 `PageInfoItem`：进条目页，标题是这一格的标题。
        let title = with_state(|s| {
            let v = s.season.as_ref()?;
            let p = v.pages.iter().find(|p| p.page_id == page_id)?;
            Some(s.completed.get(p.head)?.info.title.clone())
        })
        .flatten()
        .unwrap_or_default();
        open_entries(page_id, title);
    }
}

fn season_long_pressed(i: i32) {
    if with_state(|s| selecting(s, SEASON_PAGE)).unwrap_or(true) {
        return;
    }
    let Some((page_id, count, first)) = season_page_at(i) else {
        return;
    };
    if count == 1 {
        show_entry_menu(SEASON_PAGE, first);
    } else {
        show_options(Options::GroupMenu(GroupTarget::Page(page_id)));
    }
}

/// 「⋮」：只有一条的是那一条，多条的是第一条（基线 `entries.first.moreBtn`）。
fn season_more(i: i32) {
    if let Some((_, _, first)) = season_page_at(i) {
        show_more(SEASON_PAGE, first);
    }
}

/// 合集分 P 页某一格的（稿件目录, 条目）——删除与更新用。
fn season_page_parts(s: &State, page_id: &str) -> Option<(PathBuf, Vec<LocalEntry>)> {
    let p = s
        .season
        .as_ref()?
        .pages
        .iter()
        .find(|p| p.page_id == page_id)?;
    let dir = s.completed.get(p.head)?.page_dir.clone();
    let entries = p.entries.iter().map(|&i| s.completed[i].clone()).collect();
    Some((dir, entries))
}

/// 删整格（基线 `deletePage`）。
pub(super) fn delete_pages(page_ids: &[String]) {
    let parts = with_state(|s| {
        page_ids
            .iter()
            .filter_map(|id| season_page_parts(s, id))
            .map(|(dir, entries)| (CardKind::Page, vec![dir], entries))
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    delete_completed(parts);
}

/// 合集分 P 页多选删除：选中的每一格都删整个目录，然后退出多选（不返回）。
pub(super) fn delete_selected_pages() {
    let ids = with_state(|s| {
        let v = s.season.as_mut()?;
        let ids: Vec<String> = v
            .pages
            .iter()
            .map(|p| p.page_id.clone())
            .filter(|id| v.selected.contains(id))
            .collect();
        v.selecting = false;
        v.selected.clear();
        Some(ids)
    })
    .flatten()
    .unwrap_or_default();
    publish(SEASON_PAGE);
    delete_pages(&ids);
}

// ---- 条目页 ----

/// 第 i 条的目录；`skip_selecting` 时多选中返回 `None`（长按不响应）。
fn entry_at(i: i32, skip_selecting: bool) -> Option<PathBuf> {
    with_state(|s| {
        let v = s.entries.as_ref()?;
        if skip_selecting && v.selecting {
            return None;
        }
        let &n = v.entries.get(index(i)?)?;
        Some(s.completed.get(n)?.entry_dir.clone())
    })
    .flatten()
}

fn entries_clicked(i: i32) {
    let Some(path) = entry_at(i, false) else {
        return;
    };
    let selecting = with_state(|s| {
        let v = s.entries.as_mut()?;
        if v.selecting && !v.selected.remove(&path) {
            v.selected.insert(path);
        }
        Some(v.selecting)
    })
    .flatten()
    .unwrap_or(false);
    if selecting {
        publish(ENTRIES_PAGE);
    } else if let Some(path) = entry_at(i, false) {
        crate::nav::open_offline(&path);
    }
}

/// 条目页单删（基线 `DownloadDetailPage` 的 `onDelete`）：只剩这一条时删整个
/// 稿件目录并返回，否则只删这一条。
pub(super) fn delete_on_entries_page(path: &Path) {
    let only = with_state(|s| {
        let v = s.entries.as_ref()?;
        match v.entries.as_slice() {
            [only] => {
                let e = s.completed.get(*only)?;
                (e.entry_dir == path).then(|| (e.page_dir.clone(), e.clone()))
            }
            _ => None,
        }
    })
    .flatten();
    match only {
        Some((dir, e)) => {
            delete_completed(vec![(CardKind::Page, vec![dir], vec![e])]);
            pop(ENTRIES_PAGE);
        }
        None => delete_completed(entries_at(&[path.to_path_buf()])),
    }
}

/// 条目页多选删除：逐条删；全删了就返回，否则退出多选。
pub(super) fn delete_selected_entries() {
    let picked = with_state(|s| {
        let State {
            entries, completed, ..
        } = s;
        let v = entries.as_mut()?;
        let paths: Vec<PathBuf> = v
            .entries
            .iter()
            .map(|&i| completed[i].entry_dir.clone())
            .filter(|p| v.selected.contains(p))
            .collect();
        let all = paths.len() == v.entries.len();
        v.selecting = false;
        v.selected.clear();
        Some((paths, all))
    })
    .flatten();
    let Some((paths, all)) = picked else {
        return;
    };
    publish(ENTRIES_PAGE);
    delete_completed(entries_at(&paths));
    if all {
        pop(ENTRIES_PAGE);
    }
}

/// 还停在这一页就返回一页。
fn pop(page: i32) {
    if window().is_some_and(|app| app.get_page() == page) {
        crate::nav::back();
    }
}

// ---- 「空降片段」框 ----

/// 「空降片段」框的各行：分类名与「起 至 止」（基线 `showSegmentsDetail`，
/// 时间是 `formatDuration(ms / 1000)` 的带毫秒写法）。
pub(super) fn segment_lines(path: &Path) -> (Vec<String>, Vec<String>) {
    let segments = with_state(|s| {
        let e = s.completed.iter().find(|e| e.entry_dir == path)?;
        local_segments(&e.info)
    })
    .flatten()
    .unwrap_or_default();
    segments
        .into_iter()
        .map(|seg| {
            (
                crate::sponsor::category_title(&seg.category).to_owned(),
                format!(
                    "{} 至 {}",
                    timestamp_ms(seg.start_ms),
                    timestamp_ms(seg.end_ms)
                ),
            )
        })
        .unzip()
}

// ---- 更新 ----

/// [`update::run`] 没开始时：超过上限提示，其余不提示。
fn started(r: Result<Arc<AtomicBool>, NotStarted>) -> Option<Arc<AtomicBool>> {
    match r {
        Ok(cancel) => Some(cancel),
        Err(NotStarted::TooMany(text)) => {
            toast(text);
            None
        }
        Err(NotStarted::Empty) => None,
        Err(NotStarted::NoEngine) => {
            eprintln!("[download] 任务引擎还没建，不能更新");
            None
        }
    }
}

/// 更新完把写回的条目换进列表；合集信息更新成功时重新分组（基线
/// `refreshIfUpdated`）。
fn apply(kind: UpdateKind, outcome: BatchOutcome) {
    let regroup = kind.regroups() && outcome.summary == UpdateSummary::Success;
    with_state(|s| {
        for e in outcome.entries {
            if let Some(slot) = s.completed.iter_mut().find(|c| c.entry_dir == e.entry_dir) {
                *slot = e;
            }
        }
    });
    if regroup {
        rebuild_groups();
        rebuild_search();
    }
}

/// 条目菜单里的一项更新（基线 `DetailItem._onUpdate`）：不出加载框，做完
/// 提示成败。
pub(super) fn update_entry(kind: UpdateKind, path: &Path) {
    let Some(e) =
        with_state(|s| s.completed.iter().find(|e| e.entry_dir == path).cloned()).flatten()
    else {
        return;
    };
    let r = update::run(kind, 1, vec![e], |kind, outcome| {
        let summary = outcome.summary;
        apply(kind, outcome);
        toast(update::summary_text(summary));
    });
    started(r);
}

/// 合集 / 分 P 长按菜单里的一项更新（基线 `_updateSeason` / `updatePage`）：
/// 数的是条目数。
pub(super) fn update_group(kind: UpdateKind, target: &GroupTarget) {
    let entries = with_state(|s| match target {
        GroupTarget::Group(key) => group_parts(s, key).map(|(_, _, entries)| entries),
        GroupTarget::Page(page_id) => season_page_parts(s, page_id).map(|(_, entries)| entries),
    })
    .flatten()
    .unwrap_or_default();
    start_batch(kind, entries.len(), entries, target.page(), false);
}

/// 多选顶栏的「更新」（基线各页的 `onUpdate`）：数的是选中了几项。
pub(super) fn update_selected(kind: UpdateKind, page: i32) {
    let picked = with_state(|s| match page {
        OFFLINE_PAGE => {
            let entries = s
                .groups
                .iter()
                .filter(|g| s.selected.contains(&group_key(g)))
                .filter_map(|g| group_parts(s, &group_key(g)))
                .flat_map(|(_, _, entries)| entries)
                .collect();
            (s.selected.len(), entries)
        }
        SEARCH_PAGE => {
            let entries = s
                .results
                .iter()
                .filter(|p| s.search_selected.contains(*p))
                .filter_map(|p| s.completed.iter().find(|e| &e.entry_dir == p).cloned())
                .collect();
            (s.search_selected.len(), entries)
        }
        SEASON_PAGE => {
            let Some(v) = s.season.as_ref() else {
                return (0, Vec::new());
            };
            let entries = v
                .pages
                .iter()
                .filter(|p| v.selected.contains(&p.page_id))
                .flat_map(|p| p.entries.iter().map(|&i| s.completed[i].clone()))
                .collect();
            (v.selected.len(), entries)
        }
        ENTRIES_PAGE => {
            let Some(v) = s.entries.as_ref() else {
                return (0, Vec::new());
            };
            let entries = v
                .entries
                .iter()
                .map(|&i| &s.completed[i])
                .filter(|e| v.selected.contains(&e.entry_dir))
                .cloned()
                .collect();
            (v.selected.len(), entries)
        }
        _ => (0, Vec::new()),
    });
    if let Some((count, entries)) = picked {
        start_batch(kind, count, entries, page, true);
    }
}

/// 起一次带加载框的批量更新；做完提示结论（基线 `toastUpdateResult`）。
fn start_batch(
    kind: UpdateKind,
    count: usize,
    entries: Vec<LocalEntry>,
    page: i32,
    from_select: bool,
) {
    let id = NEXT_UPDATE.with(|n| {
        n.set(n.get() + 1);
        n.get()
    });
    let r = update::run(kind, count, entries, move |kind, outcome| {
        let summary = outcome.summary;
        apply(kind, outcome);
        // 加载框还是这一次的就关掉（取消时已经关了）。
        let mine = with_state(|s| {
            let mine = s.busy.as_ref().is_some_and(|b| b.id == id);
            if mine {
                s.busy = None;
            }
            mine
        })
        .unwrap_or(false);
        if mine {
            set_busy(false);
        }
        toast(update::summary_text(summary));
    });
    if let Some(cancel) = started(r) {
        with_state(|s| {
            s.busy = Some(Busy {
                id,
                cancel,
                page,
                from_select,
            });
        });
        set_busy(true);
    }
}

fn set_busy(busy: bool) {
    if let Some(app) = window() {
        app.global::<OfflineUpdate>().set_busy(busy);
    }
}

/// 关加载框 = 取消那次更新（做完当前这一块就停，结论提示「已取消」）。开着
/// 加载框时返回 true。
pub(super) fn cancel_update() -> bool {
    let Some(busy) = with_state(|s| s.busy.take()).flatten() else {
        return false;
    };
    busy.cancel.store(true, Ordering::Relaxed);
    set_busy(false);
    if busy.from_select {
        leave_select(busy.page);
    }
    true
}

// ---- 调试 ----

/// `offline-…` 里归这里的动作；认得就返回 true。
pub(super) fn debug_run(rest: &str) -> bool {
    let page = window().map_or(0, |app| app.get_page());
    let n = |s: &str| s.parse::<i32>().ok();
    if let Some(i) = rest.strip_prefix("-sub-tap=").and_then(n) {
        if page == SEASON_PAGE {
            season_clicked(i);
        } else {
            entries_clicked(i);
        }
    } else if let Some(i) = rest.strip_prefix("-sub-long=").and_then(n) {
        if page == SEASON_PAGE {
            season_long_pressed(i);
        } else if let Some(path) = entry_at(i, true) {
            show_entry_menu(ENTRIES_PAGE, path);
        }
    } else if let Some(i) = rest.strip_prefix("-sub-more=").and_then(n) {
        if page == SEASON_PAGE {
            season_more(i);
        } else if let Some(path) = entry_at(i, false) {
            show_more(ENTRIES_PAGE, path);
        }
    } else if rest == "-sub-select" {
        if page == SEASON_PAGE || page == ENTRIES_PAGE {
            toggle_select(page);
        }
    } else if rest == "-update" {
        show_options(Options::UpdateMenu(page));
    } else if rest == "-cancel" {
        cancel_update();
    } else {
        return false;
    }
    true
}
