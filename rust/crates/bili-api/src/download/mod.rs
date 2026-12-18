//! 离线缓存的任务引擎（#644，EPIC #357 模块 11）。
//!
//! - 建任务：[`ugc_entry`] / [`pgc_entry`] 照基线 `downloadVideo` /
//!   `downloadBangumi` 填条目字段；
//! - 选档：`bili_core::download_plan`，结果经 [`apply_plan`] 写进条目、
//!   变成 `index.json`；
//! - 详情页的缓存面板列哪些行、点了建哪些任务：[`panel`]（#649）；
//! - 排队、取弹幕、取流、Range 下载、进度、取消与删除：[`engine`]（要网络栈，
//!   随 `reqwest-transport` 特性）；
//! - 附属资源（字幕、看点）与各项「更新」：[`update`]（#645）；
//! - 离线播放（媒体路径、续播、本地片段 / 字幕 / 音量均衡、离线列表）：
//!   [`offline`]（#652）。
//!
//! 状态与各步之后的去向是纯规则，在 `bili_domain::download_task`；条目与
//! 目录的读写在 `bili_store::download`。宿主只收快照与事件（[`engine::Event`]）
//! 做绑定。
//!
//! 基线：`v0.1.0:lib/services/download/download_service.dart`、
//! `v0.1.0:lib/services/download/download_manager.dart`、`v0.1.0:lib/http/download.dart`。

#[cfg(feature = "reqwest-transport")]
pub mod engine;
pub mod offline;
pub mod panel;
#[cfg(feature = "reqwest-transport")]
pub mod update;

use std::path::{Path, PathBuf};

use bili_core::download_plan::{DownloadMedia, DownloadPlan};
use bili_core::quality::video_quality_label;
use bili_domain::download as rules;
use bili_domain::download_task::{DOWNLOAD_REFERER, DOWNLOAD_USER_AGENT};
use bili_domain::playurl::{PlayUrl, Volume};
use bili_domain::sponsor_block::{SegmentSource, SkipSegment};
use bili_store::download::{
    EntryInfo, EpInfo, MediaInfo, PageInfo, SeasonInfo, SourceInfo, Type1, Type1PlayerCodecConfig,
    Type1Segment, Type2, Type2File,
};
use serde_json::{Map, Value, json};

/// 下载面板里选好的档位。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QualityChoice {
    /// 画质代码（批量下载时是首个 P 选的那一档，各 P 取流后再降级）。
    pub video: i64,
    /// 音质代码；`None` 跟随设置里的默认音质。
    pub audio: Option<i64>,
}

/// 普通稿件 / 分 P / 合集单集（基线 `downloadVideo` 的入参）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UgcSeed {
    pub cid: i64,
    /// 第几 P。
    pub page: i64,
    pub from: Option<String>,
    pub part: Option<String>,
    pub vid: Option<String>,
    /// 这一 P 的时长（秒）。
    pub duration_secs: i64,
    /// 稿件标题（详情或合集单集的标题）。
    pub title: String,
    pub cover: String,
    pub avid: i64,
    pub bvid: String,
    pub danmaku_count: i64,
    pub owner_id: Option<i64>,
    pub owner_name: Option<String>,
    /// 稿件所属合集（基线 `videoDetail.seasonInfo(indexInSeason)`）。
    pub season_info: Option<SeasonInfo>,
}

/// 番剧 / 课程的一集（基线 `downloadBangumi` 的入参）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PgcSeed {
    /// 这一集在列表里的下标（基线 `index`，写进 `ep.page` 与 `ep.sort_index`）。
    pub index: i64,
    pub season_id: i64,
    pub season_title: Option<String>,
    pub title: Option<String>,
    /// 季度类型（基线 `pgcItem.kind`）。
    pub season_kind: Option<i64>,
    pub danmaku_count: i64,
    pub up_mid: Option<i64>,
    pub up_name: Option<String>,
    pub aid: i64,
    pub cid: i64,
    pub cover: String,
    pub episode_id: i64,
    /// 集号（「1」「PV」）。
    pub ep_title: String,
    pub long_title: Option<String>,
    pub show_title: Option<String>,
    /// `bangumi` / `pugv` 等；缺省按 `bangumi`。
    pub from: Option<String>,
    pub link: Option<String>,
    pub bvid: Option<String>,
    /// 番剧给毫秒，课程给秒（基线原样乘：课程乘 1000）。
    pub duration: i64,
}

