//! 播放器弹幕（#380，EPIC #349 模块 3）。
//!
//! 全部策略都在 Rust 业务 crate 里，这里只是按顺序调用并把结果搬上 UI：
//!
//! - 取段：`bili_api::grpc_danmaku::fetch_segment`（App gRPC，未登录身份）
//! - 解码：`bili_api::danmaku::parse_segment`
//! - 标记自己 / 合并 / 过滤 / 100ms 分桶：`bili_danmaku::session`
//! - 进度该不该取桶、要不要清屏：`bili_danmaku::cursor`
//! - 放哪一轨、速度、何时消失：`bili_danmaku::layout`
//!
//! 时钟：播放器的快照最多 40ms 一个（`player::mpv` 的事件泵合并 time-pos），
//! 直接拿来驱动位置会一顿一顿。所以按单调时钟外推（`danmaku_overlay::Clock`），
//! 快照只用来**校准**：偏差超过 [`RESYNC_MS`] 才跳过去，否则保持连续。
//! 暂停时不推进，弹幕停住；seek 由播放器宣告（[`seeked`]），清屏重排。
//!
//! 画（#789）：弹幕不再是 Slint 元素，也不再有 16 ms 的定时器推时钟。这里只
//! 维护「屏上有哪些条目」（`danmaku_overlay::Item`）与时钟，出帧流水线每帧取
//! 一份快照（[`scene`]），在画的那一刻按时钟算位置、画进视频纹理
//! （`player/danmaku_gl.rs`）。条目或时钟状态变了就请求重画一帧；弹幕在动时
//! 由出帧那边每个 vsync 连续重画，暂停或屏上没弹幕时不连续重画。
//!
//! 宽度（#866）：轨道排布判断同轨前后两条会不会叠，全靠交进去的宽度。这里用
//! 光栅化同一套排版（`danmaku_overlay::raster::Rasterizer::measure`）量真实宽度，
//! 不再按字数估——估窄了，英文、数字、符号多的弹幕会压住同一行的前一条。量不出
//! （没有可用字体）时才退回 `layout::estimate_width`。
//!
//! 线程：状态只在 UI 线程上碰（thread_local）；取段和解码在 tokio 上。
//!
//! 弹幕设置（#620）：开视频（[`open`]）与进直播（[`live_open`]）时读一次——
//! 开关（视频 `enableShowDanmaku` / 直播 `enableShowLiveDanmaku`，播放器上切换
//! 时写回对应的键，基线 `player_focus.dart`）、合并弹幕（`mergeDanmaku`）、行高
//! 与屏蔽彩色（`LayoutOptions::with_settings`）、云端屏蔽规则（[`set_rules`]，
//! 弹幕屏蔽页离开时交过来）。基线同样是建播放器时读（`late final`），设置页
//! 改了之后下一个视频生效。

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bili_api::transport_reqwest::ReqwestTransport;
use bili_danmaku::cursor::{self, CursorState, ProgressStep};
use bili_danmaku::engine::{EngineOptions, ProcessedElem};
use bili_danmaku::layout::{self, Layout, LayoutOptions};
use bili_danmaku::rule::FilterRules;
use bili_danmaku::session::DanmakuSession;
use bili_domain::danmaku::{DanmakuSegment, segment_index};
use bili_domain::session::SessionId;
use slint::ComponentHandle;

#[cfg(not(any(target_os = "ios", target_os = "macos")))]
use crate::danmaku_overlay::Scene;
use crate::danmaku_overlay::raster::Rasterizer;
use crate::danmaku_overlay::{Clock, Item, Style};
use crate::session::Session;
use crate::{AppWindow, Danmaku};

/// 外推时钟与播放器报告的进度差多少才校准（毫秒）。快照本身就有最多
/// 40ms 的合并延迟，阈值要比它大一截，否则每个快照都会把时钟往回拽。
const RESYNC_MS: f64 = 150.0;

/// 播放区停住多久才换字号：拖动窗口、转屏动画时尺寸一直在变，不能每变一下就把
/// 屏上要用的文字贴图重画一遍（#1049）。
const REFIT_DELAY: Duration = Duration::from_millis(200);

/// 量过的宽度最多记这么多条，满了整个清掉重来（刷屏的同内容弹幕不用反复排版）。
const WIDTH_CACHE: usize = 2048;

