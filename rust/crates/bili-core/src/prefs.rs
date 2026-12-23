//! 从设置（`bili_domain::settings::Settings`）装配本 crate 的规则参数（#610）。
//!
//! 设置项表与读写规则在 `bili_domain::settings`；这里只把几项拼成播放、直播
//! 要用的结构，宿主不各自拼。读不出、认不出的值按基线回退（见各函数）。

use bili_domain::settings::Settings;

use crate::cdn::CdnService;
use crate::live_message::SuperChatMode;
use crate::live_play::LiveStreamPref;
use crate::media_select::VideoCodec;
use crate::play_plan::PlayPrefs;
use crate::quality::VideoQualityPref;

/// 「有 HDR/杜比视界时优先」开关的键（本端新增，#617）。
pub const KEY_PREFER_HDR: &str = "preferHdr";

/// 画质偏好：上限是存着的画质代码（基线的键，按「不超过它的最高档」选），
/// HDR 优先看 [`KEY_PREFER_HDR`]（#586 把 HDR 档位从下拉里拿出来做成开关）。
///
/// 与基线的差别：基线存 120（4K）时选不到 HDR（125 > 120），这里开关开着
/// （默认）就会优先 HDR；存 125 及以上时两边一样。默认 127 + 开对应
/// [`VideoQualityPref::default`]。
#[must_use]
pub const fn video_quality_pref(code: i64, prefer_hdr: bool) -> VideoQualityPref {
    VideoQualityPref {
        max: code,
        prefer_hdr,
    }
}

/// 点播的画质偏好（[`play_prefs`] 里的那一项）。
#[must_use]
pub fn video_quality(s: &Settings, cellular: bool) -> VideoQualityPref {
    video_quality_pref(
        s.int(if cellular {
            "defaultVideoQaCellular"
        } else {
            "defaultVideoQa"
        }),
        s.bool(KEY_PREFER_HDR),
    )
}

/// 编码名 → 编码（基线 `VideoDecodeFormatType.values.byName`）。
#[must_use]
pub fn codec_from_name(name: &str) -> Option<VideoCodec> {
    Some(match name {
        "DVH1" => VideoCodec::Dvh1,
        "AV1" => VideoCodec::Av1,
        "HEVC" => VideoCodec::Hevc,
        "AVC" => VideoCodec::Avc,
        _ => return None,
    })
}

/// 点播的播放偏好（基线 `Pref.defaultVideoQa` / `defaultAudioQa` /
/// `preferCodecs` 及各自的蜂窝网络版、`CDNService`、`disableAudioCDN`）。
///
/// `cellular` 为真时取蜂窝网络那组；桌面恒为假。
#[must_use]
pub fn play_prefs(s: &Settings, cellular: bool) -> PlayPrefs {
    let codecs = if cellular {
        "preferCodecsCellular"
    } else {
        "preferCodecs"
    };
    let codecs: Vec<VideoCodec> = s
        .str_list(codecs)
        .unwrap_or_default()
        .iter()
        .filter_map(|n| codec_from_name(n))
        .collect();
    PlayPrefs {
        video_quality: video_quality(s, cellular),
        audio_quality: audio_quality(s, cellular),
        // 存了空列表时基线就是「没有偏好」，选流按接口顺序；这里同样传空。
        codecs,
        cdn: CdnService::from_key(&s.string("CDNService")),
        disable_audio_cdn: s.bool("disableAudioCDN"),
    }
}

/// 音质偏好（基线 `Pref.defaultAudioQa` / `defaultAudioQaCellular`）。音频页
/// 取流的 `preferredQuality` 也用它（基线 `AudioController.cacheAudioQa`：
/// 进页面时按是否 Wi-Fi 取一次，之后切歌不再重取）。
#[must_use]
pub fn audio_quality(s: &Settings, cellular: bool) -> i64 {
    s.int(if cellular {
        "defaultAudioQaCellular"
    } else {
        "defaultAudioQa"
    })
}

/// 直播起播画质（基线 `Pref.liveQuality` / `liveQualityCellular`）。
#[must_use]
pub fn live_quality(s: &Settings, cellular: bool) -> i64 {
    s.int(if cellular {
        "liveQualityCellular"
    } else {
        "liveQuality"
    })
}

