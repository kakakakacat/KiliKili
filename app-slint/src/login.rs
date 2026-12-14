//! 扫码登录页与登录态（#408，EPIC #350 模块 4）。
//!
//! 对应基线 `LoginPageController.refreshQRCode` / `setAccount` 与
//! `LoginUtils.onLoginMain`。接口、三种轮询状态（含 86038 失效码）、账号模型、
//! 槽位规则与凭据存储都在 Rust（`bili_api::login`、`bili_domain::account`、
//! `bili-store`），这里只管计时、把结果摆到界面上、在合适的时候调它们。
//!
//! - **二维码**：Rust 申请到 `url` 后，在这里用 `qrcodegen` 编成每模块一像素
//!   的位图，界面按最近邻放大显示（像基线的 `PrettyQrView`，只是位图）。
//! - **计时与轮询**：与基线一致，180 秒倒计时、每秒轮询一次、上一次没回来
//!   就跳过这一秒。离开登录页（返回栈换了页）立刻停表、丢掉在飞的结果——
//!   切到其它登录标签时同样停止轮询。
//! - **登录成功**：账号并进凭据存储并落盘（槽位怎么分配见
//!   `CredentialStore::login`），激活这个账号的 buvid，取用户信息拿头像；
//!   用户信息说未登录（`isLogin == false` 或 `-101`）时删掉账号，同基线
//!   `onLoginMain`。
//! - **顶栏**：未登录显示「登录」，登录后显示头像；点它进「我的」（#421）。
//! - **未登录 / 登录失效的统一提示**：任何请求回来 `-101` 都经
//!   [`note_error_code`] 弹一条轻提示（十秒内只弹一次）。
//!
//! - **Cookie 登录**（#409，登录页第二个标签）：粘贴的 cookie 由 Rust
//!   （`bili_domain::account::cookie_login_pairs`）切开，先取用户信息确认
//!   有效（`isLogin`）再存，无效时提示、不落盘。切到这个标签时停止扫码轮询
//!   （基线停在别的标签上不轮询）。
//!
//! - **密码 / 短信**（#410）：表单与风控弹窗在 `login_forms`，共用本模块的
//!   登录态落盘；桌面极验由系统 WebView 承载，接口结论由 bili-api 给出。
//!
//! - **保存二维码**（#536）：照基线「保存至相册」，把白底二维码区域按 3 倍
//!   像素（600×600，四周 24px 白边）编成 PNG，经系统保存对话框写盘。文件名
//!   `KiliKili_loginQRCode_<十六进制>.png`：基线用 `String.hashCode`
//!   （各运行时不同，Rust 复刻不了），这里换成 auth_code 的 FNV-1a 32 位，
//!   只为同一张码同名、换码不同名。「其他应用打开」基线只在移动端显示，
//!   桌面端同样不显示，移动端随正式工程再接。
//!
//! 调试：`KK_NAV=…:login` 打开登录页，`login-cookie` 切到 Cookie 标签（`login-tab=n` 切到任一标签）；`KK_CREDENTIALS` 指向临时文件可以不碰
//! 真实凭据。

use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::account::Account;
use bili_domain::login::{LoginTokens, QrPoll};
use slint::{ComponentHandle, Rgba8Pixel, SharedPixelBuffer, Weak};
use tokio::runtime::Handle;

use crate::covers::Covers;
use crate::session::Session;
use crate::{AppWindow, Login, LoginPhase};

/// 登录页的页号（`app.slint` 的 `page`）。
pub const LOGIN_PAGE: i32 = 6;

/// 二维码有效期（秒）。基线 `refreshQRCode` 里写死的 180。
const QR_LIFETIME: i32 = 180;

/// 未登录状态码。
const NOT_LOGGED_IN: i64 = -101;

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    covers: Arc<Covers>,
    /// 每秒一跳的倒计时。
    timer: slint::Timer,
    /// 换一张二维码、离开页面时加一：在飞的结果回来对不上就丢掉。
    generation: u64,
    auth_code: Option<String>,
    /// 当前这张码的 auth_code（过期后仍保留，保存图片时取名用；换码时清空）。
    shown_code: String,
    url: String,
    ticks: i32,
    /// 上一次轮询还没回来。
    polling: bool,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

