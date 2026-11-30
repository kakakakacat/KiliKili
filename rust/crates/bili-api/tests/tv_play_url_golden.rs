//! 投屏取流（`/x/tv/playurl`，#390）的 golden 快照与请求面。
//!
//! 对照机制同 ADR-011 决策五：本测试冻结 Rust 的解析结果，
//! `test/services/rust/tv_play_url_parity_test.dart` 用迁移前
//! `VideoHttp.tvPlayUrl` 那几行解析的逐行转写解析同一份 raw，与快照比对。
//!
//! ## fixture 的来源
//!
//! - `ugc.raw.json`：2026-11-30 **匿名**抓的真实响应（UGC、qn=80，匿名只给到
//!   720P），脱敏：CDN 地址整条替换为文档地址段、稿件 aid/cid 本就为 0；
//!   裁掉了 `qn_extras` / `support_formats` / `telecom_ext` 三块没有消费者的
//!   大对象。真实响应里 `backup_url` 是 `null`。
//! - `backup.raw.json`：**手工构造**，覆盖备用地址的顺序、非字符串元素被
//!   丢弃、空串保留，以及只取第一段 `durl`。
//! - `empty_url.raw.json`：**手工构造**，主地址为空串且无备用地址 → 空列表。
//! - `request.json`：请求面的签名期望，由独立 Python 计算（见文件内说明）。
//!
//! 重新生成快照：
//! ```sh
//! UPDATE_GOLDEN=1 cargo test -p bili-api --test tv_play_url_golden
//! ```

#![allow(clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};

use bili_api::tv_play_url::{TvPlayUrlRequest, TvSigning, parse, request};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/tv_play_url")
        .join(name)
}

fn check(case: &str) {
    let raw = fs::read_to_string(fixture(&format!("{case}.raw.json"))).expect("raw fixture 可读");
    let got = serde_json::to_value(parse(&raw).expect("样本应解析成功")).expect("可序列化");
    let snapshot_path = fixture(&format!("{case}.rust.json"));
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        let pretty = serde_json::to_string_pretty(&got).expect("可序列化");
        fs::write(&snapshot_path, format!("{pretty}\n")).expect("快照可写");
        return;
    }
    let expected: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(&snapshot_path).expect("缺少快照，用 UPDATE_GOLDEN=1 重新生成"),
    )
    .expect("快照必须是合法 JSON");
    assert_eq!(got, expected, "{case} 的解析结果与冻结快照不一致");
}

#[test]
fn real_ugc_response_matches_snapshot() {
    check("ugc");
}

#[test]
fn backup_urls_match_snapshot() {
    check("backup");
}

#[test]
fn empty_main_url_matches_snapshot() {
    check("empty_url");
}

#[test]
fn request_query_matches_independent_signature() {
    let cases: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(fixture("request.json")).expect("可读"))
            .expect("合法 JSON");
    for name in ["ugc_anonymous", "pgc_logged_in"] {
        let c = &cases[name];
        let req = TvPlayUrlRequest {
            cid: c["cid"].as_i64().expect("cid"),
            aid: c["aid"].as_i64().expect("aid"),
            ep_id: c["ep_id"].as_i64(),
            qn: c["qn"].as_i64(),
        };
        let signing = TvSigning {
            appkey: "dfca71928277209b",
            appsec: "b5475a8825547a4fc26c7d518eaaa02e",
            access_key: c["access_key"].as_str(),
            ts: 1_700_000_000,
        };
        let prepared = request(&req, &signing);
        assert_eq!(prepared.path, "/x/tv/playurl");
        assert_eq!(
            prepared.query_string(),
            c["query"].as_str().expect("query"),
            "{name}"
        );
    }
}
