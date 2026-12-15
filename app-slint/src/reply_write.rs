//! 评论区写操作（#386，EPIC #349 模块 3）：赞 / 踩、发评论与回复（含表情
//! 面板）、长按菜单（复制、删除、举报、置顶）。
//!
//! - 请求：`bili_api::reply_write`（赞踩、置顶、举报、发评论）与
//!   `bili_api::video_write::reply_del_request`（删除）
//! - 规则：`bili_domain::reply_action`（赞踩后的计数、菜单项、举报理由表、
//!   「回复 @xx :」前缀）
//! - 评论区的实体与行在 `reply.rs`，这里只经它的「写操作的接口」改
//!
//! 写操作都要登录：未登录时点了提示「账号未登录」（基线同）。账号按接口表选
//! （这几条都落主账号），请求带它的 Cookie 与 csrf（`Session::context`）。
//!
//! 发送成功后按设置做反诈检查、菜单「检查评论」（#612，`crate::antifraud`）。
//!
//! 与基线不同、先不做的：未登录时菜单里的「屏蔽」（Slint 还没有本地黑名单，
//! 随设置页迁移）、自由复制、@ 人与配图（发评论只有文字与表情）。
//!
//! 「保存评论」「保存评论链」（#659）把行交给 [`crate::save_card`] 出图。

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use bili_api::http::TransportConfig;
use bili_api::reply_write::{self, ReplyAddParams};
use bili_api::request::PreparedWrite;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::image_url;
use bili_domain::reply::EmotePackage;
use bili_domain::reply_action::{self, ReplyVote};
use bili_domain::reply_grpc::ReplyEntity;
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};

use crate::reply::{self, Env};
use crate::slots::SlotList;
use crate::{AppWindow, EmoteCell, EmotePack, FeedPhase, ReplyWrite, ReportRow};

/// 接口串（基线 `Api.*` 原值），按它查账号（都落主账号）。
mod api {
    pub const LIKE: &str = "/x/v2/reply/action";
    pub const HATE: &str = "/x/v2/reply/hate";
    pub const ADD: &str = "/x/v2/reply/add";
    pub const DEL: &str = "/x/v2/reply/del";
    pub const TOP: &str = "/x/v2/reply/top";
    pub const REPORT: &str = "/x/v2/reply/report";
    pub const EMOTE: &str = "/x/emote/user/panel/web";
}

/// 表情图的缩略图质量（同评论正文里的表情）。
const EMOTE_QUALITY: u32 = image_url::DEFAULT_QUALITY;

/// 表情格可见区上下各多摆多远，逻辑像素：约两行。
const EMOTE_OVERSCAN: f32 = 128.;

/// 文字表情组（基线 `EmotePackage.type == 4`）。
const TEXT_PACK: i64 = 4;

#[derive(Default)]
struct State {
    /// 正在回复的那条：`(list, rpid, 实体)`；`None` = 发根评论。
    compose: Option<(i32, ReplyEntity)>,
    /// 菜单 / 举报针对的那条。
    menu: Option<(i32, ReplyEntity)>,
    /// 表情包：`None` = 还没取。
    emotes: Option<Vec<EmotePackage>>,
    emotes_loading: bool,
    /// 正在发赞踩请求的 rpid，连点只发一次。
    voting: HashSet<i64>,
    /// 正在取的表情图。
    images_loading: HashSet<String>,
    /// 当前这一组的表情格，只摆可见区附近的几格（#938）。换组时整组换进来；
    /// 评论、私信、发布动态几处的表情面板共用。
    emote_grid: Option<Rc<SlotList<EmoteCell>>>,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

pub fn install(app: &AppWindow) {
    let ui = app.global::<ReplyWrite>();
    ui.on_vote(vote);
    ui.on_reply_to(reply_to);
    ui.on_send(send);
    ui.on_close_compose(close_compose);
    ui.on_emote_toggle(emote_toggle);
    ui.on_emote_select(emote_select);
    ui.on_emote_pick(emote_pick);
    // 格子边长随组变（小表情 40、普通 64、文字 96），由界面经 `fixed-size` 报来；
    // 格子之间没有缝，同 `EmotePanel`。
    let weak = app.as_weak();
    let grid = Rc::new(SlotList::new(
        virtual_list::Config {
            sizing: virtual_list::Sizing::Fixed(64.),
            lanes: 1,
            spacing: 0.,
            cross_spacing: 0.,
            overscan: EMOTE_OVERSCAN,
        },
        1,
        |_: &EmoteCell| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<ReplyWrite>().set_emote_extent(extent);
            }
        },
    ));
    ui.set_emote_slots(grid.rows(0));
    ui.set_emote_spots(grid.spots(0));
    // 不经 `STATE`：界面建槽位的途中就会调到。
    let arrange = grid.clone();
    ui.on_emote_arrange(move |view, fresh| arrange.arrange(&view, fresh));
    STATE.with_borrow_mut(|s| s.emote_grid = Some(grid));
    ui.on_menu(menu);
    ui.on_copy(copy);
    ui.on_free_copy(free_copy);
    ui.on_delete(delete);
    ui.on_report(report_open);
    ui.on_report_select(report_select);
    ui.on_report_send(report_send);
    ui.on_toggle_top(toggle_top);
    ui.on_check(check);
    ui.on_save(save);
    ui.on_save_chain(save_chain);
    let rows: Vec<ReportRow> = reply_action::comment_report_groups()
        .into_iter()
        .flat_map(|g| {
            std::iter::once(ReportRow {
                header: true,
                text: g.title.into(),
                code: -1,
            })
            .chain(g.reasons.into_iter().map(|r| ReportRow {
                header: false,
                text: r.label.into(),
                code: i32::try_from(r.code).unwrap_or(-1),
            }))
        })
        .collect();
    ui.set_report_rows(ModelRc::new(VecModel::from(rows)));
}

