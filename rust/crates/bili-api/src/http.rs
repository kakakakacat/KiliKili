//! 传输抽象与请求上下文。
//!
//! 传输是一个 Port（RFC-0001 §16.6）：业务代码依赖 [`HttpTransport`]，
//! 具体实现（当前是 reqwest）可替换，也可以在测试里换成桩件——接口迁移
//! 的测试不该需要网络。
//!
//! ## 凭据处理
//!
//! 传输层**不保存任何凭据**：Cookie、buvid、access_key 的真相源在
//! `bili-store` 的账号表（基线在 `v0.1.0:lib/utils/accounts/`）。
//! 调用方每次把当次请求所需的头传进来（拼法见 [`crate::account_request`]），
//! 用完即弃。这样不会出现「同一账号状态两份」的问题——账号切换、Cookie
//! 刷新、登出全部只发生在一个地方。
//!
//! 凭据用 [`Redacted`] 包裹，它的 `Debug`/`Display` 只打印 `<redacted>`，
//! 因此误把 [`RequestContext`] 整个写进日志也不会泄漏（RFC §2.2）。

use std::time::Duration;

use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::redact::{Redacted, is_credential_key};

/// 一次请求所需的上下文。由调用方按请求提供。
#[derive(Debug, Clone)]
pub struct RequestContext {
    /// 接口基地址，如 `https://api.bilibili.com`。
    ///
    /// 由调用方给出而非写死：基线把它放在 `v0.1.0:lib/http/constants.dart`，
    /// 两处各写一份迟早会漂移。
    pub base_url: String,
    /// `Cookie` 头的完整值。未登录时为 `None`。
    pub cookie: Option<Redacted<String>>,
    /// CSRF token（cookie 里的 `bili_jct`）。**只有写操作用得上**，
    /// 只读请求传 `None`。
    ///
    /// 放在上下文里而不是让每个写操作的签名多一个 `String`，有两条理由
    /// （ADR-013 决策四）：
    ///
    /// 1. **它是凭据。** 拿到它就能代用户发起写操作。散成普通参数，它会
    ///    跟着参数列表进日志、进 `error_detail`；包成 [`Redacted`] 则在
    ///    类型上就打不出来。
    /// 2. **一个注入点。** 基线是 126 处各自写 `'csrf': Accounts.main.csrf`，
    ///    等于 126 次漏掉的机会，而漏掉的表现是服务端返回 `-111`，看起来
    ///    像协议问题。这里由 `client::send_write` 统一补上。
    pub csrf: Option<Redacted<String>>,
    /// 其余请求头（User-Agent、Referer、x-bili-* 等），由调用方按账号拼好
    /// （见 [`crate::account_request`]、[`crate::defaults`]），这里原样透传。
    pub headers: Vec<(String, String)>,
    pub timeout: Duration,
}

impl RequestContext {
    /// 组装最终请求头。Cookie 单独放是为了让它在类型上就与普通头不同，
    /// 不会被顺手打印。
    #[must_use]
    pub fn all_headers(&self) -> Vec<(String, String)> {
        let mut out = self.headers.clone();
        if let Some(cookie) = &self.cookie {
            out.push(("cookie".to_owned(), cookie.expose().clone()));
        }
        out
    }

    /// 可安全写进日志的头部摘要：凭据类字段只留键名。
    #[must_use]
    pub fn redacted_headers(&self) -> Vec<String> {
        self.all_headers()
            .iter()
            .map(|(k, v)| {
                if is_credential_key(k) {
                    format!("{k}: <redacted>")
                } else {
                    format!("{k}: {v}")
                }
            })
            .collect()
    }
}

/// 待发送的只读 GET 请求。
#[derive(Debug, Clone)]
pub struct HttpGet {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub timeout: Duration,
}

/// POST 的请求体。
///
/// 两种形态都要支持，**不能统一**：基线绝大多数写操作显式写
/// `Headers.formUrlEncodedContentType`，而 dio 不指定 contentType 时的默认
/// 值是 json，另有一批调用点正靠这个默认值（ADR-013 决策一）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PostBody {
    /// `application/x-www-form-urlencoded`。
    Form(Vec<(String, String)>),
    /// `application/json`，内容是已序列化好的 JSON 文本。
    Json(String),
    /// 原始二进制；帧内压缩与 HTTP 压缩分别处理。
    Bytes { content_type: String, data: Vec<u8> },
    /// `multipart/form-data`（ADR-015）。文件给路径，由传输层**流式**读入，
    /// 不整读进内存。boundary 由传输层生成。
    ///
    /// 只有上传用它。传输桩如果不支持，应当明确失败而不是静默当成空体
    /// ——后者会让一次上传「成功」却没有文件。
    Multipart {
        fields: Vec<(String, String)>,
        file_field: String,
        file_path: String,
    },
}

