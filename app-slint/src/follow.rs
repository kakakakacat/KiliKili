//! 关注列表（分组标签）、关注搜索与粉丝列表（#429，EPIC #351 模块 5）。
//!
//! 对应基线 `FollowPage` / `FollowController` / `FollowChildPage` /
//! `FollowChildController` / `FollowItem`、`FollowSearchPage` 与 `FansPage` /
//! `FansController`。接口都在 Rust（`bili_api::follow`、`bili_api::relation`、
//! `bili_api::video_write::relation_mod_request`），「哪些是自建分组、排序参数、
//! 按钮是不是已关注、到底没有」在 `bili_domain::user_list` / `mine::reached_total`；
//! 这里只管什么时候取、把结果摆到界面上。
//!
//! - **入口**：[`open`] / [`open_fans`] 带 `mid`（与可选的昵称）。是主账号自己
//!   时显示写操作（分组标签、关注按钮、排序、搜索、移除粉丝），别人时只读、
//!   标题是「某某的关注 / 粉丝」（没带昵称就取一次用户卡片）。「我的」页的
//!   关注 / 粉丝计数走 [`open_mine`] / [`open_mine_fans`]；模块 6（个人空间）
//!   直接调 [`open`] / [`open_fans`]。
//! - **关注页**：自己的关注先取分组，标签是「全部关注」加各分组（带人数），
//!   取分组失败时同基线只显示「全部关注」那一列、没有标签。每个标签一份
//!   列表，切过去才取、切回来还在（基线 keepAlive）。「全部关注」首屏回来用
//!   `total` 更新标签上的人数。到底：全部关注看 `total`，分组（接口不给总数）
//!   与搜索看空页。右下角切「最近关注 / 最常访问」，记在 store 的
//!   `follow.order_attention`，所有标签重取。
//! - **关注按钮**：没关注的直接关注；已关注的先取一次关系，弹「加入 / 移除
//!   特别关注、设置分组、取消关注」（基线 `RequestUtils.actionRelationMod`）。
//!   「设置分组」开 #430 的面板（[`crate::follow_tags::open_panel`]），保存后
//!   按新分组里有没有特别关注切这一行。
//! - **分组管理**（新建、排序、改名、删除）在 [`crate::follow_tags`]（#430），
//!   结果经 [`tag_created`] / [`tag_renamed`] / [`tag_deleted`] / [`tags_sorted`]
//!   改这里的标签；「黑名单管理」开 [`crate::blacklist`]（#431）。
//! - **粉丝页**：网格，按 `total` 判到底（缺省当 0，同基线）。自己的粉丝
//!   长按 / 右键弹「确定移除 某某 ？」，确定后发 `relation/modify act=7`。
//! - 点人去个人空间（#459）。
//! - 别人的关注页列表上方是「我们的共同关注」前三个（基线 `_loadSameFollow`，
//!   只在打开时取一次），「查看更多」进 [`crate::follow_type`] 的共同关注页（#468）。
//!
//! - **通讯录**（#560，基线 `ContactPage`）在 [`contact`]：「我的关注 / 我的粉丝」
//!   两份列表与关注搜索都走这里的 [`List`] / [`load`]，选人模式下点人把这个人交给
//!   分享面板（[`crate::whisper::pm_share`]）。
//!
//! 调试：`KK_NAV=…:follow` 打开自己的关注，`follow=<mid>` 看别人的，
//! `follow-tab=n` 切标签，`follow-button=n` 点第 n 行的关注按钮，
//! `follow-order` 切排序，`follow-more` 弹右上角菜单，`follow-same-more` /
//! `follow-same-open=n` 点共同关注的「查看更多」/ 第 n 个，`follow-search=关键字`
//! 打开关注搜索并搜；`fans` / `fans=<mid>` 打开粉丝页，`fans-remove=n` 长按
//! 第 n 个。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::{RequestContext, TransportConfig};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::image_url;
use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::mine;
use bili_domain::user_list::{
    self, FollowList, FollowTag, FollowUser, MOD_FOLLOWED, MOD_SPECIAL_ADDED, MOD_UNFOLLOWED,
    RELATION_ACT_FOLLOW, RELATION_ACT_REMOVE_FAN, RELATION_ACT_UNFOLLOW, RELATION_RE_SRC_LIST,
};
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel, Weak};
use tokio::runtime::Handle;
use virtual_list::{Config, Sizing};

use crate::covers::Covers;
use crate::session::{Session, api};
use crate::slots::SlotList;
use crate::store::Store;
use crate::{
    AppWindow, Contact, Fans, FeedPhase, Follow, FollowCard, FollowSearch, FooterPhase, SlotExtent,
    SlotView, UserSlotSet,
};

mod contact;
pub use contact::{CONTACT_PAGE, contact_left, open_contact};

/// 关注页的页号（`app.slint` 的 `page`）。
pub const FOLLOW_PAGE: i32 = 23;
/// 关注搜索页。
pub const SEARCH_PAGE: i32 = 24;
/// 粉丝页。
pub const FANS_PAGE: i32 = 25;

/// 每页条数（关注、分组、搜索、粉丝都是基线的 20）。
const PAGE_SIZE: i64 = 20;
/// 排序记在这个设置项里（基线 `FollowOrderType` 下标：0 最近关注、1 最常访问）。
const KEY_ORDER: &str = bili_domain::settings::keys::FOLLOW_ORDER_TYPE;

/// 一行用户的高（`UserRow` 的 66）。
const ROW_HEIGHT: f32 = 66.0;
/// 可见区上下各多摆多远（#938）。
const ROW_OVERSCAN: f32 = 400.0;

/// 一份用户列表的行（#938）：界面只实例化可见区附近的几行。关注页、关注搜索、粉丝、
/// 通讯录与黑名单（[`crate::blacklist`]）共用；用法同 `VecModel`（经 `Deref`）。
pub(crate) struct UserSlots {
    list: Rc<SlotList<FollowCard>>,
    /// 只有一项的总长：关注页切标签时连同数据整组换掉（`UserSlotSet.extent`）。
    extent: Rc<VecModel<SlotExtent>>,
}

impl UserSlots {
    pub(crate) fn new() -> Self {
        let extent = Rc::new(VecModel::from(vec![SlotExtent::default()]));
        let publish = extent.clone();
        // 每份列表的 revision 错开一大截：关注页切标签换上另一份时 revision 必然变，
        // `SlotArea` 才会重报可见区；否则那份列表还停在它上次的滚动位置上。
        let salt = SALT.with(|n| {
            let salt = n.get();
            n.set(salt.wrapping_add(1 << 20));
            salt
        });
        let list = Rc::new(SlotList::new(
            Config {
                sizing: Sizing::Fixed(ROW_HEIGHT),
                lanes: 1,
                spacing: 0.,
                cross_spacing: 0.,
                overscan: ROW_OVERSCAN,
            },
            1,
            |_| 0,
            move |e: SlotExtent| {
                publish.set_row_data(
                    0,
                    SlotExtent {
                        revision: e.revision.wrapping_add(salt),
                        ..e
                    },
                );
            },
        ));
        Self { list, extent }
    }

    /// 交给界面 `UserSlots.set` 的那一组。
    pub(crate) fn set(&self) -> UserSlotSet {
        UserSlotSet {
            rows: self.list.rows(0),
            spots: self.list.spots(0),
            extent: self.extent.clone().into(),
        }
    }

