//! 动态卡片的点赞与右上角菜单（#493，EPIC #353 模块 7）。
//!
//! 对应 Flutter `AuthorPanel.morePanel`、`RequestUtils.onLikeDynamic`、
//! `DynamicsTabController.onRemove / onBlock`、`MemberDynamicsController.onSetTop`
//! 与 `DynamicDetailController` 的可见范围、互动设置。
//!
//! 规则都在 `bili_domain::dyn_menu`（菜单项、稍后再看用哪个稿件、点赞后的状态与
//! 提示、可见范围、互动设置两行）；请求在 `bili_api`（`dynamic::send_thumb /
//! send_top / send_private_pub`、`dyn_publish::remove_request /
//! send_reply_subject_modify`、`reply::fetch_reply_interaction`、
//! `history::to_view_later`、`dyn_read::fetch_detail`）。这里只管什么时候发、
//! 弹什么框、成功后经 [`crate::dyn_feed`] 写回卡片。
//!
//! - **菜单项**：动态页按基线 `DynamicsTabPage` 只提供删除（[`DynMenuOps::FEED`]），
//!   所以自己的动态上是「检查动态」「删除」；置顶、可见范围、互动设置、编辑
//!   这几项的处理也在这里，留给空间动态（#499）与动态详情（#494）传各自的
//!   `DynMenuOps` 复用。
//! - **分享**：桌面复制 `opus` 链接（同 #389 `share::system_share`）。
//! - **临时屏蔽**：本次运行内，重启恢复（[`crate::dyn_feed::temp_block`]）。
//! - **屏蔽**（未登录）：加进本地黑名单（#431 的集合）。
//! - **举报**：基线是应用内举报框；这里先用系统浏览器打开这条动态的网页，在网页
//!   里举报。
//! - **检查动态**：结论弹窗与申诉在 [`crate::antifraud`]（#612）。
//! - **分享至消息**（#560）：卡片由 `bili_domain::im_share::ShareCard::from_dyn_card`
//!   构造，开 [`crate::whisper::pm_share`] 的分享面板；构造不出来（基线抛错）就提示。
//! - **保存动态**（#659）：把那一行交给 [`crate::save_card`] 出图。
//! - **编辑动态**：打开发布页的编辑模式（#497，`dyn_publish::open_edit`）。
//! - **复制 / 自由复制**（#726）：卡片自己的正文，交给 [`crate::text_copy`]。
//!
//! 调试（`KK_NAV`，都以 `dyn` 开头）：`dyn-like=n` 点第 n 行的赞，`dyn-menu=n`
//! 打开第 n 行的菜单，`dyn-menu-all=n` 同上但当作自己的动态、所有写操作都提供
//! （出图看全部菜单项），`dyn-menu-pick=k` 选第 k 项，`dyn-confirm=0|1` 答删除
//! 确认框，`dyn-choice=k` 选选择框第 k 行（`dyn-choice-demo` 摆一个可见范围框）。

use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::Arc;

use bili_api::http::{RequestContext, TransportConfig};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::dyn_card::{DynCard, DynCount, DynStat};
use bili_domain::dyn_menu::{self, DynMenuInput, DynMenuItem, DynMenuOps};
use bili_domain::error::{DomainError, ErrorKind};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::session::Session;
use crate::{AppWindow, DynChoiceRow, DynMenu, DynMenuRow};

/// 点赞接口要带动态页的 Referer（基线 `_writeContext(referer: true)`）。
const DYN_REFERER: &str = "https://t.bilibili.com";

/// 菜单开着时针对的那条。
#[derive(Clone)]
struct Target {
    tab: usize,
    id: String,
    card: DynCard,
    items: Vec<DynMenuItem>,
    /// 打开菜单时那一行的（标签, 行）（「保存动态」时取那一行的样子，#659）。
    at: (i32, i32),
}

