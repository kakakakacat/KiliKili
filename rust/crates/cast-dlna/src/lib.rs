//! 投屏的 DLNA（UPnP AV）客户端，Flutter 与 Slint 两个宿主共用（#390）。
//!
//! 取代 Dart 包 `dlna_dart` 与 `lib/utils/dlna_utils.dart`。按 AGENTS.md §2，
//! 发现节奏、设备挑选、控制地址的兼容处理、换设备时停不停旧的，都是「换宿主
//! 要重写」的逻辑，所以整套放在这里；宿主只管权限申请与界面。
//!
//! - [`discovery`]：SSDP 发现，一次一个后台任务，宿主轮询快照；
//! - [`control`]：拉设备描述、AVTransport 动作（设地址 / 播放 / 暂停 / 停止 /
//!   跳转 / 查进度 / 查状态）；
//! - [`description`] / [`soap`] / [`ssdp`]：报文的构造与解析，纯函数。
//!
//! 只做 AVTransport。RenderingControl（音量、静音）基线有、但没有调用点，
//! 等遥控页（#391）真要时再加。

pub mod control;
pub mod description;
pub mod discovery;
pub mod error;
pub mod soap;
pub mod ssdp;

pub use control::DlnaClient;
pub use description::DlnaDevice;
pub use discovery::{DEFAULT_SEARCH_TIMEOUT, Discovery, DiscoverySnapshot};
pub use error::{DlnaError, DlnaErrorKind};
pub use soap::{PositionInfo, TransportInfo, TransportState};
