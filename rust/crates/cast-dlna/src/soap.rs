//! AVTransport 的 SOAP 请求体与应答解析。纯函数，不碰网络。
//!
//! 请求体逐字照搬基线 `dlna_dart` 0.1.2 的 `XmlText`：信封写法、`InstanceID`
//! 恒为 0、DIDL-Lite 元数据的每个字段（包括那个拼错的 `unknow`）。有的电视
//! 只认这一种写法，没设备可测时不要「整理」它。
//!
//! 刻意没搬的：基线 `setPlayURLXml` 里斗鱼直播间的特判（`http://<房间号>?douyu`
//! 改写标题）。本应用不投斗鱼，留着只会让人以为有调用方。

use crate::description::{LocalName, inner_text};
use crate::error::DlnaError;

const AV_TRANSPORT: &str = "AVTransport";

/// `SOAPAction` 请求头的值（含引号，规范要求）。
#[must_use]
pub fn soap_action(action: &str) -> String {
    format!("\"urn:schemas-upnp-org:service:{AV_TRANSPORT}:1#{action}\"")
}

fn envelope(action: &str, extra: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\" standalone=\"yes\"?>\
         <s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" \
         s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\">\
         <s:Body>\
         <u:{action} xmlns:u=\"urn:schemas-upnp-org:service:{AV_TRANSPORT}:1\">\
         <InstanceID>0</InstanceID>{extra}\
         </u:{action}>\
         </s:Body></s:Envelope>"
    )
}

/// XML 文本转义，与基线 `htmlEncode` 同一张表（含单双引号）。
#[must_use]
pub fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\'', "&#39;")
        .replace('"', "&quot;")
}

/// `SetAVTransportURI` 的请求体。
///
/// `title` 为空时用地址代替——有的电视在没有标题时拒收。`now_unix_ms` 进
/// DIDL 的 `dc:date`，由调用方给出，好让请求体可被测试固定。
///
/// 元数据要**转义两次**：DIDL 本身是 XML，它又作为 `CurrentURIMetaData` 的
/// 文本嵌进 SOAP 信封。少转一次，电视会把 DIDL 当成信封的子元素，表现是
/// 有的电视能播、有的报 402（参数无效）。
#[must_use]
pub fn set_av_transport_uri(url: &str, title: &str, now_unix_ms: i64) -> String {
    let title = xml_escape(if title.is_empty() { url } else { title });
    let url = xml_escape(url);
    // 恒为视频：投屏只投整段视频流。基线默认的 `VideoMime.any` 也是这一组。
    let didl = format!(
        "<DIDL-Lite xmlns=\"urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/\" \
         xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
         xmlns:upnp=\"urn:schemas-upnp-org:metadata-1-0/upnp/\" \
         xmlns:dlna=\"urn:schemas-dlna-org:metadata-1-0/\">\
         <item id=\"id\" parentID=\"0\" restricted=\"0\">\
         <dc:title>{title}</dc:title><upnp:artist>unknow</upnp:artist>\
         <dc:date>{date}</dc:date><upnp:class>object.item.videoItem</upnp:class>\
         <res protocolInfo=\"http-get:*:*:*\">{url}</res></item>\
         </DIDL-Lite>",
        date = iso8601_utc(now_unix_ms),
    );
    envelope(
        "SetAVTransportURI",
        &format!(
            "<CurrentURI>{url}</CurrentURI><CurrentURIMetaData>{}</CurrentURIMetaData>",
            xml_escape(&didl)
        ),
    )
}

#[must_use]
pub fn play() -> String {
    envelope("Play", "<Speed>1</Speed>")
}

#[must_use]
pub fn pause() -> String {
    envelope("Pause", "")
}

#[must_use]
pub fn stop() -> String {
    envelope("Stop", "")
}

/// 跳到绝对位置（相对本曲开头，`REL_TIME`）。
#[must_use]
pub fn seek(position_secs: u64) -> String {
    envelope(
        "Seek",
        &format!(
            "<Unit>REL_TIME</Unit><Target>{}</Target>",
            format_hms(position_secs)
        ),
    )
}

#[must_use]
pub fn get_position_info() -> String {
    envelope("GetPositionInfo", "")
}

#[must_use]
pub fn get_transport_info() -> String {
    envelope("GetTransportInfo", "")
}

