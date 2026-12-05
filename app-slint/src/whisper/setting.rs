//! 私信会话设置页「聊天设置」（#558，EPIC #354 模块 8），页号 [`PAGE`]。
//!
//! 对应 Flutter `WhisperLinkSettingPage` / `WhisperLinkSettingController`。
//! 接口都在 Rust：对方资料、会话设置、免打扰的读写在 `bili_api::msg`
//! （`api.vc`、主账号、带 csrf），置顶状态与置顶在 `bili_api::grpc_im`
//! （`session_update` / `pin_session` / `unpin_session`），拉黑沿用空间页的
//! `relation/modify`（[`crate::space_action::relation_mod`]），举报沿用空间页的
//! 举报面板（[`crate::space_action::open_report`]）。各开关显示成什么、点了
//! 发什么、要不要先确认、成功后怎么改在 `bili_domain::im_setting`。
//!
//! - **入口**：私信详情右上角的设置按钮（#556）。压栈记对方 mid，返回到
//!   别人的设置页时重取。
//! - **取数**：资料、会话设置、免打扰、置顶四路同时取，各段独立显示：取数中
//!   不显示，失败显示原因、点了重取（基线 `_errWidget`）。置顶取不到时当未
//!   置顶（基线同）。免打扰与「加入黑名单」只在会话设置取到后显示（基线
//!   摆在同一段里）。
//! - **写**：失败提示服务端的话，成功只改开关（不提示，基线同）。关推送、
//!   拉黑先确认；开推送、解除拉黑直接发。
//!
//! 与基线不同：头像不画挂件与认证角标；没有「关注」（基线这一页就没有，
//! issue 范围里写了，按基线不加，见 PR）。
//!
//! 调试：`KK_NAV=…:whisper-setting=<mid>` 打开和某人的设置，
//! `whisper-setting-push|-pin|-mute|-block|-report|-user` 点对应一行，
//! `whisper-setting-ok` 点确认框的「确认」。

use std::cell::RefCell;
use std::sync::Arc;

use bili_api::http::{RequestContext, TransportConfig};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::im_setting::{self as rules, Toggle};
use bili_domain::msg::{ImUserInfo, MsgDndSetting, SessionSs};
use slint::{ComponentHandle, Image, Weak};
use tokio::runtime::Handle;

use crate::covers::{Covers, Pixels};
use crate::session::Session;
use crate::{AppWindow, WhisperSetting};

/// 私信会话设置的页号（`app.slint` 的 `page`）。
pub const PAGE: i32 = 62;

/// 一段取数的状态（同 `whisper_setting.slint` 的 `*-phase`）。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Phase<T> {
    Loading,
    Ready(T),
    Failed(String),
}

impl<T> Phase<T> {
    fn ready(&self) -> Option<&T> {
        match self {
            Self::Ready(v) => Some(v),
            _ => None,
        }
    }

    fn ready_mut(&mut self) -> Option<&mut T> {
        match self {
            Self::Ready(v) => Some(v),
            _ => None,
        }
    }

    fn code(&self, shown: bool) -> i32 {
        match self {
            Self::Ready(_) if shown => 1,
            Self::Failed(_) => 2,
            _ => 0,
        }
    }

    fn error(&self) -> &str {
        match self {
            Self::Failed(e) => e,
            _ => "",
        }
    }
}

/// 确认框确认后要发的写操作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pending {
    Push(i64),
    Block(i64),
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    covers: Arc<Covers>,
    talker: i64,
    /// 换人时加一，丢掉上一个人的晚到结果。
    generation: u64,
    user: Phase<Vec<ImUserInfo>>,
    ss: Phase<SessionSs>,
    dnd: Phase<Vec<MsgDndSetting>>,
    pinned: bool,
    confirm: Option<Pending>,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

/// 接到窗口上（`whisper::install` 调）。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let ui = app.global::<WhisperSetting>();
    ui.on_user_clicked(user_clicked);
    ui.on_retry(retry);
    ui.on_toggle_push(toggle_push);
    ui.on_toggle_pin(toggle_pin);
    ui.on_toggle_mute(toggle_mute);
    ui.on_toggle_block(toggle_block);
    ui.on_report(report);
    ui.on_confirm_accept(confirm_accept);
    ui.on_confirm_cancel(|| {
        close_confirm();
    });
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        session,
        covers,
        talker: 0,
        generation: 0,
        user: Phase::Loading,
        ss: Phase::Loading,
        dnd: Phase::Loading,
        pinned: false,
        confirm: None,
    }));
}

