//! 直播间观看心跳（`live-trace.bilibili.com/xlive/data-interface/v1/x25Kn/E|X`，
//! #1005）的易变协议部分：`id` / `device` 的 JSON 拼法、`X` 的 `s` 滚动签名、
//! 本地 `uuid`。
//!
//! 对应上游 PiliPlus `bd93f4792`（`lib/utils/live_trace_utils.dart`、
//! `lib/models_new/live/live_trace/data.dart`）。请求面（哪些参数、WBI、seq
//! 怎么走）在 `bili_api::live_trace`，这里只放「算错一位服务端就不认」的那几样。
//!
//! ## `s` 签名
//!
//! 1. 把十个字段按**固定顺序**拼成紧凑 JSON（[`x25kn_payload`]，上游
//!    `jsonEncode` 一个字面量 Map，键序即插入序）；
//! 2. 按服务端在上一次响应里下发的 `secret_rule` 逐条做 HMAC，key 是同一次
//!    响应的 `secret_key`；每一步的输入是上一步输出的**小写十六进制串**
//!    （不是原始摘要字节）；
//! 3. 最后一步的十六进制串就是 `s`。
//!
//! 规则号：0 MD5、1 SHA1、2 SHA256、3 SHA224、4 SHA512、5 SHA384。认不出的
//! 规则号让整次签名失败（上游 release 版返回 `null`、不发这一跳）。
//!
//! 期望值由独立 Python 实现产出（`tool/fixture-gen/live_trace_fixture.py`），
//! 见 `tests/live_trace_golden.rs`。

use hmac::{Hmac, Mac};

use crate::risk::Entropy;

/// 按 Dart `jsonEncode` 的口径转义一个字符串（带两端引号）。
///
/// 只转 `"`、`\` 与 U+0000..U+001F（`\b` `\t` `\n` `\f` `\r` 用短写，其余
/// `\u00xx` 小写十六进制）；非 ASCII 与 `/` 原样。`buvid` / `uuid` 实际都是
/// ASCII 字母数字，这里照搬完整口径只是为了不留「某天来个怪值就签错」的口子。
fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{0C}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            c if u32::from(c) < 0x20 => {
                use std::fmt::Write as _;
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// 请求参数 `id`：`[parent_area_id, area_id, seq_id, room_id]` 的紧凑 JSON
/// （上游 `LiveTraceReq.id`）。
#[must_use]
pub fn trace_id(parent_area_id: i64, area_id: i64, seq_id: i64, room_id: i64) -> String {
    format!("[{parent_area_id},{area_id},{seq_id},{room_id}]")
}

/// 请求参数 `device`：`[LIVE_BUVID, uuid]` 的紧凑 JSON（上游 `LiveTraceReq.device`）。
#[must_use]
pub fn trace_device(live_buvid: &str, uuid: &str) -> String {
    format!("[{},{}]", json_string(live_buvid), json_string(uuid))
}

/// `X` 签名的明文字段。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct X25KnPayload<'a> {
    pub parent_area_id: i64,
    pub area_id: i64,
    pub seq_id: i64,
    pub room_id: i64,
    pub live_buvid: &'a str,
    pub uuid: &'a str,
    /// 上一次响应的 `timestamp`（请求参数里叫 `ets`）。
    pub ets: i64,
    /// 上一次响应的 `heartbeat_interval`（请求参数里叫 `time`）。
    pub time: i64,
    /// 本次请求的毫秒时间戳，与请求参数 `ts` 同值。
    pub ts_ms: i64,
}

