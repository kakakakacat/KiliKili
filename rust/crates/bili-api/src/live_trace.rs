//! 直播间观看心跳（#1005）：`live-trace.bilibili.com/xlive/data-interface/v1/x25Kn/E|X`。
//!
//! 网页直播间靠它累计观看时长（粉丝勋章亲密度、观看任务）。对应上游 PiliPlus
//! `bd93f4792`（`LiveHttp.liveTraceE/X`、`LiveTraceReq/Resp`）及其后续
//! `controller_mixin/trace.dart`。宿主只管「什么时候开始、隔多久调一次、什么时候
//! 停」；参数拼法、`s` 签名、seq 与间隔规则都在这里（AGENTS §2）。
//!
//! ## 一轮心跳
//!
//! 1. 开始（或停过之后重新开始）时 `seq_id` 归零，先发 `E`；
//! 2. 之后每隔上一次响应的 `heartbeat_interval` 秒（缺省 60）发 `X`，带上一次
//!    响应的 `timestamp`（`ets`）、`secret_key`（`benchmark`）与按 `secret_rule`
//!    滚动出来的 `s`（[`bili_protocol::live_trace`]）；
//! 3. 每次成功 `seq_id` + 1；任何一次失败（含 `s` 算不出来）整轮停掉，不重试
//!    ——上游如此，重发同一个 seq 只会被服务端当成乱序。
//!
//! 账号走 `bili_domain::account` 接口表的「记录观看」槽位（上游 `ApiType` 把两条
//! 接口登记在 heartbeat 下）。未登录不发：`ctx.csrf` 为空时 [`beat`] 直接报错。
//!
//! ## 请求面与上游逐字一致的两处怪处
//!
//! - **POST 但参数全在查询串上**，没有请求体（上游 `Request().post(queryParameters:)`）。
//!   csrf 也在查询串里、且在 WBI 签名覆盖范围内，所以由这里放进去
//!   （[`CsrfIn::None`]），不走 `send_write` 的注入。
//! - **`E` 的 `heart_beat=[]` 进签名、不上线**：上游把空列表放进参数表，
//!   `encWbi` 按 `toString()` 签进 `w_rid`；而 dio 5 默认的 `ListFormat.multi`
//!   对空列表一项也不输出（`dio-5.11.1/lib/src/utils.dart` 的 `encodeMap`）。
//!   照搬这个不一致，而不是「顺手修正」：上游这样发是被验证过能累计时长的，
//!   改了反而是在没验证过的方向上赌。
//!
//! ## `LIVE_BUVID`
//!
//! `device` 里的第一项是 `LIVE_BUVID` cookie。上游从自己的 cookie jar 里取，
//! 那是 dio 记下的历次 `Set-Cookie`；本仓库的账号只存登录时拿到的 cookie，不记
//! 响应下发的，所以扫码 / 密码 / 短信登录的账号都没有它（导入的网页 cookie
//! 可能有）。没有时由宿主调 [`fetch_live_buvid`] 向 `room_init` 要一个——这条
//! 接口对不带 `LIVE_BUVID` 的请求总会下发一个（2026-12 匿名实测；
//! `getH5InfoByRoom` / `getRoomPlayInfo` 等直播间接口不下发），再记回账号的
//! cookie，之后的请求都带上它，与浏览器的行为一致。

use std::time::Duration;

use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::live::LiveRoomH5;
use bili_domain::redact::Redacted;
use bili_protocol::live_trace::{X25KnPayload, trace_device, trace_id, x25kn_payload, x25kn_sign};
use serde::Deserialize;

use crate::defaults;
use crate::http::{HttpGet, HttpTransport, Idempotency, RequestContext, check_status};
use crate::request::{CsrfIn, PreparedWrite, WriteBody};

