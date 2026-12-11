//! 应用内问题反馈（#794）：载荷的组装、校验、日志脱敏与截断。
//!
//! 反馈交给自建服务（`kilikili-activity` Worker 的 `/api/feedback`），落在
//! 私有存储里，由仓库所有者筛选后再转成公开 issue（所有者 2026-12-11 定）。
//! 请求与响应在 `bili_api::feedback`，离线补发的队列在
//! `bili_store::feedback_queue`；宿主只负责收集平台信息、截图与界面。
//!
//! 规则都在这里，换宿主不用重写：
//! - **载荷形状**（[`Payload`]，`v: 1`）与服务端契约一一对应，字段名是线上协议，
//!   改了要两边同改。
//! - **校验**（[`Draft::validate`]）：描述必填、各字段长度上限，与服务端一致，
//!   让用户在本地就看到原因，而不是提交后收到一个 400。
//! - **脱敏**（[`scrub_log`]）：日志里的 Cookie、`SESSDATA`、`bili_jct`、
//!   `access_key`、取流 URL 的签名、mid、昵称等一律替换。日志即便只给所有者看，
//!   也不该带着能直接登录的凭据离开设备。
//! - **截断**（[`truncate_log`]）：只留最新的一段，上限 [`MAX_LOG_BYTES`]。
//! - **上报哪些设置**（[`REPORTED_SETTINGS`]）：只挑排查播放问题用得上的几项，
//!   不整份上传设置（里面有 WebDAV 地址等私人内容）。
//!
//! **不传账号 id**：载荷里只有「是否登录」。`device_id` 是安装时随机生成的
//! 标识，只用于服务端限频，与 B 站账号无关。

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::{Captures, Regex};
use serde::Serialize;

use crate::redact::CREDENTIAL_KEYS;

/// 提交地址（与 `kilikili-activity` 的路由一致）。
pub const ENDPOINT: &str = "https://kilikili-activity.kakacat.net/api/feedback";

/// 载荷版本。服务端只认这一版。
pub const PAYLOAD_VERSION: u32 = 1;

/// 描述的字数上限（按字符计，与服务端一致）。
pub const MAX_DESCRIPTION_CHARS: usize = 5000;
/// 联系方式的字数上限。
pub const MAX_CONTACT_CHARS: usize = 200;
/// 日志的字节上限。服务端拒收超过 200 KiB 的日志，这里留出余量。
pub const MAX_LOG_BYTES: usize = 192 * 1024;
/// 截图的字节上限（服务端 5 MiB）。宿主压缩后仍超过就不附。
pub const MAX_SCREENSHOT_BYTES: u64 = 5 * 1024 * 1024;
/// 截图长边像素上限：宿主据此缩小，既省流量也让多数截图压到 1 MB 以内。
pub const SCREENSHOT_MAX_EDGE: u32 = 1600;
/// 设备 / 设置里单个字符串的上限（服务端拒收超过 500 字的）。
pub const MAX_FIELD_CHARS: usize = 500;

/// 随反馈上报的设置项：只挑排查播放问题用得上的。键是设置表里的键，
/// 值按存储里的原文上报。新增前先想清楚它会不会带出私人内容。
pub const REPORTED_SETTINGS: &[&str] = &[
    // 插帧档位（#211）
    "player.interp",
    // 超分档位（Anime4K）
    "player.upscale",
    // 硬解
    "hardwareDecoding",
    "enableHA",
    "superResolutionType",
    "videoSync",
    "autosync",
    "audioOutput",
    "preferCodecs",
    "defaultVideoQa",
    "defaultAudioQa",
    "CDNService",
    "enableLog",
];

/// 反馈类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// 问题
    Bug,
    /// 建议
    Suggestion,
}

