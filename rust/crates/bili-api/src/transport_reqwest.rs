//! 基于 reqwest 的传输实现。
//!
//! TLS 用 rustls + webpki-roots（见 workspace 的依赖声明）：Android NDK
//! 上不必准备 OpenSSL，证书根也不随各平台系统信任库而变——五端行为一致
//! 比「跟随系统」更重要，否则同一个请求在某一端失败时无从复现。
//!
//! ## 与基线 Dio 的对齐（issue #25）
//!
//! 基线里影响「请求怎么发」的四项开关——重试、系统代理、证书豁免、
//! HTTP/1.1——在这里都由 [`TransportConfig`] 承载，值来自用户设置（见
//! [`TransportConfig::from_settings`]）。迁移期没对齐之前，开了这些
//! 开关的用户永远跑不到 Rust 路径（取数失败 → 降级回基线）。
//!
//! 仍未覆盖的差异，均属「Rust 接管传输」的后续工作，不在只读接口里顺手
//! 引入：
//!
//! - **HTTP/2 连接池的网络切换重建**。基线在 iOS 上监听
//!   `onConnectivityChanged` 重建连接池；reqwest 的连接池自己会淘汰失效
//!   连接，差别只是切网后的首个请求可能多一次超时——重试会接住它。
//! - **重定向**。基线的 `RetryInterceptor` 手工处理 3xx；reqwest 默认
//!   跟随最多 10 次重定向，只读接口上两者等价。
//! - **`autoUncompress = false` + 自行解压**。基线这么做是为了统一
//!   Http2Adapter 与 IOHttpClientAdapter 的行为；reqwest 的 gzip/br 解压
//!   是内建的，无须对齐。

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use bili_domain::error::{DomainError, ErrorKind};

use crate::http::{
    FailureShape, HttpBytesResponse, HttpGet, HttpPost, HttpResponse, HttpTransport, PostBody,
    ProxyConfig, RetryPolicy, TransportConfig, should_retry,
};

/// 连接超时。基线 `BaseOptions.connectTimeout` 为 10s；请求整体超时由
/// 调用方按请求给出（[`HttpGet::timeout`]），两者不是一回事。
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// 影响 `reqwest::Client` 构造的那部分配置。
///
/// 重试不在其中：它是每次请求的行为，不需要一个独立的客户端。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ClientKey {
    proxy: Option<(String, u16)>,
    accept_invalid_certs: bool,
    http1_only: bool,
}

impl ClientKey {
    fn of(config: &TransportConfig) -> Self {
        Self {
            proxy: config.proxy.as_ref().map(|p| (p.host.clone(), p.port)),
            accept_invalid_certs: config.accept_invalid_certs,
            http1_only: config.http1_only,
        }
    }
}

/// 按配置缓存的 reqwest 客户端。
///
/// 必须复用：每次新建 `Client` 会丢掉连接池与 TLS 会话，移动网络下每个
/// 请求都要重做握手。按配置分桶而非只留一个：代理与证书开关是构造期
/// 参数，改了就得换客户端；而用户在设置页改一次开关的频率极低，桶数
/// 实际上恒为个位数。
static CLIENT_CACHE: OnceLock<Mutex<HashMap<ClientKey, reqwest::Client>>> = OnceLock::new();

pub(crate) fn client(config: &TransportConfig) -> Result<reqwest::Client, DomainError> {
    let cache = CLIENT_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = ClientKey::of(config);

    // 锁被毒化说明此前有线程在持锁时 panic。缓存里只有客户端，没有需要
    // 维持一致性的状态，继续用里面的内容是安全的；为此让取数路径整个
    // 挂掉才是更糟的选择。
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(existing) = guard.get(&key) {
        return Ok(existing.clone());
    }

    let built = build_client(config).map_err(|e| {
        // 构建失败通常意味着 TLS 后端没初始化起来或代理地址非法，属环境
        // 问题——分类成 Network 让调用方可以重试/降级。
        DomainError::new(ErrorKind::Network, format!("HTTP 客户端不可用: {e}"))
    })?;
    guard.insert(key, built.clone());
    Ok(built)
}

fn build_client(config: &TransportConfig) -> Result<reqwest::Client, reqwest::Error> {
    configure_client(config, reqwest::Client::builder())?.build()
}

