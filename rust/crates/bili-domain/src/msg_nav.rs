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

#[cfg(test)]
mod tests {
    use super::{LikeTap, LikeTapKind, MsgBadge, like_tap, msg_badge};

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
}
