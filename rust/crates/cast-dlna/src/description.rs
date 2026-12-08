//! 设备描述 XML（SSDP 应答里 `LOCATION` 指向的那份）的解析与控制地址解析。
//!
//! 规则照搬基线 `dlna_dart` 0.1.2 的 `DeviceInfoParser` 与
//! `DLNADevice.controlURL`，外加 KiliKili 自己的乐播兼容（原
//! `v0.1.0:lib/utils/dlna_utils.dart`）。与基线的差别只有两处，都是放宽：
//!
//! - 文本一律去首尾空白（基线只对 `URLBase` 去）。有的盒子把 `controlURL`
//!   换行缩进着写，不去的话拼出来的地址带换行，请求必然失败。
//! - XML 声明前的 BOM 与空白先剥掉再解析——严格的解析器会因此整份拒收，
//!   而这类设备在基线上是能用的。

use url::Url;

use crate::error::DlnaError;

/// 发现到的一台设备，已经把控制地址解析好。
///
/// 宿主拿着它展示与投送，不用再懂 UPnP：控制地址怎么拼、乐播那种怪写法怎么
/// 兼容，都在这一层做完。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DlnaDevice {
    /// 设备的身份，取 `URLBase`（与基线一致）。同一台设备报多个 `LOCATION`
    /// 时按它去重；宿主可以把它当列表的 key 与副标题。
    pub key: String,
    /// 设备描述的地址（SSDP `LOCATION`）。
    pub location: String,
    /// 设备名，用于展示。
    pub friendly_name: String,
    /// 如 `urn:schemas-upnp-org:device:MediaRenderer:1`。
    pub device_type: String,
    /// AVTransport 服务的控制地址（绝对 URL）。`None` 表示这台设备没有声明
    /// 该服务（路由器、NAS 之类也会应答 `ssdp:all`），投送会失败。
    ///
    /// 这类设备**仍然列出来**：基线就是这么做的，筛掉它们会让「为什么我的
    /// 盒子不见了」无从排查。
    pub av_transport_url: Option<String>,
}

/// 描述里的一个服务。
#[derive(Debug, Clone, PartialEq, Eq)]
struct Service {
    service_type: String,
    service_id: String,
    control_url: String,
}

/// 解析设备描述。
///
/// # Errors
/// 不是合法 XML，或里面一个 `device` 都没有 → `Protocol`。
pub fn parse_description(xml: &str, location: &str) -> Result<DlnaDevice, DlnaError> {
    let location_url = Url::parse(location)
        .map_err(|e| DlnaError::protocol(format!("LOCATION 不是合法地址: {e}")))?;
    let text = xml.trim_start_matches('\u{feff}').trim_start();
    let doc = roxmltree::Document::parse(text)
        .map_err(|e| DlnaError::protocol(format!("设备描述不是合法 XML: {e}")))?;

    let url_base = doc
        .descendants()
        .find(|n| n.has_tag_name_local("URLBase"))
        .map(|n| inner_text(&n))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| url_base_from_location(&location_url));

    let device = pick_device(&doc).ok_or_else(|| DlnaError::protocol("设备描述里没有 device"))?;
    let services = services(&device);
    let av_transport_url = control_url(&url_base, &services, "AVTransport");

    Ok(DlnaDevice {
        key: url_base,
        location: location.to_owned(),
        friendly_name: direct_text(&device, "friendlyName"),
        device_type: direct_text(&device, "deviceType"),
        av_transport_url,
    })
}

/// 一份描述里可能嵌着好几台 `device`（根设备 + 内嵌设备）。优先挑渲染器，
/// 其次挑有 AVTransport 的，都没有就取第一个——与基线 `_pickDevice` 同序。
fn pick_device<'a, 'i>(doc: &'a roxmltree::Document<'i>) -> Option<roxmltree::Node<'a, 'i>> {
    let devices: Vec<_> = doc
        .descendants()
        .filter(|n| n.has_tag_name_local("device"))
        .collect();
    devices
        .iter()
        .find(|d| direct_text(d, "deviceType").contains("MediaRenderer"))
        .or_else(|| {
            devices.iter().find(|d| {
                services(d).iter().any(|s| {
                    s.service_type.contains("AVTransport") || s.service_id.contains("AVTransport")
                })
            })
        })
        .or_else(|| devices.first())
        .copied()
}

