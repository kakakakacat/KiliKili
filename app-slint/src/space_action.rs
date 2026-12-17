//! UP 主空间页的写操作与右上角菜单（#460，EPIC #352 模块 6）。
//!
//! 对应基线 `MemberController` 的 `onFollow` / `blockUser` / `_onBlock` /
//! `onRemoveFan` / `shareUser` / `vipExpAdd`，`MemberPage` 的右上角菜单、预约
//! 列表与「关注时间」，`RequestUtils.actionRelationMod`（「已关注」的操作菜单）
//! 与 `showMemberReportDialog`。
//!
//! 接口都在 Rust（`bili_api::video_write::relation_mod_request`、
//! `bili_api::relation::{fetch_relation, special_action}`、
//! `bili_api::space::report_member`、`bili_api::user::{vip_exp_add,
//! space_reserve}`）；关系状态怎么变、菜单有哪几项在 `bili_domain::space_rules`
//! （#457 / #460），分组面板保存后的状态是 `mine::group_save_mod`。这里只管
//! 什么时候发、弹什么框、成功后经 [`crate::space`] 写回状态。
//!
//! - **关注按钮**：自己 →「编辑资料」（#469，[`crate::profile_edit`]）；已拉黑 → 直接解除拉黑；
//!   未登录 →「账号未登录」；未关注 → 关注；已关注 → 先取关系（要知道是不是
//!   特别关注、在哪些分组），再弹「加入 / 移除特别关注、设置分组、取消关注」。
//! - **拉黑**：未登录直接本地屏蔽（#431 的集合）并提示「屏蔽成功」；登录后弹
//!   「本地屏蔽 / 取消 / 确认」。拉黑 / 解除失败时同基线不提示（只打日志）。
//! - **菜单**：分享在桌面是复制链接（基线 `ShareUtils.shareText` 桌面同）；
//!   「添加至桌面」是 Android 平台胶水，随 #448；网页投稿见 [`crate::space_web`]；空间设置
//!   见 [`crate::profile_edit`]（#469）；粉丝勋章见 [`crate::fans_medal`]（#1006）。
//!   登录设备与三种日志（#412）从顶栏头像的右键菜单挪到这里（与基线一致）。
//! - **举报**：「网页举报」与抽奖链接基线是应用内网页，这里用系统浏览器打开。
//! - **预约**：基线不判登录，未登录时由服务端回错误，照搬。
//!
//! 调试（`KK_NAV`，都以 `space` 开头）：`space-follow` 点关注按钮，
//! `space-sheet=n` 选「已关注」菜单第 n 项，`space-menu` 打开右上角菜单，
//! `space-menu=n` 选第 n 项，`space-block=n` 选拉黑框第 n 个按钮，
//! `space-report` 打开举报框，`space-report-toggle=n` / `space-report-pick=n`
//! 勾选，`space-report-ok` 提交，`space-reserve` 打开预约列表，
//! `space-reserve=n` 点第 n 条的预约按钮。

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use bili_api::http::{RequestContext, TransportConfig};
use bili_api::space::SpaceSeasonWebKind;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::display_format;
use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::mine;
use bili_domain::space::SpaceReservation;
use bili_domain::space_rules::{self, SpaceMenuInput, SpaceMenuItem};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::session::{Session, api};
use crate::{AppWindow, SpaceAction, SpaceMenuRow, SpaceReserveRow};

/// 空间页发 `relation/modify` 的 `re_src`（基线 `reSrc: 11`）。
const RE_SRC: i64 = 11;
const ACT_FOLLOW: i64 = 1;
const ACT_UNFOLLOW: i64 = 2;
const ACT_REMOVE_FAN: i64 = 7;
/// 举报内容三项、举报理由六项（基线 `_reason` / `_reasonV2`）；发给服务端的
/// 值都是下标加一。
const REPORT_REASONS: i64 = 3;
const REPORT_REASONS_V2: i64 = 6;
/// 举报接口挂在空间域名下（基线 `Api.reportMember`）。
const SPACE_BASE_URL: &str = "https://space.bilibili.com";

