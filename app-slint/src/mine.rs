//! 「我的」页（#421，EPIC #351 模块 5）。
//!
//! 对应基线 `MineController` 与 `MinePage`：账号卡片、三个计数、入口行、
//! 预览横条与无痕模式。接口都在 Rust（`bili_api::{user, fav, history}`），
//! 角标、进度与「点开去哪」的判定在 `bili_domain::mine`（#420 / #421），账号
//! 槽位与无痕在 `bili_domain::account`；这里只管什么时候取、把结果摆到界面上。
//!
//! - **用户信息**：先摆本地缓存（存储键 `mine.user_info`，格式由
//!   `bili_api::user::serialize_user_info_cache` 决定），再取 nav；nav 说未登录
//!   时删掉主账号（[`crate::login::main_invalid`]），同基线 `_onLogoutMain`。
//! - **预览横条**：显示哪几条由设置项 `mineTabs`（`MineTabType` 下标：收藏 /
//!   历史 / 稍后再看 / 订阅）决定，默认只有「我的收藏」，同基线
//!   `MineTabType.kDefault`。在外观设置「我的页卡片」里改（#622），调试变量
//!   `KK_MINE_TABS=favorite,history,later,sub` 优先。
//! - **无痕模式**：开关在凭据存储（`CredentialStore::enter_incognito` /
//!   `leave_incognito`）。打开时先按「仅本次」生效，底部面板里选「保存为永久」
//!   才落盘；面板两秒后自己收起（基线 SmartDialog 的 `displayTime`）。
//! - 点头像 / 昵称：登录了进自己的空间（#459）。
//! - **离线缓存**：不看登录态，进离线缓存页（#650）。
//!   设置进设置首页（#615）。
//!
//! 调试：`KK_NAV=…:mine` 打开本页，`…:incognito` 点一下无痕按钮。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use bili_api::http::{RequestContext, TransportConfig};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::display_format;
use bili_core::image_url;
use bili_domain::error::DomainError;
use bili_domain::fav::{FavFolder, FavFolderList};
use bili_domain::mine::{self, HistoryBadgeKind, HistoryOpenKind, LaterBadgeKind};
use bili_domain::user::{
    HistoryItem, HistoryPage, LaterItem, LaterPage, SubItem, SubList, UserInfo, UserStat,
};
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::Covers;
use crate::session::{Session, api};
use crate::store::Store;
use crate::{AppWindow, FeedPhase, Mine, MineCard, MineStrip};

/// 「我的」页的页号（`app.slint` 的 `page`；7 留给账号管理 #409）。
pub const MINE_PAGE: i32 = 10;

/// 存储键：用户信息缓存。
pub const USER_CACHE_KEY: &str = "mine.user_info";
/// 横条每页条数（基线 `_ps`）。
const PAGE_SIZE: i64 = 20;

/// 四种横条，顺序即 `MineStrip.kind`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Fav,
    History,
    Later,
    Sub,
}

impl Tab {
    fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "favorite" => Self::Fav,
            "history" => Self::History,
            "later" => Self::Later,
            "sub" => Self::Sub,
            _ => return None,
        })
    }

    fn kind(self) -> i32 {
        match self {
            Self::Fav => 0,
            Self::History => 1,
            Self::Later => 2,
            Self::Sub => 3,
        }
    }

    /// 基线 `MineTabType.label`。
    fn title(self) -> &'static str {
        match self {
            Self::Fav => "我的收藏",
            Self::History => "观看记录",
            Self::Later => "稍后再看",
            Self::Sub => "我的订阅",
        }
    }
}

/// 横条里一条的原始数据，点开时按它决定去哪。
#[derive(Debug, Clone)]
enum Entry {
    Fav(FavFolder),
    History(HistoryItem),
    Later(LaterItem),
    Sub(SubItem),
}

/// 一页的结果，统一成「条目 + 总数 + 到底没有 + 历史游标」。
struct Page {
    entries: Vec<Entry>,
    count: Option<i64>,
    end: bool,
    cursor: mine::HistoryCursor,
}

