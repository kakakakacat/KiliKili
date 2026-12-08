//! 发布 / 转发 / 编辑 / 删除动态与评论区开关（issue #489）。
//!
//! 对应基线 `DynamicsHttp.createDynamic` / `editDyn`（`v0.1.0:lib/http/dynamics.dart`）、
//! `MsgHttp.removeDynamic`（`v0.1.0:lib/http/msg.dart`）与
//! `ReplyHttp.replySubjectModify`（`v0.1.0:lib/http/reply.dart`），本片迁完已删。
//! 请求体怎么拼在 `bili_domain::dyn_publish`，这里只管路径、查询串、csrf 的
//! 位置与签名。全部挂在 `api.bilibili.com`，落主账号。
//!
//! ## 幂等定级（ADR-013 决策三）
//!
//! | 写操作 | 级别 | 依据 |
//! | --- | --- | --- |
//! | 发布 / 转发 | `Unsafe` | 重发 = 两条一样的动态 |
//! | 编辑 | `Idempotent` | 整条内容覆盖写，重发结果相同 |
//! | 删除 | `Idempotent` | 删过再删只是报不存在 |
//! | 评论区开关 | `Idempotent` | `action` 是目标状态 |
//!
//! ## 编辑接口的签名
//!
//! 编辑的查询串要 WBI 签名，而 csrf 就在查询串里、被签名覆盖，所以它和
//! `msg::remove_session_request` 一样由参数传进来、`CsrfIn::None`——事后
//! 补的话 `w_rid` 对不上（ADR-013 决策四的显式例外）。

use bili_domain::dyn_publish::{self, DynDraft, PublishOption, ReplyOption, RepostTarget};
use bili_domain::error::{DomainError, ErrorKind};
use serde_json::{Value, json};

use crate::http::{HttpTransport, Idempotency, RequestContext};
use crate::request::{CsrfIn, PreparedWrite, WriteBody};

/// 接口路径，与基线 `v0.1.0:lib/http/api.dart` 一致。
pub mod path {
    pub const CREATE: &str = "/x/dynamic/feed/create/dyn";
    pub const EDIT: &str = "/x/dynamic/feed/edit/dyn";
    pub const REMOVE: &str = "/x/dynamic/feed/operate/remove";
    pub const REPLY_SUBJECT_MODIFY: &str = "/x/v2/reply/subject/modify";
}

const CREATE_DEVICE_REQ: &str = r#"{"platform": "web", "device": "pc"}"#;
const CREATE_WEB_REQ: &str = r#"{"spm_id": "333.999"}"#;
const EDIT_DEVICE_REQ: &str = r#"{"platform":"web","device":"pc","spmid":"333.1368"}"#;

// ------------------------------------------------------------ 请求体

/// `dyn_req.option`。三样都没给时返回 `None`（整个 `option` 不带）；给了任何一样——哪怕
/// 只是「允许评论」——都带一个对象，与基线一致。
#[must_use]
pub fn option_json(o: &PublishOption) -> Option<Value> {
    if o.private_pub.is_none() && o.timer_pub_time.is_none() && o.reply_option.is_none() {
        return None;
    }
    let mut map = serde_json::Map::new();
    if let Some(v) = o.private_pub {
        map.insert("private_pub".to_owned(), json!(v));
    }
    if let Some(v) = o.timer_pub_time {
        map.insert("timer_pub_time".to_owned(), json!(v));
    }
    match o.reply_option {
        Some(ReplyOption::Close) => {
            map.insert("close_comment".to_owned(), json!(1));
        }
        Some(ReplyOption::Choose) => {
            map.insert("up_choose_comment".to_owned(), json!(1));
        }
        Some(ReplyOption::Allow) | None => {}
    }
    Some(Value::Object(map))
}

