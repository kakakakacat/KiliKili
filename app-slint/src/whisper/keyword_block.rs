//! 私信关键词屏蔽页「消息屏蔽词」（#559，EPIC #354 模块 8），页号 [`PAGE`]。
//!
//! 对应 Flutter `WhisperBlockPage` / `WhisperBlockController`。列表、加、删在
//! `bili_api::grpc_im`（`keyword_blocking_list` / `_add` / `_delete`；加失败不自动
//! 重试，ADR-013），输入框截断、计数、成功后列表怎么改在
//! `bili_domain::msg_setting`。
//!
//! - **入口**：消息设置页里标题为「消息屏蔽词」的那一项（[`super::msg_setting`]）。
//!   每次打开都重取。
//! - **列表**：点一个词先确认「删除屏蔽词？」，成功就地移除、提示「删除成功」；
//!   右上「已加 / 上限」只在服务端给了上限时显示。空时插图 + 「添加」。
//! - **添加**：底部面板里的输入框，最多 `min(char_limit, 20)` 个字，空串不发；
//!   成功关面板、追加到末尾、提示「添加成功」，失败提示服务端的话、面板留着。
//!
//! 调试：`KK_NAV=…:whisper-keyword` 打开，`whisper-keyword-add` 弹输入面板，
//! `whisper-keyword-add=<词>` 直接添加，`whisper-keyword-remove=n` 点第 n 个词，
//! `whisper-keyword-ok` 点确认框的「确认」。

use std::cell::RefCell;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::error::DomainError;
use bili_domain::msg_setting as rules;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::session::Session;
use crate::{AppWindow, KeywordBlock};

/// 屏蔽词页的页号（`app.slint` 的 `page`）。
pub const PAGE: i32 = 65;

enum Phase {
    Loading,
    Ready,
    Failed(String),
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    generation: u64,
    phase: Phase,
    keywords: Vec<String>,
    list_limit: Option<i32>,
    char_limit: Option<i32>,
    /// 删除确认框开着时是哪个词。
    confirm: Option<String>,
    prompt_shown: bool,
    prompt_text: String,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

/// 接到窗口上（`whisper::install` 调）。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, session: Arc<Session>) {
    let ui = app.global::<KeywordBlock>();
    ui.on_remove(|i| remove(usize::try_from(i).unwrap_or(usize::MAX)));
    ui.on_add(show_prompt);
    ui.on_prompt_edited(|t| prompt_edited(t.as_str()));
    ui.on_prompt_accept(prompt_accept);
    ui.on_prompt_cancel(|| {
        close_top();
    });
    ui.on_confirm_accept(confirm_accept);
    ui.on_confirm_cancel(|| {
        close_top();
    });
    ui.on_retry(load);
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        session,
        generation: 0,
        phase: Phase::Loading,
        keywords: Vec::new(),
        list_limit: None,
        char_limit: None,
        confirm: None,
        prompt_shown: false,
        prompt_text: String::new(),
    }));
}

/// 打开屏蔽词页（压栈）。
pub fn open() {
    with_state(|s| {
        s.confirm = None;
        s.prompt_shown = false;
    });
    load();
    if let Some(app) = window() {
        app.invoke_open_page(PAGE);
    }
}

/// 关确认框或输入面板；开着才算数（返回键用）。
pub fn close_top() -> bool {
    with_state(|s| {
        let open = s.confirm.take().is_some() || std::mem::take(&mut s.prompt_shown);
        if open {
            publish(s);
        }
        open
    })
    .unwrap_or(false)
}

fn window() -> Option<AppWindow> {
    with_state(|s| s.window.upgrade()).flatten()
}

fn toast(s: &State, text: &str) {
    if let Some(app) = s.window.upgrade() {
        crate::toast::show(&app, text, false);
    }
}

// ------------------------------------------------------------------ 取数

fn load() {
    let Some((rt, session, generation)) = with_state(|s| {
        s.generation += 1;
        s.phase = Phase::Loading;
        publish(s);
        (s.rt.clone(), s.session.clone(), s.generation)
    }) else {
        return;
    };
    rt.spawn(async move {
        let anon = session.get().await;
        let ctx = session.grpc_context(&anon);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result = bili_api::grpc_im::keyword_blocking_list(&transport, &ctx).await;
        let _ = slint::invoke_from_event_loop(move || {
            with_state(|s| {
                if s.generation != generation {
                    return;
                }
                match result {
                    Ok(list) => {
                        s.keywords = list.keywords;
                        s.list_limit = list.list_limit;
                        s.char_limit = list.char_limit;
                        s.phase = Phase::Ready;
                    }
                    Err(e) => {
                        crate::login::note_error_code(e.code());
                        s.phase = Phase::Failed(e.detail().to_owned());
                    }
                }
                publish(s);
            });
        });
    });
}

