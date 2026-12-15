//! 消息页：会话列表、四个消息入口与顶栏消息红点（#553，EPIC #354 模块 8）。
//!
//! 对应基线 `WhisperPage` / `WhisperController`、`WhisperSecPage` /
//! `WhisperSecController`、`CommonWhisperController`、`WhisperSessionItem`、
//! `ImThreeDotKindExt`，以及首页顶栏的 `msgBadge` 与
//! `MainController.queryUnreadMsg`。接口在 Rust（`bili_api::grpc_im`、
//! `bili_api::msg`），规则在 `bili_domain::im_list`（菜单项、点开去哪、写成功后
//! 怎么改列表、红点查哪几项）与 `bili_domain::msg_nav::msg_badge`（红点文字）；
//! 这里只管什么时候取、把结果摆到界面上。
//!
//! - **两个列表**：0 是主列表（页号 [`PAGE`]），1 是二级会话列表（页号
//!   [`SEC_PAGE`]，同一个组件按 page type 复用）。翻页游标原样带回；
//!   `has_more` 为假即到底。首屏失败或为空按 #376 自动重试。
//! - **顶部四个入口**：未读数在打开与刷新时取（基线 `queryMsgFeedUnread`）。
//!   回复我的 / @我 进 `msg_feed`（#554），收到的赞 / 系统通知进 `msg_like`
//!   （#555），回来刷新。
//! - **长按 / 右键菜单**：置顶 / 移除置顶、标为已读、开启 / 关闭免打扰、删除
//!   （先确认）。「⋮」菜单与顶栏的 outside 按钮：一键已读、清空列表（都先确认），
//!   UP 主小助手进私信详情（#556），消息设置进 [`msg_setting`]（#559），通讯录进
//!   [`crate::follow::open_contact`]（#560，非选人模式）。
//! - **点会话**：私聊进私信详情（[`detail`]，#556）；折叠类进二级列表；
//!   系统消息进系统通知（#555）。从二级列表与系统通知回来刷新主列表
//!   （基线 `onReturn`）。点头像进个人空间。
//! - **顶栏红点**：登录后启动时查一次；回到首页时五分钟内只查一次；从消息页
//!   回到首页时立即查（基线 `msgBadge` 的 `onPressed`）。红点模式与勾选项取
//!   外观设置（#622），「消息页禁用收到的赞」先按基线默认（不关，随 #624）。
//!
//! 调试：`KK_NAV=…:whisper` 打开，`whisper-entry=n` 点第 n 个入口，
//! `whisper-open=n` 点当前列表第 n 条，`whisper-face=n` 点头像，
//! `whisper-menu=n` 长按第 n 条，`whisper-pick=k` 点菜单第 k 项，
//! `whisper-dots` 弹「⋮」菜单，`whisper-dot=k` / `whisper-outside=k` 点菜单 /
//! 顶栏按钮第 k 项，`whisper-ok` 点确认框的「确认」，`whisper-sec=<page type>`
//! 直接打开二级列表，`whisper-badge` 立即查一次红点。

pub mod detail;
pub mod keyword_block;
pub mod msg_setting;
pub mod pm_share;
pub mod setting;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bili_api::http::{RequestContext, TransportConfig};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::{display_format, image_url};
use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::im::{
    ImSession, ImSessionPage, SessionOffset, ThreeDotItem, ThreeDotKind, UnreadStyle, page_type,
};
use bili_domain::im_list::{
    self, AvatarBadge, MSG_FEED_ENTRIES, MsgBadgeMode, MsgUnreadTypes, SessionAction, SessionOpen,
};
use bili_domain::msg::MsgFeedUnread;
use bili_domain::msg_nav;
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::Covers;
use crate::retry::LoadError;
use crate::session::Session;
use crate::slots::SlotList;
use crate::{AppWindow, DotItem, FeedPhase, FooterPhase, SessionCard, SessionMenuItem, Whisper};

/// 消息页的页号（`app.slint` 的 `page`）。
pub const PAGE: i32 = 52;
/// 二级会话列表的页号。
pub const SEC_PAGE: i32 = 53;

/// 顶栏红点的查询间隔（基线 `MainController._period`）。
const BADGE_PERIOD: Duration = Duration::from_secs(5 * 60);

/// 红点模式（设置「消息未读标记」，#622）。
fn badge_mode() -> MsgBadgeMode {
    crate::store::current_settings().msg_badge_mode()
}

/// 消息页禁用「收到的赞」（基线 `Pref.disableLikeMsg` 默认关；其它设置，#624）。
fn disable_like() -> bool {
    crate::store::current_settings().bool("disableLikeMsg")
}

/// 「新增粉丝」网页（基线在应用内 webview 打开，这里交给浏览器）。
const NEW_FANS_URL: &str = "https://www.bilibili.com/h5/follow/newFans?navhide=1";

/// 红点算哪几项（设置「消息未读类型」，#622）。
fn badge_types() -> MsgUnreadTypes {
    crate::store::current_settings().msg_unread_types()
}

/// 设置「消息未读标记」「消息未读类型」改了（#622）：立刻按新设置重查；隐藏时
/// 清掉（基线 `_setMsgBadge` / `_showMsgUnReadDialog`）。
pub fn badge_settings_changed() {
    check_badge(true);
}

// ------------------------------------------------------------------ 状态

struct List {
    page_type: i32,
    items: Vec<ImSession>,
    cards: Rc<SlotList<SessionCard>>,
    offsets: Vec<SessionOffset>,
    end: bool,
    phase: FeedPhase,
    error: String,
    footer: FooterPhase,
    footer_error: String,
    loading: bool,
    generation: u64,
    scroll_token: i32,
    dots: Vec<ThreeDotItem>,
    outside: Vec<ThreeDotItem>,
    /// 从这一页点进别的页，回来时要刷新（基线 `onReturn`）。
    refresh_on_return: bool,
}