    /// 给 `arrange` 回调捕获的那一份（回调不经 `with_state`）。
    pub(crate) fn shared(&self) -> Rc<SlotList<FollowCard>> {
        self.list.clone()
    }
}

impl std::ops::Deref for UserSlots {
    type Target = SlotList<FollowCard>;
    fn deref(&self) -> &Self::Target {
        &self.list
    }
}

thread_local! {
    static SALT: std::cell::Cell<i32> = const { std::cell::Cell::new(1 << 20) };
    /// 各页眼下摆的是哪一份列表，下标见 [`shown_index`]（#938）。`arrange` 从这里取，
    /// 不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    static SHOWN: RefCell<[Option<Rc<SlotList<FollowCard>>>; 5]> =
        const { RefCell::new([None, None, None, None, None]) };
}

fn shown_index(which: Which) -> usize {
    match which {
        Which::Tab => 0,
        Which::Search => 1,
        Which::Fans => 2,
        Which::Contact(0) => 3,
        Which::Contact(_) => 4,
    }
}

/// 界面报来可见区：交给那一页眼下摆的列表。
fn arrange(which: Which, view: &SlotView, fresh: bool) -> f32 {
    let list = SHOWN.with(|shown| shown.borrow()[shown_index(which)].clone());
    list.map_or(0., |l| l.arrange(view, fresh))
}

struct List {
    items: Vec<FollowUser>,
    cards: UserSlots,
    phase: FeedPhase,
    error: String,
    footer: FooterPhase,
    footer_error: String,
    /// 下一次取哪一页。
    page: i64,
    end: bool,
    loading: bool,
    /// 刷新时加一，丢掉在飞的旧结果。
    generation: u64,
    scroll_token: i32,
}

impl List {
    fn new() -> Self {
        Self {
            items: Vec::new(),
            cards: UserSlots::new(),
            phase: FeedPhase::Loading,
            error: String::new(),
            footer: FooterPhase::Idle,
            footer_error: String::new(),
            page: 1,
            end: false,
            loading: false,
            generation: 0,
            scroll_token: 0,
        }
    }

    fn reset(&mut self) {
        self.generation += 1;
        self.items.clear();
        self.cards.set_vec(Vec::new());
        self.phase = FeedPhase::Loading;
        self.footer = FooterPhase::Idle;
        self.loading = false;
        self.end = false;
        self.page = 1;
    }

    /// 还没取过（切到这个标签时要不要发首屏）。
    fn untouched(&self) -> bool {
        self.items.is_empty() && self.phase == FeedPhase::Loading && !self.loading
    }

    /// 取下一页前的公共判断：刷新就复位翻页状态；翻页时在飞、到底、不在
    /// 就绪态或页脚不空闲都不取。
    fn begin(&mut self, fresh: bool) -> bool {
        if fresh {
            self.generation += 1;
            self.page = 1;
            self.end = false;
            self.loading = false;
            self.footer = FooterPhase::Idle;
        } else if self.loading
            || self.end
            || self.phase != FeedPhase::Ready
            || self.footer != FooterPhase::Idle
        {
            return false;
        }
        self.loading = true;
        if !fresh {
            self.footer = FooterPhase::Loading;
        }
        true
    }

    fn failed(&mut self, fresh: bool, e: &DomainError) {
        if fresh || self.items.is_empty() {
            self.phase = FeedPhase::Error;
            self.error = e.detail().to_owned();
        } else {
            self.footer = FooterPhase::Error;
            self.footer_error = e.detail().to_owned();
        }
    }

    /// 一页回来：刷新时替换，否则追加。返回新卡片从哪一行开始。
    fn take(&mut self, fresh: bool, list: Vec<FollowUser>, show_button: bool) -> usize {
        if fresh {
            self.items.clear();
            self.cards.set_vec(Vec::new());
        }
        let from = self.cards.row_count();
        self.cards.extend(list.iter().map(|u| card(u, show_button)));
        self.items.extend(list);
        self.page += 1;
        from
    }

    fn finish(&mut self, end: bool) {
        self.end = end;
        self.phase = FeedPhase::Ready;
        self.error.clear();
        self.footer = if end {
            FooterPhase::End
        } else {
            FooterPhase::Idle
        };
    }
}

/// 关注页的一个标签。
struct GroupTab {
    /// `None` 是「全部关注」。
    tagid: Option<i64>,
    name: String,
    count: Option<i64>,
    tip: Option<String>,
    list: List,
}

impl GroupTab {
    fn all() -> Self {
        Self {
            tagid: None,
            name: "全部关注".to_owned(),
            count: None,
            tip: None,
            list: List::new(),
        }
    }

    fn tag(&self) -> FollowTag {
        FollowTag {
            tagid: self.tagid,
            name: Some(self.name.clone()),
            count: self.count,
            tip: self.tip.clone(),
        }
    }

    fn label(&self) -> String {
        match self.count {
            Some(n) => format!("{}({n})", self.name),
            None => self.name.clone(),
        }
    }
}

