//! 动态页①（#490，EPIC #353 模块 7）：页面骨架、类型标签与关注动态流的基础卡片。
//!
//! 对应基线 `DynamicsPage` / `DynamicsTabPage` 与 `DynamicPanel` 那一族卡片。
//! 规则都在 Rust 业务 crate 里，这里只管什么时候取、怎么摆：
//!
//! - 取数与过滤：`bili_api::dyn_feed::fetch_feed_all`（整页被滤光时自动续取），
//!   屏蔽词与带货取动态设置（#621，`Settings::dyn_filter`，每次取数现读）；
//! - 卡片模型：`bili_domain::dyn_card`；正文分段：`bili_domain::dyn_rich`；
//! - 点开去哪：`dyn_card::open_target`；时间与计数：`bili_core::display_format`。
//!
//! - **标签**：全部 / 投稿 / 番剧 / 专栏 / UP，启动时停在设置「动态展示」那一个
//!   （#621，基线 `defaultDynamicType`，默认「全部」）。
//!   各标签第一次露面才取，之后常驻。UP 标签按横条选中的人取（`host_mid`，没选过
//!   时同基线发 -1）；点横条之后的标签切换与重取见 [`apply_select`]（#492）。
//! - **横条**：`dyn_up.rs`。进动态页时取首屏，刷新时一起重取。
//! - **翻页**：`offset` 续取，空页或 `has_more == false` 即到底；首屏失败或为空
//!   先自动重试（#376）。
//! - **未读数**：入口按钮上的数字（`fetch_dyn_red`，基线 `dynCount`）。启动时与
//!   换账号时总取一次；回到首页时按设置「检查未读动态」与周期取（#621，基线
//!   `checkDynamic` / `dynamicPeriod`，默认开、5 分钟）；进动态页、刷新「全部」
//!   时清零（基线 `setDynCount()`）。
//! - **争议信息、互动行**：按动态设置「显示动态警告/争议信息」「显示动态互动
//!   内容」摆（#621），之后摆出来的卡片生效。
//! - **没登录**：不发请求，各标签显示「登录后查看关注动态」+「去登录」。
//! - **折叠**（#491）：服务端折叠的（`visible == false`）先不摆；带 `module_fold`
//!   的那条底下画折叠条，点「展开」把紧跟其后的几条摆出来（哪几条由
//!   `dyn_card::unfold_range` 定），折叠条随即消失（基线 `onUnfold`）。
//!
//! 卡片（#490 基础几种 + #491 其余）：文字、图文 / 专栏、稿件 / 合集 / 番剧 / 课程、
//! 转发、已失效、直播与直播推荐、订阅直播、活动（COMMON_SQUARE）、音频、收藏夹、
//! 被屏蔽的内容占位；附加卡（稿件 / 预约 / 充电抽奖 / 商品 / 投票 / 通用 / 赛事）、
//! 争议提示、互动行。还没支持的类型画基线的通用占位。预约按钮与投票面板的
//! 规则在 `bili_domain::dyn_attach`（投票面板宿主在 `dyn_vote.rs`）。附加卡里的
//! 链接：视频链接进视频页，其余网页交给系统浏览器（Slint 还没有内置网页页）。
//! 点赞与右上角菜单（#493）在 `dyn_menu.rs`：这里给它查卡片（[`card_for_menu`]）、
//! 改完写回（[`update_card`]）、摘掉一条（[`remove_card`]）和临时屏蔽
//! （[`temp_block`]：本次运行内，之后各标签取数都滤掉这个人，UP 标签除外）。
//! 转发开 `dyn_publish.rs` 的转发面板（#497）。
//!
//! **动态详情**（#494）在 `dyn_detail.rs`：详情页顶部那张卡借这里的第
//! [`DETAIL_TAB`] 个「标签」摆（不进标签栏，只有一行），卡片上的点击、点赞、菜单
//! 与图片回填全都照常按（标签, 行）走。点卡片（基线 `pushDynDetail`）与评论按钮
//! 进详情；在详情页里点那张卡本身，只有稿件、直播之类会跳走（基线 `isDetail`）。
//!
//! **话题页**（#496）在 `topic.rs`：话题 feed 借这里的第 [`TOPIC_TAB`] 个「标签」摆
//! （同样不进标签栏），取数、翻页、排序由 `topic.rs` 管，这里只建行
//! （[`put_cards`]）。卡片上的话题标签与话题链接进话题页。
//!
//! **空间动态 / 我的动态 / 空间搜索的动态**（#499）在 `space_dyn.rs`：分别借第
//! [`SPACE_TAB`] / [`MINE_TAB`] / [`SEARCH_TAB`] 个「标签」摆，同话题页。
//!
//! 调试：`KK_NAV=…:dyn`、`dyn-tab=n`、`dyn-open=n`、`dyn-orig=n`、`dyn-author=n`、
//! `dyn-unfold=n`、`dyn-part=n,p`（第 n 行的可点处 p，见 `DynFeed.part`）、
//! `dyn-vote=<vote_id>`（直接开投票面板）、`dyn-vote-pick=i`（点第 i 项）；
//! `KK_DYN_FIXTURE=<feed/all 响应 JSON>` 不发请求、当作已登录摆这份数据（出图用）。

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::{display_format, image_url};
use bili_domain::article;
use bili_domain::dyn_attach;
use bili_domain::dyn_card::{
    self, AdditionalType, DynAdditional, DynArchive, DynAuthor, DynCard, DynFeedFilter,
    DynFeedPage, DynFilterSettings, DynOpenKind, DynTab, DynType, MajorType,
};
use bili_domain::dyn_rich::{DynRichAction, DynRichText};
use bili_domain::dyn_up::DynUpSelect;
use bili_domain::im_list::MsgBadgeMode;
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::{Covers, Pixels};
use crate::reply_text::{self, Span};
use crate::retry::LoadError;
use crate::session::{Session, api};
use crate::slots::SlotList;
use crate::{
    AppWindow, DynAdd, DynFeed, DynGoods, DynPost, DynRow, DynSlotSet, DynTabView, FeedPhase,
    FooterPhase, ReplyPicture, ReplyTextSpan, SlotExtent,
};

/// 页号（`app.slint` 的 `page`）。
pub const DYN_PAGE: i32 = 39;

/// 五个标签，顺序同基线 `DynamicsTabType`。
const TABS: [(DynTab, &str); 5] = [
    (DynTab::All, "全部"),
    (DynTab::Video, "投稿"),
    (DynTab::Pgc, "番剧"),
    (DynTab::Article, "专栏"),
    (DynTab::Up, "UP"),
];

/// 动态详情页（#494）那张卡用的「标签」下标：排在五个标签之后，不进标签栏。
pub const DETAIL_TAB: usize = TABS.len();

/// 话题页（#496）的动态卡用的「标签」下标：排在详情之后，不进标签栏。
pub const TOPIC_TAB: usize = TABS.len() + 1;

/// UP 主空间「动态」标签、「我的动态」页、空间搜索的动态结果（#499，
/// `space_dyn.rs`）各用的「标签」下标，同样不进标签栏、不自己取数。
pub const SPACE_TAB: usize = TABS.len() + 2;
pub const MINE_TAB: usize = TABS.len() + 3;
pub const SEARCH_TAB: usize = TABS.len() + 4;

/// 动态设置（#621）：回到首页时检不检查未读、多久检查一次（分钟）。
const KEY_CHECK_UNREAD: &str = "checkDynamic";
const KEY_UNREAD_PERIOD: &str = "dynamicPeriod";
/// 启动时停在哪个标签（基线 `defaultDynamicType`，`DynamicsTabType` 下标）。
const KEY_DEFAULT_TAB: &str = "defaultDynamicType";

/// 头像、封面、配图、表情的缩略图质量。
const QUALITY: u32 = image_url::DEFAULT_QUALITY;

/// 一张卡没量过时按多高估（#938）。量到几张之后改用同池的平均值。
const ROW_ESTIMATE: f32 = 260.0;
/// 可见区上下各多摆多远：动态卡比评论高，比评论多留一些，甩快了不露白。
const ROW_OVERSCAN: f32 = 600.0;

/// 槽位分池（#938）：结构差别大的分开，复用时不用拆建卡片里的 `if`。顺序同
/// `DynSlotSet` 的字段。
const KIND_FORWARD: usize = 0;
const KIND_VIDEO: usize = 1;
const KIND_PICTURE: usize = 2;
const KIND_TEXT: usize = 3;
const KINDS: usize = 4;

fn kind_of(row: &DynRow) -> usize {
    let main = &row.main;
    if row.has_orig {
        KIND_FORWARD
    } else if main.video || main.live || main.row_kind != 0 {
        KIND_VIDEO
    } else if main.pictures.row_count() > 0 {
        KIND_PICTURE
    } else {
        KIND_TEXT
    }
}

/// 表情边长的基准：`size` 为 1 时 20 逻辑像素（基线 `emoji.size * 20.0`）。
const EMOTE_UNIT: f32 = 20.0;

/// 正文里一个可点的地方点下去干什么（`kk:N` 的 N 是 [`Tab::links`] 的下标）。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Link {
    Space(i64),
    Search(String),
    Video(String),
    /// 投票面板（投票 id）。
    Vote(i64),
    /// 图文全文（动态 id，#495）。
    Opus(String),
    /// 网页、商品、抽奖结果链接（#957）：基线 `rich_node_panel.dart` 一律
    /// `PageUtils.handleWebview`。
    Web(String),
    /// 还没迁过来的页面，提示它的名字。
    Unsupported(&'static str),
}

