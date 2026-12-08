//! 倍速设置（#619，页号 [`PAGE`]；对应基线 `PlaySpeedPage`，
//! `v0.1.0:lib/pages/setting/pages/play_speed_set.dart`）。从「播放器设置」第一行进来。
//!
//! - 默认倍速（`playSpeedDefault`）、默认长按倍速（`longPressSpeedDefault`）只能
//!   在档位菜单里设；「设置为默认倍速」同时改记住的倍速
//!   （`rememberedPlaybackSpeed`），同基线。
//! - 动态长按倍速（`enableAutoLongPressSpeed`）开着时不显示「默认长按倍速」，
//!   菜单里「设置为默认长按倍速」不可点。
//! - 档位表（`speedsList`）：「添加」的范围、取整与查重在
//!   `bili_domain::playback_speed::add_to_list`，「删除该项」能不能删在
//!   `can_remove`（1.0、默认倍速与默认长按倍速不能删）；「重置」删掉这一项回到
//!   默认表。
//!
//! 改了之后：播放器的倍速菜单、`,` / `.` 换档与长按倍速立刻重读
//! （[`crate::player::speed_settings_changed`]）。
//!
//! 调试：`KK_NAV=…:settings-speed` 打开本页，`settings-speed-tap=n` 点第 n 个档位、
//! `settings-speed-menu=k` 点菜单第 k 项、`settings-speed-add`（配 `settings-input=`
//! 与 `settings-ok`）、`settings-speed-auto`、`settings-speed-reset`（会真的写设置，
//! 配 `KK_STORE` 用）。

use std::cell::Cell;

use bili_domain::playback_speed::{self, AddSpeedError};
use bili_domain::settings::{Settings, keys};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use super::{Dialog, render, set_input, toast, window, with_state};
use crate::player::{KEY_AUTO_LONG_PRESS, KEY_LONG_PRESS_SPEED, KEY_SPEEDS};
use crate::{AppWindow, SpeedSetting};

/// 页号（`app.slint` 的 `page`）。
pub const PAGE: i32 = 82;

/// 默认倍速（基线 `VideoBoxKey.playSpeedDefault`）。
const KEY_DEFAULT: &str = "playSpeedDefault";

crate::ui_local::ui_local! {
    /// 底部菜单开着时点的是第几个档位。
    static MENU: Cell<Option<usize>> = const { Cell::new(None) };
}

pub fn install(app: &AppWindow) {
    let ui = app.global::<SpeedSetting>();
    ui.on_reset(reset);
    ui.on_toggle_auto(toggle_auto);
    ui.on_add(ask_add);
    ui.on_tap_speed(|i| {
        if let Some(i) = super::index(i) {
            open_menu(i);
        }
    });
    ui.on_menu_pick(|k| {
        if let Some(k) = super::index(k) {
            menu_pick(k);
        }
    });
    ui.on_menu_close(|| {
        close_menu();
    });
}

fn speeds(s: &Settings) -> Vec<f64> {
    s.double_list(KEY_SPEEDS)
        .unwrap_or_else(|| playback_speed::DEFAULT_SPEEDS.to_vec())
}

/// 打开本页（「播放器设置」的「倍速设置」）。
pub fn open() {
    MENU.set(None);
    show();
    crate::nav::open_page(PAGE);
}

/// 按当前设置重摆本页。
fn show() {
    let Some(s) = with_state(|st| st.store.settings()) else {
        return;
    };
    let Some(app) = window() else { return };
    let ui = app.global::<SpeedSetting>();
    ui.set_default_speed(playback_speed::label(s.double(KEY_DEFAULT)).into());
    ui.set_long_press_speed(playback_speed::label(s.double(KEY_LONG_PRESS_SPEED)).into());
    ui.set_auto_long_press(s.bool(KEY_AUTO_LONG_PRESS));
    let labels: Vec<SharedString> = speeds(&s)
        .iter()
        .map(|v| playback_speed::label(*v).into())
        .collect();
    ui.set_speeds(ModelRc::new(VecModel::from(labels)));
    ui.set_menu_open(MENU.get().is_some());
}

/// 写完一项：重摆本页、让播放器重读。
fn changed() {
    show();
    crate::player::speed_settings_changed();
}