/// 「已关注」菜单等着回话的那个人。
struct Sheet {
    mid: i64,
    special: bool,
    /// 他现在所在的分组（`relation.tag`），设置分组面板的初始勾选。
    tags: Option<Vec<i64>>,
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    covers: Arc<Covers>,
    store: Rc<Store>,
    // ---- 关注页
    mid: i64,
    owner: bool,
    name: Option<String>,
    tabs: Vec<GroupTab>,
    /// 分组还在取：这时只摆骨架，不取列表。
    tags_loading: bool,
    /// 分组取到了（基线 `followState is Success`）：能进排序页、新建的分组
    /// 直接接到末尾。
    tags_ok: bool,
    current: usize,
    attention: bool,
    sheet: Option<Sheet>,
    /// 每次打开关注页加一，丢掉旧页面的分组 / 昵称结果。
    open_generation: u64,
    /// 看别人时的共同关注（只摆前三个）。
    same: Vec<FollowUser>,
    same_cards: Rc<VecModel<FollowCard>>,
    // ---- 关注搜索
    keyword: String,
    searched: bool,
    search: List,
    /// 搜谁的关注：关注页打开的是关注页的 `mid`，通讯录打开的是主账号。
    search_mid: i64,
    /// 从选人模式的通讯录打开（#560）：点人是选人，不进空间。
    search_pick: bool,
    // ---- 通讯录（#560）
    contact_mid: i64,
    contact_tab: usize,
    /// 0 我的关注、1 我的粉丝。
    contact: [List; 2],
    /// 选人模式（分享面板打开的）。
    contact_pick: bool,
    // ---- 粉丝页
    fans_mid: i64,
    fans_owner: bool,
    fans_name: Option<String>,
    fans: List,
    pending_remove: Option<i64>,
    fans_generation: u64,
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
pub fn install(
    app: &AppWindow,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    store: Rc<Store>,
) {
    let ui = app.global::<Follow>();
    ui.on_refresh(|| {
        scroll_top(Which::Tab);
        load(Which::Tab, true);
    });
    ui.on_load_more(|| load(Which::Tab, false));
    ui.on_retry(|| retry(Which::Tab));
    ui.on_select_tab(select_tab);
    ui.on_tag_menu(tag_menu);
    ui.on_button(follow_button);
    ui.on_toggle_order(toggle_order);
    ui.on_search(open_search);
    ui.on_create_tag(crate::follow_tags::create_tag);
    ui.on_sort_tags(sort_tags);
    ui.on_blacklist(crate::blacklist::open);
    ui.on_sheet_choose(sheet_choose);
    ui.on_sheet_close(close_sheet);
    ui.on_clicked(|i| open_space(Which::Tab, i));
    ui.on_arrange(|view, fresh| arrange(Which::Tab, &view, fresh));
    let same_cards = Rc::new(VecModel::default());
    ui.set_same_items(ModelRc::from(same_cards.clone()));
    ui.on_same_clicked(same_clicked);
    ui.on_same_more(same_more);

    let ui = app.global::<FollowSearch>();
    ui.on_submit(submit_search);
    ui.on_load_more(|| load(Which::Search, false));
    ui.on_retry(|| retry(Which::Search));
    ui.on_clicked(search_clicked);
    ui.on_arrange(|view, fresh| arrange(Which::Search, &view, fresh));

    let ui = app.global::<Fans>();
    ui.on_refresh(|| {
        scroll_top(Which::Fans);
        load(Which::Fans, true);
    });
    ui.on_load_more(|| load(Which::Fans, false));
    ui.on_retry(|| retry(Which::Fans));
    ui.on_clicked(|i| open_space(Which::Fans, i));
    ui.on_remove(ask_remove);
    ui.on_confirm_accept(confirm_remove);
    ui.on_confirm_cancel(confirm_cancel);
    ui.on_arrange(|view, fresh| arrange(Which::Fans, &view, fresh));

    contact::install(app);

    let attention = store.settings().int(KEY_ORDER) == 1;
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        session,
        covers,
        store,
        mid: 0,
        owner: false,
        name: None,
        tabs: vec![GroupTab::all()],
        tags_loading: false,
        tags_ok: false,
        current: 0,
        attention,
        sheet: None,
        open_generation: 0,
        same: Vec::new(),
        same_cards,
        keyword: String::new(),
        searched: false,
        search: List::new(),
        search_mid: 0,
        search_pick: false,
        contact_mid: 0,
        contact_tab: 0,
        contact: [List::new(), List::new()],
        contact_pick: false,
        fans_mid: 0,
        fans_owner: false,
        fans_name: None,
        fans: List::new(),
        pending_remove: None,
        fans_generation: 0,
    }));
}

/// 点第 `i` 个人进 UP 主空间（#459）。
fn open_space(which: Which, i: i32) {
    let mid = with_state(|s| {
        let slot = slot(s, which);
        let i = usize::try_from(i).ok()?;
        list_ref(s, slot)?.items.get(i).map(|u| u.mid)
    })
    .flatten();
    if let Some(mid) = mid {
        crate::nav::open_space(mid);
    }
}

fn main_mid(s: &State) -> Option<i64> {
    s.session.main_account().and_then(|a| a.mid())
}

/// 写操作的请求上下文：要带 csrf，没登录就没有。
fn write_context(session: &Session, path: &str) -> Result<RequestContext, DomainError> {
    session
        .account_for(path)
        .as_ref()
        .and_then(bili_api::account_request::web_context)
        .ok_or_else(|| DomainError::new(ErrorKind::Auth, "请先登录"))
}

/// `relation/modify` 的上下文：基线 `RustVideoWrite.relationMod` 把
/// origin / referer / UA 换成个人空间网页的。
pub(crate) fn relation_mod_context(
    session: &Session,
    mid: i64,
) -> Result<RequestContext, DomainError> {
    let mut ctx = write_context(session, api::RELATION_MOD)?;
    ctx.headers.retain(|(k, _)| {
        !matches!(
            k.to_ascii_lowercase().as_str(),
            "user-agent" | "origin" | "referer"
        )
    });
    let space = "https://space.bilibili.com";
    ctx.headers.push(("origin".to_owned(), space.to_owned()));
    ctx.headers
        .push(("referer".to_owned(), format!("{space}/{mid}/dynamic")));
    ctx.headers.push((
        "user-agent".to_owned(),
        bili_api::defaults::PC_USER_AGENT.to_owned(),
    ));
    Ok(ctx)
}

async fn relation_mod(session: &Session, mid: i64, act: i64) -> Result<(), DomainError> {
    let ctx = relation_mod_context(session, mid)?;
    let prepared = bili_api::video_write::relation_mod_request(
        mid,
        act,
        RELATION_RE_SRC_LIST,
        bili_api::defaults::PC_USER_AGENT,
    );
    let transport = ReqwestTransport::new(TransportConfig::default());
    bili_api::video_write::send_write(&transport, &ctx, &prepared).await
}

fn face_url(u: &FollowUser) -> String {
    match u.face.as_deref() {
        Some(f) if !f.is_empty() => image_url::thumbnail(f, image_url::DEFAULT_QUALITY),
        _ => String::new(),
    }
}

/// 一行（基线 `FollowItem`）。认证角标：服务端的 `type` 0 个人、1 机构，
/// 其余（含 -1）不画。
pub(crate) fn card(u: &FollowUser, show_button: bool) -> FollowCard {
    let verify = u
        .official_verify
        .as_ref()
        .and_then(|v| v.kind)
        .filter(|k| *k == 0 || *k == 1)
        .map_or(-1, |k| i32::from(k == 1));
    FollowCard {
        name: u.uname.clone().unwrap_or_default().into(),
        sign: u
            .sign
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or_default()
            .into(),
        face_url: face_url(u).into(),
        verify,
        show_button,
        following: user_list::follow_user_is_following(u.attribute),
        ..Default::default()
    }
}

// ------------------------------------------------------------------ 打开

/// 打开主账号自己的关注（「我的」页的关注计数）。
pub fn open_mine() {
    let Some(mid) = with_state(|s| main_mid(s)).flatten() else {
        toast("请先登录");
        return;
    };
    open(mid, None);
}

/// 打开主账号自己的粉丝。
pub fn open_mine_fans() {
    let Some(mid) = with_state(|s| main_mid(s)).flatten() else {
        toast("请先登录");
        return;
    };
    open_fans(mid, None);
}

/// 打开某人的关注列表（基线 `FollowPage.toFollowPage`）。每次都是新页面。
pub fn open(mid: i64, name: Option<String>) {
    let owner = with_state(|s| {
        s.open_generation += 1;
        s.mid = mid;
        s.owner = main_mid(s) == Some(mid);
        s.name = name;
        s.sheet = None;
        s.tabs = vec![GroupTab::all()];
        s.current = 0;
        s.tags_loading = s.owner;
        s.tags_ok = false;
        s.same.clear();
        s.same_cards.set_vec(Vec::new());
        publish_head(s);
        publish_tabs(s);
        publish(s, Which::Tab);
        s.owner
    })
    .unwrap_or(false);
    if let Some(app) = window() {
        app.global::<Follow>().set_sheet_name("".into());
        app.invoke_open_page(FOLLOW_PAGE);
    }
    scroll_top(Which::Tab);
    if owner {
        load_tags();
    } else {
        load_name(false);
        load(Which::Tab, true);
        load_same();
    }
}

