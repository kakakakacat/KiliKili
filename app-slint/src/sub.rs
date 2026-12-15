//! 我的订阅与订阅的合集详情（#428，EPIC #351 模块 5）。
//!
//! 对应基线 `SubPage` / `SubController` / `SubFolderCard` 与
//! `SubDetailPage` / `SubDetailController` / `SubVideoCardH`。接口都在 Rust
//! （`bili_api::user::fetch_sub_list`、`bili_api::fav::fav_season_list_request`
//! 与 `parse_fav_season_detail`、`fav_folder_request` / `fav_season_request`），
//! 「是哪一类、失效没有、页码倒序、到底没有」在 `bili_domain::mine`；这里只管
//! 什么时候取、把结果摆到界面上。
//!
//! - **账号**：全部走主账号（基线 `Accounts.main`）；没登录不发请求，直接显示
//!   「账号未登录」（基线 `queryData`）。
//! - **订阅列表**：到底看服务端 `has_more == false` 或空页（基线 `getDataList`）。
//!   卡片右下角取消订阅，先弹「确定取消订阅吗？」；收藏夹与合集是两条接口，
//!   按 `SubItem::kind_view` 选。成功后从列表摘掉、提示「取消订阅成功」。
//! - **点开**：失效的只提示「该…已失效」；收藏夹进只读的收藏夹详情
//!   （[`crate::fav_detail::open`]，#424）；合集进本模块的订阅详情。
//! - **订阅详情**：头部先用列表页带来的那一项，每页回来用接口的 `info` 更新
//!   （基线 `subInfo = response.info ?? subInfo`）。视频数不为 0 时默认按页码
//!   倒序（`mine::sub_detail_starts_desc`），到底看
//!   `mine::sub_detail_reached_end` 或空页。点视频进详情页；点 UP 主去个人
//!   空间（#459）。长按存封面没有做。
//!
//! 调试：`KK_NAV=…:sub` 打开订阅列表，`sub-open=n` 点开第 n 项，
//! `sub-cancel=n` 点第 n 项的取消订阅（弹确认框），`sub-detail=<season_id>`
//! 直接打开一个合集，`sub-desc=0|1` 切页码顺序，`sub-page-menu` 弹出页码菜单。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::{RequestContext, TransportConfig};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::display_format;
use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::fav::{FavSeasonDetail, FavSeasonMedia};
use bili_domain::mine::{self, SubKind};
use bili_domain::user::{SubItem, SubList};
use slint::{ComponentHandle, Image, Weak};
use tokio::runtime::Handle;
use virtual_list::{Config, Sizing};

use crate::covers::Covers;
use crate::session::{Session, api};
use crate::slots::SlotList;
use crate::{AppWindow, FavItemCard, FeedPhase, FooterPhase, SlotExtent, Sub, SubCard, SubDetail};

/// 订阅列表的页号（`app.slint` 的 `page`）。
pub const SUB_PAGE: i32 = 21;
/// 订阅的合集详情的页号。
pub const DETAIL_PAGE: i32 = 22;

/// 每页条数（两页都是基线的 20）。
const PAGE_SIZE: i64 = 20;

struct List<T, C: Clone + 'static> {
    items: Vec<T>,
    /// 与 `items` 一一对应，界面只实例化可见区附近的几张（#938）。
    cards: Rc<SlotList<C>>,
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

