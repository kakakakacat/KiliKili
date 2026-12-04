//! #410：只验证 Slint 与系统 WebView 共存、脚本和 IPC，不提交账号请求。

use slint::ComponentHandle;
use std::{cell::RefCell, time::Duration};
use wry::{WebView, WebViewBuilder};

#[cfg(target_os = "android")]
mod android;
#[path = "../../../app-slint/src/geetest_page.rs"]
mod geetest_page;

slint::slint! {
    #[edition = "1.19"]
    export component ProbeWindow inherits Window {
        title: "KiliKili WebView probe #410";
        preferred-width: 390px;
        preferred-height: 700px;
        background: #f4e8ef;
        callback open-webview();
        callback open-geetest();
        VerticalLayout {
            padding: 24px;
            Text { text: "Slint + Wry #410"; font-size: 24px; }
            Text { text: "系统 WebView / JavaScript / IPC"; }
            Rectangle { vertical-stretch: 1; }
            Rectangle {
                height: 56px; background: #e48ab2;
                Text { text: "真实极验（不登录）"; horizontal-alignment: center; vertical-alignment: center; }
                TouchArea { clicked => { root.open-geetest(); } }
            }
            Rectangle {
                height: 64px; background: #e48ab2;
                Text { text: "打开 / 重开 WebView"; horizontal-alignment: center; vertical-alignment: center; }
                TouchArea { clicked => { root.open-webview(); } }
            }
        }
    }
}

thread_local! {
    static VIEW: RefCell<Option<WebView>> = const { RefCell::new(None) };
}

const HTML: &str = include_str!("probe.html");

fn report(message: &str) {
    #[cfg(target_os = "android")]
    log::info!("[wry-probe] {message}");
    #[cfg(not(target_os = "android"))]
    eprintln!("[wry-probe] {message}");
}

fn receive(message: String) {
    let parsed = serde_json::from_str::<serde_json::Value>(&message).ok();
    let kind = parsed
        .as_ref()
        .and_then(|value| value["kind"].as_str())
        .unwrap_or(&message);
    // 极验成功消息含凭据，日志只记录结论。
    report(&format!("IPC: {kind}"));
    if kind == "success" {
        let complete = parsed.as_ref().is_some_and(|value| {
            ["geetest_validate", "geetest_seccode", "geetest_challenge"]
                .iter()
                .all(|key| value["data"][key].as_str().is_some_and(|s| !s.is_empty()))
        });
        report(if complete {
            "完整极验结果已收到（未提交登录）"
        } else {
            "极验结果不完整"
        });
    }
    if kind == "close" {
        #[cfg(target_os = "android")]
        android::close();
        #[cfg(not(target_os = "android"))]
        if let Some(view) = VIEW.take() {
            drop(view);
        }
    }
}

fn builder(html: &str) -> WebViewBuilder<'static> {
    WebViewBuilder::new()
        .with_html(html)
        .with_ipc_handler(|request| {
            let message = request.body().clone();
            #[cfg(target_os = "android")]
            receive(message);
            #[cfg(not(target_os = "android"))]
            let _ = slint::invoke_from_event_loop(move || receive(message));
        })
}

#[cfg(target_os = "android")]
fn open(_app: &ProbeWindow, html: &str) {
    android::launch(html);
}

#[cfg(not(target_os = "android"))]
fn open(app: &ProbeWindow, html: &str) {
    VIEW.take();
    let builder = builder(html);
    #[cfg(not(target_os = "android"))]
    let result = {
        let scale = f64::from(app.window().scale_factor());
        let size = app.window().size();
        let builder = builder.with_bounds(wry::Rect {
            position: wry::dpi::LogicalPosition::new(16.0, 120.0).into(),
            size: wry::dpi::LogicalSize::new(
                (f64::from(size.width) / scale - 32.0).max(100.0),
                (f64::from(size.height) / scale - 240.0).max(200.0),
            )
            .into(),
        });
        // 两个平台都使用子视图；iOS 的 build 会铺满 UIView，挡住宿主按钮。
        builder.build_as_child(&app.window().window_handle())
    };
    #[cfg(target_os = "android")]
    let _ = app;
    match result {
        Ok(view) => {
            VIEW.set(Some(view));
            report("系统 WebView 已创建");
        }
        Err(error) => report(&format!("创建失败: {error}")),
    }
}

pub fn run() -> Result<(), slint::PlatformError> {
    let runtime = tokio::runtime::Runtime::new().expect("创建探针网络运行时");
    let app = ProbeWindow::new()?;
    let weak = app.as_weak();
    app.on_open_webview(move || {
        if let Some(app) = weak.upgrade() {
            open(&app, HTML);
        }
    });
    let weak = app.as_weak();
    slint::Timer::single_shot(Duration::from_secs(2), move || {
        if let Some(app) = weak.upgrade() {
            if std::env::var("KK_GEETEST").as_deref() == Ok("1") {
                app.invoke_open_geetest();
            } else {
                open(&app, HTML);
            }
        }
    });
    let weak = app.as_weak();
    app.on_open_geetest(move || {
        let weak = weak.clone();
        runtime.spawn(async move {
            let transport = bili_api::transport_reqwest::ReqwestTransport::new(
                bili_api::http::TransportConfig::default(),
            );
            let registration =
                bili_api::login::pre_capture(&transport, &bili_api::defaults::login_context())
                    .await;
            let _ = slint::invoke_from_event_loop(move || match registration {
                Ok(registration) => {
                    if let Some(app) = weak.upgrade() {
                        open(&app, &geetest_page::html(&registration));
                    }
                }
                Err(error) => report(&format!("极验预注册失败: {error}")),
            });
        });
    });
    report("Slint 宿主已启动");
    app.run()
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub extern "C" fn wry_probe_main() {
    if let Err(error) = run() {
        report(&format!("宿主失败: {error}"));
    }
}
