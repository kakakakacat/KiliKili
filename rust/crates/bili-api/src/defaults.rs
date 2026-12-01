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

/// 会员购地址（空间「小店」挂在这上面）。基线 `HttpString.mallBaseUrl`。
pub const MALL_BASE_URL: &str = "https://mall.bilibili.com";

/// 基线 `BaseOptions` 里的 UA。Http2Adapter 不会自动补，所以基线显式写了
/// 这一条；值看起来古怪，但服务端见过的就是它，别「修」成浏览器 UA。
pub const USER_AGENT: &str = "Dart/3.6 (dart:io)";

/// 桌面浏览器 UA，基线 `BrowserUa.pc`。只用在要「装成网页」的接口上（每周
/// 必看、入站必刷，见 [`with_web_page_headers`]）。
pub const PC_USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/15.2 Safari/605.1.15";

/// 基线 `BaseOptions.receiveTimeout`。
pub const TIMEOUT: Duration = Duration::from_secs(10);

/// 未登录账号的固定请求头。基线 `Constants.baseHeaders`。
/// 账号模型那边要同一份（登录账号的头是它再加两条），所以定义在领域层。
pub const ANONYMOUS_HEADERS: [(&str, &str); 3] = bili_domain::account::BASE_HEADERS;

/// 移动端 Android 的公开 appkey / appsec（基线 `Constants.appKey` / `appSec`）。
/// App 端接口的签名材料；不是凭据，所有客户端都一样。
pub const APP_KEY: &str = "dfca71928277209b";
/// 见 [`APP_KEY`]。
pub const APP_SEC: &str = "b5475a8825547a4fc26c7d518eaaa02e";

/// 直播接口的主机。基线 `HttpString.liveBaseUrl`；直播接口不挂在
/// [`API_BASE_URL`] 下，见 [`crate::live`] 的模块文档。
pub const LIVE_BASE_URL: &str = "https://api.live.bilibili.com";

/// App 端接口的版本号（基线 `RustLive._build`，各调用点写死的 `build`）。
/// 与 [`APP_VERSION`]、[`APP_USER_AGENT`]、[`APP_STATISTICS`] 是同一套
/// 8.43.0，改一处要四处一起改。
pub const APP_BUILD: i64 = 8_430_300;
/// 见 [`APP_BUILD`]。基线 `RustLive._version`。
pub const APP_VERSION: &str = "8.43.0";
/// 基线 `Constants.userAgentApp`。只用在要 App 请求头的接口上。
pub const APP_USER_AGENT: &str = "Mozilla/5.0 BiliDroid/8.43.0 (bbcallen@gmail.com) os/android model/android mobi_app/android build/8430300 channel/master innerVer/8430300 osVer/15 network/2";
/// 基线 `Constants.statisticsApp`，一段 JSON，作为 `statistics` 参数原样带上。
pub const APP_STATISTICS: &str = r#"{"appId":1,"platform":3,"version":"8.43.0","abtest":""}"#;

/// App 端的设备 buvid（基线 `LoginUtils.generateBuvid`，存在 `Pref.buvid`）。
///
/// 形状：`XY` + 十六进制串的第 2、12、22 位 + 16 个随机字节的大写十六进制，
/// 共 37 位。基线写的是 `Digest(bytes).toString()`，那只是把字节转成十六
/// 进制，**并没有做 md5**，照搬。
///
/// 随机字节由宿主给，本函数保持纯函数。宿主应持久化结果（换一次等于换一台
/// 设备）。
///
/// 为什么不借网页端的 `buvid3`：直播分区二级列表用 `buvid3` 当这个头会被
/// 风控（实测 2026-11-29 匿名 `-352`），首页推荐不会——两条接口的风控口径
/// 不一样，别以为一条通了另一条也通。
#[must_use]
pub fn app_buvid(random: [u8; 16]) -> String {
    let hex: String = random.iter().map(|b| format!("{b:02X}")).collect();
    let pick = |i: usize| &hex[i..=i];
    format!("XY{}{}{}{hex}", pick(2), pick(12), pick(22))
}

