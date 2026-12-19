//! SponsorBlock API：请求构造、状态码语义与到领域实体的映射。
//!
//! 这是第一条按 **typed 直连**迁移的路径（issue #64，样板），与之前七条
//! 「Rust 解析 → JSON 字符串 → 基线还原成模型」的路径形态不同：实体直接
//! 以 typed 结构跨 FFI，基线侧的模型随之删除（迁移期的记录）。
//!
//! ## 与 bilibili 接口的三点不同
//!
//! 1. **没有业务信封**。成败只看 HTTP 状态码，所以本模块不用
//!    [`crate::envelope`]，也不能用 [`crate::http::check_status`]——那个
//!    函数把 404 归成 `Protocol`，而这里 404 是「这个视频没有片段」，是
//!    正常结果之一。
//! 2. **基地址可配**。用户能在设置里换自建服务器（基线 `Pref.blockServer`），
//!    因此由调用方按请求传入，Rust 不存。
//! 3. **错误文案是协议的一部分**。上游 wiki 对每个状态码都给了确切含义
//!    （400 参数错误、403 被自动审核拒绝、409 重复提交…），基线把这张表
//!    写在 `SponsorBlock.getErrMsg` 里。表留在 Rust：它是对协议的理解，
//!    不是界面措辞；`error_code` 仍带回 HTTP 状态码，调用方要分支照样能分。

use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::sponsor_block::submit::NewSegment;
use bili_domain::sponsor_block::{SegmentSource, SkipSegment, SponsorUserInfo};
use serde::Deserialize;

use crate::http::{HttpGet, HttpPost, HttpTransport, Idempotency, PostBody, RequestContext};
use crate::request::PreparedRequest;

/// 默认服务器。用户可在空降助手设置页改（设置项 `blockServer`，默认值同此）；
/// 设置页的「重置」写回这个值。
///
/// 基线 `HttpString.sponsorBlockBaseUrl` 是 `https://www.bsbsb.top`，2026-12 已
/// 停服（各接口 404）；上游 `e80cf062c` 换成了这个（#997）。
pub const DEFAULT_BASE_URL: &str = "https://bsb.prts.cc";

/// 接口路径。与基线 `v0.1.0:lib/http/sponsor_block_api.dart` 保持一致，
/// 只有状态检测随上游 `e80cf062c` 从 `status/uptime` 换成了 `ready`（#997）。
pub mod path {
    pub const SKIP_SEGMENTS: &str = "skipSegments";
    pub const USER_INFO: &str = "userInfo";
    pub const READY: &str = "ready";
    pub const PORT_VIDEO: &str = "portVideo";
    pub const VOTE_ON_SPONSOR_TIME: &str = "voteOnSponsorTime";
    pub const VIEWED_VIDEO_SPONSOR_TIME: &str = "viewedVideoSponsorTime";
}

/// 一次投票（`voteOnSponsorTime`）投的是什么。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Vote {
    /// 赞成（`type=1`）。
    Up,
    /// 反对（`type=0`）。
    Down,
    /// 改成这个分类（`category=…`）。
    Category(String),
}

/// 一次绑定（`POST portVideo`）的全部参数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortVideo {
    pub bvid: String,
    pub cid: i64,
    /// YouTube 视频 id，见 `bili_domain::sponsor_block::port_video::youtube_video_id`。
    pub ytb_id: String,
    /// 本地生成的 SponsorBlock 用户 ID（基线 `Pref.blockUserID`）。
    pub user_id: String,
    /// 稿件时长（整数秒）。
    pub duration_sec: i64,
}

/// 一次提交（`POST skipSegments`）的全部参数。
#[derive(Debug, Clone, PartialEq)]
pub struct Submission {
    pub bvid: String,
    pub cid: i64,
    /// 本地生成的 SponsorBlock 用户 ID（基线 `Pref.blockUserID`）。
    pub user_id: String,
    /// 基线 release 构建是 `KiliKili/<版本>`，debug 构建是浏览器 UA——由
    /// 宿主决定，Rust 原样带上。
    pub user_agent: String,
    /// 视频时长（秒）。
    pub video_duration_sec: f64,
    pub segments: Vec<NewSegment>,
}

