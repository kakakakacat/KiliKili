//! 内置网页页的判定（基线 `v0.1.0:lib/pages/webview/view.dart`、
//! `v0.1.0:lib/utils/linux_cookie_manager.dart`，#661）。
//!
//! 宿主（Slint）只管把系统 WebView 摆出来、把事件交过来；下面这些「协议没规定、
//! 但换宿主也得一样」的决定都在这里：
//!
//! - 打开前的地址规整（基线 `http2https`）；
//! - UA 类型参数（基线 `uaType`：`pc` / `mob` / 其余按平台）；
//! - 是不是 B 站域名、要注入哪些 cookie、注入脚本长什么样；
//! - 页面里发起的导航怎么办：能路由的交给 [`crate::link_route`]，外部 scheme
//!   先确认，其余放行（基线 `shouldOverrideUrlLoading`）；
//! - 按当前地址注入的页面脚本（笔记页的两个按钮、直播页隐藏「打开 App」）与
//!   脚本发回来的消息；
//! - 下载请求的文件名。

use serde::Serialize;
use url::Url;

use crate::account::Account;
use crate::link_route::{self, LinkContext, Route};

/// 桌面 UA（基线 `BrowserUa.pc`）。
pub const PC_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/15.2 Safari/605.1.15";

/// 移动端 UA（基线 `BrowserUa.mob`）。
pub const MOBILE_UA: &str = "Mozilla/5.0 (Linux; Android 10; SM-G975F) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/91.0.4472.101 Mobile Safari/537.36";

/// 网页页的 UA 类型（基线路由参数 `uaType`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub enum UaType {
    /// `uaType=pc`。
    Pc,
    /// `uaType=mob`。
    Mob,
    /// 没给或认不出：按平台（基线 `BrowserUa.platform`）。
    #[default]
    Platform,
}

impl UaType {
    /// 路由参数 → 类型。
    #[must_use]
    pub fn from_param(param: Option<&str>) -> Self {
        match param {
            Some("pc") => Self::Pc,
            Some("mob") => Self::Mob,
            _ => Self::Platform,
        }
    }

    /// 实际用的 UA。`is_mobile`：宿主是不是手机 / 平板（基线
    /// `PlatformUtils.isMobile`）。
    #[must_use]
    pub fn user_agent(self, is_mobile: bool) -> &'static str {
        match self {
            Self::Pc => PC_UA,
            Self::Mob => MOBILE_UA,
            Self::Platform if is_mobile => MOBILE_UA,
            Self::Platform => PC_UA,
        }
    }
}

/// 打开前规整地址：开头的 `http:` + `//` 或单独的 `//` 换成 `https://`
/// （基线 `http2https`，正则 `^(http:)?//`，不区分大小写）。
#[must_use]
pub fn normalize_url(url: &str) -> String {
    if url.starts_with("//") {
        return format!("https:{url}");
    }
    if url
        .get(..7)
        .is_some_and(|p| p.eq_ignore_ascii_case("http://"))
    {
        return format!("https://{}", &url[7..]);
    }
    url.to_owned()
}

/// 是不是 B 站域名：`bilibili.com` 本身或它的子域名（基线
/// `LinuxCookieManager.isBiliDomain`）。解析不了的不算。
#[must_use]
pub fn is_bili_domain(url: &str) -> bool {
    let Ok(uri) = Url::parse(url) else {
        return false;
    };
    let Some(host) = uri.host_str() else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    host == "bilibili.com" || host.ends_with(".bilibili.com")
}

/// 注入给网页的一条 cookie。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WebCookie {
    pub name: String,
    pub value: String,
    /// 一律以 `.` 开头，对子域名生效。
    pub domain: String,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
}

/// 账号的 cookie 变成网页要的样子（基线 `setWebCookie` / `generateCookieInjectionJs`）。
///
/// 基线账号里的 cookie 一律是 `setBiliDomain()` 过的：域 `.bilibili.com`、
/// 路径 `/`、非 HttpOnly、非 Secure。**取出的是凭据。**
#[must_use]
pub fn web_cookies(account: &Account) -> Vec<WebCookie> {
    account
        .cookies()
        .map(|(name, value)| WebCookie {
            name: name.to_owned(),
            value: value.to_owned(),
            domain: ".bilibili.com".to_owned(),
            path: "/".to_owned(),
            secure: false,
            http_only: false,
        })
        .collect()
}

