//! 检查更新的提示与新版本弹框（#627；基线 `Update.checkUpdate`，v0.1.0:lib/utils/update.dart）。
//!
//! 三个入口共用：启动时按设置 `autoUpdate` 自动查一次（基线
//! `MainController.onInit`）、关于页点「当前版本」、其它设置里打开「检查更新」
//! 开关（后两个是手动检查）。请求与判定在 `crate::upkeep::check_update`
//! （#611，规则在 `bili_domain::app_update`），这里只管提示与弹框：
//!
//! - 手动检查才提示「检查更新失败，GitHub接口未返回数据，请检查网络」/
//!   「已是最新版本」；自动检查这两种都不出声。网络失败一律不出声（同基线）。
//! - 有新版本弹框：版本号、更新说明（可滚动）、「点此查看完整更新(即commit)内容」
//!   （开 commits 页，弹框不关）；按钮「不再提醒」（只有自动检查有，关框并把
//!   `autoUpdate` 写成关）、「取消」、按平台的下载按钮（`download_choices`），
//!   点了关框、按平台挑安装包用浏览器打开（`upkeep::open_download`）。点遮罩
//!   与返回键同「取消」。
//!
//! 调试：`KK_NAV=…:update-dialog` 用一份假的 release 直接弹框（auto 形态）。

use std::cell::RefCell;
use std::rc::Rc;

use bili_domain::app_update::{COMMITS_URL, Release, UpdateCheck, download_choices};
use bili_domain::settings::keys;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel, Weak};

use crate::store::Store;
use crate::upkeep::UpdateOutcome;
use crate::{AppUpdate, AppWindow};

struct State {
    window: Weak<AppWindow>,
    store: Rc<Store>,
    /// 弹框里的那一条（点下载时按它挑包）。
    release: Option<Release>,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

fn window() -> Option<AppWindow> {
    with_state(|s| s.window.upgrade()).flatten()
}

fn toast(text: &str) {
    if let Some(app) = window() {
        crate::toast::show(&app, text, false);
    }
}

/// 接到窗口上，并按设置在启动时自动查一次。要在 `upkeep::install` 之后调。
pub fn install(app: &AppWindow, store: Rc<Store>) {
    let ui = app.global::<AppUpdate>();
    ui.on_cancel(|| {
        close_top();
    });
    ui.on_never(never);
    ui.on_download(|i| {
        if let Ok(i) = usize::try_from(i) {
            download(i);
        }
    });
    ui.on_commits(|| open_url(COMMITS_URL));
    let auto = store.settings().bool(keys::AUTO_UPDATE);
    STATE.set(Some(State {
        window: app.as_weak(),
        store,
        release: None,
    }));
    if auto {
        check(true);
    }
}

/// 检查更新。`auto`：启动时的自动检查（不提示「已是最新」之类，弹框多一个
/// 「不再提醒」）；否则是手动检查。
pub fn check(auto: bool) {
    crate::upkeep::check_update(false, move |outcome| match outcome {
        UpdateOutcome::Silent => {}
        UpdateOutcome::Checked(UpdateCheck::NoData) => {
            if !auto {
                toast("检查更新失败，GitHub接口未返回数据，请检查网络");
            }
        }
        UpdateOutcome::Checked(UpdateCheck::UpToDate) => {
            if !auto {
                toast("已是最新版本");
            }
        }
        UpdateOutcome::Checked(UpdateCheck::Available(r)) => show(r, auto),
    });
}

fn show(release: Release, auto: bool) {
    let Some(app) = window() else { return };
    let ui = app.global::<AppUpdate>();
    ui.set_tag(release.tag_name.clone().into());
    ui.set_body(release.body.clone().into());
    ui.set_auto(auto);
    let buttons: Vec<SharedString> = download_choices(std::env::consts::OS)
        .iter()
        .map(|c| c.label.into())
        .collect();
    ui.set_buttons(ModelRc::new(VecModel::from(buttons)));
    ui.set_shown(true);
    with_state(|s| s.release = Some(release));
}

/// 关掉弹框（返回键、点遮罩、「取消」）。返回关没关。
pub fn close_top() -> bool {
    let Some(app) = window() else { return false };
    let ui = app.global::<AppUpdate>();
    if !ui.get_shown() {
        return false;
    }
    ui.set_shown(false);
    with_state(|s| s.release = None);
    true
}

/// 「不再提醒」：关框并关掉启动时检查（基线写 `autoUpdate = false`）。
fn never() {
    close_top();
    with_state(|s| s.store.set_setting(keys::AUTO_UPDATE, false));
}

fn download(i: usize) {
    let Some(release) = with_state(|s| s.release.clone()).flatten() else {
        return;
    };
    close_top();
    let Some(choice) = download_choices(std::env::consts::OS).get(i) else {
        return;
    };
    crate::upkeep::open_download(&release, choice.ext);
}

fn open_url(url: &str) {
    if let Err(e) = webbrowser::open(url) {
        eprintln!("[update] 打开 {url} 失败：{e}");
    }
}

/// `KK_NAV=…:update-dialog`：拿假数据弹框，不发请求。
pub fn debug_run(action: &str) {
    if action == "update-dialog" {
        show(
            Release {
                tag_name: "v9.9.9".to_owned(),
                body: "调试用的更新说明\n第二行".to_owned(),
                created_at: 0,
                assets: Vec::new(),
            },
            true,
        );
    } else {
        eprintln!("[update] 不认识的动作 {action}");
    }
}
