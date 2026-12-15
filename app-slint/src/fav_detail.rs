//! 收藏夹详情与收藏夹内搜索（#424，EPIC #351 模块 5）。
//!
//! 对应基线 `FavDetailPage` / `FavDetailController` / `BaseFavController`
//! / `FavVideoCardH` 与 `FavSearchPage` / `FavSearchController`。接口都在 Rust
//! （`bili_api::fav`：`fav_detail_request` + `parse_fav_detail`、
//! `fav_video_request`、`copy_or_move_fav_request`、`clean_fav_request`、
//! `delete_folder_request`、`fav_folder_request`），点开去哪、角标、资源串、
//! 页码倒序与到底判定在 `bili_domain::mine`（#424）；这里只管什么时候取、把
//! 结果摆到界面上。
//!
//! - **账号**：全部走主账号（基线 `Accounts.main`），按路径查表。
//! - **本人 / 别人**：首屏回来后按 `info.mid == 主账号 mid` 判（基线
//!   `customHandleResponse`）。本人：长按 / 右键多选、卡片右下角取消收藏、
//!   菜单里有清除失效与删除；别人（订阅、UP 主空间进来，#428 / 模块 6 复用
//!   [`open`]）：只读，封面右上角与菜单里是收藏 / 取消收藏这个收藏夹。
//! - **排序**：最近收藏 / 最多播放 / 最近投稿，另有页码正序 / 倒序（倒序从
//!   最后一页往前翻，每页内部也倒过来；内容数为 0 时不让切）。
//! - **到底**：空页，或 `mine::fav_detail_reached_end`。搜索只看空页与
//!   `has_more == false`（基线搜索控制器）。
//! - **点开**：稿件进详情页、失效进 UP 主空间（#459）；音频进音频页（#654）；番剧进番剧详情播放页（#904）。
//!   详情页与搜索页都带播放列表（#433 / #542），「播放全部」见 `play_all.rs`（#433），
//!   「分享至动态」开转发面板（#499，
//!   `dyn_publish::open_share_fav`）；「排序 / 编辑信息」在
//!   [`crate::fav_edit`]（#425）。
//!
//! 调试：`KK_NAV=…:fav-detail=<media_id>` 打开一个收藏夹，`fav-select=n`、
//! `fav-order=n`、`fav-desc=0|1`、`fav-menu=order|page|more`、`fav-remove=n`、
//! `fav-copy` / `fav-move`、`fav-clean`、`fav-delete`、`fav-search=关键字`。

use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use bili_api::fav::{FavMoveMode, FavMoveTarget, FavOrder};
use bili_api::http::{RequestContext, TransportConfig};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::display_format;
use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::fav::{FavDetail as Page, FavFolder, FavMedia};
use bili_domain::mine::{self, FavMediaBadge, FavMediaOpenKind};
use slint::{ComponentHandle, Image, Weak};
use tokio::runtime::Handle;

use crate::covers::Covers;
use crate::session::{Session, api};
use crate::slots::SlotList;
use crate::swap_slots::{Stage, SwapList};
use crate::{AppWindow, FavDetail, FavItemCard, FavItemSlotSet, FavSearch, FeedPhase, FooterPhase};

/// 收藏夹详情的页号（`app.slint` 的 `page`）。
pub const DETAIL_PAGE: i32 = 16;
/// 收藏夹内搜索的页号。
pub const SEARCH_PAGE: i32 = 17;

/// 每页条数（基线 `_ps = 20`）。
const PAGE_SIZE: i64 = 20;

/// 排序（界面上的下标 → 协议取值），与 `fav_page.slint` 的 `OrderMenu` 一致。
const ORDERS: [FavOrder; 3] = [FavOrder::Mtime, FavOrder::View, FavOrder::Pubtime];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Which {
    Detail,
    Search,
}

struct List {
    items: Vec<FavMedia>,
    /// 界面只摆可见区附近的几张（#938）。
    cards: SwapList<FavItemCard>,
    /// 选中的 id（基线 `idOf` = id，同一个收藏夹里一个资源只有一条）。
    selected: HashSet<i64>,
    selecting: bool,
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
            cards: SwapList::default(),
            selected: HashSet::new(),
            selecting: false,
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
        self.selected.clear();
        self.selecting = false;
        self.phase = FeedPhase::Loading;
        self.footer = FooterPhase::Idle;
        self.loading = false;
        self.end = false;
        self.page = 1;
    }
}

/// 等确认框回话的动作。
#[derive(Debug, Clone, Copy)]
enum Pending {
    /// 卡片右下角的取消收藏：那一条的 id。
    RemoveOne(Which, i64),
    RemoveSelected(Which),
    DeleteFolder,
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    covers: Arc<Covers>,
    // ---- 详情
    media_id: i64,
    info: Option<FavFolder>,
    /// 内容数：首屏取自 `info`，取消收藏 / 移动后本地递减（基线 `mediaCount`）。
    media_count: i64,
    /// 是否已收藏这个（别人的）收藏夹（基线 `favState`）。
    faved: bool,
    is_owner: bool,
    order: usize,
    page_desc: bool,
    detail: List,
    // ---- 搜索
    search_media_id: i64,
    /// 0 这个收藏夹，1 全部收藏夹（基线 `type`）。
    search_type: i64,
    /// 进搜索页时带进来的收藏夹标题与内容数（基线 `/favSearch` 的两个参数）。
    /// 搜索页没有 `info` / `media_count`，播放列表来源（#542）只能靠这两个值。
    search_title: String,
    search_count: i64,
    search_is_owner: bool,
    search_order: usize,
    keyword: String,
    search: List,
    pending: Option<Pending>,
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
    let ui = app.global::<FavDetail>();
    ui.on_refresh(|| reload(Which::Detail));
    ui.on_load_more(|| load(Which::Detail, false));
    ui.on_retry(|| retry(Which::Detail));
    ui.on_clicked(|i| clicked(Which::Detail, i));
    ui.on_play_all(play_all);
    ui.on_long_pressed(|i| long_pressed(Which::Detail, i));
    ui.on_remove(|i| ask_remove_one(Which::Detail, i));
    ui.on_set_order(|i| set_order(Which::Detail, i));
    ui.on_set_page_desc(set_page_desc);
    ui.on_search(open_search_current);
    ui.on_share(share);
    ui.on_toggle_fav(toggle_fav);
    ui.on_share_dyn(share_dyn);
    ui.on_sort_items(crate::fav_edit::open_item_sort);
    ui.on_edit(|| {
        if let Some(id) = with_state(|s| s.media_id) {
            crate::fav_edit::open_edit(id);
        }
    });
    ui.on_clean(clean);
    ui.on_delete_folder(ask_delete_folder);
    ui.on_up_clicked(|| {
        if let Some(mid) = with_state(|s| s.info.as_ref()?.upper_mid).flatten() {
            crate::nav::open_space(mid);
        }
    });
    ui.on_select_all(|| select_all(Which::Detail));
    ui.on_cancel_select(|| cancel_select(Which::Detail));
    ui.on_remove_selected(|| ask_remove_selected(Which::Detail));
    ui.on_copy_selected(|copy| copy_or_move(Which::Detail, copy));
    ui.on_confirm_accept(confirm_accept);
    ui.on_confirm_cancel(confirm_cancel);
    // 详情与搜索各只有一份列表，建好就摆上；可见区直接交给它，不经 `with_state`
    // （见 `swap_slots::Stage`）。
    let detail = List::new();
    let stage = Stage::default();
    stage.show(&detail.cards);
    ui.on_arrange(move |view, fresh| stage.arrange(&view, fresh));