impl List {
    fn new(page_type: i32, cards: Rc<SlotList<SessionCard>>) -> Self {
        Self {
            page_type,
            items: Vec::new(),
            cards,
            offsets: Vec::new(),
            end: false,
            phase: FeedPhase::Loading,
            error: String::new(),
            footer: FooterPhase::Idle,
            footer_error: String::new(),
            loading: false,
            generation: 0,
            scroll_token: 0,
            dots: Vec::new(),
            outside: Vec::new(),
            refresh_on_return: false,
        }
    }

    fn reset(&mut self, page_type: i32) {
        let generation = self.generation + 1;
        let scroll_token = self.scroll_token.wrapping_add(1);
        let cards = self.cards.clone();
        *self = Self::new(page_type, cards);
        self.generation = generation;
        self.scroll_token = scroll_token;
        self.cards.clear();
    }
}

/// 确认框在问什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Confirm {
    /// 删除一个会话（列表, 对方 mid）。
    Delete(usize, i64),
    /// 一键已读（列表）。
    ReadAll(usize),
    /// 清空列表（列表）。
    ClearList(usize),
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    covers: Arc<Covers>,
    lists: [List; 2],
    /// 长按菜单：（列表, 对方 mid 或下标, 菜单项）。
    menu: Option<(usize, usize, Vec<SessionAction>)>,
    confirm: Option<Confirm>,
    /// 顶栏红点：上次成功的文字（`None` 不显示）。
    badge: Option<String>,
    last_badge: Option<Instant>,
    badge_generation: u64,
    /// 打开过消息页，回到首页时立即查红点。
    badge_after_return: bool,
    feed_generation: u64,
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

/// 接到窗口上。必须在 UI 线程调；登录态由 `login` 先摆好。
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let ui = app.global::<Whisper>();
    ui.on_open(open);
    ui.on_entry(entry);
    ui.on_login(|| {
        if let Some(app) = window() {
            app.invoke_open_page(crate::login::LOGIN_PAGE);
        }
    });
    ui.on_new_fans(new_fans);
    ui.on_refresh(|l| refresh(list_index(l)));
    ui.on_load_more(|l| load(list_index(l), false));
    ui.on_retry(|l| retry(list_index(l)));
    ui.on_clicked(|l, i| clicked(list_index(l), i));
    ui.on_face_clicked(|l, i| face_clicked(list_index(l), i));
    ui.on_long_pressed(|l, i| long_pressed(list_index(l), i));
    ui.on_dot(|l, outside, i| dot(list_index(l), outside, i));
    ui.on_menu_pick(menu_pick);
    ui.on_menu_close(close_menu);
    ui.on_confirm_accept(confirm_accept);
    ui.on_confirm_cancel(confirm_cancel);
    let cards = [
        slot_list(app, |ui, extent| ui.set_slot_extent(extent)),
        slot_list(app, |ui, extent| ui.set_sec_slot_extent(extent)),
    ];
    ui.set_items(cards[0].source());
    ui.set_slots(cards[0].rows(0));
    ui.set_spots(cards[0].spots(0));
    ui.set_sec_items(cards[1].source());
    ui.set_sec_slots(cards[1].rows(0));
    ui.set_sec_spots(cards[1].spots(0));
    // 不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    ui.on_arrange({
        let cards = cards.clone();
        move |l, view, fresh| cards[list_index(l)].arrange(&view, fresh)
    });

    detail::install(app, rt.clone(), covers.clone(), session.clone());
    setting::install(app, rt.clone(), covers.clone(), session.clone());
    msg_setting::install(app, rt.clone(), session.clone());
    keyword_block::install(app, rt.clone(), session.clone());
    pm_share::install(app, rt.clone(), covers.clone(), session.clone());
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        session,
        covers,
        lists: cards.map(|cards| List::new(page_type::HOME, cards)),
        menu: None,
        confirm: None,
        badge: None,
        last_badge: None,
        badge_generation: 0,
        badge_after_return: false,
        feed_generation: 0,
    }));
    publish_login();
    check_badge(true);
}

/// 没量过的行先按多高占位；界面随即报来真实行高（`Inbox.row`，随字号档变）。
const ROW_HEIGHT: f32 = 72.;

/// 可见区上下各多摆多远，逻辑像素：约三行。
const ROW_OVERSCAN: f32 = 216.;

/// 一列会话的数据与槽位（#938）。每行一样高，只有一种条目。
fn slot_list(
    app: &AppWindow,
    publish: fn(&Whisper, crate::SlotExtent),
) -> Rc<SlotList<SessionCard>> {
    let weak = app.as_weak();
    Rc::new(SlotList::new(
        virtual_list::Config {
            sizing: virtual_list::Sizing::Fixed(ROW_HEIGHT),
            ..virtual_list::Config::measured(ROW_HEIGHT, ROW_OVERSCAN)
        },
        1,
        |_| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                publish(&app.global::<Whisper>(), extent);
            }
        },
    ))
}

fn list_index(l: i32) -> usize {
    usize::from(l == 1)
}

fn logged_in(s: &State) -> bool {
    s.session.main_account().is_some()
}

fn publish_login() {
    with_state(|s| {
        let on = logged_in(s);
        if let Some(app) = s.window.upgrade() {
            app.global::<Whisper>().set_logged_in(on);
        }
    });
}

/// 登录、登出、换主账号之后调（`mine::account_changed`）：清空两个列表与
/// 红点，按新账号重查红点；消息页正开着就重取。
pub fn account_changed() {
    let showing = window().map(|app| app.get_page());
    with_state(|s| {
        s.lists[0].reset(page_type::HOME);
        let sec = s.lists[1].page_type;
        s.lists[1].reset(sec);
        s.menu = None;
        s.confirm = None;
        s.badge = None;
        s.last_badge = None;
        s.badge_generation += 1;
        s.feed_generation += 1;
        publish_overlay(s);
        publish_badge(s);
        publish_feed(s, [0; 4]);
        for l in 0..2 {
            publish(s, l);
        }
    });
    publish_login();
    check_badge(true);
    if showing == Some(PAGE) {
        refresh(0);
    } else if showing == Some(SEC_PAGE) {
        refresh(1);
    }
}

