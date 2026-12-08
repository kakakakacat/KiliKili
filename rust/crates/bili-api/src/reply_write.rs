//! 评论区写操作的请求构造与解析（#386）。
//!
//! 对应基线 `ReplyHttp` 的点赞、点踩、置顶、举报与 `VideoHttp.replyAdd`
//! （`v0.1.0:lib/http/reply.dart`、`v0.1.0:lib/http/video.dart`，本片迁完已删）。删除评论早在
//! S4（#54）就迁了，在 [`crate::video_write::reply_del_request`]。
//!
//! 全部挂在 `api.bilibili.com`，Cookie + 表单里的 `csrf`。
//!
//! ## 幂等定级（ADR-013 决策三）
//!
//! | 写操作 | 级别 | 依据 |
//! | --- | --- | --- |
//! | 点赞 / 点踩 | `Idempotent` | `action` 是目标状态（1 置为、0 取消），不是 toggle |
//! | 置顶 | `Idempotent` | 同上，`action` 1 置顶、0 取消 |
//! | 举报 | `Unsafe` | 服务端每收一次立一条工单，查不到上一次立没立（同补充十九的私信举报） |
//! | 发评论 | `Unsafe` | 重发 = 用户看得见的两条相同评论（决策三样例表） |
//!
//! 发评论在 S4 时因为依赖 gRPC 评论模型而没迁（ADR-013 补充十一）；那个模型
//! 已随 S2 迁完（`reply_grpc_store::from_rest_reply`），这里把它补上。

use bili_domain::error::DomainError;
use bili_domain::reply_grpc::ReplyEntity;
use serde::Deserialize;

use crate::http::{HttpTransport, Idempotency, RequestContext};
use crate::request::PreparedWrite;

/// 接口路径，与基线 `v0.1.0:lib/http/api.dart` 一致。主机是 `api.bilibili.com`。
pub mod path {
    pub const LIKE: &str = "/x/v2/reply/action";
    pub const HATE: &str = "/x/v2/reply/hate";
    pub const ADD: &str = "/x/v2/reply/add";
    pub const TOP: &str = "/x/v2/reply/top";
    pub const REPORT: &str = "/x/v2/reply/report";
}

fn flag(on: bool) -> String {
    if on { "1" } else { "0" }.to_owned()
}

fn target(kind: i64, oid: i64, rpid: i64) -> Vec<(String, String)> {
    vec![
        ("type".to_owned(), kind.to_string()),
        ("oid".to_owned(), oid.to_string()),
        ("rpid".to_owned(), rpid.to_string()),
    ]
}

/// 评论点赞（`like = true`）或取消（`false`）。
#[must_use]
pub fn like_request(kind: i64, oid: i64, rpid: i64, like: bool) -> PreparedWrite {
    let mut form = target(kind, oid, rpid);
    form.push(("action".to_owned(), flag(like)));
    PreparedWrite::form_only(path::LIKE, form, Idempotency::Idempotent)
}

/// 评论点踩（`hate = true`）或取消（`false`）。
#[must_use]
pub fn hate_request(kind: i64, oid: i64, rpid: i64, hate: bool) -> PreparedWrite {
    let mut form = target(kind, oid, rpid);
    form.push(("action".to_owned(), flag(hate)));
    PreparedWrite::form_only(path::HATE, form, Idempotency::Idempotent)
}

/// UP 主置顶（`top = true`）或取消置顶。字段顺序照基线：`oid` 在前。
#[must_use]
pub fn top_request(kind: i64, oid: i64, rpid: i64, top: bool) -> PreparedWrite {
    PreparedWrite::form_only(
        path::TOP,
        vec![
            ("oid".to_owned(), oid.to_string()),
            ("type".to_owned(), kind.to_string()),
            ("rpid".to_owned(), rpid.to_string()),
            ("action".to_owned(), flag(top)),
        ],
        Idempotency::Idempotent,
    )
}

