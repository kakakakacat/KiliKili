//! 站内链接路由（基线 `v0.1.0:lib/utils/app_scheme.dart` 的 `PiliScheme`，#647）。
//!
//! 一个入口 [`resolve`]：给一个链接（`bilibili://…`、`http(s)://…`、`//…`、
//! 不带协议的 `www.bilibili.com/…`），返回该去哪儿（[`Route`]）。宿主只按
//! [`LinkTarget`] 开页面、按 [`Route::Web`] / [`Route::External`] 开网页，
//! 判定一律在这里。
//!
//! 与基线的分工：
//! - 基线在路由里直接发请求的两处（`videoPush` 先 `ab2c` 取 cid，`playlist`
//!   取 cid 再进播放列表）不在这里：返回 [`LinkTarget::Video`] /
//!   [`LinkTarget::Playlist`]，取 cid 是宿主开视频页本来就要做的事。
//! - `b23.tv` 短链要联网展开（基线 `UrlUtils.parseRedirectUrl`）：这里返回
//!   [`Route::Expand`]，宿主调 `bili_api::short_link::expand` 拿到跳转地址后
//!   交给 [`resolve_expanded`] 接着判。
//! - 基线的 `off`（替换当前页）与 webview 额外参数是调用处的导航方式，不影响
//!   判定，不进这里。
//!
//! 刻意保持与基线一致的几处「看着松」的规则（改了就和 0.1.0 行为不同）：
//! - 站内域名用「包含」判定（`host.contains('bilibili.com')`），不是后缀；
//! - `t.` / `live.` / `space.` / `search.` / `music.` 子域名同样按「包含」、按
//!   这个顺序判；
//! - 数字 id 一律取路径里第一个「`/` 后跟数字」（基线 `uriDigitRegExp`）。
//!
//! 与基线的差别：路径分段不做百分号解码（基线 `pathSegments` 会解码）。
//! 分段只用来认 `video` / `read` 之类的 ASCII 名字和评论链接里的数字 id，
//! 解码与否结果相同。

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;
use url::Url;

/// 调用处带进来的上下文（基线 `routePush` 的命名参数）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct LinkContext {
    /// 基线 `selfHandle`：认不出的链接不自己开内置网页、不提示「未知路径」，
    /// 交回调用处（[`handle_webview`] 用它判断要不要改走外部浏览器）。
    pub self_handle: bool,
    /// 评论区里点的链接：所在评论区的类型（基线 `businessId`）。
    pub business_id: Option<i64>,
    /// 评论区里点的链接：所在评论区的 oid（基线 `oid`）。只看有没有。
    pub oid: Option<i64>,
}

/// 关注 / 粉丝 / 共同关注列表（`space.bilibili.com/…/relation/{type}`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum RelationKind {
    /// 关注列表（`follow`）。
    Follow,
    /// 粉丝列表（`fans`）。
    Fans,
    /// 我关注的人里也关注了 TA 的（`followed`）。
    Followed,
}