fn toast(env: &Env, text: &str) {
    if let Some(app) = env.window.upgrade() {
        crate::toast::show(&app, text, false);
    }
}

/// 已登录才往下走；未登录提示一句（基线 `_toastNotLogin`）。
fn logged_in(env: &Env) -> bool {
    if env.session.main_account().is_some() {
        return true;
    }
    toast(env, "账号未登录");
    false
}

fn viewer_mid(env: &Env) -> i64 {
    env.session
        .main_account()
        .and_then(|a| a.mid())
        .unwrap_or(0)
}

/// 发一条没有载荷的写请求，回到 UI 线程上处理结果。
fn spawn_plain(
    env: &Env,
    api: &'static str,
    prepared: PreparedWrite,
    done: impl FnOnce(Result<(), String>) + Send + 'static,
) {
    let session = env.session.clone();
    env.rt.spawn(async move {
        let anon = session.get().await;
        let ctx = session.context(&anon, api);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result = reply_write::send(&transport, &ctx, &prepared)
            .await
            .map_err(|e| e.to_string());
        let _ = slint::invoke_from_event_loop(move || done(result));
    });
}

fn with_ui(f: impl FnOnce(&AppWindow, ReplyWrite<'_>)) {
    if let Some(env) = reply::env()
        && let Some(app) = env.window.upgrade()
    {
        f(&app, app.global::<ReplyWrite>());
    }
}

// ─────────────────────────── 赞 / 踩 ───────────────────────────

fn vote(list: i32, index: i32, like: bool) {
    let Some(env) = reply::env() else { return };
    let Some(e) = reply::entity(list, index) else {
        return;
    };
    if !logged_in(&env) {
        return;
    }
    let rpid = e.id;
    if !STATE.with_borrow_mut(|s| s.voting.insert(rpid)) {
        return;
    }
    let current = ReplyVote {
        action: e.control.action,
        like: e.like,
    };
    let (prepared, api) = if like {
        (
            reply_write::like_request(e.kind, e.oid, rpid, current.like_target()),
            api::LIKE,
        )
    } else {
        (
            reply_write::hate_request(e.kind, e.oid, rpid, current.dislike_target()),
            api::HATE,
        )
    };
    let window = env.window.clone();
    spawn_plain(&env, api, prepared, move |result| {
        STATE.with_borrow_mut(|s| s.voting.remove(&rpid));
        let Some(app) = window.upgrade() else { return };
        match result {
            Ok(()) => {
                let (next, text) = if like {
                    let undo = current.action == reply_action::action::LIKED;
                    (
                        current.after_like(),
                        if undo { "取消赞" } else { "点赞成功" },
                    )
                } else {
                    let undo = current.action == reply_action::action::DISLIKED;
                    (
                        current.after_dislike(),
                        if undo { "取消踩" } else { "点踩成功" },
                    )
                };
                crate::toast::show(&app, text, false);
                if let Some(i) = reply::locate(list, rpid) {
                    reply::update(list, i, |e| {
                        e.like = next.like;
                        e.control.action = next.action;
                    });
                }
            }
            Err(e) => {
                eprintln!("[reply] 赞踩失败：{e}");
                crate::toast::show(&app, &e, false);
            }
        }
    });
}

// ─────────────────────────── 发评论 ───────────────────────────

fn reply_to(list: i32, index: i32) {
    let Some(env) = reply::env() else { return };
    if env.oid == 0 || !logged_in(&env) {
        return;
    }
    let target = if list < 0 {
        None
    } else {
        let Some(e) = reply::entity(list, index) else {
            return;
        };
        Some((list, e))
    };
    let title = match &target {
        None => "发表评论".to_owned(),
        Some((_, e)) => format!("回复 @{}", e.member.name),
    };
    // 换了回复对象就清掉草稿；同一个对象再打开保留（基线按对象存草稿）。
    let same = STATE.with_borrow(|s| {
        s.compose.as_ref().map(|(_, e)| e.id) == target.as_ref().map(|(_, e)| e.id)
    });
    STATE.with_borrow_mut(|s| s.compose = target);
    with_ui(|_, ui| {
        if !same {
            ui.set_compose_text(SharedString::new());
        }
        ui.set_compose_title(title.into());
        ui.set_emote_open(false);
        ui.set_compose_open(true);
    });
}

fn close_compose() {
    with_ui(|_, ui| {
        ui.set_compose_open(false);
        ui.set_emote_open(false);
    });
}

fn send() {
    let Some(env) = reply::env() else { return };
    let Some(app) = env.window.upgrade() else {
        return;
    };
    let ui = app.global::<ReplyWrite>();
    let text = ui.get_compose_text().to_string();
    if text.trim().is_empty() || ui.get_sending() || !logged_in(&env) {
        return;
    }
    let target = STATE.with_borrow(|s| s.compose.clone());
    // 回复根评论：root = parent = 它；回复楼里的一条：root 是楼主、parent 是它
    // （基线 `ReplyReplyController` 打开回复页时传的那两个值）。
    let (root, parent) = match &target {
        None => (0, 0),
        Some((_, e)) if e.root == 0 => (e.id, e.id),
        Some((_, e)) => (e.root, e.id),
    };
    let message = reply_action::reply_message(
        &text,
        target
            .as_ref()
            .map(|(_, e)| (e.member.name.as_str(), e.root)),
    );
    let params = ReplyAddParams {
        kind: env.kind,
        oid: env.oid,
        root,
        parent,
        message,
        ..ReplyAddParams::default()
    };
    ui.set_sending(true);
    let session = env.session.clone();
    let window = env.window.clone();
    let target_pos = target.as_ref().map(|(list, e)| (*list, e.id));
    env.rt.spawn(async move {
        let anon = session.get().await;
        let ctx = session.context(&anon, api::ADD);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result = reply_write::send_add(&transport, &ctx, &params)
            .await
            .map_err(|e| e.to_string());
        let _ = slint::invoke_from_event_loop(move || {
            let Some(app) = window.upgrade() else { return };
            let ui = app.global::<ReplyWrite>();
            ui.set_sending(false);
            match result {
                Ok(reply) => {
                    crate::toast::show(&app, "发送成功", false);
                    ui.set_compose_text(SharedString::new());
                    ui.set_compose_open(false);
                    ui.set_emote_open(false);
                    STATE.with_borrow_mut(|s| s.compose = None);
                    if let Some(reply) = reply {
                        // 记进「我的评论」（#432，基线 `GStorage.reply.put`）。
                        crate::my_reply::record(&reply);
                        // 反诈：过一会儿换无账号看看这条在不在（#612）。
                        crate::antifraud::reply_sent(&reply);
                        let target = match target_pos {
                            None => None,
                            Some((list, rpid)) => match reply::locate(list, rpid) {
                                Some(i) => Some((list, i)),
                                // 那一条已经不在了（换了排序、关了楼）：不插。
                                None => return,
                            },
                        };
                        reply::insert(reply, target);
                    }
                }
                Err(e) => {
                    eprintln!("[reply] 发评论失败：{e}");
                    crate::toast::show(&app, &e, false);
                }
            }
        });
    });
}

// ─────────────────────────── 表情面板 ───────────────────────────

fn emote_toggle() {
    let open = with_ui_ret(|ui| {
        let open = !ui.get_emote_open();
        ui.set_emote_open(open);
        open
    })
    .unwrap_or(false);
    if open {
        load_emotes();
    }
}

fn with_ui_ret<R>(f: impl FnOnce(ReplyWrite<'_>) -> R) -> Option<R> {
    let env = reply::env()?;
    let app = env.window.upgrade()?;
    Some(f(app.global::<ReplyWrite>()))
}

/// 取表情包（已取过 / 正在取时什么也不做）。发布动态页也用（#497）。
pub(crate) fn load_emotes() {
    let Some(env) = reply::env() else { return };
    let start = STATE.with_borrow_mut(|s| {
        if s.emotes.is_some() || s.emotes_loading {
            return false;
        }
        s.emotes_loading = true;
        true
    });
    if !start {
        return;
    }
    with_ui(|_, ui| ui.set_emote_phase(FeedPhase::Loading));
    let session = env.session.clone();
    env.rt.spawn(async move {
        let anon = session.get().await;
        let ctx = session.context(&anon, api::EMOTE);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result = bili_api::reply::fetch_emote_panel(&transport, &ctx, "reply")
            .await
            .map_err(|e| e.to_string());
        let _ = slint::invoke_from_event_loop(move || emotes_loaded(result));
    });
}

fn emotes_loaded(result: Result<Vec<EmotePackage>, String>) {
    STATE.with_borrow_mut(|s| s.emotes_loading = false);
    let packs = match result {
        Ok(p) => p,
        Err(e) => {
            eprintln!("[reply] 取表情包失败：{e}");
            with_ui(|_, ui| {
                ui.set_emote_phase(FeedPhase::Error);
                ui.set_emote_error(e.into());
            });
            return;
        }
    };
    let covers = reply::env().map(|e| e.covers);
    let cached = |url: &str| {
        covers
            .as_ref()
            .and_then(|c| c.cached(url))
            .map(Image::from_rgba8)
            .unwrap_or_default()
    };
    let models: Vec<EmotePack> = packs
        .iter()
        .map(|p| {
            let is_text = p.kind == Some(TEXT_PACK);
            let items: Vec<EmoteCell> = p
                .emote
                .iter()
                .map(|e| {
                    let url = e
                        .url
                        .as_deref()
                        .filter(|u| !u.is_empty() && !is_text)
                        .map(|u| image_url::thumbnail(u, EMOTE_QUALITY))
                        .unwrap_or_default();
                    EmoteCell {
                        image: cached(&url),
                        url: url.into(),
                        text: e.text.clone().unwrap_or_default().into(),
                        is_text: is_text || e.url.as_deref().is_none_or(str::is_empty),
                    }
                })
                .collect();
            let small = p
                .emote
                .first()
                .and_then(|e| e.meta.as_ref())
                .and_then(|m| m.size)
                == Some(1);
            let icon_url = p
                .url
                .as_deref()
                .map(|u| image_url::thumbnail(u, EMOTE_QUALITY))
                .unwrap_or_default();
            EmotePack {
                icon: cached(&icon_url),
                icon_url: icon_url.into(),
                small,
                is_text,
                items: ModelRc::new(VecModel::from(items)),
            }
        })
        .collect();
    let model = Rc::new(VecModel::from(models));
    STATE.with_borrow_mut(|s| s.emotes = Some(packs));
    with_ui(|_, ui| {
        ui.set_emote_packs(ModelRc::from(model.clone()));
        ui.set_emote_pack(0);
        ui.set_emote_phase(FeedPhase::Ready);
    });
    // 组图标全取，表情图只取当前这一组。
    let icons: Vec<String> = (0..model.row_count())
        .filter_map(|i| model.row_data(i))
        .map(|p| p.icon_url.to_string())
        .collect();
    for url in icons {
        load_image(url);
    }
    emote_select(0);
}

fn emote_select(pack: i32) {
    let cells = with_ui_ret(|ui| {
        ui.set_emote_pack(pack);
        let packs = ui.get_emote_packs();
        let p = packs.row_data(usize::try_from(pack).ok()?)?;
        Some(p.items.iter().collect::<Vec<_>>())
    })
    .flatten()
    .unwrap_or_default();
    let urls: Vec<String> = cells
        .iter()
        .filter(|c| !c.url.is_empty())
        .map(|c| c.url.to_string())
        .collect();
    if let Some(grid) = STATE.with_borrow(|s| s.emote_grid.clone()) {
        grid.set_vec(cells);
    }
    for url in urls {
        load_image(url);
    }
}

fn load_image(url: String) {
    let Some(env) = reply::env() else { return };
    if url.is_empty() {
        return;
    }
    if let Some(px) = env.covers.cached(&url) {
        paint(&url, Image::from_rgba8(px));
        return;
    }
    if !STATE.with_borrow_mut(|s| s.images_loading.insert(url.clone())) {
        return;
    }
    let covers = env.covers.clone();
    env.rt.spawn(async move {
        let px = covers.load(&url).await;
        let _ = slint::invoke_from_event_loop(move || {
            STATE.with_borrow_mut(|s| s.images_loading.remove(&url));
            if let Some(px) = px {
                paint(&url, Image::from_rgba8(px));
            }
        });
    });
}

/// 一张表情图回来了：填进用到它的组图标与格子。
fn paint(url: &str, image: Image) {
    let grid = STATE.with_borrow(|s| s.emote_grid.clone());
    with_ui(|_, ui| {
        let current = usize::try_from(ui.get_emote_pack()).ok();
        let packs = ui.get_emote_packs();
        for i in 0..packs.row_count() {
            let Some(mut p) = packs.row_data(i) else {
                continue;
            };
            if p.icon_url.as_str() == url {
                p.icon = image.clone();
                packs.set_row_data(i, p.clone());
            }
            for j in 0..p.items.row_count() {
                if let Some(mut c) = p.items.row_data(j)
                    && c.url.as_str() == url
                {
                    c.image = image.clone();
                    p.items.set_row_data(j, c.clone());
                    if let Some(grid) = grid.as_ref().filter(|_| current == Some(i)) {
                        grid.set_row_data(j, c);
                    }
                }
            }
        }
    });
}

/// 点了一个表情：把它的文本接到正文末尾（Slint 的 TextEdit 拿不到光标位置）。
/// 表情面板第 `pack` 组第 `index` 个插进正文的文本（如 `[doge]`）。
pub(crate) fn emote_text(pack: i32, index: i32) -> Option<String> {
    let env = reply::env()?;
    let app = env.window.upgrade()?;
    let ui = app.global::<ReplyWrite>();
    let cell = ui
        .get_emote_packs()
        .row_data(usize::try_from(pack).ok()?)?
        .items
        .row_data(usize::try_from(index).ok()?)?;
    Some(cell.text.to_string())
}

fn emote_pick(pack: i32, index: i32) {
    with_ui(|_, ui| {
        let Some(cell) = usize::try_from(pack)
            .ok()
            .and_then(|p| ui.get_emote_packs().row_data(p))
            .and_then(|p| p.items.row_data(usize::try_from(index).ok()?))
        else {
            return;
        };
        let mut text = ui.get_compose_text().to_string();
        text.push_str(&cell.text);
        ui.set_compose_text(text.into());
    });
}

// ─────────────────────────── 菜单 ───────────────────────────

fn menu(list: i32, index: i32) {
    let Some(env) = reply::env() else { return };
    let Some(e) = reply::entity(list, index) else {
        return;
    };
    let m = reply_action::reply_menu(viewer_mid(&env), env.up_mid, e.member.mid, list == 0);
    let viewer = viewer_mid(&env);
    let preview = if viewer == e.member.mid {
        e.content.message.clone()
    } else {
        format!("@{}:\n{}", e.member.name, e.content.message)
    };
    let is_top = e.control.is_up_top;
    STATE.with_borrow_mut(|s| s.menu = Some((list, e)));
    with_ui(|_, ui| {
        ui.set_menu_delete(m.delete);
        ui.set_menu_report(m.report);
        ui.set_menu_top(m.top);
        ui.set_menu_check(m.check);
        // 「保存评论链」只在楼中楼里（基线 `getReplyChain != null && id != root`）。
        ui.set_menu_chain(list == 1);
        ui.set_menu_is_top(is_top);
        ui.set_delete_preview(preview.into());
        ui.set_confirm_delete(false);
        ui.set_menu_open(true);
    });
}

fn menu_target() -> Option<(i32, ReplyEntity)> {
    STATE.with_borrow(|s| s.menu.clone())
}

fn close_menu() {
    with_ui(|_, ui| {
        ui.set_menu_open(false);
        ui.set_confirm_delete(false);
    });
}

/// 「复制全部」（基线 `Utils.copyText(message)`）。字由 Rust 拼（#726）：表情
/// 是 `[名称]`，链接留显示的文字；分词拿不到时（评论区状态已清）退回原文。
fn copy() {
    let Some((_, e)) = menu_target() else { return };
    close_menu();
    let text = crate::reply::copy_text(&e).unwrap_or_else(|| e.content.message.clone());
    with_ui(|app, _| crate::text_copy::copy(app, &text));
}

/// 「自由复制」（基线 `showReplyCopyDialog`，#726）：同一段字放进只读输入框。
fn free_copy() {
    let Some((_, e)) = menu_target() else { return };
    close_menu();
    let text = crate::reply::copy_text(&e).unwrap_or_else(|| e.content.message.clone());
    with_ui(|app, _| crate::text_copy::free(app, &text));
}

/// 「保存评论」（#659）：把这一行摆进分享卡片。
fn save() {
    let Some((list, e)) = menu_target() else {
        return;
    };
    close_menu();
    let index = locate_menu_row(list, &e);
    let Some(row) = index.and_then(|i| reply::shown_row(list, i)) else {
        return;
    };
    crate::save_card::open_replies(vec![row], false, &e);
}

/// 「保存评论链」（#659）：楼中楼里这一条往上的回复链加楼主。
fn save_chain() {
    let Some((list, e)) = menu_target() else {
        return;
    };
    close_menu();
    if list != 1 {
        return;
    }
    let Some(chain) = locate_menu_row(list, &e).and_then(reply::thread_chain) else {
        return;
    };
    let split = chain
        .first()
        .is_some_and(|(_, first)| bili_core::save_card::chain_has_split(first.parent));
    // 链接按链里第一条拼（基线 `_parseReply(i.first)`）。
    let Some(first) = chain.first().map(|(_, e)| e.clone()) else {
        return;
    };
    let rows = chain.into_iter().map(|(r, _)| r).collect();
    crate::save_card::open_replies(rows, split, &first);
}

/// 菜单针对的那条现在在第几行（菜单开着时列表可能翻了页、删了行）。
fn locate_menu_row(list: i32, e: &ReplyEntity) -> Option<i32> {
    reply::locate(list, e.id)
}

/// 「检查评论」（#612，基线 `onCheckReply(isManual: true)`）。
fn check() {
    let Some((_, e)) = menu_target() else { return };
    close_menu();
    crate::antifraud::check_reply(&e);
}

fn delete() {
    let Some(env) = reply::env() else { return };
    let Some((list, e)) = menu_target() else {
        return;
    };
    close_menu();
    if !logged_in(&env) {
        return;
    }
    let rpid = e.id;
    let window = env.window.clone();
    spawn_plain(
        &env,
        api::DEL,
        bili_api::video_write::reply_del_request(e.kind, e.oid, rpid),
        move |result| {
            let Some(app) = window.upgrade() else { return };
            match result {
                Ok(()) => {
                    crate::toast::show(&app, "删除成功", false);
                    crate::my_reply::forget(rpid);
                    if let Some(i) = reply::locate(list, rpid) {
                        reply::remove(list, i);
                    }
                }
                Err(e) => {
                    eprintln!("[reply] 删除失败：{e}");
                    crate::toast::show(&app, &format!("删除失败, {e}"), false);
                }
            }
        },
    );
}

fn toggle_top() {
    let Some(env) = reply::env() else { return };
    let Some((list, e)) = menu_target() else {
        return;
    };
    close_menu();
    if list != 0 || !logged_in(&env) {
        return;
    }
    let rpid = e.id;
    let top = !e.control.is_up_top;
    let window = env.window.clone();
    spawn_plain(
        &env,
        api::TOP,
        reply_write::top_request(e.kind, e.oid, rpid, top),
        move |result| {
            let Some(app) = window.upgrade() else { return };
            match result {
                Ok(()) => {
                    crate::toast::show(
                        &app,
                        if top {
                            "置顶成功"
                        } else {
                            "取消置顶成功"
                        },
                        false,
                    );
                    if let Some(i) = reply::locate(0, rpid) {
                        reply::set_top(i, top);
                    }
                }
                Err(e) => {
                    eprintln!("[reply] 置顶失败：{e}");
                    crate::toast::show(&app, &e, false);
                }
            }
        },
    );
}

// ─────────────────────────── 举报 ───────────────────────────

fn report_open() {
    close_menu();
    let Some(env) = reply::env() else { return };
    if !logged_in(&env) {
        return;
    }
    with_ui(|_, ui| {
        ui.set_report_reason(-1);
        ui.set_report_with_content(false);
        ui.set_report_content_required(false);
        ui.set_report_content(SharedString::new());
        ui.set_report_ban(false);
        ui.set_report_open(true);
    });
}

fn report_select(code: i32) {
    let reason = Some(i64::from(code));
    with_ui(|_, ui| {
        ui.set_report_reason(code);
        ui.set_report_with_content(reply_action::report_with_content(reason));
        ui.set_report_content_required(reply_action::report_content_required(reason));
    });
}

fn report_send() {
    let Some(env) = reply::env() else { return };
    let Some((list, e)) = menu_target() else {
        return;
    };
    let Some(app) = env.window.upgrade() else {
        return;
    };
    let ui = app.global::<ReplyWrite>();
    let reason = ui.get_report_reason();
    if reason < 0 || ui.get_reporting() {
        return;
    }
    let content = ui.get_report_content().to_string();
    let required = reply_action::report_content_required(Some(i64::from(reason)));
    if required && content.trim().is_empty() {
        crate::toast::show(&app, "理由不能为空", false);
        return;
    }
    // 基线：显示了补充说明才带上（`isWithContent ? reasonDesc : null`）。
    let content = (ui.get_report_with_content() && !content.is_empty()).then_some(content);
    let ban = ui.get_report_ban();
    ui.set_reporting(true);
    let rpid = e.id;
    let window = env.window.clone();
    spawn_plain(
        &env,
        api::REPORT,
        reply_write::report_request(e.oid, rpid, i64::from(reason), content.as_deref(), ban),
        move |result| {
            let Some(app) = window.upgrade() else { return };
            let ui = app.global::<ReplyWrite>();
            ui.set_reporting(false);
            match result {
                Ok(()) => {
                    ui.set_report_open(false);
                    crate::toast::show(&app, "举报成功", false);
                    if let Some(i) = reply::locate(list, rpid) {
                        reply::remove(list, i);
                    }
                }
                Err(e) => {
                    eprintln!("[reply] 举报失败：{e}");
                    crate::toast::show(&app, &e, false);
                }
            }
        },
    );
}

/// 调试（`KK_NAV=…:reply=动作`）：`compose` 打开发评论面板、`emote` 连同表情
/// 面板一起开、`menu=n` 打开第 n 条的菜单、`report=n` 打开第 n 条的举报面板、
/// `delete=n` 打开删除确认。都不发请求，只为出图。
pub fn debug_run(app: &AppWindow, action: &str) {
    let ui = app.global::<ReplyWrite>();
    let (verb, n) = match action.split_once('=') {
        Some((v, n)) => (v, n.parse::<i32>().unwrap_or(0)),
        None => (action, 0),
    };
    match verb {
        "compose" | "emote" => {
            STATE.with_borrow_mut(|s| s.compose = None);
            ui.set_compose_title("发表评论".into());
            ui.set_compose_open(true);
            if verb == "emote" {
                ui.set_emote_open(true);
                load_emotes();
            }
        }
        "menu" | "report" | "delete" => {
            menu(0, n);
            if verb == "report" {
                ui.set_menu_open(false);
                ui.set_report_reason(-1);
                ui.set_report_open(true);
                report_select(22);
            } else if verb == "delete" {
                ui.set_confirm_delete(true);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use bili_domain::account::{AccountType, RequestAccount, request_account};

    use super::api;

    /// 这几条写接口都落主账号（基线没有把它们列进接口表的其他槽位）。
    #[test]
    fn write_apis_use_the_main_account() {
        for p in [
            api::LIKE,
            api::HATE,
            api::ADD,
            api::DEL,
            api::TOP,
            api::REPORT,
            api::EMOTE,
        ] {
            assert_eq!(
                request_account(p),
                RequestAccount::Slot(AccountType::Main),
                "{p}"
            );
        }
    }
}
