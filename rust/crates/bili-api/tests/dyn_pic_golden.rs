//! #150 的一次性字段对照用手工样本，不声称它是真实响应。
//! 真正的脱敏登录态样本仍由 #150 跟踪；本样本只检查 Rust 投影与
//! `test/services/rust/dyn_pic_parity_test.dart` 中旧 Dart 解析规则一致。

#![allow(clippy::expect_used)]

use std::{fs, path::Path};

#[test]
fn dyn_pic_matches_frozen_projection() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/dyn_pic");
    let raw = fs::read_to_string(dir.join("sample.raw.json")).expect("样本可读");
    let expected: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(dir.join("sample.rust.json")).expect("快照可读"))
            .expect("快照是 JSON");
    let got = serde_json::to_value(bili_api::dynamic::parse_dyn_pic(&raw).expect("样本可解析"))
        .expect("实体可序列化");
    assert_eq!(got, expected);
}