// ------------------------------------------------------------------ 打开

/// 打开和某人的会话设置（压栈）。
pub fn open(talker: i64) {
    show(talker);
    crate::nav::open_chat_setting(talker);
}

/// 返回到设置页：还是同一个人就原样留着，否则重取。
pub fn restore(talker: i64) {
    if with_state(|s| s.talker != talker).unwrap_or(false) {
        show(talker);
    }
}

fn show(talker: i64) {
    with_state(|s| {
        s.talker = talker;
        s.generation += 1;
        s.user = Phase::Loading;
        s.ss = Phase::Loading;
        s.dnd = Phase::Loading;
        s.pinned = false;
        s.confirm = None;
        if let Some(app) = s.window.upgrade() {
            app.global::<WhisperSetting>().set_face(Image::default());
        }
        publish(s);
    });
    load_user();
    load_ss();
    load_dnd();
    load_pinned();
}

fn retry(part: i32) {
    match part {
        0 => load_user(),
        1 => load_ss(),
        _ => load_dnd(),
    }
}

// ------------------------------------------------------------------ 取数

/// `api.vc` 的读写都要 csrf（基线 `RustMsg._csrf`，不带回 -111）。
fn vc_with_csrf(session: &Session) -> Result<(RequestContext, String), DomainError> {
    let ctx = super::vc_context(session)?;
    let csrf = ctx
        .csrf
        .as_ref()
        .map(|c| c.expose().clone())
        .ok_or_else(|| DomainError::new(ErrorKind::Auth, "未登录"))?;
    Ok((ctx, csrf))
}

fn own_mid(session: &Session) -> Result<i64, DomainError> {
    session
        .main_account()
        .and_then(|a| a.mid())
        .ok_or_else(|| DomainError::new(ErrorKind::Auth, "账号未登录"))
}