fn configure_client(
    config: &TransportConfig,
    builder: reqwest::ClientBuilder,
) -> Result<reqwest::ClientBuilder, reqwest::Error> {
    let mut builder = builder
        // 连接池空闲超时与基线 (`v0.1.0:lib/http/init.dart`) 保持一致。
        .pool_idle_timeout(Duration::from_secs(15))
        .connect_timeout(CONNECT_TIMEOUT);

    if config.http1_only {
        builder = builder.http1_only();
    } else {
        // 协商出 h2 后 reqwest 自带协议 NACK 重试（包含写请求）；仍只走下方
        // 原有 ADR-013 重试边界，不在库内额外重发。
        builder = builder.retry(reqwest::retry::never());
    }
    if config.accept_invalid_certs {
        // 仅在调用方明确要求时开启（基线：开了系统代理，或用户自行打开
        // 了证书豁免开关）。它关掉的是中间人防护，不该有任何隐式触发。
        builder = builder.danger_accept_invalid_certs(true);
    }
    if let Some(ProxyConfig { host, port }) = &config.proxy {
        builder = builder.proxy(reqwest::Proxy::all(format!("http://{host}:{port}"))?);
    }

    Ok(builder)
}

/// reqwest 传输。
#[derive(Debug, Clone, Default)]
pub struct ReqwestTransport {
    config: TransportConfig,
}

impl ReqwestTransport {
    #[must_use]
    pub const fn new(config: TransportConfig) -> Self {
        Self { config }
    }
}

impl HttpTransport for ReqwestTransport {
    async fn get(&self, request: HttpGet) -> Result<HttpResponse, DomainError> {
        let client = client(&self.config)?;

        // GET 是只读的，走 [`RetryPolicy::Read`]：连接失败与超时都重试，
        // 与基线 `RetryInterceptor` 一致。写操作**不是**这条规则，见
        // [`crate::http::should_retry`] 的表。
        let mut attempt: u32 = 0;
        loop {
            match send_once(&client, &request).await {
                Ok(resp) => return Ok(resp),
                Err(e) => {
                    if attempt >= self.config.retry_count
                        || !should_retry(RetryPolicy::Read, failure_shape(&e))
                    {
                        return Err(map_reqwest_error(&e));
                    }
                    attempt += 1;
                    let delay = backoff_delay(attempt, self.config.retry_delay_ms);
                    tracing::debug!(attempt, delay_ms = delay.as_millis(), "重试请求");
                    tokio::time::sleep(delay).await;
                }
            }
        }
    }

    async fn get_with_headers(&self, request: HttpGet) -> Result<HttpBytesResponse, DomainError> {
        let client = client(&self.config)?;
        let mut attempt: u32 = 0;
        loop {
            match send_get_with_headers_once(&client, &request).await {
                Ok(resp) => return Ok(resp),
                Err(e) => {
                    if attempt >= self.config.retry_count
                        || !should_retry(RetryPolicy::Read, failure_shape(&e))
                    {
                        return Err(map_reqwest_error(&e));
                    }
                    attempt += 1;
                    tokio::time::sleep(backoff_delay(attempt, self.config.retry_delay_ms)).await;
                }
            }
        }
    }

    async fn post_bytes(&self, request: HttpPost) -> Result<HttpBytesResponse, DomainError> {
        let client = client(&self.config)?;
        let mut attempt = 0;
        loop {
            match send_bytes_once(&client, &request).await {
                Ok(response) => return Ok(response),
                Err(error) => {
                    if attempt >= self.config.retry_count
                        || !should_retry(request.retry_policy, failure_shape(&error))
                    {
                        return Err(map_reqwest_error(&error));
                    }
                    attempt += 1;
                    tokio::time::sleep(backoff_delay(attempt, self.config.retry_delay_ms)).await;
                }
            }
        }
    }

