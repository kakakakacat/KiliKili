//! UP 主空间页骨架（#459，EPIC #352 模块 6）。
//!
//! 对应基线 `MemberPage` / `MemberController` / `UserInfoCard`。取数在
//! `bili_api::space::fetch_space_page`；关系状态、哪些标签留下、初始落在哪个
//! 标签、取不到资料时的兜底标签都在 `bili_domain::space_rules`（#457）。这里
//! 只管什么时候取、把结果摆到界面上。
//!
//! - **入口**：[`crate::nav::open_space`]（压栈，栈里记 mid）。返回到某个人
//!   的空间时 [`restore`] 按 mid 把缓存的那一份重新摆出来，不重新请求。
//! - **加载**：首屏回来之前整页「加载中」。成功：画用户卡片、按 Rust 给的
//!   标签与初始标签摆标签栏（每次成功都回到初始标签，基线每次成功都重建
//!   `TabController`）。失败：顶部错误条 +「重试」；还没有标签时补兜底标签
//!   （动态 / 投稿 / 收藏 / 追番），已有的标签和资料卡不动（基线 `handleError`）。
//!   失败时同各列表页先自动重试（#376）。
//! - **用户卡片**：只读。昵称、UID 点按复制；关注 / 粉丝数进 #429 的关注 /
//!   粉丝页（别人的是只读），右键看准确数（基线长按 / 右键）。
//! - **写操作**：关注按钮、预约、右上角菜单在 [`crate::space_action`]（#460），
//!   成功后经 [`set_relation`] 等把状态写回来、重摆按钮。
//! - **还没迁移的去处**（点了提示）：共同关注（#468）、看大图、网页与站内跳转。
//!   头像上的「直播中」角标进直播间（#577）。
//!   右上角搜索进 [`crate::space_search`]（#466）。「私信」进 [`crate::whisper::detail`]（#556）。
//! - **各标签的内容**：「主页」在 [`crate::space_home`]（#461），「投稿」在
//!   [`crate::space_video`]（#462），「收藏 / 追番 / 课堂 / 小店」在
//!   [`crate::space_tabs`]（#465），「动态」在 [`crate::space_dyn`]（#499）。
//!
//! 与基线不同的地方：收藏头图（`top_images`）多于一张时基线是可左右滑的轮播
//! 加页码与标题，这里只显示第一张。「偏好的初始标签」与「显示小店」取外观设置
//! （#622）。
//!
//! 调试：`KK_NAV=…:space=<mid>` 打开某人的空间，`space-tab=n` 切标签。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::{display_format, image_url};
use bili_domain::space::{SpacePage, SpaceReservation, SpaceSimpleUser, SpaceTab2};
use bili_domain::space_rules;
use slint::{Color, ComponentHandle, Image, Model, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::{Covers, Pixels};
use crate::retry::LoadError;
use crate::session::Session;
use crate::slots::SlotList;
use crate::{AppWindow, FeedPhase, SlotExtent, Space, SpaceTag};

/// 空间页的页号（`app.slint` 的 `page`）。
pub const SPACE_PAGE: i32 = 29;

/// 记住最近几个人的空间：一路点进别人的空间再一路退回来，常见深度不过几层。
const CACHE: usize = 8;

/// 横条上最多几个头像（基线 `take(3)`）。
const STRIP_FACES: usize = 3;

/// 等高网格 / 列表的槽位一开始按多高估（界面报来格高之前）。
const GRID_ESTIMATE: f32 = 200.;
/// 可见区上下各多摆多远。
const GRID_OVERSCAN: f32 = 600.;

/// 空间页一带等高网格 / 列表的槽位（#938）：投稿、合集、专栏、追番、课堂、投币点赞、
/// 网页投稿、投稿搜索、充电、大航海、勋章墙。列数与格高由界面按宽度算好报来
/// （`CoverSlots` / `SlotArea` 的 `lanes`、`fixed-size`，见 ui/space_slots.slint），
/// 间距都算进格子里，所以这里列数、间距只给初值 1 与 0。只有一种条目。
pub(crate) fn grid_slots<T: Clone + 'static>(
    publish: impl Fn(SlotExtent) + 'static,
) -> Rc<SlotList<T>> {
    Rc::new(SlotList::new(
        virtual_list::Config {
            sizing: virtual_list::Sizing::Fixed(GRID_ESTIMATE),
            lanes: 1,
            spacing: 0.,
            cross_spacing: 0.,
            overscan: GRID_OVERSCAN,
        },
        1,
        |_: &T| 0,
        publish,
    ))
}