/// 接口路径。主机是 [`defaults::LIVE_TRACE_BASE_URL`]（上游 `HttpString.liveTraceBaseUrl`）。
pub mod path {
    pub const E: &str = "/xlive/data-interface/v1/x25Kn/E";
    pub const X: &str = "/xlive/data-interface/v1/x25Kn/X";
    /// 取 `LIVE_BUVID` 用，主机是 [`super::defaults::LIVE_BASE_URL`]。
    pub const ROOM_INIT: &str = "/room/v1/Room/room_init";
}

/// cookie 名。
pub const LIVE_BUVID_COOKIE: &str = "LIVE_BUVID";

/// 响应没给 `heartbeat_interval` 时的间隔（上游 `LiveTraceResp.kInterval`）。
pub const DEFAULT_INTERVAL_SECS: i64 = 60;

/// 与直播其他 WBI 接口同一个浮点字面量，签名覆盖它。
const WEB_LOCATION: &str = "444.8";

/// `X` 的 `trackid`，上游写死。
const TRACK_ID: &str = "-99998";

/// 心跳要的房间信息（上游 `LiveTraceReq` 里与房间相关的四项）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiveTraceRoom {
    pub parent_area_id: i64,
    pub area_id: i64,
    /// 真实（长）房间号。
    pub room_id: i64,
    /// 主播 uid（取流响应的 `uid`）。
    pub ruid: i64,
}

impl LiveTraceRoom {
    /// 由 H5 房间信息与取流结果凑齐；缺任何一项为 `None`（上游此时记错误、不发）。
    #[must_use]
    pub fn from_room(h5: &LiveRoomH5, room_id: i64, ruid: Option<i64>) -> Option<Self> {
        Some(Self {
            parent_area_id: h5.parent_area_id?,
            area_id: h5.area_id?,
            room_id,
            ruid: ruid?,
        })
    }
}

/// 一次成功响应里要留到下一跳的东西（上游 `LiveTraceResp`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveTraceResp {
    pub timestamp: i64,
    /// 秒。
    pub interval: i64,
    pub secret_key: String,
    pub secret_rule: Vec<i64>,
}

#[derive(Deserialize)]
struct RespDto {
    timestamp: i64,
    #[serde(default)]
    heartbeat_interval: Option<i64>,
    secret_key: String,
    secret_rule: Vec<i64>,
}

/// 解析 `E` / `X` 的响应。
///
/// # Errors
/// 信封非 0；`timestamp` / `secret_key` / `secret_rule` 缺失（上游强制转换会抛）。
pub fn parse_response(body: &str) -> Result<LiveTraceResp, DomainError> {
    let dto: RespDto = crate::envelope::unwrap_envelope(body)?;
    Ok(LiveTraceResp {
        timestamp: dto.timestamp,
        interval: dto.heartbeat_interval.unwrap_or(DEFAULT_INTERVAL_SECS),
        secret_key: dto.secret_key,
        secret_rule: dto.secret_rule,
    })
}

/// 一个直播间的心跳状态（上游 `LiveTraceReq` + 最近一次 `LiveTraceResp`）。
///
/// `uuid` 每个直播间一份（上游在建 `LiveTraceReq` 时生成），停了再开沿用，只把
/// `seq_id` 归零（[`Self::restart`]）。
#[derive(Debug, Clone)]
pub struct LiveTrace {
    room: LiveTraceRoom,
    live_buvid: Redacted<String>,
    uuid: String,
    seq_id: i64,
    last: Option<LiveTraceResp>,
}

impl LiveTrace {
    #[must_use]
    pub fn new(room: LiveTraceRoom, live_buvid: String, uuid: String) -> Self {
        Self {
            room,
            live_buvid: Redacted::new(live_buvid),
            uuid,
            seq_id: 0,
            last: None,
        }
    }

    #[must_use]
    pub const fn room(&self) -> &LiveTraceRoom {
        &self.room
    }

    #[must_use]
    pub const fn seq_id(&self) -> i64 {
        self.seq_id
    }

    /// 重新开始一轮：下一跳是 `E`（上游 `_startLiveTraceTimer` 的 `seqId = 0`）。
    pub const fn restart(&mut self) {
        self.seq_id = 0;
    }