/// 设备与应用信息。宿主按平台取，取不到的留空。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct DeviceInfo {
    /// 应用版本（`CARGO_PKG_VERSION`）。
    pub app_version: String,
    /// 构建号（Android 的 versionCode；没注入时为 `None`）。
    pub version_code: Option<i64>,
    /// 构建所在 commit（短哈希），没注入时为 `None`。
    pub commit: Option<String>,
    /// `std::env::consts::OS` 的写法：`android` / `ios` / `macos` / `windows` / `linux`。
    pub platform: String,
    /// CPU 架构。
    pub arch: String,
    /// 系统版本，例如 `Android 14 (SDK 34)`。
    pub os_version: Option<String>,
    /// 设备型号，例如 `Xiaomi 23127PN0CC`。
    pub device_model: Option<String>,
    /// 窗口的物理像素尺寸，`宽x高`。
    pub screen: Option<String>,
    /// 缩放因子（每逻辑像素对应的物理像素）。
    pub scale: Option<f32>,
}

/// 用户在反馈页填的与宿主收集的，组装前的样子。
#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    pub kind: Kind,
    pub description: String,
    pub contact: String,
    pub logged_in: bool,
    /// 「附带日志」开着时的原始日志（未脱敏）；关着为 `None`。
    pub log: Option<String>,
}

/// 校验不通过的原因。文案由宿主给。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Invalid {
    /// 描述为空（去掉首尾空白后）。
    EmptyDescription,
    /// 描述超过 [`MAX_DESCRIPTION_CHARS`]。
    DescriptionTooLong,
    /// 联系方式超过 [`MAX_CONTACT_CHARS`]。
    ContactTooLong,
}

impl Draft {
    /// 本地校验，与服务端的规则一致。
    ///
    /// # Errors
    /// 见 [`Invalid`]。
    pub fn validate(&self) -> Result<(), Invalid> {
        let description = self.description.trim();
        if description.is_empty() {
            return Err(Invalid::EmptyDescription);
        }
        if description.chars().count() > MAX_DESCRIPTION_CHARS {
            return Err(Invalid::DescriptionTooLong);
        }
        if self.contact.trim().chars().count() > MAX_CONTACT_CHARS {
            return Err(Invalid::ContactTooLong);
        }
        Ok(())
    }
}

/// 发给服务端的载荷（`v: 1`）。字段名即线上协议。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Payload {
    pub v: u32,
    /// 每次提交随机生成，服务端据此去重：重发、离线补发都不会多出一条。
    pub client_id: String,
    /// 每次安装随机生成，只用于限频。
    pub device_id: String,
    pub kind: Kind,
    pub description: String,
    pub contact: Option<String>,
    pub logged_in: bool,
    /// 客户端时间，Unix 秒。
    pub created_at: i64,
    pub device: DeviceInfo,
    pub settings: BTreeMap<String, String>,
    /// 脱敏、截断后的日志。
    pub log: Option<String>,
}

/// 提交成功：服务端给的反馈编号（`FB-YYYYMMDD-XXXX`）。重发同一个
/// `client_id` 得到的是同一个编号。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    pub id: String,
}

/// 提交失败。决定「存进队列下次补发」还是「直接告诉用户」。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubmitError {
    /// 网络不通、超时、服务端 5xx 或响应认不出：存进队列，下次启动补发。
    Unreachable(String),
    /// 限频：`retry_after` 秒后再试。也存进队列。
    RateLimited { retry_after: u64 },
    /// 服务端认为载荷不合法或太大（400 / 413）：重发也没用，不进队列。
    /// 内容是服务端给的字段名或原因，只用于诊断。
    Rejected(String),
}

impl SubmitError {
    /// 要不要存进离线队列，等下次启动补发。
    #[must_use]
    pub const fn should_queue(&self) -> bool {
        matches!(self, Self::Unreachable(_) | Self::RateLimited { .. })
    }
}

/// 组装载荷时要用到的、宿主提供的上下文。
#[derive(Debug, Clone, Copy)]
pub struct Context<'a> {
    pub client_id: &'a str,
    pub device_id: &'a str,
    pub created_at: i64,
    pub device: &'a DeviceInfo,
    /// [`REPORTED_SETTINGS`] 里各键的当前值（宿主从存储里读出的原文）。
    pub settings: &'a [(String, String)],
    /// 要从日志里抹掉的已知值：当前账号的 mid、昵称、buvid 等。
    pub known_secrets: &'a [String],
}