struct Strip {
    tab: Tab,
    cards: Rc<VecModel<MineCard>>,
    entries: Vec<Entry>,
    phase: FeedPhase,
    error: String,
    count: Option<i64>,
    /// 下一页页码（收藏 / 稍后再看 / 订阅）。
    page: i64,
    /// 历史的翻页游标。
    cursor: mine::HistoryCursor,
    end: bool,
    loading: bool,
    /// 刷新时加一，丢掉在飞的旧结果。
    generation: u64,
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    covers: Arc<Covers>,
    store: Rc<Store>,
    strips: Vec<Strip>,
    strip_model: Rc<VecModel<MineStrip>>,
    /// 用户信息请求的代次：换账号、登出后回来的旧结果丢掉。
    user_generation: u64,
    panel_timer: slint::Timer,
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

/// 接到窗口上。必须在 UI 线程调。
pub fn install(
    app: &AppWindow,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    store: Rc<Store>,
) {
    let ui = app.global::<Mine>();
    ui.on_open(open);
    ui.on_refresh(reload);
    ui.on_profile(profile);
    ui.on_profile_alt(open_login);
    ui.on_stat(stat);
    ui.on_action(action);
    ui.on_toggle_incognito(toggle_incognito);
    ui.on_incognito_choose(incognito_choose);
    ui.on_switch_account(|| {
        if let Some(app) = window() {
            app.invoke_open_page(crate::accounts::ACCOUNTS_PAGE);
        }
    });
    ui.set_reply_record(crate::my_reply::enabled());
    ui.on_my_reply(crate::my_reply::open);
    // 「主题与外观」（#702）：直接进外观设置。
    ui.on_appearance(|| crate::settings::open_category(crate::settings::STYLE_CATEGORY));
    ui.on_settings(|| {
        if let Some(app) = window() {
            app.invoke_open_page(crate::settings::HOME_PAGE);
        }
    });
    ui.on_strip_open(strip_open);
    ui.on_strip_refresh(|i| {
        if let Ok(i) = usize::try_from(i) {
            load(i, true);
        }
    });
    ui.on_strip_end(|i| {
        if let Ok(i) = usize::try_from(i) {
            load(i, false);
        }
    });
    ui.on_card(|s, i| {
        if let (Ok(s), Ok(i)) = (usize::try_from(s), usize::try_from(i)) {
            card(s, i);
        }
    });

    let tabs = configured_tabs();
    let strips: Vec<Strip> = tabs
        .into_iter()
        .map(|tab| Strip {
            tab,
            cards: Rc::new(VecModel::default()),
            entries: Vec::new(),
            phase: FeedPhase::Loading,
            error: String::new(),
            count: None,
            page: 1,
            cursor: mine::HistoryCursor::default(),
            end: false,
            loading: false,
            generation: 0,
        })
        .collect();
    let strip_model = Rc::new(VecModel::default());
    ui.set_strips(ModelRc::from(strip_model.clone()));
    // 「继续观看」「稍后再看」两块各取哪条横条（#702）；没有时为 -1。
    let index_of = |t: Tab| {
        strips
            .iter()
            .position(|st| st.tab == t)
            .and_then(|i| i32::try_from(i).ok())
            .unwrap_or(-1)
    };
    ui.set_history_strip(index_of(Tab::History));
    ui.set_later_strip(index_of(Tab::Later));
    let mut state = State {
        window: app.as_weak(),
        rt,
        session,
        covers,
        store,
        strips,
        strip_model,
        user_generation: 0,
        panel_timer: slint::Timer::default(),
    };
    for i in 0..state.strips.len() {
        publish(&mut state, i);
    }
    show_cached_user(&state);
    STATE.set(Some(state));
}

/// 要取的横条。设计规格「动态与我的 v1.0」（#702）把页面定成固定的「继续观看」
/// （观看记录）与「稍后再看」（桌面）两块，收藏与订阅改走快捷工具条和设置区，
/// 所以不再按设置项 `mineTabs` 摆横条。调试变量 `KK_MINE_TABS` 仍可改。
fn configured_tabs() -> Vec<Tab> {
    let picked: Vec<Tab> = match std::env::var("KK_MINE_TABS") {
        Ok(v) => v
            .split(',')
            .filter_map(|n| Tab::from_name(n.trim()))
            .collect(),
        Err(_) => vec![Tab::History, Tab::Later],
    };
    let mut tabs = Vec::new();
    for t in picked {
        if !tabs.contains(&t) {
            tabs.push(t);
        }
    }
    tabs
}

/// 页面露面（含从别的页返回到这里）：未登录摆登录入口，登录了刷新全部。
/// 基线返回本页时也会自动刷新横条（`_autoRefresh`）。
fn open() {
    reload();
}

/// 主账号是不是大会员（发弹幕的渐变彩色用，#766）。与基线 `Accounts.isMainVip`
/// 一样读本地的用户信息缓存，判定在 `bili_domain::danmaku_send::is_vip`。
pub fn main_vip() -> bool {
    with_state(|s| {
        s.session.main_account().is_some()
            && s.store
                .get::<String>(USER_CACHE_KEY)
                .and_then(|j| bili_api::user::parse_user_info_cache(&j))
                .is_some_and(|info| bili_domain::danmaku_send::is_vip(info.vip_status))
    })
    .unwrap_or(false)
}

/// 登录、登出、登录失效之后调：下次露面时按新账号取；正开着就立刻取。
pub fn account_changed() {
    let showing = window().is_some_and(|app| app.get_page() == MINE_PAGE);
    if showing {
        reload();
    } else {
        with_state(|s| {
            if s.session.main_account().is_none() {
                reset_logged_out(s);
            }
        });
    }
    refresh_incognito();
    // 动态页（#490）同样按新账号重取。
    crate::dyn_feed::account_changed();
    // 收藏页（#769）：在未登录态上登录后要换回列表。
    crate::fav::account_changed();
    // 消息页与顶栏消息红点（#553）。
    crate::whisper::account_changed();
}

fn logged_in() -> bool {
    with_state(|s| s.session.main_account().is_some()).unwrap_or(false)
}

/// 刷新用户信息、计数与全部横条；未登录时摆登录入口。
fn reload() {
    refresh_incognito();
    let n = with_state(|s| {
        if s.session.main_account().is_none() {
            reset_logged_out(s);
            return None;
        }
        Some(s.strips.len())
    })
    .flatten();
    let Some(n) = n else { return };
    query_user();
    for i in 0..n {
        load(i, true);
    }
}

/// 未登录：卡片回到「点击登录」，计数回到「-」，横条不显示。
fn reset_logged_out(s: &mut State) {
    s.user_generation += 1;
    if let Some(app) = s.window.upgrade() {
        let ui = app.global::<Mine>();
        ui.set_logged_in(false);
        ui.set_name("".into());
        ui.set_has_face(false);
        ui.set_level(0);
        ui.set_senior(false);
        ui.set_vip(false);
        ui.set_annual_vip(false);
        ui.set_coins("-".into());
        ui.set_exp("-/-".into());
        show_stat(&app, &UserStat::default());
    }
    for i in 0..s.strips.len() {
        let st = &mut s.strips[i];
        st.generation += 1;
        st.loading = false;
        st.entries.clear();
        st.cards.set_vec(Vec::new());
        st.phase = FeedPhase::Loading;
        st.count = None;
        publish(s, i);
    }
}

fn show_cached_user(s: &State) {
    if s.session.main_account().is_none() {
        return;
    }
    let Some(info) = s
        .store
        .get::<String>(USER_CACHE_KEY)
        .and_then(|j| bili_api::user::parse_user_info_cache(&j))
    else {
        return;
    };
    if let Some(app) = s.window.upgrade() {
        show_user(&app, &info);
        load_face(s, info.face.as_deref().unwrap_or_default());
    }
}

fn show_user(app: &AppWindow, info: &UserInfo) {
    let ui = app.global::<Mine>();
    ui.set_logged_in(true);
    ui.set_name(info.uname.clone().unwrap_or_default().into());
    let level = info.level_info.as_ref();
    ui.set_level(
        level
            .and_then(|l| l.current_level)
            .and_then(|v| i32::try_from(v).ok())
            .unwrap_or(0),
    );
    ui.set_senior(info.is_senior_member == Some(1));
    let vip = info.vip_status.is_some_and(|v| v > 0);
    ui.set_vip(vip);
    ui.set_annual_vip(vip && info.vip_type == Some(2));
    // 基线 `money?.toString()`：double 整数也带「.0」。
    ui.set_coins(
        info.money
            .map_or_else(|| "-".to_owned(), |m| format!("{m:?}"))
            .into(),
    );
    let part = |v: Option<i64>| v.map_or_else(|| "-".to_owned(), |v| v.to_string());
    ui.set_exp(
        format!(
            "{}/{}",
            part(level.and_then(|l| l.current_exp)),
            part(level.and_then(|l| l.next_exp))
        )
        .into(),
    );
}

fn show_stat(app: &AppWindow, stat: &UserStat) {
    let ui = app.global::<Mine>();
    let part = |v: Option<i64>| v.map_or_else(|| "-".to_owned(), |v| v.to_string());
    ui.set_dynamic_count(part(stat.dynamic_count).into());
    ui.set_following(part(stat.following).into());
    ui.set_follower(part(stat.follower).into());
}

fn load_face(s: &State, face: &str) {
    if face.is_empty() {
        return;
    }
    let url = face.to_owned();
    if let Some(px) = s.covers.cached(&url) {
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<Mine>();
            ui.set_face(Image::from_rgba8(px));
            ui.set_has_face(true);
        }
        return;
    }
    let covers = s.covers.clone();
    s.rt.spawn(async move {
        let Some(px) = covers.load(&url).await else {
            return;
        };
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(app) = window() {
                let ui = app.global::<Mine>();
                ui.set_face(Image::from_rgba8(px));
                ui.set_has_face(true);
            }
        });
    });
}

