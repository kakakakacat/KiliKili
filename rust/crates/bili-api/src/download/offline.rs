//! 离线播放（#652，EPIC #357 模块 11）：详情页播放本地缓存时要的规则。
//!
//! 基线是 `VideoDetailController` 的 `isFileSource` 各分支（`initFileSource`、
//! `cacheLocalProgress`、`_initLocalSkipIfNeeded`）、`FileSource`（媒体文件
//! 路径）、`LocalIntroController`（离线视频列表、上一集 / 下一集）与
//! `setSubtitle` 读本地字幕那一支。宿主只管读文件、开播与摆界面。

use std::path::{Path, PathBuf};

use bili_domain::download::{self as rules, EntryFacts};
use bili_domain::playurl::Volume;
use bili_domain::sponsor_block::{SegmentSource, SkipSegment};
use bili_domain::subtitle::SubtitleCue;
use bili_store::download::EntryInfo;
use serde_json::Value;

/// 本地媒体文件（基线 `FileSource`）：`<条目目录>/<type_tag>/` 下，
/// `media_type == 1` 是整段的 `0.mp4`，否则是 `video.m4s` 加（有音轨时）
/// `audio.m4s`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfflineMedia {
    pub video: PathBuf,
    pub audio: Option<PathBuf>,
}

/// 条目的媒体文件。
#[must_use]
pub fn media(entry_dir: &Path, info: &EntryInfo) -> OfflineMedia {
    let dir = entry_dir.join(info.type_tag.as_deref().unwrap_or_default());
    let is_mp4 = info.media_type == 1;
    OfflineMedia {
        video: dir.join(if is_mp4 {
            rules::VIDEO_NAME_TYPE1
        } else {
            rules::VIDEO_NAME_TYPE2
        }),
        audio: (!is_mp4 && info.has_dash_audio).then(|| dir.join(rules::AUDIO_NAME_TYPE2)),
    }
}