/// 用 `document.cookie` 写 cookie 的脚本（基线
/// `LinuxCookieManager.generateCookieInjectionJs`）。没有 cookie 时为空串。
///
/// 宿主在系统 cookie 接口之外再把它作为初始化脚本注入，免得首个请求赶在
/// 原生接口写完之前发出。**脚本里是凭据，别打日志。**
#[must_use]
pub fn cookie_injection_js(cookies: &[WebCookie]) -> String {
    if cookies.is_empty() {
        return String::new();
    }
    let items = cookies
        .iter()
        .map(|c| {
            let domain = if c.domain.starts_with('.') {
                c.domain.clone()
            } else {
                format!(".{}", c.domain)
            };
            format!(
                "{{\"name\":{},\"value\":{},\"domain\":{},\"path\":{},\"secure\":{}}}",
                js_string(&c.name),
                js_string(&c.value),
                js_string(&domain),
                js_string(if c.path.is_empty() { "/" } else { &c.path }),
                c.secure
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r"(function() {{
  try {{
    var cookies = [{items}];
    for (var i = 0; i < cookies.length; i++) {{
      var c = cookies[i];
      var str = c.name + '=' + c.value + '; path=' + (c.path || '/') + '; domain=' + c.domain + '; max-age=31536000; SameSite=Lax';
      if (c.secure) str += '; Secure';
      document.cookie = str;
    }}
  }} catch (e) {{
    console.error('[KiliKili] Cookie injection error:', e);
  }}
}})();
"
    )
}

/// JSON 字符串字面量（同时是合法的 JS 字符串）。
fn js_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            // `</script>` 与 JS 里的行分隔符。
            '<' => out.push_str("\\u003c"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// 页面里发起的一次导航怎么办（基线 `shouldOverrideUrlLoading`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Navigation {
    /// 放行，网页自己加载。
    Allow,
    /// 应用内接手（[`Route::handled`]）：取消这次导航，宿主按路由开页面。
    Route(Route),
    /// 外部 scheme（`bilibili://`、`weixin://`…）：取消，先问用户要不要交给
    /// 系统打开（基线 SnackBar「当前网页将要打开外部链接，是否打开」）。
    ConfirmExternal(String),
}

/// 判一次导航。
///
/// - `in_app`：基线 `inApp`（`PageUtils.inAppWebview` 打开的网页）：不走链接
///   路由，网页里点什么都留在网页里；
/// - 先按链接路由认（`selfHandle`：认不出的不提示、不另开网页），认出来的
///   应用内打开；
/// - 再看是不是 `http(s)://` 以外的 `xxx://`，是就先确认；
/// - 其余放行。
///
/// `b23.tv` 短链要联网展开：这里放行，让网页自己跟跳转，跳到的地址会再判一次。
#[must_use]
pub fn navigation(url: &str, in_app: bool) -> Navigation {
    if !in_app {
        let ctx = LinkContext {
            self_handle: true,
            ..LinkContext::default()
        };
        let route = link_route::resolve(url, &ctx);
        if route.handled() {
            return Navigation::Route(route);
        }
    }
    if is_external_scheme(url) {
        return Navigation::ConfirmExternal(url.to_owned());
    }
    Navigation::Allow
}

/// 基线 `^(?!(https?://))\S+://`（不区分大小写）：不以 `http://` / `https://`
/// 开头、且开头一段非空白字符后跟 `://`。
fn is_external_scheme(url: &str) -> bool {
    let starts = |p: &str| {
        url.get(..p.len())
            .is_some_and(|h| h.eq_ignore_ascii_case(p))
    };
    if starts("http://") || starts("https://") {
        return false;
    }
    // `\S+` 贪婪匹配，等价于第一个 `://` 之前非空、且没有空白。
    url.find("://")
        .is_some_and(|at| at > 0 && !url[..at].contains(char::is_whitespace))
}

/// 每个页面都注入的脚本（宿主作为初始化脚本加，所有页面、所有导航都会跑）。
///
/// 基线在页面加载完后按当前地址决定注入哪段；这里把地址判断写进脚本里，
/// 效果相同：
/// - 笔记页（`https://www.bilibili.com/h5/note-app`）：点「完成」发
///   [`PageMessage::Finish`]，点视频信息条发 [`PageMessage::InfoBar`]；
/// - 直播页（`https://live.bilibili.com`）：隐藏「打开 App」按钮与底部控制条。
///
/// 发消息用 `window.ipc.postMessage`（宿主的 WebView 提供）。
#[must_use]
pub fn page_scripts() -> &'static [&'static str] {
    &[NOTE_SCRIPT, LIVE_SCRIPT]
}