/// 「已关注」菜单开着时记的东西。
struct Sheet {
    mid: i64,
    special: bool,
    tags: Option<Vec<i64>>,
}

/// 举报框：勾选的举报内容（按勾选顺序，基线 `Set` 保序）、理由。
struct Report {
    mid: i64,
    reasons: Vec<i64>,
    reason_v2: Option<i64>,
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    /// 菜单开着时是谁的、有哪几项。
    menu_mid: i64,
    menu: Vec<SpaceMenuItem>,
    sheet: Option<Sheet>,
    /// 拉黑确认框开着时是谁、当时的关系状态。
    block: Option<(i64, i64)>,
    report: Option<Report>,
    /// 预约列表开着时是谁的、各条（人数与状态随预约就地改）。
    reserve_mid: i64,
    reserves: Vec<SpaceReservation>,
    /// 关注时间，按 mid 缓存（基线 `_cacheFollowTime`，页面在就不再取）。
    follow_time: HashMap<i64, String>,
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

fn not_migrated(what: &str) {
    toast(&format!("「{what}」还没迁移到这个版本"));
}

fn tools() -> Option<(Handle, Arc<Session>)> {
    with_state(|s| (s.rt.clone(), s.session.clone()))
}

/// 主账号登录了没有（基线 `Accounts.main.isLogin`）。
fn logged_in() -> bool {
    with_state(|s| s.session.main_account().is_some()).unwrap_or(false)
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, session: Arc<Session>) {
    let ui = app.global::<SpaceAction>();
    ui.on_menu_choose(menu_choose);
    ui.on_menu_close(close_menu);
    ui.on_sheet_choose(sheet_choose);
    ui.on_sheet_close(close_sheet);
    ui.on_block_choose(block_choose);
    ui.on_report_toggle(report_toggle);
    ui.on_report_pick(report_pick);
    ui.on_report_web(report_web);
    ui.on_report_ok(report_ok);
    ui.on_report_cancel(close_report);
    ui.on_info_close(close_info);
    ui.on_reserve_toggle(reserve_toggle);
    ui.on_reserve_dyn(reserve_dyn);
    ui.on_reserve_lottery(reserve_lottery);
    ui.on_reserve_close(close_reserves);
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        session,
        menu_mid: 0,
        menu: Vec::new(),
        sheet: None,
        block: None,
        report: None,
        reserve_mid: 0,
        reserves: Vec::new(),
        follow_time: HashMap::new(),
    }));
}

/// 返回键：最上面那个框开着就关掉它，返回真；都没开返回假。
pub fn close_top() -> bool {
    let Some(app) = window() else {
        return false;
    };
    let ui = app.global::<SpaceAction>();
    if ui.get_report_shown() {
        close_report();
    } else if !ui.get_block_text().is_empty() {
        block_choose(1);
    } else if !ui.get_info_text().is_empty() {
        close_info();
    } else if ui.get_sheet_shown() {
        close_sheet();
    } else if ui.get_menu_shown() {
        close_menu();
    } else if ui.get_reserve_shown() {
        close_reserves();
    } else {
        return false;
    }
    true
}

// ------------------------------------------------------------------ 请求

/// 主账号的写请求上下文（基线 `RustUser._context(write: true)` /
/// `RustSpace._context`，都固定用主账号）。
fn main_context(session: &Session) -> Result<RequestContext, DomainError> {
    session
        .main_account()
        .as_ref()
        .and_then(bili_api::account_request::web_context)
        .ok_or_else(|| DomainError::new(ErrorKind::Auth, "账号未登录"))
}

/// 发一次 `relation/modify`（`re_src` 11）。私信会话设置的拉黑也用它（#558）。
pub async fn relation_mod(session: &Session, mid: i64, act: i64) -> Result<(), DomainError> {
    let ctx = crate::follow::relation_mod_context(session, mid)?;
    let prepared = bili_api::video_write::relation_mod_request(
        mid,
        act,
        RE_SRC,
        bili_api::defaults::PC_USER_AGENT,
    );
    let transport = ReqwestTransport::new(TransportConfig::default());
    bili_api::video_write::send_write(&transport, &ctx, &prepared).await
}