    /// 距下一跳的间隔：最近一次响应的 `heartbeat_interval`，没有时 60 秒。
    ///
    /// 不是正数时也按 60 秒：上游会拿它建 `Timer.periodic`，0 秒等于空转打接口。
    #[must_use]
    pub fn interval(&self) -> Duration {
        let secs = self
            .last
            .as_ref()
            .map_or(DEFAULT_INTERVAL_SECS, |r| r.interval);
        let secs = if secs > 0 {
            secs
        } else {
            DEFAULT_INTERVAL_SECS
        };
        Duration::from_secs(secs.unsigned_abs())
    }

    fn id(&self) -> String {
        trace_id(
            self.room.parent_area_id,
            self.room.area_id,
            self.seq_id,
            self.room.room_id,
        )
    }

    /// 构造下一跳：`seq_id` 为 0 时 `E`，否则 `X`。
    ///
    /// `wts` 是 Unix 秒（WBI），`ts_ms` 是同一时刻的毫秒（请求参数 `ts`，`X` 的
    /// 签名明文也用它）。
    ///
    /// # Errors
    /// `X` 时还没有上一次响应（调用顺序错了），或 `secret_rule` 里有认不出的
    /// 规则号——两者都按协议错误停掉这一轮。
    pub fn request(
        &self,
        csrf: &str,
        mixin_key: &str,
        wts: i64,
        ts_ms: i64,
    ) -> Result<PreparedWrite, DomainError> {
        let device = trace_device(self.live_buvid.expose(), &self.uuid);
        let ruid = self.room.ruid.to_string();
        if self.seq_id == 0 {
            let params = vec![
                kv("id", self.id()),
                kv("device", device),
                kv("ruid", ruid),
                kv("ts", ts_ms.to_string()),
                kv("is_patch", "0"),
                kv("heart_beat", "[]"),
                kv("ua", defaults::PC_USER_AGENT),
                kv("web_location", WEB_LOCATION),
                kv("csrf", csrf),
            ];
            // 见模块文档「怪处」第二条：签名时在，上线时不在。
            let mut query = wbi_signed(params, mixin_key, wts);
            query.retain(|(k, _)| k != "heart_beat");
            return Ok(post_query(path::E, query));
        }
        let last = self
            .last
            .as_ref()
            .ok_or_else(|| DomainError::new(ErrorKind::Protocol, "观看心跳：X 之前没有成功的 E"))?;
        let payload = x25kn_payload(&X25KnPayload {
            parent_area_id: self.room.parent_area_id,
            area_id: self.room.area_id,
            seq_id: self.seq_id,
            room_id: self.room.room_id,
            live_buvid: self.live_buvid.expose(),
            uuid: &self.uuid,
            ets: last.timestamp,
            time: last.interval,
            ts_ms,
        });
        let s = x25kn_sign(&payload, &last.secret_key, &last.secret_rule).ok_or_else(|| {
            DomainError::new(
                ErrorKind::Protocol,
                format!("观看心跳：不认识的 secret_rule {:?}", last.secret_rule),
            )
        })?;
        let params = vec![
            kv("s", s),
            kv("id", self.id()),
            kv("device", device),
            kv("ruid", ruid),
            kv("ets", last.timestamp.to_string()),
            kv("benchmark", last.secret_key.clone()),
            kv("time", last.interval.to_string()),
            kv("ts", ts_ms.to_string()),
            kv("ua", defaults::PC_USER_AGENT),
            kv("trackid", TRACK_ID),
            kv("web_location", WEB_LOCATION),
            kv("csrf", csrf),
        ];
        Ok(post_query(path::X, wbi_signed(params, mixin_key, wts)))
    }

