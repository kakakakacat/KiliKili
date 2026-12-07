//! 关注分组管理与「设置关注分组」面板（#430，EPIC #351 模块 5）。
//!
//! 对应 Flutter `FollowPage._onHandleTag` / `FollowController.onUpdateTag` /
//! `onDelTag` / `onCreateFavTag`、`RequestUtils.createFavTag`、
//! `FollowTagSortPage` 与 `GroupPanel`。接口都在 Rust（`bili_api::relation` 的
//! `create_follow_tag` / `update_follow_tag` / `del_follow_tag` / `add_users`，
//! `bili_api::follow::sort_follow_tag`），面板去掉默认分组、勾选后的人数、
//! 提交串与按钮文案、保存后的结果码在 `bili_domain::mine`（#420、#430）；
//! 「哪些是自建分组」在 `bili_domain::user_list`。这里只管什么时候发、把结果
//! 摆到界面上。
//!
//! - **关注页的分组管理**（自己的关注才有）：顶栏「＋」弹「新建分组」输入框，
//!   成功后接到标签末尾（分组没取到时重取分组，同基线）；长按 / 右键自建
//!   分组弹「修改名称 / 删除分组」，改名框预填原名、空名不提交，删除先确认
//!   「删除后，该分组下的用户依旧保留？」。名称最多 16 字（基线输入框的
//!   `LengthLimitingTextInputFormatter(16)`，这里在输入时截断）。
//! - **分组排序**（页号 [`SORT_PAGE`]）：分组取到了才进得去（基线
//!   `followState is Success`）。固定分组置灰带锁、不可动，自建分组每行
//!   「上移 / 下移」（基线是拖动）；没有自建分组时没有「完成」。提交自建分组
//!   的新顺序，成功后关注页按新顺序重排标签、返回。
//! - **设置关注分组面板**：[`open_panel`] 带对方 `mid`、他现在所在的分组
//!   （`relation.tag`，原样作为初始勾选，同基线）和保存成功后的回调。列出
//!   自己的分组（去掉默认分组），勾 / 取消时人数即时 ±1，一个都没勾时按钮是
//!   「保存至默认分组」（提交 `0`）。面板里也能新建分组：建好接到末尾、人数 1、
//!   直接勾上。分组没取到时点保存只关面板（同基线）。挂在窗口最上层，详情页
//!   的关注按钮与个人空间（模块 6）直接调 [`open_panel`]。
//! - 特别关注就是 `-10` 这个分组：面板里勾 / 取消它即加入 / 移出；「已关注」
//!   菜单里的「加入 / 移除特别关注」在 #429 已接好。
//!
//! 调试（`KK_NAV`，接在 `follow` 后面）：`follow-tag-create`、
//! `follow-tag-menu=n`（第 n 个标签的管理菜单）、`follow-tag-rename`、
//! `follow-tag-delete`、`follow-tag-text=文字`（改输入框）、`follow-tag-ok`
//! （输入框 / 确认框点确认）、`follow-tag-sort`、`follow-tag-move=a-b`、
//! `follow-tag-sort-done`；面板 `follow-group=<mid>`、`follow-group-toggle=n`、
//! `follow-group-create`、`follow-group-save`。

use std::cell::RefCell;
use std::sync::Arc;

use bili_api::http::{RequestContext, TransportConfig};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::mine;
use bili_domain::user_list::FollowTag;
use slint::{ComponentHandle, ModelRc, VecModel, Weak};
use tokio::runtime::Handle;

use crate::session::{Session, api};
use crate::{AppWindow, FeedPhase, FollowTags, GroupRow, TagSortRow};

/// 关注分组排序页的页号（`app.slint` 的 `page`）。
pub const SORT_PAGE: i32 = 26;
/// 分组名最多几个字（基线 `LengthLimitingTextInputFormatter(16)`）。
const NAME_MAX: usize = 16;

/// 面板保存成功后交给调用方：保存后的分组（勾选顺序）。
type OnSaved = Box<dyn FnOnce(Vec<i64>)>;

