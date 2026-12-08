//! 直播写操作的请求构造与解析（#563）。
//!
//! 对应基线 `LiveHttp`（`v0.1.0:lib/http/live.dart`，本片迁完已删）剩下的写接口：
//! 发弹幕、点赞上报、屏蔽关键词增删、屏蔽 / 解除屏蔽用户、举报弹幕、举报
//! 醒目留言、首页卡片「不感兴趣」、保存「我的常用」分区。举报理由表在
//! [`bili_domain::live::live_report_reasons`]。
//!
//! 基线里还有一条 `liveSetSilent`（`/liveact/user_silent`，禁言设置），全仓库
//! 没有调用点，随本片删掉而不是迁过来。
//!
//! 全部挂在 `api.live.bilibili.com`（base_url 由调用方给），账号按
//! `bili_domain::account` 的接口表：点赞上报归 `heartbeat`、不感兴趣归
//! `recommend`，其余落默认的 `main`。
//!
//! ## 形状一览
//!
//! | 写操作 | 体 | csrf | 签名 | 幂等 |
//! | --- | --- | --- | --- | --- |
//! | 发弹幕 | 表单 | `csrf` + `csrf_token` | 查询串 WBI | `Unsafe` |
//! | 点赞上报 | 表单 | `csrf`，**在签名里** | 表单 WBI | `Unsafe` |
//! | 屏蔽词增 | 表单 | `csrf` + `csrf_token` | 无 | `Unsafe` |
//! | 屏蔽词删 / 屏蔽用户 | 表单 | `csrf` + `csrf_token` | 无 | `Idempotent` |
//! | 举报弹幕 / 醒目留言 | 表单 | `csrf` + `csrf_token` | 无 | `Unsafe` |
//! | 常用分区 | 表单 | 无（`access_key`） | APP | `Idempotent` |
//! | 不感兴趣 | GET 查询串 | 无（`access_key`） | APP | — |
//!
//! 幂等定级同 ADR-013 决策三：发弹幕与点赞上报重发等于多一条弹幕 / 多算
//! 几下点赞；举报每次立一条工单；屏蔽词增加重发会撞「已存在」把一次成功
//! 报成失败。屏蔽用户的 `type` 是目标状态（1 屏蔽、0 解除），常用分区是
//! 整串置为，重发无害。
//!
//! **已知差异**：基线发弹幕用的是 dio 的 `FormData`（`multipart/form-data`），
//! 这里发 `application/x-www-form-urlencoded`——传输层的 multipart 只为上传
//! 文件而设。字段与值一致；服务端两种编码都收（网页端是 multipart，常见
//! 第三方客户端用 urlencoded）。

use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::live::{LiveShieldUser, live_report_reason_label};
use serde::Deserialize;

use crate::http::{HttpTransport, Idempotency, RequestContext};
use crate::live::{AppIdentity, app_base};
use crate::request::{CsrfIn, PreparedRequest, PreparedWrite, WriteBody};

/// 接口路径，与基线 `v0.1.0:lib/http/api.dart` 一致。主机是 `api.live.bilibili.com`。
pub mod path {
    pub const SEND_MSG: &str = "/msg/send";
    pub const LIKE_REPORT: &str = "/xlive/app-ucenter/v1/like_info_v3/like/likeReportV3";
    pub const ADD_SHIELD_KEYWORD: &str = "/xlive/web-ucenter/v1/banned/AddShieldKeyword";
    pub const DEL_SHIELD_KEYWORD: &str = "/xlive/web-ucenter/v1/banned/DelShieldKeyword";
    pub const SHIELD_USER: &str = "/liveact/shield_user";
    pub const DM_REPORT: &str = "/xlive/web-ucenter/v1/dMReport/Report";
    pub const SUPER_CHAT_REPORT: &str = "/av/v1/SuperChat/report";
    pub const SET_FAV_TAG: &str = "/xlive/app-interface/v2/second/set_fav_tag";
    pub const FEEDBACK: &str = "/xlive/app-interface/v2/index/feedback";
}

