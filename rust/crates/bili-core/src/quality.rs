//! 清晰度与音质的档位表、「偏好上限」选流规则，以及下载面板的选项（#586）。
//!
//! ## 为什么有这个模块
//!
//! 基线的下载面板与设置页直接列出客户端静态表的全部档位（14 档画质，
//! 含 8K、杜比视界、HDR 真彩、HDR Vivid、智能修复；6 档音质，含两个同名的
//! 「杜比全景声」），与当前视频有什么无关，B 站官网也没有这些选项，用户会
//! 误以为视频有 8K 或杜比。#586 定下的新做法：
//!
//! - **设置页**只列分辨率档，语义是「最高到这一档」（[`video_quality_caps`]、
//!   [`audio_quality_caps`]）；杜比视界 / HDR 真彩 / HDR Vivid 不再是档位，
//!   改成一个开关「有 HDR/杜比视界时优先」（[`VideoQualityPref::prefer_hdr`]）。
//!   智能修复（100）不进设置页，也不设开关。
//! - **下载面板**按这个视频实际的 `support_formats` 列（[`download_options`]）；
//!   批量下载多个分 P 时，以首个 P 选定的档位为上限，其余 P 没有这一档就
//!   自动降级（[`downgrade_video`]、[`downgrade_audio`]）。取流失败时宿主
//!   退回设置页那张「偏好上限」表。
//!
//! 档位名是查表规则（AGENTS.md §2），所以表放在这里而不是宿主；宿主只负责
//! 把「最高 」这类文案拼上去。

use bili_domain::playurl::PlayUrl;

use crate::media_select::{audio_rank, find_target_audio};
use crate::play_plan::QualityOption;

/// 档位代码与它的展示名。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QualityLabel {
    pub code: i64,
    pub label: &'static str,
}

/// HDR Vivid。
pub const HDR_VIVID: i64 = 129;
/// 8K 超高清。
pub const SUPER_8K: i64 = 127;
/// 杜比视界。
pub const DOLBY_VISION: i64 = 126;
/// HDR 真彩。
pub const HDR: i64 = 125;
/// 4K 超高清。HDR 类档位只在上限不低于这一档时才会被选中。
pub const SUPER_4K: i64 = 120;

const fn label(code: i64, label: &'static str) -> QualityLabel {
    QualityLabel { code, label }
}

/// 设置页「最高画质」的选项，从高到低。只有分辨率档。
const VIDEO_CAPS: &[QualityLabel] = &[
    label(SUPER_8K, "8K 超高清"),
    label(SUPER_4K, "4K 超高清"),
    label(116, "1080P 60帧"),
    label(112, "1080P 高码率"),
    label(80, "1080P 高清"),
    label(74, "720P 60帧"),
    label(64, "720P 准高清"),
    label(32, "480P 标清"),
    label(16, "360P 流畅"),
    label(6, "240P 极速"),
];

/// 不进设置页、但视频里可能出现的档位，只用来查名字。
const VIDEO_EXTRA: &[QualityLabel] = &[
    label(HDR_VIVID, "HDR Vivid"),
    label(DOLBY_VISION, "杜比视界"),
    label(HDR, "HDR 真彩"),
    label(100, "智能修复"),
];

/// 设置页「最高音质」的选项，从高到低。30255 与 30250 都叫「杜比全景声」、
/// rank 相同（[`audio_rank`]），合成一项，用 30250 代表。
const AUDIO_CAPS: &[QualityLabel] = &[
    label(30251, "Hi-Res无损"),
    label(30250, "杜比全景声"),
    label(30280, "192K"),
    label(30232, "132K"),
    label(30216, "64K"),
];

/// 设置页「最高画质」的选项，从高到低。宿主展示为「最高 {label}」，并注明
/// 「视频没有该档时自动降级」。取流失败时下载面板也退回这张表。
#[must_use]
pub const fn video_quality_caps() -> &'static [QualityLabel] {
    VIDEO_CAPS
}

/// 设置页「最高音质」的选项，从高到低。
#[must_use]
pub const fn audio_quality_caps() -> &'static [QualityLabel] {
    AUDIO_CAPS
}

/// 这一档画质要不要大会员：1080P 高码率（112）及以上——1080P 60帧、4K、
/// HDR、杜比视界、8K 都是会员档；1080P 高清（80）及以下至多要登录。
/// 取流接口不总带 `need_vip`（匿名取流的 `support_formats` 里就没有），所以按
/// 档位判断。
#[must_use]
pub const fn video_quality_needs_vip(code: i64) -> bool {
    code >= 112
}