    /// 记下一次成功响应：`seq_id` + 1，留下签下一跳要的材料。返回下一跳的间隔。
    ///
    /// # Errors
    /// 见 [`parse_response`]。失败时状态不动，调用方应停掉这一轮。
    pub fn on_response(&mut self, body: &str) -> Result<Duration, DomainError> {
        let resp = parse_response(body)?;
        self.seq_id += 1;
        self.last = Some(resp);
        Ok(self.interval())
    }
}

fn kv(k: &str, v: impl Into<String>) -> (String, String) {
    (k.to_owned(), v.into())
}

/// 补 `wts`、按键排序算 `w_rid` 追加在末尾；列表保持调用方给的顺序
/// （上游 `encWbi` 往同一个 Map 里补两个键）。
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

fn post_query(path: &'static str, query: Vec<(String, String)>) -> PreparedWrite {
    PreparedWrite {
        path,
        query,
        // 上游没有请求体；传输层的表单体为空时就是空体。
        body: WriteBody::Form(Vec::new()),
        // csrf 已在签名里，见模块文档。
        csrf: CsrfIn::None,
        // 心跳按 seq 计数，重发同一跳只会被当成乱序；失败就整轮停（上游同）。
        idempotency: Idempotency::Unsafe,
    }
}

/// 发一跳心跳并记下结果，返回距下一跳的间隔。
///
/// `ctx` 是「记录观看」槽位账号的上下文；主机由这里换成 live-trace。
///
/// # Errors
/// 未登录（`ctx.csrf` 为空）、构造失败（见 [`LiveTrace::request`]）、传输与
/// 状态码、信封非 0、响应缺字段。任何一种都应停掉这一轮。
pub async fn beat<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    trace: &mut LiveTrace,
    mixin_key: &str,
    wts: i64,
    ts_ms: i64,
) -> Result<Duration, DomainError> {
    let csrf = ctx
        .csrf
        .as_ref()
        .ok_or_else(|| DomainError::new(ErrorKind::Auth, "观看心跳：未登录"))?;
    let prepared = trace.request(csrf.expose(), mixin_key, wts, ts_ms)?;
    let mut ctx = ctx.clone();
    defaults::LIVE_TRACE_BASE_URL.clone_into(&mut ctx.base_url);
    let body = crate::client::send_write(transport, &ctx, &prepared).await?;
    trace.on_response(&body)
}

/// 从响应头的 `Set-Cookie` 里取 `LIVE_BUVID`；没有或值为空时为 `None`。
#[must_use]
pub fn live_buvid_from_headers(headers: &[(String, String)]) -> Option<String> {
    headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie"))
        .find_map(|(_, v)| {
            let pair = v.split(';').next()?.trim();
            let (name, value) = pair.split_once('=')?;
            (name.trim() == LIVE_BUVID_COOKIE && !value.trim().is_empty())
                .then(|| value.trim().to_owned())
        })
}