/// 一个人的空间：取到的资料、标签与当前状态。
#[derive(Debug, Clone)]
struct View {
    mid: i64,
    /// 最近一次成功的空间主页（`tab2` 已挪进 [`Self::tabs`]）。
    page: Option<SpacePage>,
    tabs: Vec<SpaceTab2>,
    tab: usize,
    /// 界面用的关系状态（`space_rules::space_relation_status`）。
    relation: i64,
    /// 最近一次失败的原因；成功后清掉。
    profile_error: Option<String>,
    /// 首屏回来过（成功或失败）。
    loaded: bool,
    /// 对方关注了我（名片 `relation.is_followed == 1`；移除粉丝后清掉，基线
    /// `isFollowed`）。决定菜单里有没有「移除粉丝」。
    followed_me: bool,
    /// 投稿标签当前或曾经选中过（基线 `Get.isRegistered<MemberContributeCtr>`：
    /// 建过投稿标签才有「网页投稿」）。
    contribute_seen: bool,
    /// 从视频页的 UP 主进来时那条稿件的 aid（基线路由参数 `from_view_aid`）：
    /// 服务端据此把初始标签放在投稿，投稿列表据此定位（#462）。
    from_view_aid: Option<String>,
}

impl View {
    fn new(mid: i64) -> Self {
        Self {
            mid,
            page: None,
            tabs: Vec::new(),
            tab: 0,
            relation: 0,
            profile_error: None,
            loaded: false,
            followed_me: false,
            contribute_seen: false,
            from_view_aid: None,
        }
    }
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    /// 最近看过的几个人，最后一个最新。
    views: Vec<View>,
    /// 当前摆着的是谁。
    current: i64,
    /// 每发一次请求加一，回来时对不上就丢掉。
    generation: u64,
    /// 每摆一次加一：图回来时核对还是不是这一次摆的。
    paint: u64,
    scroll_token: i32,
    charge_faces: std::rc::Rc<VecModel<Image>>,
    guard_faces: std::rc::Rc<VecModel<Image>>,
    followed_faces: std::rc::Rc<VecModel<Image>>,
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

/// 「私信」按钮（#556，基线 `UserInfoCard`）：对方 mid 取自资料卡，登录了才进。
fn message() {
    let peer = with_state(|s| {
        let page = current_ref(s)?.page.as_ref()?;
        let card = page.card.as_ref()?;
        let mid = card.mid.as_deref()?.trim().parse::<i64>().ok()?;
        let live = page.live.as_ref().is_some_and(|l| l.live_status == Some(1));
        Some((
            mid,
            card.name.clone().unwrap_or_default(),
            card.face.clone(),
            live,
        ))
    })
    .flatten();
    if let Some((mid, name, face, live)) = peer {
        crate::whisper::detail::open_from_space(mid, name, face, live);
    }
}

/// 头像上的「直播中」角标（基线 `PendantAvatar._buildLive`）：只在播时才有
/// 房间号，点了进直播间。
fn live() {
    let room = with_state(|s| {
        let live = current_ref(s)?.page.as_ref()?.live.as_ref()?;
        if live.live_status == Some(1) {
            live.room_id
        } else {
            None
        }
    })
    .flatten();
    if let Some(room) = room {
        crate::live_room::open_live_room(room);
    }
}

fn not_migrated(what: &str) {
    toast(&format!("「{what}」还没迁移到这个版本"));
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let ui = app.global::<Space>();
    let charge_faces = std::rc::Rc::new(VecModel::default());
    let guard_faces = std::rc::Rc::new(VecModel::default());
    let followed_faces = std::rc::Rc::new(VecModel::default());
    ui.set_charge_faces(charge_faces.clone().into());
    ui.set_guard_faces(guard_faces.clone().into());
    ui.set_followed_faces(followed_faces.clone().into());
    ui.on_retry(reload);
    ui.on_refresh(reload);
    ui.on_select_tab(select_tab);
    ui.on_copy_name(|| copy(|p| p.card.as_ref()?.name.clone()));
    ui.on_copy_uid(|| copy(|p| p.card.as_ref()?.mid.clone()));
    ui.on_count(count);
    ui.on_count_detail(count_detail);
    ui.on_follow(crate::space_action::follow);
    ui.on_message(message);
    ui.on_avatar(|| not_migrated("看大图"));
    ui.on_banner_clicked(|| not_migrated("看大图"));
    ui.on_live(live);
    ui.on_medal(crate::medal_wall::open_current);
    ui.on_strip(|i| {
        if i == 0 {
            crate::space_rank::open_upower_current();
        } else {
            crate::space_rank::open_guard_current();
        }
    });
    ui.on_followed(followed);
    ui.on_tag(|_| not_migrated("站内跳转"));
    ui.on_fan_medal_clicked(|| not_migrated("粉丝勋章"));
    ui.on_pr(|| not_migrated("网页"));
    ui.on_reserve(crate::space_action::open_reserves);
    ui.on_search(crate::space_search::open_current);
    ui.on_more(crate::space_action::open_menu);
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        views: Vec::new(),
        current: 0,
        generation: 0,
        paint: 0,
        scroll_token: 0,
        charge_faces,
        guard_faces,
        followed_faces,
    }));
}

fn current(s: &mut State) -> Option<&mut View> {
    let mid = s.current;
    s.views.iter_mut().find(|v| v.mid == mid)
}

fn current_ref(s: &State) -> Option<&View> {
    s.views.iter().find(|v| v.mid == s.current)
}

/// 记住这一份，挤掉最旧的。
fn remember(s: &mut State, view: View) {
    s.views.retain(|v| v.mid != view.mid);
    s.views.push(view);
    if s.views.len() > CACHE {
        s.views.remove(0);
    }
}