/// 画质档位名；表里没有的返回 `None`（宿主或调用方再退回服务端给的名字或数字）。
#[must_use]
pub fn video_quality_label(code: i64) -> Option<&'static str> {
    VIDEO_CAPS
        .iter()
        .chain(VIDEO_EXTRA)
        .find(|q| q.code == code)
        .map(|q| q.label)
}

/// 音质档位名。30255 与 30250 都叫「杜比全景声」。
#[must_use]
pub fn audio_quality_label(code: i64) -> Option<&'static str> {
    if code == 30255 {
        return Some("杜比全景声");
    }
    AUDIO_CAPS.iter().find(|q| q.code == code).map(|q| q.label)
}

/// 存着的画质代码在设置页「最高画质」里算哪一项（#617）：不超过它的最高档；
/// 比最低档还低时取最低档。
///
/// 设置项 `defaultVideoQa` 沿用基线的键，旧值可能是 HDR 类档位或智能修复
/// （基线的下拉是全量档位）：129 → 8K、126 / 125 → 4K、100 → 1080P。选流照旧
/// 按「不超过存的代码」（[`pick_video_quality`]），这里只决定设置页勾哪一项，
/// 不改存储——用户在设置页重新选了才写成新档位。
#[must_use]
pub fn video_quality_cap(code: i64) -> i64 {
    VIDEO_CAPS
        .iter()
        .map(|q| q.code)
        .find(|c| *c <= code)
        .unwrap_or_else(|| VIDEO_CAPS.last().map_or(code, |q| q.code))
}

/// 存着的音质代码在设置页「最高音质」里算哪一项：按音质 rank（30255 与 30250
/// 同 rank，合成 30250）取不超过它的最高档；认不出的代码取最低档。
#[must_use]
pub fn audio_quality_cap(code: i64) -> i64 {
    let rank = audio_rank(code);
    AUDIO_CAPS
        .iter()
        .map(|q| q.code)
        .find(|c| rank > 0 && audio_rank(*c) <= rank)
        .unwrap_or_else(|| AUDIO_CAPS.last().map_or(code, |q| q.code))
}

/// 是不是 HDR 类档位（HDR Vivid / 杜比视界 / HDR 真彩）。
#[must_use]
pub const fn is_hdr(code: i64) -> bool {
    matches!(code, HDR_VIVID | DOLBY_VISION | HDR)
}

/// 画质偏好：「最高到哪一档」加「有 HDR 时是否优先」。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoQualityPref {
    /// 上限，取 [`video_quality_caps`] 里的代码。
    pub max: i64,
    /// 有 HDR/杜比视界时优先。只在 `max` 不低于 4K 时生效。
    pub prefer_hdr: bool,
}

impl Default for VideoQualityPref {
    /// 上限 8K、HDR 优先。基线默认偏好是 127，按「不超过 127 的最高档」选，
    /// 视频有杜比视界或 HDR 真彩时会选到它们；默认开着 HDR 优先，起播结果
    /// 与基线最接近（差别只在 HDR Vivid：基线因 129 > 127 选不到，这里会选）。
    fn default() -> Self {
        Self {
            max: SUPER_8K,
            prefer_hdr: true,
        }
    }
}

impl VideoQualityPref {
    /// 在播放器里手动切到某一档之后的偏好（基线切画质会改 `cacheVideoQa`，
    /// 之后打开的视频也按这一档）。
    ///
    /// - 切到 HDR 类档位：打开 HDR 优先，上限至少提到 4K（否则开关不生效）；
    /// - 切到其他档位：上限改成这一档，关掉 HDR 优先——用户在有 HDR 的
    ///   视频里特意选了非 HDR 档，下一个视频不该又自动跳回 HDR。
    #[must_use]
    pub fn after_manual_pick(self, quality: i64) -> Self {
        if is_hdr(quality) {
            Self {
                max: self.max.max(SUPER_4K),
                prefer_hdr: true,
            }
        } else {
            Self {
                max: quality,
                prefer_hdr: false,
            }
        }
    }
}

