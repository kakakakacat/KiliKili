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
//! - 追番（#905，基线 `subBtn` / `pgcAdd` / `pgcDel` / `pgcUpdate`）：登录了进页查
//!   追番状态（`season/user/status`），没登录或没查到时按钮不可点。
//! - 点赞 / 投币 / 三连、收藏（#905）：每换一集交给 [`crate::video_actions::bind_pgc`]
//!   与 [`crate::fav_panel::bind_pgc`]（收藏对象是 `(ep_id, 24)`）。
//! - 分享（#905）：[`share_target`]，链接与卡片字段照基线 PGC `actionShareVideo`。
//! - 分集角标（#905）：横条上标题右边一枚小字；点「会员」集而取流账号不是大会员
//!   时提示「需要大会员」，照样换集（基线 `EpisodePanel`）。
//!
//! - 课堂（课程，PUGV，#919，基线 `viewPugv` 与 `PgcIntroController` 的 `!isPgc`
//!   分支）：同一套页面换一种模式（[`open_pugv`]）。详情走 `/pugv/view/web/season`，
//!   按 aid 或上次看到的那一讲定位（`pgc_play::find_pugv_episode`）；取流按课程、
//!   评论区类型 33、时长是秒；信息卡写讲师与副标题，标题右边是「收藏」课程
//!   （`favPugvWrite`），没有追番、点赞投币那一排，简介图排在分集横条下面。
//!
//! 入口接线是 #904。
//!
//! 线程模型同 `detail.rs`：状态只在 UI 线程上动。

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::pgc::{SeasonDetailParams, SeasonKind};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::{display_format, image_url};
use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::pgc::{PgcEpisode, PgcSeasonDetail, SeasonStatus};
use bili_domain::pgc_play::{self, BadgeTone, EpisodePos, FollowNoun, UpdateLabel};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::Covers;
use crate::retry::LoadError;
use crate::session::Session;
use crate::slots::SlotList;
use crate::{
    AppWindow, DetailFeed, FeedPhase, PartRow, PgcBriefView, PgcDetail, PgcSectionView, SlotExtent,
};

/// 缓存最近几季，返回时直接摆。
const CACHE: usize = 8;

