//! 设备发现：发 M-SEARCH、听应答与 NOTIFY、拉描述、维护设备表。
//!
//! 一次发现是一个后台任务，到时自动停（默认 20 秒，与基线投屏页一致），
//! 设备表停下后仍可读。宿主按需轮询 [`Discovery::snapshot`]：Flutter 经桥接
//! 每几百毫秒取一次，Slint 在自己的定时器里取。不推流是因为两端的事件循环
//! 不同，轮询一个快照对谁都一样简单，也不用操心背压。
//!
//! ## 与基线（`dlna_dart` 0.1.2 `DLNAManager` / `DeviceManager`）的差别
//!
//! - **1900 端口的监听是尽力而为。** 基线绑不上 1900 就整次失败；而
//!   M-SEARCH 的应答是单播回到发送端口的，1900 只是额外收 NOTIFY 用。别的
//!   应用占着 1900 时（Android 上常见），基线报「搜索设备失败」，这里照常搜。
//! - **组播只在默认网卡上加入。** 基线逐网卡 `joinMulticast`。逐网卡要先
//!   枚举网卡，标准库与 tokio 都没有这个口子，为它新增依赖不划算：受影响的
//!   只是「多网卡时从非默认网卡收 NOTIFY」，M-SEARCH 的发送端口两边一样，
//!   都由系统按路由选网卡。基线为 iOS 绕 Dart SDK bug 的那段 `setRawOption`
//!   在这里不需要——我们直接调 `setsockopt`。
//! - 没有 5 秒节流的推送：宿主轮询快照，节流无从谈起。

use std::collections::{HashMap, HashSet};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tokio::net::UdpSocket;
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::{Instant, MissedTickBehavior};

use crate::control::DlnaClient;
use crate::description::DlnaDevice;
use crate::error::DlnaError;
use crate::ssdp;

/// 一次发现默认持续多久。基线投屏页 20 秒后停，用户可手动刷新再搜一轮；
/// 两个宿主都用这个值，不各自写死。
pub const DEFAULT_SEARCH_TIMEOUT: Duration = Duration::from_secs(20);

/// 首轮之后每隔多久再发一轮 M-SEARCH（基线 2 秒）。
const SEARCH_INTERVAL: Duration = Duration::from_secs(2);
/// 同一轮里几种 ST 之间的间隔（基线 30 毫秒）。一口气发出去，廉价路由器
/// 会丢掉后面的组播包。
const ST_GAP: Duration = Duration::from_millis(30);
/// 多久没再应答就当设备已离开（基线 120 秒）。
const DEVICE_TTL: Duration = Duration::from_secs(120);
/// 单个 SSDP 报文的上限。规范没有规定，实际报文都在 1 KB 上下。
const RECV_BUF: usize = 8192;

/// 某一时刻的发现结果。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DiscoverySnapshot {
    /// 按首次发现的先后排列，与基线（Dart `Map` 保序）一致：列表不会因为
    /// 某台设备又应答了一次而跳位置。
    pub devices: Vec<DlnaDevice>,
    /// 还在搜。为 `false` 后设备表不再变化。
    pub searching: bool,
}

/// 一次进行中的（或已结束的）发现。drop 即停止。
#[derive(Debug)]
pub struct Discovery {
    state: Arc<Mutex<State>>,
    task: JoinHandle<()>,
}

#[derive(Debug, Default)]
struct State {
    registry: Registry,
    searching: bool,
}

impl Discovery {
    /// 开始搜索。必须在 Tokio 运行时里调用。
    ///
    /// 首轮 M-SEARCH 在返回前发出；一个包都发不出去（没联网、没有可用的
    /// 网卡）时直接报错，宿主据此提示「搜索失败」而不是空等 20 秒再说
    /// 「没有设备」。
    ///
    /// # Errors
    /// 搜索用的套接字建不起来，或首轮一个包都没发出去 → `Network`。
    pub async fn start(client: DlnaClient, timeout: Duration) -> Result<Self, DlnaError> {
        let socket = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0))
            .await
            .map_err(|e| DlnaError::network(format!("无法创建搜索套接字: {e}")))?;
        let listener = match bind_listener() {
            Ok(s) => Some(s),
            Err(e) => {
                tracing::warn!(error = %e, "SSDP 1900 端口监听失败，只靠 M-SEARCH 应答");
                None
            }
        };
        if send_round(&socket, 0).await == 0 {
            return Err(DlnaError::network("发送搜索请求失败"));
        }

        let state = Arc::new(Mutex::new(State {
            registry: Registry::default(),
            searching: true,
        }));
        let task = tokio::spawn(run(
            Arc::clone(&state),
            client,
            socket,
            listener,
            Instant::now() + timeout,
        ));
        Ok(Self { state, task })
    }

    /// 当前的设备表与是否还在搜。
    #[must_use]
    pub fn snapshot(&self) -> DiscoverySnapshot {
        let state = lock(&self.state);
        DiscoverySnapshot {
            devices: state.registry.devices(),
            searching: state.searching,
        }
    }

    /// 提前停止。设备表保留，仍可 [`Self::snapshot`]。
    pub fn stop(&self) {
        self.task.abort();
        lock(&self.state).searching = false;
    }
}