/// 选择框开着时，选了第 k 行要做什么。
enum Choice {
    /// 可见范围：只有一行能点，点了发这个 action，成功后作者行写这个标记。
    Pub {
        action: &'static str,
        badge_after: Option<&'static str>,
    },
    /// 互动设置：各行的 action。
    Reply {
        oid: i64,
        kind: i64,
        actions: [i64; 2],
    },
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    target: Option<Target>,
    choice: Option<(Target, Choice)>,
    confirm: Option<Target>,
    /// 点赞请求还没回来的动态（基线靠按钮状态防连点）。
    liking: HashSet<String>,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|cell| {
        let mut guard = cell.try_borrow_mut().ok()?;
        guard.as_mut().map(f)
    })
}

fn window() -> Option<AppWindow> {
    with_state(|s| s.window.upgrade()).flatten()
}

fn toast(text: &str) {
    if let Some(app) = window() {
        crate::toast::show(&app, text, false);
    }
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, session: Arc<Session>) {
    let ui = app.global::<DynMenu>();
    ui.on_choose(choose);
    ui.on_close(close_menu);
    ui.on_confirm(confirm);
    ui.on_choice(choice);
    ui.on_choice_close(close_choice);
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        session,
        target: None,
        choice: None,
        confirm: None,
        liking: HashSet::new(),
    }));
}

/// 返回键 / Esc：先关最上面那层。关了返回 true。
pub fn close_top() -> bool {
    let Some(app) = window() else { return false };
    let ui = app.global::<DynMenu>();
    if !ui.get_confirm_text().is_empty() {
        confirm(false);
    } else if ui.get_choices().row_count() > 0 {
        close_choice();
    } else if ui.get_shown() {
        close_menu();
    } else {
        return false;
    }
    true
}

fn tools() -> Option<(Handle, Arc<Session>)> {
    with_state(|s| (s.rt.clone(), s.session.clone()))
}

/// 主账号的写操作上下文；未登录给「账号未登录」。
fn write_context(session: &Session) -> Result<RequestContext, DomainError> {
    session
        .main_account()
        .as_ref()
        .and_then(bili_api::account_request::web_context)
        .ok_or_else(|| DomainError::new(ErrorKind::Auth, "账号未登录"))
}

fn main_mid(session: &Session) -> Option<i64> {
    session.main_account().and_then(|a| a.mid())
}

/// 在后台发一个请求，回到 UI 线程处理结果。
fn spawn<T, F, Fut>(job: F, done: impl FnOnce(Result<T, DomainError>) + Send + 'static)
where
    T: Send + 'static,
    F: FnOnce(Arc<Session>, ReqwestTransport) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = Result<T, DomainError>> + Send + 'static,
{
    let Some((rt, session)) = tools() else { return };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result = job(session, transport).await;
        let _ = slint::invoke_from_event_loop(move || done(result));
    });
}

// ─────────────────────────── 点赞 ───────────────────────────

/// 点赞 / 取消赞（基线 `onLikeDynamic`）。
pub fn like(t: i32, i: i32) {
    let Some((tab, _, card)) = crate::dyn_feed::card_for_menu(t, i) else {
        return;
    };
    let Some(id) = card.id_str.clone() else {
        toast("动态 id 缺失");
        return;
    };
    let like = card.stat.as_ref().and_then(|s| s.like.as_ref());
    let toggle = dyn_menu::like_toggle(
        like.and_then(|l| l.status).unwrap_or(false),
        like.and_then(|l| l.count),
    );
    let fresh = with_state(|s| s.liking.insert(id.clone())).unwrap_or(false);
    if !fresh {
        return;
    }
    let up = toggle.up;
    let send_id = id.clone();
    spawn(
        move |session, transport| async move {
            let mut ctx = write_context(&session)?;
            ctx.headers
                .retain(|(k, _)| !k.eq_ignore_ascii_case("referer"));
            ctx.headers
                .push(("referer".to_owned(), DYN_REFERER.to_owned()));
            bili_api::dynamic::send_thumb(&transport, &ctx, &send_id, up).await
        },
        move |result| {
            with_state(|s| s.liking.remove(&id));
            match result {
                Ok(()) => {
                    toast(toggle.toast);
                    crate::dyn_feed::update_card(tab, &id, |c| {
                        let stat = c.stat.get_or_insert_with(DynStat::default);
                        let l = stat.like.get_or_insert_with(DynCount::default);
                        l.status = Some(toggle.liked);
                        l.count = Some(toggle.count.max(0));
                    });
                }
                Err(e) => toast(if e.detail().is_empty() {
                    "动态点赞失败"
                } else {
                    e.detail()
                }),
            }
        },
    );
}

