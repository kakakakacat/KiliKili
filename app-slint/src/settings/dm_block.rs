//! 弹幕屏蔽页（#620，页号 [`PAGE`]；对应基线 `v0.1.0:lib/pages/danmaku_block/`）。
//!
//! - **入口**：弹幕设置的「弹幕屏蔽」、播放器底栏的「屏蔽」（视频；基线在视频页
//!   头部菜单的 `/danmakuBlock`，Slint 视频页还没有那个菜单，挨着弹幕开关放）。
//! - **取数**：打开就取云端规则（`bili_api::danmaku_filter::fetch_danmaku_filter`，
//!   分组在 `bili_domain::danmaku_filter`），取的过程中显示「正在同步弹幕屏蔽
//!   规则……」（基线是转圈遮罩）；服务端给了 `toast` 就提示。失败提示原文。
//! - **三个标签**「关键词(n)」「正则(n)」「用户(n)」：每条右边「编辑」（用户没有）
//!   与「删除」。删除先确认「确定删除该规则？」，成功提示「删除成功」。
//! - **添加 / 编辑**：右下角「添加」按当前标签弹输入框（标题「添加新的关键词规则」
//!   等、提示文案同基线，用户标签只收数字）；与初值相同时不发（[`check_input`]）。
//!   编辑 = 先删旧的、再加新的（基线同，删失败也照样加）。用户标签发给服务端的是
//!   UID 的 CRC32（[`user_filter`]），列表显示的也是它（基线同）。成功提示
//!   「添加成功」，新的接在列表末尾。
//! - **离开**：取到过规则就把三组存进本地存储（`danmaku_filter_rules` 键，基线
//!   `LocalCacheKey.danmakuFilterRules`）并交给弹幕层（[`crate::danmaku::set_rules`]），
//!   下一个视频起生效；启动时从本地存储读回来（[`install`]）。
//!
//! 与基线的差别：取失败时基线离开也会把空列表写进缓存（等于清空本地规则），这里
//! 没取到就不写；删除按规则 id 找那一条，不按下标（请求在途时列表可能变了）；
//! 标签只能点、不能左右滑；正则里有两端语义不同的构造（`\d`、`\b`、`{n,m}`）或
//! Rust 编不过的，那一条不生效，离开时提示条数（`FilterRules::from_user_rules`）。
//!
//! 调试（`KK_NAV`）：`settings-dm-block` 打开，`settings-dm-block-tab=n` 切标签，
//! `settings-dm-block-add` 弹添加框，`settings-dm-block-edit=n` 编辑当前标签第 n 条，
//! `settings-dm-block-input=<文字>` 在开着的框里填好并确定，
//! `settings-dm-block-remove=n` 点第 n 条的删除，`settings-dm-block-ok` 点确认框的
//! 「确定」（写操作要登录，会真的改云端规则）。

use std::cell::RefCell;

use bili_api::danmaku_filter::{
    add_danmaku_filter, del_danmaku_filter, fetch_danmaku_filter, kind, path,
};
use bili_api::http::{RequestContext, TransportConfig};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_danmaku::rule::FilterRules;
use bili_domain::danmaku_filter::{DanmakuFilter, FilterRule, check_input, user_filter};
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use super::{toast, window, with_state};
use crate::store::Store;
use crate::{AppWindow, DanmakuBlock};

/// 页号（`app.slint` 的 `page`），挨着设置的子页。
pub const PAGE: i32 = 84;

/// 本地存储里的键（基线 `LocalCacheKey.danmakuFilterRules`）。
pub(crate) const STORE_KEY: &str = "danmaku_filter_rules";

/// 三个标签的名字，下标就是服务端的 `type`（基线 `DmBlockType`）。
const LABELS: [&str; 3] = ["关键词", "正则", "用户"];

/// 输入框上方的说明（基线 `_showAddDialog` 的 `hintText`）。
const HINTS: [&str; 3] = [
    "输入过滤的关键词，其它类别请切换标签页后添加",
    "输入//之间的正则表达式，无需包含头尾的\"/\"",
    "输入用户UID",
];

/// 存进本地存储的形状：只留 `filter`，同基线 `RuleFilter` 存的东西。
#[derive(Serialize, Deserialize, Default)]
struct Cached {
    keywords: Vec<String>,
    patterns: Vec<String>,
    users: Vec<String>,
}

impl Cached {
    fn compile(&self) -> (FilterRules, usize) {
        FilterRules::from_user_rules(&self.keywords, &self.patterns, &self.users)
    }
}

/// 开着的输入框。
struct Prompt {
    tab: usize,
    initial: String,
    /// 编辑时是被替换的那条的 id。
    edit: Option<i64>,
}