/// 接到窗口上，并按存下的主账号摆顶栏。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    crate::login_forms::install(app, rt.clone(), session.clone());
    let ui = app.global::<Login>();
    ui.on_open(open);
    ui.on_refresh(refresh);
    ui.on_select_tab(select_tab);
    ui.on_open_panel(open_panel);
    ui.on_close_panel(close_panel);
    ui.on_cookie_login(|text| cookie_login(text.as_str()));
    ui.on_captcha_close(crate::geetest::cancel);
    ui.on_save_qr(|| save_qr(None));
    ui.on_copy_url(|| {
        let url = with_state(|s| s.url.clone()).unwrap_or_default();
        if let (false, Some(app)) = (url.is_empty(), window()) {
            crate::share::copy_text(
                &app,
                &url,
                "已复制到剪贴板，可粘贴至已登录的app私信处发送，然后点击已发送的链接打开",
            );
        }
    });
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        session,
        covers,
        timer: slint::Timer::default(),
        generation: 0,
        auth_code: None,
        shown_code: String::new(),
        url: String::new(),
        ticks: 0,
        polling: false,
    }));
    refresh_user(false);
}

fn window() -> Option<AppWindow> {
    with_state(|s| s.window.upgrade()).flatten()
}

/// 登录页露面（`app.slint` 的 `open-page(6)`）。
fn open() {
    // 停在 Cookie 标签上不轮询。
    if window().is_some_and(|app| app.global::<Login>().get_tab() != 0) {
        return;
    }
    // 基线：计时器没在走才申请新的。离开页面会停表，所以每次进来都是新码。
    if with_state(|s| s.timer.running()) != Some(true) {
        refresh();
    }
}

/// 打开登录面板（#702，动态 / 我的未登录页的「登录」）：手机默认短信、桌面
/// 默认扫码（设计稿「默认打开的登录方式」）。面板叠在发起页上，不进返回栈。
pub fn open_panel(compact: bool) {
    let Some(app) = window() else { return };
    app.global::<Login>().set_panel_open(true);
    select_tab(if compact { 3 } else { 0 });
}

/// 关掉登录面板：同离开登录页，停表、丢掉在飞的结果。
pub fn close_panel() {
    if let Some(app) = window() {
        app.global::<Login>().set_panel_open(false);
    }
    leave();
}

/// 切换登录方式标签：0 扫码、1 Cookie、2 密码、3 短信。离开扫码标签就停止轮询。
fn select_tab(tab: i32) {
    // 回到扫码也必须取消表单；标签切换保留短信冷却，离页才销毁凭证。
    crate::login_forms::cancel();
    stop_qr();
    if let Some(app) = window() {
        app.global::<Login>().set_tab(tab);
    }
    if tab == 0 {
        open();
    }
}

/// Cookie 登录（基线 `LoginPageController.loginByCookie`）：切开 → 取用户
/// 信息确认登录有效 → 存账号。无效或请求失败时只提示，不落盘。
fn cookie_login(text: &str) {
    let Some(app) = window() else { return };
    let ui = app.global::<Login>();
    if ui.get_cookie_busy() {
        return;
    }
    if text.is_empty() {
        crate::toast::show(&app, "cookie不能为空", false);
        return;
    }
    // 基线的输入框不许输入空白（`FilteringTextInputFormatter.deny(\s)`），
    // Slint 的输入框没有这一层，在这里去掉，结果与之相同。
    let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let account = Account::new(
        bili_domain::account::cookie_login_pairs(&text),
        None,
        None,
        std::collections::BTreeSet::new(),
        None,
    );
    let Some(ctx) = bili_api::account_request::web_context(&account) else {
        // 基线在这里取 mid 会抛，提示「登录失败」。
        crate::toast::show(&app, "登录失败: Cookie 里没有有效的 DedeUserID", false);
        return;
    };
    let Some(rt) = with_state(|s| s.rt.clone()) else {
        return;
    };
    ui.set_cookie_busy(true);
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result = bili_api::user::fetch_user_info(&transport, &ctx).await;
        let _ = slint::invoke_from_event_loop(move || {
            let Some(app) = window() else { return };
            app.global::<Login>().set_cookie_busy(false);
            match result {
                Ok(info) if info.is_login == Some(true) => {
                    finish_account(account);
                }
                Ok(_) => crate::toast::show(&app, "哔哩哔哩登录已失效，请重新登录", false),
                Err(e) if e.code() == Some(NOT_LOGGED_IN) => {
                    crate::toast::show(&app, "哔哩哔哩登录已失效，请重新登录", false);
                }
                Err(e) => {
                    eprintln!("[login] Cookie 登录取用户信息失败：{e}");
                    crate::toast::show(&app, "获取哔哩哔哩用户信息失败，请稍后重试", false);
                }
            }
        });
    });
}

