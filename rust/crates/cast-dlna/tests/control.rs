//! 对着本机的桩 HTTP 服务端跑一遍控制动作，钉住请求面（方法、头、体）。

#![allow(clippy::expect_used)]

use cast_dlna::{DlnaClient, DlnaErrorKind, TransportState};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

/// 收一个请求、回一个固定应答，把原始请求交回测试。
async fn stub(status: &'static str, body: &'static str) -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let (tx, rx) = mpsc::channel(4);
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = listener.accept().await else {
                return;
            };
            let mut req = Vec::new();
            let mut buf = [0u8; 4096];
            // 读到头结束再按 Content-Length 读体。
            loop {
                let n = s.read(&mut buf).await.expect("read");
                req.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&req).to_string();
                if let Some(head_end) = text.find("\r\n\r\n") {
                    let len = text[..head_end]
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().expect("长度"))
                        })
                        .unwrap_or(0);
                    if req.len() >= head_end + 4 + len {
                        break;
                    }
                }
                if n == 0 {
                    break;
                }
            }
            let resp = format!(
                "HTTP/1.1 {status}\r\nContent-Type: text/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            s.write_all(resp.as_bytes()).await.expect("write");
            let _ = tx.send(String::from_utf8_lossy(&req).to_string()).await;
        }
    });
    (format!("http://{addr}"), rx)
}

#[tokio::test]
async fn play_sends_the_soap_action_header_and_body() {
    let (base, mut rx) = stub("200 OK", "<ok/>").await;
    let client = DlnaClient::new().expect("client");
    client.play(&format!("{base}/ctl")).await.expect("播放成功");
    let req = rx.recv().await.expect("收到请求");
    let lower = req.to_ascii_lowercase();
    assert!(req.starts_with("POST /ctl HTTP/1.1\r\n"), "{req}");
    assert!(lower.contains("soapaction: \"urn:schemas-upnp-org:service:avtransport:1#play\""));
    assert!(lower.contains("content-type: text/xml; charset=\"utf-8\""));
    assert!(req.contains("<InstanceID>0</InstanceID><Speed>1</Speed>"));
}

#[tokio::test]
async fn cast_sets_uri_then_plays() {
    let (base, mut rx) = stub("200 OK", "<ok/>").await;
    let client = DlnaClient::new().expect("client");
    client
        .cast(
            &format!("{base}/ctl"),
            None,
            "http://cdn.example/v.mp4",
            "标题",
        )
        .await
        .expect("投送成功");
    let first = rx.recv().await.expect("第一个请求");
    let second = rx.recv().await.expect("第二个请求");
    assert!(first.contains("#SetAVTransportURI"));
    assert!(first.contains("<CurrentURI>http://cdn.example/v.mp4</CurrentURI>"));
    assert!(second.contains("#Play"));
}

#[tokio::test]
async fn soap_fault_becomes_a_remote_error_with_upnp_code() {
    let (base, _rx) = stub(
        "500 Internal Server Error",
        "<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body><s:Fault>\
         <detail><UPnPError><errorCode>701</errorCode>\
         <errorDescription>Transition not available</errorDescription></UPnPError></detail>\
         </s:Fault></s:Body></s:Envelope>",
    )
    .await;
    let client = DlnaClient::new().expect("client");
    let err = client
        .pause(&format!("{base}/ctl"))
        .await
        .expect_err("应失败");
    assert_eq!(err.kind, DlnaErrorKind::Remote);
    assert_eq!(err.code, Some(701));
    assert!(err.detail.contains("Transition not available"));
}

#[tokio::test]
async fn transport_info_is_parsed() {
    let (base, _rx) = stub(
        "200 OK",
        "<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body>\
         <u:GetTransportInfoResponse xmlns:u=\"urn:schemas-upnp-org:service:AVTransport:1\">\
         <CurrentTransportState>PLAYING</CurrentTransportState>\
         <CurrentTransportStatus>OK</CurrentTransportStatus>\
         <CurrentSpeed>1</CurrentSpeed></u:GetTransportInfoResponse></s:Body></s:Envelope>",
    )
    .await;
    let client = DlnaClient::new().expect("client");
    let info = client
        .transport_info(&format!("{base}/ctl"))
        .await
        .expect("查询成功");
    assert_eq!(info.state, TransportState::Playing);
}

#[tokio::test]
async fn description_is_fetched_and_resolved() {
    let (base, _rx) = stub(
        "200 OK",
        "<root xmlns=\"urn:schemas-upnp-org:device-1-0\"><device>\
         <deviceType>urn:schemas-upnp-org:device:MediaRenderer:1</deviceType>\
         <friendlyName>乐播投屏</friendlyName><serviceList><service>\
         <serviceType>urn:schemas-upnp-org:service:AVTransport:1</serviceType>\
         <serviceId>urn:upnp-org:serviceId:AVTransport</serviceId>\
         <controlURL>_urn:schemas-upnp-org:service:AVTransport_control</controlURL>\
         </service></serviceList></device></root>",
    )
    .await;
    let client = DlnaClient::new().expect("client");
    let device = client
        .fetch_description(&format!("{base}/description.xml"))
        .await
        .expect("拉描述成功");
    assert_eq!(device.friendly_name, "乐播投屏");
    assert_eq!(
        device.av_transport_url,
        Some(format!(
            "{base}/_urn:schemas-upnp-org:service:AVTransport_control"
        ))
    );
}