/// 按偏好从这个视频实际有的档位里挑一档。
///
/// 1. `prefer_hdr` 打开、上限不低于 4K、视频有 HDR 类档位 → 取其中最高的
///    （按代码：HDR Vivid > 杜比视界 > HDR 真彩）；
/// 2. 否则在非 HDR 档位里取不超过上限的最高档；
/// 3. 都超过上限时取最低档（与基线 `findTargetMedia` 的兜底一致）；
///    视频只有 HDR 档时也只能选它。
///
/// `available` 为空时返回 `None`。
#[must_use]
pub fn pick_video_quality(available: &[i64], pref: VideoQualityPref) -> Option<i64> {
    let hdr = available.iter().copied().filter(|q| is_hdr(*q)).max();
    if pref.prefer_hdr && pref.max >= SUPER_4K && hdr.is_some() {
        return hdr;
    }
    let sdr = || available.iter().copied().filter(|q| !is_hdr(*q));
    sdr()
        .filter(|q| *q <= pref.max)
        .max()
        .or_else(|| sdr().min())
        .or(hdr)
}

/// 批量下载：首个 P 选的是 `chosen`，这一 P 实际有 `available`，下哪一档。
///
/// 有同一档就用它；没有时把 `chosen` 当上限降级——选的是 HDR 类档位就按
/// 「上限 4K、HDR 优先」（先找别的 HDR 档，没有再退到 4K 及以下），否则按
/// 「上限 `chosen`、不要 HDR」。
#[must_use]
pub fn downgrade_video(available: &[i64], chosen: i64) -> Option<i64> {
    if available.contains(&chosen) {
        return Some(chosen);
    }
    let pref = if is_hdr(chosen) {
        VideoQualityPref {
            max: SUPER_4K,
            prefer_hdr: true,
        }
    } else {
        VideoQualityPref {
            max: chosen,
            prefer_hdr: false,
        }
    };
    pick_video_quality(available, pref)
}

/// 批量下载的音质降级：按音质 rank 取不超过 `chosen` 的最高档（同基线
/// `findTargetAudio`）。`available` 为空时返回 `None`。
#[must_use]
pub fn downgrade_audio(available: &[i64], chosen: i64) -> Option<i64> {
    find_target_audio(available, chosen)
        .ok()
        .map(|index| available[index])
}

/// 下载面板的一档音质。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioOption {
    pub quality: i64,
    pub label: String,
}

/// 下载面板的选项：只列这个视频实际有的档位。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadOptions {
    /// 画质，顺序与 `support_formats` 一致（服务端从高到低给）。要登录或
    /// 大会员才有的档位 `available == false`，宿主标灰、不可选，与播放器
    /// 清晰度菜单一致。整段流（无 DASH）时为空。
    pub video: Vec<QualityOption>,
    /// 音质，按 rank 从高到低，同一代码只出现一次。没有音轨时为空。
    pub audio: Vec<AudioOption>,
    /// 按偏好预选的画质（[`pick_video_quality`]），只会落在可选的档位上。
    pub video_default: Option<i64>,
    /// 按偏好预选的音质（[`downgrade_audio`]）。
    pub audio_default: Option<i64>,
}

/// 从一次取流结果生成下载面板的选项。
///
/// 画质名：`new_desc` → `display_desc` → 本模块的档位表 → 代码数字；
/// 音质名：档位表 → 代码数字。
#[must_use]
pub fn download_options(
    play: &PlayUrl,
    video_pref: VideoQualityPref,
    audio_pref: i64,
) -> DownloadOptions {
    let dash = play.dash.as_ref();
    let videos = dash.and_then(|d| d.video.as_deref()).unwrap_or_default();
    let video: Vec<QualityOption> = play
        .support_formats
        .as_deref()
        .unwrap_or_default()
        .iter()
        .filter_map(|f| {
            let quality = f.quality?;
            let label = f
                .new_desc
                .clone()
                .or_else(|| f.display_desc.clone())
                .or_else(|| video_quality_label(quality).map(str::to_owned))
                .unwrap_or_else(|| quality.to_string());
            Some(QualityOption {
                quality,
                label,
                available: videos.iter().any(|v| v.id == quality),
                need_vip: video_quality_needs_vip(quality),
            })
        })
        .collect();
    let selectable: Vec<i64> = video
        .iter()
        .filter(|o| o.available)
        .map(|o| o.quality)
        .collect();
    let video_default = pick_video_quality(&selectable, video_pref);

    let mut audio_codes: Vec<i64> = Vec::new();
    for a in dash.and_then(|d| d.audio.as_deref()).unwrap_or_default() {
        if !audio_codes.contains(&a.id) {
            audio_codes.push(a.id);
        }
    }
    // 稳定排序：rank 相同（两种杜比）保持接口给的先后。
    audio_codes.sort_by_key(|code| std::cmp::Reverse(audio_rank(*code)));
    let audio_default = downgrade_audio(&audio_codes, audio_pref);
    let audio = audio_codes
        .into_iter()
        .map(|quality| AudioOption {
            quality,
            label: audio_quality_label(quality).map_or_else(|| quality.to_string(), str::to_owned),
        })
        .collect();

    DownloadOptions {
        video,
        audio,
        video_default,
        audio_default,
    }
}

