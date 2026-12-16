//! 播放全部（#433）：从稍后再看 / 收藏夹 / UP 主空间投稿（#462）按列表连播。
//!
//! 基线：列表页的「播放全部」按钮或点开一条（`enablePlayAll` 默认开）
//! 时，视频页带上列表来源（`sourceType`），视频页取播放列表
//! （`/x/v2/medialist/resource/list`）、在选集面板里摆出来，可正序 / 倒序，按
//! 「播放顺序」设置决定播完是否接着播下一条。
//!
//! 规则都在 Rust：翻页游标、从哪条起、是否取满在
//! `bili_domain::play_queue::media_list_page`；下一集是谁（分 P → 播放列表 →
//! 合集）在 `play_queue::next_episode`。这里只有宿主的活：何时发请求、怎么摆、
//! 播完时按判定换集。
//!
//! 列表跟着「这一串详情页」走：从列表页开播时设好来源；在详情页里原地换集
//! （`nav::replace_video`）或点相关推荐都不清；从别的页面再打开视频（`nav`
//! 里判断）时清掉。当前这条不在列表里（点了相关推荐）就不显示这一排，返回到
//! 列表里的那条时又显示出来——对应基线每个视频页各自带着自己的来源。
//!
//! 播完怎么办（基线 `PlayRepeat`，默认「播完暂停」）存在本地 `play_repeat`
//! （下标同基线）。基线在播放器菜单里改，Slint 播放器还没有那个菜单，先放在
//! 这一排的标题栏里。
//!
//! 调试：`KK_NAV=…:play-all=later|fav`（从头播，fav 是当前收藏夹详情）、`play-all-more`、
//! `play-all-reverse`、`play-all-repeat`、`play-all-end`（当作播完一次）。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::history::MediaListParams;
use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::display_format;
use bili_domain::error::DomainError;
use bili_domain::play_preview::{self, AfterEnd};
use bili_domain::play_queue::{self, MediaListAnchor, MediaListLoad, PlayRepeat};
use bili_domain::player::EndOutcome;
use bili_domain::user::{MediaList, MediaListItem};
use slint::{ComponentHandle, Weak};
use tokio::runtime::Handle;

use crate::session::{Session, api};
use crate::slots::SlotList;
use crate::store::Store;
use crate::{AppWindow, PlayAll, PlayAllRow};

/// 「播放顺序」的设置项（值是基线 `PlayRepeat` 的下标）。
const REPEAT_KEY: &str = bili_domain::settings::keys::PLAY_REPEAT;

/// 「播放顺序」各档的文案（文案留在宿主，顺序同 `PlayRepeat::ALL`；设置页
/// 「播放器设置」的弹出选择也用它）。
pub const REPEAT_LABELS: [&str; 5] = ["播完暂停", "顺序播放", "单个循环", "列表循环", "自动连播"];

fn repeat_text(r: PlayRepeat) -> &'static str {
    usize::try_from(r.index())
        .ok()
        .and_then(|i| REPEAT_LABELS.get(i))
        .copied()
        .unwrap_or_default()
}