/// `GetPositionInfo` 的结果。时间已换算成秒；设备报 `NOT_IMPLEMENTED` 或
/// 缺字段时为 0（与基线的默认值 `00:00:00` 等价）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PositionInfo {
    pub track_duration_secs: u64,
    pub rel_time_secs: u64,
    pub track_uri: String,
}

/// 传输状态，UPnP AVTransport 规范的 `TransportState` 归成宿主要用的几类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportState {
    Playing,
    /// `PAUSED_PLAYBACK`（以及极少见的 `PAUSED_RECORDING`）。
    Paused,
    Stopped,
    /// 正在缓冲 / 切换，常见于刚 `SetAVTransportURI` 之后。
    Transitioning,
    /// `NO_MEDIA_PRESENT`：还没投或已被别人清掉。
    NoMedia,
    /// 设备报了规范外的值，原文见 [`TransportInfo::raw_state`]。
    Unknown,
}

impl TransportState {
    fn from_raw(raw: &str) -> Self {
        match raw {
            "PLAYING" => Self::Playing,
            "PAUSED_PLAYBACK" | "PAUSED_RECORDING" => Self::Paused,
            "STOPPED" => Self::Stopped,
            "TRANSITIONING" => Self::Transitioning,
            "NO_MEDIA_PRESENT" => Self::NoMedia,
            _ => Self::Unknown,
        }
    }
}

/// `GetTransportInfo` 的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransportInfo {
    pub state: TransportState,
    /// 设备原样报的 `CurrentTransportState`，排查用。
    pub raw_state: String,
    /// `CurrentTransportStatus`：`OK` 或 `ERROR_OCCURRED`。
    pub status: String,
}

/// 解析 `GetPositionInfo` 应答。
///
/// # Errors
/// 不是合法 XML → `Protocol`。
pub fn parse_position_info(xml: &str) -> Result<PositionInfo, DlnaError> {
    let doc = parse(xml)?;
    Ok(PositionInfo {
        track_duration_secs: parse_hms(&tag(&doc, "TrackDuration")),
        rel_time_secs: parse_hms(&tag(&doc, "RelTime")),
        track_uri: tag(&doc, "TrackURI"),
    })
}

/// 解析 `GetTransportInfo` 应答。
///
/// # Errors
/// 不是合法 XML → `Protocol`。
pub fn parse_transport_info(xml: &str) -> Result<TransportInfo, DlnaError> {
    let doc = parse(xml)?;
    let raw_state = tag(&doc, "CurrentTransportState");
    Ok(TransportInfo {
        state: TransportState::from_raw(&raw_state),
        raw_state,
        status: tag(&doc, "CurrentTransportStatus"),
    })
}

/// 从 SOAP Fault 里取 UPnP 的 `errorCode` 与 `errorDescription`。不是 Fault
/// 或解析不了时两者都是 `None`。
#[must_use]
pub fn parse_fault(xml: &str) -> (Option<i64>, Option<String>) {
    let Ok(doc) = parse(xml) else {
        return (None, None);
    };
    let code = tag(&doc, "errorCode").parse().ok();
    let desc = Some(tag(&doc, "errorDescription")).filter(|s| !s.is_empty());
    (code, desc)
}

fn parse(xml: &str) -> Result<roxmltree::Document<'_>, DlnaError> {
    roxmltree::Document::parse(xml.trim_start_matches('\u{feff}').trim_start())
        .map_err(|e| DlnaError::protocol(format!("设备应答不是合法 XML: {e}")))
}

fn tag(doc: &roxmltree::Document<'_>, name: &str) -> String {
    doc.descendants()
        .find(|n| n.has_tag_name_local(name))
        .map(|n| inner_text(&n))
        .unwrap_or_default()
}

/// `H+:MM:SS[.F+]` → 秒。
///
/// 每段取前导数字、小数部分舍掉。基线逐段 `int.tryParse`，遇到
/// `00:01:02.500` 这种带毫秒的写法最后一段解析失败、整段算 0，进度条会在
/// 那几台电视上一跳一跳；这里不跟。
#[must_use]
pub fn parse_hms(text: &str) -> u64 {
    text.split(':').fold(0, |sum, part| {
        let digits: String = part
            .trim()
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        sum * 60 + digits.parse::<u64>().unwrap_or(0)
    })
}

/// 秒 → `HH:MM:SS`（小时不封顶）。
#[must_use]
pub fn format_hms(secs: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}",
        secs / 3600,
        secs % 3600 / 60,
        secs % 60
    )
}

