//! 番剧 / 影视详情播放页（#903，#883 第 2 步）。
//!
//! 基线（`v0.1.0:lib/pages/video/view.dart`）的番剧页就是视频详情页，按
//! `videoType` 把简介面板换成 `PgcIntroPage`、不出相关推荐。这里照做：复用
//! 详情页（播放器、评论、选集面板、上一集 / 下一集），PGC 模式下由本模块摆
//! 信息卡与分集横条（`PgcDetail`），详情页那边的 UGC 状态由
//! [`crate::detail::enter_pgc`] 清掉。
//!
//! - 取数：`bili_api::pgc::fetch_season_detail`（账号按接口表，同基线
//!   `RustPgc.seasonDetail`）；定位哪一集、字段回退在 `bili_domain::pgc_play`。
//! - 取流：开播前 [`crate::player::note_pgc`] 登记分集与季 id，播放器直接按 PGC
//!   取流（`/ogv/player/playview`），试看角标与试看结束提示沿用 #882 / #888。
//! - 换集：原地换分集、重新取流，评论换到新一集的 aid（基线 `onChangeEpisode`）；
//!   播放器的上一集 / 下一集、选集面板、播完接下一集经 [`episode_context`] /
//!   [`select`] 按当前分集列表（正片或某组花絮）走，没有相关推荐（基线
//!   `prevPlay` / `nextPlay`）。
//! - 换季：原地按季 id 重取（基线 `changeSeason`），定位按已看进度或第一集。
//!
//! 追番、点赞投币收藏、分享与分集角标是 #905；入口接线是 #904。
//!
//! 线程模型同 `detail.rs`：状态只在 UI 线程上动。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::pgc::{SeasonDetailParams, SeasonKind};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::{display_format, image_url};
use bili_domain::pgc::{PgcEpisode, PgcSeasonDetail};
use bili_domain::pgc_play::{self, EpisodePos, UpdateLabel};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::Covers;
use crate::retry::LoadError;
use crate::session::Session;
use crate::{AppWindow, DetailFeed, FeedPhase, PartRow, PgcDetail, PgcSectionView};

/// 缓存最近几季，返回时直接摆。
const CACHE: usize = 8;

/// 正在摆的那一季与那一集。
struct Current {
    season_id: i64,
    detail: Arc<PgcSeasonDetail>,
    pos: EpisodePos,
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    /// 详情页正处在番剧模式。
    active: bool,
    cache: Vec<Arc<PgcSeasonDetail>>,
    /// 每季最后播的那一集：返回到这一季时停在那里（基线页面栈每层都活着）。
    last_pos: Vec<(i64, EpisodePos)>,
    current: Option<Current>,
    /// 每发一次请求 / 每开一次页加一；回来的结果对不上就丢。
    generation: u64,
    /// 在取的是哪一季 / 哪一集（重试用）与起播位置。
    pending: (Option<i64>, Option<i64>, Option<u64>),
    /// 播放器正在播的 `(bvid, cid)`。
    playing: Option<(String, i64)>,
    episodes: Rc<VecModel<PartRow>>,
    seasons: Rc<VecModel<PartRow>>,
    sections: Rc<VecModel<PgcSectionView>>,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let ui = app.global::<PgcDetail>();
    let episodes = Rc::new(VecModel::<PartRow>::default());
    ui.set_episodes(episodes.clone().into());
    let seasons = Rc::new(VecModel::<PartRow>::default());
    ui.set_seasons(seasons.clone().into());
    let sections = Rc::new(VecModel::<PgcSectionView>::default());
    ui.set_sections(sections.clone().into());
    ui.on_pick_episode(|section, index| {
        let section = usize::try_from(section).ok();
        if let Ok(index) = usize::try_from(index) {
            pick(EpisodePos { section, index });
        }
    });
    ui.on_pick_season(pick_season);
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        active: false,
        cache: Vec::new(),
        last_pos: Vec::new(),
        current: None,
        generation: 0,
        pending: (None, None, None),
        playing: None,
        episodes,
        seasons,
        sections,
    }));
}

/// 详情页正处在番剧模式。
pub fn active() -> bool {
    with_state(|s| s.active).unwrap_or(false)
}

