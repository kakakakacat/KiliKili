//! 离线缓存的任务引擎（基线 `DownloadService` 的排队与下载部分、
//! `DownloadManager`）。
//!
//! 单任务串行：同一时刻只有一条在下（视频一轨，DASH 有音频时再并行一轨）。
//! 宿主调这里的方法（不阻塞，活在 Tokio 运行时上做），收 [`Event`] 之后取
//! [`Engine::snapshot`] 刷界面。
//!
//! 与基线的差异写在各处注释里；汇总：
//! - 416（本地已是全量）直接算这一轨下完，不把 416 的响应体接到文件后面；
//! - 选档按 #586 的降级规则（见 `bili_core::download_plan`）；
//! - 播放信息（字幕、看点，基线 `cachePlayInfo`）与各项「更新」在
//!   [`super::update`]（#645）；
//! - 封面直接下载，不先查图片缓存。

use std::collections::{HashMap, HashSet};
use std::io::Write as _;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bili_core::download_plan;
use bili_core::play_plan::PlayPrefs;
use bili_core::quality::{self, DownloadOptions};
use bili_domain::download as rules;
use bili_domain::download_task::{
    self as task, AfterTrack, DownloadQueue, DownloadStatus, ProgressThrottle, TrackStatus,
};
use bili_domain::download_update::UpdateKind;
use bili_protocol::risk::SystemEntropy;
use bili_store::download::{self as disk, EntryInfo, LocalEntry, MediaInfo};
use futures_util::future::BoxFuture;
use tokio::runtime::Handle;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use super::{TrackFile, apply_plan, apply_play_extras, apply_video_size, entry_cid, track_files};
use crate::http::{RequestContext, TransportConfig};
use crate::request::PlayUrlParams;
use crate::transport_reqwest::ReqwestTransport;

/// 下载流上前后两次收到数据的最长间隔（基线 Dio `receiveTimeout`）。
const RECEIVE_TIMEOUT: Duration = Duration::from_secs(10);

/// 取流要的账号上下文。
#[derive(Debug, Clone)]
pub struct PlayAuth {
    /// 取流槽位的账号（`bili_domain::account` 接口表的 `Accounts.video`）。
    pub ctx: RequestContext,
    pub mixin_key: String,
    /// 取流账号是否已登录（决定 PGC / 试看）。
    pub logged_in: bool,
}

/// 宿主提供的环境：账号与开关。
pub trait Env: Send + Sync + 'static {
    /// 取流的上下文与 WBI 密钥。
    fn play_auth(&self) -> BoxFuture<'static, Result<PlayAuth, String>>;
    /// 取弹幕分段的上下文（App gRPC）。
    fn danmaku_context(&self) -> BoxFuture<'static, Result<RequestContext, String>>;
    /// SponsorBlock 开着时给（上下文, 服务器地址），关着给 `None`。
    fn sponsor_block(&self) -> Option<(RequestContext, String)> {
        self.sponsor_block_enabled()
            .then(|| self.sponsor_block_server())
    }
    /// 空降助手开关（基线 `Pref.enableSponsorBlock`）。
    fn sponsor_block_enabled(&self) -> bool;
    /// SponsorBlock 的（上下文, 服务器地址）。「更新片段」不看开关（同基线）。
    fn sponsor_block_server(&self) -> (RequestContext, String);
    /// Web 接口的上下文与 WBI 密钥（`logged_in` 是那个账号是否已登录）。
    fn web_auth(&self, api: WebApi) -> BoxFuture<'static, Result<PlayAuth, String>>;
    /// 主账号是否已登录（基线 `Accounts.main.isLogin`，决定字幕要不要改问
    /// `DmView`）。
    fn main_logged_in(&self) -> bool;
}

/// [`Env::web_auth`] 问的是哪条接口（各自的账号不同）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebApi {
    /// 播放信息 `/x/player/wbi/v2`：主账号（基线 `RustVideoPage.playInfo`）。
    PlayInfo,
    /// 稿件详情 `/x/web-interface/wbi/view`：按接口表选账号。
    VideoDetail,
}

/// 引擎的设置。
#[derive(Debug, Clone, Default)]
pub struct Config {
    pub transport: TransportConfig,
    /// 编码、CDN 偏好；`audio_quality` 是条目没存音质时用的默认音质。
    pub prefs: PlayPrefs,
    /// 未登录试看 1080P（基线 `Pref.p1080`，默认开）。
    pub p1080: bool,
    /// 下载时顺带缓存播放信息：字幕与看点（基线 `cachePlayInfo`，默认开）。
    pub cache_play_info: bool,
}

/// 引擎通知宿主的事。
#[derive(Debug, Clone)]
pub enum Event {
    /// 队列、状态或进度变了，宿主取 [`Engine::snapshot`] 刷新。
    Changed,
    /// 一条下完了，移进已完成列表（基线 `downloadList.insert(0, entry)`）。
    Completed(Box<LocalEntry>),
}

/// 队列里一条的快照。
#[derive(Debug, Clone, PartialEq)]
pub struct TaskView {
    pub cid: i64,
    pub title: String,
    pub cover: String,
    /// 画质短名（`quality_pithy_description`）。
    pub quality: String,
    pub status: DownloadStatus,
    pub downloaded_bytes: i64,
    pub total_bytes: i64,
    /// 是不是正在处理的那条（基线 `curCid`）。
    pub is_current: bool,
    pub entry: LocalEntry,
}

/// 引擎快照：等待队列（含正在下的），按入队顺序。
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub tasks: Vec<TaskView>,
}

