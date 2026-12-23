//! 移动端的系统界面胶水（#448、#449）：屏幕方向、播放器全屏时的系统栏、播放时
//! 常亮、画中画来源、启动时带进来的链接。
//!
//! 「什么情况锁什么方向」是规则，在 `bili_core::screen_orientation`；这里只把
//! 结果交给系统。桌面上全是空操作（桌面的全屏是窗口全屏，在 `player` 里），
//! 只有 Linux 会在播放器全屏时向 Cheip OS 请求方向（`cheipos_host`）。
//!
//! iOS 刻意没接的两项：画中画来源（iOS 的小窗由 `ios_host` 按在播状态自己装，
//! 不经这里）；启动链接（`bilibili://` 要 `application:openURL:`，winit 的
//! App 代理不转发，补它要换掉代理，随深链一起做）。

use bili_core::screen_orientation::{self, FullScreenMode, Orientation};

/// 启动收尾时调一次（事件循环跑起来之前）：按「横屏适配」设好允许的方向，
/// 再打开启动时带进来的链接（基线 `main.dart` 与 `PiliScheme.init`）。
pub fn started() {
    apply_idle_orientation();
    #[cfg(target_os = "android")]
    if let Some(url) = crate::android_host::take_launch_url() {
        // 页面都装好了再开：推到事件循环的第一轮。
        slint::Timer::single_shot(std::time::Duration::ZERO, move || {
            crate::link::push_from_url(&url);
        });
    }
}

/// 状态栏图标深浅（#757 第 34 项）：跟着 `AppWindow.status-bar-light-icons`
/// 走——详情页沉浸时看状态栏那一条的底色，其余跟主题。`changed` 只在变化
/// 时回调，启动时先按当前值设一次。
///
/// iOS 暂没接：这一项只在 Android 上报过，iOS 状态栏样式另行验证后再补。
pub fn install_status_bar(app: &crate::AppWindow) {
    set_status_bar_light_icons(app.get_status_bar_light_icons());
    app.on_status_bar_icons(set_status_bar_light_icons);
}

fn set_status_bar_light_icons(light: bool) {
    #[cfg(target_os = "android")]
    crate::android_host::set_status_bar_light_icons(light);
    #[cfg(not(target_os = "android"))]
    let _ = light;
}

/// 不在全屏时允许的方向（基线 `resetScreenRotation`）。设置页切「横屏适配」时也调。
pub fn apply_idle_orientation() {
    let settings = crate::store::current_settings();
    apply(screen_orientation::idle(settings.bool("horizontalScreen")));
}

/// 播放器进出全屏（基线 `triggerFullScreen` 的移动端分支）：进时藏系统栏、
/// 按「默认全屏方向」锁方向；出时反过来。
///
/// `vertical_video` 是视频高大于宽；`screen_ratio` 是屏幕长边比短边。
pub fn player_fullscreen(on: bool, vertical_video: bool, screen_ratio: f64) {
    if !cfg!(any(
        target_os = "android",
        target_os = "ios",
        target_os = "linux"
    )) {
        return;
    }
    let settings = crate::store::current_settings();
    let mode = FullScreenMode::from_index(settings.int("fullScreenMode"));
    // Linux 只在全屏期间占着方向，退出就撤销：平时锁不锁、怎么转归系统管，
    // 不照移动端那样在全屏外也锁竖屏（平板本来就常横着用）。
    #[cfg(target_os = "linux")]
    if on {
        crate::cheipos_host::set_orientation(screen_orientation::enter_fullscreen(
            mode,
            vertical_video,
            screen_ratio,
        ));
    } else {
        crate::cheipos_host::release();
    }
    set_system_bars_hidden(on);
    apply(if on {
        screen_orientation::enter_fullscreen(mode, vertical_video, screen_ratio)
    } else {
        screen_orientation::exit_fullscreen(mode, settings.bool("horizontalScreen"))
    });
}

/// 播放状态变了：在播时屏幕常亮；开了「后台画中画」时把在播视频的尺寸交给
/// 系统，退到后台时进画中画（#928：只有正在播放才进，暂停、播完、没视频都不进）。
pub fn playing_changed(playing: bool, video_size: Option<(u32, u32)>) {
    LAST_PLAYING.with(|l| l.set((playing, video_size)));
    #[cfg(target_os = "android")]
    crate::android_host::set_keep_screen_on(playing);
    #[cfg(target_os = "ios")]
    crate::ios_host::set_keep_screen_on(playing);
    refresh_pip();
}

thread_local! {
    /// 最近一次报来的播放状态：切「后台画中画」设置时要按它立即重算。
    static LAST_PLAYING: std::cell::Cell<(bool, Option<(u32, u32)>)> =
        const { std::cell::Cell::new((false, None)) };
}

/// 退到后台时能不能自动进画中画：正在播放、开了「后台画中画」、有视频画面。
/// 返回在播视频的尺寸，`None` 表示不该进。
fn auto_pip_source(
    playing: bool,
    video_size: Option<(u32, u32)>,
    auto_pip: bool,
) -> Option<(u32, u32)> {
    video_size.filter(|&(w, h)| playing && auto_pip && w > 0 && h > 0)
}

/// 按最近的播放状态和当前设置，告诉系统现在能不能自动进画中画。播放状态变了、
/// 设置页切「后台画中画」时都调。
pub fn refresh_pip() {
    let (playing, video_size) = LAST_PLAYING.with(std::cell::Cell::get);
    let auto_pip = crate::store::current_settings().bool("autoPiP");
    let source = auto_pip_source(playing, video_size, auto_pip);
    #[cfg(target_os = "android")]
    crate::android_host::set_pip_source(source);
    #[cfg(target_os = "ios")]
    crate::ios_host::pip_set_auto(source.is_some());
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let _ = source;
}

fn apply(o: Orientation) {
    #[cfg(target_os = "android")]
    {
        use crate::android_host::{self, Orientation as A};
        match o {
            Orientation::Unchanged => {}
            Orientation::Portrait => android_host::set_orientation(A::Portrait),
            Orientation::Landscape => android_host::set_orientation(A::SensorLandscape),
            Orientation::Any => android_host::set_orientation(A::FullUser),
        }
    }
    #[cfg(target_os = "ios")]
    {
        use crate::ios_host::{self, Orientation as I};
        match o {
            Orientation::Unchanged => {}
            Orientation::Portrait => ios_host::set_orientation(I::Portrait),
            Orientation::Landscape => ios_host::set_orientation(I::Landscape),
            Orientation::Any => ios_host::set_orientation(I::Any),
        }
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let _ = o;
}

fn set_system_bars_hidden(hidden: bool) {
    #[cfg(target_os = "android")]
    crate::android_host::set_system_bars_hidden(hidden);
    #[cfg(target_os = "ios")]
    crate::ios_host::set_system_bars_hidden(hidden);
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let _ = hidden;
}

#[cfg(test)]
mod pip_tests {
    use super::auto_pip_source;

    #[test]
    fn only_while_playing_with_setting_on() {
        let size = Some((1920, 1080));
        assert_eq!(auto_pip_source(true, size, true), size);
        // 暂停、播完（都报 playing = false）、没开设置、没有画面都不进。
        assert_eq!(auto_pip_source(false, size, true), None);
        assert_eq!(auto_pip_source(true, size, false), None);
        assert_eq!(auto_pip_source(true, None, true), None);
        assert_eq!(auto_pip_source(true, Some((0, 0)), true), None);
    }
}
