//! 音频页的播放后端（#653）：另开一个只出声的 mpv（`vo=null`、`vid=no`）。
//!
//! 基线音频页同样自己建一个 media_kit `Player`，与视频播放器互不相干；这里
//! 照做，不占视频播放器的 render context（一个窗口只能装一个渲染回调，见
//! `player/mod.rs`），也不碰 `Player` 全局上的界面状态。
//!
//! 事件经 [`PlayerEventSink`] 回到 UI 线程，交给 [`crate::audio::on_event`]。
//! 代际（[`GenerationGate`]）与视频播放器同样的用法：开新地址、seek 前 bump，
//! 旧快照到达时被 `accept` 丢掉。

use bili_domain::player::{
    MediaHeaders, MediaSource, PlaybackEvent, PlayerCommand, PlayerEventSink, PlayerPort,
};
use bili_domain::session::{GenerationGate, SessionId, Stamped};

use super::mpv::MpvPlayer;

/// 只出声的 mpv。丢掉即销毁（`Drop` 里停事件线程、销毁 handle）。
pub struct AudioOut {
    player: MpvPlayer,
    gate: GenerationGate,
}

struct Sink;

impl PlayerEventSink for Sink {
    fn emit(&mut self, event: Stamped<PlaybackEvent>) {
        let _ = slint::invoke_from_event_loop(move || crate::audio::on_event(event));
    }
}

impl AudioOut {
    /// 建一个播放器。`volume` 0–100；`options` 是按设置算好的初始化选项
    /// （`bili_core::prefs::mpv_init_options`），后面再强制只出声。
    pub fn new(volume: f32, options: &[(&'static str, String)]) -> Result<Self, String> {
        let lib = super::shared_library()?;
        let gate = GenerationGate::new(SessionId(2));
        let mut options = options.to_vec();
        // 不出画面：没有 render context 也能 `loadfile`（视频播放器那条
        // 「先建 render context」的约束只针对 `vo=libmpv`）。
        options.push(("vo", "null".to_owned()));
        options.push(("vid", "no".to_owned()));
        let player = MpvPlayer::new(lib, gate.clone(), volume, &options, Box::new(Sink))?;
        Ok(Self { player, gate })
    }

    /// 打开一个音频地址，从 `start_ms`（`None` 从头）开始播。
    pub fn open(
        &mut self,
        url: String,
        headers: MediaHeaders,
        start_ms: Option<u64>,
        buffer: Vec<(&'static str, String)>,
    ) -> Result<(), String> {
        self.player.set_next_start(start_ms);
        self.player.set_next_options(buffer);
        let generation = self.gate.bump();
        let command = PlayerCommand::Open {
            source: MediaSource::Segments(vec![url.into()]),
            headers,
        };
        self.player
            .dispatch(Stamped::new(self.gate.session(), generation, command))?;
        // 基线 `open(play: false)` 后再 `play()`：起播一律播放。
        self.send(PlayerCommand::Play);
        Ok(())
    }

    pub fn play(&mut self) {
        self.send(PlayerCommand::Play);
    }

    pub fn pause(&mut self) {
        self.send(PlayerCommand::Pause);
    }

    pub fn seek(&mut self, position_ms: u64) {
        self.gate.bump();
        self.send(PlayerCommand::Seek { position_ms });
    }

    pub fn set_speed(&mut self, speed: f64) {
        #[allow(clippy::cast_possible_truncation)] // 0.5–2.0
        self.send(PlayerCommand::SetSpeed(speed as f32));
    }

    /// 音量 0–100。
    pub fn set_volume(&self, volume: f32) {
        if let Err(e) = self.player.set_volume(volume) {
            eprintln!("[audio] {e}");
        }
    }

    /// 收下一个事件；过期的（换了地址、seek 之前的）为 `None`。
    pub fn accept(&self, event: Stamped<PlaybackEvent>) -> Option<PlaybackEvent> {
        event.accept(&self.gate)
    }

    fn send(&mut self, command: PlayerCommand) {
        let stamp = Stamped::new(self.gate.session(), self.gate.current(), command);
        if let Err(e) = self.player.dispatch(stamp) {
            eprintln!("[audio] {e}");
        }
    }
}

/// 基线音频页的请求头：取流得到的地址用 App 的 UA、不带 Referer；从视频页
/// 带来的地址用 PC 浏览器 UA、Referer 为站点首页（`toAudioPage(audioUrl:)`）。
#[must_use]
pub fn headers(direct: bool) -> MediaHeaders {
    if direct {
        bili_api::defaults::media_headers()
    } else {
        MediaHeaders {
            user_agent: bili_api::defaults::APP_USER_AGENT.to_owned(),
            referer: String::new(),
        }
    }
}

#[cfg(test)]
mod cases {
    use super::*;

    #[test]
    fn fetched_urls_use_the_app_agent_without_referer() {
        let h = headers(false);
        assert_eq!(h.user_agent, bili_api::defaults::APP_USER_AGENT);
        assert!(h.referer.is_empty());
        let h = headers(true);
        assert_eq!(h.user_agent, bili_api::defaults::PC_USER_AGENT);
        assert!(!h.referer.is_empty());
    }
}
