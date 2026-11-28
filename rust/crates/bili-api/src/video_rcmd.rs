//! 首页推荐的请求构造、解析与「攒够一屏」（#336）。
//!
//! 对应基线 `VideoHttp.rcmdVideoList`（Web 端 / 桌面端）、`rcmdVideoListApp`
//! （App 端）与 `RcmdController.queryData` 里的攒屏循环。三种来源的实体与
//! 过滤规则在 [`bili_domain::video_rcmd`]。
//!
//! ## 三种来源
//!
//! | 来源 | 接口 | 签名 | 鉴权 |
//! |---|---|---|---|
//! | Web | `api` 上的 `/x/web-interface/wbi/index/top/feed/rcmd` | WBI | Cookie |
//! | 桌面 | 同上，参数换成官方 Windows 客户端那一组 | WBI | Cookie |
//! | App | `app` 上的 `/x/v2/feed/index` | APP 签名 | `access_key`，不带 Cookie |
//!
//! App 端那组固定请求头（`fp_local`、`session_id`、`app-key` 等）原先写在
//! `rcmdVideoListApp` 的调用点里，现在只在 [`app_headers`] 一处。

use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::video_feed::FeedFilter;
use bili_domain::video_rcmd::{
    MAX_REQUESTS_PER_REFRESH, RcmdItem, RcmdReason, RcmdSource, parse_count_text,
};
use bili_protocol::wbi;
use serde::Deserialize;
use serde_json::Value;

use crate::http::{HttpTransport, RequestContext};
use crate::lenient::i64_at;
use crate::request::PreparedRequest;

pub mod path {
    /// Web / 桌面。挂在 `api.bilibili.com`。
    pub const WEB: &str = "/x/web-interface/wbi/index/top/feed/rcmd";
    /// App。挂在 `app.bilibili.com`，base_url 由调用方给。
    pub const APP: &str = "/x/v2/feed/index";
}

/// App 端接口的基地址。基线 `HttpString.appBaseUrl`。
pub const APP_BASE_URL: &str = "https://app.bilibili.com";

/// 基线 `Constants.userAgent`（App 推荐那条请求显式覆盖的 UA）。
const APP_USER_AGENT: &str = "Mozilla/5.0 BiliDroid/2.0.1 (bbcallen@gmail.com) os/android model/android_hd mobi_app/android_hd build/2001100 channel/master innerVer/2001100 osVer/15 network/2";

/// 基线 `Constants.traceId`。
const APP_TRACE_ID: &str = "11111111111111111111111111111111:1111111111111111:0:0";

/// 基线 `Constants.statisticsApp`。
const APP_STATISTICS: &str = r#"{"appId":1,"platform":3,"version":"8.43.0","abtest":""}"#;

/// Web 端一次要多少条（基线 `ps: 20`）。
pub const WEB_PAGE_SIZE: i64 = 20;
/// 桌面端一次要多少条（官方 Windows 客户端是 30）。
pub const DESKTOP_PAGE_SIZE: i64 = 30;

/// App 端推荐那条请求的全部请求头。`buvid` 是推荐账号的设备标识，由调用方给。
///
/// 这些头是**整组替换**的（基线用 `Options(headers: …)` 覆盖了账号拦截器加的
/// `app-key: android64` 与 `x-bili-aurora-zone: sh001`），所以调用方的
/// [`RequestContext::headers`] 应当只放这一组，不要再叠匿名请求头。
#[must_use]
pub fn app_headers(buvid: &str) -> Vec<(String, String)> {
    let ones = "1".repeat(64);
    [
        ("buvid", buvid),
        ("fp_local", ones.as_str()),
        ("fp_remote", ones.as_str()),
        ("session_id", "11111111"),
        ("env", "prod"),
        ("app-key", "android_hd"),
        ("user-agent", APP_USER_AGENT),
        ("x-bili-trace-id", APP_TRACE_ID),
        ("x-bili-aurora-eid", ""),
        ("x-bili-aurora-zone", ""),
        ("bili-http-engine", "cronet"),
    ]
    .iter()
    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
    .collect()
}

/// App 端签名材料。
#[derive(Debug, Clone)]
pub struct AppSigning {
    pub appkey: String,
    pub appsec: String,
    /// 登录后推荐账号的 token；未登录为 `None`。
    pub access_key: Option<String>,
    pub ts: i64,
}

