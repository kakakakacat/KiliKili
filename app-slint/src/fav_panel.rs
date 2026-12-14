//! 详情页的「收藏」按钮与收藏面板（#427，EPIC #351 模块 5）。
//!
//! 对应基线 `FavMixin`（`v0.1.0:lib/pages/common/common_intro_controller.dart`）
//! 与 `v0.1.0:lib/pages/fav_panel/view.dart`。接口都在 Rust（`bili_api::fav` 的
//! `video_in_folder_request` / `fav_video_request` / `unfav_all_request`），
//! 面板一行的计数与已满、提交的差集、快速收藏夹回退在 `bili_domain::mine`
//! （#420）；这里只管什么时候发、把结果摆到界面上。
//!
//! - **点「收藏」**：没登录提示「账号未登录」（基线 `showFavBottomSheet`）。
//!   快速收藏关着（默认，基线 `Pref.enableQuickFav` 默认 false）：点按开面板，
//!   长按什么也不做；开着：点按快速收藏、长按开面板。
//! - **面板**：列出自己的收藏夹（带本视频在不在里面），勾选 / 取消时计数即时
//!   变化，已满且没勾的行不可点；「完成」按差集发一次 `batch-deal`，成功后
//!   关面板、按提交后的状态改高亮与计数。「新建收藏夹」走 #425 的新建页，
//!   建好回来插在第二行并勾上（基线同）。
//! - **快速收藏**：已收藏就从所有收藏夹移出（`unfav-all`），否则收进记住的
//!   收藏夹（`fav.quick_id`），记住的不在列表里就清掉记录、用第一个。
//!   开关是设置项 `enableQuickFav`（旧键 `fav.quick_enabled` 启动时迁过去），在
//!   「其它设置」（#624）里切。
//! - **高亮**：进详情页时（已登录）查一次本视频在不在自己的收藏夹里
//!   （同一条 `list-all?rid=` 接口，有一个 `fav_state == 1` 就算已收藏）。基线
//!   用的是 `archive/relation`，那条接口还没迁到 Rust，这里不为它单开一刀。
//!
//! - **音频页（#654）**：同一个面板，按（oid，2 视频音频 / 12 音频区稿件，基线
//!   `getFavRidType`）收藏；高亮与计数直接取列表条目里的 `hasFav` / 收藏数（基线
//!   `_updateCurrItem`，不另查），也不做「已收藏时计数至少为 1」。详情页与音频页
//!   各占一个槽（[`Host`]），从音频页看 MV、再返回时各自的状态都还在。
//!
//! 调试：`KK_NAV=…:favpanel`（点按）、`favpanel-long`（长按）、
//! `favpanel-toggle=n`、`favpanel-done`、`favpanel-cancel`、
//! `favpanel-quick=0|1`（改快速收藏开关）。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::fav::FavFolder;
use bili_domain::{mine, settings};
use slint::{ComponentHandle, ModelRc, VecModel, Weak};
use tokio::runtime::Handle;

use crate::session::{Session, api};
use crate::store::Store;
use crate::{AppWindow, Audio, DetailFeed, FavPanel, FavPanelItem, FeedPhase};

/// 快速收藏开关（基线 `SettingBoxKey.enableQuickFav`，默认关）。
const KEY_QUICK_ENABLED: &str = settings::keys::ENABLE_QUICK_FAV;
/// 记住的快速收藏夹（基线 `SettingBoxKey.quickFavId`）。
const KEY_QUICK_ID: &str = settings::keys::QUICK_FAV_ID;
/// 稿件在收藏接口里的类型（基线 ugc `getFavRidType => (aid, 2)`）。
const UGC_TYPE: i64 = 2;
/// 番剧分集在收藏接口里的类型（基线 pgc `getFavRidType => (epId, 24)`，#905）。
const PGC_TYPE: i64 = 24;

/// 收藏按钮在哪一页（#654）：两页各记各的。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Host {
    Detail = 0,
    Audio = 1,
}

