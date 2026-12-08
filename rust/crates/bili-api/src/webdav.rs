//! WebDAV 设置备份与恢复（#613）。
//!
//! 照基线 `v0.1.0:lib/pages/webdav/webdav.dart` 与它用的 `webdav_client` 包：
//!
//! - **目录**：设置里的 `webdavDirectory` 补上结尾 `/` 再接应用名
//!   （`/` → `/KiliKili`），连接时逐级 `MKCOL` 建好：先整条建，服务端回 409
//!   （父目录不在）再从根往下一级级建，201 / 405（已存在）都算成功。
//! - **文件**：`kilikili_settings_<平台>.json`（平台见
//!   `bili_store::backup::platform_name`），备份时先 `DELETE`（失败不管）再
//!   `PUT`；恢复是 `GET`。读写前先 `OPTIONS`（Depth: 0）探一次，基线就这么做，
//!   顺带把认证方式探出来。
//! - **认证**：第一次不带认证，服务端回 401 时按 `WWW-Authenticate` 选 Digest
//!   （优先）或 Basic，带上重发；Digest 的 nonce 过期（`stale=true`）时换新的
//!   再发一次。
//! - **超时**：连接、读各 12 秒（基线 connect / send / receive 各 12 秒）。
//!
//! 与基线的差异（都是修 `webdav_client` 的毛病，不改用户可见的行为）：
//!
//! - 基线把 `WWW-Authenticate` 整个转成小写后再取 nonce / realm，大小写敏感的
//!   nonce 会被改坏；这里只对方案名不区分大小写。
//! - Digest 的 `uri` 用实际请求的路径（含服务地址里的路径前缀），`nc` 写成
//!   RFC 7616 要求的 8 位十六进制；基线用相对路径、写 `nc=1`。
//! - `OPTIONS` 接受任意 2xx（基线只认 200，回 204 的服务端会被误判失败）。
//! - 不缓存连接：每次操作都重新逐级建目录（多一两个 `MKCOL`）。基线按配置缓存
//!   客户端，换来的只是省掉这一两个请求，而缓存要宿主额外持有状态。
//!
//! 设置 JSON 的形状与导入规则在 `bili_store::backup`；这里只搬字节。

use bili_domain::settings::Settings;

/// 应用名（基线 `Constants.appName`），WebDAV 目录下再建这一层。
pub const APP_DIR: &str = "KiliKili";

/// 连接 / 读超时。
pub const TIMEOUT_SECS: u64 = 12;

/// 设置里的 WebDAV 配置。
#[derive(Clone, PartialEq, Eq)]
pub struct WebDavConfig {
    pub uri: String,
    pub username: String,
    pub password: String,
    /// 设置里填的目录（还没接应用名）。
    pub directory: String,
}

impl std::fmt::Debug for WebDavConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // 密码不进日志；地址与用户名排查要用。
        f.debug_struct("WebDavConfig")
            .field("uri", &self.uri)
            .field("username", &self.username)
            .field("directory", &self.directory)
            .finish_non_exhaustive()
    }
}

impl WebDavConfig {
    /// 从设置表读（键名同基线 `SettingBoxKey.webdav*`）。
    #[must_use]
    pub fn from_settings(s: &Settings) -> Self {
        Self {
            uri: s.string("webdavUri"),
            username: s.string("webdavUsername"),
            password: s.string("webdavPassword"),
            directory: s.string("webdavDirectory"),
        }
    }

    /// 实际使用的远端目录：设置里的目录补 `/` 再接应用名。
    #[must_use]
    pub fn remote_dir(&self) -> String {
        let mut d = self.directory.clone();
        if !d.ends_with('/') {
            d.push('/');
        }
        d.push_str(APP_DIR);
        d
    }

    /// 备份文件的远端路径。
    #[must_use]
    pub fn backup_path(&self, platform_name: &str) -> String {
        format!("{}/{}", self.remote_dir(), backup_file_name(platform_name))
    }
}

/// 备份文件名：同一目录下桌面、平板、手机各一份。
#[must_use]
pub fn backup_file_name(platform_name: &str) -> String {
    format!("kilikili_settings_{platform_name}.json")
}

/// `webdav_client` 的 `fixSlashes`：补前后 `/`。
fn fix_slashes(path: &str) -> String {
    let mut s = String::with_capacity(path.len() + 2);
    if !path.starts_with('/') {
        s.push('/');
    }
    s.push_str(path);
    if !s.ends_with('/') {
        s.push('/');
    }
    s
}

