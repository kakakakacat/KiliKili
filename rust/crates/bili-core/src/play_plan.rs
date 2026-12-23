//! 从一次取流结果算出「这次要播什么」：清晰度、编码、音轨、CDN 地址与
//! 清晰度菜单。
//!
//! 基线把这一串决定写在播放页控制器里（`v0.1.0:lib/pages/video/controller.dart`
//! 的 `_queryVideoUrl` / `updatePlayer` / `findVideoByQa`），每一步调的是已经
//! 下沉到本 crate 的规则（[`crate::media_select`]、[`crate::cdn`]）。Slint 宿主
//! （#370）不该在宿主里把这串调用顺序抄一遍（AGENTS.md §2：
//! 选流/选码、候选 URL 顺序都属于必须下沉的规则），所以把**编排**也放到这里，
//! 宿主只拿结果去开播放器、画菜单。
//!
//! 本模块不做 I/O；补档那次取流（`missing_video_quality_below_highest` +
//! `merge_video_streams`）在 `bili_api::client::fetch_play_url_supplemented`。

use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::player::MediaSource;
use bili_domain::playurl::{MediaStream, PlayUrl};

use crate::cdn::{CdnService, cdn_candidates, pick_cdn_url};
use crate::cdn_failover::SourceCandidates;
use crate::media_select::{
    FormatCandidate, VideoCandidate, VideoCodec, find_target_audio, find_target_video,
};
use crate::quality::{VideoQualityPref, pick_video_quality};

/// 取流时请求的清晰度：基线固定用 `VideoQuality.hdrVivid.code`（129）去要
/// 「能给的全部」，再按用户偏好在结果里挑。
pub const REQUEST_QUALITY: i64 = 129;

/// 用户的播放偏好。
///
/// [`Default`] 是基线在**桌面**上的默认值（`Pref.defaultVideoQa`
/// 等，`v0.1.0:lib/utils/storage_pref.dart`）；移动端在蜂窝网络下另有一组默认值，
/// 随移动端胶水另做。Slint 宿主按设置装配（`crate::prefs::play_prefs`，
/// #617），这组值即设置项表的默认值。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayPrefs {
    /// 偏好画质：上限加「HDR 优先」（#586）。基线是单个档位代码
    /// `VideoQuality.super8k`（127），按「不超过它的最高档」选；新模型的
    /// 默认值见 [`VideoQualityPref::default`]。
    pub video_quality: VideoQualityPref,
    /// 偏好音质。基线默认 `AudioQuality.hiRes`（30251）。
    pub audio_quality: i64,
    /// 编码偏好，顺序即优先级。基线默认 `[AVC, AV1]`。
    pub codecs: Vec<VideoCodec>,
    /// 基线默认 `CDNService.backupUrl`。
    pub cdn: CdnService,
    /// 基线默认 `false`。
    pub disable_audio_cdn: bool,
}

impl Default for PlayPrefs {
    fn default() -> Self {
        Self {
            video_quality: VideoQualityPref::default(),
            audio_quality: 30251,
            codecs: vec![VideoCodec::Avc, VideoCodec::Av1],
            cdn: CdnService::BackupUrl,
            disable_audio_cdn: false,
        }
    }
}

/// 清晰度菜单的一项。顺序与 `support_formats` 一致（服务端按从高到低给）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QualityOption {
    pub quality: i64,
    /// 展示名：`new_desc` → `display_desc` → 档位数字（基线 `videoQualityOf`）。
    pub label: String,
    /// DASH 里有没有这一档的流。没有的（通常要登录或大会员）基线标灰、不可点。
    pub available: bool,
    /// 这一档要大会员（[`crate::quality::video_quality_needs_vip`]）。标灰时
    /// 宿主据此注明「大会员」，与「要登录」的档位区分开。
    pub need_vip: bool,
}