/// 课程评论区的类型（基线 `VideoType.pugv.replyType`）。
const KIND_PUGV_REPLY: i64 = 33;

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
    /// 取过的详情，`(是课程, 详情)`：番剧与课程的季 id 各成一套。
    cache: Vec<(bool, Arc<PgcSeasonDetail>)>,
    /// 正处在课程模式（#919）。
    pugv: bool,
    /// 课程进页带的那一讲的 aid（基线 `viewPugv(aid:)`）。
    pending_aid: Option<i64>,
    /// 课程收藏状态 `(季 id, 已收藏)`（基线 `isFav`）。
    pugv_fav: Option<(i64, bool)>,
    /// 每季最后播的那一集：返回到这一季时停在那里（基线页面栈每层都活着）。
    last_pos: Vec<(i64, EpisodePos)>,
    current: Option<Current>,
    /// 每发一次请求 / 每开一次页加一；回来的结果对不上就丢。
    generation: u64,
    /// 在取的是哪一季 / 哪一集（重试用）与起播位置。
    pending: (Option<i64>, Option<i64>, Option<u64>),
    /// 播放器正在播的 `(bvid, cid)`。
    playing: Option<(String, i64)>,
    /// 正片与选季横条的数据与槽位（#938，见 `ChipStrip`）。
    episodes: Rc<SlotList<PartRow>>,
    seasons: Rc<SlotList<PartRow>>,
    sections: Rc<VecModel<PgcSectionView>>,
    /// 花絮每组一条横条，与 `sections` 同序；`PgcDetail.strip-arrange` 的回调也拿着它。
    section_lists: Rc<RefCell<Vec<Rc<SlotList<PartRow>>>>>,
    /// 各组横条的总长，与 `sections` 同序（`PgcDetail.section-extents`）。
    section_extents: Rc<VecModel<SlotExtent>>,
    /// 横条整批换数据的次数（`PgcDetail.strip-token`）：换季、重摆时横条滚回当前项。
    strip_token: Cell<i32>,
    /// 课程简介图（基线 `_buildBrief`）。
    brief: Rc<VecModel<PgcBriefView>>,
    /// 追番状态 `(季 id, 已追, 细分状态)`；细分 -1 是没查到（按钮不可点）。
    follow: Option<(i64, bool, i64)>,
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
    let weak = app.as_weak();
    let episodes = crate::detail::strip_list(move |extent| {
        if let Some(app) = weak.upgrade() {
            app.global::<PgcDetail>().set_episode_extent(extent);
        }
    });
    ui.set_episodes(episodes.source());
    ui.set_episode_slots(episodes.rows(0));
    ui.set_episode_spots(episodes.spots(0));
    let weak = app.as_weak();
    let seasons = crate::detail::strip_list(move |extent| {
        if let Some(app) = weak.upgrade() {
            app.global::<PgcDetail>().set_season_extent(extent);
        }
    });
    ui.set_seasons(seasons.source());
    ui.set_season_slots(seasons.rows(0));
    ui.set_season_spots(seasons.spots(0));
    let sections = Rc::new(VecModel::<PgcSectionView>::default());
    ui.set_sections(sections.clone().into());
    let section_lists: Rc<RefCell<Vec<Rc<SlotList<PartRow>>>>> = Rc::default();
    let section_extents = Rc::new(VecModel::<SlotExtent>::default());
    ui.set_section_extents(section_extents.clone().into());
    // 不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    {
        let (seasons, episodes, lists) = (seasons.clone(), episodes.clone(), section_lists.clone());
        ui.on_strip_arrange(move |strip, view, fresh| {
            let list = match strip {
                0 => Some(seasons.clone()),
                1 => Some(episodes.clone()),
                k => usize::try_from(k - 2)
                    .ok()
                    .and_then(|k| lists.borrow().get(k).cloned()),
            };
            list.map_or(0., |list| list.arrange(&view, fresh))
        });
    }
    let brief = Rc::new(VecModel::<PgcBriefView>::default());
    ui.set_brief(brief.clone().into());
    ui.on_pick_episode(|section, index| {
        let section = usize::try_from(section).ok();
        if let Ok(index) = usize::try_from(index) {
            vip_hint(EpisodePos { section, index });
            pick(EpisodePos { section, index });
        }
    });
    ui.on_pick_season(pick_season);
    ui.on_follow(|| follow_write(None));
    ui.on_fav_course(fav_course);
    ui.on_follow_pick(|status| follow_write(Some(i64::from(status))));
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        active: false,
        cache: Vec::new(),
        pugv: false,
        pending_aid: None,
        pugv_fav: None,
        last_pos: Vec::new(),
        current: None,
        generation: 0,
        pending: (None, None, None),
        playing: None,
        episodes,
        seasons,
        sections,
        section_lists,
        section_extents,
        strip_token: Cell::new(0),
        brief,
        follow: None,
    }));
}

/// 详情页正处在番剧模式。
pub fn active() -> bool {
    with_state(|s| s.active).unwrap_or(false)
}

/// 打开（或从返回栈重摆）一季。`ep_id` 给了就播那一集，没给按这一季上次播的、
/// 已看进度、第一集的顺序定位；`progress_ms` 是起播位置。
pub fn open(season_id: Option<i64>, ep_id: Option<i64>, progress_ms: Option<i64>) {
    open_kind(false, season_id, ep_id, None, progress_ms);
}

/// 打开（或从返回栈重摆）一门课程（#919，基线 `PageUtils.viewPugv`）：`aid` 给了
/// 播那一讲，否则按 `ep_id`、上次看到的、第一讲。
pub fn open_pugv(
    season_id: Option<i64>,
    ep_id: Option<i64>,
    aid: Option<i64>,
    progress_ms: Option<i64>,
) {
    open_kind(true, season_id, ep_id, aid, progress_ms);
}