/// 两条 WBI 签名接口共用的 `web_location`。与取流那条是同一个浮点字面量，
/// 签名覆盖它，必须逐字一致。
const WEB_LOCATION: &str = "444.8";

fn kv(k: &str, v: impl Into<String>) -> (String, String) {
    (k.to_owned(), v.into())
}

/// `csrf` + `csrf_token` 都补进表单的那一类（屏蔽、举报、发弹幕）。
fn form_with_token(
    path: &'static str,
    form: Vec<(String, String)>,
    idempotency: Idempotency,
) -> PreparedWrite {
    PreparedWrite {
        path,
        query: Vec::new(),
        body: WriteBody::Form(form),
        csrf: CsrfIn::BodyWithToken,
        idempotency,
    }
}

/// WBI 签名：补 `wts`，按键排序算 `w_rid` 追加在末尾。返回的列表保持
/// 调用方给的顺序（基线 `encWbi` 往同一个 map 里补两个键）。
fn wbi_signed(
    mut params: Vec<(String, String)>,
    mixin_key: &str,
    wts: i64,
) -> Vec<(String, String)> {
    params.push(kv("wts", wts.to_string()));
    let w_rid = bili_protocol::wbi::sign(&params, mixin_key);
    params.push(kv("w_rid", w_rid));
    params
}

/// 发弹幕的参数（基线 `LiveHttp.sendLiveMsg`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LiveMsgParams {
    pub room_id: i64,
    pub msg: String,
    /// 表情弹幕为 1；普通弹幕为 `None`（整个字段不出现）。
    pub dm_type: Option<i64>,
    /// 表情弹幕的 `emoticonOptions`（基线写死 `'[object Object]'`）。给了它
    /// 就**不带** `room_type` … `reply_uname` 那一组。
    pub emoticon_options: Option<String>,
    /// @回复的对象 mid；不回复为 0。
    pub reply_mid: i64,
    /// @回复的那条弹幕 id（基线字段名就叫 `replay_dmid`）；不回复为空串。
    pub reply_dmid: String,
    /// `rnd`：发送时刻的 Unix 秒，由调用方注入。
    pub rnd: i64,
}