/// 列表来源（基线 `extraArguments` 里那几项）。
#[derive(Debug, Clone)]
pub struct Source {
    /// 标题（「稍后再看」/ 收藏夹名）。
    pub title: String,
    /// 接口的 `type`（`play_queue::media_type`）。
    pub media_type: i64,
    /// 稍后再看是自己的 mid，收藏夹是收藏夹 id。
    pub biz_id: i64,
    /// 列表取倒序（基线 `extraArguments.desc`；稍后再看标签页跟「最早添加」开关，
    /// 搜索页与收藏夹内搜索各自写死，见 `later.rs` / `fav_detail.rs`）。
    pub desc: bool,
    /// 服务端总数。
    pub count: Option<i64>,
    /// 「继续播放」：从点的那一条（aid）起。按「播放全部」按钮进来时为 `None`。
    pub continue_from: Option<i64>,
    /// 基线路由的 `sortField`：有值才上报播放位置；请求列表时缺省为 1。
    pub sort_field: Option<i64>,
    /// 收藏夹来源是否属于当前用户；稍后再看不依赖此值。
    pub is_owner: bool,
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    store: Rc<Store>,
    source: Option<Source>,
    items: Vec<MediaListItem>,
    /// 横排的数据与槽位（#938，只摆可见区附近那几张）。
    rows: Rc<SlotList<PlayAllRow>>,
    loading: bool,
    /// 换来源 / 倒序时加一，丢掉在飞的旧结果。
    generation: u64,
    /// 往前已经翻到头（往前翻回来空页）。
    head_reached: bool,
    repeat: PlayRepeat,
    scroll_token: i32,
    pending_remove: Option<MediaListAnchor>,
    removing: bool,
    current_bvid: String,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, session: Arc<Session>, store: Rc<Store>) {
    let ui = app.global::<PlayAll>();
    let weak = app.as_weak();
    // 每张一样宽，宽度（卡宽 + 间距）由界面报来，这里只是初值；预留左右各两张上下。
    let rows = Rc::new(SlotList::new(
        virtual_list::Config {
            sizing: virtual_list::Sizing::Fixed(176.),
            lanes: 1,
            spacing: 0.,
            cross_spacing: 0.,
            overscan: 360.,
        },
        1,
        |_: &PlayAllRow| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<PlayAll>().set_extent(extent);
            }
        },
    ));
    ui.set_rows(rows.source());
    ui.set_slots(rows.rows(0));
    ui.set_spots(rows.spots(0));
    // 不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    let list = rows.clone();
    ui.on_arrange(move |view, fresh| list.arrange(&view, fresh));
    ui.on_pick(pick);
    ui.on_remove(ask_remove);
    ui.on_confirm_accept(confirm_accept);
    ui.on_confirm_cancel(confirm_cancel);
    ui.on_more(|| load(MediaListLoad::Next));
    ui.on_previous(|| load(MediaListLoad::Previous));
    ui.on_reverse(reverse);
    ui.on_cycle_repeat(cycle_repeat);
    let repeat = store.settings().play_repeat();
    ui.set_repeat_text(repeat_text(repeat).into());
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        session,
        store,
        source: None,
        items: Vec::new(),
        rows,
        loading: false,
        generation: 0,
        head_reached: false,
        repeat,
        scroll_token: 0,
        pending_remove: None,
        removing: false,
        current_bvid: String::new(),
    }));
}

/// 从列表页开播：先打开 `bvid` 的详情页，再挂上列表来源、取第一页。
pub fn start(source: Source, bvid: &str) {
    eprintln!(
        "[play-all] {} type={} biz_id={} desc={} 从 {:?} 起",
        source.title, source.media_type, source.biz_id, source.desc, source.continue_from
    );
    // `open_video` 从列表页打开时会清掉旧来源，所以先开页面再挂来源。
    crate::nav::open_video(bvid);
    with_state(|s| {
        s.generation += 1;
        s.source = Some(source);
        s.pending_remove = None;
        s.removing = false;
        s.current_bvid = bvid.to_owned();
        s.items.clear();
        s.rows.set_vec(Vec::new());
        s.loading = false;
        s.head_reached = false;
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<PlayAll>();
            let src = s.source.as_ref();
            ui.set_title(src.map(|x| x.title.clone()).unwrap_or_default().into());
            ui.set_count_text(
                src.and_then(|x| x.count)
                    .map(|c| format!("（{c}）"))
                    .unwrap_or_default()
                    .into(),
            );
            ui.set_desc(src.is_some_and(|x| x.desc));
        }
    });
    load(MediaListLoad::Next);
}

/// 正在「播放全部」时的 `(列表 type, 列表 id)`（视频页「听音频」按它列出，
/// #654）。
pub fn media_list() -> Option<(i64, i64)> {
    with_state(|s| s.source.as_ref().map(|x| (x.media_type, x.biz_id))).flatten()
}

/// 不再是播放全部（从别的页面打开了视频）。
pub fn clear() {
    with_state(|s| {
        if s.source.take().is_none() {
            return;
        }
        s.generation += 1;
        s.items.clear();
        s.rows.set_vec(Vec::new());
        s.loading = false;
        s.pending_remove = None;
        s.removing = false;
        publish(s);
    });
}