/// 未登录时直播 App 接口的身份（#342）。
///
/// 与 Flutter 宿主对匿名账号递进来的 `LiveAppIdentity` 逐项一致
/// （`RustLive._identity(AnonymousAccount)`）：没有 `access_key`、
/// `logged_in` 为假。`buvid` 是匿名会话的设备标识，取法由宿主决定；
/// `ts` 为 Unix 秒，由宿主注入以保持请求构造是纯函数。
#[must_use]
pub fn anonymous_live_identity(buvid: &str, ts: i64) -> crate::live::AppIdentity {
    crate::live::AppIdentity {
        appkey: APP_KEY.to_owned(),
        appsec: APP_SEC.to_owned(),
        build: APP_BUILD,
        version: APP_VERSION.to_owned(),
        statistics: APP_STATISTICS.to_owned(),
        user_agent: APP_USER_AGENT.to_owned(),
        buvid: buvid.to_owned(),
        trace_id: bili_protocol::grpc::TRACE_ID.to_owned(),
        access_key: None,
        logged_in: false,
        ts,
    }
}

/// 未登录时直播接口的请求上下文：同 [`anonymous_context`]，只换主机。
/// 基线 `RustLive._context` 也只是把 `baseUrl` 换成直播主机，请求头照旧按
/// 账号取。
#[must_use]
pub fn anonymous_live_context() -> RequestContext {
    let mut ctx = anonymous_context();
    LIVE_BASE_URL.clone_into(&mut ctx.base_url);
    ctx
}

/// 登录接口的主机。基线 `HttpString.passBaseUrl`。
pub const PASSPORT_BASE_URL: &str = "https://passport.bilibili.com";

/// 登录接口用的 UA：HD 版 2.0.1（基线 `Constants.userAgent`）。与
/// [`APP_USER_AGENT`] 不是同一套版本号，别合并。
pub const LOGIN_USER_AGENT: &str = "Mozilla/5.0 BiliDroid/2.0.1 (bbcallen@gmail.com) os/android model/android_hd mobi_app/android_hd build/2001100 channel/master innerVer/2001100 osVer/15 network/2";
/// 基线 `Constants.statistics`（HD 版）。
pub const LOGIN_STATISTICS: &str = r#"{"appId":5,"platform":3,"version":"2.0.1","abtest":""}"#;

/// 登录请求的上下文：未登录身份（基线 `RustLogin._context`，登录接口一律用
/// 匿名账号、不带 cookie），主机换成 passport。
#[must_use]
pub fn login_context() -> RequestContext {
    let mut ctx = anonymous_context();
    PASSPORT_BASE_URL.clone_into(&mut ctx.base_url);
    ctx
}

/// 登录请求的客户端标识（基线 `RustLogin._build` 递给 FRB 的那一半）。
///
/// `buvid` 是设备 buvid（基线 `AnonymousAccount().buvid`，即 `Pref.buvid`），
/// `device_id` 由宿主每进程生成一次（`bili_protocol::login_ids::device_id`，
/// 见 [`crate::login::LoginEnv::device_id`]）。
#[must_use]
pub fn login_env(buvid: &str, device_id: &str, now_millis: i64) -> crate::login::LoginEnv {
    crate::login::LoginEnv {
        appkey: APP_KEY.to_owned(),
        appsec: APP_SEC.to_owned(),
        buvid: buvid.to_owned(),
        device_id: device_id.to_owned(),
        user_agent: LOGIN_USER_AGENT.to_owned(),
        statistics: LOGIN_STATISTICS.to_owned(),
        trace_id: bili_protocol::grpc::TRACE_ID.to_owned(),
        ts: now_millis / 1000,
        now_millis,
    }
}

/// 播放器拉流（CDN 上的 m4s / flv）时带的请求头。基线 `PlPlayerController`
/// 开播放器时写死的 `userAgent: BrowserUa.pc`、`referer: HttpString.baseUrl`。
///
/// 不带 `referer` 时 B 站 CDN 一律 403。这组头只给播放后端用，与 API 请求的
/// [`anonymous_context`] 不是一套（那边是 Dart 的 UA）。
#[must_use]
pub fn media_headers() -> bili_domain::player::MediaHeaders {
    bili_domain::player::MediaHeaders {
        user_agent: PC_USER_AGENT.to_owned(),
        referer: WWW_BASE_URL.to_owned(),
    }
}

/// 匿名会话的设备标识接口：返回 `b_3` / `b_4`，作 `buvid3` / `buvid4` cookie
/// （基线 `AnonymousAccount._getBuvid`）。不带它时个别接口会风控（例如
/// `/ogv/player/playview` 一律 `-400`，见 `tests/fixtures/README.md`）。
pub const SPI_PATH: &str = "/x/frontend/finger/spi";

