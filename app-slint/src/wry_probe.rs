//! #410：Wry 与 Slint 共用窗口事件循环的最小验证，不接真实极验或账号。

use std::cell::RefCell;

use slint::ComponentHandle;
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::{Rect, WebView, WebViewBuilder};

use crate::AppWindow;

crate::ui_local::ui_local! {
    // WebView 只能在创建它的 UI 线程持有和释放。
    static WEBVIEW: RefCell<Option<WebView>> = const { RefCell::new(None) };
}

pub fn open(app: &AppWindow) {
    let handle = app.window().window_handle();
    let html = r#"<!doctype html><meta charset="utf-8"><title>Wry 探针</title>
<body style="font:20px sans-serif;padding:24px;background:#fff">
<h2>Wry 已加载</h2>
<p>本页在 KiliKili 窗口内，由系统 WebView 渲染。</p>
<button onclick="window.ipc.postMessage('manual-ok')">向 Rust 发送消息</button>
<script>setTimeout(() => window.ipc.postMessage('auto-ok'), 500);</script>
</body>"#;
    let result = WebViewBuilder::new()
        .with_html(html)
        .with_bounds(Rect {
            position: LogicalPosition::new(40.0, 100.0).into(),
            size: LogicalSize::new(520.0, 360.0).into(),
        })
        .with_ipc_handler(|request| {
            let message = request.body().clone();
            let _ = slint::invoke_from_event_loop(move || {
                eprintln!("[wry-probe] IPC: {message}");
            });
        })
        .build_as_child(&handle);
    match result {
        Ok(view) => {
            WEBVIEW.set(Some(view));
            eprintln!("[wry-probe] 系统 WebView 子窗口已创建");
        }
        Err(error) => eprintln!("[wry-probe] 创建 WebView 失败：{error}"),
    }
}
