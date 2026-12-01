//! UP 主空间「投稿」标签：二级标签与视频 / 充电视频列表（#462，EPIC #352 模块 6）。
//!
//! 对应 Flutter `MemberContribute`（二级标签）与 `MemberVideo` /
//! `MemberVideoCtr`（列表）。规则都在 `bili_domain::space_rules`：二级标签要不要补
//! 「全部合集/列表」（`space_contribute_items`）、翻一页发哪些参数
//! （`space_archive_query`）、收到一页后的前翻 / 到底 / 条数
//! （`space_archive_outcome`）、「播放全部 / 继续播放」带什么（`space_play_all`）、
//! 卡片的进度与角标（`space_archive_progress` / `space_archive_badge`）。这里只管
//! 什么时候取、怎么摆。
//!
//! - **二级标签**：多于一项才画标签栏。本单实现「视频」（`video`）与「充电视频」
//!   （`charging_video`），其余（专栏、图文、音频、漫画、合集 / 系列）由 #463 / #464
//!   填，现在是占位。主页「查看更多」经 [`preselect`] 指定落到哪一项。
//! - **列表**：排序切换（视频：最新发布 / 最多播放；充电视频：默认 / 倒序）、到底
//!   加载；切到这个标签时才取。列表按（mid, 二级标签）缓存最近几份：从空间点进
//!   视频再返回，列表和位置都还在（基线 keep-alive）。
//! - **定位**：从视频页的 UP 主进来时带 `from_view_aid`（[`crate::nav::open_space_from`]）。
//!   那一条标题加粗、封面上写「上次观看」；右下角「定位至上次观看」：已加载就滚过去，
//!   否则以它为游标重取（带上它本身），之后可「加载上一页」。
//! - **播放全部 / 继续播放**：按 `space_play_all` 的参数交给 [`crate::play_all`]
//!   （`type = 1`，`biz_id` 是 UP 主 mid）。
//! - **点开一张**：普通视频进详情页；番剧 / 课堂还没迁移，先提示。长按存封面、
//!   右下角菜单没有做。
//!
//! 调试：`KK_NAV=…:space=<mid>,…:space-tab=n,…:space-video-sub=n|space-video-sort|
//! space-video-play|space-video-open=n|space-video-locate|space-video-prev|space-video-more`；
//! `space-from=<mid>-<aid>` 当作从视频页进来。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::space::{SpaceArchiveKind, SpaceArchiveOrder, SpaceArchiveSort};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::{display_format, image_url};
use bili_domain::space::{SpaceArchiveItem, SpaceArchivePage, SpaceEpisodicButton, SpaceTab2Item};
use bili_domain::space_rules::{
    self, SpaceArchiveDirection, SpaceArchiveOrderBy, SpaceArchiveQuery, SpaceArchiveTab,
};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::{Covers, Pixels};
use crate::retry::LoadError;
use crate::session::Session;
use crate::{AppWindow, FeedPhase, FooterPhase, SpaceVideo, SpaceVideoCard};

/// 缓存几份列表（同 [`crate::space`] 缓存的人数）。
const CACHE: usize = 8;

/// 这里实现的二级标签。
fn tab_of(param: &str) -> Option<SpaceArchiveTab> {
    match param {
        "video" => Some(SpaceArchiveTab::Video),
        "charging_video" => Some(SpaceArchiveTab::Charging),
        _ => None,
    }
}

fn api_kind(tab: SpaceArchiveTab) -> SpaceArchiveKind {
    match tab {
        SpaceArchiveTab::Video => SpaceArchiveKind::Video,
        SpaceArchiveTab::Charging => SpaceArchiveKind::Charging,
        SpaceArchiveTab::Season => SpaceArchiveKind::Season,
        SpaceArchiveTab::Series => SpaceArchiveKind::Series,
        SpaceArchiveTab::Bangumi => SpaceArchiveKind::Bangumi,
        SpaceArchiveTab::Comic => SpaceArchiveKind::Comic,
    }
}