/// 解析 spi 响应，返回 `(buvid3, buvid4)`。
///
/// # Errors
/// 信封失败沿用统一分类；缺字段为 `Protocol`。
pub fn parse_spi(body: &str) -> Result<(String, String), bili_domain::error::DomainError> {
    #[derive(Debug, Default, serde::Deserialize)]
    #[serde(default)]
    struct Dto {
        b_3: Option<String>,
        b_4: Option<String>,
    }
    let dto: Dto = crate::envelope::unwrap_envelope(body)?;
    match (dto.b_3, dto.b_4) {
        (Some(b3), Some(b4)) if !b3.is_empty() => Ok((b3, b4)),
        _ => Err(bili_domain::error::DomainError::new(
            bili_domain::error::ErrorKind::Protocol,
            "spi 响应缺少 b_3 / b_4",
        )),
    }
}

/// 未登录、只读请求的上下文：与 Flutter 宿主对匿名账号传进来的头逐条一致
/// （`RustRequest.headersFor(AnonymousAccount)`）。
///
/// 不带 cookie：匿名会话的 `buvid3` / `buvid4` 由宿主用 [`parse_spi`] 取到后
/// 自己放进 [`RequestContext::cookie`]（取不取、存在哪是宿主的事）。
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

/// 把上下文改成「从网页某一页发出」：桌面 UA、`origin` 为主站、给定的
/// `referer`。每周必看与入站必刷不带这组头会被风控拦（基线
/// `RustVideoFeed._webHeaders`）。
///
/// 是**替换**而不是追加：基线把这三条追加在账号头后面，靠 Dio 后写覆盖
/// 先写；Rust 的传输层对重名头的处理不保证同样，所以这里先删再加。
#[must_use]
pub fn with_web_page_headers(mut ctx: RequestContext, referer: &str) -> RequestContext {
    ctx.headers
        .retain(|(k, _)| !matches!(k.as_str(), "user-agent" | "origin" | "referer"));
    ctx.headers
        .push(("user-agent".to_owned(), PC_USER_AGENT.to_owned()));
    ctx.headers
        .push(("origin".to_owned(), WWW_BASE_URL.to_owned()));
    ctx.headers.push(("referer".to_owned(), referer.to_owned()));
    ctx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_page_headers_replace_rather_than_duplicate() {
        let ctx = with_web_page_headers(anonymous_context(), "https://example.invalid/p");
        let values = |k: &str| {
            ctx.headers
                .iter()
                .filter(|(key, _)| key == k)
                .map(|(_, v)| v.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(values("user-agent"), vec![PC_USER_AGENT]);
        assert_eq!(values("origin"), vec![WWW_BASE_URL]);
        assert_eq!(values("referer"), vec!["https://example.invalid/p"]);
        // 账号头不受影响。
        assert_eq!(values("app-key"), vec!["android64"]);
    }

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

    #[test]
    fn app_version_constants_agree_with_each_other() {
        let build = APP_BUILD.to_string();
        assert!(APP_USER_AGENT.contains(&format!("BiliDroid/{APP_VERSION} ")));
        assert!(APP_USER_AGENT.contains(&format!("build/{build} ")));
        assert!(APP_USER_AGENT.contains(&format!("innerVer/{build} ")));
        assert!(APP_STATISTICS.contains(&format!(r#""version":"{APP_VERSION}""#)));
    }

    #[test]
    fn app_buvid_matches_the_baseline_shape() {
        let bytes: [u8; 16] = [
            0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF, 0x10, 0x32, 0x54, 0x76, 0x98, 0xBA,
            0xDC, 0xFE,
        ];
        let hex = "0123456789ABCDEF1032547698BADCFE";
        // 第 2、12、22 位：'2'、'C'、'7'。
        assert_eq!(app_buvid(bytes), format!("XY2C7{hex}"));
        assert_eq!(app_buvid(bytes).len(), 37);
    }

    #[test]
    fn anonymous_live_identity_has_no_credentials() {
        let id = anonymous_live_identity("B3", 1_700_000_000);
        assert!(id.access_key.is_none());
        assert!(!id.logged_in);
        let req = crate::live::build_feed_index_request(&id, 1, false);
        let has = |k: &str| req.query.iter().any(|(key, _)| key == k);
        assert!(!has("access_key"), "匿名不得带空 access_key");
        assert!(!has("relation_page"), "未登录不带 relation_page");
        assert!(has("sign"));
        assert_eq!(anonymous_live_context().base_url, LIVE_BASE_URL);
    }

    #[test]
    fn spi_yields_both_buvids() {
        let body = r#"{"code":0,"data":{"b_3":"A-B-C","b_4":"D-E"}}"#;
        assert_eq!(
            parse_spi(body).ok(),
            Some(("A-B-C".to_owned(), "D-E".to_owned()))
        );
        assert!(parse_spi(r#"{"code":0,"data":{}}"#).is_err());
    }
}
