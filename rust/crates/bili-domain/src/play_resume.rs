//! 在线视频续播（#893）。本机没有上报心跳，取流返回的进度可能比刚退出时旧。

use crate::account::{AccountSlots, AccountType};
use serde::{Deserialize, Serialize};

/// 取流使用视频账号，播放信息使用主账号。两者都可能与观看记录账号不同。
#[derive(Debug, Default)]
pub struct ServerProgress {
    pub cid: Option<i64>,
    pub ms: i64,
}

impl ServerProgress {
    #[must_use]
    pub fn for_history(slots: &AccountSlots, cid: Option<i64>, ms: i64) -> Self {
        if slots.get(AccountType::Video) == slots.history() {
            Self { cid, ms }
        } else {
            Self::default()
        }
    }

    #[must_use]
    pub fn last_part(&self, slots: &AccountSlots, info_cid: Option<i64>) -> Option<i64> {
        info_cid
            .filter(|&c| c > 0 && slots.get(AccountType::Main) == slots.history())
            .or(self.cid)
    }
}

/// 每个观看账号单独保存。按最近播放排序，限制写入设置文件的体积。
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Progress(Vec<Record>);

#[derive(Debug, Serialize, Deserialize)]
struct Record {
    bvid: String,
    cid: i64,
    ms: u64,
}

fn valid(ms: u64, duration: Option<i64>) -> Option<u64> {
    // 与离线播放一样，距片尾不足 400 毫秒视为已看完。
    (ms > 0
        && duration
            .filter(|&d| d > 0)
            .is_none_or(|d| ms < (d as u64).saturating_sub(400)))
    .then_some(ms)
}

impl Progress {
    /// 保留已看完的零值，避免下一次又从服务端旧进度起播。
    pub fn save(
        &mut self,
        bvid: &str,
        cid: i64,
        ms: u64,
        duration: Option<i64>,
        ended: bool,
    ) -> bool {
        if cid <= 0 || (!ended && ms == 0) {
            return false;
        }
        let ms = if ended {
            0
        } else {
            valid(ms, duration).unwrap_or(0)
        };
        self.0.retain(|r| r.bvid != bvid || r.cid != cid);
        self.0.insert(
            0,
            Record {
                bvid: bvid.to_owned(),
                cid,
                ms,
            },
        );
        self.0.truncate(200);
        true
    }

    pub fn remove(&mut self, bvid: &str) {
        self.0.retain(|r| r.bvid != bvid);
    }

    /// 入口明确指定的位置（含从头）优先。基线 v0.1.0:lib/pages/video/controller.dart。
    #[must_use]
    pub fn start(
        &self,
        bvid: &str,
        cid: i64,
        explicit: Option<u64>,
        server_cid: Option<i64>,
        server_ms: i64,
        duration: Option<i64>,
    ) -> Option<u64> {
        let ms = explicit
            .or_else(|| {
                self.0
                    .iter()
                    .find(|r| r.bvid == bvid && r.cid == cid)
                    .map(|r| r.ms)
            })
            .or_else(|| {
                if server_cid.is_some_and(|c| c > 0 && c != cid) {
                    return None;
                }
                u64::try_from(server_ms).ok()
            })?;
        valid(ms, duration)
    }

    /// 只提示，不主动切换分 P。已看完也要遮住旧的服务端分 P。
    #[must_use]
    pub fn suggested_part(
        &self,
        bvid: &str,
        cid: i64,
        server_cid: Option<i64>,
        parts: &[Option<i64>],
    ) -> Option<usize> {
        let last = match self.0.iter().find(|r| r.bvid == bvid) {
            Some(r) => (r.ms > 0).then_some(r.cid),
            None => server_cid,
        }?;
        if last <= 0 || last == cid || parts.len() < 2 {
            return None;
        }
        parts.iter().position(|&c| c == Some(last))
    }
}

/// 历史记录对应的分 P 可能已删除，不能把它的时间套到回退选中的另一 P。
#[must_use]
pub fn explicit_start(cid: Option<i64>, selected: i64, ms: Option<i64>) -> Option<u64> {
    ms.map(|m| {
        if cid.is_some_and(|c| c > 0 && c != selected) {
            0
        } else {
            u64::try_from(m).unwrap_or(0)
        }
    })
}

/// 自动续播的起点短于这么多时不提示：差一秒以内与从头播放看不出区别。
pub const RESUME_NOTICE_MIN_MS: u64 = 1_000;

/// 起播时要不要在进度条旁提示「已跳转到上次观看位置」（#969），要的话给出位置。
///
/// 只提示**自动**续播：`explicit`（观看记录、链接里的时间点、选集「从头播」）
/// 是用户自己点出来的起点，不提示——链接里的时间点也不是「上次观看」。
/// `start` 是 [`Progress::start`] 的结果。
#[must_use]
pub fn resume_notice(explicit: Option<u64>, start: Option<u64>) -> Option<u64> {
    if explicit.is_some() {
        return None;
    }
    start.filter(|&ms| ms >= RESUME_NOTICE_MIN_MS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resume_notice_only_for_automatic_resume() {
        assert_eq!(resume_notice(None, Some(65_000)), Some(65_000));
        assert_eq!(resume_notice(None, None), None);
        assert_eq!(resume_notice(None, Some(999)), None);
        assert_eq!(resume_notice(Some(65_000), Some(65_000)), None);
        assert_eq!(resume_notice(Some(0), None), None);
    }

    #[test]
    fn precedence_and_completion() {
        let mut p = Progress::default();
        let start = |p: &Progress, explicit| p.start("a", 1, explicit, Some(1), 4200, Some(10000));
        assert_eq!(start(&p, None), Some(4200));
        assert!(p.save("a", 1, 7000, None, false));
        assert!(!p.save("a", 1, 0, None, false));
        assert_eq!(start(&p, None), Some(7000));
        assert_eq!(start(&p, Some(1000)), Some(1000));
        for ms in [0, 9900, 10000, u64::MAX] {
            assert_eq!(start(&p, Some(ms)), None);
        }
        p.save("a", 1, 0, None, true);
        assert_eq!(start(&p, None), None);
        p.remove("a");
        assert_eq!(start(&p, None), Some(4200));
    }

    #[test]
    fn parts_do_not_share_positions() {
        let mut p = Progress::default();
        let parts = [Some(1), Some(2)];
        assert_eq!(p.suggested_part("a", 1, Some(2), &parts), Some(1));
        assert_eq!(explicit_start(Some(2), 1, Some(900)), Some(0));
        p.save("a", 2, 900, None, false);
        assert_eq!(p.start("a", 1, None, Some(2), 900, None), None);
        assert_eq!(p.start("b", 2, None, None, -1, None), None);
        assert_eq!(p.suggested_part("a", 1, None, &parts), Some(1));
        assert_eq!(p.start("a", 2, None, None, 0, None), Some(900));
        p.save("a", 2, 9800, Some(10000), false);
        assert_eq!(p.suggested_part("a", 1, Some(2), &parts), None);
    }
}
