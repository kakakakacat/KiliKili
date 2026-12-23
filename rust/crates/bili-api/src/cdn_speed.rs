//! CDN 测速的取样与下载（#611，基线 `CdnSelectDialog`）。
//!
//! 判定（何时停、速度怎么写、失败怎么说）在 `bili_core::cdn_speed`；这里是
//! 取样片的流和真正的限时下载。

use bili_core::cdn_speed::{SAMPLE_BVID, SAMPLE_CID, SAMPLE_QN};
use bili_domain::error::{DomainError, ErrorKind};
use bili_protocol::risk::Entropy;

use crate::http::{HttpTransport, RequestContext};
use crate::request::PlayUrlParams;

/// 取样片 1080P 的第一路视频流，返回它的候选地址（主地址在前、备用依次在后）。
///
/// 基线 `_getSampleUrl`：`RustPlayUrl.fetch(cid, bvid, qn: 1080P, tryLook: false)`，
/// 取 `dash.video.first`。账号由调用方的 `ctx` 决定（取流槽位）。
///
/// # Errors
/// 取流失败，或响应里没有 DASH 视频流（基线「无法获取视频流」）。
pub async fn fetch_sample<T: HttpTransport, E: Entropy + ?Sized>(
    transport: &T,
    ctx: &RequestContext,
    entropy: &mut E,
    mixin_key: &str,
    wts: i64,
) -> Result<Vec<String>, DomainError> {
    let params = PlayUrlParams::ugc(SAMPLE_BVID, SAMPLE_CID, SAMPLE_QN);
    let play =
        crate::client::fetch_play_url(transport, ctx, &params, entropy, mixin_key, wts).await?;
    let stream = play
        .dash
        .and_then(|d| d.video)
        .and_then(|v| v.into_iter().next())
        .ok_or_else(|| DomainError::new(ErrorKind::Protocol, "无法获取视频流"))?;
    let urls: Vec<String> = stream
        .base_url
        .into_iter()
        .chain(stream.backup_url.unwrap_or_default())
        .filter(|u| !u.is_empty())
        .collect();
    if urls.is_empty() {
        return Err(DomainError::new(ErrorKind::Protocol, "无法获取视频流"));
    }
    Ok(urls)
}

#[cfg(feature = "reqwest-transport")]
pub use download::{measure, reach};

#[cfg(feature = "reqwest-transport")]
mod download {
    use std::sync::OnceLock;
    use std::time::{Duration, Instant};

    use bili_core::cdn_failover::Reach;
    use bili_core::cdn_speed::{Failure, Outcome, Progress, TIME_LIMIT, format_speed, progress};

    use crate::defaults::{PC_USER_AGENT, WWW_BASE_URL};
    use crate::transport_reqwest::map_reqwest_error;

    /// 测速专用的客户端：基线为测速单开一个 Dio，连接 / 读取超时 15 秒，
    /// 头只有 PC 浏览器 UA 与 B 站 referer，不带 Cookie（CDN 不认账号）。
    fn client() -> Result<&'static reqwest::Client, Failure> {
        static CLIENT: OnceLock<Option<reqwest::Client>> = OnceLock::new();
        CLIENT
            .get_or_init(|| {
                let mut headers = reqwest::header::HeaderMap::new();
                headers.insert(
                    reqwest::header::USER_AGENT,
                    reqwest::header::HeaderValue::from_static(PC_USER_AGENT),
                );
                headers.insert(
                    reqwest::header::REFERER,
                    reqwest::header::HeaderValue::from_static(WWW_BASE_URL),
                );
                reqwest::Client::builder()
                    .connect_timeout(TIME_LIMIT)
                    .default_headers(headers)
                    .build()
                    .ok()
            })
            .as_ref()
            .ok_or_else(|| Failure::Other("HTTP 客户端不可用".to_owned()))
    }

    /// 这个地址现在通不通：要一个字节，看 `limit` 之内有没有回应、回的是什么。
    /// 点播起播换线路用，规则在 [`bili_core::cdn_failover`]。
    pub async fn reach(url: &str, limit: Duration) -> Reach {
        // 客户端建不出来时谁也探不了，别把线路判坏。
        let Ok(client) = client() else {
            return Reach::Ok;
        };
        let request = client.get(url).header(reqwest::header::RANGE, "bytes=0-0");
        match tokio::time::timeout(limit, request.send()).await {
            Ok(Ok(resp)) if resp.status().is_success() => Reach::Ok,
            Ok(Ok(resp)) => Reach::Rejected(resp.status().as_u16()),
            Ok(Err(_)) | Err(_) => Reach::Unreachable,
        }
    }

    /// 测一个地址：下够 8 MiB 或过了 15 秒就停，按已下载量出速度。
    ///
    /// 与基线的两处不同，都在边角上：
    /// - 文件不到 8 MiB 就下完了，基线一行字也不出（停在 `---`），这里照样
    ///   按下完的量出速度；
    /// - 基线只在「收到数据」时看表，卡住不动要等读取超时报错；这里到了时限就
    ///   停，收到过数据算速度、没收到算超时——结果与基线判定一致，只是不多等。
    pub async fn measure(url: &str) -> Outcome {
        let client = client()?;
        let start = Instant::now();
        let deadline = TIME_LIMIT + Duration::from_micros(1);

        let resp = match tokio::time::timeout(deadline, client.get(url).send()).await {
            Err(_) => return Err(Failure::TimedOut),
            Ok(Err(e)) => return Err(Failure::Other(map_reqwest_error(&e).to_string())),
            Ok(Ok(r)) => r,
        };
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(Failure::Status(status));
        }

        let mut resp = resp;
        let mut downloaded: u64 = 0;
        loop {
            let left = deadline.saturating_sub(start.elapsed());
            match tokio::time::timeout(left, resp.chunk()).await {
                Err(_) => {
                    return if downloaded > 0 {
                        Ok(format_speed(downloaded, start.elapsed()))
                    } else {
                        Err(Failure::TimedOut)
                    };
                }
                Ok(Err(e)) => return Err(Failure::Other(map_reqwest_error(&e).to_string())),
                Ok(Ok(None)) => return Ok(format_speed(downloaded, start.elapsed())),
                Ok(Ok(Some(chunk))) => {
                    downloaded += chunk.len() as u64;
                    match progress(downloaded, start.elapsed()) {
                        Progress::Continue => {}
                        Progress::Done => return Ok(format_speed(downloaded, start.elapsed())),
                        Progress::TimedOut => return Err(Failure::TimedOut),
                    }
                }
            }
        }
    }
}