/// 视频弹幕开关（基线 `SettingBoxKey.enableShowDanmaku`）。
const KEY_SHOW: &str = "enableShowDanmaku";
/// 直播弹幕开关（基线 `SettingBoxKey.enableShowLiveDanmaku`）。
const KEY_SHOW_LIVE: &str = "enableShowLiveDanmaku";
/// 合并弹幕（基线 `SettingBoxKey.mergeDanmaku`）。
const KEY_MERGE: &str = "mergeDanmaku";

struct State {
    mask_url: Option<String>,
    mask_request: u64,
    mask_job: Option<tokio::task::AbortHandle>,
    mask: Option<Arc<crate::danmaku_overlay::mask::Source>>,
    app: slint::Weak<AppWindow>,
    rt: tokio::runtime::Handle,
    session: Arc<Session>,
    /// 当前视频的 cid；`None` = 没在播。
    cid: Option<i64>,
    /// 开一次视频加一；在途的分段响应据此认出自己是不是过期的。
    generation: u64,
    engine: Option<DanmakuSession>,
    /// 已发出请求的分段（0 起）。失败的会被移出，下一次进入该段时重试。
    requested: BTreeSet<i64>,
    cursor: CursorState,
    epoch: i64,
    layout: Layout,
    fullscreen: bool,
    enabled: bool,
    /// 屏上的条目（出帧流水线每帧取一份快照，`Arc` 共享、改时写时复制）。
    items: Arc<Vec<Item>>,
    /// 条目、样式、开关、时钟起停变一次加一：静止时出帧那边据此重画一帧。
    revision: u64,
    style: Style,
    /// 视频时钟。倍速（#399）也在里面：弹幕跟着画面一起快 / 慢。
    clock: Clock,
    /// 叠加层（播放器可见区域）的逻辑尺寸，`view-resized` 报来。
    view: (f32, f32),
    /// 播放区变了、等它停住再换字号，见 [`REFIT_DELAY`]。
    refit: slint::Timer,
    /// 直播模式（#567）：没有时间轴与分段，时钟是墙钟，弹幕到达即发射
    /// （[`live_open`] / [`live_push`]）。
    live: bool,
    /// 离线播放（#652）：弹幕来自缓存目录里的这个文件，不按分段取。
    local: Option<std::path::PathBuf>,
    /// 本地弹幕文件读过了（基线 `_fileDmLoaded`）。
    local_loaded: bool,
    /// UP 主关了这条视频的弹幕（分段的 `state == 1`，基线 `dmState`）：发弹幕
    /// 入口据此提示（#766）。
    closed: bool,
    /// 量弹幕宽度用的排版上下文（第一次要量时才建，见 [`width_of`]）。
    measurer: Option<Rasterizer>,
    /// 量过的宽度：(正文, 合并条数, 自己发的, 字号位, 字重) → 逻辑像素。
    widths: HashMap<(String, i32, bool, u32, u16), f32>,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    /// 云端屏蔽规则（基线 `PlPlayerController.filters`），开视频时交给引擎。
    static RULES: RefCell<FilterRules> = RefCell::new(FilterRules::default());
}

/// 换一份屏蔽规则（弹幕屏蔽页离开时、启动读缓存时）。下一次开视频生效：
/// 已入桶的分段不重算（基线同，`filters` 只在 `handleDanmaku` 入桶时用）。
pub fn set_rules(rules: FilterRules) {
    RULES.set(rules);
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|cell| {
        let mut guard = cell.try_borrow_mut().ok()?;
        let s = guard.as_mut()?;
        let result = f(s);
        // Android 渲染线程（ADR-017）每个 vsync 自己外推时钟，状态一变就把快照
        // 交过去；没装交接处时是空操作。放在这一个入口，免得漏掉哪一处改动。
        crate::danmaku_overlay::publish_feed(feed_of(s));
        Some(result)
    })
}

fn feed_of(s: &State) -> Option<crate::danmaku_overlay::Feed> {
    s.enabled.then(|| crate::danmaku_overlay::Feed {
        mask: s.mask.clone(),
        items: Arc::clone(&s.items),
        clock: s.clock,
        revision: s.revision,
        view_height: s.view.1,
    })
}

fn options(view: (f32, f32), fullscreen: bool) -> LayoutOptions {
    LayoutOptions::new(view, fullscreen, &crate::store::current_settings())
}

