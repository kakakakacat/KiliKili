//! 点播起播连不上时换官方备用线路（#1038 A）。
//!
//! 一条流有好几个候选地址（[`crate::cdn::cdn_candidates`]，用户设的线路在
//! 最前）。播放器只会死等手上那一个：连接被悄悄丢掉时要一分多钟才报错。所以
//! 打开后过了 [`OPEN_TIMEOUT`] 还没出画面，或播放器报了失败，宿主就把候选各要
//! 一个字节试一下（[`Failover::targets`]），再由 [`Failover::decide`] 定下一步。
//!
//! **判据来自这次探测，不来自播放器**：mpv 只报「打不开」，既不说是没有权限
//! 还是连不上，也不说是视频还是音频那一条。探测是我们自己发的 HTTP 请求，两样
//! 都分得清：
//! - 收到了 HTTP 状态但不是 2xx（403 / 404 …）是服务器明确拒绝，换线路没有
//!   道理，直接报错；
//! - 连接超时、被拒绝、域名解析失败才算线路坏了，只换坏的那一条。
//!
//! 会误判的两种情况：线路通但 [`PROBE_TIMEOUT`] 内没回应（网很慢），会多换一次、
//! 重新缓冲；探测通而播放器仍打不开，不换，照播放器的失败报错。
//!
//! 只管起播。放出过画面之后的断线、直播、离线文件都不在这里。正常起播不发探测
//! 请求。本模块不做 I/O、不看时钟。

use std::time::Duration;

use bili_domain::player::{MediaSource, PlayerFailureKind};
use bili_domain::redact::Redacted;

/// 打开后这么久还没出画面就去探测。
pub const OPEN_TIMEOUT: Duration = Duration::from_secs(4);
/// 探测一个地址的时限。
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(3);
/// 一次起播最多换几回线路。
pub const MAX_SWITCHES: u32 = 3;
/// 从第一次打开算起，过了这么久就不再换、也不再探测。
pub const TIME_BUDGET: Duration = Duration::from_secs(25);

/// 视频、音频各自的候选地址，按尝试顺序。`Debug` 不打印地址（带签名）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourceCandidates {
    video: Vec<Redacted<String>>,
    audio: Vec<Redacted<String>>,
}

impl SourceCandidates {
    #[must_use]
    pub fn new(video: Vec<String>, audio: Vec<String>) -> Self {
        let wrap = |v: Vec<String>| v.into_iter().map(Redacted::new).collect();
        Self {
            video: wrap(video),
            audio: wrap(audio),
        }
    }
}

/// 为什么要看一眼线路。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// 等太久没出画面，播放器没有报错。
    Slow,
    /// 播放器报了失败。
    Failed,
}

impl Trouble {
    /// 播放器报的失败值不值得去探测。解码失败、没有权限、主动取消都与线路
    /// 无关；其余的 mpv 分不清原因，交给探测去分。
    #[must_use]
    pub const fn from_failure(kind: PlayerFailureKind) -> Option<Self> {
        match kind {
            PlayerFailureKind::Decode
            | PlayerFailureKind::AccessDenied
            | PlayerFailureKind::Cancelled => None,
            PlayerFailureKind::Network
            | PlayerFailureKind::UnsupportedSource
            | PlayerFailureKind::Backend => Some(Self::Failed),
        }
    }
}

/// 一个地址的探测结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// 2xx。
    Ok,
    /// 服务器回应了，但不是 2xx。
    Rejected(u16),
    /// 没有回应：超时、拒绝连接、域名解析失败。
    Unreachable,
}

/// 下一步。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// 线路是通的，只是慢：接着等一轮。
    Wait,
    /// 换成这个来源重开（位置与清晰度由宿主保持）。
    Switch(MediaSource),
    /// 不是线路的问题，或时间用完了：不再插手，播放器报什么就是什么。
    LeaveToPlayer,
    /// 服务器明确拒绝（HTTP 状态）。
    Rejected(u16),
    /// 没有能用的线路了。
    Exhausted,
}

/// 一条流：候选、现在用第几个、哪些已经判坏。
#[derive(Debug, Clone)]
struct Track {
    urls: Vec<Redacted<String>>,
    at: usize,
    bad: Vec<bool>,
}

impl Track {
    fn new(urls: Vec<Redacted<String>>) -> Self {
        Self {
            bad: vec![false; urls.len()],
            at: 0,
            urls,
        }
    }