/// 一页的收藏按钮。
#[derive(Debug, Clone, Default)]
struct Slot {
    /// 当前这条稿件（音频页是 oid）。
    aid: i64,
    /// 收藏接口里的类型（稿件 2，音频区稿件 12）。
    kind: i64,
    /// 详情接口给的收藏数。
    base: i64,
    /// 本页里收藏 / 取消带来的增减（基线 `updateFavCount`）。
    delta: i64,
    has_fav: bool,
    /// 「是否已收藏」查到过的那个 `(aid, mid)`；登录 / 换号后再进来要重查。
    status_for: Option<(i64, i64)>,
    /// 快速收藏落到哪个夹子：查一次之后缓存（基线 `FavMixin.quickFavId`），
    /// 换稿件清掉。
    quick_id: Option<i64>,
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    store: Rc<Store>,
    /// 眼下按哪一页的按钮操作（面板、快速收藏都对它）。
    host: Host,
    slots: [Slot; 2],
    /// 面板上的收藏夹，与界面一一对应。
    folders: Vec<FavFolder>,
    /// 服务端说本视频已在的夹子；`None` 是还没查到。
    faved: Option<Vec<i64>>,
    /// 当前勾选。
    selected: Vec<i64>,
    shown: bool,
    submitting: bool,
    /// 每次取面板 / 换稿件加一，丢掉旧结果。
    generation: u64,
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

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, session: Arc<Session>, store: Rc<Store>) {
    let feed = app.global::<DetailFeed>();
    feed.on_fav_tap(|| fav_pressed(false));
    feed.on_fav_long(|| fav_pressed(true));
    let ui = app.global::<FavPanel>();
    ui.on_toggle(toggle);
    ui.on_done(submit);
    ui.on_cancel(close);
    ui.on_retry(load_panel);
    ui.on_create(crate::fav_edit::open_create);
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        session,
        store,
        host: Host::Detail,
        slots: [Slot::default(), Slot::default()],
        folders: Vec::new(),
        faved: None,
        selected: Vec::new(),
        shown: false,
        submitting: false,
        generation: 0,
    }));
}

impl State {
    fn cur(&self) -> &Slot {
        &self.slots[self.host as usize]
    }

    fn cur_mut(&mut self) -> &mut Slot {
        &mut self.slots[self.host as usize]
    }
}

fn main_mid(s: &State) -> Option<i64> {
    s.session.main_account().and_then(|a| a.mid())
}

fn write_context(
    session: &Session,
    path: &str,
) -> Result<bili_api::http::RequestContext, DomainError> {
    session
        .account_for(path)
        .as_ref()
        .and_then(bili_api::account_request::web_context)
        .ok_or_else(|| DomainError::new(ErrorKind::Auth, "账号未登录"))
}

// ------------------------------------------------------------------ 详情页

/// 详情页摆出一条稿件（`detail::show`，含返回到它）。同一条稿件再摆一次时
/// 保留本页里收藏的增减与开着的面板（从新建收藏夹页回来）。
pub fn bind(aid: i64, favorite: i64) {
    bind_kind(aid, UGC_TYPE, favorite);
}

/// 番剧详情播放页换到一集（#905）：收藏对象是这一集的 `ep_id`、类型 24，计数是
/// 季的收藏数（基线 `pgcItem.stat.favorite`）。已收藏的状态由
/// `episode/community` 回来后经 [`set_faved`] 点亮，也照常查一次收藏夹。
pub fn bind_pgc(ep_id: i64, favorite: i64) {
    bind_kind(ep_id, PGC_TYPE, favorite);
}

fn bind_kind(aid: i64, kind: i64, favorite: i64) {
    let query = with_state(|s| {
        if s.host != Host::Detail {
            s.host = Host::Detail;
            s.generation += 1;
            hide(s);
        }
        if s.cur().aid != aid || s.cur().kind != kind {
            *s.cur_mut() = Slot {
                aid,
                kind,
                ..Slot::default()
            };
            s.generation += 1;
            hide(s);
        }
        s.cur_mut().base = favorite;
        publish_button(s, Host::Detail);
        let mid = main_mid(s)?;
        (aid > 0 && s.cur().status_for != Some((aid, mid))).then_some((aid, mid))
    })
    .flatten();
    if let Some((aid, mid)) = query {
        query_status(aid, kind, mid);
    }
}