/// 待发送的 POST 请求（包括只读 gRPC）。
///
/// 与 [`HttpGet`] 的区别只有两处：多一个 [`PostBody`]，以及必须声明
/// [`RetryPolicy`]——后者决定失败后能不能重发，见 [`should_retry`]。
#[derive(Debug, Clone)]
pub struct HttpPost {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: PostBody,
    pub timeout: Duration,
    /// 每条请求显式声明读写语义；HTTP 方法本身不能判断 gRPC 是否只读。
    pub retry_policy: RetryPolicy,
}

/// 传输层返回的原始响应。
#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub body: String,
}

/// 原始字节响应，保留完整响应头供协议层解释。
#[derive(Debug, Clone)]
pub struct HttpBytesResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// 传输 Port。
pub trait HttpTransport {
    /// 二进制 POST。旧桩件必须明确失败，不能把字节误转为文本。
    fn post_bytes(
        &self,
        _request: HttpPost,
    ) -> impl Future<Output = Result<HttpBytesResponse, DomainError>> + Send {
        async {
            Err(DomainError::new(
                ErrorKind::Protocol,
                "传输未实现二进制 POST",
            ))
        }
    }

    /// 带响应头的 GET（#1005：取直播 `LIVE_BUVID` 要读 `Set-Cookie`）。
    ///
    /// 约定同 [`Self::get`]（只读、按 [`RetryPolicy::Read`] 重试）。默认实现
    /// 明确失败，理由同 [`Self::post_bytes`]：静默退回 [`Self::get`] 会把
    /// 「拿不到响应头」伪装成「服务端没下发」。
    fn get_with_headers(
        &self,
        _request: HttpGet,
    ) -> impl Future<Output = Result<HttpBytesResponse, DomainError>> + Send {
        async {
            Err(DomainError::new(
                ErrorKind::Protocol,
                "传输未实现带响应头的 GET",
            ))
        }
    }

    /// 发送 GET 请求。
    ///
    /// 实现方只负责把字节取回来：**不要**在这里解释业务 code，也不要
    /// 重试。错误一律映射为 [`ErrorKind::Network`]（连接、超时、TLS）
    /// 或 [`ErrorKind::Cancelled`]。
    fn get(
        &self,
        request: HttpGet,
    ) -> impl Future<Output = Result<HttpResponse, DomainError>> + Send;

    /// 发送 POST 请求。
    ///
    /// 约定与 [`Self::get`] 相同——只把字节取回来，不解释业务 code。
    /// **但重试不同**：实现方必须按 [`HttpPost::retry_policy`] 走
    /// [`should_retry`]，不能复用 GET 那条只读规则（ADR-013 决策一）。
    fn post(
        &self,
        request: HttpPost,
    ) -> impl Future<Output = Result<HttpResponse, DomainError>> + Send;
}

/// 写操作重发安全不安全（ADR-013 决策二）。
///
/// 它**进签名**而不是进文档里的一张表：表格会过期而代码照样编译，放进
/// 签名漏填就编译不过，改错了 code review 看得见。
///
/// 定级判据三问（ADR-013 决策三）：
/// 1. 它是不是真的发请求？有的写操作未登录时只改本地，那不归这里；
/// 2. 服务端语义是「置为」还是「加一次」？置为 → [`Self::Idempotent`]；
/// 3. 重发前查得到上一次生没生效吗？查得到 → [`Self::Verifiable`]，
///    查不到或重复的后果用户直接看得见 → [`Self::Unsafe`]。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Idempotency {
    /// 重发无副作用：服务端语义是「把状态置为 X」而不是「加一次 X」。
    /// 例：`likeVideo` 的参数是 `like: '0'/'1'`，不是 toggle。
    Idempotent,
    /// 重发会多算，但重发前**查得到**上一次是否已生效。
    /// 例：投币——会多扣硬币，但本稿已投几枚是查得到的。
    Verifiable,
    /// 重发会产生用户可见的重复内容或不可逆后果，且无从判定。
    /// 例：发评论、发弹幕、上传图片、清空收藏夹。
    Unsafe,
}