/// 取一个视频的可跳过片段。
///
/// `base_url` 是用户配置的服务器地址（基线 `Pref.blockServer`）。
///
/// # Errors
/// 404 表示该视频没有片段，同样以错误返回（`error_code` 为 404）——基线
/// 的调用点正是靠这个码把"没有数据"与"真的出错了"区分开的。
pub async fn fetch_skip_segments<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    base_url: &str,
    bvid: &str,
    cid: i64,
) -> Result<Vec<SkipSegment>, DomainError> {
    let req = PreparedRequest {
        path: path::SKIP_SEGMENTS,
        query: vec![
            ("videoID".to_owned(), bvid.to_owned()),
            ("cid".to_owned(), cid.to_string()),
        ],
    };
    let body = send(transport, ctx, base_url, &req).await?;
    parse_segments(&body)
}

/// 取提交者统计。`values` 是要查询的字段名列表，原样交给服务端。
///
/// # Errors
/// 见 [`status_error`]。
pub async fn fetch_user_info<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    base_url: &str,
    user_id: &str,
    values: &[String],
) -> Result<SponsorUserInfo, DomainError> {
    // 基线用 jsonEncode(query) 拼这个参数，服务端要的就是一个 JSON 数组
    // 字面量，不是重复的同名参数。
    let values = serde_json::to_string(values)
        .map_err(|e| DomainError::new(ErrorKind::Protocol, format!("values 无法序列化: {e}")))?;

    let req = PreparedRequest {
        path: path::USER_INFO,
        query: vec![
            ("userID".to_owned(), user_id.to_owned()),
            ("values".to_owned(), values),
        ],
    };
    let body = send(transport, ctx, base_url, &req).await?;
    let dto: UserInfoDto = serde_json::from_str(&body)
        .map_err(|e| DomainError::new(ErrorKind::Protocol, format!("响应结构不符: {e}")))?;
    Ok(dto.into_domain())
}

/// 服务器是否在线：`GET ready` 回 200 即在线，响应体不看（上游 `e80cf062c`，
/// #997）。返回 `Ok(())` 即在线。
///
/// 基线查的是 `status/uptime`、要求响应体是数字；刻意没留那条作回退——
/// 换下来的旧服务器已经停服，新服务器两条都通，留着只会多一个分支。
///
/// # Errors
/// 见 [`status_error`]。
pub async fn fetch_ready<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    base_url: &str,
) -> Result<(), DomainError> {
    let req = PreparedRequest {
        path: path::READY,
        query: Vec::new(),
    };
    send(transport, ctx, base_url, &req).await.map(drop)
}

/// 查这个稿件绑定的 YouTube 视频 id。
///
/// # Errors
/// 见 [`status_error`]；200 但没有 `ytbID` 时为 `Protocol`。
pub async fn fetch_port_video<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    base_url: &str,
    bvid: &str,
    cid: i64,
) -> Result<String, DomainError> {
    let req = PreparedRequest {
        path: path::PORT_VIDEO,
        query: vec![
            ("videoID".to_owned(), bvid.to_owned()),
            ("cid".to_owned(), cid.to_string()),
        ],
    };
    let body = send(transport, ctx, base_url, &req).await?;

    #[derive(Deserialize)]
    struct PortVideoDto {
        #[serde(rename = "ytbID")]
        ytb_id: Option<String>,
    }

    let dto: PortVideoDto = serde_json::from_str(&body)
        .map_err(|e| DomainError::new(ErrorKind::Protocol, format!("响应结构不符: {e}")))?;
    dto.ytb_id
        .filter(|s| !s.is_empty())
        .ok_or_else(|| DomainError::new(ErrorKind::Protocol, "响应里没有 ytbID"))
}

// ---------------------------------------------------------------------------
// 写接口（#388）。都不需要 bilibili 登录，身份是本地生成的 userID。
//
// 幂等定级（ADR-013 决策三）：
//
// - 投票 / 改分类：`Idempotent`。服务端按 (UUID, userID) 记一票，再投一次是
//   「把这一票置为 X」，不是多加一票。
// - 已看上报：`Unsafe`。服务端语义是计数 +1，重发前查不到上一次有没有生效；
//   而且它属于决策三说的「上报类」，重试收益接近零。
// - 提交片段：`Unsafe`。重发 = 一条重复提交（服务端会回 409，但那已经是
//   第二次请求了，查不到第一次是否落库）。
//
// 请求面照抄基线（ADR-013 决策六「对照物是请求」）：投票的参数全在查询串上、
// 没有请求体；另两条是 JSON 体（基线 dio 默认 content-type）。
// ---------------------------------------------------------------------------