/// 取 nav 与三个计数（基线 `queryUserInfo` → `queryUserStatOwner`）。
fn query_user() {
    let Some((generation, rt, session, main)) = with_state(|s| {
        s.user_generation += 1;
        let main = s.session.main_account()?;
        Some((s.user_generation, s.rt.clone(), s.session.clone(), main))
    })
    .flatten() else {
        return;
    };
    let Some(mid) = main.mid() else { return };
    let Some(ctx) = bili_api::account_request::web_context(&main) else {
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let info = bili_api::user::fetch_user_info(&transport, &ctx).await;
        let invalid = match &info {
            Ok(i) => i.is_login == Some(false),
            Err(e) => e.code() == Some(-101),
        };
        if invalid {
            let _ = slint::invoke_from_event_loop(move || {
                if with_state(|s| s.user_generation) == Some(generation) {
                    crate::login::main_invalid(mid, false);
                }
            });
            return;
        }
        let stat = match &info {
            Ok(_) => {
                let anon = session.get().await;
                let ctx = session.context(&anon, api::USER_STAT);
                Some(bili_api::user::fetch_user_stat(&transport, &ctx).await)
            }
            Err(_) => None,
        };
        let _ = slint::invoke_from_event_loop(move || {
            with_state(|s| {
                if s.user_generation != generation {
                    return;
                }
                let Some(app) = s.window.upgrade() else {
                    return;
                };
                match info {
                    Ok(info) => {
                        show_user(&app, &info);
                        if let Some(json) = bili_api::user::serialize_user_info_cache(&info) {
                            s.store.set(USER_CACHE_KEY, &json);
                        }
                        load_face(s, info.face.as_deref().unwrap_or_default());
                    }
                    Err(e) => crate::toast::show(&app, e.detail(), false),
                }
                if let Some(Ok(stat)) = stat {
                    show_stat(&app, &stat);
                }
            });
        });
    });
}

