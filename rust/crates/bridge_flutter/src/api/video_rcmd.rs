//! 首页推荐的 Dart 导出（#336）。
//!
//! 形态同 `video_feed.rs`：typed 结构直连，失败用值不用异常，设置与凭据
//! 按请求传入（ADR-011）。与它不同的两点：
//!
//! 1. **一次调用可能发多个请求**（「攒够一屏」，见
//!    `bili_api::video_rcmd::fetch`）。原先这段循环在 `RcmdController` 里，
//!    最多几次、攒够多少是阈值与重试策略，按 AGENTS.md §2 下沉到这里；
//!    「一屏放几张」依赖布局，仍由宿主算好作为 `min_count` 传进来。
//! 2. **App 端走另一套鉴权**：`app.bilibili.com`、APP 签名、`access_key`、
//!    整组替换的请求头（`bili_api::video_rcmd::app_headers`），不带 Cookie。

use std::time::Duration;

use bili_api::http::RequestContext;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_api::video_rcmd as api;
use bili_domain::error::DomainError;
use bili_domain::redact::Redacted;
use bili_domain::video_rcmd as domain;
use flutter_rust_bridge::frb;

use crate::api::init;
use crate::api::transport::TransportSettings;
use crate::api::video_feed::{FeedFilterSettings, compile, flatten};

/// 推荐来源（基线 `RcmdSource`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RcmdSourceKind {
    App,
    Web,
    Desktop,
}

/// 一条推荐。字段语义见 `bili_domain::video_rcmd::RcmdItem`。
#[derive(Debug, Clone)]
pub struct RcmdVideoItem {
    pub aid: Option<i64>,
    pub bvid: Option<String>,
    pub cid: Option<i64>,
    pub goto: Option<String>,
    pub uri: Option<String>,
    pub cover: Option<String>,
    pub title: Option<String>,
    /// 秒，缺省 0。
    pub duration: i64,
    pub pubdate: Option<i64>,
    pub owner_mid: Option<i64>,
    pub owner_name: Option<String>,
    pub owner_face: Option<String>,
    pub view: Option<i64>,
    pub like: Option<i64>,
    pub danmaku: Option<i64>,
    pub rcmd_reason: Option<String>,
    pub is_followed: bool,
    pub param: Option<i64>,
    pub pgc_badge: Option<String>,
    pub desc: Option<String>,
    pub talk_back: Option<String>,
    pub card_type: Option<String>,
    pub dislike_reasons: Option<Vec<RcmdReason>>,
    pub feedbacks: Option<Vec<RcmdReason>>,
}

/// 「不感兴趣 / 反馈」里的一条理由。
#[derive(Debug, Clone)]
pub struct RcmdReason {
    pub id: Option<i64>,
    pub name: Option<String>,
    pub toast: Option<String>,
}

/// 一次取数的结果。
#[derive(Debug, Clone)]
pub struct RcmdBatch {
    pub items: Vec<RcmdVideoItem>,
    /// 成功了几次请求；调用方的 `fresh_idx` 加上它就是下一次的起点。
    pub consumed: i64,
    /// 攒到一部分之后失败时的原因。`items` 仍然有效。
    pub partial_error: Option<String>,
}

/// 结果。`error_code` 是业务 code。
#[derive(Debug, Clone)]
pub struct RcmdResult {
    pub data: Option<RcmdBatch>,
    pub error_kind: Option<String>,
    pub error_detail: Option<String>,
    pub error_code: Option<i64>,
}

/// 一次取数所需的公共参数。
#[derive(Debug, Clone)]
pub struct RcmdContext {
    /// Web / 桌面用的 `api` 基地址。App 端固定走
    /// `bili_api::video_rcmd::APP_BASE_URL`。
    pub base_url: String,
    /// Web / 桌面用的完整 Cookie 头值（推荐账号）。未登录时为 `None`。
    pub cookie: Option<String>,
    /// Web / 桌面的其余请求头（账号头、referer、UA）。App 端不用这一组。
    pub headers: Vec<(String, String)>,
    pub timeout_ms: u64,
    pub transport: TransportSettings,
    /// WBI mixin key。App 端用不到，传空串。
    pub mixin_key: String,
    /// Unix 秒，同时用作 WBI 的 `wts` 与 APP 签名的 `ts`。
    pub wts: i64,
    pub filter: FeedFilterSettings,
    /// 已关注的 UP 主不受时长 / 播放 / 点赞率 / 标题过滤（基线
    /// `Pref.exemptFilterForFollowed`）。
    pub exempt_followed: bool,
    /// App 端：推荐账号的 buvid。
    pub buvid: String,
    pub appkey: String,
    pub appsec: String,
    /// App 端：推荐账号的 access_key，未登录为 `None`。
    pub access_key: Option<String>,
}