/// 下载面板取流失败时的选项（#649）：退回设置页的「偏好上限」两张表，
/// 都可选；预选按偏好落在表里（建任务后各 P 取流时再按实际档位降级）。
#[must_use]
pub fn fallback_download_options(video_pref: VideoQualityPref, audio_pref: i64) -> DownloadOptions {
    let codes: Vec<i64> = VIDEO_CAPS.iter().map(|q| q.code).collect();
    let audio_codes: Vec<i64> = AUDIO_CAPS.iter().map(|q| q.code).collect();
    DownloadOptions {
        video: VIDEO_CAPS
            .iter()
            .map(|q| QualityOption {
                quality: q.code,
                label: q.label.to_owned(),
                available: true,
                need_vip: video_quality_needs_vip(q.code),
            })
            .collect(),
        audio: AUDIO_CAPS
            .iter()
            .map(|q| AudioOption {
                quality: q.code,
                label: q.label.to_owned(),
            })
            .collect(),
        video_default: pick_video_quality(&codes, video_pref),
        audio_default: downgrade_audio(&audio_codes, audio_pref),
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use bili_api::playurl::{Outcome, parse};
    use bili_domain::video::VideoType;

    #[test]
    fn vip_starts_at_1080p_high_bitrate() {
        for code in [112, 116, 120, 125, 126, 127, 129] {
            assert!(video_quality_needs_vip(code), "{code}");
        }
        for code in [6, 16, 32, 64, 74, 80] {
            assert!(!video_quality_needs_vip(code), "{code}");
        }
    }

    const fn pref(max: i64, prefer_hdr: bool) -> VideoQualityPref {
        VideoQualityPref { max, prefer_hdr }
    }

    #[test]
    fn settings_lists_only_resolution_tiers_without_duplicates() {
        let video: Vec<i64> = video_quality_caps().iter().map(|q| q.code).collect();
        assert_eq!(video, [127, 120, 116, 112, 80, 74, 64, 32, 16, 6]);
        assert!(!video.iter().any(|q| is_hdr(*q) || *q == 100));

        let labels: Vec<&str> = audio_quality_caps().iter().map(|q| q.label).collect();
        assert_eq!(labels, ["Hi-Res无损", "杜比全景声", "192K", "132K", "64K"]);
    }

    #[test]
    fn stored_codes_map_onto_setting_caps() {
        assert_eq!(video_quality_cap(129), 127);
        assert_eq!(video_quality_cap(127), 127);
        assert_eq!(video_quality_cap(126), 120);
        assert_eq!(video_quality_cap(125), 120);
        assert_eq!(video_quality_cap(100), 80);
        assert_eq!(video_quality_cap(80), 80);
        assert_eq!(video_quality_cap(1), 6);

        assert_eq!(audio_quality_cap(30251), 30251);
        assert_eq!(audio_quality_cap(30255), 30250);
        assert_eq!(audio_quality_cap(30280), 30280);
        assert_eq!(audio_quality_cap(30216), 30216);
        assert_eq!(audio_quality_cap(1), 30216);
    }

    #[test]
    fn hdr_off_skips_dolby_and_takes_4k() {
        assert_eq!(
            pick_video_quality(&[126, 125, 120, 80], pref(127, false)),
            Some(120)
        );
    }

    #[test]
    fn hdr_on_prefers_hdr_even_over_8k() {
        assert_eq!(
            pick_video_quality(&[127, 126, 120], pref(127, true)),
            Some(126)
        );
        assert_eq!(
            pick_video_quality(&[129, 126, 120], pref(120, true)),
            Some(129)
        );
    }

    #[test]
    fn hdr_on_has_no_effect_below_4k() {
        assert_eq!(
            pick_video_quality(&[126, 120, 80, 64], pref(80, true)),
            Some(80)
        );
    }

    #[test]
    fn cap_falls_to_highest_below_or_lowest() {
        assert_eq!(
            pick_video_quality(&[116, 80, 64], pref(112, false)),
            Some(80)
        );
        assert_eq!(pick_video_quality(&[80, 64], pref(32, false)), Some(64));
        assert_eq!(pick_video_quality(&[126], pref(80, false)), Some(126));
        assert_eq!(pick_video_quality(&[], pref(80, false)), None);
    }

    #[test]
    fn default_pref_matches_baseline_on_dolby() {
        // 基线偏好 127：不超过 127 的最高档是 126。
        assert_eq!(
            pick_video_quality(&[126, 120, 80], VideoQualityPref::default()),
            Some(126)
        );
    }

    #[test]
    fn manual_pick_updates_pref() {
        let p = VideoQualityPref::default().after_manual_pick(120);
        assert_eq!(p, pref(120, false));
        assert_eq!(pref(80, false).after_manual_pick(126), pref(120, true));
    }

    #[test]
    fn other_episodes_downgrade_from_the_first_choice() {
        assert_eq!(downgrade_video(&[120, 80], 120), Some(120));
        assert_eq!(downgrade_video(&[80, 64], 120), Some(80));
        assert_eq!(downgrade_video(&[125, 120, 80], 126), Some(125));
        assert_eq!(downgrade_video(&[127, 120, 80], 126), Some(120));
        assert_eq!(downgrade_video(&[126, 80], 112), Some(80));
        assert_eq!(downgrade_audio(&[30280, 30216], 30251), Some(30280));
        assert_eq!(downgrade_audio(&[30255, 30280], 30250), Some(30255));
        assert_eq!(downgrade_audio(&[], 30280), None);
    }

    fn play(data: &str) -> PlayUrl {
        let body = format!(r#"{{"code":0,"message":"0","data":{data}}}"#);
        match parse(&body, VideoType::Ugc, false).expect("解析") {
            Outcome::Ready(play) => *play,
            Outcome::NeedsFallback => panic!("不应走降级"),
        }
    }

    #[test]
    fn download_options_follow_the_video() {
        let play = play(
            r#"{
            "accept_quality": [126, 120, 80, 64],
            "support_formats": [
                {"quality": 126, "new_description": "杜比视界", "codecs": ["hev1"]},
                {"quality": 120, "new_description": "4K 超清", "codecs": ["hev1"]},
                {"quality": 80, "codecs": ["avc1"]},
                {"quality": 64, "display_desc": "720P", "codecs": ["avc1"]}
            ],
            "dash": {
                "video": [
                    {"id": 80, "base_url": "https://a.invalid/80", "codecs": "avc1"},
                    {"id": 64, "base_url": "https://a.invalid/64", "codecs": "avc1"}
                ],
                "audio": [
                    {"id": 30216, "base_url": "https://a.invalid/a1"},
                    {"id": 30280, "base_url": "https://a.invalid/a2"},
                    {"id": 30280, "base_url": "https://a.invalid/a3"}
                ]
            }
        }"#,
        );
        let o = download_options(&play, VideoQualityPref::default(), 30251);
        let video: Vec<(i64, &str, bool)> = o
            .video
            .iter()
            .map(|v| (v.quality, v.label.as_str(), v.available))
            .collect();
        assert_eq!(
            video,
            [
                (126, "杜比视界", false),
                (120, "4K 超清", false),
                (80, "1080P 高清", true),
                (64, "720P", true),
            ]
        );
        // 杜比与 4K 要大会员：默认值只落在能下的档上。
        assert_eq!(o.video_default, Some(80));
        let audio: Vec<(i64, &str)> = o
            .audio
            .iter()
            .map(|a| (a.quality, a.label.as_str()))
            .collect();
        assert_eq!(audio, [(30280, "192K"), (30216, "64K")]);
        assert_eq!(o.audio_default, Some(30280));
    }

    #[test]
    fn fallback_options_are_the_caps_with_pref_preselected() {
        let o = fallback_download_options(pref(80, false), 30280);
        assert_eq!(o.video.len(), video_quality_caps().len());
        assert!(o.video.iter().all(|v| v.available));
        assert_eq!(o.video_default, Some(80));
        assert_eq!(o.audio_default, Some(30280));
        // 偏好比表里最低的还低：取最低档（同 `pick_video_quality` 的兜底）。
        assert_eq!(
            fallback_download_options(pref(1, false), 1).video_default,
            Some(6)
        );
        let o = fallback_download_options(pref(127, true), 30251);
        assert_eq!(o.video_default, Some(127));
        assert_eq!(o.audio[0].label, "Hi-Res无损");
    }
}
