//! 直播间观看心跳（#1005）的宿主一侧：什么时候开始、什么时候停。
//!
//! 请求面、`s` 签名、seq 与间隔规则都在 `bili_api::live_trace`；这里只有生命周期
//! 与计时，对照上游 PiliPlus `controller_mixin/trace.dart` 及 `72072c1cb` /
//! `b4e0741fe` 之后的 `LiveRoomPage`：
//!
//! - **开始**：播放器在播（上游 `playerListener` → `startService`）、H5 房间信息与
//!   取流都回来了（分区与主播 uid 凑齐）、「记录观看」槽位已登录。已经在跑就不动
//!   （上游 `_liveTraceTimer != null` 直接返回）。每次开始都从 `E` 起（seq 归零），
//!   uuid 沿用这个房间的。
//! - **停**：播放器暂停 / 断流（`stopService`）；换房间；直播间出了返回栈。任何
//!   一跳失败，任务自己结束，下次开播再从 `E` 起（上游 `_stopLiveTraceTimer`）。
//! - **压了别的页不停**（上游 `72072c1cb` 的 `stopService(stopTrace: false)`）：
//!   本仓库离开直播间页会停播，但返回栈里还有它，回来接着开播，心跳不断。
//! - **前后台不单独处理**（上游 `b4e0741fe` 的 `startTrace: false` / `stopTrace:
//!   false`）：进后台若播放器被暂停（没开「后台继续播放」），暂停本身就停掉心跳；
//!   后台继续播就继续发。
//!
//! 与上游的差异：上游每个直播间页各有一个控制器，压一个新直播间时旧的心跳还在；
//! 这里直播间是单例，换房间就停旧的。
//!
//! 节拍放在 tokio 任务里而不是 `slint::Timer`：后台继续播放时界面事件循环未必
//! 按时转，网络请求本来也在运行时上。

use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::live_trace::{LIVE_BUVID_COOKIE, LiveTrace, LiveTraceRoom};
use bili_api::transport_reqwest::ReqwestTransport;
use tokio::task::AbortHandle;

use super::State;
use crate::session::{Session, api};

/// 在跑的一轮心跳。丢掉它就停（任务被取消）。
pub(super) struct Running {
    task: AbortHandle,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// 这个房间的 uuid（上游建 `LiveTraceReq` 时生成一次）。
pub(super) fn new_uuid() -> String {
    bili_protocol::live_trace::uuid_v4(&mut bili_protocol::risk::SystemEntropy)
}

/// 条件凑齐就开始；已经在跑（且任务没自己结束）就不动。
pub(super) fn maybe_start(s: &mut State) {
    if s.trace.as_ref().is_some_and(|r| !r.task.is_finished()) {
        return;
    }
    s.trace = None;
    if !s.active || !s.playing || s.room_id <= 0 {
        return;
    }
    let Some(h5) = &s.h5 else { return };
    // 取流（主播 uid）与 H5（分区）两样都要；还没回来时等另一样回来再调。
    let Some(room) = LiveTraceRoom::from_room(h5, s.room_id, s.ruid) else {
        if s.loaded {
            eprintln!("[live] 观看心跳：房间信息缺分区或主播 uid，不发");
        }
        return;
    };
    // 未登录不发（上游 `heartbeat.isLogin`）。无痕模式下「记录观看」槽位同未登录。
    if s.session.account_for(api::LIVE_TRACE_E).is_none() {
        return;
    }
    let task =
        s.rt.spawn(run(s.session.clone(), room, s.trace_uuid.clone()))
            .abort_handle();
    s.trace = Some(Running { task });
}

/// 停掉（暂停、换房间）。
pub(super) fn stop(s: &mut State) {
    s.trace = None;
}

/// 离开直播间页之后：返回栈里已经没有这个直播间了才停（压了别的页不停）。
/// 推到下一轮：`leave` 是在导航切页的途中调到的。
pub(super) fn stop_unless_stacked() {
    slint::Timer::single_shot(std::time::Duration::ZERO, || {
        super::with_state(|s| {
            if s.trace.is_some() && !crate::nav::has_live(s.opened) {
                stop(s);
            }
        });
    });
}

async fn run(session: Arc<Session>, room: LiveTraceRoom, uuid: String) {
    let transport = ReqwestTransport::new(TransportConfig::default());
    let Some(buvid) = live_buvid(&session, &transport, room.room_id).await else {
        return;
    };
    // `LIVE_BUVID` 可能刚记进账号：重新取一次上下文，Cookie 头里带上它（浏览器同）。
    let Some(ctx) = session
        .account_for(api::LIVE_TRACE_E)
        .as_ref()
        .and_then(bili_api::account_request::web_context)
    else {
        return;
    };
    let mut trace = LiveTrace::new(room, buvid, uuid);
    loop {
        let anon = session.get().await;
        let Some(key) = anon.mixin_key else {
            eprintln!("[live] 观看心跳：WBI 密钥获取失败，停止");
            return;
        };
        let now = chrono::Local::now();
        let seq = trace.seq_id();
        match bili_api::live_trace::beat(
            &transport,
            &ctx,
            &mut trace,
            &key,
            now.timestamp(),
            now.timestamp_millis(),
        )
        .await
        {
            Ok(next) => {
                // 一分钟一行，人工验证（RELEASE-VALIDATION SL178 / SL180）靠它看停没停。
                eprintln!(
                    "[live] 观看心跳 seq {seq} 成功（房间 {}），{} 秒后下一跳",
                    room.room_id,
                    next.as_secs()
                );
                tokio::time::sleep(next).await;
            }
            Err(e) => {
                eprintln!("[live] 观看心跳停止（seq {seq}）：{}", e.detail());
                return;
            }
        }
    }
}

/// 心跳账号的 `LIVE_BUVID`：账号 cookie 里有就用；没有就向 `room_init` 要一个并
/// 记回账号（见 `bili_api::live_trace` 模块文档）。拿不到就不发，只记日志
/// （上游 `liveTrace: null liveBuvid`）。
async fn live_buvid(
    session: &Session,
    transport: &ReqwestTransport,
    room_id: i64,
) -> Option<String> {
    let account = session.account_for(api::LIVE_TRACE_E)?;
    if let Some(b) = account.cookie(LIVE_BUVID_COOKIE).filter(|b| !b.is_empty()) {
        return Some(b.to_owned());
    }
    let ctx = bili_api::account_request::web_context(&account)?;
    match bili_api::live_trace::fetch_live_buvid(transport, &ctx, room_id).await {
        Ok(b) => {
            if let Some(mid) = account.mid() {
                session
                    .credentials()
                    .set_account_cookie(mid, LIVE_BUVID_COOKIE, &b);
            }
            Some(b)
        }
        Err(e) => {
            eprintln!("[live] 观看心跳：取不到 LIVE_BUVID，不发：{}", e.detail());
            None
        }
    }
}