// ─────────────────────────── 菜单 ───────────────────────────

fn row_for(item: DynMenuItem, card: &DynCard) -> DynMenuRow {
    let author = card.author.as_ref();
    let text = match item {
        DynMenuItem::WatchLater => "稍后再看".to_owned(),
        DynMenuItem::Save => "保存动态".to_owned(),
        DynMenuItem::Share => "分享动态".to_owned(),
        DynMenuItem::ShareMsg => "分享至消息".to_owned(),
        DynMenuItem::TempBlock => format!(
            "临时屏蔽：{}",
            author.and_then(|a| a.name.as_deref()).unwrap_or_default()
        ),
        DynMenuItem::Check => "检查动态".to_owned(),
        DynMenuItem::SetTop => {
            dyn_menu::set_top_label(author.and_then(|a| a.is_top).unwrap_or(false)).to_owned()
        }
        DynMenuItem::ReplySetting => "互动设置".to_owned(),
        DynMenuItem::PubSetting => "可见范围".to_owned(),
        DynMenuItem::Edit => "编辑动态".to_owned(),
        DynMenuItem::Remove => "删除".to_owned(),
        DynMenuItem::Block => "屏蔽".to_owned(),
        DynMenuItem::Report => "举报".to_owned(),
        DynMenuItem::CopyText => "复制".to_owned(),
        DynMenuItem::FreeCopy => "自由复制".to_owned(),
    };
    DynMenuRow {
        text: text.into(),
        // 图标表在 `dyn_menu.slint` 的 `icons`，顺序同枚举。
        icon: item as i32,
        danger: matches!(
            item,
            DynMenuItem::Remove | DynMenuItem::Block | DynMenuItem::Report
        ),
    }
}

/// 点「⋮」（动态页）。
pub fn open(t: i32, i: i32) {
    open_with(t, i, false);
}

/// `all`：调试用，当作自己的动态、所有写操作都提供（`dyn-menu-all=n`）。
fn open_with(t: i32, i: i32, all: bool) {
    let Some((tab, _, card)) = crate::dyn_feed::card_for_menu(t, i) else {
        return;
    };
    let Some(id) = card.id_str.clone() else {
        return;
    };
    let Some((_, session)) = tools() else { return };
    let logged_in = session.main_account().is_some();
    let author = card.author.as_ref().and_then(|a| a.mid);
    let owner = all || (logged_in && author.is_some() && author == main_mid(&session));
    let ops = if all {
        DynMenuOps {
            set_top: true,
            reply_setting: true,
            pub_setting: true,
            edit: true,
            remove: true,
        }
    } else if tab == crate::dyn_feed::DETAIL_TAB {
        // 动态详情（基线 `DynamicDetailPage` 传可见范围、编辑、互动设置）。
        DynMenuOps::DETAIL
    } else if tab == crate::dyn_feed::TOPIC_TAB || tab == crate::dyn_feed::SEARCH_TAB {
        // 话题页、空间搜索的动态结果（基线 `DynTopicPage` / `MemberSearchChildPage`
        // 的 `DynamicPanel` 不传任何写操作）。
        DynMenuOps::NONE
    } else if tab == crate::dyn_feed::SPACE_TAB || tab == crate::dyn_feed::MINE_TAB {
        // 空间动态、我的动态（基线 `MemberDynamicsPage`：删除、置顶）。
        DynMenuOps::SPACE
    } else {
        DynMenuOps::FEED
    };
    let items = dyn_menu::menu_items(DynMenuInput::from_card(&card, ops, owner, logged_in));
    let rows: Vec<DynMenuRow> = items.iter().map(|&it| row_for(it, &card)).collect();
    with_state(|s| {
        s.target = Some(Target {
            tab,
            id,
            card,
            items,
            at: (t, i),
        });
    });
    if let Some(app) = window() {
        let ui = app.global::<DynMenu>();
        ui.set_rows(ModelRc::new(VecModel::from(rows)));
        ui.set_shown(true);
    }
}