/// 详情页换了一条：标出当前项、决定显不显示这一排。
pub fn sync(bvid: &str) {
    with_state(|s| {
        let changed = s.current_bvid != bvid;
        s.current_bvid = bvid.to_owned();
        if changed {
            report_history(s, bvid);
        }
        s.scroll_token = s.scroll_token.wrapping_add(1);
        publish_for(s, bvid);
    });
}

fn current_index(s: &State, bvid: &str) -> Option<usize> {
    s.items.iter().position(|i| i.bvid.as_deref() == Some(bvid))
}

fn publish(s: &State) {
    let bvid = crate::detail::current_bvid();
    publish_for(s, &bvid);
}

fn publish_for(s: &State, bvid: &str) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<PlayAll>();
    let current = current_index(s, bvid);
    ui.set_shown(s.source.is_some() && current.is_some());
    ui.set_current(current.and_then(|i| i32::try_from(i).ok()).unwrap_or(-1));
    ui.set_loading(s.loading || s.removing);
    ui.set_can_remove(can_remove(s) && !s.loading && !s.removing);
    ui.set_confirm_shown(s.pending_remove.is_some());
    ui.set_count_text(
        s.source
            .as_ref()
            .and_then(|src| src.count)
            .map(|n| format!("（{n}）"))
            .unwrap_or_default()
            .into(),
    );
    let page = |load| s.source.as_ref().and_then(|src| page_params(s, src, load));
    ui.set_can_more(page(MediaListLoad::Next).is_some() && !s.items.is_empty());
    ui.set_can_previous(
        !s.head_reached
            && s.source.as_ref().is_some_and(|x| x.continue_from.is_some())
            && !s.items.is_empty(),
    );
    ui.set_scroll_token(s.scroll_token);
    crate::episodes::schedule();
}

fn anchor(i: &MediaListItem) -> MediaListAnchor {
    MediaListAnchor {
        aid: i.aid,
        kind: i.kind,
    }
}

fn page_params(s: &State, src: &Source, load: MediaListLoad) -> Option<MediaListParams> {
    let page = play_queue::media_list_page(
        load,
        s.items.len(),
        s.items.first().map(anchor),
        s.items.last().map(anchor),
        src.count,
        src.continue_from,
    )?;
    Some(MediaListParams {
        kind: src.media_type,
        biz_id: src.biz_id,
        oid: page.oid,
        otype: page.otype,
        page_size: play_queue::MEDIA_LIST_PAGE_SIZE,
        direction: page.direction,
        desc: src.desc,
        sort_field: src.sort_field.unwrap_or(play_queue::MEDIA_LIST_SORT_FIELD),
        with_current: page.with_current,
    })
}

fn row(i: &MediaListItem) -> PlayAllRow {
    let up = i.upper_name.clone().unwrap_or_default();
    let duration = i
        .duration
        .filter(|d| *d > 0)
        .map(display_format::duration)
        .unwrap_or_default();
    let sub = match (up.is_empty(), duration.is_empty()) {
        (false, false) => format!("{up} · {duration}"),
        (false, true) => up,
        _ => duration,
    };
    PlayAllRow {
        title: i.title.clone().unwrap_or_default().into(),
        sub: sub.into(),
        bvid: i.bvid.clone().unwrap_or_default().into(),
    }
}

fn load(load: MediaListLoad) {
    let job = with_state(|s| {
        let src = s.source.as_ref()?;
        if s.removing || (s.loading && load != MediaListLoad::Reverse) {
            return None;
        }
        let params = page_params(s, src, load)?;
        if load == MediaListLoad::Reverse {
            s.generation += 1;
        }
        s.loading = true;
        publish(s);
        Some((params, s.generation, s.rt.clone(), s.session.clone()))
    })
    .flatten();
    let Some((params, generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let anon = session.get().await;
        let ctx = session.context(&anon, api::MEDIA_LIST);
        let result = bili_api::history::fetch_media_list(&transport, &ctx, &params).await;
        if let Err(e) = &result {
            crate::login::note_error_code(e.code());
        }
        let _ = slint::invoke_from_event_loop(move || loaded(load, generation, result));
    });
}

