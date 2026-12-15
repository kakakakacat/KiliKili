//! UP 主空间的「收藏」「追番」「课堂」「小店」四个一级标签（#465，EPIC #352 模块 6）。
//!
//! 对应基线 `MemberFavorite` / `MemberBangumi` / `MemberCheese` / `MemberShop`。
//! 由 [`crate::space`] 在摆标签、切标签时经 [`show`] 交过来；列表按（mid, 标签）
//! 缓存最近几份（基线 keep-alive）。
//!
//! - **收藏**：首屏一次取两组（`bili_api::fav::space_fav_request`：TA 的收藏夹、
//!   TA 订阅的合集），首屏到底看 `space_fav_group_is_end`；组底「查看更多内容」
//!   手动翻页（收藏夹 `fav_folder_list_request` 读成 `SubItem`，订阅
//!   `user::fetch_sub_list`，都从第 2 页起），翻页到底看 `space_fav_more_is_end`，
//!   失败即到底并提示（基线 `_loadMore`）。哪一类、点开去哪在
//!   `space_rules::space_fav_item_kind` / `space_fav_item_open`：收藏夹进收藏夹详情
//!   （#424，是不是本人由详情页判，别人的只读），合集进订阅详情（#428）。在详情页
//!   删掉收藏夹后经 [`folder_deleted`] 从第一组摘掉（基线 `removeFav`）。
//! - **追番**：空间主页带回的第一页（`SpacePage::season`）直接用，从第 2 页接着取
//!   （基线同）；到底看 `space_bangumi_is_end` 或空页。
//! - **课堂**：每页 30，到底看 `has_next == false` 或空页；角标文字
//!   `space_cheese_marks`。
//! - **小店**：会员购接口，挂在 `mall.bilibili.com`、App 签名；只取一页（接口没有
//!   页码，基线翻页会把同一页再取一遍）。底部「查看更多」用服务端给的网址。
//! - 首屏空或失败按 `crate::retry` 自动重试；对方隐私关闭时服务端给空或报错，
//!   分别显示「没有数据」与错误文案 + 重试。
//!
//! **点开去哪**：番剧进番剧页（#904），课程进课堂页（#919）；（与基线的差异）
//! 小店商品与「查看更多」基线开内置网页，这里交给系统浏览器。长按存封面、折叠
//! 收藏夹组时滚回顶部都没有做；小店各格等高（基线是瀑布流）。
//!
//! 调试：`KK_NAV=…:space-tabs-open=g-i|-toggle=g|-group-more=g|-click=n|-more|
//! -shop-more`。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::space::SpaceArchiveKind;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::display_format;
use bili_domain::fav::SpaceFavGroup as FavGroupData;
use bili_domain::space::{
    SpaceArchiveItem, SpaceArchivePage, SpaceCheeseItem, SpaceCheesePage, SpaceShopItem,
    SpaceShopPage, SpaceVideoBlock,
};
use bili_domain::space_rules::{self, SpaceFavItemKind, SpaceFavItemOpen};
use bili_domain::user::{SubItem, SubList};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::{Covers, Pixels};
use crate::retry::LoadError;
use crate::session::{Session, api};
use crate::slots::SlotList;
use crate::{
    AppWindow, FeedPhase, FooterPhase, SpaceFavGroup, SpaceHomeCard, SpaceShopCard, SpaceTabs,
    SubCard,
};

/// 缓存几份列表（同 [`crate::space_posts`]）。
const CACHE: usize = 8;

/// 每页条数（基线：收藏两组翻页 20、课堂 30、小店 8；追番由服务端定）。
const FAV_PAGE_SIZE: i64 = 20;
const CHEESE_PAGE_SIZE: i64 = 30;
const SHOP_PAGE_SIZE: i64 = 8;

/// 四个标签。数值与 `SpaceTabs.kind` 一致。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Favorite,
    Bangumi,
    Cheese,
    Shop,
}

impl Kind {
    fn index(self) -> i32 {
        match self {
            Self::Favorite => 0,
            Self::Bangumi => 1,
            Self::Cheese => 2,
            Self::Shop => 3,
        }
    }
}

/// 一级标签的 `param` 是不是这里管的。
pub fn kind_of(param: &str) -> Option<Kind> {
    match param {
        "favorite" => Some(Kind::Favorite),
        "bangumi" => Some(Kind::Bangumi),
        "cheese" => Some(Kind::Cheese),
        "shop" => Some(Kind::Shop),
        _ => None,
    }
}