/// `webdav_client` 的 `join`：去掉左边结尾的 `/`、右边开头的 `/`，中间放一个。
fn join(base: &str, path: &str) -> String {
    format!(
        "{}/{}",
        base.trim_end_matches('/'),
        path.trim_start_matches('/')
    )
}

/// 逐级建目录时，从根往下的每一级（都带结尾 `/`）。
fn ancestors(path: &str) -> Vec<String> {
    let mut sub = String::from("/");
    let mut out = Vec::new();
    for seg in path.split('/').filter(|s| !s.is_empty()) {
        sub.push_str(seg);
        sub.push('/');
        out.push(sub.clone());
    }
    out
}

/// 文件的父目录（到最后一个 `/` 为止）；在根下时为 `None`。
fn parent_dir(path: &str) -> Option<&str> {
    let p = &path[..path.rfind('/').map_or(0, |i| i + 1)];
    (!p.is_empty() && p != "/").then_some(p)
}

/// 失败的原因。`Display` 是给用户看的提示里的那一段。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebDavError {
    BadUri(String),
    Network(String),
    Status(u16),
}

impl std::fmt::Display for WebDavError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadUri(e) => write!(f, "地址不合法：{e}"),
            Self::Network(e) => write!(f, "网络错误：{e}"),
            Self::Status(s) => write!(f, "服务器返回 {s}"),
        }
    }
}

impl std::error::Error for WebDavError {}

// ------------------------------------------------------------------ 认证

/// 服务端要求的认证方式。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Auth {
    None,
    Basic,
    Digest(DigestChallenge),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct DigestChallenge {
    realm: String,
    nonce: String,
    /// 服务端给的 qop 里有 `auth` 时为 `Some("auth")`；没给为 `None`。
    qop: Option<String>,
    opaque: Option<String>,
    /// `MD5` 或 `MD5-sess`；别的算法不支持。
    sess: bool,
}

/// 从一串 `WWW-Authenticate` 里选认证方式：有 Digest 用 Digest，否则 Basic。
fn pick_auth<'a>(challenges: impl IntoIterator<Item = &'a str>) -> Option<Auth> {
    let mut basic = false;
    for c in challenges {
        let (scheme, rest) = c.trim().split_once(' ').unwrap_or((c.trim(), ""));
        if scheme.eq_ignore_ascii_case("digest") {
            return parse_digest(rest).map(Auth::Digest);
        }
        basic |= scheme.eq_ignore_ascii_case("basic");
    }
    basic.then_some(Auth::Basic)
}

/// 是否是 `stale=true` 的 Digest 质询（nonce 过期，换新的重发即可）。
fn is_stale<'a>(challenges: impl IntoIterator<Item = &'a str>) -> bool {
    challenges.into_iter().any(|c| {
        auth_params(c)
            .iter()
            .any(|(k, v)| k.eq_ignore_ascii_case("stale") && v.eq_ignore_ascii_case("true"))
    })
}

/// `k=v, k="v, 带逗号"` 形式的参数表。
fn auth_params(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut chars = s.chars().peekable();
    loop {
        while chars.peek().is_some_and(|c| *c == ',' || c.is_whitespace()) {
            chars.next();
        }
        let mut key = String::new();
        while let Some(&c) = chars.peek() {
            if c == '=' || c == ',' {
                break;
            }
            key.push(c);
            chars.next();
        }
        if chars.next_if_eq(&'=').is_none() {
            // 没有值的片段（如方案名）跳过。
            if chars.peek().is_none() {
                break;
            }
            continue;
        }
        let mut val = String::new();
        if chars.next_if_eq(&'"').is_some() {
            while let Some(c) = chars.next() {
                match c {
                    '"' => break,
                    '\\' => val.extend(chars.next()),
                    _ => val.push(c),
                }
            }
        } else {
            while let Some(&c) = chars.peek() {
                if c == ',' {
                    break;
                }
                val.push(c);
                chars.next();
            }
        }
        // 「Digest realm=…」：方案名和第一个键之间只有空格，取最后一个词。
        let key = key.split_whitespace().last().unwrap_or_default().to_owned();
        out.push((key, val.trim().to_owned()));
        if chars.peek().is_none() {
            break;
        }
    }
    out
}