/// 离开登录页：停表、丢掉在飞的结果，不再轮询。返回栈换页时调。
pub fn leave() {
    crate::login_forms::leave();
    stop_qr();
}

fn stop_qr() {
    with_state(|s| {
        if s.timer.running() || s.polling || s.auth_code.is_some() {
            eprintln!("[login] 离开登录页，停止轮询");
        }
        s.timer.stop();
        s.generation += 1;
        s.polling = false;
        s.auth_code = None;
    });
}

/// #410：用真实的预注册参数检查极验页面加载与 IPC，不提交登录请求。
#[cfg(all(any(windows, target_os = "macos"), feature = "wry-probe"))]
pub fn debug_geetest() {
    crate::nav::open_page(LOGIN_PAGE);
    let Some((rt, app)) = with_state(|s| (s.rt.clone(), s.window.clone())) else {
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let registration =
            bili_api::login::pre_capture(&transport, &bili_api::defaults::login_context()).await;
        let _ = slint::invoke_from_event_loop(move || match registration {
            Ok(registration) => {
                let Some(app) = app.upgrade() else { return };
                if let Err(error) = crate::geetest::open(&app, registration, |solution| {
                    if solution.is_some() {
                        eprintln!("[geetest] 收到完整验证结果");
                    }
                }) {
                    eprintln!("[geetest] {error}");
                }
            }
            Err(error) => eprintln!("[geetest] 预注册失败：{error}"),
        });
    });
}

/// 申请一张新二维码。
fn refresh() {
    if window().is_some_and(|app| app.global::<Login>().get_tab() != 0) {
        return;
    }
    let Some((generation, rt, session)) = with_state(|s| {
        s.timer.stop();
        s.generation += 1;
        s.polling = false;
        s.auth_code = None;
        s.shown_code.clear();
        s.url.clear();
        (s.generation, s.rt.clone(), s.session.clone())
    }) else {
        return;
    };
    if let Some(app) = window() {
        let ui = app.global::<Login>();
        ui.set_phase(LoginPhase::Loading);
        ui.set_status("".into());
        ui.set_url("".into());
        ui.set_left(0);
    }
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let env = login_env(&session);
        let result =
            bili_api::login::fetch_qrcode(&transport, &bili_api::defaults::login_context(), &env)
                .await
                .map(|qr| {
                    let pixels = qr_pixels(&qr.url);
                    (qr, pixels)
                });
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok((qr, pixels)) => show_qr(generation, qr.auth_code, qr.url, pixels),
            Err(e) => {
                eprintln!("[login] 申请二维码失败：{e}");
                with_state(|s| {
                    if s.generation != generation {
                        return;
                    }
                    if let Some(app) = s.window.upgrade() {
                        let ui = app.global::<Login>();
                        ui.set_phase(LoginPhase::Failed);
                        ui.set_status(e.detail().into());
                    }
                });
            }
        });
    });
}