/// 打开（或从返回栈重摆）一季。`ep_id` 给了就播那一集，没给按这一季上次播的、
/// 已看进度、第一集的顺序定位；`progress_ms` 是起播位置。
pub fn open(season_id: Option<i64>, ep_id: Option<i64>, progress_ms: Option<i64>) {
    crate::detail::enter_pgc();
    let start_ms = progress_ms.and_then(|ms| u64::try_from(ms).ok());
    let hit = with_state(|s| {
        s.active = true;
        s.generation += 1;
        s.pending = (season_id, ep_id, start_ms);
        // 换了一季：滚回顶部、标签回默认、旧的那集先停（同 `detail::open`）。
        let same = s
            .current
            .as_ref()
            .is_some_and(|c| Some(c.season_id) == season_id);
        if !same {
            s.current = None;
            s.playing = None;
        }
        let hit = s
            .cache
            .iter()
            .find(|d| {
                season_id.is_some_and(|id| d.season_id == Some(id))
                    || (season_id.is_none()
                        && ep_id.is_some()
                        && contains_ep(d, ep_id.unwrap_or_default()))
            })
            .cloned();
        (same, hit)
    });
    let Some((same, hit)) = hit else { return };
    if !same {
        crate::player::stop();
        crate::detail::scroll_to_top();
        crate::detail::reset_tab();
    }
    match hit {
        Some(detail) => show(&detail, ep_id, start_ms),
        None => fetch_into_page(true),
    }
}

fn contains_ep(d: &PgcSeasonDetail, ep_id: i64) -> bool {
    d.episodes
        .iter()
        .chain(d.sections.iter().flat_map(|s| s.episodes.iter()))
        .any(|e| e.ep_id == Some(ep_id))
}

/// 重试 / 刷新（详情页的 `retry` / `refresh` 转过来）。刷新时旧内容留着。
pub fn reload(keep: bool) {
    let again = with_state(|s| {
        s.generation += 1;
        // 刷新按这一季重取、停在当前这一集；重试按原来要取的。
        if let Some(c) = &s.current {
            let ep = pgc_play::episode_at(&c.detail, c.pos).and_then(|e| e.ep_id);
            s.pending = (Some(c.season_id), ep, None);
            let id = c.season_id;
            s.cache.retain(|d| d.season_id != Some(id));
        }
        true
    })
    .unwrap_or(false);
    if again {
        fetch_into_page(!keep);
    }
}

fn fetch_into_page(clear: bool) {
    let Some(job) = with_state(|s| {
        if clear && let Some(app) = s.window.upgrade() {
            app.global::<DetailFeed>().set_phase(FeedPhase::Loading);
        }
        (s.generation, s.pending, s.rt.clone(), s.session.clone())
    }) else {
        return;
    };
    let (generation, (season_id, ep_id, start_ms), rt, session) = job;
    rt.spawn(async move {
        let sess = &session;
        let result = crate::retry::auto_retry(
            "番剧详情",
            true,
            |_: &PgcSeasonDetail| false,
            || async move {
                let r = fetch(sess, season_id, ep_id).await;
                if r.is_err() {
                    sess.invalidate();
                }
                r
            },
        )
        .await;
        let _ = slint::invoke_from_event_loop(move || {
            finish(generation, ep_id, start_ms, result);
        });
    });
}

async fn fetch(
    session: &Session,
    season_id: Option<i64>,
    ep_id: Option<i64>,
) -> Result<PgcSeasonDetail, LoadError> {
    let anon = session.get().await;
    let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
    // 账号按接口表（AGENTS.md §3）：番剧详情与基线 `RustPgc.seasonDetail` 同槽位。
    let ctx = session.context(&anon, bili_api::pgc::path::SEASON_DETAIL);
    bili_api::pgc::fetch_season_detail(
        &transport,
        &ctx,
        SeasonKind::Pgc,
        SeasonDetailParams { season_id, ep_id },
    )
    .await
    .map_err(LoadError::from)
}

fn finish(
    generation: u64,
    ep_id: Option<i64>,
    start_ms: Option<u64>,
    result: Result<PgcSeasonDetail, LoadError>,
) {
    let ok = with_state(|s| {
        if generation != s.generation || !s.active {
            return None;
        }
        Some(result.map(|d| {
            let d = Arc::new(d);
            if let Some(id) = d.season_id {
                s.cache.retain(|c| c.season_id != Some(id));
            }
            s.cache.push(d.clone());
            if s.cache.len() > CACHE {
                s.cache.remove(0);
            }
            d
        }))
    })
    .flatten();
    match ok {
        Some(Ok(detail)) => show(&detail, ep_id, start_ms),
        Some(Err(e)) => fail(e),
        None => {}
    }
}

