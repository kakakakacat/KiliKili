//! 离线播放（#652，EPIC #357 模块 11）：在详情页播放本地缓存。
//!
//! 对应基线 `VideoDetailController` 的 `isFileSource` 各分支、
//! `LocalIntroController` / `LocalIntroPanel`（「离线视频」标签页）、
//! `PlDanmakuController` 读本地弹幕、`_initLocalSkipIfNeeded` 与本地字幕、
//! 音量均衡。规则（媒体文件路径、离线列表顺序、续播位置、记哪个进度、换条
//! 去向、本地片段 / 字幕 / 音量均衡参数的读法、字幕条目、均衡滤镜）在
//! `bili_api::download::offline` 与 `bili_core::playback`；这里只管读文件、
//! 开播与把列表摆到详情页上。
//!
//! - **进入**：离线缓存页、合集分 P 页、条目页、搜索页点一条已下完的条目
//!   （[`crate::nav::open_offline`]）。详情页进离线模式：只有「离线视频」一个
//!   标签，没有评论与相关视频（基线 `showReply` / `showRelatedVideo` 为假）。
//! - **列表**：全部已下完的条目（基线 `LocalIntroController` 取
//!   `DownloadController.seasons` 的全部），点一条原地换播。条数可能上百，只摆
//!   可见区附近的几行（`SlotList`，#938）。
//! - **进度**：离开详情页、换条时按基线 `cacheLocalProgress` 记在宿主存储的
//!   [`PROGRESS_KEY`] 下（`cid → 毫秒`），打开时据此续播。
//! - **弹幕 / 空降片段**：读条目目录里的 `danmaku.pb` 与 `entry.json` 的
//!   `segments`，不走网络。
//! - **字幕**：`entry.json` 的 `subtitles`，默认关（基线
//!   `vttSubtitlesIndex = 0`），从播放器底栏的「字幕」菜单选；选中后由出帧
//!   流水线自己画（#889，`player/subtitles.rs`）。
//! - **音量均衡**：基线只在 Android 上生效（`enableAudioNormalization`），
//!   同样只在 Android 构建带上。
//!
//! 与基线的差别：心跳与历史上报、看点（`viewPoints`）、条目的「⋮」、媒体
//! 通知（移动端 `onVideoDetailChange`）在 Slint 的网络播放里也还没有，这里
//! 同样不做；离线缓存页卡片底部的本地观看进度条也还没画。
//!
//! 调试：`KK_NAV=…:offline-play=n` 播离线列表第 n 条，`offline-play-next` /
//! `offline-play-prev` 换条，`offline-play-sub=k` 选字幕菜单第 k 项（0 是关）。

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use bili_api::download::entry_cid;
use bili_api::download::offline::{self, OfflineSubtitle, Step};
use bili_core::display_format;
use bili_core::download_plan::entry_quality_badge;
use bili_core::subtitle_track::SubtitleTrack;
use bili_domain::download as rules;
use bili_domain::play_queue::PlayRepeat;
use bili_domain::player::MediaSource;
use bili_store::download::LocalEntry;
use slint::{ComponentHandle, Image, Weak};
use tokio::runtime::Handle;
use virtual_list::{Config, Sizing};

use crate::covers::Covers;
use crate::player::LocalSource;
use crate::slots::SlotList;
use crate::{AppWindow, DetailFeed, OfflineRow};

/// 本地观看进度在宿主存储里的键（基线 `watchProgress` 箱：`cid → 毫秒`）。
pub const PROGRESS_KEY: &str = "offline.watch_progress";
/// 「音量均衡」与兜底（基线 `Pref.audioNormalization` / `fallbackNormalization`）。
const NORM_KEY: &str = "audioNormalization";
const NORM_FALLBACK_KEY: &str = "fallbackNormalization";

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    /// 离线视频列表（基线 `LocalIntroController.list`）。
    list: Vec<LocalEntry>,
    /// 当前在播的那一条；不在离线播放时为 `None`。
    index: Option<usize>,
    subtitles: Vec<OfflineSubtitle>,
    /// 每开一条加一：在途的字幕、封面据此认出自己是不是过期的。
    generation: u64,
    /// 每换一次列表加一：在途的列表封面据此认出自己是不是过期的。
    list_generation: u64,
    rows: Rc<SlotList<OfflineRow>>,
}