/// 取横条 `i` 的一页。`fresh` 从第一页重新取（刷新），否则取下一页。
fn load(i: usize, fresh: bool) {
    let job = with_state(|s| {
        let main = s.session.main_account()?;
        let mid = main.mid()?;
        let st = s.strips.get_mut(i)?;
        if fresh {
            st.generation += 1;
            st.page = 1;
            st.cursor = mine::HistoryCursor::default();
            st.end = false;
            st.loading = false;
        } else if st.loading || st.end || st.phase != FeedPhase::Ready {
            return None;
        }
        st.loading = true;
        let history_account = s.session.credentials().history_account();
        Some((
            st.tab,
            st.generation,
            st.page,
            st.cursor,
            mid,
            history_account,
            s.rt.clone(),
            s.session.clone(),
        ))
    })
    .flatten();
    let Some((tab, generation, page, cursor, mid, history_account, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let anon = session.get().await;
        let result = match tab {
            Tab::Fav => {
                let ctx = session.context(&anon, api::USER_FAV_FOLDER);
                let req = bili_api::fav::fav_folder_list_request(mid, page, PAGE_SIZE);
                bili_api::fav::fetch(&transport, &ctx, &req, bili_api::fav::parse_fav_folder_list)
                    .await
                    .map(fav_page)
            }
            Tab::History => {
                let ctx: RequestContext = history_account
                    .as_ref()
                    .and_then(bili_api::account_request::web_context)
                    .unwrap_or_else(|| Session::anonymous_context(&anon));
                bili_api::history::fetch_history_list(
                    &transport,
                    &ctx,
                    "all",
                    PAGE_SIZE,
                    cursor.max,
                    cursor.view_at,
                )
                .await
                .map(history_page)
            }
            Tab::Later => {
                let ctx = session.context(&anon, api::SEE_YOU_LATER);
                match anon.mixin_key.as_deref() {
                    Some(key) => bili_api::history::fetch_see_you_later(
                        &transport,
                        &ctx,
                        page,
                        PAGE_SIZE,
                        0,
                        "",
                        false,
                        key,
                        chrono::Utc::now().timestamp(),
                    )
                    .await
                    .map(later_page),
                    None => Err(DomainError::new(
                        bili_domain::error::ErrorKind::Network,
                        "WBI 签名密钥获取失败",
                    )),
                }
            }
            Tab::Sub => {
                let ctx = session.context(&anon, api::USER_SUB_FOLDER);
                bili_api::user::fetch_sub_list(&transport, &ctx, mid, page, PAGE_SIZE)
                    .await
                    .map(sub_page)
            }
        };
        if let Err(e) = &result {
            crate::login::note_error_code(e.code());
        }
        let _ = slint::invoke_from_event_loop(move || loaded(i, generation, fresh, result));
    });
}