/// 新条目共用的字段（基线两处构造函数里一样的那些）。
#[allow(clippy::too_many_arguments)]
fn base_entry(
    title: String,
    cover: String,
    choice: QualityChoice,
    total_time_milli: i64,
    danmaku_count: i64,
    now_ms: i64,
    avid: i64,
    bvid: String,
) -> EntryInfo {
    EntryInfo {
        media_type: 2,
        has_dash_audio: false,
        is_completed: false,
        total_bytes: 0,
        downloaded_bytes: 0,
        title,
        type_tag: Some(choice.video.to_string()),
        cover,
        video_quality: None,
        prefered_video_quality: choice.video,
        prefered_audio_quality: choice.audio,
        // 基线 `VideoQuality.desc`；表里没有的给代码数字（`fromId`）。
        quality_pithy_description: video_quality_label(choice.video)
            .map_or_else(|| choice.video.to_string(), str::to_owned),
        guessed_total_bytes: 0,
        total_time_milli,
        danmaku_count,
        time_update_stamp: now_ms,
        time_create_stamp: now_ms,
        can_play_in_advance: true,
        interrupt_transform_temp_file: false,
        avid,
        spid: Some(0),
        bvid,
        owner_id: None,
        owner_name: None,
        page_data: None,
        season_id: None,
        source: None,
        ep: None,
        segments: None,
        season_info: None,
        subtitles: None,
        view_points: None,
        volume: None,
        extra: Map::new(),
    }
}

/// 普通稿件的新条目（基线 `downloadVideo`）。
#[must_use]
pub fn ugc_entry(seed: UgcSeed, choice: QualityChoice, now_ms: i64) -> EntryInfo {
    let page = PageInfo {
        cid: seed.cid,
        page: seed.page,
        from: seed.from,
        part: seed.part,
        vid: seed.vid,
        has_alias: false,
        tid: 0,
        width: 0,
        height: 0,
        rotate: 0,
        download_title: Some("视频已缓存完成".to_owned()),
        download_subtitle: Some(seed.title.clone()),
    };
    let mut entry = base_entry(
        seed.title,
        bili_domain::download_task::http_to_https(&seed.cover),
        choice,
        seed.duration_secs * 1000,
        seed.danmaku_count,
        now_ms,
        seed.avid,
        seed.bvid,
    );
    entry.owner_id = seed.owner_id;
    entry.owner_name = seed.owner_name;
    entry.page_data = Some(page);
    entry.season_info = seed.season_info;
    entry
}

/// 番剧 / 课程的新条目（基线 `downloadBangumi`）。
#[must_use]
pub fn pgc_entry(seed: PgcSeed, choice: QualityChoice, now_ms: i64) -> EntryInfo {
    let is_pugv = seed.from.as_deref() == Some("pugv");
    let bvid = seed
        .bvid
        .clone()
        .or_else(|| bili_protocol::bvid::av_to_bv(seed.aid))
        .unwrap_or_default();
    let source = SourceInfo {
        av_id: seed.aid,
        cid: seed.cid,
    };
    let ep = EpInfo {
        av_id: seed.aid,
        page: seed.index,
        danmaku: seed.cid,
        cover: seed.cover.clone(),
        episode_id: seed.episode_id,
        index: seed.ep_title,
        index_title: seed.long_title.unwrap_or_default(),
        show_title: seed.show_title,
        from: seed.from.unwrap_or_else(|| "bangumi".to_owned()),
        season_type: seed.season_kind.unwrap_or(if is_pugv { -1 } else { 0 }),
        width: 0,
        height: 0,
        rotate: 0,
        link: seed.link.unwrap_or_default(),
        bvid: bvid.clone(),
        sort_index: seed.index,
    };
    let mut entry = base_entry(
        seed.season_title.or(seed.title).unwrap_or_default(),
        seed.cover,
        choice,
        seed.duration * if is_pugv { 1000 } else { 1 },
        seed.danmaku_count,
        now_ms,
        seed.aid,
        bvid,
    );
    entry.season_id = Some(seed.season_id.to_string());
    entry.owner_id = seed.up_mid;
    entry.owner_name = seed.up_name;
    entry.source = Some(source);
    entry.ep = Some(ep);
    entry
}