/// 发一次关系写操作，回到 UI 线程后交给 `done`。
fn spawn_relation_mod(
    mid: i64,
    act: i64,
    done: impl FnOnce(Result<(), DomainError>) + Send + 'static,
) {
    let Some((rt, session)) = tools() else {
        return;
    };
    rt.spawn(async move {
        let result = relation_mod(&session, mid, act).await;
        let _ = slint::invoke_from_event_loop(move || done(result));
    });
}

async fn fetch_relation(
    session: &Session,
    mid: i64,
) -> Result<bili_domain::user_list::Relation, DomainError> {
    let transport = ReqwestTransport::new(TransportConfig::default());
    let anon = session.get().await;
    let ctx = session.context(&anon, api::RELATION);
    bili_api::relation::fetch_relation(&transport, &ctx, mid).await
}

// ------------------------------------------------------------------ 关注按钮

/// 点关注按钮（基线 `MemberController.onFollow`）。
pub fn follow() {
    let Some(snap) = crate::space::snapshot() else {
        return;
    };
    if snap.owner {
        crate::profile_edit::open_profile();
    } else {
        follow_user(snap.mid, snap.relation);
    }
}

/// 关系变了：空间页与视频详情页的关注按钮都跟着改（#700）。
fn relation_changed(mid: i64, status: i64) {
    crate::space::set_relation(mid, status);
    crate::detail::relation_changed(mid, status);
}

/// 视频详情页的关注按钮（#700，基线 `UgcIntroController.actionRelationMod`）：
/// 与空间页的关注按钮同一套流程——未关注就关注，已拉黑就解除，已关注弹
/// 「特别关注 / 设置分组 / 取消关注」。
pub fn follow_user(mid: i64, relation: i64) {
    if mid <= 0 {
        return;
    }
    if space_rules::space_relation_is_blocked(relation) {
        toggle_block(mid, relation);
    } else if !logged_in() {
        toast("账号未登录");
    } else if !space_rules::space_relation_is_follow(relation) {
        spawn_relation_mod(mid, ACT_FOLLOW, move |result| match result {
            Ok(()) => {
                toast("关注成功");
                relation_changed(mid, space_rules::RELATION_FOLLOWING);
            }
            Err(e) => toast(e.detail()),
        });
    } else {
        let Some((rt, session)) = tools() else {
            return;
        };
        rt.spawn(async move {
            let result = fetch_relation(&session, mid).await;
            let _ = slint::invoke_from_event_loop(move || match result {
                Ok(r) => show_sheet(Sheet {
                    mid,
                    special: r.special == Some(1),
                    tags: r.tag,
                }),
                Err(e) => toast(e.detail()),
            });
        });
    }
}

fn show_sheet(sheet: Sheet) {
    let special = sheet.special;
    with_state(|s| s.sheet = Some(sheet));
    if let Some(app) = window() {
        let ui = app.global::<SpaceAction>();
        ui.set_sheet_special(special);
        ui.set_sheet_shown(true);
    }
}

fn close_sheet() {
    with_state(|s| s.sheet = None);
    if let Some(app) = window() {
        app.global::<SpaceAction>().set_sheet_shown(false);
    }
}

