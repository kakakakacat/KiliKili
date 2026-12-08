//! 直播取流之后的决定：能不能播、选哪条流、起播画质、画质菜单、拼地址与
//! 「切换路线」的线路表。
//!
//! 基线把这些写在 `v0.1.0:lib/pages/live_room/controller.dart`（`queryLiveUrl` /
//! `_initStreamIndex` / `initLiveUrl` / `changeQn`）、
//! `v0.1.0:lib/models/common/video/live_quality.dart`（画质静态表）、
//! `v0.1.0:lib/services/rust/live_playurl_compat.dart`（名称回退链）、
//! `v0.1.0:lib/utils/video_utils.dart`（`getLiveCdnUrl`）和
//! `v0.1.0:lib/pages/live_room/widgets/header_control.dart`（切换路线）里。
//! 取流本身（`bili_api` 的 `room_play_info`）早已在 Rust，本模块不做 I/O，
//! 只把取回来的 [`LiveRoomPlayInfo`] 变成宿主能直接用的结果（#564）。
//!
//! 偏好（协议 / 封装 / 编码名、Wi-Fi 与蜂窝画质、CDN 覆盖）都由宿主传入；
//! 持久化在设置项表（`bili_domain::settings`），由 [`crate::prefs`] 装配；设置
//! 界面在音视频设置（#617）。

use bili_domain::live::{LiveCodec, LiveQn, LiveRoomPlayInfo, LiveStream};

/// 直播画质静态表：码率号 → 本端命名。顺序即设置页下拉的顺序（从高到低）。
///
/// 这不是协议数据，是客户端对码率号的命名；响应里的 `g_qn_desc` 缺哪档就由
/// 它补哪档。原样搬自基线 `LiveQuality.values`。
pub const LIVE_QUALITIES: [(i64, &str); 9] = [
    (30000, "杜比"),
    (25000, "4K 原画"),
    (20000, "4K"),
    (15000, "2K"),
    (10000, "原画"),
    (400, "蓝光"),
    (250, "超清"),
    (150, "高清"),
    (80, "流畅"),
];

/// Wi-Fi 下的默认起播画质：基线 `Pref.liveQuality` 默认 `LiveQuality.origin`。
pub const DEFAULT_LIVE_QUALITY: i64 = 10000;
/// 蜂窝下的默认起播画质：基线 `Pref.liveQualityCellular` 默认 `LiveQuality.superHD`。
pub const DEFAULT_LIVE_QUALITY_CELLULAR: i64 = 250;

/// 按码率号取名：静态表 → 码率号十进制串（基线 `LiveQuality.fromCode`）。
pub fn live_quality_name(code: i64) -> String {
    LIVE_QUALITIES
        .iter()
        .find(|(c, _)| *c == code)
        .map_or_else(|| code.to_string(), |(_, name)| (*name).to_string())
}

/// 一档画质的展示名：响应自带的 `g_qn_desc` → 静态表 → 十进制串
/// （基线 `toLiveQuality` / `LiveQuality.fromFormat` 的三级回退）。
pub fn live_qn_label(qn: &LiveQn) -> String {
    match &qn.desc {
        Some(desc) => desc.clone(),
        None => live_quality_name(qn.code),
    }
}

/// 起播（或重新取流）时请求的画质。
///
/// 基线：已经有当前画质（上次取流时服务端给的 `current_qn`，或用户在菜单里
/// 选的那档）就用它；没有时 Wi-Fi 用 `Pref.liveQuality`、蜂窝用
/// `Pref.liveQualityCellular`。桌面端（基线非移动端、非 Linux）在控制器构造时
/// 就用 `Pref.liveQuality` 填好当前画质，等价于宿主始终传 `on_wifi = true`。
pub fn request_quality(current: Option<i64>, on_wifi: bool, wifi: i64, cellular: i64) -> i64 {
    current.unwrap_or(if on_wifi { wifi } else { cellular })
}

/// 取流结果为什么不能播。展示文案由宿主决定（基线弹框：「当前直播间未开播」
/// /「无法获取播放地址」）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveUnplayable {
    /// `live_status != 1`（0 未开播、2 轮播、缺字段都算）。
    NotLive,
    /// 直播中但没有任何流。
    NoStream,
}

/// 判定能不能播。基线先判开播状态，再判有没有流。
pub fn check_playable(info: &LiveRoomPlayInfo) -> Result<(), LiveUnplayable> {
    if info.live_status != Some(1) {
        return Err(LiveUnplayable::NotLive);
    }
    if info.streams.is_empty() {
        return Err(LiveUnplayable::NoStream);
    }
    Ok(())
}