struct Tab {
    kind: DynTab,
    /// 这一页拿到的全部卡片（含被折叠、还没展开的）。
    cards: Vec<DynCard>,
    /// 每张卡正文里有没有被折叠的链接（点开时要用）：(本条, 原动态)。与 `cards` 对应。
    folded: Vec<(bool, bool)>,
    /// 第 r 行摆的是 `cards[row_card[r]]`（折叠的不摆）。
    row_card: Vec<usize>,
    /// 摆出来的行，界面只实例化可见区附近的几张（#938）。
    rows: Rc<SlotList<DynRow>>,
    links: Vec<Link>,
    phase: FeedPhase,
    error: String,
    footer: FooterPhase,
    footer_error: String,
    offset: Option<String>,
    end: bool,
    loading: bool,
    started: bool,
    generation: u64,
    scroll_token: i32,
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    tabs: Vec<Tab>,
    views: Rc<VecModel<DynTabView>>,
    current: usize,
    images_loading: HashSet<String>,
    last_unread: Option<Instant>,
    fixture: Option<String>,
    /// 临时屏蔽的 UP（本次运行内，重启恢复；基线 `tempBannedList`）。
    temp_banned: Vec<i64>,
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
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    // 五个标签之后多一个给动态详情（`DETAIL_TAB`）、一个给话题页
    // （`TOPIC_TAB`）、三个给空间动态那几处（`SPACE_TAB` 等），它们从不自己取数。
    let kinds: Vec<DynTab> = TABS
        .iter()
        .map(|&(kind, _)| kind)
        .chain([DynTab::All; 5])
        .collect();
    let extents = Rc::new(VecModel::from(vec![SlotExtent::default(); kinds.len()]));
    let lists: Vec<Rc<SlotList<DynRow>>> = (0..kinds.len())
        .map(|i| {
            let extents = extents.clone();
            Rc::new(SlotList::new(
                virtual_list::Config::measured(ROW_ESTIMATE, ROW_OVERSCAN),
                KINDS,
                kind_of,
                move |extent| extents.set_row_data(i, extent),
            ))
        })
        .collect();
    let tabs: Vec<Tab> = kinds
        .into_iter()
        .zip(&lists)
        .map(|(kind, list)| Tab {
            kind,
            cards: Vec::new(),
            folded: Vec::new(),
            row_card: Vec::new(),
            rows: list.clone(),
            links: Vec::new(),
            phase: FeedPhase::Loading,
            error: String::new(),
            footer: FooterPhase::Idle,
            footer_error: String::new(),
            offset: None,
            end: false,
            loading: false,
            started: false,
            generation: 0,
            scroll_token: 0,
        })
        .collect();
    let views = Rc::new(VecModel::from(
        tabs.iter()
            .zip(TABS)
            .map(|(t, (_, label))| DynTabView {
                label: label.into(),
                phase: FeedPhase::Loading,
                error: SharedString::default(),
                footer: FooterPhase::Idle,
                footer_error: SharedString::default(),
                items: t.rows.source(),
                scroll_token: 0,
                refreshing: false,
            })
            .collect::<Vec<_>>(),
    ));
    let ui = app.global::<DynFeed>();
    ui.set_tabs(views.clone().into());
    ui.set_slot_extents(extents.into());
    ui.set_slot_sets(
        Rc::new(VecModel::from(
            lists
                .iter()
                .map(|l| DynSlotSet {
                    forward_rows: l.rows(KIND_FORWARD),
                    forward_spots: l.spots(KIND_FORWARD),
                    video_rows: l.rows(KIND_VIDEO),
                    video_spots: l.spots(KIND_VIDEO),
                    picture_rows: l.rows(KIND_PICTURE),
                    picture_spots: l.spots(KIND_PICTURE),
                    text_rows: l.rows(KIND_TEXT),
                    text_spots: l.spots(KIND_TEXT),
                })
                .collect::<Vec<_>>(),
        ))
        .into(),
    );
    // 这两个不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    let pick = move |t: i32| usize::try_from(t).ok().and_then(|t| lists.get(t).cloned());
    let pick = Rc::new(pick);
    ui.on_arrange({
        let pick = pick.clone();
        move |t, view, fresh| pick(t).map_or(0., |l| l.arrange(&view, fresh))
    });
    ui.on_sized(move |t, sized, fresh| {
        if let Some(l) = pick(t) {
            l.sized(&sized, fresh);
        }
    });
    ui.set_tab_labels(
        Rc::new(VecModel::from(
            TABS.map(|(_, label)| SharedString::from(label)).to_vec(),
        ))
        .into(),
    );
    ui.on_opened(opened);
    ui.on_select(|i| select(usize::try_from(i).unwrap_or(0)));
    ui.on_refresh(|i| refresh(usize::try_from(i).unwrap_or(0)));
    ui.on_retry(|i| match usize::try_from(i).unwrap_or(0) {
        TOPIC_TAB => crate::topic::retry(),
        i => retry(i),
    });
    ui.on_load_more(|i| match usize::try_from(i).unwrap_or(0) {
        TOPIC_TAB => crate::topic::more(),
        i => load(i, false),
    });
    ui.on_open(open);
    ui.on_open_author(open_author);
    ui.on_open_topic(open_topic);
    ui.on_link(|t, url| link(t, url.as_str()));
    ui.on_part(part);
    ui.on_unfold(unfold);
    ui.on_action(|t, i, which| match which {
        0 => {
            if let Some((tab, _, card)) = card_for_menu(t, i) {
                crate::dyn_publish::open_repost(&card, tab);
            }
        }
        1 => open_detail(t, i, false, true),
        _ => crate::dyn_menu::like(t, i),
    });
    ui.on_more(crate::dyn_menu::open);
    // 桌面右栏「快捷入口」（#702）：「我参与的」进话题推荐，「动态设置」进
    // 设置的动态分类。
    ui.on_topics(crate::topic::open_rcmd);
    ui.on_dyn_settings(|| crate::settings::open_category(crate::settings::DYNAMICS_CATEGORY));
    ui.on_login(|| {
        if let Some(app) = window() {
            app.invoke_open_page(crate::login::LOGIN_PAGE);
        }
    });
    let fixture = std::env::var("KK_DYN_FIXTURE")
        .ok()
        .and_then(|p| std::fs::read_to_string(p).ok());
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        tabs,
        views,
        current: 0,
        images_loading: HashSet::new(),
        last_unread: None,
        fixture,
        temp_banned: Vec::new(),
    }));
    let first = crate::store::current_settings().int(KEY_DEFAULT_TAB);
    if let Ok(i) = usize::try_from(first)
        && i < TABS.len()
    {
        with_state(|s| s.current = i);
        ui.set_current(i32::try_from(i).unwrap_or(0));
    }
    publish_login();
    publish_badge_mode();
    fetch_unread(true);
}

/// 入口按钮上的未读标记怎么画（设置「动态未读标记」，#622）：0 不画、1 画点、
/// 2 画数字。
fn publish_badge_mode() {
    let mode = match crate::store::current_settings().dynamic_badge_mode() {
        MsgBadgeMode::Hidden => 0,
        MsgBadgeMode::Point => 1,
        MsgBadgeMode::Number => 2,
    };
    if let Some(app) = window() {
        app.global::<DynFeed>().set_badge_mode(mode);
    }
}

/// 设置「动态未读标记」改了（#622）：按新模式画；不是「隐藏」就立刻取一次
/// （基线 `_setDynBadge` → `getUnreadDynamic`）。
pub fn badge_mode_changed() {
    publish_badge_mode();
    fetch_unread(true);
}

fn logged_in(s: &State) -> bool {
    s.fixture.is_some() || s.session.main_account().is_some()
}

fn publish_login() {
    with_state(|s| {
        let on = logged_in(s);
        if let Some(app) = s.window.upgrade() {
            app.global::<DynFeed>().set_logged_in(on);
        }
    });
}

fn set_unread(n: i64) {
    if let Some(app) = window() {
        app.global::<DynFeed>()
            .set_unread(i32::try_from(n.max(0)).unwrap_or(i32::MAX));
    }
}

/// 回到首页时由 `nav` 调：设置「检查未读动态」开着、离上次过了一个周期才取
/// （基线 `checkUnreadDynamic`）。
pub fn check_unread() {
    fetch_unread(false);
}

/// 取一次动态未读数。`force`：启动与换账号时不看开关与周期（基线
/// `getUnreadDynamic`）。
fn fetch_unread(force: bool) {
    let settings = crate::store::current_settings();
    let period = Duration::from_secs(
        u64::try_from(settings.int(KEY_UNREAD_PERIOD))
            .unwrap_or(0)
            .saturating_mul(60),
    );
    let check = settings.bool(KEY_CHECK_UNREAD);
    // 「动态未读标记」为隐藏时不取（基线 `checkUnreadDynamic` 与 `onLoad`、
    // `_setDynBadge` 都先看它，#622）。
    if settings.dynamic_badge_mode() == MsgBadgeMode::Hidden {
        return;
    }
    let job = with_state(|s| {
        s.session.main_account()?;
        if !force && (!check || s.last_unread.is_some_and(|t| t.elapsed() < period)) {
            return None;
        }
        s.last_unread = Some(Instant::now());
        Some((s.rt.clone(), s.session.clone()))
    })
    .flatten();
    let Some((rt, session)) = job else { return };
    rt.spawn(async move {
        let anon = session.get().await;
        let ctx = session.grpc_context(&anon);
        let transport = ReqwestTransport::new(TransportConfig::default());
        match bili_api::dynamic::fetch_dyn_red(&transport, &ctx).await {
            Ok(u) => {
                let _ = slint::invoke_from_event_loop(move || set_unread(u.count));
            }
            Err(e) => eprintln!("[dyn] 动态未读数：{}", e.detail()),
        }
    });
}

/// 登录、登出、换主账号之后调（`mine::account_changed`）：清空各标签，正开着
/// 就按新账号重取。
pub fn account_changed() {
    let showing = window().is_some_and(|app| app.get_page() == DYN_PAGE);
    crate::dyn_up::account_changed();
    let current = with_state(|s| {
        // 详情页那张卡不动（它跟着详情页走）。
        for (i, t) in s.tabs.iter_mut().enumerate().take(TABS.len()) {
            t.generation += 1;
            t.started = false;
            t.loading = false;
            t.cards.clear();
            t.folded.clear();
            t.row_card.clear();
            t.links.clear();
            t.rows.set_vec(Vec::new());
            t.phase = FeedPhase::Loading;
            t.footer = FooterPhase::Idle;
            t.scroll_token = t.scroll_token.wrapping_add(1);
            publish_tab(&s.views, i, t);
        }
        s.last_unread = None;
        s.current
    });
    set_unread(0);
    publish_login();
    fetch_unread(true);
    if showing && let Some(i) = current {
        crate::dyn_up::ensure_started();
        load(i, true);
    }
}

