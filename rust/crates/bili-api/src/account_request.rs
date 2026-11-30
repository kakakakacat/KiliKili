//! 已登录账号的请求上下文与登录后的收尾请求（#408，EPIC #350 模块 4）。
//!
//! Flutter 宿主由 Dart 拦截器把账号挂到请求上（`RustRequest.headersFor` /
//! `cookieFor`、`RustLive._identity`、`RustGrpc.context`），凭据的真相源仍是
//! Hive（ADR-005 决策五 E1）。Slint 宿主没有 Dart 可问，凭据在 `bili-store`
//! 里，于是「账号 → 请求上下文」的拼法放在这里，两个宿主将来共用：
//!
//! - Web 接口：账号头（`bili_domain::account::login_headers`）+ 与匿名请求相同
//!   的 referer / UA / accept-encoding，Cookie 是账号的整组 cookie，csrf 是
//!   `bili_jct`。账号的 cookie 都在 bilibili 根域、`/` 路径下（与基线
//!   `BiliCookieJar.toJson` 的形状一致），所以对 api / live / passport 各个
//!   子域都整组带上，与基线 cookie jar 按域取出的结果相同。
//! - App 接口：`access_key` + 账号的 buvid（账号没有自己的 buvid 时沿用设备
//!   buvid，基线 `LoginAccount._buvid = AnonymousAccount()._buvid`）。
//!
//! 选哪个账号不在这里：按接口查 `bili_domain::account::request_account`，
//! 由宿主拿槽位表决定（#406）。
//!
//! 「buvid 激活」（基线 `Request.buvidActive`）的载荷也在这里：随机串的拼法
//! 两个宿主必须一致，Flutter 经 FRB 取同一份。

use bili_domain::account::Account;
use bili_domain::redact::Redacted;
use bili_protocol::risk::Entropy;

use crate::defaults;
use crate::http::{HttpTransport, Idempotency, RequestContext};
use crate::live::AppIdentity;
use crate::request::{CsrfIn, PreparedWrite, WriteBody};

/// buvid 激活接口。基线 `Api.activateBuvidApi`。
pub const BUVID_ACTIVATE_PATH: &str = "/x/internal/gaia-gateway/ExClimbWuzhi";

/// 已登录账号的 Web 请求上下文（基地址 `api.bilibili.com`）。
///
/// cookie 推不出 mid（账号不完整）时返回 `None`，调用方应按未登录处理——
/// 基线在这种账号上第一次取 `mid` 就会抛。
#[must_use]
pub fn web_context(account: &Account) -> Option<RequestContext> {
    let identity = account.identity()?;
    let mut headers = identity.headers;
    headers.push(("referer".to_owned(), defaults::WWW_BASE_URL.to_owned()));
    headers.push(("user-agent".to_owned(), defaults::USER_AGENT.to_owned()));
    headers.push(("accept-encoding".to_owned(), "br,gzip".to_owned()));
    let cookie = cookie_header(account);
    Some(RequestContext {
        base_url: defaults::API_BASE_URL.to_owned(),
        cookie: (!cookie.is_empty()).then(|| Redacted::new(cookie)),
        csrf: identity.csrf,
        headers,
        timeout: defaults::TIMEOUT,
    })
}

/// 账号的整组 cookie 拼成 `Cookie` 头。规则（排序、分隔）在
/// `bili_domain::account::cookie_header`；账号的 cookie 都在 `/` 路径下，
/// 排序后顺序即写入顺序。
fn cookie_header(account: &Account) -> String {
    let parts: Vec<bili_domain::account::CookiePart<'_>> = account
        .cookies()
        .map(|(name, value)| bili_domain::account::CookiePart {
            name,
            value,
            path: Some("/"),
        })
        .collect();
    bili_domain::account::cookie_header(&parts)
}