    let ui = app.global::<FavSearch>();
    ui.on_submit(submit);
    ui.on_set_order(|i| set_order(Which::Search, i));
    ui.on_load_more(|| load(Which::Search, false));
    ui.on_retry(|| retry(Which::Search));
    ui.on_clicked(|i| clicked(Which::Search, i));
    ui.on_long_pressed(|i| long_pressed(Which::Search, i));
    ui.on_remove(|i| ask_remove_one(Which::Search, i));
    ui.on_select_all(|| select_all(Which::Search));
    ui.on_cancel_select(|| cancel_select(Which::Search));
    ui.on_remove_selected(|| ask_remove_selected(Which::Search));
    ui.on_copy_selected(|copy| copy_or_move(Which::Search, copy));
    ui.on_confirm_accept(confirm_accept);
    ui.on_confirm_cancel(confirm_cancel);
    let search = List::new();
    let stage = Stage::default();
    stage.show(&search.cards);
    ui.on_arrange(move |view, fresh| stage.arrange(&view, fresh));

    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        session,
        covers,
        media_id: 0,
        info: None,
        media_count: 0,
        faved: false,
        is_owner: false,
        order: 0,
        page_desc: false,
        detail,
        search_media_id: 0,
        search_type: 0,
        search_title: String::new(),
        search_count: 0,
        search_is_owner: false,
        search_order: 0,
        keyword: String::new(),
        search,
        pending: None,
    }));
}

/// 读的请求上下文：主账号；没登录按未登录发（公开收藏夹照样能看）。
fn read_context(session: &Session, anon: &crate::session::Anonymous) -> RequestContext {
    session.context(anon, api::FAV_RESOURCE_LIST)
}

/// 写操作的请求上下文：要带 csrf，没登录就没有。
fn write_context(session: &Session, path: &str) -> Result<RequestContext, DomainError> {
    session
        .account_for(path)
        .as_ref()
        .and_then(bili_api::account_request::web_context)
        .ok_or_else(|| DomainError::new(ErrorKind::Auth, "请先登录"))
}

fn main_mid(s: &State) -> Option<i64> {
    s.session.main_account().and_then(|a| a.mid())
}

// ------------------------------------------------------------------ 打开

/// 从收藏页点开自己的收藏夹。
pub fn open_folder(f: &FavFolder) {
    open(f.id);
}

/// 打开一个收藏夹（基线 `/favDetail?mediaId=`）：自己的、订阅的、UP 主空间
/// 里的都走这里，是不是本人等首屏回来再判。每次都是新页面（基线每次进来
/// 一个新控制器）：排序、页码顺序复位。
pub fn open(media_id: i64) {
    with_state(|s| {
        s.media_id = media_id;
        s.info = None;
        s.media_count = 0;
        s.faved = false;
        s.is_owner = false;
        s.order = 0;
        s.page_desc = false;
        s.pending = None;
        s.detail.reset();
        publish_header(s);
        publish(s, Which::Detail);
    });
    if let Some(app) = window() {
        app.invoke_open_page(DETAIL_PAGE);
    }
    scroll_top(Which::Detail);
    load(Which::Detail, true);
}

/// 打开收藏夹内搜索页（基线 `/favSearch`）：`kind` 0 这个收藏夹、1 全部；
/// 每次进来都是空的。`title` / `count` 是调用方带进来的收藏夹标题与内容数，
/// 给「播放全部」（#433 / #542）用——搜索页自己不取 `info`。
pub fn open_search(media_id: i64, kind: i64, title: &str, count: i64, is_owner: bool) {
    with_state(|s| {
        s.search_media_id = media_id;
        s.search_type = kind;
        s.search_title = title.to_owned();
        s.search_count = count;
        s.search_is_owner = is_owner;
        s.search_order = 0;
        s.keyword.clear();
        s.search.reset();
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<FavSearch>();
            ui.set_keyword("".into());
            ui.set_searched(false);
            ui.set_is_owner(is_owner);
            ui.set_order(0);
        }
        publish(s, Which::Search);
    });
    if let Some(app) = window() {
        app.invoke_open_page(SEARCH_PAGE);
    }
}

/// 从详情页进搜索页（基线 `fav_detail/view.dart` 的放大镜）：带当前收藏夹的
/// 标题与内容数。收藏夹还没取回来时标题为空，基线此时也是 `null`。
fn open_search_current() {
    let args = with_state(|s| {
        let title = s.info.as_ref().map(|f| f.title.clone()).unwrap_or_default();
        (s.media_id, title, s.media_count, s.is_owner)
    });
    if let Some((id, title, count, owner)) = args {
        open_search(id, 0, &title, count, owner);
    }
}

fn list(s: &State, which: Which) -> &List {
    match which {
        Which::Detail => &s.detail,
        Which::Search => &s.search,
    }
}

