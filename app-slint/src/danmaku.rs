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
//! 直接拿来驱动位置会一顿一顿。所以播放时用一个逐帧的 `Timer` 按墙钟外推，
//! 快照只用来**校准**：偏差超过 [`RESYNC_MS`] 才跳过去，否则保持连续。
//! 暂停时不推进，弹幕停住；seek 由播放器宣告（[`seeked`]），清屏重排。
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
use std::collections::BTreeSet;
use std::rc::Rc;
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
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::session::Session;
use crate::{AppWindow, Danmaku, DanmakuItem};

/// 外推时钟与播放器报告的进度差多少才校准（毫秒）。快照本身就有最多
/// 40ms 的合并延迟，阈值要比它大一截，否则每个快照都会把时钟往回拽。
const RESYNC_MS: f64 = 150.0;

/// 逐帧推进时钟的间隔。
const FRAME: Duration = Duration::from_millis(16);

const MOBILE: bool = cfg!(any(target_os = "android", target_os = "ios"));

/// 视频弹幕开关（基线 `SettingBoxKey.enableShowDanmaku`）。
const KEY_SHOW: &str = "enableShowDanmaku";
/// 直播弹幕开关（基线 `SettingBoxKey.enableShowLiveDanmaku`）。
const KEY_SHOW_LIVE: &str = "enableShowLiveDanmaku";
/// 合并弹幕（基线 `SettingBoxKey.mergeDanmaku`）。
const KEY_MERGE: &str = "mergeDanmaku";

struct State {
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
    items: Rc<VecModel<DanmakuItem>>,
    /// 与 `items` 一一对应的移除时刻。
    ends: Vec<i64>,
    /// 时钟：最近一次校准时的进度与墙钟时刻。
    base_ms: f64,
    base_at: Instant,
    /// 播放倍速（#399）：时钟按它外推，弹幕跟着画面一起快 / 慢。
    rate: f64,
    playing: bool,
    timer: slint::Timer,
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
        guard.as_mut().map(f)
    })
}

fn options(fullscreen: bool) -> LayoutOptions {
    LayoutOptions::baseline(MOBILE, fullscreen).with_settings(&crate::store::current_settings())
}

/// 开视频 / 进直播时按设置重来一遍：开关、行高与屏蔽彩色。
fn load_settings(s: &mut State, show_key: &str) {
    s.enabled = crate::store::current_settings().bool(show_key);
    let o = options(s.fullscreen);
    if let Some(app) = s.app.upgrade() {
        apply_style(&app, &o);
        app.global::<Danmaku>().set_enabled(s.enabled);
    }
    s.layout.set_options(o);
}

pub fn install(app: &AppWindow, rt: tokio::runtime::Handle, session: Arc<Session>) {
    let items = Rc::new(VecModel::<DanmakuItem>::default());
    let d = app.global::<Danmaku>();
    d.set_items(ModelRc::from(items.clone()));
    apply_style(app, &options(false));

    STATE.with(|cell| {
        *cell.borrow_mut() = Some(State {
            app: app.as_weak(),
            rt,
            session,
            cid: None,
            generation: 0,
            engine: None,
            requested: BTreeSet::new(),
            cursor: CursorState::default(),
            epoch: 0,
            layout: Layout::new(options(false)),
            fullscreen: false,
            enabled: true,
            items,
            ends: Vec::new(),
            base_ms: 0.0,
            base_at: Instant::now(),
            rate: 1.0,
            playing: false,
            timer: slint::Timer::default(),
            live: false,
            local: None,
            local_loaded: false,
            closed: false,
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
        });
    });
    // 播放器顶栏「发弹幕」与回车（#766）；直播间的在 `live_room::send`。
    d.on_send(crate::danmaku_send::open);
    d.on_view_resized(|w, h| {
        with_state(|s| s.layout.set_view(w, h));
    });
}

fn apply_style(app: &AppWindow, o: &LayoutOptions) {
    let d = app.global::<Danmaku>();
    d.set_font_size(o.font_size);
    // 基线字重是 `FontWeight.values` 的下标（0 = w100）。
    d.set_font_weight((LayoutOptions::baseline_font_weight(MOBILE) + 1) * 100);
    d.set_stroke_width(o.stroke_width);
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
    s.generation += 1;
    s.cid = None;
    s.engine = None;
    s.requested.clear();
    s.cursor = CursorState::default();
    s.playing = false;
    s.live = false;
    s.local = None;
    s.local_loaded = false;
    s.closed = false;
    s.timer.stop();
    clear_screen(s);
}

fn clear_screen(s: &mut State) {
    s.layout.clear();
    s.items.clear();
    s.ends.clear();
}

/// 直播间开播（#567）：进直播模式，时钟从 0 起按墙钟走。直播没有时间轴，
/// 复用视频弹幕的轨道排布（`bili_danmaku::layout`），按到达时间发射
/// （基线 `LiveDanmaku` 同样是 `DanmakuScreen` + `addDanmaku`）。
pub fn live_open() {
    with_state(|s| {
        reset(s);
        s.live = true;
        load_settings(s, KEY_SHOW_LIVE);
        s.base_ms = 0.0;
        s.base_at = Instant::now();
        s.rate = 1.0;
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
        if !s.live || s.playing == playing {
            return;
        }
        s.base_ms = now_ms(s);
        s.base_at = Instant::now();
        s.playing = playing;
        if playing {
            s.timer.start(slint::TimerMode::Repeated, FRAME, tick);
        } else {
            s.timer.stop();
        }
        push_clock(s);
    });
}