/// 排序按钮的字（基线 `ArchiveOrderTypeApp` / `ArchiveSortTypeApp` 的 label）。
fn sort_text(
    tab: SpaceArchiveTab,
    order: SpaceArchiveOrderBy,
    sort: SpaceArchiveDirection,
) -> &'static str {
    if tab == SpaceArchiveTab::Video {
        match order {
            SpaceArchiveOrderBy::Pubdate => "最新发布",
            SpaceArchiveOrderBy::Click => "最多播放",
        }
    } else {
        match sort {
            SpaceArchiveDirection::Desc => "默认",
            SpaceArchiveDirection::Asc => "倒序",
        }
    }
}

/// 一份列表（某人的某个二级标签）。
#[derive(Debug, Clone)]
struct List {
    mid: i64,
    param: String,
    /// 二级标签的标题（播放全部的列表标题用）。
    title: Option<String>,
    tab: SpaceArchiveTab,
    items: Vec<SpaceArchiveItem>,
    order: SpaceArchiveOrderBy,
    sort: SpaceArchiveDirection,
    count: Option<i64>,
    next: Option<i64>,
    /// 已翻过的页数（基线 `page`，首屏为 0，每成功一次加一）。
    page: i64,
    end: bool,
    episodic: Option<SpaceEpisodicButton>,
    has_prev: Option<bool>,
    /// 定位模式（基线 `isLocating`）：以 `from_view_aid` 为游标取过、或滚到过它。
    locating: bool,
    /// 首屏游标（定位时是 `from_view_aid`）。
    cursor: Option<String>,
    phase: FeedPhase,
    error: String,
    footer: FooterPhase,
    footer_error: String,
    /// 在飞的请求：0 无、1 刷新 / 往后、2 往前。
    loading: u8,
    generation: u64,
    started: bool,
}

impl List {
    fn new(mid: i64, item: &SpaceTab2Item, tab: SpaceArchiveTab) -> Self {
        Self {
            mid,
            param: item.param.clone().unwrap_or_default(),
            title: item.title.clone(),
            tab,
            items: Vec::new(),
            order: SpaceArchiveOrderBy::Pubdate,
            sort: SpaceArchiveDirection::Desc,
            count: None,
            next: None,
            page: 0,
            end: false,
            episodic: None,
            has_prev: None,
            locating: false,
            cursor: None,
            phase: FeedPhase::Loading,
            error: String::new(),
            footer: FooterPhase::Idle,
            footer_error: String::new(),
            loading: 0,
            generation: 0,
            started: false,
        }
    }
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    /// 当前这个人。
    mid: i64,
    /// 昵称（播放全部的列表标题）。
    name: String,
    from_view_aid: Option<String>,
    subs: Vec<SpaceTab2Item>,
    sub: usize,
    /// 主页「查看更多」指定的二级标签，下次摆出来时用掉。
    preselect: Option<usize>,
    /// 投稿标签现在是不是摆着的那个。
    active: bool,
    lists: Vec<List>,
    cards: Rc<VecModel<SpaceVideoCard>>,
    /// 每发一次请求加一（跨列表唯一）。
    generation: u64,
    jump_token: i32,
}

thread_local! {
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

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let ui = app.global::<SpaceVideo>();
    let cards = Rc::new(VecModel::default());
    ui.set_items(ModelRc::from(cards.clone()));
    ui.on_select_sub(select_sub);
    ui.on_sort(sort);
    ui.on_play_all(play_all);
    ui.on_clicked(clicked);
    ui.on_load_more(|| load(Load::Next));
    ui.on_retry(retry);
    ui.on_locate(locate);
    ui.on_load_prev(|| load(Load::Previous));
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        mid: 0,
        name: String::new(),
        from_view_aid: None,
        subs: Vec::new(),
        sub: 0,
        preselect: None,
        active: false,
        lists: Vec::new(),
        cards,
        generation: 0,
        jump_token: 0,
    }));
}