/// 收藏页的一组。
#[derive(Debug, Clone)]
struct Group {
    name: String,
    count: Option<i64>,
    items: Vec<SubItem>,
    /// 下一次翻页取第几页（基线从 2 起）。
    page: i64,
    end: bool,
    expanded: bool,
    loading: bool,
}

impl Group {
    fn new(g: FavGroupData) -> Self {
        let end = space_rules::space_fav_group_is_end(g.count, len_i64(g.list.len()));
        Self {
            name: g.name.unwrap_or_default(),
            count: g.count,
            items: g.list,
            page: 2,
            end,
            expanded: true,
            loading: false,
        }
    }
}

/// 一份列表（某人的某个标签）。
#[derive(Debug, Clone)]
struct List {
    mid: i64,
    kind: Kind,
    groups: Vec<Group>,
    pgc: Vec<SpaceArchiveItem>,
    cheese: Vec<SpaceCheeseItem>,
    shop: Vec<SpaceShopItem>,
    /// 小店底部按钮：文字与网址。
    shop_more: Option<(String, String)>,
    /// 追番的服务端总数。
    total: Option<i64>,
    /// 下一次要取的页（从 1 起）。
    page: i64,
    end: bool,
    phase: FeedPhase,
    error: String,
    footer: FooterPhase,
    footer_error: String,
    loading: bool,
    generation: u64,
    started: bool,
}

impl List {
    fn new(mid: i64, kind: Kind, season: Option<&SpaceVideoBlock>) -> Self {
        let mut list = Self {
            mid,
            kind,
            groups: Vec::new(),
            pgc: Vec::new(),
            cheese: Vec::new(),
            shop: Vec::new(),
            shop_more: None,
            total: None,
            page: 1,
            end: false,
            phase: FeedPhase::Loading,
            error: String::new(),
            footer: FooterPhase::Idle,
            footer_error: String::new(),
            loading: false,
            generation: 0,
            started: false,
        };
        // 追番：空间主页已经带回第一页，直接接着用（基线 `MemberBangumiCtr.onInit`）。
        if kind == Kind::Bangumi
            && let Some(block) = season
        {
            list.pgc.clone_from(&block.items);
            list.total = block.count;
            list.page = 2;
            list.end = space_rules::space_bangumi_is_end(len_i64(list.pgc.len()), list.total);
            list.phase = FeedPhase::Ready;
            list.footer = end_footer(list.end, list.pgc.len());
            list.started = true;
        }
        list
    }

    fn len(&self) -> usize {
        match self.kind {
            Kind::Favorite => self.groups.len(),
            Kind::Bangumi => self.pgc.len(),
            Kind::Cheese => self.cheese.len(),
            Kind::Shop => self.shop.len(),
        }
    }
}

fn end_footer(end: bool, len: usize) -> FooterPhase {
    if end && len > 0 {
        FooterPhase::End
    } else {
        FooterPhase::Idle
    }
}

/// 要贴封面的地方。
#[derive(Debug, Clone, Copy)]
enum Slot {
    Group(usize, usize),
    Pgc(usize),
    Cheese(usize),
    Shop(usize),
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    current: Option<(i64, Kind)>,
    lists: Vec<List>,
    group_models: Vec<Rc<VecModel<SubCard>>>,
    /// 追番、课堂的网格（#938 虚拟化，见 [`crate::space::grid_slots`]）。收藏两组是组里
    /// 套网格、小店只有一页，都没改。
    pgc: Rc<SlotList<SpaceHomeCard>>,
    cheese: Rc<SlotList<SubCard>>,
    shop: Rc<VecModel<SpaceShopCard>>,
    generation: u64,
    /// 每摆一次卡片加一：图回来时核对还是不是这一次。
    token: u64,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

fn toast(text: &str) {
    if let Some(app) = with_state(|s| s.window.upgrade()).flatten() {
        crate::toast::show(&app, text, false);
    }
}

fn len_i64(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let ui = app.global::<SpaceTabs>();
    let weak = app.as_weak();
    let pgc = crate::space::grid_slots(move |extent| {
        if let Some(app) = weak.upgrade() {
            app.global::<SpaceTabs>().set_pgc_extent(extent);
        }
    });
    let weak = app.as_weak();
    let cheese = crate::space::grid_slots(move |extent| {
        if let Some(app) = weak.upgrade() {
            app.global::<SpaceTabs>().set_cheese_extent(extent);
        }
    });
    let shop = Rc::new(VecModel::default());
    ui.set_pgc(pgc.source());
    ui.set_pgc_slots(pgc.rows(0));
    ui.set_pgc_spots(pgc.spots(0));
    ui.set_cheese(cheese.source());
    ui.set_cheese_slots(cheese.rows(0));
    ui.set_cheese_spots(cheese.spots(0));
    // 不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    ui.on_arrange({
        let (pgc, cheese) = (pgc.clone(), cheese.clone());
        move |which, view, fresh| {
            if which == 0 {
                pgc.arrange(&view, fresh)
            } else {
                cheese.arrange(&view, fresh)
            }
        }
    });
    ui.set_shop(ModelRc::from(shop.clone()));
    ui.on_toggle(toggle);
    ui.on_group_more(group_more);
    ui.on_open_fav(open_fav);
    ui.on_clicked(clicked);
    ui.on_open_shop_more(open_shop_more);
    ui.on_load_more(load_more);
    ui.on_retry(retry);
    ui.on_refresh(|| load(true));
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        current: None,
        lists: Vec::new(),
        group_models: Vec::new(),
        pgc,
        cheese,
        shop,
        generation: 0,
        token: 0,
    }));
}

