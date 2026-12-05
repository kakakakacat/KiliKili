//! 离线缓存的磁盘格式与目录读写（#643，EPIC #357 模块 11）。
//!
//! 格式沿用 Flutter 0.1.0（其本身沿用官方客户端 / bilimiao）：
//!
//! ```text
//! <下载根目录>/
//!   <avid>/c_<cid>/            普通稿件：一个分 P 一个条目目录
//!   s_<season_id>/<ep_id>/     番剧 / 课程：一集一个条目目录
//!     entry.json               条目描述（[`EntryInfo`]）
//!     cover.jpg / danmaku.pb / subtitles/
//!     <type_tag>/index.json    媒体描述（[`MediaInfo`]）
//!     <type_tag>/video.m4s、audio.m4s（DASH）或 0.mp4
//! ```
//!
//! 照抄的基线：`lib/models_new/download/*.dart`（字段、必填与可空、写出时哪些
//! 键省略、哪些写 `null`），`DownloadService` 的 `_readDownloadList` /
//! `_readDownloadDirectory` / `_createDownload` / `deleteDownload` /
//! `deletePage`。规则（分组、排序、搜索、目录命名、缓存路径取舍）在
//! `bili_domain::download`，这里只管文件。
//!
//! 与基线不同、但读写兼容的地方：
//! - **整份原子落盘**：先写同目录临时文件再改名（基线直接覆盖写，断电会留下
//!   半个 `entry.json`，下次启动这一条就丢了）。
//! - **认不得的键原样保留**：官方客户端写的 `entry.json` 带不少基线不读的键，
//!   基线重写时会丢掉，这里经 [`EntryInfo::extra`] 写回去。
//! - **读坏不阻塞**：基线 release 下也是跳过坏条目；这里额外把跳过的路径与
//!   原因交给宿主打日志。

use std::io::Write as _;
use std::path::{Path, PathBuf};

use bili_domain::download::{
    self as rules, EntryFacts, EpFacts, PageFacts, RootChoice, SeasonFacts,
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

/// `entry.json`（基线 `BiliDownloadEntryInfo`）。字段顺序即写出顺序，与基线
/// `toJson` 一致。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntryInfo {
    pub media_type: i64,
    pub has_dash_audio: bool,
    pub is_completed: bool,
    pub total_bytes: i64,
    pub downloaded_bytes: i64,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_tag: Option<String>,
    pub cover: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_quality: Option<i64>,
    pub prefered_video_quality: i64,
    /// 缓存时选的音质；`None` 跟随设置里的默认音质。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefered_audio_quality: Option<i64>,
    pub quality_pithy_description: String,
    pub guessed_total_bytes: i64,
    pub total_time_milli: i64,
    pub danmaku_count: i64,
    pub time_update_stamp: i64,
    pub time_create_stamp: i64,
    pub can_play_in_advance: bool,
    pub interrupt_transform_temp_file: bool,
    pub avid: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spid: Option<i64>,
    pub bvid: String,
    /// 基线没有值时也写 `null`。
    #[serde(default)]
    pub owner_id: Option<i64>,
    #[serde(default)]
    pub owner_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_data: Option<PageInfo>,
    /// 官方客户端写数字，基线写字符串，读时都认。
    #[serde(
        default,
        deserialize_with = "int_or_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub season_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ep: Option<EpInfo>,
    /// 空降片段、字幕、看点、音量均衡：原样读写（不认识的键也保留）；写入
    /// 时的形状由 `bili_api::download`（`segments_json` / `volume_json`）与
    /// `bili_api::download::update`（`subtitles_json` / `view_points_json`）
    /// 照基线 `toJson` 拼。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub segments: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub season_info: Option<SeasonInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitles: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view_points: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<Value>,
    /// 上面没列的键（官方客户端的 `quality_superscript`、`cache_version_code`
    /// 等），原样写回。
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// `entry.json` 的 `page_data`（基线 `PageInfo`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageInfo {
    pub cid: i64,
    pub page: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vid: Option<String>,
    pub has_alias: bool,
    pub tid: i64,
    pub width: i64,
    pub height: i64,
    pub rotate: i64,
    #[serde(default)]
    pub download_title: Option<String>,
    #[serde(default)]
    pub download_subtitle: Option<String>,
}