fn list_mut(s: &mut State, which: Which) -> &mut List {
    match which {
        Which::Detail => &mut s.detail,
        Which::Search => &mut s.search,
    }
}

fn owner(s: &State, which: Which) -> bool {
    match which {
        Which::Detail => s.is_owner,
        Which::Search => s.search_is_owner,
    }
}

fn scroll_top(which: Which) {
    with_state(|s| {
        let l = list_mut(s, which);
        l.scroll_token = l.scroll_token.wrapping_add(1);
        let token = l.scroll_token;
        if let Some(app) = s.window.upgrade() {
            match which {
                Which::Detail => app.global::<FavDetail>().set_scroll_token(token),
                Which::Search => app.global::<FavSearch>().set_scroll_token(token),
            }
        }
    });
}

/// 换排序 / 页码顺序 / 清除失效之后重新取（基线 `onReload`：回到加载态、
/// 滚回顶部）。
fn reload(which: Which) {
    with_state(|s| {
        let l = list_mut(s, which);
        l.phase = FeedPhase::Loading;
        if l.selecting {
            l.selecting = false;
        }
        publish(s, which);
    });
    scroll_top(which);
    load(which, true);
}

fn set_order(which: Which, i: i32) {
    let Some(i) = usize::try_from(i).ok().filter(|&i| i < ORDERS.len()) else {
        return;
    };
    with_state(|s| {
        match which {
            Which::Detail => s.order = i,
            Which::Search => s.search_order = i,
        }
        if let Some(app) = s.window.upgrade() {
            let v = i32::try_from(i).unwrap_or(0);
            match which {
                Which::Detail => app.global::<FavDetail>().set_order(v),
                Which::Search => app.global::<FavSearch>().set_order(v),
            }
        }
    });
    // 基线搜索页没搜过时换排序也会取一次（空关键字）；这里只在搜过时取。
    if which == Which::Search && with_state(|s| s.keyword.is_empty()).unwrap_or(true) {
        return;
    }
    reload(which);
}

/// 页码正序 / 倒序（基线 `updatePageOrder`：内容数为 0 时什么也不做）。
fn set_page_desc(desc: bool) {
    let changed = with_state(|s| {
        if s.media_count == 0 || s.page_desc == desc {
            return false;
        }
        s.page_desc = desc;
        publish_header(s);
        true
    })
    .unwrap_or(false);
    if changed {
        reload(Which::Detail);
    }
}

fn submit() {
    let keyword = window()
        .map(|app| app.global::<FavSearch>().get_keyword().trim().to_owned())
        .unwrap_or_default();
    // 基线：没字时不搜。
    if keyword.is_empty() {
        return;
    }
    with_state(|s| {
        s.keyword = keyword;
        clear_selection(s, Which::Search);
        s.search.selecting = false;
        s.search.phase = FeedPhase::Loading;
        if let Some(app) = s.window.upgrade() {
            app.global::<FavSearch>().set_searched(true);
        }
        publish(s, Which::Search);
    });
    scroll_top(Which::Search);
    load(Which::Search, true);
}

fn retry(which: Which) {
    // 首屏失败重来；翻页失败只重取下一页。
    let fresh = with_state(|s| list(s, which).phase != FeedPhase::Ready).unwrap_or(true);
    if !fresh {
        with_state(|s| list_mut(s, which).footer = FooterPhase::Idle);
    }
    load(which, fresh);
}

// ------------------------------------------------------------------ 取数

struct Job {
    media_id: i64,
    page: i64,
    keyword: String,
    order: FavOrder,
    kind: i64,
    page_desc: bool,
}

/// 取一页。`fresh` 从头取（刷新），否则取下一页。
fn load(which: Which, fresh: bool) {
    let job = with_state(|s| {
        let media_count = s.media_count;
        let page_desc = which == Which::Detail && s.page_desc;
        let job_base = match which {
            Which::Detail => (s.media_id, String::new(), ORDERS[s.order], 0),
            Which::Search => (
                s.search_media_id,
                s.keyword.clone(),
                ORDERS[s.search_order],
                s.search_type,
            ),
        };
        let l = list_mut(s, which);
        if fresh {
            l.generation += 1;
            l.page = mine::page_order_first_page(page_desc, media_count, PAGE_SIZE);
            l.end = false;
            l.loading = false;
            l.footer = FooterPhase::Idle;
        } else if l.loading || l.end || l.phase != FeedPhase::Ready || l.footer != FooterPhase::Idle
        {
            return None;
        }
        l.loading = true;
        if !fresh {
            l.footer = FooterPhase::Loading;
        }
        let (media_id, keyword, order, kind) = job_base;
        let job = Job {
            media_id,
            page: l.page,
            keyword,
            order,
            kind,
            page_desc,
        };
        let generation = l.generation;
        publish(s, which);
        Some((job, generation, s.rt.clone(), s.session.clone()))
    })
    .flatten();
    let Some((job, generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let anon = session.get().await;
        let ctx = read_context(&session, &anon);
        let req = bili_api::fav::fav_detail_request(
            job.media_id,
            job.page,
            PAGE_SIZE,
            &job.keyword,
            job.order,
            job.kind,
        );
        let page_desc = job.page_desc;
        let result = bili_api::fav::fetch(&transport, &ctx, &req, |b| {
            bili_api::fav::parse_fav_detail(b, page_desc)
        })
        .await;
        if let Err(e) = &result {
            crate::login::note_error_code(e.code());
        }
        let page = job.page;
        let _ = slint::invoke_from_event_loop(move || {
            loaded(which, generation, fresh, page, page_desc, result);
            // 内容排序页开着时把新取到的接过去（#425）。
            if which == Which::Detail {
                crate::fav_edit::detail_loaded();
            }
        });
    });
}

