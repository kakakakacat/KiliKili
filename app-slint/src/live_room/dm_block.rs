//! 直播间⑥（#571）：直播弹幕屏蔽页（关键词 / 用户）。
//!
//! 对应基线 `v0.1.0:lib/pages/live_dm_block/`（`LiveDmBlockPage` 与
//! `LiveDmBlockController`）和直播间底栏的「屏蔽」按钮
//! （`v0.1.0:lib/pages/live_room/widgets/bottom_control.dart`）。
//!
//! - **入口**：播放器底栏（直播模式）的「屏蔽」。调试构建不拦未登录，发布构建
//!   未登录提示「账号未登录」（基线 `kDebugMode || isLogin`）。
//! - **取数**：`bili_api::live::fetch_shield_info`（WBI 签名，`getInfoByUser`
//!   的槽位，同基线 `RustLive.shieldInfo`）。失败只提示；未登录或没有设置时是两个
//!   空列表。没有加载态：列表为空就显示「没有数据」（基线 `scrollableError`）。
//! - **添加**：右下角「添加」弹输入框，标题按当前标签「关键词屏蔽」/「用户屏蔽」，
//!   用户标签提示「UID」、只收数字（基线 `digitsOnly`）；空串不发。关键词走
//!   `add_shield_keyword_request`，成功插到最前；用户走 `send_shield_user`，把
//!   服务端回显的那一条插到最前。失败提示服务端原文。
//! - **删除**：点一条弹「确定删除该规则？」，确定后关键词走
//!   `del_shield_keyword_request`、用户走 `shield_user_request(.., false)`，
//!   成功后从列表去掉。
//! - **离开页面**：取到过设置（基线 `_isLoaded`）就把当前关键词与 uid 下发给
//!   直播间的长连接（基线 `_updateLiveRoomRules` → `updateBlockRules`，见
//!   [`super::update_block_rules`]）。
//!
//! 与基线的差别：基线删除按下标去掉，这里请求回来后按内容（关键词 / uid）找
//! 那一条去掉，免得请求在途时列表变了删错；标签只能点、不能左右滑。
//!
//! 调试（`KK_NAV`，在直播间里）：`live-block` 打开，`live-block-tab=n` 切标签，
//! `live-block-prompt` 弹输入框，`live-block-add=<文字>` 在当前标签直接添加，
//! `live-block-remove=n` 点当前标签第 n 条，`live-block-ok` 点确认框的「确定」。

use std::cell::RefCell;

use bili_api::http::TransportConfig;
use bili_api::live_write;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::error::DomainError;
use bili_domain::live::{LiveShieldInfo, LiveShieldUser};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use super::{toast, window, with_state, write_context};
use crate::session::api;
use crate::{AppWindow, LiveDmBlock};

/// 页号（`app.slint` 的 `page`），挨着直播间。
pub const PAGE: i32 = 51;

/// 基线 `kDebugMode || isLogin`：调试构建不拦未登录。
const LOGIN_GATE: bool = !cfg!(debug_assertions);

/// 没取到 WBI 密钥时的提示（基线 `RustLive.shieldInfo`）。
const NO_WBI_KEY: &str = "WBI 密钥获取失败，请稍后重试";

/// 0 关键词、1 用户（基线两个 `Tab` 的顺序）。
const TAB_KEYWORD: i32 = 0;

#[derive(Default)]
struct BlockState {
    /// 页面开着（打开后、离开前）。
    open: bool,
    /// 每次打开、离开都加一，对不上的回调丢掉。
    generation: u64,
    room_id: i64,
    /// 取到过设置（基线 `_isLoaded`）。
    loaded: bool,
    keywords: Vec<String>,
    users: Vec<LiveShieldUser>,
    /// 确认框在问的：（标签, 第几条）。
    pending: Option<(i32, usize)>,
}

crate::ui_local::ui_local! {
    static BLOCK: RefCell<BlockState> = RefCell::new(BlockState::default());
}

pub(super) fn install(app: &AppWindow) {
    let ui = app.global::<LiveDmBlock>();
    ui.on_remove(|i| ask_remove(usize::try_from(i).unwrap_or(usize::MAX)));
    ui.on_confirm_accept(confirm_accept);
    ui.on_confirm_cancel(close_confirm);
    ui.on_add(|| set_prompt(true));
    ui.on_prompt_accept(|text| {
        set_prompt(false);
        add(text.as_str());
    });
    ui.on_prompt_cancel(|| set_prompt(false));
}

