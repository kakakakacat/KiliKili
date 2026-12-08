//! 从 Flutter 导出文件导入（`lib/utils/config_archive.dart`）。
//!
//! - `account.json`：`jsonEncode(Accounts.account.toMap())`，即
//!   `{ "<DedeUserID>": LoginAccount.toJson() }`，每个值形如
//!   `{"cookies": {name: value}, "accessKey", "refresh", "buvid", "type": [下标]}`。
//! - `setting.json`：`GStorage.exportAllSettings()`，这里只取其中的 `buvid`
//!   （`Pref.buvid`，App 端设备 buvid），其余设置不归本 crate。
//!
//! 规则：
//!
//! 1. **全部校验通过才生效**：任何一条不合法（不是对象、cookie 值不是字符串、
//!    槽位下标越界、推不出 mid、主键与 `DedeUserID` 对不上），整次导入报错，
//!    已有数据不动。基线 `importJsonAccount` 遇到越界下标同样整体抛异常。
//! 2. **按 mid 合并**：同 mid 的旧账号原位替换，新 mid 追加到末尾
//!    （基线 `putAll` 按主键覆盖）。
//! 3. **导入的槽位优先**：导入账号占了的槽位，从其余账号身上摘掉；导入的
//!    几个账号之间争同一槽位时，排在后面的胜（与基线 `refresh` 遍历时后者
//!    覆盖前者一致）。基线不摘，于是 Hive 里可能有两个账号都记着「主账号」、
//!    谁胜取决于遍历顺序；这里落盘前就规整掉。
//! 4. **幂等**：同一份文件导入两次，结果与导入一次相同（测试钉住）。

use std::collections::BTreeSet;

use bili_domain::account::{Account, AccountType};
use bili_domain::redact::Redacted;
use serde_json::{Map, Value};

use crate::credentials::{Credentials, types_from_indices};

/// 导入失败：数据一处都没改。
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ImportError {
    #[error("不是合法的 JSON：{0}")]
    Json(String),
    #[error("顶层应是对象")]
    NotAnObject,
    #[error("账号 {key}：{reason}")]
    Account { key: String, reason: String },
    #[error("设置里的 buvid 不合法")]
    BadDeviceBuvid,
}

/// 导入了什么。只含 mid 与计数，可以进日志。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportReport {
    /// 原来没有、新加的账号。
    pub added: Vec<i64>,
    /// 原来就有、被替换的账号。
    pub replaced: Vec<i64>,
    /// 设备 buvid 是否由 `setting.json` 改写。
    pub device_buvid_imported: bool,
}

/// 把 `account.json` 并进 `creds`。失败时 `creds` 不变。
pub fn import_flutter_accounts(
    creds: &mut Credentials,
    json: &str,
) -> Result<ImportReport, ImportError> {
    let incoming = parse_flutter_accounts(json)?;
    let mut report = ImportReport::default();
    let mut claimed: BTreeSet<AccountType> = BTreeSet::new();
    // 后面的胜：倒着走，先到者占住槽位，前面的再遇到就摘掉。
    let mut incoming = incoming;
    for account in incoming.iter_mut().rev() {
        account.types.retain(|t| !claimed.contains(t));
        claimed.extend(account.types.iter().copied());
    }
    for account in &mut creds.accounts {
        account.types.retain(|t| !claimed.contains(t));
    }
    for account in incoming {
        let Some(mid) = account.mid() else { continue };
        if let Some(slot) = creds.accounts.iter_mut().find(|a| a.mid() == Some(mid)) {
            *slot = account;
            report.replaced.push(mid);
        } else {
            creds.accounts.push(account);
            report.added.push(mid);
        }
    }
    Ok(report)
}

/// 从 `setting.json` 取设备 buvid 写进 `creds`。文件里没有这一项时返回
/// `Ok(false)`、不改动；有但不合法时报错。
pub fn import_flutter_device_buvid(
    creds: &mut Credentials,
    json: &str,
) -> Result<bool, ImportError> {
    let value: Value = serde_json::from_str(json).map_err(|e| ImportError::Json(e.to_string()))?;
    let Value::Object(map) = value else {
        return Err(ImportError::NotAnObject);
    };
    let Some(buvid) = map.get("buvid") else {
        return Ok(false);
    };
    let Some(buvid) = buvid.as_str().filter(|b| is_plausible_buvid(b)) else {
        return Err(ImportError::BadDeviceBuvid);
    };
    creds.anonymous.device_buvid = Some(Redacted::new(buvid.to_owned()));
    Ok(true)
}

/// 设备 buvid 只做形状上的粗查：非空、不长于 64、只有可见 ASCII。基线历史
/// 版本生成过不止一种格式，不按 `app_buvid` 的 37 位卡死。
pub(crate) fn is_plausible_buvid(b: &str) -> bool {
    !b.is_empty() && b.len() <= 64 && b.bytes().all(|c| c.is_ascii_graphic())
}

/// 解析并校验整份 `account.json`，按文件里的顺序返回。
fn parse_flutter_accounts(json: &str) -> Result<Vec<Account>, ImportError> {
    let value: Value = serde_json::from_str(json).map_err(|e| ImportError::Json(e.to_string()))?;
    let Value::Object(map) = value else {
        return Err(ImportError::NotAnObject);
    };
    let mut out: Vec<Account> = Vec::with_capacity(map.len());
    for (key, value) in map {
        let bad = |reason: &str| ImportError::Account {
            key: key.clone(),
            reason: reason.to_owned(),
        };
        let Value::Object(obj) = value else {
            return Err(bad("应是对象"));
        };
        let account = parse_one(&obj).map_err(|r| bad(&r))?;
        let identity = account
            .identity()
            .ok_or_else(|| bad("cookie 里没有有效的 DedeUserID"))?;
        if identity.mid_str != key {
            return Err(bad("主键与 cookie 里的 DedeUserID 不一致"));
        }
        out.push(account);
    }
    Ok(out)
}

