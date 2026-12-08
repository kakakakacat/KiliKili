//! 动态页其余几条只读接口（#486）：UP 主横条、动态详情、空间动态、空间
//! 动态搜索。
//!
//! 卡片解析复用 [`crate::dyn_feed::parse_card`]（#485 的卡片模型），横条的
//! 翻页 / 到底 / 去重在 `bili_domain::dyn_up`。各接口的请求参数逐字照抄
//! 基线：
//!
//! | 接口 | 基线 |
//! |---|---|
//! | `/x/polymer/web-dynamic/v1/portal` | `DynamicsHttp.followUp` |
//! | `/x/polymer/web-dynamic/v1/uplist` | `DynamicsHttp.dynUpList` |
//! | `/x/polymer/web-dynamic/v1/detail` | `DynamicsHttp.dynamicDetail` |
//! | `/x/polymer/web-dynamic/v1/feed/space` | `MemberHttp.memberDynamic` |
//! | `/x/polymer/web-dynamic/v1/feed/space/search` | `MemberHttp.dynSearch` |

use bili_domain::{
    dyn_card::{DynCard, DynFeedFilter, DynFeedPage, FEED_FEATURES, MAX_AUTO_CONTINUE},
    dyn_up::{
        DynUpCursor, DynUpLive, DynUpPage, DynUpRequest, DynUpUser, FOLLOWINGS_ORDER_TYPE,
        FOLLOWINGS_PAGE_SIZE,
    },
    error::{DomainError, ErrorKind},
};
use bili_protocol::risk::{DM_IMG_INTER, DM_IMG_LIST, RiskTokens};
use serde_json::Value;

use crate::dyn_feed::{DynFeedRaw, array, int, obj, parse_card, string};
use crate::envelope::kind_for_code;
use crate::http::{HttpTransport, RequestContext};
use crate::request::PreparedRequest;

/// 接口路径。与基线 `v0.1.0:lib/http/api.dart` 一致。
pub mod path {
    pub const PORTAL: &str = "/x/polymer/web-dynamic/v1/portal";
    pub const UPLIST: &str = "/x/polymer/web-dynamic/v1/uplist";
    pub const DETAIL: &str = "/x/polymer/web-dynamic/v1/detail";
    pub const SPACE: &str = "/x/polymer/web-dynamic/v1/feed/space";
    pub const SPACE_SEARCH: &str = "/x/polymer/web-dynamic/v1/feed/space/search";
}

/// 动态页的 `web_location`（横条两条接口）。
const WEB_LOCATION_DYN: &str = "333.1365";
/// 详情页的 `web_location`。
const WEB_LOCATION_DETAIL: &str = "333.1330";
/// 空间动态标签与空间搜索的 `web_location`。
const WEB_LOCATION_SPACE: &str = "333.1387";

/// 详情请求的 `features`，与基线 `Constants.dynDetailFeatures` 逐字相同。
pub const DETAIL_FEATURES: &str = "itemOpusStyle,opusBigCover,onlyfansVote,endFooterHidden,decorationCard,onlyfansAssetsV2,ugcDelete,onlyfansQaCard,editable,opusPrivateVisible,avatarAutoTheme,sunflowerStyle,cardsEnhance,eva3CardOpus,eva3CardVideo,eva3CardComment,eva3CardVote,eva3CardUser";

/// 风控校验失败的业务码与基线文案（`v0.1.0:lib/http/error_msg.dart`，只有空间
/// 动态用它）。
const RISK_CODE: i64 = -352;
const RISK_MESSAGE: &str = "风控校验失败，请检查登录状态";

// ======================================== 信封

/// 取 `data`；`code != 0` 时用 `detail_for` 换文案（默认透出服务端 message）。
fn envelope<'a>(
    value: &'a Value,
    what: &str,
    detail_for: impl Fn(i64) -> Option<&'static str>,
) -> Result<&'a Value, DomainError> {
    let code = value.get("code").and_then(Value::as_i64).unwrap_or(-1);
    if code != 0 {
        let detail = detail_for(code).map_or_else(
            || {
                value
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            },
            str::to_owned,
        );
        return Err(DomainError::with_code(kind_for_code(code), detail, code));
    }
    value
        .get("data")
        .filter(|d| d.is_object())
        .ok_or_else(|| DomainError::new(ErrorKind::Protocol, format!("{what}缺少 data")))
}