impl Snapshot {
    /// 离线缓存页顶上「正在缓存」那一格画哪条（基线
    /// `waitDownloadQueue.firstWhereOrNull(cid == curCid) ?? firstOrNull`）。
    #[must_use]
    pub fn headline(&self) -> Option<&TaskView> {
        self.tasks
            .iter()
            .find(|t| t.is_current)
            .or_else(|| self.tasks.first())
    }
}

/// [`Engine::add`] 的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddOutcome {
    /// 建好、入队。
    Queued,
    /// 已下过或已在队列里（基线直接返回）。
    Duplicate,
}

struct Task {
    local: LocalEntry,
    status: DownloadStatus,
}

struct Track {
    status: Arc<Mutex<TrackStatus>>,
    cancel: watch::Sender<bool>,
    handle: JoinHandle<()>,
}

#[derive(Default)]
struct State {
    queue: DownloadQueue,
    tasks: HashMap<i64, Task>,
    completed: HashSet<i64>,
    video: Option<Track>,
    audio: Option<Track>,
}

struct Inner {
    rt: Handle,
    config: Mutex<Config>,
    env: Arc<dyn Env>,
    state: Mutex<State>,
    /// 基线 `_downloadLock`：切任务（取消上一条、开始这一条的准备阶段）串行。
    prepare: tokio::sync::Mutex<()>,
    on_event: Box<dyn Fn(Event) + Send + Sync>,
}

/// 任务引擎。克隆共享同一个引擎。
#[derive(Clone)]
pub struct Engine(Arc<Inner>);

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine").finish_non_exhaustive()
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

