//! 粉丝勋章（#1006）：管理页、删除须知、展示设置与直播间里的勋章选择框。
//!
//! 对应上游 PiliPlus `6a1090102` 的 `FansMedalPage` / `FansMedalController`、
//! `MedalSettingMixin` 与 `LiveMedalMixin.showMedalDialog`（修正 `9999f21d4`、
//! `de3558cf7`）。接口在 `bili_api::fans_medal`，到底判定、谁在佩戴、开关约束在
//! `bili_domain::fans_medal`；这里只管什么时候取、把结果摆到界面上。
//!
//! - **列表**：主账号，一页 20 条，按 `total_number` / `has_more` / 空页判到底。
//!   管理页与直播间选择框是**同一份列表**（上游两处共用一个控制器），槽位各算各的
//!   （#938，两处的可见区不同）。
//! - **佩戴 / 取下**：成功后由 `mark_worn` / `mark_taken_off` 改佩戴状态，并告诉直播间
//!   重取自己在该主播下的勋章（[`crate::live_room::medal_changed`]）；失败提示原文。
//!   同一时刻只发一条写请求，那一行的按钮置灰。
//! - **删除**：先弹「删除粉丝勋章须知」，勾选「已知晓」才能确认，成功后去掉这一行。
//!   与上游的差别：上游正式版把删除接口注释掉了（只在调试版从列表里拿掉），这里按
//!   issue 范围真的调 `del_medal`；上游确认后还有一个可撤销的「即将删除」提示条，
//!   这里没有——须知框已经要求勾选确认，再加一层撤销要另做一套计时提示条。
//! - **展示设置**：第一次打开时取 `ConfigPlugs`，失败关框并提示；拨开关走
//!   `FansMedalConfig::toggle`（空间不公开时拨勋章墙那个只提示，不发请求）。
//! - **入口**：自己空间页右上菜单「粉丝勋章」（`space_action`）、直播间选择框底部的
//!   「勋章管理」。
//!
//! 调试（`KK_NAV`）：`fansmedal` 打开管理页，`fansmedal-wear=n` / `fansmedal-takeoff=n` /
//! `fansmedal-del=n` 点第 n 行的按钮，`fansmedal-del-check` 勾「已知晓」，
//! `fansmedal-del-ok` 确认删除，`fansmedal-setting` 打开展示设置，
//! `fansmedal-setting=k` 拨第 k 个开关，`fansmedal-picker` 打开直播间选择框，
//! `fansmedal-pick=n` 点选择框第 n 行，`fansmedal-close` 关最上面的框。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::{RequestContext, TransportConfig};
use bili_api::request::PreparedWrite;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::display_format;
use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::fans_medal::{
    self, FansMedalConfig, FansMedalConfigKey, FansMedalItem, FansMedalPage, PANEL_PAGE_SIZE,
};
use slint::{ComponentHandle, Weak};
use tokio::runtime::Handle;

use crate::session::{Session, api};
use crate::slots::SlotList;
use crate::{AppWindow, FansMedal, FansMedalRow, FeedPhase, FooterPhase};

/// 管理页的页号（`app.slint` 的 `page`）。
pub const PAGE: i32 = 132;

const NOT_LOGIN: &str = "账号未登录";

/// 一条写请求在改哪一枚勋章、改成什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Write {
    Wear(i64),
    TakeOff(i64),
    Del(i64),
}