#[derive(Default)]
struct BlockState {
    open: bool,
    /// 每次打开、离开都加一，对不上的回调丢掉。
    generation: u64,
    /// 取到过云端规则。
    loaded: bool,
    rules: [Vec<FilterRule>; 3],
    prompt: Option<Prompt>,
    /// 确认框在问的：（标签, 规则 id）。
    pending: Option<(usize, i64)>,
}

crate::ui_local::ui_local! {
    static BLOCK: RefCell<BlockState> = RefCell::new(BlockState::default());
}

/// 接到窗口上，并把上次存下的规则交给弹幕层。
pub fn install(app: &AppWindow, store: &Store) {
    let ui = app.global::<DanmakuBlock>();
    ui.on_add(|| {
        let tab = current_tab();
        show_prompt(tab, String::new(), None);
    });
    ui.on_edit(|i| {
        if let Some(i) = super::index(i) {
            edit(i);
        }
    });
    ui.on_remove(|i| {
        if let Some(i) = super::index(i) {
            ask_remove(i);
        }
    });
    ui.on_prompt_accept(|text| prompt_accept(text.as_str()));
    ui.on_prompt_cancel(close_prompt);
    ui.on_confirm_accept(confirm_accept);
    ui.on_confirm_cancel(close_confirm);

    if let Some(cached) = store.get::<Cached>(STORE_KEY) {
        let (rules, skipped) = cached.compile();
        if skipped > 0 {
            eprintln!("[dm_block] 本地弹幕屏蔽规则里有 {skipped} 条正则不受支持，已忽略");
        }
        crate::danmaku::set_rules(rules);
    }
}

fn current_tab() -> usize {
    window()
        .and_then(|app| super::index(app.global::<DanmakuBlock>().get_current_tab()))
        .filter(|t| *t < LABELS.len())
        .unwrap_or(0)
}

fn publish(b: &BlockState) {
    let Some(app) = window() else { return };
    let ui = app.global::<DanmakuBlock>();
    let list = |i: usize| {
        let v: Vec<SharedString> = b.rules[i]
            .iter()
            .map(|r| r.filter.as_str().into())
            .collect();
        ModelRc::new(VecModel::from(v))
    };
    ui.set_keywords(list(0));
    ui.set_patterns(list(1));
    ui.set_users(list(2));
}

// ─────────────────────────── 打开、取数与离开 ───────────────────────────

/// 打开本页（弹幕设置的「弹幕屏蔽」、播放器底栏的「屏蔽」）。
pub fn open() {
    BLOCK.with_borrow_mut(|b| {
        let generation = b.generation + 1;
        *b = BlockState {
            open: true,
            generation,
            ..BlockState::default()
        };
        publish(b);
    });
    if let Some(app) = window() {
        let ui = app.global::<DanmakuBlock>();
        ui.set_current_tab(0);
        ui.set_confirm_shown(false);
        ui.set_prompt_shown(false);
        ui.set_loading(true);
    }
    crate::nav::open_page(PAGE);
    fetch();
}

/// 基线 `queryDanmakuFilter`。
fn fetch() {
    let Some(generation) = BLOCK.with_borrow(|b| b.open.then_some(b.generation)) else {
        return;
    };
    let Some((rt, session)) = with_state(|s| (s.rt.clone(), s.session.clone())) else {
        return;
    };
    rt.spawn(async move {
        let anon = session.get().await;
        let ctx = session.context(&anon, path::DANMAKU_FILTER);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result = fetch_danmaku_filter(&transport, &ctx)
            .await
            .map_err(|e| e.detail().to_owned());
        let _ = slint::invoke_from_event_loop(move || on_loaded(generation, result));
    });
}

fn on_loaded(generation: u64, result: Result<DanmakuFilter, String>) {
    let current = BLOCK.with_borrow(|b| b.open && b.generation == generation);
    if !current {
        return;
    }
    if let Some(app) = window() {
        app.global::<DanmakuBlock>().set_loading(false);
    }
    match result {
        Ok(filter) => {
            BLOCK.with_borrow_mut(|b| {
                b.loaded = true;
                b.rules[0].extend(filter.keywords);
                b.rules[1].extend(filter.patterns);
                b.rules[2].extend(filter.users);
                publish(b);
            });
            if let Some(t) = filter.toast {
                toast(&t);
            }
        }
        Err(e) => toast(&e),
    }
}

