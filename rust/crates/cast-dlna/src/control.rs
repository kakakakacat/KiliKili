//! 对设备发 HTTP：拉设备描述、调 AVTransport 动作。
//!
//! 请求头与超时照搬基线 `dlna_dart` 0.1.2 的 `DLNAHttp` / `DLNADevice.request`：
//! `SOAPAction` 带引号、`Content-Type: text/xml; charset="utf-8"`、15 秒超时。

use std::time::Duration;

use crate::description::{DlnaDevice, parse_description};
use crate::error::{DlnaError, DlnaErrorKind};
use crate::soap::{self, PositionInfo, TransportInfo};

/// 与基线 `DLNAHttp._timeout` 一致。
const TIMEOUT: Duration = Duration::from_secs(15);

/// 基线是 Dart `HttpClient` 发的，带它的默认 UA。各家电视按 UA 分支的不多，
/// 但没有设备可测，宁可让请求面与跑过实测的基线一致。
const USER_AGENT: &str = "Dart/3.6 (dart:io)";

/// 错误详情里最多带多少字节的应答原文。
const DETAIL_BODY_LIMIT: usize = 200;

/// 对局域网设备发请求的客户端。内部是 `reqwest::Client`，克隆廉价，可共享。
#[derive(Debug, Clone)]
pub struct DlnaClient {
    http: reqwest::Client,
}

impl DlnaClient {
    /// # Errors
    /// HTTP 客户端建不起来（TLS 后端初始化失败之类）→ `Network`。
    pub fn new() -> Result<Self, DlnaError> {
        let http = reqwest::Client::builder()
            // 设备都在局域网里，走代理只会连不上。基线的 `HttpClient` 也是直连，
            // 不读应用里给 B 站接口配的代理。
            .no_proxy()
            .timeout(TIMEOUT)
            .user_agent(USER_AGENT)
            .no_brotli()
            .build()
            .map_err(DlnaError::network)?;
        Ok(Self { http })
    }

    /// 拉设备描述并解析。
    ///
    /// # Errors
    /// 连不上 / 非 2xx / 描述解析失败。
    pub async fn fetch_description(&self, location: &str) -> Result<DlnaDevice, DlnaError> {
        let resp = self
            .http
            .get(location)
            .send()
            .await
            .map_err(DlnaError::network)?;
        let status = resp.status();
        let body = read_body(resp).await?;
        if !status.is_success() {
            return Err(http_error(status.as_u16(), &body));
        }
        parse_description(&body, location)
    }

    async fn action(
        &self,
        control_url: &str,
        action: &str,
        body: String,
    ) -> Result<String, DlnaError> {
        let resp = self
            .http
            .post(control_url)
            .header("SOAPAction", soap::soap_action(action))
            .header("Content-Type", "text/xml; charset=\"utf-8\"")
            .body(body)
            .send()
            .await
            .map_err(DlnaError::network)?;
        let status = resp.status();
        let text = read_body(resp).await?;
        if status.is_success() {
            return Ok(text);
        }
        Err(http_error(status.as_u16(), &text))
    }

    /// 设置要播的地址。设备收到后通常进 `TRANSITIONING` / `STOPPED`，还要
    /// 再 [`Self::play`]。
    ///
    /// # Errors
    /// 见 [`DlnaError`]。
    pub async fn set_av_transport_uri(
        &self,
        control_url: &str,
        media_url: &str,
        title: &str,
    ) -> Result<(), DlnaError> {
        let body = soap::set_av_transport_uri(media_url, title, now_unix_ms());
        self.action(control_url, "SetAVTransportURI", body)
            .await
            .map(drop)
    }

    /// # Errors
    /// 见 [`DlnaError`]。
    pub async fn play(&self, control_url: &str) -> Result<(), DlnaError> {
        self.action(control_url, "Play", soap::play())
            .await
            .map(drop)
    }

    /// # Errors
    /// 见 [`DlnaError`]。
    pub async fn pause(&self, control_url: &str) -> Result<(), DlnaError> {
        self.action(control_url, "Pause", soap::pause())
            .await
            .map(drop)
    }

    /// # Errors
    /// 见 [`DlnaError`]。
    pub async fn stop(&self, control_url: &str) -> Result<(), DlnaError> {
        self.action(control_url, "Stop", soap::stop())
            .await
            .map(drop)
    }

    /// 跳到绝对位置（秒）。
    ///
    /// # Errors
    /// 见 [`DlnaError`]。
    pub async fn seek(&self, control_url: &str, position_secs: u64) -> Result<(), DlnaError> {
        self.action(control_url, "Seek", soap::seek(position_secs))
            .await
            .map(drop)
    }

    /// # Errors
    /// 见 [`DlnaError`]；应答不是 XML → `Protocol`。
    pub async fn position_info(&self, control_url: &str) -> Result<PositionInfo, DlnaError> {
        let body = self
            .action(control_url, "GetPositionInfo", soap::get_position_info())
            .await?;
        soap::parse_position_info(&body)
    }

    /// # Errors
    /// 见 [`DlnaError`]；应答不是 XML → `Protocol`。
    pub async fn transport_info(&self, control_url: &str) -> Result<TransportInfo, DlnaError> {
        let body = self
            .action(control_url, "GetTransportInfo", soap::get_transport_info())
            .await?;
        soap::parse_transport_info(&body)
    }

    /// 投送：先设地址再播放。`previous` 是上一台在投的设备，顺手暂停它。
    ///
    /// 暂停上一台**不等结果、不报错**，与基线（`_lastDevice?.pause()` 不
    /// await）一致：上一台可能已经关机或离开局域网，不该因此投不出去。
    /// 换设备时停不停旧的是两端都要一致的决定，所以放在这里而不是宿主。
    ///
    /// # Errors
    /// 只报目标设备的失败。
    pub async fn cast(
        &self,
        control_url: &str,
        previous: Option<&str>,
        media_url: &str,
        title: &str,
    ) -> Result<(), DlnaError> {
        if let Some(prev) = previous.filter(|p| *p != control_url) {
            let client = self.clone();
            let prev = prev.to_owned();
            tokio::spawn(async move {
                if let Err(e) = client.pause(&prev).await {
                    tracing::debug!(error = %e, "暂停上一台投屏设备失败，忽略");
                }
            });
        }
        self.set_av_transport_uri(control_url, media_url, title)
            .await?;
        self.play(control_url).await
    }
}

/// 设备的应答按 UTF-8 读；坏字节替换掉而不是整次失败（基线的 `utf8.decoder`
/// 会抛，一台编码不规范的电视就整个不能用）。
async fn read_body(resp: reqwest::Response) -> Result<String, DlnaError> {
    let bytes = resp.bytes().await.map_err(DlnaError::network)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn http_error(status: u16, body: &str) -> DlnaError {
    let (code, desc) = soap::parse_fault(body);
    let detail = match desc {
        Some(desc) => format!("HTTP {status}: {desc}"),
        None => {
            let mut end = body.len().min(DETAIL_BODY_LIMIT);
            while !body.is_char_boundary(end) {
                end -= 1;
            }
            format!("HTTP {status}: {}", &body[..end])
        }
    };
    DlnaError {
        kind: DlnaErrorKind::Remote,
        detail,
        code: code.or(Some(i64::from(status))),
    }
}

fn now_unix_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}
