//! 发评论 / 发动态后的「反诈」自检的请求（#612）。判定顺序与结论在
//! [`bili_domain::antifraud`]，这里按它要的一步步发请求。
//!
//! 基线：`v0.1.0:lib/utils/reply_utils.dart`（`ReplyUtils._checkReply`）、
//! `v0.1.0:lib/utils/request_utils.dart`（`RequestUtils.checkCreatedDyn`）、
//! `RustReply._anonymousContext` / `RustDynamic.detail(clearCookie: true)`。

use bili_domain::antifraud::{
    ReplyCheck, ReplyCheckTarget, ReplyFetch, ReplyObservation, ReplyStep, ReplyVerdict, opus_url,
};
use bili_domain::error::DomainError;
use bili_domain::reply::ReplyItem;

use crate::defaults;
use crate::dyn_read::{self, DynDetailKey};
use crate::http::{HttpTransport, RequestContext};
use crate::reply;

/// 根评论列表按时间排（基线 `ReplySortType.time.index`）。
const SORT_TIME: i64 = 0;

/// **刻意不带账号**的上下文（基线 `ReplyHttp.options`：`cookie: ''` 加
/// `NoAccount`，拦截器整段跳过）：不带 Cookie（连匿名 buvid 也不带）、不带
/// 账号头、不带 `referer`，只有基线 `BaseOptions` 的 UA / 压缩两条与
/// `Constants.baseHeaders`。无账号视角是自检的前提，多一个头都可能让服务端
/// 把请求当成「有身份」。
#[must_use]
pub fn no_account_context() -> RequestContext {
    let mut headers = vec![
        ("user-agent".to_owned(), defaults::USER_AGENT.to_owned()),
        ("accept-encoding".to_owned(), "br,gzip".to_owned()),
    ];
    headers.extend(
        defaults::ANONYMOUS_HEADERS
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned())),
    );
    RequestContext {
        base_url: defaults::API_BASE_URL.to_owned(),
        cookie: None,
        csrf: None,
        headers,
        timeout: defaults::TIMEOUT,
    }
}

fn contains(replies: &[ReplyItem], id: i64) -> bool {
    replies.iter().any(|r| r.rpid == Some(id))
}

fn observe<T>(
    r: Result<T, DomainError>,
    found: impl FnOnce(&T) -> (bool, bool),
) -> ReplyObservation {
    match r {
        Ok(v) => {
            let (found, empty) = found(&v);
            ReplyObservation::Page { found, empty }
        }
        Err(e) => ReplyObservation::Failed {
            code: e.code(),
            detail: e.detail().to_owned(),
        },
    }
}

/// 检查一条评论（基线 `ReplyUtils._checkReply` 的内置分支，不含发送后的
/// 等待——那是宿主按 [`bili_domain::antifraud::REPLY_CHECK_DELAY`] 等）。
///
/// `login`：楼中楼接口（`/x/v2/reply/reply`）按接口表选的账号的上下文；
/// `csrf`：**主账号**的 csrf（基线 `Accounts.main.csrf`），未登录给 `None`。
/// 无账号的那几步用 [`no_account_context`]。
pub async fn check_reply<T: HttpTransport>(
    transport: &T,
    login: &RequestContext,
    csrf: Option<&str>,
    target: ReplyCheckTarget,
    is_manual: bool,
) -> ReplyVerdict {
    let anon = no_account_context();
    let id = target.id;
    let (oid, kind) = (target.oid, target.kind);
    let (mut check, mut step) = ReplyCheck::new(target, is_manual);
    loop {
        let fetch = match step {
            ReplyStep::Done(v) => return v,
            ReplyStep::Fetch(f) => f,
        };
        let obs = match fetch {
            ReplyFetch::AnonMainList => observe(
                reply::fetch_reply_list_anonymous(transport, &anon, oid, kind, "", SORT_TIME).await,
                |l| (contains(&l.replies, id), l.replies.is_empty()),
            ),
            ReplyFetch::Floor {
                login: is_login,
                root,
                page,
            } => {
                let (ctx, csrf) = if is_login {
                    (login, csrf)
                } else {
                    (&anon, None)
                };
                observe(
                    reply::fetch_reply_reply_list(
                        transport,
                        ctx,
                        oid,
                        root,
                        kind,
                        i64::from(page),
                        csrf,
                    )
                    .await,
                    |l| (contains(&l.replies, id), l.replies.is_empty()),
                )
            }
        };
        step = check.feed(obs);
    }
}

/// 检查一条动态（基线 `checkCreatedDyn`，不含等待）：无账号取得到详情就是
/// 正常（`true`）。`id` 是动态 id。
pub async fn check_dyn<T: HttpTransport>(transport: &T, id: &str) -> bool {
    let key = DynDetailKey::Id(id.to_owned());
    dyn_read::fetch_detail(transport, &no_account_context(), &key, None)
        .await
        .is_ok()
}