/// 音频页摆出一条（#654，基线 `_updateCurrItem`）：按条目里的收藏数与
/// `hasFav` 重摆，本页之前的增减作废（基线同）。`kind` 见
/// `AudioQueue::fav_rid_type`。
pub fn bind_audio(oid: i64, kind: i64, favorite: i64, has_fav: bool) {
    with_state(|s| {
        if s.host != Host::Audio || s.cur().aid != oid {
            s.generation += 1;
            hide(s);
        }
        s.host = Host::Audio;
        *s.cur_mut() = Slot {
            aid: oid,
            kind,
            base: favorite,
            has_fav,
            ..Slot::default()
        };
        publish_button(s, Host::Audio);
    });
}

/// 回到某一页（音频页从视频详情返回时）：之后的点按对那一页的稿件。
pub fn activate(host: Host) {
    with_state(|s| {
        if s.host != host {
            s.host = host;
            s.generation += 1;
            hide(s);
        }
    });
}

/// 当前那一页的稿件已收藏（音频页判「已三连」用）。
pub fn faved(host: Host) -> bool {
    with_state(|s| s.slots[host as usize].has_fav).unwrap_or(false)
}

/// 别处查到了已收藏 / 未收藏（番剧的 `episode/community`，#905）：对得上当前
/// 这一条才改。
pub fn set_faved(host: Host, aid: i64, faved: bool) {
    with_state(|s| {
        let slot = &mut s.slots[host as usize];
        if slot.aid == aid && slot.has_fav != faved {
            slot.has_fav = faved;
            publish_button(s, host);
        }
    });
}

/// 三连成功后收藏也亮（基线 `actionTriple` 里 `hasFav = true`）。`count`：之前
/// 没收藏时计数加一（视频详情页的基线 `stat.favorite++`，#757）；音频页基线计数
/// 不动。
pub fn mark_faved(host: Host, aid: i64, count: bool) {
    with_state(|s| {
        let slot = &mut s.slots[host as usize];
        if slot.aid == aid {
            if count && !slot.has_fav {
                slot.delta += 1;
            }
            slot.has_fav = true;
            publish_button(s, host);
        }
    });
}

fn publish_button(s: &State, host: Host) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let slot = &s.slots[host as usize];
    let mut n = slot.base + slot.delta;
    match host {
        Host::Detail => {
            // 基线 `queryAllStatus`：已收藏时计数至少为 1。
            if slot.has_fav {
                n = n.max(1);
            }
            let ui = app.global::<DetailFeed>();
            ui.set_favorite(bili_core::display_format::count(n.max(0)).into());
            ui.set_faved(slot.has_fav);
        }
        Host::Audio => {
            let ui = app.global::<Audio>();
            ui.set_fav_text(bili_core::display_format::count(n.max(0)).into());
            ui.set_faved(slot.has_fav);
        }
    }
}

/// 进详情页时查一次本视频在不在自己的收藏夹里。
fn query_status(aid: i64, kind: i64, mid: i64) {
    let Some((rt, session)) = with_state(|s| (s.rt.clone(), s.session.clone())) else {
        return;
    };
    rt.spawn(async move {
        let result = fetch_folders(&session, mid, aid, kind).await;
        let _ = slint::invoke_from_event_loop(move || {
            // 查不到不提示（基线 `queryAllStatus` 失败时也不吭声）。
            let Ok(folders) = result else { return };
            with_state(|s| {
                let slot = &mut s.slots[Host::Detail as usize];
                if slot.aid != aid || slot.kind != kind {
                    return;
                }
                slot.status_for = Some((aid, mid));
                slot.has_fav = !faved_ids(&folders).is_empty();
                publish_button(s, Host::Detail);
            });
        });
    });
}

