//! 离线缓存任务引擎的规则（#644，EPIC #357 模块 11）：状态、排队、取流参数、
//! 断点续传与「一轨下完之后条目进到什么状态」。
//!
//! 照抄的基线：`v0.1.0:lib/services/download/download_service.dart`（排队、开始 /
//! 完成 / 取消 / 删除）、`v0.1.0:lib/services/download/download_manager.dart`（单个
//! 文件的 Range 下载）、`v0.1.0:lib/http/download.dart`（取流参数、请求头）、
//! `v0.1.0:lib/models_new/download/bili_download_entry_info.dart` 的
//! `DownloadStatus`。
//!
//! 本模块不做 I/O：网络与落盘在 `bili_api::download`，条目格式在
//! `bili_store::download`，目录与列表规则在 [`crate::download`]。

use crate::video::VideoType;

/// 下载与离线播放时带的 referer（基线 `DownloadHttp.referer`），也写进
/// `index.json`。
pub const DOWNLOAD_REFERER: &str = "https://www.bilibili.com/";
/// 下载与离线播放时带的 UA（基线 `DownloadHttp.userAgent`），也写进
/// `index.json`。
pub const DOWNLOAD_USER_AGENT: &str = "Bilibili Freedoooooom/MarkII";

/// 弹幕一个分段的长度（毫秒，基线 `DmUtils.segLength`）。
pub const DANMAKU_SEGMENT_MS: i64 = 6 * 60 * 1000;
/// 下载弹幕时同时请求的分段数（基线 `_maxDanmakuConcurrency`）。
pub const DANMAKU_CONCURRENCY: usize = 4;

/// 条目的状态（基线 `DownloadStatus`，顺序与基线一致）。只在内存里，不落盘。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DownloadStatus {
    Downloading,
    AudioDownloading,
    GetDanmaku,
    GetPlayUrl,
    Completed,
    FailDownload,
    FailDownloadAudio,
    FailDanmaku,
    FailPlayUrl,
    Pause,
    Wait,
}

impl DownloadStatus {
    /// 界面上显示的文案（基线 `message`）。
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::Downloading => "正在下载",
            Self::AudioDownloading => "正在下载音频",
            Self::GetDanmaku => "获取弹幕",
            Self::GetPlayUrl => "获取播放地址",
            Self::Completed => "下载完成",
            Self::FailDownload => "下载失败",
            Self::FailDownloadAudio => "音频下载失败",
            Self::FailDanmaku => "获取弹幕失败",
            Self::FailPlayUrl => "获取播放地址失败",
            Self::Pause => "暂停中",
            Self::Wait => "等待中",
        }
    }

    /// 基线 `isDownloading`：前四个（下载中、下音频、取弹幕、取地址）。
    #[must_use]
    pub const fn is_downloading(self) -> bool {
        matches!(
            self,
            Self::Downloading | Self::AudioDownloading | Self::GetDanmaku | Self::GetPlayUrl
        )
    }

    /// 失败类状态（界面标红、点一下重试）。
    #[must_use]
    pub const fn is_failed(self) -> bool {
        matches!(
            self,
            Self::FailDownload | Self::FailDownloadAudio | Self::FailDanmaku | Self::FailPlayUrl
        )
    }
}

/// 取流的视频类型（基线 `DownloadHttp.getVideoUrl` 的 `videoType`）：课程走
/// PUGV；有单集信息且取流账号已登录走 PGC；其余（含未登录的番剧）按 UGC 取。
#[must_use]
pub fn play_video_type(ep_from: Option<&str>, logged_in: bool) -> VideoType {
    match ep_from {
        Some("pugv") => VideoType::Pugv,
        Some(_) if logged_in => VideoType::Pgc,
        _ => VideoType::Ugc,
    }
}

/// 未登录试看 1080P（基线 `tryLook: !isLogin && Pref.p1080`）。
#[must_use]
pub const fn play_try_look(logged_in: bool, p1080: bool) -> bool {
    !logged_in && p1080
}

/// 弹幕要取几个分段（基线 `(totalTimeMilli / segLength).ceil()`）。时长不是
/// 正数时 `None`（基线抛 `StateError`，条目进「获取弹幕失败」）。
#[must_use]
pub const fn danmaku_segments(total_time_milli: i64) -> Option<i64> {
    if total_time_milli <= 0 {
        return None;
    }
    Some((total_time_milli + DANMAKU_SEGMENT_MS - 1) / DANMAKU_SEGMENT_MS)
}