/// 链接认出来要开的应用内页面。
///
/// id 保持基线传给页面的类型：基线当字符串传的（mid、动态 id、cv 号…）这里
/// 也是字符串，基线 `int.parse` 的这里是整数。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum LinkTarget {
    /// `bilibili://root`：返回栈回到首页。
    Root,
    /// 视频。aid / bvid 至少有一个（bvid 保持链接里的大小写，宿主自己规整）。
    Video {
        aid: Option<i64>,
        bvid: Option<String>,
        /// 链接直接给了 cid（`bilibili://video/…?cid=`），不必再查。
        cid: Option<i64>,
        /// 分 P（`?p=`，从 1 起）。
        part: Option<i64>,
        /// 起播位置（毫秒），见 [`video_progress`]。
        progress_ms: Option<i64>,
        /// 定位到的评论（`comment_root_id` / `comment_secondary_id`）。
        root_rpid: Option<i64>,
        second_rpid: Option<i64>,
    },
    /// 番剧 / 影视（基线 `viewPgc`）：季 id 与分集 id 二选一。
    Pgc {
        season_id: Option<String>,
        ep_id: Option<i64>,
        progress_ms: Option<i64>,
    },
    /// 课程（基线 `viewPugv`）。
    Pugv {
        season_id: Option<String>,
        ep_id: Option<i64>,
    },
    /// 个人空间。
    Space { mid: String },
    /// 实名认证信息（`bilibili://space/realname/{mid}`，基线弹框）。
    RealName { mid: String },
    /// 关注 / 粉丝列表。
    Relation { mid: String, kind: RelationKind },
    /// 合集详情（`space.bilibili.com/{mid}/lists/{sid}`）。
    SubDetail { season_id: i64 },
    /// 直播间。
    Live { room_id: i64 },
    /// 动态详情（基线 `pushDynFromId`）：`id` 是动态 id，`rid` 是相簿之类的
    /// 业务 id（`type=2`），二选一。
    Dyn {
        id: Option<String>,
        rid: Option<String>,
        root_rpid: Option<i64>,
        second_rpid: Option<i64>,
    },
    /// 专栏（cv 号，不带 `cv`）。
    Article { cvid: String },
    /// 文集。
    ArticleList { id: String },
    /// 评论详情面板（视频 / 动态以外的评论区，基线 `VideoReplyReplyPanel.toReply`）。
    Comment {
        oid: i64,
        kind: i64,
        root_rpid: i64,
        second_rpid: Option<i64>,
        /// 「查看原内容」的入口链接。
        enter_uri: Option<String>,
    },
    /// 搜索：有关键词进结果页，没有进搜索页。
    Search { keyword: Option<String> },
    /// 收藏夹详情（`medialist` / `music/playlist`）。
    FavDetail { media_id: String },
    /// 播放列表（`m.bilibili.com/playlist/pl{id}?bvid=`）：宿主取到 cid 后按
    /// 播放列表进视频页（基线倒序、连播）。
    Playlist { media_id: String, bvid: String },
    /// 话题。
    Topic { id: String },
    /// 历史记录。
    History,
    /// 我的收藏，`tab` 是基线 `FavTabType` 的名字（认不出宿主按第一个）。
    Favorite { tab: Option<String> },
    /// 直播首页。
    LiveArea,
    /// 排行榜。
    Rank,
    /// 登录页。
    Login,
    /// 离线缓存。
    Download,
    /// 音乐（BGM）详情，`MA` 开头。
    MusicDetail { music_id: String },
    /// 赛事详情。
    Match { cid: String },
    /// 音频（au 号）。
    Audio { oid: i64 },
    /// 部落。
    Bubble { id: String },
    /// 投票弹框。
    Vote {
        vote_id: i64,
        dynamic_id: Option<i64>,
    },
    /// `bilibili://browser/?url=`：内置网页打开 `url`（基线不看「用外部浏览器
    /// 打开」设置）。
    Browser { url: String },
}

/// 一个链接的去向。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Route {
    /// 应用内页面。
    Open(LinkTarget),
    /// 认不出的网页：内置网页打开（基线 `_toWebview`）。
    Web(String),
    /// 交给系统浏览器（「用外部浏览器打开」设置下认不出的链接）。
    External(String),
    /// 认不出的 `bilibili://` 链接：提示这段字。
    Unknown(String),
    /// `b23.tv` 短链：联网展开后交给 [`resolve_expanded`]。
    Expand(Pending),
    /// 认得出是哪类、但缺 id 之类，什么也不做（基线返回 `false`）。
    Ignored,
}

impl Route {
    /// 基线 `routePush` 的返回值：链接被应用内接手了。
    #[must_use]
    pub fn handled(&self) -> bool {
        matches!(self, Self::Open(_))
    }
}

/// 等短链展开的中间态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Pending {
    /// 要展开的短链（`b23.tv`）。
    pub url: String,
    ctx: LinkContext,
    /// [`handle_webview`] 的外部浏览器兜底：展开后认不出，按原链接开外部浏览器。
    external: Option<String>,
}

/// 认链接（基线 `PiliScheme.routePushFromUrl`）。
///
/// `//` 开头补 `https:`，没有协议补 `https://`；解析不了给 [`Route::Ignored`]。
#[must_use]
pub fn resolve(url: &str, ctx: &LinkContext) -> Route {
    let url = normalize(url);
    match Url::parse(&url) {
        Ok(uri) => route(&uri, &url, ctx),
        Err(_) => Route::Ignored,
    }
}