async fn fetch_folders(
    session: &Session,
    mid: i64,
    aid: i64,
    kind: i64,
) -> Result<Vec<FavFolder>, DomainError> {
    let transport = ReqwestTransport::new(TransportConfig::default());
    let anon = session.get().await;
    let ctx = session.context(&anon, api::FAV_FOLDER_ALL);
    bili_api::fav::fetch(
        &transport,
        &ctx,
        &bili_api::fav::video_in_folder_request(mid, aid, Some(kind)),
        bili_api::fav::parse_fav_folder_list,
    )
    .await
    .map(|l| l.list)
}

fn faved_ids(folders: &[FavFolder]) -> Vec<i64> {
    let pairs: Vec<(i64, Option<i64>)> = folders.iter().map(|f| (f.id, f.fav_state)).collect();
    mine::fav_faved_ids(&pairs)
}

/// 点 / 长按「收藏」（基线 `FavMixin.showFavBottomSheet`）。音频页的按钮也走
/// 这里（#654，基线 `AudioController.showFavBottomSheet` 同一套）。
pub fn fav_pressed(long: bool) {
    let Some((logged_in, quick, aid)) = with_state(|s| {
        (
            main_mid(s).is_some(),
            s.store.settings().bool(KEY_QUICK_ENABLED),
            s.cur().aid,
        )
    }) else {
        return;
    };
    if !logged_in {
        toast("账号未登录");
        return;
    }
    if aid <= 0 {
        return;
    }
    match (quick, long) {
        (true, false) => quick_fav(),
        (true, true) | (false, false) => open_panel(),
        (false, true) => {}
    }
}

// -------------------------------------------------------------------- 面板

/// 面板开着没有（返回键先关它）。
pub fn is_open() -> bool {
    with_state(|s| s.shown).unwrap_or(false)
}

fn open_panel() {
    with_state(|s| {
        s.shown = true;
        s.submitting = false;
        s.folders.clear();
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<FavPanel>();
            ui.set_submitting(false);
            ui.set_shown(true);
        }
    });
    load_panel();
}

/// 取收藏夹与本视频在哪些夹子里（基线 `queryVideoInFolder`，每次开面板都取）。
fn load_panel() {
    let Some((generation, rt, session, mid, aid, kind)) = with_state(|s| {
        s.generation += 1;
        s.faved = None;
        if let Some(app) = s.window.upgrade() {
            app.global::<FavPanel>().set_phase(FeedPhase::Loading);
        }
        Some((
            s.generation,
            s.rt.clone(),
            s.session.clone(),
            main_mid(s)?,
            s.cur().aid,
            s.cur().kind,
        ))
    })
    .flatten() else {
        return;
    };
    rt.spawn(async move {
        let result = fetch_folders(&session, mid, aid, kind).await;
        let _ = slint::invoke_from_event_loop(move || panel_loaded(generation, result));
    });
}

fn panel_loaded(generation: u64, result: Result<Vec<FavFolder>, DomainError>) {
    with_state(|s| {
        if s.generation != generation || !s.shown {
            return;
        }
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let ui = app.global::<FavPanel>();
        match result {
            Ok(folders) => {
                let faved = faved_ids(&folders);
                s.selected = faved.clone();
                s.faved = Some(faved);
                s.folders = folders;
                ui.set_phase(FeedPhase::Ready);
                publish_rows(s);
            }
            Err(e) => {
                ui.set_error(e.detail().into());
                ui.set_phase(FeedPhase::Error);
            }
        }
    });
}

fn publish_rows(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let faved = s.faved.as_deref().unwrap_or_default();
    let rows: Vec<FavPanelItem> = s
        .folders
        .iter()
        .map(|f| {
            let selected = s.selected.contains(&f.id);
            let row = mine::fav_panel_row(f.attr, f.media_count, faved.contains(&f.id), selected);
            FavPanelItem {
                title: f.title.as_str().into(),
                count: bili_core::display_format::count(row.count).into(),
                full: row.full,
                public: row.public,
                checked: selected,
            }
        })
        .collect();
    app.global::<FavPanel>()
        .set_rows(ModelRc::new(VecModel::from(rows)));
}