impl Engine {
    /// `on_event` 在运行时的线程上调，宿主自己切回界面线程。
    pub fn new(
        rt: Handle,
        config: Config,
        env: Arc<dyn Env>,
        on_event: impl Fn(Event) + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(Inner {
            rt,
            config: Mutex::new(config),
            env,
            state: Mutex::new(State::default()),
            prepare: tokio::sync::Mutex::new(()),
            on_event: Box::new(on_event),
        }))
    }

    pub fn set_config(&self, config: Config) {
        *lock(&self.0.config) = config;
    }

    /// 装入扫描结果（基线 `_readDownloadDirectory`）：没下完的进等待队列、
    /// 状态「等待中」，不自动开始；已完成的只记 cid 用来去重。重新扫描（换了
    /// 缓存路径）时先暂停正在下的那条。
    pub fn load(&self, pending: Vec<LocalEntry>, completed: impl IntoIterator<Item = i64>) {
        // 先停掉在下的两轨再换队列：它们的收尾按 cid 找条目，换掉之后找不到，
        // 也就不会改到新队列。
        let tracks = take_tracks(&self.0, false);
        {
            let mut st = lock(&self.0.state);
            st.queue = DownloadQueue::new();
            st.tasks.clear();
            st.completed = completed.into_iter().collect();
            for local in pending {
                let Some(cid) = entry_cid(&local.info) else {
                    continue;
                };
                if st.queue.push(cid) {
                    st.tasks.insert(
                        cid,
                        Task {
                            local,
                            status: DownloadStatus::Wait,
                        },
                    );
                }
            }
        }
        self.0.emit(Event::Changed);
        self.0.rt.spawn(join_tracks(tracks));
    }

    /// 队列快照。
    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        let st = lock(&self.0.state);
        let current = st.queue.current();
        let tasks = st
            .queue
            .waiting()
            .iter()
            .filter_map(|cid| {
                let t = st.tasks.get(cid)?;
                let info = &t.local.info;
                Some(TaskView {
                    cid: *cid,
                    title: info.facts().show_title(),
                    cover: info.cover.clone(),
                    quality: info.quality_pithy_description.clone(),
                    status: t.status,
                    downloaded_bytes: info.downloaded_bytes,
                    total_bytes: info.total_bytes,
                    is_current: current == Some(*cid),
                    entry: t.local.clone(),
                })
            })
            .collect();
        Snapshot { tasks }
    }

    /// 这个 cid 是否已下过或在队列里（下载面板标「已缓存」用）。
    #[must_use]
    pub fn contains(&self, cid: i64) -> bool {
        let st = lock(&self.0.state);
        st.completed.contains(&cid) || st.queue.contains(cid)
    }

    /// 建任务（基线 `_createDownload`）：建目录、写 `entry.json`、入队；当前
    /// 没有在下的就开始这一条。
    ///
    /// # Errors
    /// 条目没有 cid、目录建不出来或写盘失败。
    pub fn add(&self, root: &Path, info: EntryInfo) -> Result<AddOutcome, String> {
        let cid = entry_cid(&info).ok_or_else(|| "条目没有 cid".to_owned())?;
        if self.contains(cid) {
            return Ok(AddOutcome::Duplicate);
        }
        let local = disk::create_entry(root, info).map_err(|e| format!("建缓存条目失败：{e}"))?;
        let start = {
            let mut st = lock(&self.0.state);
            if !st.queue.push(cid) {
                return Ok(AddOutcome::Duplicate);
            }
            st.tasks.insert(
                cid,
                Task {
                    local,
                    status: DownloadStatus::Wait,
                },
            );
            let current = st
                .queue
                .current()
                .and_then(|c| st.tasks.get(&c))
                .map(|t| t.status);
            DownloadQueue::should_start_new(current)
        };
        self.0.emit(Event::Changed);
        if start {
            self.queue_download(cid);
        }
        Ok(AddOutcome::Queued)
    }

    /// 开始下这一条（基线 `queueDownload`）：先暂停正在下的。
    pub fn queue_download(&self, cid: i64) {
        let inner = self.0.clone();
        self.0.rt.spawn(async move { prepare(inner, cid).await });
    }

    /// 点一下队列里的一条（基线 `DetailItem` 的点按）：正在下的暂停（不接着
    /// 下一条），其余的开始下。
    pub fn toggle(&self, cid: i64) {
        let downloading = {
            let st = lock(&self.0.state);
            st.queue.current() == Some(cid)
                && st
                    .tasks
                    .get(&cid)
                    .is_some_and(|t| t.status.is_downloading())
        };
        if downloading {
            self.cancel(false, false);
        } else {
            self.queue_download(cid);
        }
    }

    /// 停下正在下的那条（基线 `cancelDownload`）：`is_delete` 时删掉、清空
    /// 当前；否则写回进度、记「暂停中」。`download_next` 时接着下队首。
    pub fn cancel(&self, is_delete: bool, download_next: bool) {
        let inner = self.0.clone();
        self.0
            .rt
            .spawn(async move { cancel_download(inner, is_delete, download_next).await });
    }

    /// 删队列里的一条（基线 `deleteDownload(removeQueue: true)`）：正在下的
    /// 先取消；再删磁盘上的条目（稿件目录只剩它时连稿件目录一起删）。
    pub fn delete(&self, cid: i64, download_next: bool) {
        let inner = self.0.clone();
        self.0
            .rt
            .spawn(async move { delete_task(&inner, cid, download_next).await });
    }

    /// 正在缓存页多选删除（基线 `DownloadingPage.onRemove`）：逐条删、都不
    /// 接着下；删之前在下（状态正是「正在下载」）、删完没有当前任务了，才接着
    /// 下队首。
    pub fn delete_many(&self, cids: Vec<i64>) {
        let inner = self.0.clone();
        self.0.rt.spawn(async move {
            let was_downloading = {
                let st = lock(&inner.state);
                st.queue
                    .current()
                    .and_then(|c| st.tasks.get(&c))
                    .is_some_and(|t| t.status == DownloadStatus::Downloading)
            };
            for cid in cids {
                delete_task(&inner, cid, false).await;
            }
            if was_downloading && lock(&inner.state).queue.current().is_none() {
                next_download(&inner);
            }
        });
    }

    /// 已完成的条目被删掉之后（宿主调 `bili_store::download::delete_entry` /
    /// `delete_page`），把它们从去重集合里拿掉，之后可以重新下载。
    pub fn forget_completed(&self, cids: impl IntoIterator<Item = i64>) {
        let mut st = lock(&self.0.state);
        for cid in cids {
            st.completed.remove(&cid);
        }
    }

    /// 换了缓存路径、重新读已完成列表之后（基线设置页改路径时只
    /// `initDownloadList`，不动等待队列），换掉去重用的已完成 cid。
    pub fn reset_completed(&self, cids: impl IntoIterator<Item = i64>) {
        lock(&self.0.state).completed = cids.into_iter().collect();
    }

    /// 接着下队首（基线 `nextDownload`）。
    pub fn next(&self) {
        next_download(&self.0);
    }

    /// 缓存面板打开时取一次流（#649）：列出这个视频实际有的档位，按设置里的
    /// 默认画质 / 音质预选。取流参数同建任务后的取流（试看、视频类型按
    /// 取流账号是否登录）。
    ///
    /// # Errors
    /// 账号、签名或取流失败；宿主退回
    /// [`bili_core::quality::fallback_download_options`]（[`Self::fallback_options`]）。
    ///
    /// 番剧 / 课程（#918）传 `ep`：分集 id、季 id 与分集的 `from`（`bangumi` /
    /// `pugv`），取流按建任务后的同一套（[`task::play_video_type`]）。
    pub async fn panel_options(
        &self,
        avid: i64,
        bvid: String,
        cid: i64,
        ep: Option<PanelEp>,
    ) -> Result<DownloadOptions, String> {
        let config = lock(&self.0.config).clone();
        let auth = self.0.env.play_auth().await?;
        let params = PlayUrlParams {
            avid: Some(avid),
            bvid: Some(bvid),
            ep_id: ep.as_ref().map(|e| e.ep_id),
            season_id: ep.as_ref().map(|e| e.season_id),
            cid,
            qn: config.prefs.video_quality.max,
            video_type: task::play_video_type(ep.as_ref().map(|e| e.from.as_str()), auth.logged_in),
            try_look: task::play_try_look(auth.logged_in, config.p1080),
            voice_balance: true,
            language: None,
            fallback: false,
        };
        let transport = ReqwestTransport::new(config.transport.clone());
        let play = crate::client::fetch_play_url_supplemented(
            &transport,
            &auth.ctx,
            &params,
            &mut SystemEntropy,
            &auth.mixin_key,
            now_ms() / 1000,
        )
        .await
        .map_err(|e| e.to_string())?;
        Ok(quality::download_options(
            &play,
            config.prefs.video_quality,
            config.prefs.audio_quality,
        ))
    }

    /// 取流失败时面板的选项：设置页的两张「偏好上限」表。
    #[must_use]
    pub fn fallback_options(&self) -> DownloadOptions {
        let prefs = lock(&self.0.config).prefs.clone();
        quality::fallback_download_options(prefs.video_quality, prefs.audio_quality)
    }

    /// 更新已完成的条目（#645，见 [`super::update::update_batch`]）：在运行时
    /// 上做，做完在运行时线程上调 `done`。数量检查由调用方先做。
    pub fn update(
        &self,
        kind: UpdateKind,
        entries: Vec<LocalEntry>,
        cancel: Arc<AtomicBool>,
        done: impl FnOnce(super::update::BatchOutcome) + Send + 'static,
    ) {
        let inner = self.0.clone();
        self.0.rt.spawn(async move {
            let config = lock(&inner.config).clone();
            let outcome =
                super::update::update_batch(inner.env.as_ref(), &config, kind, entries, &cancel)
                    .await;
            done(outcome);
        });
    }
}