fn open_kind(
    pugv: bool,
    season_id: Option<i64>,
    ep_id: Option<i64>,
    aid: Option<i64>,
    progress_ms: Option<i64>,
) {
    crate::detail::enter_pgc();
    let start_ms = progress_ms.and_then(|ms| u64::try_from(ms).ok());
    let hit = with_state(|s| {
        s.active = true;
        s.generation += 1;
        s.pending = (season_id, ep_id, start_ms);
        s.pending_aid = aid;
        // 换了一季：滚回顶部、标签回默认、旧的那集先停（同 `detail::open`）。
        let same = s.pugv == pugv
            && s.current
                .as_ref()
                .is_some_and(|c| Some(c.season_id) == season_id);
        s.pugv = pugv;
        set_mode(s, pugv);
        if !same {
            s.current = None;
            s.playing = None;
        }
        let hit = s
            .cache
            .iter()
            .filter(|(p, _)| *p == pugv)
            .map(|(_, d)| d)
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

/// 番剧 / 课程两种模式的界面开关。
fn set_mode(s: &State, pugv: bool) {
    if let Some(app) = s.window.upgrade() {
        app.global::<PgcDetail>().set_pugv(pugv);
    }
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
            let pugv = s.pugv;
            s.cache
                .retain(|(p, d)| *p != pugv || d.season_id != Some(id));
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
        (
            s.generation,
            s.pending,
            s.pugv,
            s.rt.clone(),
            s.session.clone(),
        )
    }) else {
        return;
    };
    let (generation, (season_id, ep_id, start_ms), pugv, rt, session) = job;
    rt.spawn(async move {
        let sess = &session;
        let result = crate::retry::auto_retry(
            if pugv { "课程详情" } else { "番剧详情" },
            true,
            |_: &PgcSeasonDetail| false,
            || async move {
                let r = fetch(sess, pugv, season_id, ep_id).await;
                if r.is_err() {
                    sess.invalidate();
                }
                r
            },
        )
        .await;
        let _ = slint::invoke_from_event_loop(move || {
            finish(generation, pugv, ep_id, start_ms, result);
        });
    });
}

async fn fetch(
    session: &Session,
    pugv: bool,
    season_id: Option<i64>,
    ep_id: Option<i64>,
) -> Result<PgcSeasonDetail, LoadError> {
    let anon = session.get().await;
    let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
    // 账号按接口表（AGENTS.md §3）：番剧详情与基线 `RustPgc.seasonDetail` 同槽位。
    let kind = if pugv {
        SeasonKind::Pugv
    } else {
        SeasonKind::Pgc
    };
    let ctx = session.context(&anon, kind.path());
    bili_api::pgc::fetch_season_detail(
        &transport,
        &ctx,
        kind,
        SeasonDetailParams { season_id, ep_id },
    )
    .await
    .map_err(LoadError::from)
}

fn finish(
    generation: u64,
    pugv: bool,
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
                s.cache
                    .retain(|(p, c)| *p != pugv || c.season_id != Some(id));
            }
            s.cache.push((pugv, d.clone()));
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
    let (pugv, aid) = with_state(|s| (s.pugv, s.pending_aid.take())).unwrap_or((false, None));
    let pos = match (ep_id.or(aid), remembered) {
        (None, Some(p)) => Some(p),
        _ if pugv => pgc_play::find_pugv_episode(detail, aid, ep_id),
        _ => pgc_play::find_episode(detail, ep_id),
    };
    let Some(pos) = pos else {
        // 基线 `viewPgc`：「剧集为空」；`viewPugv`：「资源加载失败」。
        fail(LoadError::from(if pugv {
            "资源加载失败"
        } else {
            "剧集为空"
        }));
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
        load_image(&url, None, |app, img| {
            app.global::<PgcDetail>().set_cover(img)
        });
    }
    load_brief();
    if pugv {
        init_pugv_fav(season_id, detail);
    } else {
        query_follow(season_id);
    }
    // 换了一季：开着的缓存面板关掉（番剧按负的季 id 记，见 `download::panel`）。
    crate::download::panel::bind(-season_id);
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
    let noun = match pgc_play::follow_noun(d.kind) {
        FollowNoun::Bangumi => "追番",
        FollowNoun::Drama => "追剧",
    };
    ui.set_unfollow_text(format!("取消{noun}").into());
    if s.pugv {
        // 课程（基线 PUGV 信息区）：讲师（有合作者时列合作者）、副标题；没有评分。
        let teachers: Vec<String> = if d.cooperators.is_empty() {
            d.up.iter().filter_map(|u| u.uname.clone()).collect()
        } else {
            d.cooperators
                .iter()
                .filter_map(|c| {
                    let name = c.nick_name.clone()?;
                    Some(match c.role.as_deref().filter(|r| !r.is_empty()) {
                        Some(role) => format!("{name}（{role}）"),
                        None => name,
                    })
                })
                .collect()
        };
        ui.set_update(d.subtitle.clone().unwrap_or_default().into());
        ui.set_area_time(teachers.join("、").into());
        publish_pugv_fav(s, app);
    } else {
        publish_follow(s, app, d);
    }
    s.brief.set_vec(
        d.brief_images
            .iter()
            .filter(|b| s.pugv && b.url.as_deref().is_some_and(|u| !u.is_empty()))
            .map(|b| PgcBriefView {
                image: Image::default(),
                ratio: b.aspect_ratio as f32,
                url: b.url.clone().unwrap_or_default().into(),
            })
            .collect::<Vec<_>>(),
    );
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
    s.strip_token.set(s.strip_token.get().wrapping_add(1));
    ui.set_strip_token(s.strip_token.get());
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
    // 花絮每组一套槽位（#938）。旧的整个换掉：组数、每组的内容都跟着季变。
    s.section_extents
        .set_vec(vec![SlotExtent::default(); d.sections.len()]);
    let lists: Vec<Rc<SlotList<PartRow>>> = (0..d.sections.len())
        .map(|k| {
            let extents = Rc::downgrade(&s.section_extents);
            crate::detail::strip_list(move |extent| {
                if let Some(extents) = extents.upgrade()
                    && k < extents.row_count()
                {
                    extents.set_row_data(k, extent);
                }
            })
        })
        .collect();
    for (list, sec) in lists.iter().zip(&d.sections) {
        list.set_vec(episode_rows(&sec.episodes));
    }
    s.sections.set_vec(
        d.sections
            .iter()
            .zip(&lists)
            .map(|(sec, list)| PgcSectionView {
                title: sec.title.clone().unwrap_or_default().into(),
                count: i32::try_from(sec.episodes.len()).unwrap_or(i32::MAX),
                slots: list.rows(0),
                spots: list.spots(0),
                current: -1,
            })
            .collect::<Vec<_>>(),
    );
    *s.section_lists.borrow_mut() = lists;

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
    feed.set_share(
        stat.and_then(|st| st.share)
            .map(display_format::count)
            .unwrap_or_default()
            .into(),
    );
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
        badge: SharedString::new(),
        badge_tone: 0,
    }
}