/// 组装载荷：先校验，再脱敏、截断日志，裁剪各字段。
///
/// # Errors
/// 草稿不合法时返回 [`Invalid`]。
pub fn build(draft: &Draft, ctx: &Context<'_>) -> Result<Payload, Invalid> {
    draft.validate()?;
    let contact = draft.contact.trim();
    let settings = ctx
        .settings
        .iter()
        .filter(|(k, _)| REPORTED_SETTINGS.contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), clip_chars(v, MAX_FIELD_CHARS)))
        .collect();
    Ok(Payload {
        v: PAYLOAD_VERSION,
        client_id: ctx.client_id.to_owned(),
        device_id: ctx.device_id.to_owned(),
        kind: draft.kind,
        description: draft.description.trim().to_owned(),
        contact: (!contact.is_empty()).then(|| contact.to_owned()),
        logged_in: draft.logged_in,
        created_at: ctx.created_at,
        device: clip_device(ctx.device),
        settings,
        log: draft
            .log
            .as_deref()
            .map(|log| prepare_log(log, ctx.known_secrets))
            .filter(|log| !log.trim().is_empty()),
    })
}

/// 日志上传前的样子：先脱敏，再截断。反馈页「查看将要上传的内容」显示的就是它。
#[must_use]
pub fn prepare_log(log: &str, known_secrets: &[String]) -> String {
    truncate_log(&scrub_log(log, known_secrets), MAX_LOG_BYTES)
}

/// 16 字节随机数 → 32 位小写十六进制（`client_id` / `device_id` 的格式）。
/// 随机数由宿主取（领域层不碰平台的随机源）。
#[must_use]
pub fn hex_id(bytes: [u8; 16]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::with_capacity(32), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// 是不是合法的 `client_id` / `device_id`（32 位小写十六进制）。
#[must_use]
pub fn is_hex_id(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// 反馈编号的格式：`FB-YYYYMMDD-XXXX`（XXXX 为 Crockford base32）。
#[must_use]
pub fn is_feedback_id(s: &str) -> bool {
    let Some(rest) = s.strip_prefix("FB-") else {
        return false;
    };
    let Some((date, code)) = rest.split_once('-') else {
        return false;
    };
    date.len() == 8
        && date.bytes().all(|b| b.is_ascii_digit())
        && code.len() == 4
        && code
            .bytes()
            .all(|b| b.is_ascii_digit() || (b.is_ascii_uppercase() && !b"ILOU".contains(&b)))
}

fn clip_device(d: &DeviceInfo) -> DeviceInfo {
    let clip = |s: &str| clip_chars(s, MAX_FIELD_CHARS);
    let clip_opt = |s: &Option<String>| s.as_deref().map(clip);
    DeviceInfo {
        app_version: clip(&d.app_version),
        version_code: d.version_code,
        commit: clip_opt(&d.commit),
        platform: clip(&d.platform),
        arch: clip(&d.arch),
        os_version: clip_opt(&d.os_version),
        device_model: clip_opt(&d.device_model),
        screen: clip_opt(&d.screen),
        scale: d.scale.filter(|s| s.is_finite() && *s > 0.0),
    }
}

fn clip_chars(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => s[..i].to_owned(),
        None => s.to_owned(),
    }
}

// ---------------------------------------------------------------------------
// 脱敏
// ---------------------------------------------------------------------------

/// 替换后的占位。
const MASK: &str = "<redacted>";

/// 除 [`CREDENTIAL_KEYS`] 外，日志里还要按字段名抹掉的：账号标识与签名。
///
/// - `dedeuserid` / `mid` / `uid` / `vmid` / `up_mid`：账号 id（`DedeUserID`
///   在 Cookie 里，`mid` 在接口参数与 JSON 里）。
/// - `access_token`，以及签名：`sign`（APP 签名）、`w_rid`（Wbi 签名）、`upsig`
///   （取流 URL）。取流 URL 的其余参数（`deadline`、`os`…）由 `Rules::media_url`
///   整串去掉；`os` 这类短名不按字段名抹，免得把日志里的 `os=android` 也抹了。
/// - `buvid3` / `buvid4` / `b_nut` / `_uuid` / `bili_ticket`：设备指纹 Cookie。
/// - `uname` / `face`：昵称与头像（头像 URL 能反查到人）。
const EXTRA_KEYS: &[&str] = &[
    "dedeuserid",
    "mid",
    "uid",
    "vmid",
    "up_mid",
    "access_token",
    "sign",
    "w_rid",
    "upsig",
    "buvid3",
    "buvid4",
    "b_nut",
    "_uuid",
    "bili_ticket",
    "bili_jct",
    "csrf_token",
    "uname",
    "face",
    "token",
];

/// 所有按字段名脱敏的键（小写）。
fn sensitive_keys() -> Vec<&'static str> {
    let mut keys: Vec<&str> = CREDENTIAL_KEYS
        .iter()
        .chain(EXTRA_KEYS)
        .copied()
        // 这两个是 header 名，走单独的整行规则。
        .filter(|k| !matches!(*k, "cookie" | "set-cookie" | "authorization"))
        .collect();
    keys.sort_unstable();
    keys.dedup();
    // 长的在前：`dedeuserid__ckmd5` 要先于 `dedeuserid` 匹配。
    keys.sort_by_key(|k| std::cmp::Reverse(k.len()));
    keys
}