/// 按现在的播放区与设置重算字号、行高与轨道数。
fn refit(s: &mut State) {
    s.refit.stop();
    let o = options(s.view, s.fullscreen);
    s.style = style_of(&o);
    s.layout.set_options(o);
}

/// 播放区变了：字号要跟着变时，屏上没有弹幕就马上换，有就等尺寸停住。已在屏上的
/// 弹幕不换（[`Item::style`]），新的绕开它们，所以不会跳也不会叠。
fn schedule_refit(s: &mut State) {
    let size = options(s.view, s.fullscreen).font_size;
    if size.to_bits() == s.layout.options().font_size.to_bits() {
        s.refit.stop();
        return;
    }
    prune(s);
    if s.items.is_empty() {
        refit(s);
        return;
    }
    s.refit
        .start(slint::TimerMode::SingleShot, REFIT_DELAY, || {
            with_state(refit);
        });
}

/// 开视频 / 进直播时按设置重来一遍：开关、字号、描边、字重、行高与屏蔽彩色。
fn load_settings(s: &mut State, show_key: &str) {
    s.enabled = crate::store::current_settings().bool(show_key);
    refit(s);
    if let Some(app) = s.app.upgrade() {
        app.global::<Danmaku>().set_enabled(s.enabled);
    }
    changed(s);
}

pub fn install(app: &AppWindow, rt: tokio::runtime::Handle, session: Arc<Session>) {
    let d = app.global::<Danmaku>();
    let initial = options((0.0, 0.0), false);

    STATE.with(|cell| {
        *cell.borrow_mut() = Some(State {
            mask_url: None,
            mask_request: 0,
            mask_job: None,
            mask: None,
            app: app.as_weak(),
            rt,
            session,
            cid: None,
            generation: 0,
            engine: None,
            requested: BTreeSet::new(),
            cursor: CursorState::default(),
            epoch: 0,
            style: style_of(&initial),
            layout: Layout::new(initial),
            fullscreen: false,
            enabled: true,
            items: Arc::new(Vec::new()),
            revision: 0,
            clock: Clock::new(0.0),
            view: (0.0, 0.0),
            refit: slint::Timer::default(),
            live: false,
            local: None,
            local_loaded: false,
            closed: false,
            measurer: None,
            widths: HashMap::new(),
        });
    });

    d.on_toggle(|| {
        with_state(|s| {
            s.enabled = !s.enabled;
            // 基线切了就存（`player_focus.dart`：直播存直播那个键）。
            let key = if s.live { KEY_SHOW_LIVE } else { KEY_SHOW };
            crate::settings::set_setting(key, s.enabled);
            if let Some(app) = s.app.upgrade() {
                app.global::<Danmaku>().set_enabled(s.enabled);
            }
            if !s.enabled {
                clear_screen(s);
            }
            changed(s);
        });
    });
    // 播放器顶栏「发弹幕」与回车（#766）；直播间的在 `live_room::send`。
    d.on_send(crate::danmaku_send::open);
    d.on_view_resized(|w, h| {
        // 字幕（#889）画在同一块叠加层上，尺寸从这里一起报过去。
        crate::player::subtitles::set_view(w, h);
        with_state(|s| {
            if s.view != (w, h) {
                s.view = (w, h);
                s.layout.set_view(w, h);
                schedule_refit(s);
            }
        });
    });
}

const fn style_of(o: &LayoutOptions) -> Style {
    Style {
        font_size: o.font_size,
        font_weight: o.font_weight,
        stroke_width: o.stroke_width,
    }
}

/// 出帧流水线这一帧要画的弹幕（`now` 是画的那一刻）与叠加层的逻辑高度。
/// 弹幕关着时 `None`：流水线回到「视频直接画进输出纹理」。
#[cfg(not(any(target_os = "ios", target_os = "macos")))]
pub fn scene(now: Instant) -> Option<(Scene, f32)> {
    with_state(|s| {
        s.enabled.then(|| {
            (
                Scene {
                    mask: s.mask.clone(),
                    items: s.items.clone(),
                    now_ms: s.clock.at(now),
                    playing: s.clock.playing,
                    revision: s.revision,
                },
                s.view.1,
            )
        })
    })
    .flatten()
}