/// 短链展开之后接着判。`location` 是短链的跳转地址（`None`：展开失败）。
///
/// 基线：展开失败按短链原样走网页；展开到非 B 站域名按展开后的地址走网页；
/// 展开到的若又是短链不再展开。
#[must_use]
pub fn resolve_expanded(pending: Pending, location: Option<&str>) -> Route {
    let route = match location.and_then(|l| Url::parse(l).ok().map(|u| (l, u))) {
        Some((raw, uri)) => http(&uri, raw, &pending.ctx, false),
        None => web(&pending.url, &pending.ctx),
    };
    with_external(route, pending.external.as_deref())
}

/// 打开一个网页链接（基线 `PageUtils.handleWebview`）。
///
/// - 开了「用外部浏览器打开」且不是强制内置（`in_app`）：认得出的照样应用内
///   打开，认不出的交给系统浏览器；
/// - 否则按 [`resolve`]，认不出的进内置网页。
#[must_use]
pub fn handle_webview(url: &str, in_app: bool, open_in_browser: bool) -> Route {
    if !in_app && open_in_browser {
        let ctx = LinkContext {
            self_handle: true,
            ..LinkContext::default()
        };
        with_external(resolve(url, &ctx), Some(url))
    } else {
        resolve(url, &LinkContext::default())
    }
}

/// 直接开网页（基线 `PageUtils.inAppWebview`）：按设置选内置网页还是系统浏览器。
#[must_use]
pub fn in_app_webview(url: &str, open_in_browser: bool) -> Route {
    if open_in_browser {
        Route::External(url.to_owned())
    } else {
        Route::Web(url.to_owned())
    }
}

/// 基线 `FavTabType` 的名字，按收藏页标签的顺序。
const FAV_TABS: [&str; 7] = [
    "video", "bangumi", "cinema", "article", "note", "topic", "cheese",
];

/// [`LinkTarget::Favorite`] 的 `tab` 对应收藏页的第几个标签（基线
/// `FavTabType.values.byName(tab).index`，认不出或没给按第一个）。
#[must_use]
pub fn fav_tab_index(tab: Option<&str>) -> usize {
    tab.and_then(|t| FAV_TABS.iter().position(|n| *n == t))
        .unwrap_or(0)
}

fn with_external(route: Route, external: Option<&str>) -> Route {
    let Some(ext) = external else {
        return route;
    };
    match route {
        Route::Open(_) => route,
        Route::Expand(mut p) => {
            p.external = Some(ext.to_owned());
            Route::Expand(p)
        }
        _ => Route::External(ext.to_owned()),
    }
}

fn normalize(url: &str) -> String {
    if url.starts_with("//") {
        format!("https:{url}")
    } else if has_scheme(url) {
        url.to_owned()
    } else {
        format!("https://{url}")
    }
}

/// 基线 `^\S+://`：开头一段非空白字符后跟 `://`。
fn has_scheme(url: &str) -> bool {
    url.find("://")
        .is_some_and(|at| at > 0 && !url[..at].contains(char::is_whitespace))
}

fn web(raw: &str, ctx: &LinkContext) -> Route {
    if ctx.self_handle {
        Route::Ignored
    } else {
        Route::Web(raw.to_owned())
    }
}

fn open(t: LinkTarget) -> Route {
    Route::Open(t)
}

fn unknown(raw: &str, ctx: &LinkContext) -> Route {
    if ctx.self_handle {
        Route::Ignored
    } else {
        Route::Unknown(format!("未知路径:{raw}，请截图反馈给开发者"))
    }
}

// ---------------------------------------------------------------- 小工具

macro_rules! re {
    ($name:ident, $pat:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pat).expect("固定正则"));
    };
}

// `\d` 在 Rust regex 里是 Unicode 数字，基线只认 ASCII，一律写 `[0-9]`。
re!(URI_DIGIT, r"/([0-9]+)");
re!(BV, r"(?i)bv1[0-9a-zA-Z]{9}");
re!(AV, r"(?i)av([0-9]+)");
re!(AV_EXACT, r"(?i)^av([0-9]+)$");
re!(BV_EXACT, r"(?i)^bv1[0-9a-zA-Z]{9}$");
re!(DETAIL_CV, r"(?i)^/detail/cv([0-9]+)");
re!(LISTS, r"lists/([0-9]+)");
re!(RELATION, r"relation/([a-z]+)");
re!(PL, r"(?i)/pl([0-9]+)");
re!(RL, r"(?i)/rl([0-9]+)");
re!(CV, r"(?i)cv([0-9]+)");
re!(ML, r"/ml([0-9]+)");
re!(AU, r"(?i)/au([0-9]+)");
re!(PGC, r"(ep|ss)([0-9]+)");