fn key_alternation() -> String {
    sensitive_keys()
        .iter()
        .map(|k| regex::escape(k))
        .collect::<Vec<_>>()
        .join("|")
}

/// 脱敏用的一组正则。都是写死的，编译不会失败（[`tests::rules_compile`] 钉着）；
/// 万一失败，[`scrub_log`] 整份日志都不给，而不是带着凭据发出去。
struct Rules {
    /// `Cookie: …` / `Set-Cookie: …` / `Authorization: …` 整个值。
    header_line: Regex,
    /// `Bearer xxx`。
    bearer: Regex,
    /// 取流 CDN 的地址：签名之外的参数也能定位到人（`mid`、IP），整个查询串去掉。
    media_url: Regex,
    /// `key=value`（查询串、Cookie、表单），值到 `& ; , 空白 引号 ) ]` 为止。
    kv_pair: Regex,
    /// JSON 与 Debug 输出里的 `"key": value` / `key: value`。
    json_field: Regex,
    /// 中国大陆手机号（错误文本里偶尔会带出绑定手机）。
    phone: Regex,
    /// 邮箱。
    email: Regex,
    /// 用户目录里的用户名（桌面端的文件路径会带出来）：`/Users/<名>`、
    /// `/home/<名>`、`C:\Users\<名>`。
    home_dir: Regex,
}

impl Rules {
    fn new() -> Result<Self, regex::Error> {
        let keys = key_alternation();
        Ok(Self {
            header_line: Regex::new(
                r#"(?i)\b(cookie|set-cookie|authorization)("?\s*[:=]\s*)("?)[^"\r\n]*"#,
            )?,
            bearer: Regex::new(r"(?i)\bbearer\s+[A-Za-z0-9._~+/=-]+")?,
            media_url: Regex::new(
                r#"(?i)(https?://[^\s/?#"'<>]*(?:bilivideo\.(?:com|cn)|akamaized\.net|mcdn\.bilivideo\.cn|szbdyd\.com|edge\.mountaintoys\.cn|bilicdn\d*\.com|hdslb\.com)[^\s?#"'<>]*)\?[^\s#"'<>]+"#,
            )?,
            kv_pair: Regex::new(&format!(
                r#"(?i)(^|[^A-Za-z0-9_])({keys})(\s*=\s*)([^&;,\s"'<>)\]]+)"#
            ))?,
            json_field: Regex::new(&format!(
                r#"(?i)("?)\b({keys})("?\s*:\s*)("(?:[^"\\]|\\.)*"|[^,\s}}\]]+)"#
            ))?,
            phone: Regex::new(r"(^|[^0-9])(1[3-9][0-9]{9})([^0-9]|$)")?,
            email: Regex::new(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}")?,
            home_dir: Regex::new(
                r#"(?i)((?:^|[^A-Za-z0-9_])(?:/Users|/home|[A-Z]:\\Users|[A-Z]:/Users)[/\\])([^/\\\s"'<>:;]+)"#,
            )?,
        })
    }
}