fn close_menu() {
    if let Some(app) = window() {
        app.global::<DynMenu>().set_shown(false);
    }
}

fn choose(k: i32) {
    close_menu();
    let picked = with_state(|s| {
        let t = s.target.clone()?;
        let item = *t.items.get(usize::try_from(k).ok()?)?;
        Some((t, item))
    })
    .flatten();
    let Some((t, item)) = picked else { return };
    let mid = t.card.author.as_ref().and_then(|a| a.mid);
    match item {
        DynMenuItem::WatchLater => watch_later(&t.card),
        DynMenuItem::Save => {
            // 那一行还是这张卡才取它的样子（菜单开着时列表可能刷新过）。
            let (tab, row) = t.at;
            let same = crate::dyn_feed::card_for_menu(tab, row)
                .is_some_and(|(_, _, c)| c.id_str.as_deref() == Some(t.id.as_str()));
            match crate::dyn_feed::row_for_menu(tab, row).filter(|_| same) {
                Some(r) => crate::save_card::open_dyn(&t.card, r),
                None => toast("这条动态已经不在列表里了"),
            }
        }
        DynMenuItem::Share => {
            if let Some(app) = window() {
                crate::share::system_share(&app, &dyn_menu::share_url(&t.id));
            }
        }
        DynMenuItem::ShareMsg => match bili_domain::im_share::ShareCard::from_dyn_card(&t.card) {
            Some(card) => crate::whisper::pm_share::open(card),
            None => toast("这条动态缺少分享需要的内容"),
        },
        DynMenuItem::TempBlock => {
            let Some(mid) = mid else { return };
            crate::dyn_feed::temp_block(t.tab, &t.id, mid);
            let name = t
                .card
                .author
                .as_ref()
                .and_then(|a| a.name.clone())
                .unwrap_or_default();
            toast(&format!("已临时屏蔽{name}({mid})，重启恢复"));
        }
        // 检查动态（基线 `checkCreatedDyn(isManual: true)`，#612 起与发布后的
        // 自动检查同一套，结论弹窗）。
        DynMenuItem::Check => crate::antifraud::check_dyn(&t.id),
        DynMenuItem::SetTop => set_top(&t),
        DynMenuItem::ReplySetting => reply_setting(t),
        DynMenuItem::PubSetting => pub_setting(t),
        DynMenuItem::Edit => crate::dyn_publish::open_edit(&t.card),
        DynMenuItem::Remove => {
            with_state(|s| s.confirm = Some(t));
            if let Some(app) = window() {
                app.global::<DynMenu>()
                    .set_confirm_text("确定删除该动态?".into());
            }
        }
        DynMenuItem::Block => {
            if let Some(mid) = mid {
                crate::blacklist::block_local(mid);
                toast("屏蔽成功");
            }
        }
        // 复制正文（#726）：字由 `bili_domain::copy_text::dyn_card` 拼。
        DynMenuItem::CopyText | DynMenuItem::FreeCopy => {
            let (Some(text), Some(app)) = (bili_domain::copy_text::dyn_card(&t.card), window())
            else {
                return;
            };
            if item == DynMenuItem::CopyText {
                crate::text_copy::copy(&app, &text);
            } else {
                crate::text_copy::free(&app, &text);
            }
        }
        DynMenuItem::Report => {
            // 基线是应用内举报框；先去网页举报。
            if let Err(e) = webbrowser::open(&dyn_menu::share_url(&t.id)) {
                eprintln!("[dyn] 打开网页失败：{e}");
                toast("打开网页失败");
            } else {
                toast("已在浏览器打开这条动态，可在网页里举报");
            }
        }
    }
}