/// 空间页摆出来时（[`crate::space`] 的 `publish` 与切标签）调：这个人的投稿
/// 二级标签、投稿标签是不是当前标签。
pub struct Shown<'a> {
    pub mid: i64,
    pub name: Option<&'a str>,
    pub from_view_aid: Option<&'a str>,
    /// `tab2` 里 `contribute` 那一项的 `items`；没有投稿标签时为空。
    pub items: &'a [SpaceTab2Item],
    pub has_season_or_series: bool,
    pub active: bool,
}

pub fn show(shown: &Shown<'_>) {
    let start = with_state(|s| {
        let subs =
            space_rules::space_contribute_items(shown.items.to_vec(), shown.has_season_or_series);
        if s.mid != shown.mid {
            s.sub = 0;
        }
        s.mid = shown.mid;
        s.name = shown.name.unwrap_or_default().to_owned();
        s.from_view_aid = shown
            .from_view_aid
            .filter(|a| !a.is_empty())
            .map(str::to_owned);
        s.subs = subs;
        if let Some(i) = s.preselect.take() {
            s.sub = i;
        }
        if s.sub >= s.subs.len() {
            s.sub = 0;
        }
        s.active = shown.active;
        publish(s);
        s.active && ensure_list(s)
    })
    .unwrap_or(false);
    if start {
        load(Load::Refresh);
    }
}

/// 主页「查看更多」指定投稿页落到第 `i` 个二级标签（基线 `contributeInitialIndex`）。
/// 随后 [`crate::space::select_tab`] 切到投稿标签时用掉。
pub fn preselect(i: usize) {
    with_state(|s| s.preselect = Some(i));
}

/// 当前二级标签对应的列表；没有就建一份。返回要不要开始取首屏。
fn ensure_list(s: &mut State) -> bool {
    let Some(item) = s.subs.get(s.sub).cloned() else {
        return false;
    };
    let Some(tab) = item.param.as_deref().and_then(tab_of) else {
        return false;
    };
    let param = item.param.clone().unwrap_or_default();
    let mid = s.mid;
    if let Some(i) = s
        .lists
        .iter()
        .position(|l| l.mid == mid && l.param == param)
    {
        // 挪到最后：最近用过的留得最久。
        let list = s.lists.remove(i);
        let start = !list.started;
        s.lists.push(list);
        return start;
    }
    s.lists.push(List::new(mid, &item, tab));
    if s.lists.len() > CACHE {
        s.lists.remove(0);
    }
    true
}

fn current(s: &mut State) -> Option<&mut List> {
    let param = s.subs.get(s.sub)?.param.clone()?;
    let mid = s.mid;
    s.lists
        .iter_mut()
        .find(|l| l.mid == mid && l.param == param)
}

fn current_ref(s: &State) -> Option<&List> {
    let param = s.subs.get(s.sub)?.param.as_deref()?;
    s.lists.iter().find(|l| l.mid == s.mid && l.param == param)
}

fn select_sub(i: i32) {
    let start = with_state(|s| {
        let i = usize::try_from(i).ok().filter(|i| *i < s.subs.len())?;
        s.sub = i;
        let start = ensure_list(s);
        publish(s);
        Some(start)
    })
    .flatten()
    .unwrap_or(false);
    if start {
        load(Load::Refresh);
    }
}

// ------------------------------------------------------------------ 取数

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Load {
    /// 首屏 / 刷新（清掉游标）。
    Refresh,
    /// 定位：以 `from_view_aid` 为游标重取首屏（带上它本身）。
    Locate,
    Next,
    Previous,
}

fn retry() {
    let fresh = with_state(|s| {
        let list = current(s)?;
        if list.items.is_empty() {
            Some(true)
        } else {
            list.footer = FooterPhase::Idle;
            Some(false)
        }
    })
    .flatten()
    .unwrap_or(true);
    if fresh {
        // 定位取失败时重试仍按定位取。
        let locating =
            with_state(|s| current_ref(s).is_some_and(|l| l.locating && l.cursor.is_some()))
                .unwrap_or(false);
        load(if locating {
            Load::Locate
        } else {
            Load::Refresh
        });
    } else {
        load(Load::Next);
    }
}