/// 条目的 cid（基线 `entry.cid`：分 P 的，或番剧 `source` 的）。
#[must_use]
pub fn entry_cid(entry: &EntryInfo) -> Option<i64> {
    entry
        .page_data
        .as_ref()
        .map(|p| p.cid)
        .or(entry.source.map(|s| s.cid))
}

/// 条目里存着的一段空降片段（基线 `DetailItem.showSegmentsDetail` 用到的
/// `category` 与 `segment` 起止，毫秒）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalSegment {
    pub category: String,
    pub start_ms: i64,
    pub end_ms: i64,
}

/// 读出条目的空降片段，给长按菜单的「空降片段」框。`None` 表示条目没有
/// `segments`（基线 `entry.segments == null`，菜单不出这一项）；空数组照样
/// 给 `Some`。缺 `category` 或起止的元素跳过（基线强解包会抛，这里不让整个
/// 框打不开）。
#[must_use]
pub fn local_segments(entry: &EntryInfo) -> Option<Vec<LocalSegment>> {
    let list = entry.segments.as_ref()?.as_array()?;
    #[allow(clippy::cast_possible_truncation)]
    let ms = |v: Option<&Value>| v.and_then(Value::as_f64).map(|f| f as i64);
    Some(
        list.iter()
            .filter_map(|item| {
                let seg = item.get("segment")?.as_array()?;
                Some(LocalSegment {
                    category: item.get("category")?.as_str()?.to_owned(),
                    start_ms: ms(seg.first())?,
                    end_ms: ms(seg.get(1))?,
                })
            })
            .collect(),
    )
}

// 数字毫秒和基线字段不变；只为官方片段增写可忽略的来源标记。
const PGC_CLIP_KEY: &str = "kilikiliPgcClip";

/// 片段写进 `entry.json` 的形状（基线 `SegmentItemModel.toJson`：可空的键
/// 没值时省略）。
#[must_use]
pub fn segments_json(segments: &[SkipSegment]) -> Value {
    Value::Array(
        segments
            .iter()
            .map(|s| {
                let mut m = Map::new();
                if let Some(cid) = &s.cid {
                    m.insert("cid".into(), json!(cid));
                }
                m.insert("category".into(), json!(s.category));
                if let Some(a) = &s.action_type {
                    m.insert("actionType".into(), json!(a));
                }
                m.insert("segment".into(), json!([s.start_ms, s.end_ms]));
                m.insert("UUID".into(), json!(s.uuid));
                if s.source == SegmentSource::PgcClip {
                    m.insert(PGC_CLIP_KEY.into(), Value::Bool(true));
                }
                if let Some(d) = s.video_duration_ms {
                    m.insert("videoDuration".into(), json!(d));
                }
                if let Some(v) = s.votes {
                    m.insert("votes".into(), json!(v));
                }
                Value::Object(m)
            })
            .collect(),
    )
}

/// 音量均衡参数写进 `entry.json` 的形状（基线 `Volume.toJson`）。
#[must_use]
pub fn volume_json(v: &Volume) -> Value {
    json!({
        "measured_i": v.measured_i,
        "measured_lra": v.measured_lra,
        "measured_tp": v.measured_tp,
        "measured_threshold": v.measured_threshold,
        "target_offset": v.target_offset,
        "target_i": v.target_i,
        "target_tp": v.target_tp,
    })
}