/// 一次请求失败后允许怎么重试。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetryPolicy {
    /// 只读请求。
    Read,
    /// 写操作，按幂等级别折算。
    Write(Idempotency),
}

impl Idempotency {
    /// 折算成重试策略。
    #[must_use]
    pub const fn retry_policy(self) -> RetryPolicy {
        RetryPolicy::Write(self)
    }
}

/// 一次失败「走到哪一步」了。
///
/// 传输实现负责从自己的错误类型判出形态，重试判定只看这个枚举——于是
/// [`should_retry`] 是纯函数，能被逐格钉死，而不必去构造一个
/// `reqwest::Error`（那玩意儿从外部几乎造不出来，规则也就没人验过）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureShape {
    /// 请求**没发出去**：连接没建立、DNS 失败、连接阶段超时。
    /// 重发一定安全。
    NotSent,
    /// 请求可能**已经送达**，但没拿回完整响应：整体超时。
    /// 服务端可能已经处理过了。
    NoResponse,
    /// 其余失败：解码失败、非法 URL、读响应体时断开。重发没有意义。
    ///
    /// 基线的 `RetryInterceptor` 会重试 `DioExceptionType.unknown`，这里
    /// 刻意不跟——reqwest 把「已经发出请求、读响应体时断开」也归在这一
    /// 类，对一个可能已被服务端处理的请求重发，哪怕只读也平白加一次
    /// 风控计数。
    Other,
}

/// 这次失败值不值得重试（ADR-013 决策一）。
///
/// | 策略 | `NotSent` | `NoResponse` | `Other` |
/// | --- | --- | --- | --- |
/// | `Read` | 重试 | 重试 | 否 |
/// | `Write(Idempotent)` | 重试 | **否** | 否 |
/// | `Write(Verifiable \| Unsafe)` | **否** | 否 | 否 |
///
/// 两处值得解释：
///
/// - **幂等写不重试超时。** 幂等保证的是「状态一样」，不保证「不被风控
///   计数」，而写操作的风控计数是**账号级**的，代价比只读高一个量级。
///   基线的 `RetryInterceptor` 重试超时，这里刻意不跟——这是两条路径行为
///   不一致的一处，写下来免得被当成 bug 修回去。
/// - **`Unsafe` 连 `NotSent` 都不重试**，尽管技术上它安全。因为那份「安全」
///   完全依赖于传输实现对错误分类边界的判断没出错，而猜错的代价是用户发出
///   两条一样的评论。把判断压缩成一个 `if`，实现里就没有第三条路可以走错。
///
/// 拿到了响应（哪怕是 412、503）一律不走这里：那是业务与状态码的事，由
/// [`check_status`] 与调用方决定，在传输层重试会把一次风控拦截变成三次。
#[must_use]
pub const fn should_retry(policy: RetryPolicy, shape: FailureShape) -> bool {
    matches!(
        (policy, shape),
        (
            RetryPolicy::Read,
            FailureShape::NotSent | FailureShape::NoResponse
        ) | (
            RetryPolicy::Write(Idempotency::Idempotent),
            FailureShape::NotSent
        )
    )
}

/// HTTP 状态码到错误大类的映射。
///
/// 2xx 由调用方继续解析业务信封；这里只处理传输层面的失败。
///
/// # Errors
/// 非 2xx 一律为错误。
pub fn check_status(status: u16) -> Result<(), DomainError> {
    match status {
        200..=299 => Ok(()),
        // 412 是风控拦截的常见形态：重试只会继续被拦，必须走验证流程。
        401 | 403 | 412 => Err(DomainError::new(
            ErrorKind::Auth,
            format!("HTTP {status}：被拒绝或触发风控"),
        )),
        // 429 与 5xx 是暂时性的，归入可重试。
        429 | 500..=599 => Err(DomainError::new(
            ErrorKind::Remote,
            format!("HTTP {status}：服务端暂时不可用"),
        )),
        _ => Err(DomainError::new(
            ErrorKind::Protocol,
            format!("HTTP {status}：非预期状态码"),
        )),
    }
}

