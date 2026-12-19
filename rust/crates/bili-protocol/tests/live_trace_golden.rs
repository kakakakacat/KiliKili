//! 直播观看心跳 `x25Kn` 的 `s` 签名与 `id` / `device` 拼法（#1005，ADR-008 决策三）。
//!
//! 期望值由独立 Python 实现 `tool/fixture-gen/live_trace_fixture.py` 产出（只用
//! 标准库 `hmac` / `hashlib` / `json`，对照上游 PiliPlus `live_trace_utils.dart`
//! 写成）。本测试只负责复现，不负责定义正确；重新生成见脚本文档。
//!
//! 样本覆盖六个规则号各自单独一次、六个连滚、同一规则重复——服务端每次下发的
//! 规则序列不同，只测一组会让没命中的那个摘要算法在 CI 里永远绿着。

#![allow(clippy::expect_used)]

use std::fs;
use std::path::Path;

use bili_protocol::live_trace::{X25KnPayload, trace_device, trace_id, x25kn_payload, x25kn_sign};
use serde::Deserialize;

#[derive(Deserialize)]
struct Room {
    parent_area_id: i64,
    area_id: i64,
    room_id: i64,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    seq_id: i64,
    ets: i64,
    time: i64,
    ts_ms: i64,
    payload: String,
    secret_key: String,
    secret_rule: Vec<i64>,
    s: String,
}

#[derive(Deserialize)]
struct Fixture {
    protocol_version: u32,
    room: Room,
    live_buvid: String,
    uuid: String,
    id_seq0: String,
    device: String,
    cases: Vec<Case>,
}

fn load() -> Fixture {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/live_trace.json");
    let body = fs::read_to_string(path).expect("缺少 live_trace fixture");
    serde_json::from_str(&body).expect("fixture 必须是合法 JSON")
}

#[test]
fn fixture_matches_the_current_protocol_version() {
    assert_eq!(load().protocol_version, bili_protocol::PROTOCOL_VERSION);
}

#[test]
fn id_and_device_match() {
    let f = load();
    assert_eq!(
        trace_id(f.room.parent_area_id, f.room.area_id, 0, f.room.room_id),
        f.id_seq0
    );
    assert_eq!(trace_device(&f.live_buvid, &f.uuid), f.device);
}

#[test]
fn payload_and_signature_match_every_case() {
    let f = load();
    let mut rules_seen = [false; 6];
    for c in &f.cases {
        let payload = x25kn_payload(&X25KnPayload {
            parent_area_id: f.room.parent_area_id,
            area_id: f.room.area_id,
            seq_id: c.seq_id,
            room_id: f.room.room_id,
            live_buvid: &f.live_buvid,
            uuid: &f.uuid,
            ets: c.ets,
            time: c.time,
            ts_ms: c.ts_ms,
        });
        assert_eq!(payload, c.payload, "{}：明文", c.name);
        assert_eq!(
            x25kn_sign(&payload, &c.secret_key, &c.secret_rule).as_deref(),
            Some(c.s.as_str()),
            "{}：s",
            c.name
        );
        for &r in &c.secret_rule {
            rules_seen[usize::try_from(r).expect("规则号非负")] = true;
        }
    }
    assert!(rules_seen.iter().all(|&b| b), "六个规则号都要被样本覆盖");
}
