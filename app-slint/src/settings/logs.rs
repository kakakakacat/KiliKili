//! 错误日志页（#628，EPIC #356 模块 10；页号 [`PAGE`]，对应基线 `LogsPage`，
//! `v0.1.0:lib/pages/setting/pages/logs.dart`）。关于页（#627）「错误日志」进来，调用 [`open`]。
//!
//! - 顶上「相关信息」卡片：设备 / 应用 / 编译信息，可展开、可复制；下面是日志条目，
//!   新的在前，可展开看错误详情与堆栈（本应用自己的帧加粗），可复制单条。
//! - 右上角菜单：「引发错误」（只调试构建，同基线 kDebugMode：每 3.5 秒记一条
//!   `Manual`，记满 4 条后刷新列表）、「开启 / 关闭日志」（写设置 `enableLog`，
//!   提示重启生效）、「复制日志」、「错误反馈」（进应用内反馈页，#794）、
//!   「清空日志」（成功才提示「已清空」并清掉列表）。
//! - 读、解析、报告文本、信息卡的分段与「哪一帧算本应用的」都在
//!   `bili_store::error_log`；文件与开关在 [`crate::error_log`]。
//!
//! 调试：`KK_NAV=…:settings-logs` 打开，`settings-logs-toggle=n` 展开 / 收起第 n 条，
//! `settings-logs-info` 展开 / 收起信息卡，`settings-logs-copy=n` 复制第 n 条，
//! `settings-logs-copy-all`、`settings-logs-switch`（切开关，**会真的写设置**）、
//! `settings-logs-clear`（**会真的清空**，配 `KK_STORE` 用）。

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use bili_store::error_log::{self as rules, InfoGroup, Report};
use slint::{ComponentHandle, ModelRc, VecModel};

use super::{toast, window, with_state};
use crate::slots::SlotList;
use crate::{AppWindow, ErrorLogEntry, ErrorLogKv, ErrorLogLine, ErrorLogSection, ErrorLogUi};

/// 页号（`app.slint` 的 `page`）。
pub const PAGE: i32 = 85;

/// 「引发错误」的间隔与条数（基线 `Timer.periodic(3500ms)`，`tick > 3` 时停）。
const RAISE_INTERVAL: Duration = Duration::from_millis(3500);
const RAISE_TIMES: u32 = 4;

/// 一张收起的卡大约多高；量到几张后改用平均值（#938）。
const ENTRY_ESTIMATE: f32 = 90.0;
/// 卡与卡的间距（`error_log_page.slint` 那一列的 spacing）。
const ENTRY_SPACING: f32 = 12.0;
/// 可见区上下各多摆多远。
const ENTRY_OVERSCAN: f32 = 400.0;

#[derive(Default)]
struct State {
    reports: Vec<Report>,
    expanded: Vec<bool>,
    info_expanded: bool,
    /// 日志条目，界面只实例化可见区附近的几张（#938）。`install` 里建。
    entries: Option<Rc<SlotList<ErrorLogEntry>>>,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

pub fn install(app: &AppWindow) {
    let ui = app.global::<ErrorLogUi>();
    ui.set_debug(cfg!(debug_assertions));
    ui.on_toggle_info(toggle_info);
    ui.on_copy_info(copy_info);
    ui.on_toggle(|i| {
        if let Ok(i) = usize::try_from(i) {
            toggle(i);
        }
    });
    ui.on_copy(|i| {
        if let Ok(i) = usize::try_from(i) {
            copy(i);
        }
    });
    ui.on_raise_error(raise_error);
    ui.on_toggle_log(toggle_log);
    ui.on_copy_all(copy_all);
    ui.on_feedback(feedback);
    ui.on_clear(clear);

    let weak = app.as_weak();
    let entries = Rc::new(SlotList::new(
        virtual_list::Config {
            spacing: ENTRY_SPACING,
            ..virtual_list::Config::measured(ENTRY_ESTIMATE, ENTRY_OVERSCAN)
        },
        1,
        |_| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<ErrorLogUi>().set_slot_extent(extent);
            }
        },
    ));
    ui.set_entries(entries.source());
    ui.set_slots(entries.rows(0));
    ui.set_spots(entries.spots(0));
    // 这两个不经 STATE：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    let list = entries.clone();
    ui.on_arrange(move |view, fresh| list.arrange(&view, fresh));
    let list = entries.clone();
    ui.on_sized(move |sized, fresh| list.sized(&sized, fresh));
    STATE.with_borrow_mut(|s| s.entries = Some(entries));
}

fn entries() -> Option<Rc<SlotList<ErrorLogEntry>>> {
    STATE.with_borrow(|s| s.entries.clone())
}

/// 打开日志页（基线进页时读一次设备信息与日志）。
pub fn open() {
    reload();
    STATE.with_borrow_mut(|s| s.info_expanded = false);
    publish_info();
    if let Some(app) = window() {
        app.global::<ErrorLogUi>().set_enable_log(enable_log());
    }
    crate::nav::open_page(PAGE);
}

fn enable_log() -> bool {
    with_state(|s| s.store.settings().bool(rules::ENABLE_KEY)).unwrap_or(true)
}

/// 重读文件，全部收起（基线 `getLog` 整个换掉列表）。
fn reload() {
    let reports = crate::error_log::read();
    STATE.with_borrow_mut(|s| {
        s.expanded = vec![false; reports.len()];
        s.reports = reports;
    });
    publish_entries();
}

fn publish_entries() {
    let entries: Vec<ErrorLogEntry> = STATE.with_borrow(|s| {
        s.reports
            .iter()
            .zip(&s.expanded)
            .map(|(r, &expanded)| entry(r, expanded))
            .collect()
    });
    if let Some(list) = self::entries() {
        list.set_vec(entries);
    }
}