/// 离线视频列表的顺序（基线 `LocalIntroController.onInit`）：按离线缓存页的
/// 分组（`DownloadController.seasons`，组与格都按出现顺序），每格里的条目按
/// 排序键排好，依次接起来。返回 `entries` 的下标。
#[must_use]
pub fn playlist(entries: &[EntryFacts<'_>]) -> Vec<usize> {
    let mut out = Vec::with_capacity(entries.len());
    for season in rules::group(entries) {
        for page in season.pages {
            let mut items = page.entries;
            rules::sort_entries(&mut items, entries);
            out.extend(items);
        }
    }
    out
}

/// 播到离结尾这么近（毫秒）就算看完，下次从头播（基线
/// `progress >= entry.totalTimeMilli - 400`）。
const END_SLACK_MS: i64 = 400;

/// 续播位置（基线 `initFileSource` 读 `watchProgress`）：没有记录、或记录
/// 已到结尾时从头播。
#[must_use]
pub fn start_ms(saved: Option<i64>, total_ms: i64) -> u64 {
    match saved {
        Some(p) if p < total_ms - END_SLACK_MS => u64::try_from(p).unwrap_or(0),
        _ => 0,
    }
}

/// 离开 / 换条时要记下的进度（基线 `cacheLocalProgress`）：播完记总时长，
/// 否则记播到的位置；还没播过（基线 `playedTime == null`）不记。
#[must_use]
pub fn progress_to_save(completed: bool, played_ms: Option<u64>, total_ms: i64) -> Option<i64> {
    if completed {
        Some(total_ms)
    } else {
        played_ms.map(|ms| i64::try_from(ms).unwrap_or(i64::MAX))
    }
}

/// 条目里缓存的空降片段与片头片尾（基线 `SegmentItemModel.fromCache` →
/// `toSkipSegment`：起止已是毫秒，不再换算）。整份读不出来时基线返回 null、
/// 不跳过，这里同样给空表。
#[must_use]
pub fn skip_segments(info: &EntryInfo) -> Vec<SkipSegment> {
    let Some(list) = info.segments.as_ref().and_then(Value::as_array) else {
        return Vec::new();
    };
    let pgc_episode =
        info.page_data.is_none() && info.ep.as_ref().is_some_and(|ep| ep.from != "pugv");
    list.iter()
        .map(|v| skip_segment(v, pgc_episode))
        .collect::<Option<Vec<_>>>()
        .unwrap_or_default()
}

fn skip_segment(v: &Value, pgc_episode: bool) -> Option<SkipSegment> {
    let seg = v.get("segment")?.as_array()?;
    let opt_str = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
    let uuid = v.get("UUID")?.as_str()?;
    let category = v.get("category")?.as_str()?;
    // 旧版官方条目不存 UUID、动作、票数或 cid；未知片段映射成 sponsor，
    // 识别来源后仍不跳该段。普通稿件和课程的同名分类不走番剧设置。
    let legacy_pgc = uuid.is_empty()
        && matches!(category, "intro" | "outro" | "sponsor")
        && ["actionType", "votes", "cid"]
            .into_iter()
            .all(|key| v.get(key).is_none_or(Value::is_null));
    let source = if pgc_episode
        && v.get(super::PGC_CLIP_KEY)
            .and_then(Value::as_bool)
            .unwrap_or(legacy_pgc)
    {
        SegmentSource::PgcClip
    } else {
        SegmentSource::SponsorBlock
    };
    Some(SkipSegment {
        source,
        uuid: uuid.to_owned(),
        category: category.to_owned(),
        action_type: opt_str("actionType"),
        start_ms: seg.first()?.as_i64()?,
        end_ms: seg.get(1)?.as_i64()?,
        video_duration_ms: v.get("videoDuration").and_then(Value::as_f64),
        votes: v.get("votes").and_then(Value::as_i64),
        cid: opt_str("cid"),
    })
}

/// 条目里缓存的音量均衡参数（基线 `Volume.fromJson`）。读不出来当没有。
#[must_use]
pub fn volume(info: &EntryInfo) -> Option<Volume> {
    let v = info.volume.as_ref()?;
    let f = |k: &str| v.get(k).and_then(Value::as_f64);
    Some(Volume {
        measured_i: f("measured_i")?,
        measured_lra: f("measured_lra")?,
        measured_tp: f("measured_tp")?,
        measured_threshold: f("measured_threshold")?,
        target_offset: f("target_offset")?,
        target_i: f("target_i")?,
        target_tp: f("target_tp")?,
    })
}

/// 一条本地字幕（基线 `LocalSubtitle`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfflineSubtitle {
    pub lan: String,
    /// 字幕菜单里的名字（基线 `lanDoc`）。
    pub title: String,
    pub path: PathBuf,
}

/// 条目里缓存的字幕（基线 `entry.subtitles`，文件在
/// `<条目目录>/subtitles/<id>.subtitle`）。顺序同 `entry.json`（写入时已排好）。
#[must_use]
pub fn subtitles(entry_dir: &Path, info: &EntryInfo) -> Vec<OfflineSubtitle> {
    let Some(list) = info.subtitles.as_ref().and_then(Value::as_array) else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|v| {
            let lan = v.get("lan")?.as_str()?.to_owned();
            let id = v.get("id").and_then(Value::as_i64);
            let file = id.map_or_else(
                || format!("null{}", rules::SUBTITLE_EXT),
                |id| format!("{id}{}", rules::SUBTITLE_EXT),
            );
            let title = v
                .get("lan_doc")
                .and_then(Value::as_str)
                .map_or_else(|| lan.clone(), str::to_owned);
            Some(OfflineSubtitle {
                lan,
                title,
                path: entry_dir.join(rules::SUBTITLE_DIR).join(file),
            })
        })
        .collect()
}