fn fail(e: LoadError) {
    with_state(|s| {
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<DetailFeed>();
            ui.set_phase(FeedPhase::Error);
            ui.set_error(e.into());
        }
    });
}

/// 把一季摆出来并开播定位到的那一集。
fn show(detail: &Arc<PgcSeasonDetail>, ep_id: Option<i64>, start_ms: Option<u64>) {
    let Some(season_id) = detail.season_id else {
        fail(LoadError::from("番剧详情里没有季 id"));
        return;
    };
    // 没指定分集：先看这一季上次在本页播到哪一集（返回栈重摆、刷新）。
    let remembered = with_state(|s| {
        s.last_pos
            .iter()
            .find(|(id, _)| *id == season_id)
            .map(|(_, p)| *p)
            .filter(|p| pgc_play::episode_at(detail, *p).is_some())
    })
    .flatten();
    let pos = match (ep_id, remembered) {
        (None, Some(p)) => Some(p),
        _ => pgc_play::find_episode(detail, ep_id),
    };
    let Some(pos) = pos else {
        // 基线 `viewPgc`：「剧集为空」。
        fail(LoadError::from("剧集为空"));
        return;
    };
    crate::nav::note_pgc(season_id);
    let cover = with_state(|s| {
        s.current = Some(Current {
            season_id,
            detail: detail.clone(),
            pos,
        });
        let app = s.window.upgrade()?;
        fill_page(s, &app, detail, season_id);
        Some(thumb(detail.cover.as_deref()))
    })
    .flatten();
    if let Some(url) = cover {
        load_image(&url, |app, img| app.global::<PgcDetail>().set_cover(img));
    }
    play(pos, start_ms);
}

fn thumb(url: Option<&str>) -> String {
    url.filter(|u| !u.is_empty())
        .map(|u| image_url::thumbnail(u, image_url::DEFAULT_QUALITY))
        .unwrap_or_default()
}

