//! 投屏取流（`/x/tv/playurl`，TV 接口、APP 签名），#390。
//!
//! 与 [`crate::client::fetch_play_url`] 那条 WBI 取流不是一回事：这条给电视
//! 用，回的是**整段流**（`durl`，mp4），电视的 DLNA 播放器不认 DASH。
//!
//! 只返回**第一段整段流的候选地址**（主地址 + 备用地址），不是整棵取流结构
//! ——唯一的消费者（投屏）只要这些，再交给 CDN 选路
//! （`bili_core::cdn::pick_cdn_url`）挑一个。
//!
//! ## 请求面
//!
//! 参数逐个照抄基线 `VideoHttp.tvPlayUrl`（`v0.1.0:lib/http/video.dart`）。几处容易
//! 丢的：
//!
//! - `access_key` 与 `mobile_access_key` **两个都要带**，值相同；未登录时
//!   两个都不出现。账号取 `AccountType.video`（`api_type.dart` 把这条接口
//!   绑在 video 账号上，与取流同一个），由调用方取好传进来。
//! - 主机是 `api.bilibili.com` 而不是 app 网关，所以基线的拦截器**照样补了
//!   video 账号的 Cookie 与账号头**，并且不会替它补签——签名是调用点自己
//!   做的。迁过来后 Cookie 与请求头仍由调用方按 video 账号给。
//! - `qn` 缺省 80（1080P）。

use bili_domain::error::DomainError;
use serde_json::Value;

use crate::client::send;
use crate::envelope::unwrap_envelope_nullable;
use crate::http::{HttpTransport, RequestContext};
use crate::request::PreparedRequest;

pub mod path {
    pub const TV_PLAY_URL: &str = "/x/tv/playurl";
}

/// 不指定清晰度时要的档位（基线 `qn ?? 80`）。
pub const DEFAULT_QN: i64 = 80;

/// 要投哪一集。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TvPlayUrlRequest {
    pub cid: i64,
    pub aid: i64,
    /// 番剧 / 影视的 ep id。有它就按 PGC 取（`object_id = ep_id`、
    /// `playurl_type = 2`），否则按 UGC（`object_id = aid`、`playurl_type = 1`）。
    ///
    /// 这个二选一原本在 `VideoDetailController.onCast` 里；它决定请求面、
    /// 换宿主也不该变，所以收进这里。
    pub ep_id: Option<i64>,
    /// 当前清晰度。`None` 用 [`DEFAULT_QN`]。
    pub qn: Option<i64>,
}

/// APP 签名的材料。凭据只在这一次请求里用，Rust 不保存。
#[derive(Debug, Clone)]
pub struct TvSigning<'a> {
    pub appkey: &'a str,
    pub appsec: &'a str,
    /// video 账号的 token；未登录为 `None`（空串同样视为未登录）。
    pub access_key: Option<&'a str>,
    pub ts: i64,
}

/// 构造请求（已签名）。
#[must_use]
pub fn request(req: &TvPlayUrlRequest, signing: &TvSigning<'_>) -> PreparedRequest {
    let (object_id, playurl_type) = match req.ep_id {
        Some(ep) => (ep, 2),
        None => (req.aid, 1),
    };
    let mut query: Vec<(String, String)> = Vec::with_capacity(14);
    if let Some(key) = signing.access_key.filter(|k| !k.is_empty()) {
        query.push(("access_key".to_owned(), key.to_owned()));
        query.push(("mobile_access_key".to_owned(), key.to_owned()));
    }
    for (k, v) in [
        ("actionKey", "appkey".to_owned()),
        ("cid", req.cid.to_string()),
        ("fourk", "1".to_owned()),
        ("is_proj", "1".to_owned()),
        ("object_id", object_id.to_string()),
        ("mobi_app", "android".to_owned()),
        ("platform", "android".to_owned()),
        ("playurl_type", playurl_type.to_string()),
        ("protocol", "0".to_owned()),
        ("qn", req.qn.unwrap_or(DEFAULT_QN).to_string()),
    ] {
        query.push((k.to_owned(), v));
    }
    PreparedRequest {
        path: path::TV_PLAY_URL,
        query: bili_protocol::app_sign::sign(&query, signing.appkey, signing.appsec, signing.ts),
    }
}