impl Inner {
    fn emit(&self, event: Event) {
        (self.on_event)(event);
    }

    fn set_status(&self, cid: i64, status: DownloadStatus) {
        if let Some(t) = lock(&self.state).tasks.get_mut(&cid) {
            t.status = status;
        }
        self.emit(Event::Changed);
    }

    fn is_current(&self, cid: i64) -> bool {
        lock(&self.state).queue.current() == Some(cid)
    }

    /// 改条目再写回 `entry.json`（基线 `_updateBiliDownloadEntryJson`）。
    fn update_entry(&self, cid: i64, f: impl FnOnce(&mut EntryInfo)) {
        let saved = {
            let mut st = lock(&self.state);
            let Some(t) = st.tasks.get_mut(&cid) else {
                return;
            };
            f(&mut t.local.info);
            (t.local.entry_dir.clone(), t.local.info.clone())
        };
        save_entry(&saved.0, &saved.1);
    }

    fn entry(&self, cid: i64) -> Option<LocalEntry> {
        lock(&self.state).tasks.get(&cid).map(|t| t.local.clone())
    }
}

fn save_entry(dir: &Path, info: &EntryInfo) {
    if let Err(e) = disk::write_entry(dir, info) {
        tracing::warn!("写 entry.json 失败：{e}");
    }
}

fn next_download(inner: &Arc<Inner>) {
    let next = lock(&inner.state).queue.next();
    if let Some(cid) = next {
        let inner = inner.clone();
        inner
            .rt
            .clone()
            .spawn(async move { prepare(inner, cid).await });
    }
}

/// 取消两轨并等它们收完尾（基线 `_downloadManager?.cancel` + `await task`）。
async fn cancel_tracks(inner: &Arc<Inner>, is_delete: bool) {
    join_tracks(take_tracks(inner, is_delete)).await;
}

/// 拿走两轨并发出取消（基线 `cancel` 的同步部分）。
fn take_tracks(inner: &Arc<Inner>, is_delete: bool) -> Vec<Track> {
    let tracks: Vec<Track> = {
        let mut st = lock(&inner.state);
        [st.video.take(), st.audio.take()]
            .into_iter()
            .flatten()
            .collect()
    };
    for t in &tracks {
        {
            let mut s = lock(&t.status);
            *s = s.on_cancel(is_delete);
        }
        let _ = t.cancel.send(true);
    }
    tracks
}

async fn join_tracks(tracks: Vec<Track>) {
    for t in tracks {
        let _ = t.handle.await;
    }
}

async fn delete_task(inner: &Arc<Inner>, cid: i64, download_next: bool) {
    let (is_current, local) = {
        let mut st = lock(&inner.state);
        let is_current = st.queue.current() == Some(cid);
        // 先从队列里拿掉，取消时的收尾就不会再把它记成「暂停中」。
        st.queue.remove(cid);
        (is_current, st.tasks.remove(&cid).map(|t| t.local))
    };
    if is_current {
        cancel_download(inner.clone(), true, download_next).await;
    }
    if let Some(local) = local
        && let Err(e) = disk::delete_entry(&local.page_dir, &local.entry_dir)
    {
        tracing::warn!("删缓存条目失败：{e}");
    }
    inner.emit(Event::Changed);
}

async fn cancel_download(inner: Arc<Inner>, is_delete: bool, download_next: bool) {
    cancel_tracks(&inner, is_delete).await;
    let current = lock(&inner.state).queue.current();
    if is_delete {
        lock(&inner.state).queue.clear_current();
        inner.emit(Event::Changed);
    } else if let Some(cid) = current {
        if let Some(local) = inner.entry(cid) {
            save_entry(&local.entry_dir, &local.info);
        }
        inner.set_status(cid, DownloadStatus::Pause);
    }
    if download_next {
        next_download(&inner);
    }
}

/// 基线 `_prepareDownload`。
async fn prepare(inner: Arc<Inner>, cid: i64) {
    let _guard = inner.prepare.lock().await;
    if !lock(&inner.state).tasks.contains_key(&cid) {
        return;
    }
    cancel_tracks(&inner, false).await;
    {
        let mut st = lock(&inner.state);
        if let Some(prev) = st.queue.current()
            && let Some(t) = st.tasks.get_mut(&prev)
            && t.status.is_downloading()
        {
            t.status = DownloadStatus::Pause;
        }
        st.queue.set_current(cid);
    }
    inner.emit(Event::Changed);
    start(&inner, cid).await;
}