/// 离开这一页（`settings::page_shown` 在换到别的页时调）：取到过规则就存下来、
/// 交给弹幕层（基线 `dispose`）。
pub fn leave() {
    let cached = BLOCK.with_borrow_mut(|b| {
        if !b.open {
            return None;
        }
        b.open = false;
        b.generation += 1;
        b.prompt = None;
        b.pending = None;
        b.loaded.then(|| {
            let filters = |i: usize| b.rules[i].iter().map(|r| r.filter.clone()).collect();
            Cached {
                keywords: filters(0),
                patterns: filters(1),
                users: filters(2),
            }
        })
    });
    if let Some(app) = window() {
        let ui = app.global::<DanmakuBlock>();
        ui.set_confirm_shown(false);
        ui.set_prompt_shown(false);
    }
    let Some(cached) = cached else { return };
    with_state(|s| s.store.set(STORE_KEY, &cached));
    let (rules, skipped) = cached.compile();
    crate::danmaku::set_rules(rules);
    if skipped > 0 {
        toast(&format!("有 {skipped} 条正则不受支持，已忽略"));
    }
}

/// 输入框或确认框开着时，返回先关它。
pub fn close_top() -> bool {
    let (prompt, confirm) = BLOCK.with_borrow(|b| (b.prompt.is_some(), b.pending.is_some()));
    if prompt {
        close_prompt();
    } else if confirm {
        close_confirm();
    }
    prompt || confirm
}

// ─────────────────────────── 添加、编辑与删除 ───────────────────────────

fn show_prompt(tab: usize, initial: String, edit: Option<i64>) {
    let Some(app) = window() else { return };
    let opened = BLOCK.with_borrow_mut(|b| {
        if !b.open {
            return false;
        }
        b.prompt = Some(Prompt {
            tab,
            initial: initial.clone(),
            edit,
        });
        true
    });
    if !opened {
        return;
    }
    let ui = app.global::<DanmakuBlock>();
    let verb = if edit.is_some() {
        "编辑"
    } else {
        "添加新的"
    };
    ui.set_prompt_title(format!("{verb}{}规则", LABELS[tab]).into());
    ui.set_prompt_hint(HINTS[tab].into());
    ui.set_prompt_number(tab == kind_index(kind::USER));
    ui.set_prompt_text(initial.into());
    ui.set_prompt_shown(true);
}

fn close_prompt() {
    BLOCK.with_borrow_mut(|b| b.prompt = None);
    if let Some(app) = window() {
        app.global::<DanmakuBlock>().set_prompt_shown(false);
    }
}