// ------------------------------------------------------------------ 顶栏红点

fn publish_badge(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<Whisper>();
    // 基线：模式不是「隐藏」且有数字才显示；数字模式画数字，否则画点。
    let mode = badge_mode();
    ui.set_badge_shown(mode != MsgBadgeMode::Hidden && s.badge.is_some());
    ui.set_badge_number(mode == MsgBadgeMode::Number);
    ui.set_badge_text(s.badge.clone().unwrap_or_default().into());
}

/// 主账号的 Web 上下文（基线 `RustMsg._context` 一律用主账号）。
fn web_context(session: &Session) -> Result<RequestContext, DomainError> {
    session
        .main_account()
        .as_ref()
        .and_then(bili_api::account_request::web_context)
        .ok_or_else(|| DomainError::new(ErrorKind::Auth, "账号未登录"))
}

fn vc_context(session: &Session) -> Result<RequestContext, DomainError> {
    let mut ctx = web_context(session)?;
    bili_api::msg::VC_BASE_URL.clone_into(&mut ctx.base_url);
    Ok(ctx)
}

/// 查一次顶栏红点。`force` 为假时五分钟内只查一次（基线 `checkUnread`）。
pub fn check_badge(force: bool) {
    let job = with_state(|s| {
        let plan = if logged_in(s) {
            im_list::msg_badge_plan(badge_types(), badge_mode(), disable_like())
        } else {
            None
        };
        let Some(plan) = plan else {
            // 基线 `clearUnreadMsg`。
            s.badge = None;
            publish_badge(s);
            return None;
        };
        if !force && s.last_badge.is_some_and(|t| t.elapsed() < BADGE_PERIOD) {
            return None;
        }
        s.last_badge = Some(Instant::now());
        s.badge_generation += 1;
        Some((plan, s.badge_generation, s.rt.clone(), s.session.clone()))
    })
    .flatten();
    let Some((plan, generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let pm = async {
            if !plan.pm {
                return Some(0);
            }
            let ctx = vc_context(&session).ok()?;
            match bili_api::msg::fetch_single_unread(&transport, &ctx).await {
                Ok(u) => Some(u.badge_count()),
                Err(e) => {
                    eprintln!("[whisper] 私信未读数：{}", e.detail());
                    None
                }
            }
        };
        let feed = async {
            let Some(pick) = plan.feed else {
                return Some(0);
            };
            let ctx = web_context(&session).ok()?;
            match bili_api::msg::fetch_feed_unread(&transport, &ctx).await {
                Ok(u) => Some(u.badge_count(pick)),
                Err(e) => {
                    eprintln!("[whisper] 消息中心未读数：{}", e.detail());
                    None
                }
            }
        };
        // 基线 `Future.wait` 并发两条；这里没有 join 宏，先后各取一次，结果一样。
        let (pm, feed) = (pm.await, feed.await);
        let badge = msg_nav::msg_badge(&[pm, feed]);
        let _ = slint::invoke_from_event_loop(move || {
            with_state(|s| {
                if s.badge_generation != generation || badge.keep {
                    return;
                }
                s.badge = badge.text;
                publish_badge(s);
            });
        });
    });
}

/// 每次换页时由 `nav` 调：进「我的」页时查红点（打开过消息页就立即查，否则
/// 五分钟内只查一次）；回到某个列表时按需刷新它。
pub fn page_shown(p: i32) {
    // 消息入口是「我的」顶栏与动态页的铃铛（#700、#702，设计稿的底栏没有
    // 消息）：进这两页时查红点。
    if p == crate::mine::MINE_PAGE || p == crate::dyn_feed::DYN_PAGE {
        let force = with_state(|s| std::mem::take(&mut s.badge_after_return)).unwrap_or(false);
        check_badge(force);
        return;
    }
    let l = match p {
        PAGE => 0,
        SEC_PAGE => 1,
        _ => return,
    };
    let again = with_state(|s| std::mem::take(&mut s.lists[l].refresh_on_return)).unwrap_or(false);
    if again {
        refresh(l);
    }
}

// ------------------------------------------------------------------ 打开

/// 点顶栏的消息入口：进消息页（基线 `Get.toNamed('/whisper')`），每次都是
/// 新页面。
pub fn open() {
    let on = with_state(|s| {
        s.badge_after_return = true;
        s.lists[0].reset(page_type::HOME);
        s.menu = None;
        s.confirm = None;
        publish_overlay(s);
        publish_feed(s, [0; 4]);
        publish(s, 0);
        logged_in(s)
    })
    .unwrap_or(false);
    publish_login();
    if let Some(app) = window() {
        app.invoke_open_page(PAGE);
    }
    if on {
        query_feed_unread();
        load(0, true);
    }
}

/// 进二级会话列表（折叠类会话，基线 `WhisperSecPage`）。
fn open_secondary(page_type: i32, title: &str) {
    with_state(|s| {
        s.lists[1].reset(page_type);
        publish(s, 1);
    });
    if let Some(app) = window() {
        app.global::<Whisper>().set_sec_title(title.into());
        app.invoke_open_page(SEC_PAGE);
    }
    load(1, true);
}

fn refresh(l: usize) {
    let on = with_state(|s| {
        if !logged_in(s) {
            return false;
        }
        let page_type = s.lists[l].page_type;
        s.lists[l].reset(page_type);
        publish(s, l);
        true
    })
    .unwrap_or(false);
    if !on {
        return;
    }
    // 基线主列表的 `onRefresh` 顺带重查四个入口的未读数。
    if l == 0 {
        query_feed_unread();
    }
    load(l, true);
}

fn retry(l: usize) {
    let fresh = with_state(|s| {
        let list = &mut s.lists[l];
        if list.phase == FeedPhase::Ready && !list.items.is_empty() {
            list.footer = FooterPhase::Idle;
            false
        } else {
            true
        }
    })
    .unwrap_or(true);
    if fresh {
        refresh(l);
    } else {
        load(l, false);
    }
}

