//! 消息中心「点开去哪」与入口红点的规则（issue #551）。
//!
//! 基线把这三条写在 Flutter 的页面与控制器里：
//!
//! - 系统通知正文里哪几段是链接、各自去哪（`sys_msg/view.dart` 的正则）。
//!   切段要用到 av↔BV 换算，那在 `bili_protocol::bvid`，而本 crate 不依赖
//!   协议层，所以**切段本身在 `bili_api::msg_text`**，这里只放实体；
//! - 「收到的赞」点一条去哪（`like_me/view.dart` 的 `onTap`）；
//! - 消息入口红点的文字（`main/controller.dart` 的 `queryUnreadMsg`）。
//!
//! 换掉宿主时这三条都得原样存在，按 AGENTS.md §2 下沉到这里。Flutter 已冻结
//! （#582），冻结的 `lib/` 不改接；调用方是 Slint 的消息页（#553、#555）。
//! #554 又加了消息 feed 条目「点开去哪」（[`uri_target`]，基线 scheme 路由的子集）。

use serde::Serialize;

// ------------------------------------------------------ 系统通知正文

/// 系统通知正文里一段链接点开去哪。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum SysMsgLink {
    /// 走应用内 scheme 路由（`#{文字}{链接}` 与裸的 http / www 链接）。
    Url(String),
    /// 视频页。`【av号】` 与 `【BV号】` 都换算好两种 id。
    Video { aid: i64, bvid: String },
    /// 动态详情，`（动态 id）`。
    Dynamic(String),
}

/// 系统通知正文的一段：`link` 为空就是普通文字。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SysMsgSegment {
    pub text: String,
    pub link: Option<SysMsgLink>,
}

impl SysMsgSegment {
    #[must_use]
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            link: None,
        }
    }

    #[must_use]
    pub fn link(text: impl Into<String>, link: SysMsgLink) -> Self {
        Self {
            text: text.into(),
            link: Some(link),
        }
    }
}

// ------------------------------------------------------ 收到的赞

/// 点一条「收到的赞」之后做什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum LikeTapKind {
    /// 多人点赞：进点赞详情页（`msgLikeDetail`），`uri` 有效时一并带上。
    Detail,
    /// 单人点赞：按 `uri` 直接跳。
    Open,
    /// 单人点赞且 `uri` 无效：点了没反应。
    None,
}

/// [`like_tap`] 的结果。`uri` 只在有效时给出。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LikeTap {
    pub kind: LikeTapKind,
    pub uri: Option<String>,
}

/// 「收到的赞」点一条去哪。
///
/// 基线：`native_uri` 为空或以 `?` 开头视为无效；`counts > 1` 一律进详情
/// （无效的 `uri` 不带过去），否则有效才跳。基线对 `counts` 做了非空断言，
/// 缺 `counts` 会抛异常；这里按「不是多人」处理。
#[must_use]
pub fn like_tap(counts: Option<i64>, native_uri: Option<&str>) -> LikeTap {
    let uri = native_uri
        .filter(|u| !u.is_empty() && !u.starts_with('?'))
        .map(str::to_owned);
    let kind = if counts.is_some_and(|c| c > 1) {
        LikeTapKind::Detail
    } else if uri.is_some() {
        LikeTapKind::Open
    } else {
        LikeTapKind::None
    };
    LikeTap { kind, uri }
}

// ------------------------------------------------------ 入口红点

/// 消息入口红点这一轮怎么变。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MsgBadge {
    /// 有一项查询失败：保留上次成功的数字，不改。
    pub keep: bool,
    /// 要显示的文字；`None` 是不显示红点。`keep` 为真时无意义。
    pub text: Option<String>,
}

/// 把私信未读与消息中心未读（各自已按勾选集算好）合成入口红点。
///
/// `None` 表示这一项查询失败。基线 `queryUnreadMsg`：任一失败保留上次值
/// （失败不能冒充「全部已读」）；合计为 0 不显示，大于 99 显示 `99+`。
#[must_use]
pub fn msg_badge(parts: &[Option<i64>]) -> MsgBadge {
    let mut sum: i64 = 0;
    for part in parts {
        let Some(n) = part else {
            return MsgBadge {
                keep: true,
                text: None,
            };
        };
        sum = sum.saturating_add(*n);
    }
    let text = match sum {
        0 => None,
        n if n > 99 => Some("99+".to_owned()),
        n => Some(n.to_string()),
    };
    MsgBadge { keep: false, text }
}