/// 空间页摆出来或切了标签时（[`crate::space`]）调：`param` 是当前一级标签，
/// `season` 是空间主页带回的追番第一页。只在要摆的那份变了时才重摆。
pub fn show(mid: i64, param: Option<&str>, season: Option<&SpaceVideoBlock>) {
    let want = param.and_then(kind_of).map(|k| (mid, k));
    let start = with_state(|s| {
        if s.current == want {
            return false;
        }
        s.current = want;
        let Some((mid, kind)) = want else {
            if let Some(app) = s.window.upgrade() {
                app.global::<SpaceTabs>().set_active(false);
            }
            return false;
        };
        let start = if let Some(i) = s.lists.iter().position(|l| l.mid == mid && l.kind == kind) {
            // 挪到最后：最近用过的留得最久。
            let list = s.lists.remove(i);
            let start = !list.started;
            s.lists.push(list);
            start
        } else {
            let list = List::new(mid, kind, season);
            let start = !list.started;
            s.lists.push(list);
            if s.lists.len() > CACHE {
                s.lists.remove(0);
            }
            start
        };
        publish(s, true);
        start
    })
    .unwrap_or(false);
    if start {
        load(true);
    }
}

fn current(s: &mut State) -> Option<&mut List> {
    let (mid, kind) = s.current?;
    s.lists.iter_mut().find(|l| l.mid == mid && l.kind == kind)
}

fn current_ref(s: &State) -> Option<&List> {
    let (mid, kind) = s.current?;
    s.lists.iter().find(|l| l.mid == mid && l.kind == kind)
}

/// 在收藏夹详情里删掉了收藏夹：从各份「收藏」列表的第一组摘掉（基线
/// `removeFav` 只动收藏夹那一组）。
pub fn folder_deleted(media_id: i64) {
    with_state(|s| {
        let mut touched = false;
        for list in s.lists.iter_mut().filter(|l| l.kind == Kind::Favorite) {
            if let Some(g) = list.groups.first_mut() {
                let before = g.items.len();
                g.items.retain(|i| i.id != Some(media_id));
                touched |= g.items.len() != before;
            }
        }
        if touched && current_ref(s).is_some_and(|l| l.kind == Kind::Favorite) {
            publish(s, true);
        }
    });
}

// ------------------------------------------------------------------ 取数

/// 到底加载（空间页离底部不到一屏时经 `SpaceTabs.load-more` 调来）。只有追番与
/// 课堂翻页：收藏是组底手动翻，小店只有一页。
pub fn load_more() {
    load(false);
}

fn retry() {
    let fresh = with_state(|s| {
        let list = current(s)?;
        if list.len() == 0 {
            Some(true)
        } else {
            list.footer = FooterPhase::Idle;
            Some(false)
        }
    })
    .flatten()
    .unwrap_or(true);
    load(fresh);
}

/// 取回来的一页。
enum Page {
    Fav(Vec<FavGroupData>),
    Pgc(SpaceArchivePage),
    Cheese(SpaceCheesePage),
    Shop(SpaceShopPage),
}

impl Page {
    fn is_empty(&self) -> bool {
        match self {
            Self::Fav(g) => g.is_empty(),
            Self::Pgc(p) => p.items.is_empty(),
            Self::Cheese(p) => p.items.is_empty(),
            Self::Shop(p) => p.items.is_empty(),
        }
    }
}