/// 只看本设备直属的 `serviceList/service`，不下钻到内嵌设备。
fn services(device: &roxmltree::Node<'_, '_>) -> Vec<Service> {
    device
        .children()
        .filter(|n| n.has_tag_name_local("serviceList"))
        .flat_map(|list| list.children().filter(|n| n.has_tag_name_local("service")))
        .map(|s| Service {
            service_type: direct_text(&s, "serviceType"),
            service_id: direct_text(&s, "serviceId"),
            control_url: direct_text(&s, "controlURL"),
        })
        .collect()
}

/// 某个服务的控制地址，解析成绝对 URL。
///
/// 匹配按「`serviceId` 或 `serviceType` 包含该名字」取第一个，与基线一致
/// ——有的设备 `serviceType` 写错、`serviceId` 是对的，反过来的也有。
fn control_url(url_base: &str, services: &[Service], name: &str) -> Option<String> {
    let service = services
        .iter()
        .find(|s| s.service_id.contains(name) || s.service_type.contains(name))?;
    resolve_control_url(url_base, &service.control_url)
}

/// 乐播（Lebo）旧固件的 `controlURL` 前缀。
const LEBO_PREFIX: &str = "_urn:schemas-upnp-org:service:";

/// 把 `controlURL` 相对 `URLBase` 解析成绝对地址。
///
/// **乐播兼容**（原 `v0.1.0:lib/utils/dlna_utils.dart`，上游 #3507）：乐播的旧固件
/// 把 `controlURL` 写成 `_urn:schemas-upnp-org:service:AVTransport_control`
/// 这种没有斜杠的形状。按 RFC 3986 它会被当成一个 scheme 为 `_urn` 的绝对
/// URI（基线直接抛 FormatException），而设备的本意是相对路径，所以补成
/// `./_urn:...` 再解析。端口取设备自己报的 `URLBase`，不猜。
#[must_use]
pub fn resolve_control_url(url_base: &str, control_url: &str) -> Option<String> {
    if control_url.starts_with("http://") || control_url.starts_with("https://") {
        return Some(control_url.to_owned());
    }
    let path = if control_url.starts_with(LEBO_PREFIX) {
        format!("./{control_url}")
    } else {
        control_url.to_owned()
    };
    let base = if url_base.ends_with('/') {
        url_base.to_owned()
    } else {
        format!("{url_base}/")
    };
    Url::parse(&base)
        .and_then(|b| b.join(&path))
        .ok()
        .map(String::from)
}

/// 描述里没有 `URLBase` 时，从 `LOCATION` 推：取到最后一个斜杠为止的目录。
/// 路径为空或只有 `/` 时只留 origin（不带斜杠），与基线逐字一致。
fn url_base_from_location(location: &Url) -> String {
    let origin = location.origin().ascii_serialization();
    let path = location.path();
    if path.is_empty() || path == "/" {
        return origin;
    }
    let dir = if path.ends_with('/') {
        path
    } else {
        match path.rfind('/') {
            Some(i) if i > 0 => &path[..=i],
            _ => "/",
        }
    };
    format!("{origin}{dir}")
}

fn direct_text(node: &roxmltree::Node<'_, '_>, name: &str) -> String {
    node.children()
        .find(|n| n.has_tag_name_local(name))
        .map(|n| inner_text(&n))
        .unwrap_or_default()
}

pub(crate) fn inner_text(node: &roxmltree::Node<'_, '_>) -> String {
    node.descendants()
        .filter(roxmltree::Node::is_text)
        .filter_map(|n| n.text())
        .collect::<String>()
        .trim()
        .to_owned()
}

/// 按本地名匹配元素，忽略命名空间前缀。设备描述用默认命名空间，SOAP 应答
/// 却各家前缀不一（`u:`、`m:`，甚至没有）。
pub(crate) trait LocalName {
    fn has_tag_name_local(&self, name: &str) -> bool;
}

