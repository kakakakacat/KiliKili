//! 音视频设置（#617，对应基线 `v0.1.0:lib/pages/setting/models/video_settings.dart`
//! 与 `v0.1.0:lib/pages/setting/widgets/select_dialog.dart` 的 `CdnSelectDialog`）。
//!
//! 设置项的有无、顺序、默认值同基线；画质 / 音质按 #586 只列分辨率档（「最高
//! xxx」，视频没有该档时自动降级），另加「有 HDR/杜比视界时优先」开关
//! （`preferHdr`，Wi-Fi 与蜂窝网络共用），放在两项画质之后。
//!
//! 改了之后在哪里生效：
//! - 画质 / 音质 / 解码格式 / CDN / 音频不跟随 CDN / 免登录 1080P：播放器每次
//!   打开视频时读（`player::open`，规则 `bili_core::prefs::play_prefs`）。在
//!   播放器里手动切过清晰度时，本次运行之后打开的视频沿用手动选的那档（同基线
//!   `cacheVideoQa`）；在这里改了画质或 HDR 开关就作废它。
//! - 缓冲大小 / 时长、直播缓冲：每次打开媒体前设（`prefs::buffer_options`）。
//! - 硬解 / 硬解模式 / 视频同步 / 自动同步 / 音频输出：创建播放器时读一次
//!   （`prefs::mpv_init_options`），同基线要等下次创建播放器。
//! - 直播默认画质、直播 CDN：进直播间取流时读（`live_room.rs`）。
//!
//! 桌面恒按 Wi-Fi 取「默认」那一组；蜂窝网络的几项照基线也列出来（基线不分
//! 平台显示）。「音频输出设备」只在 Android 与调试构建显示（基线
//! `kDebugMode || Platform.isAndroid`）。

use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering};

use bili_core::cdn::CDN_SERVICES;
use bili_core::cdn_speed::Outcome;
use bili_core::live_play::LIVE_QUALITIES;
use bili_core::prefs::{KEY_PREFER_HDR, normalize_live_cdn_url};
use bili_core::quality::{
    QualityLabel, audio_quality_cap, audio_quality_caps, video_quality_cap, video_quality_caps,
};
use bili_domain::settings::table::CODEC_NAMES;
use bili_domain::settings::{HostPlatform, SettingValue, Settings, control};

use super::item::{Item, Kind};
use super::{Dialog, render, with_state};

/// 「最高 xxx」的选项（值, 名字）。名字只拼一次，之后一直用。
fn caps(list: &'static [QualityLabel]) -> Vec<(i64, &'static str)> {
    list.iter()
        .map(|q| {
            let label: &'static str = Box::leak(format!("最高 {}", q.label).into_boxed_str());
            (q.code, label)
        })
        .collect()
}

