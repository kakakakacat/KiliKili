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
use crate::quality::{HDR, VideoQualityPref};

/// 基线存的是单个画质代码，按「不超过它的最高档」选——代码不低于 HDR 真彩
/// （125）时，杜比视界 / HDR 真彩会被选上，相当于「HDR 优先」；低于它就选不到
/// HDR。默认 127 正好对应 [`VideoQualityPref::default`]。
#[must_use]
pub const fn video_quality_pref(code: i64) -> VideoQualityPref {
    VideoQualityPref {
        max: code,
        prefer_hdr: code >= HDR,
    }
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
    let (vq, aq, codecs) = if cellular {
        (
            "defaultVideoQaCellular",
            "defaultAudioQaCellular",
            "preferCodecsCellular",
        )
    } else {
        ("defaultVideoQa", "defaultAudioQa", "preferCodecs")
    };
    let codecs: Vec<VideoCodec> = s
        .str_list(codecs)
        .unwrap_or_default()
        .iter()
        .filter_map(|n| codec_from_name(n))
        .collect();
    PlayPrefs {
        video_quality: video_quality_pref(s.int(vq)),
        audio_quality: s.int(aq),
        // 存了空列表时基线就是「没有偏好」，选流按接口顺序；这里同样传空。
        codecs,
        cdn: CdnService::from_key(&s.string("CDNService")),
        disable_audio_cdn: s.bool("disableAudioCDN"),
    }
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
                prefer_hdr: false
            }
        );
        assert_eq!(p.cdn, CdnService::BaseUrl);
        let c = play_prefs(&s, true);
        // 蜂窝网络的编码偏好没存过，跟随 preferCodecs。
        assert_eq!(c.codecs, p.codecs);
        assert_eq!(c.video_quality.max, 80);
        assert_eq!(c.audio_quality, 30280);

        s.set(
            "liveStream",
            vec!["http_hls".to_owned(), "fmp4".to_owned(), "avc".to_owned()],
        )
        .unwrap();
        assert_eq!(live_stream_pref(&s).unwrap().codec, "avc");
        s.set("superChatType", 2_i64).unwrap();
        assert_eq!(super_chat_display(&s).mode, SuperChatMode::Disable);
    }
}