    async fn post(&self, request: HttpPost) -> Result<HttpResponse, DomainError> {
        let client = client(&self.config)?;

        // multipart 走单独一条路：它要先碰文件系统（打开、量大小），那类
        // 失败不是 `reqwest::Error`，塞不进下面那个重试循环的错误类型。
        //
        // 不进重试循环也**正好是对的**：上传一律 `Idempotency::Unsafe`
        // （ADR-015 决策四），而 `Unsafe` 的 `RetryPolicy` 本来就是一律不
        // 重试（ADR-013 决策一）。顺带把 #193 担心的「取消过的请求被重试
        // 补发」在结构上消掉——这里根本没有重发那条路。
        if let PostBody::Multipart {
            fields,
            file_field,
            file_path,
        } = &request.body
        {
            debug_assert_eq!(
                request.retry_policy,
                RetryPolicy::Write(crate::http::Idempotency::Unsafe),
                "上传必须定级 Unsafe"
            );
            let form = multipart_form(fields, file_field, file_path).await?;
            let mut builder = client.post(&request.url).timeout(request.timeout);
            for (k, v) in &request.headers {
                builder = builder.header(k, v);
            }
            let resp = builder
                .multipart(form)
                .send()
                .await
                .map_err(|e| map_reqwest_error(&e))?;
            let status = resp.status().as_u16();
            let body = resp.text().await.map_err(|e| map_reqwest_error(&e))?;
            return Ok(HttpResponse { status, body });
        }

        // 与 GET 唯一的区别就在这个 policy 上：写请求按它自己的幂等级别
        // 决定能不能重发，**不要**改成 RetryPolicy::Read（ADR-013 决策一）。
        let policy = request.retry_policy;

        let mut attempt: u32 = 0;
        loop {
            match send_post_once(&client, &request).await {
                Ok(resp) => return Ok(resp),
                Err(e) => {
                    if attempt >= self.config.retry_count
                        || !should_retry(policy, failure_shape(&e))
                    {
                        return Err(map_reqwest_error(&e));
                    }
                    attempt += 1;
                    let delay = backoff_delay(attempt, self.config.retry_delay_ms);
                    tracing::debug!(attempt, delay_ms = delay.as_millis(), ?policy, "重试写请求");
                    tokio::time::sleep(delay).await;
                }
            }
        }
    }
}

async fn send_bytes_once(
    client: &reqwest::Client,
    request: &HttpPost,
) -> Result<HttpBytesResponse, reqwest::Error> {
    let mut builder = client.post(&request.url).timeout(request.timeout);
    for (key, value) in &request.headers {
        builder = builder.header(key, value);
    }
    builder = match &request.body {
        PostBody::Form(fields) => builder.form(fields),
        PostBody::Json(text) => builder
            .header("content-type", "application/json")
            .body(text.clone()),
        PostBody::Bytes { content_type, data } => builder
            .header("content-type", content_type)
            .body(data.clone()),
        // 二进制 POST 只给 gRPC 用，上传不会走到这里。
        PostBody::Multipart { .. } => builder.body(Vec::new()),
    };
    let response = builder.send().await?;
    let status = response.status().as_u16();
    let headers = response_headers(&response);
    let body = response.bytes().await?.to_vec();
    Ok(HttpBytesResponse {
        status,
        headers,
        body,
    })
}

fn response_headers(response: &reqwest::Response) -> Vec<(String, String)> {
    response
        .headers()
        .iter()
        .map(|(key, value)| {
            (
                key.as_str().to_owned(),
                String::from_utf8_lossy(value.as_bytes()).into_owned(),
            )
        })
        .collect()
}

async fn send_get_with_headers_once(
    client: &reqwest::Client,
    request: &HttpGet,
) -> Result<HttpBytesResponse, reqwest::Error> {
    let mut builder = client.get(&request.url).timeout(request.timeout);
    for (k, v) in &request.headers {
        builder = builder.header(k, v);
    }
    let response = builder.send().await?;
    let status = response.status().as_u16();
    let headers = response_headers(&response);
    let body = response.bytes().await?.to_vec();
    Ok(HttpBytesResponse {
        status,
        headers,
        body,
    })
}

async fn send_post_once(
    client: &reqwest::Client,
    request: &HttpPost,
) -> Result<HttpResponse, reqwest::Error> {
    let mut builder = client.post(&request.url).timeout(request.timeout);
    for (k, v) in &request.headers {
        builder = builder.header(k, v);
    }
    builder = match &request.body {
        // reqwest 的 .form() 自己带 application/x-www-form-urlencoded，
        // .json() 带 application/json——与基线调用点显式写的那两个
        // content-type 一致，不必再手工设头。
        PostBody::Form(fields) => builder.form(fields),
        PostBody::Json(text) => builder
            .header("content-type", "application/json")
            .body(text.clone()),
        PostBody::Bytes { content_type, data } => builder
            .header("content-type", content_type)
            .body(data.clone()),
        // multipart 在 `post()` 里就返回了，到不了这里。保留分支是为了
        // 穷尽匹配——加新变体时编译器会在这里再提醒一次。
        PostBody::Multipart { .. } => builder.body(Vec::new()),
    };

    let resp = builder.send().await?;
    let status = resp.status().as_u16();
    let body = resp.text().await?;

    Ok(HttpResponse { status, body })
}

