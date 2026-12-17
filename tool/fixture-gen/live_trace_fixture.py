#!/usr/bin/env python3
"""直播观看心跳（x25Kn E/X，#1005）的 golden 期望值生成器。

ADR-008 决策三要求期望值由**另一份独立实现**产出。本脚本只用 Python 标准库，
逐行对照上游 PiliPlus 写成，不读、不调用本仓库的 Rust 代码：

- `s` 签名：`lib/utils/live_trace_utils.dart`（bd93f4792）
- 参数集：`lib/http/live.dart` 的 `liveTraceE` / `liveTraceX`
- `id` / `device`：`lib/models_new/live/live_trace/data.dart`
- WBI：`lib/utils/wbi_sign.dart` 的 `encWbi`（剔 `!'()*` → `Uri.encodeComponent`
  → 按键排序 → md5(查询串 + mixin_key)）
- dio 5.11.1 的 `ListFormat.multi` 对空列表不输出：`E` 的 `heart_beat=[]`
  签进 `w_rid`，但不出现在请求里。

输出两份 fixture（路径相对仓库根）：

    python3 tool/fixture-gen/live_trace_fixture.py

- rust/crates/bili-protocol/tests/fixtures/live_trace.json
- rust/crates/bili-api/tests/fixtures/live_trace/request.json

所有值都是占位样本：buvid / uuid / csrf / mixin_key 均非真实凭据。
"""

import hashlib
import hmac
import json
import pathlib
import re
import urllib.parse

ROOT = pathlib.Path(__file__).resolve().parents[2]

PROTOCOL_VERSION = 1

PC_UA = (
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 "
    "(KHTML, like Gecko) Version/15.2 Safari/605.1.15"
)

HASHES = {
    0: hashlib.md5,
    1: hashlib.sha1,
    2: hashlib.sha256,
    3: hashlib.sha224,
    4: hashlib.sha512,
    5: hashlib.sha384,
}


def dart_json(value):
    """Dart `jsonEncode`：紧凑、不转义非 ASCII。"""
    return json.dumps(value, separators=(",", ":"), ensure_ascii=False)


def x25kn_sign(payload: str, key: str, rules):
    current = payload.encode()
    for rule in rules:
        current = hmac.new(key.encode(), current, HASHES[rule]).hexdigest().encode()
    return current.decode()


def payload_of(room, seq_id, buvid, uuid, ets, time, ts_ms):
    return dart_json(
        {
            "platform": "web",
            "parent_id": room["parent_area_id"],
            "area_id": room["area_id"],
            "seq_id": seq_id,
            "room_id": room["room_id"],
            "buvid": buvid,
            "uuid": uuid,
            "ets": ets,
            "time": time,
            "ts": ts_ms,
        }
    )


_CHR_FILTER = re.compile(r"[!'()*]")


def wbi(params, mixin_key, wts):
    """params: [(k, v)]，v 已是 Dart `toString()` 后的串。返回追加了 wts / w_rid 的列表。"""
    params = list(params) + [("wts", str(wts))]
    query = "&".join(
        f"{urllib.parse.quote(k, safe='')}={urllib.parse.quote(_CHR_FILTER.sub('', v), safe='')}"
        for k, v in sorted(params, key=lambda kv: kv[0])
    )
    w_rid = hashlib.md5((query + mixin_key).encode()).hexdigest()
    return params + [("w_rid", w_rid)]