/// 举报一条评论。
///
/// `reason` 取 `bili_domain::reply_action::comment_report_groups` 里的码；
/// `content` 是补充说明，空时不带；`ban_uid` 同时把作者拉进黑名单。
///
/// 基线把评论区类型写死成 `type=1`（视频），而不是取这条评论的类型——照抄，
/// 改它是另一件事。`add_blacklist` 是 dio 对 bool 的表单编码 `true`/`false`。
#[must_use]
pub fn report_request(
    oid: i64,
    rpid: i64,
    reason: i64,
    content: Option<&str>,
    ban_uid: bool,
) -> PreparedWrite {
    let mut form = vec![
        ("add_blacklist".to_owned(), ban_uid.to_string()),
        ("gaia_source".to_owned(), "main_h5".to_owned()),
        ("oid".to_owned(), oid.to_string()),
        ("platform".to_owned(), "android".to_owned()),
        ("reason".to_owned(), reason.to_string()),
        ("rpid".to_owned(), rpid.to_string()),
        ("scene".to_owned(), "main".to_owned()),
        ("type".to_owned(), "1".to_owned()),
    ];
    if let Some(c) = content {
        form.push(("content".to_owned(), c.to_owned()));
    }
    PreparedWrite::form_only(path::REPORT, form, Idempotency::Unsafe)
}

/// 发评论的参数（基线 `VideoHttp.replyAdd`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplyAddParams {
    /// 评论区类型（视频 1）。
    pub kind: i64,
    pub oid: i64,
    /// 根评论 rpid；发根评论为 0。
    pub root: i64,
    /// 父评论 rpid；发根评论为 0。
    pub parent: i64,
    /// 正文。回复楼中楼时的「回复 @xx :」前缀由
    /// `bili_domain::reply_action::reply_message` 先拼好。
    pub message: String,
    /// 正文里 @ 到的人：昵称 → mid，按出现顺序，同名只留第一个。
    pub at_name_to_mid: Vec<(String, i64)>,
    /// 已上传配图的 JSON 数组原文（宿主上传后拼好，字段见基线
    /// `_uploadPictures`）；没有配图为 `None`。
    pub pictures_json: Option<String>,
    pub sync_to_dynamic: bool,
}

/// 发一条评论。
#[must_use]
pub fn add_request(p: &ReplyAddParams) -> PreparedWrite {
    let mut form = vec![
        ("type".to_owned(), p.kind.to_string()),
        ("oid".to_owned(), p.oid.to_string()),
    ];
    if p.root != 0 {
        form.push(("root".to_owned(), p.root.to_string()));
    }
    if p.parent != 0 {
        form.push(("parent".to_owned(), p.parent.to_string()));
    }
    form.push(("message".to_owned(), p.message.clone()));
    if !p.at_name_to_mid.is_empty() {
        // 基线 `jsonEncode(Map<String, int>)`，同名先到先得；JSON 对象的键序
        // 服务端不看。
        let mut map = serde_json::Map::new();
        for (name, mid) in &p.at_name_to_mid {
            map.entry(name.clone())
                .or_insert_with(|| serde_json::Value::from(*mid));
        }
        form.push((
            "at_name_to_mid".to_owned(),
            serde_json::Value::Object(map).to_string(),
        ));
    }
    if let Some(pics) = &p.pictures_json {
        form.push(("pictures".to_owned(), pics.clone()));
    }
    if p.sync_to_dynamic {
        form.push(("sync_to_dynamic".to_owned(), "1".to_owned()));
    }
    PreparedWrite::form_only(path::ADD, form, Idempotency::Unsafe)
}

#[derive(Deserialize)]
struct AddDto {
    reply: Option<serde_json::Value>,
}

/// 解析发评论的回执：服务端回的那条评论。
///
/// 信封失败是失败；信封成功而那条评论缺失或解析不了，仍算发送成功、返回
/// `None`（基线同：评论已经发出去了，只是没法立刻插到列表里）。
///
/// # Errors
/// 信封失败沿用统一分类。
pub fn parse_add(body: &str) -> Result<Option<ReplyEntity>, DomainError> {
    let dto: Option<AddDto> = crate::envelope::unwrap_envelope_nullable(body)?;
    Ok(dto
        .and_then(|d| d.reply)
        .and_then(|v| crate::reply_grpc_store::from_rest_reply(&v.to_string()).ok()))
}