fn loaded(load: MediaListLoad, generation: u64, result: Result<MediaList, DomainError>) {
    // 倒序重取回来后要开播的那一条（基线：换成新列表里第一条有 cid 的）。
    let replay = with_state(|s| {
        if generation != s.generation {
            return None;
        }
        s.loading = false;
        let mut replay = None;
        match result {
            Ok(list) => {
                let items = list.list;
                match load {
                    MediaListLoad::Reverse => {
                        if !items.is_empty() {
                            replay = items
                                .iter()
                                .find(|i| i.first_page_cid.is_some())
                                .and_then(|i| i.bvid.clone());
                            s.items = items;
                        }
                    }
                    MediaListLoad::Previous => {
                        if items.is_empty() {
                            s.head_reached = true;
                        }
                        s.items.splice(0..0, items);
                    }
                    MediaListLoad::Next => s.items.extend(items),
                }
                s.rows.set_vec(s.items.iter().map(row).collect::<Vec<_>>());
                s.scroll_token = s.scroll_token.wrapping_add(1);
            }
            Err(e) => {
                eprintln!("[play-all] 取播放列表失败：{e}");
                if let Some(app) = s.window.upgrade() {
                    crate::toast::show(&app, e.detail(), false);
                }
            }
        }
        publish(s);
        replay
    })
    .flatten();
    if let Some(bvid) = replay {
        crate::nav::replace_video(&bvid);
    }
}

/// 点了列表里的一条：原地换过去（基线 `onChangeEpisode`）。
pub fn pick(i: i32) {
    let bvid = with_state(|s| {
        let item = usize::try_from(i).ok().and_then(|i| s.items.get(i))?;
        item.bvid.clone().filter(|b| !b.is_empty())
    })
    .flatten();
    if let Some(bvid) = bvid
        && bvid != crate::detail::current_bvid()
    {
        crate::nav::replace_video(&bvid);
    }
}

fn can_remove(s: &State) -> bool {
    s.source.as_ref().is_some_and(|src| {
        play_queue::can_remove_media_list_item(src.media_type, src.is_owner, s.items.len())
    })
}

fn ask_remove(index: i32) {
    with_state(|s| {
        if !can_remove(s) || s.loading || s.removing {
            return;
        }
        s.pending_remove = usize::try_from(index)
            .ok()
            .and_then(|i| s.items.get(i))
            .filter(|i| i.aid.is_some())
            .map(anchor);
        publish(s);
    });
}

pub fn confirm_open() -> bool {
    with_state(|s| s.pending_remove.is_some()).unwrap_or(false)
}

pub fn confirm_cancel() {
    with_state(|s| {
        s.pending_remove = None;
        publish(s);
    });
}

fn confirm_accept() {
    let job = with_state(|s| {
        let item = s.pending_remove.take()?;
        publish(s);
        if !can_remove(s) || s.loading || s.removing {
            return None;
        }
        let src = s.source.as_ref()?;
        // 确认期间列表可能翻页或倒序，始终按 aid/type 找，不能沿用行下标。
        s.items.iter().find(|i| anchor(i) == item)?;
        let aid = item.aid?;
        let (path, request) = if src.media_type == play_queue::media_type::WATCH_LATER {
            (
                api::TO_VIEW_DEL,
                bili_api::history::to_view_del_request(&aid.to_string()),
            )
        } else {
            (
                api::FAV_VIDEO,
                bili_api::fav::fav_video_request(
                    &format!("{aid}:{}", item.kind?),
                    "",
                    &src.biz_id.to_string(),
                ),
            )
        };
        s.removing = true;
        publish(s);
        Some((
            s.rt.clone(),
            s.session.clone(),
            s.generation,
            item,
            path,
            request,
        ))
    })
    .flatten();
    let Some((rt, session, generation, item, path, request)) = job else {
        return;
    };
    rt.spawn(async move {
        let result = match session
            .account_for(path)
            .as_ref()
            .and_then(bili_api::account_request::web_context)
        {
            Some(ctx) => {
                let transport = ReqwestTransport::new(TransportConfig::default());
                bili_api::video_write::send_write(&transport, &ctx, &request).await
            }
            None => Err(DomainError::new(
                bili_domain::error::ErrorKind::Auth,
                "请先登录",
            )),
        };
        let _ = slint::invoke_from_event_loop(move || removed(generation, item, result));
    });
}

