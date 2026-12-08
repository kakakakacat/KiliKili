//! 离线缓存的选档（#644）：从一次取流结果定下「这一条下哪一档、哪条流、
//! 哪个地址」。
//!
//! 基线在 `v0.1.0:lib/http/download.dart` 的 `DownloadHttp.getVideoUrl`：有 DASH 就
//! 按条目的偏好画质 / 音质 `findTargetVideo` / `findTargetAudio`，再
//! `getCdnUrl` 挑地址；没有 DASH 就取 `durl` 第一段。
//!
//! 与基线的差异（EPIC #357 评论、#586 / PR #588 定下的规则）：偏好画质先经
//! [`downgrade_video`] 落到 DASH 实际有的档位上，再交给 [`find_target_video`]
//! 选编码——批量下载时首个 P 选的档就是其余各 P 的上限，HDR 类档位降级时
//! 先找别的 HDR 档、没有再退到 4K 及以下。基线直接按代码大小找「不超过偏好
//! 的最高档」，选了杜比视界的批量任务在只有 HDR 真彩的分 P 上会掉到 4K。
//!
//! 本模块不做 I/O。

use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::playurl::{MediaStream, PlayUrl};

use crate::cdn::pick_cdn_url;
use crate::media_select::{FormatCandidate, VideoCandidate, find_target_audio, find_target_video};
use crate::play_plan::{PlayPrefs, candidate_urls};
use crate::quality::downgrade_video;

/// 没有 DASH、`support_formats` 里也找不到当前档时的画质（基线
/// `VideoQuality.clear480`）。
pub const DURL_FALLBACK_QUALITY: i64 = 32;

/// 画质的短名（基线 `VideoQuality.shortDesc`），写进条目的
/// `quality_pithy_description`。表里没有的给代码数字（基线 `fromId`）。
#[must_use]
pub fn video_quality_short_label(code: i64) -> String {
    video_quality_short_name(code).map_or_else(|| code.to_string(), str::to_owned)
}

/// 离线缓存卡片右上角的画质角标（基线 `BiliDownloadEntryInfo.qaBadge`）：
/// 认得 `video_quality` 就用它的短名，否则（或没有）用条目里存的
/// `quality_pithy_description`。
#[must_use]
pub fn entry_quality_badge(video_quality: Option<i64>, pithy: &str) -> String {
    video_quality
        .and_then(video_quality_short_name)
        .unwrap_or(pithy)
        .to_owned()
}

/// 画质短名表（基线 `VideoQuality.safeFromCode(code)?.shortDesc`）。
fn video_quality_short_name(code: i64) -> Option<&'static str> {
    Some(match code {
        129 => "HDR Vivid",
        127 => "8K",
        126 => "杜比",
        125 => "HDR",
        120 => "4K",
        116 => "1080P60",
        112 => "1080P+",
        100 => "智能修复",
        80 => "1080P",
        74 => "720P60",
        64 => "720P",
        32 => "480P",
        16 => "360P",
        6 => "240P",
        _ => return None,
    })
}

/// DASH 的一条流（写进 `index.json` 的 `video` / `audio`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamFile {
    pub id: i64,
    pub url: String,
    pub bandwidth: i64,
    pub codecid: i64,
    pub frame_rate: String,
    pub width: i64,
    pub height: i64,
}

/// 要下的媒体。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadMedia {
    /// DASH：视频一轨，可能还有音频一轨（`index.json` 的 Type2）。
    Dash {
        duration: i64,
        video: StreamFile,
        audio: Option<StreamFile>,
    },
    /// 整段流（`index.json` 的 Type1），只取第一段（同基线）。
    Durl {
        url: String,
        bytes: i64,
        length: i64,
        order: i64,
        format: String,
    },
}

/// 一次选档的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadPlan {
    /// 实际下的画质；也是条目的 `type_tag`（媒体子目录名）。
    pub quality: i64,
    /// 条目的 `quality_pithy_description`。
    pub description: String,
    pub media: DownloadMedia,
}

