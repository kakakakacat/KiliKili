//! 音频页（#653，EPIC #357 模块 11）：播放页、播放控制、播放列表与排序。
//!
//! 照基线 `v0.1.0:lib/pages/audio/{view,controller,volume_button}.dart`。分工：
//!
//! - 列表翻页、排序、上一首 / 下一首 / 下一分 P、点选、删除、播完怎么办：
//!   `bili_domain::audio_queue::AudioQueue`（#646）；
//! - 取列表 / 取流：`bili_api::audio`（gRPC，`Accounts.main`）；音质偏好
//!   `bili_core::prefs::audio_quality`；发布时间 / 计数 / 时长的写法
//!   `bili_core::display_format`；
//! - 播放：[`crate::player::audio_out`]（另开一个只出声的 mpv）；
//! - 空降助手复用 [`crate::sponsor`]（只自动跳过与进度条色块）、定时关闭复用
//!   [`crate::player::shutdown`]。
//!
//! 宿主这里只做状态绑定与平台调用：开播放器、读写设置、贴图、提示。
//!
//! 与基线的已知差异（写进 PR）：
//!
//! - 音量最高 100%（基线可到「最高音量」设置的 300%，>100% 走 af 增益加限幅；
//!   Slint 的视频播放器同样还没有），也没有响度均衡；
//! - 播放列表顶部「加载前面的」支持下拉，桌面也可用按钮；
//! - 顶栏没有「片段信息」与「更多」（举报要内置网页 #661，播放信息另做）；
//! - 系统媒体控制、后台播放随 #448 / #449。
//!
//! 点赞 / 投币 / 收藏 / 三连、评论、分享与看 MV（#654）在 [`actions`]。各处
//! 入口（#654）：视频页播放器顶栏「听音频」（[`listen_from_detail`]）、动态音频卡
//! 与收藏夹音频条目（[`open_audio_card`]）、空间投稿音频（[`open_member_audio`]）。

mod actions;

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::audio::{AudioDetail, AudioPlayback, AudioPlaylist};
use bili_domain::audio_action::{self, AudioActions};
use bili_domain::audio_queue::{
    self, AudioCompletion, AudioListOrder, AudioOpenArgs, AudioPageLoad, AudioQueue, AudioStart,
    AudioSwitch,
};
use bili_domain::play_queue::PlayRepeat;
use bili_domain::player::{PlaybackEvent, PlaybackState};
use bili_domain::session::Stamped;
use slint::{ComponentHandle, Image, SharedString};

use crate::covers::Covers;
use crate::player::audio_out::{self, AudioOut};
use crate::session::Session;
use crate::slots::SlotList;
use crate::store::Store;
use crate::{AppWindow, Audio, AudioRow};

/// 音频页的页号。
pub const AUDIO_PAGE: i32 = 100;

/// 「播放顺序」的设置键（基线 `SettingBoxKey.audioPlayMode`，存下标）。
const KEY_PLAY_MODE: &str = "audioPlayMode";
/// 桌面音量（基线 `SettingBoxKey.desktopVolume`，0–最高音量，1 是 100%）。
const KEY_VOLUME: &str = "desktopVolume";
/// 播放列表一行的高（`audio_page.slint` 的 `ListRow`，基线 `initialScrollOffset` 也按 45 算）。
const LIST_ROW_HEIGHT: f32 = 45.0;
/// 可见区上下各多摆多远（#938）。
const LIST_OVERSCAN: f32 = 300.0;