/// 给片段投票，或者改它的分类。
///
/// # Errors
/// 非 200 见 [`status_error`]。
pub async fn vote_on_segment<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    base_url: &str,
    uuid: &str,
    user_id: &str,
    vote: &Vote,
) -> Result<(), DomainError> {
    let mut query = vec![("UUID".to_owned(), uuid.to_owned())];
    match vote {
        Vote::Up => query.push(("type".to_owned(), "1".to_owned())),
        Vote::Down => query.push(("type".to_owned(), "0".to_owned())),
        Vote::Category(c) => query.push(("category".to_owned(), c.clone())),
    }
    query.push(("userID".to_owned(), user_id.to_owned()));
    let req = PreparedRequest {
        path: path::VOTE_ON_SPONSOR_TIME,
        query,
    };
    // 基线没有请求体（dio `data: null`），这里给一个空 JSON 体：服务端只读
    // 查询串，content-type 与基线的 dio 默认值一致。
    send_post(
        transport,
        ctx,
        base_url,
        &req,
        PostBody::Json(String::new()),
        Idempotency::Idempotent,
    )
    .await
    .map(drop)
}

/// 上报「这条片段被跳过了一次」（服务端的跳过计数）。
///
/// # Errors
/// 非 200 见 [`status_error`]。
pub async fn report_viewed<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    base_url: &str,
    uuid: &str,
) -> Result<(), DomainError> {
    let req = PreparedRequest {
        path: path::VIEWED_VIDEO_SPONSOR_TIME,
        query: Vec::new(),
    };
    let body = serde_json::json!({ "UUID": uuid }).to_string();
    send_post(
        transport,
        ctx,
        base_url,
        &req,
        PostBody::Json(body),
        Idempotency::Unsafe,
    )
    .await
    .map(drop)
}

/// 提交片段。成功时服务端回传新片段（带 UUID），调用方并进当前列表。
///
/// # Errors
/// 非 200 见 [`status_error`]；200 但不是片段数组为 `Protocol`。
pub async fn post_segments<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    base_url: &str,
    submission: &Submission,
) -> Result<Vec<SkipSegment>, DomainError> {
    let req = PreparedRequest {
        path: path::SKIP_SEGMENTS,
        query: Vec::new(),
    };
    let body = submission_body(submission).to_string();
    let text = send_post(
        transport,
        ctx,
        base_url,
        &req,
        PostBody::Json(body),
        Idempotency::Unsafe,
    )
    .await?;
    parse_segments(&text)
}

/// 把稿件绑定到一个 YouTube 视频（搬运视频同步，#531）。成功时返回服务端
/// 给的 UUID。请求体照抄基线 `SponsorBlock.postPortVideo`：`cid` 是字符串、
/// `biliDuration` 是整数秒。
///
/// 幂等定级 `Unsafe`：与提交片段同理，重发查不到上一次是否落库。
///
/// # Errors
/// 非 200 见 [`status_error`]；200 但没有 `UUID` 为 `Protocol`。
pub async fn post_port_video<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    base_url: &str,
    port: &PortVideo,
) -> Result<String, DomainError> {
    let req = PreparedRequest {
        path: path::PORT_VIDEO,
        query: Vec::new(),
    };
    let body = serde_json::json!({
        "bvID": port.bvid,
        "cid": port.cid.to_string(),
        "ytbID": port.ytb_id,
        "userID": port.user_id,
        "biliDuration": port.duration_sec,
    })
    .to_string();
    let text = send_post(
        transport,
        ctx,
        base_url,
        &req,
        PostBody::Json(body),
        Idempotency::Unsafe,
    )
    .await?;

    #[derive(Deserialize)]
    struct PortResultDto {
        #[serde(rename = "UUID")]
        uuid: Option<String>,
    }

    serde_json::from_str::<PortResultDto>(&text)
        .ok()
        .and_then(|d| d.uuid)
        .filter(|u| !u.is_empty())
        .ok_or_else(|| {
            // 基线：200 但不是预期结构时报「意料之外的响应」并附上短响应体。
            let detail = if !text.is_empty() && text.len() < 200 {
                format!("意料之外的响应：{text}")
            } else {
                "意料之外的响应".to_owned()
            };
            DomainError::with_code(ErrorKind::Protocol, detail, 200)
        })
}