fn show_qr(
    generation: u64,
    auth_code: String,
    url: String,
    pixels: Option<SharedPixelBuffer<Rgba8Pixel>>,
) {
    with_state(|s| {
        if s.generation != generation {
            return;
        }
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let ui = app.global::<Login>();
        let Some(pixels) = pixels else {
            ui.set_phase(LoginPhase::Failed);
            ui.set_status("二维码生成失败".into());
            return;
        };
        eprintln!("[login] 已取得二维码，开始轮询");
        ui.set_qr(slint::Image::from_rgba8(pixels));
        ui.set_url(url.as_str().into());
        ui.set_phase(LoginPhase::Ready);
        ui.set_left(QR_LIFETIME);
        s.shown_code.clone_from(&auth_code);
        s.auth_code = Some(auth_code);
        s.url = url;
        s.ticks = 0;
        s.timer
            .start(slint::TimerMode::Repeated, Duration::from_secs(1), tick);
    });
}

/// 每秒一跳：倒计时，上一次轮询回来了就再问一次。
fn tick() {
    let job = with_state(|s| {
        s.ticks += 1;
        let left = QR_LIFETIME - s.ticks;
        let app = s.window.upgrade()?;
        let ui = app.global::<Login>();
        if left <= 0 {
            s.timer.stop();
            s.auth_code = None;
            ui.set_left(0);
            ui.set_phase(LoginPhase::Expired);
            ui.set_status("二维码已过期，请刷新".into());
            return None;
        }
        ui.set_left(left);
        if s.polling {
            return None;
        }
        let code = s.auth_code.clone()?;
        s.polling = true;
        Some((s.generation, code, s.rt.clone(), s.session.clone()))
    })
    .flatten();
    let Some((generation, code, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let env = login_env(&session);
        let result = bili_api::login::poll_qrcode(
            &transport,
            &bili_api::defaults::login_context(),
            &env,
            &code,
        )
        .await;
        let _ = slint::invoke_from_event_loop(move || polled(generation, result));
    });
}

fn polled(generation: u64, result: Result<QrPoll, bili_domain::error::DomainError>) {
    let confirmed = with_state(|s| {
        if s.generation != generation {
            return None;
        }
        s.polling = false;
        let app = s.window.upgrade()?;
        let ui = app.global::<Login>();
        match result {
            // 轮询失败只是这一次的网络问题，不停表：二维码还在有效期内。
            Err(e) => {
                ui.set_status(e.detail().into());
                None
            }
            Ok(QrPoll::Pending { message, .. }) => {
                ui.set_status(message.into());
                None
            }
            Ok(QrPoll::Expired) => {
                s.timer.stop();
                s.auth_code = None;
                ui.set_left(0);
                ui.set_phase(LoginPhase::Expired);
                ui.set_status("二维码已过期，请刷新".into());
                None
            }
            Ok(QrPoll::Confirmed(tokens)) => {
                s.timer.stop();
                s.auth_code = None;
                s.generation += 1;
                ui.set_status("扫码成功".into());
                Some(tokens)
            }
        }
    })
    .flatten();
    if let Some(tokens) = confirmed {
        finish_login(*tokens);
    }
}

/// 任一方式登录成功，统一进入凭据保存路径。
pub(super) fn finish_login(tokens: LoginTokens) {
    finish_account(Account::from_login_tokens(tokens));
}

/// 登录成功（扫码或 Cookie）：存账号、回到上一页、激活 buvid、取用户信息。
fn finish_account(account: Account) {
    let Some(session) = with_state(|s| s.session.clone()) else {
        return;
    };
    let Some((mid, change)) = session.credentials().login(account) else {
        eprintln!("[login] 登录返回的 cookie 不完整，未保存");
        if let Some(app) = window() {
            app.global::<Login>()
                .set_status("登录返回的身份信息不完整".into());
            crate::toast::show(&app, "登录返回的身份信息不完整", false);
        }
        return;
    };
    eprintln!(
        "[login] 已登录 mid {mid}，主账号{}；槽位 {:?}",
        if change.main_logged_in {
            "已指向它"
        } else {
            "未变"
        },
        session.credentials().slots(),
    );
    if let Some(app) = window() {
        crate::toast::show(&app, "登录成功", false);
    }
    // 基线 `Get.back()`：回到打开登录页之前的那一页（从账号管理进来的就回到
    // 那里，先把新账号摆上去）。从登录面板登录的（#702）只关面板，留在发起页。
    crate::accounts::reload();
    let in_panel = window().is_some_and(|app| app.global::<Login>().get_panel_open());
    if in_panel {
        close_panel();
    } else {
        crate::nav::back();
    }
    activate_buvid(&session, mid);
    refresh_user(true);
    crate::mine::account_changed();
    // 从播放区（结束层 / 错误层）点的登录：对当前视频自动重新取流（#888）。
    crate::player::logged_in();
}

