//! #410：极验网页留在宿主，注册有效性和登录分支仍由 bili-api 决定。
//!
//! 桌面（Windows / macOS）把 WebView 作为子窗口叠在登录页的遮罩弹层上；
//! Android 另开一个 Activity 全屏显示（#448，原因见 `android_host::webview`）。
//! 对话框状态、超时与消息处理两边共用这一份。

use std::cell::RefCell;
use std::time::Duration;

use bili_domain::login::{CaptchaRegistration, CaptchaSolution};
use serde::Deserialize;
use slint::{ComponentHandle, Weak};
#[cfg(not(target_os = "android"))]
use wry::dpi::{LogicalPosition, LogicalSize};
#[cfg(not(target_os = "android"))]
use wry::{Rect, WebView, WebViewBuilder};

use crate::{AppWindow, Login};

pub const MOBILE_UA: &str = "Mozilla/5.0 (Linux; Android 10; SM-G975F) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/91.0.4472.101 Mobile Safari/537.36";

type Completion = Box<dyn FnOnce(Option<CaptchaSolution>)>;

/// Android 上的网页在另一个 Activity 里；这里只留个凭据，丢掉时关页。
#[cfg(target_os = "android")]
struct WebView(u64);

#[cfg(target_os = "android")]
impl Drop for WebView {
    fn drop(&mut self) {
        crate::android_host::webview::close(self.0);
    }
}

struct Dialog {
    _view: WebView,
    window: Weak<AppWindow>,
    registration: CaptchaRegistration,
    done: Option<Completion>,
    id: u64,
    _resize: slint::Timer,
    // Android 的网页全屏，不跟窗口尺寸。
    #[cfg_attr(target_os = "android", allow(dead_code))]
    size: (u32, u32, u32),
    ready: bool,
}

crate::ui_local::ui_local! {
    // Wry 的窗口与回调都必须留在 Slint UI 线程。
    static DIALOG: RefCell<Option<Dialog>> = const { RefCell::new(None) };
}

#[derive(Deserialize)]
struct Message {
    kind: String,
    data: serde_json::Value,
}

#[derive(Deserialize)]
struct Success {
    geetest_validate: String,
    geetest_seccode: String,
    geetest_challenge: String,
}

/// `gt/challenge/token` 必须来自同一组注册；成功回调只交回一次。
pub fn open(
    app: &AppWindow,
    registration: CaptchaRegistration,
    done: impl FnOnce(Option<CaptchaSolution>) + 'static,
) -> Result<(), String> {
    if !registration.is_usable() {
        return Err("人机验证参数不完整".into());
    }
    cancel();
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let html = crate::geetest_page::html(&registration);
    let (view, resize) = create(app, id, html)?;
    DIALOG.set(Some(Dialog {
        _view: view,
        id,
        _resize: resize,
        size: size_key(app),
        window: app.as_weak(),
        registration,
        done: Some(Box::new(done)),
        ready: false,
    }));
    app.global::<Login>().set_captcha_open(true);
    slint::Timer::single_shot(Duration::from_secs(30), move || {
        let timed_out =
            DIALOG.with_borrow(|dialog| dialog.as_ref().is_some_and(|d| d.id == id && !d.ready));
        if timed_out {
            fail("验证码加载超时，请重试");
        }
    });
    Ok(())
}

/// Android：全屏 Activity，不跟随窗口尺寸，所以没有调整大小的定时器。
#[cfg(target_os = "android")]
fn create(_app: &AppWindow, id: u64, html: String) -> Result<(WebView, slint::Timer), String> {
    crate::android_host::webview::open(id, html).map_err(|e| format!("加载验证码失败：{e}"))?;
    Ok((WebView(id), slint::Timer::default()))
}