/// 传输层配置。对应基线 Dio 里那组影响「请求怎么发」的开关
/// （`v0.1.0:lib/http/init.dart`、`v0.1.0:lib/http/retry_interceptor.dart`）。
///
/// 由调用方按请求传入而非让传输层自己读配置：迁移期这些开关的真相源
/// 是基线的 `Pref`，Rust 再存一份就会出现「设置改了但 Rust 路径还用旧值」
/// 的问题。现在设置已在 Rust（#610）：启动时由 [`TransportConfig::from_settings`]
/// 从设置装配一次，经 [`TransportConfig::install_default`] 定为本进程的默认值
/// （#624，同基线「重启生效」）。
///
/// 默认值刻意与基线的默认值一致，见各字段注释。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransportConfig {
    /// 重试次数。基线 `Pref.retryCount` 默认 2；0 表示不重试。
    pub retry_count: u32,
    /// 重试基础间隔（毫秒）。第 n 次重试等待 `n * retry_delay_ms`，
    /// 与基线 `RetryInterceptor` 的递增间隔一致。
    pub retry_delay_ms: u64,
    /// 系统代理。`None` 表示直连。
    pub proxy: Option<ProxyConfig>,
    /// 接受无效证书。
    ///
    /// 基线在开了系统代理时**无条件**接受（抓包场景），另有一个独立开关
    /// `Pref.badCertificateCallback`。两者都由调用方折算成这一个布尔值。
    pub accept_invalid_certs: bool,
    /// 只用 HTTP/1.1。
    ///
    /// 为 false 时由 TLS ALPN 协商 HTTP/2 / HTTP/1.1，不启用 prior knowledge。
    /// gRPC/长连接等独立路径自己的协议约束不变。
    pub http1_only: bool,
}

/// 代理配置。只支持 HTTP 代理：基线的 `findProxy` 返回的也是
/// `PROXY host:port`，没有 SOCKS 分支。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyConfig {
    pub host: String,
    pub port: u16,
}

impl TransportConfig {
    /// 从设置装配（#610），与基线 `RustTransport.current()` 同一套折算：
    ///
    /// - 开了系统代理且 host 非空、port 是 1–65535 的整数时才走代理，半截配置
    ///   按直连（基线 `_createPool`）；
    /// - 走代理时无条件接受无效证书，否则看 `badCertificateCallback`；
    /// - 重试次数为负按 0；未存协议偏好时直连自动协商，应用内代理默认
    ///   HTTP/1.1。保留已存的旧开关值，不把旧版未存的默认值当明确选择。
    #[must_use]
    pub fn from_settings(s: &bili_domain::settings::Settings) -> Self {
        let proxy = s
            .bool("enableSystemProxy")
            .then(|| {
                let host = s.string("systemProxyHost");
                let port = s.string("systemProxyPort").parse::<u16>().ok()?;
                (!host.is_empty() && port != 0).then_some(ProxyConfig { host, port })
            })
            .flatten();
        let http1_only = s
            .stored("enableHttp2")
            .map_or(proxy.is_some(), |_| !s.bool("enableHttp2"));
        Self {
            retry_count: u32::try_from(s.int("retryCount")).unwrap_or(0),
            retry_delay_ms: u64::try_from(s.int("retryDelay")).unwrap_or(0),
            accept_invalid_certs: proxy.is_some() || s.bool("badCertificateCallback"),
            proxy,
            http1_only,
        }
    }
}

/// 进程级的默认配置，见 [`TransportConfig::install_default`]。
static PROCESS_DEFAULT: std::sync::OnceLock<TransportConfig> = std::sync::OnceLock::new();

impl TransportConfig {
    /// 宿主启动时按用户设置定下本进程的默认配置（#624），此后
    /// [`TransportConfig::default`] 都返回它。只认第一次，之后的调用返回 `false`。
    ///
    /// 为什么是进程级的一次性默认值而不是逐个请求传：基线的 Dio 在启动时按
    /// `Pref` 建一次（`Request()`），重试、代理、证书、HTTP/2 都是「重启生效」；
    /// 宿主里有两百多处 `TransportConfig::default()`，逐处改成从设置装配既容易
    /// 漏掉以后新加的调用点，也会让这些开关变成立即生效、与基线不一致。
    /// 没装过（单测、别的宿主）时仍是基线默认值。
    pub fn install_default(config: Self) -> bool {
        PROCESS_DEFAULT.set(config).is_ok()
    }

    /// 基线默认值（不看 [`TransportConfig::install_default`]）。
    #[must_use]
    pub fn baseline() -> Self {
        Self {
            retry_count: 2,
            retry_delay_ms: 500,
            proxy: None,
            accept_invalid_certs: false,
            http1_only: false,
        }
    }
}

impl Default for TransportConfig {
    /// 进程装过默认配置（[`TransportConfig::install_default`]）就用它，否则是
    /// [`TransportConfig::baseline`]。
    fn default() -> Self {
        PROCESS_DEFAULT
            .get()
            .cloned()
            .unwrap_or_else(Self::baseline)
    }
}