// ------------------------------------------------------------ 共同关注（#468）

/// 基线共同关注里摆几个。
const SAME_SHOWN: usize = 3;

/// 看别人的关注：取一次共同关注第一页（基线 `_loadSameFollow`，不传 `pn`）。
/// 失败或为空时什么也不摆。
fn load_same() {
    let Some((mid, generation, rt, session)) =
        with_state(|s| (s.mid, s.open_generation, s.rt.clone(), s.session.clone()))
    else {
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let anon = session.get().await;
        let ctx = session.context(&anon, api::SAME_FOLLOWING);
        let csrf = ctx
            .csrf
            .as_ref()
            .map(|c| c.expose().clone())
            .unwrap_or_default();
        let result =
            bili_api::relation::fetch_same_following(&transport, &ctx, mid, None, &csrf).await;
        let _ = slint::invoke_from_event_loop(move || {
            let Ok(page) = result else { return };
            with_state(|s| {
                if s.open_generation != generation {
                    return;
                }
                s.same = page.list;
                s.same_cards.set_vec(
                    s.same
                        .iter()
                        .take(SAME_SHOWN)
                        .map(|u| card(u, false))
                        .collect::<Vec<_>>(),
                );
                for row in 0..s.same_cards.row_count() {
                    let Some(url) = s
                        .same_cards
                        .row_data(row)
                        .map(|c| c.face_url.to_string())
                        .filter(|u| !u.is_empty())
                    else {
                        continue;
                    };
                    if let Some(px) = s.covers.cached(&url) {
                        put_same_face(s, row, &url, px);
                        continue;
                    }
                    let covers = s.covers.clone();
                    s.rt.spawn(async move {
                        if let Some(px) = covers.load(&url).await {
                            let _ = slint::invoke_from_event_loop(move || {
                                with_state(|s| {
                                    if s.open_generation == generation {
                                        put_same_face(s, row, &url, px);
                                    }
                                });
                            });
                        }
                    });
                }
            });
        });
    });
}

fn put_same_face(s: &State, row: usize, url: &str, px: crate::covers::Pixels) {
    if let Some(mut c) = s.same_cards.row_data(row)
        && c.face_url.as_str() == url
    {
        c.face = Image::from_rgba8(px);
        s.same_cards.set_row_data(row, c);
    }
}

fn same_clicked(i: i32) {
    let mid = usize::try_from(i)
        .ok()
        .and_then(|i| with_state(|s| s.same.get(i).map(|u| u.mid)).flatten());
    if let Some(mid) = mid {
        crate::nav::open_space(mid);
    }
}

/// 「查看更多」：进共同关注页（基线带关注页的 mid 与昵称）。
fn same_more() {
    if let Some((mid, name)) = with_state(|s| (s.mid, s.name.clone())) {
        crate::follow_type::open_same(mid, name);
    }
}

/// 打开某人的粉丝列表（基线 `FansPage.toFansPage`）。
pub fn open_fans(mid: i64, name: Option<String>) {
    let owner = with_state(|s| {
        s.fans_generation += 1;
        s.fans_mid = mid;
        s.fans_owner = main_mid(s) == Some(mid);
        s.fans_name = name;
        s.pending_remove = None;
        s.fans.reset();
        publish_fans_head(s);
        publish(s, Which::Fans);
        s.fans_owner
    })
    .unwrap_or(false);
    if let Some(app) = window() {
        app.global::<Fans>().set_confirm_text("".into());
        app.invoke_open_page(FANS_PAGE);
    }
    scroll_top(Which::Fans);
    if !owner {
        load_name(true);
    }
    load(Which::Fans, true);
}

fn publish_head(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<Follow>();
    ui.set_owner(s.owner);
    ui.set_title(
        if s.owner {
            "我的关注".to_owned()
        } else {
            s.name
                .as_deref()
                .map(|n| format!("{n}的关注"))
                .unwrap_or_default()
        }
        .into(),
    );
    ui.set_order_title(
        if s.attention {
            "最常访问"
        } else {
            "最近关注"
        }
        .into(),
    );
}

fn publish_fans_head(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<Fans>();
    ui.set_owner(s.fans_owner);
    ui.set_title(
        if s.fans_owner {
            "我的粉丝".to_owned()
        } else {
            s.fans_name
                .as_deref()
                .map(|n| format!("{n}的粉丝"))
                .unwrap_or_default()
        }
        .into(),
    );
}

/// 看别人的关注 / 粉丝又没带昵称：取一次用户卡片（基线 `_queryUserName`）。
fn load_name(fans: bool) {
    let Some((mid, generation, rt, session)) = with_state(|s| {
        let (name, mid, generation) = if fans {
            (&s.fans_name, s.fans_mid, s.fans_generation)
        } else {
            (&s.name, s.mid, s.open_generation)
        };
        name.is_none()
            .then(|| (mid, generation, s.rt.clone(), s.session.clone()))
    })
    .flatten() else {
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let anon = session.get().await;
        let ctx = session.context(&anon, api::MEMBER_CARD_INFO);
        let name = bili_api::space::fetch_member_card(&transport, &ctx, mid)
            .await
            .ok()
            .and_then(|c| c.name);
        let _ = slint::invoke_from_event_loop(move || {
            with_state(|s| {
                if fans && s.fans_generation == generation {
                    s.fans_name = name;
                    publish_fans_head(s);
                } else if !fans && s.open_generation == generation {
                    s.name = name;
                    publish_head(s);
                }
            });
        });
    });
}

// ------------------------------------------------------------------ 分组

fn load_tags() {
    let Some((generation, rt, session)) =
        with_state(|s| (s.open_generation, s.rt.clone(), s.session.clone()))
    else {
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let anon = session.get().await;
        let ctx = session.context(&anon, api::FOLLOW_UP_TAG);
        let result = bili_api::relation::fetch_follow_up_tags(&transport, &ctx).await;
        if let Err(e) = &result {
            crate::login::note_error_code(e.code());
        }
        let _ = slint::invoke_from_event_loop(move || tags_loaded(generation, result));
    });
}

fn tags_loaded(generation: u64, result: Result<Vec<FollowTag>, DomainError>) {
    let ok = with_state(|s| {
        if s.open_generation != generation {
            return false;
        }
        s.tags_loading = false;
        // 失败时同基线：没有标签，只有「全部关注」那一列。
        if let Ok(tags) = result {
            s.tags_ok = true;
            s.tabs.extend(tags.into_iter().map(|t| GroupTab {
                tagid: t.tagid,
                name: t.name.unwrap_or_default(),
                count: t.count,
                tip: t.tip,
                list: List::new(),
            }));
            publish_tabs(s);
        }
        true
    })
    .unwrap_or(false);
    if ok {
        load(Which::Tab, true);
    }
}

fn publish_tabs(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<Follow>();
    // 只有「全部关注」时（别人的关注、分组取失败）不显示标签行。
    let (labels, custom): (Vec<_>, Vec<_>) = if s.tabs.len() > 1 {
        s.tabs
            .iter()
            .map(|t| {
                (
                    slint::SharedString::from(t.label()),
                    user_list::is_custom_follow_tag(t.tagid),
                )
            })
            .unzip()
    } else {
        (Vec::new(), Vec::new())
    };
    ui.set_tabs(ModelRc::new(VecModel::from(labels)));
    ui.set_tab_custom(ModelRc::new(VecModel::from(custom)));
    ui.set_current_tab(i32::try_from(s.current).unwrap_or(0));
}