impl<T, C: Clone + 'static> List<T, C> {
    /// `publish` 把网格的总长交给界面。列数与格高由界面按宽度算好报来，这里只是
    /// 初值；行距、列距随档位变，算进格子自己的尺寸里，这里为 0。
    fn new(publish: impl Fn(SlotExtent) + 'static) -> Self {
        let config = Config {
            sizing: Sizing::Fixed(240.),
            lanes: 2,
            spacing: 0.,
            cross_spacing: 0.,
            overscan: 300.,
        };
        Self {
            items: Vec::new(),
            cards: Rc::new(SlotList::new(config, 1, |_: &C| 0, publish)),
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

    /// 取下一页前的公共判断：刷新就复位翻页状态；翻页时在飞、到底、不在
    /// 就绪态或页脚不空闲都不取。
    fn begin(&mut self, fresh: bool, first_page: i64) -> bool {
        if fresh {
            self.generation += 1;
            self.page = first_page;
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

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    covers: Arc<Covers>,
    // ---- 订阅列表
    subs: List<SubItem, SubCard>,
    /// 等确认框回话的那一项的 id。
    pending: Option<i64>,
    // ---- 合集详情
    season_id: i64,
    info: Option<SubItem>,
    page_desc: bool,
    videos: List<FavSeasonMedia, FavItemCard>,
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

fn not_migrated(what: &str) {
    toast(&format!("「{what}」还没迁移到这个版本"));
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let weak = app.as_weak();
    let subs: List<SubItem, SubCard> = List::new(move |e| {
        if let Some(app) = weak.upgrade() {
            app.global::<Sub>().set_extent(e);
        }
    });
    let weak = app.as_weak();
    let videos: List<FavSeasonMedia, FavItemCard> = List::new(move |e| {
        if let Some(app) = weak.upgrade() {
            app.global::<SubDetail>().set_extent(e);
        }
    });

    let ui = app.global::<Sub>();
    ui.set_items(subs.cards.source());
    ui.set_slots(subs.cards.rows(0));
    ui.set_spots(subs.cards.spots(0));
    // 不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    let list = subs.cards.clone();
    ui.on_arrange(move |view, fresh| list.arrange(&view, fresh));
    ui.on_refresh(|| {
        scroll_top_subs();
        load_subs(true);
    });
    ui.on_load_more(|| load_subs(false));
    ui.on_retry(|| {
        let fresh = with_state(|s| s.subs.phase != FeedPhase::Ready).unwrap_or(true);
        if !fresh {
            with_state(|s| s.subs.footer = FooterPhase::Idle);
        }
        load_subs(fresh);
    });
    ui.on_clicked(sub_clicked);
    ui.on_cancel(ask_cancel);
    ui.on_confirm_accept(confirm_accept);
    ui.on_confirm_cancel(confirm_cancel);

    let ui = app.global::<SubDetail>();
    ui.set_items(videos.cards.source());
    ui.set_slots(videos.cards.rows(0));
    ui.set_spots(videos.cards.spots(0));
    let list = videos.cards.clone();
    ui.on_arrange(move |view, fresh| list.arrange(&view, fresh));
    ui.on_refresh(|| {
        scroll_top_videos();
        load_videos(true);
    });
    ui.on_load_more(|| load_videos(false));
    ui.on_retry(|| {
        let fresh = with_state(|s| s.videos.phase != FeedPhase::Ready).unwrap_or(true);
        if !fresh {
            with_state(|s| s.videos.footer = FooterPhase::Idle);
        }
        load_videos(fresh);
    });
    ui.on_clicked(video_clicked);
    ui.on_up_clicked(|| {
        if let Some(mid) = with_state(|s| s.info.as_ref()?.upper_mid).flatten() {
            crate::nav::open_space(mid);
        }
    });
    ui.on_set_page_desc(set_page_desc);

    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        session,
        covers,
        subs,
        pending: None,
        season_id: 0,
        info: None,
        page_desc: false,
        videos,
    }));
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

// ------------------------------------------------------------------ 订阅列表

/// 打开订阅列表（基线每次进页面都是新控制器）。
pub fn open() {
    with_state(|s| {
        s.pending = None;
        s.subs.reset();
        publish_subs(s);
    });
    if let Some(app) = window() {
        app.invoke_open_page(SUB_PAGE);
    }
    scroll_top_subs();
    load_subs(true);
}

fn scroll_top_subs() {
    with_state(|s| {
        s.subs.scroll_token = s.subs.scroll_token.wrapping_add(1);
        if let Some(app) = s.window.upgrade() {
            app.global::<Sub>().set_scroll_token(s.subs.scroll_token);
        }
    });
}

fn load_subs(fresh: bool) {
    let job = with_state(|s| {
        if !s.subs.begin(fresh, 1) {
            return None;
        }
        let Some(mid) = main_mid(s) else {
            s.subs.loading = false;
            s.subs.phase = FeedPhase::Error;
            s.subs.error = "账号未登录".to_owned();
            s.subs.items.clear();
            s.subs.cards.set_vec(Vec::new());
            publish_subs(s);
            return None;
        };
        publish_subs(s);
        Some((
            mid,
            s.subs.page,
            s.subs.generation,
            s.rt.clone(),
            s.session.clone(),
        ))
    })
    .flatten();
    let Some((mid, page, generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let anon = session.get().await;
        let ctx = session.context(&anon, api::USER_SUB_FOLDER);
        let result = bili_api::user::fetch_sub_list(&transport, &ctx, mid, page, PAGE_SIZE).await;
        if let Err(e) = &result {
            crate::login::note_error_code(e.code());
        }
        let _ = slint::invoke_from_event_loop(move || subs_loaded(generation, fresh, result));
    });
}

fn subs_loaded(generation: u64, fresh: bool, result: Result<SubList, DomainError>) {
    with_state(|s| {
        if s.subs.generation != generation {
            return;
        }
        s.subs.loading = false;
        match result {
            Ok(list) => {
                if fresh {
                    s.subs.items.clear();
                    s.subs.cards.set_vec(Vec::new());
                }
                let end = list.list.is_empty() || list.has_more == Some(false);
                let from = s.subs.cards.row_count();
                s.subs.cards.extend(list.list.iter().map(sub_card));
                s.subs.items.extend(list.list);
                s.subs.page += 1;
                s.subs.finish(end);
                load_covers(s, Which::Subs, from);
            }
            Err(e) => s.subs.failed(fresh, &e),
        }
        publish_subs(s);
    });
}

fn publish_subs(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<Sub>();
    ui.set_phase(s.subs.phase);
    ui.set_refreshing(s.subs.loading && s.subs.footer != FooterPhase::Loading);
    ui.set_error(s.subs.error.as_str().into());
    ui.set_footer(s.subs.footer);
    ui.set_footer_error(s.subs.footer_error.as_str().into());
}

/// 订阅条目的类型文案（基线 `SubItemLabel.type2Label`）；哪一类由
/// `SubItem::kind_view` 判，这里只给文案。
pub fn sub_label(s: &SubItem) -> String {
    match s.kind_view() {
        SubKind::Fav => "收藏夹".to_owned(),
        SubKind::Season => "合集".to_owned(),
        SubKind::Other => format!("其它({})", s.kind.unwrap_or_default()),
    }
}

fn cover_url(raw: Option<&str>) -> String {
    raw.map(crate::fav::cover_url).unwrap_or_default()
}

/// 一张订阅卡片（基线 `SubFolderCard`）。
fn sub_card(s: &SubItem) -> SubCard {
    SubCard {
        title: s.title.clone().unwrap_or_default().into(),
        up_name: s.upper_name.clone().unwrap_or_default().into(),
        meta: format!("{}个视频", s.media_count.unwrap_or(0)).into(),
        badge: sub_label(s).into(),
        cover_url: cover_url(s.cover.as_deref()).into(),
        ..Default::default()
    }
}

/// 点开订阅里的一项（基线 `onPushSub`）。「我的」页的预览横条也走这里。
pub fn open_item(s: &SubItem) {
    if s.is_invalid() {
        toast(&format!("该{}已失效", sub_label(s)));
        return;
    }
    let Some(id) = s.id else { return };
    if s.kind_view() == SubKind::Fav {
        // 订阅的收藏夹：只读打开（#424）。
        crate::fav_detail::open(id);
    } else {
        open_detail(id, Some(s.clone()));
    }
}

fn sub_clicked(i: i32) {
    let item = usize::try_from(i)
        .ok()
        .and_then(|i| with_state(|s| s.subs.items.get(i).cloned()).flatten());
    if let Some(item) = item {
        open_item(&item);
    }
}

/// 取消订阅：先弹确认框（基线 `cancelSub` 的 AlertDialog）。
fn ask_cancel(i: i32) {
    let id = usize::try_from(i)
        .ok()
        .and_then(|i| with_state(|s| s.subs.items.get(i).and_then(|x| x.id)).flatten());
    let Some(id) = id else { return };
    with_state(|s| s.pending = Some(id));
    if let Some(app) = window() {
        app.global::<Sub>()
            .set_confirm_text("确定取消订阅吗？".into());
    }
}

/// 确认框开着没有（返回键先关它）。
pub fn confirm_open() -> bool {
    window().is_some_and(|app| !app.global::<Sub>().get_confirm_text().is_empty())
}

pub fn confirm_cancel() {
    with_state(|s| s.pending = None);
    hide_confirm();
}

fn hide_confirm() {
    if let Some(app) = window() {
        app.global::<Sub>().set_confirm_text("".into());
    }
}

/// 点了「确定」：发请求，回来后关框（基线等请求回来才 `Get.back()`）。
fn confirm_accept() {
    // 取走：请求在飞时再点「确定」什么也不做。
    let Some(id) = with_state(|s| s.pending.take()).flatten() else {
        return;
    };
    let Some((item, rt, session)) = with_state(|s| {
        s.subs
            .items
            .iter()
            .find(|x| x.id == Some(id))
            .cloned()
            .map(|item| (item, s.rt.clone(), s.session.clone()))
    })
    .flatten() else {
        hide_confirm();
        return;
    };
    // 收藏夹与合集是两条接口（基线 `RustFav.cancelSub`）。
    let (path, prepared) = if item.kind_view() == SubKind::Fav {
        (
            api::UNFAV_FAV_FOLDER,
            bili_api::fav::fav_folder_request(id, false),
        )
    } else {
        (
            api::UNFAV_SEASON,
            bili_api::fav::fav_season_request(id, false),
        )
    };
    rt.spawn(async move {
        let result = match write_context(&session, path) {
            Ok(ctx) => {
                let transport = ReqwestTransport::new(TransportConfig::default());
                bili_api::fav::send_write(&transport, &ctx, &prepared).await
            }
            Err(e) => Err(e),
        };
        let _ = slint::invoke_from_event_loop(move || {
            match result {
                Ok(()) => {
                    with_state(|s| {
                        if let Some(row) = s.subs.items.iter().position(|x| x.id == Some(id)) {
                            s.subs.items.remove(row);
                            s.subs.cards.remove(row);
                        }
                        publish_subs(s);
                    });
                    toast("取消订阅成功");
                }
                Err(e) => toast(e.detail()),
            }
            hide_confirm();
        });
    });
}

// ------------------------------------------------------------------ 合集详情

/// 打开一个合集（基线 `SubDetailPage.toSubDetailPage`）。`info` 是列表页带来的
/// 那一项，头部先用它；没有时等首屏回来。每次都是新页面。
pub fn open_detail(season_id: i64, info: Option<SubItem>) {
    with_state(|s| {
        s.season_id = season_id;
        s.page_desc = mine::sub_detail_starts_desc(info.as_ref().and_then(|i| i.media_count));
        s.info = info;
        s.videos.reset();
        publish_header(s);
        publish_videos(s);
    });
    load_header_cover();
    if let Some(app) = window() {
        app.invoke_open_page(DETAIL_PAGE);
    }
    scroll_top_videos();
    load_videos(true);
}

fn scroll_top_videos() {
    with_state(|s| {
        s.videos.scroll_token = s.videos.scroll_token.wrapping_add(1);
        if let Some(app) = s.window.upgrade() {
            app.global::<SubDetail>()
                .set_scroll_token(s.videos.scroll_token);
        }
    });
}

fn media_count(s: &State) -> Option<i64> {
    s.info.as_ref().and_then(|i| i.media_count)
}

/// 页码正序 / 倒序（基线 `updatePageOrder`：视频数为 0 时不让切）。
fn set_page_desc(desc: bool) {
    let changed = with_state(|s| {
        if media_count(s).unwrap_or(0) == 0 || s.page_desc == desc {
            return false;
        }
        s.page_desc = desc;
        publish_header(s);
        true
    })
    .unwrap_or(false);
    if changed {
        with_state(|s| {
            s.videos.reset();
            publish_videos(s);
        });
        scroll_top_videos();
        load_videos(true);
    }
}

fn load_videos(fresh: bool) {
    let job = with_state(|s| {
        let first =
            mine::page_order_first_page(s.page_desc, media_count(s).unwrap_or(0), PAGE_SIZE);
        if !s.videos.begin(fresh, first) {
            return None;
        }
        publish_videos(s);
        Some((
            s.season_id,
            s.videos.page,
            s.page_desc,
            s.videos.generation,
            s.rt.clone(),
            s.session.clone(),
        ))
    })
    .flatten();
    let Some((season_id, page, page_desc, generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let anon = session.get().await;
        let ctx = session.context(&anon, api::FAV_SEASON_LIST);
        let req = bili_api::fav::fav_season_list_request(season_id, page, PAGE_SIZE);
        let result = bili_api::fav::fetch(&transport, &ctx, &req, |b| {
            bili_api::fav::parse_fav_season_detail(b, page_desc)
        })
        .await;
        if let Err(e) = &result {
            crate::login::note_error_code(e.code());
        }
        let _ = slint::invoke_from_event_loop(move || {
            videos_loaded(generation, fresh, page, page_desc, result);
        });
    });
}

fn videos_loaded(
    generation: u64,
    fresh: bool,
    page: i64,
    page_desc: bool,
    result: Result<FavSeasonDetail, DomainError>,
) {
    let mut cover_changed = false;
    with_state(|s| {
        if s.videos.generation != generation {
            return;
        }
        s.videos.loading = false;
        match result {
            Ok(d) => {
                // 基线 `subInfo = response.info ?? subInfo`：每页都用接口的更新。
                if let Some(info) = d.info {
                    cover_changed = s.info.as_ref().map(|i| &i.cover) != Some(&info.cover);
                    s.info = Some(info);
                    publish_header(s);
                }
                if fresh {
                    s.videos.items.clear();
                    s.videos.cards.set_vec(Vec::new());
                }
                let (now, offset) = clock();
                let empty = d.medias.is_empty();
                let from = s.videos.cards.row_count();
                s.videos
                    .cards
                    .extend(d.medias.iter().map(|m| video_card(m, now, offset)));
                s.videos.items.extend(d.medias);
                s.videos.page = mine::page_order_next(page_desc, page);
                let end = empty
                    || mine::sub_detail_reached_end(
                        page_desc,
                        page,
                        s.videos.items.len(),
                        media_count(s),
                    );
                s.videos.finish(end);
                load_covers(s, Which::Videos, from);
            }
            Err(e) => s.videos.failed(fresh, &e),
        }
        publish_videos(s);
    });
    if cover_changed {
        load_header_cover();
    }
}

fn clock() -> (i64, i64) {
    let now = chrono::Local::now();
    (now.timestamp(), i64::from(now.offset().local_minus_utc()))
}

/// 合集里的一个视频（基线 `SubVideoCardH`：播放 / 弹幕数、时长、发布日期）。
fn video_card(m: &FavSeasonMedia, now: i64, offset: i64) -> FavItemCard {
    FavItemCard {
        title: m.title.clone().unwrap_or_default().into(),
        view: m
            .play_count
            .map(display_format::count)
            .unwrap_or_default()
            .into(),
        danmaku: m
            .danmaku_count
            .map(display_format::count)
            .unwrap_or_default()
            .into(),
        duration: m
            .duration
            .filter(|&d| d > 0)
            .map(display_format::duration)
            .unwrap_or_default()
            .into(),
        date: m
            .pubtime
            .filter(|&t| t != 0)
            .map(|t| display_format::relative_date(t, now, offset))
            .unwrap_or_default()
            .into(),
        cover_url: cover_url(m.cover.as_deref()).into(),
        ..Default::default()
    }
}

/// 头部（基线 `_buildAppBar`）：标题、UP 主、「共n条视频」「n次播放」。
fn publish_header(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<SubDetail>();
    ui.set_page_desc(s.page_desc);
    let Some(info) = &s.info else {
        ui.set_title("".into());
        ui.set_up_name("".into());
        ui.set_count_text("".into());
        ui.set_play_text("".into());
        ui.set_cover(Image::default());
        return;
    };
    let (title, up, count, play) = header_texts(info);
    ui.set_title(title.into());
    ui.set_up_name(up.into());
    ui.set_count_text(count.into());
    ui.set_play_text(play.into());
}

fn header_texts(info: &SubItem) -> (String, String, String, String) {
    (
        info.title.clone().unwrap_or_default(),
        info.upper_name.clone().unwrap_or_default(),
        format!("共{}条视频", info.media_count.unwrap_or(0)),
        format!(
            "{}次播放",
            display_format::count(info.view_count.or(info.play_count).unwrap_or(0))
        ),
    )
}

fn load_header_cover() {
    let Some((url, covers, rt, season_id)) = with_state(|s| {
        let url = cover_url(s.info.as_ref().and_then(|i| i.cover.as_deref()));
        (url, s.covers.clone(), s.rt.clone(), s.season_id)
    }) else {
        return;
    };
    if url.is_empty() {
        return;
    }
    let put = move |px: crate::covers::Pixels| {
        with_state(|s| {
            if s.season_id == season_id
                && let Some(app) = s.window.upgrade()
            {
                app.global::<SubDetail>().set_cover(Image::from_rgba8(px));
            }
        });
    };
    if let Some(px) = covers.cached(&url) {
        put(px);
        return;
    }
    rt.spawn(async move {
        if let Some(px) = covers.load(&url).await {
            let _ = slint::invoke_from_event_loop(move || put(px));
        }
    });
}

fn publish_videos(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<SubDetail>();
    ui.set_phase(s.videos.phase);
    ui.set_refreshing(s.videos.loading && s.videos.footer != FooterPhase::Loading);
    ui.set_error(s.videos.error.as_str().into());
    ui.set_footer(s.videos.footer);
    ui.set_footer_error(s.videos.footer_error.as_str().into());
}

/// 点视频进详情页（基线 `SubVideoCardH._open`）。
fn video_clicked(i: i32) {
    let bvid = usize::try_from(i)
        .ok()
        .and_then(|i| with_state(|s| s.videos.items.get(i).and_then(|m| m.bvid.clone())).flatten());
    match bvid {
        Some(b) if !b.is_empty() => crate::nav::open_video(&b),
        _ => not_migrated("这类稿件"),
    }
}

// ------------------------------------------------------------------ 封面

#[derive(Debug, Clone, Copy)]
enum Which {
    Subs,
    Videos,
}

fn card_url(s: &State, which: Which, row: usize) -> Option<String> {
    match which {
        Which::Subs => s.subs.cards.row_data(row).map(|c| c.cover_url.to_string()),
        Which::Videos => s
            .videos
            .cards
            .row_data(row)
            .map(|c| c.cover_url.to_string()),
    }
}

fn generation(s: &State, which: Which) -> u64 {
    match which {
        Which::Subs => s.subs.generation,
        Which::Videos => s.videos.generation,
    }
}

fn row_count(s: &State, which: Which) -> usize {
    match which {
        Which::Subs => s.subs.cards.row_count(),
        Which::Videos => s.videos.cards.row_count(),
    }
}

fn load_covers(s: &State, which: Which, from: usize) {
    let generation_now = generation(s, which);
    for row in from..row_count(s, which) {
        let Some(url) = card_url(s, which, row).filter(|u| !u.is_empty()) else {
            continue;
        };
        if let Some(px) = s.covers.cached(&url) {
            put_cover(s, which, row, &url, px);
            continue;
        }
        let covers = s.covers.clone();
        s.rt.spawn(async move {
            if let Some(px) = covers.load(&url).await {
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| {
                        if generation(s, which) == generation_now {
                            put_cover(s, which, row, &url, px);
                        }
                    });
                });
            }
        });
    }
}

