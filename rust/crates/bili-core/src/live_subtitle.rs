//! 官方直播字幕（#843）。每条流独占一条时间线，输入来自读流预取，消费只看播放时钟。

use std::collections::VecDeque;

/// 只接管单个 HTTP FLV。HLS 的子分片不会经过清单的读回调。
pub fn supports(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|u| {
        matches!(u.scheme(), "http" | "https") && u.path().to_ascii_lowercase().ends_with(".flv")
    })
}

/// 每次选流只允许重新旁读一次，再失败就让播放器直连，避免坏地址无限重开。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlvAttempt {
    #[default]
    Initial,
    Reconnect,
    Direct,
}

impl FlvAttempt {
    pub fn after_failure(self) -> Option<Self> {
        match self {
            Self::Initial => Some(Self::Reconnect),
            Self::Reconnect => Some(Self::Direct),
            Self::Direct => None,
        }
    }
}

const READ_MS: u64 = 2000;
const MAX_AGE_MS: u64 = 6000;

#[derive(Debug)]
pub struct Update {
    pub pts_ms: u64,
    pub id: u64,
    pub text: String,
    pub offset_ms: i64,
    pub duration_ms: u64,
    pub finalized: bool,
}

#[derive(Debug, Default)]
pub struct Timeline {
    pending: VecDeque<Update>,
    current: Option<(Update, u64)>,
    clock: Option<u64>,
}

impl Timeline {
    pub fn push(&mut self, update: Update) {
        // B 帧和预取可能使未来帧先到。同一帧内保留发送顺序。
        let index = self.pending.partition_point(|u| u.pts_ms <= update.pts_ms);
        self.pending.insert(index, update);
        if self.pending.len() > 256 {
            self.pending.pop_front();
        }
    }

    pub fn available(&self) -> bool {
        self.current.is_some() || !self.pending.is_empty()
    }

    pub fn at(&mut self, now: u64) -> &str {
        // 暂停时网络仍能预取，等播放时钟继续走再消费。
        if self.clock.replace(now) != Some(now) {
            while let Some(next) = self.pending.pop_front_if(|u| u.pts_ms <= now) {
                // 样本内 sub_id 逐句递增。过期后也保留水位，切流则新建时间线。
                if self.current.as_ref().is_some_and(|(old, _)| {
                    next.id < old.id
                        || (next.id == old.id
                            && (next.pts_ms < old.pts_ms
                                || (old.finalized && !next.finalized)
                                || (old.finalized == next.finalized && old.text == next.text)))
                }) {
                    continue;
                }
                // 只在携带帧到达后发布。迟到不足 6 秒仍给 2 秒阅读时间，
                // 下一句可立即替换。积压的旧句只推进水位，不重新展示。
                let end = if now - next.pts_ms >= MAX_AGE_MS {
                    now
                } else {
                    let remaining = next.duration_ms.saturating_add_signed(next.offset_ms);
                    now.saturating_add(READ_MS)
                        .max(next.pts_ms.saturating_add(remaining.min(MAX_AGE_MS)))
                };
                self.current = Some((next, end));
            }
        }
        self.current
            .as_ref()
            .filter(|(_, end)| now < *end)
            .map_or("", |(u, _)| u.text.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_http_flv() {
        assert!(supports("https://example.org/live.flv?token=x"));
        assert!(!supports("https://example.org/live.m3u8?x=.flv"));
        assert!(!supports("file:///live.flv"));
    }

    #[test]
    fn revisions_follow_clock_and_expire() {
        let mut t = Timeline::default();
        for (pts_ms, id, text, finalized) in [
            (100, 1, "现", false),
            (500, 1, "现在", true),
            (510, 1, "现", false),
            (3000, 2, "下一句", true),
        ] {
            t.push(Update {
                pts_ms,
                id,
                text: text.into(),
                offset_ms: -804,
                duration_ms: 300,
                finalized,
            });
        }
        assert_eq!(t.at(99), "");
        assert_eq!(t.at(100), "现");
        assert_eq!(t.at(500), "现在");
        assert_eq!(t.at(550), "现在");
        assert_eq!(t.at(2500), "");
        assert_eq!(t.at(3000), "下一句");
        assert_eq!(t.at(9000), "");
    }

    fn row(pts_ms: u64, id: u64, text: &str, finalized: bool) -> Update {
        Update {
            pts_ms,
            id,
            text: text.into(),
            offset_ms: -987,
            duration_ms: 520,
            finalized,
        }
    }

    #[test]
    fn unordered_frames_and_late_revisions() {
        let mut t = Timeline::default();
        // #848 公开样本同一帧带上句定稿和下句初稿，编号平移、文字替换。
        t.push(row(1599, 2, "乙丙", false));
        t.push(row(1199, 2, "乙", false));
        t.push(Update {
            offset_ms: -2387,
            duration_ms: 1400,
            ..row(1199, 1, "甲", true)
        });
        assert_eq!(t.at(1198), "");
        assert_eq!(t.at(1199), "乙");
        assert_eq!(t.at(1599), "乙丙");
        t.push(row(1300, 2, "旧稿", false));
        t.push(row(1800, 1, "旧句", true));
        assert_eq!(t.at(1800), "乙丙");
        t.push(row(2000, 2, "定稿", true));
        assert_eq!(t.at(1999), "乙丙");
        assert_eq!(t.at(2000), "定稿");
        t.push(row(4100, 2, "定稿", true));
        t.push(row(4200, 2, "回退", false));
        assert_eq!(t.at(4200), "");
    }

    #[test]
    fn pause_late_arrival_and_backlog() {
        let mut t = Timeline::default();
        t.push(row(0, 1, "甲", false));
        assert_eq!(t.at(100), "甲");
        t.push(row(90, 1, "甲乙", true));
        assert_eq!(t.at(100), "甲");
        assert_eq!(t.at(3000), "甲乙");
        assert_eq!(t.at(4999), "甲乙");
        assert_eq!(t.at(5000), "");
        t.push(row(5000, 2, "积压", true));
        assert_eq!(t.at(11000), "");
        t.push(row(11001, 1, "旧句", true));
        assert_eq!(t.at(11001), "");
        let mut fresh = Timeline::default();
        assert!(!fresh.available());
        fresh.push(row(0, 1, "新流", true));
        assert_eq!(fresh.at(0), "新流");
    }

    #[test]
    fn bounded_recovery() {
        use FlvAttempt::*;
        assert_eq!(Initial.after_failure(), Some(Reconnect));
        assert_eq!(Reconnect.after_failure(), Some(Direct));
        assert_eq!(Direct.after_failure(), None);
    }
}