/// `fresh` 从头取（首屏 / 重试），否则取下一页。
fn load(fresh: bool) {
    let job = with_state(|s| {
        s.generation += 1;
        let generation = s.generation;
        let list = current(s)?;
        if fresh {
            list.page = 1;
            list.end = false;
            list.footer = FooterPhase::Idle;
            if list.len() == 0 {
                list.phase = FeedPhase::Loading;
            }
        } else if list.loading
            || list.end
            || !matches!(list.kind, Kind::Bangumi | Kind::Cheese)
            || list.phase != FeedPhase::Ready
            || list.footer != FooterPhase::Idle
            || list.len() == 0
        {
            return None;
        } else {
            list.footer = FooterPhase::Loading;
        }
        list.started = true;
        list.loading = true;
        list.generation = generation;
        let job = (
            list.mid,
            list.kind,
            list.page,
            generation,
            s.rt.clone(),
            s.session.clone(),
        );
        publish(s, false);
        Some(job)
    })
    .flatten();
    let Some((mid, kind, page, generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let sess = &session;
        let result = crate::retry::auto_retry("空间标签", fresh, Page::is_empty, || async move {
            fetch(sess, kind, mid, page).await
        })
        .await;
        let _ = slint::invoke_from_event_loop(move || {
            loaded(mid, kind, generation, fresh, result);
        });
    });
}

async fn fetch(session: &Session, kind: Kind, mid: i64, page: i64) -> Result<Page, LoadError> {
    let anon = session.get().await;
    let transport = ReqwestTransport::new(TransportConfig::default());
    let ts = chrono::Utc::now().timestamp();
    Ok(match kind {
        // 基线 `RustFav.spaceFav`：装成移动端，另带 App 端 UA 与
        // `bili-http-engine: cronet`（逐键覆盖，不留两个 UA）。
        Kind::Favorite => {
            let mut ctx = session.context(&anon, api::SPACE_FAV);
            ctx.headers
                .retain(|(k, _)| !k.eq_ignore_ascii_case("user-agent"));
            ctx.headers.push((
                "user-agent".to_owned(),
                bili_api::defaults::APP_USER_AGENT.to_owned(),
            ));
            ctx.headers
                .push(("bili-http-engine".to_owned(), "cronet".to_owned()));
            let req = bili_api::fav::space_fav_request(mid);
            Page::Fav(
                bili_api::fav::fetch(&transport, &ctx, &req, bili_api::fav::parse_space_fav)
                    .await?,
            )
        }
        // 基线 `RustSpace.spaceArchive(kind: bangumi)`：App 接口、主账号。
        Kind::Bangumi => {
            let (ctx, access_key) = crate::space_posts::app_context(session, &anon);
            Page::Pgc(
                bili_api::space::fetch_space_archive(
                    &transport,
                    &ctx,
                    SpaceArchiveKind::Bangumi,
                    Some(mid),
                    None,
                    None,
                    None,
                    Some(page),
                    None,
                    None,
                    None,
                    None,
                    access_key.as_deref(),
                    bili_api::defaults::APP_KEY,
                    bili_api::defaults::APP_SEC,
                    ts,
                )
                .await?,
            )
        }
        // 基线 `RustSpace.cheese`。
        Kind::Cheese => {
            let ctx = session.context(&anon, api::SPACE_CHEESE);
            Page::Cheese(
                bili_api::space::fetch_space_cheese(&transport, &ctx, mid, page, CHEESE_PAGE_SIZE)
                    .await?,
            )
        }
        // 基线 `RustSpace.shop`：挂在会员购域上，主账号的 `access_key`。
        Kind::Shop => {
            let mut ctx = session.context(&anon, api::SPACE_SHOP);
            bili_api::defaults::MALL_BASE_URL.clone_into(&mut ctx.base_url);
            let access_key = bili_api::account_request::access_key(session.main_account().as_ref());
            Page::Shop(
                bili_api::space::fetch_space_shop(
                    &transport,
                    &ctx,
                    mid,
                    SHOP_PAGE_SIZE,
                    access_key.as_deref(),
                    bili_api::defaults::APP_KEY,
                    bili_api::defaults::APP_SEC,
                    ts,
                )
                .await?,
            )
        }
    })
}