fn loaded(
    which: Which,
    generation: u64,
    fresh: bool,
    page: i64,
    page_desc: bool,
    result: Result<Page, DomainError>,
) {
    with_state(|s| {
        if list(s, which).generation != generation {
            return;
        }
        let (now, offset) = clock();
        // 首屏带回收藏夹信息（基线 `customHandleResponse` 只在刷新时取）。
        if which == Which::Detail
            && fresh
            && let Ok(p) = &result
            && let Some(info) = &p.info
        {
            s.is_owner = main_mid(s) == Some(info.mid);
            s.media_count = info.media_count;
            s.faved = info.fav_state == Some(1);
            s.info = Some(info.clone());
            publish_header(s);
        }
        let media_count = s.media_count;
        let l = list_mut(s, which);
        l.loading = false;
        match result {
            Ok(p) => {
                if fresh {
                    l.items.clear();
                    l.cards.set_vec(Vec::new());
                    l.selected.clear();
                    l.selecting = false;
                }
                let empty = p.medias.is_empty();
                let from = l.cards.row_count();
                l.cards
                    .extend(p.medias.iter().map(|m| card_view(m, false, now, offset)));
                l.items.extend(p.medias);
                l.page = mine::page_order_next(page_desc, page);
                l.end = empty
                    || match which {
                        Which::Detail => mine::fav_detail_reached_end(
                            page_desc,
                            page,
                            p.has_more,
                            l.items.len(),
                            media_count,
                        ),
                        Which::Search => p.has_more == Some(false),
                    };
                l.phase = FeedPhase::Ready;
                l.error.clear();
                l.footer = if l.end {
                    FooterPhase::End
                } else {
                    FooterPhase::Idle
                };
                load_covers(s, which, from);
            }
            Err(e) => {
                if fresh || l.items.is_empty() {
                    l.phase = FeedPhase::Error;
                    l.error = e.detail().to_owned();
                } else {
                    l.footer = FooterPhase::Error;
                    l.footer_error = e.detail().to_owned();
                }
            }
        }
        if which == Which::Detail {
            publish_header(s);
        }
        publish(s, which);
    });
}

// ------------------------------------------------------------ 排序 / 编辑（#425）

/// 内容排序页要的那一份。
pub struct SortSnapshot {
    pub media_id: i64,
    pub title: String,
    pub media_count: i64,
    pub items: Vec<FavMedia>,
    pub cards: Vec<FavItemCard>,
    pub footer: FooterPhase,
    pub footer_error: String,
}

/// 详情列表取到了时给排序页一份拷贝（基线 `loadingState` 是 Success 才进）。
pub fn sort_snapshot() -> Option<SortSnapshot> {
    with_state(|s| {
        (s.detail.phase == FeedPhase::Ready).then(|| SortSnapshot {
            media_id: s.media_id,
            title: s.info.as_ref().map(|f| f.title.clone()).unwrap_or_default(),
            media_count: s.media_count,
            items: s.detail.items.clone(),
            cards: s
                .detail
                .cards
                .to_vec()
                .into_iter()
                .map(|mut c| {
                    c.checked = false;
                    c
                })
                .collect(),
            footer: s.detail.footer,
            footer_error: s.detail.footer_error.clone(),
        })
    })
    .flatten()
}

/// 排序页滚到底：详情页取下一页（基线 `onLoadMore`），取完由
/// [`crate::fav_edit::detail_loaded`] 接过去。页脚失败时先复位再取。
pub fn load_more_for_sort() {
    with_state(|s| {
        if s.detail.footer == FooterPhase::Error {
            s.detail.footer = FooterPhase::Idle;
        }
    });
    load(Which::Detail, false);
    crate::fav_edit::detail_loaded();
}

/// 内容排序提交成功：详情列表换成排好的顺序（基线 `loadingState = sortList`），
/// 卡片按 id 挪过去，已取到的封面跟着走。
pub fn items_sorted(media_id: i64, items: Vec<FavMedia>) {
    with_state(|s| {
        if s.media_id != media_id {
            return;
        }
        let (now, offset) = clock();
        let mut cards: std::collections::HashMap<i64, FavItemCard> = s
            .detail
            .items
            .iter()
            .zip(s.detail.cards.to_vec())
            .map(|(m, c)| (id_of(m), c))
            .collect();
        let sorted: Vec<FavItemCard> = items
            .iter()
            .map(|m| {
                cards
                    .remove(&id_of(m))
                    .unwrap_or_else(|| card_view(m, false, now, offset))
            })
            .collect();
        s.detail.items = items;
        s.detail.cards.set_vec(sorted);
        s.detail.selected.clear();
        s.detail.selecting = false;
        publish(s, Which::Detail);
    });
}

/// 编辑信息成功：头部换成新的（基线 `setFolderInfo`：信息、内容数、收藏状态）。
pub fn folder_edited(f: FavFolder) {
    // 不按 id 比对：编辑页只从当前详情进，基线也不比。
    with_state(|s| {
        s.media_count = f.media_count;
        s.faved = f.fav_state == Some(1);
        s.info = Some(f);
        publish_header(s);
    });
}

fn clock() -> (i64, i64) {
    let now = chrono::Local::now();
    (now.timestamp(), i64::from(now.offset().local_minus_utc()))
}

// ------------------------------------------------------------------ 界面

/// 头部与顶栏（基线 `_flexibleSpace`、标题、菜单的显隐）。
fn publish_header(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<FavDetail>();
    let info = s.info.as_ref();
    ui.set_title(info.map(|f| f.title.as_str()).unwrap_or_default().into());
    ui.set_up_name(
        info.and_then(|f| f.upper_name.as_deref())
            .unwrap_or_default()
            .into(),
    );
    ui.set_intro(
        info.and_then(|f| f.intro.as_deref())
            .unwrap_or_default()
            .into(),
    );
    let count = format!("共{}条视频", s.media_count);
    ui.set_meta(
        match info {
            Some(f) => format!("{count} · {}", crate::fav::public_text(f.attr)),
            None => String::new(),
        }
        .into(),
    );
    ui.set_count_text(count.into());
    ui.set_is_owner(s.is_owner);
    ui.set_logged_in(main_mid(s).is_some());
    // 基线：别人的收藏夹，取到之后才显示收藏按钮。
    ui.set_show_fav(!s.is_owner && s.detail.phase == FeedPhase::Ready && info.is_some());
    ui.set_faved(s.faved);
    ui.set_is_public(info.is_some_and(|f| mine::fav_folder_is_public(f.attr)));
    ui.set_is_default(info.is_none_or(|f| mine::fav_folder_is_default(f.attr)));
    ui.set_order(i32::try_from(s.order).unwrap_or(0));
    ui.set_page_desc(s.page_desc);
    if let Some(f) = info {
        load_header_cover(s, &f.cover);
    } else {
        ui.set_cover(Image::default());
    }
}