fn cap<'a>(re: &Regex, s: &'a str) -> Option<&'a str> {
    re.captures(s).and_then(|c| c.get(1)).map(|m| m.as_str())
}

fn uri_digit(s: &str) -> Option<&str> {
    cap(&URI_DIGIT, s)
}

fn bv_in(s: &str) -> Option<String> {
    BV.find(s).map(|m| m.as_str().to_owned())
}

/// 基线 `int.tryParse`。
fn int(s: Option<&str>) -> Option<i64> {
    s.and_then(|s| s.parse().ok())
}

/// 基线 `uri.queryParameters`：同名取最后一个，名字为空的丢掉。
fn query(uri: &Url) -> HashMap<String, String> {
    uri.query_pairs()
        .filter(|(k, _)| !k.is_empty())
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect()
}

/// 基线 `uri.pathSegments`：`/` 与空路径都是零段。
fn segments(path: &str) -> Vec<&str> {
    let p = path.strip_prefix('/').unwrap_or(path);
    if p.is_empty() {
        Vec::new()
    } else {
        p.split('/').collect()
    }
}

/// 基线 `parseCommentId`。
fn comment_ids(q: &HashMap<String, String>) -> (Option<i64>, Option<i64>) {
    (
        int(q.get("comment_root_id").map(String::as_str)),
        int(q.get("comment_secondary_id").map(String::as_str)),
    )
}

/// 基线 `BiliUtils.isDynOrArticle`：评论区类型 11 / 12 / 17 归动态详情。
fn is_dyn_or_article(kind: i64) -> bool {
    matches!(kind, 11 | 12 | 17)
}

/// 起播位置（毫秒，基线 `_videoProgress`）。
///
/// 只看排在前面、出现了的那个参数：`start_progress`（毫秒）；`dm_progress`
/// （弹幕定位，提前 3 秒，与官方客户端一致）；`t`（秒，可带小数）。前面的
/// 参数出现了但不是数字，不再看后面的。
#[must_use]
#[allow(clippy::cast_possible_truncation)] // 基线 `toInt()` 本就截断
pub fn video_progress(q: &HashMap<String, String>) -> Option<i64> {
    if let Some(p) = q.get("start_progress") {
        p.parse().ok()
    } else if let Some(p) = q.get("dm_progress") {
        let p: i64 = p.parse().ok()?;
        Some(if p > 3000 { p - 3000 } else { 0 })
    } else if let Some(t) = q.get("t") {
        let t: f64 = t.parse().ok()?;
        // 基线 `(t * 1000).toInt()` 向零截断；NaN / 无穷基线会抛错，这里当没有。
        t.is_finite().then_some((t * 1000.0) as i64)
    } else {
        None
    }
}

type AvBv = (Option<i64>, Option<String>);

/// 基线 `IdUtils.matchAvorBv`：先找 BV 号，没有再找 av 号。
/// 返回 `None`：两样都没有；`Some(Err)`：av 号超出整数范围（基线抛错）。
fn av_or_bv(s: &str) -> Option<Result<AvBv, ()>> {
    if let Some(bv) = bv_in(s) {
        return Some(Ok((None, Some(bv))));
    }
    let av = cap(&AV, s)?;
    Some(av.parse().map(|a| (Some(a), None)).map_err(|_| ()))
}

fn video(aid: Option<i64>, bvid: Option<String>) -> LinkTarget {
    LinkTarget::Video {
        aid,
        bvid,
        cid: None,
        part: None,
        progress_ms: None,
        root_rpid: None,
        second_rpid: None,
    }
}

/// 基线 `PageUtils.viewPgcFromUri(uri)`（`isPgc` 取默认 true）：整串里第一个
/// `ep{id}` / `ss{id}`，给番剧 / 影视目标；没有就 `None`。稿件详情的
/// `redirect_url` 用它（#867）。
#[must_use]
pub fn pgc_from_uri(uri: &str) -> Option<LinkTarget> {
    pgc_from_path(uri, true, None)
}

/// 基线 `PageUtils.viewPgcFromUri(uri, isPgc: false)`：整串里第一个 `ep{id}` /
/// `ss{id}`，给课程目标（#919，观看记录、稍后再看里的课程）。
#[must_use]
pub fn pugv_from_uri(uri: &str) -> Option<LinkTarget> {
    pgc_from_path(uri, false, None)
}