fn loaded(mid: i64, kind: Kind, generation: u64, fresh: bool, result: Result<Page, LoadError>) {
    with_state(|s| {
        let Some(list) = s.lists.iter_mut().find(|l| l.mid == mid && l.kind == kind) else {
            return;
        };
        if list.generation != generation {
            return;
        }
        list.loading = false;
        match result {
            Ok(page) => {
                let empty = page.is_empty();
                match page {
                    Page::Fav(groups) => {
                        // 基线只摆前两组（`res.first` / `res[1]`）：服务端有时还给
                        // 第三组「稍后再看」，它没有对应的翻页接口。
                        list.groups = groups.into_iter().take(2).map(Group::new).collect();
                        list.end = true;
                    }
                    Page::Pgc(p) => {
                        if p.count.is_some() {
                            list.total = p.count;
                        }
                        if fresh {
                            list.pgc = p.items;
                        } else {
                            list.pgc.extend(p.items);
                        }
                        list.end =
                            space_rules::space_bangumi_is_end(len_i64(list.pgc.len()), list.total);
                    }
                    Page::Cheese(p) => {
                        if fresh {
                            list.cheese = p.items;
                        } else {
                            list.cheese.extend(p.items);
                        }
                        list.end = p.has_next == Some(false);
                    }
                    Page::Shop(p) => {
                        list.shop = p.items;
                        list.shop_more = (p.show_more_tab == Some(true))
                            .then(|| Some((p.show_more_desc.unwrap_or_default(), p.more_url?)))
                            .flatten();
                        // 接口没有页码：只取这一页（见模块文档）。
                        list.end = true;
                    }
                }
                // 空页即到底。
                list.end |= empty;
                list.page += 1;
                list.phase = FeedPhase::Ready;
                list.error.clear();
                list.footer = end_footer(list.end, list.len());
            }
            Err(e) => {
                if fresh && list.len() == 0 {
                    list.phase = FeedPhase::Error;
                    list.error = e.message;
                } else {
                    list.footer = FooterPhase::Error;
                    list.footer_error = e.message;
                }
            }
        }
        if s.current == Some((mid, kind)) {
            publish(s, true);
        }
    });
}

/// 收藏第 `g` 组的「查看更多内容」。
fn group_more(g: i32) {
    let Ok(g) = usize::try_from(g) else { return };
    let job = with_state(|s| {
        let (mid, kind) = s.current?;
        if kind != Kind::Favorite {
            return None;
        }
        let list = current(s)?;
        let group = list.groups.get_mut(g)?;
        if group.loading || group.end {
            return None;
        }
        group.loading = true;
        Some((mid, group.page, s.rt.clone(), s.session.clone()))
    })
    .flatten();
    let Some((mid, page, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let result = fetch_group(&session, g, mid, page).await;
        let _ = slint::invoke_from_event_loop(move || group_loaded(mid, g, result));
    });
}

/// 第一组是 TA 的收藏夹（基线 `RustFav.spaceFavFolderPage`），其余是订阅的
/// 合集（`RustUser.userSubFolder`）。
async fn fetch_group(
    session: &Session,
    g: usize,
    mid: i64,
    page: i64,
) -> Result<SubList, LoadError> {
    let anon = session.get().await;
    let transport = ReqwestTransport::new(TransportConfig::default());
    if g == 0 {
        let ctx = session.context(&anon, api::USER_FAV_FOLDER);
        let req = bili_api::fav::fav_folder_list_request(mid, page, FAV_PAGE_SIZE);
        Ok(bili_api::fav::fetch(
            &transport,
            &ctx,
            &req,
            bili_api::fav::parse_fav_folder_sub_list,
        )
        .await?)
    } else {
        let ctx = session.context(&anon, api::USER_SUB_FOLDER);
        Ok(bili_api::user::fetch_sub_list(&transport, &ctx, mid, page, FAV_PAGE_SIZE).await?)
    }
}

fn group_loaded(mid: i64, g: usize, result: Result<SubList, LoadError>) {
    let failed = with_state(|s| {
        let list = s
            .lists
            .iter_mut()
            .find(|l| l.mid == mid && l.kind == Kind::Favorite)?;
        let group = list.groups.get_mut(g)?;
        group.loading = false;
        let failed = match result {
            Ok(page) => {
                group.page += 1;
                group.end =
                    space_rules::space_fav_more_is_end(len_i64(page.list.len()), page.has_more);
                group.items.extend(page.list);
                None
            }
            Err(e) => {
                group.end = true;
                Some(e.message)
            }
        };
        if s.current == Some((mid, Kind::Favorite)) {
            publish(s, true);
        }
        failed
    })
    .flatten();
    if let Some(msg) = failed {
        toast(&msg);
    }
}

// ------------------------------------------------------------------ 摆放