impl PageInfo {
    /// 竖屏视频（基线 `isVertical`：`rotate == 1` 时宽高对调着看）。
    #[must_use]
    pub const fn is_vertical(&self) -> bool {
        if self.rotate == 1 {
            self.width > self.height
        } else {
            self.height > self.width
        }
    }
}

/// `entry.json` 的 `source`（番剧，基线 `SourceInfo`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceInfo {
    pub av_id: i64,
    pub cid: i64,
}

/// `entry.json` 的 `ep`（番剧 / 课程，基线 `EpInfo`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpInfo {
    pub av_id: i64,
    pub page: i64,
    pub danmaku: i64,
    pub cover: String,
    pub episode_id: i64,
    pub index: String,
    pub index_title: String,
    #[serde(default)]
    pub show_title: Option<String>,
    /// `bangumi` / `pugv` 等。
    pub from: String,
    pub season_type: i64,
    pub width: i64,
    pub height: i64,
    pub rotate: i64,
    pub link: String,
    pub bvid: String,
    pub sort_index: i64,
}

/// `entry.json` 的 `season_info`（稿件所属合集，基线 `SeasonInfo`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeasonInfo {
    pub index: i64,
    pub id: i64,
    pub title: String,
    pub cover: String,
    pub mid: i64,
    pub uname: String,
}

impl EntryInfo {
    /// 规则要用的字段（`bili_domain::download`）。
    #[must_use]
    pub fn facts(&self) -> EntryFacts<'_> {
        EntryFacts {
            avid: self.avid,
            season_id: self.season_id.as_deref(),
            title: &self.title,
            owner_name: self.owner_name.as_deref(),
            source_cid: self.source.map(|s| s.cid),
            page: self.page_data.as_ref().map(|p| PageFacts {
                cid: p.cid,
                page: p.page,
                part: p.part.as_deref(),
            }),
            ep: self.ep.as_ref().map(|e| EpFacts {
                episode_id: e.episode_id,
                sort_index: e.sort_index,
                index: &e.index,
                index_title: &e.index_title,
                show_title: e.show_title.as_deref(),
            }),
            season: self.season_info.as_ref().map(|s| SeasonFacts {
                id: s.id,
                index: s.index,
            }),
            time_update_stamp: self.time_update_stamp,
        }
    }
}

fn int_or_string<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum IntOrString {
        Int(i64),
        Str(String),
    }
    Ok(Option::<IntOrString>::deserialize(d)?.map(|v| match v {
        IntOrString::Int(i) => i.to_string(),
        IntOrString::Str(s) => s,
    }))
}

fn null_as_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// `<type_tag>/index.json`（基线 `BiliDownloadMediaInfo`）。哪一种看条目的
/// `media_type`：1 是 [`MediaInfo::Type1`]，2 是 [`MediaInfo::Type2`]。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum MediaInfo {
    Type1(Type1),
    Type2(Type2),
}

impl MediaInfo {
    /// 下载 / 播放时带的请求头（基线 `httpHeader`：非空才带）。
    #[must_use]
    pub fn http_headers(&self) -> Vec<(&'static str, &str)> {
        let (referer, ua) = match self {
            Self::Type1(t) => (t.referer.as_deref(), t.user_agent.as_deref()),
            Self::Type2(t) => (t.referer.as_deref(), t.user_agent.as_deref()),
        };
        let mut out = Vec::new();
        if let Some(r) = referer.filter(|s| !s.is_empty()) {
            out.push(("referer", r));
        }
        if let Some(u) = ua.filter(|s| !s.is_empty()) {
            out.push(("user-agent", u));
        }
        out
    }
}

