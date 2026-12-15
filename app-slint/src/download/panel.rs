//! 详情页的「缓存」按钮与缓存面板（#649，EPIC #357 模块 11）。
//!
//! 对应基线 `v0.1.0:lib/pages/video/download_panel/view.dart` 与
//! `VideoDetailController.onDownload`。列哪些行、每行的字、点一行或「缓存
//! 全部」建哪些任务在 `bili_api::download::panel`；档位在打开面板时取一次
//! 流（`Engine::panel_options`），失败退回「偏好上限」两张表；建任务交给
//! 任务引擎（#644），之后的提示与基线一致（成功不提示）。这里只管什么时候
//! 发、把结果摆到界面上。
//!
//! - **打开**：等引擎装好扫描结果（基线 `waitForInitialization`），列出行、
//!   滚到当前那一条，同时取流定档位；取流中两个下拉显示「取流中…」。
//! - **点一行**：建一个任务（已缓存的、合集里多 P 的那一集不动，没有 cid
//!   提示「null cid」，基线同）；下载标记随引擎事件刷新。
//! - **缓存全部**：确认后按列表顺序建，多 P 的那一集展开成各 P。
//! - **缓存字幕/分段**：设置项 `cachePlayInfo`（默认开），改完同步给引擎。
//! - **查看缓存**：进离线缓存页（#650）。
//! - 番剧 / 课程（#918）：番剧详情播放页的「缓存」列正片各集（基线
//!   `pgcIntroCtr.mainEpisodes`），定位正在播的那一集，建任务走
//!   `pgc_entry`，取流定档位按 PGC / 课程（`Engine::panel_options` 的 `ep`）。
//! - 蜂窝网络提示：基线只在移动端显示，桌面不显示；移动端随 #448。
//!
//! 调试：`KK_NAV=…:download-panel`（打开）、`download-panel-tap=n`（点第 n
//! 行，会真的建任务，先 `download-path=<临时目录>`）、`download-panel-all`、
//! `download-panel-confirm`、`download-panel-video=n`、`download-panel-audio=n`、
//! `download-panel-info`、`download-panel-close`。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::download::engine::PanelEp;
use bili_api::download::panel::{self as rules, BadgeTone, PanelRow, RowKey, Skip};
use bili_api::download::{QualityChoice, pgc_entry, ugc_entry};
use bili_core::image_url;
use bili_core::quality::DownloadOptions;
use bili_domain::pgc::PgcSeasonDetail;
use bili_domain::video::VideoDetail;
use slint::{ComponentHandle, Image, ModelRc, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::Covers;
use crate::slots::SlotList;
use crate::{AppWindow, DetailFeed, DownloadPanel, DownloadQuality, DownloadRow, SlotSize};

/// 列表项与分 P 小卡片的行高（基线列表项 110 加 2 的间距）。
const ITEM_H: f32 = 110.0;
const ITEM_GAP: f32 = 2.0;
const PART_H: f32 = 44.0;
/// 槽位分池（#938）：一集 / 单 P 的大行、合集里各 P 的小卡片。
const KIND_ITEM: usize = 0;
const KIND_PART: usize = 1;
const KINDS: usize = 2;
/// 可见区上下各多摆多远。
const ROW_OVERSCAN: f32 = 300.0;

/// 面板列的是哪一种详情。
#[derive(Clone)]
enum Source {
    Ugc(Arc<VideoDetail>),
    /// 番剧 / 课程（#918）。
    Pgc(Arc<PgcSeasonDetail>),
}

/// 建任务的种子：稿件或番剧。
enum Seed {
    Ugc(bili_api::download::UgcSeed),
    Pgc(bili_api::download::PgcSeed),
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    /// 界面只实例化可见区附近的几行（#938）。每行多高是 [`paint_rows`] 定的，摆好后
    /// 照样量给列表，总长与 `row.y` 对得上。
    model: Rc<SlotList<DownloadRow>>,
    shown: bool,
    /// 面板开着的那条稿件；详情页换了稿件就关面板。
    aid: i64,
    detail: Option<Source>,
    rows: Vec<PanelRow>,
    current: Option<usize>,
    playing_cid: i64,
    /// 取到的档位；`None` 是还在取。
    options: Option<DownloadOptions>,
    video: Option<usize>,
    audio: Option<usize>,
    /// 每打开一次加一，丢掉旧的取流结果。
    generation: u64,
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
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>) {
    app.global::<DetailFeed>().on_download(open);
    let ui = app.global::<DownloadPanel>();
    let weak = app.as_weak();
    let model = Rc::new(SlotList::new(
        virtual_list::Config::measured(ITEM_H + ITEM_GAP, ROW_OVERSCAN),
        KINDS,
        |row: &DownloadRow| if row.part { KIND_PART } else { KIND_ITEM },
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<DownloadPanel>().set_slot_extent(extent);
            }
        },
    ));
    ui.set_rows(model.source());
    ui.set_item_slots(model.rows(KIND_ITEM));
    ui.set_item_spots(model.spots(KIND_ITEM));
    ui.set_part_slots(model.rows(KIND_PART));
    ui.set_part_spots(model.spots(KIND_PART));
    // 不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    let list = model.clone();
    ui.on_arrange(move |view, fresh| list.arrange(&view, fresh));
    ui.on_tap(|i| tap(usize::try_from(i).unwrap_or(usize::MAX)));
    ui.on_pick_video(|i| pick(true, i));
    ui.on_pick_audio(|i| pick(false, i));
    ui.on_toggle_play_info(toggle_play_info);
    ui.on_all(|| {
        if let Some(app) = window() {
            app.global::<DownloadPanel>().set_confirming(true);
        }
    });
    ui.on_confirm_all(download_all);
    ui.on_cancel_all(|| {
        if let Some(app) = window() {
            app.global::<DownloadPanel>().set_confirming(false);
        }
    });
    ui.on_view_cache(|| {
        // 基线 `Get.to(DownloadPage)`：面板留着，返回时还在。
        if let Some(app) = window() {
            app.invoke_open_page(super::pages::OFFLINE_PAGE);
        }
    });
    ui.on_close(close);
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        model,
        shown: false,
        aid: 0,
        detail: None,
        rows: Vec::new(),
        current: None,
        playing_cid: 0,
        options: None,
        video: None,
        audio: None,
        generation: 0,
    }));
}