/// 在后台跑 `f`，回到 UI 线程后（还是同一个人时）交给 `done`。
fn spawn<T, F, Fut>(f: F, done: impl FnOnce(&mut State, T) + Send + 'static)
where
    T: Send + 'static,
    F: FnOnce(Arc<Session>, i64) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = T> + Send,
{
    let Some((rt, session, talker, generation)) =
        with_state(|s| (s.rt.clone(), s.session.clone(), s.talker, s.generation))
    else {
        return;
    };
    rt.spawn(async move {
        let result = f(session, talker).await;
        let _ = slint::invoke_from_event_loop(move || {
            with_state(|s| {
                if s.generation == generation {
                    done(s, result);
                }
            });
        });
    });
}

fn failed<T>(e: &DomainError) -> Phase<T> {
    crate::login::note_error_code(e.code());
    Phase::Failed(e.detail().to_owned())
}

fn load_user() {
    with_state(|s| {
        s.user = Phase::Loading;
        publish(s);
    });
    spawn(
        |session, talker| async move {
            let (ctx, csrf) = vc_with_csrf(&session)?;
            let transport = ReqwestTransport::new(TransportConfig::default());
            bili_api::msg::fetch_im_user_infos(&transport, &ctx, &talker.to_string(), &csrf).await
        },
        |s, result| {
            s.user = match result {
                Ok(users) => Phase::Ready(users),
                Err(e) => failed(&e),
            };
            publish(s);
            load_face(s);
        },
    );
}

fn load_face(s: &State) {
    let url = s
        .user
        .ready()
        .and_then(|u| u.first())
        .map(|u| super::thumb(u.face.as_deref()))
        .unwrap_or_default();
    if url.is_empty() {
        return;
    }
    if let Some(px) = s.covers.cached(&url) {
        put_face(s, px);
        return;
    }
    let (covers, generation) = (s.covers.clone(), s.generation);
    s.rt.spawn(async move {
        if let Some(px) = covers.load(&url).await {
            let _ = slint::invoke_from_event_loop(move || {
                with_state(|s| {
                    if s.generation == generation {
                        put_face(s, px);
                    }
                });
            });
        }
    });
}

fn put_face(s: &State, px: Pixels) {
    if let Some(app) = s.window.upgrade() {
        app.global::<WhisperSetting>()
            .set_face(Image::from_rgba8(px));
    }
}

fn load_ss() {
    with_state(|s| {
        s.ss = Phase::Loading;
        publish(s);
    });
    spawn(
        |session, talker| async move {
            let (ctx, csrf) = vc_with_csrf(&session)?;
            let transport = ReqwestTransport::new(TransportConfig::default());
            bili_api::msg::fetch_session_ss(&transport, &ctx, talker, &csrf).await
        },
        |s, result| {
            s.ss = match result {
                Ok(ss) => Phase::Ready(ss),
                Err(e) => failed(&e),
            };
            publish(s);
        },
    );
}

fn load_dnd() {
    with_state(|s| {
        s.dnd = Phase::Loading;
        publish(s);
    });
    spawn(
        |session, talker| async move {
            let (ctx, csrf) = vc_with_csrf(&session)?;
            let own = own_mid(&session)?;
            let transport = ReqwestTransport::new(TransportConfig::default());
            bili_api::msg::fetch_msg_dnd(&transport, &ctx, own, &talker.to_string(), &csrf).await
        },
        |s, result| {
            s.dnd = match result {
                Ok(dnd) => Phase::Ready(dnd),
                Err(e) => failed(&e),
            };
            publish(s);
        },
    );
}

/// 置顶状态（基线 `getIsPinned`）：查不到会话或失败都保持未置顶。
fn load_pinned() {
    spawn(
        |session, talker| async move {
            let anon = session.get().await;
            let ctx = session.grpc_context(&anon);
            let transport = ReqwestTransport::new(TransportConfig::default());
            bili_api::grpc_im::session_update(&transport, &ctx, talker).await
        },
        |s, result| {
            if let Ok(found) = result {
                s.pinned = found.is_some_and(|x| x.is_pinned);
                publish(s);
            }
        },
    );
}

// ------------------------------------------------------------------ 摆

fn publish(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<WhisperSetting>();
    let user = s.user.ready().and_then(|u| u.first());
    ui.set_user_phase(s.user.code(user.is_some()));
    ui.set_user_error(s.user.error().into());
    if let Some(u) = user {
        ui.set_name(u.name.clone().unwrap_or_default().into());
        ui.set_name_vip(rules::name_vip_colored(u));
        ui.set_subtitle(rules::user_subtitle(u).into());
    }
    ui.set_ss_phase(s.ss.code(true));
    ui.set_ss_error(s.ss.error().into());
    if let Some(ss) = s.ss.ready() {
        ui.set_push_shown(rules::push_shown(ss));
        ui.set_push_on(rules::push_on(ss));
        ui.set_blocked(rules::blocked(ss));
    }
    ui.set_pinned(s.pinned);
    let muted = s.dnd.ready().and_then(|d| rules::muted(d));
    ui.set_dnd_phase(s.dnd.code(muted.is_some()));
    ui.set_dnd_error(s.dnd.error().into());
    ui.set_muted(muted.unwrap_or(false));
    let (title, text) = match s.confirm {
        Some(Pending::Push(_)) => (
            "确认关闭内容推送吗？",
            "若关闭此开关，你将不再收到该账号的图文消息与稿件推送，但通知类消息不受影响",
        ),
        Some(Pending::Block(_)) => (
            "确认拉黑该用户",
            "加入黑名单后，将自动解除关注关系和对该用户的合集订阅关系，禁止该用户与我互动或查看我的空间",
        ),
        None => ("", ""),
    };
    ui.set_confirm_title(title.into());
    ui.set_confirm_text(text.into());
}

// ------------------------------------------------------------------ 点

fn user_clicked() {
    let mid = with_state(|s| s.user.ready().and_then(|u| u.first()).and_then(|u| u.mid)).flatten();
    if let Some(mid) = mid {
        crate::nav::open_space(mid);
    }
}

fn report() {
    let Some((talker, name)) = with_state(|s| {
        let name = s
            .user
            .ready()
            .and_then(|u| u.first())
            .and_then(|u| u.name.clone());
        (s.talker, name.unwrap_or_default())
    }) else {
        return;
    };
    crate::space_action::open_report(talker, name);
}

/// 写失败：提示服务端的话（基线 `res.toast()`）。在 `with_state` 里调，
/// 所以窗口从 `s` 取，不能再借一次状态。
fn write_failed(s: &State, e: &DomainError) {
    crate::login::note_error_code(e.code());
    if let Some(app) = s.window.upgrade() {
        crate::toast::show(&app, e.detail(), false);
    }
}

fn toggle_push() {
    let Some(t) = with_state(|s| s.ss.ready().map(rules::push_toggle)).flatten() else {
        return;
    };
    ask_or_run(t, Pending::Push(t.value));
}

fn toggle_block() {
    let Some(t) = with_state(|s| s.ss.ready().map(rules::block_toggle)).flatten() else {
        return;
    };
    ask_or_run(t, Pending::Block(t.value));
}

fn ask_or_run(t: Toggle, pending: Pending) {
    if t.confirm {
        with_state(|s| {
            s.confirm = Some(pending);
            publish(s);
        });
    } else {
        run(pending);
    }
}

/// 关确认框；开着才算数（返回键用）。
pub fn close_confirm() -> bool {
    with_state(|s| {
        let open = s.confirm.take().is_some();
        if open {
            publish(s);
        }
        open
    })
    .unwrap_or(false)
}

fn confirm_accept() {
    let pending = with_state(|s| {
        let p = s.confirm.take();
        publish(s);
        p
    })
    .flatten();
    if let Some(p) = pending {
        run(p);
    }
}

fn run(pending: Pending) {
    match pending {
        Pending::Push(setting) => spawn(
            move |session, talker| async move {
                let ctx = super::vc_context(&session)?;
                let transport = ReqwestTransport::new(TransportConfig::default());
                bili_api::msg::set_push_ss(&transport, &ctx, setting, talker).await
            },
            move |s, result: Result<(), DomainError>| match result {
                Ok(()) => {
                    if let Some(ss) = s.ss.ready_mut() {
                        rules::apply_push(ss, setting);
                    }
                    publish(s);
                }
                Err(e) => write_failed(s, &e),
            },
        ),
        Pending::Block(act) => spawn(
            move |session, talker| async move {
                crate::space_action::relation_mod(&session, talker, act).await
            },
            move |s, result| match result {
                Ok(()) => {
                    if let Some(ss) = s.ss.ready_mut() {
                        rules::apply_block(ss, act);
                    }
                    publish(s);
                }
                Err(e) => write_failed(s, &e),
            },
        ),
    }
}

fn toggle_pin() {
    let Some(pinned) = with_state(|s| s.pinned) else {
        return;
    };
    spawn(
        move |session, talker| async move {
            let anon = session.get().await;
            let ctx = session.grpc_context(&anon);
            let transport = ReqwestTransport::new(TransportConfig::default());
            if pinned {
                bili_api::grpc_im::unpin_session(&transport, &ctx, talker).await
            } else {
                bili_api::grpc_im::pin_session(&transport, &ctx, talker).await
            }
        },
        move |s, result| match result {
            Ok(()) => {
                s.pinned = !pinned;
                publish(s);
            }
            Err(e) => write_failed(s, &e),
        },
    );
}

fn toggle_mute() {
    let Some(muted) = with_state(|s| s.dnd.ready().and_then(|d| rules::muted(d))).flatten() else {
        return;
    };
    let setting = rules::mute_setting(muted);
    spawn(
        move |session, talker| async move {
            let ctx = super::vc_context(&session)?;
            let own = own_mid(&session)?;
            let transport = ReqwestTransport::new(TransportConfig::default());
            bili_api::msg::set_msg_dnd(&transport, &ctx, own, setting, talker).await
        },
        move |s, result| match result {
            Ok(()) => {
                if let Some(d) = s.dnd.ready_mut() {
                    rules::apply_mute(d, setting);
                }
                publish(s);
            }
            Err(e) => write_failed(s, &e),
        },
    );
}

// ------------------------------------------------------------------ 调试

/// `KK_NAV` 的 `whisper-setting…` 动作（`rest` 已去掉 `whisper-setting`）。
pub fn debug_run(rest: &str) {
    match rest {
        "-push" => toggle_push(),
        "-pin" => toggle_pin(),
        "-mute" => toggle_mute(),
        "-block" => toggle_block(),
        "-report" => report(),
        "-user" => user_clicked(),
        "-ok" => confirm_accept(),
        _ => match rest.strip_prefix('=').and_then(|v| v.parse::<i64>().ok()) {
            Some(mid) => open(mid),
            None => eprintln!("[whisper-setting] 不认识的调试动作：whisper-setting{rest}"),
        },
    }
}
