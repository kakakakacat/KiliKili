//! 播放全部（#433）：从稍后再看 / 收藏夹 / UP 主空间投稿（#462）按列表连播。
//!
//! 基线（Flutter）：列表页的「播放全部」按钮或点开一条（`enablePlayAll` 默认开）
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
use bili_domain::play_queue::{
    self, EpisodeAction, EpisodeLevel, EpisodeLevels, MediaListAnchor, MediaListLoad, PlayRepeat,
};
use bili_domain::user::{MediaList, MediaListItem};
use slint::{ComponentHandle, VecModel, Weak};
use tokio::runtime::Handle;

use crate::session::{Session, api};
use crate::store::Store;
use crate::{AppWindow, PlayAll, PlayAllRow};

/// 本地存储里「播放顺序」的键（值是基线 `PlayRepeat` 的下标）。
const REPEAT_KEY: &str = "play_repeat";

/// 「播放顺序」各档的文案（文案留在宿主，顺序同 `PlayRepeat::ALL`）。
fn repeat_text(r: PlayRepeat) -> &'static str {
    match r {
        PlayRepeat::Pause => "播完暂停",
        PlayRepeat::ListOrder => "顺序播放",
        PlayRepeat::SingleCycle => "单个循环",
        PlayRepeat::ListCycle => "列表循环",
        PlayRepeat::AutoPlayRelated => "自动连播",
    }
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
    pub desc: bool,
    /// 服务端总数。
    pub count: Option<i64>,
    /// 「继续播放」：从点的那一条（aid）起。按「播放全部」按钮进来时为 `None`。
    pub continue_from: Option<i64>,
    /// 接口的 `sort_field`（空间投稿按「最多播放」排时是 2，其余默认 1）。
    pub sort_field: i64,
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    store: Rc<Store>,
    source: Option<Source>,
    items: Vec<MediaListItem>,
    rows: Rc<VecModel<PlayAllRow>>,
    loading: bool,
    /// 换来源 / 倒序时加一，丢掉在飞的旧结果。
    generation: u64,
    /// 往前已经翻到头（往前翻回来空页）。
    head_reached: bool,
    repeat: PlayRepeat,
    scroll_token: i32,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, session: Arc<Session>, store: Rc<Store>) {
    let ui = app.global::<PlayAll>();
    let rows = Rc::new(VecModel::<PlayAllRow>::default());
    ui.set_rows(rows.clone().into());
    ui.on_pick(pick);
    ui.on_more(|| load(MediaListLoad::Next));
    ui.on_previous(|| load(MediaListLoad::Previous));
    ui.on_reverse(reverse);
    ui.on_cycle_repeat(cycle_repeat);
    let repeat = store
        .get::<i64>(REPEAT_KEY)
        .map(PlayRepeat::from_index)
        .unwrap_or_default();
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
        publish(s);
    });
}

/// 详情页换了一条：标出当前项、决定显不显示这一排。
pub fn sync(bvid: &str) {
    with_state(|s| {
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
    ui.set_loading(s.loading);
    let page = |load| s.source.as_ref().and_then(|src| page_params(s, src, load));
    ui.set_can_more(page(MediaListLoad::Next).is_some() && !s.items.is_empty());
    ui.set_can_previous(
        !s.head_reached
            && s.source.as_ref().is_some_and(|x| x.continue_from.is_some())
            && !s.items.is_empty(),
    );
    ui.set_scroll_token(s.scroll_token);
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
        sort_field: src.sort_field,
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
        if s.loading && load != MediaListLoad::Reverse {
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
fn pick(i: i32) {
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

/// 正序 / 倒序：从头重取、整表替换，播新列表的第一条（基线 `onReverse`）。
fn reverse() {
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
        s.store.set(REPEAT_KEY, &s.repeat.index());
        if let Some(app) = s.window.upgrade() {
            let text = repeat_text(s.repeat);
            app.global::<PlayAll>().set_repeat_text(text.into());
            crate::toast::show(&app, text, false);
        }
    });
}

/// 播完了一次（播放器通知）：按「播放顺序」决定接着做什么（基线
/// `VideoDetailPage` 的 `onComplete` + `nextPlay`）。
pub fn on_ended() {
    let Some(repeat) = with_state(|s| s.repeat) else {
        return;
    };
    if repeat == PlayRepeat::SingleCycle {
        crate::detail::replay();
        return;
    }
    if !repeat.advances_on_end() {
        return;
    }
    let Some(ctx) = crate::detail::episode_context() else {
        return;
    };
    // 播放全部的列表只在当前这条属于它时参与（同 `sync` 的显示条件）。
    let play_all = with_state(|s| {
        s.source.as_ref()?;
        current_index(s, &ctx.bvid)?;
        Some(
            s.items
                .iter()
                .map(|i| (i.first_page_cid, i.bvid.clone().unwrap_or_default()))
                .collect::<Vec<_>>(),
        )
    })
    .flatten();
    let levels = EpisodeLevels {
        parts: ctx.parts.clone(),
        play_all: play_all
            .as_ref()
            .map(|l| l.iter().map(|(c, _)| *c).collect()),
        season: ctx
            .season
            .as_ref()
            .map(|l| l.iter().map(|(c, _)| *c).collect()),
    };
    let step = play_queue::next_episode(
        &levels,
        ctx.current_cid,
        ctx.season_cid,
        repeat,
        ctx.first_related.is_some(),
    );
    eprintln!("[play-all] 播完：{repeat:?} → {step:?}");
    if step.load_more {
        load(MediaListLoad::Next);
    }
    match step.action {
        EpisodeAction::Stay => {}
        EpisodeAction::Replay => crate::detail::replay(),
        EpisodeAction::PlayRelated => {
            if let Some(bvid) = ctx.first_related {
                crate::nav::replace_video(&bvid);
            }
        }
        EpisodeAction::Play { level, index } => match level {
            EpisodeLevel::Parts => {
                crate::detail::select_part(i32::try_from(index).unwrap_or(0));
            }
            EpisodeLevel::PlayAll => {
                if let Some((_, bvid)) = play_all.and_then(|l| l.into_iter().nth(index)) {
                    crate::nav::replace_video(&bvid);
                }
            }
            EpisodeLevel::Season => {
                if let Some((_, bvid)) = ctx.season.and_then(|l| l.into_iter().nth(index)) {
                    crate::nav::replace_video(&bvid);
                }
            }
        },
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
