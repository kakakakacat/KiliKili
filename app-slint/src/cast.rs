//! 投屏页（#391）：把 `ui/cast.slint` 的 `Cast` 全局接到 `cast-dlna` 与
//! `bili_api::tv_play_url` 上。
//!
//! 对齐 Flutter：`VideoDetailController.onCast`（取 TV 整段流、CDN 选路、
//! 稿件标题）+ `DLNAPage`（开始搜索、轮询快照、点设备投送、换设备时由
//! `cast-dlna` 顺手暂停上一台）。发现节奏、设备挑选、控制报文全在
//! `cast-dlna`，这里只管：什么时候开始 / 停止、把快照摆上去、把点击变成
//! 控制动作。
//!
//! Flutter 页没有遥控；issue 要求的播放 / 暂停 / 停止 / 进度在这里加，
//! 状态每秒查一次（`GetPositionInfo` + `GetTransportInfo`），只在页面开着且
//! 有在投的设备时查。关页面不停电视（基线离开投屏页也不停）。
//!
//! 线程：状态只在 UI 线程上碰（thread_local）；网络在 tokio 上，结果经
//! `invoke_from_event_loop` 回来，用 `generation` 丢掉过期的。
//!
//! 账号：按 TV 取流接口选 `Accounts.video`，Cookie 与 access_key 来自同一账号。

use std::cell::RefCell;
use std::sync::Arc;
use std::time::Duration;

use bili_api::tv_play_url::{TvPlayUrlRequest, TvSigning};
use cast_dlna::{
    DEFAULT_SEARCH_TIMEOUT, Discovery, DlnaClient, DlnaDevice, PositionInfo, TransportInfo,
    TransportState,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::session::Session;
use crate::{AppWindow, Cast, CastDevice, Player};

/// 轮询发现快照的间隔（同 Flutter `_pollInterval`）。只影响设备出现在列表
/// 里的延迟；发 M-SEARCH 的节奏与 20 秒后停止由 `cast-dlna` 定。
const POLL: Duration = Duration::from_millis(300);
/// 遥控查设备状态的间隔。
const STATUS_POLL: Duration = Duration::from_secs(1);

struct Media {
    url: String,
    title: String,
}

struct Current {
    key: String,
    control_url: String,
    duration_secs: u64,
}

struct State {
    app: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    client: Option<DlnaClient>,
    /// 开页、刷新、关页都加一；回来的异步结果对不上就丢。
    generation: u64,
    media: Option<Media>,
    discovery: Option<Arc<Discovery>>,
    devices: Vec<DlnaDevice>,
    poll: slint::Timer,
    current: Option<Current>,
    status: slint::Timer,
    status_inflight: bool,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|cell| {
        let mut guard = cell.try_borrow_mut().ok()?;
        guard.as_mut().map(f)
    })
}

/// 接到窗口上。启动时在 UI 线程调一次。
pub fn install(app: &AppWindow, rt: Handle, session: Arc<Session>) {
    STATE.set(Some(State {
        app: app.as_weak(),
        rt,
        session,
        client: None,
        generation: 0,
        media: None,
        discovery: None,
        devices: Vec::new(),
        poll: slint::Timer::default(),
        current: None,
        status: slint::Timer::default(),
        status_inflight: false,
    }));
    let ui = app.global::<Cast>();
    ui.on_open(open);
    ui.on_close(close);
    ui.on_refresh(refresh);
    ui.on_cast(|i| cast(usize::try_from(i).unwrap_or(usize::MAX)));
    ui.on_toggle_pause(toggle_pause);
    ui.on_stop(stop);
    ui.on_seek(seek);
}

fn ui(s: &State) -> Option<AppWindow> {
    s.app.upgrade()
}

fn toast(s: &State, text: &str) {
    if let Some(app) = ui(s) {
        let raised = app.global::<Player>().get_fullscreen();
        crate::toast::show(&app, text, raised);
    }
}

fn client(s: &mut State) -> Result<DlnaClient, String> {
    if let Some(c) = &s.client {
        return Ok(c.clone());
    }
    let c = DlnaClient::new().map_err(|e| e.detail)?;
    s.client = Some(c.clone());
    Ok(c)
}

