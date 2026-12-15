//! 黑名单管理与本地屏蔽集合（#431，EPIC #351 模块 5）。
//!
//! 对应基线 `BlackListPage` / `BlackListController` 与
//! `GlobalData().blackMids` / `Pref.blackMids`。接口在 Rust
//! （`bili_api::user_list::fetch_black_list`、`relation_mod_request` 的
//! `act=6`），到底判定是 `mine::reached_total`，过滤本身在
//! `bili_domain::video_feed` / `reply_filter`；这里只管本地集合的读写、
//! 什么时候取、把结果摆到界面上。
//!
//! - **本地屏蔽集合**：一串 mid，存在 store 的 `black_mids`，按加入顺序。语义
//!   同基线：只增不自动清——在线标签取到的人并进来，「移除」（在线移出黑名单
//!   或本地长按移除）时删掉对应 mid。首页推荐 / 热门 / 分区、相关推荐与评论区
//!   的过滤都读它（[`feed_filter_settings`] / [`reply_filter_settings`]）。
//!   与基线的一处差别：基线在**离开页面时**把取到的人并进集合，这里每页回来
//!   就并——离开后的结果一样，只是本地标签当场就能看到。
//! - **在线**：要登录（没登录同基线显示「账号未登录」）。按 `total` 判到底；
//!   「移除」先弹「确定将 某某 移出黑名单？」，成功后去掉这一行并从本地集合
//!   删掉。
//! - **本地**：点 mid 去个人空间（#459）；长按 / 右键弹
//!   「确定移除该用户？」；右下角「添加」输入 UID。基线本页右上的「导入 / 导出」
//!   还没接（规则 `bili_store::backup::import_blacklist` 已有）；关于页的数据包
//!   导入 / 导出（#627）会连这份名单一起带上。
//! - **入口**：关注页右上角「黑名单管理」（#429）、隐私设置（#616）、消息设置的
//!   「黑名单」（#559）。
//!
//! 调试：`KK_NAV=…:blacklist` 打开，`blacklist-tab=n` 切标签，
//! `blacklist-remove=n` 点在线第 n 行的「移除」，`blacklist-local-remove=n`
//! 长按本地第 n 个，`blacklist-ok` 点确认框的「确定」，`blacklist-add` 弹输入框，
//! `blacklist-add=<mid>` 直接添加。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use bili_api::http::{RequestContext, TransportConfig};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::{display_format, image_url};
use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::mine;
use bili_domain::reply_filter::ReplyFilterSettings;
use bili_domain::user_list::{BlackList, BlackListItem};
use bili_domain::video_feed::FeedFilterSettings;
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::Covers;
use crate::follow::UserSlots;
use crate::session::{Session, api};
use crate::store::Store;
use crate::{AppWindow, Blacklist, FeedPhase, FollowCard, FooterPhase};

/// 黑名单页的页号（`app.slint` 的 `page`）。
pub const PAGE: i32 = 27;

/// 本地屏蔽集合在 store 里的键。是用户数据不是设置（基线存在 localCache
/// 箱、设置导出不带它），所以不进设置项表（#610）。
pub(crate) const KEY: &str = "black_mids";
/// 每页条数（基线 `RustMisc.blackListPageSize`）。
const PAGE_SIZE: i64 = 50;
/// 移出黑名单：`relation/modify` 的 `act=6`、`re_src=11`（基线
/// `BlackListController.onRemove`）。
const ACT_REMOVE_BLACK: i64 = 6;
const RE_SRC: i64 = 11;

// ------------------------------------------------------------ 本地屏蔽集合

/// 本地屏蔽集合。取数在 tokio 线程上读它，所以放在 `Mutex` 里而不是
/// UI 线程的状态里；写只发生在 UI 线程（[`install`]、加、删），写完落盘。
static BLOCKED: Mutex<Vec<i64>> = Mutex::new(Vec::new());