pub fn is_open() -> bool {
    with_state(|s| s.shown).unwrap_or(false)
}

pub fn close() {
    with_state(|s| {
        s.shown = false;
        s.generation += 1;
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<DownloadPanel>();
            ui.set_shown(false);
            ui.set_confirming(false);
        }
    });
}

/// 详情页摆出一条稿件时调：换了稿件就关面板。
pub fn bind(aid: i64) {
    let changed = with_state(|s| s.shown && s.aid != aid).unwrap_or(false);
    if changed {
        close();
    }
}

/// 点「缓存」：引擎装好之后打开（基线先 `await waitForInitialization`）。
fn open() {
    super::ensure_loaded(show);
}

fn show() {
    let offset = i64::from(chrono::Local::now().offset().local_minus_utc());
    let (source, list, playing, key, probe) = if crate::pgc_detail::active() {
        let Some((detail, playing)) = crate::pgc_detail::download_target() else {
            return;
        };
        let list = rules::pgc_rows(&detail, Some(playing), offset);
        // 取流定档位用正在播的那一集，不在正片里时用第一集。
        let ep = list
            .current
            .and_then(|i| detail.episodes.get(i))
            .or_else(|| detail.episodes.first());
        let probe = ep.and_then(|e| {
            let avid = e.aid?;
            let bvid = e
                .bvid
                .clone()
                .or_else(|| bili_protocol::bvid::av_to_bv(avid))?;
            Some((
                avid,
                bvid,
                e.cid?,
                Some(PanelEp {
                    ep_id: e.id.or(e.ep_id)?,
                    season_id: detail.season_id?,
                    from: e.from.clone().unwrap_or_else(|| "bangumi".to_owned()),
                }),
            ))
        });
        // 换季才关面板：番剧按负的季 id 记（与稿件 aid 分开）。
        let key = -detail.season_id.unwrap_or(0);
        (Source::Pgc(detail), list, playing, key, probe)
    } else {
        let Some((detail, target, playing)) = crate::detail::download_target() else {
            return;
        };
        let list = rules::rows(&detail, target, offset);
        let probe = match (detail.aid, detail.bvid.clone()) {
            (Some(avid), Some(bvid)) => Some((avid, bvid, playing, None)),
            _ => None,
        };
        let key = detail.aid.unwrap_or(0);
        (Source::Ugc(detail), list, playing, key, probe)
    };
    // 基线：没有可缓存的分 P / 单集就不弹。
    if list.rows.is_empty() {
        return;
    }
    let fetch = with_state(|s| {
        s.generation += 1;
        s.shown = true;
        let new_list = s.aid != key;
        s.aid = key;
        s.rows = list.rows;
        s.current = list.current;
        s.playing_cid = playing;
        s.detail = Some(source);
        s.options = None;
        s.video = None;
        s.audio = None;
        let rows: Vec<DownloadRow> = s.rows.iter().map(|_| DownloadRow::default()).collect();
        s.model.set_vec(rows);
        paint_rows(s);
        load_covers(s);
        let app = s.window.upgrade()?;
        let ui = app.global::<DownloadPanel>();
        ui.set_loading(true);
        ui.set_video(ModelRc::default());
        ui.set_audio(ModelRc::default());
        ui.set_video_index(-1);
        ui.set_audio_index(-1);
        ui.set_confirming(false);
        ui.set_play_info(play_info_on());
        let scroll = s
            .current
            .and_then(|i| s.model.row_data(i))
            .map_or(-1.0, |r| r.y);
        ui.set_scroll_to(scroll);
        if new_list {
            ui.set_saved_scroll_y(1.0);
        }
        ui.set_shown(true);
        Some((s.generation, s.rt.clone()))
    })
    .flatten();
    let (Some((generation, rt)), Some(engine)) = (fetch, super::engine()) else {
        return;
    };
    // 取流定档位：当前在播的那一 P（批量时其余各 P 取流后再降级，#644）。
    let Some((avid, bvid, cid, ep)) = probe else {
        options_ready(generation, engine.fallback_options());
        return;
    };
    super::refresh_config();
    rt.spawn(async move {
        let options = match engine.panel_options(avid, bvid, cid, ep).await {
            Ok(o) => o,
            Err(e) => {
                eprintln!("[download] 缓存面板取流失败，退回偏好上限：{e}");
                engine.fallback_options()
            }
        };
        let _ = slint::invoke_from_event_loop(move || options_ready(generation, options));
    });
}