struct Job {
    mid: i64,
    tab: SpaceArchiveTab,
    query: SpaceArchiveQuery,
    next: Option<i64>,
    param: String,
    generation: u64,
    rt: Handle,
    session: Arc<Session>,
}

fn load(kind: Load) {
    let job = with_state(|s| {
        s.generation += 1;
        let generation = s.generation;
        let mid = s.mid;
        let from_view_aid = s.from_view_aid.clone();
        let list = current(s)?;
        match kind {
            Load::Refresh | Load::Locate => {
                list.page = 0;
                list.next = None;
                list.end = false;
                list.footer = FooterPhase::Idle;
                list.locating = kind == Load::Locate;
                list.cursor = if kind == Load::Locate {
                    from_view_aid
                } else {
                    None
                };
                if list.items.is_empty() || kind == Load::Locate {
                    list.items.clear();
                    list.phase = FeedPhase::Loading;
                }
            }
            Load::Next => {
                if list.loading != 0
                    || list.end
                    || list.phase != FeedPhase::Ready
                    || list.footer != FooterPhase::Idle
                    || list.items.is_empty()
                {
                    return None;
                }
                list.footer = FooterPhase::Loading;
            }
            Load::Previous => {
                if list.loading != 0 || list.has_prev != Some(true) || !list.locating {
                    return None;
                }
            }
        }
        list.started = true;
        list.generation = generation;
        list.loading = if kind == Load::Previous { 2 } else { 1 };
        let first_page = matches!(kind, Load::Refresh | Load::Locate);
        let first_aid = list.items.first().and_then(|i| i.param.clone());
        let last_aid = if first_page {
            list.cursor.clone()
        } else {
            list.items.last().and_then(|i| i.param.clone())
        };
        let query = space_rules::space_archive_query(
            list.tab,
            kind == Load::Previous,
            list.locating,
            list.page,
            first_aid.as_deref(),
            last_aid.as_deref(),
            list.order,
            list.sort,
        );
        let job = Job {
            mid,
            tab: list.tab,
            query,
            next: list.next,
            param: list.param.clone(),
            generation,
            rt: s.rt.clone(),
            session: s.session.clone(),
        };
        publish(s);
        Some(job)
    })
    .flatten();
    let Some(job) = job else {
        return;
    };
    let Job {
        mid,
        tab,
        query,
        next,
        param,
        generation,
        rt,
        session,
    } = job;
    rt.spawn(async move {
        let sess = &session;
        let q = &query;
        let result = crate::retry::auto_retry(
            "投稿列表",
            kind != Load::Next && kind != Load::Previous,
            // 基线投稿页空首屏不重试（`customHandleResponse` 恒为真），只重试失败。
            |_: &SpaceArchivePage| false,
            || async move { fetch(sess, tab, mid, q, next).await },
        )
        .await;
        let _ =
            slint::invoke_from_event_loop(move || loaded(mid, &param, generation, kind, result));
    });
}

/// 取一页（基线 `RustSpace.spaceArchive`）：挂在 app 域上、APP 签名，不带 Web
/// cookie，凭主账号的 `access_key` 认人。
async fn fetch(
    session: &Session,
    tab: SpaceArchiveTab,
    mid: i64,
    q: &SpaceArchiveQuery,
    next: Option<i64>,
) -> Result<SpaceArchivePage, LoadError> {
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
    let order = q.order.map(|o| match o {
        SpaceArchiveOrderBy::Pubdate => SpaceArchiveOrder::Pubdate,
        SpaceArchiveOrderBy::Click => SpaceArchiveOrder::Click,
    });
    let sort = q.sort.map(|d| match d {
        SpaceArchiveDirection::Desc => SpaceArchiveSort::Desc,
        SpaceArchiveDirection::Asc => SpaceArchiveSort::Asc,
    });
    Ok(bili_api::space::fetch_space_archive(
        &transport,
        &ctx,
        api_kind(tab),
        Some(mid),
        q.aid.as_deref(),
        order,
        sort,
        q.page,
        next,
        None,
        None,
        Some(q.include_cursor),
        access_key.as_deref(),
        bili_api::defaults::APP_KEY,
        bili_api::defaults::APP_SEC,
        chrono::Utc::now().timestamp(),
    )
    .await?)
}