/// 当前标签。
fn current_tab() -> i32 {
    window().map_or(TAB_KEYWORD, |app| {
        app.global::<LiveDmBlock>().get_current_tab()
    })
}

fn publish(b: &BlockState) {
    let Some(app) = window() else { return };
    let ui = app.global::<LiveDmBlock>();
    let keywords: Vec<SharedString> = b.keywords.iter().map(SharedString::from).collect();
    let users: Vec<SharedString> = b.users.iter().map(|u| u.uname.as_str().into()).collect();
    ui.set_keywords(ModelRc::new(VecModel::from(keywords)));
    ui.set_users(ModelRc::new(VecModel::from(users)));
}

fn set_prompt(shown: bool) {
    if let Some(app) = window() {
        let ui = app.global::<LiveDmBlock>();
        if shown {
            ui.set_prompt_keyword(ui.get_current_tab() == TAB_KEYWORD);
        }
        ui.set_prompt_shown(shown);
    }
}

fn close_confirm() {
    BLOCK.with_borrow_mut(|b| b.pending = None);
    if let Some(app) = window() {
        app.global::<LiveDmBlock>().set_confirm_shown(false);
    }
}

// ─────────────────────────── 打开、取数与离开 ───────────────────────────

/// 底栏「屏蔽」（基线 `Get.toNamed('/liveDmBlockPage', ...)`）。
pub(crate) fn open() {
    let Some((room_id, login)) = with_state(|s| (s.room_id, s.self_mid.is_some())) else {
        return;
    };
    if room_id <= 0 {
        return;
    }
    if LOGIN_GATE && !login {
        toast("账号未登录");
        return;
    }
    BLOCK.with_borrow_mut(|b| {
        let generation = b.generation + 1;
        *b = BlockState {
            open: true,
            generation,
            room_id,
            ..BlockState::default()
        };
        publish(b);
    });
    if let Some(app) = window() {
        let ui = app.global::<LiveDmBlock>();
        ui.set_current_tab(TAB_KEYWORD);
        ui.set_confirm_shown(false);
        ui.set_prompt_shown(false);
    }
    crate::nav::open_page(PAGE);
    fetch();
}

/// 基线 `queryData`。
fn fetch() {
    let Some((generation, room_id)) =
        BLOCK.with_borrow(|b| b.open.then_some((b.generation, b.room_id)))
    else {
        return;
    };
    let Some((rt, session)) = with_state(|s| (s.rt.clone(), s.session.clone())) else {
        return;
    };
    rt.spawn(async move {
        let anon = session.get().await;
        let result = match anon.mixin_key.clone() {
            None => Err(NO_WBI_KEY.to_owned()),
            Some(key) => {
                let mut ctx = session.context(&anon, api::LIVE_INFO_BY_USER);
                bili_api::defaults::LIVE_BASE_URL.clone_into(&mut ctx.base_url);
                let transport = ReqwestTransport::new(TransportConfig::default());
                let wts = chrono::Local::now().timestamp();
                bili_api::live::fetch_shield_info(&transport, &ctx, room_id, &key, wts)
                    .await
                    .map_err(|e| e.detail().to_owned())
            }
        };
        let _ = slint::invoke_from_event_loop(move || on_loaded(generation, result));
    });
}

fn on_loaded(generation: u64, result: Result<LiveShieldInfo, String>) {
    match result {
        Ok(info) => BLOCK.with_borrow_mut(|b| {
            if !b.open || b.generation != generation {
                return;
            }
            b.loaded = true;
            b.keywords.extend(info.keywords);
            b.users.extend(info.shield_users);
            publish(b);
        }),
        Err(e) => {
            let current = BLOCK.with_borrow(|b| b.open && b.generation == generation);
            if current {
                toast(&e);
            }
        }
    }
}