/// Web 端请求（基线 `rcmdVideoList(desktop: false)`）。
#[must_use]
pub fn web_request(fresh_idx: i64, mixin_key: &str, wts: i64) -> PreparedRequest {
    let idx = fresh_idx.to_string();
    signed(
        vec![
            kv("version", "1"),
            kv("feed_version", "V8"),
            kv("homepage_ver", "1"),
            kv("ps", &WEB_PAGE_SIZE.to_string()),
            kv("fresh_idx", &idx),
            kv("brush", &idx),
            kv("fresh_type", "4"),
        ],
        mixin_key,
        wts,
    )
}

/// 桌面端请求（基线 `rcmdVideoList(desktop: true)`）。`fresh_type`：0 初次
/// 进入、4 加载更多；`x_num` / `y_num` 是官方客户端的网格行列数，照抄。
#[must_use]
pub fn desktop_request(fresh_idx: i64, mixin_key: &str, wts: i64) -> PreparedRequest {
    signed(
        vec![
            kv("plat", "1"),
            kv("feed_version", "V1"),
            kv("ps", &DESKTOP_PAGE_SIZE.to_string()),
            kv("fresh_idx", &fresh_idx.to_string()),
            kv("fresh_type", if fresh_idx == 0 { "0" } else { "4" }),
            kv("x_num", "3"),
            kv("y_num", "4"),
            kv("pc_wx_install", "0"),
            kv("pc_wx_gm_install", "0"),
        ],
        mixin_key,
        wts,
    )
}

/// App 端请求（基线 `rcmdVideoListApp`）。参数一个不改地照抄基线，
/// 包括看起来无关的 `splash_id=""`——签名覆盖它们。
#[must_use]
pub fn app_request(fresh_idx: i64, signing: &AppSigning) -> PreparedRequest {
    let idx = fresh_idx.to_string();
    let query = vec![
        kv("build", "8430300"),
        kv("c_locale", "zh_CN"),
        kv("channel", "master"),
        kv("column", "2"),
        kv("device", "phone"),
        kv("device_name", "android"),
        kv("device_type", "0"),
        kv("disable_rcmd", "0"),
        kv("flush", "8"),
        kv("fnval", "976"),
        kv("fnver", "0"),
        kv("force_host", "2"),
        kv("fourk", "1"),
        kv("guidance", "1"),
        kv("https_url_req", "1"),
        kv("idx", &idx),
        kv("mobi_app", "android_i"),
        kv("network", "wifi"),
        kv("platform", "android"),
        kv("player_net", "1"),
        kv("pull", if fresh_idx == 0 { "true" } else { "false" }),
        kv("qn", "32"),
        kv("recsys_mode", "0"),
        kv("s_locale", "zh_CN"),
        kv("splash_id", ""),
        kv("statistics", APP_STATISTICS),
        kv("voice_balance", "0"),
    ];
    PreparedRequest {
        path: path::APP,
        query: crate::request::sign_app_query(
            query,
            signing.access_key.as_deref(),
            &signing.appkey,
            &signing.appsec,
            signing.ts,
        ),
    }
}

fn kv(k: &str, v: &str) -> (String, String) {
    (k.to_owned(), v.to_owned())
}

fn signed(mut query: Vec<(String, String)>, mixin_key: &str, wts: i64) -> PreparedRequest {
    query.push(kv("wts", &wts.to_string()));
    query.sort_by(|a, b| a.0.cmp(&b.0));
    let w_rid = wbi::sign(&query, mixin_key);
    query.push(("w_rid".to_owned(), w_rid));
    PreparedRequest {
        path: path::WEB,
        query,
    }
}

// ============================================================== 解析

/// 解析 Web / 桌面端响应：只留 `goto == "av"`（基线 `_filterWebRcmd` 的前半）。
/// **不做**用户设置的过滤，那在 [`fetch`] 里——快照要冻结的是协议解析。
///
/// # Errors
/// 信封失败沿用统一分类；结构不符为 `Protocol`。
pub fn parse_web(body: &str) -> Result<Vec<RcmdItem>, DomainError> {
    #[derive(Debug, Default, Deserialize)]
    #[serde(default)]
    struct Dto {
        item: Option<Vec<Value>>,
    }
    let dto: Dto = crate::envelope::unwrap_envelope(body)?;
    Ok(dto
        .item
        .unwrap_or_default()
        .iter()
        .filter(|i| i.get("goto").and_then(Value::as_str) == Some("av"))
        .map(web_item)
        .collect())
}