// ------------------------------------------------------------------ 打开

/// 打开某人的空间（[`crate::nav::open_space`] 调）：每次都是新页面，重新取。
/// `from_view_aid` 是从视频页的 UP 主进来时那条稿件的 aid。
pub fn open(mid: i64, from_view_aid: Option<i64>) {
    with_state(|s| {
        s.current = mid;
        let mut view = View::new(mid);
        view.from_view_aid = from_view_aid.map(|a| a.to_string());
        remember(s, view);
        s.scroll_token = s.scroll_token.wrapping_add(1);
        publish(s);
    });
    fetch();
}

/// 返回到某人的空间：缓存里有就照原样摆，没有（被挤掉了）就重新取。
pub fn restore(mid: i64) {
    let hit = with_state(|s| {
        let view = s.views.iter().find(|v| v.mid == mid)?.clone();
        s.current = mid;
        remember(s, view);
        publish(s);
        Some(())
    })
    .flatten();
    if hit.is_none() {
        open(mid, None);
    }
}

/// 重试 / 刷新：已加载的资料和标签留着，回来再换（基线 `onReload`）。停在
/// 「动态」标签上时动态列表一起刷新（基线下拉刷新的是标签里的列表）。
fn reload() {
    fetch();
    let on_dyn = with_state(|s| {
        current_ref(s)
            .and_then(|v| v.tabs.get(v.tab))
            .is_some_and(|t| t.param.as_deref() == Some(DYN_PARAM))
    })
    .unwrap_or(false);
    if on_dyn {
        crate::space_dyn::refresh_space();
    }
}

/// 「动态」标签的 `param`（基线 `'dynamic' => MemberDynamicsPage`）。
const DYN_PARAM: &str = "dynamic";

/// 切到第 `i` 个标签（标签栏点按；主页「查看更多」也走这里，#461）。
pub fn select_tab(i: i32) {
    with_state(|s| {
        let Some(view) = current(s) else { return };
        let Some(i) = usize::try_from(i).ok().filter(|i| *i < view.tabs.len()) else {
            return;
        };
        view.tab = i;
        note_contribute(view);
        if let Some(app) = s.window.upgrade() {
            app.global::<Space>().set_tab(i32::try_from(i).unwrap_or(0));
        }
        show_contribute(s);
    });
}

/// 把投稿标签的二级标签与是否当前标签交给 [`crate::space_video`]（#462）。
fn show_contribute(s: &State) {
    let Some(view) = current_ref(s) else { return };
    let contribute = view
        .tabs
        .iter()
        .find(|t| t.param.as_deref() == Some("contribute"));
    let active = view
        .tabs
        .get(view.tab)
        .is_some_and(|t| t.param.as_deref() == Some("contribute"));
    let page = view.page.as_ref();
    crate::space_video::show(&crate::space_video::Shown {
        mid: view.mid,
        name: page
            .and_then(|p| p.card.as_ref())
            .and_then(|c| c.name.as_deref()),
        from_view_aid: view.from_view_aid.as_deref(),
        items: contribute.map(|t| t.items.as_slice()).unwrap_or_default(),
        has_season_or_series: page.is_some_and(|p| p.has_season_or_series),
        active,
    });
    // 动态（#499）。
    crate::space_dyn::show_space(
        view.mid,
        view.tabs
            .get(view.tab)
            .is_some_and(|t| t.param.as_deref() == Some(DYN_PARAM)),
    );
    // 收藏 / 追番 / 课堂 / 小店（#465）。
    crate::space_tabs::show(
        view.mid,
        view.tabs.get(view.tab).and_then(|t| t.param.as_deref()),
        page.and_then(|p| p.season.as_ref()),
    );
}

// ------------------------------------------------------------------ 取数

fn fetch() {
    let Some((mid, from_view_aid, generation, rt, session)) = with_state(|s| {
        s.generation += 1;
        let from = current_ref(s).and_then(|v| v.from_view_aid.clone());
        (s.current > 0).then(|| {
            (
                s.current,
                from,
                s.generation,
                s.rt.clone(),
                s.session.clone(),
            )
        })
    })
    .flatten() else {
        return;
    };
    rt.spawn(async move {
        let sess = &session;
        let from = from_view_aid.as_deref();
        let result = crate::retry::auto_retry(
            "空间主页",
            true,
            |_: &SpacePage| false,
            || async move {
                let r = fetch_page(sess, mid, from).await;
                if r.is_err() {
                    sess.invalidate();
                }
                r
            },
        )
        .await;
        let _ = slint::invoke_from_event_loop(move || finish(mid, generation, result));
    });
}