/// 播放器顶栏的投屏按钮：取 TV 整段流，拿到后开始搜设备。
fn open() {
    let Some(target) = crate::player::cast_target() else {
        return;
    };
    let (aid, title) = crate::detail::video_info(&target.bvid).unwrap_or_default();
    let aid = if aid > 0 {
        aid
    } else {
        bili_protocol::bvid::bv_to_av(&target.bvid).unwrap_or(0)
    };
    // 基线进投屏页时暂停本机播放（`didPushNext`）。
    crate::player::pause();
    let job = with_state(|s| {
        s.generation += 1;
        reset(s);
        s.media = None;
        if let Some(app) = ui(s) {
            let c = app.global::<Cast>();
            c.set_shown(true);
            c.set_preparing(true);
        }
        (s.generation, s.rt.clone(), s.session.clone())
    });
    let Some((generation, rt, session)) = job else {
        return;
    };
    let request = TvPlayUrlRequest {
        cid: target.cid,
        aid,
        // Slint 详情页目前只有 UGC；番剧 / 影视接进来时传 ep id。
        ep_id: None,
        qn: Some(target.quality),
    };
    let cdn = target.cdn;
    rt.spawn(async move {
        let anon = session.get().await;
        let transport = bili_api::transport_reqwest::ReqwestTransport::new(Default::default());
        // 模块 4 已接入账号：同 Flutter 投屏取流，凭据必须来自同一个 video 槽位。
        let account = session.account_for(bili_api::tv_play_url::path::TV_PLAY_URL);
        let ctx = account
            .as_ref()
            .and_then(bili_api::account_request::web_context)
            .unwrap_or_else(|| Session::anonymous_context(&anon));
        let access_key = bili_api::account_request::access_key(account.as_ref());
        let signing = TvSigning {
            appkey: bili_api::defaults::APP_KEY,
            appsec: bili_api::defaults::APP_SEC,
            access_key: access_key.as_deref(),
            ts: chrono::Local::now().timestamp(),
        };
        let result = bili_api::tv_play_url::fetch(&transport, &ctx, &request, &signing)
            .await
            .map(|urls| bili_core::cdn::pick_cdn_url(&urls, cdn, false, false))
            .map_err(|e| e.to_string());
        let _ = slint::invoke_from_event_loop(move || prepared(generation, result, title));
    });
}

fn prepared(generation: u64, result: Result<String, String>, title: String) {
    with_state(|s| {
        if generation != s.generation {
            return;
        }
        let message = match result {
            Ok(url) if !url.is_empty() => {
                s.media = Some(Media { url, title });
                if let Some(app) = ui(s) {
                    app.global::<Cast>().set_preparing(false);
                }
                start_search(s);
                return;
            }
            // 基线：取到了但没有整段流 → 「不支持投屏」，不进页面。
            Ok(_) => "不支持投屏".to_owned(),
            Err(e) => e,
        };
        eprintln!("[cast] 取投屏地址失败：{message}");
        hide(s);
        toast(s, &message);
    });
}

/// 刷新（顶栏按钮 / 「重试」）：清空列表重搜（基线 `_onSearch`）。
fn refresh() {
    with_state(|s| {
        if s.media.is_none() {
            return;
        }
        s.generation += 1;
        s.poll.stop();
        if let Some(d) = s.discovery.take() {
            d.stop();
        }
        s.devices.clear();
        show_devices(s);
        start_search(s);
    });
}

fn start_search(s: &mut State) {
    let client = match client(s) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("[cast] 建 DLNA 客户端失败：{e}");
            return search_failed(s);
        }
    };
    if let Some(app) = ui(s) {
        let c = app.global::<Cast>();
        c.set_searching(true);
        c.set_error(SharedString::new());
    }
    let generation = s.generation;
    s.rt.spawn(async move {
        let result = Discovery::start(client, DEFAULT_SEARCH_TIMEOUT).await;
        let _ = slint::invoke_from_event_loop(move || {
            with_state(|s| {
                if generation != s.generation {
                    return;
                }
                match result {
                    Ok(d) => {
                        s.discovery = Some(Arc::new(d));
                        s.poll.start(slint::TimerMode::Repeated, POLL, poll);
                    }
                    Err(e) => {
                        eprintln!("[cast] 开始搜索失败：{}", e.detail);
                        search_failed(s);
                    }
                }
            });
        });
    });
}

fn search_failed(s: &State) {
    if let Some(app) = ui(s) {
        let c = app.global::<Cast>();
        c.set_searching(false);
        // 文案同 Flutter。
        c.set_error("搜索设备失败，请检查网络后重试".into());
    }
}

fn poll() {
    with_state(|s| {
        let Some(d) = &s.discovery else { return };
        let snapshot = d.snapshot();
        if snapshot.devices != s.devices {
            s.devices = snapshot.devices;
            show_devices(s);
        }
        if !snapshot.searching {
            s.poll.stop();
            if let Some(app) = ui(s) {
                app.global::<Cast>().set_searching(false);
            }
        }
    });
}