fn web_item(i: &Value) -> RcmdItem {
    let owner = i.get("owner");
    let stat = i.get("stat");
    let at = |v: Option<&Value>, k: &str| v.and_then(|v| i64_at(v, k));
    RcmdItem {
        aid: i64_at(i, "id"),
        bvid: str_at(i, "bvid"),
        cid: i64_at(i, "cid"),
        goto: str_at(i, "goto"),
        uri: str_at(i, "uri"),
        cover: str_at(i, "pic"),
        title: str_at(i, "title"),
        duration: i64_at(i, "duration").unwrap_or(0),
        pubdate: i64_at(i, "pubdate"),
        owner_mid: at(owner, "mid"),
        owner_name: owner.and_then(|o| str_at(o, "name")),
        owner_face: owner.and_then(|o| str_at(o, "face")),
        view: at(stat, "view"),
        like: at(stat, "like"),
        danmaku: at(stat, "danmaku"),
        rcmd_reason: i.get("rcmd_reason").and_then(|r| str_at(r, "content")),
        is_followed: i64_at(i, "is_followed") == Some(1),
        param: None,
        pgc_badge: None,
        tname: None,
        desc: None,
        talk_back: None,
        card_type: None,
        dislike_reasons: None,
        feedbacks: None,
    }
}

/// 解析 App 端响应：去掉广告与不可播放的卡片（基线 `_filterAppRcmd` 的前半）。
///
/// # Errors
/// 同 [`parse_web`]；另外 `param` 不是整数时为 `Protocol`——基线在那里是
/// `int.parse`，会整页崩掉，这里改成明确的错误而不是静默丢一条。
pub fn parse_app(body: &str) -> Result<Vec<RcmdItem>, DomainError> {
    #[derive(Debug, Default, Deserialize)]
    #[serde(default)]
    struct Dto {
        items: Option<Vec<Value>>,
    }
    let dto: Dto = crate::envelope::unwrap_envelope(body)?;
    dto.items
        .unwrap_or_default()
        .iter()
        .filter(|i| !is_app_ad_or_unplayable(i))
        .map(app_item)
        .collect()
}

fn is_app_ad_or_unplayable(i: &Value) -> bool {
    let card_goto = i.get("card_goto").and_then(Value::as_str);
    matches!(card_goto, Some("ad_av" | "ad_web_s"))
        || i.get("ad_info").is_some_and(|v| !v.is_null())
        || i64_at(i, "can_play") != Some(1)
}

fn app_item(i: &Value) -> Result<RcmdItem, DomainError> {
    let player = i.get("player_args");
    let args = i.get("args");
    let goto = str_at(i, "card_goto");
    let param_text = str_at(i, "param").unwrap_or_default();
    let param: i64 = param_text.parse().map_err(|_| {
        DomainError::new(
            ErrorKind::Protocol,
            format!("推荐卡片的 param 不是整数: {param_text:?}"),
        )
    })?;
    let aid = player.and_then(|p| i64_at(p, "aid")).or(Some(param));

    // 基线：「竖屏」不算推荐理由；理由里带「赞」时从中抠点赞数；「已关注」
    // 「新关注」视为已关注（App 端没有直接的关注字段），且不再显示。
    let mut reason = str_at(i, "rcmd_reason").filter(|r| r != "竖屏");
    let like = reason
        .as_deref()
        .filter(|r| r.contains('赞'))
        .map(parse_count_text);
    let is_followed = matches!(reason.as_deref(), Some("已关注" | "新关注"));
    if is_followed {
        reason = None;
    }

    let owner_name = if goto.as_deref() == Some("av") {
        args.and_then(|a| str_at(a, "up_name"))
    } else {
        i.get("desc_button").and_then(|d| str_at(d, "text"))
    };
    let (dislike_reasons, feedbacks) = three_point(i.get("three_point_v2"));

    Ok(RcmdItem {
        aid,
        // 基线：`json['bvid'] ?? IdUtils.av2bv(aid!)`。
        bvid: str_at(i, "bvid").or_else(|| aid.and_then(bili_protocol::bvid::av_to_bv)),
        cid: player.and_then(|p| i64_at(p, "cid")),
        pgc_badge: if goto.as_deref() == Some("bangumi") {
            str_at(i, "cover_right_text")
        } else {
            None
        },
        goto,
        uri: str_at(i, "uri"),
        cover: str_at(i, "cover"),
        title: str_at(i, "title"),
        duration: player.and_then(|p| i64_at(p, "duration")).unwrap_or(0),
        pubdate: None,
        owner_mid: Some(args.and_then(|a| i64_at(a, "up_id")).unwrap_or(0)),
        owner_name: Some(owner_name.unwrap_or_default()),
        owner_face: None,
        view: Some(parse_count_text(
            &str_at(i, "cover_left_text_1").unwrap_or_default(),
        )),
        like,
        danmaku: Some(parse_count_text(
            &str_at(i, "cover_left_text_2").unwrap_or_default(),
        )),
        rcmd_reason: reason,
        is_followed,
        param: Some(param),
        tname: args.and_then(|a| str_at(a, "tname")),
        desc: str_at(i, "desc"),
        talk_back: str_at(i, "talk_back"),
        card_type: str_at(i, "card_type"),
        dislike_reasons,
        feedbacks,
    })
}