/// 取空间主页（基线 `RustSpace.spacePage`）：挂在 app 域上、APP 签名，不带
/// Web cookie，凭主账号的 `access_key` 认人（基线写死 `Accounts.main`）。
async fn fetch_page(
    session: &Session,
    mid: i64,
    from_view_aid: Option<&str>,
) -> Result<SpacePage, LoadError> {
    let anon = session.get().await;
    let account = session.main_account();
    let mut ctx = account
        .as_ref()
        .and_then(bili_api::account_request::web_context)
        .unwrap_or_else(|| Session::anonymous_context(&anon));
    bili_api::video_rcmd::APP_BASE_URL.clone_into(&mut ctx.base_url);
    ctx.cookie = None;
    let access_key = bili_api::account_request::access_key(account.as_ref());
    let transport = ReqwestTransport::new(TransportConfig::default());
    Ok(bili_api::space::fetch_space_page(
        &transport,
        &ctx,
        mid,
        from_view_aid,
        access_key.as_deref(),
        bili_api::defaults::APP_KEY,
        bili_api::defaults::APP_SEC,
        chrono::Utc::now().timestamp(),
    )
    .await?)
}

fn finish(mid: i64, generation: u64, result: Result<SpacePage, LoadError>) {
    with_state(|s| {
        if s.generation != generation || s.current != mid {
            return;
        }
        let Some(view) = current(s) else { return };
        view.loaded = true;
        match result {
            Ok(mut page) => {
                // `None` 表示沿用当前值。
                if let Some(status) = space_rules::space_relation_status(&page) {
                    view.relation = status;
                }
                // 外观设置「用户页默认展示TAB」「显示UP主页小店TAB」（#622）。
                let settings = crate::store::current_settings();
                let layout = space_rules::space_tab_layout(
                    std::mem::take(&mut page.tab2),
                    page.has_item,
                    page.default_tab.as_deref(),
                    space_rules::member_tab_param(settings.int("memberTab")),
                    settings.bool("showMemberShop"),
                );
                if !layout.tabs.is_empty() {
                    view.tabs = layout.tabs;
                    view.tab = layout.initial_index;
                    note_contribute(view);
                }
                view.followed_me = page
                    .card
                    .as_ref()
                    .and_then(|c| c.relation.as_ref())
                    .and_then(|r| r.is_followed)
                    == Some(1);
                view.page = Some(page);
                view.profile_error = None;
            }
            Err(e) => {
                eprintln!("[space] 空间主页失败：{}", e.message);
                view.profile_error = Some(e.message);
                // 各标签独立取数，资料失败不能清掉已有的标签（基线
                // `handleError`）；还没有标签时补兜底标签。
                if view.tabs.is_empty() {
                    view.tabs = space_rules::space_fallback_tab2();
                    view.tab = 0;
                }
            }
        }
        publish(s);
    });
}

fn note_contribute(view: &mut View) {
    if view
        .tabs
        .get(view.tab)
        .and_then(|t| t.param.as_deref())
        .is_some_and(|p| p == "contribute")
    {
        view.contribute_seen = true;
    }
}

// ------------------------------------------------------------------ 写操作的接口

/// 当前这个人，给 [`crate::space_action`] 用。
#[derive(Debug, Clone)]
pub struct Snapshot {
    pub mid: i64,
    pub name: Option<String>,
    pub owner: bool,
    pub relation: i64,
    pub followed_me: bool,
    pub vip: bool,
    pub contribute_seen: bool,
    pub reservations: Vec<SpaceReservation>,
}

/// 当前摆着的这个人；还没打开过空间时为 `None`。
pub fn snapshot() -> Option<Snapshot> {
    with_state(|s| {
        let owner = is_owner(s);
        let view = current_ref(s)?;
        let page = view.page.as_ref();
        let card = page.and_then(|p| p.card.as_ref());
        Some(Snapshot {
            mid: view.mid,
            name: card.and_then(|c| c.name.clone()),
            owner,
            relation: view.relation,
            followed_me: view.followed_me,
            vip: card.and_then(|c| c.vip_status).unwrap_or(0) > 0,
            contribute_seen: view.contribute_seen,
            reservations: page.map(|p| p.reservations.clone()).unwrap_or_default(),
        })
    })
    .flatten()
}

/// 头部充电 / 大航海横条与勋章墙要的：当前这个人的 mid、昵称、充电人数
/// （`elec.total`）与大航海人数（服务端拼好的字），#467。
pub struct RankEntry {
    pub mid: i64,
    pub name: String,
    pub charge_total: Option<i64>,
    pub guard_count: Option<String>,
}

/// 当前摆着的这个人；还没取到资料时为 `None`。
pub fn rank_entry() -> Option<RankEntry> {
    with_state(|s| {
        let view = current_ref(s)?;
        let page = view.page.as_ref()?;
        Some(RankEntry {
            mid: view.mid,
            name: page
                .card
                .as_ref()
                .and_then(|c| c.name.clone())
                .unwrap_or_default(),
            charge_total: page.elec.as_ref().and_then(|e| e.total),
            guard_count: page.guard.as_ref().and_then(|g| g.count.clone()),
        })
    })
    .flatten()
}

/// 写操作成功后改关系状态（`mid` 那个人，不论现在摆的是不是他）。
pub fn set_relation(mid: i64, status: i64) {
    edit(mid, |v| v.relation = status);
}

/// 移除粉丝成功：清掉「对方关注了我」、互关退回单向关注。
pub fn fan_removed(mid: i64) {
    edit(mid, |v| {
        v.followed_me = false;
        v.relation = space_rules::space_relation_after_remove_fan(v.relation);
    });
}

