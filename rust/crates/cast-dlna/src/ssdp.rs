//! SSDP 报文：M-SEARCH 怎么发、应答与 NOTIFY 怎么读。纯函数，不碰套接字。
//!
//! 节奏与报文逐字照搬基线 `dlna_dart` 0.1.2（`DLNAManager._sendSearchRequest`、
//! `_SsdpPacket.parse`）。它在各家电视上跑过一轮，乐播那条兼容就是实测出来的；
//! 这里没有更多设备可测，改动报文等于丢掉那份实测。

use std::net::{Ipv4Addr, SocketAddrV4};

/// SSDP 组播地址与端口。
pub const MULTICAST_ADDR: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(239, 255, 255, 250), 1900);

const ST_ALL: &str = "ssdp:all";
const ST_RENDERER: &str = "urn:schemas-upnp-org:device:MediaRenderer:1";
const ST_AV_TRANSPORT: &str = "urn:schemas-upnp-org:service:AVTransport:1";

/// 第 `round` 轮（从 0 起）要搜哪些 ST。
///
/// 首轮三种一起发、`MX: 1`，让响应快的设备尽早出现；之后每 2 秒一轮、每轮
/// 只发一种，按 `ssdp:all → 渲染器 → AVTransport → 渲染器 → AVTransport`
/// 循环、`MX: 3`。只搜 `ssdp:all` 时，路由器、NAS 之类的应答会把廉价电视
/// 的那一条挤掉；只搜渲染器又会漏掉不按规范报 deviceType 的盒子。
#[must_use]
pub fn search_targets(round: u32) -> &'static [&'static str] {
    if round == 0 {
        return &[ST_ALL, ST_RENDERER, ST_AV_TRANSPORT];
    }
    match round % 5 {
        0 => &[ST_ALL],
        1 | 3 => &[ST_RENDERER],
        _ => &[ST_AV_TRANSPORT],
    }
}

/// 一条 M-SEARCH 报文。
#[must_use]
pub fn m_search(st: &str, round: u32) -> String {
    let mx = if round == 0 { 1 } else { 3 };
    format!(
        "M-SEARCH * HTTP/1.1\r\n\
         HOST: 239.255.255.250:1900\r\n\
         ST: {st}\r\n\
         MX: {mx}\r\n\
         MAN: \"ssdp:discover\"\r\n\r\n"
    )
}

/// 收到的一条 SSDP 报文里我们关心的部分。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SsdpMessage {
    /// 设备描述的地址。可能为空（有的 byebye 不带）。
    pub location: String,
    /// `NTS: ssdp:byebye`：设备在下线。
    pub byebye: bool,
}

/// 解析一条报文。只认 M-SEARCH 的应答（`HTTP/1.x`）与 `NOTIFY`；别人发出的
/// M-SEARCH 也会被 1900 端口收到，要丢掉。
#[must_use]
pub fn parse_message(message: &str) -> Option<SsdpMessage> {
    let mut lines = message.trim().split('\n');
    let method = lines.next()?.trim().split(' ').next().unwrap_or_default();
    if !matches!(method, "NOTIFY" | "HTTP/1.1" | "HTTP/1.0") {
        return None;
    }
    let mut location = String::new();
    let mut byebye = false;
    for line in lines {
        let line = line.trim();
        // 冒号在首位的行没有键名，基线（`idx <= 0`）同样跳过。
        let Some((key, value)) = line.split_once(':').filter(|(k, _)| !k.is_empty()) else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        if key.eq_ignore_ascii_case("LOCATION") {
            location = value.to_owned();
        } else if key.eq_ignore_ascii_case("NTS") {
            byebye = value.eq_ignore_ascii_case("ssdp:byebye");
        }
    }
    Some(SsdpMessage { location, byebye })
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn first_round_searches_everything_then_rotates() {
        assert_eq!(search_targets(0), [ST_ALL, ST_RENDERER, ST_AV_TRANSPORT]);
        let rotation: Vec<&str> = (1..=5).map(|r| search_targets(r)[0]).collect();
        assert_eq!(
            rotation,
            [
                ST_RENDERER,
                ST_AV_TRANSPORT,
                ST_RENDERER,
                ST_AV_TRANSPORT,
                ST_ALL
            ]
        );
    }

    #[test]
    fn m_search_matches_the_baseline_bytes() {
        assert_eq!(
            m_search(ST_ALL, 0),
            "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nST: ssdp:all\r\n\
             MX: 1\r\nMAN: \"ssdp:discover\"\r\n\r\n"
        );
        assert!(m_search(ST_RENDERER, 4).contains("MX: 3\r\n"));
    }

    #[test]
    fn reads_location_from_a_search_response() {
        let msg = "HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age=1800\r\n\
                   location: http://192.0.2.10:49152/description.xml\r\n\
                   ST: urn:schemas-upnp-org:device:MediaRenderer:1\r\n\r\n";
        assert_eq!(
            parse_message(msg),
            Some(SsdpMessage {
                location: "http://192.0.2.10:49152/description.xml".into(),
                byebye: false,
            })
        );
    }

    #[test]
    fn recognises_byebye_and_ignores_other_searches() {
        let bye = "NOTIFY * HTTP/1.1\r\nNTS: ssdp:byebye\r\nLOCATION: http://x/d.xml\r\n";
        assert!(parse_message(bye).expect("NOTIFY 要认").byebye);
        assert_eq!(parse_message(&m_search(ST_ALL, 0)), None);
        assert_eq!(parse_message("garbage"), None);
    }
}