/// 进动态页（基线切到动态页时 `setDynCount()`）。
fn opened() {
    set_unread(0);
    crate::dyn_up::ensure_started();
    let i = with_state(|s| s.current).unwrap_or(0);
    ensure_started(i);
}

fn ensure_started(i: usize) {
    let fresh = with_state(|s| s.tabs.get(i).is_some_and(|t| !t.started)).unwrap_or(false);
    if fresh {
        load(i, true);
    }
}

/// 点标签：切过去；点当前标签回到顶部（基线 `animateToTop`）。
fn select(i: usize) {
    if i >= TABS.len() {
        return;
    }
    let same = with_state(|s| {
        let same = s.current == i;
        s.current = i;
        if same && let Some(t) = s.tabs.get_mut(i) {
            t.scroll_token = t.scroll_token.wrapping_add(1);
            publish_tab(&s.views, i, t);
        }
        same
    })
    .unwrap_or(false);
    if let Some(app) = window() {
        app.global::<DynFeed>()
            .set_current(i32::try_from(i).unwrap_or(0));
    }
    if !same {
        ensure_started(i);
    }
}

/// F5 / ⌘R（基线下拉刷新）。刷新「全部」时清掉未读数；横条一起从首屏重取
/// （基线 `DynamicsController.onRefresh`）。
fn refresh(i: usize) {
    if i == 0 {
        set_unread(0);
    }
    crate::dyn_up::refresh();
    load(i, true);
}

/// 清空第 i 个标签、回顶、从头取（基线 `DynamicsTabController.onReload`）。
fn reload(i: usize) {
    with_state(|s| {
        let Some(t) = s.tabs.get_mut(i) else { return };
        t.generation += 1;
        t.loading = false;
        t.cards.clear();
        t.folded.clear();
        t.row_card.clear();
        t.links.clear();
        t.rows.set_vec(Vec::new());
        t.phase = FeedPhase::Loading;
        t.footer = FooterPhase::Idle;
        t.scroll_token = t.scroll_token.wrapping_add(1);
        publish_tab(&s.views, i, t);
    });
    load(i, true);
}

/// 点了横条里的一项之后（`dyn_up::select_up` 的决定）：切标签、按需重取。
pub fn apply_select(sel: &DynUpSelect) {
    let up = TABS.iter().position(|&(k, _)| k == DynTab::Up).unwrap_or(0);
    let target = TABS.iter().position(|&(k, _)| k == sel.tab).unwrap_or(0);
    if sel.reload_up {
        reload(up);
    }
    with_state(|s| s.current = target);
    if let Some(app) = window() {
        app.global::<DynFeed>()
            .set_current(i32::try_from(target).unwrap_or(0));
    }
    if sel.refresh_panel {
        crate::dyn_up::refresh();
    }
    if sel.reload_tab {
        reload(target);
    } else {
        ensure_started(target);
    }
}

fn retry(i: usize) {
    let fresh = with_state(|s| {
        let t = s.tabs.get_mut(i)?;
        if t.cards.is_empty() {
            Some(true)
        } else {
            t.footer = FooterPhase::Idle;
            Some(false)
        }
    })
    .flatten()
    .unwrap_or(true);
    load(i, fresh);
}

struct Job {
    tab: DynTab,
    host_mid: Option<i64>,
    offset: Option<String>,
    generation: u64,
    rt: Handle,
    session: Arc<Session>,
    fixture: Option<String>,
    temp_banned: Vec<i64>,
}

fn load(i: usize, fresh: bool) {
    let job = with_state(|s| {
        let logged = logged_in(s);
        let (rt, session, fixture) = (s.rt.clone(), s.session.clone(), s.fixture.clone());
        let temp_banned = s.temp_banned.clone();
        let t = s.tabs.get_mut(i)?;
        t.started = true;
        if !logged {
            // 不发请求；界面按 `logged-in` 摆登录入口。
            t.phase = FeedPhase::Ready;
            publish_tab(&s.views, i, t);
            return None;
        }
        if fresh {
            t.generation += 1;
            t.offset = None;
            t.end = false;
            t.footer = FooterPhase::Idle;
        } else if t.loading || t.end || t.phase != FeedPhase::Ready || t.footer != FooterPhase::Idle
        {
            return None;
        } else {
            t.footer = FooterPhase::Loading;
        }
        t.loading = true;
        publish_tab(&s.views, i, t);
        Some(Job {
            tab: t.kind,
            host_mid: (t.kind == DynTab::Up).then(crate::dyn_up::host_mid),
            offset: t.offset.clone(),
            generation: t.generation,
            rt,
            session,
            fixture,
            temp_banned,
        })
    })
    .flatten();
    let Some(job) = job else { return };
    let Job {
        tab,
        host_mid,
        offset,
        generation,
        rt,
        session,
        fixture,
        temp_banned,
    } = job;
    let first = offset.is_none();
    rt.spawn(async move {
        let sess = &session;
        let (offset, fixture, banned) = (&offset, &fixture, &temp_banned);
        let result = crate::retry::auto_retry(
            "关注动态",
            first,
            |p: &DynFeedPage| p.items.is_empty(),
            || async move {
                let filter = crate::store::current_settings().dyn_filter(banned.clone());
                fetch(
                    sess,
                    tab,
                    host_mid,
                    offset.clone(),
                    fixture.as_deref(),
                    &filter,
                )
                .await
            },
        )
        .await;
        let _ = slint::invoke_from_event_loop(move || loaded(i, generation, fresh, result));
    });
}

/// 取一页（基线 `RustDynamic.followFeed`）：Web 接口，主账号的 cookie。
async fn fetch(
    session: &Session,
    tab: DynTab,
    host_mid: Option<i64>,
    offset: Option<String>,
    fixture: Option<&str>,
    settings: &DynFilterSettings,
) -> Result<DynFeedPage, LoadError> {
    // 屏蔽词与带货取动态设置（#621，调用方现读），临时屏蔽来自卡片菜单（#493）。
    let filter = DynFeedFilter::compile(settings, tab)?;
    if let Some(body) = fixture {
        // 调试数据只有一页。
        if offset.is_some() {
            return Ok(DynFeedPage::default());
        }
        let page = bili_api::dyn_feed::parse_feed_all(body)?;
        let (items, _) = filter.apply(page.items, page.has_more);
        return Ok(DynFeedPage {
            items,
            has_more: Some(false),
            ..page
        });
    }
    let anon = session.get().await;
    let ctx = session.context(&anon, api::FOLLOW_DYNAMIC);
    let transport = ReqwestTransport::new(TransportConfig::default());
    let raw = bili_api::dyn_feed::fetch_feed_all(&transport, &ctx, tab, host_mid, offset, &filter)
        .await?;
    Ok(raw.page)
}

fn loaded(i: usize, generation: u64, fresh: bool, result: Result<DynFeedPage, LoadError>) {
    with_state(|s| {
        let Some(t) = s.tabs.get_mut(i) else { return };
        if t.generation != generation {
            return;
        }
        t.loading = false;
        let from = match result {
            Ok(page) => {
                if fresh {
                    t.cards.clear();
                    t.folded.clear();
                    t.row_card.clear();
                    t.links.clear();
                    t.rows.set_vec(Vec::new());
                    t.scroll_token = t.scroll_token.wrapping_add(1);
                }
                let from = t.rows.row_count();
                let raw_empty = page.items.is_empty();
                let (now, offset) = clock();
                let mut rows = Vec::new();
                for card in page.items {
                    // 折叠的先不摆，展开时再建行（`unfold`）。
                    if card.is_hidden() {
                        t.folded.push((false, false));
                    } else {
                        let (row, folded) = row(&s.covers, t, &card, now, offset);
                        rows.push(row);
                        t.row_card.push(t.cards.len());
                        t.folded.push(folded);
                    }
                    t.cards.push(card);
                }
                t.rows.extend(rows);
                t.end = raw_empty || page.has_more == Some(false);
                t.offset = page.offset;
                t.phase = FeedPhase::Ready;
                t.error.clear();
                t.footer = if t.end {
                    FooterPhase::End
                } else {
                    FooterPhase::Idle
                };
                Some(from)
            }
            Err(e) => {
                if fresh || t.cards.is_empty() {
                    t.phase = FeedPhase::Error;
                    t.error = e.message;
                } else {
                    t.footer = FooterPhase::Error;
                    t.footer_error = e.message;
                }
                None
            }
        };
        publish_tab(&s.views, i, t);
        if let Some(from) = from {
            let end = t.rows.row_count();
            load_images(s, i, from..end);
        }
    });
}

fn publish_tab(views: &VecModel<DynTabView>, i: usize, t: &Tab) {
    let Some(mut v) = views.row_data(i) else {
        return;
    };
    // 首屏还在取（含自动重试）时整页骨架。
    v.phase = if t.loading && t.cards.is_empty() {
        FeedPhase::Loading
    } else {
        t.phase
    };
    v.error = t.error.as_str().into();
    v.footer = t.footer;
    v.footer_error = t.footer_error.as_str().into();
    v.scroll_token = t.scroll_token;
    v.refreshing = t.loading && t.footer != FooterPhase::Loading;
    views.set_row_data(i, v);
}

fn clock() -> (i64, i64) {
    let now = chrono::Local::now();
    (now.timestamp(), i64::from(now.offset().local_minus_utc()))
}

// ─────────────────────────── 卡片 → 行 ───────────────────────────