/// 发一条没有载荷的写请求（赞、踩、置顶、举报）。
///
/// # Errors
/// 传输、状态码、信封三类失败。
pub async fn send<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    prepared: &PreparedWrite,
) -> Result<(), DomainError> {
    crate::video_write::send_write(transport, ctx, prepared).await
}

/// 发评论。
///
/// # Errors
/// 见 [`send`]。
pub async fn send_add<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    params: &ReplyAddParams,
) -> Result<Option<ReplyEntity>, DomainError> {
    crate::video_write::send_parsed(transport, ctx, &add_request(params), parse_add).await
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::request::CsrfIn;

    #[test]
    fn like_and_hate_send_target_state() {
        let p = like_request(1, 100, 200, true);
        assert_eq!(p.path, "/x/v2/reply/action");
        assert_eq!(p.form_string(), "type=1&oid=100&rpid=200&action=1");
        assert_eq!(p.csrf, CsrfIn::Body);
        assert_eq!(p.idempotency, Idempotency::Idempotent);
        assert_eq!(
            like_request(1, 100, 200, false).form_string(),
            "type=1&oid=100&rpid=200&action=0"
        );
        let p = hate_request(1, 100, 200, true);
        assert_eq!(p.path, "/x/v2/reply/hate");
        assert_eq!(p.form_string(), "type=1&oid=100&rpid=200&action=1");
    }

    #[test]
    fn top_action_is_target_state() {
        let p = top_request(1, 100, 200, true);
        assert_eq!(p.path, "/x/v2/reply/top");
        assert_eq!(p.form_string(), "oid=100&type=1&rpid=200&action=1");
        assert_eq!(
            top_request(1, 100, 200, false).form_string(),
            "oid=100&type=1&rpid=200&action=0"
        );
    }

    #[test]
    fn report_is_unsafe_and_matches_baseline() {
        let p = report_request(100, 200, 22, Some("说明"), true);
        assert_eq!(p.idempotency, Idempotency::Unsafe);
        assert_eq!(
            p.form_string(),
            "add_blacklist=true&gaia_source=main_h5&oid=100&platform=android&reason=22\
             &rpid=200&scene=main&type=1&content=说明"
        );
        assert!(
            !report_request(100, 200, 9, None, false)
                .form_string()
                .contains("content")
        );
    }

    #[test]
    fn add_omits_empty_fields() {
        let p = add_request(&ReplyAddParams {
            kind: 1,
            oid: 100,
            message: "你好".into(),
            ..ReplyAddParams::default()
        });
        assert_eq!(p.idempotency, Idempotency::Unsafe);
        assert_eq!(p.form_string(), "type=1&oid=100&message=你好");

        let p = add_request(&ReplyAddParams {
            kind: 1,
            oid: 100,
            root: 5,
            parent: 6,
            message: "@a @b".into(),
            at_name_to_mid: vec![("a".into(), 1), ("b".into(), 2), ("a".into(), 3)],
            pictures_json: Some("[]".into()),
            sync_to_dynamic: true,
        });
        assert_eq!(
            p.form_string(),
            r#"type=1&oid=100&root=5&parent=6&message=@a @b&at_name_to_mid={"a":1,"b":2}&pictures=[]&sync_to_dynamic=1"#
        );
    }

    #[test]
    fn parse_add_tolerates_missing_reply() {
        assert_eq!(
            parse_add(r#"{"code":0,"message":"0","data":{}}"#).expect("ok"),
            None
        );
        assert!(parse_add(r#"{"code":12015,"message":"需要验证码","data":null}"#).is_err());
        let body = r#"{"code":0,"message":"0","data":{"reply":{"rpid":9,"oid":100,"type":1,
            "mid":3,"root":0,"parent":0,"ctime":1700000000,"like":0,
            "member":{"mid":"3","uname":"x","avatar":""},"content":{"message":"hi"}}}}"#;
        let r = parse_add(body).expect("ok").expect("reply");
        assert_eq!(r.id, 9);
        assert_eq!(r.content.message, "hi");
    }
}
