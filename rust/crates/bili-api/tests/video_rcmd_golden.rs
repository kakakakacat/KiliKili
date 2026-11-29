//! 首页推荐三种来源的 golden 快照（#336）。
//!
//! 对照机制同 `video_feed_golden.rs`：本测试把 Rust 的解析结果冻结成
//! `*.rust.json`，`test/services/rust/video_rcmd_parity_test.dart` 用还活着的
//! Dart 解析规则跑同一份 `*.raw.json` 逐字段比对。
//!
//! 样本是 2026-11-29 **匿名**抓的真实响应，已脱敏（稿件 id、cid、mid、昵称、
//! 标题、简介、封面与头像地址、uri 全部替换；推荐理由与分区名保留——前者
//! 承载点赞数与「已关注」的判定）。登记见 `tests/fixtures/README.md`。
//!
//! 重新生成：
//! ```sh
//! UPDATE_GOLDEN=1 cargo test -p bili-api --test video_rcmd_golden
//! ```

#![allow(clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/video_rcmd")
        .join(name)
}

fn check(name: &str, parse: impl Fn(&str) -> serde_json::Value) {
    let raw = fs::read_to_string(fixture(&format!("{name}.raw.json"))).expect("raw fixture 可读");
    let got = parse(&raw);
    let snapshot_path = fixture(&format!("{name}.rust.json"));
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        let pretty = serde_json::to_string_pretty(&got).expect("可序列化");
        fs::write(&snapshot_path, format!("{pretty}\n")).expect("快照可写");
        return;
    }
    let expected: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(&snapshot_path).expect("缺少快照，用 UPDATE_GOLDEN=1 生成"),
    )
    .expect("快照必须是合法 JSON");
    assert_eq!(got, expected, "{name} 的解析结果与冻结快照不一致");
}

fn value<T: serde::Serialize>(v: &T) -> serde_json::Value {
    serde_json::to_value(v).expect("实体可序列化")
}

#[test]
fn web_matches_the_frozen_snapshot() {
    check("web", |raw| {
        value(&bili_api::video_rcmd::parse_web(raw).expect("样本应解析成功"))
    });
}

#[test]
fn desktop_matches_the_frozen_snapshot() {
    check("desktop", |raw| {
        value(&bili_api::video_rcmd::parse_web(raw).expect("样本应解析成功"))
    });
}

#[test]
fn app_matches_the_frozen_snapshot() {
    check("app", |raw| {
        value(&bili_api::video_rcmd::parse_app(raw).expect("样本应解析成功"))
    });
}