/// 按条目的偏好画质 / 音质选档。
///
/// `prefer_audio` 是条目的偏好音质，条目没存时由调用方给设置里的默认音质
/// （基线 `entry.preferedAudioQuality ?? Pref.defaultAudioQa`）。编码与 CDN
/// 偏好取 `prefs`；`prefs.video_quality` 用不上（条目已经定了偏好画质）。
///
/// # Errors
/// 基线在这些位置抛异常、条目进「获取播放地址失败」：有 DASH 但没有视频流
/// 或缺 `duration`、编码认不出（见 [`find_target_video`]）；没有 DASH 时
/// `durl` 为空或缺 `format`。
pub fn plan(
    play: &PlayUrl,
    prefer_video: i64,
    prefer_audio: i64,
    prefs: &PlayPrefs,
) -> Result<DownloadPlan, DomainError> {
    match &play.dash {
        Some(dash) => {
            let videos = dash.video.as_deref().unwrap_or_default();
            let ids: Vec<i64> = videos.iter().map(|v| v.id).collect();
            let quality = downgrade_video(&ids, prefer_video).unwrap_or(prefer_video);
            let candidates: Vec<VideoCandidate> = videos.iter().map(VideoCandidate::from).collect();
            let formats: Vec<FormatCandidate> = play
                .support_formats
                .as_deref()
                .unwrap_or_default()
                .iter()
                .map(FormatCandidate::from)
                .collect();
            let selection = find_target_video(&candidates, quality, None, &formats, &prefs.codecs)?;
            let description = play
                .support_formats
                .as_deref()
                .and_then(|f| f.get(selection.format_index))
                .and_then(|f| f.display_desc.clone())
                .unwrap_or_else(|| video_quality_short_label(selection.quality));
            let video = stream_file(&videos[selection.video_index], prefs, false);

            let audios = dash.audio.as_deref().unwrap_or_default();
            let audio = if audios.is_empty() {
                None
            } else {
                let ids: Vec<i64> = audios.iter().map(|a| a.id).collect();
                let index = find_target_audio(&ids, prefer_audio)?;
                Some(stream_file(&audios[index], prefs, true))
            };
            let duration = dash
                .duration
                .ok_or_else(|| DomainError::new(ErrorKind::Remote, "DASH 缺 duration"))?;
            Ok(DownloadPlan {
                quality: selection.quality,
                description,
                media: DownloadMedia::Dash {
                    duration,
                    video,
                    audio,
                },
            })
        }
        None => {
            let first = play
                .durl
                .as_deref()
                .and_then(<[_]>::first)
                .ok_or_else(|| DomainError::new(ErrorKind::Remote, "视频资源不存在"))?;
            let format_item = play
                .support_formats
                .as_deref()
                .unwrap_or_default()
                .iter()
                .find(|f| f.quality.is_some() && f.quality == play.quality);
            let description = format_item
                .and_then(|f| f.display_desc.clone())
                .unwrap_or_else(|| video_quality_short_label(DURL_FALLBACK_QUALITY));
            let quality = format_item
                .and_then(|f| f.quality)
                .unwrap_or(DURL_FALLBACK_QUALITY);
            let urls = candidate_urls(first.url.as_deref(), first.backup_url.as_deref());
            let format = play
                .format
                .clone()
                .ok_or_else(|| DomainError::new(ErrorKind::Remote, "整段流缺 format"))?;
            Ok(DownloadPlan {
                quality,
                description,
                media: DownloadMedia::Durl {
                    url: pick_cdn_url(&urls, prefs.cdn, false, prefs.disable_audio_cdn),
                    bytes: first.size.unwrap_or(0),
                    length: first.length.unwrap_or(0),
                    order: first.order.unwrap_or(0),
                    format,
                },
            })
        }
    }
}