/// 分集卡：第一行 `title ?? 第N话`，第二行长标题（基线 `EpisodePanel._buildItem`）。
fn episode_rows(eps: &[PgcEpisode]) -> Vec<PartRow> {
    eps.iter()
        .enumerate()
        .map(|(i, e)| {
            let title =
                pgc_play::episode_title(e).map_or_else(|| format!("第{}话", i + 1), str::to_owned);
            let mut row = text_row(&title, pgc_play::episode_subtitle(e).unwrap_or_default());
            if let Some(tone) = pgc_play::badge_tone(e.badge.as_deref()) {
                row.badge = e.badge.clone().unwrap_or_default().into();
                row.badge_tone = match tone {
                    BadgeTone::Vip => 1,
                    BadgeTone::Free => 2,
                    BadgeTone::Trailer => 3,
                    BadgeTone::Accent => 4,
                };
            }
            row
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
        ui.set_bvid(bvid.clone().into());
        // 课程的时长是秒，番剧是毫秒（基线 `downloadBangumi` 同样分开算）。
        let pugv = s.pugv;
        ui.set_duration(
            ep.duration
                .filter(|d| *d > 0)
                .map(|d| display_format::duration(if pugv { d } else { d / 1000 }))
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
        let counts = detail
            .stat
            .as_ref()
            .map_or((0, 0, 0), |st| (st.like, st.coin, st.favorite));
        Some((
            counts,
            ep,
            (season_id, detail.kind, pugv),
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
    let Some((
        counts,
        ep,
        (season_id, kind, pugv),
        up_mid,
        reply_count,
        (bvid, cid),
        start,
        reply_tab,
    )) = job
    else {
        return;
    };
    // 点赞 / 投币 / 收藏换到这一集（基线 `onChangeEpisode` 里的 `queryPgcLikeCoinFav`；
    // 课程没有这一排）。
    if !pugv && let (Some(ep_id), Some(aid)) = (ep.ep_id, ep.aid) {
        crate::video_actions::bind_pgc(ep_id, season_id, aid, &bvid, counts.0, counts.1);
        crate::fav_panel::bind_pgc(ep_id, counts.2);
    }
    let cover = thumb(ep.cover.as_deref());
    if !cover.is_empty() {
        load_image(&cover, Some(pos), |app, img| {
            app.global::<DetailFeed>().set_cover(img)
        });
    }
    // 评论换到这一集（基线 `_replyCtr.onReload()`，评论区是分集的 aid）。
    if crate::store::current_settings().bool(crate::detail::KEY_SHOW_REPLY)
        && let Some(aid) = ep.aid
    {
        crate::reply::open(
            crate::reply::Target {
                oid: aid,
                kind: if pugv {
                    KIND_PUGV_REPLY
                } else {
                    crate::reply::KIND_VIDEO
                },
            },
            up_mid,
            ep.duration.map(|d| if pugv { d * 1000 } else { d }),
            None,
            &reply_count,
            reply_tab,
        );
    }
    if start && let Some(ep_id) = ep.ep_id {
        eprintln!("[pgc] 开播 ss{season_id} ep{ep_id} {bvid} cid={cid} 起播 {start_ms:?}ms");
        crate::player::note_pgc(&bvid, ep_id, season_id, kind, ep.aid.filter(|_| pugv));
        crate::player::play_at(&bvid, cid, start_ms, false);
    }
    crate::episodes::schedule();
}

/// 贴一张图：取回来时还在番剧模式、还是这一次打开才贴。
fn load_image(url: &str, episode: Option<EpisodePos>, apply: fn(&AppWindow, Image)) {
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
                let ok = with_state(|s| {
                    s.active
                        && s.generation == generation
                        && episode
                            .is_none_or(|pos| s.current.as_ref().is_some_and(|c| c.pos == pos))
                })
                .unwrap_or(false);
                if ok && let Some(app) = window.upgrade() {
                    apply(&app, Image::from_rgba8(px));
                }
            });
        }
    });
}