/// 一条动态 → 一行；顺带返回正文里有没有被折叠的链接 (本条, 原动态)。
fn row(covers: &Covers, t: &mut Tab, card: &DynCard, now: i64, off: i64) -> (DynRow, (bool, bool)) {
    let settings = crate::store::current_settings();
    let (mut main, main_folded) = post(covers, t, card, false, now, off);
    // 动态设置「显示动态警告/争议信息」（基线 `showDynDispute`，默认关）。
    if !settings.bool("showDynDispute") {
        main.dispute = SharedString::new();
    }
    let (has_orig, orig, orig_folded) = if card.kind == DynType::Forward {
        match card.orig.as_deref() {
            Some(o) => {
                let (p, f) = post(covers, t, o, true, now, off);
                (true, p, f)
            }
            None => (
                true,
                DynPost {
                    none_tips: "已失效".into(),
                    ..DynPost::default()
                },
                false,
            ),
        }
    } else {
        (false, DynPost::default(), false)
    };
    let stat = card.stat.as_ref();
    let count = |c: Option<&dyn_card::DynCount>, label: &str| -> SharedString {
        c.and_then(|c| c.count)
            .map_or_else(|| label.to_owned(), display_format::count)
            .into()
    };
    // 互动行（基线 `dynInteraction`）：只摆文字。
    // 动态设置「显示动态互动内容」（基线 `showDynInteraction`）。
    let show_interaction = settings.bool("showDynInteraction");
    let interaction: Vec<SharedString> = card
        .interaction
        .iter()
        .filter(|_| show_interaction)
        .filter_map(|x| x.desc.as_ref()?.text.clone())
        .filter(|t| !t.is_empty())
        .map(SharedString::from)
        .collect();
    // 折叠条（基线 `_buildFoldItem`）：文字缺省「展开」。
    let (fold, fold_faces) = match &card.fold {
        Some(f) => (
            f.statement
                .clone()
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| "展开".to_owned()),
            f.users
                .iter()
                .map(|u| picture(covers, u.face.as_deref(), None, None))
                .collect(),
        ),
        None => (String::new(), Vec::new()),
    };
    (
        DynRow {
            main,
            has_orig,
            orig,
            forward: count(stat.and_then(|s| s.forward.as_ref()), "转发"),
            comment: count(stat.and_then(|s| s.comment.as_ref()), "评论"),
            like: count(stat.and_then(|s| s.like.as_ref()), "点赞"),
            liked: stat
                .and_then(|s| s.like.as_ref())
                .and_then(|l| l.status)
                .unwrap_or(false),
            interaction: ModelRc::new(VecModel::from(interaction)),
            fold: fold.into(),
            fold_faces: ModelRc::new(VecModel::from(fold_faces)),
        },
        (main_folded, orig_folded),
    )
}

fn thumb(url: Option<&str>) -> String {
    url.filter(|u| !u.is_empty())
        .map(|u| image_url::thumbnail(u, QUALITY))
        .unwrap_or_default()
}

fn media_thumb(url: Option<&str>) -> String {
    url.filter(|u| !u.is_empty())
        .map(|u| image_url::animated_thumbnail(u, QUALITY))
        .unwrap_or_default()
}

/// 作者行的挂件与装扮卡（#520，基线 `PendantAvatar` / `AuthorPanel`）。
#[derive(Debug, Default, PartialEq)]
struct Decor {
    pendant_url: String,
    deco_url: String,
    /// 基线 `decorate != null` 就摆；这里卡片图和编号都没有时不摆（摆了也是空的）。
    has_deco: bool,
    fan_number: String,
    /// 基线 `ColourUtils.parseColor`（`#rrggbb`，不透明）。
    fan_color: Option<slint::Color>,
}

fn decor(a: &DynAuthor) -> Decor {
    let deco_url = media_thumb(a.decorate_card_url.as_deref());
    let fan_number = a.decorate_fan_number.clone().unwrap_or_default();
    Decor {
        pendant_url: media_thumb(a.pendant_image.as_deref()),
        has_deco: !deco_url.is_empty() || !fan_number.is_empty(),
        deco_url,
        fan_number,
        fan_color: a
            .decorate_fan_color
            .as_deref()
            .and_then(article::parse_hex_color)
            .map(slint::Color::from_argb_encoded),
    }
}

/// 一层（本条或原动态）→ [`DynPost`]。`orig`：转发里的原动态（作者写成
/// 「@昵称」、时间不带动作，基线 `_forwardAuthor`）。
fn post(
    covers: &Covers,
    t: &mut Tab,
    card: &DynCard,
    orig: bool,
    now: i64,
    off: i64,
) -> (DynPost, bool) {
    let mut p = DynPost::default();
    if let Some(a) = &card.author {
        let name = a.name.clone().unwrap_or_default();
        let normal = a.author_type.as_deref() == Some("AUTHOR_TYPE_NORMAL");
        p.name = if orig && normal {
            format!("@{name}")
        } else {
            name
        }
        .into();
        p.face_url = thumb(a.face.as_deref()).into();
        p.face = cached(covers, &p.face_url);
        p.vip = a.vip_status.unwrap_or(0) > 0 && a.vip_type == Some(2);
        let time = a
            .pub_ts
            .map(|ts| display_format::relative_date(ts, now, off))
            .or_else(|| a.pub_time.clone())
            .unwrap_or_default();
        p.meta = match (&a.pub_action, orig) {
            (Some(action), false) if !time.is_empty() => format!("{time} {action}"),
            _ => time,
        }
        .into();
        if !orig {
            p.badge = a.badge_text.clone().unwrap_or_default().into();
            let d = decor(a);
            p.pendant_url = d.pendant_url.into();
            p.pendant = cached(covers, &p.pendant_url);
            p.deco_url = d.deco_url.into();
            p.deco = cached(covers, &p.deco_url);
            p.has_deco = d.has_deco;
            p.fan_number = d.fan_number.into();
            if let Some(c) = d.fan_color {
                p.fan_color = c;
                p.fan_colored = true;
            }
        }
    }
    if !orig {
        p.tag = card
            .tag
            .clone()
            .filter(|t| !t.is_empty())
            .unwrap_or_default()
            .into();
        p.dispute = card
            .dispute
            .as_ref()
            .and_then(|d| d.title.clone())
            .unwrap_or_default()
            .into();
    }
    let content = card.content.as_ref();
    let major = content.and_then(|c| c.major.as_ref());
    // 基线 `noneWidget`：主体是 NONE（原动态已删除等）时只摆这一行。
    if major.is_some_and(|m| m.kind == MajorType::None) || card.kind == DynType::None {
        p.none_tips = major
            .and_then(|m| m.none_tips.clone())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "已失效".to_owned())
            .into();
        return (p, false);
    }
    p.topic = content
        .and_then(|c| c.topic.as_ref())
        .and_then(|t| t.name.clone())
        .unwrap_or_default()
        .into();
    let rich = card.rich_text();
    let folded = rich.as_ref().is_some_and(|r| r.link_folded);
    let mut pics = Vec::new();
    if let Some(rich) = rich {
        p.has_text = !rich.segments.is_empty();
        pics.extend(
            rich.pics
                .iter()
                .map(|i| picture(covers, i.src.as_deref(), i.width, i.height)),
        );
        p.text = text_model(covers, spans(t, &rich));
    }
    if let Some(opus) = major.and_then(|m| m.opus.as_ref()) {
        pics.extend(
            opus.pics
                .iter()
                .map(|i| picture(covers, i.url.as_deref(), i.width, i.height)),
        );
    }
    p.pictures = ModelRc::new(VecModel::from(pics));
    match card.kind {
        DynType::Word | DynType::Draw | DynType::Article | DynType::Forward => {}
        DynType::Av
        | DynType::UgcSeason
        | DynType::Pgc
        | DynType::PgcUnion
        | DynType::CoursesSeason => {
            if let Some(arc) = archive(card) {
                video(covers, &mut p, arc);
            }
        }
        // 直播推荐（基线 `liveRcmdPanel`）；没有数据时什么也不画。
        DynType::LiveRcmd => {
            if let Some(l) = major.and_then(|m| m.live_rcmd.as_ref()) {
                live(covers, &mut p, l);
            }
        }
        // 订阅里的直播（基线 `livePanelSub`，只认 `MAJOR_TYPE_SUBSCRIPTION_NEW`）。
        DynType::SubscriptionNew if major.is_some_and(|m| m.kind == MajorType::SubscriptionNew) => {
            if let Some(l) = major.and_then(|m| m.subscription_live.as_ref()) {
                live(covers, &mut p, l);
            }
        }
        // 老式直播卡（基线 `livePanel`）：120×75 封面、标题、`desc_first`、右侧状态。
        DynType::Live => {
            if let Some(l) = major.and_then(|m| m.live.as_ref()) {
                p.row_kind = 1;
                p.row_cover_url = thumb(l.cover.as_deref()).into();
                p.row_cover = cached(covers, &p.row_cover_url);
                p.row_title = l.title.clone().unwrap_or_default().into();
                p.row_desc = l.desc_first.clone().unwrap_or_default().into();
                p.row_badge = l.badge.clone().unwrap_or_default().into();
                p.row_badge_accent = l.live_state == Some(1);
            }
        }
        // 活动（基线 `DYNAMIC_TYPE_COMMON_SQUARE`）：`common`，没有再看 `upower_common`。
        DynType::CommonSquare => {
            if let Some(c) = major.and_then(|m| m.common.as_ref().or(m.upower_common.as_ref())) {
                p.mini = true;
                p.mini_cover_url = thumb(c.cover.as_deref()).into();
                p.mini_cover = cached(covers, &p.mini_cover_url);
                p.mini_title = format!(
                    "{}{}",
                    c.title_prefix.as_deref().unwrap_or_default(),
                    c.title.as_deref().unwrap_or_default()
                )
                .into();
                p.mini_desc = c.desc.clone().unwrap_or_default().into();
            }
        }
        // 音频（基线 `DYNAMIC_TYPE_MUSIC`）：点了进音频页（#654）。
        DynType::Music => {
            if let Some(m) = major.and_then(|m| m.music.as_ref()) {
                p.mini = true;
                p.mini_cover_url = thumb(m.cover.as_deref()).into();
                p.mini_cover = cached(covers, &p.mini_cover_url);
                p.mini_title = m.title.clone().unwrap_or_default().into();
                p.mini_desc = m.label.clone().unwrap_or_default().into();
            }
        }
        // 收藏夹（基线 `DYNAMIC_TYPE_MEDIALIST`）：180×110 封面带角标、粗体标题、副标题。
        DynType::Medialist => {
            if let Some(m) = major.and_then(|m| m.medialist.as_ref()) {
                p.row_kind = 2;
                p.row_cover_url = thumb(m.cover.as_deref()).into();
                p.row_cover = cached(covers, &p.row_cover_url);
                p.row_title = m.title.clone().unwrap_or_default().into();
                p.row_desc = m.sub_title.clone().unwrap_or_default().into();
                p.row_badge = m.badge.clone().unwrap_or_default().into();
            }
        }
        _ => {
            // 基线 `module` 的 default 分支文案。
            p.placeholder = format!(
                "暂未支持的类型: \n{}\n{}",
                card.id_str.as_deref().unwrap_or_default(),
                card.type_name.as_deref().unwrap_or_default()
            )
            .into();
        }
    }
    // 被屏蔽的内容（基线 `blockedItem`，不看动态类型）。
    if let Some(b) = major.and_then(|m| m.blocked.as_ref()) {
        p.blocked = true;
        p.blocked_title = b.title.clone().unwrap_or_default().into();
        p.blocked_hint = b.hint_message.clone().unwrap_or_default().into();
        p.blocked_button = b.button_text.clone().unwrap_or_default().into();
    }
    if let Some(a) = content.and_then(|c| c.additional.as_ref()) {
        p.add = additional(covers, a);
    }
    (p, folded)
}