fn load_header_cover(s: &State, raw: &str) {
    let url = crate::fav::cover_url(raw);
    if url.is_empty() {
        return;
    }
    if let Some(px) = s.covers.cached(&url) {
        if let Some(app) = s.window.upgrade() {
            app.global::<FavDetail>().set_cover(Image::from_rgba8(px));
        }
        return;
    }
    let covers = s.covers.clone();
    let media_id = s.media_id;
    s.rt.spawn(async move {
        if let Some(px) = covers.load(&url).await {
            let _ = slint::invoke_from_event_loop(move || {
                with_state(|s| {
                    if s.media_id == media_id
                        && let Some(app) = s.window.upgrade()
                    {
                        app.global::<FavDetail>().set_cover(Image::from_rgba8(px));
                    }
                });
            });
        }
    });
}

/// 把一份列表的状态写到界面。
fn publish(s: &State, which: Which) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let l = list(s, which);
    let count = i32::try_from(l.selected.len()).unwrap_or(i32::MAX);
    match which {
        Which::Detail => {
            let ui = app.global::<FavDetail>();
            ui.set_items(l.cards.items());
            ui.set_slots(slot_set(&l.cards));
            ui.set_phase(l.phase);
            ui.set_refreshing(l.loading && l.footer != FooterPhase::Loading);
            ui.set_error(l.error.as_str().into());
            ui.set_footer(l.footer);
            ui.set_footer_error(l.footer_error.as_str().into());
            ui.set_selecting(l.selecting);
            ui.set_checked_count(count);
        }
        Which::Search => {
            let ui = app.global::<FavSearch>();
            ui.set_items(l.cards.items());
            ui.set_slots(slot_set(&l.cards));
            ui.set_phase(l.phase);
            ui.set_error(l.error.as_str().into());
            ui.set_footer(l.footer);
            ui.set_footer_error(l.footer_error.as_str().into());
            ui.set_selecting(l.selecting);
            ui.set_checked_count(count);
        }
    }
}

/// 一项的卡片：文案在这里给，判定都来自 `bili_domain::mine`。
fn card_view(m: &FavMedia, checked: bool, now: i64, offset: i64) -> FavItemCard {
    let ogv = m.is_ogv();
    let mut c = FavItemCard {
        title: m.title.clone().unwrap_or_default().into(),
        up_name: m.upper_name.clone().unwrap_or_default().into(),
        cover_url: m
            .cover
            .as_deref()
            .map(crate::fav::cover_url)
            .unwrap_or_default()
            .into(),
        date: m
            .fav_time
            .map(|t| display_format::relative_date(t, now, offset))
            .unwrap_or_default()
            .into(),
        checked,
        ..Default::default()
    };
    if !ogv {
        // 基线 `topStats`：番剧不显示播放 / 弹幕数。
        c.view = m
            .play_count
            .map(display_format::count)
            .unwrap_or_default()
            .into();
        c.danmaku = m
            .danmaku_count
            .map(display_format::count)
            .unwrap_or_default()
            .into();
    } else if let Some(intro) = m.intro.as_deref().filter(|i| !i.is_empty()) {
        c.sub = intro.into();
    }
    c.duration = m
        .duration
        .filter(|&d| d > 0)
        .map(display_format::duration)
        .unwrap_or_default()
        .into();
    c.badge = match m.badge() {
        Some(FavMediaBadge::Audio) => "音频".into(),
        Some(FavMediaBadge::Ogv(t)) => t.into(),
        None => "".into(),
    };
    c
}

fn load_covers(s: &State, which: Which, from: usize) {
    let l = list(s, which);
    let generation = l.generation;
    for row in from..l.cards.row_count() {
        let Some(card) = l.cards.row_data(row) else {
            continue;
        };
        let url = card.cover_url.to_string();
        if url.is_empty() {
            continue;
        }
        if let Some(px) = s.covers.cached(&url) {
            put_cover(&l.cards, row, &url, px);
            continue;
        }
        let covers = s.covers.clone();
        s.rt.spawn(async move {
            if let Some(px) = covers.load(&url).await {
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| {
                        let l = list(s, which);
                        if l.generation == generation {
                            put_cover(&l.cards, row, &url, px);
                        }
                    });
                });
            }
        });
    }
}

fn slot_set(cards: &SwapList<FavItemCard>) -> FavItemSlotSet {
    FavItemSlotSet {
        rows: cards.rows(),
        spots: cards.spots(),
        extent: cards.extent(),
    }
}

fn put_cover(model: &SlotList<FavItemCard>, row: usize, url: &str, px: crate::covers::Pixels) {
    if let Some(mut card) = model.row_data(row)
        && card.cover_url.as_str() == url
    {
        card.cover = Image::from_rgba8(px);
        model.set_row_data(row, card);
    }
}

// ------------------------------------------------------------------ 点击

fn id_of(m: &FavMedia) -> i64 {
    m.id.unwrap_or_default()
}

fn clicked(which: Which, i: i32) {
    let Ok(i) = usize::try_from(i) else { return };
    let item = with_state(|s| {
        if list(s, which).selecting {
            toggle(s, which, i);
            return None;
        }
        let m = list(s, which).items.get(i).cloned()?;
        // 点开稿件带上播放列表（#433 / #542，基线 `enablePlayAll` 默认开）：详情页
        // 点的不是第一条时从这一条接着播；搜索页基线一律从点的那一条接着播
        // （`fav_search/controller.dart` 写死 `isContinuePlaying: true`）。
        let source = match which {
            Which::Detail => Some(play_all_source(s, (i != 0).then_some(id_of(&m)))),
            Which::Search => Some(search_play_all_source(s, Some(id_of(&m)))),
        };
        Some((m, source))
    })
    .flatten();
    if let Some((m, source)) = item {
        match (source, m.open_kind(), video_bvid(&m)) {
            (Some(source), FavMediaOpenKind::Video, Some(bvid)) => {
                crate::play_all::start(source, &bvid);
            }
            _ => open_item(&m),
        }
    }
}

/// 稿件条目要打开的 BV 号：没有 bvid 时由 id 换算。
fn video_bvid(m: &FavMedia) -> Option<String> {
    m.bvid
        .clone()
        .filter(|b| !b.is_empty())
        .or_else(|| m.id.and_then(bili_protocol::bvid::av_to_bv))
}