    fn current(&self) -> Option<&String> {
        self.urls.get(self.at).map(Redacted::expose)
    }

    /// 现在这条坏了就移到排在最前的、通的候选；没有就返回 `false`。
    fn advance(&mut self, results: &[Reach]) -> bool {
        for (bad, reach) in self.bad.iter_mut().zip(results) {
            *bad |= *reach == Reach::Unreachable;
        }
        if self.urls.is_empty() || !self.bad[self.at] {
            return true;
        }
        let next = (0..self.urls.len()).find(|&i| !self.bad[i] && results[i] == Reach::Ok);
        if let Some(i) = next {
            self.at = i;
        }
        next.is_some()
    }
}

/// 一次起播（一条视频的一档清晰度）的换线状态。
#[derive(Debug, Clone)]
pub struct Failover {
    video: Track,
    audio: Track,
    switches: u32,
}

impl Failover {
    /// 没有第二个地址可换（离线文件、分段的整段流）时为 `None`。
    #[must_use]
    pub fn new(candidates: &SourceCandidates) -> Option<Self> {
        if candidates.video.len() < 2 && candidates.audio.len() < 2 {
            return None;
        }
        Some(Self {
            video: Track::new(candidates.video.clone()),
            audio: Track::new(candidates.audio.clone()),
            switches: 0,
        })
    }

    /// 要探测的地址：还没判坏的候选。
    #[must_use]
    pub fn targets(&self) -> Vec<String> {
        [&self.video, &self.audio]
            .into_iter()
            .flat_map(|t| t.urls.iter().zip(&t.bad))
            .filter(|(_, bad)| !**bad)
            .map(|(url, _)| url.expose().clone())
            .collect()
    }