fn fav_page(l: FavFolderList) -> Page {
    let n = l.list.len();
    Page {
        end: l.has_more == Some(false) || mine::reached_total(n, l.count),
        count: l.count,
        entries: l.list.into_iter().map(Entry::Fav).collect(),
        cursor: mine::HistoryCursor::default(),
    }
}

fn history_page(p: HistoryPage) -> Page {
    let cursor = p.next_cursor();
    Page {
        end: cursor.is_end,
        count: None,
        entries: p.list.into_iter().map(Entry::History).collect(),
        cursor,
    }
}

fn later_page(p: LaterPage) -> Page {
    Page {
        end: false,
        count: p.count,
        entries: p.list.into_iter().map(Entry::Later).collect(),
        cursor: mine::HistoryCursor::default(),
    }
}

fn sub_page(l: SubList) -> Page {
    Page {
        end: l.has_more == Some(false),
        count: l.count,
        entries: l.list.into_iter().map(Entry::Sub).collect(),
        cursor: mine::HistoryCursor::default(),
    }
}

fn loaded(i: usize, generation: u64, fresh: bool, result: Result<Page, DomainError>) {
    with_state(|s| {
        let Some(st) = s.strips.get_mut(i) else {
            return;
        };
        if st.generation != generation {
            return;
        }
        st.loading = false;
        match result {
            Ok(page) => {
                if fresh {
                    st.entries.clear();
                    st.cards.set_vec(Vec::new());
                }
                let from = st.cards.row_count();
                for e in &page.entries {
                    st.cards.push(card_view(e));
                }
                st.entries.extend(page.entries);
                st.page += 1;
                st.cursor = page.cursor;
                if page.count.is_some() {
                    st.count = page.count;
                }
                // 基线 `MineRefreshMixin.checkIsEnd`：已加载数达到总数就到底。
                st.end = page.end || mine::reached_total(st.entries.len(), st.count);
                st.phase = FeedPhase::Ready;
                st.error.clear();
                load_covers(s, i, from);
            }
            Err(e) => {
                // 翻页失败不覆盖已有的内容。
                if fresh || st.entries.is_empty() {
                    st.phase = FeedPhase::Error;
                    st.error = e.detail().to_owned();
                }
            }
        }
        publish(s, i);
    });
}

/// 把第 `i` 条横条的状态写到界面。
fn publish(s: &mut State, i: usize) {
    let Some(st) = s.strips.get(i) else { return };
    let view = MineStrip {
        kind: st.tab.kind(),
        title: st.tab.title().into(),
        count: st.count.map(|c| c.to_string()).unwrap_or_default().into(),
        phase: st.phase,
        error: st.error.as_str().into(),
        items: ModelRc::from(st.cards.clone()),
    };
    if i < s.strip_model.row_count() {
        s.strip_model.set_row_data(i, view);
    } else {
        s.strip_model.push(view);
    }
}

fn cover_url(e: &Entry) -> String {
    let raw = match e {
        Entry::Fav(f) => f.cover.clone(),
        Entry::History(h) => h
            .cover
            .clone()
            .filter(|c| !c.is_empty())
            .or_else(|| h.covers.first().cloned())
            .unwrap_or_default(),
        Entry::Later(l) => l.pic.clone().unwrap_or_default(),
        Entry::Sub(s) => s.cover.clone().unwrap_or_default(),
    };
    if raw.is_empty() {
        raw
    } else {
        image_url::thumbnail(&raw, image_url::DEFAULT_QUALITY)
    }
}