/// 申诉前复制到剪贴板的东西（基线：评论区类型 1 是视频，复制 BV 号；17 是
/// 动态，复制 opus 链接；其余不复制）。
#[must_use]
pub fn reply_appeal_copy(kind: i64, oid: i64) -> Option<String> {
    match kind {
        1 => bili_protocol::bvid::av_to_bv(oid),
        17 => Some(opus_url(oid)),
        _ => None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::sync::Mutex;

    use bili_domain::error::ErrorKind;

    use super::*;
    use crate::http::{HttpGet, HttpPost, HttpResponse};

    /// 按顺序吐出脚本里的响应，记下 URL 与是否带了 Cookie。
    struct Script {
        bodies: Mutex<Vec<String>>,
        seen: Mutex<Vec<(String, bool)>>,
    }

    impl Script {
        fn new(bodies: &[String]) -> Self {
            Self {
                bodies: Mutex::new(bodies.to_vec()),
                seen: Mutex::new(vec![]),
            }
        }
    }

    impl HttpTransport for Script {
        async fn get(&self, request: HttpGet) -> Result<HttpResponse, DomainError> {
            let cookie = request
                .headers
                .iter()
                .any(|(k, _)| k.eq_ignore_ascii_case("cookie"));
            self.seen.lock().unwrap().push((request.url, cookie));
            let body = self.bodies.lock().unwrap().remove(0);
            Ok(HttpResponse { status: 200, body })
        }

        async fn post(&self, _request: HttpPost) -> Result<HttpResponse, DomainError> {
            Err(DomainError::new(ErrorKind::Protocol, "不该发 POST"))
        }
    }

    fn run<F: std::future::Future>(f: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(f)
    }

    fn list(rpids: &[i64]) -> String {
        let replies: Vec<_> = rpids
            .iter()
            .map(|r| serde_json::json!({ "rpid": r }))
            .collect();
        serde_json::json!({ "code": 0, "data": { "replies": replies } }).to_string()
    }

    fn err(code: i64) -> String {
        serde_json::json!({ "code": code, "message": "不可见" }).to_string()
    }

    fn login_ctx() -> RequestContext {
        let mut c = no_account_context();
        c.cookie = Some(bili_domain::redact::Redacted::new("SESSDATA=x".to_owned()));
        c
    }

    fn target(root: i64) -> ReplyCheckTarget {
        ReplyCheckTarget {
            oid: 10,
            kind: 1,
            id: 99,
            root,
            message: "hi".to_owned(),
        }
    }

    #[test]
    fn root_reply_shadow_ban_uses_anon_then_login_then_anon() {
        let t = Script::new(&[list(&[1, 2]), list(&[]), err(12022)]);
        let v = run(check_reply(&t, &login_ctx(), Some("c"), target(0), false));
        assert_eq!(v, ReplyVerdict::ShadowBan);
        let seen = t.seen.lock().unwrap();
        assert!(seen[0].0.contains("/x/v2/reply/main"), "{}", seen[0].0);
        assert!(!seen[0].1);
        assert!(seen[1].0.contains("/x/v2/reply/reply"));
        assert!(seen[1].0.contains("root=99"));
        assert!(seen[1].1, "第二步带登录态");
        assert!(!seen[2].1, "第三步不带 Cookie");
    }

    #[test]
    fn sub_reply_pages_until_found() {
        let t = Script::new(&[list(&[1]), list(&[]), list(&[3]), list(&[99])]);
        let v = run(check_reply(&t, &login_ctx(), None, target(7), true));
        assert_eq!(v, ReplyVerdict::ShadowBan);
        let seen = t.seen.lock().unwrap();
        assert_eq!(seen.len(), 4);
        assert!(seen[1].0.contains("pn=2"), "{}", seen[1].0);
        assert!(seen[3].0.contains("pn=2") && seen[3].1);
    }

    #[test]
    fn no_account_context_carries_no_identity() {
        let c = no_account_context();
        assert!(c.cookie.is_none() && c.csrf.is_none());
        assert!(!c.headers.iter().any(|(k, _)| k == "referer"));
    }

    #[test]
    fn appeal_copy_by_reply_kind() {
        assert_eq!(
            reply_appeal_copy(1, 170_001).as_deref(),
            Some("BV17x411w7KC")
        );
        assert_eq!(
            reply_appeal_copy(17, 5).as_deref(),
            Some("https://www.bilibili.com/opus/5")
        );
        assert_eq!(reply_appeal_copy(11, 5), None);
    }
}
