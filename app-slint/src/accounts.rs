//! 账号管理页（#409，EPIC #350 模块 4）：多账号分配、登出、添加账号。
//!
//! 对应 Flutter `LoginPageController.switchAccountDialog`（四个槽位各选一个
//! 账号或未登录；「快速」= 四个一起选）与设置页 `_logoutDialog` /
//! `_logoutWrapper` / `_removeAccounts`。槽位规则（`AccountSlots::set` /
//! `remove`）与落盘在 Rust（`bili_domain::account`、`bili-store`，经
//! [`crate::credentials::CredentialStore`]），登出接口是
//! `bili_api::login::logout`；这里只把它们摆到界面上。
//!
//! 与基线的差别：
//! - 基线对话框要按「确定」才生效；这里点一下就生效并落盘（issue 要求），
//!   没有「取消」。
//! - 主账号变了：基线 `LoginUtils.onLoginMain` / `onLogoutMain` 刷新「我的」
//!   与头像。同步刷新「我的」与顶栏头像（[`crate::login::refresh_user`]）。
//!   已经打开的列表不重取，与基线一样等下次刷新。
//! - 主账号登出后基线退回首页（设置页之上可能叠着二级页）；这里停在本页，
//!   顶栏回到「登录」。
//!
//! 入口：「我的」页的切换账号按钮（#421）、设置首页的「切换账号」（#615）。设置
//! 首页的「退出登录」走同一个 [`logout_mids`]，主账号因此登出时回首页。
//!
//! 调试：`KK_NAV=…:accounts` 打开本页。

use std::cell::RefCell;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::account::AccountType;
use slint::{ComponentHandle, ModelRc, VecModel, Weak};
use tokio::runtime::Handle;

use crate::session::Session;
use crate::{AccountEntry, Accounts, AppWindow};

/// 账号管理页的页号（`app.slint` 的 `page`）。
pub const ACCOUNTS_PAGE: i32 = 7;

/// 登录页的页号，「添加账号」去那里。
const LOGIN_PAGE: i32 = crate::login::LOGIN_PAGE;

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    /// 界面上第 i 项对应的 mid。
    mids: Vec<i64>,
    /// 勾选了要登出的 mid。
    selected: Vec<i64>,
    busy: bool,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, session: Arc<Session>) {
    let ui = app.global::<Accounts>();
    ui.on_open(reload);
    ui.on_assign(assign);
    ui.on_toggle(toggle);
    ui.on_ask_logout(ask_logout);
    ui.on_logout(logout);
    ui.on_add_account(|| {
        if let Some(app) = window() {
            app.invoke_open_page(LOGIN_PAGE);
        }
    });
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        session,
        mids: Vec::new(),
        selected: Vec::new(),
        busy: false,
    }));
    reload();
}

fn window() -> Option<AppWindow> {
    with_state(|s| s.window.upgrade()).flatten()
}

/// 槽位的名字（基线 `AccountType.title`）。
pub(crate) fn slot_title(t: AccountType) -> &'static str {
    match t {
        AccountType::Main => "主账号",
        AccountType::Heartbeat => "记录观看",
        AccountType::Recommend => "推荐",
        AccountType::Video => "视频取流",
    }
}

/// 按存储重摆整页。账号变了（登录、登出、登录失效被删）都调它。
pub fn reload() {
    with_state(|s| {
        let creds = s.session.credentials();
        let mids = creds.mids();
        let slots = creds.slots();
        s.selected.retain(|m| mids.contains(m));
        let Some(app) = s.window.upgrade() else {
            s.mids = mids;
            return;
        };
        let entries: Vec<AccountEntry> = mids
            .iter()
            .map(|&mid| AccountEntry {
                mid: mid.to_string().into(),
                tags: AccountType::ALL
                    .iter()
                    .filter(|t| slots.get(**t) == Some(mid))
                    .map(|t| slot_title(*t))
                    .collect::<Vec<_>>()
                    .join(" · ")
                    .into(),
                selected: s.selected.contains(&mid),
            })
            .collect();
        let slot_index: Vec<i32> = AccountType::ALL
            .iter()
            .map(|t| {
                slots
                    .get(*t)
                    .and_then(|m| mids.iter().position(|x| *x == m))
                    .and_then(|i| i32::try_from(i).ok())
                    .unwrap_or(-1)
            })
            .collect();
        let ui = app.global::<Accounts>();
        ui.set_entries(ModelRc::new(VecModel::from(entries)));
        ui.set_slots(ModelRc::new(VecModel::from(slot_index)));
        ui.set_busy(s.busy);
        ui.set_any_selected(!s.selected.is_empty());
        s.mids = mids;
    });
}