fn entry(r: &Report, expanded: bool) -> ErrorLogEntry {
    // 收起时不摆栈，展开才把各行交给界面（栈可能很长）。
    let stack: Vec<ErrorLogLine> = if expanded {
        r.stack_rows()
            .unwrap_or_default()
            .into_iter()
            .map(|(text, own)| ErrorLogLine {
                text: text.into(),
                own,
            })
            .collect()
    } else {
        Vec::new()
    };
    ErrorLogEntry {
        error: r.error.as_str().into(),
        time: r.date_time.to_short().into(),
        expanded,
        stack: ModelRc::new(VecModel::from(stack)),
    }
}

fn publish_info() {
    let expanded = STATE.with_borrow(|s| s.info_expanded);
    let sections: Vec<ErrorLogSection> = crate::error_log::app_info()
        .sections()
        .into_iter()
        .map(|(group, rows)| ErrorLogSection {
            title: group_title(group).into(),
            rows: ModelRc::new(VecModel::from(
                rows.into_iter()
                    .map(|(key, value)| ErrorLogKv {
                        key: key.into(),
                        value: value.into(),
                    })
                    .collect::<Vec<_>>(),
            )),
        })
        .collect();
    if let Some(app) = window() {
        let ui = app.global::<ErrorLogUi>();
        ui.set_sections(ModelRc::new(VecModel::from(sections)));
        ui.set_info_expanded(expanded);
    }
}

const fn group_title(group: InfoGroup) -> &'static str {
    match group {
        InfoGroup::Device => "设备信息",
        InfoGroup::Application => "应用信息",
        InfoGroup::Custom => "编译信息",
    }
}

fn toggle_info() {
    STATE.with_borrow_mut(|s| s.info_expanded = !s.info_expanded);
    publish_info();
}

fn toggle(i: usize) {
    let changed = STATE.with_borrow_mut(|s| {
        let e = s.expanded.get_mut(i)?;
        *e = !*e;
        Some(entry(s.reports.get(i)?, *e))
    });
    let Some(changed) = changed else {
        return;
    };
    if let Some(list) = entries() {
        list.set_row_data(i, changed);
    }
}

fn copy_text(text: &str, done: &str) {
    if let Some(app) = window() {
        crate::share::copy_text(&app, text, done);
    }
}

fn copy_info() {
    copy_text(
        &crate::error_log::app_info().copy_text(),
        "已将相关信息复制至剪贴板",
    );
}

fn copy(i: usize) {
    let Some((text, time)) = STATE.with_borrow(|s| {
        s.reports
            .get(i)
            .map(|r| (r.copy_text(), r.date_time.to_short()))
    }) else {
        return;
    };
    copy_text(&text, &format!("已将 {time} 复制至剪贴板"));
}

fn copy_all() {
    let text = STATE.with_borrow(|s| rules::copy_all_text(&s.reports));
    copy_text(&text, "复制成功");
}

/// 「开启 / 关闭日志」：只写设置，重启才生效（hook 只在启动时装）。
fn toggle_log() {
    let next = !enable_log();
    if !with_state(|s| s.store.set_setting(rules::ENABLE_KEY, next)).unwrap_or(false) {
        return;
    }
    if let Some(app) = window() {
        app.global::<ErrorLogUi>().set_enable_log(next);
    }
    toast(if next {
        "已开启，重启生效"
    } else {
        "已关闭，重启生效"
    });
}

/// 「错误反馈」：进应用内反馈页（#794；原先浏览器打开仓库的 issues 页）。
fn feedback() {
    super::feedback::open();
}

fn clear() {
    // 基线清空失败时什么也不提示。
    if !crate::error_log::clear() {
        return;
    }
    toast("已清空");
    STATE.with_borrow_mut(|s| {
        s.reports.clear();
        s.expanded.clear();
    });
    publish_entries();
}

/// 「引发错误」（只调试构建）：每 3.5 秒记一条 `Manual`，记满 4 条后还在日志页
/// 就刷新列表（基线 `if (mounted) getLog()`）。连点几次就并行几串，同基线。
fn raise_error() {
    raise_tick(1);
}

fn raise_tick(n: u32) {
    slint::Timer::single_shot(RAISE_INTERVAL, move || {
        let stack = std::backtrace::Backtrace::force_capture().to_string();
        crate::error_log::report("Manual", Some(&stack));
        if n < RAISE_TIMES {
            raise_tick(n + 1);
        } else if window().is_some_and(|app| app.get_page() == PAGE) {
            reload();
        }
    });
}

/// 调试（`KK_NAV` 的 `settings-logs…`），见模块文档。
pub fn debug_run(rest: &str) -> bool {
    let arg = |p: &str| rest.strip_prefix(p);
    if rest.is_empty() {
        open();
    } else if rest == "-info" {
        toggle_info();
    } else if let Some(n) = arg("-toggle=").and_then(|n| n.parse().ok()) {
        toggle(n);
    } else if rest == "-copy-all" {
        copy_all();
    } else if let Some(n) = arg("-copy=").and_then(|n| n.parse().ok()) {
        copy(n);
    } else if rest == "-switch" {
        toggle_log();
    } else if rest == "-clear" {
        clear();
    } else {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_titles_follow_baseline() {
        assert_eq!(group_title(InfoGroup::Device), "设备信息");
        assert_eq!(group_title(InfoGroup::Application), "应用信息");
        assert_eq!(group_title(InfoGroup::Custom), "编译信息");
    }
}