/// 一条的卡片：文案与颜色档在这里给，判定都来自 `bili_domain::mine`。
fn card_view(e: &Entry) -> MineCard {
    let mut c = MineCard {
        cover_url: cover_url(e).into(),
        ..Default::default()
    };
    match e {
        Entry::Fav(f) => {
            c.title = f.title.as_str().into();
            c.subtitle = format!(
                "{} 条视频 · {}",
                f.media_count,
                if mine::fav_folder_is_public(f.attr) {
                    "公开"
                } else {
                    "私密"
                }
            )
            .into();
        }
        Entry::History(h) => {
            c.title = h.title.clone().unwrap_or_default().into();
            let p = h.progress_view();
            if let Some(b) = h.badge_view() {
                c.badge = match b.kind {
                    HistoryBadgeKind::Fav => "已收藏".into(),
                    HistoryBadgeKind::Badge => b.text.unwrap_or_default().into(),
                };
                c.badge_tone = i32::from(b.muted);
                c.badge_low = p.has_duration;
            }
            if p.has_duration {
                c.corner = if p.finished {
                    "已看完".into()
                } else {
                    format!(
                        "{}/{}",
                        display_format::duration(h.progress.unwrap_or(0)),
                        display_format::duration(h.duration.unwrap_or(0))
                    )
                    .into()
                };
                c.corner_high = true;
            }
            c.show_bar = p.show_bar;
            #[allow(clippy::cast_possible_truncation)]
            {
                c.ratio = p.ratio as f32;
            }
            // 设计稿（#702）：封面右下总时长，下面「已观看 n%」+ 进度轨道。
            if p.has_duration {
                c.duration = display_format::duration(h.duration.unwrap_or(0)).into();
            }
            c.meta = progress_text(p.finished, p.show_bar, p.ratio).into();
        }
        Entry::Later(l) => {
            c.title = l.title.clone().unwrap_or_default().into();
            if let Some(b) = l.badge_view() {
                c.badge = match b.kind {
                    LaterBadgeKind::Charging => "充电专属".into(),
                    LaterBadgeKind::Cooperation => "合作".into(),
                    LaterBadgeKind::Pgc => b.text.unwrap_or_default().into(),
                    LaterBadgeKind::Pugv => "课堂".into(),
                };
                c.badge_tone = if b.kind == LaterBadgeKind::Charging {
                    2
                } else {
                    0
                };
                c.badge_low = b.below_top_row;
            }
            let p = l.progress_view();
            if p.has_progress {
                c.corner = if p.finished {
                    "已看完".into()
                } else {
                    format!(
                        "{}/{}",
                        display_format::duration(l.progress.unwrap_or(0)),
                        display_format::duration(l.duration.unwrap_or(0))
                    )
                    .into()
                };
                c.corner_high = true;
                c.show_bar = true;
                #[allow(clippy::cast_possible_truncation)]
                {
                    c.ratio = p.ratio as f32;
                }
            } else if p.show_duration {
                c.corner = display_format::duration(l.duration.unwrap_or(0)).into();
            }
            if p.show_duration || p.has_progress {
                c.duration = display_format::duration(l.duration.unwrap_or(0)).into();
            }
            // 稍后再看没有加入时间，有进度时写进度，否则写 UP 主。
            c.meta = if p.has_progress {
                progress_text(p.finished, true, p.ratio)
            } else {
                l.owner_name.clone().unwrap_or_default()
            }
            .into();
        }
        Entry::Sub(s) => {
            c.title = s.title.clone().unwrap_or_default().into();
            c.badge = crate::sub::sub_label(s).into();
        }
    }
    c
}

/// 卡片下的进度文案（设计稿「已观看 62%」）：看完写「已看完」，没有进度条时
/// 为空。
fn progress_text(finished: bool, has_bar: bool, ratio: f64) -> String {
    if finished {
        "已看完".to_owned()
    } else if has_bar {
        #[allow(clippy::cast_possible_truncation)]
        let pct = (ratio.clamp(0.0, 1.0) * 100.0).round() as i64;
        format!("已观看 {pct}%")
    } else {
        String::new()
    }
}