/// 把槽位 `slot`（-1 = 四个一起）指向第 `index` 个账号（-1 = 未登录）。
fn assign(slot: i32, index: i32) {
    let Some((session, mid)) = with_state(|s| {
        let mid = usize::try_from(index)
            .ok()
            .and_then(|i| s.mids.get(i).copied());
        (s.session.clone(), mid)
    }) else {
        return;
    };
    if index >= 0 && mid.is_none() {
        return;
    }
    let types: Vec<AccountType> = if slot < 0 {
        AccountType::ALL.to_vec()
    } else {
        usize::try_from(slot)
            .ok()
            .and_then(AccountType::from_index)
            .into_iter()
            .collect()
    };
    let mut main_changed = false;
    for t in types {
        let change = session.credentials().assign(t, mid);
        main_changed |= change.main_logged_in || change.main_logged_out;
    }
    eprintln!("[accounts] 槽位 {:?}", session.credentials().slots());
    if main_changed {
        crate::login::refresh_user(false);
        crate::mine::account_changed();
    }
    reload();
}

fn toggle(index: i32) {
    with_state(|s| {
        if s.busy {
            return;
        }
        let Some(mid) = usize::try_from(index)
            .ok()
            .and_then(|i| s.mids.get(i).copied())
        else {
            return;
        };
        if let Some(p) = s.selected.iter().position(|m| *m == mid) {
            s.selected.remove(p);
        } else {
            s.selected.push(mid);
        }
    });
    reload();
}

/// 弹登出确认（基线「确认要退出以下账号登录吗」+ 所选 mid）。
fn ask_logout() {
    with_state(|s| {
        if s.selected.is_empty() || s.busy {
            return;
        }
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let ui = app.global::<Accounts>();
        let list: Vec<String> = selected_in_order(s).iter().map(i64::to_string).collect();
        ui.set_confirm_text(format!("确认要退出以下账号登录吗\n\n{}", list.join("\n")).into());
        ui.set_confirming(true);
    });
}

/// 勾选的账号，按列表顺序。
fn selected_in_order(s: &State) -> Vec<i64> {
    s.mids
        .iter()
        .copied()
        .filter(|m| s.selected.contains(m))
        .collect()
}

/// 登出所选。`remote`：逐个调登出接口，成功的删掉、失败的保留并提示
/// （基线「确认」）；否则只在本机删掉（基线「仅登出」）。
fn logout(remote: bool) {
    let Some((rt, session, mids)) = with_state(|s| {
        if s.busy {
            return None;
        }
        let mids = selected_in_order(s);
        if mids.is_empty() {
            return None;
        }
        Some((s.rt.clone(), s.session.clone(), mids))
    })
    .flatten() else {
        return;
    };
    if remote {
        with_state(|s| s.busy = true);
        reload();
    }
    logout_mids(rt, session, mids, remote, |_| {
        with_state(|s| s.busy = false);
        reload();
    });
}

/// 一次登出的结果。
#[derive(Debug, Clone, Copy, Default)]
pub struct LogoutOutcome {
    /// 至少删掉了一个账号（全部失败时为假，基线这时不关确认框）。
    pub removed_any: bool,
    /// 主账号因此变成了未登录。
    pub main_logged_out: bool,
}