/// `web_repost_src`。不是转发时 `None`。
#[must_use]
pub fn web_repost_src(t: &RepostTarget) -> Option<Value> {
    if !t.is_repost() {
        return None;
    }
    let mut map = serde_json::Map::new();
    if let Some(id) = &t.dyn_id_str {
        map.insert("dyn_id_str".to_owned(), json!(id));
    }
    if let Some(rid) = t.rid {
        map.insert(
            "revs_id".to_owned(),
            json!({ "dyn_type": t.dyn_type, "rid": rid }),
        );
    }
    Some(Value::Object(map))
}

/// 预约卡片的 `attach_card`。目前只有发布页「附加预约」一种附加卡。
#[must_use]
pub fn reserve_attach_card(reserve_id: i64) -> Value {
    json!({
        "common_card": {
            "type": 14,
            "biz_id": reserve_id,
            "reserve_source": 0,
            "reserve_lottery": 0,
        }
    })
}

const APP_META_FROM: &str = "create.dynamic.web";

/// `meta` 的值。编辑接口在查询串里再以字符串形式带一份。
#[must_use]
pub fn app_meta() -> Value {
    json!({ "app_meta": { "from": APP_META_FROM, "mobi_app": "web" } })
}

/// 组装 `dyn_req`。`repost_rid` / `repost_dyn` 只用来定 `scene`。
#[must_use]
pub fn dyn_req(draft: &DynDraft, repost_rid: bool, repost_dyn: bool, upload_id: &str) -> Value {
    let mut content = serde_json::Map::new();
    content.insert("contents".to_owned(), json!(draft.contents));
    if let Some(title) = draft.title.as_deref().filter(|t| !t.is_empty()) {
        content.insert("title".to_owned(), json!(title));
    }

    let mut req = serde_json::Map::new();
    req.insert("content".to_owned(), Value::Object(content));
    if let Some(option) = option_json(&draft.option) {
        req.insert("option".to_owned(), option);
    }
    req.insert(
        "scene".to_owned(),
        json!(dyn_publish::scene(
            repost_rid,
            repost_dyn,
            draft.pics.is_some()
        )),
    );
    if let Some(pics) = &draft.pics {
        req.insert("pics".to_owned(), json!(pics));
    }
    // 基线没有附加卡时也带 `"attach_card": null`。
    req.insert(
        "attach_card".to_owned(),
        draft
            .attach_reserve_id
            .map_or(Value::Null, reserve_attach_card),
    );
    req.insert("upload_id".to_owned(), json!(upload_id));
    req.insert("meta".to_owned(), app_meta());
    if let Some((id, name)) = &draft.topic {
        req.insert(
            "topic".to_owned(),
            json!({
                "id": id,
                "name": name,
                "from_source": "dyn.web.list",
                "from_topic_id": 0,
            }),
        );
    }
    Value::Object(req)
}

/// 发新动态 / 转发的整个请求体。
#[must_use]
pub fn create_body(draft: &DynDraft, repost: &RepostTarget, upload_id: &str) -> Value {
    let mut body = serde_json::Map::new();
    body.insert(
        "dyn_req".to_owned(),
        dyn_req(
            draft,
            repost.rid.is_some(),
            repost.dyn_id_str.is_some(),
            upload_id,
        ),
    );
    if let Some(src) = web_repost_src(repost) {
        body.insert("web_repost_src".to_owned(), src);
    }
    Value::Object(body)
}

/// 编辑动态的整个请求体。`repost_dyn_id` 是被编辑的这条转发所转的原动态。
#[must_use]
pub fn edit_body(
    draft: &DynDraft,
    dyn_id: &str,
    repost_dyn_id: Option<&str>,
    upload_id: &str,
) -> Value {
    let mut body = serde_json::Map::new();
    body.insert(
        "dyn_req".to_owned(),
        dyn_req(draft, false, repost_dyn_id.is_some(), upload_id),
    );
    body.insert("dyn_id_str".to_owned(), json!(dyn_id));
    if let Some(id) = repost_dyn_id {
        body.insert("web_repost_src".to_owned(), json!({ "dyn_id_str": id }));
    }
    Value::Object(body)
}

// ------------------------------------------------------------ 请求

