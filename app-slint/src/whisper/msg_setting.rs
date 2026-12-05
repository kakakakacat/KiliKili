//! 消息设置页（#559，EPIC #354 模块 8），页号 [`PAGE`]。
//!
//! 对应 Flutter `WhisperSettingsPage` / `WhisperSettingsController` /
//! `ImSettingsItem`。取数与写回在 `bili_api::grpc_im`（`get_settings` 带回整条
//! 响应字节，`set_settings` 只把改的那一项发回去，#276；trailing 文字也在那里
//! 算好），一行画成哪种、跳转项点下去去哪在 `bili_domain::msg_setting`。
//!
//! - **入口**：消息页「⋮」菜单的「消息设置」（全部）、回复我的 / @我 / 收到的赞
//!   右上角的设置按钮（各自的 `ImSettingType`）。子设置页同一个组件，压栈记
//!   `ImSettingType`；返回到设置页时重取（基线子页返回后父页 `queryData`）。
//! - **取数**：取数中空白，失败显示原因与「重试」。
//! - **改一项**：开关点整行、选择点没选中的那个、弹窗选择点没选中的那个；
//!   等服务端回，成功后重取一次（基线去掉了乐观更新），失败提示服务端的话。
//! - **跳转**：子设置页、弹窗选择、黑名单页（[`crate::blacklist`]）、消息屏蔽词页
//!   （[`super::keyword_block`]）、http 用系统浏览器开（基线是应用内网页），
//!   其余把 url 原样提示出来。
//!
//! 调试：`KK_NAV=…:whisper-msg-setting=<ImSettingType>` 打开，
//! `whisper-msg-setting-tap=n` 点第 n 行，`whisper-msg-setting-pick=n.k` 点第 n 行的
//! 第 k 个选项，`whisper-msg-setting-window=k` 点弹窗选择第 k 项。

use std::cell::RefCell;
use std::sync::Arc;

use bili_api::grpc_im::ImSettingsSnapshot;
use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::error::DomainError;
use bili_domain::im::ImSetting;
use bili_domain::msg_setting::{self as rules, RedirectTap, SettingRowKind};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::session::Session;
use crate::{AppWindow, MsgSetting, MsgSettingRow};

/// 消息设置页的页号（`app.slint` 的 `page`）。
pub const PAGE: i32 = 63;

enum Phase {
    Loading,
    Ready(ImSettingsSnapshot),
    Failed(String),
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    setting_type: i32,
    /// 换页 / 重取时加一，丢掉晚到的结果。
    generation: u64,
    phase: Phase,
    /// 弹窗选择开着时是第几行。
    window_row: Option<usize>,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

/// 接到窗口上（`whisper::install` 调）。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, session: Arc<Session>) {
    let ui = app.global::<MsgSetting>();
    ui.on_tap(|i| tap(index(i)));
    ui.on_pick(|i, k| pick(index(i), index(k)));
    ui.on_window_pick(|k| window_pick(index(k)));
    ui.on_window_close(|| {
        close_top();
    });
    ui.on_retry(|| load(false));
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        session,
        setting_type: 0,
        generation: 0,
        phase: Phase::Loading,
        window_row: None,
    }));
}

fn index(i: i32) -> usize {
    usize::try_from(i).unwrap_or(usize::MAX)
}

// ------------------------------------------------------------------ 打开

/// 打开某种设置（压栈）。
pub fn open(setting_type: i32) {
    with_state(|s| s.setting_type = setting_type);
    load(false);
    crate::nav::open_msg_setting(setting_type);
}

/// 返回到设置页：同一种就留着现有内容静默重取（基线子页返回后父页重拉，
/// 让 trailing 文字对齐），否则从头取。
pub fn restore(setting_type: i32) {
    let same = with_state(|s| {
        let same = s.setting_type == setting_type;
        s.setting_type = setting_type;
        same
    })
    .unwrap_or(false);
    load(same);
}