/// 「离线视频」一行的高度（同界面 `OfflineItem`）与可见区上下多摆的长度（#938）。
const ROW_HEIGHT: f32 = 112.0;
const OVERSCAN: f32 = 300.0;

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>) {
    let weak = app.as_weak();
    let rows: Rc<SlotList<OfflineRow>> = Rc::new(SlotList::new(
        Config {
            sizing: Sizing::Fixed(ROW_HEIGHT),
            ..Config::measured(ROW_HEIGHT, OVERSCAN)
        },
        1,
        |_| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<DetailFeed>().set_offline_extent(extent);
            }
        },
    ));
    let ui = app.global::<DetailFeed>();
    ui.set_offline_rows(rows.source());
    ui.set_offline_slots(rows.rows(0));
    ui.set_offline_spots(rows.spots(0));
    // 不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    {
        let list = rows.clone();
        ui.on_offline_arrange(move |view, fresh| list.arrange(&view, fresh));
    }
    ui.on_offline_pick(|i| {
        // 点当前这条不响应（基线 `if (isCurr) return`）。
        let current = with_state(|s| s.index).flatten();
        if let Ok(i) = usize::try_from(i)
            && current != Some(i)
        {
            play_index(i);
        }
    });
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        list: Vec::new(),
        index: None,
        subtitles: Vec::new(),
        generation: 0,
        list_generation: 0,
        rows,
    }));
}

/// 在详情页播放这一条（条目目录）。由 [`crate::nav::open_offline`] 调。
pub fn open(entry_dir: &Path) {
    // 上一条（返回栈里回来、或从别的离线条目再点进来）先记进度。
    save_progress();
    let completed = super::pages::completed_entries();
    let facts: Vec<_> = completed.iter().map(|e| e.info.facts()).collect();
    let order = offline::playlist(&facts);
    let list: Vec<LocalEntry> = order.into_iter().map(|i| completed[i].clone()).collect();
    let Some(index) = list.iter().position(|e| e.entry_dir == entry_dir) else {
        // 列表里没有（刚被删掉）：照基线只能打开已下完的条目。
        toast("这条缓存已不存在");
        return;
    };
    crate::detail::enter_offline();
    with_state(|s| {
        s.list = list;
        s.list_generation += 1;
        s.index = None;
    });
    show_rows();
    play_index(index);
}

/// 正在离线播放。
pub fn active() -> bool {
    with_state(|s| s.index.is_some()).unwrap_or(false)
}

/// 正在离线播放的那一条的 BV 号（发弹幕 #766 用：基线离线播放时顶栏照样能发）。
pub fn current_bvid() -> Option<String> {
    with_state(|s| Some(s.list.get(s.index?)?.info.bvid.clone()))
        .flatten()
        .filter(|b| !b.is_empty())
}

/// 离开详情页、改播网络视频：记进度、停播、退出离线模式。不在离线播放时
/// 什么也不做。
pub fn leave() {
    if !active() {
        return;
    }
    save_progress();
    with_state(|s| {
        s.index = None;
        s.generation += 1;
        s.subtitles.clear();
        s.list.clear();
        s.list_generation += 1;
        s.rows.clear();
        if let Some(app) = s.window.upgrade() {
            app.global::<DetailFeed>().set_offline(false);
        }
    });
    crate::player::stop();
    crate::episodes::schedule();
}

/// 播第 `i` 条（基线 `playIndex`：先记上一条的进度，再按这一条重开）。
fn play_index(i: usize) {
    save_progress();
    let Some((entry, generation)) = with_state(|s| {
        let entry = s.list.get(i)?.clone();
        s.index = Some(i);
        s.generation += 1;
        s.subtitles = offline::subtitles(&entry.entry_dir, &entry.info);
        Some((entry, s.generation))
    })
    .flatten() else {
        return;
    };
    let info = &entry.info;
    let facts = info.facts();
    let title = facts.show_title();
    let cid = entry_cid(info).unwrap_or(0);
    eprintln!("[offline] 播 {} cid={cid}", entry.entry_dir.display());

    // 详情页：标题、竖屏、封面、列表高亮。
    with_state(|s| {
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let ui = app.global::<DetailFeed>();
        ui.set_title(title.as_str().into());
        ui.set_vertical(info.page_data.as_ref().is_some_and(|p| p.is_vertical()));
        ui.set_duration(duration_text(info.total_time_milli).into());
        ui.set_cover(Image::default());
        ui.set_offline_current(i32::try_from(i).unwrap_or(-1));
        if let Some(src) = cover_src(&entry) {
            let covers = s.covers.clone();
            s.rt.spawn(async move {
                if let Some(px) = load(&covers, src).await {
                    let _ = slint::invoke_from_event_loop(move || {
                        with_state(|s| {
                            if s.generation == generation
                                && let Some(app) = s.window.upgrade()
                            {
                                app.global::<DetailFeed>().set_cover(Image::from_rgba8(px));
                            }
                        });
                    });
                }
            });
        }
    });

    // 播放器：本地文件、续播位置、音量均衡。
    let media = offline::media(&entry.entry_dir, info);
    let has_audio = media.audio.is_some();
    let source = match media.audio {
        Some(audio) => MediaSource::Dash {
            video: path_string(&media.video).into(),
            audio: path_string(&audio).into(),
        },
        None => MediaSource::Segments(vec![path_string(&media.video).into()]),
    };
    let saved = progress_map().get(&cid.to_string()).copied();
    let start = offline::start_ms(saved, info.total_time_milli);
    crate::player::play_local(LocalSource {
        title: title.clone(),
        cid,
        media: source,
        quality: info.prefered_video_quality,
        start_ms: (start > 0).then_some(start),
        audio_filter: if has_audio { audio_filter(info) } else { None },
    });
    // 播放器开播时停掉了上一条的弹幕与片段，这里按本地数据重开。
    crate::danmaku::open_local(cid, entry.entry_dir.join(rules::DANMAKU_NAME));
    crate::sponsor::open_local(
        &info.bvid,
        cid,
        Some(info.total_time_milli),
        &offline::skip_segments(info),
    );
    let titles: Vec<String> =
        with_state(|s| s.subtitles.iter().map(|x| x.title.clone()).collect()).unwrap_or_default();
    crate::player::set_subtitles(&titles);
    crate::episodes::schedule();
}