fn json(body: &str, what: &str) -> Result<Value, DomainError> {
    serde_json::from_str(body)
        .map_err(|_| DomainError::new(ErrorKind::Protocol, format!("{what}响应不是 JSON")))
}

fn no_mapping(_: i64) -> Option<&'static str> {
    None
}

// ======================================== UP 主横条

/// 首屏 `portal`。
#[must_use]
pub fn portal_request() -> PreparedRequest {
    PreparedRequest {
        path: path::PORTAL,
        query: vec![
            ("up_list_more".to_owned(), "1".to_owned()),
            ("web_location".to_owned(), WEB_LOCATION_DYN.to_owned()),
        ],
    }
}

/// 默认模式翻页 `uplist`。`offset` 为空串也照发（基线 `'offset': ?offset`
/// 只在 null 时省掉，而游标为空时已判到底、不会走到这里）。
#[must_use]
pub fn uplist_request(offset: &str) -> PreparedRequest {
    PreparedRequest {
        path: path::UPLIST,
        query: vec![
            ("offset".to_owned(), offset.to_owned()),
            ("platform".to_owned(), "web".to_owned()),
            ("web_location".to_owned(), WEB_LOCATION_DYN.to_owned()),
        ],
    }
}

fn parse_up_user(u: &Value, live: bool) -> DynUpUser {
    DynUpUser {
        mid: int(u, "mid").unwrap_or(0),
        uname: string(u, "uname"),
        face: string(u, "face"),
        has_update: u.get("has_update").and_then(Value::as_bool),
        live: live.then(|| DynUpLive {
            room_id: int(u, "room_id"),
            title: string(u, "title"),
            jump_url: string(u, "jump_url"),
            is_reserve_recall: u.get("is_reserve_recall").and_then(Value::as_bool),
        }),
    }
}

/// `up_list` 那一段（`portal.data.up_list` 与 `uplist.data` 同形）。
fn parse_up_list(page: &mut DynUpPage, list: Option<&Value>) {
    if let Some(list) = list {
        page.up_list = array(list, "items")
            .map(|u| parse_up_user(u, false))
            .collect();
        page.has_more = list.get("has_more").and_then(Value::as_bool);
        page.offset = string(list, "offset");
    }
}

/// 解 `portal`。
///
/// # Errors
/// 非 JSON、`code != 0`（透出服务端 message）、`data` 不是对象。
pub fn parse_portal(body: &str) -> Result<DynUpPage, DomainError> {
    let value = json(body, "UP 主横条")?;
    let data = envelope(&value, "UP 主横条", no_mapping)?;
    let mut page = DynUpPage::default();
    parse_up_list(&mut page, obj(data, "up_list"));
    if let Some(live) = obj(data, "live_users") {
        page.live_count = Some(int(live, "count").unwrap_or(0));
        page.live_users = array(live, "items")
            .map(|u| parse_up_user(u, true))
            .collect();
    }
    Ok(page)
}

/// 解 `uplist`。
///
/// # Errors
/// 同 [`parse_portal`]。
pub fn parse_uplist(body: &str) -> Result<DynUpPage, DomainError> {
    let value = json(body, "UP 主列表")?;
    let data = envelope(&value, "UP 主列表", no_mapping)?;
    let mut page = DynUpPage::default();
    parse_up_list(&mut page, Some(data));
    Ok(page)
}

