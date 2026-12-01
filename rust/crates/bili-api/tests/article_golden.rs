//! #487 图文 / 专栏详情的字段对照。样本是手工构造的脱敏响应（本机没有
//! 登录态、匿名抓取会被拦），不声称它是真实响应；覆盖了基线
//! `article_content_model.dart` 的每种段落、节点与链接卡，以及老专栏
//! HTML / `ops` 两种正文。`test/services/rust/article_parity_test.dart`
//! 用旧 Dart 解析规则对同一份样本做一次性对照。

#![allow(clippy::expect_used)]

use std::{fs, path::Path};

fn check(name: &str, got: serde_json::Value) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/article");
    let expected: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(dir.join(format!("{name}.expected.json"))).expect("快照可读"),
    )
    .expect("快照是 JSON");
    if got != expected {
        panic!(
            "{name} 与快照不符；实际:\n{}",
            serde_json::to_string_pretty(&got).expect("可序列化")
        );
    }
}

fn raw(name: &str) -> String {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/article");
    fs::read_to_string(dir.join(format!("{name}.raw.json"))).expect("样本可读")
}

#[test]
fn opus_detail_matches_snapshot() {
    let detail = bili_api::article::parse_opus_detail(&raw("opus_detail"), "900000000000000001")
        .expect("样本可解析");
    check(
        "opus_detail",
        serde_json::to_value(detail).expect("实体可序列化"),
    );
}

#[test]
fn article_views_match_snapshots() {
    for name in ["article_view_html", "article_view_opus", "article_view_ops"] {
        let view =
            bili_api::article::parse_article_view(&raw(name), "200000001").expect("样本可解析");
        check(name, serde_json::to_value(view).expect("实体可序列化"));
    }
}