/// 基线 `PageUtils.viewPgcFromUri`：路径里第一个 `ep{id}` / `ss{id}`。
fn pgc_from_path(path: &str, pgc: bool, progress_ms: Option<i64>) -> Option<LinkTarget> {
    let c = PGC.captures(path)?;
    let id = c.get(2)?.as_str();
    let season = &c[1] == "ss";
    let (season_id, ep_id) = if season {
        (Some(id.to_owned()), None)
    } else {
        (None, Some(id.parse().ok()?))
    };
    Some(if pgc {
        LinkTarget::Pgc {
            season_id,
            ep_id,
            progress_ms,
        }
    } else {
        LinkTarget::Pugv { season_id, ep_id }
    })
}

/// 基线 `_onPushDynDetail`：路径里第一个数字是动态 id；`type=2` 时是业务 id。
fn dyn_detail(uri: &Url) -> Option<LinkTarget> {
    let id = uri_digit(uri.path())?.to_owned();
    let q = query(uri);
    let rid = q.get("type").is_some_and(|t| t == "2");
    let (root_rpid, second_rpid) = comment_ids(&q);
    Some(LinkTarget::Dyn {
        id: (!rid).then(|| id.clone()),
        rid: rid.then_some(id),
        root_rpid,
        second_rpid,
    })
}

// ---------------------------------------------------------------- 主体

fn route(uri: &Url, raw: &str, ctx: &LinkContext) -> Route {
    match uri.scheme() {
        "bilibili" => bilibili(uri, raw, ctx),
        "http" | "https" => http(uri, raw, ctx, true),
        _ => {
            // 其他协议（基线的 app link 兜底）：整个路径就是 av / BV 号。
            let path = uri.path();
            if let Some(a) = cap(&AV_EXACT, path) {
                return match a.parse() {
                    Ok(a) => open(video(Some(a), None)),
                    Err(_) => Route::Ignored,
                };
            }
            if BV_EXACT.is_match(path) {
                return open(video(None, Some(path.to_owned())));
            }
            unknown(raw, ctx)
        }
    }
}