#[cfg(not(target_os = "android"))]
fn create(app: &AppWindow, id: u64, html: String) -> Result<(WebView, slint::Timer), String> {
    let handle = app.window().window_handle();
    let view = WebViewBuilder::new()
        .with_html(html)
        .with_user_agent(MOBILE_UA)
        .with_bounds(bounds(app))
        .with_ipc_handler(move |request| {
            let message = request.body().clone();
            let _ = slint::invoke_from_event_loop(move || receive(id, &message));
        })
        .build_as_child(&handle)
        .map_err(|e| format!("加载验证码失败：{e}"))?;
    let resize = slint::Timer::default();
    resize.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(100),
        || {
            DIALOG.with_borrow_mut(|dialog| {
                if let Some(dialog) = dialog.as_mut()
                    && let Some(app) = dialog.window.upgrade()
                {
                    let size = size_key(&app);
                    if dialog.size != size {
                        let _ = dialog._view.set_bounds(bounds(&app));
                        dialog.size = size;
                    }
                }
            });
        },
    );
    Ok((view, resize))
}

fn size_key(app: &AppWindow) -> (u32, u32, u32) {
    let size = app.window().size();
    (
        size.width,
        size.height,
        app.window().scale_factor().to_bits(),
    )
}

#[cfg(not(target_os = "android"))]
fn bounds(app: &AppWindow) -> Rect {
    let scale = f64::from(app.window().scale_factor());
    let size = app.window().size();
    let width = f64::from(size.width) / scale;
    let height = f64::from(size.height) / scale;
    let dw = (width - 32.0).clamp(80.0, 560.0);
    let dh = (height - 32.0).clamp(100.0, 480.0);
    Rect {
        position: LogicalPosition::new((width - dw) / 2.0 + 12.0, (height - dh) / 2.0 + 52.0)
            .into(),
        size: LogicalSize::new(dw - 24.0, dh - 64.0).into(),
    }
}

pub fn cancel() {
    let dialog = DIALOG.take();
    if let Some(mut dialog) = dialog {
        if let Some(app) = dialog.window.upgrade() {
            app.global::<Login>().set_captcha_open(false);
        }
        // 先销毁原生视图，再执行宿主回调，允许回调打开下一张验证码。
        let done = dialog.done.take();
        drop(dialog);
        if let Some(done) = done {
            done(None);
        }
    }
}
fn fail(text: &str) {
    let app = DIALOG.with_borrow(|dialog| dialog.as_ref().and_then(|d| d.window.upgrade()));
    cancel();
    if let Some(app) = app {
        crate::toast::show(&app, text, false);
    }
}
/// 网页被系统关掉（Android 返回键、Activity 被回收）。只认当前这张。
#[cfg(target_os = "android")]
pub fn dismissed(id: u64) {
    if DIALOG.with_borrow(|d| d.as_ref().is_some_and(|d| d.id == id)) {
        cancel();
    }
}

pub fn receive(id: u64, raw: &str) {
    if !DIALOG.with_borrow(|d| d.as_ref().is_some_and(|d| d.id == id)) {
        return;
    }
    let Ok(message) = serde_json::from_str::<Message>(raw) else {
        return;
    };
    match message.kind.as_str() {
        "ready" => DIALOG.with_borrow_mut(|dialog| {
            if let Some(dialog) = dialog.as_mut() {
                dialog.ready = true;
            }
        }),
        "close" => cancel(),
        "error" => fail("验证码加载失败，请重试或使用其它登录方式"),
        "success" => {
            let Ok(success) = serde_json::from_value::<Success>(message.data) else {
                return;
            };
            if success.geetest_validate.is_empty()
                || success.geetest_seccode.is_empty()
                || success.geetest_challenge.is_empty()
            {
                return;
            }
            let Some(mut dialog) = DIALOG.take() else {
                return;
            };
            if let Some(app) = dialog.window.upgrade() {
                app.global::<Login>().set_captcha_open(false);
            }
            let solution = CaptchaSolution {
                challenge: Some(success.geetest_challenge),
                seccode: Some(success.geetest_seccode),
                validate: Some(success.geetest_validate),
                token: Some(std::mem::take(&mut dialog.registration.token)),
            };
            if let Some(done) = dialog.done.take() {
                drop(dialog);
                done(Some(solution));
            }
        }
        _ => {}
    }
}
