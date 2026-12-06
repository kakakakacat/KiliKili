//! 内置网页页的 Wry 实现（Windows / macOS，#661）。
//!
//! 每打开一页网页建一个子窗口 WebView，按返回栈叠放：只有最上面那页、且网页页
//! 正露着、且菜单 / 确认框没开时才显示（原生窗口总盖在 Slint 画面上面）。
//! 从别的页面返回到网页页时，那页的 WebView 还在，历史与滚动位置不丢。
//!
//! Wry 的回调可能在别的调用栈里同步触发（例如 `load_url` 期间的导航判定），
//! 所以回调里不碰状态槽：导航判定是纯函数（`bili_domain::web_page::navigation`），
//! 其余事件一律经 `invoke_from_event_loop` 排回 UI 线程再处理。

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bili_domain::link_route::Route;
use bili_domain::web_page::{self as rules, Navigation, PageMessage, WebCookie};
use slint::{ComponentHandle, Weak};
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::{NewWindowResponse, PageLoadEvent, Rect, WebView, WebViewBuilder};

use super::Opts;
use crate::session::Session;
use crate::{AppWindow, WebFeed};

/// 菜单项（`web_page.slint` 的 `WebFeed.menu`，基线 `WebviewMenuItem` 的顺序）。
const MENU_REFRESH: i32 = 0;
const MENU_COPY: i32 = 1;
const MENU_BROWSER: i32 = 2;
const MENU_CLEAR_CACHE: i32 = 3;
const MENU_RESET_COOKIE: i32 = 4;
const MENU_BACK: i32 = 5;

/// 确认框种类（`WebFeed.confirm-kind`）。
const CONFIRM_NONE: i32 = 0;
const CONFIRM_EXTERNAL: i32 = 1;
const CONFIRM_DOWNLOAD: i32 = 2;

struct Instance {
    id: u64,
    view: WebView,
    oid: Option<i64>,
    /// 最近一次加载开始 / 结束时的地址（取不到 WebView 当前地址时用）。
    url: String,
    title: String,
    loading: bool,
    visible: bool,
    /// 上次摆放用的（x, y, 宽, 高），逻辑像素的位模式。
    bounds: Option<[u32; 4]>,
}

struct State {
    window: Weak<AppWindow>,
    session: Arc<Session>,
    stack: Vec<Instance>,
    page: i32,
    /// 确认框要打开的地址（外部链接或下载地址）。
    pending: Option<String>,
    resize: slint::Timer,
}