/// 「已关注」菜单：0 加入 / 移除特别关注、1 设置分组（#430 的面板）、2 取消关注。
fn sheet_choose(choice: i32) {
    let sheet = with_state(|s| s.sheet.take()).flatten();
    close_sheet();
    let (Some(sheet), Some((rt, session))) = (sheet, tools()) else {
        return;
    };
    let mid = sheet.mid;
    match choice {
        0 => {
            let add = !sheet.special;
            let text = if add {
                "加入特别关注"
            } else {
                "移除特别关注"
            };
            rt.spawn(async move {
                let path = if add {
                    api::ADD_SPECIAL
                } else {
                    api::DEL_SPECIAL
                };
                let result = match session
                    .account_for(path)
                    .as_ref()
                    .and_then(bili_api::account_request::web_context)
                {
                    Some(ctx) => {
                        let transport = ReqwestTransport::new(TransportConfig::default());
                        bili_api::relation::special_action(&transport, &ctx, mid, add).await
                    }
                    None => Err(DomainError::new(ErrorKind::Auth, "账号未登录")),
                };
                let _ = slint::invoke_from_event_loop(move || match result {
                    Ok(()) => {
                        toast(&format!("{text}成功"));
                        relation_changed(
                            mid,
                            if add {
                                space_rules::RELATION_SPECIAL
                            } else {
                                space_rules::RELATION_FOLLOWING
                            },
                        );
                    }
                    Err(e) => toast(e.detail()),
                });
            });
        }
        1 => crate::follow_tags::open_panel(mid, sheet.tags, move |selected| {
            relation_changed(mid, mine::group_save_mod(&selected));
        }),
        _ => spawn_relation_mod(mid, ACT_UNFOLLOW, move |result| match result {
            Ok(()) => {
                toast("取消关注成功");
                relation_changed(mid, 0);
            }
            Err(e) => toast(e.detail()),
        }),
    }
}

// ------------------------------------------------------------------ 拉黑

/// 拉黑 / 解除拉黑（基线 `_onBlock`）：失败时基线不提示，照搬（只打日志）。
fn toggle_block(mid: i64, status: i64) {
    let act = space_rules::space_relation_block_act(status);
    spawn_relation_mod(mid, act, move |result| match result {
        Ok(()) => {
            relation_changed(mid, space_rules::space_relation_after_block(status));
        }
        Err(e) => eprintln!("[space] 拉黑 / 解除拉黑失败：{}", e.detail()),
    });
}

/// 菜单的「加入 / 移除黑名单」（基线 `blockUser`）。
fn block_user(mid: i64, status: i64) {
    if !logged_in() {
        crate::blacklist::block_local(mid);
        toast("屏蔽成功");
        return;
    }
    with_state(|s| s.block = Some((mid, status)));
    if let Some(app) = window() {
        app.global::<SpaceAction>().set_block_text(
            if space_rules::space_relation_is_blocked(status) {
                "从黑名单移除UP主"
            } else {
                "确定拉黑UP主?"
            }
            .into(),
        );
    }
}

/// 拉黑确认框：0 本地屏蔽、1 取消、2 确认。
fn block_choose(choice: i32) {
    let block = with_state(|s| s.block.take()).flatten();
    if let Some(app) = window() {
        app.global::<SpaceAction>()
            .set_block_text(SharedString::new());
    }
    let Some((mid, status)) = block else {
        return;
    };
    match choice {
        0 => crate::blacklist::block_local(mid),
        2 => toggle_block(mid, status),
        _ => {}
    }
}

// ------------------------------------------------------------------ 右上角菜单

fn menu_row(item: SpaceMenuItem, owner: bool, relation: i64) -> SpaceMenuRow {
    let text = match item {
        SpaceMenuItem::Block => {
            if space_rules::space_relation_is_blocked(relation) {
                "移除黑名单"
            } else {
                "加入黑名单"
            }
        }
        SpaceMenuItem::RemoveFan => "移除粉丝",
        SpaceMenuItem::Share => {
            if owner {
                "分享我的主页"
            } else {
                "分享UP主"
            }
        }
        SpaceMenuItem::Shortcut => "添加至桌面",
        SpaceMenuItem::WebArchive => "网页投稿",
        SpaceMenuItem::VipExp => "大会员经验",
        SpaceMenuItem::LoginDevices => "登录设备",
        SpaceMenuItem::LoginLog => "登录记录",
        SpaceMenuItem::CoinLog => "硬币记录",
        SpaceMenuItem::ExpLog => "经验记录",
        SpaceMenuItem::SpaceSetting => "空间设置",
        SpaceMenuItem::FollowTime => "关注时间",
        SpaceMenuItem::Report => "举报",
        SpaceMenuItem::FansMedal => "粉丝勋章",
    };
    let report = item == SpaceMenuItem::Report;
    SpaceMenuRow {
        text: text.into(),
        // 图标表在 `space_action.slint` 的 `menu-icons`，顺序同枚举。
        icon: item as i32,
        danger: report,
        divider: report,
    }
}