/// 信息卡、多季条、花絮组、简介标签（不含正片横条的当前项，见 [`mark`]）。
fn fill_page(s: &State, app: &AppWindow, d: &PgcSeasonDetail, season_id: i64) {
    let ui = app.global::<PgcDetail>();
    let title = d.title.clone().unwrap_or_default();
    ui.set_title(title.as_str().into());
    ui.set_cover(Image::default());
    ui.set_rating(
        d.rating_score
            .map(|r| format!("{r}分"))
            .unwrap_or_default()
            .into(),
    );
    let stat = d.stat.as_ref();
    let mut parts = Vec::new();
    if let Some(v) = stat.and_then(|st| st.view) {
        parts.push(format!("{}播放", display_format::count(v)));
    }
    if let Some(v) = stat.and_then(|st| st.danmaku) {
        parts.push(format!("{}弹幕", display_format::count(v)));
    }
    ui.set_stat(parts.join(" · ").into());
    ui.set_update(d.new_ep_desc.clone().unwrap_or_default().into());
    let area_time = [
        d.areas.first().cloned().unwrap_or_default(),
        d.pub_time_show.clone().unwrap_or_default(),
    ]
    .into_iter()
    .filter(|t| !t.is_empty())
    .collect::<Vec<_>>()
    .join("  ");
    ui.set_area_time(area_time.into());
    // 多季切换条（多于一季才出）。
    if pgc_play::has_seasons(d) {
        s.seasons.set_vec(
            d.seasons
                .iter()
                .map(|b| text_row(b.season_title.as_deref().unwrap_or_default(), ""))
                .collect::<Vec<_>>(),
        );
    } else {
        s.seasons.set_vec(Vec::new());
    }
    ui.set_season_current(
        pgc_play::season_index(d, season_id)
            .and_then(|i| i32::try_from(i).ok())
            .unwrap_or(-1),
    );
    s.episodes.set_vec(episode_rows(&d.episodes));
    ui.set_episodes_position(
        match pgc_play::update_label(d.new_ep_desc.as_deref(), d.new_ep_title.as_deref()) {
            UpdateLabel::Serial {
                title,
                numeric: true,
            } => format!("连载中，更新至第{title}话"),
            UpdateLabel::Serial { title, .. } => format!("连载中，更新至{title}"),
            UpdateLabel::Desc(desc) => desc,
            // 基线这里是打开选集面板的「查看全部」按钮；横条标题行不可点，不写。
            UpdateLabel::ViewAll => String::new(),
        }
        .into(),
    );
    s.sections.set_vec(
        d.sections
            .iter()
            .map(|sec| PgcSectionView {
                title: sec.title.clone().unwrap_or_default().into(),
                rows: ModelRc::new(VecModel::from(episode_rows(&sec.episodes))),
                current: -1,
            })
            .collect::<Vec<_>>(),
    );

    let feed = app.global::<DetailFeed>();
    feed.set_title(title.into());
    feed.set_view(
        stat.and_then(|st| st.view)
            .map(display_format::count)
            .unwrap_or_default()
            .into(),
    );
    feed.set_danmaku(
        stat.and_then(|st| st.danmaku)
            .map(display_format::count)
            .unwrap_or_default()
            .into(),
    );
    feed.set_date(d.pub_time_show.clone().unwrap_or_default().into());
    // 简介标签：基线 `PgcIntroPanel` 的「简介」「演职人员」两段。
    let mut desc = d.evaluate.clone().unwrap_or_default();
    if let Some(actors) = d.actors.as_deref().filter(|a| !a.is_empty()) {
        if !desc.is_empty() {
            desc.push_str("\n\n");
        }
        desc.push_str("演职人员：\n");
        desc.push_str(actors);
    }
    feed.set_desc(desc.as_str().into());
    feed.set_desc_spans(crate::reply_text::model(vec![crate::reply_text::Span {
        text: desc,
        ..crate::reply_text::Span::default()
    }]));
    // 「点评」：基线简介详情面板的第二个标签（`PgcReviewPage`），这里给一枚
    // 标签进点评页（#658）。
    let tags: Vec<SharedString> = if d.media_id.is_some() {
        vec!["点评".into()]
    } else {
        Vec::new()
    };
    feed.set_tags(ModelRc::new(VecModel::from(tags)));
    let show_reply = crate::store::current_settings().bool(crate::detail::KEY_SHOW_REPLY);
    feed.set_show_reply(show_reply);
    if !show_reply {
        feed.set_tab(0);
    }
    feed.set_show_related(false);
    feed.set_related_phase(FeedPhase::Ready);
    feed.set_phase(FeedPhase::Ready);
}

fn text_row(title: &str, sub: &str) -> PartRow {
    PartRow {
        title: title.into(),
        duration: sub.into(),
        bvid: SharedString::new(),
        cover: Image::default(),
        cover_url: SharedString::new(),
    }
}

/// 分集卡：第一行 `title ?? 第N话`，第二行长标题（基线 `EpisodePanel._buildItem`）。
fn episode_rows(eps: &[PgcEpisode]) -> Vec<PartRow> {
    eps.iter()
        .enumerate()
        .map(|(i, e)| {
            let title =
                pgc_play::episode_title(e).map_or_else(|| format!("第{}话", i + 1), str::to_owned);
            text_row(&title, pgc_play::episode_subtitle(e).unwrap_or_default())
        })
        .collect()
}

/// 标出当前这一集：正片横条 / 花絮组的当前项与正片标题行。
fn mark(s: &State, app: &AppWindow, d: &PgcSeasonDetail, pos: EpisodePos) {
    let ui = app.global::<PgcDetail>();
    let main_current = match pos.section {
        None => i32::try_from(pos.index).unwrap_or(-1),
        Some(_) => -1,
    };
    ui.set_episode_current(main_current);
    // 基线：正在播正片时标题行写「正在播放：…」，否则只有「合集」。
    let heading = match pos.section {
        None => pgc_play::episode_at(d, pos)
            .and_then(pgc_play::playing_title)
            .filter(|t| !t.is_empty())
            .map(|t| format!("正在播放：{t}")),
        Some(_) => None,
    }
    .unwrap_or_else(|| format!("选集（{}）", d.episodes.len()));
    ui.set_episodes_heading(heading.into());
    for k in 0..s.sections.row_count() {
        if let Some(mut row) = s.sections.row_data(k) {
            let current = if pos.section == Some(k) {
                i32::try_from(pos.index).unwrap_or(-1)
            } else {
                -1
            };
            if row.current != current {
                row.current = current;
                s.sections.set_row_data(k, row);
            }
        }
    }
}