/// 激活刚登录账号的 buvid（基线 `Request.buvidActive`，`Accounts.set` 里对
/// 没激活过的账号做一次）。失败只记日志，与基线吞掉异常一致。
fn activate_buvid(session: &Arc<Session>, mid: i64) {
    let Some(rt) = with_state(|s| s.rt.clone()) else {
        return;
    };
    let Some(ctx) = session
        .credentials()
        .account(mid)
        .and_then(|a| bili_api::account_request::web_context(&a))
    else {
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let mut entropy = bili_protocol::risk::SystemEntropy;
        match bili_api::account_request::activate_buvid(&transport, &ctx, &mut entropy).await {
            Ok(()) => eprintln!("[login] buvid 已激活"),
            Err(e) => eprintln!("[login] buvid 激活失败（忽略）：{e}"),
        }
    });
}

/// 按当前主账号摆顶栏：未登录显示「登录」，登录了取用户信息拿头像。
///
/// 用户信息明确说未登录时删掉这个账号（基线 `onLoginMain`）；`after_login`
/// 只决定提示的说法。网络之类的失败不动账号，头像先空着。
pub fn refresh_user(after_login: bool) {
    let Some((rt, session, covers)) =
        with_state(|s| (s.rt.clone(), s.session.clone(), s.covers.clone()))
    else {
        return;
    };
    let main = session.main_account();
    if let Some(app) = window() {
        let ui = app.global::<Login>();
        ui.set_logged_in(main.is_some());
        ui.set_has_accounts(!session.credentials().mids().is_empty());
        ui.set_has_face(false);
    }
    let Some(main) = main else {
        return;
    };
    let Some(mid) = main.mid() else {
        return;
    };
    let Some(ctx) = bili_api::account_request::web_context(&main) else {
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result = bili_api::user::fetch_user_info(&transport, &ctx).await;
        let invalid = match &result {
            Ok(info) => info.is_login == Some(false),
            Err(e) => e.code() == Some(NOT_LOGGED_IN),
        };
        if invalid {
            let _ = slint::invoke_from_event_loop(move || main_invalid(mid, after_login));
            return;
        }
        let face = match result {
            Ok(info) => info.face.unwrap_or_default(),
            Err(e) => {
                eprintln!("[login] 取用户信息失败：{e}");
                return;
            }
        };
        if face.is_empty() {
            return;
        }
        let Some(px) = covers.load(&face).await else {
            return;
        };
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(app) = window() {
                let ui = app.global::<Login>();
                ui.set_face(slint::Image::from_rgba8(px));
                ui.set_has_face(true);
            }
        });
    });
}

/// 主账号 `mid` 的登录已失效（用户信息说未登录）：删掉它，顶栏与「我的」
/// 回到未登录（基线 `onLoginMain` / `MineController._onLogoutMain`）。
/// `after_login` 只决定提示的说法。在 UI 线程调。
pub fn main_invalid(mid: i64, after_login: bool) {
    let Some(session) = with_state(|s| s.session.clone()) else {
        return;
    };
    eprintln!("[login] mid {mid} 的登录已失效，删除该账号");
    let change = session.credentials().remove(mid);
    if let Some(app) = window() {
        let ui = app.global::<Login>();
        ui.set_logged_in(!change.main_logged_out && session.main_account().is_some());
        ui.set_has_accounts(!session.credentials().mids().is_empty());
        crate::accounts::reload();
        ui.set_has_face(false);
        crate::toast::show(
            &app,
            if after_login {
                "登录失败，请检查cookie是否正确，账号未登录"
            } else {
                "登录已失效，请重新登录"
            },
            false,
        );
    }
    crate::mine::account_changed();
}