def protocol_fixture():
    room = {"parent_area_id": 9, "area_id": 371, "room_id": 100001}
    buvid = "AUTO0000000000000001"
    uuid = "0f1e2d3c-4b5a-4987-a6b5-c4d3e2f1a0b9"
    cases = []
    rule_sets = [
        ("each_rule_alone_0", [0]),
        ("each_rule_alone_1", [1]),
        ("each_rule_alone_2", [2]),
        ("each_rule_alone_3", [3]),
        ("each_rule_alone_4", [4]),
        ("each_rule_alone_5", [5]),
        ("rolling_all_six", [2, 5, 1, 4, 3, 0]),
        ("repeated_rule", [1, 1, 2]),
    ]
    for i, (name, rules) in enumerate(rule_sets):
        payload = payload_of(room, i + 1, buvid, uuid, 1765900000 + i, 60, 1765900060123 + i)
        key = f"seacasdgyijfhofiuxoannn{i}"
        cases.append(
            {
                "name": name,
                "seq_id": i + 1,
                "ets": 1765900000 + i,
                "time": 60,
                "ts_ms": 1765900060123 + i,
                "payload": payload,
                "secret_key": key,
                "secret_rule": rules,
                "s": x25kn_sign(payload, key, rules),
            }
        )
    return {
        "protocol_version": PROTOCOL_VERSION,
        "generator": "tool/fixture-gen/live_trace_fixture.py",
        "room": room,
        "live_buvid": buvid,
        "uuid": uuid,
        "id_seq0": dart_json([room["parent_area_id"], room["area_id"], 0, room["room_id"]]),
        "device": dart_json([buvid, uuid]),
        "cases": cases,
    }


def request_fixture():
    room = {"parent_area_id": 9, "area_id": 371, "room_id": 100001, "ruid": 200001}
    buvid = "AUTO0000000000000001"
    uuid = "0f1e2d3c-4b5a-4987-a6b5-c4d3e2f1a0b9"
    csrf = "csrf00000000000000000000000000ab"
    mixin_key = "ea1db124af3c7062474693fa704f4ff8"
    device = dart_json([buvid, uuid])

    # E：seq 0
    e_wts, e_ts = 1765900000, 1765900000456
    e_signed = wbi(
        [
            ("id", dart_json([9, 371, 0, 100001])),
            ("device", device),
            ("ruid", "200001"),
            ("ts", str(e_ts)),
            ("is_patch", "0"),
            ("heart_beat", "[]"),  # Dart `const [].toString()`
            ("ua", PC_UA),
            ("web_location", "444.8"),
            ("csrf", csrf),
        ],
        mixin_key,
        e_wts,
    )
    e_wire = [kv for kv in e_signed if kv[0] != "heart_beat"]

    # E 的响应 → X（seq 1）
    e_resp = {
        "code": 0,
        "message": "0",
        "ttl": 1,
        "data": {
            "timestamp": 1765900001,
            "heartbeat_interval": 60,
            "secret_key": "seacasdgyijfhofiuxoannn",
            "secret_rule": [2, 5, 1, 4],
        },
    }
    d = e_resp["data"]
    x_wts, x_ts = 1765900061, 1765900061789
    payload = payload_of(room, 1, buvid, uuid, d["timestamp"], d["heartbeat_interval"], x_ts)
    s = x25kn_sign(payload, d["secret_key"], d["secret_rule"])
    x_wire = wbi(
        [
            ("s", s),
            ("id", dart_json([9, 371, 1, 100001])),
            ("device", device),
            ("ruid", "200001"),
            ("ets", str(d["timestamp"])),
            ("benchmark", d["secret_key"]),
            ("time", str(d["heartbeat_interval"])),
            ("ts", str(x_ts)),
            ("ua", PC_UA),
            ("trackid", "-99998"),
            ("web_location", "444.8"),
            ("csrf", csrf),
        ],
        mixin_key,
        x_wts,
    )
    return {
        "generator": "tool/fixture-gen/live_trace_fixture.py",
        "room": room,
        "live_buvid": buvid,
        "uuid": uuid,
        "csrf": csrf,
        "mixin_key": mixin_key,
        "e": {"wts": e_wts, "ts_ms": e_ts, "query": e_wire},
        "e_response": e_resp,
        "x": {"wts": x_wts, "ts_ms": x_ts, "payload": payload, "query": x_wire},
    }


def write(path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"wrote {path.relative_to(ROOT)}")


if __name__ == "__main__":
    write(ROOT / "rust/crates/bili-protocol/tests/fixtures/live_trace.json", protocol_fixture())
    write(ROOT / "rust/crates/bili-api/tests/fixtures/live_trace/request.json", request_fixture())