/// 点右上角「⋮」。
pub fn open_menu() {
    let Some(snap) = crate::space::snapshot() else {
        return;
    };
    let items = space_rules::space_menu_items(SpaceMenuInput {
        owner: snap.owner,
        logged_in: logged_in(),
        relation: snap.relation,
        followed_me: snap.followed_me,
        vip: snap.vip,
        // 「添加至桌面」是 Android 平台胶水，随 #448。
        shortcut: false,
        web_archive: snap.contribute_seen,
    });
    let rows: Vec<SpaceMenuRow> = items
        .iter()
        .map(|i| menu_row(*i, snap.owner, snap.relation))
        .collect();
    with_state(|s| {
        s.menu_mid = snap.mid;
        s.menu = items;
    });
    if let Some(app) = window() {
        let ui = app.global::<SpaceAction>();
        ui.set_menu_rows(ModelRc::new(VecModel::from(rows)));
        ui.set_menu_shown(true);
    }
}

fn close_menu() {
    if let Some(app) = window() {
        app.global::<SpaceAction>().set_menu_shown(false);
    }
}

fn menu_choose(i: i32) {
    close_menu();
    let item = usize::try_from(i)
        .ok()
        .and_then(|i| with_state(|s| s.menu.get(i).copied()).flatten());
    let (Some(item), Some(snap), Some(app)) = (item, crate::space::snapshot(), window()) else {
        return;
    };
    // 菜单开着的时候换了人（不太可能），按当时那个人算不如直接放弃。
    if with_state(|s| s.menu_mid) != Some(snap.mid) {
        return;
    }
    let mid = snap.mid;
    match item {
        SpaceMenuItem::Block => block_user(mid, snap.relation),
        SpaceMenuItem::RemoveFan => remove_fan(mid),
        SpaceMenuItem::Share => {
            crate::share::system_share(&app, &format!("https://space.bilibili.com/{mid}"));
        }
        SpaceMenuItem::Shortcut => not_migrated("添加至桌面"),
        SpaceMenuItem::WebArchive => open_web_archive(),
        SpaceMenuItem::VipExp => vip_exp_add(),
        SpaceMenuItem::LoginDevices => app.invoke_open_page(crate::user_logs::DEVICES_PAGE),
        SpaceMenuItem::LoginLog => app.invoke_open_log(0),
        SpaceMenuItem::CoinLog => app.invoke_open_log(1),
        SpaceMenuItem::ExpLog => app.invoke_open_log(2),
        SpaceMenuItem::SpaceSetting => crate::profile_edit::open_privacy(),
        SpaceMenuItem::FollowTime => follow_time(mid, snap.name.unwrap_or_default()),
        SpaceMenuItem::Report => open_report(mid, snap.name.unwrap_or_default()),
        SpaceMenuItem::FansMedal => crate::fans_medal::open(),
    }
}

/// 「网页投稿」（基线 `_toWebArchive`）：投稿标签停在合集 / 列表上就去那个
/// 合集 / 列表的网页版，否则去投稿搜索。
pub fn open_web_archive() {
    let Some(snap) = crate::space::snapshot() else {
        return;
    };
    let mode = match crate::space_video::current_sub_ids() {
        (Some(id), _) => crate::space_web::Mode::Season(SpaceSeasonWebKind::Season, id),
        (None, Some(id)) => crate::space_web::Mode::Season(SpaceSeasonWebKind::Series, id),
        (None, None) => crate::space_web::Mode::Archive,
    };
    crate::space_web::open(snap.mid, snap.name.as_deref().unwrap_or_default(), mode);
}

/// 移除粉丝（基线 `onRemoveFan`，不弹确认）。
fn remove_fan(mid: i64) {
    spawn_relation_mod(mid, ACT_REMOVE_FAN, move |result| match result {
        Ok(()) => {
            crate::space::fan_removed(mid);
            toast("移除成功");
        }
        Err(e) => toast(e.detail()),
    });
}