fn load_covers(s: &State, strip: usize, from: usize) {
    let Some(st) = s.strips.get(strip) else {
        return;
    };
    let generation = st.generation;
    for row in from..st.cards.row_count() {
        let Some(card) = st.cards.row_data(row) else {
            continue;
        };
        let url = card.cover_url.to_string();
        if url.is_empty() {
            continue;
        }
        if let Some(px) = s.covers.cached(&url) {
            put_cover(&st.cards, row, &url, px);
            continue;
        }
        let covers = s.covers.clone();
        s.rt.spawn(async move {
            if let Some(px) = covers.load(&url).await {
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| {
                        if let Some(st) = s.strips.get(strip)
                            && st.generation == generation
                        {
                            put_cover(&st.cards, row, &url, px);
                        }
                    });
                });
            }
        });
    }
}

fn put_cover(model: &VecModel<MineCard>, row: usize, url: &str, px: crate::covers::Pixels) {
    if let Some(mut card) = model.row_data(row)
        && card.cover_url.as_str() == url
    {
        card.cover = Image::from_rgba8(px);
        model.set_row_data(row, card);
    }
}

// ------------------------------------------------------------------ 点击

fn toast(text: &str) {
    if let Some(app) = window() {
        crate::toast::show(&app, text, false);
    }
}

fn not_migrated(what: &str) {
    toast(&format!("「{what}」还没迁移到这个版本"));
}

fn open_login() {
    if let Some(app) = window() {
        app.invoke_open_page(crate::login::LOGIN_PAGE);
    }
}

/// 点头像 / 昵称：未登录进登录页，登录了进自己的空间（基线 `onLogin`）。
fn profile() {
    let mid = with_state(|s| s.session.main_account().and_then(|a| a.mid())).flatten();
    if let Some(mid) = mid {
        crate::nav::open_space(mid);
    } else if logged_in() {
        not_migrated("个人空间");
    } else {
        open_login();
    }
}

/// 三个计数：基线未登录时什么也不做。
fn stat(i: i32) {
    if !logged_in() {
        return;
    }
    match i {
        // 「我的动态」（#499，基线 `push('memberDynamics')`：有 mid 才进）。
        0 => {
            let mid = with_state(|s| s.session.main_account().and_then(|a| a.mid())).flatten();
            if let Some(mid) = mid {
                crate::space_dyn::open_mine(mid);
            }
        }
        1 => crate::follow::open_mine(),
        _ => crate::follow::open_mine_fans(),
    }
}

/// 快捷工具条与设置区：0 离线缓存、1 观看记录、2 我的订阅、3 稍后再看、
/// 4 我的收藏（#702）。离线缓存不看登录态（#650）；其余未登录时什么也不做，
/// 同基线。
fn action(i: i32) {
    if i == 0 {
        if let Some(app) = window() {
            app.invoke_open_page(crate::download::pages::OFFLINE_PAGE);
        }
        return;
    }
    if !logged_in() {
        return;
    }
    match i {
        1 => open_history(),
        2 => crate::sub::open(),
        4 => open_fav(),
        _ => open_later(),
    }
}

/// 打开收藏页（#702 起快捷工具条的「我的收藏」）。
fn open_fav() {
    if let Some(app) = window() {
        app.invoke_open_page(crate::fav::FAV_PAGE);
    }
}

/// 打开稍后再看页（#423）。
fn open_later() {
    if let Some(app) = window() {
        app.invoke_open_page(crate::later::LATER_PAGE);
    }
}

/// 打开观看记录页（#422）。
fn open_history() {
    if let Some(app) = window() {
        app.invoke_open_page(crate::history::HISTORY_PAGE);
    }
}

fn strip_open(i: i32) {
    let tab = usize::try_from(i)
        .ok()
        .and_then(|i| with_state(|s| s.strips.get(i).map(|st| st.tab)).flatten());
    match tab {
        Some(Tab::History) => open_history(),
        Some(Tab::Later) => open_later(),
        Some(Tab::Fav) => open_fav(),
        Some(Tab::Sub) => crate::sub::open(),
        None => {}
    }
}

