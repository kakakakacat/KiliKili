//! 应用层：UseCase、播放器意图编排、事件与状态快照（RFC-0001 §16.6）。
//!
//! 本 crate 不得依赖 Slint 等 UI 框架的具体类型。

pub mod cache_rules;
pub mod cdn;
pub mod cdn_failover;
pub mod cdn_speed;
pub mod cover_scrim;
pub mod display_format;
pub mod download_plan;
pub mod glass_droplet;
pub mod image_url;
pub mod live_message;
pub mod live_play;
pub mod live_subtitle;
pub mod match_view;
pub mod media_kit_port;
pub mod media_presentation;
pub mod media_select;
pub mod music_view;
pub mod pgc_review_view;
pub mod play_plan;
pub mod playback;
pub mod player_session;
pub mod prefs;
pub mod quality;
pub mod save_card;
pub mod screen_orientation;
pub mod share_link;
pub mod soft_keyboard;
pub mod strip_cover;
pub mod subtitle_style;
pub mod subtitle_track;
pub mod video_tag;

#[cfg(test)]
mod tests {
    #[test]
    fn workspace_builds() {}
}