struct State {
    app: slint::Weak<AppWindow>,
    rt: tokio::runtime::Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    store: Rc<Store>,
    /// 打开一次音频页加一；在途的请求按它认领。
    generation: u64,
    /// 取流请求的序号：连点下一首时只认最后一次。
    play_request: u64,
    queue: Option<AudioQueue>,
    out: Option<AudioOut>,
    /// 页面上显示的那一条（基线 `audioItem`：切到下一分 P 时不变）。
    shown: Option<AudioDetail>,
    /// 进页面时定下的音质（基线 `cacheAudioQa`）。
    quality: i64,
    /// 起播位置（只用一次，基线 `_start`）。
    start_ms: Option<u64>,
    position_ms: u64,
    duration_ms: u64,
    playing: bool,
    ended: bool,
    /// 用户拖进度条时不让播放器的位置覆盖界面（基线 `isDragging`）。
    dragging: bool,
    speed: f64,
    /// 0–1（基线 `desktopVolume`，这里不超过 1）。
    volume: f32,
    /// 静音前的音量（基线 `_lastVolume`）。
    last_volume: Option<f32>,
    repeat: PlayRepeat,
    /// 列表在翻页的方向（避免同一页连发）。
    loading_prev: bool,
    loading_next: bool,
    /// 播放列表里展开着的多 P 条目（按条目下标）。
    expanded: HashSet<usize>,
    /// 播放列表的行，界面只实例化可见区附近的几行（#938）。
    list_rows: Rc<SlotList<AudioRow>>,
    /// 当前在前台（页号是 [`AUDIO_PAGE`]）。
    visible: bool,
    /// 点赞、投币的状态与计数（#654）。
    actions: AudioActions,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|cell| cell.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn install(
    app: &AppWindow,
    rt: tokio::runtime::Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    store: Rc<Store>,
) {
    let weak = app.as_weak();
    let list_rows = Rc::new(SlotList::new(
        virtual_list::Config {
            sizing: virtual_list::Sizing::Fixed(LIST_ROW_HEIGHT),
            lanes: 1,
            spacing: 0.,
            cross_spacing: 0.,
            overscan: LIST_OVERSCAN,
        },
        1,
        |_| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<Audio>().set_slot_extent(extent);
            }
        },
    ));
    {
        let g = app.global::<Audio>();
        g.set_rows(list_rows.source());
        g.set_slots(list_rows.rows(0));
        g.set_spots(list_rows.spots(0));
        // 不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
        let list = list_rows.clone();
        g.on_arrange(move |view, fresh| list.arrange(&view, fresh));
    }
    STATE.with(|cell| {
        *cell.borrow_mut() = Some(State {
            app: app.as_weak(),
            rt,
            covers,
            session,
            store,
            generation: 0,
            play_request: 0,
            queue: None,
            out: None,
            shown: None,
            quality: 0,
            start_ms: None,
            position_ms: 0,
            duration_ms: 0,
            playing: false,
            ended: false,
            dragging: false,
            speed: 1.0,
            volume: 1.0,
            last_volume: None,
            repeat: audio_queue::DEFAULT_AUDIO_REPEAT,
            loading_prev: false,
            loading_next: false,
            expanded: HashSet::new(),
            list_rows,
            visible: false,
            actions: AudioActions::default(),
        });
    });
    let g = app.global::<Audio>();
    g.set_desktop(!cfg!(any(target_os = "android", target_os = "ios")));
    g.set_speed_min(f32_of(audio_queue::AUDIO_SPEED_MIN));
    g.set_speed_max(f32_of(audio_queue::AUDIO_SPEED_MAX));
    actions::install(app);
    g.on_toggle_play(toggle_play);
    g.on_prev(|| switch_by(|q, ready| q.play_prev(ready)));
    g.on_next(|| switch_by(|q, ready| q.play_next(false, ready)));
    g.on_drag(|f| {
        with_state(|s| {
            s.dragging = true;
            let ms = fraction_ms(s.duration_ms, f);
            show_position(s, ms);
        });
    });
    g.on_seek(seek_fraction);
    g.on_open_list(open_list);
    g.on_close_list(|| show_list(false));
    g.on_pick(pick_row);
    g.on_remove(remove_row);
    g.on_load_prev(|| load_page(AudioPageLoad::Prev));
    g.on_load_next(|| load_page(AudioPageLoad::Next));
    g.on_set_order(set_order);
    g.on_set_repeat(set_repeat);
    g.on_speed_changed(|v| {
        // 拖动中只改显示（基线 `onChanged`），松手才下发（`onChangeEnd`）。
        if let Some(app) = with_state(|s| s.app.upgrade()).flatten() {
            let v = audio_queue::snap_audio_speed(f64::from(v));
            app.global::<Audio>().set_speed(f32_of(v));
        }
    });
    g.on_speed_done(|v| set_speed(f64::from(v)));
    g.on_set_volume(|v| set_volume(v, true));
    g.on_volume_done(save_volume);
    g.on_toggle_mute(toggle_mute);
    g.on_open_owner(open_owner);
    g.on_copy_oid(|| {
        let Some((app, oid)) = with_state(|s| {
            let oid = s.shown.as_ref()?.arc.displayed_oid.clone();
            Some((s.app.upgrade()?, oid))
        })
        .flatten() else {
            return;
        };
        crate::share::copy_text(&app, &oid, "已复制");
    });
}

fn f32_of(v: f64) -> f32 {
    #[allow(clippy::cast_possible_truncation)] // 倍速、比例都很小
    let v = v as f32;
    v
}

/// 打开音频页（基线 `AudioPage.toAudioPage`）。`start_ms` 是起播位置（从视频
/// 页带来，基线 `start`）。
pub fn open(args: AudioOpenArgs, start_ms: Option<u64>) {
    let Some(app) = with_state(|s| s.app.upgrade()).flatten() else {
        return;
    };
    close();
    let (queue, start) = AudioQueue::open(args);
    with_state(|s| {
        s.generation += 1;
        let settings = s.store.settings();
        // 基线进页面时按是否 Wi-Fi 取一次；桌面恒按 Wi-Fi（同视频播放器）。
        s.quality = bili_core::prefs::audio_quality(&settings, false);
        s.repeat = PlayRepeat::from_index(settings.int(KEY_PLAY_MODE));
        s.volume = volume_of(settings.double(KEY_VOLUME));
        s.last_volume = None;
        s.speed = 1.0;
        s.start_ms = start_ms;
        s.queue = Some(queue);
        s.expanded.clear();
        reset_ui(s, &app);
    });
    crate::nav::open_page(AUDIO_PAGE);
    load_page(AudioPageLoad::Init);
    match start {
        AudioStart::Direct { url } => {
            query_sponsor();
            with_state(|s| open_media(s, url, true));
        }
        AudioStart::FetchPlayUrl => fetch_play_url(None),
    }
}