/// 按游标取横条的下一页，推进游标，返回去重后的这一页。已到底时返回
/// `Ok(None)`、游标不变。
///
/// `vmid` 是当前登录账号的 mid，只有「显示全部关注的 UP」模式翻页时用。
///
/// # Errors
/// 传输、信封或结构错误；失败时游标不变。
pub async fn fetch_up_panel<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    cursor: &mut DynUpCursor,
    vmid: i64,
) -> Result<Option<DynUpPage>, DomainError> {
    let Some(request) = cursor.next_request() else {
        return Ok(None);
    };
    let page = match request {
        DynUpRequest::Portal => {
            parse_portal(&crate::client::send(transport, ctx, &portal_request()).await?)?
        }
        DynUpRequest::UpList { offset } => {
            parse_uplist(&crate::client::send(transport, ctx, &uplist_request(&offset)).await?)?
        }
        DynUpRequest::Followings { page } => {
            let list = crate::follow::fetch_followings(
                transport,
                ctx,
                vmid,
                page,
                FOLLOWINGS_PAGE_SIZE,
                FOLLOWINGS_ORDER_TYPE,
            )
            .await?;
            DynUpPage {
                up_list: list
                    .list
                    .into_iter()
                    .map(|u| DynUpUser {
                        mid: u.mid,
                        uname: u.uname,
                        face: u.face,
                        ..Default::default()
                    })
                    .collect(),
                ..Default::default()
            }
        }
    };
    Ok(Some(cursor.apply(page)))
}

// ======================================== 动态详情

/// 详情按哪个键取。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DynDetailKey {
    /// 动态 id。
    Id(String),
    /// 稿件 `rid` + 动态 `type`（基线从评论跳过来时用 `type = 2`）。
    Rid { rid: String, dyn_type: Option<i64> },
}

/// 详情请求。`csrf` 只在已登录且不是「清掉 Cookie 看别人能不能看到」时带
/// （基线 `!clearCookie && isLogin`），由调用方决定。
#[must_use]
pub fn detail_request(key: &DynDetailKey, csrf: Option<&str>) -> PreparedRequest {
    let mut query = vec![("timezone_offset".to_owned(), "-480".to_owned())];
    match key {
        DynDetailKey::Id(id) => query.push(("id".to_owned(), id.clone())),
        DynDetailKey::Rid { rid, dyn_type } => {
            query.push(("rid".to_owned(), rid.clone()));
            if let Some(t) = dyn_type {
                query.push(("type".to_owned(), t.to_string()));
            }
        }
    }
    query.extend([
        ("features".to_owned(), DETAIL_FEATURES.to_owned()),
        ("gaia_source".to_owned(), "Athena".to_owned()),
        ("web_location".to_owned(), WEB_LOCATION_DETAIL.to_owned()),
        (
            "x-bili-device-req-json".to_owned(),
            r#"{"platform":"web","device":"pc","spmid":"333.1330"}"#.to_owned(),
        ),
    ]);
    if let Some(csrf) = csrf {
        query.push(("csrf".to_owned(), csrf.to_owned()));
    }
    PreparedRequest {
        path: path::DETAIL,
        query,
    }
}

/// 一条动态详情：typed 卡片外加原始 JSON（迁移期过渡用，同 [`DynFeedRaw`]）。
#[derive(Debug, Clone)]
pub struct DynDetailRaw {
    pub card: DynCard,
    pub raw: String,
}

/// 解详情。
///
/// # Errors
/// 非 JSON、`code != 0`（透出服务端 message）、缺 `data.item`。
pub fn parse_detail(body: &str) -> Result<DynDetailRaw, DomainError> {
    let value = json(body, "动态详情")?;
    let data = envelope(&value, "动态详情", no_mapping)?;
    let item = obj(data, "item")
        .ok_or_else(|| DomainError::new(ErrorKind::Protocol, "动态详情缺少 item"))?;
    Ok(DynDetailRaw {
        card: parse_card(item),
        raw: item.to_string(),
    })
}

/// 取一条动态详情。
///
/// # Errors
/// 传输、信封或结构错误。
pub async fn fetch_detail<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    key: &DynDetailKey,
    csrf: Option<&str>,
) -> Result<DynDetailRaw, DomainError> {
    let body = crate::client::send(transport, ctx, &detail_request(key, csrf)).await?;
    parse_detail(&body)
}

// ======================================== 空间动态与空间搜索