// ------------------------------------------------------ 条目点开去哪

/// 消息 feed 里一条的 `native_uri` 点开去哪（基线 `PiliScheme.routePushFromUrl`
/// 的子集，#554）。
///
/// 基线的 scheme 路由很大，这里只收消息中心（回复我的 / @我 / 收到的赞）
/// 下发的链接会走到的那几支；其余 `bilibili://` 的 host 归
/// [`UriTarget::Unsupported`]，由宿主提示。评论定位（`root` / `second`）照
/// 基线解析出来，宿主还不支持定位时只打开所在页面。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum UriTarget {
    /// 视频页。`aid` 与 `bvid` 至少有一个。
    Video {
        aid: Option<i64>,
        bvid: Option<String>,
        root: Option<i64>,
        second: Option<i64>,
    },
    /// 按动态 id 打开动态详情（图文由宿主取回后转图文页）。
    Dynamic {
        id: String,
        root: Option<i64>,
        second: Option<i64>,
    },
    /// 按评论区 oid（`rid` + `type = 2`）取动态详情。
    DynamicRid(String),
    /// 专栏（`cv` 号）。
    Article(String),
    /// 个人空间。
    Space(i64),
    /// 直播间。
    Live(i64),
    /// 视频 / 动态以外的评论区的楼中楼（基线 `VideoReplyReplyPanel.toReply`）。
    Comment {
        business_id: i64,
        oid: i64,
        root: i64,
        second: Option<i64>,
    },
    /// 网页链接：交给宿主的网页链接路由（基线 `_fullPathPush`）。
    Web(String),
    /// 基线认得、这里没有映射的去处（番剧、搜索等），宿主提示。
    Unsupported(String),
    /// 基线什么都不做（链接无效、缺 id）。
    None,
}

/// 见 [`UriTarget`]。`business_id` / `oid` 是条目自带的评论区类型与 id
/// （「回复我的」才有），只影响 `bilibili://following` 是否按评论定位。
#[must_use]
pub fn uri_target(url: &str, business_id: Option<i64>, oid: Option<i64>) -> UriTarget {
    let url = if let Some(rest) = url.strip_prefix("//") {
        format!("https://{rest}")
    } else if has_scheme(url) {
        url.to_owned()
    } else {
        format!("https://{url}")
    };
    let Some((scheme, rest)) = url.split_once("://") else {
        return UriTarget::None;
    };
    match scheme.to_ascii_lowercase().as_str() {
        "bilibili" => bilibili_target(rest, business_id, oid),
        "http" | "https" => UriTarget::Web(url),
        _ => UriTarget::Unsupported(url),
    }
}

/// 网页直播间链接的房间号（基线 `PiliScheme._fullPathPush` 的
/// `live.bilibili.com` 分支）：主机名含 `live.bilibili.com` 时取路径里第一段
/// `/数字`；不是直播间链接返回 `None`，宿主按普通网页链接处理。
#[must_use]
pub fn web_live_room(url: &str) -> Option<i64> {
    let url = url.trim();
    let rest = if let Some(rest) = url.strip_prefix("//") {
        rest
    } else {
        let (scheme, rest) = url.split_once("://")?;
        if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
            return None;
        }
        rest
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = host.split_once(':').map_or(host, |(h, _)| h);
    if !host.to_ascii_lowercase().contains("live.bilibili.com") {
        return None;
    }
    let after = &rest[end..];
    let path_end = after.find(['?', '#']).unwrap_or(after.len());
    first_digits(&after[..path_end])?.parse().ok()
}

/// 基线 `_prefixRegex`：`^\S+://`。
fn has_scheme(url: &str) -> bool {
    url.find("://")
        .is_some_and(|i| i > 0 && !url[..i].chars().any(char::is_whitespace))
}

/// 基线 `BiliUtils.isDynOrArticle`。
fn is_dyn_or_article(kind: Option<i64>) -> bool {
    matches!(kind, Some(11 | 12 | 17))
}

