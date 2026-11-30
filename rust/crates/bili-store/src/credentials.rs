//! 凭据的内存模型与磁盘格式。
//!
//! 磁盘格式（`schema_version` 1）：
//!
//! ```json
//! {
//!   "schema_version": 1,
//!   "anonymous": { "buvid3": "…", "buvid4": "…", "device_buvid": "XY…" },
//!   "accounts": [
//!     { "cookies": [["DedeUserID", "1"], ["SESSDATA", "…"]],
//!       "access_key": "…", "refresh": "…", "buvid": "XY…", "types": [0, 2] }
//!   ]
//! }
//! ```
//!
//! - cookie 存成 `[name, value]` 数组而不是对象，写入顺序原样保留。
//! - `types` 是 `AccountType` 的存储下标（与 Hive 的 `AccountTypeAdapter` 一致）。
//! - 读的时候**严格**：下标越界、cookie 推不出 mid、同一 mid 出现两次都算坏
//!   文件。这些只可能来自手改或写坏，正常写出的文件不会有；宽松地跳过会让
//!   下一次保存把剩下的那部分悄悄丢掉。
//! - 版本比 [`SCHEMA_VERSION`] 新的文件不读（不猜新字段的含义），交给
//!   [`crate::file`] 留底。

use std::collections::BTreeSet;

use bili_domain::account::{Account, AccountSlots, AccountType};
use bili_domain::redact::Redacted;
use serde::{Deserialize, Serialize};

/// 当前写出的格式版本。改格式时加一，并在 [`from_json`] 里保留旧版本的读法。
pub const SCHEMA_VERSION: u32 = 1;

/// 未登录身份的设备标识。
///
/// - `buvid3` / `buvid4`：网页端 `/x/frontend/finger/spi` 给的匿名 cookie
///   （基线 `AnonymousAccount._getBuvid`；基线只放在内存的 cookie jar 里，
///   每次启动重取，这里起持久化）。
/// - `device_buvid`：App 端接口的 `buvid` 头（基线 `Pref.buvid`，规则在
///   `bili_api::defaults::app_buvid`），换一次等于换一台设备。
///
/// 三者都属于 `redact::CREDENTIAL_KEYS` 里的 `buvid` 一类，不进日志；排查
/// 时用 [`fingerprint`] 对比前后是否同一个值。
#[derive(Clone, Default, PartialEq, Eq)]
pub struct AnonymousIds {
    pub buvid3: Option<Redacted<String>>,
    pub buvid4: Option<Redacted<String>>,
    pub device_buvid: Option<Redacted<String>>,
}

impl std::fmt::Debug for AnonymousIds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let fp = |v: &Option<Redacted<String>>| v.as_ref().map(|v| fingerprint(v.expose()));
        f.debug_struct("AnonymousIds")
            .field("buvid3", &fp(&self.buvid3))
            .field("buvid4", &fp(&self.buvid4))
            .field("device_buvid", &fp(&self.device_buvid))
            .finish()
    }
}

/// 存下来的全部凭据：账号列表（各自记着占哪些槽位）与匿名身份。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Credentials {
    pub accounts: Vec<Account>,
    pub anonymous: AnonymousIds,
}

impl Credentials {
    /// 四个槽位当前各指向谁（由账号身上的 `types` 还原）。
    #[must_use]
    pub fn slots(&self) -> AccountSlots {
        AccountSlots::from_accounts(&self.accounts)
    }
}

/// 值的短指纹，只用于日志里比对「是不是同一个值」，不可逆推原值。
///
/// FNV-1a 64 位取前 8 位十六进制：跨进程、跨版本稳定（不用 std 的
/// `DefaultHasher`，它不保证跨版本一致）。
#[must_use]
pub fn fingerprint(value: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in value.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{:08x}", h >> 32)
}

/// 读磁盘格式失败的原因。
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum FormatError {
    #[error("不是合法的 JSON：{0}")]
    Json(String),
    #[error("格式版本 {found} 比本程序支持的 {supported} 新")]
    TooNew { found: u32, supported: u32 },
    #[error("第 {index} 个账号：{reason}")]
    Account { index: usize, reason: String },
}