impl Drop for Discovery {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// 绑 1900 并加入组播组，用来收设备主动发的 NOTIFY（上线 / 下线）。
///
/// 先设 `SO_REUSEADDR` 再 bind：系统里常有别的 SSDP 监听者（投屏 SDK、
/// 媒体服务），不设就是 `EADDRINUSE`。基线的 Dart `RawDatagramSocket.bind`
/// 默认也设了它。
fn bind_listener() -> std::io::Result<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    socket.set_nonblocking(true)?;
    socket.bind(
        &SocketAddr::V4(SocketAddrV4::new(
            Ipv4Addr::UNSPECIFIED,
            ssdp::MULTICAST_ADDR.port(),
        ))
        .into(),
    )?;
    socket.join_multicast_v4(ssdp::MULTICAST_ADDR.ip(), &Ipv4Addr::UNSPECIFIED)?;
    UdpSocket::from_std(socket.into())
}

/// 发一轮 M-SEARCH，返回成功发出的包数。
async fn send_round(socket: &UdpSocket, round: u32) -> usize {
    let targets = ssdp::search_targets(round);
    let mut sent = 0;
    for (i, st) in targets.iter().enumerate() {
        if i > 0 {
            tokio::time::sleep(ST_GAP).await;
        }
        match socket
            .send_to(ssdp::m_search(st, round).as_bytes(), ssdp::MULTICAST_ADDR)
            .await
        {
            Ok(_) => sent += 1,
            Err(e) => tracing::debug!(error = %e, st, "M-SEARCH 发送失败"),
        }
    }
    sent
}

async fn run(
    state: Arc<Mutex<State>>,
    client: DlnaClient,
    socket: UdpSocket,
    listener: Option<UdpSocket>,
    deadline: Instant,
) {
    let mut tick = tokio::time::interval_at(Instant::now() + SEARCH_INTERVAL, SEARCH_INTERVAL);
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut round = 1;
    let mut inflight: HashSet<String> = HashSet::new();
    let mut fetches: JoinSet<(String, Result<DlnaDevice, DlnaError>)> = JoinSet::new();
    let mut buf = vec![0u8; RECV_BUF];
    let mut listen_buf = vec![0u8; RECV_BUF];

    loop {
        let message = tokio::select! {
            () = tokio::time::sleep_until(deadline) => break,
            _ = tick.tick() => {
                send_round(&socket, round).await;
                round += 1;
                lock(&state).registry.expire(Instant::now());
                None
            }
            r = socket.recv_from(&mut buf) => match r {
                Ok((n, _)) => Some(String::from_utf8_lossy(&buf[..n]).into_owned()),
                // Windows 会把 ICMP 端口不可达报成一次 recv 失败，忽略即可。
                Err(_) => None,
            },
            r = recv_optional(listener.as_ref(), &mut listen_buf) => match r {
                Ok(n) => Some(String::from_utf8_lossy(&listen_buf[..n]).into_owned()),
                Err(_) => None,
            },
            Some(joined) = fetches.join_next(), if !fetches.is_empty() => {
                if let Ok((location, result)) = joined {
                    inflight.remove(&location);
                    match result {
                        Ok(device) => lock(&state).registry.insert(&location, device, Instant::now()),
                        // 描述拉不到的设备不进表，下一轮应答时再试——基线同样静默跳过。
                        Err(e) => tracing::debug!(error = %e, "拉设备描述失败"),
                    }
                }
                None
            }
        };
        let Some(msg) = message.as_deref().and_then(ssdp::parse_message) else {
            continue;
        };
        if msg.byebye {
            lock(&state).registry.remove_location(&msg.location);
            continue;
        }
        if msg.location.is_empty() || lock(&state).registry.touch(&msg.location, Instant::now()) {
            continue;
        }
        if inflight.insert(msg.location.clone()) {
            let client = client.clone();
            let location = msg.location;
            fetches.spawn(async move {
                let result = client.fetch_description(&location).await;
                (location, result)
            });
        }
    }
    lock(&state).searching = false;
}