fn bilibili_target(rest: &str, business_id: Option<i64>, oid: Option<i64>) -> UriTarget {
    let (before_hash, _) = rest.split_once('#').unwrap_or((rest, ""));
    let (head, query) = before_hash.split_once('?').unwrap_or((before_hash, ""));
    let (host, path) = match head.find('/') {
        Some(i) => (&head[..i], &head[i..]),
        None => (head, ""),
    };
    let query = parse_query(query);
    let param = |k: &str| {
        query
            .iter()
            .find(|(key, _)| key == k)
            .map(|(_, v)| v.as_str())
    };
    // 基线 `parseCommentId`。
    let root = param("comment_root_id").and_then(|v| v.parse().ok());
    let second = param("comment_secondary_id").and_then(|v| v.parse().ok());
    let digits = first_digits(path);
    match host.to_ascii_lowercase().as_str() {
        "space" => match digits.and_then(|d| d.parse().ok()) {
            Some(_) if path.starts_with("/realname") => {
                UriTarget::Unsupported(format!("bilibili://{rest}"))
            }
            Some(mid) => UriTarget::Space(mid),
            None => UriTarget::None,
        },
        "video" => {
            let aid = digits.and_then(|d| d.parse().ok());
            let bvid = find_bvid(path);
            if aid.is_none() && bvid.is_none() {
                return UriTarget::None;
            }
            UriTarget::Video {
                aid,
                bvid,
                root,
                second,
            }
        }
        "live" => digits
            .and_then(|d| d.parse().ok())
            .map_or(UriTarget::None, UriTarget::Live),
        "opus" => dyn_detail(digits, param("type"), root, second),
        "article" => digits.map_or(UriTarget::None, |d| UriTarget::Article(d.to_owned())),
        "comment" => comment_target(path, param("anchor"), param("enterUri")),
        "following" => {
            if let Some(cv) = cv_id(path) {
                return UriTarget::Article(cv.to_owned());
            }
            if (oid.is_some() || is_dyn_or_article(business_id))
                && path.starts_with("/detail/")
                && let (Some(id), Some(_)) = (digits, root)
            {
                return UriTarget::Dynamic {
                    id: id.to_owned(),
                    root,
                    second,
                };
            }
            dyn_detail(digits, param("type"), root, second)
        }
        "album" => digits.map_or(UriTarget::None, |d| UriTarget::DynamicRid(d.to_owned())),
        _ => UriTarget::Unsupported(format!("bilibili://{rest}")),
    }
}

/// 基线 `_onPushDynDetail`：`type=2` 时数字是评论区 oid。
fn dyn_detail(
    digits: Option<&str>,
    kind: Option<&str>,
    root: Option<i64>,
    second: Option<i64>,
) -> UriTarget {
    match digits {
        Some(d) if kind == Some("2") => UriTarget::DynamicRid(d.to_owned()),
        Some(d) => UriTarget::Dynamic {
            id: d.to_owned(),
            root,
            second,
        },
        None => UriTarget::None,
    }
}

/// `bilibili://comment/detail|msg_fold/{type}/{oid}/{root}/?anchor=..&enterUri=..`。
fn comment_target(path: &str, anchor: Option<&str>, enter_uri: Option<&str>) -> UriTarget {
    if !(path.starts_with("/detail/") || path.starts_with("/msg_fold/")) {
        return UriTarget::None;
    }
    let segs: Vec<&str> = path[1..].split('/').collect();
    // 基线 `int.parse` 失败抛异常、整体返回 false。
    let (Some(kind), Some(oid), Some(root)) = (
        segs.get(1).and_then(|v| v.parse::<i64>().ok()),
        segs.get(2).copied(),
        segs.get(3).and_then(|v| v.parse::<i64>().ok()),
    ) else {
        return UriTarget::None;
    };
    let second = anchor.and_then(|v| v.parse().ok());
    if is_dyn_or_article(Some(kind)) {
        let id = if kind == 17 {
            Some(oid)
        } else {
            enter_uri.and_then(first_digits)
        };
        return id.map_or(UriTarget::None, |id| UriTarget::Dynamic {
            id: id.to_owned(),
            root: Some(root),
            second,
        });
    }
    let Ok(oid) = oid.parse::<i64>() else {
        return UriTarget::None;
    };
    if kind == 1 {
        return UriTarget::Video {
            aid: Some(oid),
            bvid: None,
            root: Some(root),
            second,
        };
    }
    UriTarget::Comment {
        business_id: kind,
        oid,
        root,
        second,
    }
}