fn blocked() -> std::sync::MutexGuard<'static, Vec<i64>> {
    BLOCKED.lock().unwrap_or_else(|e| e.into_inner())
}

/// 当前的本地屏蔽集合。
pub fn blocked_mids() -> Vec<i64> {
    blocked().clone()
}

/// 首页列表与相关推荐的过滤设置：黑名单取本地屏蔽集合，其余取推荐流设置
/// （#616，`Settings::feed_filter`）。取数线程上调。
pub fn feed_filter_settings() -> FeedFilterSettings {
    crate::store::current_settings().feed_filter(blocked_mids())
}

/// 评论区的过滤设置：黑名单同上，其余取评论设置（#621，
/// `Settings::reply_filter`）。`intro` 是稿件简介（「屏蔽复制简介评论」）。
pub fn reply_filter_settings(intro: Option<String>) -> ReplyFilterSettings {
    crate::store::current_settings().reply_filter(blocked_mids(), intro)
}

/// 把 `mids` 并进集合（去重、保持加入顺序），返回有没有变。
fn merge(set: &mut Vec<i64>, mids: impl IntoIterator<Item = i64>) -> bool {
    let before = set.len();
    for mid in mids {
        if !set.contains(&mid) {
            set.push(mid);
        }
    }
    set.len() != before
}

/// 从集合里删掉 `mid`，返回有没有变。
fn forget(set: &mut Vec<i64>, mid: i64) -> bool {
    let before = set.len();
    set.retain(|m| *m != mid);
    set.len() != before
}

/// 改集合并落盘、刷新本地标签。
fn edit_local(s: &State, f: impl FnOnce(&mut Vec<i64>) -> bool) -> bool {
    let snapshot = {
        let mut set = blocked();
        if !f(&mut set) {
            return false;
        }
        set.clone()
    };
    s.store.set(KEY, &snapshot);
    publish_local(s, &snapshot);
    true
}

/// 整份换掉本地屏蔽集合并落盘（关于页的数据包导入与「重置所有数据」，#627；
/// 归档里的黑名单是整份替换，规则见 `bili_store::archive`）。
pub fn replace_all(next: Vec<i64>) {
    with_state(|s| {
        edit_local(s, |set| {
            if *set == next {
                return false;
            }
            *set = next;
            true
        })
    });
}

fn publish_local(s: &State, set: &[i64]) {
    if let Some(app) = s.window.upgrade() {
        let mids: Vec<SharedString> = set.iter().map(|m| m.to_string().into()).collect();
        app.global::<Blacklist>()
            .set_local_mids(ModelRc::new(VecModel::from(mids)));
    }
}

// ------------------------------------------------------------------ 状态

/// 确认框在问的是哪一个。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pending {
    /// 在线标签：移出黑名单。
    Online(i64),
    /// 本地标签：从本地集合删掉。
    Local(i64),
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    covers: Arc<Covers>,
    store: Rc<Store>,
    tab: i32,
    items: Vec<BlackListItem>,
    /// 在线标签的行，界面只实例化可见区附近的几行（#938）。
    cards: UserSlots,
    phase: FeedPhase,
    error: String,
    footer: FooterPhase,
    footer_error: String,
    page: i64,
    total: Option<i64>,
    end: bool,
    loading: bool,
    generation: u64,
    scroll_token: i32,
    pending: Option<Pending>,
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

