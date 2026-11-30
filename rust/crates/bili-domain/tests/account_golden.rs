#![allow(clippy::unwrap_used)]

//! 账号规则与 Dart 基线逐条对照（#406）。
//!
//! `fixtures/account/dart_baseline.json` 是删掉 Dart 原实现之前，用基线代码
//! （`ApiType.apiTypeSet` / `loginApi`、`IdUtils.genAuroraEid`、
//! `LoginPageController.validateCookie`、`AccountManager.getCookies`）跑出来的
//! 输出，见同目录 README。Dart 那份已随本 PR 删除，这里是唯一的钉子。

use bili_domain::account::{
    AccountType, CookiePart, LOGIN_PATHS, RequestAccount, aurora_eid, cookie_header,
    request_account, validate_cookie,
};
use serde_json::Value;

fn baseline() -> Value {
    serde_json::from_str(include_str!("fixtures/account/dart_baseline.json")).unwrap()
}

fn slot_name(r: RequestAccount) -> &'static str {
    match r {
        RequestAccount::Anonymous => "anonymous",
        RequestAccount::Slot(AccountType::Main) => "main",
        RequestAccount::Slot(AccountType::Heartbeat) => "heartbeat",
        RequestAccount::Slot(AccountType::Recommend) => "recommend",
        RequestAccount::Slot(AccountType::Video) => "video",
    }
}

#[test]
fn every_baseline_api_maps_to_the_same_account() {
    let table = baseline()["request_account"].as_object().unwrap().clone();
    for (path, want) in &table {
        assert_eq!(slot_name(request_account(path)), want, "{path}");
    }
    // 反过来：Rust 表里也没有基线没有的条目。
    let mut rust_count = LOGIN_PATHS.len();
    for t in AccountType::ALL {
        rust_count += t.paths().len();
    }
    assert_eq!(rust_count, table.len());
}

#[test]
fn aurora_eid_matches_the_baseline() {
    for (mid, want) in baseline()["aurora_eid"].as_object().unwrap() {
        assert_eq!(
            aurora_eid(mid.parse().unwrap()),
            want.as_str().unwrap(),
            "{mid}"
        );
    }
}

#[test]
fn validate_cookie_matches_the_baseline() {
    for (input, want) in baseline()["validate_cookie"].as_object().unwrap() {
        assert_eq!(validate_cookie(input), want.as_str().unwrap(), "{input:?}");
    }
}

#[test]
fn cookie_header_matches_the_baseline() {
    for case in baseline()["cookie_header"].as_array().unwrap() {
        let parts: Vec<CookiePart<'_>> = case["cookies"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| CookiePart {
                name: c["name"].as_str().unwrap(),
                value: c["value"].as_str().unwrap(),
                path: c["path"].as_str(),
            })
            .collect();
        assert_eq!(cookie_header(&parts), case["header"].as_str().unwrap());
    }
}