/// 发新动态或转发。`upload_id` 用 [`dyn_publish::upload_id`] 算。
#[must_use]
pub fn create_request(draft: &DynDraft, repost: &RepostTarget, upload_id: &str) -> PreparedWrite {
    PreparedWrite {
        path: path::CREATE,
        query: vec![
            ("platform".to_owned(), "web".to_owned()),
            (
                "x-bili-device-req-json".to_owned(),
                CREATE_DEVICE_REQ.to_owned(),
            ),
            ("x-bili-web-req-json".to_owned(), CREATE_WEB_REQ.to_owned()),
        ],
        body: WriteBody::Json(create_body(draft, repost, upload_id)),
        csrf: CsrfIn::Query,
        idempotency: Idempotency::Unsafe,
    }
}

/// 编辑动态的签名输入。
#[derive(Debug, Clone)]
pub struct EditSign<'a> {
    /// 主账号 csrf；未登录时空串（基线 `Accounts.main.csrf` 也是空串）。
    pub csrf: &'a str,
    pub mixin_key: &'a str,
    pub wts: i64,
}

/// 编辑动态。查询串 WBI 签名、csrf 在签名里（见模块文档）。
#[must_use]
pub fn edit_request(
    draft: &DynDraft,
    dyn_id: &str,
    repost_dyn_id: Option<&str>,
    upload_id: &str,
    sign: &EditSign<'_>,
) -> PreparedWrite {
    let mut query = vec![
        ("platform".to_owned(), "web".to_owned()),
        ("csrf".to_owned(), sign.csrf.to_owned()),
        (
            "x-bili-device-req-json".to_owned(),
            EDIT_DEVICE_REQ.to_owned(),
        ),
        ("w_dyn_req.upload_id".to_owned(), upload_id.to_owned()),
        ("w_dyn_req.meta".to_owned(), app_meta().to_string()),
        ("wts".to_owned(), sign.wts.to_string()),
    ];
    query.sort_by(|a, b| a.0.cmp(&b.0));
    let w_rid = bili_protocol::wbi::sign(&query, sign.mixin_key);
    query.push(("w_rid".to_owned(), w_rid));
    PreparedWrite {
        path: path::EDIT,
        query,
        body: WriteBody::Json(edit_body(draft, dyn_id, repost_dyn_id, upload_id)),
        csrf: CsrfIn::None,
        idempotency: Idempotency::Idempotent,
    }
}

/// 删除动态。基线的 `dyn_type` / `rid_str` 两个可选参数没有调用点传过，不带。
#[must_use]
pub fn remove_request(dyn_id_str: &str) -> PreparedWrite {
    PreparedWrite {
        path: path::REMOVE,
        query: vec![("platform".to_owned(), "web".to_owned())],
        body: WriteBody::Json(json!({ "dyn_id_str": dyn_id_str })),
        csrf: CsrfIn::Query,
        idempotency: Idempotency::Idempotent,
    }
}

/// 评论区开关 / 精选（动态详情「互动设置」）。`action` 由宿主按菜单项给。
#[must_use]
pub fn reply_subject_modify_request(oid: i64, kind: i64, action: i64) -> PreparedWrite {
    PreparedWrite::form_only(
        path::REPLY_SUBJECT_MODIFY,
        vec![
            ("oid".to_owned(), oid.to_string()),
            ("type".to_owned(), kind.to_string()),
            ("action".to_owned(), action.to_string()),
        ],
        Idempotency::Idempotent,
    )
}

/// 发布成功后服务端给的新动态 id。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DynCreated {
    pub dyn_id: Option<i64>,
    pub dyn_id_str: Option<String>,
}

fn as_i64(v: &Value) -> Option<i64> {
    v.as_i64()
        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
}

/// # Errors
/// 信封错误（含业务码非 0）。
pub fn parse_create(body: &str) -> Result<DynCreated, DomainError> {
    let data: Option<Value> = crate::envelope::unwrap_envelope_nullable(body)?;
    let Some(data) = data else {
        return Ok(DynCreated::default());
    };
    if !data.is_object() {
        return Err(DomainError::new(
            ErrorKind::Protocol,
            "发布动态响应的 data 不是对象",
        ));
    }
    let dyn_id = data.get("dyn_id").and_then(as_i64);
    let dyn_id_str = data
        .get("dyn_id_str")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| dyn_id.map(|id| id.to_string()));
    Ok(DynCreated { dyn_id, dyn_id_str })
}