/// 接到窗口上，并从 store 读出本地屏蔽集合。必须在 UI 线程、首页取数之前调。
pub fn install(
    app: &AppWindow,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    store: Rc<Store>,
) {
    let saved = store.get::<Vec<i64>>(KEY).unwrap_or_default();
    {
        let mut set = blocked();
        set.clear();
        merge(&mut set, saved);
    }
    let ui = app.global::<Blacklist>();
    ui.on_select_tab(select_tab);
    ui.on_refresh(|| {
        scroll_top();
        load(true);
    });
    ui.on_load_more(|| load(false));
    ui.on_retry(retry);
    ui.on_clicked(open_online);
    ui.on_remove(ask_remove);
    ui.on_local_clicked(open_local);
    ui.on_local_remove(ask_local_remove);
    ui.on_add(open_prompt);
    ui.on_prompt_accept(|text| add_mid(text.as_str()));
    ui.on_prompt_cancel(close_prompt);
    ui.on_confirm_accept(confirm_accept);
    ui.on_confirm_cancel(confirm_cancel);
    let cards = UserSlots::new();
    ui.set_slots(cards.set());
    // 不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    let list = cards.shared();
    ui.on_arrange(move |view, fresh| list.arrange(&view, fresh));

    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        session,
        covers,
        store,
        tab: 0,
        items: Vec::new(),
        cards,
        phase: FeedPhase::Loading,
        error: String::new(),
        footer: FooterPhase::Idle,
        footer_error: String::new(),
        page: 1,
        total: None,
        end: false,
        loading: false,
        generation: 0,
        scroll_token: 0,
        pending: None,
    }));
    with_state(|s| publish_local(s, &blocked_mids()));
}

/// 点在线黑名单的一行进 UP 主空间（#459）。
fn open_online(i: i32) {
    let mid = usize::try_from(i)
        .ok()
        .and_then(|i| with_state(|s| s.items.get(i)?.mid).flatten());
    if let Some(mid) = mid {
        crate::nav::open_space(mid);
    }
}

/// 点本地屏蔽集合里的一个 mid 进 UP 主空间（#459）。
fn open_local(i: i32) {
    let mid = usize::try_from(i)
        .ok()
        .and_then(|i| blocked().get(i).copied());
    if let Some(mid) = mid {
        crate::nav::open_space(mid);
    }
}

// ------------------------------------------------------------------ 打开

/// 打开黑名单页（关注页右上角「黑名单管理」）。每次都是新页面，落在「本地」。
pub fn open() {
    let logged_in = with_state(|s| {
        s.tab = 0;
        s.pending = None;
        s.generation += 1;
        s.items.clear();
        s.cards.set_vec(Vec::new());
        s.page = 1;
        s.total = None;
        s.end = false;
        s.loading = false;
        s.footer = FooterPhase::Idle;
        let logged_in = s.session.main_account().is_some();
        if logged_in {
            s.phase = FeedPhase::Loading;
        } else {
            // 基线：没登录不发请求，在线标签显示「账号未登录」。
            s.phase = FeedPhase::Error;
            s.error = "账号未登录".to_owned();
        }
        publish_local(s, &blocked_mids());
        publish(s);
        logged_in
    })
    .unwrap_or(false);
    if let Some(app) = window() {
        let ui = app.global::<Blacklist>();
        ui.set_current_tab(0);
        ui.set_confirm_title("".into());
        ui.set_prompt_shown(false);
        app.invoke_open_page(PAGE);
    }
    scroll_top();
    // 基线 `onInit` 就取在线列表（不等切过去）。
    if logged_in {
        load(true);
    }
}

fn select_tab(i: i32) {
    with_state(|s| s.tab = i);
    if let Some(app) = window() {
        app.global::<Blacklist>().set_current_tab(i);
    }
}

// ------------------------------------------------------------------ 在线列表

fn scroll_top() {
    with_state(|s| {
        s.scroll_token = s.scroll_token.wrapping_add(1);
        if let Some(app) = s.window.upgrade() {
            app.global::<Blacklist>().set_scroll_token(s.scroll_token);
        }
    });
}

fn retry() {
    let fresh = with_state(|s| {
        if s.phase == FeedPhase::Ready {
            s.footer = FooterPhase::Idle;
            false
        } else {
            true
        }
    })
    .unwrap_or(true);
    load(fresh);
}