/// 取流之后、选档之前写回条目的东西（基线 `getVideoUrl` 开头）：番剧片头
/// 片尾转成片段、音量均衡参数。返回条目有没有因此多出这两项（基线据此决定
/// 要不要写盘）。
pub fn apply_play_extras(entry: &mut EntryInfo, play: &PlayUrl) -> bool {
    let had_segments = entry.segments.is_some();
    let had_volume = entry.volume.is_some();
    let segments = bili_core::playback::pgc_clip_segments(
        play.clip_info_list.as_deref().unwrap_or_default(),
        play.time_length,
    );
    entry.segments = Some(segments_json(&segments));
    entry.volume = play.volume.as_ref().map(volume_json);
    (!had_segments && entry.segments.is_some()) || (!had_volume && entry.volume.is_some())
}

/// 把选档结果写进条目，并生成 `index.json`（基线 `getVideoUrl` 的后半段）。
#[must_use]
pub fn apply_plan(entry: &mut EntryInfo, plan: &DownloadPlan) -> MediaInfo {
    entry.type_tag = Some(plan.quality.to_string());
    entry.video_quality = Some(plan.quality);
    entry.prefered_video_quality = plan.quality;
    entry
        .quality_pithy_description
        .clone_from(&plan.description);
    match &plan.media {
        DownloadMedia::Dash {
            duration,
            video,
            audio,
        } => {
            let file = |s: &bili_core::download_plan::StreamFile| Type2File {
                id: s.id,
                base_url: s.url.clone(),
                backup_url: None,
                bandwidth: s.bandwidth,
                codecid: s.codecid,
                size: 0,
                md5: String::new(),
                no_rexcode: false,
                frame_rate: s.frame_rate.clone(),
                width: s.width,
                height: s.height,
                dash_drm_type: 0,
            };
            if audio.is_some() {
                entry.has_dash_audio = true;
            }
            MediaInfo::Type2(Type2 {
                duration: *duration,
                video: vec![file(video)],
                audio: audio.as_ref().map(|a| vec![file(a)]),
                user_agent: Some(DOWNLOAD_USER_AGENT.to_owned()),
                referer: Some(DOWNLOAD_REFERER.to_owned()),
            })
        }
        DownloadMedia::Durl {
            url,
            bytes,
            length,
            order,
            format,
        } => {
            entry.media_type = 1;
            let config = |player: &str| Type1PlayerCodecConfig {
                player: player.to_owned(),
                use_ijk_media_codec: false,
            };
            MediaInfo::Type1(Type1 {
                available_period_milli: 0,
                description: plan.description.clone(),
                format: format.clone(),
                from: entry
                    .page_data
                    .as_ref()
                    .and_then(|p| p.from.clone())
                    .or_else(|| entry.ep.as_ref().map(|e| e.from.clone())),
                intact: false,
                is_downloaded: false,
                is_resolved: true,
                marlin_token: String::new(),
                need_login: false,
                need_vip: false,
                parse_timestamp_milli: 0,
                player_codec_config_list: vec![config("IJK_PLAYER"), config("ANDROID_PLAYER")],
                player_error: 0,
                quality: plan.quality,
                segment_list: vec![Type1Segment {
                    backup_urls: Vec::new(),
                    bytes: *bytes,
                    duration: *length,
                    md5: String::new(),
                    meta_url: String::new(),
                    order: *order,
                    url: url.clone(),
                }],
                time_length: 0,
                type_tag: Some(plan.quality.to_string()),
                user_agent: Some(DOWNLOAD_USER_AGENT.to_owned()),
                referer: Some(DOWNLOAD_REFERER.to_owned()),
                video_codec_id: 0,
                video_project: true,
            })
        }
    }
}

/// DASH 下好之后把视频宽高记进条目（基线 `_startDownload` 的 Type2 分支）。
pub fn apply_video_size(entry: &mut EntryInfo, media: &MediaInfo) {
    let MediaInfo::Type2(t) = media else {
        return;
    };
    let Some(first) = t.video.first() else {
        return;
    };
    if let Some(p) = entry.page_data.as_mut() {
        p.width = first.width;
        p.height = first.height;
    }
    if let Some(e) = entry.ep.as_mut() {
        e.width = first.width;
        e.height = first.height;
    }
}

/// 一轨要下的文件：地址与本地路径。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackFile {
    pub url: String,
    pub path: PathBuf,
}