/// 用户偏好的流：协议 / 封装 / 编码名（基线 `Pref.liveStream`，存的是
/// `[protocol_name, format_name, codec_name]` 三个字符串）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveStreamPref {
    pub protocol: String,
    pub format: String,
    pub codec: String,
}

impl LiveStreamPref {
    /// 从存储的字符串列表还原。不足三项时返回 `None`：基线读 `pref[2]` 越界
    /// 抛错被 `catch` 吞掉，等于没有偏好。多出来的项忽略。
    pub fn from_parts<S: AsRef<str>>(parts: &[S]) -> Option<Self> {
        match parts {
            [p, f, c, ..] => Some(Self {
                protocol: p.as_ref().to_owned(),
                format: f.as_ref().to_owned(),
                codec: c.as_ref().to_owned(),
            }),
            _ => None,
        }
    }

    /// 按存储格式展开，与 [`from_parts`](Self::from_parts) 互逆。
    pub fn to_parts(&self) -> [String; 3] {
        [
            self.protocol.clone(),
            self.format.clone(),
            self.codec.clone(),
        ]
    }
}

/// 选中的流：`streams[stream].format[format].codec[codec].url_info[url]`。
///
/// 下标越界不是错误：取用时一律按基线 `getOrFirst` 回落到第 0 项。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LiveStreamIndex {
    pub stream: usize,
    pub format: usize,
    pub codec: usize,
    pub url: usize,
}

/// 按偏好选流（基线 `_initStreamIndex`）。
///
/// `start` 是控制器里现有的下标（首次为全 0，换画质重新取流时是上一次的）。
/// 逐层匹配名字：协议名对上就记下协议下标，封装名对上就记下封装下标，编码名
/// 也对上才算命中并立即返回。**没完全命中时，中途记下的协议/封装下标不会
/// 撤回**——基线就是这样，这里照搬。线路下标 `url` 不参与匹配，原样保留。
pub fn pick_stream_index(
    streams: &[LiveStream],
    pref: Option<&LiveStreamPref>,
    start: LiveStreamIndex,
) -> LiveStreamIndex {
    let mut idx = start;
    let Some(pref) = pref else {
        return idx;
    };
    for (i, s) in streams.iter().enumerate() {
        if s.protocol_name.as_deref() == Some(pref.protocol.as_str()) {
            idx.stream = i;
            for (j, f) in s.format.iter().enumerate() {
                if f.format_name.as_deref() == Some(pref.format.as_str()) {
                    idx.format = j;
                    for (k, c) in f.codec.iter().enumerate() {
                        if c.codec_name.as_deref() == Some(pref.codec.as_str()) {
                            idx.codec = k;
                            return idx;
                        }
                    }
                }
            }
        }
    }
    idx
}

/// 越界回落第 0 项（基线 `getOrFirst`）；空列表返回 `None`（基线会抛错）。
fn get_or_first<T>(items: &[T], index: usize) -> Option<&T> {
    items.get(index).or_else(|| items.first())
}

/// 按下标取编码（每层越界回落第 0 项）。
pub fn codec_at(streams: &[LiveStream], idx: LiveStreamIndex) -> Option<&LiveCodec> {
    let stream = get_or_first(streams, idx.stream)?;
    let format = get_or_first(&stream.format, idx.format)?;
    get_or_first(&format.codec, idx.codec)
}

/// 拼播放地址（基线 `VideoUtils.getLiveCdnUrl`）：`(CDN 覆盖 ?? host) +
/// base_url + extra`。线路下标越界回落第 0 条；一条线路都没有时返回 `None`。
pub fn live_cdn_url(
    codec: &LiveCodec,
    url_index: usize,
    cdn_override: Option<&str>,
) -> Option<String> {
    let info = get_or_first(&codec.url_info, url_index)?;
    let host = cdn_override.unwrap_or(&info.host);
    Some(format!("{host}{}{}", codec.base_url, info.extra))
}

/// 设置页「直播 CDN」输入框的规整（基线 `_showLiveCDNDialog`）：空串表示清除
/// 覆盖（`None`），不以 `http` 开头的补上 `https://`。
pub fn normalize_live_cdn_input(input: &str) -> Option<String> {
    if input.is_empty() {
        None
    } else if input.starts_with("http") {
        Some(input.to_owned())
    } else {
        Some(format!("https://{input}"))
    }
}