/// 基线 `_startDownload`：弹幕 → 片段 → 取流选档 → 写 `index.json`、封面 →
/// 开两轨。任何一步失败就停在对应的失败状态，不自动接下一条（同基线）。
async fn start(inner: &Arc<Inner>, cid: i64) {
    let Some(local) = inner.entry(cid) else {
        return;
    };
    let config = lock(&inner.config).clone();

    if !download_danmaku(inner, cid, &local, &config).await {
        return;
    }

    if local.info.page_data.is_some()
        && let Some((ctx, base_url)) = inner.env.sponsor_block()
    {
        // 基线不等它（fire-and-forget），有片段才写回。
        let inner2 = inner.clone();
        let transport = ReqwestTransport::new(config.transport.clone());
        let bvid = local.info.bvid.clone();
        inner.rt.spawn(async move {
            if let Ok(segments) =
                crate::sponsor_block::fetch_skip_segments(&transport, &ctx, &base_url, &bvid, cid)
                    .await
                && !segments.is_empty()
            {
                let json = super::segments_json(&segments);
                inner2.update_entry(cid, |e| e.segments = Some(json));
            }
        });
    }

    inner.set_status(cid, DownloadStatus::GetPlayUrl);
    let media = match fetch_media(inner, cid, &local, &config).await {
        Ok(m) => m,
        Err(e) => {
            tracing::warn!("缓存取流失败：{e}");
            inner.set_status(cid, DownloadStatus::FailPlayUrl);
            return;
        }
    };
    let Some(local) = inner.entry(cid) else {
        return;
    };
    let media_dir = local.media_dir();
    if let Err(e) = std::fs::create_dir_all(&media_dir)
        .and_then(|()| disk::write_media_info(&media_dir, &media))
    {
        tracing::warn!("写 index.json 失败：{e}");
        inner.set_status(cid, DownloadStatus::FailPlayUrl);
        return;
    }
    // 基线 `Future.wait([写 index.json, 封面, if (cachePlayInfo) 播放信息])`，
    // 两者的成败都不影响下载。
    let play_info = async {
        if config.cache_play_info {
            match super::update::fetch_play_info(inner.env.as_ref(), &config, &local).await {
                Ok(patch) => {
                    if patch.touches_entry() {
                        inner.update_entry(cid, |e| patch.apply(e));
                    }
                    super::update::spawn_subtitle_files(&config, patch.subtitle_files);
                }
                Err(e) => tracing::warn!("缓存播放信息失败：{e}"),
            }
        }
    };
    tokio::join!(download_cover(&local, &config), play_info);

    if !inner.is_current(cid) {
        return;
    }
    let (video, audio) = track_files(&media_dir, &media);
    let Some(video) = video else {
        inner.set_status(cid, DownloadStatus::FailPlayUrl);
        return;
    };
    inner.update_entry(cid, |e| apply_video_size(e, &media));
    spawn_tracks(inner, cid, video, audio, &config);
}

/// 缓存面板里番剧 / 课程那一集的取流线索（[`Engine::panel_options`]）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanelEp {
    pub ep_id: i64,
    pub season_id: i64,
    /// 分集的 `from`；缺省按 `bangumi`。
    pub from: String,
}

/// 取流、选档，写回条目（基线 `DownloadHttp.getVideoUrl`）。
async fn fetch_media(
    inner: &Arc<Inner>,
    cid: i64,
    local: &LocalEntry,
    config: &Config,
) -> Result<MediaInfo, String> {
    let auth = inner.env.play_auth().await?;
    let info = &local.info;
    let ep = info.ep.as_ref();
    let params = PlayUrlParams {
        avid: Some(info.avid),
        bvid: Some(info.bvid.clone()),
        ep_id: ep.map(|e| e.episode_id),
        // 条目把 season_id 存成字符串，取流要数字（基线 `int.tryParse`）。
        season_id: info.season_id.as_deref().and_then(|s| s.parse().ok()),
        cid,
        qn: info.prefered_video_quality,
        video_type: task::play_video_type(ep.map(|e| e.from.as_str()), auth.logged_in),
        try_look: task::play_try_look(auth.logged_in, config.p1080),
        voice_balance: true,
        language: None,
        fallback: false,
    };
    let transport = ReqwestTransport::new(config.transport.clone());
    let wts = now_ms() / 1000;
    let play = crate::client::fetch_play_url_supplemented(
        &transport,
        &auth.ctx,
        &params,
        &mut SystemEntropy,
        &auth.mixin_key,
        wts,
    )
    .await
    .map_err(|e| e.to_string())?;
    let prefer_audio = info
        .prefered_audio_quality
        .unwrap_or(config.prefs.audio_quality);
    let plan = download_plan::plan(
        &play,
        info.prefered_video_quality,
        prefer_audio,
        &config.prefs,
    )
    .map_err(|e| e.to_string())?;

    let mut media = None;
    inner.update_entry(cid, |e| {
        apply_play_extras(e, &play);
        media = Some(apply_plan(e, &plan));
    });
    inner.emit(Event::Changed);
    media.ok_or_else(|| "条目已被删除".to_owned())
}

/// 基线 `downloadDanmaku`：`danmaku.pb` 不在才取。失败记「获取弹幕失败」并
/// 停下。
async fn download_danmaku(
    inner: &Arc<Inner>,
    cid: i64,
    local: &LocalEntry,
    config: &Config,
) -> bool {
    let file = local.entry_dir.join(rules::DANMAKU_NAME);
    if file.exists() {
        return true;
    }
    inner.set_status(cid, DownloadStatus::GetDanmaku);
    match super::update::fetch_danmaku(inner.env.as_ref(), config, cid, local.info.total_time_milli)
        .await
    {
        Ok(bytes) => match write_file(&file, &bytes) {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!("写弹幕文件失败：{e}");
                inner.set_status(cid, DownloadStatus::FailDanmaku);
                false
            }
        },
        Err(e) => {
            tracing::warn!("缓存弹幕失败：{e}");
            inner.set_status(cid, DownloadStatus::FailDanmaku);
            false
        }
    }
}