/// 输入框是为谁开的。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Prompt {
    /// 新建分组：`panel` 为真是面板里点的，否则是关注页顶栏。
    Create {
        panel: bool,
    },
    Rename {
        tagid: i64,
    },
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    // ---- 关注页的分组管理
    /// 管理菜单 / 删除确认针对的分组。
    menu_tag: Option<(i64, String)>,
    menu_shown: bool,
    confirm_shown: bool,
    prompt: Option<Prompt>,
    // ---- 排序页
    fixed: Vec<FollowTag>,
    custom: Vec<FollowTag>,
    sort_submitting: bool,
    // ---- 设置分组面板
    panel_shown: bool,
    panel_mid: i64,
    panel_phase: FeedPhase,
    /// 与界面上的行一一对应；`count` 已带本次勾选的增减。
    panel_rows: Vec<FollowTag>,
    /// 当前勾选，按勾选顺序（基线 `Set<int>` 保序）。
    panel_selected: Vec<i64>,
    panel_submitting: bool,
    on_saved: Option<OnSaved>,
    /// 每次开面板 / 关面板加一，丢掉旧结果。
    panel_generation: u64,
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

/// 写操作的请求上下文：要带 csrf，没登录就没有。
fn write_context(session: &Session, path: &str) -> Result<RequestContext, DomainError> {
    session
        .account_for(path)
        .as_ref()
        .and_then(bili_api::account_request::web_context)
        .ok_or_else(|| DomainError::new(ErrorKind::Auth, "请先登录"))
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, session: Arc<Session>) {
    let ui = app.global::<FollowTags>();
    ui.on_menu_choose(menu_choose);
    ui.on_menu_close(close_menu);
    ui.on_prompt_edited(|text| {
        let clamped = clamp_name(&text);
        if clamped != text.as_str()
            && let Some(app) = window()
        {
            app.global::<FollowTags>().set_prompt_text(clamped.into());
        }
    });
    ui.on_prompt_accept(prompt_accept);
    ui.on_prompt_cancel(close_prompt);
    ui.on_confirm_accept(confirm_delete);
    ui.on_confirm_cancel(close_confirm);
    ui.on_sort_move(sort_move);
    ui.on_sort_submit(sort_submit);
    ui.on_panel_toggle(panel_toggle);
    ui.on_panel_save(panel_save);
    ui.on_panel_close(close_panel);
    ui.on_panel_create(|| show_prompt(Prompt::Create { panel: true }, ""));
    ui.on_panel_retry(load_panel);
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        session,
        menu_tag: None,
        menu_shown: false,
        confirm_shown: false,
        prompt: None,
        fixed: Vec::new(),
        custom: Vec::new(),
        sort_submitting: false,
        panel_shown: false,
        panel_mid: 0,
        panel_phase: FeedPhase::Loading,
        panel_rows: Vec::new(),
        panel_selected: Vec::new(),
        panel_submitting: false,
        on_saved: None,
        panel_generation: 0,
    }));
}

/// 输入框里的分组名截到 [`NAME_MAX`] 个字。
fn clamp_name(text: &str) -> String {
    text.chars().take(NAME_MAX).collect()
}

/// 有叠层开着就关掉最上面那个，返回是否关了（返回键先关它）。
pub fn close_top() -> bool {
    let (prompt, confirm, menu, panel) = with_state(|s| {
        (
            s.prompt.is_some(),
            s.confirm_shown,
            s.menu_shown,
            s.panel_shown,
        )
    })
    .unwrap_or_default();
    if prompt {
        close_prompt();
    } else if confirm {
        close_confirm();
    } else if menu {
        close_menu();
    } else if panel {
        close_panel();
    } else {
        return false;
    }
    true
}

// ------------------------------------------------------------ 菜单与输入框

/// 关注页长按 / 右键一个自建分组（`follow.rs` 已判过是自建分组）。
pub fn show_menu(tagid: i64, name: String) {
    with_state(|s| {
        s.menu_tag = Some((tagid, name.clone()));
        s.menu_shown = true;
    });
    if let Some(app) = window() {
        // 名字只用来判开没开；空名也要能弹。
        let shown = if name.is_empty() {
            " ".to_owned()
        } else {
            name
        };
        app.global::<FollowTags>().set_menu_name(shown.into());
    }
}