/// 第 1 段之后按 [`DANMAKU_CONCURRENCY`] 一批去取：返回每批的 `[起, 止]`
/// （分段号从 1 起，含两端）。
#[must_use]
pub fn danmaku_batches(segments: i64) -> Vec<(i64, i64)> {
    let step = DANMAKU_CONCURRENCY as i64;
    let mut out = Vec::new();
    let mut start = 2;
    while start <= segments {
        out.push((start, (start + step - 1).min(segments)));
        start += step;
    }
    out
}

/// 地址里开头的 `http:` 或 `//` 换成 `https://`（基线 `http2https`）。
#[must_use]
pub fn http_to_https(url: &str) -> String {
    let lower = url.get(..5).map(str::to_ascii_lowercase);
    if lower.as_deref() == Some("http:") {
        let rest = &url[5..];
        let rest = rest.strip_prefix("//").unwrap_or(rest);
        return format!("https://{rest}");
    }
    if let Some(rest) = url.strip_prefix("//") {
        return format!("https://{rest}");
    }
    url.to_owned()
}

/// 断点续传的请求头：本地已有多少字节就从哪里接着要（基线总是带，0 也带）。
#[must_use]
pub fn range_header(received: u64) -> String {
    format!("bytes={received}-")
}

/// 下载请求认哪些状态码（基线 `validateStatus`）：2xx 与 416（本地文件已经
/// 是全量，服务端说「范围不满足」）。
#[must_use]
pub const fn accepts_status(status: u16) -> bool {
    status == 416 || (status >= 200 && status < 300)
}

/// 总字节数 = 这次响应的长度 + 本地已有的（基线 `contentLength + received`；
/// 长度未知时 Dio 给 -1，照抄）。
#[must_use]
pub fn total_bytes(content_length: Option<u64>, received: u64) -> i64 {
    let len = content_length.map_or(-1, |l| i64::try_from(l).unwrap_or(i64::MAX));
    len.saturating_add(i64::try_from(received).unwrap_or(i64::MAX))
}

/// 进度回调的节流：同一秒内只报一次（基线按 `now ~/ 1000` 比较）。
#[derive(Debug, Default, Clone, Copy)]
pub struct ProgressThrottle {
    last_second: Option<i64>,
}

impl ProgressThrottle {
    /// 这一刻（毫秒时间戳）要不要报。
    pub fn should_report(&mut self, now_ms: i64) -> bool {
        let now = now_ms.div_euclid(1000);
        if self.last_second == Some(now) {
            return false;
        }
        self.last_second = Some(now);
        true
    }
}

/// 单个文件（视频轨或音频轨）的下载状态（基线 `DownloadManager.status`，只会
/// 取这四种）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackStatus {
    Downloading,
    Completed,
    Pause,
    FailDownload,
}

impl TrackStatus {
    /// 取消（基线 `cancel`）：只暂停时把「下载中」改成「暂停」；删除时不改，
    /// 让随后的出错处理把它记成失败。
    #[must_use]
    pub const fn on_cancel(self, is_delete: bool) -> Self {
        if !is_delete && matches!(self, Self::Downloading) {
            Self::Pause
        } else {
            self
        }
    }

    /// 出错（基线 `_start` 里的 `onError`）：还在「下载中」才记失败；
    /// 请求阶段（还没拿到响应）出的错顺带删掉本地文件，读流中途出的错不删。
    /// 返回（新状态，要不要删文件）。
    #[must_use]
    pub const fn on_error(self, during_request: bool) -> (Self, bool) {
        if matches!(self, Self::Downloading) {
            (Self::FailDownload, during_request)
        } else {
            (self, false)
        }
    }

    const fn as_entry_status(self) -> DownloadStatus {
        match self {
            Self::Downloading => DownloadStatus::Downloading,
            Self::Completed => DownloadStatus::Completed,
            Self::Pause => DownloadStatus::Pause,
            Self::FailDownload => DownloadStatus::FailDownload,
        }
    }
}

/// 一轨结束后条目要做什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterTrack {
    /// 什么都不做。
    Nothing,
    /// 只改状态。
    Status(DownloadStatus),
    /// 改状态，已下字节记成总字节，写回 `entry.json`。
    StatusAndSave(DownloadStatus),
    /// 整条下完：标完成、写回、移进已完成列表、开始下一条。
    Complete,
}

/// 视频轨结束（基线 `_onDone`）。`video` 是视频轨结束时的状态，`audio` 是
/// 音频轨此刻的状态（没有音频轨时 `None`）。
#[must_use]
pub const fn after_video_done(
    video: TrackStatus,
    audio: Option<TrackStatus>,
    error: bool,
) -> AfterTrack {
    if error {
        return AfterTrack::Status(video.as_entry_status());
    }
    let status = match audio {
        Some(TrackStatus::Downloading) => DownloadStatus::AudioDownloading,
        Some(TrackStatus::FailDownload) => DownloadStatus::FailDownloadAudio,
        _ => video.as_entry_status(),
    };
    if matches!(status, DownloadStatus::Completed) {
        AfterTrack::Complete
    } else {
        AfterTrack::StatusAndSave(status)
    }
}