/// 收藏夹 / 合集卡（基线 `MemberFavItem`）：说明行与角标按
/// `space_fav_item_kind`。
fn fav_card(i: &SubItem) -> SubCard {
    let n = i.media_count.unwrap_or(0);
    let kind = space_rules::space_fav_item_kind(i.kind);
    let meta = match kind {
        SpaceFavItemKind::Folder => format!(
            "{n}个内容 · {}",
            i.attr.map(crate::fav::public_text).unwrap_or_default()
        ),
        SpaceFavItemKind::SubFolder => {
            format!(
                "{n}个内容 · {}",
                i.upper_name.as_deref().unwrap_or_default()
            )
        }
        SpaceFavItemKind::Season => format!(
            "{n}个视频 · {}播放",
            display_format::count(i.view_count.unwrap_or(0))
        ),
        SpaceFavItemKind::Other => format!("{n}个内容"),
    };
    let badge = match kind {
        SpaceFavItemKind::Season => "合集",
        SpaceFavItemKind::SubFolder => "收藏夹",
        _ => "",
    };
    SubCard {
        title: i.title.clone().unwrap_or_default().into(),
        up_name: if kind == SpaceFavItemKind::Season {
            i.upper_name.clone().unwrap_or_default().into()
        } else {
            SharedString::default()
        },
        meta: meta.into(),
        badge: badge.into(),
        cover_url: cover(i.cover.as_deref()).into(),
        ..SubCard::default()
    }
}

/// 课堂卡（基线 `MemberCheeseItem`）：角标、状态、「收藏于…」。
fn cheese_card(i: &SpaceCheeseItem, now: i64, offset: i64) -> SubCard {
    SubCard {
        title: i.title.clone().unwrap_or_default().into(),
        meta: i.status.clone().unwrap_or_default().into(),
        badge: space_rules::space_cheese_marks(&i.marks).into(),
        date: i
            .ctime
            .map(|t| display_format::relative_date(t, now, offset))
            .filter(|d| !d.is_empty())
            .map(|d| format!("收藏于{d}"))
            .unwrap_or_default()
            .into(),
        cover_url: cover(i.cover.as_deref()).into(),
        ..SubCard::default()
    }
}

/// 小店商品（基线 `MemberShopItem`）。
fn shop_card(i: &SpaceShopItem) -> SpaceShopCard {
    SpaceShopCard {
        title: i.title.clone().unwrap_or_default().into(),
        labels: i.below_labels.join("|").into(),
        price_prefix: i.price_prefix.clone().unwrap_or_default().into(),
        price: i
            .net_price
            .as_ref()
            .map(|p| format!("{}{p}", i.price_symbol.as_deref().unwrap_or_default()))
            .unwrap_or_default()
            .into(),
        benefits: i.benefits.join("|").into(),
        source: i
            .item_source_name
            .as_deref()
            .filter(|n| !n.is_empty())
            .map(|n| format!("来自{n}"))
            .unwrap_or_default()
            .into(),
        cover_url: cover(i.cover.as_deref()).into(),
        ..SpaceShopCard::default()
    }
}

fn cover(url: Option<&str>) -> String {
    url.map(crate::fav::cover_url).unwrap_or_default()
}

/// 把当前那份写到 `SpaceTabs` 上。`cards` 为假时只改状态（发请求时），不换卡片。
fn publish(s: &mut State, cards: bool) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<SpaceTabs>();
    let Some(list) = current_ref(s).cloned() else {
        ui.set_active(false);
        return;
    };
    ui.set_active(true);
    ui.set_kind(list.kind.index());
    ui.set_phase(list.phase);
    ui.set_refreshing(list.loading && list.footer != FooterPhase::Loading);
    ui.set_error(list.error.as_str().into());
    ui.set_footer(list.footer);
    ui.set_footer_error(list.footer_error.as_str().into());
    ui.set_count(i32::try_from(list.len()).unwrap_or(i32::MAX));
    ui.set_shop_more(
        list.shop_more
            .as_ref()
            .map(|(t, _)| t.as_str())
            .unwrap_or_default()
            .into(),
    );
    if !cards {
        return;
    }
    s.token = s.token.wrapping_add(1);
    let mut models = Vec::new();
    let mut groups = Vec::new();
    for g in &list.groups {
        let model = Rc::new(VecModel::from(
            g.items.iter().map(fav_card).collect::<Vec<_>>(),
        ));
        groups.push(SpaceFavGroup {
            name: g.name.as_str().into(),
            count: g.count.map(|c| c.to_string()).unwrap_or_default().into(),
            expanded: g.expanded,
            more: !g.end,
            cards: ModelRc::from(model.clone()),
        });
        models.push(model);
    }
    ui.set_groups(ModelRc::new(VecModel::from(groups)));
    let pgc: Vec<SpaceHomeCard> = list
        .pgc
        .iter()
        .map(|v| SpaceHomeCard {
            title: v.title.clone().unwrap_or_default().into(),
            cover_url: cover(v.cover.as_deref()).into(),
            ..SpaceHomeCard::default()
        })
        .collect();
    let now = chrono::Local::now();
    let (ts, offset) = (now.timestamp(), i64::from(now.offset().local_minus_utc()));
    let cheese: Vec<SubCard> = list
        .cheese
        .iter()
        .map(|i| cheese_card(i, ts, offset))
        .collect();
    let shop: Vec<SpaceShopCard> = list.shop.iter().map(shop_card).collect();
    s.group_models = models;
    s.pgc.set_vec(pgc);
    s.cheese.set_vec(cheese);
    s.shop.set_vec(shop);
    load_covers(s);
}