/// 稍后再看（基线 `RustHistory.toViewLater`）。
fn watch_later(card: &DynCard) {
    let Some(bvid) = dyn_menu::watch_later_bvid(card) else {
        return;
    };
    spawn(
        move |session, transport| async move {
            let ctx = write_context(&session)?;
            bili_api::history::to_view_later(&transport, &ctx, None, Some(&bvid)).await
        },
        |result| match result {
            Ok(()) => toast("已添加到稍后再看"),
            Err(e) => toast(e.detail()),
        },
    );
}

/// 置顶 / 取消置顶（基线 `MemberDynamicsController.onSetTop`）：成功后改这张卡的
/// 「置顶」标签。空间动态 / 我的动态按 `dyn_menu::apply_space_set_top` 清掉
/// 原来的置顶、把新置顶的挪到第一条（#499）；其余地方只有调试菜单能置顶，
/// 只改这一张。
fn set_top(t: &Target) {
    let is_top = t.card.author.as_ref().and_then(|a| a.is_top) == Some(true);
    let (tab, id) = (t.tab, t.id.clone());
    let send_id = id.clone();
    spawn(
        move |session, transport| async move {
            let ctx = write_context(&session)?;
            bili_api::dynamic::send_top(&transport, &ctx, &send_id, !is_top).await
        },
        move |result| match result {
            Ok(()) if tab == crate::dyn_feed::SPACE_TAB || tab == crate::dyn_feed::MINE_TAB => {
                crate::dyn_feed::rearrange_cards(tab, |cards| {
                    dyn_menu::apply_space_set_top(cards, &id, is_top);
                });
                toast(if is_top {
                    "取消置顶成功"
                } else {
                    "置顶成功"
                });
            }
            Ok(()) => {
                crate::dyn_feed::update_card(tab, &id, |c| {
                    if let Some(a) = c.author.as_mut() {
                        a.is_top = Some(!is_top);
                    }
                    c.tag = (!is_top).then(|| "置顶".to_owned());
                });
                toast(if is_top {
                    "取消置顶成功"
                } else {
                    "置顶成功"
                });
            }
            Err(e) => toast(if e.detail().is_empty() {
                "动态置顶失败"
            } else {
                e.detail()
            }),
        },
    );
}

fn show_choices(rows: Vec<DynChoiceRow>) {
    if let Some(app) = window() {
        app.global::<DynMenu>()
            .set_choices(ModelRc::new(VecModel::from(rows)));
    }
}

fn close_choice() {
    with_state(|s| s.choice = None);
    show_choices(Vec::new());
}

/// 可见范围（基线 `onSetPubSetting`）：两行，只有「切到另一边」能点。
fn pub_setting(t: Target) {
    let setting =
        dyn_menu::pub_setting(t.card.author.as_ref().and_then(|a| a.badge_text.as_deref()));
    let rows = vec![
        DynChoiceRow {
            text: "所有用户可见".into(),
            enabled: setting.private,
        },
        DynChoiceRow {
            text: "仅自己可见".into(),
            enabled: !setting.private,
        },
    ];
    with_state(|s| {
        s.choice = Some((
            t,
            Choice::Pub {
                action: setting.action,
                badge_after: setting.badge_after,
            },
        ));
    });
    show_choices(rows);
}

/// 互动设置（基线 `onSetReplySubject`）：先取评论区两个开关的状态，再弹框。
fn reply_setting(t: Target) {
    let Some(target) = t.card.reply_target() else {
        toast("这条动态没有评论区");
        return;
    };
    let (oid, kind) = (target.oid, target.kind);
    spawn(
        move |session, transport| async move {
            let ctx = write_context(&session)?;
            bili_api::reply::fetch_reply_interaction(&transport, &ctx, oid, kind).await
        },
        move |result| match result {
            Ok(r) => {
                let rows = dyn_menu::reply_setting_rows(&r);
                let shown = rows
                    .iter()
                    .map(|row| DynChoiceRow {
                        text: row.label.into(),
                        enabled: row.enabled,
                    })
                    .collect();
                let actions = [rows[0].action, rows[1].action];
                with_state(|s| s.choice = Some((t, Choice::Reply { oid, kind, actions })));
                show_choices(shown);
            }
            Err(e) => toast(e.detail()),
        },
    );
}