/// 画质菜单的一项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveQualityOption {
    pub code: i64,
    pub label: String,
}

/// 选流的结果：宿主拿 `url` 开播放器、拿 `qualities` 画菜单。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LivePlayPlan {
    /// 选中的下标，原样是传入的那组（越界时实际取的是第 0 项，基线也不改写
    /// 控制器里的下标）。
    pub index: LiveStreamIndex,
    pub url: String,
    /// 服务端实际给的画质（以它为准，不是请求的那档）。
    pub current: LiveQualityOption,
    /// 可选画质（`accept_qn`），名字已按三级回退补好。
    pub qualities: Vec<LiveQualityOption>,
}

fn quality_option(qn: &LiveQn) -> LiveQualityOption {
    LiveQualityOption {
        code: qn.code,
        label: live_qn_label(qn),
    }
}

/// 按下标出播放计划（基线 `initLiveUrl`）。任一层为空时返回 `None`。
pub fn live_play_plan(
    streams: &[LiveStream],
    idx: LiveStreamIndex,
    cdn_override: Option<&str>,
) -> Option<LivePlayPlan> {
    let codec = codec_at(streams, idx)?;
    Some(LivePlayPlan {
        index: idx,
        url: live_cdn_url(codec, idx.url, cdn_override)?,
        current: quality_option(&codec.current_qn),
        qualities: codec.accept_qn.iter().map(quality_option).collect(),
    })
}

/// 一次取流的完整决定：先 [`check_playable`]，再按偏好 [`pick_stream_index`]，
/// 最后 [`live_play_plan`]（基线 `queryLiveUrl` 成功分支）。
pub fn plan_live_play(
    info: &LiveRoomPlayInfo,
    pref: Option<&LiveStreamPref>,
    start: LiveStreamIndex,
    cdn_override: Option<&str>,
) -> Result<LivePlayPlan, LiveUnplayable> {
    check_playable(info)?;
    let idx = pick_stream_index(&info.streams, pref, start);
    live_play_plan(&info.streams, idx, cdn_override).ok_or(LiveUnplayable::NoStream)
}

/// 「切换路线」里的一条线路。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveRouteUrl {
    /// 基线显示 `"{host}..."`。
    pub label: String,
    pub selected: bool,
}

/// 「切换路线」里的一种编码。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveRouteCodec {
    /// `"{codec_name ?? 下标} ({当前画质名})"`。
    pub label: String,
    pub selected: bool,
    pub urls: Vec<LiveRouteUrl>,
}

/// 「切换路线」里的一种封装。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveRouteFormat {
    /// `format_name ?? 下标`。
    pub label: String,
    pub selected: bool,
    pub codecs: Vec<LiveRouteCodec>,
}

/// 「切换路线」里的一种协议。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveRouteStream {
    /// `protocol_name ?? 下标`。
    pub label: String,
    pub selected: bool,
    pub formats: Vec<LiveRouteFormat>,
}

/// 「切换路线」的线路树（基线 `_showLiveStreamDialog`）。
///
/// `selected` 逐层与 `current` 比较，且要求上一层也选中（基线
/// `isCurrFormat = isCurrStream && fi == formatIndex`）；越界的下标因此什么
/// 也不高亮，与基线一致。选中的那层基线默认展开。
pub fn live_route_tree(streams: &[LiveStream], current: LiveStreamIndex) -> Vec<LiveRouteStream> {
    streams
        .iter()
        .enumerate()
        .map(|(si, s)| {
            let cur_s = si == current.stream;
            LiveRouteStream {
                label: s.protocol_name.clone().unwrap_or_else(|| si.to_string()),
                selected: cur_s,
                formats: s
                    .format
                    .iter()
                    .enumerate()
                    .map(|(fi, f)| {
                        let cur_f = cur_s && fi == current.format;
                        LiveRouteFormat {
                            label: f.format_name.clone().unwrap_or_else(|| fi.to_string()),
                            selected: cur_f,
                            codecs: f
                                .codec
                                .iter()
                                .enumerate()
                                .map(|(ci, c)| {
                                    let cur_c = cur_f && ci == current.codec;
                                    LiveRouteCodec {
                                        label: format!(
                                            "{} ({})",
                                            c.codec_name.clone().unwrap_or_else(|| ci.to_string()),
                                            live_qn_label(&c.current_qn)
                                        ),
                                        selected: cur_c,
                                        urls: c
                                            .url_info
                                            .iter()
                                            .enumerate()
                                            .map(|(ui, u)| LiveRouteUrl {
                                                label: format!("{}...", u.host),
                                                selected: cur_c && ui == current.url,
                                            })
                                            .collect(),
                                    }
                                })
                                .collect(),
                        }
                    })
                    .collect(),
            }
        })
        .collect()
}

