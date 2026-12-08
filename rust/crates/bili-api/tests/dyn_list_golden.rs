//! 转发列表、话题 feed / 折叠、@ 提及搜索的 golden（#488）。
//!
//! ## fixture 来源：**全部手工构造**
//!
//! - `repost_list`：走 app 的 gRPC 网关，抓不到。字节由基线编码器写出、
//!   期望值由基线 widget 分类逻辑的转写算出
//!   （`tool/fixture-gen/dyn_repost_fixture.dart`），所以这里直接拿
//!   `repost_list.baseline.json` 比——它本身就是 parity 的裁判。
//! - `topic_feed` / `topic_fold`：动态卡本体取自已脱敏的
//!   `dyn_feed/feed_all.raw.json`，外层 `topic_card_list` 按基线
//!   `TopicCardList.fromJson` 读的键构造；刻意放了缺 `sort_by` / `sort_name`
//!   的排序项、不认识的 `topic_type` 与多余的键。
//! - `mention`：要登录态。刻意放了空组、缺 `items` 的组与多余的键。
//!
//! JSON 那几份的 Rust 快照（`*.rust.json`）由
//! `test/services/rust/dyn_list_parity_test.dart` 用迁移前 `fromJson` 的
//! 转写逐字段对照。它们证明的是映射一致，不能证明我们对协议的理解正确
//! （见 `tests/fixtures/README.md`）。
//!
//! 重新生成快照：
//! ```sh
//! UPDATE_GOLDEN=1 cargo test -p bili-api --test dyn_list_golden
//! ```

#![allow(clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};

use bili_api::dyn_list;
use serde_json::{Value, json};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/dyn_list")
        .join(name)
}

fn check(snapshot_name: &str, got: &Value) {
    let snapshot_path = fixture(snapshot_name);
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        let pretty = serde_json::to_string_pretty(got).expect("可序列化");
        fs::write(&snapshot_path, format!("{pretty}\n")).expect("快照可写");
        return;
    }
    let expected: Value = serde_json::from_str(
        &fs::read_to_string(&snapshot_path).expect("缺少快照，用 UPDATE_GOLDEN=1 重新生成"),
    )
    .expect("快照必须是合法 JSON");
    assert_eq!(got, &expected, "{snapshot_name} 与冻结快照不一致");
}

/// 话题 feed 的快照：卡片本体只记 `id_str`（卡片解析由 `dyn_feed` 的
/// golden 管），外加原始 JSON 是否与位置对齐。
fn topic_value(raw: &dyn_list::TopicFeedRaw) -> Value {
    let Some(page) = &raw.page else {
        return Value::Null;
    };
    json!({
        "cards": page.cards.iter().zip(&raw.raw_dynamics).map(|(card, raw_json)| json!({
            "dynamic_id_str": card.dynamic.as_ref().map(|d| d.id_str.clone()),
            "raw_id_str": raw_json.as_ref().map(|r| {
                serde_json::from_str::<Value>(r).expect("原始 JSON 合法")["id_str"].clone()
            }),
            "fold": card.fold,
            "topic_type": card.topic_type,
        })).collect::<Vec<_>>(),
        "offset": page.offset,
        "is_end": page.is_end,
        "sort_options": page.sort_options,
        "sort_by": page.sort_by,
    })
}

#[test]
fn repost_list_matches_the_baseline_oracle() {
    let raw = fs::read(fixture("repost_list.raw.pb")).expect("raw fixture 可读");
    let page = dyn_list::parse_repost_list(&raw).expect("样本应解析成功");
    let got = serde_json::to_value(&page).expect("可序列化");
    let expected: Value = serde_json::from_str(
        &fs::read_to_string(fixture("repost_list.baseline.json")).expect("基线裁判可读"),
    )
    .expect("裁判必须是合法 JSON");
    assert_eq!(got, expected, "转发列表与基线分类不一致");
}

#[test]
fn topic_feed_matches_the_frozen_snapshot() {
    let body = fs::read_to_string(fixture("topic_feed.raw.json")).expect("raw fixture 可读");
    let raw = dyn_list::parse_topic_feed(&body).expect("样本应解析成功");
    check("topic_feed.rust.json", &topic_value(&raw));
}

#[test]
fn topic_fold_matches_the_frozen_snapshot() {
    let body = fs::read_to_string(fixture("topic_fold.raw.json")).expect("raw fixture 可读");
    let raw = dyn_list::parse_topic_feed(&body).expect("样本应解析成功");
    check("topic_fold.rust.json", &topic_value(&raw));
}

#[test]
fn mention_matches_the_frozen_snapshot() {
    let body = fs::read_to_string(fixture("mention.raw.json")).expect("raw fixture 可读");
    let groups = dyn_list::parse_mention(&body).expect("样本应解析成功");
    check(
        "mention.rust.json",
        &serde_json::to_value(&groups).expect("可序列化"),
    );
}