/// 视频页播放器顶栏「听音频」（#654，基线 `VideoDetailController.toAudioPage`）：
/// 按播放全部 / 合集 / UP 主投稿列出，从视频当前位置起播。
pub fn listen_from_detail() {
    let Some(target) = crate::detail::share_target() else {
        return;
    };
    let Some(ep) = crate::detail::episode_context() else {
        return;
    };
    let start_ms = crate::player::position_ms(&target.bvid);
    let args = audio_action::from_video(
        target.aid,
        ep.current_cid,
        crate::detail::season_id(),
        crate::play_all::media_list(),
    );
    open(args, start_ms);
}

/// 动态音频卡、收藏夹里的音频条目（#654）。
pub fn open_audio_card(oid: Option<i64>) {
    match oid {
        Some(oid) => open(audio_action::audio_card(oid), None),
        None => toast("没有音频 id"),
    }
}

/// UP 主空间的投稿音频（#654）：点一条，或「播放全部」点第一条。
pub fn open_member_audio(uid: Option<i64>, oid: Option<i64>) {
    match oid {
        Some(oid) => open(audio_action::member_space(uid, oid), None),
        None => toast("没有音频 id"),
    }
}

/// 设置里的音量（0–最高音量）→ 这里的 0–1。
fn volume_of(stored: f64) -> f32 {
    f32_of(stored.clamp(0.0, 1.0))
}

fn reset_ui(s: &mut State, app: &AppWindow) {
    s.shown = None;
    s.position_ms = 0;
    s.duration_ms = 0;
    s.playing = false;
    s.ended = false;
    s.dragging = false;
    s.loading_prev = false;
    s.loading_next = false;
    let g = app.global::<Audio>();
    g.set_has_item(false);
    g.set_has_player(false);
    g.set_playing(false);
    g.set_progress(0.0);
    g.set_position_text(SharedString::new());
    g.set_duration_text(SharedString::new());
    g.set_cover(Image::default());
    g.set_owner_avatar(Image::default());
    g.set_saved_list_y(1.0);
    g.set_list_open(false);
    g.set_settings_open(false);
    g.set_order(i32::try_from(AudioListOrder::default().index()).unwrap_or(1));
    g.set_repeat(i32::try_from(s.repeat.index()).unwrap_or(1));
    g.set_speed(f32_of(s.speed));
    g.set_volume(s.volume);
    g.set_sponsor(s.queue.as_ref().is_some_and(AudioQueue::is_ugc));
    s.list_rows.clear();
    actions::reset_ui(app);
}

/// 关掉音频页（从音频页返回、回首页）：停播、销毁播放器，定时关闭复位（基线
/// `onClose` 里 `shutdownTimerService.reset()`）。
pub fn close() {
    let had = with_state(|s| {
        s.generation += 1;
        s.play_request += 1;
        s.queue = None;
        s.shown = None;
        s.visible = false;
        s.out.take().is_some()
    })
    .unwrap_or(false);
    if had {
        crate::sponsor::close();
        crate::player::shutdown::reset();
    }
}

/// 换页时 `nav` 调（页号是 `p`）。
///
/// 基线点 UP 主、看 MV 时才暂停，其余页面压上来声音照放；这里另外在打开视频
/// 详情页、直播间时暂停，免得两个播放器一起出声。回到音频页时重查空降片段
/// （别的播放器换片时会清掉它们）。
pub fn page_shown(p: i32) {
    let back = with_state(|s| {
        let was = s.visible;
        s.visible = p == AUDIO_PAGE && s.out.is_some();
        s.visible && !was
    })
    .unwrap_or(false);
    if p == crate::nav::VIDEO_PAGE || p == crate::live_room::LIVE_ROOM_PAGE {
        pause();
    }
    if back {
        query_sponsor();
    }
    actions::page_shown(p);
}

/// 此刻是否在播（定时关闭到点时问）。
pub fn is_playing() -> bool {
    with_state(|s| s.out.is_some() && s.playing && !s.ended).unwrap_or(false)
}

/// 暂停（定时关闭、进 UP 主空间、开视频）。没在播时什么也不做。
pub fn pause() {
    with_state(|s| {
        if s.playing
            && let Some(out) = s.out.as_mut()
        {
            out.pause();
        }
    });
}

/// 空降助手的跳过：音频页在前台时落到这里，返回 `true`。
pub fn seek_to_ms(position_ms: u64) -> bool {
    with_state(|s| {
        if !s.visible {
            return false;
        }
        let Some(out) = s.out.as_mut() else {
            return false;
        };
        out.seek(position_ms);
        true
    })
    .unwrap_or(false)
}

// ------------------------------------------------------------------ 列表