impl LocalName for roxmltree::Node<'_, '_> {
    fn has_tag_name_local(&self, name: &str) -> bool {
        self.is_element() && self.tag_name().name() == name
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    const LOCATION: &str = "http://192.0.2.10:49152/dmr/description.xml";

    fn describe(services: &str, url_base: &str) -> String {
        format!(
            r#"<?xml version="1.0"?>
<root xmlns="urn:schemas-upnp-org:device-1-0">
  {url_base}
  <device>
    <deviceType>urn:schemas-upnp-org:device:MediaRenderer:1</deviceType>
    <friendlyName>客厅电视</friendlyName>
    <serviceList>{services}</serviceList>
  </device>
</root>"#
        )
    }

    fn av(control: &str) -> String {
        format!(
            "<service><serviceType>urn:schemas-upnp-org:service:AVTransport:1</serviceType>\
             <serviceId>urn:upnp-org:serviceId:AVTransport</serviceId>\
             <controlURL>{control}</controlURL></service>"
        )
    }

    #[test]
    fn resolves_relative_control_url_against_location_dir() {
        let d = parse_description(&describe(&av("upnp/control/AVTransport"), ""), LOCATION)
            .expect("合法描述");
        assert_eq!(d.key, "http://192.0.2.10:49152/dmr/");
        assert_eq!(d.friendly_name, "客厅电视");
        assert_eq!(
            d.av_transport_url.as_deref(),
            Some("http://192.0.2.10:49152/dmr/upnp/control/AVTransport")
        );
    }

    #[test]
    fn url_base_wins_over_location() {
        let d = parse_description(
            &describe(
                &av("/AVTransport/control"),
                "<URLBase> http://192.0.2.11:8080 </URLBase>",
            ),
            LOCATION,
        )
        .expect("合法描述");
        assert_eq!(d.key, "http://192.0.2.11:8080");
        assert_eq!(
            d.av_transport_url.as_deref(),
            Some("http://192.0.2.11:8080/AVTransport/control")
        );
    }

    /// 原 `v0.1.0:test/utils/dlna_utils_test.dart` 的三组用例，随兼容逻辑一起搬来。
    #[test]
    fn lebo_control_url_is_treated_as_relative_path() {
        for service in ["AVTransport", "RenderingControl"] {
            assert_eq!(
                resolve_control_url(
                    "http://192.0.2.1:54321",
                    &format!("_urn:schemas-upnp-org:service:{service}_control"),
                )
                .as_deref(),
                Some(
                    format!(
                        "http://192.0.2.1:54321/_urn:schemas-upnp-org:service:{service}_control"
                    )
                    .as_str()
                ),
            );
        }
    }

    #[test]
    fn standard_control_urls_keep_their_resolution() {
        let base = "http://192.0.2.1:49152";
        for (path, want) in [
            (
                "/upnp/control/AVTransport",
                "http://192.0.2.1:49152/upnp/control/AVTransport",
            ),
            (
                "upnp/control/AVTransport",
                "http://192.0.2.1:49152/upnp/control/AVTransport",
            ),
            (
                "http://192.0.2.2:1234/control",
                "http://192.0.2.2:1234/control",
            ),
            ("https://example.com/control", "https://example.com/control"),
        ] {
            assert_eq!(
                resolve_control_url(base, path).as_deref(),
                Some(want),
                "{path}"
            );
        }
    }

    #[test]
    fn prefers_renderer_among_embedded_devices_and_tolerates_bom() {
        let xml = format!(
            "\u{feff}\n<root xmlns=\"urn:schemas-upnp-org:device-1-0\"><device>\
             <deviceType>urn:schemas-upnp-org:device:Basic:1</deviceType>\
             <friendlyName>根设备</friendlyName><deviceList><device>\
             <deviceType>urn:schemas-upnp-org:device:MediaRenderer:1</deviceType>\
             <friendlyName>渲染器</friendlyName><serviceList>{}</serviceList>\
             </device></deviceList></device></root>",
            av("/av")
        );
        let d = parse_description(&xml, "http://192.0.2.3/desc.xml").expect("合法描述");
        assert_eq!(d.friendly_name, "渲染器");
        assert_eq!(d.key, "http://192.0.2.3/");
        assert_eq!(d.av_transport_url.as_deref(), Some("http://192.0.2.3/av"));
    }

    #[test]
    fn device_without_av_transport_is_listed_but_not_castable() {
        let d = parse_description(&describe("", ""), "http://192.0.2.4:80").expect("合法描述");
        assert_eq!(d.key, "http://192.0.2.4");
        assert_eq!(d.av_transport_url, None);
    }

    #[test]
    fn rejects_non_xml() {
        assert!(parse_description("not xml", LOCATION).is_err());
    }
}