fn live(covers: &Covers, p: &mut DynPost, l: &dyn_card::DynLivePlay) {
    p.live = true;
    p.live_cover_url = thumb(l.cover.as_deref()).into();
    p.live_cover = cached(covers, &p.live_cover_url);
    p.live_title = l.title.clone().unwrap_or_default().into();
    p.live_area = l.area_name.clone().unwrap_or_default().into();
    p.live_watched = l.watched_text.clone().unwrap_or_default().into();
    p.live_on = l.live_status == Some(1);
}

fn text(v: Option<&String>) -> SharedString {
    v.map(String::as_str).unwrap_or_default().into()
}

/// 附加卡（基线 `addWidget`）。显不显示、预约按钮写什么由 `dyn_attach` 定。
fn additional(covers: &Covers, a: &DynAdditional) -> DynAdd {
    let mut d = DynAdd::default();
    let cover = |d: &mut DynAdd, url: Option<&str>| {
        d.cover_url = thumb(url).into();
        d.cover = cached(covers, &d.cover_url);
    };
    match a.kind {
        AdditionalType::Ugc => {
            if let Some(u) = &a.ugc {
                d.kind = 1;
                d.title = text(u.title.as_ref());
                d.desc = text(u.desc_second.as_ref());
                cover(&mut d, u.cover.as_deref());
            }
        }
        AdditionalType::Reserve => {
            if let Some(r) = a.reserve.as_ref().filter(|r| r.shown()) {
                d.kind = 2;
                d.title = text(r.title.as_ref());
                // 基线：desc1，再隔四个空格接 desc2。
                let mut desc = r
                    .desc1
                    .clone()
                    .filter(|t| !t.is_empty())
                    .unwrap_or_default();
                if let Some(d2) = r.desc2.as_deref().filter(|t| !t.is_empty()) {
                    desc.push_str("    ");
                    desc.push_str(d2);
                }
                d.desc = desc.into();
                d.gift = text(r.desc3.as_ref().filter(|t| !t.is_empty()));
                if let Some(b) = r.button() {
                    d.button = b.label.into();
                    d.button_enabled = b.enabled;
                    d.button_dim = b.reserved && !b.can_jump;
                }
            }
        }
        AdditionalType::UpowerLottery => {
            if let Some(u) = &a.upower_lottery {
                d.kind = 3;
                d.title = text(u.title.as_ref());
                d.desc = text(u.hint.as_ref());
                d.gift = text(u.desc.as_ref().filter(|t| !t.is_empty()));
                d.button = text(u.button_text.as_ref());
                d.button_enabled = true;
            }
        }
        AdditionalType::Goods => {
            if !a.goods.is_empty() {
                d.kind = 4;
                let goods: Vec<DynGoods> = a
                    .goods
                    .iter()
                    .map(|g| {
                        let url: SharedString = thumb(g.cover.as_deref()).into();
                        DynGoods {
                            name: text(g.name.as_ref()),
                            price: text(g.price.as_ref()),
                            cover: cached(covers, &url),
                            cover_url: url,
                            button: text(g.jump_desc.as_ref()),
                        }
                    })
                    .collect();
                d.goods = ModelRc::new(VecModel::from(goods));
            }
        }
        AdditionalType::Vote => {
            if let Some(v) = &a.vote {
                d.kind = 5;
                d.title = text(v.title.as_ref());
                d.desc = format!(
                    "{}{}",
                    display_format::count(v.join_num.unwrap_or(0)),
                    dyn_attach::VOTE_JOIN_SUFFIX
                )
                .into();
                d.button = "参与".into();
                d.button_enabled = true;
            }
        }
        AdditionalType::Common => {
            if let Some(c) = &a.common {
                d.kind = 6;
                d.title = text(c.title.as_ref());
                d.desc = text(c.desc1.as_ref());
                d.desc2 = text(c.desc2.as_ref());
                cover(&mut d, c.cover.as_deref());
                d.button = text(c.button_text.as_ref());
                d.button_enabled = true;
            }
        }
        AdditionalType::Match => {
            if let Some(m) = &a.match_card {
                d.kind = 7;
                d.title = text(m.title.as_ref());
                d.desc = text(m.sub_title.as_ref());
                d.left_name = text(m.left_team.as_ref());
                d.left_pic_url = thumb(m.left_pic.as_deref()).into();
                d.left_pic = cached(covers, &d.left_pic_url);
                d.right_name = text(m.right_team.as_ref());
                d.right_pic_url = thumb(m.right_pic.as_deref()).into();
                d.right_pic = cached(covers, &d.right_pic_url);
                d.center_top = text(m.center_top.as_ref());
                d.center_bottom = text(m.center_bottom.as_ref());
                d.button = text(m.button_text.as_ref().filter(|t| !t.is_empty()));
                d.button_enabled = true;
            }
        }
        AdditionalType::Unknown => {}
    }
    d
}

/// 稿件类卡片用哪一份（基线 `videoSeasonWidget` 的 switch）。
fn archive(card: &DynCard) -> Option<&DynArchive> {
    let major = card.content.as_ref()?.major.as_ref()?;
    match card.kind {
        DynType::Av => major.archive.as_ref(),
        DynType::UgcSeason => major.ugc_season.as_ref(),
        DynType::Pgc | DynType::PgcUnion => major.pgc.as_ref(),
        DynType::CoursesSeason => major.courses.as_ref(),
        _ => None,
    }
}

fn video(covers: &Covers, p: &mut DynPost, arc: &DynArchive) {
    p.video = true;
    p.video_cover_url = thumb(arc.cover.as_deref()).into();
    p.video_cover = cached(covers, &p.video_cover_url);
    p.video_title = arc.title.clone().unwrap_or_default().into();
    p.video_badge = arc.badge.clone().unwrap_or_default().into();
    p.video_duration = arc.duration_text.clone().unwrap_or_default().into();
    // 接口给的已是「12.3万」这样的字，原样摆（基线 `numFormat` 对字符串不改）。
    p.video_stat = match (&arc.play, &arc.danmaku) {
        (None, None) => String::new(),
        (play, dm) => format!(
            "{}播放 · {}弹幕",
            play.as_deref().unwrap_or("0"),
            dm.as_deref().unwrap_or("0")
        ),
    }
    .into();
}

fn picture(covers: &Covers, url: Option<&str>, w: Option<i64>, h: Option<i64>) -> ReplyPicture {
    let url: SharedString = media_thumb(url).into();
    // 图床给的宽高缺失或为 0 时按 1（同基线 `ImageModel`）。
    #[allow(clippy::cast_precision_loss)]
    let dim = |v: Option<i64>| v.filter(|&v| v > 0).map_or(1.0, |v| v as f32);
    ReplyPicture {
        image: cached(covers, &url),
        gif: bili_core::image_url::is_gif(&url),
        url,
        w: dim(w),
        h: dim(h),
    }
}

fn cached(covers: &Covers, url: &str) -> Image {
    if url.is_empty() {
        return Image::default();
    }
    covers
        .cached(url)
        .map(Image::from_rgba8)
        .unwrap_or_default()
}

fn text_model(covers: &Covers, spans: Vec<Span>) -> ModelRc<ReplyTextSpan> {
    reply_text::model_with_images(spans, |url| covers.cached(url).map(Image::from_rgba8))
}

/// 正文片段 → 排版片段；可点的记进 `t.links`，用 `kk:N` 指过去。
fn spans(t: &mut Tab, rich: &DynRichText) -> Vec<Span> {
    let mut out = Vec::new();
    for seg in &rich.segments {
        if let Some(e) = &seg.emoji
            && let Some(url) = e.url.as_deref().filter(|u| !u.is_empty())
        {
            #[allow(clippy::cast_possible_truncation)]
            let size = EMOTE_UNIT * e.size.max(0.0) as f32;
            out.push(Span::emote(
                image_url::animated_thumbnail(url, QUALITY),
                size,
            ));
            continue;
        }
        let target = match &seg.action {
            DynRichAction::None => None,
            DynRichAction::Space(mid) => Some(Link::Space(*mid)),
            DynRichAction::Search(w) => Some(Link::Search(w.clone())),
            DynRichAction::Video(bvid) => Some(Link::Video(bvid.clone())),
            DynRichAction::Web(url) => Some(Link::Web(url.clone())),
            DynRichAction::Vote(id) => Some(Link::Vote(*id)),
            DynRichAction::ViewPicture(_) => Some(Link::Unsupported("查看图片")),
            DynRichAction::Opus(id) => Some(Link::Opus(id.clone())),
        };
        // 有主题色就算链接（`ReplyText` 只有链接才上主题色）；点不了的给个
        // 指向「什么也不做」的下标外链接。
        let link = match target {
            Some(l) => {
                t.links.push(l);
                format!("kk:{}", t.links.len() - 1)
            }
            None if seg.accent => "kk:-".to_owned(),
            None => String::new(),
        };
        out.push(Span {
            text: seg.text.clone(),
            link,
            bold: seg.bold,
            emote: None,
            ..Span::default()
        });
    }
    out
}

