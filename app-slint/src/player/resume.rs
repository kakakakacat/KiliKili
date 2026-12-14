//! 在线续播的存储和生命周期绑定。取流与观看记录可以分属不同账号。

use super::Core;
use crate::store::Store;
use bili_domain::play_resume::{Progress, ServerProgress};

pub(crate) fn key(mid: Option<i64>) -> String {
    format!("online.watch_progress.{}", mid.unwrap_or_default())
}

pub(super) fn account_key(c: &Core) -> Option<String> {
    let credentials = c.session.credentials();
    if credentials.incognito()
        || c.store
            .settings()
            .bool(bili_domain::settings::keys::HISTORY_PAUSE)
    {
        return None;
    }
    Some(key(credentials.slots().history()))
}

pub(crate) fn forget(store: &Store, mid: Option<i64>, videos: Option<&[String]>) {
    let key = key(mid);
    if let Some(videos) = videos {
        if let Some(mut progress) = store.get::<Progress>(&key) {
            for bvid in videos {
                progress.remove(bvid);
            }
            store.set(&key, &progress);
        }
    } else {
        store.remove(&key);
    }
}

pub(super) fn save(c: &Core) {
    let (Some(key), Some((bvid, _)), Some(play)) = (&c.progress_key, &c.target, &c.play) else {
        return;
    };
    if account_key(c).as_ref() != Some(key) {
        return;
    }
    let mut progress = c.store.get::<Progress>(key).unwrap_or_default();
    let duration = play
        .time_length
        .or_else(|| i64::try_from(c.duration_ms).ok());
    if progress.save(
        bvid,
        c.playing_cid,
        c.position_ms,
        duration,
        c.ended_notified,
    ) {
        c.store.set(key, &progress);
    }
}

pub(super) fn start(c: &mut Core, cid: i64, play: &bili_domain::playurl::PlayUrl) -> Option<u64> {
    let explicit = c.start_ms.take();
    if play.is_preview || c.progress_key != account_key(c) {
        c.progress_key = None;
    }
    let Some(key) = &c.progress_key else {
        return explicit;
    };
    let (bvid, _) = c.target.as_ref()?;
    let progress = c.store.get::<Progress>(key).unwrap_or_default();
    let slots = c.session.credentials().slots();
    let server = ServerProgress::for_history(&slots, play.last_play_cid, play.last_play_time);
    progress.start(bvid, cid, explicit, server.cid, server.ms, play.time_length)
}

pub(super) fn suggest(server_cid: Option<i64>) {
    super::with_core(|c| {
        if !c.suggest_part || !c.store.settings().bool("continuePlayingPart") {
            return;
        }
        let (Some(key), Some((bvid, _)), Some(play)) = (&c.progress_key, &c.target, &c.play) else {
            return;
        };
        if account_key(c).as_ref() != Some(key) {
            return;
        }
        let progress = c.store.get::<Progress>(key).unwrap_or_default();
        let slots = c.session.credentials().slots();
        let server = ServerProgress::for_history(&slots, play.last_play_cid, play.last_play_time);
        crate::detail::suggest_part(
            &progress,
            bvid,
            c.playing_cid,
            server.last_part(&slots, server_cid),
        );
    });
}
