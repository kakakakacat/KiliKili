//! 用 Flutter `config_archive` 导出格式的脱敏 fixture 验收导入（#407）：
//! 账号与槽位完整、重复导入结果不变、落盘再读回一致。
//!
//! fixture 的形状取自 `LoginAccount.toJson` 与 `GStorage.exportAllSettings`，
//! cookie 值、token、mid 均为假值。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use bili_domain::account::AccountType;
use bili_store::Credentials;
use bili_store::credentials::{from_json, to_json};
use bili_store::import::{import_flutter_accounts, import_flutter_device_buvid};

const ACCOUNTS: &str = include_str!("fixtures/flutter_account.json");
const SETTINGS: &str = include_str!("fixtures/flutter_setting.json");

fn imported() -> Credentials {
    let mut creds = Credentials::default();
    import_flutter_accounts(&mut creds, ACCOUNTS).unwrap();
    assert!(import_flutter_device_buvid(&mut creds, SETTINGS).unwrap());
    creds
}

#[test]
fn accounts_and_slots_come_through_complete() {
    let creds = imported();
    assert_eq!(creds.accounts.len(), 2);
    let slots = creds.slots();
    assert_eq!(slots.get(AccountType::Main), Some(10_000_001));
    assert_eq!(slots.get(AccountType::Heartbeat), Some(10_000_001));
    assert_eq!(slots.get(AccountType::Recommend), Some(10_000_002));
    assert_eq!(slots.get(AccountType::Video), Some(10_000_001));

    let first = creds
        .accounts
        .iter()
        .find(|a| a.mid() == Some(10_000_001))
        .unwrap();
    assert_eq!(first.cookie("SESSDATA"), Some("REDACTED-SESSDATA-1"));
    assert_eq!(first.cookies().count(), 6);
    assert_eq!(
        first.access_key.as_ref().map(|k| k.expose().as_str()),
        Some("REDACTED-ACCESS-KEY-1")
    );
    assert_eq!(
        first.identity().unwrap().csrf.unwrap().expose(),
        "REDACTED-JCT-1"
    );
    assert_eq!(
        first.buvid.as_deref(),
        Some("XY000000000000000000000000000000000001")
    );
    let second = creds
        .accounts
        .iter()
        .find(|a| a.mid() == Some(10_000_002))
        .unwrap();
    assert!(second.access_key.is_none());
    assert!(second.refresh.is_none());
    assert_eq!(
        creds
            .anonymous
            .device_buvid
            .as_ref()
            .map(|b| b.expose().as_str()),
        Some("XY0000000000000000000000000000000000DEV")
    );
}

#[test]
fn importing_twice_changes_nothing() {
    let once = imported();
    let mut twice = once.clone();
    let report = import_flutter_accounts(&mut twice, ACCOUNTS).unwrap();
    import_flutter_device_buvid(&mut twice, SETTINGS).unwrap();
    assert!(report.added.is_empty());
    assert_eq!(report.replaced.len(), 2);
    assert_eq!(twice, once);
    assert_eq!(to_json(&twice), to_json(&once));
}

#[test]
fn survives_a_save_and_reload() {
    let creds = imported();
    assert_eq!(from_json(&to_json(&creds)).unwrap(), creds);
}

#[test]
fn nothing_secret_in_debug_output() {
    let text = format!("{:?}", imported());
    assert!(!text.contains("REDACTED-"), "{text}");
    assert!(!text.contains("XY0000"), "{text}");
}