/// 账号在 App 接口上用的 buvid：自己的，没有就用设备 buvid。
#[must_use]
pub fn app_buvid<'a>(account: Option<&'a Account>, device_buvid: &'a str) -> &'a str {
    account
        .and_then(|a| a.buvid.as_deref())
        .unwrap_or(device_buvid)
}

/// 账号的 `access_key`；未登录或没有时为 `None`（整个参数不出现，见
/// [`AppIdentity::access_key`]）。
#[must_use]
pub fn access_key(account: Option<&Account>) -> Option<String> {
    account
        .and_then(|a| a.access_key.as_ref())
        .map(|k| k.expose().clone())
}

/// 直播 App 接口的身份。`account` 为 `None` 时与
/// [`defaults::anonymous_live_identity`] 完全一致。基线 `RustLive._identity`。
#[must_use]
pub fn live_identity(account: Option<&Account>, device_buvid: &str, ts: i64) -> AppIdentity {
    let mut id = defaults::anonymous_live_identity(app_buvid(account, device_buvid), ts);
    id.access_key = access_key(account);
    id.logged_in = account.is_some();
    id
}

/// buvid 激活的载荷（基线 `Request.buvidActive` 里的 `jsonData`）。
///
/// `bfe9` 是「32 个随机字节、`00 00 00 00 49 45 4E 44`（PNG 的 IEND 块头）、
/// 4 个随机字节」依次拼起来做标准 base64 后的最后 50 个字符，模仿网页指纹
/// 脚本上报的 canvas 图尾。键序照基线 `json.encode` 的插入顺序。
#[must_use]
pub fn buvid_activate_payload<E: Entropy + ?Sized>(entropy: &mut E) -> String {
    use base64::Engine as _;
    let mut bytes = Vec::with_capacity(44);
    bytes.extend((0..32).map(|_| random_byte(entropy)));
    bytes.extend_from_slice(&[0, 0, 0, 0, 73, 69, 78, 68]);
    bytes.extend((0..4).map(|_| random_byte(entropy)));
    let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
    let tail = &encoded[encoded.len().saturating_sub(50)..];
    format!(r#"{{"3064":1,"39c8":"333.1387.fp.risk","3c43":{{"adca":"Linux","bfe9":"{tail}"}}}}"#)
}

fn random_byte<E: Entropy + ?Sized>(entropy: &mut E) -> u8 {
    // 取 [0, 256) 的均匀整数；`next_below(256)` 恰好落在 u8 范围内。
    u8::try_from(entropy.next_below(256)).unwrap_or(0)
}

/// buvid 激活请求：JSON 体 `{"payload": "<载荷>"}`，不带 csrf。
#[must_use]
pub fn buvid_activate_request(payload: String) -> PreparedWrite {
    PreparedWrite {
        path: BUVID_ACTIVATE_PATH,
        query: Vec::new(),
        body: WriteBody::Json(serde_json::json!({ "payload": payload })),
        csrf: CsrfIn::None,
        // 激活两次无害；但基线也不重试，失败就算了。
        idempotency: Idempotency::Idempotent,
    }
}

/// 激活账号的 buvid。基线吞掉一切失败（`catch (_) {}`），调用方同样只该
/// 记一笔日志。
///
/// # Errors
/// 传输与状态码两类失败；响应体不解析（基线也不看）。
pub async fn activate_buvid<T: HttpTransport, E: Entropy + ?Sized>(
    transport: &T,
    ctx: &RequestContext,
    entropy: &mut E,
) -> Result<(), bili_domain::error::DomainError> {
    let payload = buvid_activate_payload(entropy);
    crate::client::send_write(transport, ctx, &buvid_activate_request(payload))
        .await
        .map(|_| ())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    fn account() -> Account {
        Account::new(
            [
                ("DedeUserID".to_owned(), "1001".to_owned()),
                ("SESSDATA".to_owned(), "sess".to_owned()),
                ("bili_jct".to_owned(), "jct".to_owned()),
            ],
            Some("ak".to_owned()),
            Some("rt".to_owned()),
            BTreeSet::new(),
            None,
        )
    }

    fn header<'a>(ctx: &'a RequestContext, k: &str) -> Option<&'a str> {
        ctx.headers
            .iter()
            .find(|(key, _)| key == k)
            .map(|(_, v)| v.as_str())
    }

    #[test]
    fn web_context_carries_cookie_csrf_and_account_headers() {
        let ctx = web_context(&account()).unwrap();
        assert_eq!(ctx.base_url, defaults::API_BASE_URL);
        assert_eq!(
            ctx.cookie.as_ref().map(|c| c.expose().as_str()),
            Some("DedeUserID=1001; SESSDATA=sess; bili_jct=jct")
        );
        assert_eq!(ctx.csrf.as_ref().map(|c| c.expose().as_str()), Some("jct"));
        assert_eq!(header(&ctx, "x-bili-mid"), Some("1001"));
        assert_eq!(header(&ctx, "app-key"), Some("android64"));
        assert_eq!(header(&ctx, "user-agent"), Some(defaults::USER_AGENT));
        assert_eq!(header(&ctx, "referer"), Some(defaults::WWW_BASE_URL));
        // 其余头与匿名上下文一致，只多两条账号头。
        assert_eq!(
            ctx.headers.len(),
            defaults::anonymous_context().headers.len() + 2
        );
    }

    #[test]
    fn incomplete_account_has_no_context() {
        let a = Account::new(
            [("SESSDATA".to_owned(), "x".to_owned())],
            None,
            None,
            BTreeSet::new(),
            None,
        );
        assert!(web_context(&a).is_none());
    }

    #[test]
    fn live_identity_matches_anonymous_when_signed_out() {
        let anon = defaults::anonymous_live_identity("XYDEV", 7);
        let id = live_identity(None, "XYDEV", 7);
        assert_eq!(id.buvid, anon.buvid);
        assert_eq!(id.access_key, None);
        assert!(!id.logged_in);

        let a = account();
        let id = live_identity(Some(&a), "XYDEV", 7);
        assert_eq!(id.access_key.as_deref(), Some("ak"));
        assert!(id.logged_in);
        // 账号没有自己的 buvid：沿用设备 buvid。
        assert_eq!(id.buvid, "XYDEV");
    }

    struct Fixed(u32);
    impl Entropy for Fixed {
        fn next_below(&mut self, bound: u32) -> u32 {
            self.0 = (self.0 + 1) % bound;
            self.0
        }
    }

    #[test]
    fn activate_payload_has_the_baseline_shape() {
        let payload = buvid_activate_payload(&mut Fixed(0));
        let v: serde_json::Value = serde_json::from_str(&payload).unwrap();
        assert_eq!(v["3064"], 1);
        assert_eq!(v["39c8"], "333.1387.fp.risk");
        assert_eq!(v["3c43"]["adca"], "Linux");
        let tail = v["3c43"]["bfe9"].as_str().unwrap();
        assert_eq!(tail.len(), 50);
        // 44 字节 → 60 个 base64 字符，取后 50；IEND 块头落在其中。
        use base64::Engine as _;
        let mut bytes: Vec<u8> = (1..=32).collect();
        bytes.extend_from_slice(&[0, 0, 0, 0, 73, 69, 78, 68, 33, 34, 35, 36]);
        let full = base64::engine::general_purpose::STANDARD.encode(&bytes);
        assert_eq!(tail, &full[10..]);
        // 键序与基线一致。
        assert!(payload.starts_with(r#"{"3064":1,"39c8":"#));
    }

    #[test]
    fn activate_request_is_json_without_csrf() {
        let req = buvid_activate_request("p".to_owned());
        assert_eq!(req.path, BUVID_ACTIVATE_PATH);
        assert_eq!(req.csrf, CsrfIn::None);
        assert_eq!(
            req.body,
            WriteBody::Json(serde_json::json!({ "payload": "p" }))
        );
    }
}