/// 音频轨结束（基线 `_onAudioDone`）：视频轨还没下完时什么都不做（等视频轨
/// 结束时再看音频轨）。
#[must_use]
pub const fn after_audio_done(video: TrackStatus, audio: TrackStatus, error: bool) -> AfterTrack {
    if !matches!(video, TrackStatus::Completed) {
        return AfterTrack::Nothing;
    }
    if !error {
        return AfterTrack::Complete;
    }
    AfterTrack::Status(match audio {
        TrackStatus::FailDownload => DownloadStatus::FailDownloadAudio,
        other => other.as_entry_status(),
    })
}

/// 等待队列（基线 `waitDownloadQueue` + `curDownload`）。按 cid 认条目；
/// 正在下的那条也留在队列里，下完才移出。单任务串行。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DownloadQueue {
    waiting: Vec<i64>,
    current: Option<i64>,
}

impl DownloadQueue {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 队列里的 cid（含正在下的），按入队顺序。
    #[must_use]
    pub fn waiting(&self) -> &[i64] {
        &self.waiting
    }

    /// 正在处理的 cid（可能已经暂停或失败，基线 `curCid`）。
    #[must_use]
    pub const fn current(&self) -> Option<i64> {
        self.current
    }

    #[must_use]
    pub fn contains(&self, cid: i64) -> bool {
        self.waiting.contains(&cid)
    }

    /// 入队（扫描时读到的未完成条目、新建的条目）。已在队列里的不重复入队，
    /// 返回是否入了队。
    pub fn push(&mut self, cid: i64) -> bool {
        if self.contains(cid) {
            return false;
        }
        self.waiting.push(cid);
        true
    }

    /// 新建条目入队后要不要立刻开始（基线 `_createDownload`：当前没有在下的
    /// 才开始）。
    #[must_use]
    pub const fn should_start_new(current_status: Option<DownloadStatus>) -> bool {
        match current_status {
            Some(s) => !s.is_downloading(),
            None => true,
        }
    }

    /// 切到这一条（基线 `_prepareDownload`）。
    pub fn set_current(&mut self, cid: i64) {
        self.current = Some(cid);
    }

    /// 清掉当前（删除正在下的那条时，基线 `cancelDownload(isDelete: true)`）。
    pub fn clear_current(&mut self) {
        self.current = None;
    }

    /// 当前这条下完：移出队列、清掉当前（基线 `_completeDownload`）。
    pub fn complete_current(&mut self) -> Option<i64> {
        let cid = self.current.take()?;
        self.waiting.retain(|c| *c != cid);
        Some(cid)
    }

    /// 从队列里移除（删除条目）。是当前那条时一并清掉当前。
    pub fn remove(&mut self, cid: i64) {
        self.waiting.retain(|c| *c != cid);
        if self.current == Some(cid) {
            self.current = None;
        }
    }

