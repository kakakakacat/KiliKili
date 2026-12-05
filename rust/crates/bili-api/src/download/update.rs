//! 离线缓存的附属资源与「更新」操作（#645）：更新弹幕 / 片段 / 合集信息 /
//! 音量均衡 / 字幕与分段信息，单条与批量；下载时 `cachePlayInfo` 开着顺带
//! 缓存的播放信息（字幕文件、看点）也走这里。
//!
//! 分流、数量上限、并发、结论与字幕规则在 `bili_domain::download_update`；
//! 这里只发请求、拼 `entry.json` 的形状、落盘。
//!
//! 基线：`lib/services/download/download_service.dart` 的
//! `downloadDanmaku(isUpdate: true)`、`update*`、`_downloadSubtitle`，
//! `lib/pages/download/download_action_mixin.dart`。
//!
//! 与基线的差异：
//! - 批量更新的「取消」只在一块（10 条）做完之后生效，与基线一致；但基线
//!   取消后还会清掉多选，那是界面的事，宿主自己做。
//! - 字幕文件基线不等它下完（`Future.wait` 没有 `await`），这里同样在后台
//!   下、不影响更新结论。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use bili_domain::download as rules;
use bili_domain::download_task::http_to_https;
use bili_domain::download_update::{
    self as upd, LocalSubtitle, SubtitleSource, UpdateKind, UpdateRoute, UpdateSummary,
};
use bili_domain::playurl::PlayUrl;
use bili_domain::video::VideoType;
use bili_domain::video_page::ViewPoint;
use bili_protocol::risk::SystemEntropy;
use bili_store::download::{self as disk, EntryInfo, LocalEntry, SeasonInfo};
use serde_json::{Map, Value, json};

use super::engine::{Config, Env, WebApi};
use super::{entry_cid, segments_json, volume_json};
use crate::request::PlayUrlParams;
use crate::transport_reqwest::ReqwestTransport;
use crate::video_page::{PlayInfoTarget, VideoRef};

/// 下字幕文件时带的头（基线 `Constants.baseHeaders`，不带账号）。
const SUBTITLE_HEADERS: [(&str, &str); 3] = [
    ("env", "prod"),
    ("app-key", "android64"),
    ("x-bili-aurora-zone", "sh001"),
];

/// 一个要下的字幕文件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtitleFile {
    pub url: String,
    pub path: PathBuf,
}

/// 一次更新要写回的东西。`None` 的项不动。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Patch {
    pub segments: Option<Value>,
    pub volume: Option<Value>,
    /// 外层 `Some` 表示要写合集信息（内层 `None` 是基线 `seasonInfo()` 拼不
    /// 出来时写回的空值）。
    pub season_info: Option<Option<SeasonInfo>>,
    pub view_points: Option<Value>,
    pub subtitles: Option<Value>,
    /// 写回条目之后在后台下的字幕文件。
    pub subtitle_files: Vec<SubtitleFile>,
    /// 新的 `danmaku.pb`。
    pub danmaku: Option<Vec<u8>>,
}

impl Patch {
    /// 要不要改 `entry.json`。
    #[must_use]
    pub fn touches_entry(&self) -> bool {
        self.segments.is_some()
            || self.volume.is_some()
            || self.season_info.is_some()
            || self.view_points.is_some()
            || self.subtitles.is_some()
    }

    /// 写进条目（内存里的）。
    pub fn apply(&self, info: &mut EntryInfo) {
        if let Some(v) = &self.segments {
            info.segments = Some(v.clone());
        }
        if let Some(v) = &self.volume {
            info.volume = Some(v.clone());
        }
        if let Some(v) = &self.season_info {
            info.season_info.clone_from(v);
        }
        if let Some(v) = &self.view_points {
            info.view_points = Some(v.clone());
        }
        if let Some(v) = &self.subtitles {
            info.subtitles = Some(v.clone());
        }
    }
}

/// 看点写进 `entry.json` 的形状（基线 `ViewPoint.toJson`：五个键都写，
/// 空值写 `null`）。
#[must_use]
pub fn view_points_json(points: &[ViewPoint]) -> Value {
    Value::Array(
        points
            .iter()
            .map(|p| {
                json!({
                    "type": p.kind,
                    "from": p.from,
                    "to": p.to,
                    "content": p.content,
                    "imgUrl": p.img_url,
                })
            })
            .collect(),
    )
}