fn close_menu() {
    with_state(|s| s.menu_shown = false);
    if let Some(app) = window() {
        app.global::<FollowTags>().set_menu_name("".into());
    }
}

fn menu_choose(choice: i32) {
    let tag = with_state(|s| s.menu_tag.clone()).flatten();
    close_menu();
    let Some((tagid, name)) = tag else { return };
    if choice == 0 {
        show_prompt(Prompt::Rename { tagid }, &name);
    } else {
        with_state(|s| s.confirm_shown = true);
        if let Some(app) = window() {
            app.global::<FollowTags>().set_confirm_shown(true);
        }
    }
}

/// 关注页顶栏的「＋」（基线 `RequestUtils.createFavTag`）。
pub fn create_tag() {
    show_prompt(Prompt::Create { panel: false }, "");
}

fn show_prompt(prompt: Prompt, text: &str) {
    with_state(|s| s.prompt = Some(prompt));
    if let Some(app) = window() {
        let ui = app.global::<FollowTags>();
        ui.set_prompt_text(text.into());
        ui.set_prompt_title(
            match prompt {
                Prompt::Create { .. } => "新建分组",
                Prompt::Rename { .. } => "编辑分组名称",
            }
            .into(),
        );
    }
}

fn close_prompt() {
    with_state(|s| s.prompt = None);
    if let Some(app) = window() {
        app.global::<FollowTags>().set_prompt_title("".into());
    }
}

/// 输入框点「确认」：先关框再发请求（基线 `showConfirmDialog`）。
fn prompt_accept() {
    let Some(prompt) = with_state(|s| s.prompt).flatten() else {
        return;
    };
    let name = window()
        .map(|app| clamp_name(&app.global::<FollowTags>().get_prompt_text()))
        .unwrap_or_default();
    close_prompt();
    match prompt {
        // 基线新建不判空，空名交给服务端报错。
        Prompt::Create { panel } => send_create(name, panel),
        // 基线改名空名不提交。
        Prompt::Rename { tagid } if !name.is_empty() => send_rename(tagid, name),
        Prompt::Rename { .. } => {}
    }
}

fn session_rt() -> Option<(Handle, Arc<Session>)> {
    with_state(|s| (s.rt.clone(), s.session.clone()))
}

fn send_create(name: String, panel: bool) {
    let Some((rt, session)) = session_rt() else {
        return;
    };
    rt.spawn(async move {
        let result = match write_context(&session, api::CREATE_FOLLOW_TAG) {
            Ok(ctx) => {
                let transport = ReqwestTransport::new(TransportConfig::default());
                bili_api::relation::create_follow_tag(&transport, &ctx, &name).await
            }
            Err(e) => Err(e),
        };
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok(tagid) => {
                if panel {
                    panel_tag_created(tagid, name);
                } else {
                    crate::follow::tag_created(tagid, name);
                }
                toast("创建成功");
            }
            Err(e) => toast(e.detail()),
        });
    });
}

fn send_rename(tagid: i64, name: String) {
    let Some((rt, session)) = session_rt() else {
        return;
    };
    rt.spawn(async move {
        let result = match write_context(&session, api::UPDATE_FOLLOW_TAG) {
            Ok(ctx) => {
                let transport = ReqwestTransport::new(TransportConfig::default());
                bili_api::relation::update_follow_tag(&transport, &ctx, tagid, &name).await
            }
            Err(e) => Err(e),
        };
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok(()) => {
                crate::follow::tag_renamed(tagid, &name);
                toast("修改成功");
            }
            Err(e) => toast(e.detail()),
        });
    });
}

fn close_confirm() {
    with_state(|s| s.confirm_shown = false);
    if let Some(app) = window() {
        app.global::<FollowTags>().set_confirm_shown(false);
    }
}

fn confirm_delete() {
    let tag = with_state(|s| s.menu_tag.take()).flatten();
    close_confirm();
    let Some((tagid, _)) = tag else { return };
    let Some((rt, session)) = session_rt() else {
        return;
    };
    rt.spawn(async move {
        let result = match write_context(&session, api::DEL_FOLLOW_TAG) {
            Ok(ctx) => {
                let transport = ReqwestTransport::new(TransportConfig::default());
                bili_api::relation::del_follow_tag(&transport, &ctx, tagid).await
            }
            Err(e) => Err(e),
        };
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok(()) => {
                crate::follow::tag_deleted(tagid);
                toast("删除成功");
            }
            Err(e) => toast(e.detail()),
        });
    });
}