// ------------------------------------------------------------------ 四个入口

fn publish_feed(s: &State, counts: [i64; 4]) {
    if let Some(app) = s.window.upgrade() {
        let v: Vec<i32> = counts
            .iter()
            .map(|n| i32::try_from((*n).max(0)).unwrap_or(i32::MAX))
            .collect();
        app.global::<Whisper>()
            .set_feed_unread(ModelRc::new(VecModel::from(v)));
    }
}

/// 四个入口的未读数（基线 `queryMsgFeedUnread`，失败弹提示、保留原值）。
fn query_feed_unread() {
    let job = with_state(|s| {
        s.feed_generation += 1;
        (s.feed_generation, s.rt.clone(), s.session.clone())
    });
    let Some((generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let result = async {
            let ctx = web_context(&session)?;
            let transport = ReqwestTransport::new(TransportConfig::default());
            bili_api::msg::fetch_feed_unread(&transport, &ctx).await
        }
        .await;
        let _ = slint::invoke_from_event_loop(move || feed_loaded(generation, result));
    });
}

fn feed_loaded(generation: u64, result: Result<MsgFeedUnread, DomainError>) {
    let failed = with_state(|s| {
        if s.feed_generation != generation {
            return None;
        }
        match result {
            Ok(u) => {
                let disabled = disable_like();
                let counts = MSG_FEED_ENTRIES.map(|e| e.unread(&u, disabled));
                publish_feed(s, counts);
                None
            }
            Err(e) => Some(e.detail().to_owned()),
        }
    })
    .flatten();
    if let Some(msg) = failed {
        toast(&msg);
    }
}

/// 点顶部第 `i` 个入口（基线 `_buildTopItems` 的 `onTap`）。
fn entry(i: i32) {
    let Some(e) = usize::try_from(i)
        .ok()
        .and_then(|i| MSG_FEED_ENTRIES.get(i).copied())
    else {
        return;
    };
    if !e.enabled(disable_like()) {
        toast("已禁用");
        return;
    }
    // 基线 `await Get.toNamed(...)` 之后刷新消息页（入口未读数与会话列表）。
    with_state(|s| s.lists[0].refresh_on_return = true);
    match e {
        im_list::MsgFeedEntry::Reply => crate::msg_feed::open(0),
        im_list::MsgFeedEntry::At => crate::msg_feed::open(1),
        im_list::MsgFeedEntry::Like => crate::msg_like::open_like(),
        im_list::MsgFeedEntry::SysMsg => crate::msg_like::open_sys(),
    }
}

/// 右上角「新增粉丝」（基线在应用内 webview 打开，带主题参数）。
fn new_fans(dark: bool) {
    let theme = if dark {
        "native.theme=2&night=1"
    } else {
        "native.theme=1&night=0"
    };
    let url = format!("{NEW_FANS_URL}&{theme}");
    crate::link::webview(&url);
}

// ------------------------------------------------------------------ 取数

fn load(l: usize, fresh: bool) {
    let job = with_state(|s| {
        if !logged_in(s) {
            return None;
        }
        let list = &mut s.lists[l];
        if !fresh
            && (list.loading
                || list.end
                || list.phase != FeedPhase::Ready
                || list.footer != FooterPhase::Idle)
        {
            return None;
        }
        if fresh && list.loading {
            return None;
        }
        list.loading = true;
        if !fresh {
            list.footer = FooterPhase::Loading;
        }
        let job = (
            list.page_type,
            list.offsets.clone(),
            list.generation,
            s.rt.clone(),
            s.session.clone(),
        );
        publish(s, l);
        Some(job)
    })
    .flatten();
    let Some((page_type, offsets, generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let label = if l == 0 {
            "私信会话"
        } else {
            "二级会话"
        };
        let result = crate::retry::auto_retry(
            label,
            fresh,
            |p: &ImSessionPage| p.sessions.is_empty(),
            || {
                let session = session.clone();
                let offsets = offsets.clone();
                async move {
                    let anon = session.get().await;
                    let ctx = session.grpc_context(&anon);
                    let transport = ReqwestTransport::new(TransportConfig::default());
                    let page = if l == 0 {
                        bili_api::grpc_im::session_main(&transport, &ctx, &offsets).await?
                    } else {
                        bili_api::grpc_im::session_secondary(&transport, &ctx, page_type, &offsets)
                            .await?
                    };
                    Ok::<_, LoadError>(page)
                }
            },
        )
        .await;
        let _ = slint::invoke_from_event_loop(move || loaded(l, generation, fresh, result));
    });
}

fn loaded(l: usize, generation: u64, fresh: bool, result: Result<ImSessionPage, LoadError>) {
    with_state(|s| {
        let list = &mut s.lists[l];
        if list.generation != generation {
            return;
        }
        list.loading = false;
        match result {
            Ok(page) => {
                if fresh {
                    list.items.clear();
                    list.cards.clear();
                    // 基线 `customHandleResponse`：刷新时换「⋮」菜单与 outside 按钮。
                    list.dots = page.three_dot_items;
                    list.outside = page.outside_items;
                }
                let from = list.cards.row_count();
                let (now, off) = clock();
                list.cards
                    .extend(page.sessions.iter().map(|item| card(item, now, off)));
                list.items.extend(page.sessions);
                list.offsets = page.offsets;
                list.end = !page.has_more;
                list.phase = FeedPhase::Ready;
                list.error.clear();
                list.footer = if list.end {
                    FooterPhase::End
                } else {
                    FooterPhase::Idle
                };
                load_images(s, l, from);
            }
            Err(e) => {
                if fresh || list.items.is_empty() {
                    list.phase = FeedPhase::Error;
                    list.error = e.message;
                } else {
                    list.footer = FooterPhase::Error;
                    list.footer_error = e.message;
                }
            }
        }
        publish(s, l);
    });
}