fn stream_file(stream: &MediaStream, prefs: &PlayPrefs, is_audio: bool) -> StreamFile {
    let urls = candidate_urls(stream.base_url.as_deref(), stream.backup_url.as_deref());
    StreamFile {
        id: stream.id,
        url: pick_cdn_url(&urls, prefs.cdn, is_audio, prefs.disable_audio_cdn),
        bandwidth: stream.band_width.unwrap_or(0),
        codecid: stream.codecid.unwrap_or(0),
        frame_rate: stream.frame_rate.clone().unwrap_or_default(),
        width: stream.width.unwrap_or(1),
        height: stream.height.unwrap_or(1),
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::cdn::CdnService;
    use bili_api::playurl::{Outcome, parse};
    use bili_domain::video::VideoType;

    fn fixture(body: &str, kind: VideoType) -> PlayUrl {
        // 课程那份是降级接口的响应。
        let fallback = kind == VideoType::Pugv;
        match parse(body, kind, fallback).expect("解析") {
            Outcome::Ready(play) => *play,
            Outcome::NeedsFallback => panic!("不应走降级"),
        }
    }

    fn dash_fixture() -> PlayUrl {
        fixture(
            include_str!("../../bili-api/tests/fixtures/play_url/dash_anonymous.ugc.raw.json"),
            VideoType::Ugc,
        )
    }

    fn base_prefs() -> PlayPrefs {
        PlayPrefs {
            cdn: CdnService::BaseUrl,
            ..PlayPrefs::default()
        }
    }

    #[test]
    fn entry_quality_badge_prefers_the_known_code() {
        assert_eq!(entry_quality_badge(Some(80), "高清"), "1080P");
        assert_eq!(entry_quality_badge(Some(999), "高清"), "高清");
        assert_eq!(entry_quality_badge(None, "720P"), "720P");
        assert_eq!(video_quality_short_label(999), "999");
    }

    #[test]
    fn dash_takes_highest_not_above_preference() {
        let play = dash_fixture();
        let p = plan(&play, 127, 30251, &base_prefs()).expect("选档");
        // 流里最高 80；编码偏好 AVC 在前，取第一条 avc1。
        assert_eq!((p.quality, p.description.as_str()), (80, "1080P"));
        let DownloadMedia::Dash {
            duration,
            video,
            audio,
        } = &p.media
        else {
            panic!("应是 DASH");
        };
        assert_eq!(*duration, 2014);
        assert_eq!(video.id, 80);
        assert_eq!(video.codecid, 7);
        assert_eq!(
            video.url,
            "https://cdn.example.invalid/v-80-7.m4s?token=PLACEHOLDER"
        );
        assert_eq!(audio.as_ref().map(|a| a.id), Some(30232));
    }

    #[test]
    fn dash_downgrades_to_an_available_tier() {
        let play = dash_fixture();
        // 偏好 74（720P60）不在流里：降到不超过它的最高档 64；音质按 rank 降。
        let p = plan(&play, 74, 30216, &base_prefs()).expect("选档");
        assert_eq!((p.quality, p.description.as_str()), (64, "720P"));
        let DownloadMedia::Dash { audio, .. } = &p.media else {
            panic!("应是 DASH");
        };
        assert_eq!(audio.as_ref().map(|a| a.id), Some(30216));
        // 偏好低于最低档：取最低档。
        let p = plan(&play, 6, 30216, &base_prefs()).expect("选档");
        assert_eq!(p.quality, 32);
        // support_formats 没有 32：基线 `firstWhere(orElse: first)` 取第一项的名字。
        assert_eq!(p.description, "1080P");
    }

    #[test]
    fn durl_takes_first_segment_and_current_format() {
        let play = fixture(
            include_str!(
                "../../bili-api/tests/fixtures/play_url/durl_progress.pugv-fallback.raw.json"
            ),
            VideoType::Pugv,
        );
        let p = plan(&play, 80, 30251, &base_prefs()).expect("选档");
        assert_eq!(p.quality, 64);
        assert_eq!(p.description, "720P");
        assert_eq!(
            p.media,
            DownloadMedia::Durl {
                url: "https://cdn.example.invalid/pugv-1.flv?token=PLACEHOLDER".to_owned(),
                bytes: 52_428_800,
                length: 603_000,
                order: 1,
                format: "flv720".to_owned(),
            }
        );
    }

    #[test]
    fn durl_without_matching_format_falls_back_to_480() {
        let mut play = fixture(
            include_str!(
                "../../bili-api/tests/fixtures/play_url/durl_progress.pugv-fallback.raw.json"
            ),
            VideoType::Pugv,
        );
        play.quality = Some(16);
        let p = plan(&play, 80, 30251, &base_prefs()).expect("选档");
        assert_eq!((p.quality, p.description.as_str()), (32, "480P"));
    }

    #[test]
    fn missing_streams_fail_like_baseline() {
        let mut play = dash_fixture();
        play.dash.as_mut().expect("有 DASH").video = Some(Vec::new());
        assert!(plan(&play, 80, 30251, &base_prefs()).is_err());
        play.dash = None;
        play.durl = None;
        assert!(plan(&play, 80, 30251, &base_prefs()).is_err());
    }

    #[test]
    fn short_labels() {
        assert_eq!(video_quality_short_label(116), "1080P60");
        assert_eq!(video_quality_short_label(126), "杜比");
        assert_eq!(video_quality_short_label(999), "999");
    }
}
