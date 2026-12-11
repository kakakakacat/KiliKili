//! 应用内问题反馈的提交（#794）。
//!
//! 载荷的形状、校验与脱敏在 `bili_domain::feedback`；这里只管请求长什么样、
//! 响应变成什么。服务端是 `kilikili-activity` Worker 的 `/api/feedback`
//! （契约见那边 README 的「应用内反馈」一节）。
//!
//! - 没有截图：`application/json`，载荷即请求体。服务端按 `client_id` 去重，
//!   重发不会多出一条，所以定级 [`Idempotency::Idempotent`]，传输层可以照常重试。
//! - 有截图：`multipart/form-data`，文本段 `payload` + 文件段 `screenshot`。
//!   传输层的 multipart 只接受 [`Idempotency::Unsafe`]（流式的体重放不了），
//!   这一次不在传输层重试；失败由上层存进离线队列，下次启动补发——补发靠
//!   `client_id` 去重同样安全。
//! - 不带 B 站的 Cookie 与风控头：这个服务与 B 站无关。

use std::time::Duration;

use bili_domain::error::DomainError;
use bili_domain::feedback::{ENDPOINT, Payload, Receipt, SubmitError, is_feedback_id};
use serde::Deserialize;

use crate::http::{HttpPost, HttpTransport, Idempotency, PostBody};

/// 请求超时。带截图时要多等一会儿（5 MiB 在慢网上要十几秒）。
const TIMEOUT: Duration = Duration::from_secs(20);
const TIMEOUT_WITH_FILE: Duration = Duration::from_secs(60);

/// 请求头里的 UA：让服务端日志里分得出是应用发的。
fn user_agent() -> String {
    format!("KiliKili/{}", env!("CARGO_PKG_VERSION"))
}

/// 载荷序列化成请求体（离线队列存的也是它）。
///
/// # Errors
/// 序列化失败（实际不会发生：字段都是可序列化的基本类型）。
pub fn payload_json(payload: &Payload) -> Result<String, SubmitError> {
    serde_json::to_string(payload)
        .map_err(|e| SubmitError::Rejected(format!("载荷序列化失败：{e}")))
}

/// 组请求。`json` 是 [`payload_json`] 的结果，`screenshot` 是本地文件路径
/// （宿主已压缩、已检查过大小）。
#[must_use]
pub fn submit_request(json: String, screenshot: Option<&str>) -> HttpPost {
    let headers = vec![("user-agent".to_owned(), user_agent())];
    match screenshot {
        None => HttpPost {
            url: ENDPOINT.to_owned(),
            headers,
            body: PostBody::Json(json),
            timeout: TIMEOUT,
            retry_policy: Idempotency::Idempotent.retry_policy(),
        },
        Some(path) => HttpPost {
            url: ENDPOINT.to_owned(),
            headers,
            body: PostBody::Multipart {
                fields: vec![("payload".to_owned(), json)],
                file_field: "screenshot".to_owned(),
                file_path: path.to_owned(),
            },
            timeout: TIMEOUT_WITH_FILE,
            retry_policy: Idempotency::Unsafe.retry_policy(),
        },
    }
}

/// 提交一条反馈。
///
/// # Errors
/// 见 [`SubmitError`]：网络与 5xx 是 `Unreachable`，429 是 `RateLimited`，
/// 400 / 413 是 `Rejected`。
pub async fn submit<T: HttpTransport>(
    transport: &T,
    payload: &Payload,
    screenshot: Option<&str>,
) -> Result<Receipt, SubmitError> {
    submit_json(transport, payload_json(payload)?, screenshot).await
}

/// 同 [`submit`]，但载荷已是序列化好的 JSON（离线队列补发用）。
///
/// # Errors
/// 见 [`submit`]。
pub async fn submit_json<T: HttpTransport>(
    transport: &T,
    json: String,
    screenshot: Option<&str>,
) -> Result<Receipt, SubmitError> {
    let resp = transport
        .post(submit_request(json, screenshot))
        .await
        .map_err(unreachable)?;
    parse_response(resp.status, &resp.body)
}

fn unreachable(e: DomainError) -> SubmitError {
    SubmitError::Unreachable(e.to_string())
}

#[derive(Deserialize)]
struct ResponseDto {
    ok: bool,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    detail: Option<String>,
    #[serde(default)]
    retry_after: Option<u64>,
}