/// 离开这一页（`nav` 换到别的页时调）：取到过设置就把规则下发给直播间
/// （基线 `onClose` → `_updateLiveRoomRules`）。
pub(crate) fn leave() {
    let rules = BLOCK.with_borrow_mut(|b| {
        if !b.open {
            return None;
        }
        b.open = false;
        b.generation += 1;
        b.pending = None;
        b.loaded.then(|| {
            (
                b.room_id,
                b.keywords.clone(),
                b.users.iter().map(|u| u.uid).collect::<Vec<_>>(),
            )
        })
    });
    if let Some(app) = window() {
        let ui = app.global::<LiveDmBlock>();
        ui.set_confirm_shown(false);
        ui.set_prompt_shown(false);
    }
    if let Some((room_id, keywords, uids)) = rules {
        super::update_block_rules(room_id, keywords, uids);
    }
}

/// 输入框或确认框开着时，返回先关它。
pub(crate) fn close_top() -> bool {
    let Some(app) = window() else { return false };
    let ui = app.global::<LiveDmBlock>();
    if ui.get_prompt_shown() {
        ui.set_prompt_shown(false);
        return true;
    }
    if ui.get_confirm_shown() {
        close_confirm();
        return true;
    }
    false
}

// ─────────────────────────── 添加与删除 ───────────────────────────

/// 用户标签只收数字（基线 `FilteringTextInputFormatter.digitsOnly`）。
fn normalize_input(is_keyword: bool, text: &str) -> String {
    if is_keyword {
        text.to_owned()
    } else {
        text.chars().filter(char::is_ascii_digit).collect()
    }
}

/// 一次写请求要的东西：代、房间、上下文、运行时。未登录时上下文为 `None`。
fn write_job(
    endpoint: &str,
) -> Option<(
    u64,
    i64,
    bili_api::http::RequestContext,
    tokio::runtime::Handle,
)> {
    let (generation, room_id) =
        BLOCK.with_borrow(|b| b.open.then_some((b.generation, b.room_id)))?;
    let job = with_state(|s| Some((write_context(s, endpoint)?, s.rt.clone()))).flatten();
    let Some((ctx, rt)) = job else {
        toast("账号未登录");
        return None;
    };
    Some((generation, room_id, ctx, rt))
}

/// 基线 `addShieldKeyword(isKeyword, value)`。
fn add(text: &str) {
    let is_keyword = current_tab() == TAB_KEYWORD;
    let value = normalize_input(is_keyword, text);
    if value.is_empty() {
        return;
    }
    if is_keyword {
        let Some((generation, _, ctx, rt)) = write_job(api::LIVE_ADD_SHIELD_KEYWORD) else {
            return;
        };
        rt.spawn(async move {
            let transport = ReqwestTransport::new(TransportConfig::default());
            let result = live_write::send(
                &transport,
                &ctx,
                &live_write::add_shield_keyword_request(&value),
            )
            .await;
            let _ = slint::invoke_from_event_loop(move || {
                on_written(generation, result, |b| b.keywords.insert(0, value));
            });
        });
    } else {
        let Some((generation, room_id, ctx, rt)) = write_job(api::LIVE_SHIELD_USER) else {
            return;
        };
        rt.spawn(async move {
            let transport = ReqwestTransport::new(TransportConfig::default());
            let result = live_write::send_shield_user(&transport, &ctx, &value, room_id).await;
            let _ = slint::invoke_from_event_loop(move || match result {
                Ok(user) => on_written(generation, Ok(()), |b| b.users.insert(0, user)),
                Err(e) => on_written(generation, Err(e), |_| {}),
            });
        });
    }
}

/// 写请求回来：成功改列表并刷新，失败提示原文。页面已经离开的丢掉（基线
/// 控制器随页面销毁）。
fn on_written(
    generation: u64,
    result: Result<(), DomainError>,
    apply: impl FnOnce(&mut BlockState),
) {
    let current = BLOCK.with_borrow(|b| b.open && b.generation == generation);
    if !current {
        return;
    }
    match result {
        Ok(()) => BLOCK.with_borrow_mut(|b| {
            apply(b);
            publish(b);
        }),
        Err(e) => toast(e.detail()),
    }
}

/// 点一条：弹「确定删除该规则？」（基线 `showConfirmDialog`）。
fn ask_remove(i: usize) {
    let tab = current_tab();
    let exists = BLOCK.with_borrow_mut(|b| {
        let len = if tab == TAB_KEYWORD {
            b.keywords.len()
        } else {
            b.users.len()
        };
        if !b.open || i >= len {
            return false;
        }
        b.pending = Some((tab, i));
        true
    });
    if exists && let Some(app) = window() {
        app.global::<LiveDmBlock>().set_confirm_shown(true);
    }
}