#[allow(clippy::too_many_lines)] // 照基线一个 host 一支，拆开反而不好对照
fn bilibili(uri: &Url, raw: &str, ctx: &LinkContext) -> Route {
    // 非特殊协议的 host 解析器不转小写，基线（`Uri`）会。
    let host = uri.host_str().unwrap_or_default().to_ascii_lowercase();
    let path = uri.path();
    let q = query(uri);
    let found = |t: Option<LinkTarget>| t.map_or(Route::Ignored, open);
    match host.as_str() {
        "root" => open(LinkTarget::Root),
        "pgc" => found(uri_digit(path).and_then(|id| {
            // bilibili://pgc/season/ep/123456
            let ep = path.contains("/ep/");
            Some(LinkTarget::Pgc {
                season_id: (!ep).then(|| id.to_owned()),
                ep_id: if ep { Some(id.parse().ok()?) } else { None },
                progress_ms: video_progress(&q),
            })
        })),
        "space" => found(uri_digit(path).map(|mid| {
            let mid = mid.to_owned();
            if path.starts_with("/realname") {
                LinkTarget::RealName { mid }
            } else {
                LinkTarget::Space { mid }
            }
        })),
        "video" => {
            // bilibili://video/{aid}?dm_progress=…&cid=…
            // bilibili://video/{aid}/?comment_root_id=…&comment_secondary_id=…
            let (root_rpid, second_rpid) = comment_ids(&q);
            let aid = uri_digit(path);
            let bvid = bv_in(path);
            if aid.is_none() && bvid.is_none() {
                return Route::Ignored;
            }
            let Ok(aid) = aid.map(str::parse).transpose() else {
                return Route::Ignored;
            };
            let Ok(cid) = q.get("cid").map(|c| c.parse()).transpose() else {
                return Route::Ignored;
            };
            open(LinkTarget::Video {
                aid,
                bvid,
                cid,
                part: None,
                progress_ms: video_progress(&q),
                root_rpid,
                second_rpid,
            })
        }
        "live" => found(int(uri_digit(path)).map(|room_id| LinkTarget::Live { room_id })),
        "bangumi" => found(
            path.starts_with("/season")
                .then(|| uri_digit(path))
                .flatten()
                .map(|id| LinkTarget::Pgc {
                    season_id: Some(id.to_owned()),
                    ep_id: None,
                    progress_ms: None,
                }),
        ),
        "opus" => found(dyn_detail(uri)),
        "search" => open(LinkTarget::Search {
            keyword: q.get("keyword").cloned(),
        }),
        "article" => found(uri_digit(path).map(|id| LinkTarget::Article {
            cvid: id.to_owned(),
        })),
        "comment" => found(comment(uri, &q)),
        "following" => {
            if let Some(cvid) = cap(&DETAIL_CV, path) {
                return open(LinkTarget::Article {
                    cvid: cvid.to_owned(),
                });
            }
            // 评论区里点的动态链接带了评论定位：按评论区上下文进动态（不看 type=2）。
            let in_reply = ctx.oid.is_some() || ctx.business_id.is_some_and(is_dyn_or_article);
            if in_reply
                && path.starts_with("/detail/")
                && let Some(id) = uri_digit(path)
                && let (Some(root), second) = comment_ids(&q)
            {
                return open(LinkTarget::Dyn {
                    id: Some(id.to_owned()),
                    rid: None,
                    root_rpid: Some(root),
                    second_rpid: second,
                });
            }
            found(dyn_detail(uri))
        }
        "album" => found(uri_digit(path).map(|rid| LinkTarget::Dyn {
            id: None,
            rid: Some(rid.to_owned()),
            root_rpid: None,
            second_rpid: None,
        })),
        "medialist" => found(uri_digit(path).map(|id| LinkTarget::FavDetail {
            media_id: id.to_owned(),
        })),
        "browser" => {
            if ctx.self_handle {
                return Route::Ignored;
            }
            found(
                q.get("url")
                    .map(|url| LinkTarget::Browser { url: url.clone() }),
            )
        }
        "m.bilibili.com" => found(
            q.get("topic_id")
                .map(|id| LinkTarget::Topic { id: id.clone() }),
        ),
        "cheese" => found(uri_digit(path).map(|id| LinkTarget::Pugv {
            season_id: Some(id.to_owned()),
            ep_id: None,
        })),
        "history" => open(LinkTarget::History),
        "main" => found(path.starts_with("/favorite").then(|| LinkTarget::Favorite {
            tab: q.get("tab").cloned(),
        })),
        "livearea" => open(LinkTarget::LiveArea),
        "rank" => open(LinkTarget::Rank),
        "login" => open(LinkTarget::Login),
        "music" => found(
            path.starts_with("/playlist/")
                .then(|| uri_digit(path))
                .flatten()
                .map(|id| LinkTarget::FavDetail {
                    media_id: id.to_owned(),
                }),
        ),
        "download" => open(LinkTarget::Download),
        _ => unknown(raw, ctx),
    }
}

/// `bilibili://comment/{detail|msg_fold}/{type}/{oid}/{root}/?anchor=…&enterUri=…`
fn comment(uri: &Url, q: &HashMap<String, String>) -> Option<LinkTarget> {
    let path = uri.path();
    if !(path.starts_with("/detail/") || path.starts_with("/msg_fold/")) {
        return None;
    }
    // 视频链接的锚点可以丢，仍按合法稿件号正常打开；其它评论区保持原有路由。
    let segs = segments(path);
    let kind: i64 = segs.get(1)?.parse().ok()?;
    let oid = *segs.get(2)?;
    let root = segs.get(3).and_then(|value| value.parse::<i64>().ok());
    let second = int(q.get("anchor").map(String::as_str));
    let enter = q.get("enterUri");
    if is_dyn_or_article(kind) {
        let id = if kind == 17 {
            oid.to_owned()
        } else {
            uri_digit(enter?)?.to_owned()
        };
        return Some(LinkTarget::Dyn {
            id: Some(id),
            rid: None,
            root_rpid: Some(root?),
            second_rpid: second,
        });
    }
    let oid: i64 = oid.parse().ok()?;
    if kind == 1 {
        return Some(LinkTarget::Video {
            aid: Some(oid),
            bvid: None,
            cid: None,
            part: None,
            progress_ms: None,
            root_rpid: root,
            second_rpid: second,
        });
    }
    // 基线还给 11 / 17 补默认入口，但它们上面已归动态详情，实际只剩 16。
    let enter_uri = enter
        .cloned()
        .or_else(|| (kind == 16).then(|| format!("bilibili://following/detail/{oid}")));
    Some(LinkTarget::Comment {
        oid,
        kind,
        root_rpid: root?,
        second_rpid: second,
        enter_uri,
    })
}