/// 限频时没给 `retry_after` 的回退：一小时（服务端最短的窗口）。
const DEFAULT_RETRY_AFTER: u64 = 3600;

/// 解析响应。
///
/// # Errors
/// 见 [`submit`]。
pub fn parse_response(status: u16, body: &str) -> Result<Receipt, SubmitError> {
    let dto: Option<ResponseDto> = serde_json::from_str(body).ok();
    match status {
        200..=299 => match dto {
            Some(ResponseDto {
                ok: true,
                id: Some(id),
                ..
            }) if is_feedback_id(&id) => Ok(Receipt { id }),
            _ => Err(SubmitError::Unreachable(format!(
                "反馈服务的响应认不出（HTTP {status}）"
            ))),
        },
        429 => Err(SubmitError::RateLimited {
            retry_after: dto
                .and_then(|d| d.retry_after)
                .unwrap_or(DEFAULT_RETRY_AFTER),
        }),
        400 | 413 => Err(SubmitError::Rejected(
            dto.map(|d| {
                let error = d.error.unwrap_or_default();
                match d.detail {
                    Some(detail) => format!("{error}: {detail}"),
                    None => error,
                }
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("HTTP {status}")),
        )),
        _ => Err(SubmitError::Unreachable(format!("反馈服务 HTTP {status}"))),
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use bili_domain::feedback::{DeviceInfo, Kind, PAYLOAD_VERSION};
    use std::collections::BTreeMap;

    fn payload() -> Payload {
        Payload {
            v: PAYLOAD_VERSION,
            client_id: "a".repeat(32),
            device_id: "b".repeat(32),
            kind: Kind::Bug,
            description: "黑屏".to_owned(),
            contact: None,
            logged_in: false,
            created_at: 1,
            device: DeviceInfo::default(),
            settings: BTreeMap::new(),
            log: None,
        }
    }

    #[test]
    fn json_request_is_idempotent() {
        let r = submit_request(payload_json(&payload()).expect("可序列化"), None);
        assert_eq!(r.url, ENDPOINT);
        assert_eq!(r.retry_policy, Idempotency::Idempotent.retry_policy());
        let PostBody::Json(body) = r.body else {
            panic!("没有截图时发 JSON");
        };
        let v: serde_json::Value = serde_json::from_str(&body).expect("是 JSON");
        assert_eq!(v["client_id"], "a".repeat(32));
        assert!(!r.headers.iter().any(|(k, _)| k == "cookie"));
    }

    #[test]
    fn screenshot_request_is_multipart() {
        let r = submit_request(
            payload_json(&payload()).expect("可序列化"),
            Some("/tmp/s.png"),
        );
        assert_eq!(r.retry_policy, Idempotency::Unsafe.retry_policy());
        let PostBody::Multipart {
            fields,
            file_field,
            file_path,
        } = r.body
        else {
            panic!("有截图时发 multipart");
        };
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].0, "payload");
        assert_eq!(file_field, "screenshot");
        assert_eq!(file_path, "/tmp/s.png");
    }

    #[test]
    fn responses() {
        assert_eq!(
            parse_response(200, r#"{"ok":true,"id":"FB-20261211-7K3Q"}"#),
            Ok(Receipt {
                id: "FB-20261211-7K3Q".to_owned()
            })
        );
        assert!(matches!(
            parse_response(200, r#"{"ok":true,"id":"x"}"#),
            Err(SubmitError::Unreachable(_))
        ));
        assert!(matches!(
            parse_response(200, "<html>"),
            Err(SubmitError::Unreachable(_))
        ));
        assert_eq!(
            parse_response(
                429,
                r#"{"ok":false,"error":"rate_limited","retry_after":120}"#
            ),
            Err(SubmitError::RateLimited { retry_after: 120 })
        );
        assert_eq!(
            parse_response(429, ""),
            Err(SubmitError::RateLimited {
                retry_after: DEFAULT_RETRY_AFTER
            })
        );
        assert_eq!(
            parse_response(
                400,
                r#"{"ok":false,"error":"invalid","detail":"description"}"#
            ),
            Err(SubmitError::Rejected("invalid: description".to_owned()))
        );
        assert_eq!(
            parse_response(413, ""),
            Err(SubmitError::Rejected("HTTP 413".to_owned()))
        );
        let e = parse_response(503, "").expect_err("5xx 失败");
        assert!(e.should_queue());
        assert!(!SubmitError::Rejected(String::new()).should_queue());
    }
}