/// 向 `room_init` 要一个 `LIVE_BUVID`（见模块文档）。
///
/// `ctx` 用心跳那个账号的：服务端只在请求不带 `LIVE_BUVID` 时下发，与哪个账号
/// 无关，但拿到的值要记回这个账号。主机由这里换成直播域。
///
/// # Errors
/// 传输与状态码失败；响应没下发 `LIVE_BUVID`（协议错误）。
pub async fn fetch_live_buvid<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    room_id: i64,
) -> Result<String, DomainError> {
    let url = format!(
        "{}{}?{}",
        defaults::LIVE_BASE_URL,
        path::ROOM_INIT,
        crate::client::encode_query(&[kv("id", room_id.to_string())])
    );
    let resp = transport
        .get_with_headers(HttpGet {
            url,
            headers: ctx.all_headers(),
            timeout: ctx.timeout,
        })
        .await?;
    check_status(resp.status)?;
    live_buvid_from_headers(&resp.headers).ok_or_else(|| {
        DomainError::new(
            ErrorKind::Protocol,
            "room_init 没有下发 LIVE_BUVID（请求是否已带着它？）",
        )
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use std::sync::Mutex;

    use super::*;
    use crate::http::{HttpBytesResponse, HttpPost, HttpResponse};

    fn room() -> LiveTraceRoom {
        LiveTraceRoom {
            parent_area_id: 9,
            area_id: 371,
            room_id: 100_001,
            ruid: 200_001,
        }
    }

    fn trace() -> LiveTrace {
        LiveTrace::new(
            room(),
            "AUTO0000000000000001".to_owned(),
            "00000000-0000-4000-8000-000000000000".to_owned(),
        )
    }

    fn keys(q: &[(String, String)]) -> Vec<&str> {
        q.iter().map(|(k, _)| k.as_str()).collect()
    }

    const RESP: &str = r#"{"code":0,"message":"0","data":{"timestamp":1765900000,"heartbeat_interval":30,"secret_key":"seacasdgyijfhofiuxoannn","secret_rule":[2,5,1,4]}}"#;

    #[test]
    fn first_beat_is_e_and_heart_beat_never_goes_on_the_wire() {
        let req = trace().request("csrf0", "k", 1, 1000).expect("E 总能构造");
        assert_eq!(req.path, path::E);
        assert_eq!(
            keys(&req.query),
            [
                "id",
                "device",
                "ruid",
                "ts",
                "is_patch",
                "ua",
                "web_location",
                "csrf",
                "wts",
                "w_rid"
            ]
        );
        assert_eq!(req.csrf, CsrfIn::None);
        assert_eq!(req.body, WriteBody::Form(Vec::new()));
    }

    #[test]
    fn x_needs_a_previous_response_and_counts_seq() {
        let mut t = trace();
        assert_eq!(t.interval(), Duration::from_secs(60));
        assert_eq!(
            t.on_response(RESP).expect("样本可解析"),
            Duration::from_secs(30)
        );
        assert_eq!(t.seq_id(), 1);
        let req = t.request("csrf0", "k", 1, 1000).expect("X 可构造");
        assert_eq!(req.path, path::X);
        assert_eq!(req.query[0].0, "s");
        assert!(
            req.query
                .iter()
                .any(|(k, v)| k == "id" && v == "[9,371,1,100001]")
        );
        t.restart();
        assert_eq!(t.seq_id(), 0);
        assert_eq!(
            t.request("c", "k", 1, 1).expect("E").path,
            path::E,
            "重新开始从 E 起"
        );
    }

    #[test]
    fn unknown_rule_and_non_positive_interval() {
        let mut t = trace();
        t.on_response(
            r#"{"code":0,"data":{"timestamp":1,"heartbeat_interval":0,"secret_key":"k","secret_rule":[7]}}"#,
        )
        .expect("可解析");
        assert_eq!(t.interval(), Duration::from_secs(60));
        let err = t.request("c", "k", 1, 1).expect_err("规则 7 不认识");
        assert_eq!(err.kind(), ErrorKind::Protocol);
    }

    #[test]
    fn missing_interval_defaults_and_error_code_fails() {
        let r = parse_response(
            r#"{"code":0,"data":{"timestamp":1,"secret_key":"k","secret_rule":[0]}}"#,
        )
        .expect("可解析");
        assert_eq!(r.interval, 60);
        assert!(parse_response(r#"{"code":-101,"message":"账号未登录","data":null}"#).is_err());
        assert!(parse_response(r#"{"code":0,"data":{"timestamp":1}}"#).is_err());
    }

    #[test]
    fn live_buvid_is_read_from_set_cookie() {
        let h = vec![
            ("Content-Type".to_owned(), "application/json".to_owned()),
            ("set-cookie".to_owned(), "other=1; path=/".to_owned()),
            (
                "Set-Cookie".to_owned(),
                "LIVE_BUVID=AUTO1234; expires=Fri, 31-Dec-2038 23:59:59 GMT; path=/; domain=.bilibili.com".to_owned(),
            ),
        ];
        assert_eq!(live_buvid_from_headers(&h).as_deref(), Some("AUTO1234"));
        assert_eq!(
            live_buvid_from_headers(&[("set-cookie".to_owned(), "LIVE_BUVID=; path=/".to_owned())]),
            None
        );
    }

    /// 记下请求、回固定响应的桩。
    struct Stub {
        post: Mutex<Vec<HttpPost>>,
        get: Mutex<Vec<HttpGet>>,
        body: String,
        headers: Vec<(String, String)>,
    }

    impl HttpTransport for Stub {
        async fn get(&self, _request: HttpGet) -> Result<HttpResponse, DomainError> {
            Err(DomainError::new(ErrorKind::Protocol, "不该走普通 GET"))
        }

        async fn get_with_headers(
            &self,
            request: HttpGet,
        ) -> Result<HttpBytesResponse, DomainError> {
            self.get.lock().expect("锁").push(request);
            Ok(HttpBytesResponse {
                status: 200,
                headers: self.headers.clone(),
                body: self.body.clone().into_bytes(),
            })
        }

        async fn post(&self, request: HttpPost) -> Result<HttpResponse, DomainError> {
            self.post.lock().expect("锁").push(request);
            Ok(HttpResponse {
                status: 200,
                body: self.body.clone(),
            })
        }
    }

    fn stub(body: &str) -> Stub {
        Stub {
            post: Mutex::new(Vec::new()),
            get: Mutex::new(Vec::new()),
            body: body.to_owned(),
            headers: vec![(
                "set-cookie".to_owned(),
                "LIVE_BUVID=AUTO42; path=/; domain=.bilibili.com".to_owned(),
            )],
        }
    }

    fn ctx(csrf: Option<&str>) -> RequestContext {
        RequestContext {
            base_url: defaults::API_BASE_URL.to_owned(),
            cookie: Some(Redacted::new("SESSDATA=placeholder".to_owned())),
            csrf: csrf.map(|c| Redacted::new(c.to_owned())),
            headers: Vec::new(),
            timeout: Duration::from_secs(10),
        }
    }

    #[tokio::test]
    async fn beat_posts_to_live_trace_without_a_body_and_advances() {
        let s = stub(RESP);
        let mut t = trace();
        let next = beat(&s, &ctx(Some("csrf0")), &mut t, "k", 1, 1000)
            .await
            .expect("桩成功");
        assert_eq!(next, Duration::from_secs(30));
        assert_eq!(t.seq_id(), 1);
        beat(&s, &ctx(Some("csrf0")), &mut t, "k", 31, 31_000)
            .await
            .expect("桩成功");
        let posts = s.post.lock().expect("锁");
        assert!(
            posts[0]
                .url
                .starts_with("https://live-trace.bilibili.com/xlive/data-interface/v1/x25Kn/E?id=")
        );
        assert!(
            posts[1]
                .url
                .starts_with("https://live-trace.bilibili.com/xlive/data-interface/v1/x25Kn/X?s=")
        );
        assert!(!posts[0].url.contains("heart_beat"));
        assert_eq!(posts[0].body, crate::http::PostBody::Form(Vec::new()));
        assert_eq!(
            posts[0].retry_policy,
            crate::http::RetryPolicy::Write(Idempotency::Unsafe)
        );
    }

    #[tokio::test]
    async fn beat_without_login_sends_nothing() {
        let s = stub(RESP);
        let err = beat(&s, &ctx(None), &mut trace(), "k", 1, 1)
            .await
            .expect_err("未登录不发");
        assert_eq!(err.kind(), ErrorKind::Auth);
        assert!(s.post.lock().expect("锁").is_empty());
    }

    #[tokio::test]
    async fn live_buvid_comes_from_room_init() {
        let s = stub("{}");
        let got = fetch_live_buvid(&s, &ctx(None), 100_001)
            .await
            .expect("桩下发了");
        assert_eq!(got, "AUTO42");
        assert_eq!(
            s.get.lock().expect("锁")[0].url,
            "https://api.live.bilibili.com/room/v1/Room/room_init?id=100001"
        );
    }
}
