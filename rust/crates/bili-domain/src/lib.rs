//! 领域层：业务实体、规则、错误与 Port traits。
//!
//! 本 crate **不得**依赖 Slint 等 UI 框架、具体平台 SDK 或任何
//! 协议/传输实现（RFC-0001 §2.1）。它必须能在不启动任何 UI
//! 的情况下独立测试。

pub mod account;
pub mod antifraud;
pub mod app_update;
pub mod appearance;
pub mod article;
pub mod audio;
pub mod audio_action;
pub mod audio_queue;
pub mod color_scheme;
pub mod copy_text;
pub mod danmaku;
pub mod danmaku_filter;
pub mod danmaku_mask;
pub mod danmaku_send;
pub mod dial_prefix;
pub mod download;
pub mod download_task;
pub mod download_update;
pub mod dyn_attach;
pub mod dyn_card;
pub mod dyn_compose;
pub mod dyn_list;
pub mod dyn_menu;
pub mod dyn_pub_extra;
pub mod dyn_publish;
pub mod dyn_rich;
pub mod dyn_up;
pub mod dynamic;
pub mod error;
pub mod fans_medal;
pub mod fav;
pub mod feedback;
pub mod heartbeat;
pub mod im;
pub mod im_chat;
pub mod im_content;
pub mod im_list;
pub mod im_setting;
pub mod im_share;
pub mod link_route;
pub mod list_retry;
pub mod live;
pub mod live_area;
pub mod live_danmaku;
pub mod login;
pub mod match_info;
pub mod mine;
pub mod msg;
pub mod msg_nav;
pub mod msg_setting;
pub mod music;
pub mod pgc;
pub mod pgc_home;
pub mod pgc_index;
pub mod pgc_play;
pub mod play_failure;
pub mod play_preview;
pub mod play_queue;
pub mod play_resume;
pub mod playback_speed;
pub mod player;
pub mod player_gesture;
pub mod player_upscale;
pub mod playurl;
pub mod profile;
pub mod rank_zone;
pub mod redact;
pub mod regex_compat;
pub mod related_chain;
pub mod reply;
pub mod reply_action;
pub mod reply_filter;
pub mod reply_grpc;
pub mod reply_jump;
pub mod reply_richtext;
pub mod reply_thread;
pub mod scroll_gesture;
pub mod search;
pub mod search_filter;
pub mod session;
pub mod settings;
pub mod shutdown_timer;
pub mod space;
pub mod space_rank;
pub mod space_rules;
pub mod sponsor_block;
pub mod subtitle;
pub mod triple_action;
pub mod upload;
pub mod user;
pub mod user_list;
pub mod video;
pub mod video_action;
pub mod video_feed;
pub mod video_page;
pub mod video_rcmd;
pub mod video_write;
pub mod web_page;

#[cfg(test)]
mod tests {
    use super::error::{DomainError, ErrorKind};
    use super::redact::{Redacted, is_credential_key, redact_header, redact_query};
    use super::session::{GenerationGate, SessionId, Stamped};

    #[test]
    fn danmaku_segment_boundaries_match_the_baseline() {
        use super::danmaku::{SEGMENT_LENGTH_MS, segment_index};
        // 基线 DmUtils.calcSegment：progress ~/ (60 * 6 * 1000)
        assert_eq!(SEGMENT_LENGTH_MS, 360_000);
        assert_eq!(segment_index(0), 0);
        assert_eq!(segment_index(359_999), 0);
        assert_eq!(segment_index(360_000), 1, "分段边界属于下一段");
        assert_eq!(segment_index(7_200_000), 20);
    }

    #[test]
    fn error_kind_is_retryable() {
        assert!(ErrorKind::Network.is_retryable());
        assert!(!ErrorKind::Auth.is_retryable());
    }

    #[test]
    fn domain_error_carries_kind() {
        let e = DomainError::new(ErrorKind::Network, "timeout");
        assert_eq!(e.kind(), ErrorKind::Network);
    }

    #[test]
    fn credential_keys_match_case_insensitively() {
        assert!(is_credential_key("SESSDATA"));
        assert!(is_credential_key("  bili_jct "));
        assert!(is_credential_key("Access_Key"));
        assert!(!is_credential_key("bvid"));
    }

    #[test]
    fn redacted_never_prints_its_value() {
        let secret = Redacted::new("super-secret-token");
        assert_eq!(format!("{secret}"), "<redacted>");
        assert_eq!(format!("{secret:?}"), "<redacted>");
        assert_eq!(*secret.expose(), "super-secret-token");
    }

    #[test]
    fn query_redaction_keeps_keys_and_drops_values() {
        let q = "bvid=BV1xx&SESSDATA=abc123&qn=80&bili_jct=deadbeef";
        assert_eq!(
            redact_query(q),
            "bvid=BV1xx&SESSDATA=<redacted>&qn=80&bili_jct=<redacted>"
        );
    }

    #[test]
    fn query_redaction_tolerates_malformed_pairs() {
        assert_eq!(redact_query("a&b=1&=2"), "a&b=1&=2");
        assert_eq!(redact_query(""), "");
    }

    #[test]
    fn header_redaction() {
        assert_eq!(redact_header("Cookie", "SESSDATA=x"), "Cookie: <redacted>");
        assert_eq!(
            redact_header("User-Agent", "Mozilla"),
            "User-Agent: Mozilla"
        );
    }

    #[test]
    fn stale_generation_is_rejected() {
        let gate = GenerationGate::new(SessionId(1));
        let g0 = gate.current();
        let old = Stamped::new(SessionId(1), g0, "first");

        gate.bump(); // 用户切了视频

        assert_eq!(old.accept(&gate), None, "过期结果必须被丢弃");
    }

    #[test]
    fn current_generation_is_accepted() {
        let gate = GenerationGate::new(SessionId(7));
        let g = gate.bump();
        let fresh = Stamped::new(SessionId(7), g, 42);
        assert_eq!(fresh.accept(&gate), Some(42));
    }

    #[test]
    fn cross_session_result_is_rejected() {
        let gate = GenerationGate::new(SessionId(1));
        let g = gate.current();
        let other = Stamped::new(SessionId(2), g, "wrong session");
        assert_eq!(other.accept(&gate), None, "跨会话结果绝不可采纳");
    }

    #[test]
    fn gate_is_shared_across_clones() {
        let gate = GenerationGate::new(SessionId(1));
        let clone = gate.clone();
        clone.bump();
        assert_eq!(gate.current(), clone.current(), "克隆须共享同一代际");
    }
}
