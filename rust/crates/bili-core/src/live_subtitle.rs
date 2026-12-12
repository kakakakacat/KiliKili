//! 官方直播字幕（#843）。每条流独占一条时间线，输入来自读流预取，消费只看播放时钟。

use std::collections::VecDeque;

/// 只接管单个 HTTP FLV。HLS 的子分片不会经过清单的读回调。
pub fn supports(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|u| {
        matches!(u.scheme(), "http" | "https") && u.path().to_ascii_lowercase().ends_with(".flv")
    })
}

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
    available: bool,
}

impl Timeline {
    pub fn push(&mut self, update: Update) {
        // 暂停、网络突发和异常时间戳都不能让读流线程无限积累字幕。
        if self.pending.len() >= 256 {
            self.pending.pop_front();
        }
        self.available = true;
        self.pending.push_back(update);
    }

    pub fn available(&self) -> bool {
        self.available
    }

    pub fn at(&mut self, now: u64) -> &str {
        while self.pending.front().is_some_and(|u| u.pts_ms <= now) {
            let Some(next) = self.pending.pop_front() else {
                break;
            };
            if self
                .current
                .as_ref()
                .is_some_and(|(old, _)| old.id == next.id && old.finalized && !next.finalized)
            {
                continue;
            }
            // 直播是逐字修订。按携带帧发布更新，不能用整句的开始时间提前放出最终稿。
            // 实测 ot_ms + dt_ms 常为负；晚到的更新仍给阅读时间，但不回放积压的旧句。
            let end = next
                .pts_ms
                .saturating_add_signed(next.offset_ms)
                .saturating_add(next.duration_ms)
                .clamp(
                    next.pts_ms.saturating_add(2000),
                    next.pts_ms.saturating_add(6000),
                );
            self.current = Some((next, end));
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
}