fn clock() -> (i64, i64) {
    let now = chrono::Local::now();
    (now.timestamp(), i64::from(now.offset().local_minus_utc()))
}

fn thumb(url: Option<&str>) -> String {
    url.filter(|u| !u.is_empty())
        .map(|u| image_url::thumbnail(u, image_url::DEFAULT_QUALITY))
        .unwrap_or_default()
}

/// 一条会话 → 一行（基线 `WhisperSessionItem`）。
fn card(s: &ImSession, now: i64, utc_offset: i64) -> SessionCard {
    SessionCard {
        peer: s
            .target
            .talker_uid
            .map(|id| id.to_string())
            .unwrap_or_default()
            .into(),
        name: s.name.as_str().into(),
        name_vip: im_list::name_vip_colored(s),
        face_url: thumb(s.avatar_url.as_deref()).into(),
        pendant_url: s
            .pendant_url
            .as_deref()
            .filter(|url| !url.is_empty())
            .map(|url| image_url::animated_thumbnail(url, image_url::DEFAULT_QUALITY))
            .unwrap_or_default()
            .into(),
        badge: match im_list::avatar_badge(s.official_type, s.vip_status) {
            AvatarBadge::None => 0,
            AvatarBadge::Person => 1,
            AvatarBadge::Institution => 2,
            AvatarBadge::Vip => 3,
        },
        label: s.label_text.clone().unwrap_or_default().into(),
        live: s.is_live,
        // 协议给的是微秒。
        time: s
            .timestamp_us
            .map(|us| display_format::relative_date(us / 1_000_000, now, utc_offset))
            .unwrap_or_default()
            .into(),
        summary: one_line(s.summary.as_deref().unwrap_or_default()).into(),
        muted: s.is_muted,
        unread: match s.unread_style {
            UnreadStyle::None => 0,
            UnreadStyle::Number => 1,
            UnreadStyle::Dot => 2,
        },
        unread_text: s.unread_number.to_string().into(),
        pinned: s.is_pinned,
        ..Default::default()
    }
}

fn dot_items(items: &[ThreeDotItem]) -> ModelRc<DotItem> {
    let v: Vec<DotItem> = items
        .iter()
        .map(|d| DotItem {
            title: d.title.clone().unwrap_or_default().into(),
            icon: match d.kind {
                ThreeDotKind::ReadAll => 0,
                ThreeDotKind::ClearList => 1,
                ThreeDotKind::MsgSetting => 2,
                ThreeDotKind::UpHelper => 3,
                ThreeDotKind::Contacts => 4,
                ThreeDotKind::FansGroupHelper => 5,
                ThreeDotKind::Other => 6,
            },
        })
        .collect();
    ModelRc::new(VecModel::from(v))
}

fn publish(s: &State, l: usize) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<Whisper>();
    let list = &s.lists[l];
    let items = list.cards.source();
    let error: SharedString = list.error.as_str().into();
    let footer_error: SharedString = list.footer_error.as_str().into();
    if l == 0 {
        ui.set_items(items);
        ui.set_phase(list.phase);
        ui.set_error(error);
        ui.set_footer(list.footer);
        ui.set_footer_error(footer_error);
        ui.set_scroll_token(list.scroll_token);
        ui.set_dots(dot_items(&list.dots));
        ui.set_outside(dot_items(&list.outside));
    } else {
        ui.set_sec_items(items);
        ui.set_sec_phase(list.phase);
        ui.set_sec_error(error);
        ui.set_sec_footer(list.footer);
        ui.set_sec_footer_error(footer_error);
        ui.set_sec_scroll_token(list.scroll_token);
        ui.set_sec_dots(dot_items(&list.dots));
    }
}

/// 头像与挂件。缓存命中时直接用手上已借的 state 摆（见记忆里的重入坑）。
fn load_images(s: &State, l: usize, from: usize) {
    let list = &s.lists[l];
    let generation = list.generation;
    for row in from..list.cards.row_count() {
        let Some(c) = list.cards.row_data(row) else {
            continue;
        };
        for (url, pendant) in [
            (c.face_url.to_string(), false),
            (c.pendant_url.to_string(), true),
        ] {
            if url.is_empty() {
                continue;
            }
            if let Some(px) = s.covers.cached(&url) {
                put_image(s, l, row, &url, pendant, px);
                continue;
            }
            let covers = s.covers.clone();
            s.rt.spawn(async move {
                if let Some(px) = covers.load(&url).await {
                    let _ = slint::invoke_from_event_loop(move || {
                        with_state(|s| {
                            if s.lists[l].generation == generation {
                                put_image(s, l, row, &url, pendant, px);
                            }
                        });
                    });
                }
            });
        }
    }
}

fn put_image(s: &State, l: usize, row: usize, url: &str, pendant: bool, px: crate::covers::Pixels) {
    let cards = &s.lists[l].cards;
    let Some(mut c) = cards.row_data(row) else {
        return;
    };
    if pendant && c.pendant_url.as_str() == url {
        c.pendant = Image::from_rgba8(px);
    } else if !pendant && c.face_url.as_str() == url {
        c.face = Image::from_rgba8(px);
    } else {
        return;
    }
    cards.set_row_data(row, c);
}

/// 改了 `items[row]` 之后重画那一行（保留已取到的图）。
fn redraw_row(s: &State, l: usize, row: usize) {
    let list = &s.lists[l];
    let (Some(item), Some(old)) = (list.items.get(row), list.cards.row_data(row)) else {
        return;
    };
    let (now, off) = clock();
    let mut c = card(item, now, off);
    if c.face_url == old.face_url {
        c.face = old.face;
    }
    if c.pendant_url == old.pendant_url {
        c.pendant = old.pendant;
    }
    list.cards.set_row_data(row, c);
}