/// 发一条直播弹幕。查询串是 WBI 签名的 `web_location`。
#[must_use]
pub fn send_msg_request(p: &LiveMsgParams, mixin_key: &str, wts: i64) -> PreparedWrite {
    let mut form = vec![
        kv("bubble", "0"),
        kv("msg", p.msg.clone()),
        kv("color", "16777215"),
        kv("mode", "1"),
    ];
    if let Some(t) = p.dm_type {
        form.push(kv("dm_type", t.to_string()));
    }
    if let Some(o) = &p.emoticon_options {
        form.push(kv("emoticonOptions", o.clone()));
    } else {
        form.extend([
            kv("room_type", "0"),
            kv("jumpfrom", "0"),
            kv("reply_mid", p.reply_mid.to_string()),
            kv("reply_attr", "0"),
            kv("replay_dmid", p.reply_dmid.clone()),
            kv("statistics", r#"{"appId":100,"platform":5}"#),
            kv("reply_type", "0"),
            kv("reply_uname", ""),
        ]);
    }
    form.extend([
        kv("fontsize", "25"),
        kv("rnd", p.rnd.to_string()),
        kv("roomid", p.room_id.to_string()),
    ]);
    PreparedWrite {
        path: path::SEND_MSG,
        query: wbi_signed(vec![kv("web_location", WEB_LOCATION)], mixin_key, wts),
        body: WriteBody::Form(form),
        csrf: CsrfIn::BodyWithToken,
        idempotency: Idempotency::Unsafe,
    }
}

/// 点赞上报（基线 `LiveHttp.liveLikeReport`）。
///
/// **csrf 由本函数放进表单**：它在 WBI 签名覆盖的参数里，后补等于签了一份
/// 不含它的串（同 `fav::signed_form` 的理由）。它取「记录观看」账号的
/// csrf，与 Cookie 同一个账号。`anchor_id` 未知时整个字段不出现。
#[must_use]
pub fn like_report_request(
    click_time: i64,
    room_id: i64,
    uid: i64,
    anchor_id: Option<i64>,
    csrf: &str,
    mixin_key: &str,
    wts: i64,
) -> PreparedWrite {
    let mut form = vec![
        kv("click_time", click_time.to_string()),
        kv("room_id", room_id.to_string()),
        kv("uid", uid.to_string()),
    ];
    if let Some(a) = anchor_id {
        form.push(kv("anchor_id", a.to_string()));
    }
    form.push(kv("web_location", WEB_LOCATION));
    form.push(kv("csrf", csrf));
    PreparedWrite {
        path: path::LIKE_REPORT,
        query: Vec::new(),
        body: WriteBody::Form(wbi_signed(form, mixin_key, wts)),
        csrf: CsrfIn::None,
        idempotency: Idempotency::Unsafe,
    }
}

/// 添加屏蔽关键词。
#[must_use]
pub fn add_shield_keyword_request(keyword: &str) -> PreparedWrite {
    form_with_token(
        path::ADD_SHIELD_KEYWORD,
        vec![kv("keyword", keyword)],
        Idempotency::Unsafe,
    )
}

/// 删除屏蔽关键词。
#[must_use]
pub fn del_shield_keyword_request(keyword: &str) -> PreparedWrite {
    form_with_token(
        path::DEL_SHIELD_KEYWORD,
        vec![kv("keyword", keyword)],
        Idempotency::Idempotent,
    )
}

/// 屏蔽（`shield = true`，`type=1`）或解除屏蔽（`type=0`）一个用户。
///
/// `uid` 收字符串：屏蔽页的输入框让用户直接填 UID，基线原样发出去，填错由
/// 服务端回错误文案。这里不先解析，免得多一条与基线不同的失败路径。
#[must_use]
pub fn shield_user_request(uid: &str, room_id: i64, shield: bool) -> PreparedWrite {
    form_with_token(
        path::SHIELD_USER,
        vec![
            kv("uid", uid),
            kv("roomid", room_id.to_string()),
            kv("type", if shield { "1" } else { "0" }),
        ],
        Idempotency::Idempotent,
    )
}

#[derive(Deserialize)]
struct ShieldUserDto {
    #[serde(default, deserialize_with = "crate::lenient::opt_i64")]
    uid: Option<i64>,
    #[serde(default)]
    uname: Option<String>,
}

/// 解析屏蔽用户的回执：服务端回显新增的那一条。
///
/// 解除屏蔽时调用方不看载荷，用 [`send`] 即可。
///
/// # Errors
/// 信封失败；成功但 `data` 缺 `uid` 视为协议错误（基线 `as int` 会抛）。
pub fn parse_shield_user(body: &str) -> Result<LiveShieldUser, DomainError> {
    let dto: ShieldUserDto = crate::envelope::unwrap_envelope(body)?;
    let uid = dto
        .uid
        .ok_or_else(|| DomainError::new(ErrorKind::Protocol, "屏蔽用户的回执缺少 uid"))?;
    Ok(LiveShieldUser {
        uid,
        uname: dto.uname.unwrap_or_default(),
    })
}

/// 举报一条直播弹幕（基线 `LiveHttp.liveDmReport`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LiveDmReportParams {
    pub room_id: i64,
    /// 弹幕发送者 mid（`tuid`）。
    pub mid: i64,
    pub msg: String,
    /// 举报理由码（[`bili_domain::live::live_report_reasons`]）。
    pub reason_id: i64,
    pub dm_type: i64,
    /// 弹幕 id（`id_str`）。
    pub id_str: String,
    /// 弹幕时间戳，原样回传。
    pub ts: String,
    /// 弹幕的 `ct`（基线字段名 `sign`）。
    pub sign: String,
}

fn reason_label(code: i64) -> Result<&'static str, DomainError> {
    live_report_reason_label(code).ok_or_else(|| {
        DomainError::new(ErrorKind::Protocol, format!("未知的直播举报理由码 {code}"))
    })
}