/// 基线 `_downloadCover`：已有就不下；失败不影响下载。
async fn download_cover(local: &LocalEntry, config: &Config) {
    let path = local.entry_dir.join(rules::COVER_NAME);
    if path.exists() || local.info.cover.is_empty() {
        return;
    }
    let Ok(client) = crate::transport_reqwest::client(&config.transport) else {
        return;
    };
    let result = async {
        let resp = client
            .get(&local.info.cover)
            .send()
            .await?
            .error_for_status()?;
        resp.bytes().await
    }
    .await;
    match result {
        Ok(bytes) => {
            if let Err(e) = write_file(&path, &bytes) {
                tracing::warn!("写封面失败：{e}");
            }
        }
        Err(e) => tracing::warn!("下封面失败：{e}"),
    }
}

fn write_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, bytes)
}

fn spawn_tracks(
    inner: &Arc<Inner>,
    cid: i64,
    video: TrackFile,
    audio: Option<TrackFile>,
    config: &Config,
) {
    let Ok(client) = crate::transport_reqwest::client(&config.transport) else {
        inner.set_status(cid, DownloadStatus::FailDownload);
        return;
    };
    // 基线 `url.http2https`。
    let https = |f: TrackFile| TrackFile {
        url: task::http_to_https(&f.url),
        path: f.path,
    };
    let video = https(video);
    let audio = audio.map(https);
    let video_status = Arc::new(Mutex::new(TrackStatus::Downloading));
    let audio_status = audio
        .as_ref()
        .map(|_| Arc::new(Mutex::new(TrackStatus::Downloading)));

    let (video_tx, video_rx) = watch::channel(false);
    let handle = {
        let inner = inner.clone();
        let client = client.clone();
        let status = video_status.clone();
        let audio_status = audio_status.clone();
        inner.rt.clone().spawn(async move {
            let progress_inner = inner.clone();
            let result = transfer(client, video, status.clone(), video_rx, move |p, t| {
                on_receive(&progress_inner, cid, p, t);
            })
            .await;
            let video_now = *lock(&status);
            let audio_now = audio_status.as_ref().map(|s| *lock(s));
            let after = task::after_video_done(video_now, audio_now, result.is_err());
            on_track_done(&inner, cid, after, true);
        })
    };
    let video_track = Track {
        status: video_status.clone(),
        cancel: video_tx,
        handle,
    };

    let audio_track = audio.zip(audio_status).map(|(file, status)| {
        let (tx, rx) = watch::channel(false);
        let inner = inner.clone();
        let video_status = video_status.clone();
        let track_status = status.clone();
        let handle = inner.rt.clone().spawn(async move {
            let result = transfer(client, file, track_status.clone(), rx, |_, _| {}).await;
            let audio_now = *lock(&track_status);
            let video_now = *lock(&video_status);
            let after = task::after_audio_done(video_now, audio_now, result.is_err());
            on_track_done(&inner, cid, after, false);
        });
        Track {
            status,
            cancel: tx,
            handle,
        }
    });

    let mut st = lock(&inner.state);
    st.video = Some(video_track);
    st.audio = audio_track;
}

/// 基线 `_onReceive`：第一次报进度（0 字节）时把总字节写进 `entry.json`。
fn on_receive(inner: &Arc<Inner>, cid: i64, progress: i64, total: i64) {
    if progress == 0 && total != 0 {
        inner.update_entry(cid, |e| e.total_bytes = total);
    }
    {
        let mut st = lock(&inner.state);
        if let Some(t) = st.tasks.get_mut(&cid) {
            t.local.info.downloaded_bytes = progress;
            t.status = DownloadStatus::Downloading;
        }
    }
    inner.emit(Event::Changed);
}

/// 一轨结束后的收尾（基线 `_onDone` / `_onAudioDone`）。
fn on_track_done(inner: &Arc<Inner>, cid: i64, after: AfterTrack, is_video: bool) {
    match after {
        AfterTrack::Nothing => {}
        AfterTrack::Status(s) => inner.set_status(cid, s),
        AfterTrack::StatusAndSave(s) => {
            inner.update_entry(cid, |e| e.downloaded_bytes = e.total_bytes);
            inner.set_status(cid, s);
        }
        AfterTrack::Complete => {
            if is_video {
                // 基线 `_onDone` 先把状态记成「下载完成」再收尾。
                inner.set_status(cid, DownloadStatus::Completed);
            }
            complete(inner, cid);
        }
    }
}

/// 基线 `_completeDownload`。
fn complete(inner: &Arc<Inner>, cid: i64) {
    let done = {
        let mut st = lock(&inner.state);
        if st.queue.current() != Some(cid) {
            return;
        }
        st.queue.complete_current();
        st.completed.insert(cid);
        st.video = None;
        st.audio = None;
        st.tasks.remove(&cid).map(|mut t| {
            t.local.info.downloaded_bytes = t.local.info.total_bytes;
            t.local.info.is_completed = true;
            t.local
        })
    };
    if let Some(local) = done {
        save_entry(&local.entry_dir, &local.info);
        inner.emit(Event::Completed(Box::new(local)));
    }
    inner.emit(Event::Changed);
    next_download(inner);
}