/// 只读却要 csrf 的接口（服务端要求）：上下文与 csrf 都来自主账号。
fn context(session: &Session) -> Result<RequestContext, DomainError> {
    session
        .account_for(api::BLACK_LIST)
        .as_ref()
        .and_then(bili_api::account_request::web_context)
        .ok_or_else(|| DomainError::new(ErrorKind::Auth, "账号未登录"))
}

fn load(fresh: bool) {
    let job = with_state(|s| {
        s.session.main_account()?;
        if fresh {
            s.generation += 1;
            s.page = 1;
            s.end = false;
            s.loading = false;
            s.footer = FooterPhase::Idle;
        } else if s.loading || s.end || s.phase != FeedPhase::Ready || s.footer != FooterPhase::Idle
        {
            return None;
        }
        s.loading = true;
        if !fresh {
            s.footer = FooterPhase::Loading;
        }
        publish(s);
        Some((s.page, s.generation, s.rt.clone(), s.session.clone()))
    })
    .flatten();
    let Some((page, generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let result = async {
            let ctx = context(&session)?;
            let csrf = ctx
                .csrf
                .as_ref()
                .map(|c| c.expose().clone())
                .unwrap_or_default();
            let transport = ReqwestTransport::new(TransportConfig::default());
            bili_api::user_list::fetch_black_list(&transport, &ctx, page, PAGE_SIZE, &csrf).await
        }
        .await;
        if let Err(e) = &result {
            crate::login::note_error_code(e.code());
        }
        let _ = slint::invoke_from_event_loop(move || loaded(generation, fresh, result));
    });
}

fn face_url(i: &BlackListItem) -> String {
    match i.face.as_deref() {
        Some(f) if !f.is_empty() => image_url::thumbnail(f, image_url::DEFAULT_QUALITY),
        _ => String::new(),
    }
}

/// 一行（基线 ListTile：头像、昵称、「添加时间: …」、「移除」）。
fn card(i: &BlackListItem, utc_offset: i64) -> FollowCard {
    FollowCard {
        name: i.uname.clone().unwrap_or_default().into(),
        sign: format!(
            "添加时间: {}",
            display_format::full_date_seconds(i.mtime.unwrap_or(0), utc_offset)
        )
        .into(),
        face_url: face_url(i).into(),
        verify: -1,
        show_button: true,
        button_text: "移除".into(),
        ..Default::default()
    }
}

fn utc_offset() -> i64 {
    i64::from(chrono::Local::now().offset().local_minus_utc())
}

fn loaded(generation: u64, fresh: bool, result: Result<BlackList, DomainError>) {
    with_state(|s| {
        if s.generation != generation {
            return;
        }
        s.loading = false;
        match result {
            Ok(page) => {
                if fresh {
                    s.items.clear();
                    s.cards.set_vec(Vec::new());
                }
                let from = s.cards.row_count();
                let offset = utc_offset();
                s.cards.extend(page.list.iter().map(|i| card(i, offset)));
                // 取到的人并进本地集合（见模块文档）。
                let mids: Vec<i64> = page.list.iter().filter_map(|i| i.mid).collect();
                edit_local(s, |set| merge(set, mids));
                let empty = page.list.is_empty();
                s.items.extend(page.list);
                s.total = page.total;
                s.page += 1;
                s.end = empty || mine::reached_total(s.items.len(), s.total);
                s.phase = FeedPhase::Ready;
                s.error.clear();
                s.footer = if s.end {
                    FooterPhase::End
                } else {
                    FooterPhase::Idle
                };
                load_faces(s, from);
            }
            Err(e) => {
                if fresh || s.items.is_empty() {
                    s.phase = FeedPhase::Error;
                    s.error = e.detail().to_owned();
                } else {
                    s.footer = FooterPhase::Error;
                    s.footer_error = e.detail().to_owned();
                }
            }
        }
        publish(s);
    });
}