fn removed(generation: u64, item: MediaListAnchor, result: Result<(), DomainError>) {
    with_state(|s| {
        if generation != s.generation {
            return;
        }
        s.removing = false;
        match result {
            Ok(()) => {
                s.items.retain(|i| anchor(i) != item);
                if let Some(src) = s.source.as_mut() {
                    src.count = src.count.map(|n| n.saturating_sub(1).max(0));
                    if src.media_type == play_queue::media_type::FAV
                        && let Some(app) = s.window.upgrade()
                    {
                        crate::toast::show(&app, "取消收藏", false);
                    }
                }
                s.rows.set_vec(s.items.iter().map(row).collect::<Vec<_>>());
                s.scroll_token = s.scroll_token.wrapping_add(1);
            }
            Err(e) => {
                crate::login::note_error_code(e.code());
                if let Some(app) = s.window.upgrade() {
                    crate::toast::show(&app, e.detail(), false);
                }
            }
        }
        publish(s);
    });
}

/// 同稿件切分 P 也经过基线 onChangeEpisode，上报的 oid 仍是稿件 aid。
pub fn report_current(bvid: &str) {
    with_state(|s| report_history(s, bvid));
}

fn report_history(s: &State, bvid: &str) {
    // 基线只在 extraArguments 带 sortField 时上报；收藏夹、稍后再看以及
    // 合集 / 系列不带它。换来源的首次开播也不算换集。
    let Some(src) = s.source.as_ref().filter(|src| src.sort_field.is_some()) else {
        return;
    };
    let Some(aid) = current_index(s, bvid).and_then(|i| s.items[i].aid) else {
        return;
    };
    let request =
        bili_api::video_write::media_list_history_request(i64::from(src.desc), aid, src.biz_id);
    let session = s.session.clone();
    s.rt.spawn(async move {
        let path = bili_api::video_write::path::MEDIA_LIST_HISTORY;
        let Some(ctx) = session
            .account_for(path)
            .as_ref()
            .and_then(bili_api::account_request::web_context)
        else {
            return;
        };
        let transport = ReqwestTransport::new(TransportConfig::default());
        // 与基线一样静默、不重试，失败不打断换集。
        let _ = bili_api::video_write::send_write(&transport, &ctx, &request).await;
    });
}

/// 正序 / 倒序：从头重取、整表替换，播新列表的第一条（基线 `onReverse`）。
fn reverse() {
    let blocked = with_state(|s| s.removing).unwrap_or(false);
    if blocked {
        return;
    }
    with_state(|s| {
        if let Some(src) = s.source.as_mut() {
            src.desc = !src.desc;
            if let Some(app) = s.window.upgrade() {
                app.global::<PlayAll>().set_desc(src.desc);
            }
        }
    });
    load(MediaListLoad::Reverse);
}

/// 换「播放顺序」的下一档，存下来。
fn cycle_repeat() {
    with_state(|s| {
        let i = (s.repeat.index() + 1) % i64::try_from(PlayRepeat::ALL.len()).unwrap_or(1);
        s.repeat = PlayRepeat::from_index(i);
        s.store.set_setting(REPEAT_KEY, s.repeat.index());
        if let Some(app) = s.window.upgrade() {
            let text = repeat_text(s.repeat);
            app.global::<PlayAll>().set_repeat_text(text.into());
            crate::toast::show(&app, text, false);
        }
    });
    crate::episodes::schedule();
}

/// 当前详情页这条所在的播放列表（只在这条属于它时给，同 `sync` 的显示条件）：
/// 每条的 `(cid, bvid)`、面板行与当前下标（选集面板 / 上一集下一集用，#400）。
pub struct ListView {
    pub title: String,
    pub items: Vec<(Option<i64>, String)>,
    pub rows: Vec<PlayAllRow>,
    /// 各条封面候选（#969，选集面板带封面），与 `rows` 同序。
    pub covers: Vec<Vec<String>>,
    pub current: usize,
}