fn parse_digest(params: &str) -> Option<DigestChallenge> {
    let mut d = DigestChallenge::default();
    for (k, v) in auth_params(params) {
        match k.to_ascii_lowercase().as_str() {
            "realm" => d.realm = v,
            "nonce" => d.nonce = v,
            "opaque" => d.opaque = Some(v),
            "qop" => {
                if v.split(',').any(|q| q.trim().eq_ignore_ascii_case("auth")) {
                    d.qop = Some("auth".to_owned());
                }
            }
            "algorithm" => {
                if v.eq_ignore_ascii_case("md5-sess") {
                    d.sess = true;
                } else if !v.eq_ignore_ascii_case("md5") {
                    return None;
                }
            }
            _ => {}
        }
    }
    Some(d)
}

fn md5_hex(s: &str) -> String {
    use md5::{Digest, Md5};
    Md5::digest(s.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Digest 的 `Authorization` 头（RFC 7616，MD5 / MD5-sess，qop=auth 或无）。
fn digest_header(
    d: &DigestChallenge,
    user: &str,
    pwd: &str,
    method: &str,
    uri: &str,
    cnonce: &str,
) -> String {
    const NC: &str = "00000001";
    let mut ha1 = md5_hex(&format!("{user}:{}:{pwd}", d.realm));
    if d.sess {
        ha1 = md5_hex(&format!("{ha1}:{}:{cnonce}", d.nonce));
    }
    let ha2 = md5_hex(&format!("{method}:{uri}"));
    let response = match &d.qop {
        Some(q) => md5_hex(&format!("{ha1}:{}:{NC}:{cnonce}:{q}:{ha2}", d.nonce)),
        None => md5_hex(&format!("{ha1}:{}:{ha2}", d.nonce)),
    };
    let mut h = format!(
        r#"Digest username="{user}", realm="{}", nonce="{}", uri="{uri}", response="{response}""#,
        d.realm, d.nonce
    );
    if d.sess {
        h.push_str(", algorithm=MD5-sess");
    }
    if let Some(q) = &d.qop {
        h.push_str(&format!(r#", qop={q}, nc={NC}, cnonce="{cnonce}""#));
    }
    if let Some(o) = &d.opaque {
        h.push_str(&format!(r#", opaque="{o}""#));
    }
    h
}

/// 16 位十六进制的客户端随机数。不用于安全边界之外的东西（Digest 的 cnonce
/// 只要求每次不同、难猜），取时间与计数器的 md5，不为此引随机数库。
fn cnonce() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    md5_hex(&format!("{now}:{n}:{:p}", &COUNTER))[..16].to_owned()
}

#[cfg(feature = "reqwest-transport")]
pub use client::WebDavClient;

#[cfg(feature = "reqwest-transport")]
mod client {
    use std::sync::Mutex;
    use std::time::Duration;

    use base64::Engine as _;
    use reqwest::{Method, StatusCode};

    use super::{
        Auth, TIMEOUT_SECS, WebDavConfig, WebDavError, ancestors, cnonce, digest_header,
        fix_slashes, is_stale, join, parent_dir, pick_auth,
    };

    /// 连上并建好目录的 WebDAV 客户端。
    #[derive(Debug)]
    pub struct WebDavClient {
        http: reqwest::Client,
        base: String,
        user: String,
        pwd: String,
        dir: String,
        auth: Mutex<Auth>,
    }

    fn net(e: &reqwest::Error) -> WebDavError {
        WebDavError::Network(e.to_string())
    }

    fn method(name: &str) -> Method {
        Method::from_bytes(name.as_bytes()).unwrap_or(Method::GET)
    }

    impl WebDavClient {
        /// 连接：建客户端并逐级建好远端目录。「测试连接」就是它。
        ///
        /// # Errors
        /// 地址不合法、网络失败、认证失败或建目录被拒。
        pub async fn connect(config: &WebDavConfig) -> Result<Self, WebDavError> {
            let base = if config.uri.ends_with('/') {
                config.uri.clone()
            } else {
                format!("{}/", config.uri)
            };
            url::Url::parse(&base).map_err(|e| WebDavError::BadUri(e.to_string()))?;
            let http = reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(TIMEOUT_SECS))
                .read_timeout(Duration::from_secs(TIMEOUT_SECS))
                .build()
                .map_err(|e| net(&e))?;
            let client = Self {
                http,
                base,
                user: config.username.clone(),
                pwd: config.password.clone(),
                dir: config.remote_dir(),
                auth: Mutex::new(Auth::None),
            };
            client.mkdir_all(&client.dir.clone()).await?;
            Ok(client)
        }

        /// 远端目录（已接应用名）。
        #[must_use]
        pub fn dir(&self) -> &str {
            &self.dir
        }

        /// 备份：先删旧文件（失败不管），再写。
        ///
        /// # Errors
        /// 写入失败。
        pub async fn backup(&self, file_name: &str, data: Vec<u8>) -> Result<(), WebDavError> {
            let path = format!("{}/{file_name}", self.dir);
            let _ = self.remove(&path).await;
            self.write(&path, data).await
        }

        /// 恢复：读回备份文件。
        ///
        /// # Errors
        /// 文件不存在或读取失败。
        pub async fn restore(&self, file_name: &str) -> Result<Vec<u8>, WebDavError> {
            let path = format!("{}/{file_name}", self.dir);
            self.read(&path).await
        }

        async fn mkdir_all(&self, path: &str) -> Result<(), WebDavError> {
            let path = fix_slashes(path);
            let status = self.send("MKCOL", &path, &[], None).await?.status();
            match status.as_u16() {
                201 | 405 => Ok(()),
                409 => {
                    for sub in ancestors(&path) {
                        let s = self.send("MKCOL", &sub, &[], None).await?.status();
                        if !matches!(s.as_u16(), 201 | 405) {
                            return Err(WebDavError::Status(s.as_u16()));
                        }
                    }
                    Ok(())
                }
                s => Err(WebDavError::Status(s)),
            }
        }

        async fn remove(&self, path: &str) -> Result<(), WebDavError> {
            let s = self.send("DELETE", path, &[], None).await?.status();
            match s.as_u16() {
                200 | 204 | 404 => Ok(()),
                s => Err(WebDavError::Status(s)),
            }
        }

        async fn probe(&self, path: &str) -> Result<(), WebDavError> {
            let s = self
                .send("OPTIONS", path, &[("depth", "0")], None)
                .await?
                .status();
            if s.is_success() {
                Ok(())
            } else {
                Err(WebDavError::Status(s.as_u16()))
            }
        }

        async fn write(&self, path: &str, data: Vec<u8>) -> Result<(), WebDavError> {
            self.probe(path).await?;
            if let Some(parent) = parent_dir(path) {
                self.mkdir_all(parent).await?;
            }
            let s = self
                .send(
                    "PUT",
                    path,
                    &[("content-type", "application/octet-stream")],
                    Some(data),
                )
                .await?
                .status();
            match s.as_u16() {
                200 | 201 | 204 => Ok(()),
                s => Err(WebDavError::Status(s)),
            }
        }

        async fn read(&self, path: &str) -> Result<Vec<u8>, WebDavError> {
            self.probe(path).await?;
            let resp = self.send("GET", path, &[], None).await?;
            if resp.status() != StatusCode::OK {
                return Err(WebDavError::Status(resp.status().as_u16()));
            }
            Ok(resp.bytes().await.map_err(|e| net(&e))?.to_vec())
        }

        /// 发一次请求；401 时按质询换认证方式重发（至多两次）。
        async fn send(
            &self,
            name: &str,
            path: &str,
            headers: &[(&str, &str)],
            body: Option<Vec<u8>>,
        ) -> Result<reqwest::Response, WebDavError> {
            let url = url::Url::parse(&join(&self.base, path))
                .map_err(|e| WebDavError::BadUri(e.to_string()))?;
            let mut retried = 0;
            loop {
                let auth = self.auth.lock().map_or(Auth::None, |a| a.clone());
                let mut req = self.http.request(method(name), url.clone());
                for (k, v) in headers {
                    req = req.header(*k, *v);
                }
                match &auth {
                    Auth::None => {}
                    Auth::Basic => {
                        let token = base64::engine::general_purpose::STANDARD
                            .encode(format!("{}:{}", self.user, self.pwd));
                        req = req.header("authorization", format!("Basic {token}"));
                    }
                    Auth::Digest(d) => {
                        let uri = match url.query() {
                            Some(q) => format!("{}?{q}", url.path()),
                            None => url.path().to_owned(),
                        };
                        req = req.header(
                            "authorization",
                            digest_header(d, &self.user, &self.pwd, name, &uri, &cnonce()),
                        );
                    }
                }
                if let Some(b) = &body {
                    req = req.body(b.clone());
                }
                let resp = req.send().await.map_err(|e| net(&e))?;
                if resp.status() != StatusCode::UNAUTHORIZED || retried >= 2 {
                    return Ok(resp);
                }
                let challenges: Vec<String> = resp
                    .headers()
                    .get_all("www-authenticate")
                    .iter()
                    .filter_map(|v| v.to_str().ok().map(str::to_owned))
                    .collect();
                let next = match auth {
                    Auth::None => pick_auth(challenges.iter().map(String::as_str)),
                    Auth::Digest(_) if is_stale(challenges.iter().map(String::as_str)) => {
                        pick_auth(challenges.iter().map(String::as_str))
                    }
                    _ => None,
                };
                let Some(next) = next else {
                    return Err(WebDavError::Status(401));
                };
                if let Ok(mut a) = self.auth.lock() {
                    *a = next;
                }
                retried += 1;
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn config(dir: &str) -> WebDavConfig {
        WebDavConfig {
            uri: "https://dav.example/remote.php/dav".to_owned(),
            username: "u".to_owned(),
            password: "p".to_owned(),
            directory: dir.to_owned(),
        }
    }

    #[test]
    fn paths() {
        assert_eq!(config("/").remote_dir(), "/KiliKili");
        assert_eq!(config("/backup").remote_dir(), "/backup/KiliKili");
        assert_eq!(config("").remote_dir(), "/KiliKili");
        assert_eq!(
            config("/a/").backup_path("pad"),
            "/a/KiliKili/kilikili_settings_pad.json"
        );
        assert_eq!(fix_slashes("a/b"), "/a/b/");
        assert_eq!(join("https://h/dav/", "/x/"), "https://h/dav/x/");
        assert_eq!(ancestors("/a/b/"), ["/a/", "/a/b/"]);
        assert_eq!(parent_dir("/a/KiliKili/f.json"), Some("/a/KiliKili/"));
        assert_eq!(parent_dir("/f.json"), None);
        assert!(!format!("{:?}", config("/")).contains("\"p\""));
    }

    #[test]
    fn default_settings_give_default_dir() {
        use bili_domain::settings::{HostPlatform, Settings};
        let c = WebDavConfig::from_settings(&Settings::new(HostPlatform::current()));
        assert_eq!(c.uri, "");
        assert_eq!(c.remote_dir(), "/KiliKili");
    }

    #[test]
    fn auth_choice() {
        assert_eq!(pick_auth(["Basic realm=\"x\""]), Some(Auth::Basic));
        assert_eq!(pick_auth(["Bearer"]), None);
        let Some(Auth::Digest(d)) = pick_auth([
            "Basic realm=\"x\"",
            r#"Digest realm="R, 1", nonce="AbC", qop="auth,auth-int", opaque="O""#,
        ]) else {
            panic!("应选 Digest");
        };
        assert_eq!(d.realm, "R, 1");
        assert_eq!(d.nonce, "AbC"); // 大小写保留
        assert_eq!(d.qop.as_deref(), Some("auth"));
        assert_eq!(d.opaque.as_deref(), Some("O"));
        assert!(is_stale([r#"Digest realm="r", nonce="n", stale=TRUE"#]));
        assert!(!is_stale([r#"Digest realm="r", nonce="n""#]));
        assert_eq!(pick_auth([r#"Digest realm="r", algorithm=SHA-256"#]), None);
    }

    #[test]
    fn digest_matches_rfc2617_example() {
        let d = DigestChallenge {
            realm: "testrealm@host.com".to_owned(),
            nonce: "dcd98b7102dd2f0e8b11d0f600bfb0c093".to_owned(),
            qop: Some("auth".to_owned()),
            opaque: Some("5ccc069c403ebaf9f0171e9517f40e41".to_owned()),
            sess: false,
        };
        let h = digest_header(
            &d,
            "Mufasa",
            "Circle Of Life",
            "GET",
            "/dir/index.html",
            "0a4f113b",
        );
        assert!(
            h.contains(r#"response="6629fae49393a05397450978507c4ef1""#),
            "{h}"
        );
        assert!(h.contains("nc=00000001"));
        assert_eq!(cnonce().len(), 16);
        assert_ne!(cnonce(), cnonce());
    }
}