fn load_page(load: AudioPageLoad) {
    let Some(job) = with_state(|s| {
        let query = s.queue.as_ref()?.query(load)?;
        match load {
            AudioPageLoad::Prev if s.loading_prev => return None,
            AudioPageLoad::Prev => {
                s.loading_prev = true;
                s.app.upgrade()?.global::<Audio>().set_loading_prev(true);
            }
            AudioPageLoad::Next if s.loading_next => return None,
            AudioPageLoad::Next => s.loading_next = true,
            AudioPageLoad::Init => {}
        }
        Some((s.generation, query, s.rt.clone(), s.session.clone()))
    })
    .flatten() else {
        return;
    };
    let (generation, query, rt, session) = job;
    rt.spawn(async move {
        let anon = session.get().await;
        let ctx = session.grpc_context(&anon);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result = bili_api::audio::playlist(&transport, &ctx, query.into())
            .await
            .map_err(|e| e.to_string());
        let _ = slint::invoke_from_event_loop(move || list_loaded(generation, load, result));
    });
}

fn list_loaded(generation: u64, load: AudioPageLoad, result: Result<AudioPlaylist, String>) {
    let error = with_state(|s| {
        if s.generation != generation {
            return None;
        }
        match load {
            AudioPageLoad::Prev => {
                s.loading_prev = false;
                if let Some(app) = s.app.upgrade() {
                    app.global::<Audio>().set_loading_prev(false);
                }
            }
            AudioPageLoad::Next => s.loading_next = false,
            AudioPageLoad::Init => {}
        }
        let page = match result {
            Ok(page) => page,
            Err(e) => return Some(e),
        };
        let queue = s.queue.as_mut()?;
        let before = queue.items().len();
        let changed = queue.apply(load, page);
        let added = queue.items().len().saturating_sub(before);
        if load == AudioPageLoad::Init && changed {
            // 基线首次定位到当前条目时刷新页面上的条目信息。
            let index = queue.index()?;
            s.expanded = HashSet::from([index]);
            let detail = queue.items().get(index).cloned();
            if let Some(detail) = detail {
                show_item(s, detail);
            }
        } else if load == AudioPageLoad::Prev && changed {
            // 往前插了一页，展开的下标跟着后移。
            s.expanded = s.expanded.iter().map(|i| i + added).collect();
        }
        show_rows(s);
        None
    })
    .flatten();
    if let Some(e) = error {
        toast(&e);
    }
}

/// 把条目信息摆上页面（基线 `_updateCurrItem`）。
fn show_item(s: &mut State, detail: AudioDetail) {
    let Some(app) = s.app.upgrade() else { return };
    let g = app.global::<Audio>();
    let now = chrono::Utc::now().timestamp();
    let offset = i64::from(chrono::Local::now().offset().local_minus_utc());
    g.set_has_item(true);
    g.set_title(detail.arc.title.as_str().into());
    g.set_has_owner(detail.owner.has_name);
    g.set_owner_name(detail.owner.name.as_str().into());
    g.set_has_avatar(detail.owner.has_avatar);
    g.set_stats_text(
        format!(
            " {}   {}   ",
            bili_core::display_format::count(i64::from(detail.stat.view)),
            bili_core::display_format::relative_date_long(detail.arc.publish, now, offset),
        )
        .into(),
    );
    g.set_displayed_oid(detail.arc.displayed_oid.as_str().into());
    g.set_has_desc(detail.has_desc);
    g.set_desc(detail.arc.desc.as_str().into());
    actions::show(s, &detail);
    let cover = bili_core::image_url::http_to_https(&detail.arc.cover);
    let avatar = detail.owner.avatar.clone();
    s.shown = Some(detail);
    load_image(s, cover, true);
    if s.shown.as_ref().is_some_and(|d| d.owner.has_avatar) {
        load_image(s, avatar, false);
    }
}

fn load_image(s: &State, url: String, cover: bool) {
    if url.is_empty() {
        return;
    }
    let paint = move |px: crate::covers::Pixels| {
        with_state(|s| {
            let Some(app) = s.app.upgrade() else { return };
            let g = app.global::<Audio>();
            let image = Image::from_rgba8(px);
            if cover {
                g.set_cover(image);
            } else {
                g.set_owner_avatar(image);
            }
        });
    };
    if let Some(px) = s.covers.cached(&url) {
        // 贴图要再借一次 STATE，推到下一轮。
        slint::Timer::single_shot(std::time::Duration::ZERO, move || paint(px));
        return;
    }
    let generation = s.generation;
    let covers = s.covers.clone();
    s.rt.spawn(async move {
        if let Some(px) = covers.load(&url).await {
            let _ = slint::invoke_from_event_loop(move || {
                if with_state(|s| s.generation) == Some(generation) {
                    paint(px);
                }
            });
        }
    });
}

