//! 未登录请求的默认上下文（#335）。
//!
//! Flutter 宿主每次请求都把这些值从 Dart 传进来（真相源在
//! `lib/http/init.dart` 的 `BaseOptions`、`Constants.baseHeaders` 与
//! `RustRequest.headersFor`），Rust 不另存一份——见 [`crate::http`] 的模块文档。
//! Slint 宿主没有 Dart 可问，又不该在宿主里再抄一遍（AGENTS.md §2），所以
//! 放到这里。
//!
//! **两份并存是暂时的**：Flutter 那边的 Dart 常量随各页面迁到 Slint 时删除，
//! 届时这里成为唯一出处。改这里的任何一个值，都要同步改上面那几处 Dart，
//! 否则两个宿主发出去的请求不一样，出了风控也分不清是哪边的问题。
//!
//! 放 `bili-api` 而不放 `bili-protocol`：后者改常量要升 `PROTOCOL_VERSION`
//! （ADR-008），而这些是「请求怎么发」的默认值，不是协议本身。

use std::time::Duration;

use crate::http::RequestContext;

/// REST 接口基地址。基线 `HttpString.apiBaseUrl`。
pub const API_BASE_URL: &str = "https://api.bilibili.com";

/// 主站地址，用作默认 `referer`。基线 `HttpString.baseUrl`。
pub const WWW_BASE_URL: &str = "https://www.bilibili.com";

/// 基线 `BaseOptions` 里的 UA。Http2Adapter 不会自动补，所以基线显式写了
/// 这一条；值看起来古怪，但服务端见过的就是它，别「修」成浏览器 UA。
pub const USER_AGENT: &str = "Dart/3.6 (dart:io)";

/// 基线 `BaseOptions.receiveTimeout`。
pub const TIMEOUT: Duration = Duration::from_secs(10);

/// 未登录账号的固定请求头。基线 `Constants.baseHeaders`。
pub const ANONYMOUS_HEADERS: [(&str, &str); 3] = [
    ("env", "prod"),
    ("app-key", "android64"),
    ("x-bili-aurora-zone", "sh001"),
];

/// 未登录、只读请求的上下文：与 Flutter 宿主对匿名账号传进来的头逐条一致
/// （`RustRequest.headersFor(AnonymousAccount)`）。
///
/// **还缺 `buvid3` cookie。** 基线的匿名账号启动时会去取一个 buvid 放进
/// cookie jar；凭据存储迁到 Rust 之前（RFC §16.3，模块 4）这里不带 cookie。
/// 热门等公开列表不带也能取到，个别接口会因此触发风控——遇到时先补这一条。
#[must_use]
pub fn anonymous_context() -> RequestContext {
    let mut headers: Vec<(String, String)> = ANONYMOUS_HEADERS
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    headers.push(("referer".to_owned(), WWW_BASE_URL.to_owned()));
    headers.push(("user-agent".to_owned(), USER_AGENT.to_owned()));
    headers.push(("accept-encoding".to_owned(), "br,gzip".to_owned()));
    RequestContext {
        base_url: API_BASE_URL.to_owned(),
        cookie: None,
        csrf: None,
        headers,
        timeout: TIMEOUT,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anonymous_context_carries_the_baseline_headers_and_no_credentials() {
        let ctx = anonymous_context();
        assert_eq!(ctx.base_url, API_BASE_URL);
        assert!(ctx.cookie.is_none());
        assert!(ctx.csrf.is_none());
        let get = |k: &str| {
            ctx.headers
                .iter()
                .find(|(key, _)| key == k)
                .map(|(_, v)| v.as_str())
        };
        assert_eq!(get("user-agent"), Some(USER_AGENT));
        assert_eq!(get("referer"), Some(WWW_BASE_URL));
        assert_eq!(get("app-key"), Some("android64"));
        assert_eq!(ctx.timeout, Duration::from_secs(10));
    }
}