/// 点「会员」集而取流账号不是大会员：提示，照样换（基线 `EpisodePanel`）。
fn vip_hint(pos: EpisodePos) {
    let hint = with_state(|s| {
        let c = s.current.as_ref()?;
        let ep = pgc_play::episode_at(&c.detail, pos)?;
        let main = s.session.main_account().and_then(|a| a.mid());
        let video = s
            .session
            .account_for(crate::session::api::PLAY_URL)
            .and_then(|a| a.mid());
        let vip = pgc_play::video_vip(main, video, crate::mine::main_vip());
        Some(pgc_play::needs_vip_hint(ep, vip))
    })
    .flatten()
    .unwrap_or(false);
    if hint {
        toast("需要大会员");
    }
}

fn toast(text: &str) {
    if let Some(app) = with_state(|s| s.window.upgrade()).flatten() {
        crate::toast::show(&app, text, false);
    }
}

/// 追番按钮的文案与可点（基线 `subBtn`）：状态没查到（没登录、查询失败、换了
/// 一季还没回来）时不可点。
fn publish_follow(s: &State, app: &AppWindow, d: &PgcSeasonDetail) {
    let ui = app.global::<PgcDetail>();
    let noun = match pgc_play::follow_noun(d.kind) {
        FollowNoun::Bangumi => "追番",
        FollowNoun::Drama => "追剧",
    };
    let season_id = s.current.as_ref().map(|c| c.season_id);
    let (followed, status) = match s.follow {
        Some((id, f, st)) if Some(id) == season_id => (f, st),
        _ => (false, -1),
    };
    ui.set_followed(followed);
    ui.set_follow_status(i32::try_from(status).unwrap_or(-1));
    ui.set_follow_enabled(status != -1);
    ui.set_follow_text(
        if followed {
            format!("已{noun}")
        } else {
            noun.to_owned()
        }
        .into(),
    );
}

fn republish_follow(s: &State) {
    if let (Some(app), Some(c)) = (s.window.upgrade(), s.current.as_ref()) {
        publish_follow(s, &app, &c.detail);
    }
}

/// 登录了就查一次追番状态（基线 `queryIsFollowed`）。同一季查过的不重查。
fn query_follow(season_id: i64) {
    let job = with_state(|s| {
        if s.follow
            .is_some_and(|(id, _, st)| id == season_id && st != -1)
        {
            return None;
        }
        s.follow = None;
        republish_follow(s);
        s.session.main_account()?;
        Some((s.rt.clone(), s.session.clone(), s.generation))
    })
    .flatten();
    let Some((rt, session, generation)) = job else {
        return;
    };
    rt.spawn(async move {
        let result = fetch_follow(&session, season_id).await;
        let _ = slint::invoke_from_event_loop(move || {
            // 查不到就不可点（基线失败时什么也不做，`followStatus` 停在 -1）。
            let Ok(st) = result else { return };
            with_state(|s| {
                if s.generation != generation
                    || s.current.as_ref().map(|c| c.season_id) != Some(season_id)
                {
                    return;
                }
                s.follow = Some((
                    season_id,
                    st.follow == Some(1),
                    st.follow_status.unwrap_or(-1),
                ));
                republish_follow(s);
            });
        });
    });
}

