//! 离线缓存的「更新」（#645）：更新弹幕 / 片段 / 合集信息 / 音量均衡 /
//! 字幕与分段信息，单条与批量。宿主只管菜单文案、结论提示与把结果交回界面
//! 线程；分流、数量上限、并发与结论在 `bili_domain::download_update`，请求与
//! 落盘在 `bili_api::download::update`。
//!
//! 更新菜单、条目菜单与加载框在 `pages.rs` / `pages/parts.rs`（#651），用
//! [`run`] 起一次批量、置位返回的标志即取消；调试入口
//! `KK_NAV=…:download-update=<项>[:<cid>]`（见 `download.rs` 文件头）。

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use bili_api::download::update::BatchOutcome;
use bili_domain::download_update::{
    CountCheck, EntryMenuItem, UpdateKind, UpdateSummary, check_count,
};
use bili_store::download::{self as disk, LocalEntry};

/// 等结果的回调（界面线程上的闭包不能跨线程，按编号存在这里）。
type Done = Box<dyn FnOnce(UpdateKind, BatchOutcome)>;

crate::ui_local::ui_local! {
    static PENDING: RefCell<(u64, HashMap<u64, Done>)> = RefCell::new((0, HashMap::new()));
}

/// 更新菜单一项的文案（基线 `_showUpdateMenu`），顺序见
/// [`UpdateKind::MENU`]。
#[must_use]
pub fn label(kind: UpdateKind) -> &'static str {
    match kind {
        UpdateKind::Danmaku => "更新弹幕",
        UpdateKind::Segments => "更新片段",
        UpdateKind::SeasonInfo => "更新合集信息",
        UpdateKind::Volume => "更新音量均衡",
        UpdateKind::PlayInfo => "更新字幕、分段信息",
    }
}

/// 条目长按菜单一项的文案（基线 `DetailItem` 的 `onLongPress`）。
#[must_use]
pub fn entry_label(item: EntryMenuItem) -> &'static str {
    match item {
        EntryMenuItem::Delete => "删除",
        EntryMenuItem::Danmaku => "更新弹幕",
        EntryMenuItem::ShowSegments => "空降片段",
        EntryMenuItem::PgcSegmentsAndVolume => "更新空降、音量均衡",
        EntryMenuItem::SeasonInfo => "更新合集信息",
        EntryMenuItem::UgcSegments => "更新空降片段",
        EntryMenuItem::UgcVolume => "更新音量均衡",
        EntryMenuItem::PlayInfo => "更新字幕、分段信息",
    }
}

/// 结论提示（基线 `toastUpdateResult`）。
#[must_use]
pub fn summary_text(summary: UpdateSummary) -> &'static str {
    match summary {
        UpdateSummary::Cancelled => "已取消",
        UpdateSummary::Success => "更新成功",
        UpdateSummary::Failed => "更新失败",
    }
}

/// [`run`] 没开始时的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotStarted {
    /// 一条都没有：什么也不做（基线不提示）。
    Empty,
    /// 超过上限：提示这句（基线 `checkUpdateCount`）。
    TooMany(&'static str),
    /// 任务引擎还没建。
    NoEngine,
}

/// 起一次批量更新。返回取消标志（置位后做完当前这一块就停）；做完在界面
/// 线程上调 `done`。合集信息更新成功后离线缓存页要重新扫描分组
/// （[`UpdateKind::regroups`]），由 `done` 决定。
///
/// `count` 是数量检查用的数：基线多选时数的是选中了几项（一项可能是整个
/// 合集），长按菜单数的是条目数，所以由调用方给。
///
/// # Errors
/// 见 [`NotStarted`]。
pub fn run(
    kind: UpdateKind,
    count: usize,
    entries: Vec<LocalEntry>,
    done: impl FnOnce(UpdateKind, BatchOutcome) + 'static,
) -> Result<Arc<AtomicBool>, NotStarted> {
    match check_count(count) {
        CountCheck::Ok => {}
        CountCheck::Empty => return Err(NotStarted::Empty),
        CountCheck::TooMany => return Err(NotStarted::TooMany(too_many_text())),
    }
    let engine = super::engine().ok_or(NotStarted::NoEngine)?;
    let id = PENDING.with(|p| {
        let mut p = p.borrow_mut();
        p.0 += 1;
        let id = p.0;
        p.1.insert(id, Box::new(done));
        id
    });
    let cancel = Arc::new(AtomicBool::new(false));
    engine.update(kind, entries, cancel.clone(), move |outcome| {
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(done) = PENDING.with(|p| p.borrow_mut().1.remove(&id)) {
                done(kind, outcome);
            }
        });
    });
    Ok(cancel)
}

fn too_many_text() -> &'static str {
    // 与 `MAX_UPDATE_COUNT` 同一个数；文案是宿主的事，数在 Rust。
    const _: () = assert!(bili_domain::download_update::MAX_UPDATE_COUNT == 1000);
    "数量超过1000"
}

/// 调试入口：`<项>` 更新全部已完成条目，`<项>:<cid>` 只更新那一条。
pub(super) fn debug_run(arg: &str) {
    let (key, cid) = match arg.split_once(':') {
        Some((k, c)) => (k, c.parse::<i64>().ok()),
        None => (arg, None),
    };
    let Some(kind) = UpdateKind::from_key(key) else {
        eprintln!("[download] 不认识的更新项 {key}（dm / seg / season / volume / playinfo）");
        return;
    };
    let Some(root) = super::root() else {
        eprintln!("[download] 这个平台还没有下载目录");
        return;
    };
    let entries: Vec<LocalEntry> = match disk::scan(&root.path) {
        Ok(scan) => scan
            .completed
            .into_iter()
            .filter(|e| cid.is_none() || bili_api::download::entry_cid(&e.info) == cid)
            .collect(),
        Err(e) => {
            eprintln!("[download] 扫描失败：{e}");
            return;
        }
    };
    eprintln!("[download] {}：{} 条", label(kind), entries.len());
    let result = run(kind, entries.len(), entries, |kind, outcome| {
        eprintln!(
            "[download] {}：{}",
            label(kind),
            summary_text(outcome.summary)
        );
        for e in &outcome.entries {
            eprintln!(
                "[download]   {} 片段 {} 音量 {} 合集 {} 字幕 {} 看点 {}",
                e.entry_dir.display(),
                e.info.segments.is_some(),
                e.info.volume.is_some(),
                e.info
                    .season_info
                    .as_ref()
                    .map_or_else(|| "-".to_owned(), |s| format!("{}#{}", s.title, s.index)),
                e.info
                    .subtitles
                    .as_ref()
                    .map_or(0, |s| s.as_array().map_or(0, Vec::len)),
                e.info.view_points.is_some(),
            );
        }
    });
    match result {
        Ok(_) => {}
        Err(NotStarted::TooMany(text)) => eprintln!("[download] {text}"),
        Err(e) => eprintln!("[download] 没有开始：{e:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_menu_item_has_label() {
        let labels: Vec<_> = UpdateKind::MENU.into_iter().map(label).collect();
        assert_eq!(
            labels,
            [
                "更新弹幕",
                "更新片段",
                "更新合集信息",
                "更新音量均衡",
                "更新字幕、分段信息"
            ]
        );
        assert_eq!(summary_text(UpdateSummary::Cancelled), "已取消");
    }
}