fn show_devices(s: &State) {
    let Some(app) = ui(s) else { return };
    let c = app.global::<Cast>();
    let rows: Vec<CastDevice> = s
        .devices
        .iter()
        .map(|d| CastDevice {
            name: d.friendly_name.clone().into(),
            detail: d.key.clone().into(),
            castable: d.av_transport_url.is_some(),
        })
        .collect();
    c.set_devices(ModelRc::new(VecModel::from(rows)));
    c.set_current(current_index(s));
}

fn current_index(s: &State) -> i32 {
    s.current
        .as_ref()
        .and_then(|cur| s.devices.iter().position(|d| d.key == cur.key))
        .and_then(|i| i32::try_from(i).ok())
        .unwrap_or(-1)
}

/// 点设备：投送当前视频，换设备时 `cast-dlna` 顺手暂停上一台。
fn cast(index: usize) {
    with_state(|s| {
        let Some(device) = s.devices.get(index).cloned() else {
            return;
        };
        let Some(control_url) = device.av_transport_url.clone() else {
            return toast(s, "该设备不支持投屏");
        };
        let Some(media) = &s.media else { return };
        let (url, title) = (media.url.clone(), media.title.clone());
        let client = match client(s) {
            Ok(c) => c,
            Err(e) => return toast(s, &format!("投屏失败：{e}")),
        };
        let previous = s.current.take().map(|c| c.control_url);
        s.current = Some(Current {
            key: device.key.clone(),
            control_url: control_url.clone(),
            duration_secs: 0,
        });
        if let Some(app) = ui(s) {
            let c = app.global::<Cast>();
            c.set_current(current_index(s));
            c.set_device_name(device.friendly_name.clone().into());
            c.set_state_text("投送中…".into());
            c.set_playing(false);
            c.set_progress(0.0);
            c.set_seekable(false);
            c.set_position_text("00:00".into());
            c.set_duration_text("00:00".into());
        }
        s.status.stop();
        let key = device.key;
        s.rt.spawn(async move {
            let result = client
                .cast(&control_url, previous.as_deref(), &url, &title)
                .await;
            let _ = slint::invoke_from_event_loop(move || cast_done(&key, result));
        });
    });
}

fn cast_done(key: &str, result: Result<(), cast_dlna::DlnaError>) {
    with_state(|s| {
        if s.current.as_ref().is_none_or(|c| c.key != key) {
            return;
        }
        match result {
            Ok(()) => {
                if let Some(app) = ui(s) {
                    let c = app.global::<Cast>();
                    c.set_state_text("已投送".into());
                    c.set_playing(true);
                }
                s.status
                    .start(slint::TimerMode::Repeated, STATUS_POLL, query_status);
            }
            Err(e) => {
                // 基线这里的异常没人接；#390 起提示并取消高亮，两端一致。
                s.current = None;
                if let Some(app) = ui(s) {
                    app.global::<Cast>().set_current(-1);
                }
                toast(s, &format!("投屏失败：{}", e.detail));
            }
        }
    });
}

fn query_status() {
    let job = with_state(|s| {
        if s.status_inflight {
            return None;
        }
        let cur = s.current.as_ref()?;
        let client = s.client.clone()?;
        s.status_inflight = true;
        Some((
            client,
            cur.key.clone(),
            cur.control_url.clone(),
            s.rt.clone(),
        ))
    })
    .flatten();
    let Some((client, key, control_url, rt)) = job else {
        return;
    };
    rt.spawn(async move {
        let transport = client.transport_info(&control_url).await;
        let position = client.position_info(&control_url).await;
        let _ = slint::invoke_from_event_loop(move || status_done(&key, transport, position));
    });
}

fn status_done(
    key: &str,
    transport: Result<TransportInfo, cast_dlna::DlnaError>,
    position: Result<PositionInfo, cast_dlna::DlnaError>,
) {
    with_state(|s| {
        s.status_inflight = false;
        let Some(cur) = s.current.as_mut().filter(|c| c.key == key) else {
            return;
        };
        let Some(app) = s.app.upgrade() else { return };
        let c = app.global::<Cast>();
        // 查不到状态不算失败（不少电视不实现这两个动作），保留上一次的显示。
        if let Ok(t) = transport {
            c.set_state_text(state_text(&t).into());
            c.set_playing(matches!(
                t.state,
                TransportState::Playing | TransportState::Transitioning
            ));
        }
        if let Ok(p) = position {
            cur.duration_secs = p.track_duration_secs;
            c.set_seekable(p.track_duration_secs > 0);
            c.set_progress(progress(p.rel_time_secs, p.track_duration_secs));
            c.set_position_text(clock(p.rel_time_secs).into());
            c.set_duration_text(clock(p.track_duration_secs).into());
        }
    });
}