fn loaded(
    mid: i64,
    param: &str,
    generation: u64,
    kind: Load,
    result: Result<SpaceArchivePage, LoadError>,
) {
    with_state(|s| {
        let Some(list) = s
            .lists
            .iter_mut()
            .find(|l| l.mid == mid && l.param == param)
        else {
            return;
        };
        if list.generation != generation {
            return;
        }
        list.loading = 0;
        let mut jump = None;
        match result {
            Ok(p) => {
                let outcome = space_rules::space_archive_outcome(
                    list.tab,
                    list.page == 0,
                    kind == Load::Previous,
                    p.has_next,
                    p.has_prev,
                    p.next,
                    i64::try_from(p.items.len()).unwrap_or(0),
                    p.count,
                );
                if let Some(has_prev) = outcome.has_prev {
                    list.has_prev = Some(has_prev);
                }
                if outcome.reached_end {
                    list.end = true;
                }
                list.count = outcome.count;
                list.episodic = p.episodic_button;
                list.next = p.next;
                let added = p.items.len();
                match kind {
                    Load::Refresh | Load::Locate => {
                        list.items = p.items;
                        // 定位取回来：滚到列表开头（那一条就在开头）。
                        if kind == Load::Locate {
                            jump = Some(-1);
                        }
                    }
                    Load::Next => list.items.extend(p.items),
                    Load::Previous => {
                        list.items.splice(0..0, p.items);
                        // 保持原来看着的那张不动（基线 `_loadPrevAndKeepPos`）。
                        if added > 0 {
                            jump = Some(i32::try_from(added).unwrap_or(0));
                        }
                    }
                }
                list.page += 1;
                list.phase = FeedPhase::Ready;
                list.error.clear();
                list.footer = if list.end && !list.items.is_empty() {
                    FooterPhase::End
                } else {
                    FooterPhase::Idle
                };
            }
            Err(e) => match kind {
                Load::Refresh | Load::Locate => {
                    if list.items.is_empty() {
                        list.phase = FeedPhase::Error;
                        list.error = e.message;
                    }
                }
                Load::Next => {
                    list.footer = FooterPhase::Error;
                    list.footer_error = e.message;
                }
                Load::Previous => {
                    eprintln!("[space-video] 加载上一页失败：{}", e.message);
                }
            },
        }
        let shown = s.mid == mid && current_ref(s).is_some_and(|l| l.param == param);
        if shown {
            publish(s);
            if let Some(i) = jump {
                jump_to(s, i);
            }
        }
    });
}

// ------------------------------------------------------------------ 摆放