fn parse_one(obj: &Map<String, Value>) -> Result<Account, String> {
    let cookies = match obj.get("cookies") {
        Some(Value::Object(c)) => c
            .iter()
            .map(|(n, v)| match v {
                Value::String(s) => Ok((n.clone(), s.clone())),
                _ => Err(format!("cookie {n} 的值不是字符串")),
            })
            .collect::<Result<Vec<_>, _>>()?,
        _ => return Err("缺少 cookies 对象".to_owned()),
    };
    let opt_str = |k: &str| -> Result<Option<String>, String> {
        match obj.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) => Ok(Some(s.clone())),
            Some(_) => Err(format!("{k} 不是字符串")),
        }
    };
    let indices = match obj.get("type") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| {
                v.as_u64()
                    .and_then(|i| usize::try_from(i).ok())
                    .ok_or_else(|| "槽位下标不是非负整数".to_owned())
            })
            .collect::<Result<Vec<_>, _>>()?,
        Some(_) => return Err("type 不是数组".to_owned()),
    };
    let types = types_from_indices(&indices)?;
    Ok(Account::new(
        cookies,
        opt_str("accessKey")?,
        opt_str("refresh")?,
        types,
        opt_str("buvid")?,
    ))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn flutter_account(mid: &str, types: &str) -> String {
        format!(
            r#""{mid}": {{"cookies": {{"DedeUserID": "{mid}", "SESSDATA": "s{mid}",
            "bili_jct": "j{mid}", "buvid3": "b{mid}infoc"}}, "accessKey": "a{mid}",
            "refresh": "r{mid}", "buvid": "XY{mid}", "type": [{types}]}}"#
        )
    }

    #[test]
    fn bad_entries_reject_the_whole_import() {
        let mut creds = Credentials::default();
        let good = flutter_account("1", "0");
        let cases = [
            format!("{{{good}, \"2\": 3}}"),
            format!("{{{good}, {}}}", flutter_account("2", "4")),
            format!("{{{good}, \"3\": {}}}", &flutter_account("2", "")[5..]),
            format!(r#"{{{good}, "2": {{"cookies": {{"DedeUserID": 2}}}}}}"#),
            format!(r#"{{{good}, "2": {{"cookies": {{"SESSDATA": "x"}}}}}}"#),
            format!(r#"{{{good}, "2": {{"cookies": {{"DedeUserID": "2"}}, "type": "0"}}}}"#),
            "[]".to_owned(),
            "{".to_owned(),
        ];
        for case in cases {
            assert!(
                import_flutter_accounts(&mut creds, &case).is_err(),
                "应报错：{case}"
            );
            assert_eq!(creds, Credentials::default(), "失败后不该有改动：{case}");
        }
    }

    #[test]
    fn imported_slots_win_and_are_taken_from_others() {
        let mut creds = Credentials::default();
        import_flutter_accounts(
            &mut creds,
            &format!(
                "{{{}, {}}}",
                flutter_account("1", "0, 1"),
                flutter_account("2", "2")
            ),
        )
        .unwrap();
        // 再导一份：账号 3 抢主账号，账号 2 被替换且换成取流。
        let report = import_flutter_accounts(
            &mut creds,
            &format!(
                "{{{}, {}}}",
                flutter_account("2", "3"),
                flutter_account("3", "0")
            ),
        )
        .unwrap();
        assert_eq!(report.added, [3]);
        assert_eq!(report.replaced, [2]);
        let slots = creds.slots();
        assert_eq!(slots.get(AccountType::Main), Some(3));
        assert_eq!(slots.get(AccountType::Heartbeat), Some(1));
        assert_eq!(slots.get(AccountType::Recommend), None);
        assert_eq!(slots.get(AccountType::Video), Some(2));
        // 账号 1 的主账号槽位被摘掉了，不会两个账号同记主账号。
        assert_eq!(
            creds.accounts[0].types,
            BTreeSet::from([AccountType::Heartbeat])
        );
    }

    #[test]
    fn later_entry_wins_inside_one_file() {
        let mut creds = Credentials::default();
        import_flutter_accounts(
            &mut creds,
            &format!(
                "{{{}, {}}}",
                flutter_account("1", "0"),
                flutter_account("2", "0")
            ),
        )
        .unwrap();
        assert_eq!(creds.slots().get(AccountType::Main), Some(2));
        assert!(creds.accounts[0].types.is_empty());
    }

    #[test]
    fn device_buvid_from_settings() {
        let mut creds = Credentials::default();
        assert!(!import_flutter_device_buvid(&mut creds, r#"{"other": 1}"#).unwrap());
        assert!(import_flutter_device_buvid(&mut creds, r#"{"buvid": "XYABC"}"#).unwrap());
        assert_eq!(
            creds
                .anonymous
                .device_buvid
                .as_ref()
                .map(|b| b.expose().as_str()),
            Some("XYABC")
        );
        for bad in [r#"{"buvid": ""}"#, r#"{"buvid": 1}"#, r#"{"buvid": "a b"}"#] {
            assert_eq!(
                import_flutter_device_buvid(&mut creds, bad),
                Err(ImportError::BadDeviceBuvid)
            );
        }
    }
}
