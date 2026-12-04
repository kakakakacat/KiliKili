//! 选一个自己的收藏夹（#423，#427 收藏面板可复用）。
//!
//! 对应 Flutter `RequestUtils.onCopyOrMoveLater` 里的那一段：先取「自己创建的
//! 收藏夹，一次给全」（`bili_api::fav::all_fav_folders_request`，主账号），
//! 取失败只提示、取到空列表什么也不做（同基线）；取到了弹单选框，点「确认」
//! 时没选就不动，选了就关掉框、把收藏夹 id 交给调用方。
//!
//! 与基线的差别：基线在请求回来之前一直开着框（失败时框还在），这里点确认
//! 就关框，结果由调用方提示。

use std::cell::RefCell;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use slint::{ComponentHandle, ModelRc, VecModel, Weak};
use tokio::runtime::Handle;

use crate::session::{Session, api};
use crate::{AppWindow, FavPick};

type OnPick = Box<dyn FnOnce(i64)>;

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    /// 与界面上的列表一一对应。
    ids: Vec<i64>,
    checked: Option<usize>,
    /// 选定后交给谁。取数期间就存着（闭包不能跨线程带进取数任务）。
    on_pick: Option<OnPick>,
    /// 框开着。
    shown: bool,
    /// 每次 [`pick`] 加一，丢掉旧的取数结果。
    generation: u64,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

fn toast(text: &str) {
    if let Some(app) = with_state(|s| s.window.upgrade()).flatten() {
        crate::toast::show(&app, text, false);
    }
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, session: Arc<Session>) {
    let ui = app.global::<FavPick>();
    ui.on_choose(|i| {
        with_state(|s| {
            s.checked = usize::try_from(i).ok().filter(|&i| i < s.ids.len());
            if let Some(app) = s.window.upgrade() {
                app.global::<FavPick>().set_checked(i);
            }
        });
    });
    ui.on_accept(accept);
    ui.on_cancel(close);
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        session,
        ids: Vec::new(),
        checked: None,
        on_pick: None,
        shown: false,
        generation: 0,
    }));
}

/// 面板开着没有（返回键先关它）。
pub fn is_open() -> bool {
    with_state(|s| s.shown).unwrap_or(false)
}

/// 取收藏夹、弹框；选定后调 `on_pick(收藏夹 id)`。
pub fn pick(title: &str, on_pick: impl FnOnce(i64) + 'static) {
    let title = title.to_owned();
    let on_pick: OnPick = Box::new(on_pick);
    let Some((generation, rt, session)) = with_state(|s| {
        s.generation += 1;
        s.on_pick = Some(on_pick);
        (s.generation, s.rt.clone(), s.session.clone())
    }) else {
        return;
    };
    let Some(mid) = session.main_account().and_then(|a| a.mid()) else {
        toast("请先登录");
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let anon = session.get().await;
        let ctx = session.context(&anon, api::FAV_FOLDER_ALL);
        let result = bili_api::fav::fetch(
            &transport,
            &ctx,
            &bili_api::fav::all_fav_folders_request(mid),
            bili_api::fav::parse_fav_folder_list,
        )
        .await;
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok(list) => {
                if list.list.is_empty() {
                    return;
                }
                with_state(|s| {
                    if s.generation != generation {
                        return;
                    }
                    s.ids = list.list.iter().map(|f| f.id).collect();
                    s.checked = None;
                    s.shown = true;
                    if let Some(app) = s.window.upgrade() {
                        let ui = app.global::<FavPick>();
                        let names: Vec<slint::SharedString> =
                            list.list.iter().map(|f| f.title.as_str().into()).collect();
                        ui.set_folders(ModelRc::new(VecModel::from(names)));
                        ui.set_title(title.as_str().into());
                        ui.set_checked(-1);
                        ui.set_shown(true);
                    }
                });
            }
            Err(e) => toast(e.detail()),
        });
    });
}

fn accept() {
    let picked = with_state(|s| {
        let id = s.ids.get(s.checked?).copied()?;
        let f = s.on_pick.take()?;
        Some((id, f))
    })
    .flatten();
    // 基线：没选就不动。
    let Some((id, f)) = picked else { return };
    close();
    f(id);
}

/// 关掉面板（取消、点外面、返回键）。
pub fn close() {
    with_state(|s| {
        s.on_pick = None;
        s.shown = false;
        s.checked = None;
        if let Some(app) = s.window.upgrade() {
            app.global::<FavPick>().set_shown(false);
        }
    });
}

/// 调试（`KK_NAV=…:fav-pick=n`）：选中第 n 个。
pub fn debug_choose(i: i32) {
    if let Some(app) = with_state(|s| s.window.upgrade()).flatten() {
        app.global::<FavPick>().invoke_choose(i);
    }
}