fn options_ready(generation: u64, options: DownloadOptions) {
    with_state(|s| {
        if s.generation != generation {
            return;
        }
        s.video = options
            .video_default
            .and_then(|q| options.video.iter().position(|o| o.quality == q));
        s.audio = options
            .audio_default
            .and_then(|q| options.audio.iter().position(|o| o.quality == q));
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let ui = app.global::<DownloadPanel>();
        let video: Vec<DownloadQuality> = options
            .video
            .iter()
            .map(|o| DownloadQuality {
                label: o.label.clone().into(),
                enabled: o.available,
            })
            .collect();
        let audio: Vec<DownloadQuality> = options
            .audio
            .iter()
            .map(|o| DownloadQuality {
                label: o.label.clone().into(),
                enabled: true,
            })
            .collect();
        ui.set_video(ModelRc::new(VecModel::from(video)));
        ui.set_audio(ModelRc::new(VecModel::from(audio)));
        ui.set_video_index(index(s.video));
        ui.set_audio_index(index(s.audio));
        ui.set_loading(false);
        s.options = Some(options);
    });
}

fn index(i: Option<usize>) -> i32 {
    i.and_then(|i| i32::try_from(i).ok()).unwrap_or(-1)
}

fn pick(video: bool, i: i32) {
    with_state(|s| {
        let Some(options) = &s.options else {
            return;
        };
        let Ok(i) = usize::try_from(i) else {
            return;
        };
        if video {
            if options.video.get(i).is_some_and(|o| o.available) {
                s.video = Some(i);
            }
        } else if i < options.audio.len() {
            s.audio = Some(i);
        }
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<DownloadPanel>();
            ui.set_video_index(index(s.video));
            ui.set_audio_index(index(s.audio));
        }
    });
}

fn play_info_on() -> bool {
    super::store().is_some_and(|st| st.settings().bool(super::CACHE_PLAY_INFO_KEY))
}