/// 一次选流的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayPlan {
    pub source: MediaSource,
    /// 视频、音频各自的候选地址，连不上时换线路用（[`crate::cdn_failover`]）；
    /// `source` 就是各自的第一个。整段流分成几段时为空，不换。
    pub candidates: SourceCandidates,
    /// 实际选中的清晰度。
    pub quality: i64,
    /// 实际选中的编码；整段流（durl）没有编码可选，按基线记为 AVC。
    pub codec: VideoCodec,
    /// 实际选中的音质；没有音轨时为 `None`。
    pub audio_quality: Option<i64>,
    /// 清晰度菜单。整段流时为空（基线：「当前视频不支持选择画质」）。
    pub options: Vec<QualityOption>,
}

/// 首次起播：按偏好选。
///
/// 先用 [`pick_video_quality`] 在 DASH 实际有的档位里定下一档，再交给
/// [`find_target_video`] 选编码与流。
///
/// # Errors
/// 既没有 DASH 也没有整段流 → `Remote`（基线「视频资源不存在」）；选流算法
/// 失败沿用 [`find_target_video`] 的错误。
pub fn plan(play: &PlayUrl, prefs: &PlayPrefs) -> Result<PlayPlan, DomainError> {
    let available: Vec<i64> = play
        .dash
        .as_ref()
        .and_then(|d| d.video.as_deref())
        .unwrap_or_default()
        .iter()
        .map(|v| v.id)
        .collect();
    // DASH 为空时走整段流，档位用不上；给什么都行。
    let quality = pick_video_quality(&available, prefs.video_quality).unwrap_or(0);
    // 档位已经落在 DASH 实际有的流上，不再让 `accept_quality` 参与定档
    // （它可能列出 DASH 里没有的档位，见 `find_target_video`）。
    plan_inner(play, quality, None, &prefs.codecs, prefs)
}

/// 切清晰度：同 [`plan`]，但当前编码排在偏好最前（基线 `findVideoByQa`
/// 先找与当前编码相同的流，找不到再按偏好顺序）。
///
/// # Errors
/// 同 [`plan`]。
pub fn switch_quality(
    play: &PlayUrl,
    prefs: &PlayPrefs,
    quality: i64,
    current_codec: VideoCodec,
) -> Result<PlayPlan, DomainError> {
    let mut codecs = vec![current_codec];
    codecs.extend(prefs.codecs.iter().copied().filter(|c| *c != current_codec));
    plan_inner(
        play,
        quality,
        play.accept_quality.as_deref(),
        &codecs,
        prefs,
    )
}

fn plan_inner(
    play: &PlayUrl,
    prefer_quality: i64,
    accept_quality: Option<&[i64]>,
    codecs: &[VideoCodec],
    prefs: &PlayPrefs,
) -> Result<PlayPlan, DomainError> {
    let videos = play
        .dash
        .as_ref()
        .and_then(|d| d.video.as_deref())
        .filter(|v| !v.is_empty());
    let Some(videos) = videos else {
        return plan_durl(play, prefs);
    };

    let candidates: Vec<VideoCandidate> = videos.iter().map(VideoCandidate::from).collect();
    let formats: Vec<FormatCandidate> = play
        .support_formats
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(FormatCandidate::from)
        .collect();
    let selection = find_target_video(
        &candidates,
        prefer_quality,
        accept_quality,
        &formats,
        codecs,
    )?;
    let video_urls = pick(&videos[selection.video_index], prefs, false);

    let audios = play
        .dash
        .as_ref()
        .and_then(|d| d.audio.as_deref())
        .unwrap_or_default();
    let (audio_urls, audio_quality) = if audios.is_empty() {
        (Vec::new(), None)
    } else {
        let ids: Vec<i64> = audios.iter().map(|a| a.id).collect();
        let index = find_target_audio(&ids, prefs.audio_quality)?;
        (pick(&audios[index], prefs, true), Some(ids[index]))
    };

    Ok(PlayPlan {
        source: crate::media_kit_port::media_source(
            video_urls.first().cloned().unwrap_or_default(),
            audio_urls.first().cloned(),
            false,
        ),
        candidates: SourceCandidates::new(video_urls, audio_urls),
        quality: selection.quality,
        codec: selection.codec,
        audio_quality,
        options: quality_options(play, videos),
    })
}

