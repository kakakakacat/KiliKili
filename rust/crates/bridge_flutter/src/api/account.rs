//! 账号规则的 Dart 导出（#406）。规则本身在 `bili_domain::account`。
//!
//! 全是纯函数、同步调用：Dart 的请求拦截器每个请求都要问一次「用哪个账号」，
//! 不能为此 await。账号与凭据仍由 Dart 存（Hive），这里只做推导。

use bili_domain::account::{self as domain, AccountType, RequestAccount};
use flutter_rust_bridge::frb;

/// 账号槽位，顺序即 Dart `AccountType` 的下标。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountSlot {
    Main,
    Heartbeat,
    Recommend,
    Video,
}

impl From<AccountType> for AccountSlot {
    fn from(t: AccountType) -> Self {
        match t {
            AccountType::Main => Self::Main,
            AccountType::Heartbeat => Self::Heartbeat,
            AccountType::Recommend => Self::Recommend,
            AccountType::Video => Self::Video,
        }
    }
}

impl From<AccountSlot> for AccountType {
    fn from(s: AccountSlot) -> Self {
        match s {
            AccountSlot::Main => Self::Main,
            AccountSlot::Heartbeat => Self::Heartbeat,
            AccountSlot::Recommend => Self::Recommend,
            AccountSlot::Video => Self::Video,
        }
    }
}

/// 走这个槽位的接口（设置页「了解账号模式」列出来给人看）。主账号是兜底，
/// 没有专门的表，返回空。
#[frb(sync)]
#[must_use]
pub fn account_slot_apis(slot: AccountSlot) -> Vec<String> {
    AccountType::from(slot)
        .paths()
        .iter()
        .map(|&p| p.to_owned())
        .collect()
}

/// 给定接口（Dart `Api.*` 原值）该用哪个槽位的账号；`None` 表示固定用未登录
/// 身份（登录流程本身）。
#[frb(sync)]
#[must_use]
pub fn account_slot_for_api(path: String) -> Option<AccountSlot> {
    match domain::request_account(&path) {
        RequestAccount::Anonymous => None,
        RequestAccount::Slot(t) => Some(t.into()),
    }
}

/// 选到的账号未登录时，这个请求是否应直接不发（播放心跳）。
#[frb(sync)]
#[must_use]
pub fn api_rejects_anonymous(path: String) -> bool {
    domain::rejects_anonymous(&path)
}

/// 写观看记录用哪个槽位：「记录观看」未登录时回退到主账号。
#[frb(sync)]
#[must_use]
pub fn history_account_slot(heartbeat_is_login: bool) -> AccountSlot {
    domain::AccountSlots::history_type(heartbeat_is_login).into()
}

/// 由 cookie 推导出的身份。
#[derive(Debug, Clone)]
pub struct AccountIdentityData {
    pub mid: i64,
    /// `bili_jct`；缺它时为空，由调用方决定怎么报错。
    pub csrf: Option<String>,
    /// 已登录账号的 HTTP 请求头（基础头 + `x-bili-mid` + `x-bili-aurora-eid`）。
    pub headers: Vec<(String, String)>,
}

/// 从 bilibili 域的 cookie（name, value）推导 mid / csrf / 账号头；没有
/// `DedeUserID` 或它不是整数时返回空。
#[frb(sync)]
#[must_use]
pub fn account_identity(cookies: Vec<(String, String)>) -> Option<AccountIdentityData> {
    let id = domain::identity_from_cookies(cookies.iter().map(|(n, v)| (n.as_str(), v.as_str())))?;
    Some(AccountIdentityData {
        mid: id.mid,
        // 凭据本来就是 Dart 交进来的，原样还回去。
        csrf: id.csrf.map(bili_domain::redact::Redacted::into_inner),
        headers: id.headers,
    })
}

/// 拼 `Cookie` 头用的一条 cookie；`path` 为空表示没有 Path 属性。
#[derive(Debug, Clone)]
pub struct CookieEntry {
    pub name: String,
    pub value: String,
    pub path: Option<String>,
}

/// 拼 `Cookie` 请求头（无 Path 的在前，其余按 Path 长度降序）。
#[frb(sync)]
#[must_use]
pub fn cookie_header(cookies: Vec<CookieEntry>) -> String {
    let parts: Vec<domain::CookiePart<'_>> = cookies
        .iter()
        .map(|c| domain::CookiePart {
            name: &c.name,
            value: &c.value,
            path: c.path.as_deref(),
        })
        .collect();
    domain::cookie_header(&parts)
}

/// Cookie 登录：丢掉解析不了的片段，其余原样接回。
#[frb(sync)]
#[must_use]
pub fn validate_cookie(cookie: String) -> String {
    domain::validate_cookie(&cookie)
}

/// Cookie 登录：粘贴的整串 cookie → 存进账号的 (name, value)。只取解析得了
/// 的片段，去掉首尾空白，值里的 `=` 原样保留（#409）。
#[frb(sync)]
#[must_use]
pub fn cookie_login_pairs(cookie: String) -> Vec<(String, String)> {
    domain::cookie_login_pairs(&cookie)
}

/// buvid 激活接口的 `payload`（基线 `Request.buvidActive` 里拼的那段 JSON，
/// #408 起拼法在 `bili_api::account_request`，两个宿主共用）。请求本身仍由
/// Dart 发：它要经拦截器挂上被激活的那个账号的 cookie。
#[frb(sync)]
#[must_use]
pub fn buvid_activate_payload() -> String {
    bili_api::account_request::buvid_activate_payload(&mut bili_protocol::risk::SystemEntropy)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn slots_cross_the_bridge_in_dart_index_order() {
        assert_eq!(
            account_slot_for_api("/x/tv/playurl".into()),
            Some(AccountSlot::Video)
        );
        assert_eq!(
            account_slot_for_api("/x/unknown".into()),
            Some(AccountSlot::Main)
        );
        assert_eq!(account_slot_for_api(domain::LOGIN_PATHS[0].into()), None);
        assert_eq!(history_account_slot(false), AccountSlot::Main);
        assert_eq!(history_account_slot(true), AccountSlot::Heartbeat);
        assert!(account_slot_apis(AccountSlot::Main).is_empty());
        assert_eq!(account_slot_apis(AccountSlot::Video).len(), 6);
    }

    #[test]
    fn identity_keeps_csrf_optional() {
        let id = account_identity(vec![("DedeUserID".into(), "42".into())]).unwrap();
        assert_eq!(id.mid, 42);
        assert!(id.csrf.is_none());
        assert_eq!(id.headers.len(), 5);
        assert!(account_identity(vec![]).is_none());
    }
}