/// 关弹窗选择；开着才算数（返回键用）。
pub fn close_top() -> bool {
    with_state(|s| {
        let open = s.window_row.take().is_some();
        if open {
            publish(s);
        }
        open
    })
    .unwrap_or(false)
}

// ------------------------------------------------------------------ 取数

/// 取一次。`quiet` 为真时保留现有内容（写成功后、返回时），否则先清空。
fn load(quiet: bool) {
    let Some((rt, session, setting_type, generation)) = with_state(|s| {
        s.generation += 1;
        s.window_row = None;
        if !quiet || !matches!(s.phase, Phase::Ready(_)) {
            s.phase = Phase::Loading;
        }
        publish(s);
        (
            s.rt.clone(),
            s.session.clone(),
            s.setting_type,
            s.generation,
        )
    }) else {
        return;
    };
    rt.spawn(async move {
        let anon = session.get().await;
        let ctx = session.grpc_context(&anon);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result = bili_api::grpc_im::get_settings(&transport, &ctx, setting_type).await;
        let _ = slint::invoke_from_event_loop(move || {
            with_state(|s| {
                if s.generation != generation {
                    return;
                }
                s.phase = match result {
                    Ok(snapshot) => Phase::Ready(snapshot),
                    Err(e) => {
                        crate::login::note_error_code(e.code());
                        Phase::Failed(e.detail().to_owned())
                    }
                };
                publish(s);
            });
        });
    });
}

// ------------------------------------------------------------------ 摆

fn row(item: &ImSetting) -> MsgSettingRow {
    let kind = match rules::row_kind(item) {
        SettingRowKind::Switch => 0,
        SettingRowKind::Redirect => 1,
        SettingRowKind::Select => 2,
        SettingRowKind::Empty => 3,
    };
    let options: Vec<SharedString> = item
        .options
        .iter()
        .map(|o| o.title.clone().unwrap_or_default().into())
        .collect();
    let selected = (0..item.options.len())
        .find(|i| rules::option_selected(item.selected_index, *i))
        .and_then(|i| i32::try_from(i).ok())
        .unwrap_or(-1);
    MsgSettingRow {
        kind,
        title: item.title.clone().unwrap_or_default().into(),
        subtitle: item.subtitle.clone().unwrap_or_default().into(),
        on: item.switch_on.unwrap_or(false),
        trailing: item
            .redirect
            .as_ref()
            .and_then(|r| r.trailing_text.clone())
            .unwrap_or_default()
            .into(),
        options: ModelRc::new(VecModel::from(options)),
        selected,
    }
}

fn publish(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<MsgSetting>();
    let (code, error, rows) = match &s.phase {
        Phase::Loading => (0, "", Vec::new()),
        Phase::Ready(snap) => {
            ui.set_title(snap.page.page_title.clone().into());
            (1, "", snap.page.settings.iter().map(row).collect())
        }
        Phase::Failed(e) => (2, e.as_str(), Vec::new()),
    };
    if !matches!(s.phase, Phase::Ready(_)) {
        // 基线标题来自响应，没取到时为空。
        ui.set_title(SharedString::new());
    }
    ui.set_phase(code);
    ui.set_error(error.into());
    ui.set_rows(ModelRc::new(VecModel::from(rows)));
    let window = s
        .window_row
        .and_then(|i| item(s, i))
        .and_then(|it| it.redirect.as_ref());
    ui.set_window_shown(window.is_some());
    if let Some(r) = window {
        let options: Vec<SharedString> = r
            .window_options
            .iter()
            .map(|o| o.title.clone().unwrap_or_default().into())
            .collect();
        ui.set_window_options(ModelRc::new(VecModel::from(options)));
        ui.set_window_selected(r.window_selected_index.unwrap_or(-1));
    }
}

fn item(s: &State, i: usize) -> Option<&ImSetting> {
    match &s.phase {
        Phase::Ready(snap) => snap.page.settings.get(i),
        _ => None,
    }
}

// ------------------------------------------------------------------ 点