fn load_covers(s: &State) {
    let token = s.token;
    let mut jobs: Vec<(Slot, String)> = Vec::new();
    for (g, model) in s.group_models.iter().enumerate() {
        for r in 0..model.row_count() {
            if let Some(c) = model.row_data(r) {
                jobs.push((Slot::Group(g, r), c.cover_url.to_string()));
            }
        }
    }
    for r in 0..s.pgc.row_count() {
        if let Some(c) = s.pgc.row_data(r) {
            jobs.push((Slot::Pgc(r), c.cover_url.to_string()));
        }
    }
    for r in 0..s.cheese.row_count() {
        if let Some(c) = s.cheese.row_data(r) {
            jobs.push((Slot::Cheese(r), c.cover_url.to_string()));
        }
    }
    for r in 0..s.shop.row_count() {
        if let Some(c) = s.shop.row_data(r) {
            jobs.push((Slot::Shop(r), c.cover_url.to_string()));
        }
    }
    for (slot, url) in jobs {
        if url.is_empty() {
            continue;
        }
        // 缓存命中时直接贴：调用方正借着 STATE。
        if let Some(px) = s.covers.cached(&url) {
            put(s, slot, &url, px);
            continue;
        }
        let covers = s.covers.clone();
        s.rt.spawn(async move {
            if let Some(px) = covers.load(&url).await {
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| {
                        if s.token == token {
                            put(s, slot, &url, px);
                        }
                    });
                });
            }
        });
    }
}

fn put(s: &State, slot: Slot, url: &str, px: Pixels) {
    match slot {
        Slot::Group(g, r) => {
            if let Some(model) = s.group_models.get(g)
                && let Some(mut c) = model.row_data(r)
                && c.cover_url.as_str() == url
            {
                c.cover = Image::from_rgba8(px);
                model.set_row_data(r, c);
            }
        }
        Slot::Pgc(r) => {
            if let Some(mut c) = s.pgc.row_data(r)
                && c.cover_url.as_str() == url
            {
                c.cover = Image::from_rgba8(px);
                s.pgc.set_row_data(r, c);
            }
        }
        Slot::Cheese(r) => {
            if let Some(mut c) = s.cheese.row_data(r)
                && c.cover_url.as_str() == url
            {
                c.cover = Image::from_rgba8(px);
                s.cheese.set_row_data(r, c);
            }
        }
        Slot::Shop(r) => {
            if let Some(mut c) = s.shop.row_data(r)
                && c.cover_url.as_str() == url
            {
                c.cover = Image::from_rgba8(px);
                s.shop.set_row_data(r, c);
            }
        }
    }
}

// ------------------------------------------------------------------ 点击

/// 折叠 / 展开第 `g` 组。
fn toggle(g: i32) {
    let Ok(g) = usize::try_from(g) else { return };
    with_state(|s| {
        let Some(group) = current(s).and_then(|l| l.groups.get_mut(g)) else {
            return;
        };
        group.expanded = !group.expanded;
        // 只改这一组的标题与是否展开，不重建卡片（封面留着）。
        let (expanded, more) = (group.expanded, !group.end);
        if let Some(app) = s.window.upgrade() {
            let groups = app.global::<SpaceTabs>().get_groups();
            if let Some(mut row) = groups.row_data(g) {
                row.expanded = expanded;
                row.more = more;
                groups.set_row_data(g, row);
            }
        }
    });
}

/// 收藏第 `g` 组第 `i` 项。
fn open_fav(g: i32, i: i32) {
    let (Ok(g), Ok(i)) = (usize::try_from(g), usize::try_from(i)) else {
        return;
    };
    let Some(item) = with_state(|s| current_ref(s)?.groups.get(g)?.items.get(i).cloned()).flatten()
    else {
        return;
    };
    let Some(id) = item.id else { return };
    match space_rules::space_fav_item_open(item.kind, item.state) {
        SpaceFavItemOpen::None => {}
        SpaceFavItemOpen::FavDetail => crate::fav_detail::open(id),
        SpaceFavItemOpen::SubDetail => crate::sub::open_detail(id, Some(item)),
    }
}