/// 屏上内容或时钟起停变了：版本号加一、请求重画一帧（弹幕在动时出帧那边
/// 本来就每个 vsync 都画，这一下是给暂停、清屏、新条目这些静止时的变化）。
fn changed(s: &mut State) {
    s.revision = s.revision.wrapping_add(1);
    if let Some(app) = s.app.upgrade() {
        app.window().request_redraw();
    }
}

/// 加一条到屏上。
fn push_item(s: &mut State, item: Item) {
    Arc::make_mut(&mut s.items).push(item);
    changed(s);
}

/// 到点的移走（出帧那边按 `end_ms` 本来就不画它们，这里只为不让列表变长）。
fn prune(s: &mut State) {
    let now = s.clock.at(Instant::now());
    if s.items
        .iter()
        .any(|i| !crate::danmaku_overlay::alive(i, now))
    {
        Arc::make_mut(&mut s.items).retain(|i| crate::danmaku_overlay::alive(i, now));
    }
}

/// 播放器拿到了这条视频的 cid（取流成功）。切 P、换视频都走这里。
pub fn open(cid: i64) {
    with_state(|s| {
        if s.cid == Some(cid) && s.engine.is_some() {
            return;
        }
        reset(s);
        s.cid = Some(cid);
        load_settings(s, KEY_SHOW);
        // 弹幕按未登录身份取，不做「自己发的」标记（#380）。
        let engine = EngineOptions {
            merge: crate::store::current_settings().bool(KEY_MERGE),
            rules: RULES.with_borrow(Clone::clone),
            ..EngineOptions::default()
        };
        s.engine = Some(DanmakuSession::new(SessionId(s.generation), engine));
    });
}

/// 离线播放（#652，基线 `PlDanmakuController` 的 `isFileSource` 分支）：
/// 弹幕是缓存目录里的 `danmaku.pb`，第一次要弹幕时整份读进来，不按分段取。
pub fn open_local(cid: i64, file: std::path::PathBuf) {
    open(cid);
    with_state(|s| {
        s.local = Some(file);
        s.local_loaded = false;
    });
}

/// 停播（离开页面、换片前）。
pub fn close() {
    with_state(reset);
}

fn reset(s: &mut State) {
    if let Some(job) = s.mask_job.take() {
        job.abort();
    }
    s.mask_url = None;
    s.mask = None;
    s.mask_request = s.mask_request.wrapping_add(1);
    changed(s);
    s.generation += 1;
    s.cid = None;
    s.engine = None;
    s.requested.clear();
    s.cursor = CursorState::default();
    s.clock.playing = false;
    s.live = false;
    s.local = None;
    s.local_loaded = false;
    s.closed = false;
    clear_screen(s);
}

fn clear_screen(s: &mut State) {
    s.layout.clear();
    if !s.items.is_empty() {
        s.items = Arc::new(Vec::new());
        changed(s);
    }
}

/// 直播间开播（#567）：进直播模式，时钟从 0 起按墙钟走。直播没有时间轴，
/// 复用视频弹幕的轨道排布（`bili_danmaku::layout`），按到达时间发射
/// （基线 `LiveDanmaku` 同样是 `DanmakuScreen` + `addDanmaku`）。
pub fn live_open() {
    with_state(|s| {
        reset(s);
        s.live = true;
        load_settings(s, KEY_SHOW_LIVE);
        s.clock = Clock::new(0.0);
    });
}

/// 「屏蔽彩色」开没开（直播间按它决定弹幕颜色，基线
/// `DanmakuOptions.blockColorful`）。进直播时随设置读好（[`live_open`]）。
pub fn block_colorful() -> bool {
    with_state(|s| s.layout.options().block_colorful).unwrap_or(false)
}

/// 直播播放 / 暂停（基线 `playerListener`：`danmakuController.resume / pause`）。
/// 暂停时时钟停住，屏上的弹幕停在原地。
pub fn live_set_playing(playing: bool) {
    with_state(|s| {
        if !s.live || s.clock.playing == playing {
            return;
        }
        s.clock.base_ms = now_ms(s);
        s.clock.base_at = Instant::now();
        s.clock.playing = playing;
        changed(s);
    });
}

