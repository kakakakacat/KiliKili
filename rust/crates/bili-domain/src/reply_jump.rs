//! 宿主共用的评论链接定位目标（#975）。

use crate::error::{DomainError, ErrorKind};
use crate::reply_grpc::ReplyEntity;

/// 没有合法的主评论时不能把一条楼中楼的 ID 当成主评论。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplyJump {
    pub root: i64,
    pub child: Option<i64>,
}

impl ReplyJump {
    pub fn new(root: Option<i64>, child: Option<i64>) -> Option<Self> {
        let root = root.filter(|id| *id > 0)?;
        Some(Self {
            root,
            child: child.filter(|id| *id > 0 && *id != root),
        })
    }

    pub fn from_saved(reply: &ReplyEntity) -> Option<Self> {
        if reply.id <= 0 {
            return None;
        }
        if reply.root > 0 {
            Self::new(Some(reply.root), Some(reply.id))
        } else if reply.parent <= 0 {
            Self::new(Some(reply.id), None)
        } else {
            None
        }
    }
}

/// 按原始 64 位 ID 核对，定位接口可能返回不包含锚点的普通页。
pub fn position(items: &[ReplyEntity], target: i64) -> Option<usize> {
    items.iter().position(|reply| reply.id == target)
}

/// 只有接口明确表示不可见时才按不可用处理；断网/超时不能当成删除。
pub fn unavailable(error: &DomainError) -> bool {
    error.kind() == ErrorKind::Remote && matches!(error.code(), Some(12002 | 12022))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_and_duplicate_ids_do_not_target_another_comment() {
        assert_eq!(ReplyJump::new(Some(0), Some(99)), None);
        assert_eq!(
            ReplyJump::new(Some(9_000_000_000), Some(9_000_000_000)),
            Some(ReplyJump {
                root: 9_000_000_000,
                child: None
            }),
        );
        assert_eq!(ReplyJump::new(None, Some(99)), None);
    }

    #[test]
    fn distinguishes_explicit_missing_from_transport_failure() {
        assert!(unavailable(&DomainError::with_code(
            ErrorKind::Remote,
            "",
            12022
        )));
        assert!(!unavailable(&DomainError::new(
            ErrorKind::Network,
            "timeout"
        )));
        assert!(!unavailable(&DomainError::with_code(
            ErrorKind::Remote,
            "",
            -412
        )));
    }
}
