//! 在本机局域网里搜一轮投屏设备并打印，**只发现、不投送**。
//!
//! ```sh
//! cargo run -p cast-dlna --example discover        # 默认搜 20 秒
//! cargo run -p cast-dlna --example discover -- 5   # 搜 5 秒
//! ```

#![allow(clippy::expect_used)]

use std::time::Duration;

use cast_dlna::{Discovery, DlnaClient};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let secs = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(cast_dlna::DEFAULT_SEARCH_TIMEOUT.as_secs());
    let client = DlnaClient::new().expect("HTTP 客户端");
    let discovery = Discovery::start(client, Duration::from_secs(secs))
        .await
        .expect("开始搜索");
    loop {
        tokio::time::sleep(Duration::from_millis(500)).await;
        if !discovery.snapshot().searching {
            break;
        }
    }
    let snapshot = discovery.snapshot();
    println!("找到 {} 台设备", snapshot.devices.len());
    for d in snapshot.devices {
        println!(
            "- {} [{}]\n  key={} location={}\n  AVTransport={:?}",
            d.friendly_name, d.device_type, d.key, d.location, d.av_transport_url
        );
    }
}
