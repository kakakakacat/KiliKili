//! 在线播放的 CC / AI 字幕（#822，基线 `VideoDetailController._queryPlayInfo`
//! / `_setSubtitle` / `setSubtitle`）。
//!
//! 取哪几条、怎么排都在 Rust 库里（`bili_api::subtitle::fetch_tracks`）；这里只管
//! 什么时候取、把名字填进底栏「字幕」菜单（与离线播放共用，#652）、选中后取
//! JSON 转 WebVTT 交给 mpv。有字幕就默认挂排好序的第一条（#826，所有者要求；
//! 基线默认不显示、按「字幕偏好」挂，这个偏好已删）。
//!
//! 开关是全局的（#863，所有者要求）：菜单里关掉 / 选一条会记进设置
//! [`KEY_ENABLED`]，之后的视频照此决定是否自动挂，不再每个视频单独控制。
//!
//! 线程：状态只在 UI 线程上碰；请求在 tokio 上，回来时按代号丢掉过期的。

use std::cell::RefCell;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::subtitle::OnlineTracks;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::download_update::LocalSubtitle;

use crate::session::Session;

/// 在线字幕全局开关的设置键（#863）。
pub const KEY_ENABLED: &str = "onlineSubtitleOn";

struct State {
    /// 每开一个视频加一，过期的请求结果按它丢掉。
    generation: u64,
    rt: Option<tokio::runtime::Handle>,
    tracks: Vec<LocalSubtitle>,
    /// 要自动挂的那条，等播放器就绪再挂：mpv 没载入文件时 `sub-add` 会失败。
    pending: Option<i32>,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<State> = const {
        RefCell::new(State {
            generation: 0,
            rt: None,
            tracks: Vec::new(),
            pending: None,
        })
    };
}

/// 这一条视频有在线字幕（菜单的选择交给这里，而不是离线那边）。
pub fn active() -> bool {
    STATE.with_borrow(|s| !s.tracks.is_empty())
}

/// 换视频 / 停播时清掉；之前发出去的请求回来也不再用。
pub fn close() {
    STATE.with_borrow_mut(|s| {
        s.generation += 1;
        s.tracks.clear();
        s.pending = None;
    });
}

/// 播放器进入就绪（`super` 的快照处理调）：有等着自动挂的字幕就挂上。
pub fn on_ready() {
    if let Some(i) = STATE.with_borrow_mut(|s| s.pending.take()) {
        select(i);
    }
}

/// 开始播一条在线视频后取字幕列表，默认挂上第一条。
pub fn open(rt: &tokio::runtime::Handle, session: Arc<Session>, bvid: String, cid: i64) {
    let generation = STATE.with_borrow_mut(|s| {
        s.generation += 1;
        s.tracks.clear();
        s.pending = None;
        s.rt = Some(rt.clone());
        s.generation
    });
    rt.spawn(async move {
        let result = fetch_tracks(&session, &bvid, cid).await;
        let _ = slint::invoke_from_event_loop(move || loaded(generation, result));
    });
}

async fn fetch_tracks(session: &Session, bvid: &str, cid: i64) -> Result<OnlineTracks, String> {
    let anon = session.get().await;
    let mixin_key = anon
        .mixin_key
        .clone()
        .ok_or_else(|| "WBI 签名密钥获取失败".to_owned())?;
    // 播放信息固定用主账号（基线 `RustVideoPage.playInfo`，同离线更新那条）。
    let main = session.main_account();
    let play_ctx = main
        .as_ref()
        .and_then(bili_api::account_request::web_context)
        .unwrap_or_else(|| Session::anonymous_context(&anon));
    let dm_ctx = session.grpc_context(&anon);
    let transport = ReqwestTransport::new(TransportConfig::default());
    bili_api::subtitle::fetch_tracks(
        &transport,
        &play_ctx,
        &dm_ctx,
        bvid,
        cid,
        &mixin_key,
        chrono::Utc::now().timestamp(),
        main.is_some(),
    )
    .await
    .map_err(|e| e.to_string())
}

fn loaded(generation: u64, result: Result<OnlineTracks, String>) {
    if STATE.with_borrow(|s| s.generation != generation) {
        return;
    }
    super::resume::suggest(result.as_ref().ok().and_then(|r| r.last_play_cid));
    let tracks = match result {
        Ok(t) => t.tracks,
        Err(e) => {
            // 基线播放信息失败时什么都不做；这里只记一行，不打扰。
            eprintln!("[subtitle] 取字幕列表失败：{e}");
            return;
        }
    };
    let has_tracks = STATE.with_borrow_mut(|s| {
        if tracks.is_empty() {
            return false;
        }
        s.tracks = tracks;
        true
    });
    if !has_tracks {
        return;
    }
    let titles: Vec<String> = STATE.with_borrow(|s| s.tracks.iter().map(title).collect());
    super::set_subtitles(&titles);
    // 全局关着（#863）：只填菜单，不自动挂。
    if !crate::store::current_settings().bool(KEY_ENABLED) {
        return;
    }
    // 默认挂第一条：列表已按基线排好（中文在前、人工在 AI 前）。
    let index = 1;
    if super::is_ready() {
        select(index);
    } else {
        STATE.with_borrow_mut(|s| s.pending = Some(index));
    }
}

/// 菜单里的名字：服务端给的语言名（播放信息那一路已带「（AI）」），没有时退回语言代码。
fn title(t: &LocalSubtitle) -> String {
    t.lan_doc
        .clone()
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| t.lan.clone())
}

/// 底栏「字幕」菜单选第 `i` 条（0 = 关闭，同离线）。
pub fn select(i: i32) {
    let job = STATE.with_borrow(|s| {
        let track = usize::try_from(i)
            .ok()
            .and_then(|i| i.checked_sub(1))
            .and_then(|k| s.tracks.get(k))
            .cloned();
        (s.generation, s.rt.clone(), track)
    });
    let (generation, rt, track) = job;
    let Some(track) = track else {
        super::show_subtitle(0, "", None);
        return;
    };
    let (Some(rt), Some(url)) = (rt, track.url.clone()) else {
        return;
    };
    let name = title(&track);
    rt.spawn(async move {
        let vtt = bili_api::subtitle::fetch_vtt(&TransportConfig::default(), &url).await;
        let _ = slint::invoke_from_event_loop(move || {
            if STATE.with_borrow(|s| s.generation) != generation {
                return;
            }
            match vtt {
                Ok(text) => super::show_subtitle(i, &name, Some(&text)),
                Err(e) => eprintln!("[subtitle] 取字幕失败（{name}）：{e}"),
            }
        });
    });
}