type Reasons = Option<Vec<RcmdReason>>;

/// `three_point_v2`：按 `type` 取「dislike」与「feedback」两组理由
/// （基线 `ThreePoint.fromJson`）。同类型出现多次时后者覆盖前者，与基线一致。
fn three_point(v: Option<&Value>) -> (Reasons, Reasons) {
    let mut dislike = None;
    let mut feedback = None;
    for elem in v.and_then(Value::as_array).into_iter().flatten() {
        let reasons = || {
            elem.get("reasons").and_then(Value::as_array).map(|list| {
                list.iter()
                    .map(|r| RcmdReason {
                        id: i64_at(r, "id"),
                        name: str_at(r, "name"),
                        toast: str_at(r, "toast"),
                    })
                    .collect()
            })
        };
        match elem.get("type").and_then(Value::as_str) {
            Some("dislike") => dislike = reasons(),
            Some("feedback") => feedback = reasons(),
            _ => {}
        }
    }
    (dislike, feedback)
}

fn str_at(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(str::to_owned)
}

// ============================================================== 取数

/// 一次取数的结果。
#[derive(Debug, Clone)]
pub struct RcmdBatch {
    /// 过滤后的条目，按请求顺序拼接。
    pub items: Vec<RcmdItem>,
    /// 成功了几次请求。调用方把自己的 `fresh_idx` 加上这个数，作为下一次的
    /// 起点（基线是每次成功 `page++`）。
    pub consumed: i64,
    /// 中途失败、但前面已经攒到一些时，失败原因放这里，`items` 仍然有效
    /// ——基线「中途失败也用已攒到的部分」。一条都没攒到时整体返回 `Err`。
    pub partial_error: Option<DomainError>,
}

/// 取推荐所需的一切。`mixin_key` 只有 Web / 桌面用；`app` 只有 App 用。
#[derive(Debug, Clone)]
pub struct RcmdRequest<'a> {
    pub source: RcmdSource,
    pub fresh_idx: i64,
    /// 攒够多少条才停。0 表示只请求一次（加载更多）。
    pub min_count: usize,
    pub mixin_key: &'a str,
    pub wts: i64,
    pub app: Option<&'a AppSigning>,
    pub exempt_followed: bool,
}

/// 取推荐：从 `fresh_idx` 起连续请求，直到攒够 `min_count`、某次返回空、
/// 某次失败，或达到 [`MAX_REQUESTS_PER_REFRESH`]。
///
/// 「空」按**过滤后**的条数判：基线判的是 `getDataList(response)`，那已经是
/// 过滤过的列表，所以一页全被过滤也算到头了。
///
/// # Errors
/// 第一次请求就失败时返回那次的错误；屏蔽词正则编不过的错误由调用方在
/// 编译 [`FeedFilter`] 时得到。
pub async fn fetch<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    filter: &FeedFilter,
    req: &RcmdRequest<'_>,
) -> Result<RcmdBatch, DomainError> {
    let mut batch = RcmdBatch {
        items: Vec::new(),
        consumed: 0,
        partial_error: None,
    };
    let rounds = if req.min_count == 0 {
        1
    } else {
        MAX_REQUESTS_PER_REFRESH
    };
    for _ in 0..rounds {
        let idx = req.fresh_idx + batch.consumed;
        match fetch_once(transport, ctx, req, idx).await {
            Ok(items) => {
                let kept: Vec<RcmdItem> = items
                    .into_iter()
                    .filter(|i| i.kept_by(filter, req.exempt_followed))
                    .collect();
                if kept.is_empty() {
                    break;
                }
                batch.items.extend(kept);
                batch.consumed += 1;
                if batch.items.len() >= req.min_count {
                    break;
                }
            }
            Err(e) if batch.items.is_empty() => return Err(e),
            Err(e) => {
                batch.partial_error = Some(e);
                break;
            }
        }
    }
    Ok(batch)
}