/// 没有 DASH 时的整段流兜底（基线注释：实际为 FLV/MP4，已被淘汰）。
fn plan_durl(play: &PlayUrl, prefs: &PlayPrefs) -> Result<PlayPlan, DomainError> {
    let parts = play.durl.as_deref().unwrap_or_default();
    let urls: Vec<String> = parts
        .iter()
        .map(|d| {
            let candidates = candidate_urls(d.url.as_deref(), d.backup_url.as_deref());
            pick_cdn_url(&candidates, prefs.cdn, false, prefs.disable_audio_cdn)
        })
        .filter(|u| !u.is_empty())
        .collect();
    if urls.is_empty() {
        return Err(DomainError::new(ErrorKind::Remote, "视频资源不存在"));
    }
    let candidates = match parts {
        [one] => cdn_candidates(
            &candidate_urls(one.url.as_deref(), one.backup_url.as_deref()),
            prefs.cdn,
            false,
            prefs.disable_audio_cdn,
        ),
        _ => Vec::new(),
    };
    Ok(PlayPlan {
        candidates: SourceCandidates::new(candidates, Vec::new()),
        source: MediaSource::Segments(urls.into_iter().map(Into::into).collect()),
        quality: play.quality.unwrap_or(0),
        codec: VideoCodec::Avc,
        audio_quality: None,
        options: Vec::new(),
    })
}

fn quality_options(play: &PlayUrl, videos: &[MediaStream]) -> Vec<QualityOption> {
    play.support_formats
        .as_deref()
        .unwrap_or_default()
        .iter()
        .filter_map(|f| {
            let quality = f.quality?;
            let label = f
                .new_desc
                .clone()
                .or_else(|| f.display_desc.clone())
                .unwrap_or_else(|| quality.to_string());
            Some(QualityOption {
                quality,
                label,
                available: videos.iter().any(|v| v.id == quality),
                need_vip: crate::quality::video_quality_needs_vip(quality),
            })
        })
        .collect()
}

fn pick(stream: &MediaStream, prefs: &PlayPrefs, is_audio: bool) -> Vec<String> {
    let urls = candidate_urls(stream.base_url.as_deref(), stream.backup_url.as_deref());
    cdn_candidates(&urls, prefs.cdn, is_audio, prefs.disable_audio_cdn)
}

