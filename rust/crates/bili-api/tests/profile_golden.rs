//! 编辑资料「取资料」的 golden 快照（issue #458）。
//!
//! 对照机制同 ADR-011 决策五：本测试冻结 Rust 的解析结果。迁移时已用不
//! import `lib/` 的一次性 Dart parity，拿基线 `AccountMyInfoData.fromJson`
//! 逐字段比对同一份 raw；通过后随旧模型一并删除，长期保留本测试与快照。
//!
//! fixture 全部是**手工构造**的（取资料要登录态），并刻意留着一串没有消费者
//! 的键（`vip`、`invite`、`level`…）证明它们会被忽略；`my_info_sparse` 里
//! 签名与生日是空串、硬币是整数 0，证明这些不是错误。
//!
//! 重新生成：
//! ```sh
//! UPDATE_GOLDEN=1 cargo test -p bili-api --test profile_golden
//! ```

#![allow(clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/profile")
        .join(name)
}

fn check(stem: &str) {
    let raw = fs::read_to_string(fixture(&format!("{stem}.raw.json"))).expect("raw fixture 可读");
    let got = serde_json::to_value(bili_api::profile::parse_my_info(&raw).expect("样本应解析成功"))
        .expect("实体可序列化");

    let snapshot_path = fixture(&format!("{stem}.rust.json"));
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        let pretty = serde_json::to_string_pretty(&got).expect("可序列化");
        fs::write(&snapshot_path, format!("{pretty}\n")).expect("快照可写");
        return;
    }
    let expected: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(&snapshot_path).expect("缺少快照，用 UPDATE_GOLDEN=1 重新生成"),
    )
    .expect("快照必须是合法 JSON");
    assert_eq!(got, expected, "{stem} 的解析结果与冻结快照不一致");
}

#[test]
fn my_info_matches_the_frozen_snapshot() {
    check("my_info");
}

#[test]
fn sparse_my_info_matches_the_frozen_snapshot() {
    check("my_info_sparse");
}