// ------------------------------------------------------------------ 排序页

/// 排序页一行的标题：「名称 (人数)」；人数未知时只有名称（基线这里会显示
/// 「(null)」，没照抄）。
fn sort_title(t: &FollowTag) -> String {
    let name = t.name.as_deref().unwrap_or_default();
    match t.count {
        Some(n) => format!("{name} ({n})"),
        None => name.to_owned(),
    }
}

fn sort_row(t: &FollowTag) -> TagSortRow {
    TagSortRow {
        title: sort_title(t).into(),
        tip: t.tip.clone().unwrap_or_default().into(),
    }
}

/// 打开分组排序页：`tags` 是关注页现在的标签（含「全部关注」），按自建与否
/// 分成两段（基线 `FollowTagSortPage.initState`）。
pub fn open_sort(tags: Vec<FollowTag>) {
    let (custom, fixed): (Vec<_>, Vec<_>) = tags
        .into_iter()
        .partition(|t| bili_domain::user_list::is_custom_follow_tag(t.tagid));
    with_state(|s| {
        s.fixed = fixed;
        s.custom = custom;
        s.sort_submitting = false;
        publish_sort(s);
    });
    if let Some(app) = window() {
        app.invoke_open_page(SORT_PAGE);
    }
}

fn publish_sort(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<FollowTags>();
    let fixed: Vec<_> = s.fixed.iter().map(sort_row).collect();
    let custom: Vec<_> = s.custom.iter().map(sort_row).collect();
    ui.set_fixed(ModelRc::new(VecModel::from(fixed)));
    ui.set_custom(ModelRc::new(VecModel::from(custom)));
    ui.set_sort_submitting(s.sort_submitting);
}

fn sort_move(from: i32, to: i32) {
    let (Ok(from), Ok(to)) = (usize::try_from(from), usize::try_from(to)) else {
        return;
    };
    with_state(|s| {
        if from >= s.custom.len() || to >= s.custom.len() || s.sort_submitting {
            return;
        }
        let t = s.custom.remove(from);
        s.custom.insert(to, t);
        publish_sort(s);
    });
}