// ─────────────────────────── 图片 ───────────────────────────

/// 一层里「一个地址 + 一张图」的槽位（配图、表情、商品另算）。
fn slots(p: &mut DynPost) -> [(&str, &mut Image); 10] {
    [
        (p.face_url.as_str(), &mut p.face),
        (p.pendant_url.as_str(), &mut p.pendant),
        (p.deco_url.as_str(), &mut p.deco),
        (p.video_cover_url.as_str(), &mut p.video_cover),
        (p.live_cover_url.as_str(), &mut p.live_cover),
        (p.row_cover_url.as_str(), &mut p.row_cover),
        (p.mini_cover_url.as_str(), &mut p.mini_cover),
        (p.add.cover_url.as_str(), &mut p.add.cover),
        (p.add.left_pic_url.as_str(), &mut p.add.left_pic),
        (p.add.right_pic_url.as_str(), &mut p.add.right_pic),
    ]
}

fn row_urls(r: &DynRow) -> Vec<String> {
    let mut r = r.clone();
    let mut urls: Vec<String> = r.fold_faces.iter().map(|x| x.url.to_string()).collect();
    for p in [&mut r.main, &mut r.orig] {
        urls.extend(p.pictures.iter().map(|x| x.url.to_string()));
        urls.extend(p.text.iter().map(|x| x.emote_url.to_string()));
        urls.extend(p.add.goods.iter().map(|x| x.cover_url.to_string()));
        urls.extend(slots(p).into_iter().map(|(u, _)| u.to_owned()));
    }
    urls.retain(|u| !u.is_empty());
    urls
}

fn load_images(s: &mut State, i: usize, rows: std::ops::Range<usize>) {
    let Some(t) = s.tabs.get(i) else { return };
    let mut urls = Vec::new();
    for row in rows {
        if let Some(r) = t.rows.row_data(row) {
            urls.extend(row_urls(&r));
        }
    }
    for url in urls {
        if s.covers.cached(&url).is_some() || !s.images_loading.insert(url.clone()) {
            continue;
        }
        let covers = s.covers.clone();
        s.rt.spawn(async move {
            let px = covers.load(&url).await;
            let _ = slint::invoke_from_event_loop(move || {
                with_state(|s| {
                    s.images_loading.remove(&url);
                    if let Some(px) = px {
                        paint(s, &url, &px);
                    }
                });
            });
        });
    }
}

/// 列表模型里地址对得上的图换成 `image`。
fn paint_pictures(model: &ModelRc<ReplyPicture>, url: &str, image: &Image) {
    for k in 0..model.row_count() {
        if let Some(mut pic) = model.row_data(k)
            && pic.url.as_str() == url
        {
            pic.image = image.clone();
            model.set_row_data(k, pic);
        }
    }
}

/// 一张图回来了：填进所有用到它的地方（各标签可能有同一个头像）。
fn paint(s: &State, url: &str, px: &Pixels) {
    let image = Image::from_rgba8(px.clone());
    for t in &s.tabs {
        for row in 0..t.rows.row_count() {
            let Some(mut r) = t.rows.row_data(row) else {
                continue;
            };
            let mut changed = false;
            for p in [&mut r.main, &mut r.orig] {
                for (u, img) in slots(p) {
                    if u == url {
                        *img = image.clone();
                        changed = true;
                    }
                }
                reply_text::paint(&p.text, url, &image);
                paint_pictures(&p.pictures, url, &image);
                for k in 0..p.add.goods.row_count() {
                    if let Some(mut g) = p.add.goods.row_data(k)
                        && g.cover_url.as_str() == url
                    {
                        g.cover = image.clone();
                        p.add.goods.set_row_data(k, g);
                    }
                }
            }
            paint_pictures(&r.fold_faces, url, &image);
            if changed {
                t.rows.set_row_data(row, r);
            }
        }
    }
}

// ─────────────────────────── 点击 ───────────────────────────

fn card_at(t: i32, i: i32, orig: bool) -> Option<(DynCard, bool)> {
    let (t, i) = (usize::try_from(t).ok()?, usize::try_from(i).ok()?);
    with_state(|s| {
        let tab = s.tabs.get(t)?;
        let c = *tab.row_card.get(i)?;
        let card = tab.cards.get(c)?;
        let folded = tab.folded.get(c).copied().unwrap_or_default();
        if orig {
            Some(((**card.orig.as_ref()?).clone(), folded.1))
        } else {
            Some((card.clone(), folded.0))
        }
    })
    .flatten()
}

/// 点卡片（基线 `PageUtils.pushDynDetail`，去哪由 `dyn_card::open_target` 定）。
fn open(t: i32, i: i32, orig: bool) {
    open_detail(t, i, orig, false);
}

/// 点卡片（`force_detail == false`）或评论按钮（`true`，基线 `isPush`）。
fn open_detail(t: i32, i: i32, orig: bool, force_detail: bool) {
    let Some((card, folded)) = card_at(t, i, orig) else {
        return;
    };
    let target = dyn_card::open_target(&card.open_input(folded), force_detail);
    // 详情页里点那张卡本身：只有稿件、直播之类会跳（`dyn_card::opens_from_detail`）。
    let on_detail = usize::try_from(t).ok() == Some(DETAIL_TAB) && !orig;
    if on_detail && !dyn_card::opens_from_detail(card.kind) {
        return;
    }
    match target.kind {
        // 番剧稿件（`try_pgc`）基线先按链接试番剧页（#904），认不出再进视频页。
        DynOpenKind::Video => {
            let pgc = target.try_pgc
                && target
                    .url
                    .as_deref()
                    .is_some_and(|u| crate::nav::open_pgc_uri(u, None));
            if !pgc && let Some(bvid) = target.bvid {
                crate::nav::open_video(&bvid);
            }
        }
        DynOpenKind::UgcSeason => {
            if let Some(bvid) = target.aid.and_then(bili_protocol::bvid::av_to_bv) {
                crate::nav::open_video(&bvid);
            }
        }
        DynOpenKind::FavDetail => {
            if let Some(id) = target.media_id.and_then(|m| m.parse().ok()) {
                crate::fav_detail::open(id);
            }
        }
        // 正文里的网页链接被折叠了（`DetailById`）：基线按 id 重取一次详情，拿
        // 完整正文；这里同样按 id 打开。
        DynOpenKind::Detail => crate::dyn_detail::open_card(card),
        DynOpenKind::DetailById => {
            if let Some(id) = target.id {
                crate::dyn_detail::open_id(&id);
            }
        }
        // 图文 / 专栏（#495）：`id` 是动态 id，基线都按图文打开。
        DynOpenKind::Opus | DynOpenKind::Article => {
            if let Some(id) = target.id {
                crate::article::open(bili_domain::article::ArticleKind::Opus, &id);
            }
        }
        // 基线 `viewPgc(epId:)`（#904）。
        DynOpenKind::PgcEp => crate::nav::open_pgc(None, target.ep_id, None),
        // 基线 `viewPugv(seasonId: courses.id)`（#919）。
        DynOpenKind::Pugv => crate::nav::open_pugv(target.season_id, None, None, None),
        DynOpenKind::LiveRoom => {
            if let Some(room) = target.room_id {
                crate::live_room::open_live_room(room);
            }
        }
        // 基线 `handleWebview(url.http2https)`。
        DynOpenKind::Web => {
            if let Some(url) = target.url {
                crate::link::handle_webview(&bili_core::image_url::http_to_https(&url), false);
            }
        }
        DynOpenKind::Unsupported => toast("暂不支持打开这类动态"),
        DynOpenKind::Nothing => {}
    }
}

/// 折叠条「展开」（基线 `onUnfold`）：紧跟其后的几条摆出来，折叠条消失。
fn unfold(t: i32, i: i32) {
    let (Ok(ti), Ok(row_i)) = (usize::try_from(t), usize::try_from(i)) else {
        return;
    };
    with_state(|s| {
        let (now, off) = clock();
        let covers = s.covers.clone();
        let (lo, hi) = {
            let Some(tab) = s.tabs.get_mut(ti) else {
                return;
            };
            let Some(&c) = tab.row_card.get(row_i) else {
                return;
            };
            let Some(fold) = tab.cards.get_mut(c).and_then(|card| card.fold.take()) else {
                return;
            };
            if let Some(mut r) = tab.rows.row_data(row_i) {
                r.fold = SharedString::default();
                r.fold_faces = ModelRc::default();
                tab.rows.set_row_data(row_i, r);
            }
            let (mut lo, mut hi) = (usize::MAX, 0);
            for k in dyn_card::unfold_range(c, fold.ids.len(), tab.cards.len()) {
                if tab.row_card.contains(&k) {
                    continue;
                }
                let at = tab
                    .row_card
                    .iter()
                    .position(|&x| x > k)
                    .unwrap_or(tab.row_card.len());
                let mut card = tab.cards[k].clone();
                card.visible = Some(true);
                let (r, folded) = row(&covers, tab, &card, now, off);
                tab.cards[k] = card;
                tab.folded[k] = folded;
                tab.rows.insert(at, r);
                tab.row_card.insert(at, k);
                lo = lo.min(at);
                hi = hi.max(at + 1);
            }
            (lo, hi)
        };
        if lo < hi {
            load_images(s, ti, lo..hi);
        }
    });
}