/// 请求回来的业务码。`-101` 时弹「未登录 / 登录已失效」的统一提示，十秒内
/// 只弹一次（一屏好几个请求会一起失败）。任何线程都能调。
pub fn note_error_code(code: Option<i64>) {
    if code != Some(NOT_LOGGED_IN) {
        return;
    }
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let last = LAST.load(Ordering::Relaxed);
    if now.saturating_sub(last) < 10 {
        return;
    }
    LAST.store(now, Ordering::Relaxed);
    let _ = slint::invoke_from_event_loop(|| {
        if let Some(app) = window() {
            let text = if app.global::<Login>().get_logged_in() {
                "登录已失效，请重新登录"
            } else {
                "账号未登录，请先登录"
            };
            crate::toast::show(&app, text, false);
        }
    });
}

/// 「保存至相册」（#536，基线 `loginByQRCode` 第二个胶囊）：把当前二维码存成
/// PNG。`path` 为 `None` 时弹系统保存对话框（模态）；调试入口
/// `KK_NAV=…:login-save=路径` 直接给路径。二维码还没出来时什么也不做。
pub fn save_qr(path: Option<std::path::PathBuf>) {
    let Some((code, url)) = with_state(|s| (s.shown_code.clone(), s.url.clone())) else {
        return;
    };
    let Some(app) = window() else { return };
    if url.is_empty() {
        return;
    }
    let Some(png) = qr_png(&url) else {
        crate::toast::show(&app, "二维码生成失败", false);
        return;
    };
    let name = qr_file_name(&code);
    let Some(path) = path else {
        let weak = app.as_weak();
        crate::file_dialog::save_bytes(
            "保存二维码",
            &name,
            ("PNG", "png"),
            png,
            move |saved| {
                use crate::file_dialog::Saved;
                let Some(app) = weak.upgrade() else { return };
                let text = match saved {
                    Saved::Done => "已保存".to_owned(),
                    Saved::Cancelled => "取消保存".to_owned(),
                    Saved::Failed(e) => format!("保存失败，{e}"),
                };
                crate::toast::show(&app, &text, false);
            },
        );
        return;
    };
    match std::fs::write(&path, png) {
        Ok(()) => crate::toast::show(&app, "已保存", false),
        Err(e) => crate::toast::show(&app, &format!("保存失败，{e}"), false),
    }
}

/// 保存二维码的文件名（含 `.png`）。基线是
/// `KiliKili_loginQRCode_${authCode.hashCode.toUnsigned(32).toRadixString(16)}`，
/// 基线的字符串哈希没法在 Rust 复刻，换成 FNV-1a 32 位，格式不变。
fn qr_file_name(auth_code: &str) -> String {
    let hash = auth_code.bytes().fold(0x811c_9dc5_u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    });
    format!("KiliKili_loginQRCode_{hash:x}.png")
}

/// 存图用的像素边长：基线 200×200 的白底区域按 3 倍截图。
const QR_PNG_EDGE: u32 = 600;
/// 白边（基线 8px 内边距 × 3）。
const QR_PNG_PAD: u32 = 24;