/// 空间动态一页的请求。WBI 签名，带风控 token。
#[must_use]
pub fn space_request(
    mid: i64,
    offset: &str,
    tokens: &RiskTokens,
    mixin_key: &str,
    wts: i64,
) -> PreparedRequest {
    let mut query = vec![
        ("offset".to_owned(), offset.to_owned()),
        ("host_mid".to_owned(), mid.to_string()),
        ("timezone_offset".to_owned(), "-480".to_owned()),
        ("features".to_owned(), FEED_FEATURES.to_owned()),
        ("platform".to_owned(), "web".to_owned()),
        ("web_location".to_owned(), WEB_LOCATION_SPACE.to_owned()),
        ("dm_img_list".to_owned(), DM_IMG_LIST.to_owned()),
        ("dm_img_str".to_owned(), tokens.dm_img_str.clone()),
        (
            "dm_cover_img_str".to_owned(),
            tokens.dm_cover_img_str.clone(),
        ),
        ("dm_img_inter".to_owned(), DM_IMG_INTER.to_owned()),
        (
            "x-bili-device-req-json".to_owned(),
            r#"{"platform":"web","device":"pc","spmid":"333.1387"}"#.to_owned(),
        ),
        ("wts".to_owned(), wts.to_string()),
    ];
    query.sort_by(|a, b| a.0.cmp(&b.0));
    let w_rid = bili_protocol::wbi::sign(&query, mixin_key);
    query.push(("w_rid".to_owned(), w_rid));
    PreparedRequest {
        path: path::SPACE,
        query,
    }
}

/// 空间动态要的网页头：桌面 UA、`origin` 为空间站、`referer` 为这个人的
/// 动态页。替换而不是追加（理由见 `defaults::with_web_page_headers`）。
#[must_use]
pub fn space_context(mut ctx: RequestContext, mid: i64) -> RequestContext {
    ctx.headers
        .retain(|(k, _)| !matches!(k.as_str(), "user-agent" | "origin" | "referer"));
    ctx.headers.push((
        "user-agent".to_owned(),
        crate::defaults::PC_USER_AGENT.to_owned(),
    ));
    ctx.headers
        .push(("origin".to_owned(), "https://space.bilibili.com".to_owned()));
    ctx.headers.push((
        "referer".to_owned(),
        format!("https://space.bilibili.com/{mid}/dynamic"),
    ));
    ctx
}

/// 空间动态搜索一页的请求。不签名；`offset` 为空串也照发（基线 `?? ''`）。
#[must_use]
pub fn space_search_request(mid: i64, page: i64, offset: &str, keyword: &str) -> PreparedRequest {
    PreparedRequest {
        path: path::SPACE_SEARCH,
        query: vec![
            ("host_mid".to_owned(), mid.to_string()),
            ("page".to_owned(), page.to_string()),
            ("offset".to_owned(), offset.to_owned()),
            ("keyword".to_owned(), keyword.to_owned()),
            ("features".to_owned(), FEED_FEATURES.to_owned()),
            ("web_location".to_owned(), WEB_LOCATION_SPACE.to_owned()),
        ],
    }
}

fn parse_page(data: &Value) -> DynFeedRaw {
    let rows: Vec<&Value> = array(data, "items").collect();
    DynFeedRaw {
        page: DynFeedPage {
            items: rows.iter().map(|row| parse_card(row)).collect(),
            offset: string(data, "offset"),
            has_more: data.get("has_more").and_then(Value::as_bool),
            total: int(data, "total"),
        },
        raw_items: rows.iter().map(|row| row.to_string()).collect(),
    }
}

/// 解空间动态一页（未过滤）。`-352` 换成基线的风控文案。
///
/// # Errors
/// 非 JSON、`code != 0`、`data` 不是对象。
pub fn parse_space(body: &str) -> Result<DynFeedRaw, DomainError> {
    let value = json(body, "空间动态")?;
    let data = envelope(&value, "空间动态", |code| {
        (code == RISK_CODE).then_some(RISK_MESSAGE)
    })?;
    Ok(parse_page(data))
}

/// 解空间动态搜索一页（未过滤）。
///
/// # Errors
/// 非 JSON、`code != 0`（透出服务端 message）、`data` 不是对象。
pub fn parse_space_search(body: &str) -> Result<DynFeedRaw, DomainError> {
    let value = json(body, "动态搜索")?;
    let data = envelope(&value, "动态搜索", no_mapping)?;
    Ok(parse_page(data))
}