/// 预约 / 取消预约成功：第 `i` 条的人数与状态（基线就地改 `total` / `isFollow`）。
pub fn set_reservation(mid: i64, i: usize, total: i64, is_follow: bool) {
    edit(mid, |v| {
        if let Some(r) = v.page.as_mut().and_then(|p| p.reservations.get_mut(i)) {
            r.total = total;
            r.is_follow = is_follow;
        }
    });
}

fn edit(mid: i64, f: impl FnOnce(&mut View)) {
    with_state(|s| {
        let Some(view) = s.views.iter_mut().find(|v| v.mid == mid) else {
            return;
        };
        f(view);
        if s.current == mid {
            publish_buttons(s);
        }
    });
}

fn is_owner(s: &State) -> bool {
    s.session
        .main_account()
        .and_then(|a| a.mid())
        .is_some_and(|m| m == s.current)
}

// ------------------------------------------------------------------ 摆放

/// `#RRGGBB` 转颜色（基线 `ColourUtils.parseColor`，不透明）。解析不出来时
/// 为 `None`，调用方退回主题色。
fn parse_color(text: &str) -> Option<Color> {
    let hex = text.trim().strip_prefix('#')?;
    let v = u32::from_str_radix(hex, 16).ok()?;
    let [_, r, g, b] = v.to_be_bytes();
    Some(Color::from_rgb_u8(r, g, b))
}

fn thumb(url: Option<&str>) -> String {
    url.filter(|u| !u.is_empty())
        .map(|u| image_url::thumbnail(u, image_url::DEFAULT_QUALITY))
        .unwrap_or_default()
}

/// 关注按钮的字与图标（基线 `_buildRight`）。
pub(crate) fn follow_button(owner: bool, relation: i64) -> (&'static str, i32) {
    if owner {
        return ("编辑资料", 0);
    }
    let text = match relation {
        0 | space_rules::RELATION_BLOCKED_BY_THEM => "关注",
        1 => "悄悄关注",
        space_rules::RELATION_FOLLOWING => "已关注",
        space_rules::RELATION_MUTUAL | 6 => "已互关",
        space_rules::RELATION_BLOCKED => "移除黑名单",
        space_rules::RELATION_SPECIAL => "特别关注",
        _ => "",
    };
    let icon = if relation == space_rules::RELATION_BLOCKED_BY_THEM {
        1
    } else if relation != 0 && relation != space_rules::RELATION_BLOCKED {
        2
    } else {
        0
    };
    (text, icon)
}

fn faces(users: &[SpaceSimpleUser]) -> Vec<String> {
    users
        .iter()
        .take(STRIP_FACES)
        .map(|u| thumb(u.face.as_deref()))
        .collect()
}

/// 要贴到哪里的一张图。
#[derive(Debug, Clone, Copy)]
enum Slot {
    Banner,
    BannerNight,
    Face,
    Pendant,
    PrIcon,
    Charge(usize),
    Guard(usize),
    Followed(usize),
}