async fn fetch_follow(session: &Session, season_id: i64) -> Result<SeasonStatus, DomainError> {
    let ctx = web_context(session, bili_api::pgc::path::SEASON_STATUS)?;
    let transport = ReqwestTransport::new(TransportConfig::default());
    bili_api::pgc::fetch_season_status(&transport, &ctx, season_id).await
}

fn web_context(
    session: &Session,
    api: &str,
) -> Result<bili_api::http::RequestContext, DomainError> {
    session
        .account_for(api)
        .as_ref()
        .and_then(bili_api::account_request::web_context)
        .ok_or_else(|| DomainError::new(ErrorKind::Auth, "账号未登录"))
}

/// 追番（`None`）、改状态（1～3）、取消（-1）：基线 `pgcAdd` / `pgcUpdate` /
/// `pgcDel`，成功弹服务端的文案。
fn follow_write(pick: Option<i64>) {
    let job = with_state(|s| {
        let season_id = s.current.as_ref()?.season_id;
        Some((s.rt.clone(), s.session.clone(), season_id))
    })
    .flatten();
    let Some((rt, session, season_id)) = job else {
        return;
    };
    let (path, prepared) = match pick {
        None => (
            bili_api::video_write::path::PGC_ADD,
            bili_api::video_write::pgc_add_request(season_id),
        ),
        Some(-1) => (
            bili_api::video_write::path::PGC_DEL,
            bili_api::video_write::pgc_del_request(season_id),
        ),
        Some(status) => (
            bili_api::video_write::path::PGC_UPDATE,
            bili_api::video_write::pgc_update_request(&season_id.to_string(), status),
        ),
    };
    rt.spawn(async move {
        let result = match web_context(&session, path) {
            Ok(ctx) => {
                let transport = ReqwestTransport::new(TransportConfig::default());
                bili_api::video_write::send_parsed(
                    &transport,
                    &ctx,
                    &prepared,
                    bili_api::video_write::parse_season_toast,
                )
                .await
            }
            Err(e) => Err(e),
        };
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok(msg) => {
                with_state(|s| {
                    let status = s
                        .follow
                        .filter(|(id, _, _)| *id == season_id)
                        .map_or(-1, |(_, _, st)| st);
                    s.follow = Some(match pick {
                        // 基线 `pgcAdd`：已追、在看。
                        None => (season_id, true, 2),
                        Some(-1) => (season_id, false, status),
                        Some(st) => (season_id, true, st),
                    });
                    republish_follow(s);
                });
                toast(msg.as_deref().unwrap_or("操作成功"));
            }
            Err(e) => toast(e.detail()),
        });
    });
}

/// 缓存面板要的（#918，基线 `onDownload` 的 PGC 分支）：这一季的详情与正在播的
/// cid。不在番剧模式或还没摆出来时为 `None`。
pub fn download_target() -> Option<(Arc<PgcSeasonDetail>, i64)> {
    with_state(|s| {
        if !s.active {
            return None;
        }
        let c = s.current.as_ref()?;
        let cid = pgc_play::episode_at(&c.detail, c.pos).and_then(|e| e.cid)?;
        Some((c.detail.clone(), cid))
    })
    .flatten()
}

/// 分享要的（#905，基线 PGC `actionShareVideo`）。
pub struct ShareTarget {
    pub ep_id: i64,
    pub aid: i64,
    /// 季标题（基线 `pgcItem.title`）。
    pub season_title: String,
    /// 季封面（分享至动态的预览图）。
    pub season_cover: Option<String>,
    /// 季类型（`pgcItem.kind`）：动态类型与消息卡的来源说明按它取。
    pub kind: Option<i64>,
    pub show_title: Option<String>,
    pub long_title: Option<String>,
    pub share_copy: Option<String>,
    pub share_url: Option<String>,
    pub cover: Option<String>,
    pub bvid: String,
}