/// 基线 `uriDigitRegExp`（`/(\d+)`）的第一处匹配。
fn first_digits(s: &str) -> Option<&str> {
    let bytes = s.as_bytes();
    (0..bytes.len()).find_map(|i| {
        if bytes[i] != b'/' {
            return None;
        }
        let start = i + 1;
        let len = bytes[start..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        (len > 0).then(|| &s[start..start + len])
    })
}

/// 基线 `IdUtils.bvRegex`（`bv1[0-9a-zA-Z]{9}`，不分大小写）的第一处匹配。
fn find_bvid(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    (0..bytes.len().saturating_sub(11)).find_map(|i| {
        let w = &bytes[i..i + 12];
        (w[..3].eq_ignore_ascii_case(b"bv1") && w[3..].iter().all(u8::is_ascii_alphanumeric))
            .then(|| s[i..i + 12].to_owned())
    })
}

/// `^/detail/cv(\d+)`，不分大小写。
fn cv_id(path: &str) -> Option<&str> {
    let rest = path.strip_prefix("/detail/")?;
    if !rest.get(..2)?.eq_ignore_ascii_case("cv") {
        return None;
    }
    let len = rest[2..].bytes().take_while(u8::is_ascii_digit).count();
    (len > 0).then(|| &rest[2..2 + len])
}

/// 查询串按 `&` / `=` 切开并解码（同 Dart `Uri.queryParameters`：`+` 是空格）。
fn parse_query(query: &str) -> Vec<(String, String)> {
    query
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (percent_decode(k), percent_decode(v))
        })
        .collect()
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len()
                && bytes[i + 1].is_ascii_hexdigit()
                && bytes[i + 2].is_ascii_hexdigit() =>
            {
                out.push(hex(bytes[i + 1]) << 4 | hex(bytes[i + 2]));
                i += 2;
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(b: u8) -> u8 {
    match b {
        b'0'..=b'9' => b - b'0',
        b'a'..=b'f' => b - b'a' + 10,
        _ => b - b'A' + 10,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        LikeTap, LikeTapKind, MsgBadge, UriTarget, like_tap, msg_badge, uri_target, web_live_room,
    };

    #[test]
    fn web_live_room_takes_the_first_number_on_live_hosts() {
        assert_eq!(
            web_live_room("https://live.bilibili.com/123?from=x"),
            Some(123)
        );
        assert_eq!(web_live_room("http://live.bilibili.com/h5/456"), Some(456));
        assert_eq!(web_live_room("//live.bilibili.com/789"), Some(789));
        assert_eq!(web_live_room("HTTPS://Live.Bilibili.com:443/9"), Some(9));
        // 不是直播间主机、没有数字、不是网页链接。
        assert_eq!(web_live_room("https://space.bilibili.com/1"), None);
        assert_eq!(web_live_room("https://live.bilibili.com/p/eden"), None);
        assert_eq!(web_live_room("https://live.bilibili.com/?id=1"), None);
        assert_eq!(web_live_room("bilibili://live/1"), None);
    }

    fn tap(kind: LikeTapKind, uri: Option<&str>) -> LikeTap {
        LikeTap {
            kind,
            uri: uri.map(str::to_owned),
        }
    }

    #[test]
    fn like_tap_follows_the_baseline_branches() {
        let uri = "bilibili://video/1";
        assert_eq!(
            like_tap(Some(3), Some(uri)),
            tap(LikeTapKind::Detail, Some(uri))
        );
        // 多人点赞时无效的 uri 不带进详情页，但仍进详情。
        assert_eq!(
            like_tap(Some(2), Some("?a=1")),
            tap(LikeTapKind::Detail, None)
        );
        assert_eq!(like_tap(Some(2), None), tap(LikeTapKind::Detail, None));
        assert_eq!(
            like_tap(Some(1), Some(uri)),
            tap(LikeTapKind::Open, Some(uri))
        );
        for bad in [None, Some(""), Some("?x")] {
            assert_eq!(like_tap(Some(1), bad), tap(LikeTapKind::None, None));
        }
        assert_eq!(like_tap(None, Some(uri)), tap(LikeTapKind::Open, Some(uri)));
    }

    fn shown(text: Option<&str>) -> MsgBadge {
        MsgBadge {
            keep: false,
            text: text.map(str::to_owned),
        }
    }

    #[test]
    fn badge_sums_and_caps_at_99() {
        assert_eq!(msg_badge(&[Some(0), Some(0)]), shown(None));
        assert_eq!(msg_badge(&[Some(3), Some(4)]), shown(Some("7")));
        assert_eq!(msg_badge(&[Some(99), Some(0)]), shown(Some("99")));
        assert_eq!(msg_badge(&[Some(60), Some(40)]), shown(Some("99+")));
        assert_eq!(msg_badge(&[]), shown(None));
    }

    #[test]
    fn any_failure_keeps_the_last_value() {
        for parts in [[None, Some(5)], [Some(5), None], [None, None]] {
            assert!(msg_badge(&parts).keep);
        }
    }

    #[test]
    fn uri_target_video_and_comment_ids() {
        assert_eq!(
            uri_target(
                "bilibili://video/170001?comment_root_id=11&comment_secondary_id=x",
                Some(1),
                Some(170_001)
            ),
            UriTarget::Video {
                aid: Some(170_001),
                bvid: None,
                root: Some(11),
                second: None,
            }
        );
        assert_eq!(
            uri_target("bilibili://video/BV1xx411c7mD", None, None),
            UriTarget::Video {
                aid: None,
                bvid: Some("BV1xx411c7mD".into()),
                root: None,
                second: None,
            }
        );
        assert_eq!(uri_target("bilibili://video/", None, None), UriTarget::None);
    }

    #[test]
    fn uri_target_comment_branches() {
        assert_eq!(
            uri_target(
                "bilibili://comment/detail/17/8327/2386/?anchor=2387&enterUri=x",
                None,
                None
            ),
            UriTarget::Dynamic {
                id: "8327".into(),
                root: Some(2386),
                second: Some(2387),
            }
        );
        // 类型 11：动态 id 取 enterUri 里的数字（编码过也认）。
        assert_eq!(
            uri_target(
                "bilibili://comment/msg_fold/11/22/33/?enterUri=bilibili%3A%2F%2Ffollowing%2Fdetail%2F44",
                None,
                None
            ),
            UriTarget::Dynamic {
                id: "44".into(),
                root: Some(33),
                second: None,
            }
        );
        assert_eq!(
            uri_target("bilibili://comment/msg_fold/11/22/33/", None, None),
            UriTarget::None
        );
        assert_eq!(
            uri_target("bilibili://comment/msg_fold/1/22/33/", None, None),
            UriTarget::Video {
                aid: Some(22),
                bvid: None,
                root: Some(33),
                second: None,
            }
        );
        assert_eq!(
            uri_target("bilibili://comment/detail/14/22/33", None, None),
            UriTarget::Comment {
                business_id: 14,
                oid: 22,
                root: 33,
                second: None,
            }
        );
        assert_eq!(
            uri_target("bilibili://comment/detail/x/22/33", None, None),
            UriTarget::None
        );
    }

    #[test]
    fn uri_target_following_opus_and_others() {
        assert_eq!(
            uri_target("bilibili://following/detail/cv123", None, None),
            UriTarget::Article("123".into())
        );
        let dyn_at = |root| UriTarget::Dynamic {
            id: "99".into(),
            root,
            second: None,
        };
        assert_eq!(
            uri_target(
                "bilibili://following/detail/99?comment_root_id=5",
                Some(17),
                None
            ),
            dyn_at(Some(5))
        );
        assert_eq!(
            uri_target("bilibili://following/detail/99", None, None),
            dyn_at(None)
        );
        assert_eq!(
            uri_target("bilibili://opus/detail/99?type=2", None, None),
            UriTarget::DynamicRid("99".into())
        );
        assert_eq!(
            uri_target("bilibili://space/42", None, None),
            UriTarget::Space(42)
        );
        assert_eq!(
            uri_target("bilibili://live/7", None, None),
            UriTarget::Live(7)
        );
        assert_eq!(
            uri_target("bilibili://article/40679479?jump_opus=1", None, None),
            UriTarget::Article("40679479".into())
        );
        assert!(matches!(
            uri_target("bilibili://pgc/season/ep/1", None, None),
            UriTarget::Unsupported(_)
        ));
        assert_eq!(
            uri_target("//www.bilibili.com/video/BV1xx411c7mD", None, None),
            UriTarget::Web("https://www.bilibili.com/video/BV1xx411c7mD".into())
        );
        assert_eq!(
            uri_target("www.bilibili.com/read/cv1", None, None),
            UriTarget::Web("https://www.bilibili.com/read/cv1".into())
        );
    }
}
