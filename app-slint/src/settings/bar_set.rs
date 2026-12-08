//! 「首页标签页」「Navbar编辑」页（#622，页号 [`PAGE`]；对应基线 `BarSetPage`，
//! `v0.1.0:lib/pages/setting/pages/bar_set.dart`）。从外观设置的两行进来，两项共用一页。
//!
//! 每行一个勾选框，拖左边的把手排序；顶栏「重置」删掉这一项并返回，「保存」存
//! 勾了的、按当前顺序（都提示下次启动时生效）。初始列表与存的值由
//! `bili_domain::settings::control::{bar_rows, bar_saved}` 算。
//!
//! 与基线的差异：基线是 `ReorderableListView`（手机长按整行、桌面拖右边的
//! 把手），这里统一拖左边的把手；Slint 的首页标签与导航还是固定的，存下的
//! 顺序现在没有地方读（见 [`super::style`]）。
//!
//! 调试：`KK_NAV=…:settings-bar=home|nav` 打开，`settings-bar-toggle=n`、
//! `settings-bar-move=from:to`、`settings-bar-save`、`settings-bar-reset`（会写
//! 设置，配 `KK_STORE` 用）。

use std::cell::RefCell;

use bili_domain::settings::SettingValue;
use bili_domain::settings::control::{bar_rows, bar_saved};
use slint::{ComponentHandle, ModelRc, VecModel};

use super::style::{HOME_TABS, NAV_BARS};
use super::{toast, window, with_state};
use crate::{AppWindow, BarRow, BarSetting};

/// 页号（`app.slint` 的 `page`）。
pub const PAGE: i32 = 88;

struct Bar {
    key: &'static str,
    labels: &'static [&'static str],
    rows: Vec<(usize, bool)>,
}

crate::ui_local::ui_local! {
    static BAR: RefCell<Option<Bar>> = const { RefCell::new(None) };
}

pub fn install(app: &AppWindow) {
    let ui = app.global::<BarSetting>();
    ui.on_toggle(|i| {
        if let Ok(i) = usize::try_from(i) {
            toggle(i);
        }
    });
    ui.on_moved(|from, to| {
        if let (Ok(from), Ok(to)) = (usize::try_from(from), usize::try_from(to)) {
            move_row(from, to);
        }
    });
    ui.on_save(save);
    ui.on_reset(reset);
}

/// 「首页标签页」（基线 `tabBarSort` + `HomeTabType`）。
pub fn open_home_tabs() {
    open("tabBarSort", &HOME_TABS, "首页标签页");
}

/// 「Navbar编辑」（基线 `navBarSort` + `NavigationBarType`）。
pub fn open_nav_bar() {
    open("navBarSort", &NAV_BARS, "Navbar");
}

fn open(key: &'static str, labels: &'static [&'static str], title: &str) {
    let Some(settings) = with_state(|s| s.store.settings()) else {
        return;
    };
    let stored = settings.int_list(key);
    let rows = bar_rows(stored.as_deref(), labels.len());
    BAR.set(Some(Bar { key, labels, rows }));
    if let Some(app) = window() {
        app.global::<BarSetting>()
            .set_title(format!("{title}编辑").into());
    }
    publish();
    crate::nav::open_page(PAGE);
}

fn publish() {
    let rows: Vec<BarRow> = BAR.with_borrow(|b| {
        b.as_ref().map_or_else(Vec::new, |b| {
            b.rows
                .iter()
                .map(|(i, on)| BarRow {
                    label: b.labels.get(*i).copied().unwrap_or_default().into(),
                    on: *on,
                })
                .collect()
        })
    });
    if let Some(app) = window() {
        app.global::<BarSetting>()
            .set_rows(ModelRc::new(VecModel::from(rows)));
    }
}

fn toggle(i: usize) {
    BAR.with_borrow_mut(|b| {
        if let Some(r) = b.as_mut().and_then(|b| b.rows.get_mut(i)) {
            r.1 = !r.1;
        }
    });
    publish();
}

/// 拖动中把第 `from` 行挪到 `to`（基线 `list.insert(newIndex, list.removeAt(oldIndex))`）。
fn move_row(from: usize, to: usize) {
    BAR.with_borrow_mut(|b| {
        if let Some(b) = b.as_mut()
            && from < b.rows.len()
            && to < b.rows.len()
            && from != to
        {
            let r = b.rows.remove(from);
            b.rows.insert(to, r);
        }
    });
    publish();
}

fn save() {
    let Some((key, value)) = BAR.with_borrow(|b| {
        b.as_ref()
            .map(|b| (b.key, SettingValue::IntList(bar_saved(&b.rows))))
    }) else {
        return;
    };
    if with_state(|s| s.store.set_setting(key, value)) == Some(true) {
        toast("保存成功，下次启动时生效");
    }
}

/// 「重置」：先返回再删（基线 `Get.back()` 后 `delete`）。
fn reset() {
    let Some(key) = BAR.with_borrow(|b| b.as_ref().map(|b| b.key)) else {
        return;
    };
    crate::nav::back();
    with_state(|s| s.store.remove_setting(key));
    toast("重置成功，下次启动时生效");
}

/// 调试（`KK_NAV` 的 `settings-bar…`），见模块文档。
pub fn debug_run(rest: &str) -> bool {
    match rest {
        "=home" => open_home_tabs(),
        "=nav" => open_nav_bar(),
        "-save" => save(),
        "-reset" => reset(),
        _ => {
            if let Some(n) = rest.strip_prefix("-toggle=").and_then(|n| n.parse().ok()) {
                toggle(n);
            } else if let Some((a, b)) = rest.strip_prefix("-move=").and_then(|v| v.split_once(':'))
                && let (Ok(a), Ok(b)) = (a.parse(), b.parse())
            {
                move_row(a, b);
            } else {
                return false;
            }
        }
    }
    true
}