fn select_tab(i: i32) {
    let Ok(i) = usize::try_from(i) else { return };
    let (changed, fetch) = with_state(|s| {
        if i >= s.tabs.len() {
            return (false, false);
        }
        let changed = s.current != i;
        s.current = i;
        publish_tabs(s);
        publish(s, Which::Tab);
        (changed, s.tabs[i].list.untouched())
    })
    .unwrap_or((false, false));
    if fetch {
        load(Which::Tab, true);
    } else if !changed {
        // 点当前标签：滚回顶部（基线 `animateToTop`）。
        scroll_top(Which::Tab);
    }
}

/// 切排序：所有标签重取（基线 `toggleOrderType` 对每个子页 `onReload`）。
fn toggle_order() {
    with_state(|s| {
        s.attention = !s.attention;
        s.store.set_setting(KEY_ORDER, i64::from(s.attention));
        for t in &mut s.tabs {
            t.list.reset();
        }
        publish_head(s);
        publish(s, Which::Tab);
    });
    scroll_top(Which::Tab);
    load(Which::Tab, true);
}

// ------------------------------------------------------------ 分组管理（#430）

/// 长按 / 右键第 `i` 个标签：自建分组才弹管理菜单。
fn tag_menu(i: i32) {
    let tag = usize::try_from(i)
        .ok()
        .and_then(|i| {
            with_state(|s| {
                let t = s.tabs.get(i).filter(|_| s.owner)?;
                let id = t
                    .tagid
                    .filter(|&id| user_list::is_custom_follow_tag(Some(id)))?;
                Some((id, t.name.clone()))
            })
        })
        .flatten();
    if let Some((tagid, name)) = tag {
        crate::follow_tags::show_menu(tagid, name);
    }
}

/// 顶栏「分组排序」：分组取到了才进（基线 `followState is Success`）。
fn sort_tags() {
    let tags = with_state(|s| {
        (s.owner && s.tags_ok).then(|| s.tabs.iter().map(GroupTab::tag).collect::<Vec<_>>())
    })
    .flatten();
    if let Some(tags) = tags {
        crate::follow_tags::open_sort(tags);
    }
}

/// 关注页新建了分组：分组取到了就接到末尾（人数 0），否则重取分组（基线
/// `onCreateFavTag`）。
pub fn tag_created(tagid: i64, name: String) {
    let reload = with_state(|s| {
        if !s.owner {
            return false;
        }
        if s.tags_ok {
            s.tabs.push(GroupTab {
                tagid: Some(tagid),
                name,
                count: Some(0),
                tip: None,
                list: List::new(),
            });
            publish_tabs(s);
            false
        } else {
            s.open_generation += 1;
            s.tabs.truncate(1);
            s.current = 0;
            s.tags_loading = true;
            publish_tabs(s);
            true
        }
    })
    .unwrap_or(false);
    if reload {
        load_tags();
    }
}

/// 标签挪了位置：在飞的那几份结果收不到了（见 [`tab_id`]），把它们复位成
/// 没取过，切过去时重取。
fn forget_in_flight(s: &mut State) {
    for t in &mut s.tabs {
        if t.list.loading {
            t.list.reset();
        }
    }
}

/// 分组改了名。
pub fn tag_renamed(tagid: i64, name: &str) {
    with_state(|s| {
        if let Some(t) = s.tabs.iter_mut().find(|t| t.tagid == Some(tagid)) {
            t.name = name.to_owned();
            publish_tabs(s);
        }
    });
}

/// 分组删掉了：去掉那个标签，当前下标原地夹到范围内（基线 `onInitTab`
/// 保留下标），新的当前标签没取过就取。
pub fn tag_deleted(tagid: i64) {
    let fetch = with_state(|s| {
        let i = s.tabs.iter().position(|t| t.tagid == Some(tagid))?;
        s.tabs.remove(i);
        forget_in_flight(s);
        s.current = s.current.min(s.tabs.len().saturating_sub(1));
        publish_tabs(s);
        publish(s, Which::Tab);
        Some(s.tabs[s.current].list.untouched())
    })
    .flatten()
    .unwrap_or(false);
    if fetch {
        load(Which::Tab, true);
    }
}

/// 分组排完序：按 `order`（tagid，「全部关注」是 `None`）重排标签，当前
/// 下标不变（基线把 tabs 整个换掉再 `onInitTab`）。
pub fn tags_sorted(order: &[Option<i64>]) {
    let fetch = with_state(|s| {
        let mut rest = std::mem::take(&mut s.tabs);
        let mut tabs = Vec::with_capacity(rest.len());
        for id in order {
            if let Some(p) = rest.iter().position(|t| t.tagid == *id) {
                tabs.push(rest.remove(p));
            }
        }
        // 排序页之后才出现的分组（理论上没有）留在末尾。
        tabs.extend(rest);
        s.tabs = tabs;
        forget_in_flight(s);
        s.current = s.current.min(s.tabs.len().saturating_sub(1));
        publish_tabs(s);
        publish(s, Which::Tab);
        s.tabs[s.current].list.untouched()
    })
    .unwrap_or(false);
    if fetch {
        load(Which::Tab, true);
    }
}

// ------------------------------------------------------------------ 列表

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Which {
    /// 关注页当前标签。
    Tab,
    Search,
    Fans,
    /// 通讯录的第 n 个标签（0 我的关注、1 我的粉丝）。
    Contact(usize),
}

/// 要取的是哪一份列表。标签按下标认，结果回来时标签可能已经切走。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Tab(usize),
    Search,
    Fans,
    Contact(usize),
}

fn slot(s: &State, which: Which) -> Slot {
    match which {
        Which::Tab => Slot::Tab(s.current),
        Which::Search => Slot::Search,
        Which::Fans => Slot::Fans,
        Which::Contact(i) => Slot::Contact(i),
    }
}

fn list_mut(s: &mut State, slot: Slot) -> Option<&mut List> {
    match slot {
        Slot::Tab(i) => s.tabs.get_mut(i).map(|t| &mut t.list),
        Slot::Search => Some(&mut s.search),
        Slot::Fans => Some(&mut s.fans),
        Slot::Contact(i) => s.contact.get_mut(i),
    }
}

fn list_ref(s: &State, slot: Slot) -> Option<&List> {
    match slot {
        Slot::Tab(i) => s.tabs.get(i).map(|t| &t.list),
        Slot::Search => Some(&s.search),
        Slot::Fans => Some(&s.fans),
        Slot::Contact(i) => s.contact.get(i),
    }
}

fn scroll_top(which: Which) {
    with_state(|s| {
        let slot = slot(s, which);
        let Some(list) = list_mut(s, slot) else {
            return;
        };
        list.scroll_token = list.scroll_token.wrapping_add(1);
        let token = list.scroll_token;
        if let Some(app) = s.window.upgrade() {
            match which {
                Which::Tab => app.global::<Follow>().set_scroll_token(token),
                Which::Search => app.global::<FollowSearch>().set_scroll_token(token),
                Which::Fans => app.global::<Fans>().set_scroll_token(token),
                Which::Contact(0) => app.global::<Contact>().set_follow_scroll_token(token),
                Which::Contact(_) => app.global::<Contact>().set_fans_scroll_token(token),
            }
        }
    });
}