/// 主地址在前、备用地址依次在后，空串剔除。
pub(crate) fn candidate_urls(main: Option<&str>, backup: Option<&[String]>) -> Vec<String> {
    main.filter(|s| !s.is_empty())
        .map(str::to_owned)
        .into_iter()
        .chain(
            backup
                .unwrap_or_default()
                .iter()
                .filter(|s| !s.is_empty())
                .cloned(),
        )
        .collect()
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use bili_api::playurl::{Outcome, parse};
    use bili_domain::video::VideoType;

    fn play(data: &str) -> PlayUrl {
        let body = format!(r#"{{"code":0,"message":"0","data":{data}}}"#);
        match parse(&body, VideoType::Ugc, false).expect("解析") {
            Outcome::Ready(play) => *play,
            Outcome::NeedsFallback => panic!("不应走降级"),
        }
    }

    fn sample() -> PlayUrl {
        play(
            r#"{
            "quality": 80,
            "accept_quality": [112, 80, 64],
            "support_formats": [
                {"quality": 112, "new_description": "1080P 高码率", "codecs": ["avc1.640032"]},
                {"quality": 80, "new_description": "1080P 高清", "codecs": ["avc1.640032", "hev1.1.6.L150"]},
                {"quality": 64, "new_description": "720P 准高清", "codecs": ["avc1.640028", "hev1.1.6.L120"]}
            ],
            "dash": {
                "video": [
                    {"id": 80, "base_url": "https://a.invalid/80-hevc", "codecs": "hev1.1.6.L150"},
                    {"id": 80, "base_url": "https://a.invalid/80-avc", "codecs": "avc1.640032"},
                    {"id": 64, "base_url": "https://a.invalid/64-hevc", "codecs": "hev1.1.6.L120"},
                    {"id": 64, "base_url": "https://a.invalid/64-avc", "codecs": "avc1.640028"}
                ],
                "audio": [
                    {"id": 30280, "base_url": "https://a.invalid/a-30280", "codecs": "mp4a.40.2"},
                    {"id": 30216, "base_url": "https://a.invalid/a-30216", "codecs": "mp4a.40.2"}
                ]
            }
        }"#,
        )
    }

    fn urls(source: &MediaSource) -> (String, String) {
        match source {
            MediaSource::Dash { video, audio } => (video.expose().clone(), audio.expose().clone()),
            MediaSource::Segments(_) => panic!("应为 DASH"),
        }
    }

    #[test]
    fn default_prefs_pick_the_highest_available_avc() {
        let plan = plan(&sample(), &PlayPrefs::default()).expect("选流");
        assert_eq!(plan.quality, 80);
        assert_eq!(plan.codec, VideoCodec::Avc);
        assert_eq!(plan.audio_quality, Some(30280));
        let (video, audio) = urls(&plan.source);
        assert_eq!(video, "https://a.invalid/80-avc");
        assert_eq!(audio, "https://a.invalid/a-30280");
    }

    #[test]
    fn options_follow_support_formats_and_mark_missing_streams() {
        let plan = plan(&sample(), &PlayPrefs::default()).expect("选流");
        let got: Vec<(i64, &str, bool)> = plan
            .options
            .iter()
            .map(|o| (o.quality, o.label.as_str(), o.available))
            .collect();
        assert_eq!(
            got,
            vec![
                (112, "1080P 高码率", false),
                (80, "1080P 高清", true),
                (64, "720P 准高清", true),
            ]
        );
    }

    #[test]
    fn hdr_preference_decides_between_dolby_and_4k() {
        let play = play(
            r#"{
            "accept_quality": [126, 120, 80],
            "support_formats": [
                {"quality": 126, "codecs": ["hev1.2.4.L153"]},
                {"quality": 120, "codecs": ["avc1.640033"]},
                {"quality": 80, "codecs": ["avc1.640032"]}
            ],
            "dash": {
                "video": [
                    {"id": 126, "base_url": "https://a.invalid/126", "codecs": "hev1.2.4.L153"},
                    {"id": 120, "base_url": "https://a.invalid/120", "codecs": "avc1.640033"},
                    {"id": 80, "base_url": "https://a.invalid/80", "codecs": "avc1.640032"}
                ],
                "audio": [{"id": 30280, "base_url": "https://a.invalid/a"}]
            }
        }"#,
        );
        let mut prefs = PlayPrefs::default();
        assert_eq!(plan(&play, &prefs).expect("HDR 优先").quality, 126);
        prefs.video_quality.prefer_hdr = false;
        assert_eq!(plan(&play, &prefs).expect("关掉 HDR").quality, 120);
        prefs.video_quality.max = 112;
        assert_eq!(plan(&play, &prefs).expect("上限 1080P+").quality, 80);
    }

    #[test]
    fn switching_keeps_the_current_codec_first() {
        let prefs = PlayPrefs::default();
        let plan = switch_quality(&sample(), &prefs, 64, VideoCodec::Hevc).expect("切换");
        assert_eq!(plan.quality, 64);
        assert_eq!(plan.codec, VideoCodec::Hevc);
        assert_eq!(urls(&plan.source).0, "https://a.invalid/64-hevc");
    }

    #[test]
    fn durl_falls_back_to_segments_without_a_menu() {
        let play = play(
            r#"{"quality": 32, "durl": [{"order": 1, "url": "", "backup_url": ["https://b.invalid/flv"]}]}"#,
        );
        let plan = plan(&play, &PlayPrefs::default()).expect("整段流");
        assert_eq!(plan.quality, 32);
        assert!(plan.options.is_empty());
        assert_eq!(
            plan.source,
            MediaSource::Segments(vec!["https://b.invalid/flv".to_owned().into()])
        );
    }

    #[test]
    fn nothing_to_play_is_a_remote_error() {
        let err = plan(&play("{}"), &PlayPrefs::default()).expect_err("无资源");
        assert_eq!(err.kind(), ErrorKind::Remote);
    }
}