/// 按过滤器留下的条目，`raw_items` 同步裁剪。
fn keep(raw: DynFeedRaw, keep: Vec<bool>) -> DynFeedRaw {
    let DynFeedRaw { page, raw_items } = raw;
    let (items, raw_items) = page
        .items
        .into_iter()
        .zip(raw_items)
        .zip(keep)
        .filter_map(|(pair, k)| k.then_some(pair))
        .unzip();
    DynFeedRaw {
        page: DynFeedPage { items, ..page },
        raw_items,
    }
}

/// 取空间动态一页并过滤；整页被过滤光且还有下一页时自动续取（最多
/// [`MAX_AUTO_CONTINUE`] 次，同关注动态流）。每次请求现生成风控 token。
///
/// `tokens` 每次请求调用一次，返回这次用的 token。
///
/// # Errors
/// 传输、信封或结构错误。
#[allow(clippy::too_many_arguments)]
pub async fn fetch_space<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    mid: i64,
    offset: String,
    filter: &DynFeedFilter,
    mixin_key: &str,
    wts: i64,
    mut tokens: impl FnMut() -> RiskTokens,
) -> Result<DynFeedRaw, DomainError> {
    let ctx = space_context(ctx.clone(), mid);
    let mut offset = offset;
    let mut continued = 0;
    loop {
        let request = space_request(mid, &offset, &tokens(), mixin_key, wts);
        let body = crate::client::send(transport, &ctx, &request).await?;
        let raw = parse_space(&body)?;
        let (mask, load_next) = filter.keep_mask(&raw.page.items, raw.page.has_more);
        if load_next && continued < MAX_AUTO_CONTINUE {
            continued += 1;
            offset = raw.page.offset.unwrap_or_default();
            continue;
        }
        return Ok(keep(raw, mask));
    }
}