/// 附加卡、小方卡、屏蔽卡、争议提示等的点击（`DynFeed.part`）。
fn part(t: i32, i: i32, orig: bool, which: i32) {
    let Some((card, _)) = card_at(t, i, orig) else {
        return;
    };
    let content = card.content.as_ref();
    let major = content.and_then(|c| c.major.as_ref());
    let add = content.and_then(|c| c.additional.as_ref());
    match which {
        // 小方卡：活动开链接，音频进音频页（#654，基线 `itemType: 3`、来源 `audioCard`）。
        0 => match card.kind {
            DynType::Music => {
                crate::audio::open_audio_card(
                    major.and_then(|m| m.music.as_ref()).and_then(|m| m.id),
                );
            }
            _ => {
                let url = major
                    .and_then(|m| m.common.as_ref().or(m.upower_common.as_ref()))
                    .and_then(|c| c.jump_url.clone());
                // 基线 `handleWebview(url, inApp: true)`。
                if let Some(url) = url {
                    crate::link::handle_webview(&url, true);
                }
            }
        },
        1 => crate::link::push_opt(
            major
                .and_then(|m| m.blocked.as_ref())
                .and_then(|b| b.button_jump_url.as_deref()),
        ),
        2..=4 => {
            let Some(a) = add else { return };
            add_click(t, i, orig, &card, a, which);
        }
        // 争议小黄条：基线 `handleWebview`。
        5 => crate::link::handle_webview_opt(
            card.dispute.as_ref().and_then(|d| d.jump_url.as_deref()),
        ),
        n if n >= 100 => {
            let k = usize::try_from(n - 100).unwrap_or(usize::MAX);
            crate::link::push_opt(
                add.and_then(|a| a.goods.get(k))
                    .and_then(|g| g.jump_url.as_deref()),
            );
        }
        _ => {}
    }
}

/// 附加卡：2 卡片、3 按钮、4 礼物行（基线 `addWidget` 各分支的 `onTap`）。
fn add_click(t: i32, i: i32, orig: bool, card: &DynCard, a: &DynAdditional, which: i32) {
    match a.kind {
        AdditionalType::Vote => {
            if let Some(id) = a.vote.as_ref().and_then(|v| v.vote_id) {
                let dyn_id = card.id_str.as_deref().and_then(|d| d.parse().ok());
                crate::dyn_vote::open(id, dyn_id);
            }
        }
        AdditionalType::Reserve => {
            let Some(r) = &a.reserve else { return };
            match which {
                3 => match r.button() {
                    Some(b) if b.can_jump => crate::link::push_opt(r.jump_url.as_deref()),
                    Some(b) if b.enabled => reserve(t, i, orig, card, r),
                    _ => {}
                },
                // 基线直接开内置网页。
                4 => {
                    if let Some(url) = &r.desc3_jump_url {
                        crate::link::webview(url);
                    }
                }
                // 基线预约卡本身点了什么也不做。
                _ => {}
            }
        }
        AdditionalType::Match if which == 3 => {
            crate::link::push_opt(
                a.match_card
                    .as_ref()
                    .and_then(|m| m.button_jump_url.as_deref()),
            );
        }
        _ => {
            let url = match a.kind {
                AdditionalType::Ugc => a.ugc.as_ref().and_then(|u| u.jump_url.as_deref()),
                AdditionalType::UpowerLottery => a
                    .upower_lottery
                    .as_ref()
                    .and_then(|u| u.jump_url.as_deref()),
                AdditionalType::Common => a.common.as_ref().and_then(|c| c.jump_url.as_deref()),
                AdditionalType::Match => a.match_card.as_ref().and_then(|m| m.jump_url.as_deref()),
                _ => None,
            };
            crate::link::push_opt(url);
        }
    }
}

/// 预约 / 取消预约（基线 `RustDynamic.dynReserve`）。成功后按响应就地改卡片
/// （`AddReserve::apply`），重建这一行。
fn reserve(t: i32, i: i32, orig: bool, card: &DynCard, r: &dyn_card::AddReserve) {
    let Some(ti) = usize::try_from(t).ok() else {
        return;
    };
    let dyn_id = card.id_str.clone().unwrap_or_default();
    let (rid, status, total) = (
        r.rid,
        r.button_status.and_then(|v| i32::try_from(v).ok()),
        r.reserve_total,
    );
    // 卡片下标（行号会因展开而变）。
    let job = with_state(|s| {
        let tab = s.tabs.get(ti)?;
        let c = *tab.row_card.get(usize::try_from(i).ok()?)?;
        Some((c, s.rt.clone(), s.session.clone()))
    })
    .flatten();
    let Some((c, rt, session)) = job else { return };
    let Some(ctx) = session
        .main_account()
        .as_ref()
        .and_then(bili_api::account_request::web_context)
    else {
        toast("账号未登录");
        return;
    };
    set_busy(ti, c, orig, true);
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result =
            bili_api::dynamic::send_dyn_reserve(&transport, &ctx, rid, status, &dyn_id, total)
                .await;
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok(action) => reserved(ti, c, orig, &action),
            Err(e) => {
                set_busy(ti, c, orig, false);
                toast(e.detail());
            }
        });
    });
}

fn set_busy(ti: usize, c: usize, orig: bool, busy: bool) {
    with_state(|s| {
        let Some(tab) = s.tabs.get(ti) else { return };
        let Some(row_i) = tab.row_card.iter().position(|&x| x == c) else {
            return;
        };
        if let Some(mut r) = tab.rows.row_data(row_i) {
            if orig {
                r.orig.add.busy = busy;
            } else {
                r.main.add.busy = busy;
            }
            tab.rows.set_row_data(row_i, r);
        }
    });
}

fn reserved(ti: usize, c: usize, orig: bool, action: &bili_domain::dynamic::ReserveAction) {
    with_state(|s| {
        let (now, off) = clock();
        let covers = s.covers.clone();
        let Some(tab) = s.tabs.get_mut(ti) else {
            return;
        };
        let Some(card) = tab.cards.get_mut(c) else {
            return;
        };
        let target = if orig {
            card.orig.as_deref_mut()
        } else {
            Some(card)
        };
        if let Some(r) = target
            .and_then(|x| x.content.as_mut())
            .and_then(|x| x.additional.as_mut())
            .and_then(|x| x.reserve.as_mut())
        {
            r.apply(action);
        }
        let card = tab.cards[c].clone();
        let (r, _) = row(&covers, tab, &card, now, off);
        if let Some(row_i) = tab.row_card.iter().position(|&x| x == c) {
            tab.rows.set_row_data(row_i, r);
        }
    });
}

// ─────────────────────────── 给动态详情用（#494） ───────────────────────────

/// 把详情页那张卡换成 `card`（`dyn_detail` 打开 / 返回时调）。
pub fn show_detail(card: DynCard) {
    with_state(|s| {
        let (now, off) = clock();
        let covers = s.covers.clone();
        let Some(t) = s.tabs.get_mut(DETAIL_TAB) else {
            return;
        };
        t.generation += 1;
        t.links.clear();
        // 详情页不折叠（服务端的 `visible` 只对列表有意义）。
        let mut card = card;
        card.visible = Some(true);
        card.fold = None;
        let (r, folded) = row(&covers, t, &card, now, off);
        t.cards = vec![card];
        t.folded = vec![folded];
        t.row_card = vec![0];
        t.rows.set_vec(vec![r]);
        t.phase = FeedPhase::Ready;
        load_images(s, DETAIL_TAB, 0..1);
    });
}

/// 详情页那张卡（点赞、菜单改过之后的样子）。
pub fn detail_card() -> Option<DynCard> {
    with_state(|s| s.tabs.get(DETAIL_TAB)?.cards.first().cloned()).flatten()
}

/// 详情页摆卡片的那个列表模型（`DynDetail.card` 绑它）。
pub fn detail_rows() -> Option<ModelRc<DynRow>> {
    with_state(|s| s.tabs.get(DETAIL_TAB).map(|t| t.rows.source())).flatten()
}

// ─────────────────────────── 给话题页用（#496） ───────────────────────────

/// 第 ti 个「标签」（话题页用 [`TOPIC_TAB`]）摆上 `cards`：`fresh` 时先清空并回顶，
/// 否则接在后面。话题 feed 不判折叠（基线不判），一律摆出来。
pub fn put_cards(ti: usize, cards: Vec<DynCard>, fresh: bool) {
    with_state(|s| {
        let (now, off) = clock();
        let covers = s.covers.clone();
        let Some(t) = s.tabs.get_mut(ti) else {
            return;
        };
        if fresh {
            t.generation += 1;
            t.cards.clear();
            t.folded.clear();
            t.row_card.clear();
            t.links.clear();
            t.rows.set_vec(Vec::new());
        }
        let from = t.rows.row_count();
        let mut rows = Vec::new();
        for mut card in cards {
            card.visible = Some(true);
            card.fold = None;
            let (r, folded) = row(&covers, t, &card, now, off);
            rows.push(r);
            t.row_card.push(t.cards.len());
            t.folded.push(folded);
            t.cards.push(card);
        }
        t.rows.extend(rows);
        t.phase = FeedPhase::Ready;
        let to = t.rows.row_count();
        load_images(s, ti, from..to);
    });
}

/// 第 ti 个「标签」现有的全部卡片（空间动态切人时存起来，#499）。
pub fn tab_cards(ti: usize) -> Vec<DynCard> {
    with_state(|s| s.tabs.get(ti).map(|t| t.cards.clone()))
        .flatten()
        .unwrap_or_default()
}

/// 第 ti 个「标签」现有的卡片按 `f` 改过之后整个重摆（空间动态置顶后挪位置，
/// #499）。滚动位置不动。
pub fn rearrange_cards(ti: usize, f: impl FnOnce(&mut Vec<DynCard>)) {
    let mut cards = tab_cards(ti);
    f(&mut cards);
    put_cards(ti, cards, true);
}

/// 第 ti 个「标签」的全部行（话题页、空间动态拿它的条数；卡片由 `DynItemSlots` 按
/// 槽位摆）。
pub fn tab_rows(ti: usize) -> Option<ModelRc<DynRow>> {
    with_state(|s| s.tabs.get(ti).map(|t| t.rows.source())).flatten()
}

// ─────────────────────────── 给菜单用（#493） ───────────────────────────

/// 第 t 个标签第 i 行的卡片（本条），连同标签下标与卡片在 `cards` 里的下标。
pub fn card_for_menu(t: i32, i: i32) -> Option<(usize, usize, DynCard)> {
    let (ti, ri) = (usize::try_from(t).ok()?, usize::try_from(i).ok()?);
    with_state(|s| {
        let tab = s.tabs.get(ti)?;
        let c = *tab.row_card.get(ri)?;
        Some((ti, c, tab.cards.get(c)?.clone()))
    })
    .flatten()
}