fn toggle(i: i32) {
    with_state(|s| {
        let Some(f) = usize::try_from(i).ok().and_then(|i| s.folders.get(i)) else {
            return;
        };
        let id = f.id;
        if let Some(pos) = s.selected.iter().position(|&x| x == id) {
            s.selected.remove(pos);
        } else {
            let faved = s.faved.as_deref().unwrap_or_default();
            // 已满且没勾的行不可点（界面已禁用，这里再挡一次）。
            if mine::fav_panel_row(f.attr, f.media_count, faved.contains(&id), false).full {
                return;
            }
            s.selected.push(id);
        }
        publish_rows(s);
    });
}

/// 「完成」（基线 `actionFavVideo` 的面板分支）。
fn submit() {
    let Some((rt, session, host, aid, kind, plan)) = with_state(|s| {
        // 还没取到（加载中 / 失败）时不提交。
        if s.submitting || s.faved.is_none() {
            return None;
        }
        let ids: Vec<i64> = s.folders.iter().map(|f| f.id).collect();
        let plan = mine::fav_submit(&ids, s.faved.as_deref(), &s.selected);
        s.submitting = true;
        if let Some(app) = s.window.upgrade() {
            app.global::<FavPanel>().set_submitting(true);
        }
        Some((
            s.rt.clone(),
            s.session.clone(),
            s.host,
            s.cur().aid,
            s.cur().kind,
            plan,
        ))
    })
    .flatten() else {
        return;
    };
    let join = |v: &[i64]| v.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
    let prepared = bili_api::fav::fav_video_request(
        &format!("{aid}:{kind}"),
        &join(&plan.add),
        &join(&plan.del),
    );
    let faved_after = plan.faved_after;
    rt.spawn(async move {
        let result = send(&session, api::FAV_VIDEO, &prepared).await;
        let _ = slint::invoke_from_event_loop(move || {
            with_state(|s| {
                s.submitting = false;
                if let Some(app) = s.window.upgrade() {
                    app.global::<FavPanel>().set_submitting(false);
                }
            });
            match result {
                Ok(()) => {
                    close();
                    with_state(|s| {
                        let slot = &mut s.slots[host as usize];
                        if slot.aid == aid && slot.has_fav != faved_after {
                            slot.delta += if faved_after { 1 } else { -1 };
                            slot.has_fav = faved_after;
                            publish_button(s, host);
                        }
                    });
                    toast(if faved_after {
                        "收藏成功"
                    } else {
                        "取消收藏成功"
                    });
                }
                Err(e) => toast(e.detail()),
            }
        });
    });
}

async fn send(
    session: &Session,
    path: &str,
    prepared: &bili_api::request::PreparedWrite,
) -> Result<(), DomainError> {
    let ctx = write_context(session, path)?;
    let transport = ReqwestTransport::new(TransportConfig::default());
    bili_api::fav::send_write(&transport, &ctx, prepared).await
}

fn hide(s: &mut State) {
    s.shown = false;
    s.submitting = false;
    if let Some(app) = s.window.upgrade() {
        let ui = app.global::<FavPanel>();
        ui.set_shown(false);
        ui.set_submitting(false);
    }
}

/// 关掉面板（取消、点外面、返回键）。
pub fn close() {
    with_state(|s| {
        s.generation += 1;
        hide(s);
    });
}

/// 在新建收藏夹页建好了一个（#425）：面板开着就插在第二行并勾上（基线
/// `list.insert(1, data)` + 勾选）。
pub fn folder_created(f: &FavFolder) {
    with_state(|s| {
        if !s.shown || s.faved.is_none() {
            return;
        }
        let row = s.folders.len().min(1);
        s.selected.push(f.id);
        s.folders.insert(row, f.clone());
        publish_rows(s);
    });
}