fn choice(k: i32) {
    let picked = with_state(|s| s.choice.take()).flatten();
    show_choices(Vec::new());
    let Some((t, c)) = picked else { return };
    match c {
        Choice::Pub {
            action,
            badge_after,
        } => {
            let (tab, id) = (t.tab, t.id.clone());
            let send_id = id.clone();
            spawn(
                move |session, transport| async move {
                    let ctx = write_context(&session)?;
                    bili_api::dynamic::send_private_pub(&transport, &ctx, &send_id, None, action)
                        .await
                },
                move |result| match result {
                    Ok(()) => {
                        crate::dyn_feed::update_card(tab, &id, |c| {
                            if let Some(a) = c.author.as_mut() {
                                a.badge_text = badge_after.map(str::to_owned);
                            }
                        });
                        toast("设置成功");
                    }
                    Err(e) => toast(if e.detail().is_empty() {
                        "设置失败"
                    } else {
                        e.detail()
                    }),
                },
            );
        }
        Choice::Reply { oid, kind, actions } => {
            let Some(&action) = usize::try_from(k).ok().and_then(|k| actions.get(k)) else {
                return;
            };
            let on_detail = t.tab == crate::dyn_feed::DETAIL_TAB;
            spawn(
                move |session, transport| async move {
                    let ctx = write_context(&session)?;
                    bili_api::dyn_publish::send_reply_subject_modify(
                        &transport, &ctx, oid, kind, action,
                    )
                    .await
                },
                move |result| match result {
                    Ok(msg) => {
                        if let Some(msg) = msg {
                            toast(&msg);
                        }
                        // 动态详情：半秒后重取评论区（基线 `onSetReplySubject`）。
                        if on_detail {
                            slint::Timer::single_shot(
                                std::time::Duration::from_millis(500),
                                crate::reply::reload,
                            );
                        }
                    }
                    Err(e) => toast(e.detail()),
                },
            );
        }
    }
}

/// 删除确认框（基线 `onRemove`）：确定后删，成功从列表摘掉。
fn confirm(ok: bool) {
    let target = with_state(|s| s.confirm.take()).flatten();
    if let Some(app) = window() {
        app.global::<DynMenu>()
            .set_confirm_text(SharedString::default());
    }
    let (true, Some(t)) = (ok, target) else {
        return;
    };
    let (tab, id) = (t.tab, t.id);
    let send_id = id.clone();
    spawn(
        move |session, transport| async move {
            let ctx = write_context(&session)?;
            bili_api::dyn_publish::send(
                &transport,
                &ctx,
                &bili_api::dyn_publish::remove_request(&send_id),
            )
            .await
        },
        move |result| match result {
            Ok(()) => {
                crate::dyn_feed::remove_card(tab, &id);
                toast("删除成功");
            }
            Err(e) => toast(e.detail()),
        },
    );
}

/// `KK_NAV` 的 `dyn-like=n` / `dyn-menu…` / `dyn-confirm=` / `dyn-choice…`
/// （`rest` 是去掉 `dyn` 之后的部分）。认不出返回 false。
pub fn debug_run(rest: &str, current: i32) -> bool {
    let num = |p: &str| rest.strip_prefix(p).and_then(|n| n.parse::<i32>().ok());
    if let Some(n) = num("-like=") {
        like(current, n);
    } else if let Some(n) = num("-menu-all=") {
        open_with(current, n, true);
    } else if let Some(k) = num("-menu-pick=") {
        choose(k);
    } else if let Some(n) = num("-menu=") {
        open(current, n);
    } else if let Some(v) = num("-confirm=") {
        confirm(v != 0);
    } else if rest == "-choice-demo" {
        // 不发请求，摆一个可见范围框看样子。
        if let Some((tab, _, card)) = crate::dyn_feed::card_for_menu(current, 0) {
            let id = card.id_str.clone().unwrap_or_default();
            pub_setting(Target {
                tab,
                id,
                card,
                items: Vec::new(),
                at: (-1, -1),
            });
        }
    } else if let Some(k) = num("-choice=") {
        choice(k);
    } else {
        return false;
    }
    true
}
