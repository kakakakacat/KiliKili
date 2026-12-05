//! 「屏幕帧率设置」页（#623，页号 [`PAGE`]；对应 Flutter `SetDisplayMode`，
//! `lib/pages/setting/pages/display_mode.dart`）。外观设置里只在 Android 显示。
//!
//! 列出系统支持的显示模式（第一项「自动」，系统当前用的标「  [系统]」），点了
//! 存 `displayMode`（基线 `DisplayMode.toString()`）。模式的名字、存的值与
//! 「存过的是哪个」在 `bili_domain::appearance::display`。
//!
//! 取模式列表与设置首选模式要调 Android 的 `Display.getSupportedModes` /
//! `preferredDisplayModeId`，这层胶水随 Android 工程（#448）接；在那之前
//! [`supported`] 返回空列表（基线取不到时也是空列表），页面只有提示语。
//!
//! 调试：`KK_NAV=…:settings-display` 打开，`settings-display-pick=n`。

use std::cell::RefCell;

use bili_domain::appearance::display::{self, DisplayMode};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use super::{window, with_state};
use crate::{AppWindow, DisplayModeSetting};

/// 页号（`app.slint` 的 `page`）。
pub const PAGE: i32 = 95;

crate::ui_local::ui_local! {
    static MODES: RefCell<Vec<DisplayMode>> = const { RefCell::new(Vec::new()) };
}

pub fn install(app: &AppWindow) {
    app.global::<DisplayModeSetting>().on_pick(|i| {
        if let Ok(i) = usize::try_from(i) {
            pick(i);
        }
    });
}

/// 系统支持的模式与当前用的（基线 `FlutterDisplayMode.supported` / `active`）。
/// Android 胶水随 #448，现在各平台都返回空。
fn supported() -> (Vec<DisplayMode>, Option<DisplayMode>) {
    (Vec::new(), None)
}

/// 外观设置「屏幕帧率」。
pub fn open() {
    publish();
    crate::nav::open_page(PAGE);
}

fn publish() {
    let (modes, active) = supported();
    let stored = with_state(|s| s.store.settings().opt_string("displayMode")).flatten();
    let preferred = display::preferred(stored.as_deref(), &modes);
    let labels: Vec<SharedString> = modes
        .iter()
        .map(|m| m.label(active.as_ref()).into())
        .collect();
    let selected = modes
        .iter()
        .position(|m| m.same(&preferred))
        .and_then(|i| i32::try_from(i).ok())
        .unwrap_or(-1);
    MODES.set(modes);
    if let Some(app) = window() {
        let ui = app.global::<DisplayModeSetting>();
        ui.set_modes(ModelRc::new(VecModel::from(labels)));
        ui.set_selected(selected);
    }
}

fn pick(i: usize) {
    let Some(mode) = MODES.with_borrow(|m| m.get(i).copied()) else {
        return;
    };
    // 基线设好首选模式后再读回系统的首选模式存下；这里没有胶水，直接存选的。
    with_state(|s| s.store.set_setting("displayMode", mode.key()));
    publish();
}

/// 调试（`KK_NAV` 的 `settings-display…`），见模块文档。
pub fn debug_run(rest: &str) -> bool {
    if rest.is_empty() {
        open();
    } else if let Some(n) = rest.strip_prefix("-pick=").and_then(|n| n.parse().ok()) {
        pick(n);
    } else {
        return false;
    }
    true
}