    /// 按探测结果定下一步。`elapsed` 从第一次打开算起；`reach` 回答
    /// [`Self::targets`] 里各地址的探测结果。
    pub fn decide(
        &mut self,
        trouble: Trouble,
        elapsed: Duration,
        reach: impl Fn(&str) -> Reach,
    ) -> Decision {
        let results = |t: &Track| -> Vec<Reach> {
            t.urls
                .iter()
                .zip(&t.bad)
                .map(|(url, bad)| {
                    if *bad {
                        Reach::Unreachable
                    } else {
                        reach(url.expose())
                    }
                })
                .collect()
        };
        let (video, audio) = (results(&self.video), results(&self.audio));
        let current = [video.get(self.video.at), audio.get(self.audio.at)];
        if let Some(status) = current.iter().flatten().find_map(|r| match r {
            Reach::Rejected(status) => Some(*status),
            Reach::Ok | Reach::Unreachable => None,
        }) {
            return Decision::Rejected(status);
        }
        let late = elapsed >= TIME_BUDGET;
        if current.iter().flatten().all(|r| **r == Reach::Ok) {
            return if trouble == Trouble::Slow && !late {
                Decision::Wait
            } else {
                Decision::LeaveToPlayer
            };
        }
        if late
            || self.switches >= MAX_SWITCHES
            || !self.video.advance(&video)
            || !self.audio.advance(&audio)
        {
            return Decision::Exhausted;
        }
        self.switches += 1;
        let Some(video) = self.video.current().cloned() else {
            return Decision::Exhausted;
        };
        Decision::Switch(crate::media_kit_port::media_source(
            video,
            self.audio.current().cloned(),
            false,
        ))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const EARLY: Duration = Duration::from_secs(7);

    fn failover(video: &[&str], audio: &[&str]) -> Option<Failover> {
        let own = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect();
        Failover::new(&SourceCandidates::new(own(video), own(audio)))
    }

    /// 列出来的连不上，其余都通。
    fn dead<'a>(urls: &'a [&'a str]) -> impl Fn(&str) -> Reach + 'a {
        |u| {
            if urls.contains(&u) {
                Reach::Unreachable
            } else {
                Reach::Ok
            }
        }
    }

    fn dash(video: &str, audio: &str) -> Decision {
        Decision::Switch(MediaSource::Dash {
            video: video.to_owned().into(),
            audio: audio.to_owned().into(),
        })
    }

    #[test]
    fn only_the_dead_track_moves_in_source_order() {
        let mut f = failover(&["v0", "v1"], &["a0", "a1", "a2"]).unwrap();
        assert_eq!(f.targets(), ["v0", "v1", "a0", "a1", "a2"]);
        let d = f.decide(Trouble::Slow, EARLY, dead(&["a0", "a1"]));
        assert_eq!(d, dash("v0", "a2"));
        // 判坏的不再探测，也不再用。
        assert_eq!(f.targets(), ["v0", "v1", "a2"]);
    }

    #[test]
    fn a_slow_but_reachable_line_is_never_replaced() {
        let mut f = failover(&["v0", "v1"], &["a0"]).unwrap();
        assert_eq!(f.decide(Trouble::Slow, EARLY, dead(&[])), Decision::Wait);
        assert_eq!(
            f.decide(Trouble::Slow, TIME_BUDGET, dead(&[])),
            Decision::LeaveToPlayer
        );
    }

    #[test]
    fn a_player_failure_on_a_reachable_line_is_not_retried() {
        let mut f = failover(&["v0", "v1"], &["a0", "a1"]).unwrap();
        assert_eq!(
            f.decide(Trouble::Failed, EARLY, dead(&["v1"])),
            Decision::LeaveToPlayer
        );
    }

    #[test]
    fn an_http_refusal_is_reported_instead_of_retried() {
        let mut f = failover(&["v0", "v1"], &["a0", "a1"]).unwrap();
        let d = f.decide(Trouble::Failed, EARLY, |u| match u {
            "v0" => Reach::Unreachable,
            "a0" => Reach::Rejected(403),
            _ => Reach::Ok,
        });
        assert_eq!(d, Decision::Rejected(403));
    }

    #[test]
    fn a_refusing_backup_is_skipped() {
        let mut f = failover(&["v0", "v1", "v2"], &["a0"]).unwrap();
        let d = f.decide(Trouble::Slow, EARLY, |u| match u {
            "v0" => Reach::Unreachable,
            "v1" => Reach::Rejected(404),
            _ => Reach::Ok,
        });
        assert_eq!(d, dash("v2", "a0"));
    }

    #[test]
    fn exhausted_when_a_track_has_nothing_left() {
        let mut f = failover(&["v0", "v1"], &["a0", "a1"]).unwrap();
        assert_eq!(
            f.decide(Trouble::Slow, EARLY, dead(&["a0", "a1"])),
            Decision::Exhausted
        );
    }

    #[test]
    fn switches_and_time_are_limited() {
        let urls: Vec<String> = (0..10).map(|i| format!("v{i}")).collect();
        let mut f = Failover::new(&SourceCandidates::new(urls, Vec::new())).unwrap();
        let mut late = f.clone();
        for n in 0..MAX_SWITCHES {
            let now = format!("v{n}");
            assert!(matches!(
                f.decide(Trouble::Slow, EARLY, dead(&[now.as_str()])),
                Decision::Switch(_)
            ));
        }
        let now = format!("v{MAX_SWITCHES}");
        assert_eq!(
            f.decide(Trouble::Slow, EARLY, dead(&[now.as_str()])),
            Decision::Exhausted
        );
        assert_eq!(
            late.decide(Trouble::Slow, TIME_BUDGET, dead(&["v0"])),
            Decision::Exhausted
        );
    }

    #[test]
    fn video_only_sources_switch_too() {
        let mut f = failover(&["v0", "v1"], &[]).unwrap();
        assert_eq!(
            f.decide(Trouble::Slow, EARLY, dead(&["v0"])),
            Decision::Switch(MediaSource::Segments(vec!["v1".to_owned().into()]))
        );
    }

    #[test]
    fn nothing_to_switch_to_means_no_failover() {
        assert!(failover(&["v0"], &["a0"]).is_none());
        assert!(failover(&[], &[]).is_none());
    }

    #[test]
    fn only_unclear_failures_are_probed() {
        assert_eq!(Trouble::from_failure(PlayerFailureKind::Decode), None);
        assert_eq!(Trouble::from_failure(PlayerFailureKind::AccessDenied), None);
        assert_eq!(
            Trouble::from_failure(PlayerFailureKind::Network),
            Some(Trouble::Failed)
        );
    }

    #[test]
    fn debug_output_hides_signed_urls() {
        let f = failover(&["https://x/?upsig=1", "v1"], &[]).unwrap();
        assert!(!format!("{f:?}").contains("upsig"));
    }
}