static RULES: LazyLock<Option<Rules>> = LazyLock::new(|| Rules::new().ok());

/// 规则编译失败时代替整份日志的文字。
const SCRUB_UNAVAILABLE: &str = "<日志脱敏规则不可用，未附日志>";

/// 已知值最短多长才替换：太短（一两个字符的昵称、个位数）会把日志抹得面目全非。
const MIN_KNOWN_SECRET_CHARS: usize = 2;

/// 日志脱敏。
///
/// 按字段名替换（与 [`crate::redact`] 同一思路：凭据没有可靠的内容特征），
/// 外加几类按形状认得出的：Cookie / Authorization 整行、Bearer、取流 CDN 地址的
/// 查询串、手机号、邮箱、用户目录里的用户名；最后把宿主给的已知值（当前账号的 mid、昵称、buvid）
/// 原样出现的地方也替换掉——日志里的昵称往往不带字段名。
///
/// 宁可多抹：抹多了只是排查时少一点信息，抹少了就是泄漏。
#[must_use]
pub fn scrub_log(log: &str, known_secrets: &[String]) -> String {
    let Some(r) = RULES.as_ref() else {
        return SCRUB_UNAVAILABLE.to_owned();
    };
    let mut out = r
        .header_line
        .replace_all(log, |c: &Captures<'_>| {
            format!("{}{}{}{MASK}", &c[1], &c[2], &c[3])
        })
        .into_owned();
    out = r.bearer.replace_all(&out, "Bearer <redacted>").into_owned();
    out = r.media_url.replace_all(&out, "$1?<redacted>").into_owned();
    out = r
        .kv_pair
        .replace_all(&out, |c: &Captures<'_>| {
            format!("{}{}{}{MASK}", &c[1], &c[2], &c[3])
        })
        .into_owned();
    out = r
        .json_field
        .replace_all(&out, |c: &Captures<'_>| {
            let quoted = c[4].starts_with('"');
            let value = if quoted { "\"<redacted>\"" } else { MASK };
            format!("{}{}{}{value}", &c[1], &c[2], &c[3])
        })
        .into_owned();
    out = r.phone.replace_all(&out, "${1}<phone>${3}").into_owned();
    out = r.email.replace_all(&out, "<email>").into_owned();
    out = r.home_dir.replace_all(&out, "${1}<user>").into_owned();
    let mut known: Vec<&str> = known_secrets
        .iter()
        .map(|s| s.trim())
        .filter(|s| s.chars().count() >= MIN_KNOWN_SECRET_CHARS && *s != MASK)
        .collect();
    // 长的先换：昵称「abc123」里含着 mid「123」时，先换掉整个昵称。
    known.sort_by_key(|s| std::cmp::Reverse(s.len()));
    known.dedup();
    for secret in known {
        out = out.replace(secret, MASK);
    }
    out
}

