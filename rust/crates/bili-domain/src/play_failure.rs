//! 视频取流失败的分类（#867）。
//!
//! 取流接口（`/x/player/wbi/playurl` 及 PGC 的那几条）失败时，服务端给的
//! `message` 多半是「啥都木有」之类，用户看不懂；以前播放区把「取流（…）失败：
//! remote: code -404: 啥都木有」原样摆出来。这里按业务码与「取流账号是否已
//! 登录」把失败分成几类，宿主按类给可读提示（文案属界面，留在宿主，
//! ADR-011 决策二），原始码与 message 只进日志。
//!
//! 码的来源：基线 `VideoHttp._parseVideoErr`（`-404`、`87008` 两条特判），
//! 加上实测：番剧 / 影视在 UGC 接口上匿名请求返回 `-404`（例如
//! BV1hLCezGEdb，详情的 `redirect_url` 指向 `bangumi/play/ep…`）。
//!
//! 另有一条修 bug 的规则 [`redirect_ep_id`]：详情带 `redirect_url` 的稿件
//! 其实是番剧 / 影视的一集，UGC 接口拿不到流。基线详情页会直接跳到 PGC 页
//! （`ugc/controller.dart` 的 `viewPgcFromUri(redirectUrl, off: true)`）；
//! Slint 的番剧播放页还没迁，先把分集 id 带进取流参数，让
//! `bili_api::client::fetch_play_url` 现成的「UGC 带 ep_id 被拒 → 改按
//! PGC 取」分支接上。

use crate::link_route::{self, LinkTarget};

/// 取流失败的类别。宿主据此决定提示文案、要不要给登录入口。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayFailure {
    /// 很可能要登录才能看：未登录 / 凭据失效（`-101`），或者匿名请求被以
    /// 「不存在 / 无权限」拒绝。宿主给登录入口。
    NeedLogin,
    /// 已登录仍被以「不存在 / 无权限 / 地区限制」拒绝：视频不可播
    /// （已删除、仅限部分地区、需要大会员或购买等）。登录帮不上忙。
    Unavailable,
    /// 充电专属视频（`87008`，基线「当前视频可能是专属视频，可能需包月充电观看」）。
    ChargeOnly,
    /// 其余：网络、风控、协议之类。宿主照旧显示诊断信息，并给重试。
    Other,
}

impl PlayFailure {
    /// 要不要在提示旁给「登录」入口。
    #[must_use]
    pub const fn offers_login(self) -> bool {
        matches!(self, Self::NeedLogin)
    }
}

/// 未登录 / 凭据失效。
const NOT_LOGGED_IN: i64 = -101;
/// 充电专属。
const CHARGE_ONLY: i64 = 87008;
/// 「不存在 / 无权限 / 地区限制」这一族：匿名时多半是要登录，已登录时就是
/// 看不了。`-404` 啥都木有、`-403` 访问权限不足、`-10403` 地区或会员限制。
const DENIED: [i64; 3] = [-404, -403, -10403];

/// 按业务码与取流账号的登录状态分类。
///
/// `code` 是接口信封里的业务码（`DomainError::code`）；没有码（网络失败、
/// HTTP 非 2xx、解析失败）一律 [`PlayFailure::Other`]。`logged_in` 看的是
/// **取流槽位**的账号（AGENTS.md §3），不是主账号。
#[must_use]
pub fn classify(code: Option<i64>, logged_in: bool) -> PlayFailure {
    match code {
        Some(NOT_LOGGED_IN) => PlayFailure::NeedLogin,
        Some(CHARGE_ONLY) => PlayFailure::ChargeOnly,
        Some(c) if DENIED.contains(&c) => {
            if logged_in {
                PlayFailure::Unavailable
            } else {
                PlayFailure::NeedLogin
            }
        }
        _ => PlayFailure::Other,
    }
}

/// 稿件详情的 `redirect_url` 指向番剧 / 影视的某一集时，取那一集的 `ep_id`。
///
/// 解析同基线 `PageUtils.viewPgcFromUri`：整串里第一个 `ep{id}` / `ss{id}`。
/// 只给到季（`ss{id}`）的拿不到分集 id，返回 `None`——取流的 PGC 分支要的是
/// `ep_id`。空串、缺失同样 `None`。
#[must_use]
pub fn redirect_ep_id(redirect_url: Option<&str>) -> Option<i64> {
    let url = redirect_url.filter(|u| !u.is_empty())?;
    match link_route::pgc_from_uri(url)? {
        LinkTarget::Pgc { ep_id, .. } => ep_id,
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anonymous_404_needs_login() {
        // #867：BV1hLCezGEdb 匿名取流 -404「啥都木有」。
        assert_eq!(classify(Some(-404), false), PlayFailure::NeedLogin);
        assert_eq!(classify(Some(-403), false), PlayFailure::NeedLogin);
        assert_eq!(classify(Some(-10403), false), PlayFailure::NeedLogin);
    }

    #[test]
    fn logged_in_denial_is_unavailable() {
        assert_eq!(classify(Some(-404), true), PlayFailure::Unavailable);
        assert_eq!(classify(Some(-403), true), PlayFailure::Unavailable);
        assert_eq!(classify(Some(-10403), true), PlayFailure::Unavailable);
    }

    #[test]
    fn not_logged_in_code_always_needs_login() {
        // 已登录却收到 -101：凭据失效，重新登录才有用。
        assert_eq!(classify(Some(-101), false), PlayFailure::NeedLogin);
        assert_eq!(classify(Some(-101), true), PlayFailure::NeedLogin);
    }

    #[test]
    fn charge_only_is_its_own_kind() {
        assert_eq!(classify(Some(87008), false), PlayFailure::ChargeOnly);
        assert_eq!(classify(Some(87008), true), PlayFailure::ChargeOnly);
    }

    #[test]
    fn unknown_or_missing_code_is_other() {
        assert_eq!(classify(None, false), PlayFailure::Other);
        assert_eq!(classify(None, true), PlayFailure::Other);
        assert_eq!(classify(Some(-352), false), PlayFailure::Other);
        assert_eq!(classify(Some(-412), true), PlayFailure::Other);
        assert_eq!(classify(Some(0), false), PlayFailure::Other);
    }

    #[test]
    fn only_need_login_offers_login() {
        assert!(PlayFailure::NeedLogin.offers_login());
        assert!(!PlayFailure::Unavailable.offers_login());
        assert!(!PlayFailure::ChargeOnly.offers_login());
        assert!(!PlayFailure::Other.offers_login());
    }

    #[test]
    fn redirect_to_episode_gives_ep_id() {
        // BV1hLCezGEdb 的详情（2026-12-14 匿名实测）。
        assert_eq!(
            redirect_ep_id(Some("https://www.bilibili.com/bangumi/play/ep8380256")),
            Some(8_380_256)
        );
        assert_eq!(
            redirect_ep_id(Some(
                "https://www.bilibili.com/bangumi/play/ep733316?start_progress=90000"
            )),
            Some(733_316)
        );
    }

    #[test]
    fn redirect_without_episode_gives_none() {
        assert_eq!(
            redirect_ep_id(Some("https://www.bilibili.com/bangumi/play/ss39708")),
            None
        );
        assert_eq!(redirect_ep_id(Some("")), None);
        assert_eq!(redirect_ep_id(None), None);
        assert_eq!(
            redirect_ep_id(Some("https://www.bilibili.com/video/BV1xx411c7mD")),
            None
        );
    }
}
