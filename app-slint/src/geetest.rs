//! #410：极验网页留在宿主，注册有效性和登录分支仍由 bili-api 决定。

use std::cell::RefCell;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bili_domain::login::{CaptchaRegistration, CaptchaSolution};
use serde::Deserialize;
use slint::{ComponentHandle, Weak};
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::{Rect, WebView, WebViewBuilder};

use crate::{AppWindow, Login};

const MOBILE_UA: &str = "Mozilla/5.0 (Linux; Android 10; SM-G975F) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/91.0.4472.101 Mobile Safari/537.36";

struct Dialog {
    _view: WebView,
    window: Weak<AppWindow>,
    registration: CaptchaRegistration,
    done: Option<Box<dyn FnOnce(CaptchaSolution)>>,
    ready: bool,
    failed: bool,
}

thread_local! {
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
    done: impl FnOnce(CaptchaSolution) + 'static,
) -> Result<(), String> {
    if !registration.is_usable() {
        return Err("人机验证参数不完整".into());
    }
    cancel();
    let html = html(&registration);
    let handle = app.window().window_handle();
    let size = app.window().size();
    let scale = f64::from(app.window().scale_factor());
    let width = f64::from(size.width) / scale;
    let height = f64::from(size.height) / scale;
    let dialog_width = (width - 32.0).min(560.0);
    let dialog_height = (height - 32.0).min(480.0);
    let view = WebViewBuilder::new()
        .with_html(html)
        .with_user_agent(MOBILE_UA)
        .with_bounds(Rect {
            position: LogicalPosition::new(
                (width - dialog_width) / 2.0 + 12.0,
                (height - dialog_height) / 2.0 + 52.0,
            )
            .into(),
            size: LogicalSize::new(dialog_width - 24.0, dialog_height - 64.0).into(),
        })
        .with_ipc_handler(|request| {
            let message = request.body().clone();
            let _ = slint::invoke_from_event_loop(move || receive(&message));
        })
        .build_as_child(&handle)
        .map_err(|e| format!("加载验证码失败：{e}"))?;
    DIALOG.set(Some(Dialog {
        _view: view,
        window: app.as_weak(),
        registration,
        done: Some(Box::new(done)),
        ready: false,
        failed: false,
    }));
    app.global::<Login>().set_captcha_open(true);
    slint::Timer::single_shot(Duration::from_secs(30), || {
        DIALOG.with_borrow_mut(|dialog| {
            if let Some(dialog) = dialog.as_mut()
                && !dialog.ready
                && !dialog.failed
            {
                dialog.failed = true;
                eprintln!("[geetest] 验证码加载超时");
            }
        });
    });
    Ok(())
}

pub fn cancel() {
    if let Some(dialog) = DIALOG.take()
        && let Some(app) = dialog.window.upgrade()
    {
        app.global::<Login>().set_captcha_open(false);
    }
}

fn receive(raw: &str) {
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
        "error" => DIALOG.with_borrow_mut(|dialog| {
            if let Some(dialog) = dialog.as_mut() {
                dialog.failed = true;
                eprintln!("[geetest] 验证码网页加载失败");
            }
        }),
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
            if dialog.failed {
                return;
            }
            let solution = CaptchaSolution {
                challenge: Some(success.geetest_challenge),
                seccode: Some(success.geetest_seccode),
                validate: Some(success.geetest_validate),
                token: Some(dialog.registration.token),
            };
            if let Some(done) = dialog.done.take() {
                done(solution);
            }
        }
        _ => {}
    }
}

fn html(registration: &CaptchaRegistration) -> String {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let callback = format!("geetest_{ts}");
    let mut url = reqwest::Url::parse("https://api.geetest.com/gettype.php")
        .expect("固定的极验 URL 必须有效");
    url.query_pairs_mut()
        .append_pair("gt", &registration.gt)
        .append_pair("callback", &callback);
    let config = serde_json::json!({
        "gt": registration.gt,
        "challenge": registration.challenge,
        "offline": false,
        "new_captcha": true,
        "product": "bind",
        "width": "100%",
        "https": true,
        "protocol": "https://"
    })
    .to_string()
    .replace('<', "\\u003c");
    include_str!("geetest.html")
        .replace("__CONFIG__", &config)
        .replace("__CALLBACK__", &callback)
        .replace("__GETTYPE_URL__", url.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registration_is_kept_as_one_group_in_page() {
        let page = html(&CaptchaRegistration {
            gt: "gt<&".into(),
            challenge: "challenge<&".into(),
            token: "secret-token".into(),
        });
        assert!(page.contains("gt%3C%26"));
        assert!(page.contains("challenge\\u003c&"));
        assert!(!page.contains("secret-token"));
    }
}