fn publish(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<SpaceVideo>();
    let titles: Vec<SharedString> = s
        .subs
        .iter()
        .map(|t| t.title.clone().unwrap_or_default().into())
        .collect();
    ui.set_subs(ModelRc::new(VecModel::from(titles)));
    ui.set_sub(i32::try_from(s.sub).unwrap_or(0));
    let list = current_ref(s);
    ui.set_supported(list.is_some());
    let Some(list) = list else {
        s.cards.set_vec(Vec::new());
        ui.set_locate_shown(false);
        ui.set_prev_shown(false);
        return;
    };
    ui.set_phase(list.phase);
    ui.set_error(list.error.as_str().into());
    ui.set_footer(list.footer);
    ui.set_footer_error(list.footer_error.as_str().into());
    ui.set_count_text(
        list.count
            .map(|c| format!("共{c}视频"))
            .unwrap_or_default()
            .into(),
    );
    ui.set_play_text(
        list.episodic
            .as_ref()
            .filter(|b| b.uri.as_ref().is_some_and(|u| !u.is_empty()))
            .map(|b| b.text.clone().unwrap_or_else(|| "播放全部".to_owned()))
            .unwrap_or_default()
            .into(),
    );
    ui.set_sort_text(sort_text(list.tab, list.order, list.sort).into());
    let video = list.tab == SpaceArchiveTab::Video;
    ui.set_locate_shown(
        s.active
            && video
            && s.from_view_aid.is_some()
            && !list.locating
            && list.phase == FeedPhase::Ready,
    );
    ui.set_prev_shown(list.locating && list.has_prev == Some(true));
    ui.set_prev_loading(list.loading == 2);

    let (now, offset) = clock();
    let from = s.from_view_aid.as_deref().filter(|_| video);
    let cards: Vec<SpaceVideoCard> = list
        .items
        .iter()
        .map(|i| card(i, from, now, offset))
        .collect();
    // 同一列表只是往后接时不整表替换，免得已贴上的封面闪一下。
    let old = s.cards.row_count();
    let same_prefix = old <= cards.len()
        && (0..old).all(|r| {
            s.cards
                .row_data(r)
                .is_some_and(|c| c.cover_url == cards[r].cover_url && c.title == cards[r].title)
        });
    if same_prefix && old > 0 {
        for (r, c) in cards.into_iter().enumerate() {
            if r < old {
                if let Some(mut cur) = s.cards.row_data(r)
                    && cur.current != c.current
                {
                    cur.current = c.current;
                    s.cards.set_row_data(r, cur);
                }
            } else {
                s.cards.push(c);
            }
        }
        load_covers(s, old);
    } else {
        s.cards.set_vec(cards);
        load_covers(s, 0);
    }
}

fn jump_to(s: &mut State, index: i32) {
    s.jump_token = s.jump_token.wrapping_add(1);
    if let Some(app) = s.window.upgrade() {
        let ui = app.global::<SpaceVideo>();
        ui.set_jump_index(index);
        ui.set_jump_token(s.jump_token);
    }
}

fn clock() -> (i64, i64) {
    let now = chrono::Local::now();
    (now.timestamp(), i64::from(now.offset().local_minus_utc()))
}

/// 一张卡（基线 `VideoCardHMemberVideo`）。
fn card(
    i: &SpaceArchiveItem,
    from_view_aid: Option<&str>,
    now: i64,
    offset: i64,
) -> SpaceVideoCard {
    let count = |n: Option<i64>| n.map(display_format::count).unwrap_or_default();
    let progress = space_rules::space_archive_progress(i);
    let duration = match progress {
        Some(p) if p.finished => "已看完".to_owned(),
        Some(p) => format!(
            "{}/{}",
            display_format::duration(p.progress),
            display_format::duration(p.duration)
        ),
        None if i.duration > 0 => display_format::duration(i.duration),
        None => String::new(),
    };
    let badge = space_rules::space_archive_badge(i);
    #[allow(clippy::cast_precision_loss)] // 秒数远小于 2^24
    let ratio = progress.map_or(0.0, |p| p.progress as f32 / p.duration as f32);
    SpaceVideoCard {
        title: i.title.clone().unwrap_or_default().into(),
        view: count(i.play).into(),
        danmaku: count(i.danmaku).into(),
        duration: duration.into(),
        badge_error: badge.as_ref().is_some_and(|b| b.charging),
        badge: badge.map(|b| b.text).unwrap_or_default().into(),
        show_bar: progress.is_some(),
        ratio,
        current: from_view_aid.is_some_and(|a| i.param.as_deref() == Some(a)),
        date: match i.season_mtime {
            Some(t) => display_format::relative_date(t, now, offset),
            None => i.publish_time_text.clone().unwrap_or_default(),
        }
        .into(),
        cover: Image::default(),
        cover_url: i
            .cover
            .as_deref()
            .filter(|u| !u.is_empty())
            .map(|u| image_url::thumbnail(u, image_url::DEFAULT_QUALITY))
            .unwrap_or_default()
            .into(),
    }
}