#[cfg(test)]
mod tests {
    use super::{FailureShape, Idempotency, RetryPolicy, should_retry};

    #[test]
    #[allow(clippy::unwrap_used)]
    fn transport_config_from_settings() {
        use super::{ProxyConfig, TransportConfig};
        use bili_domain::settings::{HostPlatform, Settings};
        let mut s = Settings::new(HostPlatform::current());
        assert_eq!(
            TransportConfig::from_settings(&s),
            TransportConfig::baseline()
        );
        s.set("systemProxyHost", "127.0.0.1").unwrap();
        s.set("systemProxyPort", "8888").unwrap();
        // 没开代理开关：直连。
        assert_eq!(TransportConfig::from_settings(&s).proxy, None);
        s.set("enableSystemProxy", true).unwrap();
        assert!(
            TransportConfig::from_settings(&s).http1_only,
            "应用内代理默认兼容模式"
        );
        s.set("retryCount", 0_i64).unwrap();
        s.set("enableHttp2", true).unwrap();
        let c = TransportConfig::from_settings(&s);
        assert_eq!(
            c.proxy,
            Some(ProxyConfig {
                host: "127.0.0.1".into(),
                port: 8888
            })
        );
        assert!(c.accept_invalid_certs);
        assert_eq!(c.retry_count, 0);
        assert!(!c.http1_only);
        // 端口不是 1–65535 的整数：按直连，证书也不放开。
        s.set("systemProxyPort", "70000").unwrap();
        let c = TransportConfig::from_settings(&s);
        assert_eq!(c.proxy, None);
        assert!(!c.accept_invalid_certs);
    }

    #[test]
    fn protocol_migration_only_preserves_explicit_old_values() {
        use super::TransportConfig;
        use bili_domain::settings::{HostPlatform, SettingValue, Settings};
        let platform = HostPlatform::current();
        assert!(!TransportConfig::from_settings(&Settings::new(platform)).http1_only);
        for value in [true, false] {
            let (s, ignored) =
                Settings::load(platform, [("enableHttp2", SettingValue::Bool(value))]);
            assert!(ignored.is_empty());
            assert_eq!(TransportConfig::from_settings(&s).http1_only, !value);
        }
    }

    /// 逐格钉死 ADR-013 决策一那张表。写成全表而不是只测几条：
    /// 这里每放开一格，代价都是用户可见的重复提交。
    #[test]
    fn retry_table_matches_adr_013() {
        use FailureShape::{NoResponse, NotSent, Other};
        use Idempotency::{Idempotent, Unsafe, Verifiable};
        use RetryPolicy::{Read, Write};

        let table = [
            // 只读：与基线 RetryInterceptor 一致。
            (Read, NotSent, true),
            (Read, NoResponse, true),
            (Read, Other, false),
            // 幂等写：只重试「没发出去」。超时不重试——风控计数是账号级的。
            (Write(Idempotent), NotSent, true),
            (Write(Idempotent), NoResponse, false),
            (Write(Idempotent), Other, false),
            // 可判定与不可重发：一律不重试，连 NotSent 都不放。
            (Write(Verifiable), NotSent, false),
            (Write(Verifiable), NoResponse, false),
            (Write(Verifiable), Other, false),
            (Write(Unsafe), NotSent, false),
            (Write(Unsafe), NoResponse, false),
            (Write(Unsafe), Other, false),
        ];

        for (policy, shape, want) in table {
            assert_eq!(
                should_retry(policy, shape),
                want,
                "{policy:?} + {shape:?} 应当是 {want}"
            );
        }
    }

    /// 只读路径的行为必须与拆分前**完全一致**：拆分是为了给写操作让出
    /// 一条不同的规则，不是顺手改只读的行为。拆分前是
    /// `e.is_connect() || e.is_timeout()`，对应这两格。
    #[test]
    fn read_policy_is_unchanged_by_the_split() {
        assert!(should_retry(RetryPolicy::Read, FailureShape::NotSent));
        assert!(should_retry(RetryPolicy::Read, FailureShape::NoResponse));
        assert!(!should_retry(RetryPolicy::Read, FailureShape::Other));
    }

    #[test]
    fn idempotency_folds_into_a_write_policy() {
        assert_eq!(
            Idempotency::Idempotent.retry_policy(),
            RetryPolicy::Write(Idempotency::Idempotent)
        );
    }
}