fn card(strip: usize, i: usize) {
    let entry = with_state(|s| {
        s.strips
            .get(strip)
            .and_then(|st| st.entries.get(i).cloned())
    })
    .flatten();
    let Some(entry) = entry else { return };
    match entry {
        Entry::Fav(f) => crate::fav_detail::open_folder(&f),
        Entry::History(h) => match h.open_kind() {
            // 从记录的那一 P、记录的进度续播（#422）。
            HistoryOpenKind::Video => match h.history.bvid.as_deref() {
                Some(b) if !b.is_empty() => crate::nav::open_video_at(
                    b,
                    crate::detail::Resume {
                        cid: h.history.cid,
                        page: h.history.page,
                        start_ms: h.playback_progress_ms(),
                    },
                ),
                _ => not_migrated("这类记录"),
            },
            HistoryOpenKind::LiveOffline => toast("直播未开播"),
            HistoryOpenKind::Live => {
                if let Some(room) = h.history.oid {
                    crate::live_room::open_live_room(room);
                }
            }
            // 基线 `viewPgc(epId: history.epid, progress:)`（#904）。
            HistoryOpenKind::Pgc => {
                crate::nav::open_pgc(None, h.history.epid, h.playback_progress_ms());
            }
            // 基线 `viewPgcFromUri(uri, isPgc: false, aid: oid, progress:)`（#919）。
            HistoryOpenKind::Cheese => {
                if let Some(uri) = h.uri.as_deref().filter(|u| !u.is_empty()) {
                    crate::nav::open_pugv_uri(uri, h.history.oid, h.playback_progress_ms());
                }
            }
            HistoryOpenKind::Article => {
                if let Some(id) = h.article_id() {
                    crate::nav::open_article(
                        bili_domain::article::ArticleKind::Read,
                        &id.to_string(),
                    );
                }
            }
        },
        // 去哪由 `LaterItem::open_kind` 判，与稍后再看页同一处（#423）。
        Entry::Later(l) => crate::later::open_item(&l),
        // 去哪与订阅页同一处（#428）。
        Entry::Sub(s) => crate::sub::open_item(&s),
    }
}

// ------------------------------------------------------------------ 无痕

fn refresh_incognito() {
    with_state(|s| {
        let on = s.session.credentials().incognito();
        if let Some(app) = s.window.upgrade() {
            app.global::<Mine>().set_incognito(on);
        }
    });
}

/// 基线 `MineController.onChangeAnonymity`。
fn toggle_incognito() {
    let Some((creds, app)) = with_state(|s| (s.session.credentials().clone(), s.window.upgrade()))
    else {
        return;
    };
    let Some(app) = app else { return };
    if !creds.has_accounts() {
        crate::toast::show(&app, "请先登录", false);
        return;
    }
    if creds.incognito() {
        creds.leave_incognito();
        show_panel(2, Duration::from_secs(1));
    } else {
        // 先按「仅本次」生效；面板里选「保存为永久」再落盘。
        creds.enter_incognito(false);
        show_panel(1, Duration::from_secs(2));
    }
    refresh_incognito();
}

fn incognito_choose(permanent: bool) {
    let Some(creds) = with_state(|s| s.session.credentials().clone()) else {
        return;
    };
    if permanent {
        creds.enter_incognito(true);
        toast("已设为永久无痕模式");
    } else {
        toast("已设为临时无痕模式");
    }
    hide_panel();
    refresh_incognito();
}

fn show_panel(kind: i32, for_: Duration) {
    with_state(|s| {
        if let Some(app) = s.window.upgrade() {
            app.global::<Mine>().set_incognito_panel(kind);
        }
        s.panel_timer
            .start(slint::TimerMode::SingleShot, for_, hide_panel);
    });
}

fn hide_panel() {
    if let Some(app) = window() {
        app.global::<Mine>().set_incognito_panel(0);
    }
}

/// 调试（`KK_NAV=…:incognito`）：点一下无痕按钮。
pub fn debug_toggle_incognito() {
    toggle_incognito();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_names_and_kinds() {
        assert_eq!(Tab::from_name("favorite"), Some(Tab::Fav));
        assert_eq!(Tab::from_name("sub").map(Tab::kind), Some(3));
        assert_eq!(Tab::from_name("x"), None);
    }

    #[test]
    fn later_card_uses_domain_badge_and_progress() {
        let l = LaterItem {
            title: Some("t".to_owned()),
            duration: Some(100),
            progress: Some(-1),
            is_charging: true,
            ..Default::default()
        };
        let c = card_view(&Entry::Later(l));
        assert_eq!(c.badge.as_str(), "充电专属");
        assert_eq!(c.badge_tone, 2);
        assert!(c.badge_low);
        assert_eq!(c.corner.as_str(), "已看完");
        assert!(c.show_bar);
        assert_eq!(c.meta.as_str(), "已看完");
    }

    #[test]
    fn progress_text_rounds_percent() {
        assert_eq!(progress_text(false, true, 0.624), "已观看 62%");
        assert_eq!(progress_text(true, true, 0.3), "已看完");
        assert_eq!(progress_text(false, false, 0.3), "");
    }
}