// ------------------------------------------------------------------ 摆

fn publish(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<KeywordBlock>();
    let (code, error) = match &s.phase {
        Phase::Loading => (0, ""),
        Phase::Ready => (1, ""),
        Phase::Failed(e) => (2, e.as_str()),
    };
    ui.set_phase(code);
    ui.set_error(error.into());
    let words: Vec<SharedString> = s.keywords.iter().map(SharedString::from).collect();
    ui.set_keywords(ModelRc::new(VecModel::from(words)));
    ui.set_count_text(
        rules::keyword_count_text(s.keywords.len(), s.list_limit)
            .unwrap_or_default()
            .into(),
    );
    ui.set_confirm_shown(s.confirm.is_some());
    ui.set_prompt_shown(s.prompt_shown);
    publish_prompt(s);
}

fn publish_prompt(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<KeywordBlock>();
    if ui.get_prompt_text().as_str() != s.prompt_text {
        ui.set_prompt_text(s.prompt_text.as_str().into());
    }
    ui.set_prompt_counter(
        rules::keyword_counter(&s.prompt_text, s.char_limit)
            .unwrap_or_default()
            .into(),
    );
}

// ------------------------------------------------------------------ 删

fn remove(i: usize) {
    with_state(|s| {
        if let Some(k) = s.keywords.get(i).cloned() {
            s.confirm = Some(k);
            publish(s);
        }
    });
}

fn confirm_accept() {
    let Some((rt, session, keyword)) = with_state(|s| {
        let k = s.confirm.take()?;
        publish(s);
        Some((s.rt.clone(), s.session.clone(), k))
    })
    .flatten() else {
        return;
    };
    rt.spawn(async move {
        let anon = session.get().await;
        let ctx = session.grpc_context(&anon);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result = bili_api::grpc_im::keyword_blocking_delete(&transport, &ctx, &keyword).await;
        let _ = slint::invoke_from_event_loop(move || {
            with_state(|s| match result {
                Ok(()) => {
                    rules::apply_remove(&mut s.keywords, &keyword);
                    publish(s);
                    toast(s, "删除成功");
                }
                Err(e) => write_failed(s, &e),
            });
        });
    });
}

// ------------------------------------------------------------------ 加

fn show_prompt() {
    with_state(|s| {
        s.prompt_shown = true;
        s.prompt_text.clear();
        publish(s);
    });
}

fn prompt_edited(text: &str) {
    with_state(|s| {
        s.prompt_text = rules::clip_keyword(text, s.char_limit);
        publish_prompt(s);
    });
}

fn prompt_accept() {
    let text = with_state(|s| s.prompt_text.clone()).unwrap_or_default();
    add(&text);
}

fn add(text: &str) {
    if !rules::keyword_addable(text) {
        return;
    }
    let Some((rt, session)) = with_state(|s| (s.rt.clone(), s.session.clone())) else {
        return;
    };
    let keyword = text.to_owned();
    rt.spawn(async move {
        let anon = session.get().await;
        let ctx = session.grpc_context(&anon);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result = bili_api::grpc_im::keyword_blocking_add(&transport, &ctx, &keyword).await;
        let _ = slint::invoke_from_event_loop(move || {
            with_state(|s| match result {
                Ok(()) => {
                    s.prompt_shown = false;
                    rules::apply_add(&mut s.keywords, &keyword);
                    publish(s);
                    toast(s, "添加成功");
                }
                Err(e) => write_failed(s, &e),
            });
        });
    });
}

/// 写失败：提示服务端的话（基线 `res.toast()`）。在 `with_state` 里调，
/// 所以窗口从 `s` 取。
fn write_failed(s: &State, e: &DomainError) {
    crate::login::note_error_code(e.code());
    toast(s, e.detail());
}

// ------------------------------------------------------------------ 调试

/// `KK_NAV` 的 `whisper-keyword…` 动作（`rest` 已去掉 `whisper-keyword`）。
pub fn debug_run(rest: &str) {
    match rest {
        "" => open(),
        "-add" => show_prompt(),
        "-ok" => confirm_accept(),
        _ => {
            if let Some(word) = rest.strip_prefix("-add=") {
                add(word);
            } else if let Some(n) = rest
                .strip_prefix("-remove=")
                .and_then(|v| v.parse::<usize>().ok())
            {
                remove(n);
            } else {
                eprintln!("[whisper-keyword] 不认识的调试动作：whisper-keyword{rest}");
            }
        }
    }
}
