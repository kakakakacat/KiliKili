//! `b23.tv` 短链展开（基线 `UrlUtils.parseRedirectUrl`，#647）。
//!
//! 链接路由（`bili_domain::link_route`）遇到短链返回 `Route::Expand`，宿主在
//! 运行时里调 [`expand`]，再把结果交给 `link_route::resolve_expanded`。

/// 短链请求的地址：基线不以 `/` 结尾就补一个（`b23.tv/xxx` → `b23.tv/xxx/`）。
#[must_use]
pub fn request_url(url: &str) -> String {
    if url.ends_with('/') {
        url.to_owned()
    } else {
        format!("{url}/")
    }
}

/// 跳转地址：相对地址按短链补全（基线 `Uri.parse(url).resolve(location)`）。
#[must_use]
pub fn absolute_location(url: &str, location: &str) -> Option<String> {
    if location.starts_with("http") {
        return Some(location.to_owned());
    }
    url::Url::parse(url)
        .ok()?
        .join(location)
        .ok()
        .map(String::from)
}

#[cfg(feature = "reqwest-transport")]
pub use net::expand;

#[cfg(feature = "reqwest-transport")]
mod net {
    use std::sync::OnceLock;

    use super::{absolute_location, request_url};
    use crate::defaults::{TIMEOUT, USER_AGENT};

    /// 展开专用客户端：**不跟随跳转**（要的正是第一跳的 `Location`）、不带
    /// Cookie（基线用匿名账号发）。共用的传输客户端会自动跟随跳转，所以单开。
    ///
    /// 已知差异：不走用户设置的代理（基线的 Dio 会）。短链展开失败只会退回
    /// 网页打开，不影响能不能用。
    fn client() -> Option<&'static reqwest::Client> {
        static CLIENT: OnceLock<Option<reqwest::Client>> = OnceLock::new();
        CLIENT
            .get_or_init(|| {
                reqwest::Client::builder()
                    .redirect(reqwest::redirect::Policy::none())
                    .connect_timeout(TIMEOUT)
                    .timeout(TIMEOUT)
                    .user_agent(USER_AGENT)
                    .build()
                    .ok()
            })
            .as_ref()
    }

    /// 展开短链：`HEAD` 一下取 `Location`。失败（网络错、状态码不在
    /// 200–399、没有 `Location`）给 `None`，调用方按原链接走网页（与基线一样
    /// 吞掉错误）。
    pub async fn expand(url: &str) -> Option<String> {
        let resp = client()?.head(request_url(url)).send().await.ok()?;
        let status = resp.status().as_u16();
        if !(200..400).contains(&status) {
            return None;
        }
        let location = resp
            .headers()
            .get(reqwest::header::LOCATION)?
            .to_str()
            .ok()?;
        absolute_location(url, location)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_url_adds_slash() {
        assert_eq!(request_url("https://b23.tv/AbC"), "https://b23.tv/AbC/");
        assert_eq!(request_url("https://b23.tv/AbC/"), "https://b23.tv/AbC/");
    }

    #[test]
    fn relative_location() {
        assert_eq!(
            absolute_location(
                "https://b23.tv/AbC",
                "https://www.bilibili.com/video/BV1rc1jz1EdM"
            )
            .as_deref(),
            Some("https://www.bilibili.com/video/BV1rc1jz1EdM")
        );
        assert_eq!(
            absolute_location("https://b23.tv/AbC", "/x?y=1").as_deref(),
            Some("https://b23.tv/x?y=1")
        );
    }
}