impl Write {
    fn medal_id(self) -> i64 {
        match self {
            Self::Wear(id) | Self::TakeOff(id) | Self::Del(id) => id,
        }
    }
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    items: Vec<FansMedalItem>,
    /// 管理页的行（#938）。
    rows: Rc<SlotList<FansMedalRow>>,
    /// 选择框的行：同一份数据，槽位另算。
    pick_rows: Rc<SlotList<FansMedalRow>>,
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
    /// 在飞的写请求（同一时刻只发一条）。
    writing: Option<Write>,
    /// 删除须知框在问的那一枚的勋章 id。
    pending_del: Option<i64>,
    config: Option<FansMedalConfig>,
    setting_generation: u64,
    setting_busy: bool,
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

fn list_slots(app: &AppWindow, pick: bool) -> Rc<SlotList<FansMedalRow>> {
    let weak = app.as_weak();
    crate::space::grid_slots(move |extent| {
        if let Some(app) = weak.upgrade() {
            let ui = app.global::<FansMedal>();
            if pick {
                ui.set_pick_extent(extent);
            } else {
                ui.set_slot_extent(extent);
            }
        }
    })
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, session: Arc<Session>) {
    let rows = list_slots(app, false);
    let pick_rows = list_slots(app, true);
    let ui = app.global::<FansMedal>();
    ui.set_items(rows.source());
    ui.set_slots(rows.rows(0));
    ui.set_spots(rows.spots(0));
    ui.set_pick_slots(pick_rows.rows(0));
    ui.set_pick_spots(pick_rows.spots(0));
    // 不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    ui.on_arrange({
        let rows = rows.clone();
        move |view, fresh| rows.arrange(&view, fresh)
    });
    ui.on_pick_arrange({
        let rows = pick_rows.clone();
        move |view, fresh| rows.arrange(&view, fresh)
    });
    ui.on_refresh(|| {
        scroll_top();
        load(true);
    });
    ui.on_load_more(|| load(false));
    ui.on_retry(retry);
    ui.on_anchor(open_anchor);
    ui.on_wear(|i| write_at(i, false));
    ui.on_take_off(|i| write_at(i, true));
    ui.on_pick(pick);
    ui.on_remove(ask_del);
    ui.on_del_accept(del_accept);
    ui.on_del_cancel(close_del);
    ui.on_open_setting(open_setting);
    ui.on_setting_toggle(setting_toggle);
    ui.on_setting_close(close_setting);
    ui.on_picker_close(close_picker);
    ui.on_picker_setting(|| {
        close_picker();
        open_setting();
    });
    ui.on_picker_manage(|| {
        close_picker();
        open();
    });
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        session,
        items: Vec::new(),
        rows,
        pick_rows,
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
        writing: None,
        pending_del: None,
        config: None,
        setting_generation: 0,
        setting_busy: false,
    }));
}

/// 主账号的 Web 上下文（直播域）。未登录为 `None`。
fn context(session: &Session, endpoint: &str) -> Option<RequestContext> {
    let mut ctx = session
        .account_for(endpoint)
        .as_ref()
        .and_then(bili_api::account_request::web_context)?;
    bili_api::defaults::LIVE_BASE_URL.clone_into(&mut ctx.base_url);
    Some(ctx)
}

fn not_login() -> DomainError {
    DomainError::new(ErrorKind::Auth, NOT_LOGIN)
}

// ------------------------------------------------------------------ 列表

/// 清空并从第一页取（打开管理页、打开选择框）。未登录显示「账号未登录」。
fn reset(s: &mut State) -> bool {
    s.generation += 1;
    s.items.clear();
    s.rows.set_vec(Vec::new());
    s.pick_rows.set_vec(Vec::new());
    s.page = 1;
    s.total = None;
    s.end = false;
    s.loading = false;
    s.writing = None;
    s.footer = FooterPhase::Idle;
    let logged_in = s.session.main_account().is_some();
    if logged_in {
        s.phase = FeedPhase::Loading;
        s.error.clear();
    } else {
        s.phase = FeedPhase::Error;
        NOT_LOGIN.clone_into(&mut s.error);
    }
    publish(s);
    logged_in
}

/// 打开管理页（空间页右上菜单、选择框的「勋章管理」）。每次都是新页面。
pub fn open() {
    let logged_in = with_state(reset).unwrap_or(false);
    crate::nav::open_page(PAGE);
    scroll_top();
    if logged_in {
        load(true);
    }
}