fn retry(which: Which) {
    let fresh = with_state(|s| {
        let slot = slot(s, which);
        let Some(list) = list_mut(s, slot) else {
            return true;
        };
        if list.phase == FeedPhase::Ready {
            list.footer = FooterPhase::Idle;
            false
        } else {
            true
        }
    })
    .unwrap_or(true);
    load(which, fresh);
}

/// 一次取数要用到的东西。
enum Job {
    /// 全部关注（`/x/relation/followings`）或某个分组（`/x/relation/tag`）。
    Follow {
        mid: i64,
        tagid: Option<i64>,
        order: &'static str,
    },
    Search {
        mid: i64,
        keyword: String,
    },
    Fans {
        mid: i64,
    },
}

fn load(which: Which, fresh: bool) {
    let job = with_state(|s| {
        if which == Which::Tab && s.tags_loading {
            return None;
        }
        let slot = slot(s, which);
        let job = match slot {
            Slot::Tab(i) => Job::Follow {
                mid: s.mid,
                tagid: s.tabs.get(i)?.tagid,
                order: user_list::follow_order_type(s.attention),
            },
            Slot::Search => {
                if s.keyword.is_empty() {
                    return None;
                }
                Job::Search {
                    mid: s.search_mid,
                    keyword: s.keyword.clone(),
                }
            }
            Slot::Fans => Job::Fans { mid: s.fans_mid },
            // 基线 `FollowChildPage` 不带关注页的控制器：全部关注、最近关注序。
            Slot::Contact(0) => Job::Follow {
                mid: s.contact_mid,
                tagid: None,
                order: user_list::follow_order_type(false),
            },
            Slot::Contact(_) => Job::Fans { mid: s.contact_mid },
        };
        let list = list_mut(s, slot)?;
        if !list.begin(fresh) {
            return None;
        }
        let page = list.page;
        let generation = list.generation;
        publish(s, which);
        let tab_id = tab_id(s, slot);
        Some((
            job,
            slot,
            tab_id,
            page,
            generation,
            s.rt.clone(),
            s.session.clone(),
        ))
    })
    .flatten();
    let Some((job, slot, tab_id, page, generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let result = fetch(&session, &job, page).await;
        if let Err(e) = &result {
            crate::login::note_error_code(e.code());
        }
        let _ = slint::invoke_from_event_loop(move || {
            loaded(which, (slot, tab_id), generation, fresh, result);
        });
    });
}

async fn fetch(session: &Session, job: &Job, page: i64) -> Result<FollowList, DomainError> {
    let transport = ReqwestTransport::new(TransportConfig::default());
    let anon = session.get().await;
    match job {
        Job::Follow {
            mid,
            tagid: None,
            order,
        } => {
            let ctx = session.context(&anon, api::FOLLOWINGS);
            bili_api::follow::fetch_followings(&transport, &ctx, *mid, page, PAGE_SIZE, order).await
        }
        Job::Follow {
            mid,
            tagid: Some(tagid),
            order,
        } => {
            let ctx = session.context(&anon, api::FOLLOW_UP_GROUP);
            bili_api::relation::fetch_follow_up_group(
                &transport,
                &ctx,
                Some(*mid),
                Some(*tagid),
                Some(page),
                PAGE_SIZE,
                order,
            )
            .await
        }
        Job::Search { mid, keyword } => {
            let Some(key) = anon.mixin_key.clone() else {
                return Err(DomainError::new(ErrorKind::Network, "WBI 签名密钥获取失败"));
            };
            let ctx = session.context(&anon, api::FOLLOW_SEARCH);
            bili_api::relation::fetch_follow_search(
                &transport,
                &ctx,
                *mid,
                page,
                PAGE_SIZE,
                keyword,
                &key,
                chrono::Utc::now().timestamp(),
            )
            .await
        }
        Job::Fans { mid } => {
            let ctx = session.context(&anon, api::FANS);
            // 基线 `FansController` 固定按「最常访问」取。
            bili_api::follow::fetch_fans(
                &transport,
                &ctx,
                *mid,
                page,
                PAGE_SIZE,
                Some(user_list::follow_order_type(true)),
            )
            .await
        }
    }
}

/// 标签那一份列表属于哪个分组：删除 / 排序分组后下标会挪，回来的结果要
/// 对得上分组才收（#430）。
fn tab_id(s: &State, slot: Slot) -> Option<Option<i64>> {
    match slot {
        Slot::Tab(i) => s.tabs.get(i).map(|t| t.tagid),
        _ => None,
    }
}

fn loaded(
    which: Which,
    (slot, tab): (Slot, Option<Option<i64>>),
    generation: u64,
    fresh: bool,
    result: Result<FollowList, DomainError>,
) {
    with_state(|s| {
        if tab_id(s, slot) != tab {
            return;
        }
        let show_button = which == Which::Tab && s.owner;
        // 「全部关注」首屏回来：用 total 更新标签上的人数（基线 customHandleResponse）。
        let mut all_total = None;
        let from = {
            let Some(list) = list_mut(s, slot) else {
                return;
            };
            if list.generation != generation {
                return;
            }
            list.loading = false;
            match result {
                Ok(page) => {
                    let total = page.total;
                    let empty = page.list.is_empty();
                    let from = list.take(fresh, page.list, show_button);
                    let end = empty
                        || match slot {
                            // 全部关注按总数；分组接口不给总数，只看空页。
                            Slot::Tab(_) | Slot::Contact(0) => {
                                mine::reached_total(list.items.len(), total)
                            }
                            Slot::Search => false,
                            // 粉丝页总数缺省当 0（基线 `total.value = response.total ?? 0`）。
                            Slot::Fans | Slot::Contact(_) => {
                                mine::reached_total(list.items.len(), Some(total.unwrap_or(0)))
                            }
                        };
                    list.finish(end);
                    if fresh && matches!(slot, Slot::Tab(0)) {
                        all_total = total;
                    }
                    Some(from)
                }
                Err(e) => {
                    list.failed(fresh, &e);
                    None
                }
            }
        };
        if let Some(t) = all_total
            && s.owner
            && s.tabs.len() > 1
        {
            s.tabs[0].count = Some(t);
            publish_tabs(s);
        }
        if slot == self::slot(s, which) {
            publish(s, which);
        }
        if let Some(from) = from {
            load_faces(s, slot, from);
        }
    });
}