/// 换到这一季的第 `pos` 集并开播（基线 `onChangeEpisode`）。
fn play(pos: EpisodePos, start_ms: Option<u64>) {
    let job = with_state(|s| {
        let c = s.current.as_mut()?;
        let detail = c.detail.clone();
        let ep = pgc_play::episode_at(&detail, pos)?.clone();
        c.pos = pos;
        let season_id = c.season_id;
        s.last_pos.retain(|(id, _)| *id != season_id);
        s.last_pos.push((season_id, pos));
        if s.last_pos.len() > CACHE {
            s.last_pos.remove(0);
        }
        let app = s.window.upgrade()?;
        mark(s, &app, &detail, pos);
        // 基线 `episode.bvid ?? this.bvid`、`aid ?? bv2av(bvid)`：分集都带 aid，
        // 缺 bvid 时由 aid 换。
        let bvid = ep
            .bvid
            .clone()
            .filter(|b| !b.is_empty())
            .or_else(|| ep.aid.and_then(bili_protocol::bvid::av_to_bv))?;
        // 缺 cid 时交给播放器自己取（基线 `SearchHttp.ab2c`）。
        let cid = ep.cid.unwrap_or(0);
        let ui = app.global::<DetailFeed>();
        ui.set_duration(
            ep.duration
                .filter(|d| *d > 0)
                .map(|ms| display_format::duration(ms / 1000))
                .unwrap_or_default()
                .into(),
        );
        ui.set_vertical(matches!((ep.width, ep.height), (Some(w), Some(h)) if h > w));
        ui.set_cover(Image::default());
        let target = (bvid, cid);
        // 同一集再摆一次（刷新、返回）不重开；带了起播位置（链接）照样重开。
        let start = s.playing.as_ref() != Some(&target) || start_ms.is_some();
        if start {
            s.playing = Some(target.clone());
        }
        let reply_tab = ui.get_tab() == 1;
        Some((
            ep,
            season_id,
            detail.up.as_ref().and_then(|u| u.mid).unwrap_or(0),
            detail
                .stat
                .as_ref()
                .and_then(|st| st.reply)
                .map(display_format::count)
                .unwrap_or_default(),
            target,
            start,
            reply_tab,
        ))
    })
    .flatten();
    let Some((ep, season_id, up_mid, reply_count, (bvid, cid), start, reply_tab)) = job else {
        return;
    };
    let cover = thumb(ep.cover.as_deref());
    if !cover.is_empty() {
        load_image(&cover, |app, img| app.global::<DetailFeed>().set_cover(img));
    }
    // 评论换到这一集（基线 `_replyCtr.onReload()`，评论区是分集的 aid）。
    if crate::store::current_settings().bool(crate::detail::KEY_SHOW_REPLY)
        && let Some(aid) = ep.aid
    {
        crate::reply::open(
            crate::reply::Target {
                oid: aid,
                kind: crate::reply::KIND_VIDEO,
            },
            up_mid,
            ep.duration,
            None,
            &reply_count,
            reply_tab,
        );
    }
    if start && let Some(ep_id) = ep.ep_id {
        eprintln!("[pgc] 开播 ss{season_id} ep{ep_id} {bvid} cid={cid} 起播 {start_ms:?}ms");
        crate::player::note_pgc(&bvid, ep_id, season_id);
        crate::player::play_at(&bvid, cid, start_ms, false);
    }
    crate::episodes::schedule();
}

/// 贴一张图：取回来时还在番剧模式、还是这一次打开才贴。
fn load_image(url: &str, apply: fn(&AppWindow, Image)) {
    let Some((generation, covers, rt, hit, window)) = with_state(|s| {
        (
            s.generation,
            s.covers.clone(),
            s.rt.clone(),
            s.covers.cached(url),
            s.window.clone(),
        )
    }) else {
        return;
    };
    if let Some(px) = hit {
        if let Some(app) = window.upgrade() {
            apply(&app, Image::from_rgba8(px));
        }
        return;
    }
    let url = url.to_owned();
    rt.spawn(async move {
        if let Some(px) = covers.load(&url).await {
            let _ = slint::invoke_from_event_loop(move || {
                let ok = with_state(|s| s.active && s.generation == generation).unwrap_or(false);
                if ok && let Some(app) = window.upgrade() {
                    apply(&app, Image::from_rgba8(px));
                }
            });
        }
    });
}