fn write(key: &str, value: impl Into<bili_domain::settings::SettingValue>) -> bool {
    with_state(|s| s.store.set_setting(key, value)).unwrap_or(false)
}

/// 「重置」：删掉自定义档位（基线 `video.delete(speedsList)`）。
fn reset() {
    with_state(|s| s.store.remove_setting(KEY_SPEEDS));
    changed();
}

fn toggle_auto() {
    let Some(on) = with_state(|s| s.store.settings().bool(KEY_AUTO_LONG_PRESS)) else {
        return;
    };
    write(KEY_AUTO_LONG_PRESS, !on);
    changed();
}

fn open_menu(i: usize) {
    let n = with_state(|s| speeds(&s.store.settings()).len()).unwrap_or(0);
    if i < n {
        MENU.set(Some(i));
        show();
    }
}

/// 关掉底部菜单（返回键、点遮罩）。返回原来开没开着。
pub fn close_menu() -> bool {
    let open = MENU.take().is_some();
    if open {
        show();
    }
    open
}

/// 菜单第 `k` 项：0 设置为默认倍速、1 设置为默认长按倍速、2 删除该项（基线
/// `menuAction` 的 id 1 / 2 / -1）。点了先关菜单（基线 `Get.back()`）。
fn menu_pick(k: usize) {
    let Some(i) = MENU.take() else { return };
    let Some(s) = with_state(|st| st.store.settings()) else {
        return;
    };
    let mut list = speeds(&s);
    let Some(&speed) = list.get(i) else {
        show();
        return;
    };
    match k {
        0 => {
            write(KEY_DEFAULT, speed);
            write(keys::REMEMBERED_PLAYBACK_SPEED, speed);
        }
        // 动态长按倍速开着时这一项不可点。
        1 if !s.bool(KEY_AUTO_LONG_PRESS) => {
            write(KEY_LONG_PRESS_SPEED, speed);
        }
        2 => {
            if playback_speed::can_remove(
                speed,
                s.double(KEY_DEFAULT),
                s.double(KEY_LONG_PRESS_SPEED),
            ) {
                list.remove(i);
                write(KEY_SPEEDS, list);
            } else {
                toast("不支持删除默认倍速");
            }
        }
        _ => {}
    }
    changed();
}

/// 「添加」：弹输入框（设置页对话框层的单行输入框）。
fn ask_add() {
    set_input("");
    open_add_dialog();
}

fn open_add_dialog() {
    with_state(|s| {
        s.dialog = Dialog::Prompt {
            title: "添加倍速".to_owned(),
            text: String::new(),
            hint: "自定义倍速",
            suffix: "",
            on_ok: add_ok,
            extra: None,
        };
    });
    render();
}

/// 「确定」：不收时提示、框不关（基线 `try … catch` 与两条 `showToast`）。
fn add_ok(text: String) {
    let Some(list) = with_state(|s| speeds(&s.store.settings())) else {
        return;
    };
    match playback_speed::add_to_list(&list, &text) {
        Ok(list) => {
            write(KEY_SPEEDS, list);
            changed();
        }
        Err(e) => {
            toast(match e {
                // 基线提示 `double.parse` 的异常文字（`FormatException: …`）。
                AddSpeedError::NotNumber => "请输入有效的数字",
                AddSpeedError::OutOfRange => "请输入 0.25 到 8 之间的倍速",
                AddSpeedError::Exists => "该倍速已存在",
            });
            open_add_dialog();
        }
    }
}

/// 调试（`KK_NAV` 的 `settings-speed…`，`rest` 是去掉 `settings-speed` 之后的）。
pub fn debug_run(rest: &str) -> bool {
    if rest.is_empty() {
        open();
    } else if let Some(n) = rest.strip_prefix("-tap=").and_then(|n| n.parse().ok()) {
        open_menu(n);
    } else if let Some(k) = rest.strip_prefix("-menu=").and_then(|n| n.parse().ok()) {
        menu_pick(k);
    } else if rest == "-add" {
        ask_add();
    } else if rest == "-auto" {
        toggle_auto();
    } else if rest == "-reset" {
        reset();
    } else {
        return false;
    }
    true
}