/// `index.json` 里要下的文件（基线 `_startDownload` 的 `switch`）：视频一轨
/// （DASH 的 `video.m4s` 或整段的 `0.mp4`），DASH 有音频时再加音频一轨。
#[must_use]
pub fn track_files(media_dir: &Path, media: &MediaInfo) -> (Option<TrackFile>, Option<TrackFile>) {
    match media {
        MediaInfo::Type1(t) => (
            t.segment_list.first().map(|s| TrackFile {
                url: s.url.clone(),
                path: media_dir.join(rules::VIDEO_NAME_TYPE1),
            }),
            None,
        ),
        MediaInfo::Type2(t) => (
            t.video.first().map(|v| TrackFile {
                url: v.base_url.clone(),
                path: media_dir.join(rules::VIDEO_NAME_TYPE2),
            }),
            t.audio.as_ref().and_then(|a| a.first()).map(|a| TrackFile {
                url: a.base_url.clone(),
                path: media_dir.join(rules::AUDIO_NAME_TYPE2),
            }),
        ),
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use bili_core::download_plan::StreamFile;

    fn ugc_seed() -> UgcSeed {
        UgcSeed {
            cid: 1001,
            page: 2,
            from: Some("vupload".to_owned()),
            part: Some("第二集".to_owned()),
            vid: None,
            duration_secs: 125,
            title: "稿件标题".to_owned(),
            cover: "http://i0.example.invalid/cover.jpg".to_owned(),
            avid: 42,
            bvid: "BV1xx411c7mD".to_owned(),
            danmaku_count: 7,
            owner_id: Some(9),
            owner_name: Some("UP".to_owned()),
            season_info: None,
        }
    }

    #[test]
    fn ugc_entry_fills_like_download_video() {
        let e = ugc_entry(
            ugc_seed(),
            QualityChoice {
                video: 80,
                audio: Some(30280),
            },
            1_700_000_000_000,
        );
        assert_eq!(e.media_type, 2);
        assert_eq!(e.type_tag.as_deref(), Some("80"));
        assert_eq!(e.quality_pithy_description, "1080P 高清");
        assert_eq!(e.prefered_audio_quality, Some(30280));
        assert_eq!(e.cover, "https://i0.example.invalid/cover.jpg");
        assert_eq!(e.total_time_milli, 125_000);
        assert_eq!(e.spid, Some(0));
        assert_eq!(entry_cid(&e), Some(1001));
        let p = e.page_data.as_ref().expect("分 P");
        assert_eq!(p.download_title.as_deref(), Some("视频已缓存完成"));
        assert_eq!(p.download_subtitle.as_deref(), Some("稿件标题"));
        // 目录：<avid>/c_<cid>。
        assert_eq!(
            e.facts().dir_names(),
            Some(("42".to_owned(), "c_1001".to_owned()))
        );
    }

    fn pgc_seed(from: Option<&str>) -> PgcSeed {
        PgcSeed {
            index: 3,
            season_id: 555,
            season_title: None,
            title: Some("番剧".to_owned()),
            season_kind: None,
            danmaku_count: 1,
            up_mid: None,
            up_name: None,
            aid: 170_001,
            cid: 2002,
            cover: "https://i0.example.invalid/ep.jpg".to_owned(),
            episode_id: 777,
            ep_title: "4".to_owned(),
            long_title: None,
            show_title: Some("第4话".to_owned()),
            from: from.map(str::to_owned),
            link: None,
            bvid: None,
            duration: 1_440,
        }
    }

    #[test]
    fn pgc_entry_fills_like_download_bangumi() {
        let e = pgc_entry(
            pgc_seed(None),
            QualityChoice {
                video: 999,
                audio: None,
            },
            1,
        );
        assert_eq!(e.title, "番剧");
        assert_eq!(e.quality_pithy_description, "999");
        assert_eq!(e.season_id.as_deref(), Some("555"));
        assert_eq!(e.total_time_milli, 1_440);
        let ep = e.ep.as_ref().expect("单集");
        assert_eq!(ep.from, "bangumi");
        assert_eq!(ep.season_type, 0);
        assert_eq!((ep.page, ep.sort_index), (3, 3));
        assert_eq!(ep.bvid, e.bvid);
        assert!(e.bvid.starts_with("BV"));
        assert_eq!(entry_cid(&e), Some(2002));
        assert_eq!(
            e.facts().dir_names(),
            Some(("s_555".to_owned(), "777".to_owned()))
        );

        let pugv = pgc_entry(
            pgc_seed(Some("pugv")),
            QualityChoice {
                video: 80,
                audio: None,
            },
            1,
        );
        assert_eq!(pugv.total_time_milli, 1_440_000);
        assert_eq!(pugv.ep.as_ref().map(|e| e.season_type), Some(-1));
    }

    fn stream(id: i64) -> StreamFile {
        StreamFile {
            id,
            url: format!("https://cdn.example.invalid/{id}.m4s"),
            bandwidth: 10,
            codecid: 7,
            frame_rate: "30".to_owned(),
            width: 1920,
            height: 1080,
        }
    }

    #[test]
    fn plan_writes_entry_and_index() {
        let mut e = ugc_entry(
            ugc_seed(),
            QualityChoice {
                video: 120,
                audio: None,
            },
            1,
        );
        let plan = DownloadPlan {
            quality: 80,
            description: "1080P".to_owned(),
            media: DownloadMedia::Dash {
                duration: 125,
                video: stream(80),
                audio: Some(stream(30280)),
            },
        };
        let media = apply_plan(&mut e, &plan);
        assert_eq!(e.type_tag.as_deref(), Some("80"));
        assert_eq!((e.video_quality, e.prefered_video_quality), (Some(80), 80));
        assert_eq!(e.quality_pithy_description, "1080P");
        assert!(e.has_dash_audio);
        apply_video_size(&mut e, &media);
        assert_eq!(
            e.page_data.as_ref().map(|p| (p.width, p.height)),
            Some((1920, 1080))
        );
        let (video, audio) = track_files(Path::new("/d/80"), &media);
        assert_eq!(
            video.map(|v| v.path),
            Some(PathBuf::from("/d/80/video.m4s"))
        );
        assert_eq!(
            audio.map(|a| a.path),
            Some(PathBuf::from("/d/80/audio.m4s"))
        );
        let json = serde_json::to_value(&media).expect("序列化");
        assert_eq!(json["referer"], DOWNLOAD_REFERER);
        assert_eq!(json["user_agent"], DOWNLOAD_USER_AGENT);
        assert_eq!(
            json["video"][0]["base_url"],
            "https://cdn.example.invalid/80.m4s"
        );

        let durl = DownloadPlan {
            quality: 64,
            description: "720P".to_owned(),
            media: DownloadMedia::Durl {
                url: "https://cdn.example.invalid/1.flv".to_owned(),
                bytes: 5,
                length: 6,
                order: 1,
                format: "flv720".to_owned(),
            },
        };
        let media = apply_plan(&mut e, &durl);
        assert_eq!(e.media_type, 1);
        let MediaInfo::Type1(t) = &media else {
            panic!("应是 Type1");
        };
        assert_eq!(t.from.as_deref(), Some("vupload"));
        assert_eq!(t.player_codec_config_list.len(), 2);
        let (video, audio) = track_files(Path::new("/d/64"), &media);
        assert_eq!(video.map(|v| v.path), Some(PathBuf::from("/d/64/0.mp4")));
        assert!(audio.is_none());
    }

    #[test]
    fn local_segments_read_back_what_was_written() {
        let mut e = ugc_entry(
            ugc_seed(),
            QualityChoice {
                video: 80,
                audio: None,
            },
            0,
        );
        assert_eq!(local_segments(&e), None);
        e.segments = Some(json!([
            {"category": "intro", "segment": [1000, 2500.0], "UUID": ""},
            {"category": "sponsor"},
        ]));
        assert_eq!(
            local_segments(&e),
            Some(vec![LocalSegment {
                category: "intro".to_owned(),
                start_ms: 1000,
                end_ms: 2500,
            }])
        );
        e.segments = Some(json!([]));
        assert_eq!(local_segments(&e), Some(Vec::new()));
    }

    #[test]
    fn offline_episode_uses_official_clips_from_old_and_new_cache() -> Result<(), String> {
        use bili_domain::settings::{HostPlatform, Settings};
        use bili_domain::sponsor_block::skip::{SkipMode, plan_segments};

        let mut entry = pgc_entry(
            pgc_seed(None),
            QualityChoice {
                video: 80,
                audio: None,
            },
            0,
        );
        let body = r#"{"code":0,"data":{
             "video_info":{"quality":80},
             "video_extra":{"clip_info":[
                 {"clip_type":1,"start":0,"end":25},
                 {"clip_type":2,"start":1400,"end":1430}]}}}"#;
        let crate::playurl::Outcome::Ready(play) =
            crate::playurl::parse(body, bili_domain::video::VideoType::Pgc, false)
                .map_err(|err| format!("解析番剧取流失败：{err}"))?
        else {
            return Err("番剧应取流成功".to_owned());
        };
        apply_play_extras(&mut entry, &play);
        let Some(Value::Array(mut mixed)) = entry.segments.take() else {
            return Err("未写入官方片头和片尾".to_owned());
        };
        assert_eq!(mixed[0][PGC_CLIP_KEY], true);
        mixed
            .get_mut(1)
            .and_then(Value::as_object_mut)
            .ok_or("缺少缓存中的片尾对象")?
            .remove(PGC_CLIP_KEY);
        mixed.push(json!({"category":"intro", "UUID":"sponsor-id", "segment":[0, 1200]}));
        mixed.push(json!({"category":"sponsor", "UUID":"", "segment":[50_000, 55_000]}));
        entry.segments = Some(Value::Array(mixed));
        let stored =
            serde_json::to_string(&entry).map_err(|err| format!("写入离线条目失败：{err}"))?;
        let restored =
            serde_json::from_str(&stored).map_err(|err| format!("读取离线条目失败：{err}"))?;
        let raw = offline::skip_segments(&restored);
        assert_eq!(
            raw.iter().map(|s| s.source).collect::<Vec<_>>(),
            [
                SegmentSource::PgcClip,
                SegmentSource::PgcClip,
                SegmentSource::SponsorBlock,
                SegmentSource::PgcClip,
            ],
        );

        let settings = Settings::new(HostPlatform::current());
        let plan = plan_segments(&raw, &settings.sponsor_skip_rules());
        assert_eq!(plan.len(), 2, "空降助手默认关闭，不影响两条官方片段");
        assert_eq!((plan[0].end_ms, plan[0].mode), (25_000, SkipMode::SkipOnce));
        assert_eq!(plan[1].start_ms, 1_400_000);

        let choice = QualityChoice {
            video: 80,
            audio: None,
        };
        for mut other in [
            ugc_entry(ugc_seed(), choice, 0),
            pgc_entry(pgc_seed(Some("pugv")), choice, 0),
        ] {
            other.segments.clone_from(&entry.segments);
            assert!(
                offline::skip_segments(&other)
                    .iter()
                    .all(|s| s.source == SegmentSource::SponsorBlock),
            );
        }
        Ok(())
    }

    #[test]
    fn segments_and_volume_keep_baseline_keys() {
        let seg = SkipSegment {
            source: SegmentSource::SponsorBlock,
            uuid: String::new(),
            category: "intro".to_owned(),
            action_type: None,
            start_ms: 1000,
            end_ms: 2000,
            video_duration_ms: Some(3000.0),
            votes: None,
            cid: None,
        };
        assert_eq!(
            segments_json(&[seg]),
            json!([{"category": "intro", "segment": [1000, 2000], "UUID": "", "videoDuration": 3000.0}])
        );
        let v = Volume {
            measured_i: -21.3,
            measured_lra: 6.7,
            measured_tp: -0.8,
            measured_threshold: -31.5,
            target_offset: 0.2,
            target_i: -14.0,
            target_tp: -1.0,
        };
        let j = volume_json(&v);
        assert_eq!(j["target_i"], json!(-14.0));
        assert_eq!(j.as_object().map(Map::len), Some(7));
    }
}
