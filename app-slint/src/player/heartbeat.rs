//! 播放进度心跳（#917，基线 `PlPlayerController.makeHeartBeat`）：把观看进度报给
//! 服务端（`/x/click-interface/web/heartbeat`），观看记录、各端「继续观看」都靠它。
//!
//! 什么时候发、`played_time` 填几在 `bili_domain::heartbeat`；这里只在播放器的
//! 快照、拖动、换片 / 关闭时问它，要发就发。
//!
//! 范围：普通视频、番剧、课程都发（与基线一致；普通视频是所有者 12-15 在 #883 选的
//! A）。番剧 / 课程按详情页登记的分集与季（`note_pgc`），其余按普通视频
//! （`type=3`，只带 bvid 与 cid）。离线播放与直播不发。
//!
//! 心跳账号没登录、开了「暂停观看历史」或无痕时整个不发（基线 `enableHeart`）。
//! 失败只进日志、不重试（ADR-013 上报类的例外：下一次马上就来）。

use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_api::video_write::{self, HeartBeatParams};
use bili_domain::heartbeat::{self, Beat, HeartBeat};

use super::Core;
use crate::session::Session;

/// 这一集的心跳。
pub(super) struct Armed {
    params: HeartBeatParams,
    beat: HeartBeat,
    /// 上次问过的秒数：秒数变了才问「播放中」那一档。
    last_second: Option<u64>,
}

/// 番剧那一集（`note_pgc` 登记的）：`(ep_id, season_id, 季类型)`。
pub(super) struct PgcEpisode {
    pub ep_id: i64,
    pub season_id: i64,
    pub kind: Option<i64>,
    /// 课程（#919）那一讲的 aid：心跳按课程报（`type=10`、带 aid 不带 bvid）。
    pub pugv_aid: Option<i64>,
}

/// 开播（取流之前）：能发就备好这一集的参数，`cid` 等取流回来再补。`ep` 为
/// `None` 是普通视频（基线 `isUgc` 时 `epid` / `sid` / `sub_type` 都不带）。
pub(super) fn arm(c: &Core, bvid: &str, ep: Option<&PgcEpisode>) -> Option<Armed> {
    if !enabled(c) {
        return None;
    }
    let Some(ep) = ep else {
        return Some(Armed {
            params: HeartBeatParams {
                aid: None,
                bvid: Some(bvid.to_owned()),
                cid: 0,
                epid: None,
                season_id: None,
                sub_type: None,
                // 基线 `VideoType.ugc` 的编号。
                video_type: 3,
                played_time: 0,
                is_pugv: false,
            },
            beat: HeartBeat::default(),
            last_second: None,
        });
    };
    Some(Armed {
        params: HeartBeatParams {
            aid: ep.pugv_aid,
            bvid: Some(bvid.to_owned()),
            cid: 0,
            epid: Some(ep.ep_id),
            season_id: Some(ep.season_id),
            sub_type: ep.kind,
            // 基线 `VideoType.pgc` / `pugv` 的编号。
            video_type: if ep.pugv_aid.is_some() { 10 } else { 4 },
            played_time: 0,
            is_pugv: ep.pugv_aid.is_some(),
        },
        beat: HeartBeat::default(),
        last_second: None,
    })
}

/// 基线 `enableHeart`：心跳账号登录了、没暂停观看历史（无痕同样不记）。
fn enabled(c: &Core) -> bool {
    let credentials = c.session.credentials();
    !credentials.incognito()
        && !c
            .store
            .settings()
            .bool(bili_domain::settings::keys::HISTORY_PAUSE)
        && c.session
            .account_for(video_write::path::HEART_BEAT)
            .is_some()
}

/// 取流回来，补上实际播的 cid。
pub(super) fn set_cid(c: &mut Core, cid: i64) {
    if let Some(h) = c.heart.as_mut() {
        h.params.cid = cid;
    }
}

/// 一个播放快照：秒数变了问「播放中」，播放 / 暂停切换问「状态」。
pub(super) fn on_snapshot(
    c: &mut Core,
    position_ms: u64,
    playing: bool,
    paused: bool,
    toggled: bool,
) {
    let second = position_ms / 1000;
    let progress = i64::try_from(second).unwrap_or(i64::MAX);
    let mut sends = Vec::new();
    {
        let Some(h) = c.heart.as_mut() else { return };
        if h.params.cid <= 0 {
            return;
        }
        if toggled && (playing || paused) {
            sends.extend(h.beat.beat(Beat::Status, progress, paused, false));
        }
        if h.last_second != Some(second) {
            h.last_second = Some(second);
            sends.extend(h.beat.beat(Beat::Playing, progress, paused, false));
        }
    }
    for p in sends {
        send(c, p);
    }
}

/// 播完（基线 `completed` 那一下）：发 -1。
pub(super) fn on_completed(c: &mut Core) {
    let Some(h) = c.heart.as_mut() else { return };
    if h.params.cid <= 0 {
        return;
    }
    if let Some(p) = h.beat.beat(Beat::Completed, -1, false, false) {
        send(c, p);
    }
}

/// 拖动进度。
pub(super) fn on_seek(c: &mut Core, position_ms: u64) {
    if let Some(h) = c.heart.as_mut() {
        h.beat
            .seeked(i64::try_from(position_ms / 1000).unwrap_or(i64::MAX));
    }
}

/// 换片、关闭、离开详情页（基线 `VideoDetailController.makeHeartBeat`）：没播完
/// 就补发一次当前进度，然后撤掉。
pub(super) fn disarm(c: &mut Core, completed: bool) {
    let Some(mut h) = c.heart.take() else { return };
    if h.params.cid <= 0 {
        return;
    }
    let duration = (c.duration_ms > 0).then_some(c.duration_ms);
    let Some(progress) = heartbeat::leave_progress(c.position_ms, duration, completed) else {
        return;
    };
    if let Some(p) = h.beat.beat(Beat::Completed, progress, true, true) {
        post(&c.rt, c.session.clone(), h.params, p);
    }
}

fn send(c: &Core, progress: i64) {
    if let Some(h) = c.heart.as_ref() {
        post(&c.rt, c.session.clone(), h.params.clone(), progress);
    }
}

fn post(
    rt: &tokio::runtime::Handle,
    session: Arc<Session>,
    mut params: HeartBeatParams,
    progress: i64,
) {
    params.played_time = progress;
    rt.spawn(async move {
        // 账号与 csrf 取心跳账号的（接口表 `heartbeat` 槽位）。
        let Some(ctx) = session
            .account_for(video_write::path::HEART_BEAT)
            .as_ref()
            .and_then(bili_api::account_request::web_context)
        else {
            return;
        };
        let transport = ReqwestTransport::new(TransportConfig {
            retry_count: 0,
            ..TransportConfig::default()
        });
        let req = video_write::heart_beat_request(&params);
        match video_write::send_write(&transport, &ctx, &req).await {
            Ok(()) => eprintln!(
                "[heartbeat] type={} ep{} cid={} played_time={progress}",
                params.video_type,
                params.epid.unwrap_or_default(),
                params.cid
            ),
            Err(e) => eprintln!("[heartbeat] 上报失败：{}", e.detail()),
        }
    });
}