const NOTE_SCRIPT: &str = r"(function() {
  if (location.href.indexOf('https://www.bilibili.com/h5/note-app') !== 0) return;
  document.addEventListener('click', function(e) {
    var post = function(m) { if (window.ipc) window.ipc.postMessage(m); };
    var t = e.target;
    if (t && t.closest && t.closest('.finish-btn')) { post('finishButtonClicked'); return; }
    if (t && t.closest && t.closest('.info-bar')) { post('infoBarClicked'); return; }
  }, true);
})();
";

const LIVE_SCRIPT: &str = r"(function() {
  if (location.href.indexOf('https://live.bilibili.com') !== 0) return;
  function injectStyle() {
    if (document.getElementById('pili-live-style')) return;
    var s = document.createElement('style');
    s.id = 'pili-live-style';
    s.textContent = 'div.open-app-btn.bili-btn-warp {display:none !important;} #app__display-area > div.control-panel {display:none !important;}';
    (document.head || document.documentElement).appendChild(s);
  }
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', injectStyle);
  } else {
    injectStyle();
  }
})();
";

/// 页面脚本发回来的消息。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum PageMessage {
    /// 笔记页点了「完成」：关掉网页页。
    Finish,
    /// 笔记页点了视频信息条：进那条视频（见 [`note_video_aid`]）。
    InfoBar,
}

/// 认消息；别的一律不认。
#[must_use]
pub fn parse_message(raw: &str) -> Option<PageMessage> {
    match raw {
        "finishButtonClicked" => Some(PageMessage::Finish),
        "infoBarClicked" => Some(PageMessage::InfoBar),
        _ => None,
    }
}

/// 笔记页点视频信息条要进的稿件 aid：当前地址的 `oid` 参数，没有就用打开
/// 网页时带的 `oid`（基线两条实现的并集）。不是数字给 `None`。
#[must_use]
pub fn note_video_aid(current_url: &str, fallback_oid: Option<i64>) -> Option<i64> {
    let from_url = Url::parse(current_url).ok().and_then(|u| {
        u.query_pairs()
            .find(|(k, _)| k == "oid")
            .map(|(_, v)| v.into_owned())
    });
    match from_url {
        Some(oid) => oid.parse().ok(),
        None => fallback_oid,
    }
}

/// 下载确认框里显示的文件名（基线 `Uri.decodeComponent(suggestedFilename)`）。
///
/// 系统给了建议文件名就用它，否则取地址最后一段路径；百分号解码，解码不了的
/// 保持原样（基线 catch 掉异常）。都没有时为空串。
#[must_use]
pub fn download_file_name(url: &str, suggested: Option<&str>) -> String {
    let raw = suggested
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            Url::parse(url).ok().and_then(|u| {
                u.path_segments()
                    .and_then(|mut s| s.next_back().map(str::to_owned))
            })
        })
        .unwrap_or_default();
    percent_decode(&raw).unwrap_or(raw)
}