/// 播放列表的行：多 P 条目展开时在它下面接各分 P。
fn rows(s: &State) -> Vec<AudioRow> {
    let Some(queue) = s.queue.as_ref() else {
        return Vec::new();
    };
    let current = queue.index();
    let sub_id = queue.current().sub_id.first().copied();
    let mut rows = Vec::new();
    for (i, item) in queue.items().iter().enumerate() {
        let is_current = Some(i) == current;
        let multi = item.parts.len() > 1;
        let expanded = multi && s.expanded.contains(&i);
        rows.push(AudioRow {
            title: item.arc.title.as_str().into(),
            index: i32::try_from(i).unwrap_or(0),
            part: -1,
            current: is_current,
            multi,
            expanded,
        });
        if expanded {
            for (j, part) in item.parts.iter().enumerate() {
                rows.push(AudioRow {
                    title: part.title.as_str().into(),
                    index: i32::try_from(i).unwrap_or(0),
                    part: i32::try_from(j).unwrap_or(0),
                    current: Some(part.sub_id) == sub_id,
                    multi: false,
                    expanded: false,
                });
            }
        }
    }
    rows
}

fn show_rows(s: &State) {
    let Some(app) = s.app.upgrade() else { return };
    let g = app.global::<Audio>();
    let rows = rows(s);
    if rows.len() == s.list_rows.row_count() {
        // 行数没变（换了当前播放的一条）：只改变了的行，槽位不用重建。
        for (i, row) in rows.into_iter().enumerate() {
            if s.list_rows.row_data(i).as_ref() != Some(&row) {
                s.list_rows.set_row_data(i, row);
            }
        }
    } else {
        s.list_rows.set_vec(rows);
    }
    g.set_reach_start(s.queue.as_ref().is_none_or(AudioQueue::reach_start));
    g.set_loading_prev(s.loading_prev);
    g.set_reach_end(s.queue.as_ref().is_none_or(AudioQueue::reach_end));
}

/// 打开播放列表（基线 `_showPlaylist`：列表还没取到时不开），滚到当前项。
fn open_list() {
    with_state(|s| {
        let Some(index) = s.queue.as_ref().and_then(AudioQueue::index) else {
            return;
        };
        let Some(app) = s.app.upgrade() else { return };
        show_rows(s);
        let g = app.global::<Audio>();
        // 基线 `initialScrollOffset: 45.0 * index`（按条目数算，不管展开）。
        g.set_list_scroll(i32::try_from(index).unwrap_or(0));
        g.set_list_open(true);
    });
}

fn show_list(open: bool) {
    with_state(|s| {
        if let Some(app) = s.app.upgrade() {
            app.global::<Audio>().set_list_open(open);
        }
    });
}

/// 点了播放列表第 `row` 行。
fn pick_row(row: i32) {
    let Some(picked) = with_state(|s| {
        let r = rows(s).into_iter().nth(usize::try_from(row).ok()?)?;
        let index = usize::try_from(r.index).ok()?;
        if r.multi {
            // 多 P 条目的标题行：展开 / 收起（基线 `ExpansionTile`）。
            if !s.expanded.remove(&index) {
                s.expanded.insert(index);
            }
            show_rows(s);
            return Some(None);
        }
        if r.current {
            // 点当前这一条 / 这一 P：只关面板。
            return Some(Some(None));
        }
        let sub_id = if r.part >= 0 {
            let part = s
                .queue
                .as_ref()?
                .items()
                .get(index)?
                .parts
                .get(usize::try_from(r.part).ok()?)?;
            Some(vec![part.sub_id])
        } else {
            None
        };
        Some(Some(Some((index, sub_id))))
    })
    .flatten() else {
        return;
    };
    // `None`：只是展开 / 收起；`Some(None)`：点了当前项。
    let Some(target) = picked else { return };
    show_list(false);
    if let Some((index, sub_id)) = target {
        switch_by(move |q, _| q.play_index(index, sub_id));
    }
}

/// 点了第 `row` 行的「×」（只有不是当前项的条目行有）。
fn remove_row(row: i32) {
    with_state(|s| {
        let Some(r) = rows(s)
            .into_iter()
            .nth(usize::try_from(row).unwrap_or(usize::MAX))
        else {
            return;
        };
        let Ok(index) = usize::try_from(r.index) else {
            return;
        };
        if r.part >= 0 {
            return;
        }
        let Some(queue) = s.queue.as_mut() else {
            return;
        };
        if queue.remove(index) {
            // 展开集合按下标记，拿掉一项后后面的前移。
            s.expanded = s
                .expanded
                .iter()
                .filter(|i| **i != index)
                .map(|i| if *i > index { i - 1 } else { *i })
                .collect();
            show_rows(s);
        }
    });
}

/// 排序菜单选了第 `i` 项（基线 `onChangeOrder`：变了才按当前条目重拉）。
fn set_order(i: i32) {
    let Some(order) = usize::try_from(i).ok().and_then(AudioListOrder::from_index) else {
        return;
    };
    let changed = with_state(|s| {
        if let Some(app) = s.app.upgrade() {
            app.global::<Audio>().set_order(i);
        }
        s.queue.as_mut().is_some_and(|q| q.set_order(order))
    })
    .unwrap_or(false);
    if changed {
        load_page(AudioPageLoad::Init);
    }
}

// ------------------------------------------------------------------ 播放

