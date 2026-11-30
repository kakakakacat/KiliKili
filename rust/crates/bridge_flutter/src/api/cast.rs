//! 投屏（#390）：TV 取流与 DLNA 发现 / 控制的 Dart 导出面。
//!
//! 实现分别在 `bili_api::tv_play_url` 与 `cast-dlna`；这里只做类型转换与
//! 会话表。Slint 宿主直接用那两个 crate，不经过这一层。
//!
//! ## 发现为什么是「开始 / 轮询 / 停止」而不是 FRB Stream
//!
//! 与直播弹幕（`live_danmaku.rs`）同一个形状：Rust 持有会话，Dart 按自己的
//! 节奏取快照。会话按 id 存在进程级表里，页面销毁时 `stop` 掉；忘了 stop
//! 也只是 20 秒后自然停下、多占一点内存，不会一直发组播。

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use bili_api::http::RequestContext;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_api::tv_play_url::{self, TvPlayUrlRequest as ApiTvPlayUrlRequest, TvSigning};
use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::redact::Redacted;
use cast_dlna::{DEFAULT_SEARCH_TIMEOUT, Discovery, DlnaClient, DlnaError, DlnaErrorKind};
use flutter_rust_bridge::frb;

use super::init;
use super::transport::TransportSettings;

// ------------------------------------------------------------------ TV 取流

/// 要投哪一集。`ep_id` 有值按番剧 / 影视取，否则按 UGC 取（二选一的规则在
/// `bili_api::tv_play_url`）。
#[derive(Debug, Clone)]
pub struct TvPlayUrlRequest {
    pub cid: i64,
    pub aid: i64,
    pub ep_id: Option<i64>,
    /// 当前清晰度；`None` 用 80。
    pub qn: Option<i64>,
}

/// 第一段整段流的候选地址。`data` 为空列表表示这一集没有可投的整段流。
#[derive(Debug, Clone)]
pub struct TvPlayUrlResult {
    pub data: Option<Vec<String>>,
    pub error_kind: Option<String>,
    pub error_detail: Option<String>,
    pub error_code: Option<i64>,
}

/// 投屏取流。
///
/// 账号必须是 **video**（与 `ApiType.apiTypeSet` 一致）：`cookie` / `headers`
/// / `access_key` 都按它取。`base_url` 是 `api.bilibili.com`，不是 app 网关。
#[allow(clippy::too_many_arguments)]
pub async fn fetch_tv_play_url(
    base_url: String,
    request: TvPlayUrlRequest,
    appkey: String,
    appsec: String,
    access_key: Option<String>,
    ts: i64,
    cookie: Option<String>,
    headers: Vec<(String, String)>,
    timeout_ms: u64,
    transport: TransportSettings,
) -> TvPlayUrlResult {
    let transport = ReqwestTransport::new(transport.to_config());
    let ctx = RequestContext {
        base_url,
        cookie: cookie.map(Redacted::new),
        // 只读路径：csrf 只有写操作用得上（ADR-013 决策四）。
        csrf: None,
        headers,
        timeout: Duration::from_millis(timeout_ms),
    };
    let req = ApiTvPlayUrlRequest {
        cid: request.cid,
        aid: request.aid,
        ep_id: request.ep_id,
        qn: request.qn,
    };
    let joined = init::runtime()
        .spawn(async move {
            let signing = TvSigning {
                appkey: &appkey,
                appsec: &appsec,
                access_key: access_key.as_deref(),
                ts,
            };
            tv_play_url::fetch(&transport, &ctx, &req, &signing).await
        })
        .await;
    let result =
        joined.unwrap_or_else(|_| Err(DomainError::new(ErrorKind::Network, "投屏取流任务未完成")));
    match result {
        Ok(urls) => TvPlayUrlResult {
            data: Some(urls),
            error_kind: None,
            error_detail: None,
            error_code: None,
        },
        Err(e) => TvPlayUrlResult {
            data: None,
            error_kind: Some(e.kind().to_string()),
            error_detail: Some(e.detail().to_owned()),
            error_code: e.code(),
        },
    }
}

// ------------------------------------------------------------------ DLNA

/// 发现到的一台设备。
#[derive(Debug, Clone)]
pub struct DlnaDevice {
    /// 设备身份（`URLBase`），可作列表 key 与副标题。
    pub key: String,
    pub location: String,
    pub friendly_name: String,
    pub device_type: String,
    /// AVTransport 控制地址，传给 `dlna_cast` 等控制函数。`None` 表示这台
    /// 设备不能投送（仍会列出，理由见 `cast_dlna::DlnaDevice`）。
    pub av_transport_url: Option<String>,
}

impl From<cast_dlna::DlnaDevice> for DlnaDevice {
    fn from(d: cast_dlna::DlnaDevice) -> Self {
        Self {
            key: d.key,
            location: d.location,
            friendly_name: d.friendly_name,
            device_type: d.device_type,
            av_transport_url: d.av_transport_url,
        }
    }
}