#[derive(Serialize, Deserialize)]
struct FileRepr {
    schema_version: u32,
    #[serde(default)]
    anonymous: AnonymousRepr,
    #[serde(default)]
    accounts: Vec<AccountRepr>,
}

#[derive(Serialize, Deserialize, Default)]
struct AnonymousRepr {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    buvid3: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    buvid4: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    device_buvid: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct AccountRepr {
    cookies: Vec<(String, String)>,
    #[serde(default)]
    access_key: Option<String>,
    #[serde(default)]
    refresh: Option<String>,
    #[serde(default)]
    buvid: Option<String>,
    #[serde(default)]
    types: Vec<usize>,
}

/// 序列化成磁盘格式。**输出里是明文凭据**，只该交给 [`crate::file`] 落盘。
#[must_use]
pub fn to_json(creds: &Credentials) -> String {
    let expose = |v: &Option<Redacted<String>>| v.as_ref().map(|v| v.expose().clone());
    let repr = FileRepr {
        schema_version: SCHEMA_VERSION,
        anonymous: AnonymousRepr {
            buvid3: expose(&creds.anonymous.buvid3),
            buvid4: expose(&creds.anonymous.buvid4),
            device_buvid: expose(&creds.anonymous.device_buvid),
        },
        accounts: creds
            .accounts
            .iter()
            .map(|a| AccountRepr {
                cookies: a
                    .cookies()
                    .map(|(n, v)| (n.to_owned(), v.to_owned()))
                    .collect(),
                access_key: expose(&a.access_key),
                refresh: expose(&a.refresh),
                buvid: a.buvid.clone(),
                types: a.types.iter().map(|t| t.index()).collect(),
            })
            .collect(),
    };
    // 只有 String / 整数 / 数组，序列化不会失败；万一失败宁可写出空对象
    // 让下次读时走「坏文件留底」，也不 panic。
    serde_json::to_string_pretty(&repr).unwrap_or_default()
}

/// 从磁盘格式读回。规则见模块文档。
pub fn from_json(text: &str) -> Result<Credentials, FormatError> {
    // 先只看版本号：新版本的文件可能整体结构都变了。
    #[derive(Deserialize)]
    struct Version {
        schema_version: u32,
    }
    let version: Version =
        serde_json::from_str(text).map_err(|e| FormatError::Json(e.to_string()))?;
    if version.schema_version > SCHEMA_VERSION {
        return Err(FormatError::TooNew {
            found: version.schema_version,
            supported: SCHEMA_VERSION,
        });
    }
    let repr: FileRepr =
        serde_json::from_str(text).map_err(|e| FormatError::Json(e.to_string()))?;
    let mut accounts: Vec<Account> = Vec::with_capacity(repr.accounts.len());
    for (index, a) in repr.accounts.into_iter().enumerate() {
        let bad = |reason: String| FormatError::Account { index, reason };
        let types = types_from_indices(&a.types).map_err(bad)?;
        let account = Account::new(a.cookies, a.access_key, a.refresh, types, a.buvid);
        let mid = account
            .mid()
            .ok_or_else(|| bad("cookie 里没有有效的 DedeUserID".to_owned()))?;
        if accounts.iter().any(|x| x.mid() == Some(mid)) {
            return Err(bad(format!("mid {mid} 重复")));
        }
        accounts.push(account);
    }
    let anonymous = AnonymousIds {
        buvid3: repr.anonymous.buvid3.map(Redacted::new),
        buvid4: repr.anonymous.buvid4.map(Redacted::new),
        device_buvid: repr.anonymous.device_buvid.map(Redacted::new),
    };
    Ok(Credentials {
        accounts,
        anonymous,
    })
}

/// 槽位下标 → 槽位集合；越界报错（基线 `AccountType.values[i]` 会抛）。
pub(crate) fn types_from_indices(indices: &[usize]) -> Result<BTreeSet<AccountType>, String> {
    indices
        .iter()
        .map(|&i| AccountType::from_index(i).ok_or_else(|| format!("槽位下标 {i} 越界")))
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn account(mid: &str, types: &[AccountType]) -> Account {
        Account::new(
            [
                ("DedeUserID".to_owned(), mid.to_owned()),
                ("SESSDATA".to_owned(), format!("sess-{mid}")),
                ("bili_jct".to_owned(), format!("jct-{mid}")),
            ],
            Some(format!("ak-{mid}")),
            Some(format!("rt-{mid}")),
            types.iter().copied().collect(),
            Some(format!("XY{mid}")),
        )
    }

    fn sample() -> Credentials {
        Credentials {
            accounts: vec![
                account("1001", &[AccountType::Main, AccountType::Video]),
                account("1002", &[AccountType::Heartbeat]),
            ],
            anonymous: AnonymousIds {
                buvid3: Some(Redacted::new("B3infoc".to_owned())),
                buvid4: Some(Redacted::new("B4".to_owned())),
                device_buvid: Some(Redacted::new("XYDEV".to_owned())),
            },
        }
    }

    #[test]
    fn round_trips_through_json() {
        let creds = sample();
        let back = from_json(&to_json(&creds)).unwrap();
        assert_eq!(back, creds);
        assert_eq!(back.slots().get(AccountType::Main), Some(1001));
        assert_eq!(back.slots().get(AccountType::Heartbeat), Some(1002));
        assert_eq!(back.slots().get(AccountType::Recommend), None);
    }

    #[test]
    fn cookie_order_is_kept() {
        let creds = sample();
        let back = from_json(&to_json(&creds)).unwrap();
        let names: Vec<_> = back.accounts[0].cookies().map(|(n, _)| n).collect();
        assert_eq!(names, ["DedeUserID", "SESSDATA", "bili_jct"]);
    }

    #[test]
    fn debug_never_prints_credentials() {
        let creds = sample();
        let text = format!("{creds:?}");
        for secret in [
            "sess-1001",
            "jct-1001",
            "ak-1001",
            "rt-1001",
            "B3infoc",
            "XYDEV",
        ] {
            assert!(!text.contains(secret), "{secret} 出现在 Debug 里：{text}");
        }
        assert!(text.contains(&fingerprint("XYDEV")));
    }

    #[test]
    fn newer_schema_is_refused() {
        let err = from_json(r#"{"schema_version": 2, "accounts": "whatever"}"#).unwrap_err();
        assert_eq!(
            err,
            FormatError::TooNew {
                found: 2,
                supported: 1
            }
        );
    }

    #[test]
    fn strict_about_bad_accounts() {
        let out_of_range =
            r#"{"schema_version":1,"accounts":[{"cookies":[["DedeUserID","1"]],"types":[4]}]}"#;
        assert!(matches!(
            from_json(out_of_range),
            Err(FormatError::Account { index: 0, .. })
        ));
        let no_mid = r#"{"schema_version":1,"accounts":[{"cookies":[["SESSDATA","x"]]}]}"#;
        assert!(matches!(
            from_json(no_mid),
            Err(FormatError::Account { index: 0, .. })
        ));
        let dup = r#"{"schema_version":1,"accounts":[
            {"cookies":[["DedeUserID","1"]]},{"cookies":[["DedeUserID","1"]]}]}"#;
        assert!(matches!(
            from_json(dup),
            Err(FormatError::Account { index: 1, .. })
        ));
        assert!(matches!(from_json("{"), Err(FormatError::Json(_))));
    }

    #[test]
    fn missing_sections_mean_empty() {
        let creds = from_json(r#"{"schema_version":1}"#).unwrap();
        assert_eq!(creds, Credentials::default());
    }

    #[test]
    fn fingerprint_is_stable() {
        // 钉住算法：换了实现，日志里前后两次的指纹就对不上了。
        assert_eq!(fingerprint(""), "cbf29ce4");
        assert_ne!(fingerprint("a"), fingerprint("b"));
    }
}