/// 取空间动态搜索一页并过滤。**不**自动续取（基线 `dynSearch` 不看
/// `loadNext`）。
///
/// # Errors
/// 传输、信封或结构错误。
pub async fn fetch_space_search<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    mid: i64,
    page: i64,
    offset: &str,
    keyword: &str,
    filter: &DynFeedFilter,
) -> Result<DynFeedRaw, DomainError> {
    let request = space_search_request(mid, page, offset, keyword);
    let body = crate::client::send(transport, ctx, &request).await?;
    let raw = parse_space_search(&body)?;
    let (mask, _) = filter.keep_mask(&raw.page.items, raw.page.has_more);
    Ok(keep(raw, mask))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use bili_domain::dyn_card::{DynFilterSettings, DynTab};
    use std::sync::Mutex;

    const PORTAL: &str = include_str!("../tests/fixtures/dyn_read/portal.raw.json");
    const PORTAL_EXPECTED: &str = include_str!("../tests/fixtures/dyn_read/portal.expected.json");
    const UPLIST: &str = include_str!("../tests/fixtures/dyn_read/uplist.raw.json");
    const DETAIL: &str = include_str!("../tests/fixtures/dyn_read/detail.raw.json");
    const SPACE: &str = include_str!("../tests/fixtures/dyn_read/space.raw.json");
    const SEARCH: &str = include_str!("../tests/fixtures/dyn_read/space_search.raw.json");

    /// 按顺序吐出脚本里的响应，记下发过的 URL。
    struct Script {
        bodies: Mutex<Vec<String>>,
        urls: Mutex<Vec<String>>,
        headers: Mutex<Vec<Vec<(String, String)>>>,
    }

    impl Script {
        fn new(bodies: &[&str]) -> Self {
            Self {
                bodies: Mutex::new(bodies.iter().map(|b| (*b).to_owned()).collect()),
                urls: Mutex::new(vec![]),
                headers: Mutex::new(vec![]),
            }
        }
    }

    impl HttpTransport for Script {
        async fn get(
            &self,
            request: crate::http::HttpGet,
        ) -> Result<crate::http::HttpResponse, DomainError> {
            self.urls.lock().unwrap().push(request.url);
            self.headers.lock().unwrap().push(request.headers);
            let body = self.bodies.lock().unwrap().remove(0);
            Ok(crate::http::HttpResponse { status: 200, body })
        }

        async fn post(
            &self,
            _request: crate::http::HttpPost,
        ) -> Result<crate::http::HttpResponse, DomainError> {
            Err(DomainError::new(ErrorKind::Protocol, "不该发 POST"))
        }
    }

    fn ctx() -> RequestContext {
        RequestContext {
            base_url: "https://api.example.invalid".to_owned(),
            cookie: None,
            csrf: None,
            headers: vec![
                ("referer".to_owned(), "https://www.bilibili.com".to_owned()),
                (
                    "user-agent".to_owned(),
                    crate::defaults::USER_AGENT.to_owned(),
                ),
            ],
            timeout: std::time::Duration::from_secs(1),
        }
    }

    fn run<F: std::future::Future>(f: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(f)
    }

    fn keys(req: &PreparedRequest) -> Vec<&str> {
        req.query.iter().map(|(k, _)| k.as_str()).collect()
    }

    fn tokens() -> RiskTokens {
        RiskTokens {
            dm_img_str: "AAAA".to_owned(),
            dm_cover_img_str: "BBBB".to_owned(),
        }
    }

    // ---------------------------------------- 横条

    #[test]
    fn portal_golden() {
        let page = parse_portal(PORTAL).unwrap();
        let got = serde_json::to_value(&page).unwrap();
        let want: Value = serde_json::from_str(PORTAL_EXPECTED).unwrap();
        if got != want {
            panic!(
                "解析结果与 golden 不符；实际:\n{}",
                serde_json::to_string_pretty(&got).unwrap()
            );
        }
    }

    #[test]
    fn uplist_parses_list_at_data_root() {
        let page = parse_uplist(UPLIST).unwrap();
        assert_eq!(
            page.up_list.iter().map(|u| u.mid).collect::<Vec<_>>(),
            [20_000_004, 20_000_005]
        );
        assert_eq!(page.has_more, Some(false));
        assert_eq!(page.offset.as_deref(), Some(""));
        assert!(page.live_users.is_empty());
        assert_eq!(page.live_count, None);
    }

    #[test]
    fn up_panel_requests() {
        assert_eq!(keys(&portal_request()), ["up_list_more", "web_location"]);
        let r = uplist_request("o1");
        assert_eq!(r.path, path::UPLIST);
        assert_eq!(r.query[0], ("offset".to_owned(), "o1".to_owned()));
    }

    #[test]
    fn up_panel_default_mode_goes_portal_then_uplist() {
        let t = Script::new(&[PORTAL, UPLIST]);
        let mut cursor = DynUpCursor::new(false);
        let first = run(fetch_up_panel(&t, &ctx(), &mut cursor, 1))
            .unwrap()
            .unwrap();
        assert_eq!(first.live_users.len(), 2);
        assert_eq!(cursor.offset.as_deref(), Some("o-portal"));
        let next = run(fetch_up_panel(&t, &ctx(), &mut cursor, 1))
            .unwrap()
            .unwrap();
        assert_eq!(next.up_list.len(), 2);
        assert!(cursor.end);
        // 到底后不再发请求。
        assert!(
            run(fetch_up_panel(&t, &ctx(), &mut cursor, 1))
                .unwrap()
                .is_none()
        );
        let urls = t.urls.lock().unwrap();
        assert_eq!(urls.len(), 2);
        assert!(urls[0].contains(path::PORTAL));
        assert!(urls[1].contains("/uplist?offset=o-portal"));
    }

    #[test]
    fn up_panel_show_all_mode_pages_followings_and_dedups() {
        let followings = r#"{"code":0,"data":{"total":3,"list":[
            {"mid":20000002,"uname":"UP乙"},
            {"mid":20000009,"uname":"UP壬","face":"f9"}]}}"#;
        let t = Script::new(&[PORTAL, followings]);
        let mut cursor = DynUpCursor::new(true);
        let _ = run(fetch_up_panel(&t, &ctx(), &mut cursor, 777)).unwrap();
        assert_eq!(cursor.offset.as_deref(), Some(""));
        let next = run(fetch_up_panel(&t, &ctx(), &mut cursor, 777))
            .unwrap()
            .unwrap();
        // 20000002 首屏已有，去掉。
        assert_eq!(
            next.up_list.iter().map(|u| u.mid).collect::<Vec<_>>(),
            [20_000_009]
        );
        assert_eq!(cursor.page, 2);
        let urls = t.urls.lock().unwrap();
        assert!(urls[1].contains("/x/relation/followings?vmid=777&pn=1&ps=50"));
        assert!(urls[1].contains("order_type=attention"));
    }

    #[test]
    fn up_panel_failure_keeps_cursor() {
        let t = Script::new(&[r#"{"code":-101,"message":"账号未登录"}"#]);
        let mut cursor = DynUpCursor::new(false);
        let err = run(fetch_up_panel(&t, &ctx(), &mut cursor, 1)).unwrap_err();
        assert_eq!(err.detail(), "账号未登录");
        assert_eq!(cursor, DynUpCursor::new(false));
    }

    // ---------------------------------------- 详情

    #[test]
    fn detail_request_by_id_and_rid() {
        let r = detail_request(&DynDetailKey::Id("9".to_owned()), Some("jct"));
        assert_eq!(r.path, path::DETAIL);
        assert_eq!(
            keys(&r),
            [
                "timezone_offset",
                "id",
                "features",
                "gaia_source",
                "web_location",
                "x-bili-device-req-json",
                "csrf"
            ]
        );
        let r = detail_request(
            &DynDetailKey::Rid {
                rid: "5".to_owned(),
                dyn_type: Some(2),
            },
            None,
        );
        assert_eq!(
            keys(&r),
            [
                "timezone_offset",
                "rid",
                "type",
                "features",
                "gaia_source",
                "web_location",
                "x-bili-device-req-json"
            ]
        );
        assert!(r.query.contains(&("type".to_owned(), "2".to_owned())));
    }

    #[test]
    fn detail_parses_item_and_keeps_raw() {
        let d = parse_detail(DETAIL).unwrap();
        assert_eq!(d.card.id_str.as_deref(), Some("1000000000000000002"));
        assert!(!d.card.opens_as_article());
        let raw: Value = serde_json::from_str(&d.raw).unwrap();
        assert_eq!(parse_card(&raw), d.card);

        let article = parse_detail(
            r#"{"code":0,"data":{"item":{"id_str":"1","basic":{"comment_type":12}}}}"#,
        )
        .unwrap();
        assert!(article.card.opens_as_article());
    }

    #[test]
    fn detail_errors() {
        let err = parse_detail(r#"{"code":0,"data":{}}"#).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Protocol);
        let err = parse_detail(r#"{"code":4101131,"message":"动态不存在"}"#).unwrap_err();
        assert_eq!(err.detail(), "动态不存在");
        assert_eq!(err.code(), Some(4_101_131));
    }

    // ---------------------------------------- 空间动态与搜索

    fn filter() -> DynFeedFilter {
        DynFeedFilter::compile(
            &DynFilterSettings {
                ban_word: "抽奖".to_owned(),
                anti_goods: true,
                temp_banned: vec![],
            },
            DynTab::All,
        )
        .unwrap()
    }

    fn ids(raw: &DynFeedRaw) -> Vec<&str> {
        raw.page
            .items
            .iter()
            .filter_map(|c| c.id_str.as_deref())
            .collect()
    }

    #[test]
    fn space_request_is_signed_with_risk_tokens() {
        let r = space_request(42, "", &tokens(), "mixin", 1_700_000_000);
        assert_eq!(r.path, path::SPACE);
        let k = keys(&r);
        assert_eq!(k.last(), Some(&"w_rid"));
        let mut sorted = k[..k.len() - 1].to_vec();
        sorted.sort_unstable();
        assert_eq!(sorted, k[..k.len() - 1]);
        for key in [
            "offset",
            "host_mid",
            "timezone_offset",
            "features",
            "platform",
            "web_location",
            "dm_img_list",
            "dm_img_str",
            "dm_cover_img_str",
            "dm_img_inter",
            "x-bili-device-req-json",
            "wts",
        ] {
            assert!(k.contains(&key), "缺 {key}");
        }
        // 空 offset 也参与签名。
        assert!(r.query.contains(&("offset".to_owned(), String::new())));
    }

    #[test]
    fn space_headers_replace_page_headers() {
        let c = space_context(ctx(), 42);
        let get = |name: &str| {
            c.headers
                .iter()
                .filter(|(k, _)| k == name)
                .map(|(_, v)| v.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(get("referer"), ["https://space.bilibili.com/42/dynamic"]);
        assert_eq!(get("origin"), ["https://space.bilibili.com"]);
        assert_eq!(get("user-agent"), [crate::defaults::PC_USER_AGENT]);
    }

    #[test]
    fn space_filters_and_maps_risk_code() {
        let raw = parse_space(SPACE).unwrap();
        assert_eq!(raw.page.items.len(), raw.raw_items.len());
        let err = parse_space(r#"{"code":-352,"message":"-352"}"#).unwrap_err();
        assert_eq!(err.detail(), RISK_MESSAGE);
        assert_eq!(err.kind(), ErrorKind::Auth);

        let t = Script::new(&[SPACE]);
        let out = run(fetch_space(
            &t,
            &ctx(),
            42,
            String::new(),
            &filter(),
            "mixin",
            1,
            tokens,
        ))
        .unwrap();
        assert_eq!(
            ids(&out),
            [
                "1000000000000000001",
                "1000000000000000002",
                "1000000000000000006",
                "1000000000000000007"
            ]
        );
        assert_eq!(out.raw_items.len(), 4);
        assert_eq!(out.page.offset.as_deref(), Some("o-space"));
        let headers = t.headers.lock().unwrap();
        assert!(
            headers[0]
                .iter()
                .any(|(k, v)| k == "referer" && v == "https://space.bilibili.com/42/dynamic")
        );
    }

    fn filtered_out_page(offset: &str, has_more: bool) -> String {
        format!(
            r#"{{"code":0,"data":{{"has_more":{has_more},"offset":"{offset}","items":[{{"id_str":"x","type":"DYNAMIC_TYPE_WORD","modules":{{"module_dynamic":{{"desc":{{"text":"抽奖"}}}}}}}}]}}}}"#
        )
    }

    #[test]
    fn space_auto_continues_with_fresh_tokens() {
        let first = filtered_out_page("o1", true);
        let t = Script::new(&[&first, SPACE]);
        let mut calls = 0;
        let out = run(fetch_space(
            &t,
            &ctx(),
            42,
            String::new(),
            &filter(),
            "mixin",
            1,
            || {
                calls += 1;
                tokens()
            },
        ))
        .unwrap();
        assert_eq!(out.page.items.len(), 4);
        assert_eq!(calls, 2);
        let urls = t.urls.lock().unwrap();
        assert!(urls[1].contains("offset=o1"));
    }

    #[test]
    fn space_auto_continue_is_capped() {
        let page = filtered_out_page("o", true);
        let bodies: Vec<&str> = std::iter::repeat_n(page.as_str(), MAX_AUTO_CONTINUE + 1).collect();
        let t = Script::new(&bodies);
        let out = run(fetch_space(
            &t,
            &ctx(),
            42,
            String::new(),
            &filter(),
            "mixin",
            1,
            tokens,
        ))
        .unwrap();
        assert!(out.page.items.is_empty());
        assert_eq!(out.page.has_more, Some(true));
        assert_eq!(t.urls.lock().unwrap().len(), MAX_AUTO_CONTINUE + 1);
    }

    #[test]
    fn space_search_filters_without_auto_continue() {
        let r = space_search_request(42, 2, "", "关键词");
        assert_eq!(
            keys(&r),
            [
                "host_mid",
                "page",
                "offset",
                "keyword",
                "features",
                "web_location"
            ]
        );
        let first = filtered_out_page("o1", true);
        let t = Script::new(&[&first]);
        let out = run(fetch_space_search(&t, &ctx(), 42, 1, "", "抽奖", &filter())).unwrap();
        assert!(out.page.items.is_empty());
        assert_eq!(t.urls.lock().unwrap().len(), 1);

        let t = Script::new(&[SEARCH]);
        let out = run(fetch_space_search(&t, &ctx(), 42, 1, "", "k", &filter())).unwrap();
        assert_eq!(out.page.total, Some(37));
        assert_eq!(out.page.items.len(), 4);
        assert_eq!(out.page.offset.as_deref(), Some("o-search"));
    }
}