fn close_confirm() {
    BLOCK.with_borrow_mut(|b| b.pending = None);
    if let Some(app) = window() {
        app.global::<DanmakuBlock>().set_confirm_shown(false);
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0..=2
const fn kind_index(kind: i64) -> usize {
    kind as usize
}

/// 用户标签只收数字（基线 `FilteringTextInputFormatter.digitsOnly`）。
fn normalize_input(tab: usize, text: &str) -> String {
    if tab == kind_index(kind::USER) {
        text.chars().filter(char::is_ascii_digit).collect()
    } else {
        text.to_owned()
    }
}

/// 编辑第 `i` 条（当前标签；用户标签没有编辑）。
fn edit(i: usize) {
    let tab = current_tab();
    if tab == kind_index(kind::USER) {
        return;
    }
    let rule = BLOCK.with_borrow(|b| b.rules[tab].get(i).map(|r| (r.filter.clone(), r.id)));
    if let Some((filter, id)) = rule {
        show_prompt(tab, filter, Some(id));
    }
}

/// 「确定」（基线 `_showAddDialog` 的 `onPressed`）。
fn prompt_accept(text: &str) {
    let Some((tab, initial, edit)) = BLOCK.with_borrow(|b| {
        b.prompt
            .as_ref()
            .map(|p| (p.tab, p.initial.clone(), p.edit))
    }) else {
        return;
    };
    let input = normalize_input(tab, text);
    if let Err(msg) = check_input(&input, &initial) {
        toast(msg);
        return;
    }
    close_prompt();
    let Some((generation, ctx, rt)) = write_job() else {
        return;
    };
    // 服务端的 `type` 就是标签下标。
    let kind = i64::try_from(tab).unwrap_or(0);
    let filter = if tab == kind_index(kind::USER) {
        user_filter(&input)
    } else {
        input
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        if let Some(id) = edit {
            let result = del_danmaku_filter(&transport, &ctx, id).await;
            let _ = slint::invoke_from_event_loop(move || on_deleted(generation, tab, id, result));
        }
        let result = add_danmaku_filter(&transport, &ctx, &filter, kind).await;
        let _ = slint::invoke_from_event_loop(move || on_added(generation, tab, result));
    });
}

/// 一次写请求要的东西：代、带凭据的上下文、运行时。未登录时提示并返回 `None`。
fn write_job() -> Option<(u64, RequestContext, tokio::runtime::Handle)> {
    let generation = BLOCK.with_borrow(|b| b.open.then_some(b.generation))?;
    let job = with_state(|s| {
        let ctx = s
            .session
            .account_for(path::DANMAKU_FILTER_ADD)
            .as_ref()
            .and_then(bili_api::account_request::web_context)?;
        Some((ctx, s.rt.clone()))
    })
    .flatten();
    let Some((ctx, rt)) = job else {
        toast("账号未登录");
        return None;
    };
    Some((generation, ctx, rt))
}

fn on_added(
    generation: u64,
    tab: usize,
    result: Result<FilterRule, bili_domain::error::DomainError>,
) {
    let current = BLOCK.with_borrow(|b| b.open && b.generation == generation);
    if !current {
        return;
    }
    match result {
        Ok(rule) => {
            BLOCK.with_borrow_mut(|b| {
                b.rules[tab].push(rule);
                publish(b);
            });
            toast("添加成功");
        }
        Err(e) => toast(e.detail()),
    }
}

fn on_deleted(
    generation: u64,
    tab: usize,
    id: i64,
    result: Result<(), bili_domain::error::DomainError>,
) {
    let current = BLOCK.with_borrow(|b| b.open && b.generation == generation);
    if !current {
        return;
    }
    match result {
        Ok(()) => {
            BLOCK.with_borrow_mut(|b| {
                remove_by_id(&mut b.rules[tab], id);
                publish(b);
            });
            toast("删除成功");
        }
        Err(e) => toast(e.detail()),
    }
}

/// 点第 `i` 条的「删除」：先确认（基线 `showConfirmDialog`）。
fn ask_remove(i: usize) {
    let tab = current_tab();
    let asked = BLOCK.with_borrow_mut(|b| {
        let id = b.rules[tab].get(i)?.id;
        b.pending = Some((tab, id));
        Some(())
    });
    if asked.is_some()
        && let Some(app) = window()
    {
        app.global::<DanmakuBlock>().set_confirm_shown(true);
    }
}

fn confirm_accept() {
    let pending = BLOCK.with_borrow_mut(|b| b.pending.take());
    if let Some(app) = window() {
        app.global::<DanmakuBlock>().set_confirm_shown(false);
    }
    let Some((tab, id)) = pending else { return };
    let Some((generation, ctx, rt)) = write_job() else {
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result = del_danmaku_filter(&transport, &ctx, id).await;
        let _ = slint::invoke_from_event_loop(move || on_deleted(generation, tab, id, result));
    });
}

fn remove_by_id(list: &mut Vec<FilterRule>, id: i64) {
    if let Some(i) = list.iter().position(|r| r.id == id) {
        list.remove(i);
    }
}

// ─────────────────────────── 调试 ───────────────────────────

/// 调试（`KK_NAV=…:settings-dm-block…`，前缀已去掉）。认得就返回 `true`。
pub fn debug_run(rest: &str) -> bool {
    if rest.is_empty() {
        open();
    } else if rest == "-add" {
        show_prompt(current_tab(), String::new(), None);
    } else if rest == "-ok" {
        confirm_accept();
    } else if let Some(n) = rest.strip_prefix("-tab=").and_then(|n| n.parse().ok()) {
        if let Some(app) = window() {
            app.global::<DanmakuBlock>().set_current_tab(n);
        }
    } else if let Some(text) = rest.strip_prefix("-input=") {
        prompt_accept(text);
    } else if let Some(n) = rest.strip_prefix("-edit=").and_then(|n| n.parse().ok()) {
        edit(n);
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
        assert_eq!(normalize_input(2, "12a3 4"), "1234");
        assert_eq!(normalize_input(0, " 关键 词 "), " 关键 词 ");
        assert_eq!(normalize_input(1, "a\\d"), "a\\d");
    }

    #[test]
    fn labels_follow_server_kinds() {
        assert_eq!(LABELS[kind_index(kind::KEYWORD)], "关键词");
        assert_eq!(LABELS[kind_index(kind::PATTERN)], "正则");
        assert_eq!(LABELS[kind_index(kind::USER)], "用户");
    }

    #[test]
    fn removal_matches_by_id() {
        let rule = |id| FilterRule {
            id,
            kind: 0,
            filter: format!("r{id}"),
        };
        let mut list = vec![rule(1), rule(2), rule(3)];
        remove_by_id(&mut list, 2);
        assert_eq!(list, [rule(1), rule(3)]);
        remove_by_id(&mut list, 9);
        assert_eq!(list.len(), 2);
    }
}