crate::ui_local::ui_local! {
    // Wry 的窗口与回调都必须留在 Slint UI 线程。
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// 从 Wry 回调排回 UI 线程的事件。
enum Event {
    Title(String),
    Load(bool, String),
    Route(Route),
    External(String),
    Message(String),
    Download(String, Option<String>),
    NewWindow(String),
}

pub fn install(app: &AppWindow, session: Arc<Session>) {
    let ui = app.global::<WebFeed>();
    ui.on_menu(menu);
    ui.on_toggle_menu(|| {
        let open = with_app(|app| !app.global::<WebFeed>().get_menu_open()).unwrap_or(false);
        with_app(|app| app.global::<WebFeed>().set_menu_open(open));
        apply();
    });
    ui.on_confirm_accept(confirm_accept);
    ui.on_confirm_cancel(|| {
        close_confirm();
        apply();
    });
    STATE.set(Some(State {
        window: app.as_weak(),
        session,
        stack: Vec::new(),
        page: 0,
        pending: None,
        resize: slint::Timer::default(),
    }));
}

fn with_app<R>(f: impl FnOnce(&AppWindow) -> R) -> Option<R> {
    let app = STATE.with_borrow(|s| s.as_ref().and_then(|s| s.window.upgrade()))?;
    Some(f(&app))
}

fn toast(text: &str) {
    with_app(|app| crate::toast::show(app, text, false));
}

pub fn open(url: &str, opts: Opts) {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let Some((app, session)) = STATE.with_borrow(|s| {
        s.as_ref()
            .and_then(|s| Some((s.window.upgrade()?, s.session.clone())))
    }) else {
        return;
    };
    let url = rules::normalize_url(url);
    let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    // 基线：B 站域名才注入账号 cookie（`isBiliDomain(_currentUrl)`）。
    let cookies = if rules::is_bili_domain(&url) {
        session
            .main_account()
            .map(|a| rules::web_cookies(&a))
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let view = match build(&app, id, &url, opts, &cookies) {
        Ok(view) => view,
        Err(e) => {
            eprintln!("[web] 打开网页失败：{e}，改用系统浏览器");
            crate::link::launch(&url);
            return;
        }
    };
    STATE.with_borrow_mut(|s| {
        if let Some(s) = s.as_mut() {
            s.stack.push(Instance {
                id,
                view,
                oid: opts.oid,
                url: url.clone(),
                title: String::new(),
                loading: true,
                visible: false,
                bounds: None,
            });
        }
    });
    app.global::<WebFeed>().set_menu_open(false);
    close_confirm();
    start_resize();
    crate::nav::open_web(id);
    apply();
}

fn build(
    app: &AppWindow,
    id: u64,
    url: &str,
    opts: Opts,
    cookies: &[WebCookie],
) -> Result<WebView, String> {
    let handle = app.window().window_handle();
    let in_app = opts.in_app;
    // 第一次导航是打开网页本身，不拦（基线 `initialUrlRequest` 不经过
    // `shouldOverrideUrlLoading`）。
    let first = Cell::new(true);
    let mut builder = WebViewBuilder::new()
        .with_user_agent(opts.ua.user_agent(false))
        .with_visible(false)
        .with_bounds(Rect {
            position: LogicalPosition::new(0.0, 0.0).into(),
            size: LogicalSize::new(1.0, 1.0).into(),
        })
        .with_navigation_handler(move |url| {
            // 建好还没加载时可能先有一次 `about:blank`，不算打开网页本身。
            if url.starts_with("about:") {
                return true;
            }
            if first.replace(false) {
                return true;
            }
            match rules::navigation(&url, in_app) {
                Navigation::Allow => true,
                Navigation::Route(route) => {
                    post(id, Event::Route(route));
                    false
                }
                Navigation::ConfirmExternal(url) => {
                    post(id, Event::External(url));
                    false
                }
            }
        })
        .with_new_window_req_handler(move |url, _features| {
            // 基线（不开多窗口）：`target=_blank` 在本页打开。
            post(id, Event::NewWindow(url));
            NewWindowResponse::Deny
        })
        .with_document_title_changed_handler(move |title| post(id, Event::Title(title)))
        .with_on_page_load_handler(move |event, url| {
            post(
                id,
                Event::Load(matches!(event, PageLoadEvent::Started), url),
            );
        })
        .with_ipc_handler(move |request| post(id, Event::Message(request.body().clone())))
        .with_download_started_handler(move |url, path: &mut PathBuf| {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
            post(id, Event::Download(url, name));
            false
        });
    let cookie_js = rules::cookie_injection_js(cookies);
    if !cookie_js.is_empty() {
        builder = builder.with_initialization_script(cookie_js);
    }
    for script in rules::page_scripts() {
        builder = builder.with_initialization_script(*script);
    }
    let view = builder.build_as_child(&handle).map_err(|e| e.to_string())?;
    // 系统 cookie 接口写一遍（HttpOnly 之类脚本写不了的属性以这份为准），再加载。
    set_cookies(&view, cookies);
    view.load_url(url).map_err(|e| e.to_string())?;
    Ok(view)
}

fn set_cookies(view: &WebView, cookies: &[WebCookie]) {
    for c in cookies {
        let cookie = wry::cookie::Cookie::build((c.name.clone(), c.value.clone()))
            .domain(c.domain.clone())
            .path(c.path.clone())
            .secure(c.secure)
            .http_only(c.http_only)
            .build();
        if let Err(e) = view.set_cookie(&cookie) {
            eprintln!("[web] 写 cookie 失败：{e}");
        }
    }
}

fn post(id: u64, event: Event) {
    let _ = slint::invoke_from_event_loop(move || handle(id, event));
}

fn handle(id: u64, event: Event) {
    let is_top = STATE.with_borrow(|s| {
        s.as_ref()
            .and_then(|s| s.stack.last())
            .is_some_and(|i| i.id == id)
    });
    let shown = STATE.with_borrow(|s| s.as_ref().is_some_and(|s| s.page == super::PAGE));
    match event {
        Event::Title(title) => {
            update(id, |i| i.title = title);
            sync_ui();
        }
        Event::Load(started, url) => {
            update(id, |i| {
                i.loading = started;
                if !url.is_empty() {
                    i.url = url;
                }
            });
            sync_ui();
        }
        // 只认正露着的那页：叠在下面的网页不该把用户带走。
        Event::Route(route) if is_top && shown => crate::link::go(route),
        Event::External(url) if is_top && shown => confirm(
            CONFIRM_EXTERNAL,
            "提示",
            "当前网页将要打开外部链接，是否打开",
            "打开",
            url,
        ),
        Event::Download(url, name) if is_top && shown => {
            let name = rules::download_file_name(&url, name.as_deref());
            confirm(
                CONFIRM_DOWNLOAD,
                &format!("下载文件: {name} ?"),
                &url,
                "确定",
                url.clone(),
            );
        }
        Event::NewWindow(url) => {
            STATE.with_borrow(|s| {
                if let Some(i) = s.as_ref().and_then(|s| s.stack.iter().find(|i| i.id == id))
                    && let Err(e) = i.view.load_url(&url)
                {
                    eprintln!("[web] 打开新窗口链接失败：{e}");
                }
            });
        }
        Event::Message(raw) if is_top && shown => message(id, &raw),
        _ => {}
    }
}

fn update(id: u64, f: impl FnOnce(&mut Instance)) {
    STATE.with_borrow_mut(|s| {
        if let Some(i) = s
            .as_mut()
            .and_then(|s| s.stack.iter_mut().find(|i| i.id == id))
        {
            f(i);
        }
    });
}

/// 笔记页脚本发回来的消息。
fn message(id: u64, raw: &str) {
    match rules::parse_message(raw) {
        Some(PageMessage::Finish) => crate::nav::back(),
        Some(PageMessage::InfoBar) => {
            let found = STATE.with_borrow(|s| {
                s.as_ref()
                    .and_then(|s| s.stack.iter().find(|i| i.id == id))
                    .map(|i| (current_url(i), i.oid))
            });
            let Some((url, oid)) = found else { return };
            if let Some(bvid) =
                rules::note_video_aid(&url, oid).and_then(bili_protocol::bvid::av_to_bv)
            {
                crate::nav::open_video(&bvid);
            }
        }
        None => {}
    }
}

fn current_url(i: &Instance) -> String {
    i.view
        .url()
        .ok()
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| i.url.clone())
}

fn confirm(kind: i32, title: &str, text: &str, ok: &str, url: String) {
    STATE.with_borrow_mut(|s| {
        if let Some(s) = s.as_mut() {
            s.pending = Some(url);
        }
    });
    with_app(|app| {
        let ui = app.global::<WebFeed>();
        ui.set_menu_open(false);
        ui.set_confirm_title(title.into());
        ui.set_confirm_text(text.into());
        ui.set_confirm_ok(ok.into());
        ui.set_confirm_kind(kind);
    });
    apply();
}

fn close_confirm() {
    STATE.with_borrow_mut(|s| {
        if let Some(s) = s.as_mut() {
            s.pending = None;
        }
    });
    with_app(|app| app.global::<WebFeed>().set_confirm_kind(CONFIRM_NONE));
}

fn confirm_accept() {
    let url = STATE.with_borrow_mut(|s| s.as_mut().and_then(|s| s.pending.take()));
    close_confirm();
    apply();
    if let Some(url) = url {
        crate::link::launch(&url);
    }
}

/// 右上角菜单（基线 `_handleMenuItem`）。
fn menu(item: i32) {
    with_app(|app| app.global::<WebFeed>().set_menu_open(false));
    apply();
    if item == MENU_BACK {
        let can_back = STATE.with_borrow(|s| {
            s.as_ref()
                .and_then(|s| s.stack.last())
                .is_some_and(|i| i.view.can_go_back().unwrap_or(false))
        });
        if can_back {
            with_top(|i| {
                let _ = i.view.go_back();
            });
        } else {
            crate::nav::back();
        }
        return;
    }
    let Some((url, cookies)) = STATE.with_borrow(|s| {
        let s = s.as_ref()?;
        let top = s.stack.last()?;
        let cookies = (item == MENU_RESET_COOKIE).then(|| {
            s.session
                .main_account()
                .map(|a| rules::web_cookies(&a))
                .unwrap_or_default()
        });
        Some((current_url(top), cookies))
    }) else {
        return;
    };
    match item {
        MENU_REFRESH => with_top(|i| {
            let _ = i.view.reload();
        }),
        MENU_COPY => {
            with_app(|app| crate::share::copy_text(app, &url, "已复制"));
        }
        MENU_BROWSER => crate::link::launch(&url),
        MENU_CLEAR_CACHE => {
            let result = STATE.with_borrow(|s| {
                s.as_ref()
                    .and_then(|s| s.stack.last())
                    .map(|i| i.view.clear_all_browsing_data())
            });
            match result {
                Some(Ok(())) => toast("已清理"),
                Some(Err(e)) => toast(&e.to_string()),
                None => {}
            }
        }
        MENU_RESET_COOKIE => {
            with_top(|i| set_cookies(&i.view, cookies.as_deref().unwrap_or_default()));
            toast("设置成功，刷新或重新打开网页");
        }
        _ => {}
    }
}

fn with_top(f: impl FnOnce(&Instance)) {
    STATE.with_borrow(|s| {
        if let Some(i) = s.as_ref().and_then(|s| s.stack.last()) {
            f(i);
        }
    });
}

pub fn page_shown(page: i32) {
    STATE.with_borrow_mut(|s| {
        if let Some(s) = s.as_mut() {
            s.page = page;
        }
    });
    if page != super::PAGE {
        with_app(|app| app.global::<WebFeed>().set_menu_open(false));
        close_confirm();
    }
    apply();
}

pub fn popped() {
    // 先从槽里拿出来再销毁，销毁时不拿着借用。
    let gone = STATE.with_borrow_mut(|s| s.as_mut().and_then(|s| s.stack.pop()));
    drop(gone);
    after_change();
}

pub fn restore(id: u64) {
    // 返回栈里在它上面的网页都已经不在了（正常不会有，兜底）。
    let gone = STATE.with_borrow_mut(|s| {
        let s = s.as_mut()?;
        let at = s.stack.iter().position(|i| i.id == id)?;
        Some(s.stack.split_off(at + 1))
    });
    drop(gone);
    after_change();
}

pub fn close_all() {
    let gone = STATE.with_borrow_mut(|s| s.as_mut().map(|s| std::mem::take(&mut s.stack)));
    drop(gone);
    after_change();
}

fn after_change() {
    let empty = STATE.with_borrow(|s| s.as_ref().is_none_or(|s| s.stack.is_empty()));
    if empty {
        STATE.with_borrow(|s| {
            if let Some(s) = s.as_ref() {
                s.resize.stop();
            }
        });
    }
    apply();
}

pub fn close_top() -> bool {
    let Some((menu, confirm)) = with_app(|app| {
        let ui = app.global::<WebFeed>();
        (ui.get_menu_open(), ui.get_confirm_kind() != CONFIRM_NONE)
    }) else {
        return false;
    };
    if confirm {
        close_confirm();
    } else if menu {
        with_app(|app| app.global::<WebFeed>().set_menu_open(false));
    } else {
        return false;
    }
    apply();
    true
}

fn start_resize() {
    STATE.with_borrow(|s| {
        if let Some(s) = s.as_ref()
            && !s.resize.running()
        {
            s.resize.start(
                slint::TimerMode::Repeated,
                Duration::from_millis(100),
                place,
            );
        }
    });
}

/// 把最上面那页摆到正文占位上（窗口改大小、旋转、缩放都靠这个跟上）。
fn place() {
    let Some(rect) = with_app(|app| {
        [
            app.get_web_body_x(),
            app.get_web_body_y(),
            app.get_web_body_width(),
            app.get_web_body_height(),
        ]
    }) else {
        return;
    };
    let key = rect.map(f32::to_bits);
    STATE.with_borrow_mut(|s| {
        let Some(top) = s.as_mut().and_then(|s| s.stack.last_mut()) else {
            return;
        };
        if top.bounds == Some(key) {
            return;
        }
        let [x, y, w, h] = rect.map(f64::from);
        let bounds = Rect {
            position: LogicalPosition::new(x, y).into(),
            size: LogicalSize::new(w.max(1.0), h.max(1.0)).into(),
        };
        if top.view.set_bounds(bounds).is_ok() {
            top.bounds = Some(key);
        }
    });
}

/// 按当前状态决定谁显示，并把最上面那页的标题与加载状态交给界面。
fn apply() {
    let overlay = with_app(|app| {
        let ui = app.global::<WebFeed>();
        ui.get_menu_open() || ui.get_confirm_kind() != CONFIRM_NONE
    })
    .unwrap_or(false);
    place();
    STATE.with_borrow_mut(|s| {
        let Some(s) = s.as_mut() else { return };
        let shown = s.page == super::PAGE && !overlay;
        let top = s.stack.len().checked_sub(1);
        for (n, i) in s.stack.iter_mut().enumerate() {
            let visible = shown && Some(n) == top;
            if i.visible != visible && i.view.set_visible(visible).is_ok() {
                i.visible = visible;
            }
        }
    });
    sync_ui();
}

fn sync_ui() {
    let top = STATE.with_borrow(|s| {
        s.as_ref()
            .and_then(|s| s.stack.last())
            .map(|i| (i.title.clone(), i.url.clone(), i.loading))
    });
    let Some((title, url, loading)) = top else {
        return;
    };
    with_app(|app| {
        let ui = app.global::<WebFeed>();
        ui.set_title(title.into());
        ui.set_url(url.into());
        ui.set_loading(loading);
    });
}