/// 收藏夹详情页的播放列表来源（基线 `fav_detail/controller.dart` 的
/// `onViewFav`：`desc` 是 `!pageDesc`，总数是当前内容数）。
fn play_all_source(s: &State, continue_from: Option<i64>) -> crate::play_all::Source {
    crate::play_all::Source {
        title: s.info.as_ref().map(|f| f.title.clone()).unwrap_or_default(),
        media_type: bili_domain::play_queue::media_type::FAV,
        biz_id: s.media_id,
        desc: !s.page_desc,
        count: Some(s.media_count),
        continue_from,
        is_owner: s.is_owner,
        sort_field: None,
    }
}

/// 收藏夹内搜索页的播放列表来源（基线 `fav_search/controller.dart` 的
/// `onViewFav`）：收藏夹与它的标题 / 内容数都是进搜索页时带进来的（搜索页没有
/// `info`）；`desc` 写死 `true`（搜索页没有页码正序 / 倒序），且每次都从点的那
/// 一条接着播。`kind == 1`（从收藏页搜全部收藏夹）时基线拿的是第一个收藏夹，
/// 这里照搬——播放列表里找不到点开的这条时这一排不显示，与基线一致。
fn search_play_all_source(s: &State, continue_from: Option<i64>) -> crate::play_all::Source {
    crate::play_all::Source {
        title: s.search_title.clone(),
        media_type: bili_domain::play_queue::media_type::FAV,
        biz_id: s.search_media_id,
        desc: true,
        count: Some(s.search_count),
        continue_from,
        is_owner: s.search_is_owner,
        sort_field: None,
    }
}

/// 右下角「播放全部」（#433）：从第一条能播的开始（基线 `toViewPlayAll`，
/// 规则 `FavMedia::starts_play_all`）。
pub fn play_all() {
    let job = with_state(|s| {
        let bvid = s
            .detail
            .items
            .iter()
            .find(|m| m.starts_play_all())
            .and_then(video_bvid)?;
        Some((play_all_source(s, None), bvid))
    })
    .flatten();
    if let Some((source, bvid)) = job {
        crate::play_all::start(source, &bvid);
    }
}

/// 点开一项（基线 `FavVideoCardH._onTap`）：去哪由 `FavMedia::open_kind` 判。
fn open_item(m: &FavMedia) {
    match m.open_kind() {
        FavMediaOpenKind::Video => match video_bvid(m) {
            Some(b) => crate::nav::open_video(&b),
            None => not_migrated("这类稿件"),
        },
        // 失效稿件进 UP 主空间（#459）。
        FavMediaOpenKind::Space => match m.upper_mid {
            Some(mid) => crate::nav::open_space(mid),
            None => not_migrated("个人空间"),
        },
        // 音频条目进音频页（#654，基线 `itemType: 3`、来源 `audioCard`）。
        FavMediaOpenKind::Audio => crate::audio::open_audio_card(m.id),
        // 基线 `viewPgc(seasonId: ogvSeasonId, epId: id)`（#904）。
        FavMediaOpenKind::Pgc => crate::nav::open_pgc(m.ogv_season_id, m.id, None),
    }
}

/// 右键 / 长按：本人的收藏夹进入多选并选中这一张（基线别人的收藏夹长按是
/// 存封面，这里不做）。
fn long_pressed(which: Which, i: i32) {
    let Ok(i) = usize::try_from(i) else { return };
    with_state(|s| {
        if !owner(s, which) || list(s, which).selecting {
            return;
        }
        list_mut(s, which).selecting = true;
        toggle(s, which, i);
    });
}

fn toggle(s: &mut State, which: Which, i: usize) {
    let l = list_mut(s, which);
    let Some(item) = l.items.get(i) else { return };
    let id = id_of(item);
    let checked = if l.selected.remove(&id) {
        false
    } else {
        l.selected.insert(id);
        true
    };
    if let Some(mut card) = l.cards.row_data(i) {
        card.checked = checked;
        l.cards.set_row_data(i, card);
    }
    // 基线：取消到一个都不剩就退出多选。
    if l.selected.is_empty() {
        l.selecting = false;
    }
    publish(s, which);
}

fn select_all(which: Which) {
    with_state(|s| {
        let l = list_mut(s, which);
        l.selected = l.items.iter().map(id_of).collect();
        for row in 0..l.cards.row_count() {
            if let Some(mut card) = l.cards.row_data(row)
                && !card.checked
            {
                card.checked = true;
                l.cards.set_row_data(row, card);
            }
        }
        publish(s, which);
    });
}

fn clear_selection(s: &mut State, which: Which) {
    let l = list_mut(s, which);
    l.selected.clear();
    for row in 0..l.cards.row_count() {
        if let Some(mut card) = l.cards.row_data(row)
            && card.checked
        {
            card.checked = false;
            l.cards.set_row_data(row, card);
        }
    }
}

fn cancel_select(which: Which) {
    with_state(|s| {
        clear_selection(s, which);
        list_mut(s, which).selecting = false;
        publish(s, which);
    });
}

/// 选中项按列表顺序（请求稳定可复现）。
fn selected_items(s: &State, which: Which) -> Vec<FavMedia> {
    let l = list(s, which);
    l.items
        .iter()
        .filter(|m| l.selected.contains(&id_of(m)))
        .cloned()
        .collect()
}

/// 删掉一批之后从列表里摘掉（基线 `afterDeleteIds`）：摘空了而还没到底就
/// 重新取；`reload_if_empty` 为假时只摘（基线单条取消收藏 `removeAt`）。
fn removed(which: Which, ids: &[i64], reload_if_empty: bool) {
    let reload = with_state(|s| {
        let ids: HashSet<i64> = ids.iter().copied().collect();
        let l = list_mut(s, which);
        let mut row = 0;
        l.items.retain(|item| {
            let keep = !ids.contains(&id_of(item));
            if keep {
                row += 1;
            } else {
                l.cards.remove(row);
            }
            keep
        });
        for id in &ids {
            l.selected.remove(id);
        }
        if l.selecting && l.selected.is_empty() {
            l.selecting = false;
        }
        let reload = reload_if_empty && l.items.is_empty() && !l.end;
        publish(s, which);
        reload
    })
    .unwrap_or(false);
    if reload {
        load(which, true);
    }
}