/// 一条直播弹幕到了（`bili_core::live_message::danmaku_entry` 的结果）：
/// 关着弹幕、暂停中、没在直播模式时不上屏（基线 `addDm` 只在 `showDanmaku`
/// 时 `addDanmaku`）。
pub fn live_push(text: &str, argb: u32, mode: i32, self_send: bool) {
    with_state(|s| {
        if !s.live || !s.playing || !s.enabled {
            return;
        }
        let now = now_ms(s) as i64;
        let opts = s.layout.options().clone();
        let kind = layout::kind_of(mode);
        let width = layout::estimate_width(text, 1, opts.font_size, opts.stroke_width);
        let Some(placed) = s.layout.place(now, kind, width, self_send) else {
            return;
        };
        let [_, r, g, b] = argb.to_be_bytes();
        s.items.push(DanmakuItem {
            text: SharedString::from(text),
            badge: SharedString::new(),
            color: slint::Color::from_rgb_u8(r, g, b),
            x: placed.x,
            y: placed.y,
            speed: placed.speed,
            start: placed.start_ms as f32,
            self_send,
        });
        s.ends.push(placed.end_ms);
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
        let now = now_ms(s) as i64;
        let opts = s.layout.options().clone();
        let width = layout::estimate_width(text, 1, opts.font_size, opts.stroke_width);
        let Some(placed) = s.layout.place(now, layout::kind_of(mode), width, true) else {
            return;
        };
        s.items.push(DanmakuItem {
            text: SharedString::from(text),
            badge: SharedString::new(),
            color: slint::Color::from_rgb_u8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8),
            x: placed.x,
            y: placed.y,
            speed: placed.speed,
            start: placed.start_ms as f32,
            self_send: true,
        });
        s.ends.push(placed.end_ms);
    });
}

/// 播放器宣告了一次 seek：下一帧清屏、按新位置重排（`cursor` 的 Restart）。
/// 播放倍速变了（#399）：先按旧倍速把时钟结到现在，再换倍速。
pub fn set_rate(rate: f64) {
    with_state(|s| {
        s.base_ms = now_ms(s);
        s.base_at = Instant::now();
        s.rate = rate;
    });
}

pub fn seeked() {
    with_state(|s| s.epoch += 1);
}

/// 进出全屏：换字号档位，轨道数随之重算。
pub fn set_fullscreen(on: bool) {
    with_state(|s| {
        if s.fullscreen == on {
            return;
        }
        s.fullscreen = on;
        let o = options(on);
        if let Some(app) = s.app.upgrade() {
            apply_style(&app, &o);
        }
        s.layout.set_options(o);
        clear_screen(s);
    });
}

/// 播放器的一个快照。
pub fn on_progress(position_ms: u64, playing: bool) {
    let position = i32::try_from(position_ms).unwrap_or(i32::MAX);
    let need = with_state(|s| {
        s.engine.as_ref()?;
        sync_clock(s, position_ms as f64, playing);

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
    let predicted = now_ms(s);
    if !playing || !s.playing || (predicted - reported).abs() > RESYNC_MS {
        s.base_ms = reported;
        s.base_at = Instant::now();
    } else {
        // 连续播放中：保留外推的时钟，只把基点挪到现在，免得误差累积。
        s.base_ms = predicted;
        s.base_at = Instant::now();
    }
    if playing != s.playing {
        s.playing = playing;
        if playing {
            s.timer.start(slint::TimerMode::Repeated, FRAME, tick);
        } else {
            s.timer.stop();
        }
    }
    push_clock(s);
}

fn now_ms(s: &State) -> f64 {
    if s.playing {
        s.base_ms + s.base_at.elapsed().as_secs_f64() * 1000.0 * s.rate
    } else {
        s.base_ms
    }
}

fn tick() {
    with_state(push_clock);
}

fn push_clock(s: &mut State) {
    let now = now_ms(s);
    // 到点的移走。从后往前删，下标不乱。
    let now_i = now as i64;
    for i in (0..s.ends.len()).rev() {
        if s.ends[i] <= now_i {
            s.ends.remove(i);
            s.items.remove(i);
        }
    }
    if let Some(app) = s.app.upgrade() {
        app.global::<Danmaku>().set_clock(now as f32);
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
        let width =
            layout::estimate_width(&p.elem.content, p.count, opts.font_size, opts.stroke_width);
        let Some(placed) = s.layout.place(now, kind, width, p.is_self) else {
            continue;
        };
        let rgb = opts.display_color(p.elem.color);
        s.items.push(DanmakuItem {
            text: SharedString::from(p.elem.content.as_str()),
            badge: if p.count > 1 {
                format!("({})", p.count).into()
            } else {
                SharedString::new()
            },
            color: slint::Color::from_rgb_u8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8),
            x: placed.x,
            y: placed.y,
            speed: placed.speed,
            start: placed.start_ms as f32,
            self_send: p.is_self,
        });
        s.ends.push(placed.end_ms);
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
