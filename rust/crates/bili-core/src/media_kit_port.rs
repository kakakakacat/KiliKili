//! mpv 后端的资源编码与失败分类。
//!
//! 模块名沿用迁移期：那时这里还有一台给 media-kit 适配器用的后端
//! 确认状态机（`MediaKitPort`，见 ADR-003），已在 #454 一并
//! 删掉，只剩下 Slint 宿主的 mpv 也在用的这几条规则。

use bili_domain::player::{MediaSource, PlayerFailureKind};

/// EDL 是 mpv 的资源表示，长度按 UTF-8 字节计数，网络和本地文件一致。
#[must_use]
pub fn media_uri(source: &MediaSource) -> String {
    let part = |s: &str| format!("%{}%{s}", s.len());
    match source {
        MediaSource::Dash { video, audio } => format!(
            "edl://!no_chapters;{};!new_stream;!no_chapters;{}",
            part(video.expose()),
            part(audio.expose())
        ),
        MediaSource::Segments(segments) if segments.len() == 1 => segments[0].expose().clone(),
        MediaSource::Segments(segments) => format!(
            "edl://!no_chapters;{}",
            segments
                .iter()
                .map(|s| part(s.expose()))
                .collect::<Vec<_>>()
                .join(";")
        ),
    }
}

/// mpv `END_FILE` 的错误码 → 契约里的失败类别。
#[must_use]
pub const fn failure_code(code: i32) -> PlayerFailureKind {
    match code {
        -13 => PlayerFailureKind::Network,
        -14 => PlayerFailureKind::Decode,
        -17..=-15 => PlayerFailureKind::UnsupportedSource,
        _ => PlayerFailureKind::Backend,
    }
}

/// 只听音频时的资源选择同样属于可复用决策；缺音轨仍保留可播放的视频源。
#[must_use]
pub fn media_source(video: String, audio: Option<String>, audio_only: bool) -> MediaSource {
    match audio.filter(|a| !a.is_empty()) {
        Some(audio) if audio_only => MediaSource::Segments(vec![audio.into()]),
        Some(audio) => MediaSource::Dash {
            video: video.into(),
            audio: audio.into(),
        },
        None => MediaSource::Segments(vec![video.into()]),
    }
}
