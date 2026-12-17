//! 直播观看心跳（#1005）`E` / `X` 的请求面，对照独立实现产出的期望。
//!
//! `tests/fixtures/live_trace/request.json` 由 `tool/fixture-gen/live_trace_fixture.py`
//! 生成（ADR-008 决策三：期望值来自另一份独立实现）。钉住的是**上线的**查询串：
//! 参数顺序、`heart_beat` 签进 `w_rid` 却不上线、`X` 的 `s` 与 `ets` / `benchmark`
//! / `time` 取自上一跳的响应。

#![allow(clippy::expect_used)]

use std::fs;
use std::path::Path;

use bili_api::live_trace::{LiveTrace, LiveTraceRoom, path};
use serde::Deserialize;

#[derive(Deserialize)]
struct Room {
    parent_area_id: i64,
    area_id: i64,
    room_id: i64,
    ruid: i64,
}

#[derive(Deserialize)]
struct Step {
    wts: i64,
    ts_ms: i64,
    query: Vec<(String, String)>,
}

#[derive(Deserialize)]
struct Fixture {
    room: Room,
    live_buvid: String,
    uuid: String,
    csrf: String,
    mixin_key: String,
    e: Step,
    e_response: serde_json::Value,
    x: Step,
}

fn load() -> Fixture {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/live_trace/request.json");
    let body = fs::read_to_string(path).expect("缺少 live_trace 请求 fixture");
    serde_json::from_str(&body).expect("fixture 必须是合法 JSON")
}

#[test]
fn e_then_x_match_the_independent_implementation() {
    let f = load();
    let mut trace = LiveTrace::new(
        LiveTraceRoom {
            parent_area_id: f.room.parent_area_id,
            area_id: f.room.area_id,
            room_id: f.room.room_id,
            ruid: f.room.ruid,
        },
        f.live_buvid.clone(),
        f.uuid.clone(),
    );

    let e = trace
        .request(&f.csrf, &f.mixin_key, f.e.wts, f.e.ts_ms)
        .expect("E 可构造");
    assert_eq!(e.path, path::E);
    assert_eq!(e.query, f.e.query, "E 的查询串");

    trace
        .on_response(&f.e_response.to_string())
        .expect("E 的响应可解析");

    let x = trace
        .request(&f.csrf, &f.mixin_key, f.x.wts, f.x.ts_ms)
        .expect("X 可构造");
    assert_eq!(x.path, path::X);
    assert_eq!(x.query, f.x.query, "X 的查询串");
}