fn sort_submit() {
    let Some((ids, order, rt, session)) = with_state(|s| {
        if s.custom.is_empty() || s.sort_submitting {
            return None;
        }
        s.sort_submitting = true;
        publish_sort(s);
        let ids = s
            .custom
            .iter()
            .filter_map(|t| t.tagid)
            .map(|t| t.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let order: Vec<Option<i64>> = s.fixed.iter().chain(&s.custom).map(|t| t.tagid).collect();
        Some((ids, order, s.rt.clone(), s.session.clone()))
    })
    .flatten() else {
        return;
    };
    rt.spawn(async move {
        let result = match write_context(&session, api::SORT_FOLLOW_TAG) {
            Ok(ctx) => {
                let transport = ReqwestTransport::new(TransportConfig::default());
                bili_api::follow::sort_follow_tag(&transport, &ctx, &ids).await
            }
            Err(e) => Err(e),
        };
        let _ = slint::invoke_from_event_loop(move || {
            with_state(|s| {
                s.sort_submitting = false;
                publish_sort(s);
            });
            match result {
                Ok(()) => {
                    toast("排序完成");
                    crate::follow::tags_sorted(&order);
                    if window().is_some_and(|app| app.get_page() == SORT_PAGE) {
                        crate::nav::back();
                    }
                }
                Err(e) => toast(e.detail()),
            }
        });
    });
}

// ------------------------------------------------------------ 设置分组面板

/// 打开「设置关注分组」面板（基线 `GroupPanel`）。`tags` 是对方现在所在的
/// 分组（`relation.tag`），原样作为初始勾选；保存成功后关面板、调
/// `on_saved(保存后的分组)`，调用方可用 [`mine::group_save_mod`] 换成结果码。
pub fn open_panel(mid: i64, tags: Option<Vec<i64>>, on_saved: impl FnOnce(Vec<i64>) + 'static) {
    let on_saved: OnSaved = Box::new(on_saved);
    with_state(|s| {
        s.panel_generation += 1;
        if s.panel_mid != mid
            && let Some(app) = s.window.upgrade()
        {
            app.global::<FollowTags>().set_panel_scroll_y(0.0);
        }
        s.panel_mid = mid;
        s.panel_selected = tags.unwrap_or_default();
        s.panel_rows.clear();
        s.panel_phase = FeedPhase::Loading;
        s.panel_submitting = false;
        s.on_saved = Some(on_saved);
        s.panel_shown = true;
        publish_panel(s);
    });
    load_panel();
}

fn close_panel() {
    with_state(|s| {
        s.panel_generation += 1;
        s.panel_shown = false;
        s.on_saved = None;
        publish_panel(s);
    });
}

fn panel_row(t: &FollowTag, selected: &[i64]) -> GroupRow {
    GroupRow {
        name: t.name.clone().unwrap_or_default().into(),
        count: t.count.unwrap_or(0).to_string().into(),
        tip: t.tip.clone().unwrap_or_default().into(),
        checked: t.tagid.is_some_and(|id| selected.contains(&id)),
    }
}

fn publish_panel(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<FollowTags>();
    ui.set_panel_shown(s.panel_shown);
    ui.set_panel_phase(s.panel_phase);
    let rows: Vec<_> = s
        .panel_rows
        .iter()
        .map(|t| panel_row(t, &s.panel_selected))
        .collect();
    ui.set_panel_rows(ModelRc::new(VecModel::from(rows)));
    ui.set_panel_default(mine::group_submit(&s.panel_selected).to_default);
    ui.set_panel_submitting(s.panel_submitting);
}

fn load_panel() {
    let Some((generation, rt, session)) = with_state(|s| {
        s.panel_phase = FeedPhase::Loading;
        publish_panel(s);
        (s.panel_generation, s.rt.clone(), s.session.clone())
    }) else {
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let anon = session.get().await;
        let ctx = session.context(&anon, api::FOLLOW_UP_TAG);
        let result = bili_api::relation::fetch_follow_up_tags(&transport, &ctx).await;
        let _ = slint::invoke_from_event_loop(move || panel_loaded(generation, result));
    });
}

fn panel_loaded(generation: u64, result: Result<Vec<FollowTag>, DomainError>) {
    with_state(|s| {
        if s.panel_generation != generation {
            return;
        }
        match result {
            Ok(tags) => {
                s.panel_rows = mine::group_panel_tags(tags, |t| t.tagid);
                s.panel_phase = FeedPhase::Ready;
            }
            Err(e) => {
                s.panel_phase = FeedPhase::Error;
                if let Some(app) = s.window.upgrade() {
                    app.global::<FollowTags>()
                        .set_panel_error(e.detail().into());
                }
            }
        }
        publish_panel(s);
    });
}

fn panel_toggle(i: i32) {
    let Ok(i) = usize::try_from(i) else { return };
    with_state(|s| {
        let Some(tagid) = s.panel_rows.get(i).and_then(|t| t.tagid) else {
            return;
        };
        let checked_now = match s.panel_selected.iter().position(|&t| t == tagid) {
            Some(p) => {
                s.panel_selected.remove(p);
                false
            }
            None => {
                s.panel_selected.push(tagid);
                true
            }
        };
        let row = &mut s.panel_rows[i];
        row.count = Some(mine::group_count_after_toggle(
            row.count.unwrap_or(0),
            checked_now,
        ));
        publish_panel(s);
    });
}

/// 面板里新建的分组：接到末尾、人数 1、勾上（基线 `_onCreateFavTag`）；
/// 分组还没取到就重取。
fn panel_tag_created(tagid: i64, name: String) {
    let reload = with_state(|s| {
        if !s.panel_shown {
            return false;
        }
        if s.panel_phase != FeedPhase::Ready {
            return true;
        }
        s.panel_rows.push(FollowTag {
            tagid: Some(tagid),
            name: Some(name),
            count: Some(1),
            tip: None,
        });
        if !s.panel_selected.contains(&tagid) {
            s.panel_selected.push(tagid);
        }
        publish_panel(s);
        false
    })
    .unwrap_or(false);
    if reload {
        load_panel();
    }
}