fn scroll_top() {
    with_state(|s| {
        s.scroll_token = s.scroll_token.wrapping_add(1);
        if let Some(app) = s.window.upgrade() {
            app.global::<FansMedal>().set_scroll_token(s.scroll_token);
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
        } else {
            s.footer = FooterPhase::Loading;
        }
        s.loading = true;
        publish(s);
        Some((s.page, s.generation, s.rt.clone(), s.session.clone()))
    })
    .flatten();
    let Some((page, generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let result = async {
            let ctx = context(&session, api::FANS_MEDAL_PANEL).ok_or_else(not_login)?;
            let transport = ReqwestTransport::new(TransportConfig::default());
            bili_api::fans_medal::fetch_panel(&transport, &ctx, page, PANEL_PAGE_SIZE).await
        }
        .await;
        if let Err(e) = &result {
            crate::login::note_error_code(e.code());
        }
        let _ = slint::invoke_from_event_loop(move || loaded(generation, fresh, result));
    });
}

/// 「1520/2万」：分子原样，分母按计数缩写（上游 `NumUtils.numFormat`）。
fn ratio(a: i64, b: i64) -> String {
    format!("{a}/{}", display_format::count(b))
}

fn row(item: &FansMedalItem, busy: bool) -> FansMedalRow {
    let (name, level, bg, fg) = crate::live_room::medal_parts(Some(&item.medal));
    FansMedalRow {
        medal_name: name.into(),
        medal_level: level.into(),
        medal_bg: bg,
        medal_fg: fg,
        anchor: item.anchor_name.as_str().into(),
        intimacy: ratio(item.intimacy, item.next_intimacy).into(),
        today: ratio(item.today_feed, item.day_limit).into(),
        wearing: item.wearing,
        busy,
    }
}

/// 两份槽位里的第 `i` 行按数据重摆。
fn refresh_row(s: &State, i: usize) {
    let Some(item) = s.items.get(i) else { return };
    let busy = s
        .writing
        .is_some_and(|w| fans_medal::medal_id(&item.medal) == Some(w.medal_id()));
    let r = row(item, busy);
    s.rows.set_row_data(i, r.clone());
    s.pick_rows.set_row_data(i, r);
}

fn refresh_all_rows(s: &State) {
    for i in 0..s.items.len() {
        refresh_row(s, i);
    }
}