/// 「缓存字幕/分段」（基线 `toggleCachePlayInfo`）。
fn toggle_play_info() {
    let on = !play_info_on();
    if let Some(store) = super::store() {
        store.set_setting(super::CACHE_PLAY_INFO_KEY, on);
    }
    super::refresh_config();
    if let Some(app) = window() {
        app.global::<DownloadPanel>().set_play_info(on);
    }
}

/// 当前选中的档位。还在取流时按设置里的偏好（与取流失败时的预选一样）。
/// 整段流（没有 DASH）时没有画质选项：按偏好上限建，取流时再落档。
fn choice(s: &State) -> QualityChoice {
    let fallback = super::engine().map(|e| e.fallback_options());
    let pref_video = fallback.as_ref().and_then(|f| f.video_default);
    let (video, audio) = match (&s.options, &fallback) {
        (Some(o), _) => (
            s.video.and_then(|i| o.video.get(i)).map(|v| v.quality),
            s.audio.and_then(|i| o.audio.get(i)).map(|a| a.quality),
        ),
        (None, Some(f)) => (f.video_default, f.audio_default),
        (None, None) => (None, None),
    };
    QualityChoice {
        video: video.or(pref_video).unwrap_or(80),
        audio,
    }
}

/// 建一个任务；返回是否入队。失败提示错误（基线 `showToast(e.toString())`）。
fn add(seed: Seed, choice: QualityChoice) -> bool {
    let (Some(root), Some(engine)) = (super::root(), super::engine()) else {
        toast("这个平台还没有下载目录");
        return false;
    };
    let now = chrono::Local::now().timestamp_millis();
    let entry = match seed {
        Seed::Ugc(seed) => ugc_entry(seed, choice, now),
        Seed::Pgc(seed) => pgc_entry(seed, choice, now),
    };
    match engine.add(&root.path, entry) {
        Ok(_) => true,
        Err(e) => {
            toast(&e);
            false
        }
    }
}

fn skip_toast(skip: &Skip) {
    match skip {
        Skip::NoCid => toast("null cid"),
        Skip::Missing(reason) => toast(reason),
        // 基线只在调试构建里提示。
        Skip::Cached | Skip::HasParts => {}
    }
}

fn tap(i: usize) {
    let Some((detail, key, choice)) = with_state(|s| {
        let row = s.rows.get(i)?;
        Some((s.detail.clone()?, row.key, choice(s)))
    })
    .flatten() else {
        return;
    };
    let Some(engine) = super::engine() else {
        return;
    };
    super::refresh_config();
    let seed = match (&detail, key) {
        (Source::Ugc(d), key) => rules::seed_for(d, key, |cid| engine.contains(cid)).map(Seed::Ugc),
        (Source::Pgc(d), RowKey::Item(i)) => {
            rules::pgc_seed_for(d, i, |cid| engine.contains(cid)).map(Seed::Pgc)
        }
        (Source::Pgc(_), RowKey::Part { .. }) => Err(Skip::NoCid),
    };
    match seed {
        Ok(seed) => {
            if add(seed, choice) {
                refresh_marks();
            }
        }
        Err(skip) => skip_toast(&skip),
    }
}

/// 「缓存全部」确认后（基线逐项 `_onDownload(isDownloadAll: true)`）。
fn download_all() {
    if let Some(app) = window() {
        app.global::<DownloadPanel>().set_confirming(false);
    }
    let Some((detail, choice)) = with_state(|s| Some((s.detail.clone()?, choice(s)))).flatten()
    else {
        return;
    };
    let Some(engine) = super::engine() else {
        return;
    };
    super::refresh_config();
    let (seeds, skipped): (Vec<Seed>, Vec<Skip>) = match &detail {
        Source::Ugc(d) => {
            let (seeds, skipped) = rules::seeds_for_all(d, |cid| engine.contains(cid));
            (seeds.into_iter().map(Seed::Ugc).collect(), skipped)
        }
        Source::Pgc(d) => {
            let (seeds, skipped) = rules::pgc_seeds_for_all(d, |cid| engine.contains(cid));
            (seeds.into_iter().map(Seed::Pgc).collect(), skipped)
        }
    };
    for skip in &skipped {
        if matches!(skip, Skip::Missing(_)) {
            skip_toast(skip);
        }
    }
    for seed in seeds {
        add(seed, choice);
    }
    refresh_marks();
}