/// 直播流偏好（基线 `Pref.liveStream`）。没存过或不足三项时为 `None`。
#[must_use]
pub fn live_stream_pref(s: &Settings) -> Option<LiveStreamPref> {
    LiveStreamPref::from_parts(&s.str_list("liveStream")?)
}

/// 直播 CDN 覆盖（基线 `Pref.liveCdnUrl`）。空串与没设一样不覆盖。
#[must_use]
pub fn live_cdn_url(s: &Settings) -> Option<String> {
    s.opt_string("liveCdnUrl").filter(|u| !u.is_empty())
}

/// 「直播 CDN 设置」输入框确定后要存的值（基线 `_showLiveCDNDialog`）：空串
/// 表示删掉这一项（不覆盖）；不以 `http` 开头的补 `https://`。基线不 trim，
/// 这里同样原样保留。
#[must_use]
pub fn normalize_live_cdn_url(text: &str) -> Option<String> {
    if text.is_empty() {
        None
    } else if text.starts_with("http") {
        Some(text.to_owned())
    } else {
        Some(format!("https://{text}"))
    }
}

/// 播放器初始化时的 mpv 选项（基线 `PlPlayerController._initPlayer` 的
/// `options` 与 `hwdec`）：
///
/// - `hwdec`：开了硬解（`enableHA`）用「硬解模式」（`hardwareDecoding`），
///   关了是 `no`（基线 `enableHardwareAcceleration: false`）；
/// - `video-sync`；
/// - `ao`：只在 Android（`audioOutput`）；
/// - `autosync`：不是 `"0"` 时才设。
///
/// 基线这些都在播放器创建时读一次，改了设置要等下次创建播放器才生效。
#[must_use]
pub fn mpv_init_options(s: &Settings, android: bool) -> Vec<(&'static str, String)> {
    let hwdec = if s.bool("enableHA") {
        s.string("hardwareDecoding")
    } else {
        "no".to_owned()
    };
    let mut out = vec![("hwdec", hwdec), ("video-sync", s.string("videoSync"))];
    if android {
        out.push(("ao", s.string("audioOutput")));
    }
    let autosync = s.string("autosync");
    if autosync != "0" {
        out.push(("autosync", autosync));
    }
    out
}

/// mpv `--cache-secs` 的默认值（1000 小时）。
const MPV_DEFAULT_CACHE_SECS: &str = "3600000";
const MIB: f64 = 1_048_576.0;

/// 每次打开媒体前设的基线缓冲选项（`Pref.initBuffer` / `initLiveBuffer`）。
///
/// - 非直播：前向 / 后向缓冲都是 `bufferSize` MiB，缓冲时长 `bufferSec` 乘倍速，
///   回滞时长取它的 1/1.5。普通在线视频见 [`online_video_buffer_options`]；
/// - 直播：`liveBufferSize` 大于 0 时用它，否则用 `bufferSize` 的两倍，不留
///   后向缓冲；`liveBufferSec` 大于 0 时才限制缓冲时长。
///
/// 基线把它们作为 `loadfile` 的单文件选项传，播完就回到默认；宿主是在打开
/// 前设全局属性，所以每次都给全同一组键——直播不限时长时写回 mpv 的默认值
/// （`cache-secs` 1000 小时、`demuxer-hysteresis-secs` 0），免得沿用上一个点播
/// 视频的值。
#[must_use]
pub fn buffer_options(s: &Settings, live: bool, speed: f64) -> Vec<(&'static str, String)> {
    let size = s.double("bufferSize");
    if live {
        let live_size = s.double("liveBufferSize");
        let effective = if live_size > 0.0 {
            live_size
        } else {
            size * 2.0
        };
        let mut out = vec![
            ("cache", "yes".to_owned()),
            ("demuxer-max-bytes", format!("{:.0}", effective * MIB)),
            ("demuxer-max-back-bytes", "0".to_owned()),
        ];
        let sec = s.double("liveBufferSec");
        let (secs, hysteresis) = if sec > 0.0 {
            (format!("{sec:.3}"), format!("{:.3}", sec / 1.5))
        } else {
            (MPV_DEFAULT_CACHE_SECS.to_owned(), "0".to_owned())
        };
        out.push(("cache-secs", secs));
        out.push(("demuxer-hysteresis-secs", hysteresis));
        out
    } else {
        vod_buffer_options(s, speed, size, size)
    }
}