/// 第 t 个标签第 i 行摆着的样子（「保存动态」照原样摆进分享卡片，#659）。
pub fn row_for_menu(t: i32, i: i32) -> Option<DynRow> {
    let (ti, ri) = (usize::try_from(t).ok()?, usize::try_from(i).ok()?);
    with_state(|s| s.tabs.get(ti)?.rows.row_data(ri)).flatten()
}

/// 按动态 id 找卡片下标（请求回来时行号可能已因展开 / 删除 / 重取而变）。
fn find_card(tab: &Tab, id: &str) -> Option<usize> {
    tab.cards
        .iter()
        .position(|c| c.id_str.as_deref() == Some(id))
}

/// 改第 ti 个标签里 id 为 `id` 的那张卡，并重建它那一行（没找到就不动）。
pub fn update_card(ti: usize, id: &str, f: impl FnOnce(&mut DynCard)) {
    with_state(|s| {
        let (now, off) = clock();
        let covers = s.covers.clone();
        let Some(tab) = s.tabs.get_mut(ti) else {
            return;
        };
        let Some(c) = find_card(tab, id) else { return };
        f(&mut tab.cards[c]);
        let Some(row_i) = tab.row_card.iter().position(|&x| x == c) else {
            return;
        };
        let card = tab.cards[c].clone();
        let (r, folded) = row(&covers, tab, &card, now, off);
        tab.folded[c] = folded;
        tab.rows.set_row_data(row_i, r);
        load_images(s, ti, row_i..row_i + 1);
    });
}

/// 从第 ti 个标签里摘掉 id 为 `id` 的那条（基线 `removeAt(index)`；删除成功、
/// 临时屏蔽之后）。
pub fn remove_card(ti: usize, id: &str) {
    with_state(|s| {
        let Some(tab) = s.tabs.get_mut(ti) else {
            return;
        };
        let Some(c) = find_card(tab, id) else { return };
        tab.cards.remove(c);
        tab.folded.remove(c);
        if let Some(row_i) = tab.row_card.iter().position(|&x| x == c) {
            tab.row_card.remove(row_i);
            tab.rows.remove(row_i);
        }
        for x in &mut tab.row_card {
            if *x > c {
                *x -= 1;
            }
        }
    });
}

/// 临时屏蔽（基线 `onBlock` + `tempBannedList.add`）：记下这个人，之后各标签
/// 取数都滤掉他；这一条在 UP 标签以外的标签里当场摘掉（基线 `type != up`）。
pub fn temp_block(ti: usize, id: &str, mid: i64) {
    let up = with_state(|s| {
        if !s.temp_banned.contains(&mid) {
            s.temp_banned.push(mid);
        }
        s.tabs.get(ti).is_some_and(|t| t.kind == DynTab::Up)
    })
    .unwrap_or(true);
    if !up {
        remove_card(ti, id);
    }
}

/// 点卡片上的话题标签（基线 `content_panel` 的 `module_dynamic.topic`）：进话题页。
fn open_topic(t: i32, i: i32, orig: bool) {
    let Some((card, _)) = card_at(t, i, orig) else {
        return;
    };
    let topic = card.content.as_ref().and_then(|c| c.topic.as_ref());
    if let Some(id) = topic.and_then(|t| t.id) {
        let name = topic.and_then(|t| t.name.as_deref()).unwrap_or_default();
        crate::topic::open(&id.to_string(), name);
    }
}

/// 点头像 / 昵称：普通用户进空间（基线只有 `AUTHOR_TYPE_NORMAL` 可点）。
fn open_author(t: i32, i: i32, orig: bool) {
    let Some((card, _)) = card_at(t, i, orig) else {
        return;
    };
    if let Some(a) = &card.author
        && a.author_type.as_deref() == Some("AUTHOR_TYPE_NORMAL")
        && let Some(mid) = a.mid
    {
        crate::nav::open_space(mid);
    }
}

fn link(t: i32, url: &str) {
    let Some(index) = url
        .strip_prefix("kk:")
        .and_then(|n| n.parse::<usize>().ok())
    else {
        return;
    };
    let Some(target) = usize::try_from(t)
        .ok()
        .and_then(|t| with_state(|s| s.tabs.get(t)?.links.get(index).cloned()).flatten())
    else {
        return;
    };
    match target {
        Link::Space(mid) => crate::nav::open_space(mid),
        Link::Video(bvid) => crate::nav::open_video(&bvid),
        Link::Search(word) => {
            if let Some(app) = window() {
                app.global::<crate::SearchFeed>()
                    .set_result_keyword(word.clone().into());
                crate::nav::open_page(4);
                app.global::<crate::SearchResults>()
                    .invoke_open(word.into());
            }
        }
        Link::Vote(id) => crate::dyn_vote::open(id, None),
        Link::Opus(id) => crate::article::open(bili_domain::article::ArticleKind::Opus, &id),
        Link::Web(url) => crate::link::handle_webview(&url, false),
        Link::Unsupported(what) => toast(&format!("「{what}」还没迁移到这个版本")),
    }
}

/// `KK_NAV` 的 `dyn…`（`rest` 是去掉 `dyn` 之后的部分）：空 = 进动态页，
/// `-tab=n` 切标签，`-open=n` / `-orig=n` 点第 n 条 / 它的原动态，
/// `-author=n` 点第 n 条的头像，`-topic=n` 点第 n 条的话题标签（#496），`-scroll=n` 往下滚 n 屏，`-unfold=n` 展开第 n 行的
/// 折叠条，`-part=n,p` 点第 n 行的可点处 p，`-vote=<id>` 开投票面板，
/// `-vote-pick=i` 点投票面板的第 i 项；`-up…` 交给 `dyn_up::debug_run`（横条），
/// `-like=` / `-menu…` / `-confirm=` / `-choice…` 交给 `dyn_menu::debug_run`；
/// `-detail=n` 打开第 n 条的动态详情，`-detail-…` 交给 `dyn_detail::debug_run`。
pub fn debug_run(rest: &str) -> bool {
    let num = |p: &str| rest.strip_prefix(p).and_then(|n| n.parse::<i32>().ok());
    // 在动态详情页上时，点赞 / 菜单之类按详情页那张卡算。
    let page = window().map(|app| app.get_page());
    let on_detail = page == Some(crate::dyn_detail::DYN_DETAIL_PAGE);
    let current = if on_detail {
        i32::try_from(DETAIL_TAB).unwrap_or(0)
    } else if page == Some(crate::topic::TOPIC_PAGE) {
        // 话题页上点卡片、点赞之类按话题页的列表算（#496）。
        i32::try_from(TOPIC_TAB).unwrap_or(0)
    } else {
        with_state(|s| i32::try_from(s.current).unwrap_or(0)).unwrap_or(0)
    };
    if rest.is_empty() {
        if let Some(app) = window() {
            app.invoke_open_page(DYN_PAGE);
        }
    } else if let Some(up) = rest.strip_prefix("-up") {
        return crate::dyn_up::debug_run(up);
    } else if crate::dyn_menu::debug_run(rest, current) {
        // 点赞与菜单（#493），见 `dyn_menu::debug_run`。
    } else if crate::dyn_publish::debug_run(rest, current) {
        // 发布 / 编辑页与转发面板（#497），见 `dyn_publish::debug_run`。
    } else if let Some(d) = rest.strip_prefix("-detail-") {
        // 动态详情（#494）：`dyn-detail-id=<id>`、`dyn-detail-tab=k`。
        return crate::dyn_detail::debug_run(&format!("-{d}"));
    } else if let Some(n) = num("-detail=") {
        open_detail(current, n, false, true);
    } else if let Some(n) = num("-tab=") {
        select(usize::try_from(n).unwrap_or(0));
    } else if let Some(n) = num("-open=") {
        open(current, n, false);
    } else if let Some(n) = num("-orig=") {
        open(current, n, true);
    } else if let Some(n) = num("-scroll=") {
        // 同 `KK_SCROLL`，但按 `KK_NAV` 的时间点滚（列表要先摆出来才量得到高度）。
        if let Some(app) = window() {
            app.invoke_debug_scroll(n);
        }
    } else if let Some(n) = num("-author=") {
        open_author(current, n, false);
    } else if let Some(n) = num("-topic=") {
        open_topic(current, n, false);
    } else if let Some(n) = num("-unfold=") {
        unfold(current, n);
    } else if let Some((n, p)) = rest
        .strip_prefix("-part=")
        .and_then(|v| v.split_once(','))
        .and_then(|(n, p)| Some((n.parse().ok()?, p.parse().ok()?)))
    {
        part(current, n, false, p);
    } else if let Some(n) = rest
        .strip_prefix("-vote-pick=")
        .and_then(|v| v.parse::<usize>().ok())
    {
        crate::dyn_vote::toggle(n);
    } else if let Some(id) = rest
        .strip_prefix("-vote=")
        .and_then(|v| v.parse::<i64>().ok())
    {
        crate::dyn_vote::open(id, None);
    } else {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decor_maps_pendant_card_and_fan_number() {
        let a = DynAuthor {
            pendant_image: Some("https://i0.hdslb.com/bfs/garb/p.png".into()),
            decorate_card_url: Some("https://i0.hdslb.com/bfs/garb/c.png".into()),
            decorate_fan_number: Some("000996".into()),
            decorate_fan_color: Some("#ff7f50".into()),
            ..DynAuthor::default()
        };
        let d = decor(&a);
        assert!(
            d.pendant_url
                .starts_with("https://i0.hdslb.com/bfs/garb/p.png@")
        );
        assert!(
            d.deco_url
                .starts_with("https://i0.hdslb.com/bfs/garb/c.png@")
        );
        assert!(d.has_deco);
        assert_eq!(d.fan_number, "000996");
        assert_eq!(
            d.fan_color,
            Some(slint::Color::from_rgb_u8(0xff, 0x7f, 0x50))
        );
    }

    #[test]
    fn decor_absent_or_bad_color_stays_empty() {
        assert_eq!(decor(&DynAuthor::default()), Decor::default());
        let a = DynAuthor {
            pendant_image: Some(String::new()),
            decorate_card_url: Some(String::new()),
            decorate_fan_color: Some("ff7f50".into()),
            ..DynAuthor::default()
        };
        assert_eq!(decor(&a), Decor::default());
    }
}