/// 领大会员经验（基线 `vipExpAdd`）。
fn vip_exp_add() {
    let Some((rt, session)) = tools() else {
        return;
    };
    rt.spawn(async move {
        let result = async {
            let ctx = main_context(&session)?;
            let mid = session.main_account().and_then(|a| a.mid()).unwrap_or(0);
            let transport = ReqwestTransport::new(TransportConfig::default());
            bili_api::user::vip_exp_add(&transport, &ctx, mid).await
        }
        .await;
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok(()) => toast("领取成功"),
            Err(e) => toast(e.detail()),
        });
    });
}

// ------------------------------------------------------------------ 关注时间

fn show_info(title: String, text: &str) {
    if let Some(app) = window() {
        let ui = app.global::<SpaceAction>();
        ui.set_info_title(title.into());
        ui.set_info_text(text.into());
    }
}

fn close_info() {
    if let Some(app) = window() {
        app.global::<SpaceAction>()
            .set_info_text(SharedString::new());
    }
}

/// 「关注时间」（基线 `_showFollowTime`）：取一次关系，按 mid 缓存。
/// 服务端没给时间时什么也不弹（基线同）。
fn follow_time(mid: i64, name: String) {
    if let Some(text) = with_state(|s| s.follow_time.get(&mid).cloned()).flatten() {
        show_info(name, &text);
        return;
    }
    let Some((rt, session)) = tools() else {
        return;
    };
    rt.spawn(async move {
        let result = fetch_relation(&session, mid).await;
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok(r) => {
                let Some(mtime) = r.mtime else {
                    return;
                };
                let offset = i64::from(chrono::Local::now().offset().local_minus_utc());
                let text = format!(
                    "关注时间: {}",
                    display_format::full_date_seconds(mtime, offset)
                );
                with_state(|s| s.follow_time.insert(mid, text.clone()));
                show_info(name, &text);
            }
            Err(e) => toast(e.detail()),
        });
    });
}

// ------------------------------------------------------------------ 举报

/// 打开举报用户的面板。私信会话设置的「举报」也用它（#558）。
pub fn open_report(mid: i64, name: String) {
    with_state(|s| {
        s.report = Some(Report {
            mid,
            reasons: Vec::new(),
            reason_v2: None,
        });
    });
    if let Some(app) = window() {
        let ui = app.global::<SpaceAction>();
        ui.set_report_name(name.into());
        ui.set_report_uid(mid.to_string().into());
        publish_report(&app, &[], None);
        ui.set_report_shown(true);
    }
}

fn publish_report(app: &AppWindow, reasons: &[i64], reason_v2: Option<i64>) {
    let ui = app.global::<SpaceAction>();
    let checked: Vec<bool> = (1..=REPORT_REASONS).map(|r| reasons.contains(&r)).collect();
    ui.set_reasons(ModelRc::new(VecModel::from(checked)));
    ui.set_reason_v2(reason_v2.map_or(-1, |v| i32::try_from(v - 1).unwrap_or(-1)));
}

fn edit_report(f: impl FnOnce(&mut Report)) {
    let state = with_state(|s| {
        let r = s.report.as_mut()?;
        f(r);
        Some((r.reasons.clone(), r.reason_v2))
    })
    .flatten();
    if let (Some((reasons, v2)), Some(app)) = (state, window()) {
        publish_report(&app, &reasons, v2);
    }
}

/// 勾 / 取消第 `i` 项举报内容（多选）。
fn report_toggle(i: i32) {
    let value = i64::from(i) + 1;
    if !(1..=REPORT_REASONS).contains(&value) {
        return;
    }
    edit_report(|r| {
        if let Some(pos) = r.reasons.iter().position(|v| *v == value) {
            r.reasons.remove(pos);
        } else {
            r.reasons.push(value);
        }
    });
}

/// 选 / 取消第 `i` 项举报理由（单选，再点一次取消）。
fn report_pick(i: i32) {
    let value = i64::from(i) + 1;
    if !(1..=REPORT_REASONS_V2).contains(&value) {
        return;
    }
    edit_report(|r| {
        r.reason_v2 = if r.reason_v2 == Some(value) {
            None
        } else {
            Some(value)
        };
    });
}