fn tap(i: usize) {
    let Some((kind, key, on, target)) = with_state(|s| {
        item(s, i).map(|it| {
            (
                rules::row_kind(it),
                it.key,
                it.switch_on.unwrap_or(false),
                rules::redirect_tap(it),
            )
        })
    })
    .flatten() else {
        return;
    };
    match kind {
        SettingRowKind::Switch => set(key, Some(!on), None),
        SettingRowKind::Redirect => redirect(i, target),
        SettingRowKind::Select | SettingRowKind::Empty => {}
    }
}

fn redirect(i: usize, target: RedirectTap) {
    match target {
        RedirectTap::SubPage(t) => open(t),
        RedirectTap::WindowSelect => {
            with_state(|s| {
                s.window_row = Some(i);
                publish(s);
            });
        }
        RedirectTap::Blacklist => crate::blacklist::open(),
        RedirectTap::KeywordBlock => super::keyword_block::open(),
        RedirectTap::Web(url) => {
            if let Err(e) = webbrowser::open(&url) {
                eprintln!("[msg-setting] 打不开浏览器：{e}");
                toast(&url);
            }
        }
        RedirectTap::Toast(url) => toast(&url),
        RedirectTap::None => {}
    }
}

fn pick(i: usize, k: usize) {
    let Some((key, value)) = with_state(|s| {
        let it = item(s, i)?;
        Some((it.key, rules::select_value(it, k)?))
    })
    .flatten() else {
        return;
    };
    set(key, None, Some(value));
}

fn window_pick(k: usize) {
    let Some((key, value)) = with_state(|s| {
        let it = item(s, s.window_row?)?;
        let value = rules::window_select_value(it.redirect.as_ref()?, k)?;
        let key = it.key;
        s.window_row = None;
        publish(s);
        Some((key, value))
    })
    .flatten() else {
        return;
    };
    set(key, None, Some(value));
}

/// 改一项并写回；成功后静默重取，失败提示服务端的话。
fn set(key: i32, switch_on: Option<bool>, selected_value: Option<i32>) {
    let Some((rt, session, raw, generation)) = with_state(|s| match &s.phase {
        Phase::Ready(snap) => Some((
            s.rt.clone(),
            s.session.clone(),
            snap.raw.clone(),
            s.generation,
        )),
        _ => None,
    })
    .flatten() else {
        return;
    };
    rt.spawn(async move {
        let anon = session.get().await;
        let ctx = session.grpc_context(&anon);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result: Result<(), DomainError> =
            bili_api::grpc_im::set_settings(&transport, &ctx, &raw, key, switch_on, selected_value)
                .await;
        let _ = slint::invoke_from_event_loop(move || {
            let current = with_state(|s| s.generation == generation).unwrap_or(false);
            match result {
                Ok(()) if current => load(true),
                Ok(()) => {}
                Err(e) => {
                    crate::login::note_error_code(e.code());
                    toast(e.detail());
                }
            }
        });
    });
}

fn toast(text: &str) {
    if let Some(app) = with_state(|s| s.window.upgrade()).flatten() {
        crate::toast::show(&app, text, false);
    }
}

// ------------------------------------------------------------------ 调试

/// `KK_NAV` 的 `whisper-msg-setting…` 动作（`rest` 已去掉 `whisper-msg-setting`）。
pub fn debug_run(rest: &str) {
    let num = |v: &str| v.parse::<usize>().ok();
    if let Some(v) = rest.strip_prefix("-tap=").and_then(num) {
        tap(v);
    } else if let Some(v) = rest.strip_prefix("-window=").and_then(num) {
        window_pick(v);
    } else if let Some((n, k)) = rest
        .strip_prefix("-pick=")
        .and_then(|v| v.split_once('.'))
        .and_then(|(n, k)| Some((num(n)?, num(k)?)))
    {
        pick(n, k);
    } else if let Some(t) = rest.strip_prefix('=').and_then(|v| v.parse::<i32>().ok()) {
        open(t);
    } else {
        eprintln!("[msg-setting] 不认识的调试动作：whisper-msg-setting{rest}");
    }
}