/// 一条直播弹幕到了（`bili_core::live_message::danmaku_entry` 的结果）：
/// 关着弹幕、暂停中、没在直播模式时不上屏（基线 `addDm` 只在 `showDanmaku`
/// 时 `addDanmaku`）。
pub fn live_push(text: &str, argb: u32, mode: i32, self_send: bool) {
    with_state(|s| {
        if !s.live || !s.clock.playing || !s.enabled {
            return;
        }
        prune(s);
        let now = now_ms(s) as i64;
        let kind = layout::kind_of(mode);
        let width = width_of(s, text, 1, self_send);
        let Some(placed) = s.layout.place(now, kind, width, self_send) else {
            return;
        };
        let item = item(text, "", argb & 0xff_ff_ff, &placed, self_send, s.style);
        push_item(s, item);
    });
}

/// UP 主关了这条视频的弹幕（基线 `dmState.contains(cid)`）。要等第一个分段
/// 回来才知道，之前一律当没关（基线同）。
pub fn closed() -> bool {
    with_state(|s| s.closed).unwrap_or(false)
}

/// 自己刚发出去的一条视频弹幕立刻上屏（基线发送成功后的 `addDanmaku`，
/// `selfSend: true`）：挤不下也硬塞（`Layout::place` 的 `self_send`），带「自己
/// 发的」边框。关着弹幕、没在播视频时不上屏。
pub fn push_self(text: &str, rgb: u32, mode: i32) {
    with_state(|s| {
        if s.live || s.cid.is_none() || !s.enabled {
            return;
        }
        prune(s);
        let now = now_ms(s) as i64;
        let width = width_of(s, text, 1, true);
        let Some(placed) = s.layout.place(now, layout::kind_of(mode), width, true) else {
            return;
        };
        let item = item(text, "", rgb & 0xff_ff_ff, &placed, true, s.style);
        push_item(s, item);
    });
}

/// 播放器宣告了一次 seek：下一帧清屏、按新位置重排（`cursor` 的 Restart）。
/// 播放倍速变了（#399）：先按旧倍速把时钟结到现在，再换倍速。
pub fn set_rate(rate: f64) {
    with_state(|s| {
        s.clock.base_ms = now_ms(s);
        s.clock.base_at = Instant::now();
        s.clock.rate = rate;
    });
}

pub fn seeked() {
    with_state(|s| s.epoch += 1);
}

/// 进出全屏：换字号倍率（播放区随后变大变小，再按新尺寸算一次），轨道数随之重算。
pub fn set_fullscreen(on: bool) {
    with_state(|s| {
        if s.fullscreen == on {
            return;
        }
        s.fullscreen = on;
        clear_screen(s);
        refit(s);
        changed(s);
    });
}

/// 播放器的一个快照。
pub fn on_progress(position_ms: u64, playing: bool) {
    let position = i32::try_from(position_ms).unwrap_or(i32::MAX);
    let need = with_state(|s| {
        s.engine.as_ref()?;
        sync_clock(s, position_ms as f64, playing);
        prune(s);

        let outcome = cursor::step(s.cursor, position, s.epoch);
        s.cursor = outcome.state;
        let bucket_ms = match outcome.step {
            ProgressStep::Skip => return None,
            ProgressStep::Emit { bucket_ms } => bucket_ms,
            ProgressStep::Restart { bucket_ms } => {
                clear_screen(s);
                bucket_ms
            }
        };
        // 离线播放：第一次时读本地文件，这一桶照常取（基线
        // `initFileDmIfNeeded`，不跳过）。
        if let Some(file) = &s.local {
            let load = (!s.local_loaded).then(|| file.clone());
            s.local_loaded = true;
            if playing && s.enabled {
                emit(s, bucket_ms);
            }
            return load.map(Need::File);
        }
        // 基线 `getCurrentDanmaku`：所在分段没请求过就先请求，这一桶跳过。
        let segment = segment_index(i64::from(bucket_ms));
        if s.requested.insert(segment) {
            return Some(Need::Segment(segment));
        }
        if playing && s.enabled {
            emit(s, bucket_ms);
        }
        None
    })
    .flatten();
    match need {
        Some(Need::Segment(segment)) => request(segment),
        Some(Need::File(file)) => load_file(file),
        None => {}
    }
}

/// 进度推进后要补的弹幕。
enum Need {
    Segment(i64),
    File(std::path::PathBuf),
}