/// 整段 mp4（基线 `Type1`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Type1 {
    pub available_period_milli: i64,
    pub description: String,
    pub format: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    pub intact: bool,
    pub is_downloaded: bool,
    pub is_resolved: bool,
    pub marlin_token: String,
    pub need_login: bool,
    pub need_vip: bool,
    pub parse_timestamp_milli: i64,
    pub player_codec_config_list: Vec<Type1PlayerCodecConfig>,
    pub player_error: i64,
    pub quality: i64,
    pub segment_list: Vec<Type1Segment>,
    pub time_length: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_tag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub referer: Option<String>,
    pub video_codec_id: i64,
    pub video_project: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Type1PlayerCodecConfig {
    pub player: String,
    pub use_ijk_media_codec: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Type1Segment {
    pub backup_urls: Vec<String>,
    pub bytes: i64,
    pub duration: i64,
    pub md5: String,
    pub meta_url: String,
    pub order: i64,
    pub url: String,
}

/// DASH（基线 `Type2`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Type2 {
    pub duration: i64,
    pub video: Vec<Type2File>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<Vec<Type2File>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub referer: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Type2File {
    pub id: i64,
    pub base_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_url: Option<Vec<String>>,
    pub bandwidth: i64,
    pub codecid: i64,
    pub size: i64,
    pub md5: String,
    pub no_rexcode: bool,
    /// 基线缺省或 `null` 时取空串。
    #[serde(default, deserialize_with = "null_as_default")]
    pub frame_rate: String,
    pub width: i64,
    pub height: i64,
    pub dash_drm_type: i64,
}

/// 读 `entry.json` / `index.json` 失败的原因。
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("读文件失败：{0}")]
    Io(#[from] std::io::Error),
    #[error("格式不对：{0}")]
    Format(#[from] serde_json::Error),
    #[error("不认识的 media_type：{0}")]
    UnknownMediaType(i64),
}

/// 一个条目和它在磁盘上的位置（基线 `pageDirPath` / `entryDirPath`）。
#[derive(Debug, Clone, PartialEq)]
pub struct LocalEntry {
    pub info: EntryInfo,
    /// 稿件 / 番剧那一级目录（`<avid>` 或 `s_<season_id>`）。
    pub page_dir: PathBuf,
    /// 条目目录（`c_<cid>` 或 `<ep_id>`）。
    pub entry_dir: PathBuf,
}

impl LocalEntry {
    /// 媒体文件所在目录 `<条目目录>/<type_tag>`。
    #[must_use]
    pub fn media_dir(&self) -> PathBuf {
        self.entry_dir
            .join(self.info.type_tag.as_deref().unwrap_or_default())
    }
}

/// 扫描下载根目录的结果。
#[derive(Debug, Default)]
pub struct ScanResult {
    /// 已完成的，按更新时间从新到旧（离线缓存页的列表）。
    pub completed: Vec<LocalEntry>,
    /// 没下完的，保持目录列举顺序（「正在缓存」的队列，任务引擎随 #644）。
    pub pending: Vec<LocalEntry>,
    /// 读不出来、被跳过的 `entry.json`。
    pub skipped: Vec<(PathBuf, String)>,
}

/// 读一个条目目录下的 `entry.json`。
///
/// # Errors
/// 文件读不出来或格式不对（缺基线必填的键、类型不对）。
pub fn read_entry(entry_dir: &Path) -> Result<EntryInfo, ReadError> {
    let bytes = std::fs::read(entry_dir.join(rules::ENTRY_FILE))?;
    Ok(serde_json::from_slice(&bytes)?)
}

/// 整份原子写 `entry.json`（基线 `_updateBiliDownloadEntryJson`）。
///
/// # Errors
/// 目录建不出来或写盘失败。
pub fn write_entry(entry_dir: &Path, info: &EntryInfo) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(info).map_err(std::io::Error::other)?;
    write_atomic(&entry_dir.join(rules::ENTRY_FILE), &bytes)
}

/// 读 `<条目目录>/<type_tag>/index.json`。
///
/// # Errors
/// 文件读不出来、格式不对，或 `media_type` 不是 1 / 2。
pub fn read_media_info(media_dir: &Path, media_type: i64) -> Result<MediaInfo, ReadError> {
    let bytes = std::fs::read(media_dir.join(rules::INDEX_FILE))?;
    match media_type {
        1 => Ok(MediaInfo::Type1(serde_json::from_slice(&bytes)?)),
        2 => Ok(MediaInfo::Type2(serde_json::from_slice(&bytes)?)),
        other => Err(ReadError::UnknownMediaType(other)),
    }
}

/// 整份原子写 `index.json`。
///
/// # Errors
/// 目录建不出来或写盘失败。
pub fn write_media_info(media_dir: &Path, info: &MediaInfo) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(info).map_err(std::io::Error::other)?;
    write_atomic(&media_dir.join(rules::INDEX_FILE), &bytes)
}