fn publish(s: &State, which: Which) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let Some(list) = list_ref(s, slot(s, which)) else {
        return;
    };
    let items = list.cards.source();
    let slots = list.cards.set();
    let shared = list.cards.shared();
    SHOWN.with(|shown| shown.borrow_mut()[shown_index(which)] = Some(shared));
    match which {
        Which::Tab => {
            let ui = app.global::<Follow>();
            ui.set_refreshing(list.loading && list.footer != FooterPhase::Loading);
            ui.set_items(items);
            ui.set_slots(slots);
            // 分组还在取：摆骨架。
            ui.set_phase(if s.tags_loading {
                FeedPhase::Loading
            } else {
                list.phase
            });
            ui.set_error(list.error.as_str().into());
            ui.set_footer(list.footer);
            ui.set_footer_error(list.footer_error.as_str().into());
        }
        Which::Search => {
            let ui = app.global::<FollowSearch>();
            ui.set_items(items);
            ui.set_slots(slots);
            ui.set_searched(s.searched);
            ui.set_phase(list.phase);
            ui.set_error(list.error.as_str().into());
            ui.set_footer(list.footer);
            ui.set_footer_error(list.footer_error.as_str().into());
        }
        Which::Fans => {
            let ui = app.global::<Fans>();
            ui.set_refreshing(list.loading && list.footer != FooterPhase::Loading);
            ui.set_items(items);
            ui.set_slots(slots);
            ui.set_phase(list.phase);
            ui.set_error(list.error.as_str().into());
            ui.set_footer(list.footer);
            ui.set_footer_error(list.footer_error.as_str().into());
        }
        Which::Contact(0) => {
            let ui = app.global::<Contact>();
            ui.set_follow_items(items);
            ui.set_follow_slots(slots);
            ui.set_follow_phase(list.phase);
            ui.set_follow_error(list.error.as_str().into());
            ui.set_follow_footer(list.footer);
            ui.set_follow_footer_error(list.footer_error.as_str().into());
        }
        Which::Contact(_) => {
            let ui = app.global::<Contact>();
            ui.set_fans_items(items);
            ui.set_fans_slots(slots);
            ui.set_fans_phase(list.phase);
            ui.set_fans_error(list.error.as_str().into());
            ui.set_fans_footer(list.footer);
            ui.set_fans_footer_error(list.footer_error.as_str().into());
        }
    }
}

// ------------------------------------------------------------------ 头像

fn load_faces(s: &State, slot: Slot, from: usize) {
    let Some(list) = list_ref(s, slot) else {
        return;
    };
    let generation = list.generation;
    for row in from..list.cards.row_count() {
        let Some(url) = list
            .cards
            .row_data(row)
            .map(|c| c.face_url.to_string())
            .filter(|u| !u.is_empty())
        else {
            continue;
        };
        if let Some(px) = s.covers.cached(&url) {
            put_face(list, row, &url, px);
            continue;
        }
        let covers = s.covers.clone();
        s.rt.spawn(async move {
            if let Some(px) = covers.load(&url).await {
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| {
                        if let Some(list) = list_ref(s, slot)
                            && list.generation == generation
                        {
                            put_face(list, row, &url, px);
                        }
                    });
                });
            }
        });
    }
}

fn put_face(list: &List, row: usize, url: &str, px: crate::covers::Pixels) {
    if let Some(mut card) = list.cards.row_data(row)
        && card.face_url.as_str() == url
    {
        card.face = Image::from_rgba8(px);
        list.cards.set_row_data(row, card);
    }
}

// ------------------------------------------------------------------ 关注按钮

/// 当前标签第 `row` 行换成新的 `attribute`（关注 / 取关之后）。所有标签里
/// 同一个人都换（基线各子页各管各的；这里顺手保持一致，不影响服务端）。
fn set_attribute(mid: i64, code: i64) {
    with_state(|s| {
        let attribute = user_list::follow_attribute_after_mod(code);
        for t in &mut s.tabs {
            for (row, u) in t.list.items.iter_mut().enumerate() {
                if u.mid == mid {
                    u.attribute = Some(attribute);
                    if let Some(mut c) = t.list.cards.row_data(row) {
                        c.following = user_list::follow_user_is_following(u.attribute);
                        t.list.cards.set_row_data(row, c);
                    }
                }
            }
        }
    });
}

/// 点「关注 / 已关注」（基线 `RequestUtils.actionRelationMod`）。
fn follow_button(i: i32) {
    let Some((user, rt, session)) = usize::try_from(i)
        .ok()
        .and_then(|i| {
            with_state(|s| {
                if !s.owner {
                    return None;
                }
                let u = s.tabs.get(s.current)?.list.items.get(i)?.clone();
                Some((u, s.rt.clone(), s.session.clone()))
            })
        })
        .flatten()
    else {
        return;
    };
    let mid = user.mid;
    if !user_list::follow_user_is_following(user.attribute) {
        rt.spawn(async move {
            let result = relation_mod(&session, mid, RELATION_ACT_FOLLOW).await;
            let _ = slint::invoke_from_event_loop(move || match result {
                Ok(()) => {
                    toast("关注成功");
                    set_attribute(mid, MOD_FOLLOWED);
                }
                Err(e) => toast(e.detail()),
            });
        });
        return;
    }
    // 已关注：先取关系（要知道是不是特别关注），再弹菜单。
    let name = user.uname.unwrap_or_default();
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let anon = session.get().await;
        let ctx = session.context(&anon, api::RELATION);
        let result = bili_api::relation::fetch_relation(&transport, &ctx, mid).await;
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok(r) => show_sheet(mid, name, r.special == Some(1), r.tag),
            Err(e) => toast(e.detail()),
        });
    });
}

fn show_sheet(mid: i64, name: String, special: bool, tags: Option<Vec<i64>>) {
    with_state(|s| s.sheet = Some(Sheet { mid, special, tags }));
    if let Some(app) = window() {
        let ui = app.global::<Follow>();
        ui.set_sheet_special(special);
        // 标题只用来判开没开；昵称为空时也要能弹。
        ui.set_sheet_name(
            if name.is_empty() {
                " ".to_owned()
            } else {
                name
            }
            .into(),
        );
    }
}

/// 菜单开着没有（返回键先关它）。
pub fn sheet_open() -> bool {
    window().is_some_and(|app| !app.global::<Follow>().get_sheet_name().is_empty())
}

pub fn close_sheet() {
    with_state(|s| s.sheet = None);
    if let Some(app) = window() {
        app.global::<Follow>().set_sheet_name("".into());
    }
}

fn sheet_choose(choice: i32) {
    let Some((sheet, rt, session)) = with_state(|s| {
        s.sheet
            .take()
            .map(|sh| (sh, s.rt.clone(), s.session.clone()))
    })
    .flatten() else {
        close_sheet();
        return;
    };
    close_sheet();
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
                let result = match write_context(
                    &session,
                    if add {
                        api::ADD_SPECIAL
                    } else {
                        api::DEL_SPECIAL
                    },
                ) {
                    Ok(ctx) => {
                        let transport = ReqwestTransport::new(TransportConfig::default());
                        bili_api::relation::special_action(&transport, &ctx, mid, add).await
                    }
                    Err(e) => Err(e),
                };
                let _ = slint::invoke_from_event_loop(move || match result {
                    Ok(()) => {
                        toast(&format!("{text}成功"));
                        set_attribute(mid, if add { MOD_SPECIAL_ADDED } else { MOD_FOLLOWED });
                    }
                    Err(e) => toast(e.detail()),
                });
            });
        }
        // 设置分组（#430）：保存后按新分组里有没有特别关注切这一行（基线
        // `afterMod`）。
        1 => crate::follow_tags::open_panel(mid, sheet.tags, move |selected| {
            set_attribute(mid, mine::group_save_mod(&selected));
        }),
        _ => {
            rt.spawn(async move {
                let result = relation_mod(&session, mid, RELATION_ACT_UNFOLLOW).await;
                let _ = slint::invoke_from_event_loop(move || match result {
                    Ok(()) => {
                        toast("取消关注成功");
                        set_attribute(mid, MOD_UNFOLLOWED);
                    }
                    Err(e) => toast(e.detail()),
                });
            });
        }
    }
}