/// 列表顺序变了（置顶挪到最前）之后整页重画，图按 URL 搬过去。
fn redraw_all(s: &State, l: usize) {
    let list = &s.lists[l];
    let old: Vec<SessionCard> = (0..list.cards.row_count())
        .filter_map(|i| list.cards.row_data(i))
        .collect();
    let find = |url: &SharedString, pendant: bool| -> Option<Image> {
        old.iter().find_map(|c| {
            if pendant {
                (c.pendant_url == *url).then(|| c.pendant.clone())
            } else {
                (c.face_url == *url).then(|| c.face.clone())
            }
        })
    };
    let (now, off) = clock();
    let cards: Vec<SessionCard> = list
        .items
        .iter()
        .map(|item| {
            let mut c = card(item, now, off);
            if let Some(img) = find(&c.face_url, false) {
                c.face = img;
            }
            if let Some(img) = find(&c.pendant_url, true) {
                c.pendant = img;
            }
            c
        })
        .collect();
    list.cards.set_vec(cards);
}

// ------------------------------------------------------------------ 点开

fn item(l: usize, i: i32) -> Option<ImSession> {
    let i = usize::try_from(i).ok()?;
    with_state(|s| s.lists[l].items.get(i).cloned()).flatten()
}

fn clicked(l: usize, i: i32) {
    let Some(session) = item(l, i) else {
        return;
    };
    let open = im_list::session_open(&session);
    if open.refresh_on_return() {
        with_state(|s| s.lists[l].refresh_on_return = true);
    }
    match open {
        SessionOpen::Private(talker_id) => detail::open(detail::Peer {
            talker_id,
            name: session.name.clone(),
            face: session.avatar_url.clone(),
            mid: session.mid,
            live: session.is_live,
        }),
        SessionOpen::Secondary(page_type) => open_secondary(page_type, &session.name),
        SessionOpen::SysMsg => crate::msg_like::open_sys(),
        SessionOpen::Toast(text) => toast(&text),
        SessionOpen::None => {}
    }
}

fn face_clicked(l: usize, i: i32) {
    if let Some(mid) = item(l, i).and_then(|s| s.mid) {
        crate::nav::open_space(mid);
    }
}

// ------------------------------------------------------------------ 菜单

fn action_text(a: SessionAction, s: &ImSession) -> SessionMenuItem {
    let (text, danger) = match a {
        SessionAction::TogglePin => (
            if s.is_pinned {
                "移除置顶"
            } else {
                "置顶"
            },
            false,
        ),
        SessionAction::MarkRead => ("标为已读", false),
        SessionAction::ToggleMute => (
            if s.is_muted {
                "关闭免打扰"
            } else {
                "开启免打扰"
            },
            false,
        ),
        SessionAction::Delete => ("删除", true),
    };
    SessionMenuItem {
        icon: match a {
            SessionAction::TogglePin => 0,
            SessionAction::MarkRead => 1,
            SessionAction::ToggleMute => 2,
            SessionAction::Delete => 3,
        },
        text: text.into(),
        danger,
    }
}

fn publish_overlay(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<Whisper>();
    let menu: Vec<SessionMenuItem> = s
        .menu
        .as_ref()
        .and_then(|(l, i, actions)| {
            let item = s.lists[*l].items.get(*i)?;
            Some(actions.iter().map(|a| action_text(*a, item)).collect())
        })
        .unwrap_or_default();
    ui.set_menu_items(ModelRc::new(VecModel::from(menu)));
    let (title, text) = match s.confirm {
        None => ("", ""),
        Some(Confirm::Delete(..)) => ("确定删除该对话？", ""),
        Some(Confirm::ReadAll(_)) => ("一键已读", "是否清除全部新消息提醒？"),
        Some(Confirm::ClearList(_)) => ("清空列表", "清空后所有消息将被删除，无法恢复"),
    };
    ui.set_confirm_title(title.into());
    ui.set_confirm_text(text.into());
}

fn long_pressed(l: usize, i: i32) {
    with_state(|s| {
        let Some(i) = usize::try_from(i).ok() else {
            return;
        };
        let Some(item) = s.lists[l].items.get(i) else {
            return;
        };
        s.menu = Some((l, i, im_list::session_actions(item)));
        publish_overlay(s);
    });
}

fn close_menu() {
    with_state(|s| {
        s.menu = None;
        publish_overlay(s);
    });
}

/// 叠层（菜单、确认框）开着时返回键先关它（`nav::back` 调）。
pub fn overlay_open() -> bool {
    with_state(|s| s.menu.is_some() || s.confirm.is_some()).unwrap_or(false)
        || detail::overlay_open()
}

pub fn close_overlay() {
    // 私信详情的叠层（#557）。
    if detail::overlay_open() {
        detail::close_overlay();
        return;
    }
    with_state(|s| {
        s.menu = None;
        s.confirm = None;
        publish_overlay(s);
    });
}

fn menu_pick(k: i32) {
    let picked = with_state(|s| {
        let (l, i, actions) = s.menu.take()?;
        publish_overlay(s);
        let action = *actions.get(usize::try_from(k).ok()?)?;
        let item = s.lists[l].items.get(i)?.clone();
        Some((l, action, item))
    })
    .flatten();
    let Some((l, action, item)) = picked else {
        return;
    };
    let Some(talker) = item.target.talker_uid else {
        return;
    };
    match action {
        SessionAction::TogglePin => set_pinned(l, talker, !item.is_pinned),
        SessionAction::MarkRead => mark_read(l, talker),
        SessionAction::ToggleMute => set_muted(l, talker, item.is_muted),
        SessionAction::Delete => with_state(|s| {
            s.confirm = Some(Confirm::Delete(l, talker));
            publish_overlay(s);
        })
        .unwrap_or(()),
    }
}