async fn send_once(
    client: &reqwest::Client,
    request: &HttpGet,
) -> Result<HttpResponse, reqwest::Error> {
    let mut builder = client.get(&request.url).timeout(request.timeout);
    for (k, v) in &request.headers {
        builder = builder.header(k, v);
    }

    let resp = builder.send().await?;
    let status = resp.status().as_u16();
    // 先取 body 再判状态：风控与业务错误都会在非 2xx 的响应体里给出
    // 原因，丢掉它等于把唯一的线索扔了。
    let body = resp.text().await?;

    Ok(HttpResponse { status, body })
}

/// 第 `attempt` 次重试前等多久。
///
/// 线性递增（1x、2x、3x……），与基线 `RetryInterceptor` 的
/// `++_rt * delay` 一致。不改成指数退避：基线的节奏是用户可感知的行为，
/// 两条路径在同一次网络抖动下的表现应当一样。
fn backoff_delay(attempt: u32, base_ms: u64) -> Duration {
    Duration::from_millis(base_ms.saturating_mul(u64::from(attempt)))
}

/// reqwest 的错误属于哪种失败形态。
///
/// 判定规则本身在 [`crate::http::should_retry`]，这里只负责把 reqwest 的
/// 分类翻译过去。
///
/// **`is_connect()` 要先判**：连接阶段超时在 reqwest 里 `is_connect()` 与
/// `is_timeout()` 同时为真，顺序反了就会把「没发出去」误判成「可能已送达」，
/// 白白放弃一次安全的重试。连接阶段之所以分得出来，是因为客户端显式设了
/// [`CONNECT_TIMEOUT`]（见 [`build_client`]）；去掉它，整体 `.timeout()`
/// 会把两者糊成一类，ADR-013 决策一那条分界就实现不了了。
fn failure_shape(e: &reqwest::Error) -> FailureShape {
    if e.is_connect() {
        FailureShape::NotSent
    } else if e.is_timeout() {
        FailureShape::NoResponse
    } else {
        FailureShape::Other
    }
}

/// reqwest 错误到领域错误的映射。
///
/// **不要用 `e.to_string()`**（issue #156）。reqwest 的 `Display` 在末尾
/// 无条件追加 ` for url (<完整 URL>)`，而这条字符串会一路走到
/// `DomainError::detail` → 宿主的错误提示，也就是**直接显示在屏幕上**
/// （基线是 FFI 的 `error_detail` → `SmartDialog.showToast`）。
///
/// 这里原先写着「URL 里有 `w_rid`/`wts` 但没有凭据（凭据在头里）」——那
/// 句话在 `CsrfIn::Query` 和 `access_key` 上查询串之后就不成立了：
/// `login::fetch_login_devices` 的查询串同时带 `csrf=` 与 `access_key=`。
/// 一次普通的超时就能把 access_key 摆到 toast 上。
///
/// 所以描述由固定文案给出，URL 只保留主机名——定位问题够用，且主机名是
/// 一组 `&'static str` 常量，不含任何用户数据。
pub(crate) fn map_reqwest_error(e: &reqwest::Error) -> DomainError {
    let kind = if e.is_decode() {
        ErrorKind::Protocol
    } else {
        ErrorKind::Network
    };
    // 顺序与 [`failure_shape`] 一致：连接阶段超时两个谓词同时为真。
    let what = if e.is_connect() {
        "连接失败"
    } else if e.is_timeout() {
        "请求超时"
    } else if e.is_decode() {
        "响应解析失败"
    } else if e.is_redirect() {
        "重定向次数过多"
    } else if e.is_body() {
        "请求或响应主体错误"
    } else {
        "网络错误"
    };
    let detail = match e.url().and_then(reqwest::Url::host_str) {
        Some(host) => format!("{what}（{host}）"),
        None => what.to_owned(),
    };
    DomainError::new(kind, detail)
}

/// 单文件上传的本地上限（ADR-015 决策五）。
///
/// 这是**客户端自己的护栏**，不是服务端的限制（那个没有公开文档，且可能
/// 更严）。取 32 MiB 的理由：比任何一张手机截图或相机原图都宽裕，又不至于
/// 让一次失手选中的视频文件把流量跑光。
///
/// 超限在**开始传之前**按文件元数据判掉，文案要说明是本地限制——否则用户
/// 会以为是服务端拒绝的，查错方向就偏了。
const MAX_UPLOAD_BYTES: u64 = 32 * 1024 * 1024;