/// Unix 毫秒 → `YYYY-MM-DDTHH:MM:SS.mmmZ`。
///
/// 只为 DIDL 的 `dc:date` 手写一个，不为它引入日期库。算法是 Howard Hinnant
/// 的 `civil_from_days`。
fn iso8601_utc(unix_ms: i64) -> String {
    let secs = unix_ms.div_euclid(1000);
    let ms = unix_ms.rem_euclid(1000);
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{ms:03}Z",
        tod / 3600,
        tod % 3600 / 60,
        tod % 60
    )
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn didl_metadata_is_escaped_inside_the_soap_text() {
        // 原 `v0.1.0:test/utils/dlna_utils_test.dart` 的最后一条，随实现一起搬来。
        let soap = set_av_transport_uri("https://example.com/video.mp4?a=1&b=2", "Test & TV", 0);
        assert!(soap.contains("<CurrentURIMetaData>&lt;DIDL-Lite"));
        assert!(!soap.contains("<CurrentURIMetaData><DIDL-Lite"));
        assert!(soap.contains("Test &amp;amp; TV"));
        assert!(
            soap.contains("<CurrentURI>https://example.com/video.mp4?a=1&amp;b=2</CurrentURI>")
        );
    }

    #[test]
    fn empty_title_falls_back_to_url() {
        let soap = set_av_transport_uri("http://x/v.mp4", "", 0);
        assert!(soap.contains("&lt;dc:title&gt;http://x/v.mp4&lt;/dc:title&gt;"));
    }

    #[test]
    fn envelopes_match_the_baseline_bytes() {
        assert_eq!(
            play(),
            "<?xml version=\"1.0\" encoding=\"utf-8\" standalone=\"yes\"?>\
             <s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" \
             s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body>\
             <u:Play xmlns:u=\"urn:schemas-upnp-org:service:AVTransport:1\">\
             <InstanceID>0</InstanceID><Speed>1</Speed></u:Play></s:Body></s:Envelope>"
        );
        assert!(seek(3725).contains("<Unit>REL_TIME</Unit><Target>01:02:05</Target>"));
        assert_eq!(
            soap_action("Play"),
            "\"urn:schemas-upnp-org:service:AVTransport:1#Play\""
        );
    }

    #[test]
    fn dc_date_is_iso8601_utc() {
        assert_eq!(iso8601_utc(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso8601_utc(1_796_037_750_123), "2026-11-30T11:22:30.123Z");
        assert_eq!(iso8601_utc(951_782_400_000), "2000-02-29T00:00:00.000Z");
    }

    #[test]
    fn parses_position_with_fractional_seconds() {
        let xml = r#"<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/"><s:Body>
            <u:GetPositionInfoResponse xmlns:u="urn:schemas-upnp-org:service:AVTransport:1">
            <Track>1</Track><TrackDuration>00:03:33</TrackDuration>
            <TrackURI>http://x/v.mp4</TrackURI><RelTime>00:01:02.500</RelTime>
            <AbsTime>NOT_IMPLEMENTED</AbsTime></u:GetPositionInfoResponse></s:Body></s:Envelope>"#;
        assert_eq!(
            parse_position_info(xml).expect("合法应答"),
            PositionInfo {
                track_duration_secs: 213,
                rel_time_secs: 62,
                track_uri: "http://x/v.mp4".into(),
            }
        );
        assert_eq!(parse_hms("NOT_IMPLEMENTED"), 0);
    }

    #[test]
    fn parses_transport_state_and_fault() {
        let xml = r#"<Envelope><Body><m:GetTransportInfoResponse xmlns:m="urn:x">
            <CurrentTransportState>PAUSED_PLAYBACK</CurrentTransportState>
            <CurrentTransportStatus>OK</CurrentTransportStatus>
            </m:GetTransportInfoResponse></Body></Envelope>"#;
        let info = parse_transport_info(xml).expect("合法应答");
        assert_eq!(info.state, TransportState::Paused);
        assert_eq!(info.raw_state, "PAUSED_PLAYBACK");

        let fault = r#"<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/"><s:Body>
            <s:Fault><detail><UPnPError xmlns="urn:schemas-upnp-org:control-1-0">
            <errorCode>701</errorCode><errorDescription>Transition not available</errorDescription>
            </UPnPError></detail></s:Fault></s:Body></s:Envelope>"#;
        assert_eq!(
            parse_fault(fault),
            (Some(701), Some("Transition not available".into()))
        );
        assert_eq!(parse_fault("<html/>"), (None, None));
    }
}
