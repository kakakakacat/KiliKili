//! 搬运视频同步（#531）：稿件 ↔ YouTube 视频的绑定。
//!
//! 基线 `UgcIntroPanel.buildDesc`：空降助手开着、时长已知时，点简介里的
//! YouTube 链接先查这个稿件绑了哪个 YouTube 视频，再问要不要绑定。哪些链接
//! 算 YouTube 链接、id 取哪一段是协议理解（两端必须一致），因此在这里；
//! 确认框文案和「取消后照旧开链接」的流程留在宿主。

use std::sync::LazyLock;

use regex::Regex;

/// 基线 `UgcIntroPanel.youtubeRegExp`（`caseSensitive: false`），逐字相同。
/// 没有 `\d` / `\b` 这类两端语义不同的构造（`\s` 两端都认 Unicode 空白）。
const YOUTUBE_PATTERN: &str = r"(?i)(?:youtube\.com/(?:[^/\n\s]+/\S+/|(?:v|e(?:mbed)?)/|\S*?[?&]v=)|youtu\.be/)([a-z0-9_\-]{11})";

static YOUTUBE_RE: LazyLock<Regex> = LazyLock::new(|| {
    #[allow(clippy::expect_used)]
    Regex::new(YOUTUBE_PATTERN).expect("内置正则必须能编过")
});

/// 链接里的 YouTube 视频 id（11 位）；不是 YouTube 视频链接时为 `None`。
#[must_use]
pub fn youtube_video_id(url: &str) -> Option<String> {
    YOUTUBE_RE
        .captures(url)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_owned())
}

/// 提交绑定时的稿件时长（秒）。基线 `(duration / 1000).round()`。
#[must_use]
pub fn duration_sec(duration_ms: i64) -> i64 {
    (duration_ms + 500).div_euclid(1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_the_baseline_url_shapes() {
        for (url, id) in [
            ("https://www.youtube.com/watch?v=dQw4w9WgXcQ", "dQw4w9WgXcQ"),
            ("https://youtu.be/dQw4w9WgXcQ?t=10", "dQw4w9WgXcQ"),
            ("https://www.youtube.com/embed/dQw4w9WgXcQ", "dQw4w9WgXcQ"),
            ("https://www.youtube.com/v/dQw4w9WgXcQ", "dQw4w9WgXcQ"),
            (
                "https://www.youtube.com/watch?feature=share&v=dQw4w9WgXcQ",
                "dQw4w9WgXcQ",
            ),
            ("HTTPS://YOUTU.BE/dQw4w9WgXcQ", "dQw4w9WgXcQ"),
        ] {
            assert_eq!(youtube_video_id(url).as_deref(), Some(id), "{url}");
        }
    }

    #[test]
    fn other_links_are_not_youtube() {
        assert_eq!(
            youtube_video_id("https://www.bilibili.com/video/BV1xx411c7mD"),
            None
        );
        assert_eq!(youtube_video_id("https://www.youtube.com/@channel"), None);
        assert_eq!(youtube_video_id("https://youtu.be/short"), None);
    }

    #[test]
    fn duration_rounds_like_the_baseline() {
        assert_eq!(duration_sec(0), 0);
        assert_eq!(duration_sec(1499), 1);
        assert_eq!(duration_sec(1500), 2);
        assert_eq!(duration_sec(300_000), 300);
    }
}