#[derive(Debug, Clone)]
pub struct DlnaDiscoverySnapshot {
    /// 按首次发现的先后排列。
    pub devices: Vec<DlnaDevice>,
    /// 为 `false` 后列表不再变化，宿主可以停止轮询。
    pub searching: bool,
}

#[derive(Debug, Clone)]
pub struct DlnaDiscoveryStartResult {
    /// 会话 id，交给 `dlna_discovery_poll` / `dlna_discovery_stop`。
    pub data: Option<i64>,
    pub error_kind: Option<String>,
    pub error_detail: Option<String>,
    pub error_code: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct DlnaDiscoveryPollResult {
    pub data: Option<DlnaDiscoverySnapshot>,
    pub error_kind: Option<String>,
    pub error_detail: Option<String>,
    pub error_code: Option<i64>,
}

/// 没有载荷的控制动作，`error_kind == null` 即成功。
#[derive(Debug, Clone)]
pub struct DlnaActionResult {
    pub error_kind: Option<String>,
    pub error_detail: Option<String>,
    /// UPnP `errorCode`（如 701）或 HTTP 状态码。
    pub error_code: Option<i64>,
}

/// 秒数用 `i64` 而不是 `u64`：FRB 把 `u64` 映射成 Dart 的 `BigInt`，宿主拿来
/// 画进度条还得再转一次。几十年的时长也远在 `i64` 范围内。
#[derive(Debug, Clone)]
pub struct DlnaPositionInfo {
    pub track_duration_secs: i64,
    pub rel_time_secs: i64,
    pub track_uri: String,
}

#[derive(Debug, Clone)]
pub struct DlnaPositionResult {
    pub data: Option<DlnaPositionInfo>,
    pub error_kind: Option<String>,
    pub error_detail: Option<String>,
    pub error_code: Option<i64>,
}

#[derive(Debug, Clone, Copy)]
pub enum DlnaTransportState {
    Playing,
    Paused,
    Stopped,
    Transitioning,
    NoMedia,
    Unknown,
}

#[derive(Debug, Clone)]
pub struct DlnaTransportInfo {
    pub state: DlnaTransportState,
    /// 设备原样报的状态字符串，排查用。
    pub raw_state: String,
    pub status: String,
}

#[derive(Debug, Clone)]
pub struct DlnaTransportResult {
    pub data: Option<DlnaTransportInfo>,
    pub error_kind: Option<String>,
    pub error_detail: Option<String>,
    pub error_code: Option<i64>,
}

static NEXT_SESSION: AtomicI64 = AtomicI64::new(1);
static SESSIONS: OnceLock<Mutex<HashMap<i64, Discovery>>> = OnceLock::new();
static CLIENT: Mutex<Option<DlnaClient>> = Mutex::new(None);

fn sessions() -> &'static Mutex<HashMap<i64, Discovery>> {
    SESSIONS.get_or_init(Default::default)
}

/// 进程内共用一个客户端（连接池随之复用）。建失败不缓存，下次再试。
fn client() -> Result<DlnaClient, DlnaError> {
    let mut slot = CLIENT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(c) = slot.as_ref() {
        return Ok(c.clone());
    }
    let c = DlnaClient::new()?;
    *slot = Some(c.clone());
    Ok(c)
}

fn join_failed() -> DlnaError {
    DlnaError::new(DlnaErrorKind::Network, "投屏工作任务未完成")
}

/// 开始一轮发现（默认 20 秒，`cast_dlna::DEFAULT_SEARCH_TIMEOUT`）。
///
/// Android 的本地网络权限（`Permission.accessLocalNetwork`）由宿主在调用前申请。
pub async fn dlna_discovery_start() -> DlnaDiscoveryStartResult {
    let started = match client() {
        Ok(client) => init::runtime()
            .spawn(Discovery::start(client, DEFAULT_SEARCH_TIMEOUT))
            .await
            .unwrap_or_else(|_| Err(join_failed())),
        Err(e) => Err(e),
    };
    match started {
        Ok(discovery) => {
            let id = NEXT_SESSION.fetch_add(1, Ordering::Relaxed);
            sessions()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(id, discovery);
            DlnaDiscoveryStartResult {
                data: Some(id),
                error_kind: None,
                error_detail: None,
                error_code: None,
            }
        }
        Err(e) => DlnaDiscoveryStartResult {
            data: None,
            error_kind: Some(e.kind.to_string()),
            error_detail: Some(e.detail),
            error_code: e.code,
        },
    }
}