/// 提交的请求体。字段名与形状照抄基线 `SponsorBlock.postSkipSegments`：
/// `cid` 是字符串、时长与起止是秒（浮点）。
fn submission_body(s: &Submission) -> serde_json::Value {
    serde_json::json!({
        "videoID": s.bvid,
        "cid": s.cid.to_string(),
        "userID": s.user_id,
        "userAgent": s.user_agent,
        "videoDuration": s.video_duration_sec,
        "segments": s.segments.iter().map(|seg| serde_json::json!({
            "segment": [seg.start_sec, seg.end_sec],
            "category": seg.category,
            "actionType": seg.action_type,
        })).collect::<Vec<_>>(),
    })
}

/// 解析片段列表。
///
/// # Errors
/// 结构不符为 `Protocol`。
pub fn parse_segments(body: &str) -> Result<Vec<SkipSegment>, DomainError> {
    let dtos: Vec<SegmentDto> = serde_json::from_str(body)
        .map_err(|e| DomainError::new(ErrorKind::Protocol, format!("响应结构不符: {e}")))?;
    Ok(dtos
        .into_iter()
        .filter_map(SegmentDto::into_domain)
        .collect())
}

/// 发一条请求并按状态码判成败。
///
/// 不走 [`crate::http::check_status`]：那套分类是给 bilibili 的信封接口用
/// 的，这里 404 是正常结果之一（见 [`fetch_skip_segments`]）。
async fn send<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    base_url: &str,
    req: &PreparedRequest,
) -> Result<String, DomainError> {
    let query = if req.query.is_empty() {
        String::new()
    } else {
        format!("?{}", crate::client::encode_query(&req.query))
    };
    let url = format!(
        "{}/api/{}{}",
        base_url.trim_end_matches('/'),
        req.path,
        query
    );

    tracing::debug!(path = req.path, "sponsor block 请求");

    let resp = transport
        .get(HttpGet {
            url,
            headers: ctx.all_headers(),
            timeout: ctx.timeout,
        })
        .await?;

    if resp.status == 200 {
        Ok(resp.body)
    } else {
        Err(status_error(resp.status, &resp.body))
    }
}

/// 发一条写请求，按状态码判成败。与 [`send`] 同理不走信封判定。
async fn send_post<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    base_url: &str,
    req: &PreparedRequest,
    body: PostBody,
    idempotency: Idempotency,
) -> Result<String, DomainError> {
    let query = if req.query.is_empty() {
        String::new()
    } else {
        format!("?{}", crate::client::encode_query(&req.query))
    };
    let url = format!(
        "{}/api/{}{}",
        base_url.trim_end_matches('/'),
        req.path,
        query
    );

    tracing::debug!(path = req.path, "sponsor block 写请求");

    let resp = transport
        .post(HttpPost {
            url,
            headers: ctx.all_headers(),
            body,
            timeout: ctx.timeout,
            retry_policy: idempotency.retry_policy(),
        })
        .await?;

    if resp.status == 200 {
        Ok(resp.body)
    } else {
        Err(status_error(resp.status, &resp.body))
    }
}