/// 截断到 `max` 字节以内，只留开头一段（日志文本新的在前），在字符边界与
/// 行边界上切，末尾注明截掉了多少。
#[must_use]
pub fn truncate_log(log: &str, max: usize) -> String {
    if log.len() <= max {
        return log.to_owned();
    }
    let note = format!("\n…（日志过长，已截断，原 {} 字节）", log.len());
    let budget = max.saturating_sub(note.len());
    let mut end = budget.min(log.len());
    while end > 0 && !log.is_char_boundary(end) {
        end -= 1;
    }
    // 尽量在行尾切，切出来的最后一行不是半截。
    if let Some(nl) = log[..end].rfind('\n').filter(|&nl| nl > end / 2) {
        end = nl;
    }
    format!("{}{note}", &log[..end])
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn draft(description: &str) -> Draft {
        Draft {
            kind: Kind::Bug,
            description: description.to_owned(),
            contact: String::new(),
            logged_in: true,
            log: None,
        }
    }

    #[test]
    fn rules_compile() {
        assert!(Rules::new().is_ok());
    }

    #[test]
    fn validate_rules() {
        assert_eq!(draft("  \n ").validate(), Err(Invalid::EmptyDescription));
        assert_eq!(draft("能用").validate(), Ok(()));
        let long = "字".repeat(MAX_DESCRIPTION_CHARS + 1);
        assert_eq!(draft(&long).validate(), Err(Invalid::DescriptionTooLong));
        let exact = "字".repeat(MAX_DESCRIPTION_CHARS);
        assert_eq!(draft(&exact).validate(), Ok(()));
        let mut d = draft("x");
        d.contact = "q".repeat(MAX_CONTACT_CHARS + 1);
        assert_eq!(d.validate(), Err(Invalid::ContactTooLong));
    }

    #[test]
    fn hex_ids() {
        let id = hex_id([0xab; 16]);
        assert_eq!(id.len(), 32);
        assert!(is_hex_id(&id));
        assert!(!is_hex_id("ABAB"));
        assert!(!is_hex_id(&"g".repeat(32)));
    }

    #[test]
    fn feedback_ids() {
        assert!(is_feedback_id("FB-20261211-7K3Q"));
        assert!(!is_feedback_id("FB-20261211-7K3O"));
        assert!(!is_feedback_id("FB-2026121-7K3Q"));
        assert!(!is_feedback_id("XX-20261211-7K3Q"));
        assert!(!is_feedback_id("FB-20261211-7k3q"));
    }

    #[test]
    fn build_trims_filters_and_scrubs() {
        let mut d = draft("  播放黑屏  ");
        d.contact = "  ".to_owned();
        d.log = Some("cookie: SESSDATA=abc; bili_jct=def\nmid=12345".to_owned());
        let device = DeviceInfo {
            app_version: "0.2.0".to_owned(),
            platform: "android".to_owned(),
            scale: Some(f32::NAN),
            ..DeviceInfo::default()
        };
        let settings = vec![
            ("player.interp".to_owned(), "auto".to_owned()),
            ("webdavUri".to_owned(), "https://secret.example".to_owned()),
        ];
        let known = vec!["12345".to_owned()];
        let ctx = Context {
            client_id: "c",
            device_id: "d",
            created_at: 1,
            device: &device,
            settings: &settings,
            known_secrets: &known,
        };
        let p = build(&d, &ctx).expect("合法");
        assert_eq!(p.description, "播放黑屏");
        assert_eq!(p.contact, None);
        assert_eq!(p.device.scale, None);
        assert_eq!(p.settings.len(), 1, "只上报白名单里的设置");
        let log = p.log.expect("有日志");
        assert!(!log.contains("abc") && !log.contains("def") && !log.contains("12345"));
    }

    #[test]
    fn empty_log_after_scrub_is_dropped() {
        let mut d = draft("x");
        d.log = Some("   ".to_owned());
        let device = DeviceInfo::default();
        let ctx = Context {
            client_id: "c",
            device_id: "d",
            created_at: 1,
            device: &device,
            settings: &[],
            known_secrets: &[],
        };
        assert_eq!(build(&d, &ctx).expect("合法").log, None);
    }

    #[test]
    fn payload_json_shape() {
        let device = DeviceInfo::default();
        let ctx = Context {
            client_id: "c",
            device_id: "d",
            created_at: 7,
            device: &device,
            settings: &[],
            known_secrets: &[],
        };
        let mut d = draft("x");
        d.kind = Kind::Suggestion;
        let json = serde_json::to_value(build(&d, &ctx).expect("合法")).expect("可序列化");
        assert_eq!(json["v"], 1);
        assert_eq!(json["kind"], "suggestion");
        assert_eq!(json["contact"], serde_json::Value::Null);
        assert_eq!(json["log"], serde_json::Value::Null);
        assert_eq!(json["created_at"], 7);
        assert!(json["device"].is_object());
        assert!(json["settings"].is_object());
    }

    #[test]
    fn scrub_header_lines() {
        let s = scrub_log(
            "Cookie: SESSDATA=a%2Cb; bili_jct=c\nset-cookie: x=y\nAuthorization: Bearer t0k",
            &[],
        );
        assert_eq!(
            s,
            "Cookie: <redacted>\nset-cookie: <redacted>\nAuthorization: <redacted>"
        );
    }

    #[test]
    fn scrub_query_and_json() {
        let s = scrub_log(
            r#"GET /x?access_key=AK&ts=1&sign=SG {"mid":123,"uname":"小明","code":0} buvid3=B3"#,
            &[],
        );
        assert!(
            s.contains("access_key=<redacted>&ts=1&sign=<redacted>"),
            "{s}"
        );
        assert!(
            s.contains(r#""mid":<redacted>,"uname":"<redacted>","code":0"#),
            "{s}"
        );
        assert!(s.contains("buvid3=<redacted>"), "{s}");
    }

    #[test]
    fn scrub_does_not_eat_lookalike_keys() {
        // `os` 是取流签名参数，但 `pos=` / `videos=` 不该被当成它。
        let s = scrub_log("pos=3&videos=2&midnight=1", &[]);
        assert_eq!(s, "pos=3&videos=2&midnight=1");
    }

    #[test]
    fn scrub_media_url_query() {
        let s = scrub_log(
            "open https://upos-sz-mirrorcos.bilivideo.com/upgcxcode/1/2/3/3-1-30080.m4s?e=ig8&uipk=5&deadline=1&upsig=ff&mid=9 failed",
            &[],
        );
        assert_eq!(
            s,
            "open https://upos-sz-mirrorcos.bilivideo.com/upgcxcode/1/2/3/3-1-30080.m4s?<redacted> failed"
        );
    }

    #[test]
    fn scrub_known_secrets_longest_first() {
        let s = scrub_log(
            "昵称 abc123 与 mid 123 / x",
            &["123".to_owned(), "abc123".to_owned(), "x".to_owned()],
        );
        assert_eq!(s, "昵称 <redacted> 与 mid <redacted> / x");
    }

    #[test]
    fn scrub_phone_and_email() {
        let s = scrub_log("绑定 13812345678，邮箱 a.b@c.com；id 113812345678901", &[]);
        assert_eq!(s, "绑定 <phone>，邮箱 <email>；id 113812345678901");
    }

    #[test]
    fn scrub_home_dirs() {
        let s = scrub_log(
            "open /Users/alice/Movies/a.mp4; C:\\Users\\Bob\\x; /home/carol/.config; /Users/Shared",
            &[],
        );
        assert_eq!(
            s,
            "open /Users/<user>/Movies/a.mp4; C:\\Users\\<user>\\x; /home/<user>/.config; /Users/<user>"
        );
    }

    #[test]
    fn truncate_keeps_head_on_char_and_line_boundary() {
        let log = "第一行\n".repeat(1000);
        let out = truncate_log(&log, 200);
        assert!(out.len() <= 200, "{}", out.len());
        assert!(out.ends_with(&format!("原 {} 字节）", log.len())));
        assert!(out.starts_with("第一行\n"));
        let body = out.split("\n…").next().unwrap_or_default();
        assert!(body.lines().all(|l| l == "第一行"), "{body}");
        assert_eq!(truncate_log("短", 200), "短");
    }
}