fn close_report() {
    with_state(|s| s.report = None);
    if let Some(app) = window() {
        app.global::<SpaceAction>().set_report_shown(false);
    }
}

/// 「网页举报」：内置网页打开（[`crate::link::webview`]）。
fn report_web() {
    let (Some(mid), Some(app)) = (
        with_state(|s| s.report.as_ref().map(|r| r.mid)).flatten(),
        window(),
    ) else {
        return;
    };
    let dark = app.global::<crate::Theme>().get_dark();
    let url = format!(
        "https://account.bilibili.com/h5/account-h5/gr/report?navhide=1&targetmid={mid}&native.theme={}&night={}",
        if dark { 2 } else { 1 },
        i32::from(dark)
    );
    open_url(&url);
}

/// 「确定」：至少勾一项举报内容；先关框再发（基线同）。
fn report_ok() {
    let Some((mid, reasons, reason_v2)) = with_state(|s| {
        s.report
            .as_ref()
            .map(|r| (r.mid, r.reasons.clone(), r.reason_v2))
    })
    .flatten() else {
        return;
    };
    if reasons.is_empty() {
        toast("至少选择一项作为举报内容");
        return;
    }
    close_report();
    let Some((rt, session)) = tools() else {
        return;
    };
    let reason = reasons
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(",");
    rt.spawn(async move {
        let result = async {
            let mut ctx = main_context(&session)?;
            SPACE_BASE_URL.clone_into(&mut ctx.base_url);
            let transport = ReqwestTransport::new(TransportConfig::default());
            bili_api::space::report_member(&transport, &ctx, mid, &reason, reason_v2).await
        }
        .await;
        // 请求失败与「发到了但没受理」对用户是同一句（基线同）。
        let _ = slint::invoke_from_event_loop(move || {
            toast(if matches!(result, Ok(true)) {
                "举报成功"
            } else {
                "举报失败"
            });
        });
    });
}

// ------------------------------------------------------------------ 预约

fn reserve_row(r: &SpaceReservation) -> SpaceReserveRow {
    let desc = r.desc_text.as_deref().filter(|d| !d.is_empty());
    let lottery = r.lottery.as_ref();
    SpaceReserveRow {
        name: r.name.clone().unwrap_or_default().into(),
        sub: format!(
            "{}{}人预约",
            desc.map(|d| format!("{d}  ")).unwrap_or_default(),
            display_format::count(r.total)
        )
        .into(),
        lottery: lottery
            .and_then(|l| l.text.clone())
            .unwrap_or_default()
            .into(),
        lottery_link: lottery
            .and_then(|l| l.jump_url.as_ref())
            .is_some_and(|u| !u.is_empty()),
        followed: r.is_follow,
        has_dyn: r.dynamic_id.as_ref().is_some_and(|d| !d.is_empty()),
    }
}

fn publish_reserves(s: &State) {
    if let Some(app) = s.window.upgrade() {
        let rows: Vec<SpaceReserveRow> = s.reserves.iter().map(reserve_row).collect();
        app.global::<SpaceAction>()
            .set_reserves(ModelRc::new(VecModel::from(rows)));
    }
}

/// 点顶栏的预约按钮。
pub fn open_reserves() {
    let Some(snap) = crate::space::snapshot() else {
        return;
    };
    if snap.reservations.is_empty() {
        return;
    }
    with_state(|s| {
        s.reserve_mid = snap.mid;
        s.reserves = snap.reservations;
        publish_reserves(s);
    });
    if let Some(app) = window() {
        app.global::<SpaceAction>().set_reserve_shown(true);
    }
}

fn close_reserves() {
    if let Some(app) = window() {
        app.global::<SpaceAction>().set_reserve_shown(false);
    }
}

/// 第 `i` 条预约的「预约动态」（基线 `PageUtils.pushDynFromId`）：进动态详情。
/// 预约框叠在所有页面上面，先收起来（基线是底部弹层，被新页面盖住）。
fn reserve_dyn(i: i32) {
    let id = usize::try_from(i)
        .ok()
        .and_then(|i| with_state(|s| s.reserves.get(i)?.dynamic_id.clone()).flatten())
        .filter(|d| !d.is_empty());
    if let Some(id) = id {
        close_reserves();
        crate::dyn_detail::open_id(&id);
    }
}