/// 扫描下载根目录（基线 `_readDownloadList`）：根目录不存在先建；每个子目录
/// 是一个稿件 / 番剧，其下每个带 `entry.json` 的子目录是一个条目。
///
/// # Errors
/// 根目录建不出来或列不出来。单个条目的问题只进 [`ScanResult::skipped`]。
pub fn scan(root: &Path) -> std::io::Result<ScanResult> {
    std::fs::create_dir_all(root)?;
    let mut out = ScanResult::default();
    for page_dir in sub_dirs(root)? {
        // 基线对单个目录的列举失败没有处理（会让整次扫描失败）；这里跳过它。
        let Ok(entry_dirs) = sub_dirs(&page_dir) else {
            continue;
        };
        for entry_dir in entry_dirs {
            if !entry_dir.join(rules::ENTRY_FILE).is_file() {
                continue;
            }
            match read_entry(&entry_dir) {
                Ok(info) => {
                    let entry = LocalEntry {
                        info,
                        page_dir: page_dir.clone(),
                        entry_dir,
                    };
                    if entry.info.is_completed {
                        out.completed.push(entry);
                    } else {
                        out.pending.push(entry);
                    }
                }
                Err(e) => out.skipped.push((entry_dir, e.to_string())),
            }
        }
    }
    let facts: Vec<_> = out.completed.iter().map(|e| e.info.facts()).collect();
    let order = rules::order_by_update(&facts);
    let mut slots: Vec<Option<LocalEntry>> = out.completed.drain(..).map(Some).collect();
    out.completed = order.into_iter().filter_map(|i| slots[i].take()).collect();
    Ok(out)
}

/// 子目录（跟随符号链接，同基线 `Directory.list` 的默认）。
fn sub_dirs(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for item in std::fs::read_dir(dir)? {
        let path = item?.path();
        if path.is_dir() {
            out.push(path);
        }
    }
    Ok(out)
}

/// 新条目的目录：`<根>/<稿件或番剧>/<分 P 或单集>`（规则见
/// `EntryFacts::dir_names`）。既没有分 P 也没有单集信息时 `None`。
#[must_use]
pub fn entry_dir_for(root: &Path, info: &EntryInfo) -> Option<(PathBuf, PathBuf)> {
    let (page, entry) = info.facts().dir_names()?;
    let page_dir = root.join(page);
    let entry_dir = page_dir.join(entry);
    Some((page_dir, entry_dir))
}

/// 新建一个条目：建目录、写 `entry.json`（基线 `_createDownload` 的落盘部分）。
///
/// # Errors
/// 条目既没有分 P 也没有单集信息（[`std::io::ErrorKind::InvalidInput`]），
/// 或建目录 / 写盘失败。
pub fn create_entry(root: &Path, info: EntryInfo) -> std::io::Result<LocalEntry> {
    let (page_dir, entry_dir) = entry_dir_for(root, &info).ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "条目既没有分 P 也没有单集信息",
        )
    })?;
    std::fs::create_dir_all(&entry_dir)?;
    write_entry(&entry_dir, &info)?;
    Ok(LocalEntry {
        info,
        page_dir,
        entry_dir,
    })
}

/// 删一个条目（基线 `deleteDownload` 的落盘部分）：稿件目录下只剩不到两项时
/// 连稿件目录一起删，否则只删条目目录。目录已经不在算成功。
///
/// # Errors
/// 删除失败（基线吞掉这类错误，宿主可只打日志）。
pub fn delete_entry(page_dir: &Path, entry_dir: &Path) -> std::io::Result<()> {
    if !page_dir.is_dir() {
        return Ok(());
    }
    let children = std::fs::read_dir(page_dir)?.take(2).count();
    if children < 2 {
        remove_dir(page_dir)
    } else {
        remove_dir(entry_dir)
    }
}

/// 删整组（基线 `deletePage`）：整个稿件 / 番剧目录。目录已经不在算成功。
///
/// # Errors
/// 删除失败。
pub fn delete_page(page_dir: &Path) -> std::io::Result<()> {
    remove_dir(page_dir)
}

fn remove_dir(dir: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// 定下来的下载根目录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedRoot {
    pub path: PathBuf,
    /// 用户设的路径建不出来，已退回默认目录；宿主应删掉「缓存路径」这项设置
    /// （基线 `GStorage.setting.delete(downloadPath)`），并打这行原因。
    pub rejected_custom: Option<String>,
}