/// 举报直播弹幕。
///
/// # Errors
/// 理由码不在表里 → [`ErrorKind::Protocol`]（基线 `map[code]!` 会抛）。
pub fn dm_report_request(p: &LiveDmReportParams) -> Result<PreparedWrite, DomainError> {
    let reason = reason_label(p.reason_id)?;
    Ok(form_with_token(
        path::DM_REPORT,
        vec![
            kv("id", "0"),
            kv("roomid", p.room_id.to_string()),
            kv("tuid", p.mid.to_string()),
            kv("msg", p.msg.clone()),
            kv("reason", reason),
            kv("ts", p.ts.clone()),
            kv("sign", p.sign.clone()),
            kv("reason_id", p.reason_id.to_string()),
            kv("token", ""),
            kv("dm_type", p.dm_type.to_string()),
            kv("id_str", p.id_str.clone()),
            kv("visit_id", ""),
        ],
        Idempotency::Unsafe,
    ))
}

/// 举报一条醒目留言（基线 `LiveHttp.superChatReport`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SuperChatReportParams {
    pub id: i64,
    pub room_id: i64,
    pub uid: i64,
    pub msg: String,
    /// 举报理由码。服务端收的是文案，见 [`super_chat_report_request`]。
    pub reason_id: i64,
    pub ts: i64,
    pub token: String,
}

/// 举报醒目留言。
///
/// 基线把理由**文案**同时填进 `reason` 与 `reason_id`（不是码），照抄。
///
/// # Errors
/// 理由码不在表里 → [`ErrorKind::Protocol`]。
pub fn super_chat_report_request(p: &SuperChatReportParams) -> Result<PreparedWrite, DomainError> {
    let reason = reason_label(p.reason_id)?;
    Ok(form_with_token(
        path::SUPER_CHAT_REPORT,
        vec![
            kv("id", p.id.to_string()),
            kv("roomid", p.room_id.to_string()),
            kv("uid", p.uid.to_string()),
            kv("msg", p.msg.clone()),
            kv("reason", reason),
            kv("ts", p.ts.to_string()),
            kv("sign", ""),
            kv("reason_id", reason),
            kv("token", p.token.clone()),
            kv("id_str", p.id.to_string()),
            kv("visit_id", ""),
        ],
        Idempotency::Unsafe,
    ))
}

/// 保存「我的常用」分区。`tags` 是逗号分隔的分区 id，顺序即目标顺序。
///
/// APP 签名的表单，鉴权靠 `access_key`，不带 csrf（基线如此）。
#[must_use]
pub fn set_fav_tag_request(tags: &str, id: &AppIdentity) -> PreparedWrite {
    let mut form = vec![kv("tags", tags)];
    form.extend(app_base(id));
    PreparedWrite {
        path: path::SET_FAV_TAG,
        query: Vec::new(),
        body: WriteBody::Form(bili_protocol::app_sign::sign(
            &form, &id.appkey, &id.appsec, id.ts,
        )),
        csrf: CsrfIn::None,
        idempotency: Idempotency::Idempotent,
    }
}

/// 首页直播卡片「不感兴趣」。GET，APP 签名，`page` 基线恒为 1。
///
/// `id` / `id_type` 取自卡片的 `LiveFeedbackReason`。
#[must_use]
pub fn feedback_request(
    room_id: i64,
    id: i64,
    id_type: &str,
    ident: &AppIdentity,
) -> PreparedRequest {
    let mut query = app_base(ident);
    query.extend([
        kv("id", id.to_string()),
        kv("id_type", id_type),
        kv("room_id", room_id.to_string()),
        kv("type", "dislike"),
        kv("page", "1"),
    ]);
    PreparedRequest {
        path: path::FEEDBACK,
        query: bili_protocol::app_sign::sign(&query, &ident.appkey, &ident.appsec, ident.ts),
    }
}

// ------------------------------------------------------------------- 发送

/// 发一条没有载荷的写请求。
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