/// 追番 / 课堂 / 小店第 `i` 项。
fn clicked(i: i32) {
    let Ok(i) = usize::try_from(i) else { return };
    let Some((kind, url, season)) = with_state(|s| {
        let list = current_ref(s)?;
        let url = match list.kind {
            Kind::Shop => list.shop.get(i)?.card_url.clone(),
            _ => None,
        };
        let season = match list.kind {
            Kind::Cheese => list.cheese.get(i)?.season_id,
            Kind::Bangumi => list
                .pgc
                .get(i)?
                .param
                .as_deref()
                .and_then(|p| p.parse().ok()),
            _ => None,
        };
        Some((list.kind, url, season))
    })
    .flatten() else {
        return;
    };
    match kind {
        // 基线 `viewPgc(seasonId: item.param)`（#904）。
        Kind::Bangumi => crate::nav::open_pgc(season, None, None),
        // 基线 `MemberCheeseItem` 的 `viewPugv(seasonId:)`（#919）。
        Kind::Cheese => crate::nav::open_pugv(season, None, None, None),
        Kind::Shop => open_url(url),
        Kind::Favorite => {}
    }
}

fn open_shop_more() {
    let url = with_state(|s| current_ref(s)?.shop_more.as_ref().map(|(_, u)| u.clone())).flatten();
    open_url(url);
}

/// 基线开内置网页（`Get.toNamed('/webview')`）。
fn open_url(url: Option<String>) {
    let Some(url) = url.filter(|u| !u.is_empty()) else {
        return;
    };
    crate::link::webview(&url);
}

// ------------------------------------------------------------------ 调试

/// `KK_NAV` 的 `space-tabs…`（`rest` 是去掉 `space-tabs` 之后的部分）。
pub fn debug_run(rest: &str) -> bool {
    if let Some((g, i)) = rest.strip_prefix("-open=").and_then(|v| v.split_once('-')) {
        if let (Ok(g), Ok(i)) = (g.parse(), i.parse()) {
            open_fav(g, i);
        }
    } else if let Some(g) = rest.strip_prefix("-toggle=").and_then(|n| n.parse().ok()) {
        toggle(g);
    } else if let Some(g) = rest
        .strip_prefix("-group-more=")
        .and_then(|n| n.parse().ok())
    {
        group_more(g);
    } else if let Some(n) = rest.strip_prefix("-click=").and_then(|n| n.parse().ok()) {
        clicked(n);
    } else {
        match rest {
            "-more" => load_more(),
            "-shop-more" => open_shop_more(),
            _ => return false,
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params_map_to_kinds() {
        assert_eq!(kind_of("favorite"), Some(Kind::Favorite));
        assert_eq!(kind_of("bangumi"), Some(Kind::Bangumi));
        assert_eq!(kind_of("cheese"), Some(Kind::Cheese));
        assert_eq!(kind_of("shop"), Some(Kind::Shop));
        assert_eq!(kind_of("home"), None);
    }

    #[test]
    fn fav_cards_follow_the_baseline_item() {
        let item = |kind: i64| SubItem {
            kind: Some(kind),
            media_count: Some(3),
            attr: Some(0),
            upper_name: Some("UP".to_owned()),
            view_count: Some(12_345),
            ..SubItem::default()
        };
        let c = fav_card(&item(0));
        assert_eq!(c.meta.as_str(), "3个内容 · 公开");
        assert_eq!(c.badge.as_str(), "");
        assert_eq!(c.up_name.as_str(), "");
        let c = fav_card(&item(11));
        assert_eq!(c.meta.as_str(), "3个内容 · UP");
        assert_eq!(c.badge.as_str(), "收藏夹");
        let c = fav_card(&item(21));
        assert_eq!(c.meta.as_str(), "3个视频 · 1.2万播放");
        assert_eq!(c.badge.as_str(), "合集");
        assert_eq!(c.up_name.as_str(), "UP");
        assert_eq!(fav_card(&item(5)).meta.as_str(), "3个内容");
    }

    #[test]
    fn season_block_seeds_the_bangumi_list() {
        let block = SpaceVideoBlock {
            count: Some(2),
            items: vec![SpaceArchiveItem::default(); 2],
        };
        let list = List::new(1, Kind::Bangumi, Some(&block));
        assert!(list.started && list.end);
        assert_eq!(list.page, 2);
        assert_eq!(list.footer, FooterPhase::End);
        assert!(!List::new(1, Kind::Bangumi, None).started);
        assert!(!List::new(1, Kind::Cheese, Some(&block)).started);
    }
}