/// 签名明文：键序与上游 `buildX25KnSignature` 里的 Map 字面量一致，**不得调换**。
#[must_use]
pub fn x25kn_payload(p: &X25KnPayload<'_>) -> String {
    format!(
        r#"{{"platform":"web","parent_id":{},"area_id":{},"seq_id":{},"room_id":{},"buvid":{},"uuid":{},"ets":{},"time":{},"ts":{}}}"#,
        p.parent_area_id,
        p.area_id,
        p.seq_id,
        p.room_id,
        json_string(p.live_buvid),
        json_string(p.uuid),
        p.ets,
        p.time,
        p.ts_ms,
    )
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// HMAC 接受任意长度的 key，`new_from_slice` 不会失败；仍按 `Option` 走，
/// 免得在这里留一个 panic 点。
macro_rules! hmac_hex {
    ($digest:ty, $key:expr, $data:expr) => {{
        let mut mac = <Hmac<$digest> as Mac>::new_from_slice($key).ok()?;
        mac.update($data);
        hex(&mac.finalize().into_bytes())
    }};
}

/// 按规则号做一次 HMAC，返回小写十六进制；规则号不认识时为 `None`。
#[must_use]
pub fn hmac_by_rule(rule: i64, key: &str, data: &[u8]) -> Option<String> {
    let key = key.as_bytes();
    Some(match rule {
        0 => hmac_hex!(md5::Md5, key, data),
        1 => hmac_hex!(sha1::Sha1, key, data),
        2 => hmac_hex!(sha2::Sha256, key, data),
        3 => hmac_hex!(sha2::Sha224, key, data),
        4 => hmac_hex!(sha2::Sha512, key, data),
        5 => hmac_hex!(sha2::Sha384, key, data),
        _ => return None,
    })
}

/// `X` 请求的 `s`：对 `payload` 按 `rules` 滚动 HMAC。任一规则号不认识时为
/// `None`。`rules` 为空时上游原样返回明文——服务端不会这样下发，照搬而已。
#[must_use]
pub fn x25kn_sign(payload: &str, secret_key: &str, rules: &[i64]) -> Option<String> {
    let mut current = payload.to_owned();
    for &rule in rules {
        current = hmac_by_rule(rule, secret_key, current.as_bytes())?;
    }
    Some(current)
}

/// 随机 UUID v4 的标准小写形式（上游 `const Uuid().v4()`），每个直播间一份。
pub fn uuid_v4(entropy: &mut (impl Entropy + ?Sized)) -> String {
    let mut bytes = [0u8; 16];
    for b in &mut bytes {
        // `next_below(256)` 的值域就是一个字节。
        *b = u8::try_from(entropy.next_below(256)).unwrap_or_default();
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex = hex(&bytes);
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_string_escapes_like_dart() {
        assert_eq!(json_string("a\"b\\c/中"), r#""a\"b\\c/中""#);
        assert_eq!(json_string("\n\u{1}"), r#""\n\u0001""#);
    }

    #[test]
    fn id_and_device_are_compact_json() {
        assert_eq!(trace_id(2, 86, 0, 100_001), "[2,86,0,100001]");
        assert_eq!(trace_device("AUTO1", "u-u"), r#"["AUTO1","u-u"]"#);
    }

    #[test]
    fn unknown_rule_fails_the_whole_signature() {
        assert_eq!(x25kn_sign("{}", "k", &[0, 6]), None);
        assert_eq!(x25kn_sign("{}", "k", &[]), Some("{}".to_owned()));
    }

    struct Counter(u32);
    impl Entropy for Counter {
        fn next_below(&mut self, bound: u32) -> u32 {
            self.0 = self.0.wrapping_add(17);
            self.0 % bound
        }
    }

    #[test]
    fn uuid_v4_sets_version_and_variant() {
        let id = uuid_v4(&mut Counter(0));
        assert_eq!(id.len(), 36);
        let parts: Vec<&str> = id.split('-').collect();
        assert_eq!(
            parts.iter().map(|p| p.len()).collect::<Vec<_>>(),
            [8, 4, 4, 4, 12]
        );
        assert!(parts[2].starts_with('4'));
        assert!(matches!(parts[3].as_bytes()[0], b'8' | b'9' | b'a' | b'b'));
        assert!(id.chars().all(|c| c == '-' || c.is_ascii_hexdigit()));
        assert!(!id.chars().any(|c| c.is_ascii_uppercase()));
    }
}