/// 把当前这个人摆到页面上，并开始取图。
#[allow(clippy::too_many_lines)] // 一张卡片几十个字段，逐个搬，拆开反而难对照基线
fn publish(s: &mut State) {
    s.paint = s.paint.wrapping_add(1);
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<Space>();
    let Some(view) = current_ref(s).cloned() else {
        return;
    };
    ui.set_scroll_token(s.scroll_token);
    ui.set_phase(if view.loaded {
        FeedPhase::Ready
    } else {
        FeedPhase::Loading
    });
    ui.set_profile_error(view.profile_error.clone().unwrap_or_default().into());
    let titles: Vec<SharedString> = view
        .tabs
        .iter()
        .map(|t| t.title.clone().unwrap_or_default().into())
        .collect();
    ui.set_tabs(ModelRc::new(VecModel::from(titles)));
    let params: Vec<SharedString> = view
        .tabs
        .iter()
        .map(|t| t.param.clone().unwrap_or_default().into())
        .collect();
    ui.set_tab_params(ModelRc::new(VecModel::from(params)));
    ui.set_tab(i32::try_from(view.tab).unwrap_or(0));
    publish_buttons(s);
    crate::space_home::show(view.page.as_ref(), &view.tabs, is_owner(s));
    show_contribute(s);

    let page = view.page.as_ref();
    let card = page.and_then(|p| p.card.as_ref());
    let name = card.and_then(|c| c.name.clone());
    ui.set_has_card(card.is_some());
    ui.set_title(name.clone().unwrap_or_else(|| "用户空间".to_owned()).into());
    ui.set_reserve_count(page.map_or(0, |p| i32::try_from(p.reservations.len()).unwrap_or(0)));

    // 清掉上一个人的图，等这一份的回来。
    ui.set_banner(Image::default());
    ui.set_banner_night(Image::default());
    ui.set_face(Image::default());
    ui.set_pendant(Image::default());
    ui.set_pr_icon(Image::default());

    let mut images: Vec<(String, Slot)> = Vec::new();
    let (Some(page), Some(card)) = (page, card) else {
        s.charge_faces.set_vec(Vec::new());
        s.guard_faces.set_vec(Vec::new());
        s.followed_faces.set_vec(Vec::new());
        return;
    };

    // 头图：有收藏头图用第一张、不蒙色；否则白天 / 夜间两张、蒙色。
    let images_meta = page.images.as_ref();
    match images_meta.and_then(|i| i.top_images.first()) {
        Some(top) => {
            ui.set_banner_filter(false);
            let url = thumb(Some(&top.header));
            images.push((url.clone(), Slot::Banner));
            images.push((url, Slot::BannerNight));
        }
        None => {
            ui.set_banner_filter(true);
            let day = thumb(images_meta.and_then(|i| i.img_url.as_deref()));
            let night = thumb(images_meta.and_then(|i| i.night_img_url.as_deref()));
            images.push((day.clone(), Slot::Banner));
            images.push((
                if night.is_empty() { day } else { night },
                Slot::BannerNight,
            ));
        }
    }

    images.push((thumb(card.face.as_deref()), Slot::Face));
    let pendant = card
        .pendant_image
        .as_deref()
        .filter(|url| !url.is_empty())
        .map(|url| image_url::animated_thumbnail(url, image_url::DEFAULT_QUALITY))
        .unwrap_or_default();
    ui.set_has_pendant(!pendant.is_empty());
    ui.set_pendant_url(pendant.as_str().into());
    images.push((pendant, Slot::Pendant));
    // 角标（基线 `PendantAvatar`）：认证优先，其次大会员。
    let badge = match card.official_type {
        Some(0) => 2,
        Some(1) => 3,
        Some(t) if t >= 0 => 0,
        _ => i32::from(card.vip_status.unwrap_or(0) > 0),
    };
    ui.set_badge(badge);
    ui.set_living(page.live.as_ref().is_some_and(|l| l.live_status == Some(1)));

    ui.set_name(name.unwrap_or_default().into());
    ui.set_name_vip(card.vip_status.unwrap_or(-1) > 0 && card.vip_type == Some(2));
    ui.set_level(i32::try_from(card.level.unwrap_or(0)).unwrap_or(0));
    ui.set_senior(card.level_identity == Some(2));
    ui.set_vip_label(if card.vip_status == Some(1) {
        card.vip_label_text
            .clone()
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "大会员".to_owned())
            .into()
    } else {
        SharedString::new()
    });
    match card
        .live_medal
        .as_ref()
        .and_then(|m| Some((m.name.clone()?, m.level?, m)))
    {
        Some((medal, level, m)) => {
            ui.set_medal_name(medal.into());
            ui.set_medal_level(level.to_string().into());
            let theme = app.global::<crate::Theme>();
            ui.set_medal_bg(
                m.color
                    .as_deref()
                    .and_then(parse_color)
                    .unwrap_or_else(|| theme.get_secondary_container()),
            );
            ui.set_medal_fg(
                m.name_color
                    .as_deref()
                    .and_then(parse_color)
                    .unwrap_or_else(|| theme.get_on_secondary_container()),
            );
        }
        None => ui.set_medal_name(SharedString::new()),
    }
    ui.set_official(
        card.official_splice_title
            .clone()
            .filter(|_| card.official_desc.as_ref().is_some_and(|d| !d.is_empty()))
            .unwrap_or_default()
            .into(),
    );
    ui.set_official_type(i32::try_from(card.official_type.unwrap_or(0)).unwrap_or(0));
    ui.set_sign(collapse_blank_lines(card.sign.as_deref().unwrap_or_default()).into());

    let charges = page
        .elec
        .as_ref()
        .map(|e| faces(&e.list))
        .unwrap_or_default();
    ui.set_charge_count(
        page.elec
            .as_ref()
            .and_then(|e| e.total)
            .map(display_format::count)
            .unwrap_or_default()
            .into(),
    );
    let guards = page
        .guard
        .as_ref()
        .map(|g| faces(&g.items))
        .unwrap_or_default();
    // 人数是服务端拼好的字（「2人加入大航海」里抠出来的数字）。
    ui.set_guard_count(
        page.guard
            .as_ref()
            .and_then(|g| g.count.clone())
            .unwrap_or_default()
            .into(),
    );
    let followed = card
        .followed_by
        .as_ref()
        .map(|f| f.items.as_slice())
        .unwrap_or_default();
    let followed_urls = faces(followed);
    ui.set_followed_names(
        followed
            .iter()
            .take(STRIP_FACES)
            .map(|u| u.name.clone().unwrap_or_default())
            .collect::<Vec<_>>()
            .join("、")
            .into(),
    );
    ui.set_followed_suffix(
        if followed.len() > STRIP_FACES {
            format!("等{}人也关注了TA", followed.len())
        } else {
            "也关注了TA".to_owned()
        }
        .into(),
    );
    for (model, urls) in [
        (&s.charge_faces, &charges),
        (&s.guard_faces, &guards),
        (&s.followed_faces, &followed_urls),
    ] {
        model.set_vec(vec![Image::default(); urls.len()]);
    }
    images.extend(
        charges
            .into_iter()
            .enumerate()
            .map(|(i, u)| (u, Slot::Charge(i))),
    );
    images.extend(
        guards
            .into_iter()
            .enumerate()
            .map(|(i, u)| (u, Slot::Guard(i))),
    );
    images.extend(
        followed_urls
            .into_iter()
            .enumerate()
            .map(|(i, u)| (u, Slot::Followed(i))),
    );

    ui.set_uid(card.mid.clone().unwrap_or_default().into());
    let tags: Vec<SpaceTag> = card
        .tags
        .iter()
        .map(|t| SpaceTag {
            title: t.title.clone().unwrap_or_default().into(),
            link: t.uri.as_ref().is_some_and(|u| !u.is_empty()),
        })
        .collect();
    ui.set_tags(ModelRc::new(VecModel::from(tags)));
    ui.set_fan_medal(page.medal == Some(1));
    ui.set_silence(card.silence == Some(1));

    match card
        .pr_info
        .as_ref()
        .filter(|p| p.content.as_ref().is_some_and(|c| !c.is_empty()))
    {
        Some(pr) => {
            let theme = app.global::<crate::Theme>();
            let fg = |c: &str| parse_color(c).unwrap_or_else(|| theme.get_on_surface());
            let bg = |c: &str| parse_color(c).unwrap_or(Color::from_argb_u8(0, 0, 0, 0));
            ui.set_pr_text(pr.content.clone().unwrap_or_default().into());
            ui.set_pr_link(pr.url.as_ref().is_some_and(|u| !u.is_empty()));
            ui.set_pr_fg(fg(&pr.text_color));
            ui.set_pr_bg(bg(&pr.bg_color));
            ui.set_pr_fg_night(fg(&pr.text_color_night));
            ui.set_pr_bg_night(bg(&pr.bg_color_night));
            // 夜间图标优先（基线），这里不随主题切换，取有的那张。
            let dark = theme.get_dark();
            let icon = if dark && pr.icon_night.as_ref().is_some_and(|i| !i.is_empty()) {
                pr.icon_night.as_deref()
            } else {
                pr.icon.as_deref()
            };
            let icon = thumb(icon);
            ui.set_has_pr_icon(!icon.is_empty());
            images.push((icon, Slot::PrIcon));
        }
        None => {
            ui.set_pr_text(SharedString::new());
            ui.set_has_pr_icon(false);
        }
    }

    let num = |n: Option<i64>| n.map(display_format::count).unwrap_or_default();
    ui.set_following(num(card.attention).into());
    ui.set_fans(num(card.fans).into());
    ui.set_likes(num(card.like_num).into());

    for (url, slot) in images {
        load_image(s, url, slot);
    }
}