/// 把 multipart 的文件**流式**拼进请求体。
///
/// 不用 `Part::bytes`：一张 4K 截图十几 MB，整读会在低端机上直接 OOM
/// （ADR-015 决策五）。这里拿 `tokio::fs::File` 分块读，每块 64 KiB。
///
/// # Errors
/// 文件打不开、不是普通文件、或超过 [`MAX_UPLOAD_BYTES`]。三者都在真正
/// 发请求之前判掉。
async fn multipart_form(
    fields: &[(String, String)],
    file_field: &str,
    file_path: &str,
) -> Result<reqwest::multipart::Form, DomainError> {
    use tokio::io::AsyncReadExt as _;

    let meta = tokio::fs::metadata(file_path).await.map_err(|e| {
        // 不把路径写进 detail：它带着用户的目录结构，而诊断只需要知道
        // 「是打不开」还是「太大了」。
        DomainError::new(
            ErrorKind::Protocol,
            format!("上传的文件打不开: {}", e.kind()),
        )
    })?;
    if !meta.is_file() {
        return Err(DomainError::new(
            ErrorKind::Protocol,
            "上传的路径不是一个普通文件",
        ));
    }
    let len = meta.len();
    if len > MAX_UPLOAD_BYTES {
        return Err(DomainError::new(
            ErrorKind::Protocol,
            format!(
                "文件 {} MiB 超过本地上传上限 {} MiB（客户端限制，不是服务端拒绝）",
                len / 1024 / 1024,
                MAX_UPLOAD_BYTES / 1024 / 1024
            ),
        ));
    }

    let file = tokio::fs::File::open(file_path).await.map_err(|e| {
        DomainError::new(
            ErrorKind::Protocol,
            format!("上传的文件打不开: {}", e.kind()),
        )
    })?;

    // 分块读成一个流。没有引入 tokio-util（只为一个 ReaderStream 多一个
    // 依赖不划算），用 try_unfold 手写。
    let stream = futures_util::stream::try_unfold(file, |mut f| async move {
        let mut buf = vec![0_u8; 64 * 1024];
        let n = f.read(&mut buf).await?;
        if n == 0 {
            Ok::<_, std::io::Error>(None)
        } else {
            buf.truncate(n);
            Ok(Some((buf, f)))
        }
    });

    // 文件名只给一个固定值：服务端不按它判类型（两条上传接口都看内容），
    // 而真实文件名会带上用户的相册命名。
    let part =
        reqwest::multipart::Part::stream_with_length(reqwest::Body::wrap_stream(stream), len)
            .file_name("upload")
            .mime_str("application/octet-stream")
            .map_err(|e| {
                DomainError::new(ErrorKind::Protocol, format!("构造 multipart 失败: {e}"))
            })?;

    let mut form = reqwest::multipart::Form::new();
    for (k, v) in fields {
        form = form.text(k.clone(), v.clone());
    }
    Ok(form.part(file_field.to_owned(), part))
}