/// 字幕写进 `entry.json` 的形状（基线 `Subtitle.toJson`：`type`、`lan_doc`
/// 空时省略，`id` 空时写 `null`；不写地址，本地按 id 找文件）。
#[must_use]
pub fn subtitles_json(subtitles: &[LocalSubtitle]) -> Value {
    Value::Array(
        subtitles
            .iter()
            .map(|s| {
                let mut m = Map::new();
                m.insert("id".into(), json!(s.id));
                m.insert("lan".into(), json!(s.lan));
                if let Some(t) = s.kind {
                    m.insert("type".into(), json!(t));
                }
                if let Some(d) = &s.lan_doc {
                    m.insert("lan_doc".into(), json!(d));
                }
                Value::Object(m)
            })
            .collect(),
    )
}

/// 本地字幕文件的路径（基线 `Subtitle.toPath`）。
#[must_use]
pub fn subtitle_path(entry_dir: &Path, sub: &LocalSubtitle) -> PathBuf {
    entry_dir.join(rules::SUBTITLE_DIR).join(sub.file_name())
}

/// 稿件详情拼出的合集信息（基线 `VideoDetailData.seasonInfo`：合集的 id /
/// 标题 / 封面与 UP 的 mid / 名字缺一个就是空值）。
fn season_info(detail: &bili_domain::video::VideoDetail, index: i64) -> Option<SeasonInfo> {
    let season = detail.ugc_season.as_ref()?;
    let owner = detail.owner.as_ref()?;
    Some(SeasonInfo {
        index,
        id: season.id?,
        title: season.title.clone()?,
        cover: season.cover.clone()?,
        mid: owner.mid?,
        uname: owner.name.clone()?,
    })
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// 重取弹幕（基线 `downloadDanmaku` 的取数部分）：第 1 段先取，其余每批
/// 并发 4 段，按顺序拼成一个 `DmSegMobileReply`。
///
/// # Errors
/// 时长换算不出分段、任何一段失败。
pub async fn fetch_danmaku(
    env: &dyn Env,
    config: &Config,
    cid: i64,
    total_time_milli: i64,
) -> Result<Vec<u8>, String> {
    use bili_domain::download_task as task;
    let segments = task::danmaku_segments(total_time_milli)
        .ok_or_else(|| format!("弹幕分段数不对：时长 {total_time_milli}"))?;
    let ctx = env.danmaku_context().await?;
    let transport = ReqwestTransport::new(config.transport.clone());
    let first = crate::grpc_danmaku::fetch_segment(&transport, &ctx, cid, 1, 1)
        .await
        .map_err(|e| e.to_string())?;
    let mut rest = Vec::new();
    for (from, to) in task::danmaku_batches(segments) {
        let batch = futures_util::future::join_all(
            (from..=to).map(|i| crate::grpc_danmaku::fetch_segment(&transport, &ctx, cid, i, 1)),
        )
        .await;
        for r in batch {
            rest.push(r.map_err(|e| e.to_string())?);
        }
    }
    crate::danmaku::merge_segments(&first, &rest).map_err(|e| e.to_string())
}

/// 取流（更新片段 / 音量均衡用，基线 `RustPlayUrl.fetch(tryLook: false,
/// voiceBalance: true)`）。
async fn fetch_play_url(
    env: &dyn Env,
    config: &Config,
    info: &EntryInfo,
    cid: i64,
    video_type: VideoType,
) -> Result<PlayUrl, String> {
    let auth = env.play_auth().await?;
    let ep = info.ep.as_ref();
    let params = PlayUrlParams {
        avid: Some(info.avid),
        bvid: Some(info.bvid.clone()),
        ep_id: ep.map(|e| e.episode_id),
        season_id: info.season_id.as_deref().and_then(|s| s.parse().ok()),
        cid,
        qn: info.prefered_video_quality,
        video_type,
        try_look: false,
        voice_balance: true,
        language: None,
        fallback: false,
    };
    let transport = ReqwestTransport::new(config.transport.clone());
    crate::client::fetch_play_url_supplemented(
        &transport,
        &auth.ctx,
        &params,
        &mut SystemEntropy,
        &auth.mixin_key,
        now_secs(),
    )
    .await
    .map_err(|e| e.to_string())
}

/// 播放信息：看点与字幕（基线 `updatePlayInfo`）。PGC 条目什么都不做。
///
/// # Errors
/// 取播放信息失败（`DmView` 那一路失败只当没有字幕，同基线 `dataOrNull`）。
pub async fn fetch_play_info(
    env: &dyn Env,
    config: &Config,
    local: &LocalEntry,
) -> Result<Patch, String> {
    let info = &local.info;
    let Some(page) = info.page_data.as_ref() else {
        return Ok(Patch::default());
    };
    let auth = env.web_auth(WebApi::PlayInfo).await?;
    let transport = ReqwestTransport::new(config.transport.clone());
    let target = PlayInfoTarget {
        video: VideoRef {
            aid: None,
            bvid: Some(info.bvid.clone()),
        },
        cid: page.cid,
        season_id: None,
        ep_id: None,
    };
    let play = crate::video_page::fetch_play_info(
        &transport,
        &auth.ctx,
        &target,
        &auth.mixin_key,
        now_secs(),
    )
    .await
    .map_err(|e| e.to_string())?;

    let mut patch = Patch::default();
    if let Some(points) = play.view_points.as_deref()
        && !points.is_empty()
    {
        patch.view_points = Some(view_points_json(points));
    }

    let subtitles = match upd::subtitle_source(play.subtitles.is_some(), env.main_logged_in()) {
        SubtitleSource::PlayInfo => {
            let mut list: Vec<LocalSubtitle> = play
                .subtitles
                .as_deref()
                .unwrap_or_default()
                .iter()
                .map(|s| {
                    LocalSubtitle::from_play_info(
                        s.id,
                        s.lan.as_deref(),
                        s.lan_doc.as_deref(),
                        s.subtitle_url.as_deref(),
                        s.kind,
                    )
                })
                .collect();
            upd::sort_subtitles(&mut list);
            list
        }
        SubtitleSource::DmView => match env.danmaku_context().await {
            Ok(ctx) => crate::grpc_danmaku::fetch_subtitles(&transport, &ctx, info.avid, page.cid)
                .await
                .map(|list| list.iter().map(LocalSubtitle::from_dm_view).collect())
                .unwrap_or_default(),
            Err(_) => Vec::new(),
        },
        SubtitleSource::None => Vec::new(),
    };
    if !subtitles.is_empty() {
        patch.subtitles = Some(subtitles_json(&subtitles));
        patch.subtitle_files = subtitles
            .iter()
            .filter_map(|s| {
                Some(SubtitleFile {
                    url: http_to_https(s.url.as_deref()?),
                    path: subtitle_path(&local.entry_dir, s),
                })
            })
            .collect();
    }
    Ok(patch)
}

/// 按路线取要写回的东西。`Err` 即这一条更新失败。
async fn fetch_patch(
    env: &dyn Env,
    config: &Config,
    route: UpdateRoute,
    local: &LocalEntry,
) -> Result<Patch, String> {
    let info = &local.info;
    let cid = entry_cid(info).ok_or_else(|| "条目没有 cid".to_owned())?;
    match route {
        UpdateRoute::Nothing => Ok(Patch::default()),
        UpdateRoute::Fail => Err("条目缺少番剧信息".to_owned()),
        UpdateRoute::Danmaku => Ok(Patch {
            danmaku: Some(fetch_danmaku(env, config, cid, info.total_time_milli).await?),
            ..Patch::default()
        }),
        UpdateRoute::SponsorBlock => {
            // 基线更新时不看空降助手开关，直接问服务器；404（没有片段）也
            // 算失败。
            let (ctx, base_url) = env.sponsor_block_server();
            let transport = ReqwestTransport::new(config.transport.clone());
            let segments = crate::sponsor_block::fetch_skip_segments(
                &transport, &ctx, &base_url, &info.bvid, cid,
            )
            .await
            .map_err(|e| e.to_string())?;
            Ok(Patch {
                segments: (!segments.is_empty()).then(|| segments_json(&segments)),
                ..Patch::default()
            })
        }
        UpdateRoute::UgcVolume => {
            let play = fetch_play_url(env, config, info, cid, VideoType::Ugc).await?;
            Ok(Patch {
                volume: play.volume.as_ref().map(volume_json),
                ..Patch::default()
            })
        }
        UpdateRoute::PgcPlayUrl(video_type) => {
            let play = fetch_play_url(env, config, info, cid, video_type).await?;
            let segments = bili_core::playback::pgc_clip_segments(
                play.clip_info_list.as_deref().unwrap_or_default(),
                play.time_length,
            );
            Ok(Patch {
                segments: (!segments.is_empty()).then(|| segments_json(&segments)),
                volume: play.volume.as_ref().map(volume_json),
                ..Patch::default()
            })
        }
        UpdateRoute::SeasonInfo => {
            let auth = env.web_auth(WebApi::VideoDetail).await?;
            let transport = ReqwestTransport::new(config.transport.clone());
            let detail = crate::client::fetch_video_detail(
                &transport,
                &auth.ctx,
                &info.bvid,
                &auth.mixin_key,
                now_secs(),
            )
            .await
            .map_err(|e| e.to_string())?;
            let Some(season) = detail.ugc_season.as_ref() else {
                return Ok(Patch::default());
            };
            match upd::season_index(season, &info.bvid) {
                Ok(Some(index)) => Ok(Patch {
                    season_info: Some(season_info(&detail, index)),
                    ..Patch::default()
                }),
                Ok(None) => Ok(Patch::default()),
                Err(()) => Err("合集的小节或分集为空".to_owned()),
            }
        }
        UpdateRoute::PlayInfo => fetch_play_info(env, config, local).await,
    }
}

/// 在后台下字幕文件（基线 `_downloadSubtitle`：状态码不是 200 就不写，
/// 失败不提示）。要在 Tokio 运行时里调。
pub fn spawn_subtitle_files(config: &Config, files: Vec<SubtitleFile>) {
    if files.is_empty() {
        return;
    }
    let Ok(client) = crate::transport_reqwest::client(&config.transport) else {
        return;
    };
    for file in files {
        let client = client.clone();
        tokio::spawn(async move {
            let mut req = client.get(&file.url);
            for (k, v) in SUBTITLE_HEADERS {
                req = req.header(k, v);
            }
            let result = async {
                let resp = req.send().await?;
                if resp.status() != reqwest::StatusCode::OK {
                    return Ok(None);
                }
                resp.bytes().await.map(Some)
            }
            .await;
            match result {
                Ok(Some(bytes)) => {
                    if let Err(e) = write_file(&file.path, &bytes) {
                        tracing::warn!("写字幕文件失败：{e}");
                    }
                }
                Ok(None) => {}
                Err(e) => tracing::warn!("下字幕失败：{e}"),
            }
        });
    }
}

fn write_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, bytes)
}