fn put_cover(s: &State, which: Which, row: usize, url: &str, px: crate::covers::Pixels) {
    match which {
        Which::Subs => {
            if let Some(mut card) = s.subs.cards.row_data(row)
                && card.cover_url.as_str() == url
            {
                card.cover = Image::from_rgba8(px);
                s.subs.cards.set_row_data(row, card);
            }
        }
        Which::Videos => {
            if let Some(mut card) = s.videos.cards.row_data(row)
                && card.cover_url.as_str() == url
            {
                card.cover = Image::from_rgba8(px);
                s.videos.cards.set_row_data(row, card);
            }
        }
    }
}

// ------------------------------------------------------------------ 调试

/// `KK_NAV` 里 `sub…` 那几个动作，`rest` 是去掉 `sub` 之后的部分。
pub fn debug_run(app: &AppWindow, rest: &str) {
    if rest.is_empty() {
        open();
    } else if let Some(n) = rest.strip_prefix("-open=").and_then(|n| n.parse().ok()) {
        sub_clicked(n);
    } else if let Some(n) = rest.strip_prefix("-cancel=").and_then(|n| n.parse().ok()) {
        ask_cancel(n);
    } else if let Some(id) = rest.strip_prefix("-detail=").and_then(|n| n.parse().ok()) {
        open_detail(id, None);
    } else if let Some(v) = rest.strip_prefix("-desc=") {
        set_page_desc(v == "1");
    } else if rest == "-page-menu" {
        app.invoke_show_sub_page_menu();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sub_labels_by_kind() {
        let mut s = SubItem {
            kind: Some(11),
            ..Default::default()
        };
        assert_eq!(sub_label(&s), "收藏夹");
        s.kind = Some(21);
        assert_eq!(sub_label(&s), "合集");
        s.kind = Some(7);
        assert_eq!(sub_label(&s), "其它(7)");
    }

    #[test]
    fn sub_card_texts() {
        let s = SubItem {
            kind: Some(21),
            title: Some("合集".to_owned()),
            upper_name: Some("up".to_owned()),
            media_count: Some(12),
            ..Default::default()
        };
        let c = sub_card(&s);
        assert_eq!(c.meta.as_str(), "12个视频");
        assert_eq!(c.badge.as_str(), "合集");
        assert_eq!(c.up_name.as_str(), "up");
    }

    #[test]
    fn header_prefers_view_count() {
        let mut s = SubItem {
            title: Some("t".to_owned()),
            media_count: Some(3),
            view_count: Some(12_345),
            play_count: Some(1),
            ..Default::default()
        };
        let (_, _, count, play) = header_texts(&s);
        assert_eq!(count, "共3条视频");
        assert_eq!(play, format!("{}次播放", display_format::count(12_345)));
        s.view_count = None;
        assert_eq!(
            header_texts(&s).3,
            format!("{}次播放", display_format::count(1))
        );
    }

    #[test]
    fn video_card_hides_zero_duration_and_date() {
        let m = FavSeasonMedia {
            title: Some("v".to_owned()),
            duration: Some(0),
            pubtime: Some(0),
            play_count: Some(5),
            ..Default::default()
        };
        let c = video_card(&m, 0, 0);
        assert_eq!(c.duration.as_str(), "");
        assert_eq!(c.date.as_str(), "");
        assert_eq!(c.view.as_str(), display_format::count(5));
    }
}