async fn fetch_once<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    req: &RcmdRequest<'_>,
    idx: i64,
) -> Result<Vec<RcmdItem>, DomainError> {
    match req.source {
        RcmdSource::Web | RcmdSource::Desktop => {
            let prepared = if req.source == RcmdSource::Web {
                web_request(idx, req.mixin_key, req.wts)
            } else {
                desktop_request(idx, req.mixin_key, req.wts)
            };
            parse_web(&crate::client::send(transport, ctx, &prepared).await?)
        }
        RcmdSource::App => {
            let signing = req
                .app
                .ok_or_else(|| DomainError::new(ErrorKind::Protocol, "App 端推荐缺少签名材料"))?;
            let body = crate::client::send_app(transport, ctx, &app_request(idx, signing)).await?;
            parse_app(&body)
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    const MIXIN: &str = "ea1db124af3c7062474693fa704f4ff8";

    #[test]
    fn desktop_fresh_type_depends_on_the_index() {
        let get = |r: &PreparedRequest, k: &str| {
            r.query
                .iter()
                .find(|(key, _)| key == k)
                .map(|(_, v)| v.clone())
        };
        assert_eq!(
            get(&desktop_request(0, MIXIN, 1), "fresh_type").as_deref(),
            Some("0")
        );
        assert_eq!(
            get(&desktop_request(3, MIXIN, 1), "fresh_type").as_deref(),
            Some("4")
        );
        let web = web_request(2, MIXIN, 1);
        assert_eq!(get(&web, "brush").as_deref(), Some("2"));
        assert_eq!(web.query.last().map(|(k, _)| k.as_str()), Some("w_rid"));
    }

    #[test]
    fn app_request_is_signed_and_carries_access_key_only_when_logged_in() {
        let signing = AppSigning {
            appkey: "k".to_owned(),
            appsec: "s".to_owned(),
            access_key: None,
            ts: 1,
        };
        let r = app_request(0, &signing);
        assert!(r.query.iter().any(|(k, v)| k == "pull" && v == "true"));
        assert!(r.query.iter().any(|(k, _)| k == "sign"));
        assert!(!r.query.iter().any(|(k, _)| k == "access_key"));
        let r = app_request(
            1,
            &AppSigning {
                access_key: Some("t".to_owned()),
                ..signing
            },
        );
        assert!(r.query.iter().any(|(k, v)| k == "access_key" && v == "t"));
        assert!(r.query.iter().any(|(k, v)| k == "pull" && v == "false"));
    }

    #[test]
    fn app_reasons_drive_follow_and_like() {
        let body = r#"{"code":0,"data":{"items":[
            {"card_goto":"av","can_play":1,"param":"5","rcmd_reason":"已关注","args":{"up_id":9,"up_name":"甲"},"cover_left_text_1":"1.2万","cover_left_text_2":"-"},
            {"card_goto":"av","can_play":1,"param":"6","rcmd_reason":"3万点赞"},
            {"card_goto":"av","can_play":1,"param":"7","rcmd_reason":"竖屏"},
            {"card_goto":"ad_av","can_play":1,"param":"8"},
            {"card_goto":"av","can_play":0,"param":"9"},
            {"card_goto":"av","can_play":1,"param":"10","ad_info":{}}
        ]}}"#;
        let items = parse_app(body).expect("可解析");
        assert_eq!(items.len(), 3);
        assert!(items[0].is_followed);
        assert_eq!(items[0].rcmd_reason, None);
        assert_eq!(items[0].view, Some(12_000));
        assert_eq!(items[0].danmaku, Some(0));
        assert_eq!(items[0].owner_name.as_deref(), Some("甲"));
        assert_eq!(items[1].like, Some(30_000));
        assert_eq!(items[1].rcmd_reason.as_deref(), Some("3万点赞"));
        assert_eq!(items[2].rcmd_reason, None);
        assert_eq!(items[2].aid, Some(7));
        assert!(items[2].bvid.is_some(), "没有 bvid 时由 aid 推出");
    }

    #[test]
    fn web_keeps_only_av_cards() {
        let body = r#"{"code":0,"data":{"item":[
            {"goto":"av","id":1,"is_followed":1,"owner":{"mid":2,"name":"乙"},"stat":{"view":3,"like":4,"danmaku":5},"rcmd_reason":{"content":"已关注"}},
            {"goto":"ad","id":2},
            {"goto":"live","id":3}
        ]}}"#;
        let items = parse_web(body).expect("可解析");
        assert_eq!(items.len(), 1);
        assert!(items[0].is_followed);
        // Web 端的「已关注」理由基线并不清掉（只有 App 端那样处理）。
        assert_eq!(items[0].rcmd_reason.as_deref(), Some("已关注"));
        assert_eq!(items[0].view, Some(3));
    }
}