/// 按队列的切换规则换一条，成功就取流。
fn switch_by(f: impl FnOnce(&mut AudioQueue, bool) -> Option<AudioSwitch>) {
    let switch = with_state(|s| {
        let ready = s.out.is_some();
        f(s.queue.as_mut()?, ready)
    })
    .flatten();
    if let Some(switch) = switch {
        apply_switch(switch);
    }
}

fn apply_switch(switch: AudioSwitch) {
    if switch.load_next {
        load_page(AudioPageLoad::Next);
    }
    fetch_play_url(switch.index);
}

/// 查空降片段（基线 `_querySponsorBlock`：只有视频音频，开关在空降助手里判）。
fn query_sponsor() {
    let target = with_state(|s| s.queue.as_ref()?.sponsor_target()).flatten();
    if let Some((aid, cid)) = target
        && let Some(bvid) = bili_protocol::bvid::av_to_bv(aid)
    {
        crate::sponsor::open(&bvid, cid, None);
    }
}

/// 取当前条目的流（基线 `_queryPlayUrl`）。`index` 是切到的列表下标：取流
/// 成功后才把页面上的条目信息换成它（基线 `playIndex` 的 `then`）。
fn fetch_play_url(index: Option<usize>) {
    query_sponsor();
    let Some(job) = with_state(|s| {
        let item = s.queue.as_ref()?.current().clone();
        s.play_request += 1;
        let settings = s.store.settings();
        Some((
            s.generation,
            s.play_request,
            item,
            s.quality,
            settings.string("CDNService"),
            settings.bool("disableAudioCDN"),
            s.rt.clone(),
            s.session.clone(),
        ))
    })
    .flatten() else {
        return;
    };
    let (generation, request, item, quality, cdn, disable_cdn, rt, session) = job;
    rt.spawn(async move {
        let anon = session.get().await;
        let ctx = session.grpc_context(&anon);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result =
            bili_api::audio::play_url(&transport, &ctx, item.into(), quality, &cdn, disable_cdn)
                .await
                .map_err(|e| e.to_string());
        let _ = slint::invoke_from_event_loop(move || {
            played(generation, request, index, result);
        });
    });
}

fn played(
    generation: u64,
    request: u64,
    index: Option<usize>,
    result: Result<AudioPlayback, String>,
) {
    let error = with_state(|s| {
        if s.generation != generation || s.play_request != request {
            return None;
        }
        let playback = match result {
            Ok(p) => p,
            Err(e) => return Some(e),
        };
        if let Some(url) = playback.url {
            s.position_ms = 0;
            open_media(s, url, false);
        }
        if let Some(i) = index
            && let Some(detail) = s.queue.as_ref().and_then(|q| q.items().get(i).cloned())
        {
            show_item(s, detail);
            show_rows(s);
        }
        None
    })
    .flatten();
    if let Some(e) = error {
        toast(&e);
    }
}

/// 开播放器（第一次时建）并播 `url`。
fn open_media(s: &mut State, url: String, direct: bool) {
    let settings = s.store.settings();
    if s.out.is_none() {
        let options = bili_core::prefs::mpv_init_options(&settings, cfg!(target_os = "android"));
        match AudioOut::new(s.volume * 100.0, &options) {
            Ok(out) => s.out = Some(out),
            Err(e) => {
                let text = format!("音频播放器初始化失败：{e}");
                eprintln!("[audio] {text}");
                if let Some(app) = s.app.upgrade() {
                    crate::toast::show(&app, &text, false);
                }
                return;
            }
        }
        s.visible = s.app.upgrade().is_some_and(|a| a.get_page() == AUDIO_PAGE);
    }
    let buffer = bili_core::prefs::buffer_options(&settings, false, s.speed);
    let start = s.start_ms.take();
    let speed = s.speed;
    let Some(out) = s.out.as_mut() else { return };
    s.ended = false;
    if let Err(e) = out.open(url, audio_out::headers(direct), start, buffer) {
        eprintln!("[audio] 打开失败：{e}");
        return;
    }
    out.set_speed(speed);
    if let Some(app) = s.app.upgrade() {
        app.global::<Audio>().set_has_player(true);
    }
}

fn toggle_play() {
    with_state(|s| {
        let Some(out) = s.out.as_mut() else { return };
        if s.ended {
            // 播完再点：从头播（基线 media_kit 播完后 `play()` 从头开始）。
            out.seek(0);
            out.play();
        } else if s.playing {
            out.pause();
        } else {
            out.play();
        }
    });
}

fn fraction_ms(duration_ms: u64, fraction: f32) -> u64 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0–时长
    let ms = (f64::from(fraction.clamp(0.0, 1.0)) * duration_ms as f64) as u64;
    ms
}

/// 松开进度条（基线 `onSeek`）。
fn seek_fraction(fraction: f32) {
    with_state(|s| {
        s.dragging = false;
        let ms = fraction_ms(s.duration_ms, fraction);
        show_position(s, ms);
        if let Some(out) = s.out.as_mut() {
            out.seek(ms);
        }
    });
}

fn set_speed(speed: f64) {
    with_state(|s| {
        s.speed = audio_queue::snap_audio_speed(speed);
        if let Some(app) = s.app.upgrade() {
            app.global::<Audio>().set_speed(f32_of(s.speed));
        }
        let speed = s.speed;
        if let Some(out) = s.out.as_mut() {
            out.set_speed(speed);
        }
    });
}