/// 内容数减 n（基线 `updateCount`，只有详情页有，搜索页没有）。
fn decrease_count(which: Which, n: usize) {
    if which != Which::Detail {
        return;
    }
    with_state(|s| {
        s.media_count -= i64::try_from(n).unwrap_or(0);
        publish_header(s);
    });
}

fn spawn_write(
    path: &'static str,
    prepared: bili_api::request::PreparedWrite,
    done: impl FnOnce(Result<(), DomainError>) + Send + 'static,
) {
    let Some((rt, session)) = with_state(|s| (s.rt.clone(), s.session.clone())) else {
        return;
    };
    rt.spawn(async move {
        let result = match write_context(&session, path) {
            Ok(ctx) => {
                let transport = ReqwestTransport::new(TransportConfig::default());
                bili_api::fav::send_write(&transport, &ctx, &prepared).await
            }
            Err(e) => Err(e),
        };
        let _ = slint::invoke_from_event_loop(move || done(result));
    });
}

fn folder_of(s: &State, which: Which) -> i64 {
    match which {
        Which::Detail => s.media_id,
        Which::Search => s.search_media_id,
    }
}

/// 取消收藏（基线 `onCancelFav` / `onRemove`：`favVideo(resources, delIds)`）。
fn unfav(which: Which, items: Vec<FavMedia>, single: bool) {
    if items.is_empty() {
        return;
    }
    let Some(media_id) = with_state(|s| folder_of(s, which)) else {
        return;
    };
    let resources: Vec<String> = items.iter().map(FavMedia::resource).collect();
    let ids: Vec<i64> = items.iter().map(id_of).collect();
    let prepared = bili_api::fav::fav_video_request(
        &mine::fav_resources(&resources),
        "",
        &media_id.to_string(),
    );
    spawn_write(api::FAV_VIDEO, prepared, move |result| match result {
        Ok(()) => {
            decrease_count(which, ids.len());
            removed(which, &ids, !single);
            toast("取消收藏");
        }
        Err(e) => toast(e.detail()),
    });
}

/// 复制 / 移动到别的收藏夹（基线 `RequestUtils.onCopyOrMove`）。
fn copy_or_move(which: Which, copy: bool) {
    let Some((items, src, mid)) =
        with_state(|s| (selected_items(s, which), folder_of(s, which), main_mid(s)))
    else {
        return;
    };
    if items.is_empty() {
        return;
    }
    let title = if copy { "复制到" } else { "移动到" };
    crate::fav_pick::pick(title, move |target| {
        let (mode, path) = if copy {
            (FavMoveMode::Copy, api::COPY_FAV)
        } else {
            (FavMoveMode::Move, api::MOVE_FAV)
        };
        let resources: Vec<String> = items.iter().map(FavMedia::resource).collect();
        let ids: Vec<i64> = items.iter().map(id_of).collect();
        let prepared = bili_api::fav::copy_or_move_fav_request(
            mode,
            FavMoveTarget::Folder,
            Some(src),
            target,
            // 基线：复制带 mid，移动不带。
            if copy { mid } else { None },
            &mine::fav_move_resources(&resources),
        );
        spawn_write(path, prepared, move |result| match result {
            Ok(()) => {
                cancel_select(which);
                if !copy {
                    removed(which, &ids, true);
                    decrease_count(which, ids.len());
                }
                toast(if copy { "复制成功" } else { "移动成功" });
            }
            Err(e) => toast(e.detail()),
        });
    });
}

/// 清除失效内容（基线 `cleanFav`：不确认，成功后 200ms 重新取）。
fn clean() {
    let Some(media_id) = with_state(|s| s.media_id) else {
        return;
    };
    let prepared = bili_api::fav::clean_fav_request(media_id);
    spawn_write(api::CLEAN_FAV, prepared, |result| match result {
        Ok(()) => {
            toast("清除成功");
            slint::Timer::single_shot(Duration::from_millis(200), || reload(Which::Detail));
        }
        Err(e) => toast(e.detail()),
    });
}

/// 删除收藏夹：成功后返回收藏页并从列表里摘掉（基线 `Get.back(result: true)`）。
fn delete_folder() {
    let Some(media_id) = with_state(|s| s.media_id) else {
        return;
    };
    let prepared = bili_api::fav::delete_folder_request(&media_id.to_string());
    spawn_write(api::DELETE_FOLDER, prepared, move |result| match result {
        Ok(()) => {
            toast("删除成功");
            crate::fav::folder_deleted(media_id);
            crate::space_tabs::folder_deleted(media_id);
            crate::nav::back();
        }
        Err(e) => toast(e.detail()),
    });
}

/// 分享至动态（基线 `RepostPanel(rid: mediaId, dynType: 4300, pic: cover,
/// title, uname: upperName)`）。
fn share_dyn() {
    let Some((media_id, info)) = with_state(|s| (s.media_id, s.info.clone())) else {
        return;
    };
    let cover = info
        .as_ref()
        .map(|f| f.cover.clone())
        .filter(|c| !c.is_empty());
    let title = info.as_ref().map(|f| f.title.clone()).unwrap_or_default();
    let uname = info.and_then(|f| f.upper_name);
    crate::dyn_publish::open_share_fav(media_id, cover, &title, uname);
}

/// 收藏 / 取消收藏这个（别人的）收藏夹（基线 `onFav`）。
fn toggle_fav() {
    let Some((logged_in, media_id, faved)) =
        with_state(|s| (main_mid(s).is_some(), s.media_id, s.faved))
    else {
        return;
    };
    if !logged_in {
        toast("账号未登录");
        return;
    }
    let target = !faved;
    let prepared = bili_api::fav::fav_folder_request(media_id, target);
    let path = if target {
        api::FAV_FAV_FOLDER
    } else {
        api::UNFAV_FAV_FOLDER
    };
    spawn_write(path, prepared, move |result| match result {
        Ok(()) => {
            with_state(|s| {
                if s.media_id == media_id {
                    s.faved = target;
                    publish_header(s);
                }
            });
            toast(if target {
                "收藏成功"
            } else {
                "取消收藏成功"
            });
        }
        Err(e) => toast(e.detail()),
    });
}