/// 引擎的队列变了（建任务、下完）：刷新下载标记。
pub fn engine_changed() {
    if is_open() {
        refresh_marks();
    }
}

fn refresh_marks() {
    with_state(paint_rows);
}

/// 按规则给的行与引擎状态摆每一行的字、位置与标记（封面另外贴）。
fn paint_rows(s: &mut State) {
    let engine = super::engine();
    let mut y = 0.0;
    for (i, row) in s.rows.iter().enumerate() {
        let part = matches!(row.key, RowKey::Part { .. });
        let h = if part { PART_H } else { ITEM_H };
        let cached = row
            .cid
            .zip(engine.as_ref())
            .is_some_and(|(cid, e)| e.contains(cid));
        let current = if part {
            row.cid == Some(s.playing_cid)
        } else {
            s.current == Some(i)
        };
        let mut data = s.model.row_data(i).unwrap_or_default();
        let (badge, tone) = row.badge.clone().unzip();
        data.title = row.title.clone().into();
        data.has_cover = row.cover.is_some();
        data.duration = row.duration.clone().into();
        data.date = row.date.clone().into();
        data.view = row.view.clone().unwrap_or_default().into();
        data.danmaku = row.danmaku.clone().unwrap_or_default().into();
        data.badge = badge.unwrap_or_default().into();
        data.badge_tone = match tone {
            Some(BadgeTone::Gray) => 1,
            Some(BadgeTone::Free) => 2,
            Some(BadgeTone::Error) => 3,
            Some(BadgeTone::Primary) | None => 0,
        };
        data.has_parts = row.has_parts;
        data.part = part;
        data.number = i32::try_from(row.number).unwrap_or(0);
        data.cached = cached;
        data.current = current;
        data.y = y;
        data.h = h;
        s.model.set_row_data(i, data);
        let size = h + if part { 0.0 } else { ITEM_GAP };
        s.model.sized(
            &SlotSize {
                index: i32::try_from(i).unwrap_or(i32::MAX),
                size,
            },
            false,
        );
        y += size;
    }
    if let Some(app) = s.window.upgrade() {
        app.global::<DownloadPanel>().set_content_height(y);
    }
}

fn cover_url(row: &PanelRow) -> Option<String> {
    row.cover
        .as_deref()
        .map(|c| image_url::thumbnail(c, image_url::DEFAULT_QUALITY))
}

fn set_cover(s: &State, i: usize, image: Image) {
    if let Some(mut data) = s.model.row_data(i) {
        data.cover = image;
        s.model.set_row_data(i, data);
    }
}

fn load_covers(s: &State) {
    for (i, row) in s.rows.iter().enumerate() {
        let Some(url) = cover_url(row) else {
            continue;
        };
        // 缓存命中时直接用手上的 `s` 贴（不能再借 STATE）。
        if let Some(px) = s.covers.cached(&url) {
            set_cover(s, i, Image::from_rgba8(px));
            continue;
        }
        let covers = s.covers.clone();
        let generation = s.generation;
        s.rt.spawn(async move {
            if let Some(px) = covers.load(&url).await {
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| {
                        if s.generation == generation {
                            set_cover(s, i, Image::from_rgba8(px));
                        }
                    });
                });
            }
        });
    }
}

pub fn debug_run(rest: &str) {
    let num = |p: &str| rest.strip_prefix(p).and_then(|n| n.parse::<i32>().ok());
    if rest.is_empty() {
        open();
    } else if let Some(n) = num("-tap=") {
        tap(usize::try_from(n).unwrap_or(usize::MAX));
    } else if rest == "-all" {
        if let Some(app) = window() {
            app.global::<DownloadPanel>().set_confirming(true);
        }
    } else if rest == "-confirm" {
        download_all();
    } else if let Some(n) = num("-video=") {
        pick(true, n);
    } else if let Some(n) = num("-audio=") {
        pick(false, n);
    } else if rest == "-info" {
        toggle_play_info();
    } else if rest == "-close" {
        close();
    } else {
        eprintln!("[download] 不认识的面板动作 download-panel{rest}");
        return;
    }
    let state = with_state(|s| {
        (
            s.shown,
            s.rows.len(),
            s.options.as_ref().map(|o| (o.video.len(), o.audio.len())),
            s.video,
            s.audio,
        )
    });
    eprintln!("[download] 面板 {state:?}");
}