/// 关注按钮（换人、写操作成功后都调）。
fn publish_buttons(s: &State) {
    let (Some(app), Some(view)) = (s.window.upgrade(), current_ref(s)) else {
        return;
    };
    let ui = app.global::<Space>();
    let owner = is_owner(s);
    ui.set_owner(owner);
    let (text, icon) = follow_button(owner, view.relation);
    ui.set_follow_text(if text.is_empty() {
        view.relation.to_string().into()
    } else {
        text.into()
    });
    ui.set_follow_icon(icon);
    ui.set_follow_active(!owner && view.relation != 0);
    ui.set_follow_enabled(owner || view.relation != space_rules::RELATION_BLOCKED_BY_THEM);
}

/// 签名：去掉首尾空白，连续空行并成一个换行（基线 `_buildSign`）。
///
/// 暂留宿主（AGENTS.md §2）：基线是 `user_info_card.dart` 里的一行正则。待下沉
/// Rust（`bili_domain::space_rules`）。
fn collapse_blank_lines(sign: &str) -> String {
    let mut out = String::new();
    let mut newlines = 0;
    for c in sign.trim().chars() {
        if c == '\n' {
            newlines += 1;
            if newlines == 1 {
                out.push('\n');
            }
        } else {
            newlines = 0;
            out.push(c);
        }
    }
    out
}

fn paint(s: &State, slot: Slot, px: Pixels) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<Space>();
    let image = Image::from_rgba8(px);
    let set = |model: &VecModel<Image>, i: usize| {
        if i < model.row_count() {
            model.set_row_data(i, image.clone());
        }
    };
    match slot {
        Slot::Banner => ui.set_banner(image),
        Slot::BannerNight => ui.set_banner_night(image),
        Slot::Face => ui.set_face(image),
        Slot::Pendant => ui.set_pendant(image),
        Slot::PrIcon => ui.set_pr_icon(image),
        Slot::Charge(i) => set(&s.charge_faces, i),
        Slot::Guard(i) => set(&s.guard_faces, i),
        Slot::Followed(i) => set(&s.followed_faces, i),
    }
}

fn load_image(s: &State, url: String, slot: Slot) {
    if url.is_empty() {
        return;
    }
    // 缓存命中时直接用手上的 `s` 贴：调用方（`publish`）正借着 STATE。
    if let Some(px) = s.covers.cached(&url) {
        paint(s, slot, px);
        return;
    }
    let token = s.paint;
    let covers = s.covers.clone();
    s.rt.spawn(async move {
        if let Some(px) = covers.load(&url).await {
            let _ = slint::invoke_from_event_loop(move || {
                with_state(|s| {
                    if s.paint == token {
                        paint(s, slot, px);
                    }
                });
            });
        }
    });
}

