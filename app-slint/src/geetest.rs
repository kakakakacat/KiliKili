//! #410 极验平台入口；移动版正式宿主接入前不伪装成已支持。
#[cfg(all(any(windows, target_os = "macos"), feature = "webview"))]
#[path = "geetest_desktop.rs"]
mod desktop;
#[cfg(all(any(windows, target_os = "macos"), feature = "webview"))]
pub use desktop::{cancel, open};

#[cfg(not(all(any(windows, target_os = "macos"), feature = "webview")))]
pub fn cancel() {}

#[cfg(not(all(any(windows, target_os = "macos"), feature = "webview")))]
pub fn open(
    _app: &crate::AppWindow,
    _registration: bili_domain::login::CaptchaRegistration,
    _done: impl FnOnce(Option<bili_domain::login::CaptchaSolution>) + 'static,
) -> Result<(), String> {
    Err("当前平台尚未接入人机验证，请使用扫码或 Cookie 登录".into())
}