/// 状态码 → 领域错误。文案来自上游 wiki，与基线
/// `SponsorBlock.getErrMsg` 逐条对应。
///
/// `error_code` 带回原始 HTTP 状态码：调用点要靠它区分 404（没有片段，
/// 静默）与其余失败（提示用户）。
fn status_error(status: u16, body: &str) -> DomainError {
    let reason = match status {
        400 => "参数错误",
        403 => "被自动审核机制拒绝",
        404 => "未找到数据",
        409 => "重复提交",
        429 => "提交太快（触发速率控制）",
        500 => "服务器无法获取信息",
        _ => "请求失败",
    };

    // 基线会把短响应体附在文案后面——这类 API 的 400/403 常把真正的原因
    // 写在 body 里。长响应体不附：那基本是一页 HTML。
    let detail = if !body.is_empty() && body.len() < 200 {
        format!("{reason}（{status}）：{body}")
    } else {
        format!("{reason}（{status}）")
    };

    let kind = match status {
        403 | 429 => ErrorKind::Auth,
        500..=599 => ErrorKind::Remote,
        _ => ErrorKind::Remote,
    };
    DomainError::with_code(kind, detail, i64::from(status))
}

#[derive(Debug, Deserialize)]
struct SegmentDto {
    #[serde(rename = "UUID")]
    uuid: Option<String>,
    category: Option<String>,
    #[serde(rename = "actionType")]
    action_type: Option<String>,
    /// `[起, 止]`，单位秒。
    segment: Option<Vec<f64>>,
    #[serde(rename = "videoDuration")]
    video_duration: Option<f64>,
    votes: Option<i64>,
    cid: Option<String>,
}

impl SegmentDto {
    /// 缺 uuid / 分类 / 起止的片段直接丢掉。
    ///
    /// 基线在这里会抛异常（`json["UUID"]` 赋给非空 `String`），整次查询
    /// 作废。丢掉单条更合适：其余片段仍然可用，而一条残缺片段本来也无从
    /// 跳转。
    fn into_domain(self) -> Option<SkipSegment> {
        let segment = self.segment?;
        let (start, end) = (*segment.first()?, *segment.get(1)?);

        Some(SkipSegment {
            source: SegmentSource::SponsorBlock,
            uuid: self.uuid?,
            category: self.category?,
            action_type: self.action_type,
            // 基线：(秒 * 1000).round()
            start_ms: round_ms(start),
            end_ms: round_ms(end),
            // 基线此处不取整，保持一致。
            video_duration_ms: self.video_duration.map(|d| d * 1000.0),
            votes: self.votes,
            cid: self.cid,
        })
    }
}

/// 秒 → 毫秒，四舍五入。对应基线的 `(e as num * 1000).round()`。
#[allow(clippy::cast_possible_truncation)]
fn round_ms(seconds: f64) -> i64 {
    (seconds * 1000.0).round() as i64
}

#[derive(Debug, Deserialize)]
struct UserInfoDto {
    #[serde(rename = "viewCount")]
    view_count: Option<i64>,
    #[serde(rename = "minutesSaved")]
    minutes_saved: Option<f64>,
    #[serde(rename = "segmentCount")]
    segment_count: Option<i64>,
}

impl UserInfoDto {
    fn into_domain(self) -> SponsorUserInfo {
        // 基线这三个字段都是非空读取，缺失即抛异常。统计信息缺一项不该让
        // 整个页面打不开，按 0 处理。
        SponsorUserInfo {
            view_count: self.view_count.unwrap_or(0),
            minutes_saved: self.minutes_saved.unwrap_or(0.0),
            segment_count: self.segment_count.unwrap_or(0),
        }
    }
}