/// 下一个文件（基线 `DownloadManager._start`，地址已由调用方改成 https）：本地已有的字节接着下。
async fn transfer(
    client: reqwest::Client,
    file: TrackFile,
    status: Arc<Mutex<TrackStatus>>,
    mut cancel: watch::Receiver<bool>,
    mut on_progress: impl FnMut(i64, i64) + Send,
) -> Result<(), String> {
    let path = file.path;
    let fail = |during_request: bool, e: String| {
        let delete = {
            let mut s = lock(&status);
            let (next, delete) = s.on_error(during_request);
            *s = next;
            delete
        };
        if delete {
            let _ = std::fs::remove_file(&path);
        }
        Err(e)
    };

    let mut received: u64 = std::fs::metadata(&path).map_or(0, |m| m.len());
    let sink = (|| {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(received > 0)
            .truncate(received == 0)
            .open(&path)
    })();
    let mut sink = match sink {
        Ok(f) => std::io::BufWriter::new(f),
        Err(e) => return fail(true, format!("打开文件失败：{e}")),
    };

    let request = client
        .get(&file.url)
        .header(reqwest::header::RANGE, task::range_header(received))
        .header(reqwest::header::REFERER, task::DOWNLOAD_REFERER)
        .header(reqwest::header::USER_AGENT, task::DOWNLOAD_USER_AGENT)
        .send();
    let mut response = tokio::select! {
        _ = cancel.changed() => return fail(true, "已取消".to_owned()),
        r = tokio::time::timeout(RECEIVE_TIMEOUT, request) => match r {
            Ok(Ok(resp)) => resp,
            Ok(Err(e)) => return fail(true, format!("请求失败：{e}")),
            Err(_) => return fail(true, "请求超时".to_owned()),
        },
    };
    let code = response.status().as_u16();
    if !task::accepts_status(code) {
        return fail(true, format!("HTTP {code}"));
    }
    if code == 416 {
        // 本地已是全量（与基线不同：不把 416 的响应体接到文件后面）。
        drop(sink);
        *lock(&status) = TrackStatus::Completed;
        return Ok(());
    }
    let total = task::total_bytes(response.content_length(), received);
    if received == 0 {
        on_progress(0, total);
    }

    let mut throttle = ProgressThrottle::default();
    loop {
        let chunk = tokio::select! {
            _ = cancel.changed() => return fail(false, "已取消".to_owned()),
            r = tokio::time::timeout(RECEIVE_TIMEOUT, response.chunk()) => match r {
                Ok(Ok(c)) => c,
                Ok(Err(e)) => return fail(false, format!("下载中断：{e}")),
                Err(_) => return fail(false, "接收超时".to_owned()),
            },
        };
        let Some(chunk) = chunk else {
            break;
        };
        if let Err(e) = sink.write_all(&chunk) {
            return fail(false, format!("写文件失败：{e}"));
        }
        received += chunk.len() as u64;
        if throttle.should_report(now_ms()) {
            on_progress(i64::try_from(received).unwrap_or(i64::MAX), total);
        }
    }
    if let Err(e) = sink.flush() {
        return fail(false, format!("写文件失败：{e}"));
    }
    *lock(&status) = TrackStatus::Completed;
    Ok(())
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct NoEnv;

    impl Env for NoEnv {
        fn play_auth(&self) -> BoxFuture<'static, Result<PlayAuth, String>> {
            Box::pin(async { Err("测试里不取流".to_owned()) })
        }
        fn danmaku_context(&self) -> BoxFuture<'static, Result<RequestContext, String>> {
            Box::pin(async { Err("测试里不取弹幕".to_owned()) })
        }
        fn sponsor_block_enabled(&self) -> bool {
            false
        }
        fn sponsor_block_server(&self) -> (RequestContext, String) {
            (crate::defaults::anonymous_context(), String::new())
        }
        fn web_auth(&self, _api: WebApi) -> BoxFuture<'static, Result<PlayAuth, String>> {
            Box::pin(async { Err("测试里不请求".to_owned()) })
        }
        fn main_logged_in(&self) -> bool {
            false
        }
    }

    fn temp_root(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("kk-download-engine-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn seed(cid: i64) -> EntryInfo {
        super::super::ugc_entry(
            super::super::UgcSeed {
                cid,
                page: 1,
                from: None,
                part: None,
                vid: None,
                duration_secs: 60,
                title: "t".to_owned(),
                cover: String::new(),
                avid: 7,
                bvid: "BV1xx411c7mD".to_owned(),
                danmaku_count: 0,
                owner_id: None,
                owner_name: None,
                season_info: None,
            },
            super::super::QualityChoice {
                video: 80,
                audio: None,
            },
            1,
        )
    }

    async fn settle(engine: &Engine, want: impl Fn(&Snapshot) -> bool) -> Snapshot {
        for _ in 0..200 {
            let snap = engine.snapshot();
            if want(&snap) {
                return snap;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        engine.snapshot()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn add_dedupes_and_stops_at_danmaku_failure() {
        let root = temp_root("add");
        let events = Arc::new(AtomicUsize::new(0));
        let counter = events.clone();
        let engine = Engine::new(
            Handle::current(),
            Config::default(),
            Arc::new(NoEnv),
            move |_| {
                counter.fetch_add(1, Ordering::SeqCst);
            },
        );
        engine.load(Vec::new(), [5]);
        assert_eq!(engine.add(&root, seed(5)), Ok(AddOutcome::Duplicate));
        assert_eq!(engine.add(&root, seed(1)), Ok(AddOutcome::Queued));
        assert_eq!(engine.add(&root, seed(1)), Ok(AddOutcome::Duplicate));
        assert!(root.join("7/c_1/entry.json").is_file());

        // 取弹幕失败：停在「获取弹幕失败」，不自动接下一条。
        let snap = settle(&engine, |s| {
            s.tasks
                .first()
                .is_some_and(|t| t.status == DownloadStatus::FailDanmaku)
        })
        .await;
        assert_eq!(snap.tasks.len(), 1);
        assert!(snap.tasks[0].is_current);
        assert_eq!(snap.tasks[0].status, DownloadStatus::FailDanmaku);

        // 第二条入队时当前那条不在下：直接开始第二条（同样卡在弹幕）。
        assert_eq!(engine.add(&root, seed(2)), Ok(AddOutcome::Queued));
        let snap = settle(&engine, |s| {
            s.tasks
                .iter()
                .any(|t| t.cid == 2 && t.is_current && t.status == DownloadStatus::FailDanmaku)
        })
        .await;
        assert!(snap.tasks.iter().any(|t| t.cid == 2 && t.is_current));

        // 删掉当前那条：目录一并删掉；稿件目录里还有别的条目时只删条目目录。
        engine.delete(2, false);
        // 出队先于删目录（同一个任务里），两样都等到。
        let gone = root.join("7/c_2");
        let snap = settle(&engine, |s| s.tasks.len() == 1 && !gone.exists()).await;
        assert_eq!(snap.tasks.len(), 1);
        // 目录在后台任务里删，快照先变、目录后删：等目录真的没了再断言。
        for _ in 0..200 {
            if !root.join("7/c_2").exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(!root.join("7/c_2").exists());
        assert!(root.join("7/c_1/entry.json").is_file());
        assert!(events.load(Ordering::SeqCst) > 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn delete_many_removes_all_and_headline_falls_back() {
        let root = temp_root("delete-many");
        let engine = Engine::new(
            Handle::current(),
            Config::default(),
            Arc::new(NoEnv),
            |_| {},
        );
        engine.load(Vec::new(), []);
        assert!(engine.snapshot().headline().is_none());
        // 逐条加、等它卡在弹幕失败（前一条不在下，新加的那条直接开始）。
        for cid in [1, 2, 3] {
            assert_eq!(engine.add(&root, seed(cid)), Ok(AddOutcome::Queued));
            settle(&engine, |s| {
                s.tasks.iter().any(|t| {
                    t.cid == cid && t.is_current && t.status == DownloadStatus::FailDanmaku
                })
            })
            .await;
        }
        // 顶上那格画当前那条，不是队首。
        assert_eq!(engine.snapshot().headline().map(|t| t.cid), Some(3));

        engine.delete_many(vec![1, 3]);
        let gone = [root.join("7/c_1"), root.join("7/c_3")];
        let snap = settle(&engine, |s| {
            s.tasks.len() == 1 && gone.iter().all(|d| !d.exists())
        })
        .await;
        assert_eq!(snap.tasks.len(), 1);
        // 删前不在「正在下载」：不接着下，剩下那条没有当前，顶上退回队首。
        assert!(!snap.tasks[0].is_current);
        assert_eq!(snap.headline().map(|t| t.cid), Some(2));
        assert!(root.join("7/c_2/entry.json").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 一个只认 `Range: bytes=N-` 的本地 HTTP 服务：206 时 `body` 从第 N
    /// 字节起给；其他状态码不带体。
    async fn serve(body: &'static [u8], status: u16) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("监听");
        let addr = listener.local_addr().expect("地址");
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = vec![0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
                let from: usize = req
                    .split("range: bytes=")
                    .nth(1)
                    .and_then(|r| r.split('-').next())
                    .and_then(|n| n.trim().parse().ok())
                    .unwrap_or(0);
                let out = if status == 206 {
                    let part = &body[from.min(body.len())..];
                    let mut out = format!(
                        "HTTP/1.1 206 Partial Content\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                        part.len()
                    )
                    .into_bytes();
                    out.extend_from_slice(part);
                    out
                } else {
                    format!("HTTP/1.1 {status} X\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
                        .into_bytes()
                };
                let _ = sock.write_all(&out).await;
            }
        });
        format!("http://{addr}/f")
    }

    async fn run_transfer(
        url: String,
        path: PathBuf,
    ) -> (Result<(), String>, TrackStatus, Vec<(i64, i64)>) {
        let status = Arc::new(Mutex::new(TrackStatus::Downloading));
        let (_tx, rx) = watch::channel(false);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        let result = transfer(
            reqwest::Client::new(),
            TrackFile { url, path },
            status.clone(),
            rx,
            move |p, t| lock(&sink).push((p, t)),
        )
        .await;
        let end = *lock(&status);
        let seen = lock(&seen).clone();
        (result, end, seen)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn transfer_resumes_and_fails_like_download_manager() {
        let root = temp_root("transfer");
        std::fs::create_dir_all(&root).expect("建目录");
        let body: &'static [u8] = b"0123456789abcdef";

        // 从零开始：先报 (0, 总数)，下完是全量。
        let path = root.join("fresh.m4s");
        let (r, end, seen) = run_transfer(serve(body, 206).await, path.clone()).await;
        assert!(r.is_ok());
        assert_eq!(end, TrackStatus::Completed);
        assert_eq!(seen.first(), Some(&(0, 16)));
        assert_eq!(std::fs::read(&path).expect("读"), body);

        // 本地已有前 6 字节：从第 6 字节接着要，不再报 0。
        let path = root.join("resume.m4s");
        std::fs::write(&path, &body[..6]).expect("写前半");
        let (r, end, seen) = run_transfer(serve(body, 206).await, path.clone()).await;
        assert!(r.is_ok());
        assert_eq!(end, TrackStatus::Completed);
        assert!(seen.iter().all(|(p, t)| *p > 0 && *t == 16));
        assert_eq!(std::fs::read(&path).expect("读"), body);

        // 416：本地已是全量，算下完、文件不动。
        let (r, end, _) = run_transfer(serve(body, 416).await, path.clone()).await;
        assert!(r.is_ok());
        assert_eq!(end, TrackStatus::Completed);
        assert_eq!(std::fs::read(&path).expect("读"), body);

        // 请求阶段失败（403）：记失败并删掉本地文件。
        let (r, end, _) = run_transfer(serve(body, 403).await, path.clone()).await;
        assert!(r.is_err());
        assert_eq!(end, TrackStatus::FailDownload);
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
