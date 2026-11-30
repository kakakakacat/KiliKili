//! 未登录会话：匿名设备标识（`buvid3` / `buvid4`）与 WBI 的 mixin key。
//!
//! Flutter 那边对应 `AnonymousAccount._getBuvid` 与 `WbiSign.getWbiKeys`。
//! 两样都只在第一次用到时取一次、存在内存里：
//!
//! - **buvid** 本该持久化（基线存进 cookie jar 与 `Pref.buvid`），凭据存储迁到
//!   Rust 是模块 4（RFC §16.3）的事；在那之前每次启动重新取一个，代价只是
//!   服务端多见到一台「新设备」。
//! - **mixin key** 按天轮换，缓存规则在 `bili_protocol::keys::MixinKeyCache`；
//!   这里只缓存当次进程内的值。进程跨午夜仍用旧 key 时，服务端会以 -352 之类
//!   的业务错误拒绝，用户点重试会走到下一次 [`Session::get`]——见下面
//!   [`Session::invalidate`] 的调用点。
//!
//! 取 buvid 失败**不阻塞**取数：热门不带也能取到，只是更容易被风控；
//! 取 mixin key 失败则 Web / 桌面端推荐没法签名，那一条明确报错。
//!
//! App 端接口（推荐的 App 来源、直播）的 `buvid` 头是另一个东西：本地生成的
//! 设备 buvid（基线 `LoginUtils.generateBuvid`），进程内只生成一次，
//! 不随 [`Session::invalidate`] 换——换一次等于换一台设备。它同样本该持久化，
//! 随模块 4 一起做。

use std::sync::Mutex;
use std::time::Duration;

use bili_api::http::{HttpGet, HttpTransport, RequestContext, TransportConfig};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::redact::Redacted;

#[derive(Debug, Clone, Default)]
pub struct Anonymous {
    /// `buvid3=…; buvid4=…`；取失败时为 `None`。
    pub cookie: Option<String>,
    /// App 端接口的 `buvid` 头：设备 buvid，见模块文档。
    ///
    /// #336 起先借的是 spi 给的 `buvid3`，App 端推荐照常返回；但直播分区
    /// 列表拿它会 `-352`（#342 实测），于是改回与基线一致的本地生成。
    pub buvid: String,
    /// WBI mixin key；取失败时为 `None`。
    pub mixin_key: Option<String>,
}

#[derive(Debug, Default)]
pub struct Session {
    cached: Mutex<Option<Anonymous>>,
}

impl Session {
    /// 取会话；第一次调用时联网取。并发的首次调用可能各取一次，无害。
    pub async fn get(&self) -> Anonymous {
        if let Some(hit) = self.lock().clone() {
            return hit;
        }
        let fresh = fetch().await;
        // 两样都没取到时不缓存，下一次再试。
        if fresh.cookie.is_some() || fresh.mixin_key.is_some() {
            *self.lock() = Some(fresh.clone());
        }
        fresh
    }

    /// 丢掉缓存（例如签名被拒、疑似跨天换了 key 时），下一次 [`Self::get`]
    /// 重新取。
    pub fn invalidate(&self) {
        *self.lock() = None;
    }

    /// 匿名请求上下文，带上会话 cookie。
    pub fn context(anon: &Anonymous) -> RequestContext {
        let mut ctx = bili_api::defaults::anonymous_context();
        ctx.cookie = anon.cookie.clone().map(Redacted::new);
        ctx
    }

    /// App gRPC 的请求上下文（弹幕 #380、评论 #382）：未登录身份，基地址
    /// `app.bilibili.com`。基线 `RustGrpc.context` 用 `Accounts.main`，未登录
    /// 时 `access_key` 为空、`buvid` 是设备 buvid；会话值每次随机八位。
    pub fn grpc_context(anon: &Anonymous) -> RequestContext {
        let identity = bili_api::grpc_metadata::GrpcIdentity {
            access_key: None,
            buvid: anon.buvid.clone(),
            session_id: bili_protocol::login_ids::random_string(
                &mut bili_protocol::risk::SystemEntropy,
                8,
            ),
        };
        RequestContext {
            base_url: bili_api::video_rcmd::APP_BASE_URL.to_owned(),
            cookie: None,
            csrf: None,
            headers: bili_api::grpc_metadata::headers(&identity),
            timeout: Duration::from_secs(10),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Anonymous>> {
        self.cached.lock().unwrap_or_else(|e| e.into_inner())
    }
}

async fn fetch() -> Anonymous {
    let transport = ReqwestTransport::new(TransportConfig::default());
    let base = bili_api::defaults::anonymous_context();
    let spi = transport
        .get(HttpGet {
            url: format!("{}{}", base.base_url, bili_api::defaults::SPI_PATH),
            headers: base.all_headers(),
            timeout: Duration::from_secs(10),
        })
        .await
        .ok()
        .and_then(|r| bili_api::defaults::parse_spi(&r.body).ok());
    let cookie = spi.map(|(b3, b4)| format!("buvid3={b3}; buvid4={b4}"));
    let mut ctx = base;
    ctx.cookie = cookie.clone().map(Redacted::new);
    let mixin_key = bili_api::nav::fetch_mixin_key(&transport, &ctx).await.ok();
    Anonymous {
        cookie,
        buvid: device_buvid().to_owned(),
        mixin_key,
    }
}

/// 进程内唯一的设备 buvid。系统随机源不可用时退回全零字节——那只会让所有
/// 这样的进程共用一个 buvid（更容易被风控），不影响请求能否发出。
fn device_buvid() -> &'static str {
    static BUVID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    BUVID.get_or_init(|| {
        let mut bytes = [0u8; 16];
        if let Err(e) = getrandom::fill(&mut bytes) {
            eprintln!("取随机数失败，设备 buvid 用全零：{e}");
        }
        bili_api::defaults::app_buvid(bytes)
    })
}