pub fn list_view(bvid: &str) -> Option<ListView> {
    with_state(|s| {
        s.source.as_ref()?;
        let current = current_index(s, bvid)?;
        Some(ListView {
            title: s
                .source
                .as_ref()
                .map(|x| x.title.clone())
                .unwrap_or_default(),
            items: s
                .items
                .iter()
                .map(|i| (i.first_page_cid, i.bvid.clone().unwrap_or_default()))
                .collect(),
            rows: s.items.iter().map(row).collect(),
            covers: s
                .items
                .iter()
                .map(|i| bili_core::strip_cover::single_candidate(i.cover.as_deref()))
                .collect(),
            current,
        })
    })
    .flatten()
}

/// 设置页（「播放器设置」#618）改了「播放顺序」：按存的值重摆。
pub fn reload_repeat() {
    with_state(|s| {
        s.repeat = s.store.settings().play_repeat();
        if let Some(app) = s.window.upgrade() {
            app.global::<PlayAll>()
                .set_repeat_text(repeat_text(s.repeat).into());
        }
    });
    crate::episodes::schedule();
}

/// 当前的「播放顺序」。
pub fn repeat() -> PlayRepeat {
    with_state(|s| s.repeat).unwrap_or_default()
}

/// 播放列表往后翻一页（找下一集时判定该翻了）。
pub fn load_more() {
    load(MediaListLoad::Next);
}

/// 播完了一次（播放器通知）：按「播放顺序」决定接着做什么（基线
/// `VideoDetailPage` 的 `onComplete` + `nextPlay`）。
///
/// 处理完把去向报给播放器：停在末尾时播放区显示「已播放结束」（#864）。
pub fn on_ended() {
    let outcome = if continue_after_end() {
        EndOutcome::Continued
    } else {
        EndOutcome::Stopped
    };
    crate::player::end_outcome(outcome);
}

/// 播完后自动接着播了没有。
fn continue_after_end() -> bool {
    // 定时关闭在等「播完再停」（#648，基线 `isWaiting` 优先于播放顺序）：
    // 暂停档停在这里，退出档直接退出。
    if crate::player::shutdown::on_ended() {
        return false;
    }
    // 去向判定在 `bili_domain::play_preview::after_end`：试看片段播完一律
    // 停住（#888），停在「试看结束」层，不重播也不换下一条。
    match play_preview::after_end(repeat(), crate::player::playing_preview()) {
        AfterEnd::Stop => false,
        AfterEnd::Replay => {
            crate::detail::replay();
            true
        }
        AfterEnd::Advance => crate::episodes::advance(false),
    }
}

/// 调试（`KK_NAV`）：`=later`、`=fav`（当前收藏夹详情）、`-more`、`-reverse`、
/// `-repeat`、`-end`。
pub fn debug_run(rest: &str) {
    match rest {
        "-more" => load(MediaListLoad::Next),
        "-reverse" => reverse(),
        "-repeat" => cycle_repeat(),
        "-end" => on_ended(),
        "=later" => crate::later::play_all(),
        "=fav" => crate::fav_detail::play_all(),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeat_labels_follow_the_baseline_order() {
        let labels: Vec<_> = PlayRepeat::ALL.iter().map(|r| repeat_text(*r)).collect();
        assert_eq!(
            labels,
            ["播完暂停", "顺序播放", "单个循环", "列表循环", "自动连播"]
        );
    }

    #[test]
    fn row_joins_up_and_duration() {
        let item = MediaListItem {
            title: Some("标题".to_owned()),
            upper_name: Some("UP".to_owned()),
            duration: Some(65),
            bvid: Some("BV1".to_owned()),
            ..MediaListItem::default()
        };
        let r = row(&item);
        assert_eq!(
            r.sub.as_str(),
            format!("UP · {}", display_format::duration(65))
        );
        assert_eq!(r.bvid.as_str(), "BV1");
    }
}