/// 严格的百分号解码（`%` 后必须跟两位十六进制，结果必须是 UTF-8），对齐基线
/// `Uri.decodeComponent` 抛异常的条件。
fn percent_decode(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::link_route::LinkTarget;

    #[test]
    fn ua_type_follows_the_param_then_the_platform() {
        assert_eq!(UaType::from_param(Some("pc")), UaType::Pc);
        assert_eq!(UaType::from_param(Some("mob")), UaType::Mob);
        assert_eq!(UaType::from_param(Some("PC")), UaType::Platform);
        assert_eq!(UaType::from_param(None), UaType::Platform);
        assert_eq!(UaType::Pc.user_agent(true), PC_UA);
        assert_eq!(UaType::Mob.user_agent(false), MOBILE_UA);
        assert_eq!(UaType::Platform.user_agent(true), MOBILE_UA);
        assert_eq!(UaType::Platform.user_agent(false), PC_UA);
    }

    #[test]
    fn normalize_upgrades_http_and_protocol_relative() {
        assert_eq!(normalize_url("http://a.com/x"), "https://a.com/x");
        assert_eq!(normalize_url("HTTP://a.com"), "https://a.com");
        assert_eq!(normalize_url("//a.com"), "https://a.com");
        assert_eq!(normalize_url("https://a.com"), "https://a.com");
        assert_eq!(normalize_url("bilibili://video/1"), "bilibili://video/1");
    }

    #[test]
    fn bili_domain_is_the_host_or_a_subdomain() {
        assert!(is_bili_domain("https://bilibili.com/"));
        assert!(is_bili_domain("https://www.BILIBILI.com/h5"));
        assert!(is_bili_domain("https://live.bilibili.com/1"));
        assert!(!is_bili_domain("https://notbilibili.com/"));
        assert!(!is_bili_domain("https://bilibili.com.evil.cn/"));
        assert!(!is_bili_domain("not a url"));
    }

    #[test]
    fn cookies_use_the_bili_domain_and_the_script_escapes_values() {
        let account = Account::new(
            [
                ("SESSDATA".to_owned(), "a\"b</script>".to_owned()),
                ("bili_jct".to_owned(), "c".to_owned()),
            ],
            None,
            None,
            BTreeSet::new(),
            None,
        );
        let cookies = web_cookies(&account);
        assert_eq!(cookies.len(), 2);
        assert_eq!(cookies[0].domain, ".bilibili.com");
        assert_eq!(cookies[0].path, "/");
        assert!(!cookies[0].secure);
        assert!(!cookies[0].http_only);
        let js = cookie_injection_js(&cookies);
        // 值里的 `<` 要转义，免得 `</script>` 截断脚本。
        let lt = ["\\", "u003c"].concat();
        assert!(
            js.contains(&format!(r#""value":"a\"b{lt}/script>""#)),
            "{js}"
        );
        assert!(js.contains(r#""domain":".bilibili.com""#));
        assert_eq!(cookie_injection_js(&[]), "");
    }

    #[test]
    fn navigation_routes_known_links_and_confirms_external_schemes() {
        match navigation("https://www.bilibili.com/video/BV1xx411c7mD", false) {
            Navigation::Route(Route::Open(LinkTarget::Video { .. })) => {}
            other => panic!("{other:?}"),
        }
        // 认不出的站内网页留在网页里。
        assert_eq!(
            navigation("https://www.bilibili.com/h5/match/data/home", false),
            Navigation::Allow
        );
        // inApp：不走链接路由。
        assert_eq!(
            navigation("https://www.bilibili.com/video/BV1xx411c7mD", true),
            Navigation::Allow
        );
        assert_eq!(
            navigation("weixin://dl/business", false),
            Navigation::ConfirmExternal("weixin://dl/business".to_owned())
        );
        // 认不出的 `bilibili://` 不提示「未知路径」，同样先确认。
        assert_eq!(
            navigation("bilibili://unknown/x", false),
            Navigation::ConfirmExternal("bilibili://unknown/x".to_owned())
        );
        assert_eq!(navigation("about:blank", false), Navigation::Allow);
        assert_eq!(navigation("HTTPS://example.com", false), Navigation::Allow);
    }

    #[test]
    fn messages_and_note_video() {
        assert_eq!(
            parse_message("finishButtonClicked"),
            Some(PageMessage::Finish)
        );
        assert_eq!(parse_message("infoBarClicked"), Some(PageMessage::InfoBar));
        assert_eq!(parse_message("x"), None);
        assert_eq!(
            note_video_aid("https://www.bilibili.com/h5/note-app?oid=12&x=1", Some(3)),
            Some(12)
        );
        assert_eq!(
            note_video_aid("https://www.bilibili.com/h5/note-app", Some(3)),
            Some(3)
        );
        assert_eq!(
            note_video_aid("https://www.bilibili.com/h5/note-app?oid=x", Some(3)),
            None
        );
    }

    #[test]
    fn download_name_is_decoded_or_kept() {
        assert_eq!(
            download_file_name("https://a.com/d/%E4%B8%AD.apk?x=1", None),
            "中.apk"
        );
        assert_eq!(
            download_file_name("https://a.com/x", Some("b%20c.zip")),
            "b c.zip"
        );
        assert_eq!(
            download_file_name("https://a.com/x", Some("50%.zip")),
            "50%.zip"
        );
        assert_eq!(download_file_name("not a url", None), "");
    }
}