fn publish(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<Blacklist>();
    ui.set_items(s.cards.source());
    ui.set_phase(s.phase);
    ui.set_refreshing(s.loading && s.footer != FooterPhase::Loading);
    ui.set_error(s.error.as_str().into());
    ui.set_footer(s.footer);
    ui.set_footer_error(s.footer_error.as_str().into());
}

fn load_faces(s: &State, from: usize) {
    let generation = s.generation;
    for row in from..s.cards.row_count() {
        let Some(url) = s
            .cards
            .row_data(row)
            .map(|c| c.face_url.to_string())
            .filter(|u| !u.is_empty())
        else {
            continue;
        };
        if let Some(px) = s.covers.cached(&url) {
            put_face(s, row, &url, px);
            continue;
        }
        let covers = s.covers.clone();
        s.rt.spawn(async move {
            if let Some(px) = covers.load(&url).await {
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| {
                        if s.generation == generation {
                            put_face(s, row, &url, px);
                        }
                    });
                });
            }
        });
    }
}

fn put_face(s: &State, row: usize, url: &str, px: crate::covers::Pixels) {
    if let Some(mut card) = s.cards.row_data(row)
        && card.face_url.as_str() == url
    {
        card.face = Image::from_rgba8(px);
        s.cards.set_row_data(row, card);
    }
}

// ------------------------------------------------------------------ 移除

fn ask(pending: Pending, title: String) {
    with_state(|s| s.pending = Some(pending));
    if let Some(app) = window() {
        app.global::<Blacklist>().set_confirm_title(title.into());
    }
}

/// 在线第 `i` 行的「移除」：先确认（基线 `onRemove` 的 `showConfirmDialog`）。
fn ask_remove(i: i32) {
    let Some((mid, name)) = usize::try_from(i)
        .ok()
        .and_then(|i| {
            with_state(|s| {
                let item = s.items.get(i)?;
                Some((item.mid?, item.uname.clone().unwrap_or_default()))
            })
        })
        .flatten()
    else {
        return;
    };
    ask(Pending::Online(mid), format!("确定将 {name} 移出黑名单？"));
}

/// 本地第 `i` 个长按 / 右键（基线 `onLongPress`）。
fn ask_local_remove(i: i32) {
    let Some(mid) = usize::try_from(i)
        .ok()
        .and_then(|i| blocked().get(i).copied())
    else {
        return;
    };
    ask(Pending::Local(mid), "确定移除该用户？".to_owned());
}

/// 确认框开着没有（返回键先关它）。
pub fn confirm_open() -> bool {
    window().is_some_and(|app| !app.global::<Blacklist>().get_confirm_title().is_empty())
}

pub fn confirm_cancel() {
    with_state(|s| s.pending = None);
    if let Some(app) = window() {
        app.global::<Blacklist>().set_confirm_title("".into());
    }
}

fn confirm_accept() {
    let pending = with_state(|s| s.pending.take()).flatten();
    confirm_cancel();
    match pending {
        Some(Pending::Local(mid)) => {
            with_state(|s| edit_local(s, |set| forget(set, mid)));
        }
        Some(Pending::Online(mid)) => remove_online(mid),
        None => {}
    }
}

/// 移出黑名单（`relation/modify act=6`）。成功后去掉这一行、总数减一、从本地
/// 集合删掉（基线 `onRemove` + 页面里的 `blackMids.remove`）。
fn remove_online(mid: i64) {
    let Some((rt, session)) = with_state(|s| (s.rt.clone(), s.session.clone())) else {
        return;
    };
    rt.spawn(async move {
        let result = async {
            let ctx = crate::follow::relation_mod_context(&session, mid)?;
            let prepared = bili_api::video_write::relation_mod_request(
                mid,
                ACT_REMOVE_BLACK,
                RE_SRC,
                bili_api::defaults::PC_USER_AGENT,
            );
            let transport = ReqwestTransport::new(TransportConfig::default());
            bili_api::video_write::send_write(&transport, &ctx, &prepared).await
        }
        .await;
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok(()) => {
                with_state(|s| {
                    if let Some(row) = s.items.iter().position(|i| i.mid == Some(mid)) {
                        s.items.remove(row);
                        s.cards.remove(row);
                    }
                    s.total = s.total.map(|t| t - 1);
                    edit_local(s, |set| forget(set, mid));
                    publish(s);
                });
                toast("移除成功");
            }
            Err(e) => toast(e.detail()),
        });
    });
}