/// 取当前快照。会话已被 stop 或不存在时报 `cancelled`。
#[frb(sync)]
pub fn dlna_discovery_poll(session_id: i64) -> DlnaDiscoveryPollResult {
    let guard = sessions()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match guard.get(&session_id) {
        Some(d) => {
            let s = d.snapshot();
            DlnaDiscoveryPollResult {
                data: Some(DlnaDiscoverySnapshot {
                    devices: s.devices.into_iter().map(Into::into).collect(),
                    searching: s.searching,
                }),
                error_kind: None,
                error_detail: None,
                error_code: None,
            }
        }
        None => DlnaDiscoveryPollResult {
            data: None,
            error_kind: Some("cancelled".into()),
            error_detail: Some("投屏搜索会话已结束".into()),
            error_code: None,
        },
    }
}

/// 停止并丢弃会话。重复调用无副作用。
#[frb(sync)]
pub fn dlna_discovery_stop(session_id: i64) {
    let removed = sessions()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(&session_id);
    if let Some(d) = removed {
        d.stop();
    }
}

async fn run_action<T, F, Fut>(f: F) -> Result<T, DlnaError>
where
    T: Send + 'static,
    F: FnOnce(DlnaClient) -> Fut,
    Fut: std::future::Future<Output = Result<T, DlnaError>> + Send + 'static,
{
    let client = client()?;
    init::runtime()
        .spawn(f(client))
        .await
        .unwrap_or_else(|_| Err(join_failed()))
}

fn action_result(r: Result<(), DlnaError>) -> DlnaActionResult {
    match r {
        Ok(()) => DlnaActionResult {
            error_kind: None,
            error_detail: None,
            error_code: None,
        },
        Err(e) => DlnaActionResult {
            error_kind: Some(e.kind.to_string()),
            error_detail: Some(e.detail),
            error_code: e.code,
        },
    }
}

/// 投送：设地址再播放。`previous_control_url` 是上一台在投的设备，会被顺手
/// 暂停（不等结果、不报错）。
pub async fn dlna_cast(
    control_url: String,
    previous_control_url: Option<String>,
    media_url: String,
    title: String,
) -> DlnaActionResult {
    action_result(
        run_action(|c| async move {
            c.cast(
                &control_url,
                previous_control_url.as_deref(),
                &media_url,
                &title,
            )
            .await
        })
        .await,
    )
}

pub async fn dlna_play(control_url: String) -> DlnaActionResult {
    action_result(run_action(|c| async move { c.play(&control_url).await }).await)
}

pub async fn dlna_pause(control_url: String) -> DlnaActionResult {
    action_result(run_action(|c| async move { c.pause(&control_url).await }).await)
}

pub async fn dlna_stop(control_url: String) -> DlnaActionResult {
    action_result(run_action(|c| async move { c.stop(&control_url).await }).await)
}

/// 跳到绝对位置（秒）。
pub async fn dlna_seek(control_url: String, position_secs: i64) -> DlnaActionResult {
    // 负数按 0 处理：宿主拖动进度条拖过了头不该变成一次报错。
    let position_secs = u64::try_from(position_secs).unwrap_or(0);
    action_result(run_action(|c| async move { c.seek(&control_url, position_secs).await }).await)
}

pub async fn dlna_position_info(control_url: String) -> DlnaPositionResult {
    match run_action(|c| async move { c.position_info(&control_url).await }).await {
        Ok(p) => DlnaPositionResult {
            data: Some(DlnaPositionInfo {
                track_duration_secs: i64::try_from(p.track_duration_secs).unwrap_or(i64::MAX),
                rel_time_secs: i64::try_from(p.rel_time_secs).unwrap_or(i64::MAX),
                track_uri: p.track_uri,
            }),
            error_kind: None,
            error_detail: None,
            error_code: None,
        },
        Err(e) => DlnaPositionResult {
            data: None,
            error_kind: Some(e.kind.to_string()),
            error_detail: Some(e.detail),
            error_code: e.code,
        },
    }
}

pub async fn dlna_transport_info(control_url: String) -> DlnaTransportResult {
    match run_action(|c| async move { c.transport_info(&control_url).await }).await {
        Ok(t) => DlnaTransportResult {
            data: Some(DlnaTransportInfo {
                state: match t.state {
                    cast_dlna::TransportState::Playing => DlnaTransportState::Playing,
                    cast_dlna::TransportState::Paused => DlnaTransportState::Paused,
                    cast_dlna::TransportState::Stopped => DlnaTransportState::Stopped,
                    cast_dlna::TransportState::Transitioning => DlnaTransportState::Transitioning,
                    cast_dlna::TransportState::NoMedia => DlnaTransportState::NoMedia,
                    cast_dlna::TransportState::Unknown => DlnaTransportState::Unknown,
                },
                raw_state: t.raw_state,
                status: t.status,
            }),
            error_kind: None,
            error_detail: None,
            error_code: None,
        },
        Err(e) => DlnaTransportResult {
            data: None,
            error_kind: Some(e.kind.to_string()),
            error_detail: Some(e.detail),
            error_code: e.code,
        },
    }
}