/// 音量均衡（基线 `audioFilterExtras`：只在 Android 上、设置不是禁用时）。
fn audio_filter(info: &bili_store::download::EntryInfo) -> Option<String> {
    if !cfg!(target_os = "android") {
        return None;
    }
    let settings = crate::store::current_settings();
    bili_core::playback::audio_normalization_filter(
        &settings.string(NORM_KEY),
        &settings.string(NORM_FALLBACK_KEY),
        offline::volume(info).as_ref(),
    )
}

/// 记下当前这条的进度（基线 `cacheLocalProgress`）。
fn save_progress() {
    let Some((cid, total)) = with_state(|s| {
        let e = s.list.get(s.index?)?;
        Some((entry_cid(&e.info)?, e.info.total_time_milli))
    })
    .flatten() else {
        return;
    };
    let Some((position, ended)) = crate::player::local_progress() else {
        return;
    };
    let played = (position > 0).then_some(position);
    let Some(ms) = offline::progress_to_save(ended, played, total) else {
        return;
    };
    let Some(store) = super::store() else { return };
    let mut map = progress_map();
    map.insert(cid.to_string(), ms);
    store.set(PROGRESS_KEY, &map);
}

fn progress_map() -> HashMap<String, i64> {
    super::store()
        .and_then(|st| st.get::<HashMap<String, i64>>(PROGRESS_KEY))
        .unwrap_or_default()
}

/// 播放器的「重试」：按当前这条重开。
pub fn reopen() {
    if let Some(i) = with_state(|s| s.index).flatten() {
        play_index(i);
    }
}

/// 从头重播（单个循环；列表循环只有一条时）。
pub fn replay() {
    reopen_from_start();
}

fn reopen_from_start() {
    crate::player::seek_to_ms(0);
    crate::player::resume();
}

/// 下一条（基线 `LocalIntroController.nextPlay`）。返回是否换了。
pub fn next(manual: bool) -> bool {
    let Some((index, len)) = with_state(|s| Some((s.index?, s.list.len()))).flatten() else {
        return false;
    };
    let step = offline::next(
        index,
        len,
        crate::play_all::repeat() == PlayRepeat::ListCycle,
    );
    apply(step, manual, "已经是最后一集了")
}

/// 上一条（基线 `prevPlay`）。
pub fn prev(manual: bool) -> bool {
    let Some(index) = with_state(|s| s.index).flatten() else {
        return false;
    };
    apply(offline::prev(index), manual, "已经是第一集了")
}

fn apply(step: Step, manual: bool, edge: &str) -> bool {
    match step {
        Step::Play(i) => play_index(i),
        Step::Replay => reopen_from_start(),
        Step::Stay => {
            if manual {
                toast(edge);
            }
            return false;
        }
    }
    true
}

/// 底栏的上一集 / 下一集按钮能不能点（离线播放时）：`(上一条, 下一条)`。
pub fn neighbors() -> Option<(bool, bool)> {
    with_state(|s| {
        let index = s.index?;
        let list_cycle = crate::play_all::repeat() == PlayRepeat::ListCycle;
        Some((
            offline::prev(index) != Step::Stay,
            offline::next(index, s.list.len(), list_cycle) != Step::Stay,
        ))
    })
    .flatten()
}

