//! 系统播放器只是同一会话的另一个展示面，不拥有 mpv 或媒体时钟。

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Output {
    background: bool,
    pip: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SurfaceEvent {
    Background,
    Foreground,
    Pip(bool),
}

impl Output {
    #[must_use]
    pub const fn foreground() -> Self {
        Self {
            background: false,
            pip: false,
        }
    }
    /// 只有纯后台音频可以停视频轨；重复的 app / scene 通知不能重复切轨。
    /// true 表示关轨，false 表示恢复；None 表示播放器无需切换。
    pub fn event(&mut self, event: SurfaceEvent) -> Option<bool> {
        let old = self.audio_only();
        match event {
            SurfaceEvent::Background => self.background = true,
            SurfaceEvent::Foreground => self.background = false,
            SurfaceEvent::Pip(on) => self.pip = on,
        }
        (old != self.audio_only()).then(|| self.audio_only())
    }

    #[must_use]
    pub const fn audio_only(self) -> bool {
        self.background && !self.pip
    }
}

/// 媒体键 / 中断回调必须匹配同一播放请求，而不是全局「最后一个播放器」。
#[derive(Debug, Default)]
pub struct Interrupted(Option<u64>);

impl Interrupted {
    pub fn begin(&mut self, id: u64, was_playing: bool) {
        if was_playing {
            self.0 = Some(id);
        }
    }
    pub fn cancel(&mut self) {
        self.0 = None;
    }
    pub fn end(&mut self, id: u64, system_allows: bool) -> bool {
        self.0.take() == Some(id) && system_allows
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timeline {
    pub session: u64,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub rate: f64,
}

/// 系统按速率外推；普通进度快照不反复发布。拖动等不连续跳变可强制同步。
impl Timeline {
    #[must_use]
    pub fn needs_update(self, old: Self, since_ms: u64) -> bool {
        if self.session != old.session
            || self.duration_ms != old.duration_ms
            || self.rate != old.rate
        {
            return true;
        }
        let expected = old
            .position_ms
            .saturating_add((since_ms as f64 * old.rate) as u64);
        self.position_ms.abs_diff(expected) > 750
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pip_starts_late_and_foreground_has_two_notifications() {
        let mut s = Output::default();
        assert_eq!(s.event(SurfaceEvent::Background), Some(true));
        assert_eq!(s.event(SurfaceEvent::Pip(true)), Some(false));
        assert_eq!(s.event(SurfaceEvent::Foreground), None);
        assert_eq!(s.event(SurfaceEvent::Pip(false)), None);
        assert_eq!(s.event(SurfaceEvent::Foreground), None);
    }
    #[test]
    fn pip_first_and_closing_pip_in_background() {
        let mut s = Output::default();
        assert_eq!(s.event(SurfaceEvent::Pip(true)), None);
        assert_eq!(s.event(SurfaceEvent::Background), None);
        assert_eq!(s.event(SurfaceEvent::Pip(false)), Some(true));
        assert_eq!(s.event(SurfaceEvent::Background), None);
        assert_eq!(s.event(SurfaceEvent::Foreground), Some(false));
    }
    #[test]
    fn interruption_only_resumes_previously_playing_same_item() {
        let mut s = Interrupted::default();
        s.begin(8, false);
        assert!(!s.end(8, true));
        s.begin(8, true);
        assert!(!s.end(9, true));
        s.begin(8, true);
        assert!(!s.end(8, false));
        s.begin(8, true);
        s.cancel();
        assert!(!s.end(8, true));
        s.begin(8, true);
        assert!(s.end(8, true));
        assert!(!s.end(8, true));
    }
    #[test]
    fn system_clock_reanchors_at_seek_speed_pause_duration_and_switch() {
        let a = Timeline {
            session: 4,
            position_ms: 3000,
            duration_ms: 100000,
            rate: 1.5,
        };
        assert!(
            !Timeline {
                position_ms: 4500,
                ..a
            }
            .needs_update(a, 1000)
        );
        for b in [
            Timeline {
                position_ms: 99000,
                ..a
            },
            Timeline { rate: 0.0, ..a },
            Timeline { rate: 2.0, ..a },
            Timeline {
                duration_ms: 0,
                ..a
            },
            Timeline { session: 5, ..a },
        ] {
            assert!(b.needs_update(a, 1000));
        }
    }
}