/// 把取到的东西落盘：弹幕文件、`entry.json`（有改动时）、字幕文件（后台）。
/// 写盘失败算这一条失败（基线写盘抛异常同样不算成功）。
fn commit(config: &Config, local: &mut LocalEntry, patch: Patch) -> bool {
    if let Some(bytes) = &patch.danmaku
        && let Err(e) = write_file(&local.entry_dir.join(rules::DANMAKU_NAME), bytes)
    {
        tracing::warn!("写弹幕文件失败：{e}");
        return false;
    }
    if patch.touches_entry() {
        patch.apply(&mut local.info);
        if let Err(e) = disk::write_entry(&local.entry_dir, &local.info) {
            tracing::warn!("写 entry.json 失败：{e}");
            return false;
        }
    }
    spawn_subtitle_files(config, patch.subtitle_files);
    true
}

/// 更新一条（基线各 `update*`）。成功时 `local` 已是写回后的条目。要在
/// Tokio 运行时里调。
pub async fn update_one(
    env: &dyn Env,
    config: &Config,
    kind: UpdateKind,
    local: &mut LocalEntry,
) -> bool {
    let route = kind.route(
        local.info.page_data.is_some(),
        local.info.ep.as_ref().map(|e| e.from.as_str()),
    );
    match fetch_patch(env, config, route, local).await {
        Ok(patch) => commit(config, local, patch),
        Err(e) => {
            tracing::warn!("缓存条目更新（{}）失败：{e}", kind.key());
            false
        }
    }
}