/// 本地字幕文件（B 站字幕 JSON）→ 条目（#889：字幕自己画，交给
/// `bili_core::subtitle_track::SubtitleTrack`）。
///
/// # Errors
/// 不是合法 JSON、没有 `body` 或某一条缺字段。
pub fn subtitle_cues(raw: &str) -> Result<Vec<SubtitleCue>, String> {
    crate::subtitle::parse_cues(raw)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "字幕文件里没有 body".to_owned())
}

/// 换条的去向（基线 `LocalIntroController.nextPlay` / `prevPlay`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// 播列表里第几条。
    Play(usize),
    /// 只有一条且列表循环：从头再播这一条。
    Replay,
    /// 到头了，不动。
    Stay,
}

/// 下一条：没到末尾就下一条；到末尾时列表循环回到第一条（只有一条时从头
/// 重播），否则不动。
#[must_use]
pub fn next(index: usize, len: usize, list_cycle: bool) -> Step {
    if index + 1 < len {
        Step::Play(index + 1)
    } else if list_cycle && len == 1 {
        Step::Replay
    } else if list_cycle && len > 1 {
        Step::Play(0)
    } else {
        Step::Stay
    }
}

/// 上一条：不是第一条就上一条，否则不动（基线不循环）。
#[must_use]
pub fn prev(index: usize) -> Step {
    index.checked_sub(1).map_or(Step::Stay, Step::Play)
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::json;

    fn entry(v: Value) -> EntryInfo {
        serde_json::from_value(v).expect("entry")
    }

    fn base() -> Value {
        json!({
            "media_type": 2,
            "has_dash_audio": true,
            "is_completed": true,
            "total_bytes": 0,
            "downloaded_bytes": 0,
            "title": "稿件",
            "type_tag": "64",
            "cover": "",
            "prefered_video_quality": 64,
            "quality_pithy_description": "720P",
            "guessed_total_bytes": 0,
            "total_time_milli": 60_000,
            "danmaku_count": 0,
            "time_update_stamp": 0,
            "time_create_stamp": 0,
            "can_play_in_advance": true,
            "interrupt_transform_temp_file": false,
            "avid": 1,
            "bvid": "BV1",
            "page_data": {"cid": 11, "page": 1, "part": "P1", "has_alias": false, "tid": 0, "width": 1920, "height": 1080, "rotate": 0}
        })
    }

    #[test]
    fn media_paths_follow_file_source() {
        let dir = Path::new("/d/1/c_11");
        let dash = media(dir, &entry(base()));
        assert_eq!(dash.video, PathBuf::from("/d/1/c_11/64/video.m4s"));
        assert_eq!(dash.audio, Some(PathBuf::from("/d/1/c_11/64/audio.m4s")));

        let mut v = base();
        v["has_dash_audio"] = json!(false);
        assert_eq!(media(dir, &entry(v)).audio, None);

        let mut v = base();
        v["media_type"] = json!(1);
        let mp4 = media(dir, &entry(v));
        assert_eq!(mp4.video, PathBuf::from("/d/1/c_11/64/0.mp4"));
        assert_eq!(mp4.audio, None);
    }

    #[test]
    fn resume_and_save_progress() {
        assert_eq!(start_ms(None, 60_000), 0);
        assert_eq!(start_ms(Some(10_000), 60_000), 10_000);
        assert_eq!(start_ms(Some(59_600), 60_000), 0);
        assert_eq!(start_ms(Some(59_599), 60_000), 59_599);
        assert_eq!(progress_to_save(true, Some(5), 60_000), Some(60_000));
        assert_eq!(progress_to_save(false, Some(5), 60_000), Some(5));
        assert_eq!(progress_to_save(false, None, 60_000), None);
    }

    #[test]
    fn cached_segments_are_already_millis() {
        let mut v = base();
        v["segments"] = json!([
            {"category": "sponsor", "segment": [1000, 2500], "UUID": "u", "videoDuration": 60000, "votes": 3, "cid": "11"},
            {"category": "intro", "actionType": "skip", "segment": [0, 900], "UUID": ""}
        ]);
        let segs = skip_segments(&entry(v));
        assert_eq!(segs.len(), 2);
        assert_eq!((segs[0].start_ms, segs[0].end_ms), (1000, 2500));
        assert_eq!(segs[0].video_duration_ms, Some(60_000.0));
        assert_eq!(segs[0].cid.as_deref(), Some("11"));
        assert_eq!(segs[1].action_type.as_deref(), Some("skip"));
        assert_eq!(segs[1].source, SegmentSource::SponsorBlock);

        // 有一条坏的：整份当没有（基线 `fromCache` 吞异常返回 null）。
        let mut v = base();
        v["segments"] = json!([{"category": "sponsor", "segment": [1], "UUID": "u"}]);
        assert!(skip_segments(&entry(v)).is_empty());
        assert!(skip_segments(&entry(base())).is_empty());
    }

    #[test]
    fn volume_and_subtitles_from_entry() {
        let mut v = base();
        v["volume"] = json!({
            "measured_i": -20.5, "measured_lra": 5, "measured_tp": -1,
            "measured_threshold": -30, "target_offset": 0, "target_i": -16, "target_tp": -1
        });
        v["subtitles"] = json!([
            {"id": 7, "lan": "zh-CN", "lan_doc": "中文（AI）", "type": 1},
            {"id": null, "lan": "en"}
        ]);
        let e = entry(v);
        let vol = volume(&e).expect("volume");
        assert!((vol.measured_i + 20.5).abs() < f64::EPSILON);
        assert!(volume(&entry(base())).is_none());

        let subs = subtitles(Path::new("/d/1/c_11"), &e);
        assert_eq!(subs.len(), 2);
        assert_eq!(subs[0].title, "中文（AI）");
        assert_eq!(
            subs[0].path,
            PathBuf::from("/d/1/c_11/subtitles/7.subtitle")
        );
        assert_eq!(subs[1].title, "en");
        assert_eq!(
            subs[1].path,
            PathBuf::from("/d/1/c_11/subtitles/null.subtitle")
        );
    }

    #[test]
    #[allow(clippy::float_cmp)]
    fn subtitle_file_to_cues() {
        let cues = subtitle_cues(r#"{"body":[{"from":0,"to":1.5,"content":"你好"}]}"#).unwrap();
        assert_eq!(cues.len(), 1);
        assert_eq!((cues[0].from, cues[0].to), (0.0, 1.5));
        assert_eq!(cues[0].content, "你好");
        assert!(subtitle_cues("{}").is_err(), "没有 body");
        assert!(subtitle_cues("x").is_err());
    }

    #[test]
    fn next_and_prev_follow_local_intro() {
        assert_eq!(next(0, 3, false), Step::Play(1));
        assert_eq!(next(2, 3, false), Step::Stay);
        assert_eq!(next(2, 3, true), Step::Play(0));
        assert_eq!(next(0, 1, true), Step::Replay);
        assert_eq!(next(0, 1, false), Step::Stay);
        assert_eq!(prev(0), Step::Stay);
        assert_eq!(prev(2), Step::Play(1));
    }

    #[test]
    fn playlist_walks_groups_then_sorted_entries() {
        let mut a2 = base();
        a2["page_data"]["page"] = json!(2);
        a2["page_data"]["cid"] = json!(12);
        let a1 = base();
        let mut b = base();
        b["avid"] = json!(2);
        b["page_data"]["cid"] = json!(21);
        let infos = [entry(a2), entry(b), entry(a1)];
        let facts: Vec<_> = infos.iter().map(EntryInfo::facts).collect();
        // 稿件 1 的两 P 按分 P 序排在一起，稿件 2 在后（组按出现顺序）。
        assert_eq!(playlist(&facts), vec![2, 0, 1]);
    }
}