/// 登出这些账号（账号管理页与设置页的「退出登录」共用，基线
/// `_logoutDialog` / `_logoutWrapper` / `_removeAccounts`）。`remote` 为真时一起
/// 调登出接口（基线 `Future.wait`），成功的删掉、失败的保留并提示；否则只在
/// 本机删掉。`done` 在 UI 线程上调，删完之后。
pub fn logout_mids<F>(rt: Handle, session: Arc<Session>, mids: Vec<i64>, remote: bool, done: F)
where
    F: FnOnce(LogoutOutcome) + Send + 'static,
{
    if !remote {
        let main_logged_out = remove(&session, &mids);
        done(LogoutOutcome {
            removed_any: !mids.is_empty(),
            main_logged_out,
        });
        return;
    }
    let accounts: Vec<_> = mids
        .iter()
        .filter_map(|m| session.credentials().account(*m).map(|a| (*m, a)))
        .collect();
    rt.spawn(async move {
        // 一起发（基线 `Future.wait`）。
        let mut set = tokio::task::JoinSet::new();
        for (mid, account) in accounts {
            set.spawn(async move {
                let Some(mut ctx) = bili_api::account_request::web_context(&account) else {
                    return (mid, false);
                };
                bili_api::defaults::PASSPORT_BASE_URL.clone_into(&mut ctx.base_url);
                let transport = ReqwestTransport::new(TransportConfig::default());
                match bili_api::login::logout(&transport, &ctx).await {
                    Ok(()) => (mid, true),
                    Err(e) => {
                        eprintln!("[accounts] mid {mid} 登出失败：{e}");
                        (mid, false)
                    }
                }
            });
        }
        let mut results = Vec::new();
        while let Some(r) = set.join_next().await {
            if let Ok(r) = r {
                results.push(r);
            }
        }
        let _ = slint::invoke_from_event_loop(move || {
            let ok: Vec<i64> = results.iter().filter(|r| r.1).map(|r| r.0).collect();
            let failed: Vec<String> = mids
                .iter()
                .filter(|m| !ok.contains(m))
                .map(i64::to_string)
                .collect();
            if ok.is_empty() {
                if let Some(app) = window() {
                    crate::toast::show(&app, "所选账号均退出登录失败", false);
                }
                done(LogoutOutcome::default());
                return;
            }
            let main_logged_out = remove(&session, &ok);
            if !failed.is_empty()
                && let Some(app) = window()
            {
                crate::toast::show(
                    &app,
                    &format!("账号 {} 退出登录失败", failed.join(",")),
                    false,
                );
            }
            done(LogoutOutcome {
                removed_any: true,
                main_logged_out,
            });
        });
    });
}

/// 本机删掉账号（基线 `Accounts.deleteAll`），主账号因此变成未登录时重摆顶栏
/// （基线 `LoginUtils.onLogoutMain`）。返回主账号是不是因此登出了。
fn remove(session: &Session, mids: &[i64]) -> bool {
    let change = session.credentials().remove_all(mids);
    eprintln!(
        "[accounts] 已删除 {} 个账号，主账号{}",
        mids.len(),
        if change.main_logged_out {
            "已登出"
        } else {
            "未变"
        }
    );
    with_state(|s| s.selected.retain(|m| !mids.contains(m)));
    crate::login::refresh_user(false);
    crate::mine::account_changed();
    reload();
    change.main_logged_out
}

/// 调试（`KK_NAV` 的 `account=动作`）：`assign=槽位:第几个`（槽位 -1 = 全部，
/// 第几个 -1 = 未登录）、`toggle=第几个`、`ask`（弹确认框）、`logout`（调登出
/// 接口）、`remove`（仅本机删除）。
pub fn debug_run(spec: &str) {
    if let Some(arg) = spec.strip_prefix("assign=") {
        if let Some((a, b)) = arg.split_once(':')
            && let (Ok(slot), Ok(index)) = (a.parse(), b.parse())
        {
            assign(slot, index);
        }
    } else if let Some(i) = spec.strip_prefix("toggle=").and_then(|i| i.parse().ok()) {
        toggle(i);
    } else if spec == "ask" {
        ask_logout();
    } else if spec == "logout" {
        logout(true);
    } else if spec == "remove" {
        logout(false);
    }
}