fn load_covers(s: &State, from: usize) {
    for row in from..s.cards.row_count() {
        let Some(url) = s
            .cards
            .row_data(row)
            .map(|c| c.cover_url.to_string())
            .filter(|u| !u.is_empty())
        else {
            continue;
        };
        if let Some(px) = s.covers.cached(&url) {
            put(s, row, &url, px);
            continue;
        }
        let covers = s.covers.clone();
        s.rt.spawn(async move {
            if let Some(px) = covers.load(&url).await {
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| put(s, row, &url, px));
                });
            }
        });
    }
}

/// 贴图：按地址认领（列表换了、行挪了都不会贴错）。
fn put(s: &State, row: usize, url: &str, px: Pixels) {
    if let Some(mut card) = s.cards.row_data(row)
        && card.cover_url.as_str() == url
    {
        card.cover = Image::from_rgba8(px);
        s.cards.set_row_data(row, card);
    }
}

// ------------------------------------------------------------------ 点击

/// 切排序（基线 `queryBySort`）：视频换「最新发布 / 最多播放」并退出定位，其余换
/// 正 / 倒序；从头重取。
fn sort() {
    let ok = with_state(|s| {
        let list = current(s)?;
        if list.loading != 0 {
            return None;
        }
        if list.tab == SpaceArchiveTab::Video {
            list.order = match list.order {
                SpaceArchiveOrderBy::Pubdate => SpaceArchiveOrderBy::Click,
                SpaceArchiveOrderBy::Click => SpaceArchiveOrderBy::Pubdate,
            };
        } else {
            list.sort = match list.sort {
                SpaceArchiveDirection::Desc => SpaceArchiveDirection::Asc,
                SpaceArchiveDirection::Asc => SpaceArchiveDirection::Desc,
            };
        }
        // 基线 `onReload`：整页回到加载中。
        list.items.clear();
        list.has_prev = None;
        Some(())
    })
    .flatten();
    if ok.is_some() {
        load(Load::Refresh);
    }
}

/// 「定位至上次观看」：已加载就滚过去，否则以它为游标重取。
fn locate() {
    let found = with_state(|s| {
        let aid = s.from_view_aid.clone()?;
        let list = current(s)?;
        if list.loading != 0 {
            return None;
        }
        let i = list
            .items
            .iter()
            .position(|i| i.param.as_deref() == Some(aid.as_str()));
        if let Some(i) = i {
            list.locating = true;
            publish(s);
            jump_to(s, i32::try_from(i).unwrap_or(0));
        }
        Some(i.is_some())
    })
    .flatten();
    if found == Some(false) {
        load(Load::Locate);
    }
}

/// 「播放全部 / 继续播放」（基线 `toViewPlayAll`）。
fn play_all() {
    let job = with_state(|s| {
        let name = s.name.clone();
        let mid = s.mid;
        let list = current_ref(s)?;
        let button = list.episodic.as_ref()?;
        let with_cid: Vec<bool> = list.items.iter().map(|i| i.cid.is_some()).collect();
        let plan = space_rules::space_play_all(
            list.tab,
            button.text.as_deref(),
            button.uri.as_deref(),
            mid,
            None,
            None,
            list.order,
            list.sort,
            list.count,
            &with_cid,
        )?;
        let title = format!(
            "{name}: {}",
            list.title
                .clone()
                .or_else(|| button.text.clone())
                .unwrap_or_else(|| "播放全部".to_owned())
        );
        let (bvid, continue_from) = if plan.is_continue {
            let oid = plan.oid?;
            (bili_protocol::bvid::av_to_bv(oid)?, Some(oid))
        } else {
            let item = list.items.get(usize::try_from(plan.index?).ok()?)?;
            (item.bvid.clone()?, None)
        };
        Some((
            crate::play_all::Source {
                title,
                media_type: plan
                    .media_type
                    .unwrap_or(bili_domain::play_queue::media_type::ARCHIVE),
                biz_id: plan.media_id,
                desc: plan.desc,
                count: plan.count,
                continue_from,
                sort_field: plan
                    .sort_field
                    .unwrap_or(bili_domain::play_queue::MEDIA_LIST_SORT_FIELD),
            },
            bvid,
        ))
    })
    .flatten();
    if let Some((source, bvid)) = job {
        crate::play_all::start(source, &bvid);
    }
}

