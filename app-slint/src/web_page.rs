//! 内置网页页（#661，EPIC #357 模块 11），对应基线 `v0.1.0:lib/pages/webview/view.dart`。
//!
//! 平台方案（仓库所有者授权自选，PR 与 issue 里留了复核说明）：
//!
//! - **Windows / macOS**：复用 #410 的 Wry（`webview` feature，系统 WebView2 /
//!   WKWebView），作为子窗口叠在页面正文上，见 `web_page_wry.rs`；
//! - **Linux / Android / iOS**：先交给系统浏览器。Linux 的 Wry 要 WebKitGTK 且
//!   只能挂在 GTK 窗口上（Slint 用的是 winit）；Android 的 Wry 目前只用于极验的
//!   独立 Activity（#448），没有导航拦截与 Cookie 接口；iOS 还没有正式宿主。
//!
//! 判定（地址规整、UA、Cookie 注入、导航拦截、页面脚本、下载文件名）都在
//! `bili_domain::web_page`，这里只管 WebView 的生命周期与摆放。
//!
//! 调试：`KK_WEB=<url>` 启动后直接打开一页网页。

use bili_domain::web_page::UaType;

/// 页号（`app.slint` 的 `page`）。
pub const PAGE: i32 = 130;

/// 打开网页时带的参数（基线路由参数与 `arguments`）。
#[derive(Debug, Clone, Copy, Default)]
// 退回系统浏览器的平台用不到 `in_app` / `oid`。
#[cfg_attr(
    not(all(any(windows, target_os = "macos"), feature = "webview")),
    allow(dead_code)
)]
pub struct Opts {
    /// 基线 `uaType`。
    pub ua: UaType,
    /// 基线 `inApp`：网页里点的链接不走链接路由。
    pub in_app: bool,
    /// 基线 `oid`（笔记页点视频信息条时，地址里没有 `oid` 就用它）。
    pub oid: Option<i64>,
}

#[cfg(all(any(windows, target_os = "macos"), feature = "webview"))]
#[path = "web_page_wry.rs"]
mod imp;

/// 不支持内置 WebView 的平台：一律交给系统浏览器，页面本身不会露出来。
#[cfg(not(all(any(windows, target_os = "macos"), feature = "webview")))]
mod imp {
    use super::Opts;

    pub fn install(_app: &crate::AppWindow, _session: std::sync::Arc<crate::session::Session>) {}

    pub fn open(url: &str, _opts: Opts) {
        crate::link::launch(&bili_domain::web_page::normalize_url(url));
    }

    pub fn page_shown(_page: i32) {}

    pub fn popped() {}

    pub fn restore(_id: u64) {}

    pub fn close_all() {}

    pub fn close_top() -> bool {
        false
    }
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &crate::AppWindow, session: std::sync::Arc<crate::session::Session>) {
    imp::install(app, session);
}

/// 打开一页网页（基线 `Get.toNamed('/webview', parameters: {'url': …})`）。
pub fn open(url: &str, opts: Opts) {
    let url = url.trim();
    if url.is_empty() {
        return;
    }
    imp::open(url, opts);
}

/// 页面切换后调（[`crate::nav`]）：只有网页页在最上面时才显示 WebView。
pub fn page_shown(page: i32) {
    imp::page_shown(page);
}

/// 从网页页返回：销毁最上面那页的 WebView。
pub fn popped() {
    imp::popped();
}

/// 返回到某一页网页（返回栈里记的实例号）。
pub fn restore(id: u64) {
    imp::restore(id);
}

/// 返回栈清空（回首页、切底栏）：销毁所有 WebView。
pub fn close_all() {
    imp::close_all();
}

/// 菜单或确认框开着就先关它，返回 `true`。
pub fn close_top() -> bool {
    imp::close_top()
}