/// 没有监听套接字时永远不就绪，好让 `select!` 的这一支自然退出竞争。
async fn recv_optional(socket: Option<&UdpSocket>, buf: &mut [u8]) -> std::io::Result<usize> {
    match socket {
        Some(s) => s.recv_from(buf).await.map(|(n, _)| n),
        None => std::future::pending().await,
    }
}

/// 设备表。纯数据结构，时间由调用方给，便于测试。
#[derive(Debug, Default)]
struct Registry {
    entries: Vec<Entry>,
    /// `LOCATION` → 设备 key。同一台设备可能从多个地址应答（多网卡、IPv4 与
    /// 回环），按 key 去重；下线时只有它的最后一个地址都走了才删设备。
    location_keys: HashMap<String, String>,
}

#[derive(Debug)]
struct Entry {
    device: DlnaDevice,
    last_seen: Instant,
}

impl Registry {
    /// 已知地址再次应答：刷新活跃时间，返回 `true`（不必再拉描述）。
    fn touch(&mut self, location: &str, now: Instant) -> bool {
        let Some(key) = self.location_keys.get(location) else {
            return false;
        };
        match self.entries.iter_mut().find(|e| &e.device.key == key) {
            Some(entry) => {
                entry.last_seen = now;
                true
            }
            None => false,
        }
    }

    /// 同 key 已有设备时保留先到的那份（基线 `putIfAbsent`），只刷新活跃时间。
    fn insert(&mut self, location: &str, device: DlnaDevice, now: Instant) {
        self.location_keys
            .insert(location.to_owned(), device.key.clone());
        match self.entries.iter_mut().find(|e| e.device.key == device.key) {
            Some(entry) => entry.last_seen = now,
            None => self.entries.push(Entry {
                device,
                last_seen: now,
            }),
        }
    }

    fn remove_location(&mut self, location: &str) {
        let Some(key) = self.location_keys.remove(location) else {
            return;
        };
        if self.location_keys.values().any(|k| k == &key) {
            return;
        }
        self.entries.retain(|e| e.device.key != key);
    }

    fn expire(&mut self, now: Instant) {
        self.entries
            .retain(|e| now.saturating_duration_since(e.last_seen) <= DEVICE_TTL);
        let entries = &self.entries;
        self.location_keys
            .retain(|_, key| entries.iter().any(|e| &e.device.key == key));
    }

    fn devices(&self) -> Vec<DlnaDevice> {
        self.entries.iter().map(|e| e.device.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(key: &str) -> DlnaDevice {
        DlnaDevice {
            key: key.into(),
            location: format!("{key}/desc.xml"),
            friendly_name: key.into(),
            device_type: String::new(),
            av_transport_url: None,
        }
    }

    #[test]
    fn keeps_first_seen_order_and_dedups_by_key() {
        let now = Instant::now();
        let mut r = Registry::default();
        r.insert("http://a/1.xml", device("http://a"), now);
        r.insert("http://b/1.xml", device("http://b"), now);
        r.insert("http://a/2.xml", device("http://a"), now);
        let keys: Vec<String> = r.devices().into_iter().map(|d| d.key).collect();
        assert_eq!(keys, ["http://a", "http://b"]);
        assert!(r.touch("http://a/2.xml", now));
        assert!(!r.touch("http://c/1.xml", now));
    }

    #[test]
    fn byebye_removes_only_after_last_location_leaves() {
        let now = Instant::now();
        let mut r = Registry::default();
        r.insert("http://a/1.xml", device("http://a"), now);
        r.insert("http://a/2.xml", device("http://a"), now);
        r.remove_location("http://a/1.xml");
        assert_eq!(r.devices().len(), 1);
        r.remove_location("http://a/2.xml");
        assert!(r.devices().is_empty());
    }

    #[test]
    fn silent_devices_expire() {
        let start = Instant::now();
        let mut r = Registry::default();
        r.insert("http://a/1.xml", device("http://a"), start);
        r.expire(start + DEVICE_TTL);
        assert_eq!(r.devices().len(), 1);
        r.expire(start + DEVICE_TTL + Duration::from_secs(1));
        assert!(r.devices().is_empty());
        assert!(!r.touch("http://a/1.xml", start));
    }
}