/// 点了某一集（横条、选集面板）。
fn pick(pos: EpisodePos) {
    let same = with_state(|s| s.current.as_ref().is_some_and(|c| c.pos == pos)).unwrap_or(true);
    if !same {
        play(pos, None);
    }
}

/// 点了多季条的第 `i` 季（基线 `changeSeason`：原地换，定位按已看进度或第一集）。
fn pick_season(i: i32) {
    let target = with_state(|s| {
        let c = s.current.as_ref()?;
        let b = c.detail.seasons.get(usize::try_from(i).ok()?)?;
        b.season_id.filter(|id| *id != c.season_id)
    })
    .flatten();
    if let Some(id) = target {
        crate::nav::replace_pgc(id);
    }
}

/// 简介里的标签（只有「点评」一枚）。
pub fn tag_clicked(index: i32) {
    if index != 0 {
        return;
    }
    let target = with_state(|s| {
        let c = s.current.as_ref()?;
        Some((
            c.detail.media_id?,
            c.detail.title.clone().unwrap_or_default(),
        ))
    })
    .flatten();
    if let Some((media_id, name)) = target {
        crate::pgc_review::open(media_id, &name);
    }
}

/// 换集要的（`episodes.rs`）：当前分集列表当作「分 P」那一层，没有合集、
/// 没有相关推荐——基线 PGC 的 `prevPlay` / `nextPlay` 只在当前列表里走，
/// 列表循环时首尾相接。
pub fn episode_context() -> Option<crate::detail::EpisodeContext> {
    with_state(|s| {
        let c = s.current.as_ref()?;
        let list = pgc_play::episodes(&c.detail, c.pos.section);
        let ep = list.get(c.pos.index)?;
        let bvid = s
            .playing
            .as_ref()
            .map(|(b, _)| b.clone())
            .unwrap_or_default();
        let rows = episode_rows(list);
        Some(crate::detail::EpisodeContext {
            bvid,
            parts: list.iter().map(|e| e.cid).collect(),
            season: None,
            part_rows: rows
                .iter()
                .map(|r| (r.title.to_string(), r.duration.to_string()))
                .collect(),
            current_part: c.pos.index,
            season_rows: Vec::new(),
            season_current: None,
            season_title: String::new(),
            current_cid: ep.cid.unwrap_or(0),
            season_cid: None,
            first_related: None,
        })
    })
    .flatten()
}

/// 换到当前分集列表的第 `i` 集（选集面板、上一集 / 下一集）。
pub fn select(i: i32) {
    let pos = with_state(|s| {
        let c = s.current.as_ref()?;
        let index = usize::try_from(i).ok()?;
        (index < pgc_play::episodes(&c.detail, c.pos.section).len()).then_some(EpisodePos {
            section: c.pos.section,
            index,
        })
    })
    .flatten();
    if let Some(pos) = pos {
        pick(pos);
    }
}

/// 从头重播当前这一集（单个循环、列表循环但只有一集）。
pub fn replay() {
    let target = with_state(|s| s.playing.clone()).flatten();
    if let Some((bvid, cid)) = target {
        crate::player::play_at(&bvid, cid, Some(0), false);
    }
}

/// 详情页换成别的内容（普通视频、离线播放）：退出番剧模式，在播的先停，
/// 别在新内容回来之前接着出声（同 `detail::open` 换片）。
pub fn deactivate() {
    let was_playing = with_state(|s| {
        let was = s.active && s.playing.is_some();
        s.active = false;
        s.generation += 1;
        s.playing = None;
        was
    })
    .unwrap_or(false);
    if was_playing {
        crate::player::stop();
    }
}

/// 离开详情页：停播，在途的详情作废（不在别的页上开播）。番剧模式本身
/// 留着，返回时按返回栈重摆。
pub fn leave() {
    let was_playing = with_state(|s| {
        if !s.active {
            return false;
        }
        s.generation += 1;
        s.playing.take().is_some()
    })
    .unwrap_or(false);
    if was_playing {
        eprintln!("[pgc] 离开详情页，停播");
        crate::player::stop();
    }
}
