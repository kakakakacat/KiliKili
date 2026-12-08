//! 全屏 SuperChat 设置（#619，页号 [`PAGE`]；对应基线 `FullScreenSc`，
//! `v0.1.0:lib/pages/setting/pages/fullscreen_sc.dart`）。从「播放器设置」的「全屏
//! SuperChat 设置」进来。
//!
//! 顶栏开关（`enableFullScreenSC`）、不透明度与缩放（0.1–1，松手时按两位小数存，
//! 基线 `toPrecision(2)` 后在 `onChangeEnd` 里 `put`）、拖预览卡右边缘改宽度
//! （最小 25，松手时存）、「重置」删掉这四项回到默认（开、255、1、1）。预览卡是
//! [`crate::live_room::preview_sc_card`]。
//!
//! 改了之后：下次进直播间时读（[`crate::live_room::FsScPrefs`]，同基线在直播间
//! 控制器创建时读）。
//!
//! 与基线的差异：基线打开本页时在 Android / iOS 上转成横屏、离开时转回，Slint
//! 宿主没有屏幕方向接口，不转。
//!
//! 调试：`KK_NAV=…:settings-fs-sc` 打开本页，`settings-fs-sc-toggle`、
//! `settings-fs-sc-reset`、`settings-fs-sc-set=opacity|scale|width:值`（会真的写
//! 设置，配 `KK_STORE` 用）。

use slint::ComponentHandle;

use super::{window, with_state};
use crate::live_room::FsScPrefs;
use crate::{AppWindow, FsScSetting};

/// 页号（`app.slint` 的 `page`）。
pub const PAGE: i32 = 83;

/// 宽度下限（基线 `math.max(25.0, …)`）。
const MIN_WIDTH: f64 = 25.0;

pub fn install(app: &AppWindow) {
    let ui = app.global::<FsScSetting>();
    ui.on_toggle(toggle);
    ui.on_reset(reset);
    ui.on_opacity_done(|v| save_ratio(FsScPrefs::OPACITY_KEY, f64::from(v)));
    ui.on_scale_done(|v| save_ratio(FsScPrefs::SCALE_KEY, f64::from(v)));
    ui.on_width_done(|v| save_width(f64::from(v)));
}

/// 打开本页（「播放器设置」的「全屏 SuperChat 设置」）。每次进来换一张预览卡
/// （基线 `LiveSuperChatState.random` 在页面创建时取）。
pub fn open() {
    if let Some(app) = window() {
        app.global::<FsScSetting>()
            .set_card(crate::live_room::preview_sc_card());
    }
    show();
    crate::nav::open_page(PAGE);
}

/// 按当前设置重摆本页。
fn show() {
    let Some(s) = with_state(|st| st.store.settings()) else {
        return;
    };
    let Some(app) = window() else { return };
    let p = FsScPrefs::read(&s);
    let ui = app.global::<FsScSetting>();
    ui.set_enabled(p.enabled);
    #[allow(clippy::cast_possible_truncation)] // 界面尺寸与比例
    {
        ui.set_width(p.width as f32);
        ui.set_opacity(p.opacity as f32);
        ui.set_scale(p.scale as f32);
    }
}

fn toggle() {
    with_state(|s| {
        let on = s.store.settings().bool(FsScPrefs::ENABLED_KEY);
        s.store.set_setting(FsScPrefs::ENABLED_KEY, !on);
    });
    show();
}

/// 「重置」：删掉四项（基线 `deleteAll`）。
fn reset() {
    with_state(|s| {
        for key in [
            FsScPrefs::ENABLED_KEY,
            FsScPrefs::WIDTH_KEY,
            FsScPrefs::OPACITY_KEY,
            FsScPrefs::SCALE_KEY,
        ] {
            s.store.remove_setting(key);
        }
    });
    show();
}

/// 不透明度 / 缩放：两位小数（基线 `toPrecision(2)`），夹在 0.1–1。
fn ratio(v: f64) -> f64 {
    ((v * 100.0).round() / 100.0).clamp(0.1, 1.0)
}

fn save_ratio(key: &str, v: f64) {
    if v.is_finite() {
        with_state(|s| s.store.set_setting(key, ratio(v)));
    }
    show();
}

fn save_width(v: f64) {
    if v.is_finite() {
        with_state(|s| s.store.set_setting(FsScPrefs::WIDTH_KEY, v.max(MIN_WIDTH)));
    }
    show();
}

/// 调试（`KK_NAV` 的 `settings-fs-sc…`，`rest` 是去掉 `settings-fs-sc` 之后的）。
pub fn debug_run(rest: &str) -> bool {
    if rest.is_empty() {
        open();
    } else if rest == "-toggle" {
        toggle();
    } else if rest == "-reset" {
        reset();
    } else if let Some((what, v)) = rest
        .strip_prefix("-set=")
        .and_then(|r| r.split_once(':'))
        .and_then(|(w, v)| Some((w, v.parse::<f64>().ok()?)))
    {
        match what {
            "opacity" => save_ratio(FsScPrefs::OPACITY_KEY, v),
            "scale" => save_ratio(FsScPrefs::SCALE_KEY, v),
            "width" => save_width(v),
            _ => return false,
        }
    } else {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ratio_rounds_to_two_places_within_range() {
        assert!((ratio(0.456) - 0.46).abs() < 1e-9);
        assert!((ratio(0.05) - 0.1).abs() < 1e-9);
        assert!((ratio(1.2) - 1.0).abs() < 1e-9);
    }
}