static VIDEO_CAPS: LazyLock<Vec<(i64, &'static str)>> =
    LazyLock::new(|| caps(video_quality_caps()));
static AUDIO_CAPS: LazyLock<Vec<(i64, &'static str)>> =
    LazyLock::new(|| caps(audio_quality_caps()));

/// 编码名（基线 `VideoDecodeFormatType.values` 的 `name`）。
const CODEC_LABELS: [&str; 4] = ["DVH1", "AV1", "HEVC", "AVC"];

/// 基线 `AudioOutput.values`：存的值与名字。
const AUDIO_OUTPUTS: [&str; 3] = ["opensles", "aaudio", "audiotrack"];
const AUDIO_OUTPUT_LABELS: [&str; 3] = ["OpenSL ES", "AAudio", "AudioTrack"];

/// 基线 `_showVideoSyncDialog` 的选项（值即名字）。
const VIDEO_SYNC: [(&str, &str); 9] = [
    ("audio", "audio"),
    ("display-resample", "display-resample"),
    ("display-resample-vdrop", "display-resample-vdrop"),
    ("display-resample-desync", "display-resample-desync"),
    ("display-tempo", "display-tempo"),
    ("display-vdrop", "display-vdrop"),
    ("display-adrop", "display-adrop"),
    ("display-desync", "display-desync"),
    ("desync", "desync"),
];

/// 基线 `HwDecType.values`：mpv 的 `--hwdec` 取值与说明。
const HWDEC: [(&str, &str); 32] = [
    ("no", "启用软解"),
    ("auto", "启用任意可用解码器"),
    ("auto-safe", "启用最佳解码器"),
    ("auto-copy", "启用带拷贝功能的最佳解码器"),
    ("d3d12va", "DirectX 12 (Windows10 及以上)"),
    ("d3d12va-copy", "DirectX 12 (Windows10 及以上) (非直通)"),
    ("d3d11va", "DirectX 11 (Windows8 及以上)"),
    ("d3d11va-copy", "DirectX 11 (Windows8 及以上) (非直通)"),
    ("dxva2", "DXVA2 (Windows7 及以上)"),
    ("dxva2-copy", "DXVA2 (Windows7 及以上) (非直通)"),
    ("videotoolbox", "VideoToolbox (macOS / iOS)"),
    ("videotoolbox-copy", "VideoToolbox (macOS / iOS) (非直通)"),
    ("vaapi", "VAAPI (Linux)"),
    ("vaapi-copy", "VAAPI (Linux) (非直通)"),
    ("nvdec", "NVDEC (NVIDIA独占)"),
    ("nvdec-copy", "NVDEC (NVIDIA独占) (非直通)"),
    ("drm", "DRM (Linux)"),
    ("drm-copy", "DRM (Linux) (非直通)"),
    ("vulkan", "Vulkan (全平台) (实验性)"),
    ("vulkan-copy", "Vulkan (全平台) (实验性) (非直通)"),
    ("vdpau", "VDPAU (Linux)"),
    ("vdpau-copy", "VDPAU (Linux) (非直通)"),
    ("mediacodec", "MediaCodec (Android)"),
    ("mediacodec-copy", "MediaCodec (Android) (非直通)"),
    ("cuda", "CUDA (NVIDIA独占) (过时)"),
    ("cuda-copy", "CUDA (NVIDIA独占) (过时) (非直通)"),
    ("crystalhd", "CrystalHD (全平台) (过时)"),
    ("rkmpp", "Rockchip MPP (仅部分Rockchip芯片)"),
    ("amf", "AMF (AMD独占)"),
    ("amf-copy", "AMF (AMD独占) (非直通)"),
    ("qsv", "Quick Sync Video (Intel独占)"),
    ("qsv-copy", "Quick Sync Video (Intel独占) (非直通)"),
];

static HWDEC_VALUES: LazyLock<Vec<&'static str>> =
    LazyLock::new(|| HWDEC.iter().map(|h| h.0).collect());
/// 基线有序多选的选项名是「值\n说明」。
static HWDEC_LABELS: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    HWDEC
        .iter()
        .map(|(v, d)| -> &'static str { Box::leak(format!("{v}\n{d}").into_boxed_str()) })
        .collect()
});

const QUALITY_NOTE: &str = "视频没有该档时自动降级";

fn cap_label(choices: &[(i64, &'static str)], code: i64) -> String {
    choices
        .iter()
        .find(|c| c.0 == code)
        .map_or_else(|| code.to_string(), |c| c.1.to_owned())
}

fn video_cap(s: &Settings, key: &str) -> i64 {
    video_quality_cap(s.int(key))
}

fn audio_cap(s: &Settings, key: &str) -> i64 {
    audio_quality_cap(s.int(key))
}

fn live_label(code: i64) -> String {
    LIVE_QUALITIES
        .iter()
        .find(|q| q.0 == code)
        .map_or_else(|| code.to_string(), |q| q.1.to_owned())
}

/// CDN 的展示名（基线 `CDNService.desc`）。存的值认不出时同基线 `byName` 回退
/// 到默认（设置项表读出时已处理）。
fn cdn_label(key: &str) -> &'static str {
    CDN_SERVICES.iter().find(|c| c.0 == key).map_or("", |c| c.1)
}

fn codecs_text(s: &Settings, key: &str) -> String {
    let names: Vec<String> = s
        .str_list(key)
        .unwrap_or_default()
        .into_iter()
        .filter(|n| CODEC_NAMES.contains(&n.as_str()))
        .collect();
    format!(
        "首选解码格式：{}，请根据设备支持情况与需求调整",
        names.join(",")
    )
}

fn quality_changed() {
    crate::player::quality_settings_changed();
}

fn decimal(text: &str) -> Result<Option<SettingValue>, String> {
    control::parse_decimal(text)
        .map(|v| Some(SettingValue::Double(v)))
        .ok_or_else(|| "请输入有效的数字".to_owned())
}

fn digits(text: &str) -> Result<Option<SettingValue>, String> {
    control::parse_custom_int(text)
        .map(|_| Some(SettingValue::Str(text.trim().to_owned())))
        .ok_or_else(|| "请输入有效的数字".to_owned())
}

#[allow(clippy::unnecessary_wraps)] // 签名是 `Kind::Input::parse` 的
fn live_cdn(text: &str) -> Result<Option<SettingValue>, String> {
    Ok(normalize_live_cdn_url(text).map(SettingValue::Str))
}

fn decimal_input(key: &'static str, title: &'static str, suffix: &'static str) -> Kind {
    Kind::Input {
        key,
        dialog_title: title,
        suffix,
        initial: match key {
            "bufferSize" => |s| control::decimal_text(s.double("bufferSize")),
            "bufferSec" => |s| control::decimal_text(s.double("bufferSec")),
            "liveBufferSize" => |s| control::decimal_text(s.double("liveBufferSize")),
            _ => |s| control::decimal_text(s.double("liveBufferSec")),
        },
        parse: decimal,
    }
}

#[allow(clippy::too_many_lines)] // 一张平铺的设置项表
pub fn items() -> Vec<Item> {
    let platform = HostPlatform::current();
    let mut out = vec![
        Item::new(
            "开启硬解",
            Kind::Switch {
                key: "enableHA",
                split: None,
            },
        )
        .subtitle("以较低功耗播放视频，若异常卡死请关闭"),
        Item::new(
            "免登录1080P",
            Kind::Switch {
                key: "p1080",
                split: None,
            },
        )
        .subtitle("免登录查看1080P视频"),
        // 基线是一个锁着的、恒开的开关，只作说明。
        Item::new("B站定向流量支持", Kind::Normal { tap: None })
            .subtitle("若套餐含B站定向流量，则会自动使用。可查阅运营商的流量记录确认。"),
        Item::new(
            "CDN 设置",
            Kind::Normal {
                tap: Some(open_cdn),
            },
        )
        .subtitle_with(|s| {
            format!(
                "当前使用：{}，部分 CDN 可能失效，如无法播放请尝试切换",
                cdn_label(&s.string("CDNService"))
            )
        }),
        Item::new(
            "直播 CDN 设置",
            Kind::Input {
                key: "liveCdnUrl",
                dialog_title: "输入CDN host",
                suffix: "",
                initial: |s| s.opt_string("liveCdnUrl").unwrap_or_default(),
                parse: live_cdn,
            },
        )
        .subtitle_with(|s| {
            format!(
                "当前使用：{}",
                s.opt_string("liveCdnUrl")
                    .unwrap_or_else(|| "默认".to_owned())
            )
        }),
        Item::new(
            "CDN 测速",
            Kind::Switch {
                key: "cdnSpeedTest",
                split: None,
            },
        )
        .subtitle("测速通过模拟加载视频实现，注意流量消耗，结果仅供参考"),
        Item::new(
            "音频不跟随 CDN 设置",
            Kind::Switch {
                key: "disableAudioCDN",
                split: None,
            },
        )
        .subtitle("直接采用备用 URL，可解决部分视频无声"),
        Item::new(
            "默认画质",
            Kind::Select {
                key: "defaultVideoQa",
                dialog_title: "默认画质",
                choices: &VIDEO_CAPS,
                read: Some(|s| video_cap(s, "defaultVideoQa")),
            },
        )
        .subtitle_with(|s| {
            format!(
                "当前画质：{}，{QUALITY_NOTE}",
                cap_label(&VIDEO_CAPS, video_cap(s, "defaultVideoQa"))
            )
        })
        .on_change(quality_changed),
        Item::new(
            "蜂窝网络画质",
            Kind::Select {
                key: "defaultVideoQaCellular",
                dialog_title: "蜂窝网络画质",
                choices: &VIDEO_CAPS,
                read: Some(|s| video_cap(s, "defaultVideoQaCellular")),
            },
        )
        .subtitle_with(|s| {
            format!(
                "当前画质：{}，{QUALITY_NOTE}",
                cap_label(&VIDEO_CAPS, video_cap(s, "defaultVideoQaCellular"))
            )
        })
        .on_change(quality_changed),
        Item::new(
            "有 HDR/杜比视界时优先",
            Kind::Switch {
                key: KEY_PREFER_HDR,
                split: None,
            },
        )
        .subtitle("画质上限不低于 4K 时生效：视频有杜比视界、HDR 真彩或 HDR Vivid 时优先选它们")
        .on_change(quality_changed),
        Item::new(
            "默认音质",
            Kind::Select {
                key: "defaultAudioQa",
                dialog_title: "默认音质",
                choices: &AUDIO_CAPS,
                read: Some(|s| audio_cap(s, "defaultAudioQa")),
            },
        )
        .subtitle_with(|s| {
            format!(
                "当前音质：{}，{QUALITY_NOTE}",
                cap_label(&AUDIO_CAPS, audio_cap(s, "defaultAudioQa"))
            )
        }),
        Item::new(
            "蜂窝网络音质",
            Kind::Select {
                key: "defaultAudioQaCellular",
                dialog_title: "蜂窝网络音质",
                choices: &AUDIO_CAPS,
                read: Some(|s| audio_cap(s, "defaultAudioQaCellular")),
            },
        )
        .subtitle_with(|s| {
            format!(
                "当前音质：{}，{QUALITY_NOTE}",
                cap_label(&AUDIO_CAPS, audio_cap(s, "defaultAudioQaCellular"))
            )
        }),
        Item::new(
            "直播默认画质",
            Kind::Select {
                key: "liveQuality",
                dialog_title: "直播默认画质",
                choices: &LIVE_QUALITIES,
                read: None,
            },
        )
        .subtitle_with(|s| format!("当前画质：{}", live_label(s.int("liveQuality")))),
        Item::new(
            "蜂窝网络直播默认画质",
            Kind::Select {
                key: "liveQualityCellular",
                dialog_title: "蜂窝网络直播默认画质",
                choices: &LIVE_QUALITIES,
                read: None,
            },
        )
        .subtitle_with(|s| format!("当前画质：{}", live_label(s.int("liveQualityCellular")))),
        Item::new(
            "首选解码格式",
            Kind::OrderedStr {
                key: "preferCodecs",
                values: CODEC_NAMES,
                labels: &CODEC_LABELS,
                joined: false,
            },
        )
        .subtitle_with(|s| codecs_text(s, "preferCodecs")),
        Item::new(
            "蜂窝网络首选解码格式",
            Kind::OrderedStr {
                key: "preferCodecsCellular",
                values: CODEC_NAMES,
                labels: &CODEC_LABELS,
                joined: false,
            },
        )
        .subtitle_with(|s| codecs_text(s, "preferCodecsCellular")),
    ];
    if platform.debug || platform.android {
        out.push(
            Item::new(
                "音频输出设备",
                Kind::OrderedStr {
                    key: "audioOutput",
                    values: &AUDIO_OUTPUTS,
                    labels: &AUDIO_OUTPUT_LABELS,
                    joined: true,
                },
            )
            .subtitle_with(|s| format!("当前：{}", s.string("audioOutput"))),
        );
    }
    out.extend([
        Item::new("缓冲大小", decimal_input("bufferSize", "缓冲大小", "MB")).subtitle_with(|s| {
            format!(
                "当前：{}MB。点播视频的前向和后向缓冲区大小（此选项即mpv的--demuxer-max-bytes，--demuxer-max-back-bytes）。直播流请设置下方的直播缓冲大小",
                control::decimal_text(s.double("bufferSize"))
            )
        }),
        Item::new("缓冲时长", decimal_input("bufferSec", "缓冲时长", "s")).subtitle_with(|s| {
            format!(
                "当前：{}s。点播视频的实际缓冲为大小与时长二者的最小值（此选项即mpv的--cache-secs）。直播流该选项无效，请设置下方的直播缓冲时长",
                control::decimal_text(s.double("bufferSec"))
            )
        }),
        Item::new(
            "直播缓冲大小",
            decimal_input("liveBufferSize", "直播缓冲大小", "MB"),
        )
        .subtitle_with(|s| {
            let v = s.double("liveBufferSize");
            let now = if v > 0.0 {
                format!("{}MB", control::decimal_text(v))
            } else {
                format!("跟随缓冲大小（{:.0}MB）", s.double("bufferSize") * 2.0)
            };
            format!(
                "当前：{now}。仅对直播流生效，小于等于0时使用缓冲大小的2倍（此选项即mpv的--demuxer-max-bytes）"
            )
        }),
        Item::new(
            "直播缓冲时长",
            decimal_input("liveBufferSec", "直播缓冲时长", "s"),
        )
        .subtitle_with(|s| {
            let v = s.double("liveBufferSec");
            let now = if v > 0.0 {
                format!("{}s", control::decimal_text(v))
            } else {
                "不限制".to_owned()
            };
            format!(
                "当前：{now}。仅对直播流生效，大于0时可限制直播缓冲时长以降低延迟（此选项即mpv的--cache-secs）"
            )
        }),
        Item::new(
            "自动同步",
            Kind::Input {
                key: "autosync",
                dialog_title: "自动同步",
                suffix: "",
                initial: |s| s.string("autosync"),
                parse: digits,
            },
        )
        .subtitle_with(|s| format!("当前：{}（此项即mpv的--autosync）", s.string("autosync"))),
        Item::new(
            "视频同步",
            Kind::SelectStr {
                key: "videoSync",
                dialog_title: "视频同步",
                choices: &VIDEO_SYNC,
            },
        )
        .subtitle_with(|s| format!("当前：{}（此项即mpv的--video-sync）", s.string("videoSync"))),
        Item::new(
            "硬解模式",
            Kind::OrderedStr {
                key: "hardwareDecoding",
                values: &HWDEC_VALUES,
                labels: &HWDEC_LABELS,
                joined: true,
            },
        )
        .subtitle_with(|s| {
            format!(
                "当前：{}（此项即mpv的--hwdec）",
                s.string("hardwareDecoding")
            )
        }),
    ]);
    out
}

// ------------------------------------------------------------- CDN 选择对话框

/// 测速的批次：对话框关掉再开，旧批次在路上的结果不再写进新框。
static RUN: AtomicU64 = AtomicU64::new(0);

/// 关对话框时取消测速（基线 `dispose` 里取消所有请求）。
pub(super) struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// 点了「CDN 设置」：弹单选框；开着「CDN 测速」时同时逐个测速，结果写在
/// 各项下面（没出结果时 `---`）。
fn open_cdn() {
    let Some(test) = with_state(|s| s.store.settings().bool("cdnSpeedTest")) else {
        return;
    };
    let run = RUN.fetch_add(1, Ordering::Relaxed) + 1;
    with_state(|s| {
        s.dialog = Dialog::Cdn {
            results: if test {
                vec![None; CDN_SERVICES.len()]
            } else {
                Vec::new()
            },
            run,
            task: None,
        };
    });
    render();
    if !test {
        return;
    }
    let task = crate::upkeep::cdn_speed_test(move |i, outcome| speed_result(run, i, outcome));
    with_state(|s| {
        if let Dialog::Cdn {
            run: r, task: t, ..
        } = &mut s.dialog
            && *r == run
        {
            *t = task.map(AbortOnDrop);
        } else if let Some(task) = task {
            task.abort();
        }
    });
}

/// 一个 CDN 测完了。成功的总是写；失败的只在还没有结果时写（基线
/// `_handleSpeedTestError` 的 `if (item.value != null) return`）。
fn speed_result(run: u64, i: usize, outcome: Outcome) {
    let changed = with_state(|s| {
        let Dialog::Cdn {
            results, run: r, ..
        } = &mut s.dialog
        else {
            return false;
        };
        let Some(slot) = results.get_mut(i).filter(|_| *r == run) else {
            return false;
        };
        match outcome {
            Ok(text) => *slot = Some(text),
            Err(f) if slot.is_none() => *slot = Some(f.message()),
            Err(_) => return false,
        }
        true
    })
    .unwrap_or(false);
    if changed {
        render();
    }
}

/// CDN 框的选项名、各项下面的字与当前选中项。
pub(super) fn cdn_dialog(
    s: &Settings,
    results: &[Option<String>],
) -> (Vec<String>, Vec<String>, i32) {
    let options = CDN_SERVICES.iter().map(|c| c.1.to_owned()).collect();
    let subtitles = results
        .iter()
        .map(|r| r.clone().unwrap_or_else(|| "---".to_owned()))
        .collect();
    let current = s.string("CDNService");
    let selected = CDN_SERVICES
        .iter()
        .position(|c| c.0 == current)
        .and_then(|i| i32::try_from(i).ok())
        .unwrap_or(-1);
    (options, subtitles, selected)
}

/// CDN 框里选了第 `k` 项（选了当前项也写，同基线 `RadioGroup` 直接 pop）。
pub(super) fn cdn_picked(k: usize) {
    let Some((key, _, _)) = CDN_SERVICES.get(k) else {
        return;
    };
    with_state(|s| {
        s.dialog = Dialog::None;
        s.store
            .set_setting("CDNService", SettingValue::Str((*key).to_owned()));
    });
    render();
}

#[cfg(test)]
#[allow(clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn items_follow_baseline_order() {
        let titles: Vec<String> = items().iter().map(Item::display_title).collect();
        let mut want = vec![
            "开启硬解",
            "免登录1080P",
            "B站定向流量支持",
            "CDN 设置",
            "直播 CDN 设置",
            "CDN 测速",
            "音频不跟随 CDN 设置",
            "默认画质",
            "蜂窝网络画质",
            "有 HDR/杜比视界时优先",
            "默认音质",
            "蜂窝网络音质",
            "直播默认画质",
            "蜂窝网络直播默认画质",
            "首选解码格式",
            "蜂窝网络首选解码格式",
        ];
        let p = HostPlatform::current();
        if p.debug || p.android {
            want.push("音频输出设备");
        }
        want.extend([
            "缓冲大小",
            "缓冲时长",
            "直播缓冲大小",
            "直播缓冲时长",
            "自动同步",
            "视频同步",
            "硬解模式",
        ]);
        assert_eq!(titles, want);
    }

    #[test]
    fn subtitles_follow_baseline() {
        let mut s = Settings::new(HostPlatform::current());
        let sub = |s: &Settings, title: &str| {
            items()
                .iter()
                .find(|it| it.title == title)
                .map(|it| it.display_subtitle(s))
                .unwrap_or_default()
        };
        assert_eq!(
            sub(&s, "默认画质"),
            "当前画质：最高 8K 超高清，视频没有该档时自动降级"
        );
        assert_eq!(
            sub(&s, "CDN 设置"),
            "当前使用：备用URL，部分 CDN 可能失效，如无法播放请尝试切换"
        );
        assert_eq!(sub(&s, "直播 CDN 设置"), "当前使用：默认");
        assert!(sub(&s, "直播缓冲大小").starts_with("当前：跟随缓冲大小（8MB）。"));
        assert!(sub(&s, "缓冲大小").starts_with("当前：4.0MB。"));
        assert_eq!(sub(&s, "直播默认画质"), "当前画质：原画");
        assert_eq!(
            sub(&s, "首选解码格式"),
            "首选解码格式：AVC,AV1，请根据设备支持情况与需求调整"
        );
        // 旧的 HDR 档位按 4K 显示。
        s.set("defaultVideoQa", 126_i64).ok();
        assert!(sub(&s, "默认画质").starts_with("当前画质：最高 4K 超高清"));
        s.set("defaultAudioQa", 30255_i64).ok();
        assert!(sub(&s, "默认音质").starts_with("当前音质：最高 杜比全景声"));
    }

    #[test]
    fn every_item_points_at_a_real_setting() {
        for it in items() {
            let key = match it.kind {
                Kind::Normal { .. } => continue,
                Kind::Switch { key, .. }
                | Kind::Select { key, .. }
                | Kind::SelectStr { key, .. }
                | Kind::OrderedStr { key, .. }
                | Kind::Input { key, .. } => key,
                _ => panic!("音视频设置不该有这种控件：{}", it.title),
            };
            assert!(
                bili_domain::settings::spec(key).is_some(),
                "设置项表里没有 {key}"
            );
        }
    }

    #[test]
    fn inputs_parse_like_baseline() {
        assert_eq!(digits("30"), Ok(Some(SettingValue::Str("30".to_owned()))));
        assert!(digits("3a").is_err());
        assert_eq!(decimal("4.5"), Ok(Some(SettingValue::Double(4.5))));
        assert_eq!(live_cdn(""), Ok(None));
        assert_eq!(
            live_cdn("a.b"),
            Ok(Some(SettingValue::Str("https://a.b".to_owned())))
        );
    }
}