/// 按「缓存路径」设置定下载根目录（基线 `_initDownPath`）：桌面上设了路径就
/// 用它（不存在先建，建不出来退回默认）；否则用宿主按平台给的默认目录。
/// 默认目录这里不建，[`scan`] 时再建（同基线）。
#[must_use]
pub fn resolve_root(desktop: bool, custom: Option<&str>, default_root: &Path) -> ResolvedRoot {
    match rules::root_choice(desktop, custom) {
        RootChoice::Custom(path) => match std::fs::create_dir_all(path) {
            Ok(()) => ResolvedRoot {
                path: PathBuf::from(path),
                rejected_custom: None,
            },
            Err(e) => ResolvedRoot {
                path: default_root.to_path_buf(),
                rejected_custom: Some(format!("{path}：{e}")),
            },
        },
        RootChoice::Default => ResolvedRoot {
            path: default_root.to_path_buf(),
            rejected_custom: None,
        },
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let name = path
        .file_name()
        .map_or_else(|| "download".into(), |n| n.to_string_lossy().into_owned());
    let tmp = path.with_file_name(format!("{name}.tmp"));
    let mut file = std::fs::File::create(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("kk-download-test-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/download");

    fn fixture(name: &str) -> String {
        std::fs::read_to_string(Path::new(FIXTURES).join(name)).unwrap()
    }

    fn copy_entry(root: &Path, fixture_name: &str, page: &str, entry: &str) -> PathBuf {
        let dir = root.join(page).join(entry);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(rules::ENTRY_FILE), fixture(fixture_name)).unwrap();
        dir
    }

    #[test]
    fn flutter_entries_round_trip_byte_for_byte() {
        // 基线 `jsonEncode(entry.toJson())` 写出的样子：紧凑、键序同字段序。
        for name in ["entry_ugc.json", "entry_pgc.json"] {
            let text = fixture(name);
            let info: EntryInfo = serde_json::from_str(&text).unwrap();
            assert_eq!(
                serde_json::to_string(&info).unwrap(),
                text.trim_end(),
                "{name}"
            );
        }
    }

    #[test]
    fn official_client_entry_keeps_unknown_keys_and_numeric_season_id() {
        let text = fixture("entry_official.json");
        let info: EntryInfo = serde_json::from_str(&text).unwrap();
        assert_eq!(info.season_id.as_deref(), Some("12345"));
        assert!(info.extra.contains_key("quality_superscript"));
        let back: Value = serde_json::to_value(&info).unwrap();
        assert_eq!(back["quality_superscript"], "高帧率");
        assert_eq!(back["season_id"], "12345");
    }

    #[test]
    fn missing_required_key_is_an_error() {
        let mut v: Value = serde_json::from_str(&fixture("entry_ugc.json")).unwrap();
        v.as_object_mut().unwrap().remove("avid");
        assert!(serde_json::from_value::<EntryInfo>(v).is_err());
    }

    #[test]
    fn media_info_round_trip() {
        let dir = TempDir::new("media");
        std::fs::write(dir.0.join(rules::INDEX_FILE), fixture("index_type2.json")).unwrap();
        let info = read_media_info(&dir.0, 2).unwrap();
        let MediaInfo::Type2(t) = &info else {
            panic!("应为 Type2");
        };
        assert_eq!(t.video[0].frame_rate, "", "null 的帧率取空串");
        assert_eq!(t.audio.as_ref().map(Vec::len), Some(1));
        assert_eq!(
            info.http_headers(),
            vec![("referer", "https://www.bilibili.com")]
        );
        write_media_info(&dir.0, &info).unwrap();
        assert_eq!(read_media_info(&dir.0, 2).unwrap(), info);
        assert!(matches!(
            read_media_info(&dir.0, 3),
            Err(ReadError::UnknownMediaType(3))
        ));
        assert!(read_media_info(&dir.0, 1).is_err());
    }

    #[test]
    fn scan_reads_a_flutter_layout() {
        let dir = TempDir::new("scan");
        let root = dir.0.join("download");
        copy_entry(&root, "entry_ugc.json", "170001", "c_2790001");
        copy_entry(&root, "entry_pgc.json", "s_33001", "330001");
        let pending = copy_entry(&root, "entry_ugc.json", "170002", "c_2790002");
        let mut v: Value = serde_json::from_str(&fixture("entry_ugc.json")).unwrap();
        v["is_completed"] = Value::Bool(false);
        std::fs::write(pending.join(rules::ENTRY_FILE), v.to_string()).unwrap();
        let broken = root.join("170003").join("c_1");
        std::fs::create_dir_all(&broken).unwrap();
        std::fs::write(broken.join(rules::ENTRY_FILE), "{").unwrap();
        // 没有 entry.json 的目录与根目录下的散文件都不算。
        std::fs::create_dir_all(root.join("170004").join("c_2")).unwrap();
        std::fs::write(root.join("stray.txt"), "x").unwrap();

        let out = scan(&root).unwrap();
        let titles: Vec<_> = out
            .completed
            .iter()
            .map(|e| e.info.facts().show_title())
            .collect();
        // pgc 的 time_update_stamp 更新，排前面。
        assert_eq!(titles, vec!["第1话 测试", "分P一"]);
        assert_eq!(out.completed[1].page_dir, root.join("170001"));
        assert_eq!(
            out.completed[1].entry_dir,
            root.join("170001").join("c_2790001")
        );
        assert_eq!(out.pending.len(), 1);
        assert_eq!(out.skipped.len(), 1);
        assert_eq!(out.skipped[0].0, broken);
    }

    #[test]
    fn scan_creates_a_missing_root() {
        let dir = TempDir::new("missing-root");
        let root = dir.0.join("a").join("download");
        let out = scan(&root).unwrap();
        assert!(root.is_dir());
        assert!(out.completed.is_empty());
    }

    #[test]
    fn create_write_and_delete() {
        let dir = TempDir::new("create");
        let root = dir.0.clone();
        let info: EntryInfo = serde_json::from_str(&fixture("entry_ugc.json")).unwrap();
        let a = create_entry(&root, info.clone()).unwrap();
        assert_eq!(a.entry_dir, root.join("170001").join("c_2790001"));
        assert_eq!(a.media_dir(), a.entry_dir.join("80"));
        let mut second = info.clone();
        second.page_data.as_mut().unwrap().cid = 2_790_002;
        let b = create_entry(&root, second).unwrap();

        let mut updated = a.info.clone();
        updated.downloaded_bytes = 42;
        write_entry(&a.entry_dir, &updated).unwrap();
        assert_eq!(read_entry(&a.entry_dir).unwrap(), updated);
        assert!(!a.entry_dir.join("entry.json.tmp").exists());

        // 稿件目录下还有别的条目：只删这一条。
        delete_entry(&a.page_dir, &a.entry_dir).unwrap();
        assert!(!a.entry_dir.exists());
        assert!(a.page_dir.is_dir());
        // 最后一条：连稿件目录一起删。
        delete_entry(&b.page_dir, &b.entry_dir).unwrap();
        assert!(!b.page_dir.exists());
        // 已经不在也算成功。
        delete_entry(&b.page_dir, &b.entry_dir).unwrap();
        delete_page(&b.page_dir).unwrap();

        let mut bare = info;
        bare.page_data = None;
        assert!(create_entry(&root, bare).is_err());
    }

    #[test]
    fn delete_page_removes_the_whole_group() {
        let dir = TempDir::new("delete-page");
        let e = copy_entry(&dir.0, "entry_pgc.json", "s_33001", "330001");
        copy_entry(&dir.0, "entry_pgc.json", "s_33001", "330002");
        delete_page(e.parent().unwrap()).unwrap();
        assert!(!dir.0.join("s_33001").exists());
    }

    #[test]
    fn resolve_root_falls_back_when_custom_cannot_be_created() {
        let dir = TempDir::new("root");
        let default = dir.0.join("default");
        let custom = dir.0.join("custom");
        let r = resolve_root(true, custom.to_str(), &default);
        assert_eq!(r.path, custom);
        assert!(r.rejected_custom.is_none());
        assert!(custom.is_dir());

        // 一个普通文件下面建不出目录。
        let file = dir.0.join("file");
        std::fs::write(&file, "x").unwrap();
        let bad = file.join("sub");
        let r = resolve_root(true, bad.to_str(), &default);
        assert_eq!(r.path, default);
        assert!(r.rejected_custom.is_some());

        let r = resolve_root(false, custom.to_str(), &default);
        assert_eq!(r.path, default, "移动端不认设置");
    }
}