/// 解析响应，取第一段整段流的候选地址：非空的主地址在前，备用地址按原序
/// 在后。
///
/// 空列表表示「拿到了响应但没有可投的整段流」（`data` / `durl` 缺失或为空），
/// 调用方据此提示不支持投屏——与基线把两种情况并成一个空列表的行为一致。
/// 备用地址只筛掉非字符串元素，空串照留，同样是基线（`whereType<String>`）。
///
/// # Errors
/// 信封失败沿用统一分类（`code != 0` 带服务端的 message）。
pub fn parse(body: &str) -> Result<Vec<String>, DomainError> {
    let data: Option<Value> = unwrap_envelope_nullable(body)?;
    let Some(first) = data
        .as_ref()
        .and_then(|d| d.get("durl"))
        .and_then(Value::as_array)
        .and_then(|list| list.first())
    else {
        return Ok(Vec::new());
    };
    let mut urls = Vec::new();
    if let Some(url) = first
        .get("url")
        .and_then(Value::as_str)
        .filter(|u| !u.is_empty())
    {
        urls.push(url.to_owned());
    }
    if let Some(backup) = first.get("backup_url").and_then(Value::as_array) {
        urls.extend(backup.iter().filter_map(Value::as_str).map(str::to_owned));
    }
    Ok(urls)
}

/// 发请求并解析。
///
/// # Errors
/// 见 [`send`] 与 [`parse`]。
pub async fn fetch<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    req: &TvPlayUrlRequest,
    signing: &TvSigning<'_>,
) -> Result<Vec<String>, DomainError> {
    let body = send(transport, ctx, &request(req, signing)).await?;
    parse(&body)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    const SIGNING: TvSigning<'static> = TvSigning {
        appkey: "dfca71928277209b",
        appsec: "b5475a8825547a4fc26c7d518eaaa02e",
        access_key: None,
        ts: 1_700_000_000,
    };

    fn ugc() -> TvPlayUrlRequest {
        TvPlayUrlRequest {
            cid: 1000,
            aid: 2000,
            ep_id: None,
            qn: None,
        }
    }

    #[test]
    fn ugc_uses_aid_and_default_qn() {
        let q = request(&ugc(), &SIGNING).query_string();
        assert!(q.contains("object_id=2000"), "{q}");
        assert!(q.contains("playurl_type=1"));
        assert!(q.contains("qn=80"));
        assert!(!q.contains("access_key"));
    }

    #[test]
    fn pgc_uses_ep_id() {
        let req = TvPlayUrlRequest {
            ep_id: Some(3000),
            qn: Some(64),
            ..ugc()
        };
        let q = request(&req, &SIGNING).query_string();
        assert!(q.contains("object_id=3000"));
        assert!(q.contains("playurl_type=2"));
        assert!(q.contains("qn=64"));
    }

    #[test]
    fn token_goes_into_both_keys_and_empty_token_is_anonymous() {
        let logged = TvSigning {
            access_key: Some("tok"),
            ..SIGNING
        };
        let q = request(&ugc(), &logged).query_string();
        assert!(q.starts_with("access_key=tok&"), "{q}");
        assert!(q.contains("&mobile_access_key=tok&"));

        let empty = TvSigning {
            access_key: Some(""),
            ..SIGNING
        };
        assert_eq!(
            request(&ugc(), &empty).query,
            request(&ugc(), &SIGNING).query
        );
    }

    #[test]
    fn missing_durl_is_an_empty_list_and_failures_carry_the_message() {
        assert!(parse(r#"{"code":0,"data":null}"#).expect("成功").is_empty());
        assert!(
            parse(r#"{"code":0,"data":{"durl":[]}}"#)
                .expect("成功")
                .is_empty()
        );
        let err = parse(r#"{"code":-404,"message":"啥都木有"}"#).expect_err("失败");
        assert_eq!(err.code(), Some(-404));
        assert!(err.detail().contains("啥都木有"));
    }
}