const BILIBILI: &str = "bilibili.com";
const B23: &str = "b23.tv";

/// 基线 `_fullPathPush`。`expand`：`b23.tv` 是否返回 [`Route::Expand`]
/// （展开之后再进来就不再展开）。
#[allow(clippy::too_many_lines)] // 同 `bilibili`
fn http(uri: &Url, raw: &str, ctx: &LinkContext, expand: bool) -> Route {
    let host = uri.host_str().unwrap_or_default();
    if expand && host.contains(B23) {
        return Route::Expand(Pending {
            url: raw.to_owned(),
            ctx: ctx.clone(),
            external: None,
        });
    }
    let fallback = || web(raw, ctx);
    if !host.contains(BILIBILI) {
        return fallback();
    }
    let or_web = |t: Option<LinkTarget>| t.map_or_else(fallback, open);
    let path = uri.path();
    let q = query(uri);

    if host.contains("t.bilibili.com") {
        if let Some(t) = dyn_detail(uri) {
            return open(t);
        }
        // t.bilibili.com/vote/h5/index?vote_id={id}#/result
        return or_web(
            path.starts_with("/vote")
                .then(|| int(q.get("vote_id").map(String::as_str)))
                .flatten()
                .map(|vote_id| LinkTarget::Vote {
                    vote_id,
                    dynamic_id: None,
                }),
        );
    }
    if host.contains("live.bilibili.com") {
        return or_web(int(uri_digit(path)).map(|room_id| LinkTarget::Live { room_id }));
    }
    if host.contains("space.bilibili.com") {
        return space(path, &q).unwrap_or_else(fallback);
    }
    if host.contains("search.bilibili.com") {
        return or_web(q.get("keyword").map(|k| LinkTarget::Search {
            keyword: Some(k.clone()),
        }));
    }
    if host.contains("music.bilibili.com") {
        // music.bilibili.com/pc/music-detail?music_id=MA***
        return or_web(
            path.contains("music-detail")
                .then(|| q.get("music_id").filter(|m| m.starts_with("MA")))
                .flatten()
                .map(|m| LinkTarget::MusicDetail {
                    music_id: m.clone(),
                }),
        );
    }

    let segs = segments(path);
    let Some(first) = segs.first() else {
        return fallback();
    };
    let area = if matches!(*first, "mobile" | "h5" | "v") {
        segs.get(1).copied()
    } else {
        Some(*first)
    };
    let (root_rpid, second_rpid) = comment_ids(&q);
    match area {
        Some("note" | "note-app") => or_web(
            q.get("cvid")
                .map(|id| LinkTarget::Article { cvid: id.clone() }),
        ),
        Some("dynamic" | "opus") => or_web(dyn_detail(uri)),
        Some("playlist") => {
            // m.bilibili.com/playlist/pl{media_id}?bvid=BV…&page_type=4
            let media_id = cap(&PL, path);
            let bvid = q.get("bvid").cloned().or_else(|| bv_in(path));
            or_web(bvid.map(|bvid| match media_id {
                Some(m) => LinkTarget::Playlist {
                    media_id: m.to_owned(),
                    bvid,
                },
                None => video(None, Some(bvid)),
            }))
        }
        // www.bilibili.com/bangumi/play/ep{id}?start_progress={ms}
        Some("bangumi") => or_web(pgc_from_path(path, true, video_progress(&q))),
        Some("video") => match av_or_bv(path) {
            Some(Ok((aid, bvid))) => open(LinkTarget::Video {
                aid,
                bvid,
                cid: None,
                part: int(q.get("p").map(String::as_str)),
                progress_ms: video_progress(&q),
                root_rpid,
                second_rpid,
            }),
            Some(Err(())) => Route::Ignored,
            None => fallback(),
        },
        Some("read") => {
            if path.contains("readlist") {
                or_web(cap(&RL, path).map(|id| LinkTarget::ArticleList { id: id.to_owned() }))
            } else {
                or_web(cap(&CV, path).map(|id| LinkTarget::Article {
                    cvid: id.to_owned(),
                }))
            }
        }
        Some("space") => or_web(uri_digit(path).map(|mid| LinkTarget::Space {
            mid: mid.to_owned(),
        })),
        Some("medialist") => or_web(cap(&ML, path).map(|id| LinkTarget::FavDetail {
            media_id: id.to_owned(),
        })),
        Some("topic" | "topic-detail") => or_web(
            q.get("topic_id")
                .map(|id| LinkTarget::Topic { id: id.clone() }),
        ),
        Some("comment") => {
            // www.bilibili.com/h5/comment/sub?oid=…&pageType=…&root=…&comment_secondary_id=…
            let Some(oid) = q.get("oid") else {
                return fallback();
            };
            if !q.contains_key("root") && q.get("pageType").map(String::as_str) != Some("1") {
                return fallback();
            }
            let root_rpid = int(q.get("root").map(String::as_str));
            let dyn_page = q
                .get("pageType")
                .and_then(|t| t.parse().ok())
                .is_some_and(is_dyn_or_article);
            if dyn_page {
                open(LinkTarget::Dyn {
                    id: Some(oid.clone()),
                    rid: None,
                    root_rpid,
                    second_rpid,
                })
            } else {
                match oid.parse() {
                    Ok(aid) => open(LinkTarget::Video {
                        aid: Some(aid),
                        bvid: None,
                        cid: None,
                        part: None,
                        progress_ms: None,
                        root_rpid,
                        second_rpid,
                    }),
                    Err(_) => Route::Ignored,
                }
            }
        }
        Some("match" | "game") => or_web(
            (path.contains("match/data/detail") || path.contains("match/singledata"))
                .then(|| uri_digit(path))
                .flatten()
                .map(|cid| LinkTarget::Match {
                    cid: cid.to_owned(),
                }),
        ),
        // www.bilibili.com/cheese/play/ss{id}
        Some("cheese") => or_web(pgc_from_path(path, false, None)),
        Some("audio") => or_web(int(cap(&AU, path)).map(|oid| LinkTarget::Audio { oid })),
        // www.bilibili.com/bubble/home/{id}、/tribee/home/{id}
        Some("bubble" | "tribee") => {
            or_web(uri_digit(path).map(|id| LinkTarget::Bubble { id: id.to_owned() }))
        }
        Some("vote") => {
            // www.bilibili.com/h5/vote?vote_id=…&dynamic_id=…；缺 vote_id 基线也不开网页。
            match int(q.get("vote_id").map(String::as_str)) {
                Some(vote_id) => open(LinkTarget::Vote {
                    vote_id,
                    dynamic_id: int(q.get("dynamic_id").map(String::as_str)),
                }),
                None => Route::Ignored,
            }
        }
        // 其余：这一段本身是 av / BV 号（`www.bilibili.com/BV…`）就进视频。
        _ => match area.map(av_or_bv) {
            Some(Some(Ok((aid, bvid)))) => open(video(aid, bvid)),
            Some(Some(Err(()))) => Route::Ignored,
            _ => fallback(),
        },
    }
}