/// 评论区开关成功时服务端给的提示（`data.action_toast`）。
///
/// # Errors
/// 信封错误（含业务码非 0）。
pub fn parse_reply_subject_modify(body: &str) -> Result<Option<String>, DomainError> {
    let data: Option<Value> = crate::envelope::unwrap_envelope_nullable(body)?;
    Ok(data
        .as_ref()
        .and_then(|d| d.get("action_toast"))
        .and_then(Value::as_str)
        .map(str::to_owned))
}

/// # Errors
/// 传输、状态码、信封三类失败。
pub async fn send_create<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    prepared: &PreparedWrite,
) -> Result<DynCreated, DomainError> {
    crate::video_write::send_parsed(transport, ctx, prepared, parse_create).await
}

/// 编辑、删除这类没有载荷的写操作。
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

/// # Errors
/// 传输、状态码、信封三类失败。
pub async fn send_reply_subject_modify<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    oid: i64,
    kind: i64,
    action: i64,
) -> Result<Option<String>, DomainError> {
    crate::video_write::send_parsed(
        transport,
        ctx,
        &reply_subject_modify_request(oid, kind, action),
        parse_reply_subject_modify,
    )
    .await
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use bili_domain::dyn_publish::{ContentNode, PublishOption};

    fn draft() -> DynDraft {
        DynDraft {
            contents: vec![ContentNode {
                raw_text: "hi".to_owned(),
                node_type: 1,
                biz_id: String::new(),
            }],
            option: PublishOption::default(),
            ..Default::default()
        }
    }

    #[test]
    fn create_query_and_csrf_position() {
        let p = create_request(&draft(), &RepostTarget::default(), "1_2_3000");
        assert_eq!(p.path, "/x/dynamic/feed/create/dyn");
        assert_eq!(p.csrf, CsrfIn::Query);
        assert_eq!(p.idempotency, Idempotency::Unsafe);
        assert_eq!(
            p.query,
            vec![
                ("platform".to_owned(), "web".to_owned()),
                (
                    "x-bili-device-req-json".to_owned(),
                    r#"{"platform": "web", "device": "pc"}"#.to_owned()
                ),
                (
                    "x-bili-web-req-json".to_owned(),
                    r#"{"spm_id": "333.999"}"#.to_owned()
                ),
            ]
        );
        let WriteBody::Json(body) = &p.body else {
            panic!("发布动态应是 JSON 体");
        };
        assert_eq!(body["dyn_req"]["upload_id"], "1_2_3000");
    }

    #[test]
    fn edit_query_is_signed_with_csrf_inside() {
        let sign = EditSign {
            csrf: "tok",
            mixin_key: "mixin",
            wts: 1_700_000_000,
        };
        let p = edit_request(&draft(), "123", Some("456"), "9_1700000000_1234", &sign);
        assert_eq!(p.path, "/x/dynamic/feed/edit/dyn");
        assert_eq!(p.csrf, CsrfIn::None);
        let keys: Vec<&str> = p.query.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(
            keys,
            vec![
                "csrf",
                "platform",
                "w_dyn_req.meta",
                "w_dyn_req.upload_id",
                "wts",
                "x-bili-device-req-json",
                "w_rid",
            ]
        );
        let get = |k: &str| {
            p.query
                .iter()
                .find(|(key, _)| key == k)
                .map(|(_, v)| v.clone())
                .unwrap()
        };
        assert_eq!(get("csrf"), "tok");
        assert_eq!(
            get("w_dyn_req.meta"),
            r#"{"app_meta":{"from":"create.dynamic.web","mobi_app":"web"}}"#
        );
        // w_rid 覆盖 csrf：换一个 csrf 签名就变。
        let unsigned: Vec<_> = p.query[..p.query.len() - 1].to_vec();
        assert_eq!(get("w_rid"), bili_protocol::wbi::sign(&unsigned, "mixin"));
        let other = edit_request(
            &draft(),
            "123",
            None,
            "9_1700000000_1234",
            &EditSign {
                csrf: "other",
                ..sign
            },
        );
        assert_ne!(other.query.last(), p.query.last());

        let WriteBody::Json(body) = &p.body else {
            panic!("编辑动态应是 JSON 体");
        };
        assert_eq!(body["dyn_id_str"], "123");
        assert_eq!(body["web_repost_src"]["dyn_id_str"], "456");
        assert_eq!(body["dyn_req"]["upload_id"], "9_1700000000_1234");
    }

    #[test]
    fn remove_and_subject_modify_shapes() {
        let p = remove_request("789");
        assert_eq!(p.path, "/x/dynamic/feed/operate/remove");
        assert_eq!(p.csrf, CsrfIn::Query);
        assert_eq!(p.query, vec![("platform".to_owned(), "web".to_owned())]);
        assert_eq!(p.body, WriteBody::Json(json!({"dyn_id_str": "789"})));

        let p = reply_subject_modify_request(100, 17, 1);
        assert_eq!(p.path, "/x/v2/reply/subject/modify");
        assert_eq!(p.csrf, CsrfIn::Body);
        assert_eq!(p.form_string(), "oid=100&type=17&action=1");
    }

    #[test]
    fn parse_create_reads_ids() {
        let created = parse_create(
            r#"{"code":0,"message":"0","data":{"dyn_id":1000000000000000001,"dyn_id_str":"1000000000000000001","dyn_type":1}}"#,
        )
        .unwrap();
        assert_eq!(created.dyn_id, Some(1_000_000_000_000_000_001));
        assert_eq!(created.dyn_id_str.as_deref(), Some("1000000000000000001"));

        let only_num = parse_create(r#"{"code":0,"data":{"dyn_id":5}}"#).unwrap();
        assert_eq!(only_num.dyn_id_str.as_deref(), Some("5"));

        assert_eq!(
            parse_create(r#"{"code":0,"data":null}"#).unwrap(),
            DynCreated::default()
        );
        let err = parse_create(r#"{"code":-101,"message":"账号未登录"}"#).unwrap_err();
        assert_eq!(err.code(), Some(-101));
    }

    #[test]
    fn parse_subject_modify_toast() {
        assert_eq!(
            parse_reply_subject_modify(r#"{"code":0,"data":{"action_toast":"已关闭评论"}}"#)
                .unwrap()
                .as_deref(),
            Some("已关闭评论")
        );
        assert_eq!(
            parse_reply_subject_modify(r#"{"code":0,"data":{}}"#).unwrap(),
            None
        );
        assert!(parse_reply_subject_modify(r#"{"code":12002,"message":"x"}"#).is_err());
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod body_tests {
    use super::*;
    use bili_domain::dyn_publish::{ContentNode, PubPic};

    #[test]
    fn option_combinations() {
        assert_eq!(option_json(&PublishOption::default()), None);
        let allow = PublishOption {
            reply_option: Some(ReplyOption::Allow),
            ..Default::default()
        };
        assert_eq!(option_json(&allow), Some(json!({})));
        let close = PublishOption {
            private_pub: Some(1),
            timer_pub_time: Some(1_700_000_000),
            reply_option: Some(ReplyOption::Close),
        };
        assert_eq!(
            option_json(&close),
            Some(json!({"private_pub": 1, "timer_pub_time": 1_700_000_000, "close_comment": 1}))
        );
        let choose = PublishOption {
            reply_option: Some(ReplyOption::Choose),
            ..Default::default()
        };
        assert_eq!(option_json(&choose), Some(json!({"up_choose_comment": 1})));
        let private_only = PublishOption {
            private_pub: Some(1),
            ..Default::default()
        };
        assert_eq!(option_json(&private_only), Some(json!({"private_pub": 1})));
    }

    fn draft() -> DynDraft {
        DynDraft {
            contents: vec![ContentNode::text("hi")],
            title: Some(String::new()),
            pics: None,
            option: PublishOption {
                reply_option: Some(ReplyOption::Allow),
                ..Default::default()
            },
            topic: None,
            attach_reserve_id: None,
        }
    }

    #[test]
    fn create_plain_text() {
        let body = create_body(&draft(), &RepostTarget::default(), "1_2_3000");
        assert_eq!(
            body,
            json!({
                "dyn_req": {
                    "content": {"contents": [{"raw_text": "hi", "type": 1, "biz_id": ""}]},
                    "option": {},
                    "scene": 1,
                    "attach_card": null,
                    "upload_id": "1_2_3000",
                    "meta": {"app_meta": {"from": "create.dynamic.web", "mobi_app": "web"}},
                }
            })
        );
    }

    #[test]
    fn create_with_pics_title_topic_and_reserve() {
        let mut d = draft();
        d.title = Some("标题".to_owned());
        d.pics = Some(vec![PubPic {
            img_width: Some(10),
            img_height: Some(20),
            img_size: Some(1.5),
            img_src: Some("https://i0.hdslb.com/x.png".to_owned()),
        }]);
        d.topic = Some((11, "话题".to_owned()));
        d.attach_reserve_id = Some(77);
        let body = create_body(&d, &RepostTarget::default(), "u");
        let req = &body["dyn_req"];
        assert_eq!(req["scene"], 2);
        assert_eq!(req["content"]["title"], "标题");
        assert_eq!(
            req["pics"],
            json!([{"img_width": 10, "img_height": 20, "img_size": 1.5, "img_src": "https://i0.hdslb.com/x.png"}])
        );
        assert_eq!(
            req["topic"],
            json!({"id": 11, "name": "话题", "from_source": "dyn.web.list", "from_topic_id": 0})
        );
        assert_eq!(
            req["attach_card"],
            json!({"common_card": {"type": 14, "biz_id": 77, "reserve_source": 0, "reserve_lottery": 0}})
        );
        assert!(body.get("web_repost_src").is_none());
    }

    #[test]
    fn empty_pics_list_still_counts_as_pics() {
        let mut d = draft();
        d.pics = Some(Vec::new());
        assert_eq!(dyn_req(&d, false, false, "u")["scene"], 2);
    }

    #[test]
    fn repost_dynamic_and_repost_archive() {
        let mut d = draft();
        d.option = PublishOption::default();
        let dyn_target = RepostTarget {
            dyn_id_str: Some("900".to_owned()),
            ..Default::default()
        };
        let body = create_body(&d, &dyn_target, "u");
        assert_eq!(body["dyn_req"]["scene"], 4);
        assert!(body["dyn_req"].get("option").is_none());
        assert_eq!(body["web_repost_src"], json!({"dyn_id_str": "900"}));

        let arc = RepostTarget {
            dyn_id_str: None,
            rid: Some(170_001),
            dyn_type: Some(2),
        };
        let body = create_body(&d, &arc, "u");
        assert_eq!(body["dyn_req"]["scene"], 5);
        assert_eq!(
            body["web_repost_src"],
            json!({"revs_id": {"dyn_type": 2, "rid": 170_001}})
        );

        let both = RepostTarget {
            dyn_id_str: Some("900".to_owned()),
            rid: Some(1),
            dyn_type: None,
        };
        assert_eq!(
            create_body(&d, &both, "u")["web_repost_src"],
            json!({"dyn_id_str": "900", "revs_id": {"dyn_type": null, "rid": 1}})
        );
    }

    #[test]
    fn edit_body_shape() {
        let body = edit_body(&draft(), "123", None, "u");
        assert_eq!(body["dyn_id_str"], "123");
        assert_eq!(body["dyn_req"]["scene"], 1);
        assert!(body.get("web_repost_src").is_none());

        let body = edit_body(&draft(), "123", Some("456"), "u");
        assert_eq!(body["dyn_req"]["scene"], 4);
        assert_eq!(body["web_repost_src"], json!({"dyn_id_str": "456"}));
    }
}