fn state_text(t: &TransportInfo) -> String {
    match t.state {
        TransportState::Playing => "播放中".to_owned(),
        TransportState::Paused => "已暂停".to_owned(),
        TransportState::Stopped => "已停止".to_owned(),
        TransportState::Transitioning => "缓冲中".to_owned(),
        TransportState::NoMedia => "未在播放".to_owned(),
        TransportState::Unknown => t.raw_state.clone(),
    }
}

fn progress(position_secs: u64, duration_secs: u64) -> f32 {
    if duration_secs == 0 {
        return 0.0;
    }
    (position_secs as f64 / duration_secs as f64).clamp(0.0, 1.0) as f32
}

fn clock(secs: u64) -> String {
    bili_core::display_format::duration(i64::try_from(secs).unwrap_or(i64::MAX))
}

/// 遥控动作。
#[derive(Debug, Clone, Copy)]
enum Action {
    Play,
    Pause,
    Stop,
    /// 跳到第几秒；带上时长，成功后就地更新进度条。
    Seek {
        target: u64,
        duration: u64,
    },
}

/// 对在投的设备发一个动作，失败提示，成功后更新界面。
fn control(action: Action) {
    let job = with_state(|s| {
        let cur = s.current.as_ref()?;
        let client = s.client.clone()?;
        Some((
            client,
            cur.key.clone(),
            cur.control_url.clone(),
            s.rt.clone(),
        ))
    })
    .flatten();
    let Some((client, key, url, rt)) = job else {
        return;
    };
    rt.spawn(async move {
        let result = match action {
            Action::Play => client.play(&url).await,
            Action::Pause => client.pause(&url).await,
            Action::Stop => client.stop(&url).await,
            Action::Seek { target, .. } => client.seek(&url, target).await,
        };
        let _ = slint::invoke_from_event_loop(move || control_done(&key, action, result));
    });
}

fn control_done(key: &str, action: Action, result: Result<(), cast_dlna::DlnaError>) {
    with_state(|s| {
        if s.current.as_ref().is_none_or(|c| c.key != key) {
            return;
        }
        if let Err(e) = result {
            return toast(s, &format!("操作失败：{}", e.detail));
        }
        let Some(app) = ui(s) else { return };
        let c = app.global::<Cast>();
        match action {
            Action::Play => {
                c.set_playing(true);
                c.set_state_text("播放中".into());
            }
            Action::Pause => {
                c.set_playing(false);
                c.set_state_text("已暂停".into());
            }
            // 停止 = 结束这次投送：取消高亮、收起遥控，之后可以再点同一台重投。
            Action::Stop => {
                s.current = None;
                s.status.stop();
                c.set_current(-1);
            }
            Action::Seek { target, duration } => {
                c.set_progress(progress(target, duration));
                c.set_position_text(clock(target).into());
            }
        }
    });
}

fn toggle_pause() {
    let playing = with_state(|s| ui(s).map(|a| a.global::<Cast>().get_playing()))
        .flatten()
        .unwrap_or(false);
    control(if playing { Action::Pause } else { Action::Play });
}

fn stop() {
    control(Action::Stop);
}

fn seek(fraction: f32) {
    let Some(duration) = with_state(|s| s.current.as_ref().map(|c| c.duration_secs)).flatten()
    else {
        return;
    };
    if duration == 0 {
        return;
    }
    let target = (f64::from(fraction.clamp(0.0, 1.0)) * duration as f64) as u64;
    control(Action::Seek { target, duration });
}

/// 关页面：停搜、停查状态。不停电视（基线离开投屏页也不停）。
fn close() {
    with_state(|s| {
        s.generation += 1;
        hide(s);
    });
}

fn hide(s: &mut State) {
    reset(s);
    if let Some(app) = ui(s) {
        app.global::<Cast>().set_shown(false);
    }
}

fn reset(s: &mut State) {
    s.poll.stop();
    s.status.stop();
    if let Some(d) = s.discovery.take() {
        d.stop();
    }
    s.devices.clear();
    s.current = None;
    s.status_inflight = false;
    if let Some(app) = ui(s) {
        let c = app.global::<Cast>();
        c.set_preparing(false);
        c.set_searching(false);
        c.set_error(SharedString::new());
        c.set_devices(ModelRc::default());
        c.set_current(-1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_is_clamped_and_safe_without_duration() {
        assert!((progress(30, 120) - 0.25).abs() < f32::EPSILON);
        assert!(progress(10, 0).abs() < f32::EPSILON);
        assert!((progress(200, 100) - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn unknown_state_shows_the_raw_value() {
        let t = TransportInfo {
            state: TransportState::Unknown,
            raw_state: "CUSTOM".to_owned(),
            status: "OK".to_owned(),
        };
        assert_eq!(state_text(&t), "CUSTOM");
    }
}