/// 「⋮」菜单 / 顶栏 outside 按钮的一项（基线 `ImThreeDotKindExt.action`）。
fn dot(l: usize, outside: bool, i: i32) {
    let picked = with_state(|s| {
        let list = &s.lists[l];
        let items = if outside { &list.outside } else { &list.dots };
        items.get(usize::try_from(i).ok()?).cloned()
    })
    .flatten();
    let Some(d) = picked else {
        return;
    };
    match d.kind {
        ThreeDotKind::ReadAll => ask(Confirm::ReadAll(l)),
        ThreeDotKind::ClearList => ask(Confirm::ClearList(l)),
        // 消息设置（#559），全部私信设置。
        ThreeDotKind::MsgSetting => msg_setting::open(bili_domain::im::setting_page_type::ALL),
        ThreeDotKind::UpHelper => {
            // 对方 mid 取不到时基线点了没反应；取到了进私信详情（#556），
            // 不带 mid（没有输入区，同基线）。
            if let Some(t) = im_list::up_helper_target(d.url.as_deref(), d.icon.as_deref()) {
                detail::open(detail::Peer {
                    talker_id: t.talker_id,
                    name: d.title.clone().unwrap_or_default(),
                    face: t.face,
                    mid: None,
                    live: false,
                });
            }
        }
        // 通讯录（#560，基线 `ContactPage(isFromSelect: false)`）：点人进空间。
        ThreeDotKind::Contacts => crate::follow::open_contact(false),
        ThreeDotKind::FansGroupHelper => toast(&format!(
            "TODO: {}",
            d.title.as_deref().unwrap_or("fansGroupHelper")
        )),
        ThreeDotKind::Other => toast(&format!("TODO: {}", d.title.as_deref().unwrap_or("other"))),
    }
}

fn ask(c: Confirm) {
    with_state(|s| {
        s.confirm = Some(c);
        publish_overlay(s);
    });
}

fn confirm_cancel() {
    with_state(|s| {
        s.confirm = None;
        publish_overlay(s);
    });
}

fn confirm_accept() {
    let c = with_state(|s| {
        let c = s.confirm.take();
        publish_overlay(s);
        c
    })
    .flatten();
    match c {
        Some(Confirm::Delete(l, talker)) => remove(l, talker),
        Some(Confirm::ReadAll(l)) => clear_unread_all(l),
        Some(Confirm::ClearList(l)) => delete_list(l),
        None => {}
    }
}

// ------------------------------------------------------------------ 写操作

/// 写操作完成后在 UI 线程上做的事。
type Done = Box<dyn FnOnce(&mut State) + Send>;

/// 发一个写请求；成功后（按列表 generation 核对）跑 `on_ok`、弹 `ok_text`，
/// 失败弹服务端的那句话。
fn write<F, Fut>(l: usize, ok_text: &'static str, f: F, on_ok: Done)
where
    F: FnOnce(Arc<Session>) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = Result<(), DomainError>> + Send,
{
    let Some((rt, session, generation)) =
        with_state(|s| (s.rt.clone(), s.session.clone(), s.lists[l].generation))
    else {
        return;
    };
    rt.spawn(async move {
        let result = f(session).await;
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok(()) => {
                with_state(|s| {
                    if s.lists[l].generation == generation {
                        on_ok(s);
                    }
                });
                if !ok_text.is_empty() {
                    toast(ok_text);
                }
            }
            Err(e) => {
                crate::login::note_error_code(e.code());
                toast(e.detail());
            }
        });
    });
}

fn index_of(s: &State, l: usize, talker: i64) -> Option<usize> {
    s.lists[l]
        .items
        .iter()
        .position(|x| x.target.talker_uid == Some(talker))
}

fn set_pinned(l: usize, talker: i64, pinned: bool) {
    write(
        l,
        if pinned {
            "置顶成功"
        } else {
            "移除置顶成功"
        },
        move |session| async move {
            let anon = session.get().await;
            let ctx = session.grpc_context(&anon);
            let transport = ReqwestTransport::new(TransportConfig::default());
            if pinned {
                bili_api::grpc_im::pin_session(&transport, &ctx, talker).await
            } else {
                bili_api::grpc_im::unpin_session(&transport, &ctx, talker).await
            }
        },
        Box::new(move |s| {
            if let Some(i) = index_of(s, l, talker) {
                im_list::apply_pinned(&mut s.lists[l].items, i, pinned);
                redraw_all(s, l);
            }
        }),
    );
}

fn set_muted(l: usize, talker: i64, currently_muted: bool) {
    write(
        l,
        "设置成功",
        move |session| async move {
            let ctx = vc_context(&session)?;
            let uid = session
                .main_account()
                .and_then(|a| a.mid())
                .ok_or_else(|| DomainError::new(ErrorKind::Auth, "账号未登录"))?;
            let transport = ReqwestTransport::new(TransportConfig::default());
            bili_api::msg::set_msg_dnd(
                &transport,
                &ctx,
                uid,
                im_list::dnd_setting(currently_muted),
                talker,
            )
            .await
        },
        Box::new(move |s| {
            if let Some(i) = index_of(s, l, talker) {
                s.lists[l].items[i].is_muted = !currently_muted;
                redraw_row(s, l, i);
            }
        }),
    );
}

/// csrf、WBI mixin key 与时间戳：两条签名写操作（已读、删会话）要。
async fn signed(session: &Session) -> Result<(RequestContext, String, String, i64), DomainError> {
    let ctx = vc_context(session)?;
    let csrf = ctx
        .csrf
        .as_ref()
        .map(|c| c.expose().clone())
        .ok_or_else(|| DomainError::new(ErrorKind::Auth, "未登录"))?;
    let mixin = session
        .get()
        .await
        .mixin_key
        .ok_or_else(|| DomainError::new(ErrorKind::Network, "WBI 签名密钥获取失败"))?;
    Ok((ctx, csrf, mixin, chrono::Utc::now().timestamp()))
}