#[cfg(test)]
// 测试里 expect 是正确做法：前提不成立时就该崩掉并指出原因。
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn seconds_become_rounded_milliseconds() {
        // 基线 SegmentItemModel.fromJson：(秒 * 1000).round()
        let body = r#"[{"UUID":"u1","category":"sponsor","actionType":"skip",
                        "segment":[12.3456,78.9],"videoDuration":600.5,"votes":3}]"#;
        let segs = parse_segments(body).expect("应当解析成功");
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].start_ms, 12_346, "四舍五入，不是截断");
        assert_eq!(segs[0].end_ms, 78_900);
        // 时长基线不取整
        assert!((segs[0].video_duration_ms.expect("有时长") - 600_500.0).abs() < f64::EPSILON);
    }

    #[test]
    fn unknown_category_is_kept_as_is() {
        // 服务端随时会加新分类。收成枚举会让新分类变成解析错误，整条
        // 列表拿不到；保持字符串，由 UI 自行忽略。
        let body = r#"[{"UUID":"u1","category":"brand_new_category","segment":[0,1]}]"#;
        let segs = parse_segments(body).expect("应当解析成功");
        assert_eq!(segs[0].category, "brand_new_category");
    }

    #[test]
    fn incomplete_segment_is_dropped_not_fatal() {
        // 基线在这里会抛异常，整次查询作废。丢掉单条更合适：其余片段
        // 仍然可用，而一条残缺片段本来也无从跳转。
        let body = r#"[{"UUID":"u1","category":"sponsor","segment":[0,1]},
                       {"category":"sponsor","segment":[2,3]},
                       {"UUID":"u3","category":"sponsor"},
                       {"UUID":"u4","category":"sponsor","segment":[5]}]"#;
        let segs = parse_segments(body).expect("应当解析成功");
        let ids: Vec<&str> = segs.iter().map(|s| s.uuid.as_str()).collect();
        assert_eq!(ids, ["u1"], "残缺的三条应被丢掉，完整的那条要留下");
    }

    #[test]
    fn empty_list_is_not_an_error() {
        assert!(parse_segments("[]").expect("空列表是合法响应").is_empty());
    }

    #[test]
    fn malformed_body_is_a_protocol_error() {
        let err = parse_segments("not json").expect_err("必须失败");
        assert_eq!(err.kind(), ErrorKind::Protocol);
    }

    #[test]
    fn status_errors_carry_the_http_code_and_upstream_wording() {
        // 调用点要靠 404 区分「这个视频没有片段」与「真的出错了」。
        let e = status_error(404, "Not Found");
        assert_eq!(e.code(), Some(404));
        assert!(e.detail().contains("未找到数据"));

        let e = status_error(429, "");
        assert_eq!(e.kind(), ErrorKind::Auth, "速率控制重试只会继续被拒");
        assert!(e.detail().contains("提交太快"));

        let e = status_error(403, "rejected by auto moderator");
        assert!(e.detail().contains("被自动审核机制拒绝"));
        assert!(
            e.detail().contains("rejected by auto moderator"),
            "短响应体要附上"
        );
    }

    #[test]
    fn long_error_body_is_not_appended() {
        // 长响应体基本是一页 HTML，附上只会把日志刷满。
        let html = "x".repeat(500);
        let e = status_error(500, &html);
        assert!(!e.detail().contains(&html));
        assert!(e.detail().contains("服务器无法获取信息"));
    }

    #[test]
    fn user_info_missing_fields_default_to_zero() {
        // 基线三个字段都是非空读取，缺失即抛异常。统计信息缺一项不该让
        // 整个页面打不开。
        let dto: UserInfoDto = serde_json::from_str(r#"{"viewCount":12}"#).expect("可解析");
        let info = dto.into_domain();
        assert_eq!(info.view_count, 12);
        assert_eq!(info.segment_count, 0);
        assert!((info.minutes_saved - 0.0).abs() < f64::EPSILON);
    }
    // ---- 写接口的请求面（#388，ADR-013 决策六：对照物是请求） ----

    use crate::http::{HttpResponse, RetryPolicy};
    use std::sync::Mutex;
    use std::time::Duration;

    struct Recorder {
        status: u16,
        body: String,
        seen: Mutex<Option<HttpPost>>,
    }

    impl Recorder {
        fn new(status: u16, body: &str) -> Self {
            Self {
                status,
                body: body.to_owned(),
                seen: Mutex::new(None),
            }
        }

        fn seen(&self) -> HttpPost {
            self.seen
                .lock()
                .expect("锁未被毒化")
                .clone()
                .expect("发过请求")
        }
    }

    impl HttpTransport for Recorder {
        async fn get(&self, _request: HttpGet) -> Result<HttpResponse, DomainError> {
            Err(DomainError::new(ErrorKind::Protocol, "写接口不该发 GET"))
        }

        async fn post(&self, request: HttpPost) -> Result<HttpResponse, DomainError> {
            *self.seen.lock().expect("锁未被毒化") = Some(request);
            Ok(HttpResponse {
                status: self.status,
                body: self.body.clone(),
            })
        }
    }

    fn write_ctx() -> RequestContext {
        RequestContext {
            base_url: String::new(),
            cookie: None,
            csrf: None,
            headers: vec![("origin".to_owned(), "KiliKili".to_owned())],
            timeout: Duration::from_secs(10),
        }
    }

    fn block_on<F: std::future::Future>(f: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("运行时")
            .block_on(f)
    }

    #[test]
    fn vote_puts_everything_on_the_query_string() {
        let t = Recorder::new(200, "");
        block_on(vote_on_segment(
            &t,
            &write_ctx(),
            "https://sb.example.invalid/",
            "u-1",
            "me",
            &Vote::Down,
        ))
        .expect("200 即成功");
        let req = t.seen();
        assert_eq!(
            req.url,
            "https://sb.example.invalid/api/voteOnSponsorTime?UUID=u-1&type=0&userID=me"
        );
        assert_eq!(req.body, PostBody::Json(String::new()));
        assert_eq!(
            req.retry_policy,
            RetryPolicy::Write(Idempotency::Idempotent)
        );
        assert!(req.headers.iter().any(|h| h.0 == "origin"));

        let t = Recorder::new(200, "");
        block_on(vote_on_segment(
            &t,
            &write_ctx(),
            "https://sb.example.invalid",
            "u-1",
            "me",
            &Vote::Category("intro".to_owned()),
        ))
        .expect("200 即成功");
        assert!(t.seen().url.ends_with("?UUID=u-1&category=intro&userID=me"));
    }

    #[test]
    fn vote_failure_carries_the_status() {
        let t = Recorder::new(403, "Vote rejected");
        let e = block_on(vote_on_segment(
            &t,
            &write_ctx(),
            "https://sb.example.invalid",
            "u",
            "me",
            &Vote::Up,
        ))
        .expect_err("403 是失败");
        assert_eq!(e.code(), Some(403));
        assert!(e.detail().contains("Vote rejected"));
    }

    #[test]
    fn viewed_is_a_json_body_and_never_retried() {
        let t = Recorder::new(200, "");
        block_on(report_viewed(
            &t,
            &write_ctx(),
            "https://sb.example.invalid",
            "u-9",
        ))
        .expect("200 即成功");
        let req = t.seen();
        assert_eq!(
            req.url,
            "https://sb.example.invalid/api/viewedVideoSponsorTime"
        );
        assert_eq!(req.body, PostBody::Json(r#"{"UUID":"u-9"}"#.to_owned()));
        assert_eq!(req.retry_policy, RetryPolicy::Write(Idempotency::Unsafe));
    }

    #[test]
    fn submission_body_matches_the_baseline_shape() {
        let t = Recorder::new(
            200,
            r#"[{"UUID":"new-1","category":"sponsor","segment":[1.5,20.25]}]"#,
        );
        let sub = Submission {
            bvid: "BV1xx".to_owned(),
            cid: 42,
            user_id: "me".to_owned(),
            user_agent: "KiliKili/0.1.0".to_owned(),
            video_duration_sec: 300.5,
            segments: vec![NewSegment {
                start_sec: 1.5,
                end_sec: 20.25,
                category: "sponsor".to_owned(),
                action_type: "skip".to_owned(),
            }],
        };
        let segs = block_on(post_segments(
            &t,
            &write_ctx(),
            "https://sb.example.invalid",
            &sub,
        ))
        .expect("200 + 数组即成功");
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].uuid, "new-1");
        assert_eq!(segs[0].start_ms, 1500);

        let req = t.seen();
        assert_eq!(req.url, "https://sb.example.invalid/api/skipSegments");
        assert_eq!(req.retry_policy, RetryPolicy::Write(Idempotency::Unsafe));
        let PostBody::Json(body) = req.body else {
            panic!("提交是 JSON 体");
        };
        let v: serde_json::Value = serde_json::from_str(&body).expect("合法 JSON");
        assert_eq!(
            v,
            serde_json::json!({
                "videoID": "BV1xx",
                "cid": "42",
                "userID": "me",
                "userAgent": "KiliKili/0.1.0",
                "videoDuration": 300.5,
                "segments": [{"segment": [1.5, 20.25], "category": "sponsor", "actionType": "skip"}],
            })
        );
    }

    #[test]
    fn submission_rejected_by_status() {
        let t = Recorder::new(409, "");
        let sub = Submission {
            bvid: "BV1xx".to_owned(),
            cid: 1,
            user_id: "me".to_owned(),
            user_agent: "ua".to_owned(),
            video_duration_sec: 1.0,
            segments: Vec::new(),
        };
        let e = block_on(post_segments(
            &t,
            &write_ctx(),
            "https://sb.example.invalid",
            &sub,
        ))
        .expect_err("409 是失败");
        assert!(e.detail().contains("重复提交"));
    }

    #[test]
    fn port_video_body_matches_the_baseline_shape() {
        let t = Recorder::new(200, r#"{"UUID":"port-1"}"#);
        let port = PortVideo {
            bvid: "BV1xx".to_owned(),
            cid: 42,
            ytb_id: "dQw4w9WgXcQ".to_owned(),
            user_id: "me".to_owned(),
            duration_sec: 300,
        };
        let uuid = block_on(post_port_video(
            &t,
            &write_ctx(),
            "https://sb.example.invalid",
            &port,
        ))
        .expect("200 + UUID 即成功");
        assert_eq!(uuid, "port-1");

        let req = t.seen();
        assert_eq!(req.url, "https://sb.example.invalid/api/portVideo");
        assert_eq!(req.retry_policy, RetryPolicy::Write(Idempotency::Unsafe));
        let PostBody::Json(body) = req.body else {
            panic!("绑定是 JSON 体");
        };
        let v: serde_json::Value = serde_json::from_str(&body).expect("合法 JSON");
        assert_eq!(
            v,
            serde_json::json!({
                "bvID": "BV1xx",
                "cid": "42",
                "ytbID": "dQw4w9WgXcQ",
                "userID": "me",
                "biliDuration": 300,
            })
        );
    }

    #[test]
    fn port_video_without_uuid_or_rejected_is_an_error() {
        let port = PortVideo {
            bvid: "BV1xx".to_owned(),
            cid: 1,
            ytb_id: "dQw4w9WgXcQ".to_owned(),
            user_id: "me".to_owned(),
            duration_sec: 1,
        };
        let t = Recorder::new(200, "{}");
        let e = block_on(post_port_video(
            &t,
            &write_ctx(),
            "https://sb.example.invalid",
            &port,
        ))
        .expect_err("没有 UUID 是失败");
        assert!(e.detail().contains("意料之外的响应"));

        let t = Recorder::new(409, "");
        let e = block_on(post_port_video(
            &t,
            &write_ctx(),
            "https://sb.example.invalid",
            &port,
        ))
        .expect_err("409 是失败");
        assert!(e.detail().contains("重复提交"));
    }

    /// 只收 GET 的桩：记下地址，回固定状态码。
    struct GetRecorder {
        status: u16,
        body: &'static str,
        url: Mutex<Option<String>>,
    }

    impl HttpTransport for GetRecorder {
        async fn get(&self, request: HttpGet) -> Result<HttpResponse, DomainError> {
            *self.url.lock().expect("锁未被毒化") = Some(request.url);
            Ok(HttpResponse {
                status: self.status,
                body: self.body.to_owned(),
            })
        }

        async fn post(&self, _request: HttpPost) -> Result<HttpResponse, DomainError> {
            Err(DomainError::new(ErrorKind::Protocol, "状态检测不该发 POST"))
        }
    }

    #[test]
    fn ready_is_online_on_any_200_body() {
        // #997：新服务器 `ready` 的响应体不是数字，只看状态码。
        let t = GetRecorder {
            status: 200,
            body: "OK",
            url: Mutex::new(None),
        };
        block_on(fetch_ready(&t, &write_ctx(), "https://sb.example.invalid/")).expect("200 即在线");
        assert_eq!(
            t.url.lock().expect("锁未被毒化").as_deref(),
            Some("https://sb.example.invalid/api/ready")
        );

        let t = GetRecorder {
            status: 404,
            body: "",
            url: Mutex::new(None),
        };
        let e = block_on(fetch_ready(&t, &write_ctx(), "https://sb.example.invalid"))
            .expect_err("非 200 是不在线");
        assert_eq!(e.code(), Some(404));
    }
}