/// 把链接编成可存盘的 PNG：600×600 白底，二维码按整数倍放大后居中放进
/// 四周 24px 白边以内（整数倍保证每个模块大小一致，扫起来最稳）。
fn qr_png(text: &str) -> Option<Vec<u8>> {
    let qr = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium).ok()?;
    let modules = u32::try_from(qr.size()).ok()?;
    let scale = ((QR_PNG_EDGE - 2 * QR_PNG_PAD) / modules).max(1);
    let edge = (modules * scale + 2 * QR_PNG_PAD).max(QR_PNG_EDGE);
    let offset = (edge - modules * scale) / 2;
    let img = image::RgbaImage::from_fn(edge, edge, |x, y| {
        let inside = |v: u32| v >= offset && v < offset + modules * scale;
        let dark = inside(x)
            && inside(y)
            && i32::try_from((x - offset) / scale)
                .ok()
                .zip(i32::try_from((y - offset) / scale).ok())
                .is_some_and(|(mx, my)| qr.get_module(mx, my));
        if dark {
            image::Rgba([0x21, 0x21, 0x21, 0xFF])
        } else {
            image::Rgba([0xFF, 0xFF, 0xFF, 0xFF])
        }
    });
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

/// 登录请求的客户端标识。设备号每个进程只生成一次（基线 `static final
/// deviceId`，见 `bili_api::login::LoginEnv::device_id`）。
pub(crate) fn login_env(session: &Session) -> bili_api::login::LoginEnv {
    static DEVICE_ID: OnceLock<String> = OnceLock::new();
    let now = chrono::Local::now();
    let device_id = DEVICE_ID.get_or_init(|| {
        bili_protocol::login_ids::device_id(
            &mut bili_protocol::risk::SystemEntropy,
            now.timestamp(),
            now.offset().local_minus_utc(),
        )
    });
    bili_api::defaults::login_env(&session.device_buvid(), device_id, now.timestamp_millis())
}

/// 把链接编成二维码位图：每个模块一个像素，深色照基线的 `black87`
/// 叠在白底上的颜色，不带静区（界面四周留白）。编不出来（链接超长）时返回 `None`。
/// 「保存为图片」卡片的二维码（#659）也用它。
pub(crate) fn qr_pixels(text: &str) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    let qr = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium).ok()?;
    let size = qr.size();
    let edge = u32::try_from(size).ok()?;
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(edge, edge);
    let dark = Rgba8Pixel::new(0x21, 0x21, 0x21, 0xFF);
    let light = Rgba8Pixel::new(0xFF, 0xFF, 0xFF, 0xFF);
    for (i, px) in buf.make_mut_slice().iter_mut().enumerate() {
        let i = i32::try_from(i).ok()?;
        *px = if qr.get_module(i % size, i / size) {
            dark
        } else {
            light
        };
    }
    Some(buf)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn qr_bitmap_is_square_with_finder_corners() {
        let url = "https://passport.bilibili.com/x/passport-tv-login/h5/qrcode/auth?auth_code=0123";
        let px = qr_pixels(url).unwrap();
        assert_eq!(px.width(), px.height());
        // 左上角是定位图形的深色外框。
        assert_eq!(px.as_slice()[0].r, 0x21);
        // 定位图形外框内侧一圈是浅色。
        let w = px.width() as usize;
        assert_eq!(px.as_slice()[w + 1].r, 0xFF);
    }

    #[test]
    fn qr_png_is_600_square_with_white_border() {
        let url = "https://passport.bilibili.com/x/passport-tv-login/h5/qrcode/auth?auth_code=0123";
        let png = qr_png(url).unwrap();
        let img = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!((img.width(), img.height()), (600, 600));
        // 白边。
        assert_eq!(img.get_pixel(10, 10).0[0], 0xFF);
        // 沿对角线第一个深色像素是定位图形的左上角，落在白边以内不远处。
        let first_dark = (0..600).find(|&x| img.get_pixel(x, x).0[0] != 0xFF);
        assert!(first_dark.is_some_and(|x| (24..60).contains(&x)));
    }

    #[test]
    fn qr_file_name_is_stable_and_differs_per_code() {
        let a = qr_file_name("abc");
        assert_eq!(a, qr_file_name("abc"));
        assert_ne!(a, qr_file_name("abd"));
        assert!(a.starts_with("KiliKili_loginQRCode_") && a.ends_with(".png"));
        // FNV-1a 32 位的已知值：空串是偏移基数。
        assert_eq!(qr_file_name(""), "KiliKili_loginQRCode_811c9dc5.png");
    }
}