/// 设播放顺序（基线 `_playModeWidget`：选了就存设置、关面板）。
fn set_repeat(i: i32) {
    let Some(repeat) = usize::try_from(i)
        .ok()
        .and_then(|i| audio_queue::AUDIO_REPEAT_MODES.get(i).copied())
    else {
        return;
    };
    let changed = with_state(|s| {
        if let Some(app) = s.app.upgrade() {
            let g = app.global::<Audio>();
            g.set_settings_open(false);
            g.set_repeat(i);
        }
        let changed = s.repeat != repeat;
        s.repeat = repeat;
        changed
    })
    .unwrap_or(false);
    if changed {
        crate::settings::set_setting(KEY_PLAY_MODE, repeat.index());
    }
}

/// 拖音量（基线 `setVolume`）：`clear_last` 为假时是静音，保留静音前的音量。
fn set_volume(volume: f32, clear_last: bool) {
    with_state(|s| {
        if clear_last {
            s.last_volume = None;
        }
        s.volume = volume.clamp(0.0, 1.0);
        if let Some(app) = s.app.upgrade() {
            app.global::<Audio>().set_volume(s.volume);
        }
        if let Some(out) = s.out.as_ref() {
            out.set_volume(s.volume * 100.0);
        }
    });
}

/// 松开音量滑块（基线 `syncVolume`）：存设置，保留三位小数。
fn save_volume() {
    if let Some(v) = with_state(|s| s.volume) {
        let v = (f64::from(v) * 1000.0).round() / 1000.0;
        crate::settings::set_setting(KEY_VOLUME, v);
    }
}

/// 鼠标点音量按钮（基线 `toggleVolume`）：静音 / 恢复。
fn toggle_mute() {
    let last = with_state(|s| s.last_volume).flatten();
    match last {
        None => {
            with_state(|s| s.last_volume = Some(s.volume));
            set_volume(0.0, false);
        }
        Some(v) => set_volume(v, true),
    }
}

/// 点 UP 主（基线：先暂停再进空间）。
fn open_owner() {
    let Some(mid) = with_state(|s| s.shown.as_ref().map(|d| d.owner.mid)).flatten() else {
        return;
    };
    pause();
    crate::nav::open_space(mid);
}

fn show_position(s: &State, ms: u64) {
    let Some(app) = s.app.upgrade() else { return };
    let g = app.global::<Audio>();
    #[allow(clippy::cast_precision_loss)]
    let progress = if s.duration_ms > 0 {
        (ms as f64 / s.duration_ms as f64) as f32
    } else {
        0.0
    };
    g.set_progress(progress.clamp(0.0, 1.0));
    g.set_position_text(clock(ms).into());
}

/// 基线 `DurationUtils.formatDuration(seconds)`。
fn clock(ms: u64) -> String {
    bili_core::display_format::duration(i64::try_from(ms / 1000).unwrap_or(i64::MAX))
}

/// 播放器事件（[`crate::player::audio_out`] 的事件线程经事件循环送来）。
pub fn on_event(event: Stamped<PlaybackEvent>) {
    let completed = with_state(|s| {
        let event = s.out.as_ref()?.accept(event)?;
        let app = s.app.upgrade()?;
        let g = app.global::<Audio>();
        match event {
            PlaybackEvent::Snapshot(snap) => {
                if let Some(d) = snap.duration_ms {
                    s.duration_ms = d;
                }
                let playing = snap.state == PlaybackState::Playing;
                if playing != s.playing {
                    s.playing = playing;
                    g.set_playing(playing);
                }
                g.set_duration_text(clock(s.duration_ms).into());
                if snap.state != PlaybackState::Opening && snap.state != PlaybackState::Idle {
                    s.position_ms = snap.position_ms;
                    if !s.dragging {
                        show_position(s, snap.position_ms);
                    }
                    if s.visible {
                        crate::sponsor::on_progress(snap.position_ms, s.duration_ms);
                    }
                }
                let ended = snap.state == PlaybackState::Ended;
                let newly = ended && !s.ended;
                s.ended = ended;
                newly.then_some(())
            }
            PlaybackEvent::Failed(kind) => {
                eprintln!("[audio] 播放失败：{kind:?}");
                None
            }
            _ => None,
        }
    })
    .flatten();
    if completed.is_some() {
        // 在 STATE 外面处理：定时关闭、切下一首都要再借它。
        slint::Timer::single_shot(std::time::Duration::ZERO, on_completed);
    }
}

/// 播完（基线 `stream.completed`）：定时关闭在等就交给它，否则按播放顺序。
fn on_completed() {
    if crate::player::shutdown::on_ended() {
        return;
    }
    let done = with_state(|s| {
        let ready = s.out.is_some();
        let repeat = s.repeat;
        s.queue.as_mut().map(|q| q.on_completed(repeat, ready))
    })
    .flatten();
    match done {
        Some(AudioCompletion::Switch(switch)) => apply_switch(switch),
        Some(AudioCompletion::Replay) => {
            with_state(|s| {
                if let Some(out) = s.out.as_mut() {
                    out.seek(0);
                    out.play();
                }
            });
        }
        Some(AudioCompletion::Stay) | None => {}
    }
}