#[cfg(test)]
// 测试里 expect 是正确做法：前提不成立时就该崩掉并指出原因。
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn cfg() -> TransportConfig {
        TransportConfig::baseline()
    }

    /// 当前缓存里有几个客户端。只在测试中使用。
    fn cached_client_count() -> usize {
        CLIENT_CACHE
            .get()
            .map_or(0, |c| c.lock().unwrap_or_else(|e| e.into_inner()).len())
    }

    #[test]
    fn defaults_match_baseline() {
        let c = cfg();
        assert_eq!(c.retry_count, 2, "基线 Pref.retryCount 默认 2");
        assert_eq!(c.retry_delay_ms, 500, "基线 Pref.retryDelay 默认 500ms");
        assert!(!c.http1_only, "直连默认由 TLS 协商，不强制 HTTP/1.1");
        assert!(!c.accept_invalid_certs);
        assert!(c.proxy.is_none());
    }

    #[tokio::test]
    async fn auto_http_config_keeps_cleartext_http11_and_does_not_retry_503() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let server = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let url = format!("http://{}/", server.local_addr().expect("local addr"));
        let listener = tokio::spawn(async move {
            let (mut socket, _) = server.accept().await.expect("request");
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") && request.len() < 8192 {
                request.push(socket.read_u8().await.expect("HTTP headers"));
            }
            assert!(request.starts_with(b"GET / HTTP/1.1\r\n"));
            socket
                .write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await.expect("503");
            assert!(
                tokio::time::timeout(Duration::from_millis(750), server.accept())
                    .await
                    .is_err(),
                "明确状态响应不能触发重试"
            );
        });

        // 走实际客户端构造与传输；取消外部代理仅在此 loopback fixture，不碰生产配置。
        let client = configure_client(&cfg(), reqwest::Client::builder().no_proxy())
            .expect("configure")
            .build()
            .expect("client");
        let res = client
            .get(url)
            .timeout(Duration::from_secs(2))
            .send()
            .await
            .expect("503");
        assert_eq!(res.version(), reqwest::Version::HTTP_11);
        assert_eq!(res.status(), reqwest::StatusCode::SERVICE_UNAVAILABLE);
        listener.await.expect("fixture");
    }

    #[test]
    fn clients_are_reused_per_config() {
        // 同一份配置必须命中同一个客户端：每次新建会丢掉连接池与 TLS
        // 会话，移动网络下代价是每个请求重做一次握手。
        let _ = client(&cfg()).expect("默认配置可构造客户端");
        let before = cached_client_count();
        let _ = client(&cfg()).expect("默认配置可构造客户端");
        assert_eq!(before, cached_client_count(), "相同配置不应再建客户端");
        assert_eq!(ClientKey::of(&cfg()), ClientKey::of(&cfg()));
    }

    #[test]
    fn backoff_matches_baseline_cadence() {
        // 基线 RetryInterceptor：第 n 次重试等 n * delay。
        assert_eq!(backoff_delay(1, 500), Duration::from_millis(500));
        assert_eq!(backoff_delay(2, 500), Duration::from_millis(1000));
        assert_eq!(backoff_delay(3, 500), Duration::from_millis(1500));
        // 溢出只可能来自荒唐的配置值，不该因此 panic。
        assert_eq!(
            backoff_delay(u32::MAX, u64::MAX),
            Duration::from_millis(u64::MAX)
        );
    }

    #[test]
    fn differing_transport_switches_use_different_clients() {
        let proxied = TransportConfig {
            proxy: Some(ProxyConfig {
                host: "127.0.0.1".to_owned(),
                port: 8888,
            }),
            ..cfg()
        };
        assert_ne!(
            ClientKey::of(&cfg()),
            ClientKey::of(&proxied),
            "代理是构造期参数，不能共用客户端"
        );
        assert!(build_client(&proxied).is_ok(), "代理地址应当可被接受");
    }

    #[test]
    fn invalid_proxy_is_a_network_error_not_a_panic() {
        let bad = TransportConfig {
            proxy: Some(ProxyConfig {
                host: "not a host".to_owned(),
                port: 0,
            }),
            ..cfg()
        };
        // 代理地址非法时只能失败，但必须是可降级的错误，不能 panic 掉
        // 宿主 App。
        if let Err(e) = client(&bad) {
            assert_eq!(e.kind(), ErrorKind::Network);
        }
    }

    /// issue #156：错误描述会被原样 toast 出来，里面不能有凭据。
    ///
    /// 用 127.0.0.1 上一个必然拒绝连接的端口造一个真实的
    /// `reqwest::Error`——不构造假错误，因为要验的恰恰是 reqwest 自己的
    /// `Display` 不被我们带进 `detail`。查询串里塞进凭据名的字面值，
    /// 断言它们一个都不出现。
    #[tokio::test]
    async fn error_detail_never_carries_the_query_string() {
        let url = concat!(
            "http://127.0.0.1:1/x/passport-login/web/device/list",
            "?csrf=CSRF_SHOULD_NOT_LEAK&access_key=AK_SHOULD_NOT_LEAK"
        );

        let err = reqwest::Client::new()
            .get(url)
            .send()
            .await
            .expect_err("127.0.0.1:1 必定连不上");

        assert!(
            err.to_string().contains("AK_SHOULD_NOT_LEAK"),
            "前提：reqwest 的 Display 确实带 URL，否则这个测试就失去意义了"
        );

        let detail = map_reqwest_error(&err).detail().to_owned();
        assert!(
            !detail.contains("CSRF_SHOULD_NOT_LEAK") && !detail.contains("AK_SHOULD_NOT_LEAK"),
            "凭据泄进了用户可见的错误描述：{detail}"
        );
        assert!(!detail.contains('?'), "查询串整段都不该出现：{detail}");
        assert!(
            detail.contains("127.0.0.1"),
            "主机名要留着，否则定位不了问题：{detail}"
        );
    }
}