/// 字幕菜单选了第 `i` 项（0 是关，基线 `setSubtitle`）。
pub fn select_subtitle(i: i32) {
    let Some(job) = with_state(|s| {
        let sub = usize::try_from(i)
            .ok()
            .and_then(|i| i.checked_sub(1))
            .and_then(|k| s.subtitles.get(k))
            .cloned();
        Some((s.generation, s.rt.clone(), sub))
    })
    .flatten() else {
        return;
    };
    let (generation, rt, sub) = job;
    let Some(sub) = sub else {
        crate::player::show_subtitle(0, None);
        return;
    };
    rt.spawn(async move {
        // 字幕自己画（#889）：读出条目、建好时间轴再交回 UI 线程。
        let track = std::fs::read_to_string(&sub.path)
            .map_err(|e| e.to_string())
            .and_then(|raw| offline::subtitle_cues(&raw))
            .map(|cues| Arc::new(SubtitleTrack::new(&cues)));
        let _ = slint::invoke_from_event_loop(move || {
            if with_state(|s| s.generation) != Some(generation) {
                return;
            }
            match track {
                Ok(track) => crate::player::show_subtitle(i, Some(track)),
                Err(e) => eprintln!("[offline] 读字幕失败（{}）：{e}", sub.path.display()),
            }
        });
    });
}

/// 「离线视频」标签页的各行（基线 `LocalIntroPanel._buildItem`）。
fn show_rows() {
    with_state(|s| {
        let rows: Vec<OfflineRow> = s
            .list
            .iter()
            .map(|e| {
                let info = &e.info;
                let facts = info.facts();
                // 第二行：分 P 名（与标题不同时）或番剧的单集标题。
                let part = info
                    .page_data
                    .as_ref()
                    .and_then(|p| p.part.clone())
                    .filter(|p| *p != info.title)
                    .or_else(|| info.ep.as_ref().and_then(|ep| ep.show_title.clone()))
                    .unwrap_or_default();
                OfflineRow {
                    title: info.title.as_str().into(),
                    part: part.into(),
                    single_line: facts.ep.is_some(),
                    owner: info.owner_name.clone().unwrap_or_default().into(),
                    duration: duration_text(info.total_time_milli).into(),
                    badge: entry_quality_badge(info.video_quality, &info.quality_pithy_description)
                        .into(),
                    cover: Image::default(),
                }
            })
            .collect();
        s.rows.set_vec(rows);
        let generation = s.list_generation;
        for (i, e) in s.list.iter().enumerate() {
            let Some(src) = cover_src(e) else { continue };
            let covers = s.covers.clone();
            s.rt.spawn(async move {
                if let Some(px) = load(&covers, src).await {
                    let _ = slint::invoke_from_event_loop(move || {
                        with_state(|s| {
                            if s.list_generation != generation {
                                return;
                            }
                            if let Some(mut row) = s.rows.row_data(i) {
                                row.cover = Image::from_rgba8(px);
                                s.rows.set_row_data(i, row);
                            }
                        });
                    });
                }
            });
        }
    });
}

fn toast(text: &str) {
    if let Some(app) = with_state(|s| s.window.upgrade()).flatten() {
        crate::toast::show(&app, text, false);
    }
}

fn duration_text(total_ms: i64) -> String {
    let secs = total_ms / 1000;
    if secs == 0 {
        String::new()
    } else {
        display_format::duration(secs)
    }
}

enum CoverSrc {
    Url(String),
    File(PathBuf),
}

/// 条目目录里有 `cover.jpg` 就用本地封面，否则用网络封面（基线同）。
fn cover_src(e: &LocalEntry) -> Option<CoverSrc> {
    let local = e.entry_dir.join(rules::COVER_NAME);
    if local.is_file() {
        return Some(CoverSrc::File(local));
    }
    let url = &e.info.cover;
    (!url.is_empty()).then(|| {
        CoverSrc::Url(bili_core::image_url::thumbnail(
            url,
            bili_core::image_url::DEFAULT_QUALITY,
        ))
    })
}

async fn load(covers: &Covers, src: CoverSrc) -> Option<crate::covers::Pixels> {
    match src {
        CoverSrc::Url(url) => covers.load(&url).await,
        CoverSrc::File(path) => covers.load_local(path).await,
    }
}

fn path_string(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// 调试动作（见模块文档）。认得返回真。
pub fn debug_run(rest: &str) -> bool {
    if let Some(n) = rest.strip_prefix("-play=") {
        let Ok(n) = n.parse::<usize>() else {
            return true;
        };
        let completed = super::pages::completed_entries();
        let facts: Vec<_> = completed.iter().map(|e| e.info.facts()).collect();
        match offline::playlist(&facts).get(n) {
            Some(&i) => crate::nav::open_offline(&completed[i].entry_dir),
            None => eprintln!("[offline] 离线列表只有 {} 条", completed.len()),
        }
    } else if rest == "-play-next" {
        next(true);
    } else if rest == "-play-prev" {
        prev(true);
    } else if let Some(k) = rest.strip_prefix("-play-sub=") {
        if let Ok(k) = k.parse() {
            select_subtitle(k);
        }
    } else {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::duration_text;

    #[test]
    fn duration_is_empty_when_unknown() {
        assert_eq!(duration_text(0), "");
        assert_eq!(duration_text(999), "");
        assert!(!duration_text(61_000).is_empty());
    }
}