fn panel_save() {
    let Some(step) = with_state(|s| {
        if s.panel_submitting {
            return None;
        }
        // 分组没取到：只关面板（基线 `Get.back()`）。
        if s.panel_phase != FeedPhase::Ready {
            return Some(None);
        }
        s.panel_submitting = true;
        publish_panel(s);
        Some(Some((
            s.panel_mid,
            mine::group_submit(&s.panel_selected).tag_ids,
            s.rt.clone(),
            s.session.clone(),
            s.panel_generation,
        )))
    })
    .flatten() else {
        return;
    };
    let Some((mid, tag_ids, rt, session, generation)) = step else {
        close_panel();
        return;
    };
    rt.spawn(async move {
        let result = match write_context(&session, api::ADD_USERS) {
            Ok(ctx) => {
                let transport = ReqwestTransport::new(TransportConfig::default());
                bili_api::relation::add_users(&transport, &ctx, &mid.to_string(), &tag_ids).await
            }
            Err(e) => Err(e),
        };
        let _ = slint::invoke_from_event_loop(move || {
            let done = with_state(|s| {
                if s.panel_generation != generation {
                    return None;
                }
                s.panel_submitting = false;
                match &result {
                    Ok(()) => {
                        let selected = s.panel_selected.clone();
                        let cb = s.on_saved.take();
                        Some(cb.map(|cb| (cb, selected)))
                    }
                    Err(_) => {
                        publish_panel(s);
                        None
                    }
                }
            })
            .flatten();
            match result {
                Ok(()) => {
                    toast("保存成功");
                    close_panel();
                    if let Some(Some((cb, selected))) = done {
                        cb(selected);
                    }
                }
                Err(e) => toast(e.detail()),
            }
        });
    });
}

// ------------------------------------------------------------------ 调试

/// `KK_NAV` 里 `follow-tag…` / `follow-group…`，`rest` 是去掉 `follow` 之后的
/// 部分。认得就返回 true。
pub fn debug_run(rest: &str) -> bool {
    if rest == "-tag-create" {
        create_tag();
    } else if rest == "-tag-rename" {
        menu_choose(0);
    } else if rest == "-tag-delete" {
        menu_choose(1);
    } else if let Some(t) = rest.strip_prefix("-tag-text=") {
        if let Some(app) = window() {
            app.global::<FollowTags>()
                .set_prompt_text(clamp_name(t).into());
        }
    } else if rest == "-tag-ok" {
        if with_state(|s| s.prompt.is_some()).unwrap_or(false) {
            prompt_accept();
        } else {
            confirm_delete();
        }
    } else if rest == "-tag-sort-done" {
        sort_submit();
    } else if let Some(m) = rest.strip_prefix("-tag-move=") {
        if let Some((a, b)) = m.split_once('-')
            && let (Ok(a), Ok(b)) = (a.parse(), b.parse())
        {
            sort_move(a, b);
        }
    } else if let Some(mid) = rest.strip_prefix("-group=").and_then(|n| n.parse().ok()) {
        open_panel(mid, None, |_| {});
    } else if let Some(n) = rest
        .strip_prefix("-group-toggle=")
        .and_then(|n| n.parse().ok())
    {
        panel_toggle(n);
    } else if rest == "-group-create" {
        show_prompt(Prompt::Create { panel: true }, "");
    } else if rest == "-group-save" {
        panel_save();
    } else {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_clamp_to_sixteen_chars() {
        assert_eq!(clamp_name("关注"), "关注");
        let long = "一二三四五六七八九十一二三四五六七八";
        assert_eq!(clamp_name(long).chars().count(), 16);
    }

    #[test]
    fn sort_titles_skip_unknown_counts() {
        let mut t = FollowTag {
            tagid: Some(3),
            name: Some("游戏".into()),
            count: Some(5),
            tip: None,
        };
        assert_eq!(sort_title(&t), "游戏 (5)");
        t.count = None;
        assert_eq!(sort_title(&t), "游戏");
    }
}