/// 批量更新的结果。
#[derive(Debug, Clone)]
pub struct BatchOutcome {
    pub summary: UpdateSummary,
    /// 传进来的条目，做过的已写回（取消后没做的原样）。
    pub entries: Vec<LocalEntry>,
}

/// 批量更新（基线 `onUpdate` / `updatePage`）：每块
/// [`upd::UPDATE_CONCURRENCY`] 条并发，块与块之间串行；有一条失败结论就是
/// 失败，但其余照做；`cancel` 置位后做完当前这块就停。
///
/// 数量检查（[`upd::check_count`]）由调用方先做：超过上限要提示，是界面
/// 的事。
pub async fn update_batch(
    env: &dyn Env,
    config: &Config,
    kind: UpdateKind,
    mut entries: Vec<LocalEntry>,
    cancel: &AtomicBool,
) -> BatchOutcome {
    let mut all_ok = true;
    let mut cancelled = false;
    for chunk in entries.chunks_mut(upd::UPDATE_CONCURRENCY) {
        let results = futures_util::future::join_all(
            chunk
                .iter_mut()
                .map(|local| update_one(env, config, kind, local)),
        )
        .await;
        if results.iter().any(|ok| !ok) {
            all_ok = false;
        }
        if cancel.load(Ordering::Relaxed) {
            cancelled = true;
            break;
        }
    }
    BatchOutcome {
        summary: upd::summarize(cancelled, all_ok),
        entries,
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn view_points_keep_null_keys() {
        let v = view_points_json(&[ViewPoint {
            kind: Some(2),
            from: Some(0),
            to: Some(30),
            content: Some("开头".to_owned()),
            img_url: None,
        }]);
        assert_eq!(
            v,
            json!([{"type": 2, "from": 0, "to": 30, "content": "开头", "imgUrl": null}])
        );
    }

    #[test]
    fn subtitles_like_to_json() {
        let ai = LocalSubtitle::from_play_info(
            Some(7),
            Some("ai-zh"),
            Some("中文"),
            Some("//sub.example.invalid/7.json"),
            Some(1),
        );
        let bare = LocalSubtitle {
            id: None,
            lan: "en".to_owned(),
            lan_doc: None,
            kind: None,
            is_ai: false,
            url: None,
        };
        assert_eq!(
            subtitles_json(&[ai.clone(), bare]),
            json!([
                {"id": 7, "lan": "ai-zh", "type": 1, "lan_doc": "中文（AI）"},
                {"id": null, "lan": "en"}
            ])
        );
        assert_eq!(
            subtitle_path(Path::new("/d/42/c_1"), &ai),
            PathBuf::from("/d/42/c_1/subtitles/7.subtitle")
        );
    }

    #[test]
    fn patch_applies_only_present_fields() {
        let mut info: EntryInfo = serde_json::from_value(json!({
            "media_type": 2, "has_dash_audio": false, "is_completed": true,
            "total_bytes": 0, "downloaded_bytes": 0, "title": "t", "cover": "",
            "prefered_video_quality": 80, "quality_pithy_description": "",
            "guessed_total_bytes": 0, "total_time_milli": 0, "danmaku_count": 0,
            "time_update_stamp": 0, "time_create_stamp": 0,
            "can_play_in_advance": true, "interrupt_transform_temp_file": false,
            "avid": 1, "bvid": "BV1",
            "volume": {"target_i": -14.0},
            "season_info": {"index": 0, "id": 1, "title": "", "cover": "", "mid": 1, "uname": ""}
        }))
        .expect("条目");
        let empty = Patch::default();
        assert!(!empty.touches_entry());
        empty.apply(&mut info);
        assert!(info.volume.is_some());
        assert!(info.season_info.is_some());

        let p = Patch {
            segments: Some(json!([])),
            season_info: Some(None),
            ..Patch::default()
        };
        assert!(p.touches_entry());
        p.apply(&mut info);
        assert_eq!(info.segments, Some(json!([])));
        assert!(info.season_info.is_none());
        assert!(info.volume.is_some());
    }
}