/// 读本地弹幕文件（基线 `_initFileDm`）：文件不存在或是空的就没有弹幕；它就是
/// 一个分段的字节，与网络取到的同形，按第 0 段入桶。
fn load_file(file: std::path::PathBuf) {
    let Some((generation, rt)) = with_state(|s| (s.generation, s.rt.clone())) else {
        return;
    };
    rt.spawn(async move {
        // 弹幕文件不大（一个视频的全部分段），直接读。
        let result = match std::fs::read(&file) {
            Ok(bytes) if bytes.is_empty() => return,
            Ok(bytes) => bili_api::danmaku::parse_segment(&bytes)
                .map_err(|e| format!("本地弹幕解码失败：{e}")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => Err(format!("读本地弹幕失败：{e}")),
        };
        let _ = slint::invoke_from_event_loop(move || ingest(generation, 0, result));
    });
}

fn sync_clock(s: &mut State, reported: f64, playing: bool) {
    let now = Instant::now();
    let predicted = s.clock.at(now);
    let was_playing = s.clock.playing;
    // 连续播放中：保留外推的时钟，只把基点挪到现在，免得误差累积；暂停、
    // 起播、偏差过大时跳到报告的进度。
    let resync = !playing || !was_playing || (predicted - reported).abs() > RESYNC_MS;
    s.clock.base_ms = if resync { reported } else { predicted };
    s.clock.base_at = now;
    s.clock.playing = playing;
    if playing != was_playing || (!playing && (predicted - reported).abs() > f64::EPSILON) {
        // 起播要把连续重画带起来；暂停（或暂停中 seek）要按停住的位置画一帧。
        changed(s);
    }
}

fn now_ms(s: &State) -> f64 {
    s.clock.at(Instant::now())
}

/// 合并条数角标（基线 `count > 1` 才画 `(n)`）。
fn badge_of(count: i32) -> String {
    if count > 1 {
        format!("({count})")
    } else {
        String::new()
    }
}

/// 一条弹幕画出来多宽（逻辑像素，含角标、自己发的让边与两侧外描边）。
///
/// 用光栅化同一套排版量（#866），与画出来的小图对得上；量不出时按字数估。
/// 必须在 UI 线程上调：第一次会在这里取 Slint 的字体集合（见 `Rasterizer::new`）。
fn width_of(s: &mut State, text: &str, count: i32, self_send: bool) -> f32 {
    let (font_size, stroke) = {
        let o = s.layout.options();
        (o.font_size, o.stroke_width)
    };
    let weight = s.style.font_weight;
    let key = (
        text.to_owned(),
        count,
        self_send,
        font_size.to_bits(),
        weight,
    );
    if let Some(&width) = s.widths.get(&key) {
        return width;
    }
    let measurer = s
        .measurer
        .get_or_insert_with(|| Rasterizer::new(slint::fontique_012::shared_collection()));
    let width = measurer
        .measure(text, &badge_of(count), font_size, weight, self_send)
        // 外描边画在排版框两侧（`raster::row_geometry` 的留边）。
        .map_or_else(
            || layout::estimate_width(text, count, font_size, stroke),
            |w| w + 2.0 * stroke.max(0.0),
        );
    if s.widths.len() >= WIDTH_CACHE {
        s.widths.clear();
    }
    s.widths.insert(key, width);
    width
}

/// 一条排好了的弹幕。
fn item(
    text: &str,
    badge: &str,
    rgb: u32,
    placed: &bili_danmaku::layout::Placed,
    self_send: bool,
    style: Style,
) -> Item {
    Item {
        text: text.into(),
        badge: badge.into(),
        rgb,
        x: placed.x,
        y: placed.y,
        speed: placed.speed,
        start_ms: placed.start_ms,
        end_ms: placed.end_ms,
        self_send,
        style,
    }
}

fn emit(s: &mut State, bucket_ms: i32) {
    let Some(engine) = s.engine.as_ref() else {
        return;
    };
    let Some(bucket) = engine.bucket(bucket_ms) else {
        return;
    };
    let now = now_ms(s) as i64;
    let opts = s.layout.options().clone();
    // 先收集再放，`engine` 与 `layout` 都借自 `s`。
    let batch: Vec<ProcessedElem> = bucket
        .iter()
        .filter(|p| opts.admits_weight(p.elem.weight))
        .cloned()
        .collect();
    for p in batch {
        let kind = layout::kind_of(p.elem.mode);
        let width = width_of(s, &p.elem.content, p.count, p.is_self);
        let Some(placed) = s.layout.place(now, kind, width, p.is_self) else {
            continue;
        };
        let rgb = opts.display_color(p.elem.color);
        let badge = badge_of(p.count);
        let item = item(
            &p.elem.content,
            &badge,
            rgb & 0xff_ff_ff,
            &placed,
            p.is_self,
            s.style,
        );
        push_item(s, item);
    }
}

/// 取一个分段（0 起；接口的 `segment_index` 从 1 起，基线同样 +1）。
fn request(segment: i64) {
    let Some((generation, cid, rt, session)) = with_state(|s| {
        let cid = s.cid?;
        Some((s.generation, cid, s.rt.clone(), s.session.clone()))
    })
    .flatten() else {
        return;
    };
    rt.spawn(async move {
        let result = fetch(&session, cid, segment).await;
        let _ = slint::invoke_from_event_loop(move || ingest(generation, segment, result));
    });
}

async fn fetch(session: &Session, cid: i64, segment: i64) -> Result<DanmakuSegment, String> {
    let anon = session.get().await;
    let ctx = session.grpc_context(&anon);
    let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
    // type 1 = 视频弹幕（基线 `DmSegMobileReq.type` 固定 1）。
    let bytes = bili_api::grpc_danmaku::fetch_segment(&transport, &ctx, cid, segment + 1, 1)
        .await
        .map_err(|e| format!("取弹幕分段失败：{e}"))?;
    bili_api::danmaku::parse_segment(&bytes).map_err(|e| format!("弹幕分段解码失败：{e}"))
}

fn ingest(generation: u64, segment: i64, result: Result<DanmakuSegment, String>) {
    with_state(|s| {
        if generation != s.generation {
            return;
        }
        match result {
            Ok(seg) => {
                if let Some(engine) = s.engine.as_mut() {
                    let outcome = engine.ingest_segment(segment, seg);
                    if outcome.state == 1 {
                        s.closed = true;
                    }
                    if log_enabled() {
                        println!(
                            "[danmaku] 分段 {segment}：解出 {} 条，累计入桶 {} 条，state={}",
                            outcome.decoded, outcome.total, outcome.state
                        );
                    }
                }
            }
            Err(e) => {
                eprintln!("[danmaku] {e}");
                // 下次进入这一段再试（基线同：失败就从已请求里移除）。
                s.requested.remove(&segment);
            }
        }
    });
}

fn log_enabled() -> bool {
    std::env::var("KK_PLAYER_LOG").is_ok_and(|v| v == "1")
}

/// 播放信息与字幕共用一次请求，返回的遮罩地址只属于当前视频。
pub fn set_mask_url(url: Option<String>) {
    with_state(|s| s.mask_url = url);
    refresh_mask();
}

/// 设置修改立即丢弃旧遮罩；请求代号同时取消已发出的下载。
pub fn refresh_mask() {
    let job = with_state(|s| {
        if let Some(job) = s.mask_job.take() {
            job.abort();
        }
        s.mask_request = s.mask_request.wrapping_add(1);
        s.mask = None;
        changed(s);
        if !crate::store::current_settings().bool("portraitDanmakuMask")
            || s.live
            || s.local.is_some()
        {
            return None;
        }
        Some((
            s.rt.clone(),
            s.generation,
            s.mask_request,
            s.mask_url.clone()?,
        ))
    })
    .flatten();
    let Some((rt, generation, request, url)) = job else {
        return;
    };
    let task = rt.spawn(async move {
        let result = bili_api::danmaku_mask::fetch(&url).await;
        let _ = slint::invoke_from_event_loop(move || {
            with_state(|s| {
                if s.generation != generation || s.mask_request != request {
                    return;
                }
                match result {
                    Ok(file) => {
                        s.mask = crate::danmaku_overlay::mask::Source::new(file).map(Arc::new)
                    }
                    Err(e) => eprintln!("[danmaku] 人像遮罩不可用：{e}"),
                }
                changed(s);
            });
        });
    });
    with_state(|s| s.mask_job = Some(task.abort_handle()));
}

pub fn mask_ready() {
    with_state(changed);
}