fn toast(text: &str) {
    eprintln!("[audio] {text}");
    if let Some(app) = with_state(|s| s.app.upgrade()).flatten() {
        crate::toast::show(&app, text, false);
    }
}

/// 返回键先关面板（播放列表、播放设置、排序菜单）。关了一个返回 `true`。
pub fn close_top() -> bool {
    with_state(|s| {
        let Some(app) = s.app.upgrade() else {
            return false;
        };
        if app.get_page() != AUDIO_PAGE {
            return false;
        }
        let g = app.global::<Audio>();
        if g.get_list_open() {
            g.set_list_open(false);
            true
        } else if g.get_settings_open() {
            g.set_settings_open(false);
            true
        } else if g.get_order_menu_open() {
            g.set_order_menu_open(false);
            true
        } else {
            actions::close_top(&app)
        }
    })
    .unwrap_or(false)
}

/// 调试（`KK_NAV`）。`audio=<oid>[-<itemType>[-<subId>[-<来源>]]]` 打开（默认 1 视频
/// 音频，subId 默认 oid，来源是 `AudioPlaylistSource` 的协议值、默认 0）；
/// `audio-list` / `audio-list-close`、`audio-pick=n`、`audio-remove=n`、
/// `audio-load-prev` / `audio-load-next`、`audio-order=n`、`audio-order-menu`、
/// `audio-settings`、`audio-repeat=n`、`audio-speed=x`、`audio-volume=x`、
/// `audio-mute`、`audio-toggle`、`audio-prev` / `audio-next`、`audio-seek=比例`、
/// `audio-end`（当作播完）、`audio-owner`。认出了返回 `true`。
pub fn debug_run(action: &str) -> bool {
    let Some(rest) = action.strip_prefix("audio") else {
        return false;
    };
    if let Some(spec) = rest.strip_prefix('=') {
        let mut parts = spec.split('-');
        let oid = parts.next().and_then(|v| v.parse().ok());
        let item_type = parts
            .next()
            .and_then(|v| v.parse().ok())
            .unwrap_or(audio_queue::ITEM_TYPE_UGC);
        let sub_id = parts.next().and_then(|v| v.parse().ok()).map(|c| vec![c]);
        let source = parts
            .next()
            .and_then(|v| v.parse().ok())
            .and_then(audio_queue::AudioPlaylistSource::from_code)
            .unwrap_or_default();
        if let Some(oid) = oid {
            open(
                AudioOpenArgs {
                    oid,
                    item_type,
                    sub_id,
                    source,
                    ..Default::default()
                },
                None,
            );
        }
        return true;
    }
    let Some(rest) = rest.strip_prefix('-') else {
        return false;
    };
    let Some(app) = with_state(|s| s.app.upgrade()).flatten() else {
        return true;
    };
    let g = app.global::<Audio>();
    let (name, value) = rest.split_once('=').unwrap_or((rest, ""));
    let int = value.parse::<i32>().unwrap_or(0);
    let float = value.parse::<f32>().unwrap_or(0.0);
    match name {
        "list" => open_list(),
        "list-close" => show_list(false),
        "pick" => pick_row(int),
        "remove" => remove_row(int),
        "load-prev" => load_page(AudioPageLoad::Prev),
        "load-next" => load_page(AudioPageLoad::Next),
        "order" => set_order(int),
        "order-menu" => g.set_order_menu_open(true),
        "settings" => g.set_settings_open(true),
        "repeat" => set_repeat(int),
        "speed" => set_speed(f64::from(float)),
        "volume" => {
            set_volume(float, true);
            save_volume();
        }
        "mute" => toggle_mute(),
        "toggle" => toggle_play(),
        "prev" => g.invoke_prev(),
        "next" => g.invoke_next(),
        "seek" => seek_fraction(float),
        "end" => on_completed(),
        "owner" => open_owner(),
        _ => {
            if !actions::debug_run(name, value) {
                eprintln!("[audio] 认不出的调试动作 {action:?}");
            }
        }
    }
    true
}

#[cfg(test)]
mod cases {
    use super::*;

    #[test]
    fn stored_volume_is_capped_at_full() {
        assert!((volume_of(2.5) - 1.0).abs() < f32::EPSILON);
        assert!((volume_of(0.35) - 0.35).abs() < 1e-6);
        assert!(volume_of(-1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn seek_fraction_maps_onto_the_duration() {
        assert_eq!(fraction_ms(200_000, 0.5), 100_000);
        assert_eq!(fraction_ms(200_000, 2.0), 200_000);
        assert_eq!(fraction_ms(0, 0.5), 0);
    }

    #[test]
    fn clock_follows_the_baseline_format() {
        assert_eq!(clock(65_400), "01:05");
        assert_eq!(clock(3_725_000), "01:02:05");
    }
}
