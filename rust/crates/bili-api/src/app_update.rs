//! 检查更新：取 GitHub release 列表（#611，基线 `v0.1.0:lib/utils/update.dart`）。
//!
//! 规则（算不算新版本、挑哪个包）在 `bili_domain::app_update`，这里只管请求
//! 长什么样与响应变成什么。

use std::time::Duration;

use bili_domain::app_update::{RELEASES_API, Release, ReleaseAsset, parse_github_time};
use bili_domain::error::{DomainError, ErrorKind};
use serde::Deserialize;

use crate::http::{HttpGet, HttpTransport, check_status};

/// 基线 `BrowserUa.mob`：GitHub API 要求带 UA，基线固定用这条。
pub const MOBILE_BROWSER_UA: &str = "Mozilla/5.0 (Linux; Android 10; SM-G975F) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/91.0.4472.101 Mobile Safari/537.36";

/// 请求超时，同 `crate::defaults::TIMEOUT`（基线全局 dio 的超时）。
const TIMEOUT: Duration = crate::defaults::TIMEOUT;

#[derive(Deserialize)]
struct ReleaseDto {
    #[serde(default)]
    tag_name: Option<String>,
    #[serde(default)]
    body: Option<String>,
    created_at: String,
    #[serde(default)]
    assets: Vec<AssetDto>,
}

#[derive(Deserialize)]
struct AssetDto {
    name: String,
    browser_download_url: String,
}

/// 取最新一条 release。
///
/// 走 `NoAccount`（基线 `extra: {'account': const NoAccount()}`）：不带
/// B 站的 Cookie 与风控头，只带 UA。
///
/// # Errors
/// 网络失败与非 2xx（基线 dio 的 `validateStatus` 只放行 2xx，GitHub 限流回的
/// 403 也在这里，基线静默结束、手动检查也不提示），以及 [`parse_latest`] 的错误。
pub async fn fetch_latest<T: HttpTransport>(transport: &T) -> Result<Option<Release>, DomainError> {
    let resp = transport
        .get(HttpGet {
            url: RELEASES_API.to_owned(),
            headers: vec![("user-agent".to_owned(), MOBILE_BROWSER_UA.to_owned())],
            timeout: TIMEOUT,
        })
        .await?;
    check_status(resp.status)?;
    parse_latest(&resp.body)
}

/// 解析 release 列表，取第一条。
///
/// 基线：`res.data is Map || res.data.isEmpty` 判为「接口没返回数据」——这里
/// 返回 `Ok(None)`；列表第一条的 `created_at` 解析不了时基线抛错、静默结束，
/// 这里返回 `Err`。
///
/// # Errors
/// 响应不是 JSON，或第一条的形状 / 时间认不出。
pub fn parse_latest(body: &str) -> Result<Option<Release>, DomainError> {
    let value: serde_json::Value = serde_json::from_str(body).map_err(|e| {
        DomainError::new(ErrorKind::Protocol, format!("release 列表不是 JSON：{e}"))
    })?;
    let Some(first) = value.as_array().and_then(|a| a.first()) else {
        return Ok(None);
    };
    let dto = ReleaseDto::deserialize(first)
        .map_err(|e| DomainError::new(ErrorKind::Protocol, format!("release 形状不对：{e}")))?;
    let created_at = parse_github_time(&dto.created_at).ok_or_else(|| {
        DomainError::new(
            ErrorKind::Protocol,
            format!("release 时间认不出：{}", dto.created_at),
        )
    })?;
    Ok(Some(Release {
        tag_name: dto.tag_name.unwrap_or_default(),
        body: dto.body.unwrap_or_default(),
        created_at,
        assets: dto
            .assets
            .into_iter()
            .map(|a| ReleaseAsset {
                name: a.name,
                download_url: a.browser_download_url,
            })
            .collect(),
    }))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn first_release_is_the_latest() {
        let body = r#"[
            {"tag_name":"v0.2.0","body":"更新内容","created_at":"2026-12-01T08:30:00Z",
             "assets":[{"name":"KiliKili_windows.zip","browser_download_url":"https://dl/a.zip","size":1}]},
            {"tag_name":"v0.1.0","body":"","created_at":"2026-11-01T00:00:00Z","assets":[]}
        ]"#;
        let r = parse_latest(body).unwrap().unwrap();
        assert_eq!(r.tag_name, "v0.2.0");
        assert_eq!(r.body, "更新内容");
        assert_eq!(r.created_at, 1_796_113_800);
        assert_eq!(r.assets[0].download_url, "https://dl/a.zip");
    }

    #[test]
    fn error_object_or_empty_list_is_no_data() {
        let limited = r#"{"message":"API rate limit exceeded","documentation_url":"x"}"#;
        assert_eq!(parse_latest(limited).unwrap(), None);
        assert_eq!(parse_latest("[]").unwrap(), None);
    }

    #[test]
    fn bad_time_is_an_error() {
        let body = r#"[{"tag_name":"v","created_at":"yesterday"}]"#;
        assert!(parse_latest(body).is_err());
        assert!(parse_latest("not json").is_err());
    }
}
