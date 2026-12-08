use bili_core::media_kit_port::{media_source, media_uri};
use bili_domain::player::MediaSource;
use bili_domain::redact::Redacted;

#[test]
fn resource_encoding_counts_utf8_bytes_and_preserves_dash_tracks() {
    let source = MediaSource::Dash {
        video: Redacted::new("/视频.m4s".into()),
        audio: Redacted::new("/音频.m4s".into()),
    };
    assert_eq!(
        media_uri(&source),
        "edl://!no_chapters;%11%/视频.m4s;!new_stream;!no_chapters;%11%/音频.m4s"
    );
    assert_eq!(
        media_uri(&MediaSource::Segments(vec![Redacted::new(
            "fixture.mp4".into()
        )])),
        "fixture.mp4"
    );
}

#[test]
fn audio_only_picks_the_audio_track_when_present() {
    assert_eq!(
        media_uri(&media_source("video".into(), Some("audio".into()), true)),
        "audio"
    );
    assert_eq!(
        media_uri(&media_source("video".into(), Some(String::new()), true)),
        "video"
    );
}