/// 在「切换路线」里点了一条线路后要存的偏好（基线写 `SettingBoxKey.liveStream`）。
///
/// 基线对三个名字都做了 `!` 强制解包，名字缺失时会崩；这里返回 `None`，
/// 宿主照常切线路、只是不存偏好。下标越界同样返回 `None`。
pub fn route_pref(streams: &[LiveStream], idx: LiveStreamIndex) -> Option<LiveStreamPref> {
    let s = streams.get(idx.stream)?;
    let f = s.format.get(idx.format)?;
    let c = f.codec.get(idx.codec)?;
    Some(LiveStreamPref {
        protocol: s.protocol_name.clone()?,
        format: f.format_name.clone()?,
        codec: c.codec_name.clone()?,
    })
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use bili_domain::live::{LiveFormat, LiveUrlInfo};

    fn qn(code: i64, desc: Option<&str>) -> LiveQn {
        LiveQn {
            code,
            desc: desc.map(str::to_owned),
        }
    }

    fn codec(name: &str, hosts: &[&str]) -> LiveCodec {
        LiveCodec {
            codec_name: Some(name.to_owned()),
            current_qn: qn(10000, None),
            accept_qn: vec![qn(10000, Some("原画PRO")), qn(400, None), qn(123, None)],
            base_url: format!("/live/{name}.flv?"),
            url_info: hosts
                .iter()
                .map(|h| LiveUrlInfo {
                    host: (*h).to_owned(),
                    extra: "a=1".to_owned(),
                })
                .collect(),
        }
    }

    fn streams() -> Vec<LiveStream> {
        vec![
            LiveStream {
                protocol_name: Some("http_stream".into()),
                format: vec![LiveFormat {
                    format_name: Some("flv".into()),
                    codec: vec![codec("avc", &["https://a.example"])],
                }],
            },
            LiveStream {
                protocol_name: Some("http_hls".into()),
                format: vec![
                    LiveFormat {
                        format_name: Some("ts".into()),
                        codec: vec![codec("avc", &["https://b.example"])],
                    },
                    LiveFormat {
                        format_name: Some("fmp4".into()),
                        codec: vec![
                            codec("avc", &["https://c.example"]),
                            codec("hevc", &["https://d.example", "https://e.example"]),
                        ],
                    },
                ],
            },
        ]
    }

    fn info(status: Option<i64>, streams: Vec<LiveStream>) -> LiveRoomPlayInfo {
        LiveRoomPlayInfo {
            room_id: Some(1),
            short_id: None,
            uid: Some(2),
            is_portrait: Some(false),
            live_status: status,
            live_time: None,
            streams,
        }
    }

    fn pref(p: &str, f: &str, c: &str) -> LiveStreamPref {
        LiveStreamPref {
            protocol: p.into(),
            format: f.into(),
            codec: c.into(),
        }
    }

    #[test]
    fn quality_names_fall_back() {
        assert_eq!(live_quality_name(250), "超清");
        assert_eq!(live_quality_name(123), "123");
        assert_eq!(live_qn_label(&qn(10000, Some("原画PRO"))), "原画PRO");
        assert_eq!(live_qn_label(&qn(400, None)), "蓝光");
        assert_eq!(live_qn_label(&qn(7, None)), "7");
    }

    #[test]
    fn request_quality_prefers_current_then_network() {
        assert_eq!(request_quality(Some(400), false, 10000, 250), 400);
        assert_eq!(request_quality(None, true, 10000, 250), 10000);
        assert_eq!(request_quality(None, false, 10000, 250), 250);
    }

    #[test]
    fn playable_checks_status_before_streams() {
        assert_eq!(
            check_playable(&info(Some(0), vec![])),
            Err(LiveUnplayable::NotLive)
        );
        assert_eq!(
            check_playable(&info(None, streams())),
            Err(LiveUnplayable::NotLive)
        );
        assert_eq!(
            check_playable(&info(Some(1), vec![])),
            Err(LiveUnplayable::NoStream)
        );
        assert_eq!(check_playable(&info(Some(1), streams())), Ok(()));
    }

    #[test]
    fn pref_parts_round_trip() {
        assert_eq!(LiveStreamPref::from_parts(&["a", "b"]), None);
        let p = LiveStreamPref::from_parts(&["a", "b", "c", "d"]).expect("test fixture");
        assert_eq!(p, pref("a", "b", "c"));
        assert_eq!(LiveStreamPref::from_parts(&p.to_parts()), Some(p));
    }

    #[test]
    fn pick_full_match() {
        let idx = pick_stream_index(
            &streams(),
            Some(&pref("http_hls", "fmp4", "hevc")),
            LiveStreamIndex::default(),
        );
        assert_eq!((idx.stream, idx.format, idx.codec), (1, 1, 1));
    }

    #[test]
    fn pick_without_pref_keeps_start() {
        let start = LiveStreamIndex {
            stream: 1,
            format: 0,
            codec: 0,
            url: 3,
        };
        assert_eq!(pick_stream_index(&streams(), None, start), start);
    }

    #[test]
    fn pick_partial_match_keeps_matched_levels() {
        // 协议、封装对上，编码没有：基线不撤回已记下的下标。
        let idx = pick_stream_index(
            &streams(),
            Some(&pref("http_hls", "fmp4", "av1")),
            LiveStreamIndex {
                url: 2,
                ..Default::default()
            },
        );
        assert_eq!(
            idx,
            LiveStreamIndex {
                stream: 1,
                format: 1,
                codec: 0,
                url: 2
            }
        );
    }

    #[test]
    fn plan_builds_url_and_menu() {
        let plan = plan_live_play(
            &info(Some(1), streams()),
            Some(&pref("http_hls", "fmp4", "hevc")),
            LiveStreamIndex {
                url: 1,
                ..Default::default()
            },
            None,
        )
        .expect("test fixture");
        assert_eq!(plan.url, "https://e.example/live/hevc.flv?a=1");
        assert_eq!(plan.current.label, "原画");
        let labels: Vec<_> = plan.qualities.iter().map(|q| q.label.as_str()).collect();
        assert_eq!(labels, ["原画PRO", "蓝光", "123"]);
    }

    #[test]
    fn out_of_range_falls_back_to_first() {
        let idx = LiveStreamIndex {
            stream: 9,
            format: 9,
            codec: 9,
            url: 9,
        };
        let plan =
            live_play_plan(&streams(), idx, Some("https://cdn.example")).expect("test fixture");
        assert_eq!(plan.index, idx);
        assert_eq!(plan.url, "https://cdn.example/live/avc.flv?a=1");
    }

    #[test]
    fn empty_levels_are_unplayable() {
        let mut s = streams();
        s[0].format[0].codec[0].url_info.clear();
        assert_eq!(
            plan_live_play(&info(Some(1), s), None, LiveStreamIndex::default(), None),
            Err(LiveUnplayable::NoStream)
        );
    }

    #[test]
    fn cdn_input_normalized() {
        assert_eq!(normalize_live_cdn_input(""), None);
        assert_eq!(
            normalize_live_cdn_input("cdn.example"),
            Some("https://cdn.example".into())
        );
        assert_eq!(
            normalize_live_cdn_input("http://x"),
            Some("http://x".into())
        );
    }

    #[test]
    fn route_tree_marks_selection_chain() {
        let cur = LiveStreamIndex {
            stream: 1,
            format: 1,
            codec: 1,
            url: 1,
        };
        let tree = live_route_tree(&streams(), cur);
        assert!(!tree[0].selected && tree[1].selected);
        assert!(!tree[1].formats[0].selected && tree[1].formats[1].selected);
        // 封装 0 下的编码 0 不因下标相同而高亮。
        assert!(!tree[1].formats[0].codecs[0].selected);
        let c = &tree[1].formats[1].codecs[1];
        assert_eq!(c.label, "hevc (原画)");
        assert!(c.selected && !c.urls[0].selected && c.urls[1].selected);
        assert_eq!(c.urls[1].label, "https://e.example...");
        assert_eq!(
            route_pref(&streams(), cur),
            Some(pref("http_hls", "fmp4", "hevc"))
        );
    }

    #[test]
    fn route_labels_fall_back_to_index() {
        let mut s = streams();
        s[0].protocol_name = None;
        s[0].format[0].codec[0].codec_name = None;
        let tree = live_route_tree(&s, LiveStreamIndex::default());
        assert_eq!(tree[0].label, "0");
        assert_eq!(tree[0].formats[0].codecs[0].label, "0 (原画)");
        assert_eq!(route_pref(&s, LiveStreamIndex::default()), None);
    }
}