    /// 下一条要下的（基线 `nextDownload`：队首，不论它的状态）。
    #[must_use]
    pub fn next(&self) -> Option<i64> {
        self.waiting.first().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_order_and_flags_follow_baseline() {
        use DownloadStatus as S;
        let downloading: Vec<_> = [
            S::Downloading,
            S::AudioDownloading,
            S::GetDanmaku,
            S::GetPlayUrl,
            S::Completed,
            S::FailDownload,
            S::FailDownloadAudio,
            S::FailDanmaku,
            S::FailPlayUrl,
            S::Pause,
            S::Wait,
        ]
        .iter()
        .map(|s| s.is_downloading())
        .collect();
        assert_eq!(
            downloading,
            [
                true, true, true, true, false, false, false, false, false, false, false
            ]
        );
        assert_eq!(S::Pause.message(), "暂停中");
        assert_eq!(S::FailPlayUrl.message(), "获取播放地址失败");
    }

    #[test]
    fn video_type_by_ep_from_and_login() {
        assert_eq!(play_video_type(Some("pugv"), false), VideoType::Pugv);
        assert_eq!(play_video_type(Some("pugv"), true), VideoType::Pugv);
        assert_eq!(play_video_type(Some("bangumi"), true), VideoType::Pgc);
        assert_eq!(play_video_type(Some("bangumi"), false), VideoType::Ugc);
        assert_eq!(play_video_type(None, true), VideoType::Ugc);
        assert!(play_try_look(false, true));
        assert!(!play_try_look(true, true));
        assert!(!play_try_look(false, false));
    }

    #[test]
    fn danmaku_segments_round_up() {
        assert_eq!(danmaku_segments(0), None);
        assert_eq!(danmaku_segments(-5), None);
        assert_eq!(danmaku_segments(1), Some(1));
        assert_eq!(danmaku_segments(DANMAKU_SEGMENT_MS), Some(1));
        assert_eq!(danmaku_segments(DANMAKU_SEGMENT_MS + 1), Some(2));
        assert!(danmaku_batches(1).is_empty());
        assert_eq!(danmaku_batches(2), [(2, 2)]);
        assert_eq!(danmaku_batches(10), [(2, 5), (6, 9), (10, 10)]);
    }

    #[test]
    fn https_rewrite() {
        assert_eq!(http_to_https("http://a/b"), "https://a/b");
        assert_eq!(http_to_https("HTTP://a/b"), "https://a/b");
        assert_eq!(http_to_https("//a/b"), "https://a/b");
        assert_eq!(http_to_https("https://a/b"), "https://a/b");
        assert_eq!(http_to_https("ftp://a"), "ftp://a");
    }

    #[test]
    fn range_and_status_rules() {
        assert_eq!(range_header(0), "bytes=0-");
        assert_eq!(range_header(1024), "bytes=1024-");
        assert!(accepts_status(200));
        assert!(accepts_status(206));
        assert!(accepts_status(416));
        assert!(!accepts_status(403));
        assert!(!accepts_status(302));
        assert_eq!(total_bytes(Some(100), 50), 150);
        assert_eq!(total_bytes(None, 50), 49);
    }

    #[test]
    fn throttle_once_per_second() {
        let mut t = ProgressThrottle::default();
        assert!(t.should_report(1_000));
        assert!(!t.should_report(1_999));
        assert!(t.should_report(2_000));
    }

    #[test]
    fn track_cancel_and_error() {
        use TrackStatus as T;
        assert_eq!(T::Downloading.on_cancel(false), T::Pause);
        assert_eq!(T::Downloading.on_cancel(true), T::Downloading);
        assert_eq!(T::Completed.on_cancel(false), T::Completed);
        assert_eq!(T::Downloading.on_error(true), (T::FailDownload, true));
        assert_eq!(T::Downloading.on_error(false), (T::FailDownload, false));
        // 暂停之后的取消错误不改状态、不删文件。
        assert_eq!(T::Pause.on_error(true), (T::Pause, false));
    }

    #[test]
    fn after_tracks_follow_on_done() {
        use DownloadStatus as S;
        use TrackStatus as T;
        assert_eq!(
            after_video_done(T::Pause, Some(T::Pause), true),
            AfterTrack::Status(S::Pause)
        );
        assert_eq!(
            after_video_done(T::FailDownload, None, true),
            AfterTrack::Status(S::FailDownload)
        );
        assert_eq!(
            after_video_done(T::Completed, None, false),
            AfterTrack::Complete
        );
        assert_eq!(
            after_video_done(T::Completed, Some(T::Downloading), false),
            AfterTrack::StatusAndSave(S::AudioDownloading)
        );
        assert_eq!(
            after_video_done(T::Completed, Some(T::FailDownload), false),
            AfterTrack::StatusAndSave(S::FailDownloadAudio)
        );
        assert_eq!(
            after_video_done(T::Completed, Some(T::Completed), false),
            AfterTrack::Complete
        );

        assert_eq!(
            after_audio_done(T::Downloading, T::Completed, false),
            AfterTrack::Nothing
        );
        assert_eq!(
            after_audio_done(T::Completed, T::Completed, false),
            AfterTrack::Complete
        );
        assert_eq!(
            after_audio_done(T::Completed, T::FailDownload, true),
            AfterTrack::Status(S::FailDownloadAudio)
        );
        assert_eq!(
            after_audio_done(T::Completed, T::Pause, true),
            AfterTrack::Status(S::Pause)
        );
    }

    #[test]
    fn queue_keeps_current_until_complete() {
        let mut q = DownloadQueue::new();
        assert!(q.push(1));
        assert!(q.push(2));
        assert!(!q.push(1));
        assert!(DownloadQueue::should_start_new(None));
        assert!(DownloadQueue::should_start_new(Some(DownloadStatus::Pause)));
        assert!(!DownloadQueue::should_start_new(Some(
            DownloadStatus::GetPlayUrl
        )));
        q.set_current(1);
        assert_eq!(q.next(), Some(1));
        assert_eq!(q.complete_current(), Some(1));
        assert_eq!(q.waiting(), [2]);
        assert_eq!(q.current(), None);
        assert_eq!(q.next(), Some(2));
        q.set_current(2);
        q.remove(2);
        assert_eq!(q.current(), None);
        assert_eq!(q.next(), None);
    }
}