// ---------------------------------------------------------------- 快速收藏

/// 快速收藏（基线 `actionFavVideo(isQuick: true)`）：先查一次本视频在哪些
/// 夹子里；已收藏就全部移出，否则收进快速收藏夹。
fn quick_fav() {
    let Some((generation, rt, session, mid, host, aid, kind)) = with_state(|s| {
        s.generation += 1;
        Some((
            s.generation,
            s.rt.clone(),
            s.session.clone(),
            main_mid(s)?,
            s.host,
            s.cur().aid,
            s.cur().kind,
        ))
    })
    .flatten() else {
        return;
    };
    toast("请求中");
    rt.spawn(async move {
        let result = fetch_folders(&session, mid, aid, kind).await;
        let _ = slint::invoke_from_event_loop(move || {
            quick_loaded(generation, host, aid, kind, result);
        });
    });
}

fn quick_loaded(
    generation: u64,
    host: Host,
    aid: i64,
    kind: i64,
    result: Result<Vec<FavFolder>, DomainError>,
) {
    let folders = match result {
        Ok(f) => f,
        Err(e) => {
            toast(e.detail());
            return;
        }
    };
    // 外层 None：结果已过时；内层 None：没有可用的收藏夹。
    let Some(job) = with_state(|s| {
        if s.generation != generation || s.host != host || s.cur().aid != aid {
            return None;
        }
        // 基线这里按 `hasFav` 判（面板外的状态），不是按刚查到的结果。
        let has_fav = s.cur().has_fav;
        if has_fav {
            return Some(Some((s.rt.clone(), s.session.clone(), true, None)));
        }
        let id = s.cur().quick_id.or_else(|| {
            let ids: Vec<i64> = folders.iter().map(|f| f.id).collect();
            let pick = mine::quick_fav_folder(&ids, s.store.settings().opt_int(KEY_QUICK_ID));
            if pick.forget_remembered {
                s.store.remove_setting(KEY_QUICK_ID);
            }
            s.cur_mut().quick_id = pick.folder;
            pick.folder
        });
        Some(id.map(|id| (s.rt.clone(), s.session.clone(), false, Some(id))))
    })
    .flatten() else {
        return;
    };
    // 基线这里是 `list.first` 抛异常；没有收藏夹时提示（同基线）。
    let Some((rt, session, has_fav, folder)) = job else {
        toast("没有可用的收藏夹");
        return;
    };
    let (path, prepared) = match folder {
        None => (api::UNFAV_ALL, bili_api::fav::unfav_all_request(aid, kind)),
        Some(id) => (
            api::FAV_VIDEO,
            bili_api::fav::fav_video_request(&format!("{aid}:{kind}"), &id.to_string(), ""),
        ),
    };
    rt.spawn(async move {
        let result = send(&session, path, &prepared).await;
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok(()) => {
                with_state(|s| {
                    let slot = &mut s.slots[host as usize];
                    if slot.aid == aid {
                        slot.delta += if has_fav { -1 } else { 1 };
                        slot.has_fav = !has_fav;
                        publish_button(s, host);
                    }
                });
                toast(if has_fav {
                    "取消收藏成功"
                } else {
                    "收藏成功"
                });
            }
            Err(e) => toast(e.detail()),
        });
    });
}

// -------------------------------------------------------------------- 调试

/// `KK_NAV` 里 `favpanel…` 那几个动作；`rest` 是去掉 `favpanel` 之后的部分。
pub fn debug_run(rest: &str) {
    if rest.is_empty() {
        fav_pressed(false);
    } else if rest == "-long" {
        fav_pressed(true);
    } else if let Some(n) = rest.strip_prefix("-toggle=").and_then(|n| n.parse().ok()) {
        toggle(n);
    } else if rest == "-done" {
        submit();
    } else if rest == "-cancel" {
        close();
    } else if let Some(v) = rest.strip_prefix("-quick=") {
        with_state(|s| s.store.set_setting(KEY_QUICK_ENABLED, v == "1"));
    }
}