/// 屏蔽一个用户并取回执。
///
/// # Errors
/// 见 [`send`] 与 [`parse_shield_user`]。
pub async fn send_shield_user<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    uid: &str,
    room_id: i64,
) -> Result<LiveShieldUser, DomainError> {
    crate::video_write::send_parsed(
        transport,
        ctx,
        &shield_user_request(uid, room_id, true),
        parse_shield_user,
    )
    .await
}

/// 发「不感兴趣」那条 GET。
///
/// # Errors
/// 见 [`send`]。
pub async fn send_feedback<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    prepared: &PreparedRequest,
) -> Result<(), DomainError> {
    crate::video_write::send_feed_dislike(transport, ctx, prepared).await
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    const MIXIN: &str = "ea1db124af3c7062474693fa704f4ff8";

    fn identity() -> AppIdentity {
        AppIdentity {
            appkey: "dfca71928277209b".to_owned(),
            appsec: "b5475a8825547a4fc26c7d518eaaa02e".to_owned(),
            build: 8_430_300,
            version: "8.43.0".to_owned(),
            statistics: "{}".to_owned(),
            user_agent: "ua".to_owned(),
            buvid: "buvid".to_owned(),
            trace_id: "trace".to_owned(),
            access_key: Some("ak".to_owned()),
            logged_in: true,
            ts: 1_700_000_000,
        }
    }

    fn keys(p: &[(String, String)]) -> Vec<&str> {
        p.iter().map(|(k, _)| k.as_str()).collect()
    }

    #[test]
    fn send_msg_plain_matches_baseline() {
        let p = send_msg_request(
            &LiveMsgParams {
                room_id: 7,
                msg: "hi".into(),
                reply_mid: 3,
                reply_dmid: "d1".into(),
                rnd: 1_700_000_000,
                ..LiveMsgParams::default()
            },
            MIXIN,
            1_700_000_001,
        );
        assert_eq!(p.path, "/msg/send");
        assert_eq!(p.csrf, CsrfIn::BodyWithToken);
        assert_eq!(p.idempotency, Idempotency::Unsafe);
        assert_eq!(
            p.form_string(),
            r#"bubble=0&msg=hi&color=16777215&mode=1&room_type=0&jumpfrom=0&reply_mid=3&reply_attr=0&replay_dmid=d1&statistics={"appId":100,"platform":5}&reply_type=0&reply_uname=&fontsize=25&rnd=1700000000&roomid=7"#
        );
        assert_eq!(keys(&p.query), ["web_location", "wts", "w_rid"]);
        let expected = bili_protocol::wbi::sign(
            &[kv("web_location", "444.8"), kv("wts", "1700000001")],
            MIXIN,
        );
        assert_eq!(p.query[2].1, expected);
    }

    #[test]
    fn send_msg_emoticon_drops_reply_fields() {
        let p = send_msg_request(
            &LiveMsgParams {
                room_id: 7,
                msg: "[dog]".into(),
                dm_type: Some(1),
                emoticon_options: Some("[object Object]".into()),
                rnd: 5,
                ..LiveMsgParams::default()
            },
            MIXIN,
            1,
        );
        assert_eq!(
            p.form_string(),
            "bubble=0&msg=[dog]&color=16777215&mode=1&dm_type=1&emoticonOptions=[object Object]&fontsize=25&rnd=5&roomid=7"
        );
    }

    #[test]
    fn like_report_signs_csrf() {
        let p = like_report_request(4, 7, 9, Some(11), "tok", MIXIN, 100);
        assert_eq!(p.csrf, CsrfIn::None);
        assert_eq!(p.idempotency, Idempotency::Unsafe);
        let form = p.form_fields().expect("form");
        assert_eq!(
            keys(form),
            [
                "click_time",
                "room_id",
                "uid",
                "anchor_id",
                "web_location",
                "csrf",
                "wts",
                "w_rid"
            ]
        );
        let expected = bili_protocol::wbi::sign(&form[..7], MIXIN);
        assert_eq!(form[7].1, expected);
        let p = like_report_request(4, 7, 9, None, "tok", MIXIN, 100);
        assert!(!p.form_string().contains("anchor_id"));
    }

    #[test]
    fn shield_requests() {
        let p = add_shield_keyword_request("词");
        assert_eq!(p.path, path::ADD_SHIELD_KEYWORD);
        assert_eq!(p.form_string(), "keyword=词");
        assert_eq!(p.csrf, CsrfIn::BodyWithToken);
        assert_eq!(p.idempotency, Idempotency::Unsafe);
        assert_eq!(
            del_shield_keyword_request("词").idempotency,
            Idempotency::Idempotent
        );
        assert_eq!(
            shield_user_request("12", 7, true).form_string(),
            "uid=12&roomid=7&type=1"
        );
        assert_eq!(
            shield_user_request("12", 7, false).form_string(),
            "uid=12&roomid=7&type=0"
        );
    }

    #[test]
    fn parse_shield_user_echo() {
        let u = parse_shield_user(r#"{"code":0,"message":"0","data":{"uid":12,"uname":"甲"}}"#)
            .expect("ok");
        assert_eq!(
            u,
            LiveShieldUser {
                uid: 12,
                uname: "甲".into()
            }
        );
        assert!(parse_shield_user(r#"{"code":0,"message":"0","data":{}}"#).is_err());
        assert!(parse_shield_user(r#"{"code":1,"message":"已屏蔽","data":null}"#).is_err());
    }

    #[test]
    fn dm_report_uses_label_and_code() {
        let p = dm_report_request(&LiveDmReportParams {
            room_id: 7,
            mid: 3,
            msg: "m".into(),
            reason_id: 2,
            dm_type: 0,
            id_str: "abc".into(),
            ts: "1700".into(),
            sign: "ct".into(),
        })
        .expect("ok");
        assert_eq!(
            p.form_string(),
            "id=0&roomid=7&tuid=3&msg=m&reason=低俗色情&ts=1700&sign=ct&reason_id=2&token=&dm_type=0&id_str=abc&visit_id="
        );
        assert_eq!(p.idempotency, Idempotency::Unsafe);
        assert!(
            dm_report_request(&LiveDmReportParams {
                reason_id: 99,
                ..LiveDmReportParams::default()
            })
            .is_err()
        );
    }

    #[test]
    fn super_chat_report_puts_label_in_reason_id() {
        let p = super_chat_report_request(&SuperChatReportParams {
            id: 5,
            room_id: 7,
            uid: 3,
            msg: "m".into(),
            reason_id: 0,
            ts: 1700,
            token: "t".into(),
        })
        .expect("ok");
        assert_eq!(
            p.form_string(),
            "id=5&roomid=7&uid=3&msg=m&reason=其他&ts=1700&sign=&reason_id=其他&token=t&id_str=5&visit_id="
        );
    }

    #[test]
    fn fav_tag_is_app_signed_without_csrf() {
        let p = set_fav_tag_request("1,2", &identity());
        assert_eq!(p.csrf, CsrfIn::None);
        assert_eq!(p.idempotency, Idempotency::Idempotent);
        let form = p.form_fields().expect("form");
        assert!(form.iter().any(|(k, v)| k == "tags" && v == "1,2"));
        assert!(form.iter().any(|(k, v)| k == "access_key" && v == "ak"));
        assert_eq!(form.last().map(|(k, _)| k.as_str()), Some("sign"));
        assert!(!form.iter().any(|(k, _)| k == "csrf"));
    }

    #[test]
    fn feedback_query() {
        let p = feedback_request(7, 3, "tag", &identity());
        assert_eq!(p.path, path::FEEDBACK);
        for (k, v) in [
            ("id", "3"),
            ("id_type", "tag"),
            ("room_id", "7"),
            ("type", "dislike"),
            ("page", "1"),
            ("access_key", "ak"),
        ] {
            assert!(p.query.iter().any(|(a, b)| a == k && b == v), "缺 {k}={v}");
        }
        assert_eq!(p.query.last().map(|(k, _)| k.as_str()), Some("sign"));
    }
}