/// 分享：基线调系统分享；桌面上复制链接。
fn share() {
    let Some((app, media_id)) = with_state(|s| (s.window.upgrade(), s.media_id)) else {
        return;
    };
    if let Some(app) = app {
        crate::share::copy_text(
            &app,
            &format!("https://www.bilibili.com/medialist/detail/ml{media_id}"),
            "已复制链接",
        );
    }
}

// ---------------------------------------------------------------- 确认框

fn show_confirm(which: Which, title: &str, text: &str, ok: &str) {
    if let Some(app) = window() {
        match which {
            Which::Detail => {
                let ui = app.global::<FavDetail>();
                ui.set_confirm_title(title.into());
                ui.set_confirm_text(text.into());
                ui.set_confirm_ok(ok.into());
            }
            Which::Search => {
                let ui = app.global::<FavSearch>();
                ui.set_confirm_title(title.into());
                ui.set_confirm_text(text.into());
                ui.set_confirm_ok(ok.into());
            }
        }
    }
}

fn hide_confirm() {
    if let Some(app) = window() {
        app.global::<FavDetail>().set_confirm_text("".into());
        app.global::<FavSearch>().set_confirm_text("".into());
    }
}

/// 确认框开着没有（返回键先关它）。
pub fn confirm_open() -> bool {
    with_state(|s| s.pending.is_some()).unwrap_or(false)
}

/// 多选中没有（返回键先退出多选，基线 `popScope`）。
pub fn selecting(page: i32) -> bool {
    with_state(|s| match page {
        DETAIL_PAGE => s.detail.selecting,
        SEARCH_PAGE => s.search.selecting,
        _ => false,
    })
    .unwrap_or(false)
}

/// 退出多选（返回键）。
pub fn leave_select(page: i32) {
    match page {
        DETAIL_PAGE => cancel_select(Which::Detail),
        SEARCH_PAGE => cancel_select(Which::Search),
        _ => {}
    }
}

fn ask_remove_one(which: Which, i: i32) {
    let Ok(i) = usize::try_from(i) else { return };
    let ok = with_state(|s| {
        let id = list(s, which).items.get(i).map(id_of)?;
        s.pending = Some(Pending::RemoveOne(which, id));
        Some(())
    })
    .flatten();
    if ok.is_some() {
        show_confirm(which, "提示", "要取消收藏吗?", "确定取消");
    }
}

fn ask_remove_selected(which: Which) {
    with_state(|s| s.pending = Some(Pending::RemoveSelected(which)));
    show_confirm(which, "提示", "确认删除所选收藏吗？", "确认");
}

fn ask_delete_folder() {
    with_state(|s| s.pending = Some(Pending::DeleteFolder));
    show_confirm(Which::Detail, "提示", "确定删除该收藏夹?", "确认");
}

pub fn confirm_cancel() {
    with_state(|s| s.pending = None);
    hide_confirm();
}

fn confirm_accept() {
    let pending = with_state(|s| s.pending.take()).flatten();
    hide_confirm();
    match pending {
        // 按 id 摘（确认框开着时列表可能已经变了）。
        Some(Pending::RemoveOne(which, id)) => {
            let item = with_state(|s| {
                list(s, which)
                    .items
                    .iter()
                    .find(|m| id_of(m) == id)
                    .cloned()
            })
            .flatten();
            if let Some(m) = item {
                unfav(which, vec![m], true);
            }
        }
        Some(Pending::RemoveSelected(which)) => {
            let items = with_state(|s| selected_items(s, which)).unwrap_or_default();
            unfav(which, items, false);
        }
        Some(Pending::DeleteFolder) => delete_folder(),
        None => {}
    }
}

// ------------------------------------------------------------------ 调试

/// 调试（`KK_NAV=…:fav-…`），`rest` 是去掉 `fav-` 之后的部分。
pub fn debug_run(app: &AppWindow, rest: &str) {
    let ui = app.global::<FavDetail>();
    if let Some(id) = rest.strip_prefix("detail=").and_then(|n| n.parse().ok()) {
        open(id);
    } else if let Some(n) = rest.strip_prefix("select=").and_then(|n| n.parse().ok()) {
        ui.invoke_long_pressed(n);
    } else if let Some(n) = rest.strip_prefix("order=").and_then(|n| n.parse().ok()) {
        ui.invoke_set_order(n);
    } else if let Some(v) = rest.strip_prefix("desc=") {
        ui.invoke_set_page_desc(v == "1");
    } else if let Some(n) = rest.strip_prefix("remove=").and_then(|n| n.parse().ok()) {
        ui.invoke_remove(n);
    } else if rest == "copy" {
        ui.invoke_copy_selected(true);
    } else if rest == "move" {
        ui.invoke_copy_selected(false);
    } else if rest == "delete" {
        ui.invoke_delete_folder();
    } else if let Some(k) = rest.strip_prefix("search=") {
        open_search_current();
        app.global::<FavSearch>().set_keyword(k.into());
        submit();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_hides_stats_for_ogv_and_shows_intro() {
        let m = FavMedia {
            kind: Some(24),
            title: Some("t".to_owned()),
            intro: Some("简介".to_owned()),
            play_count: Some(10),
            duration: Some(0),
            ogv_type_name: Some("番剧".to_owned()),
            ..Default::default()
        };
        let c = card_view(&m, false, 0, 0);
        assert_eq!(c.view.as_str(), "");
        assert_eq!(c.sub.as_str(), "简介");
        assert_eq!(c.duration.as_str(), "");
        assert_eq!(c.badge.as_str(), "番剧");
    }

    #[test]
    fn card_shows_stats_duration_and_audio_badge() {
        let m = FavMedia {
            kind: Some(12),
            upper_name: Some("up".to_owned()),
            play_count: Some(12_345),
            danmaku_count: Some(6),
            duration: Some(75),
            ..Default::default()
        };
        let c = card_view(&m, true, 0, 0);
        assert_eq!(c.up_name.as_str(), "up");
        assert_eq!(c.view.as_str(), display_format::count(12_345));
        assert_eq!(c.duration.as_str(), "01:15");
        assert_eq!(c.badge.as_str(), "音频");
        assert!(c.checked);
    }
}