// ------------------------------------------------------------------ 添加

fn open_prompt() {
    if let Some(app) = window() {
        app.global::<Blacklist>().set_prompt_shown(true);
    }
}

/// 输入框开着没有（返回键先关它）。
pub fn prompt_open() -> bool {
    window().is_some_and(|app| app.global::<Blacklist>().get_prompt_shown())
}

pub fn close_prompt() {
    if let Some(app) = window() {
        app.global::<Blacklist>().set_prompt_shown(false);
    }
}

/// 把一个人加进本地屏蔽集合（空间页的「本地屏蔽」，#460；基线
/// `Pref.setBlackMid`）。已经在里面的不重复加。
pub fn block_local(mid: i64) {
    with_state(|s| edit_local(s, |set| merge(set, [mid])));
}

/// 「屏蔽用户」确认（基线 `_onAddMid`）：空串什么也不做，解析不了提示错误。
/// 已经在集合里的照样提示成功（基线 `Set.add`）。
fn add_mid(text: &str) {
    close_prompt();
    let text = text.trim();
    if text.is_empty() {
        return;
    }
    match text.parse::<i64>() {
        Ok(mid) => {
            with_state(|s| edit_local(s, |set| merge(set, [mid])));
            toast("屏蔽成功");
        }
        Err(e) => toast(&e.to_string()),
    }
}

// ------------------------------------------------------------------ 调试

/// `KK_NAV` 里 `blacklist…` 那几个动作，`rest` 是去掉 `blacklist` 之后的部分。
pub fn debug_run(rest: &str) {
    if rest.is_empty() {
        open();
    } else if let Some(n) = rest.strip_prefix("-tab=").and_then(|n| n.parse().ok()) {
        select_tab(n);
    } else if let Some(n) = rest
        .strip_prefix("-local-remove=")
        .and_then(|n| n.parse().ok())
    {
        ask_local_remove(n);
    } else if let Some(n) = rest.strip_prefix("-remove=").and_then(|n| n.parse().ok()) {
        ask_remove(n);
    } else if rest == "-ok" {
        confirm_accept();
    } else if rest == "-add" {
        open_prompt();
    } else if let Some(mid) = rest.strip_prefix("-add=") {
        add_mid(mid);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_keeps_order_and_skips_duplicates() {
        let mut set = vec![3, 1];
        assert!(merge(&mut set, [1, 5, 3, 2]));
        assert_eq!(set, [3, 1, 5, 2]);
        assert!(!merge(&mut set, [5]));
    }

    #[test]
    fn forget_removes_only_that_mid() {
        let mut set = vec![3, 1, 5];
        assert!(forget(&mut set, 1));
        assert_eq!(set, [3, 5]);
        assert!(!forget(&mut set, 9));
    }

    #[test]
    fn card_reads_like_the_baseline_tile() {
        let item = BlackListItem {
            mid: Some(7),
            // 2026-11-28 12:00:00 +08:00
            mtime: Some(1_795_838_400),
            uname: Some("甲".to_owned()),
            face: None,
        };
        let c = card(&item, 8 * 3600);
        assert_eq!(c.name.as_str(), "甲");
        assert_eq!(c.sign.as_str(), "添加时间: 2026-11-28 12:00:00");
        assert_eq!(c.button_text.as_str(), "移除");
        assert!(c.show_button);
        assert_eq!(c.verify, -1);
    }
}
