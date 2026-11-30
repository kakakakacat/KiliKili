//! 未登录会话：匿名设备标识（`buvid3` / `buvid4`）与 WBI 的 mixin key。
//!
//! Flutter 那边对应 `AnonymousAccount._getBuvid` 与 `WbiSign.getWbiKeys`。
//!
//! - **buvid3 / buvid4** 持久化在凭据存储里（#407，`crate::credentials`）：
//!   第一次运行时向 spi 取一次并存下，之后每次启动直接用存下的，服务端看到的
//!   始终是同一台设备。基线只放在内存的 cookie jar 里、每次启动重取，这里
//!   刻意不跟（见 ADR-005）。没存下（取失败、移动端暂无存储位置）时才每次取。
//! - **mixin key** 按天轮换，缓存规则在 `bili_protocol::keys::MixinKeyCache`；
//!   这里只缓存当次进程内的值。进程跨午夜仍用旧 key 时，服务端会以 -352 之类
//!   的业务错误拒绝，用户点重试会走到下一次 [`Session::get`]——见下面
//!   [`Session::invalidate`] 的调用点。
//!
//! 取 buvid 失败**不阻塞**取数：热门不带也能取到，只是更容易被风控；
//! 取 mixin key 失败则 Web / 桌面端推荐没法签名，那一条明确报错。
//!
//! App 端接口（推荐的 App 来源、直播）的 `buvid` 头是另一个东西：本地生成的
//! 设备 buvid（基线 `LoginUtils.generateBuvid`，存在 `Pref.buvid`），第一次
//! 运行生成后存进凭据存储，之后不再变——换一次等于换一台设备。

use std::sync::{Arc, Mutex};
use std::time::Duration;

use bili_api::http::{HttpGet, HttpTransport, RequestContext, TransportConfig};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::redact::Redacted;

use crate::credentials::{CredentialStore, fp};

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

pub struct Session {
    cached: Mutex<Option<Anonymous>>,
    /// 首次取数的闸门，见 [`Self::get`]。
    fetching: tokio::sync::Mutex<()>,
    credentials: Arc<CredentialStore>,
    /// 设备 buvid：启动时从凭据存储取，没有就生成并存下。
    device_buvid: String,
}

impl Session {
    pub fn new(credentials: Arc<CredentialStore>) -> Self {
        let stored = credentials.anonymous();
        let device_buvid = match stored.device_buvid {
            Some(b) => b.into_inner(),
            None => {
                let fresh = generate_device_buvid();
                credentials.update(|c| {
                    c.anonymous.device_buvid = Some(Redacted::new(fresh.clone()));
                });
                fresh
            }
        };
        // 验收「重启后不变」看这一行：两次启动的指纹应相同。
        eprintln!(
            "匿名身份：buvid3 {}、buvid4 {}、设备 buvid {}",
            fp(stored.buvid3.as_ref().map(|b| b.expose().as_str())),
            fp(stored.buvid4.as_ref().map(|b| b.expose().as_str())),
            fp(Some(&device_buvid)),
        );
        Self {
            cached: Mutex::new(None),
            fetching: tokio::sync::Mutex::new(()),
            credentials,
            device_buvid,
        }
    }

    /// 取会话；第一次调用时联网取。并发的首次调用排队、只取一次：buvid
    /// 取回来要存下，各取一次会让同一次运行里的请求带着不同的 buvid。
    pub async fn get(&self) -> Anonymous {
        if let Some(hit) = self.lock().clone() {
            return hit;
        }
        let _gate = self.fetching.lock().await;
        if let Some(hit) = self.lock().clone() {
            return hit;
        }
        let fresh = self.fetch().await;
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

impl Session {
    async fn fetch(&self) -> Anonymous {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let base = bili_api::defaults::anonymous_context();
        let stored = self.credentials.anonymous();
        let cookie = match (stored.buvid3, stored.buvid4) {
            (Some(b3), Some(b4)) => Some((b3.into_inner(), b4.into_inner())),
            _ => {
                let spi = transport
                    .get(HttpGet {
                        url: format!("{}{}", base.base_url, bili_api::defaults::SPI_PATH),
                        headers: base.all_headers(),
                        timeout: Duration::from_secs(10),
                    })
                    .await
                    .ok()
                    .and_then(|r| bili_api::defaults::parse_spi(&r.body).ok());
                if let Some((b3, b4)) = &spi {
                    eprintln!(
                        "匿名身份：新取 buvid3 {}、buvid4 {}",
                        fp(Some(b3)),
                        fp(Some(b4))
                    );
                    self.credentials.update(|c| {
                        c.anonymous.buvid3 = Some(Redacted::new(b3.clone()));
                        c.anonymous.buvid4 = Some(Redacted::new(b4.clone()));
                    });
                }
                spi
            }
        }
        .map(|(b3, b4)| format!("buvid3={b3}; buvid4={b4}"));
        let mut ctx = base;
        ctx.cookie = cookie.clone().map(Redacted::new);
        let mixin_key = bili_api::nav::fetch_mixin_key(&transport, &ctx).await.ok();
        Anonymous {
            cookie,
            buvid: self.device_buvid.clone(),
            mixin_key,
        }
    }
}

/// 生成设备 buvid。系统随机源不可用时退回全零字节——那只会让所有这样的
/// 设备共用一个 buvid（更容易被风控），不影响请求能否发出。
fn generate_device_buvid() -> String {
    let mut bytes = [0u8; 16];
    if let Err(e) = getrandom::fill(&mut bytes) {
        eprintln!("取随机数失败，设备 buvid 用全零：{e}");
    }
    bili_api::defaults::app_buvid(bytes)
}