fn loaded(generation: u64, fresh: bool, result: Result<FansMedalPage, DomainError>) {
    with_state(|s| {
        if s.generation != generation {
            return;
        }
        s.loading = false;
        match result {
            Ok(page) => {
                if fresh {
                    s.items.clear();
                    s.rows.set_vec(Vec::new());
                    s.pick_rows.set_vec(Vec::new());
                }
                let new_rows: Vec<FansMedalRow> = page.list.iter().map(|i| row(i, false)).collect();
                s.rows.extend(new_rows.clone());
                s.pick_rows.extend(new_rows);
                let loaded = s.items.len() + page.list.len();
                s.end = fans_medal::panel_reached_end(&page, loaded);
                s.items.extend(page.list);
                if page.total.is_some() {
                    s.total = page.total;
                }
                s.page += 1;
                s.phase = FeedPhase::Ready;
                s.error.clear();
                s.footer = if s.end {
                    FooterPhase::End
                } else {
                    FooterPhase::Idle
                };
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
    let ui = app.global::<FansMedal>();
    let title = match s.total {
        Some(n) => format!("粉丝勋章({n})"),
        None => "粉丝勋章".to_owned(),
    };
    ui.set_title(title.into());
    ui.set_phase(s.phase);
    ui.set_refreshing(s.loading && s.footer != FooterPhase::Loading);
    ui.set_error(s.error.as_str().into());
    ui.set_footer(s.footer);
    ui.set_footer_error(s.footer_error.as_str().into());
}

/// 点主播昵称进空间（上游 `/member?mid=ruid`）。
fn open_anchor(i: i32) {
    let ruid = usize::try_from(i)
        .ok()
        .and_then(|i| with_state(|s| s.items.get(i)?.medal.ruid).flatten());
    if let Some(mid) = ruid.filter(|m| *m > 0) {
        crate::nav::open_space(mid);
    }
}

// ------------------------------------------------------------------ 写

fn item_id(i: i32) -> Option<(i64, bool)> {
    let i = usize::try_from(i).ok()?;
    with_state(|s| {
        let item = s.items.get(i)?;
        Some((fans_medal::medal_id(&item.medal)?, item.wearing))
    })
    .flatten()
}

/// 管理页第 `i` 行的「佩戴」（`take_off` 为假）或「取消佩戴」。
fn write_at(i: i32, take_off: bool) {
    match item_id(i) {
        Some((id, _)) => send_write(if take_off {
            Write::TakeOff(id)
        } else {
            Write::Wear(id)
        }),
        None => toast("勋章信息不完整"),
    }
}

/// 选择框点第 `i` 行：佩戴中的取下，否则佩戴（上游 `showMedalList` 的 `onTap`）。
fn pick(i: i32) {
    match item_id(i) {
        Some((id, true)) => send_write(Write::TakeOff(id)),
        Some((id, false)) => send_write(Write::Wear(id)),
        None => toast("勋章信息不完整"),
    }
}

fn request_of(op: Write) -> (&'static str, PreparedWrite) {
    match op {
        Write::Wear(id) => (api::FANS_MEDAL_WEAR, bili_api::fans_medal::wear_request(id)),
        Write::TakeOff(_) => (
            api::FANS_MEDAL_TAKE_OFF,
            bili_api::fans_medal::take_off_request(),
        ),
        Write::Del(id) => (api::FANS_MEDAL_DEL, bili_api::fans_medal::del_request(id)),
    }
}

fn send_write(op: Write) {
    let job = with_state(|s| {
        if s.writing.is_some() {
            return None;
        }
        s.writing = Some(op);
        if let Some(i) = index_of(s, op.medal_id()) {
            refresh_row(s, i);
        }
        Some((s.rt.clone(), s.session.clone(), s.generation))
    })
    .flatten();
    let Some((rt, session, generation)) = job else {
        return;
    };
    let (endpoint, prepared) = request_of(op);
    rt.spawn(async move {
        let result = async {
            let ctx = context(&session, endpoint).ok_or_else(not_login)?;
            let transport = ReqwestTransport::new(TransportConfig::default());
            bili_api::fans_medal::send(&transport, &ctx, &prepared).await
        }
        .await;
        let _ = slint::invoke_from_event_loop(move || written(generation, op, result));
    });
}

fn index_of(s: &State, medal_id: i64) -> Option<usize> {
    s.items
        .iter()
        .position(|i| fans_medal::medal_id(&i.medal) == Some(medal_id))
}

fn written(generation: u64, op: Write, result: Result<(), DomainError>) {
    let ok = result.is_ok();
    with_state(|s| {
        if s.writing == Some(op) {
            s.writing = None;
        }
        // 列表换过一代（重新打开 / 刷新）：新列表是写之后取的，不用再改。
        if s.generation != generation {
            return;
        }
        let Some(i) = index_of(s, op.medal_id()) else {
            return;
        };
        if ok {
            match op {
                Write::Wear(_) => fans_medal::mark_worn(&mut s.items, i),
                Write::TakeOff(_) => fans_medal::mark_taken_off(&mut s.items, i),
                Write::Del(_) => {
                    s.items.remove(i);
                    s.rows.remove(i);
                    s.pick_rows.remove(i);
                    s.total = s.total.map(|t| (t - 1).max(0));
                    publish(s);
                }
            }
        }
        refresh_all_rows(s);
    });
    match (op, result) {
        (_, Err(e)) => toast(e.detail()),
        (Write::Del(_), Ok(())) => toast("删除成功"),
        // 「该直播间不支持展示其他粉丝牌」只在直播间的选择框里佩戴时提示（上游
        // `showMedalList`）；管理页里佩戴只让直播间重取。
        (Write::Wear(id), Ok(())) => {
            crate::live_room::medal_changed(Some(id).filter(|_| picker_open()));
        }
        (Write::TakeOff(_), Ok(())) => crate::live_room::medal_changed(None),
    }
}

// ------------------------------------------------------------------ 删除

/// 第 `i` 行的「删除」：弹须知框（上游 `_onDel`）。
fn ask_del(i: i32) {
    let Some(idx) = usize::try_from(i).ok() else {
        return;
    };
    let job = with_state(|s| {
        let item = s.items.get(idx)?;
        let id = fans_medal::medal_id(&item.medal)?;
        s.pending_del = Some(id);
        Some(row(item, false))
    })
    .flatten();
    let Some(r) = job else {
        toast("勋章信息不完整");
        return;
    };
    if let Some(app) = window() {
        let ui = app.global::<FansMedal>();
        ui.set_del_row(r);
        ui.set_del_checked(false);
        ui.set_del_shown(true);
    }
}

fn close_del() {
    with_state(|s| s.pending_del = None);
    if let Some(app) = window() {
        app.global::<FansMedal>().set_del_shown(false);
    }
}

fn del_accept() {
    let checked = window().is_some_and(|app| app.global::<FansMedal>().get_del_checked());
    if !checked {
        return;
    }
    let id = with_state(|s| s.pending_del.take()).flatten();
    close_del();
    if let Some(id) = id {
        send_write(Write::Del(id));
    }
}

// ------------------------------------------------------------------ 展示设置

fn publish_config(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<FansMedal>();
    ui.set_setting_loading(s.config.is_none());
    ui.set_setting_busy(s.setting_busy);
    if let Some(c) = s.config {
        ui.set_space_public(c.space_public());
        ui.set_wall_public(c.wall_public());
    }
}

/// 打开展示设置（管理页右上角、选择框底部）。第一次打开时取当前设置。
fn open_setting() {
    let job = with_state(|s| {
        if s.session.main_account().is_none() {
            return Err(());
        }
        if let Some(app) = s.window.upgrade() {
            app.global::<FansMedal>().set_setting_shown(true);
        }
        publish_config(s);
        if s.config.is_some() {
            return Ok(None);
        }
        s.setting_generation += 1;
        Ok(Some((
            s.setting_generation,
            s.rt.clone(),
            s.session.clone(),
        )))
    });
    let job = match job {
        Some(Ok(job)) => job,
        Some(Err(())) => {
            toast(NOT_LOGIN);
            return;
        }
        None => return,
    };
    let Some((generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let result = async {
            let ctx = context(&session, api::LIVE_CONFIG_PLUGS).ok_or_else(not_login)?;
            let transport = ReqwestTransport::new(TransportConfig::default());
            bili_api::fans_medal::fetch_config_plugs(&transport, &ctx).await
        }
        .await;
        let _ = slint::invoke_from_event_loop(move || {
            let failed = with_state(|s| {
                if s.setting_generation != generation {
                    return None;
                }
                match result {
                    Ok(c) => {
                        s.config = Some(c);
                        publish_config(s);
                        None
                    }
                    Err(e) => Some(e.detail().to_owned()),
                }
            })
            .flatten();
            // 上游取不到就不弹框，只提示。
            if let Some(message) = failed {
                close_setting();
                toast(&message);
            }
        });
    });
}

fn close_setting() {
    with_state(|s| s.setting_generation += 1);
    if let Some(app) = window() {
        app.global::<FansMedal>().set_setting_shown(false);
    }
}

/// 拨第 `k` 个开关：0 个人空间、1 勋章墙。
fn setting_toggle(k: i32) {
    let key = match k {
        0 => FansMedalConfigKey::CloseSpaceMedal,
        1 => FansMedalConfigKey::OnlyShowWearing,
        _ => return,
    };
    let job = with_state(|s| {
        let config = s.config?;
        if s.setting_busy {
            return None;
        }
        let public = match key {
            FansMedalConfigKey::CloseSpaceMedal => config.space_public(),
            FansMedalConfigKey::OnlyShowWearing => config.wall_public(),
        };
        Some(match config.toggle(key, !public) {
            Ok((name, status)) => {
                s.setting_busy = true;
                publish_config(s);
                Ok((name, status, s.rt.clone(), s.session.clone()))
            }
            Err(hint) => Err(hint),
        })
    })
    .flatten();
    let (name, status, rt, session) = match job {
        Some(Ok(job)) => job,
        Some(Err(hint)) => {
            toast(hint);
            return;
        }
        None => return,
    };
    rt.spawn(async move {
        let result = async {
            let ctx = context(&session, api::LIVE_EDIT_PLUGS).ok_or_else(not_login)?;
            let transport = ReqwestTransport::new(TransportConfig::default());
            let prepared = bili_api::fans_medal::edit_plugs_request(name, status);
            bili_api::fans_medal::send(&transport, &ctx, &prepared).await
        }
        .await;
        let _ = slint::invoke_from_event_loop(move || {
            let failed = with_state(|s| {
                s.setting_busy = false;
                let failed = match result {
                    Ok(()) => {
                        if let Some(c) = s.config.as_mut() {
                            c.apply(key, status);
                        }
                        None
                    }
                    Err(e) => Some(e.detail().to_owned()),
                };
                publish_config(s);
                failed
            })
            .flatten();
            if let Some(message) = failed {
                toast(&message);
            }
        });
    });
}

// ------------------------------------------------------------------ 选择框

/// 直播间发弹幕面板上的勋章按钮：弹「我的粉丝勋章」，每次从第一页重取（上游
/// `showMedalDialog` 先 `onRefresh`）。
pub fn open_picker() {
    let logged_in = with_state(reset).unwrap_or(false);
    if !logged_in {
        toast(NOT_LOGIN);
        return;
    }
    if let Some(app) = window() {
        app.global::<FansMedal>().set_picker_shown(true);
    }
    load(true);
}

fn picker_open() -> bool {
    window().is_some_and(|app| app.global::<FansMedal>().get_picker_shown())
}

fn close_picker() {
    if let Some(app) = window() {
        app.global::<FansMedal>().set_picker_shown(false);
    }
}

/// 叠在最上面的框开着时，返回先关它：展示设置、删除须知、选择框。
pub fn close_top() -> bool {
    let Some(app) = window() else { return false };
    let ui = app.global::<FansMedal>();
    if ui.get_setting_shown() {
        close_setting();
        true
    } else if ui.get_del_shown() {
        close_del();
        true
    } else if ui.get_picker_shown() {
        close_picker();
        true
    } else {
        false
    }
}

// ------------------------------------------------------------------ 调试

/// `KK_NAV` 里 `fansmedal…` 那几个动作，`rest` 是去掉 `fansmedal` 之后的部分。
pub fn debug_run(rest: &str) {
    let num = |p: &str| rest.strip_prefix(p).and_then(|n| n.parse::<i32>().ok());
    if rest.is_empty() {
        open();
    } else if let Some(n) = num("-wear=") {
        write_at(n, false);
    } else if let Some(n) = num("-takeoff=") {
        write_at(n, true);
    } else if let Some(n) = num("-del=") {
        ask_del(n);
    } else if rest == "-del-check" {
        if let Some(app) = window() {
            app.global::<FansMedal>().set_del_checked(true);
        }
    } else if rest == "-del-ok" {
        del_accept();
    } else if rest == "-setting" {
        open_setting();
    } else if let Some(k) = num("-setting=") {
        setting_toggle(k);
    } else if rest == "-picker" {
        open_picker();
    } else if let Some(n) = num("-pick=") {
        pick(n);
    } else if rest == "-close" {
        close_top();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bili_domain::live::LiveMedal;

    #[test]
    fn row_formats_like_upstream() {
        let item = FansMedalItem {
            medal: LiveMedal {
                name: Some("示例牌".into()),
                level: Some(21),
                id: Some(1),
                ruid: Some(2),
                color_start: Some("#1A544B99".into()),
                color_text: Some("#FFFFFF".into()),
            },
            anchor_name: "主播".into(),
            intimacy: 1520,
            next_intimacy: 20000,
            today_feed: 300,
            day_limit: 1500,
            wearing: true,
        };
        let r = row(&item, false);
        assert_eq!(r.medal_name.as_str(), "示例牌");
        assert_eq!(r.medal_level.as_str(), "21");
        assert_eq!(r.intimacy.as_str(), "1520/2万");
        assert_eq!(r.today.as_str(), "300/1500");
        assert!(r.wearing);
        assert!(!r.busy);
        assert_eq!(r.anchor.as_str(), "主播");
    }
}