/// 当前这一集的分享信息；不在番剧模式或还没摆出来时为 `None`。
pub fn share_target() -> Option<ShareTarget> {
    with_state(|s| {
        if !s.active || s.pugv {
            return None;
        }
        let c = s.current.as_ref()?;
        let ep = pgc_play::episode_at(&c.detail, c.pos)?;
        Some(ShareTarget {
            ep_id: ep.ep_id?,
            aid: ep.aid.unwrap_or(0),
            season_title: c.detail.title.clone().unwrap_or_default(),
            season_cover: c.detail.cover.clone(),
            kind: c.detail.kind,
            show_title: ep.show_title.clone(),
            long_title: ep.long_title.clone(),
            share_copy: ep.share_copy.clone(),
            share_url: ep.share_url.clone(),
            cover: ep.cover.clone(),
            bvid: s
                .playing
                .as_ref()
                .map(|(b, _)| b.clone())
                .unwrap_or_default(),
        })
    })
    .flatten()
}

/// 贴课程简介图（原图，宽度不超过 400，基线同）。
fn load_brief() {
    let Some((generation, covers, rt, urls)) = with_state(|s| {
        let urls: Vec<String> = (0..s.brief.row_count())
            .filter_map(|i| s.brief.row_data(i).map(|r| r.url.to_string()))
            .collect();
        (s.generation, s.covers.clone(), s.rt.clone(), urls)
    }) else {
        return;
    };
    for (i, url) in urls.into_iter().enumerate() {
        let src = image_url::thumbnail(&url, image_url::DEFAULT_QUALITY);
        let covers = covers.clone();
        rt.spawn(async move {
            if let Some(px) = covers.load(&src).await {
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| {
                        if !s.active || s.generation != generation {
                            return;
                        }
                        if let Some(mut row) = s.brief.row_data(i)
                            && row.url.as_str() == url
                        {
                            row.image = Image::from_rgba8(px);
                            s.brief.set_row_data(i, row);
                        }
                    });
                });
            }
        });
    }
}

/// 课程收藏按钮（基线 `isFav = userStatus.favored == 1`）：没登录不可点。
fn init_pugv_fav(season_id: i64, d: &PgcSeasonDetail) {
    with_state(|s| {
        if s.pugv_fav.map(|(id, _)| id) != Some(season_id) {
            let faved = d.user_status.as_ref().and_then(|u| u.favored) == Some(1);
            s.pugv_fav = Some((season_id, faved));
        }
        if let Some(app) = s.window.upgrade() {
            publish_pugv_fav(s, &app);
        }
    });
}

fn publish_pugv_fav(s: &State, app: &AppWindow) {
    let ui = app.global::<PgcDetail>();
    let season_id = s.current.as_ref().map(|c| c.season_id);
    let faved = s.pugv_fav.is_some_and(|(id, f)| Some(id) == season_id && f);
    ui.set_followed(faved);
    ui.set_follow_enabled(s.session.main_account().is_some());
    ui.set_follow_text(if faved { "已收藏" } else { "收藏" }.into());
}

/// 收藏 / 取消收藏课程（基线 `onFavPugv`）：成功提示「（取消）收藏成功」。
fn fav_course() {
    let job = with_state(|s| {
        let season_id = s.current.as_ref()?.season_id;
        let faved = s.pugv_fav.is_some_and(|(id, f)| id == season_id && f);
        Some((s.rt.clone(), s.session.clone(), season_id, faved))
    })
    .flatten();
    let Some((rt, session, season_id, faved)) = job else {
        return;
    };
    let prepared = bili_api::fav::fav_pugv_write_request(season_id, !faved);
    let path = if faved {
        bili_api::fav::path::DEL_FAV_PUGV
    } else {
        bili_api::fav::path::ADD_FAV_PUGV
    };
    rt.spawn(async move {
        let result = match web_context(&session, path) {
            Ok(ctx) => {
                let transport = ReqwestTransport::new(TransportConfig::default());
                bili_api::fav::send_write(&transport, &ctx, &prepared).await
            }
            Err(e) => Err(e),
        };
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok(()) => {
                with_state(|s| {
                    s.pugv_fav = Some((season_id, !faved));
                    if let Some(app) = s.window.upgrade() {
                        publish_pugv_fav(s, &app);
                    }
                });
                toast(if faved {
                    "取消收藏成功"
                } else {
                    "收藏成功"
                });
            }
            Err(e) => toast(e.detail()),
        });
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
            part_covers: list
                .iter()
                .map(|e| bili_core::strip_cover::single_candidate(e.cover.as_deref()))
                .collect(),
            season_covers: Vec::new(),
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