/// 当前普通在线视频优先缓冲之后要播的数据（#1041）。
/// 默认每组 mpv 解复用缓存从前/后各 4 MiB 改为 6/2 MiB，总配置预算不变；
/// 这不是整个进程或传输字节的硬上限。后向留一部分给短距离回看和关键帧。
/// 任一缓冲偏好有落盘值时维持原有策略，避免把旧用户明确保存的 4/16 当成默认。
#[must_use]
pub fn online_video_buffer_options(s: &Settings, speed: f64) -> Vec<(&'static str, String)> {
    let size = s.double("bufferSize");
    if s.stored("bufferSize").is_none() && s.stored("bufferSec").is_none() {
        vod_buffer_options(s, speed, size * 1.5, size * 0.5)
    } else {
        vod_buffer_options(s, speed, size, size)
    }
}

fn vod_buffer_options(
    s: &Settings,
    speed: f64,
    forward_mib: f64,
    backward_mib: f64,
) -> Vec<(&'static str, String)> {
    let sec = s.double("bufferSec") * speed;
    vec![
        ("cache", "yes".to_owned()),
        ("cache-secs", format!("{sec:.3}")),
        ("demuxer-hysteresis-secs", format!("{:.3}", sec / 1.5)),
        ("demuxer-max-bytes", format!("{:.0}", forward_mib * MIB)),
        (
            "demuxer-max-back-bytes",
            format!("{:.0}", backward_mib * MIB),
        ),
    ]
}

/// 醒目留言的显示参数（基线 `Pref.superChatType`、`enableFullScreenSC`、
/// `fullScreenSCWidth` / `Opacity` / `Scale`）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SuperChatDisplay {
    pub mode: SuperChatMode,
    /// 全屏时显示醒目留言浮层。
    pub fullscreen: bool,
    /// 全屏浮层宽度（逻辑像素）。
    pub width: f64,
    pub opacity: f64,
    pub scale: f64,
}

#[must_use]
pub fn super_chat_display(s: &Settings) -> SuperChatDisplay {
    SuperChatDisplay {
        mode: SuperChatMode::from_index(s.int("superChatType")),
        fullscreen: s.bool("enableFullScreenSC"),
        width: s.double("fullScreenSCWidth"),
        opacity: s.double("fullScreenSCOpacity"),
        scale: s.double("fullScreenSCScale"),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::float_cmp)]
mod tests {
    use super::*;
    use bili_domain::settings::HostPlatform;

    fn settings() -> Settings {
        Settings::new(HostPlatform {
            mobile: false,
            touch: false,
            ios: false,
            android: false,
            tablet: true,
            debug: false,
        })
    }

    #[test]
    fn defaults_match_the_hard_coded_ones() {
        let s = settings();
        assert_eq!(play_prefs(&s, false), PlayPrefs::default());
        assert_eq!(live_quality(&s, false), 10000);
        assert_eq!(live_quality(&s, true), 250);
        assert_eq!(live_stream_pref(&s), None);
        assert_eq!(live_cdn_url(&s), None);
        let sc = super_chat_display(&s);
        assert_eq!(sc.mode, SuperChatMode::Valid);
        assert!(sc.fullscreen);
        assert_eq!(sc.width, 255.0);
    }

    #[test]
    fn cellular_and_stored_values() {
        let mut s = settings();
        s.set("preferCodecs", vec!["HEVC".to_owned(), "AVC".to_owned()])
            .unwrap();
        s.set("defaultVideoQa", 120_i64).unwrap();
        s.set("CDNService", "baseUrl").unwrap();
        let p = play_prefs(&s, false);
        assert_eq!(p.codecs, vec![VideoCodec::Hevc, VideoCodec::Avc]);
        assert_eq!(
            p.video_quality,
            VideoQualityPref {
                max: 120,
                prefer_hdr: true
            }
        );
        s.set(KEY_PREFER_HDR, false).unwrap();
        assert!(!play_prefs(&s, false).video_quality.prefer_hdr);
        assert_eq!(p.cdn, CdnService::BaseUrl);
        let c = play_prefs(&s, true);
        // 蜂窝网络的编码偏好没存过，跟随 preferCodecs。
        assert_eq!(c.codecs, p.codecs);
        assert_eq!(c.video_quality.max, 80);
        assert_eq!(c.audio_quality, 30280);
        s.set("defaultAudioQa", 30216_i64).unwrap();
        assert_eq!(audio_quality(&s, false), 30216);
        assert_eq!(audio_quality(&s, true), 30280);

        s.set(
            "liveStream",
            vec!["http_hls".to_owned(), "fmp4".to_owned(), "avc".to_owned()],
        )
        .unwrap();
        assert_eq!(live_stream_pref(&s).unwrap().codec, "avc");
        s.set("superChatType", 2_i64).unwrap();
        assert_eq!(super_chat_display(&s).mode, SuperChatMode::Disable);
    }