// ------------------------------------------------------------------ 关注搜索

/// 打开关注搜索（基线 `/followSearch`，带关注页的 `mid`）。每次都是新页面。
fn open_search() {
    let mid = with_state(|s| s.mid).unwrap_or(0);
    open_search_for(mid, false);
}

/// 打开搜 `mid` 的关注的搜索页；`pick` 为选人模式（通讯录打开，#560）。
fn open_search_for(mid: i64, pick: bool) {
    with_state(|s| {
        s.search_mid = mid;
        s.search_pick = pick;
        s.keyword.clear();
        s.searched = false;
        s.search.reset();
        publish(s, Which::Search);
    });
    if let Some(app) = window() {
        app.global::<FollowSearch>().set_keyword("".into());
        app.invoke_open_page(SEARCH_PAGE);
    }
}

/// 点搜索结果第 `i` 个人：选人模式交给分享面板（基线 `Get.back(result: …)`，
/// 连同通讯录一起退出），否则进个人空间。
fn search_clicked(i: i32) {
    let picked = with_state(|s| {
        if !s.search_pick {
            return None;
        }
        s.search.items.get(usize::try_from(i).ok()?).cloned()
    })
    .flatten();
    match picked {
        Some(u) => contact::deliver(&u, 2),
        None => open_space(Which::Search, i),
    }
}

/// 回车 / 点搜索：关键字为空什么也不做（基线 `onRefresh`）。
fn submit_search() {
    let Some(keyword) = window().map(|app| app.global::<FollowSearch>().get_keyword().to_string())
    else {
        return;
    };
    let go = with_state(|s| {
        s.keyword = keyword.trim().to_owned();
        if s.keyword.is_empty() {
            return false;
        }
        s.searched = true;
        s.search.reset();
        publish(s, Which::Search);
        true
    })
    .unwrap_or(false);
    if go {
        scroll_top(Which::Search);
        load(Which::Search, true);
    }
}

// ------------------------------------------------------------------ 移除粉丝

/// 长按 / 右键：自己的粉丝才弹「确定移除 某某 ？」（基线 `FansPage.buildItem`）。
fn ask_remove(i: i32) {
    let Some((mid, name)) = usize::try_from(i)
        .ok()
        .and_then(|i| {
            with_state(|s| {
                if !s.fans_owner {
                    return None;
                }
                s.fans
                    .items
                    .get(i)
                    .map(|u| (u.mid, u.uname.clone().unwrap_or_default()))
            })
        })
        .flatten()
    else {
        return;
    };
    with_state(|s| s.pending_remove = Some(mid));
    if let Some(app) = window() {
        app.global::<Fans>()
            .set_confirm_text(format!("确定移除 {name} ？").into());
    }
}

/// 确认框开着没有（返回键先关它）。
pub fn confirm_open() -> bool {
    window().is_some_and(|app| !app.global::<Fans>().get_confirm_text().is_empty())
}

pub fn confirm_cancel() {
    with_state(|s| s.pending_remove = None);
    if let Some(app) = window() {
        app.global::<Fans>().set_confirm_text("".into());
    }
}

fn confirm_remove() {
    let Some((mid, rt, session)) = with_state(|s| {
        s.pending_remove
            .take()
            .map(|m| (m, s.rt.clone(), s.session.clone()))
    })
    .flatten() else {
        confirm_cancel();
        return;
    };
    // 基线的确认框点「确定」先关框再发请求。
    confirm_cancel();
    rt.spawn(async move {
        let result = relation_mod(&session, mid, RELATION_ACT_REMOVE_FAN).await;
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok(()) => {
                with_state(|s| {
                    if let Some(row) = s.fans.items.iter().position(|u| u.mid == mid) {
                        s.fans.items.remove(row);
                        s.fans.cards.remove(row);
                    }
                    publish(s, Which::Fans);
                });
                toast("移除成功");
            }
            Err(e) => toast(e.detail()),
        });
    });
}

// ------------------------------------------------------------------ 调试

/// `KK_NAV` 里 `follow…` 那几个动作，`rest` 是去掉 `follow` 之后的部分。
pub fn debug_run(app: &AppWindow, rest: &str) {
    if crate::follow_tags::debug_run(rest) {
        return;
    }
    if rest.is_empty() {
        open_mine();
    } else if let Some(mid) = rest.strip_prefix('=').and_then(|n| n.parse().ok()) {
        open(mid, None);
    } else if let Some(n) = rest.strip_prefix("-tab=").and_then(|n| n.parse().ok()) {
        select_tab(n);
    } else if let Some(n) = rest.strip_prefix("-button=").and_then(|n| n.parse().ok()) {
        follow_button(n);
    } else if rest == "-order" {
        toggle_order();
    } else if let Some(n) = rest.strip_prefix("-tag-menu=").and_then(|n| n.parse().ok()) {
        tag_menu(n);
    } else if rest == "-tag-sort" {
        sort_tags();
    } else if rest == "-more" {
        app.invoke_show_follow_more_menu();
    } else if rest == "-same-more" {
        same_more();
    } else if let Some(n) = rest
        .strip_prefix("-same-open=")
        .and_then(|n| n.parse().ok())
    {
        same_clicked(n);
    } else if let Some(r) = rest.strip_prefix("-contact") {
        contact::debug_run(r);
    } else if let Some(k) = rest.strip_prefix("-search=") {
        open_search();
        app.global::<FollowSearch>().set_keyword(k.into());
        submit_search();
    }
}

/// `KK_NAV` 里 `fans…` 那几个动作。
pub fn debug_run_fans(rest: &str) {
    if rest.is_empty() {
        open_mine_fans();
    } else if let Some(mid) = rest.strip_prefix('=').and_then(|n| n.parse().ok()) {
        open_fans(mid, None);
    } else if let Some(n) = rest.strip_prefix("-remove=").and_then(|n| n.parse().ok()) {
        ask_remove(n);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bili_domain::user_list::OfficialVerify;

    #[test]
    fn card_texts_and_badges() {
        let mut u = FollowUser {
            mid: 1,
            attribute: Some(-1),
            uname: Some("甲".to_owned()),
            sign: Some(String::new()),
            official_verify: Some(OfficialVerify {
                kind: Some(1),
                desc: None,
            }),
            ..Default::default()
        };
        let c = card(&u, true);
        assert_eq!(c.name.as_str(), "甲");
        assert_eq!(c.sign.as_str(), "");
        assert_eq!(c.verify, 1);
        assert!(c.show_button);
        assert!(!c.following);

        u.attribute = Some(2);
        u.official_verify = Some(OfficialVerify {
            kind: Some(-1),
            desc: None,
        });
        let c = card(&u, false);
        assert_eq!(c.verify, -1);
        assert!(c.following);
        assert!(!c.show_button);
    }

    #[test]
    fn tab_labels_carry_counts() {
        let mut t = GroupTab::all();
        assert_eq!(t.label(), "全部关注");
        t.count = Some(12);
        assert_eq!(t.label(), "全部关注(12)");
    }
}