/// 预约 / 取消预约第 `i` 条。
fn reserve_toggle(i: i32) {
    let Some(i) = usize::try_from(i).ok() else {
        return;
    };
    let Some((mid, sid, is_follow)) = with_state(|s| {
        let r = s.reserves.get(i)?;
        Some((s.reserve_mid, r.sid?, r.is_follow))
    })
    .flatten() else {
        return;
    };
    let Some((rt, session)) = tools() else {
        return;
    };
    rt.spawn(async move {
        let result = async {
            let ctx = main_context(&session)?;
            let transport = ReqwestTransport::new(TransportConfig::default());
            bili_api::user::space_reserve(&transport, &ctx, sid, !is_follow).await
        }
        .await;
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok(()) => {
                let changed = with_state(|s| {
                    if s.reserve_mid != mid {
                        return None;
                    }
                    let r = s.reserves.get_mut(i).filter(|r| r.sid == Some(sid))?;
                    r.total += if r.is_follow { -1 } else { 1 };
                    r.is_follow = !r.is_follow;
                    let out = (r.total, r.is_follow);
                    publish_reserves(s);
                    Some(out)
                })
                .flatten();
                if let Some((total, follow)) = changed {
                    crate::space::set_reservation(mid, i, total, follow);
                }
            }
            Err(e) => toast(e.detail()),
        });
    });
}

/// 抽奖链接：系统浏览器打开（基线是应用内网页）。
fn reserve_lottery(i: i32) {
    let url = usize::try_from(i).ok().and_then(|i| {
        with_state(|s| {
            s.reserves
                .get(i)?
                .lottery
                .as_ref()?
                .jump_url
                .clone()
                .filter(|u| !u.is_empty())
        })
        .flatten()
    });
    if let Some(url) = url {
        open_url(&url);
    }
}

/// 基线这两处（网页举报、预约抽奖）都是 `Get.toNamed('/webview')`。
fn open_url(url: &str) {
    crate::link::webview(url);
}

// ------------------------------------------------------------------ 调试

/// `KK_NAV` 的 `space-…` 写操作（`rest` 是去掉 `space` 之后的部分）。认出来
/// 返回真。
pub fn debug_run(rest: &str) -> bool {
    let num = |p: &str| rest.strip_prefix(p).and_then(|n| n.parse::<i32>().ok());
    if rest == "-follow" {
        follow();
    } else if let Some(n) = num("-sheet=") {
        sheet_choose(n);
    } else if rest == "-menu" {
        open_menu();
    } else if let Some(n) = num("-menu=") {
        menu_choose(n);
    } else if let Some(n) = num("-block=") {
        block_choose(n);
    } else if rest == "-report" {
        if let Some(snap) = crate::space::snapshot() {
            open_report(snap.mid, snap.name.unwrap_or_default());
        }
    } else if let Some(n) = num("-report-toggle=") {
        report_toggle(n);
    } else if let Some(n) = num("-report-pick=") {
        report_pick(n);
    } else if rest == "-report-ok" {
        report_ok();
    } else if rest == "-reserve" {
        open_reserves();
    } else if let Some(n) = num("-reserve=") {
        reserve_toggle(n);
    } else {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserve_row_formats_like_the_baseline() {
        let r = SpaceReservation {
            sid: Some(1),
            name: Some("直播".to_owned()),
            total: 12_345,
            is_follow: true,
            desc_text: Some("明天 20:00".to_owned()),
            dynamic_id: Some(String::new()),
            lottery: None,
        };
        let row = reserve_row(&r);
        assert_eq!(row.sub.as_str(), "明天 20:00  1.2万人预约");
        assert!(row.followed);
        assert!(!row.has_dyn);
        let r = SpaceReservation {
            desc_text: Some(String::new()),
            total: 3,
            ..r
        };
        assert_eq!(reserve_row(&r).sub.as_str(), "3人预约");
    }
}