    #[test]
    fn live_cdn_input_is_normalized_like_baseline() {
        assert_eq!(normalize_live_cdn_url(""), None);
        assert_eq!(
            normalize_live_cdn_url("cn-gotcha.example.com").as_deref(),
            Some("https://cn-gotcha.example.com")
        );
        assert_eq!(
            normalize_live_cdn_url("http://a.b").as_deref(),
            Some("http://a.b")
        );
    }

    #[test]
    fn mpv_options_follow_player_settings() {
        let mut s = settings();
        assert_eq!(
            mpv_init_options(&s, false),
            vec![
                ("hwdec", "auto".to_owned()),
                ("video-sync", "display-resample".to_owned())
            ]
        );
        s.set("enableHA", false).unwrap();
        s.set("autosync", "30").unwrap();
        let o = mpv_init_options(&s, true);
        assert_eq!(o[0], ("hwdec", "no".to_owned()));
        assert_eq!(o[2], ("ao", "opensles,aaudio,audiotrack".to_owned()));
        assert_eq!(o[3], ("autosync", "30".to_owned()));
    }

    #[test]
    fn default_online_video_buffer_favors_reading_ahead_with_same_budget() {
        let s = settings();
        let ordinary = buffer_options(&s, false, 1.25);
        let video = online_video_buffer_options(&s, 1.25);
        assert_eq!(video[..3], ordinary[..3]);
        assert_eq!(video[1].1, "20.000");
        assert_eq!(video[3], ("demuxer-max-bytes", "6291456".to_owned()));
        assert_eq!(video[4], ("demuxer-max-back-bytes", "2097152".to_owned()));
        let bytes = |args: &[(&str, String)]| {
            args[3..]
                .iter()
                .map(|(_, value)| value.parse::<u64>().unwrap())
                .sum::<u64>()
        };
        assert_eq!(bytes(&video), bytes(&ordinary));
    }

    #[test]
    fn online_video_preserves_either_stored_buffer_preference() {
        for (key, value) in [
            ("bufferSize", 4.0),
            ("bufferSize", 2.5),
            ("bufferSec", 16.0),
            ("bufferSec", 2.0),
        ] {
            let mut s = settings();
            s.set(key, value).unwrap();
            assert_eq!(
                online_video_buffer_options(&s, 1.75),
                buffer_options(&s, false, 1.75)
            );
        }
    }

    #[test]
    fn buffer_options_follow_baseline() {
        let mut s = settings();
        let vod = buffer_options(&s, false, 2.0);
        assert_eq!(vod[1], ("cache-secs", "32.000".to_owned()));
        assert_eq!(vod[2], ("demuxer-hysteresis-secs", "21.333".to_owned()));
        assert_eq!(vod[3], ("demuxer-max-bytes", "4194304".to_owned()));
        assert_eq!(vod[4], ("demuxer-max-back-bytes", "4194304".to_owned()));
        let live = buffer_options(&s, true, 1.0);
        assert_eq!(live[1], ("demuxer-max-bytes", "8388608".to_owned()));
        assert_eq!(live[2], ("demuxer-max-back-bytes", "0".to_owned()));
        assert_eq!(live[3], ("cache-secs", "3600000".to_owned()));
        assert_eq!(live[4], ("demuxer-hysteresis-secs", "0".to_owned()));
        s.set("liveBufferSize", 1.5).unwrap();
        s.set("liveBufferSec", 3.0).unwrap();
        let live = buffer_options(&s, true, 1.0);
        assert_eq!(live[1], ("demuxer-max-bytes", "1572864".to_owned()));
        assert_eq!(live[3], ("cache-secs", "3.000".to_owned()));
        assert_eq!(live[4], ("demuxer-hysteresis-secs", "2.000".to_owned()));
    }
}