/// 取推荐。`min_count` 为 0 时只请求一次（加载更多）；大于 0 时连续请求
/// 直到攒够（刷新），上限见 `bili_domain::video_rcmd::MAX_REQUESTS_PER_REFRESH`。
pub async fn fetch_rcmd_videos(
    context: RcmdContext,
    source: RcmdSourceKind,
    fresh_idx: i64,
    min_count: i64,
) -> RcmdResult {
    let joined = init::runtime()
        .spawn(async move { run(context, source, fresh_idx, min_count).await })
        .await;
    match flatten(joined) {
        Ok(batch) => RcmdResult {
            data: Some(RcmdBatch {
                items: batch
                    .items
                    .into_iter()
                    .map(RcmdVideoItem::from_domain)
                    .collect(),
                consumed: batch.consumed,
                partial_error: batch.partial_error.map(|e| e.detail().to_owned()),
            }),
            error_kind: None,
            error_detail: None,
            error_code: None,
        },
        Err(e) => RcmdResult {
            data: None,
            error_kind: Some(e.kind().to_string()),
            error_detail: Some(e.detail().to_owned()),
            error_code: e.code(),
        },
    }
}

/// 「保留上次数据」时旧列表留几条（基线 `_appendLastData`：超过 200 条只留
/// 前 50）。
#[frb(sync)]
#[must_use]
pub fn rcmd_keep_last_count(previous_len: i64) -> i64 {
    let len = usize::try_from(previous_len).unwrap_or(0);
    i64::try_from(domain::keep_last_count(len)).unwrap_or(i64::MAX)
}

async fn run(
    c: RcmdContext,
    source: RcmdSourceKind,
    fresh_idx: i64,
    min_count: i64,
) -> Result<api::RcmdBatch, DomainError> {
    let filter = compile(&c.filter)?;
    let transport = ReqwestTransport::new(c.transport.to_config());
    let timeout = Duration::from_millis(c.timeout_ms);
    let (domain_source, ctx) = match source {
        RcmdSourceKind::App => (
            domain::RcmdSource::App,
            RequestContext {
                base_url: api::APP_BASE_URL.to_owned(),
                cookie: None,
                csrf: None,
                headers: api::app_headers(&c.buvid),
                timeout,
            },
        ),
        RcmdSourceKind::Web | RcmdSourceKind::Desktop => (
            if source == RcmdSourceKind::Web {
                domain::RcmdSource::Web
            } else {
                domain::RcmdSource::Desktop
            },
            RequestContext {
                base_url: c.base_url,
                cookie: c.cookie.map(Redacted::new),
                // 只读路径：csrf 只有写操作用得上（ADR-013 决策四）。
                csrf: None,
                headers: c.headers,
                timeout,
            },
        ),
    };
    let signing = api::AppSigning {
        appkey: c.appkey,
        appsec: c.appsec,
        access_key: c.access_key,
        ts: c.wts,
    };
    let req = api::RcmdRequest {
        source: domain_source,
        fresh_idx,
        min_count: usize::try_from(min_count).unwrap_or(0),
        mixin_key: &c.mixin_key,
        wts: c.wts,
        app: Some(&signing),
        exempt_followed: c.exempt_followed,
    };
    api::fetch(&transport, &ctx, &filter, &req).await
}

impl RcmdVideoItem {
    fn from_domain(i: domain::RcmdItem) -> Self {
        let reasons = |v: Option<Vec<domain::RcmdReason>>| {
            v.map(|list| {
                list.into_iter()
                    .map(|r| RcmdReason {
                        id: r.id,
                        name: r.name,
                        toast: r.toast,
                    })
                    .collect()
            })
        };
        Self {
            aid: i.aid,
            bvid: i.bvid,
            cid: i.cid,
            goto: i.goto,
            uri: i.uri,
            cover: i.cover,
            title: i.title,
            duration: i.duration,
            pubdate: i.pubdate,
            owner_mid: i.owner_mid,
            owner_name: i.owner_name,
            owner_face: i.owner_face,
            view: i.view,
            like: i.like,
            danmaku: i.danmaku,
            rcmd_reason: i.rcmd_reason,
            is_followed: i.is_followed,
            param: i.param,
            pgc_badge: i.pgc_badge,
            desc: i.desc,
            talk_back: i.talk_back,
            card_type: i.card_type,
            dislike_reasons: reasons(i.dislike_reasons),
            feedbacks: reasons(i.feedbacks),
        }
    }
}