// ------------------------------------------------------------------ 点击

fn copy(pick: impl FnOnce(&SpacePage) -> Option<String>) {
    let text = with_state(|s| current_ref(s)?.page.as_ref().and_then(pick)).flatten();
    if let (Some(text), Some(app)) = (text.filter(|t| !t.is_empty()), window()) {
        crate::share::copy_text(&app, &text, "已复制");
    }
}

/// 0 关注、1 粉丝：进 #429 的关注 / 粉丝页（别人的只读）；2 获赞不响应。
fn count(i: i32) {
    let Some((mid, name)) = with_state(|s| {
        let view = current_ref(s)?;
        let name = view.page.as_ref()?.card.as_ref()?.name.clone();
        Some((view.mid, name))
    })
    .flatten() else {
        return;
    };
    match i {
        0 => crate::follow::open(mid, name),
        1 => crate::follow::open_fans(mid, name),
        _ => {}
    }
}

/// 「xx 等人也关注了TA」：进 #468 的列表（基线 `FollowedPage.toFollowedPage`
/// 带名片的 mid 与昵称）。
fn followed() {
    let Some((mid, name)) = with_state(|s| {
        let view = current_ref(s)?;
        let name = view.page.as_ref()?.card.as_ref()?.name.clone();
        Some((view.mid, name))
    })
    .flatten() else {
        return;
    };
    crate::follow_type::open_followed(mid, name);
}

/// 右键看准确数（基线长按 / 右键：「粉丝: 12345」）。
fn count_detail(i: i32) {
    let Some(card) = with_state(|s| current_ref(s)?.page.as_ref()?.card.clone()).flatten() else {
        return;
    };
    let (label, n) = match i {
        0 => ("关注", card.attention),
        1 => ("粉丝", card.fans),
        _ => ("获赞", card.like_num),
    };
    toast(&format!(
        "{label}: {}",
        n.map_or_else(|| "null".to_owned(), |n| n.to_string())
    ));
}

// ------------------------------------------------------------------ 调试

/// `KK_NAV` 的 `space…`（`rest` 是去掉 `space` 之后的部分）：`=<mid>` 打开，
/// `-tab=n` 切标签。
pub fn debug_run(rest: &str) {
    if let Some((mid, aid)) = rest
        .strip_prefix("-from=")
        .and_then(|r| r.split_once('-'))
        .and_then(|(m, a)| Some((m.parse::<i64>().ok()?, a.parse::<i64>().ok()?)))
    {
        crate::nav::open_space_from(mid, aid);
        return;
    }
    if crate::space_action::debug_run(rest)
        || rest
            .strip_prefix("-video")
            .is_some_and(crate::space_video::debug_run)
        || rest
            .strip_prefix("-posts")
            .is_some_and(crate::space_posts::debug_run)
        || rest
            .strip_prefix("-home")
            .is_some_and(crate::space_home::debug_run)
        || rest
            .strip_prefix("-arc")
            .is_some_and(crate::space_arc::debug_run)
        || rest
            .strip_prefix("-upower")
            .is_some_and(crate::space_rank::debug_upower)
        || rest
            .strip_prefix("-guard")
            .is_some_and(crate::space_rank::debug_guard)
        || rest
            .strip_prefix("-medal")
            .is_some_and(crate::medal_wall::debug_run)
        || rest
            .strip_prefix("-web")
            .is_some_and(crate::space_web::debug_run)
        || rest
            .strip_prefix("-search")
            .is_some_and(crate::space_search::debug_run)
        || rest
            .strip_prefix("-tabs")
            .is_some_and(crate::space_tabs::debug_run)
    {
        return;
    }
    if let Some(mid) = rest.strip_prefix('=').and_then(|m| m.parse::<i64>().ok()) {
        crate::nav::open_space(mid);
    } else if let Some(n) = rest.strip_prefix("-tab=").and_then(|n| n.parse().ok()) {
        select_tab(n);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_parse_like_the_baseline() {
        assert_eq!(
            parse_color("#FF6699"),
            Some(Color::from_rgb_u8(0xff, 0x66, 0x99))
        );
        assert_eq!(parse_color("oops"), None);
        assert_eq!(parse_color(""), None);
    }

    #[test]
    fn sign_collapses_blank_lines() {
        assert_eq!(collapse_blank_lines("  a\n\n\nb\nc  "), "a\nb\nc");
    }

    #[test]
    fn follow_button_matches_the_baseline_labels() {
        assert_eq!(follow_button(true, 2), ("编辑资料", 0));
        assert_eq!(follow_button(false, 0), ("关注", 0));
        assert_eq!(follow_button(false, -1), ("关注", 1));
        assert_eq!(follow_button(false, 2), ("已关注", 2));
        assert_eq!(follow_button(false, 4), ("已互关", 2));
        assert_eq!(follow_button(false, 128), ("移除黑名单", 0));
        assert_eq!(follow_button(false, -10), ("特别关注", 2));
    }
}