/// 要删的那一条。
enum Target {
    Keyword(String),
    User(i64),
}

/// 基线 `onRemove(index, item)`。
fn confirm_accept() {
    let target = BLOCK.with_borrow_mut(|b| {
        let (tab, i) = b.pending.take()?;
        if tab == TAB_KEYWORD {
            b.keywords.get(i).cloned().map(Target::Keyword)
        } else {
            b.users.get(i).map(|u| Target::User(u.uid))
        }
    });
    if let Some(app) = window() {
        app.global::<LiveDmBlock>().set_confirm_shown(false);
    }
    match target {
        Some(Target::Keyword(keyword)) => {
            let Some((generation, _, ctx, rt)) = write_job(api::LIVE_DEL_SHIELD_KEYWORD) else {
                return;
            };
            rt.spawn(async move {
                let transport = ReqwestTransport::new(TransportConfig::default());
                let result = live_write::send(
                    &transport,
                    &ctx,
                    &live_write::del_shield_keyword_request(&keyword),
                )
                .await;
                let _ = slint::invoke_from_event_loop(move || {
                    on_written(generation, result, |b| {
                        remove_keyword(&mut b.keywords, &keyword)
                    });
                });
            });
        }
        Some(Target::User(uid)) => {
            let Some((generation, room_id, ctx, rt)) = write_job(api::LIVE_SHIELD_USER) else {
                return;
            };
            rt.spawn(async move {
                let transport = ReqwestTransport::new(TransportConfig::default());
                let request = live_write::shield_user_request(&uid.to_string(), room_id, false);
                let result = live_write::send(&transport, &ctx, &request).await;
                let _ = slint::invoke_from_event_loop(move || {
                    on_written(generation, result, |b| remove_user(&mut b.users, uid));
                });
            });
        }
        None => {}
    }
}

/// 去掉第一条等于 `keyword` 的。
fn remove_keyword(list: &mut Vec<String>, keyword: &str) {
    if let Some(i) = list.iter().position(|k| k == keyword) {
        list.remove(i);
    }
}

/// 去掉第一条 uid 等于 `uid` 的。
fn remove_user(list: &mut Vec<LiveShieldUser>, uid: i64) {
    if let Some(i) = list.iter().position(|u| u.uid == uid) {
        list.remove(i);
    }
}

// ─────────────────────────── 调试 ───────────────────────────

/// 调试（`KK_NAV`）。认得就返回 `true`。
pub(super) fn debug_run(action: &str) -> bool {
    let Some(rest) = action.strip_prefix("live-block") else {
        return false;
    };
    if rest.is_empty() {
        open();
    } else if rest == "-prompt" {
        set_prompt(true);
    } else if rest == "-ok" {
        confirm_accept();
    } else if let Some(n) = rest.strip_prefix("-tab=").and_then(|n| n.parse().ok()) {
        if let Some(app) = window() {
            app.global::<LiveDmBlock>().set_current_tab(n);
        }
    } else if let Some(text) = rest.strip_prefix("-add=") {
        add(text);
    } else if let Some(n) = rest.strip_prefix("-remove=").and_then(|n| n.parse().ok()) {
        ask_remove(n);
    } else {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_input_keeps_digits_only() {
        assert_eq!(normalize_input(false, "12a3 4"), "1234");
        assert_eq!(normalize_input(false, "abc"), "");
        assert_eq!(normalize_input(true, " 关键 词 "), " 关键 词 ");
    }

    #[test]
    fn removal_matches_by_content() {
        let mut keywords = vec!["a".to_owned(), "b".to_owned(), "a".to_owned()];
        remove_keyword(&mut keywords, "a");
        assert_eq!(keywords, ["b", "a"]);
        remove_keyword(&mut keywords, "zzz");
        assert_eq!(keywords, ["b", "a"]);

        let user = |uid| LiveShieldUser {
            uid,
            uname: format!("u{uid}"),
        };
        let mut users = vec![user(1), user(2)];
        remove_user(&mut users, 2);
        assert_eq!(users, [user(1)]);
    }
}