/// `space.bilibili.com` 那支。`None`：认不出，走网页。
fn space(path: &str, q: &HashMap<String, String>) -> Option<Route> {
    let to = |mid: &str, kind: Option<&str>| {
        let mid = mid.to_owned();
        let kind = match kind {
            Some("follow") => RelationKind::Follow,
            Some("fans") => RelationKind::Fans,
            Some("followed") => RelationKind::Followed,
            _ => return open(LinkTarget::Space { mid }),
        };
        open(LinkTarget::Relation { mid, kind })
    };
    // space.bilibili.com/h5/follow?mid={mid}&type={type}
    if path.starts_with("/h5/follow")
        && let Some(mid) = q.get("mid")
    {
        return Some(to(mid, q.get("type").map(String::as_str)));
    }
    // space.bilibili.com/{mid}/lists/{sid}、/{mid}/lists?sid={sid}、
    // /{mid}/channel/collectiondetail?sid={sid}
    if let Some(sid) = q
        .get("sid")
        .map(String::as_str)
        .or_else(|| cap(&LISTS, path))
    {
        return Some(match sid.parse() {
            Ok(season_id) => open(LinkTarget::SubDetail { season_id }),
            Err(_) => Route::Ignored,
        });
    }
    // space.bilibili.com/{mid}/relation/{type}
    let mid = uri_digit(path)?;
    Some(to(mid, cap(&RELATION, path)))
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic)]
// 不叫 tests.rs：仓库 .gitignore 的 `test*` 会把它忽略掉。
mod cases;