/// 点开第 `i` 张（基线 `VideoCardHMemberVideo._open`）：番剧 / 课堂按 `uri` 进
/// 番剧页（还没迁移），其余要有 BV 号与 cid 才进详情页。
fn clicked(i: i32) {
    let Some(item) = with_state(|s| {
        let list = current_ref(s)?;
        list.items.get(usize::try_from(i).ok()?).cloned()
    })
    .flatten() else {
        return;
    };
    let pgc = item.is_pgc == Some(true) || item.is_pugv == Some(true);
    if pgc && item.uri.as_ref().is_some_and(|u| !u.is_empty()) {
        toast("「番剧播放」还没迁移到这个版本");
        return;
    }
    if let (Some(bvid), Some(_)) = (item.bvid.as_deref(), item.cid) {
        crate::nav::open_video(bvid);
    }
}

// ------------------------------------------------------------------ 调试

/// `KK_NAV` 的 `space-video…`（`rest` 是去掉 `space-video` 之后的部分）。
pub fn debug_run(rest: &str) -> bool {
    if let Some(n) = rest.strip_prefix("-sub=").and_then(|n| n.parse().ok()) {
        select_sub(n);
    } else if let Some(n) = rest.strip_prefix("-open=").and_then(|n| n.parse().ok()) {
        clicked(n);
    } else {
        match rest {
            "-sort" => sort(),
            "-play" => play_all(),
            "-locate" => locate(),
            "-prev" => load(Load::Previous),
            "-more" => load(Load::Next),
            _ => return false,
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use bili_domain::space::SpaceArchiveHistory;

    #[test]
    fn sort_labels_follow_the_baseline() {
        let v = SpaceArchiveTab::Video;
        let c = SpaceArchiveTab::Charging;
        assert_eq!(
            sort_text(v, SpaceArchiveOrderBy::Pubdate, SpaceArchiveDirection::Asc),
            "最新发布"
        );
        assert_eq!(
            sort_text(v, SpaceArchiveOrderBy::Click, SpaceArchiveDirection::Desc),
            "最多播放"
        );
        assert_eq!(
            sort_text(c, SpaceArchiveOrderBy::Click, SpaceArchiveDirection::Desc),
            "默认"
        );
        assert_eq!(
            sort_text(c, SpaceArchiveOrderBy::Pubdate, SpaceArchiveDirection::Asc),
            "倒序"
        );
    }

    #[test]
    fn only_video_and_charging_are_lists_here() {
        assert_eq!(tab_of("video"), Some(SpaceArchiveTab::Video));
        assert_eq!(tab_of("charging_video"), Some(SpaceArchiveTab::Charging));
        assert_eq!(tab_of("opus"), None);
        assert_eq!(tab_of("season_video"), None);
    }

    #[test]
    fn card_shows_progress_badge_and_current() {
        let item = SpaceArchiveItem {
            title: Some("t".to_owned()),
            param: Some("123".to_owned()),
            duration: 120,
            badges: vec!["充电专属".to_owned()],
            history: Some(SpaceArchiveHistory {
                progress: Some(30),
                duration: Some(60),
            }),
            publish_time_text: Some("3天前".to_owned()),
            ..SpaceArchiveItem::default()
        };
        let c = card(&item, Some("123"), 0, 0);
        assert_eq!(c.duration.as_str(), "00:30/01:00");
        assert!(c.show_bar);
        assert!((c.ratio - 0.5).abs() < f32::EPSILON);
        assert_eq!(c.badge.as_str(), "充电专属");
        assert!(c.badge_error);
        assert!(c.current);
        assert_eq!(c.date.as_str(), "3天前");

        let plain = SpaceArchiveItem {
            duration: -1,
            ..SpaceArchiveItem::default()
        };
        let c = card(&plain, Some("123"), 0, 0);
        assert_eq!(c.duration.as_str(), "");
        assert!(!c.show_bar && !c.current);
    }
}
