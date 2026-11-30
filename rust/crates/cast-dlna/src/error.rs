//! 投屏失败的分类。
//!
//! 不复用 `bili_domain::error::DomainError`：本 crate 刻意不依赖 bili-*（见
//! Cargo.toml）。分类的名字与它对齐（`network` / `remote` / `protocol` /
//! `unsupported`），这样桥接层可以原样转成 `error_kind` 字符串，宿主按同一套
//! 词判断，不必为投屏另记一张表。

use std::fmt;

/// 失败属于哪一类。宿主据此选文案，不看 `detail`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DlnaErrorKind {
    /// 套接字建不起来、连不上设备、超时。换个网络或重试可能就好。
    Network,
    /// 设备明确拒绝：HTTP 非 2xx，通常带 SOAP Fault。
    Remote,
    /// 设备的应答不是可解析的 XML，或缺了必需的元素。
    Protocol,
    /// 设备没有声明 AVTransport 服务，根本不能投送。
    Unsupported,
}

impl fmt::Display for DlnaErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Network => "network",
            Self::Remote => "remote",
            Self::Protocol => "protocol",
            Self::Unsupported => "unsupported",
        })
    }
}

/// 一次失败。`detail` 只用于诊断，不直接给用户看。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{kind}: {detail}")]
pub struct DlnaError {
    pub kind: DlnaErrorKind,
    pub detail: String,
    /// SOAP Fault 里的 UPnP `errorCode`（如 701 = 状态不允许该操作），
    /// 或 HTTP 状态码（没有 Fault 时）。
    pub code: Option<i64>,
}

impl DlnaError {
    #[must_use]
    pub fn new(kind: DlnaErrorKind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: detail.into(),
            code: None,
        }
    }

    pub(crate) fn network(e: impl fmt::Display) -> Self {
        Self::new(DlnaErrorKind::Network, e.to_string())
    }

    pub(crate) fn protocol(detail: impl Into<String>) -> Self {
        Self::new(DlnaErrorKind::Protocol, detail)
    }
}