/// 标为已读：先取会话的已读位点，再拿它去标记（基线 `_updateAck`）。
fn mark_read(l: usize, talker: i64) {
    write(
        l,
        "已标为已读",
        move |session| async move {
            let anon = session.get().await;
            let grpc = session.grpc_context(&anon);
            let transport = ReqwestTransport::new(TransportConfig::default());
            let seqno = bili_api::grpc_im::session_detail(&transport, &grpc, talker).await?;
            let (ctx, csrf, mixin, wts) = signed(&session).await?;
            bili_api::msg::ack_session(&transport, &ctx, talker, seqno, &csrf, &mixin, wts).await
        },
        Box::new(move |s| {
            if let Some(i) = index_of(s, l, talker) {
                im_list::clear_unread(&mut s.lists[l].items[i]);
                redraw_row(s, l, i);
            }
        }),
    );
}

fn remove(l: usize, talker: i64) {
    write(
        l,
        "删除成功",
        move |session| async move {
            let (ctx, csrf, mixin, wts) = signed(&session).await?;
            let transport = ReqwestTransport::new(TransportConfig::default());
            bili_api::msg::remove_session(&transport, &ctx, talker, &csrf, &mixin, wts).await
        },
        Box::new(move |s| {
            if let Some(i) = index_of(s, l, talker) {
                s.lists[l].items.remove(i);
                s.lists[l].cards.remove(i);
            }
        }),
    );
}

fn clear_unread_all(l: usize) {
    let Some(page_type) = with_state(|s| s.lists[l].page_type) else {
        return;
    };
    write(
        l,
        "已标记为已读",
        move |session| async move {
            let anon = session.get().await;
            let ctx = session.grpc_context(&anon);
            let transport = ReqwestTransport::new(TransportConfig::default());
            bili_api::grpc_im::clear_unread(&transport, &ctx, page_type).await
        },
        Box::new(move |s| {
            im_list::clear_all_unread(&mut s.lists[l].items);
            redraw_all(s, l);
        }),
    );
}

fn delete_list(l: usize) {
    let Some(page_type) = with_state(|s| s.lists[l].page_type) else {
        return;
    };
    write(
        l,
        "",
        move |session| async move {
            let anon = session.get().await;
            let ctx = session.grpc_context(&anon);
            let transport = ReqwestTransport::new(TransportConfig::default());
            bili_api::grpc_im::delete_session_list(&transport, &ctx, page_type).await
        },
        // 基线 `loadingState.value = Success(null)`：列表清空、显示空态。
        Box::new(move |s| {
            let list = &mut s.lists[l];
            list.items.clear();
            list.cards.clear();
            list.end = true;
            list.footer = FooterPhase::Idle;
            list.phase = FeedPhase::Ready;
            publish(s, l);
        }),
    );
}

// ------------------------------------------------------------------ 调试

/// `KK_NAV` 的 `whisper…` 动作；认出来返回真。
pub fn debug_run(action: &str) -> bool {
    let Some(rest) = action
        .strip_prefix("whisper")
        .filter(|r| r.is_empty() || r.starts_with('-'))
    else {
        return false;
    };
    // 私信详情（#556），见 `detail::debug_run`。
    if let Some(r) = rest.strip_prefix("-chat") {
        detail::debug_run(r);
        return true;
    }
    // 私信会话设置（#558），见 `setting::debug_run`。
    if let Some(r) = rest.strip_prefix("-setting") {
        setting::debug_run(r);
        return true;
    }
    // 消息设置与消息屏蔽词（#559），见 `msg_setting::debug_run` / `keyword_block::debug_run`。
    if let Some(r) = rest.strip_prefix("-msg-setting") {
        msg_setting::debug_run(r);
        return true;
    }
    if let Some(r) = rest.strip_prefix("-keyword") {
        keyword_block::debug_run(r);
        return true;
    }
    // 「分享至消息」面板（#560），见 `pm_share::debug_run`。
    if let Some(r) = rest.strip_prefix("-share") {
        pm_share::debug_run(r);
        return true;
    }
    let current = || window().map_or(0, |app| usize::from(app.get_page() == SEC_PAGE));
    let num = |v: &str| v.parse::<i32>().ok();
    match rest {
        "" => open(),
        "-dots" => {
            if let Some(app) = window() {
                app.invoke_show_whisper_dots(current() == 1);
            }
        }
        "-ok" => confirm_accept(),
        "-badge" => check_badge(true),
        _ => {
            let Some((key, val)) = rest.split_once('=') else {
                return true;
            };
            match (key, num(val)) {
                ("-entry", Some(n)) => entry(n),
                ("-open", Some(n)) => clicked(current(), n),
                ("-face", Some(n)) => face_clicked(current(), n),
                ("-menu", Some(n)) => long_pressed(current(), n),
                ("-pick", Some(n)) => menu_pick(n),
                ("-dot", Some(n)) => dot(current(), false, n),
                ("-outside", Some(n)) => dot(0, true, n),
                ("-sec", Some(n)) => open_secondary(n, "二级会话"),
                _ => eprintln!("[whisper] 不认识的调试动作：{action}"),
            }
        }
    }
    true
}

/// 会话摘要只显示第一行，后面还有就补「…」（#757 第 40 项）。
///
/// 基线是 `Text(maxLines: 1, overflow: ellipsis)`（`v0.1.0:lib/pages/whisper/widgets/item.dart`），
/// 换行之后的内容不出来。Slint 的 `Text` 没有「最多几行」，`overflow: elide` 只管一行
/// 太长，遇到换行符照样排成多行；行高又是固定的，多出来的行就叠到上下两条会话上。
/// 这是在宿主里补控件缺的能力，不是业务规则，所以留在这里（AGENTS.md §2）。
fn one_line(text: &str) -> String {
    let mut lines = text.split('\n');
    let first = lines.next().unwrap_or_default().trim_end_matches('\r');
    if lines.next().is_some() {
        format!("{first}…")
    } else {
        first.to_owned()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn summary_keeps_only_the_first_line() {
        assert_eq!(super::one_line("你好"), "你好");
        assert_eq!(super::one_line("欢迎您来！\n希望您再来！"), "欢迎您来！…");
        assert_eq!(super::one_line("第一行\r\n第二行"), "第一行…");
        assert_eq!(super::one_line(""), "");
    }
}
