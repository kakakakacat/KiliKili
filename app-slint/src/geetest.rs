//! #410 极验平台入口。Windows / macOS 用子窗口 WebView，Android 用独立
//! Activity（#448）；其它平台（Linux 尚无 GTK WebView、iOS 尚无正式宿主）
//! 不伪装成已支持。
#[cfg(all(
    any(windows, target_os = "macos", target_os = "android"),
    feature = "webview"
))]
#[path = "geetest_webview.rs"]
mod webview;
#[cfg(all(
    any(windows, target_os = "macos", target_os = "android"),
    feature = "webview"
))]
pub use webview::{cancel, open};
// Android 的网页在另一个 Activity 里，消息与关页经 `android_host` 转回来。
#[cfg(all(target_os = "android", feature = "webview"))]
pub use webview::{MOBILE_UA, dismissed, receive as deliver};

#[cfg(not(all(
    any(windows, target_os = "macos", target_os = "android"),
    feature = "webview"
)))]
pub fn cancel() {}

#[cfg(not(all(
    any(windows, target_os = "macos", target_os = "android"),
    feature = "webview"
)))]
pub fn open(
    _app: &crate::AppWindow,
    _registration: bili_domain::login::CaptchaRegistration,
    _done: impl FnOnce(Option<bili_domain::login::CaptchaSolution>) + 'static,
) -> Result<(), String> {
    Err("当前平台尚未接入人机验证，请使用扫码或 Cookie 登录".into())
}
