//! 视频发弹幕的请求构造与解析（#766）。
//!
//! 对应基线 `DanmakuHttp.shootDanmaku`（`v0.1.0:lib/http/danmaku.dart`）：
//! POST `api.bilibili.com/x/v2/dm/post`，urlencoded 表单，Cookie 鉴权、`csrf`
//! 在表单里。账号按 `bili_domain::account` 的接口表——这条不在表里，落主账号
//! （基线也是 `Accounts.main.csrf`）。
//!
//! 字段与顺序照基线：`type oid msg mode bvid progress color fontsize pool rnd
//! colorful checkbox_type csrf`。基线用 Dart 的 `?value` 写法，值为 null 的键
//! 整个不出现；调用点从不传 `pool` 与 `checkbox_type`，所以基线实际发出去的
//! 请求里没有这两个键。这里 `pool` 同样不发；`checkbox_type` 只在 UP 主勾了
//! 「带 UP 身份标识」时出现（规则在 `bili_domain::danmaku_send::checkbox_type`）。
//!
//! 样式字段的取值（渐变彩色时 `color` 固定白色、`colorful` 为 60001 等）在
//! `bili_domain::danmaku_send`，这里只负责把它们按基线的形状摆进表单。
//!
//! 幂等定级 `Unsafe`：重发就是多一条弹幕（ADR-013 决策三的样例表）。

use bili_domain::danmaku_send::SendStyle;
use bili_domain::error::DomainError;
use serde::Deserialize;

use crate::http::{HttpTransport, Idempotency, RequestContext};
use crate::request::PreparedWrite;

/// 接口路径（基线 `Api.shootDanmaku`），主机由调用方放进 `base_url`。
pub const PATH: &str = "/x/v2/dm/post";

/// `type`：1 视频弹幕（基线默认值；2 是漫画弹幕，这里用不到）。
const TYPE_VIDEO: i64 = 1;

/// 一条要发的视频弹幕。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShootParams {
    /// 视频 cid（表单里叫 `oid`）。
    pub oid: i64,
    pub bvid: String,
    pub msg: String,
    pub style: SendStyle,
    /// 弹幕出现在视频里的位置（毫秒）。基线打开面板时取播放进度；拿不到时
    /// 不带这个键（基线 `'progress': ?progress`）。
    pub progress: Option<i64>,
    /// `checkbox_type`；`None` 不带。
    pub checkbox_type: Option<i64>,
    /// `rnd`：基线 `DateTime.now().microsecondsSinceEpoch`。由调用方注入，使
    /// 构造保持纯函数、可被测试钉住。带上它服务端的发送冷却是 5 秒，不带是 90 秒。
    pub rnd: i64,
}

/// 构造发弹幕请求。
#[must_use]
pub fn shoot_request(p: &ShootParams) -> PreparedWrite {
    let mut form = vec![
        ("type".to_owned(), TYPE_VIDEO.to_string()),
        ("oid".to_owned(), p.oid.to_string()),
        ("msg".to_owned(), p.msg.clone()),
        ("mode".to_owned(), p.style.mode.code().to_string()),
        ("bvid".to_owned(), p.bvid.clone()),
    ];
    if let Some(progress) = p.progress {
        form.push(("progress".to_owned(), progress.to_string()));
    }
    form.push(("color".to_owned(), p.style.color.wire_color().to_string()));
    form.push(("fontsize".to_owned(), p.style.font_size.value().to_string()));
    form.push(("rnd".to_owned(), p.rnd.to_string()));
    if let Some(colorful) = p.style.color.wire_colorful() {
        form.push(("colorful".to_owned(), colorful.to_string()));
    }
    if let Some(checkbox) = p.checkbox_type {
        form.push(("checkbox_type".to_owned(), checkbox.to_string()));
    }
    // csrf 由 `client::send_write` 按 `CsrfIn::Body` 补在表单末尾（基线也在最后）。
    PreparedWrite::form_only(PATH, form, Idempotency::Unsafe)
}

/// 发送成功的回执（基线 `DanmakuPost`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ShootResult {
    /// 新弹幕的 id；服务端没给时为 `None`（基线 `json["dmid"]` 可空）。
    pub dmid: Option<i64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ShootDto {
    dmid: Option<serde_json::Value>,
}

/// 解析回执。`dmid` 是整数（大 id 时也可能是字符串），两种都收；`data` 为
/// `null` 或其余形状当没有 id——`code == 0` 就是发出去了，不让一次已经成功的
/// 发送显示成失败（基线 `DanmakuPost.fromJson(null)` 会抛，这里刻意放宽）。
///
/// # Errors
/// 信封失败（`code != 0`）沿用统一分类，`detail` 是服务端原文（「弹幕发送
/// 过快」之类），宿主直接提示。
pub fn parse_shoot(body: &str) -> Result<ShootResult, DomainError> {
    let dto: ShootDto = crate::envelope::unwrap_envelope_nullable(body)?.unwrap_or_default();
    let dmid = match dto.dmid {
        Some(serde_json::Value::Number(n)) => n.as_i64(),
        Some(serde_json::Value::String(s)) => s.parse().ok(),
        _ => None,
    };
    Ok(ShootResult { dmid })
}

/// 发一条弹幕。
///
/// # Errors
/// 传输、状态码、信封三类失败。
pub async fn shoot<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    params: &ShootParams,
) -> Result<ShootResult, DomainError> {
    let prepared = shoot_request(params);
    let body = crate::client::send_write(transport, ctx, &prepared).await?;
    parse_shoot(&body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::request::{CsrfIn, WriteBody};
    use bili_domain::danmaku_send::{DanmakuMode, FontSize, SendColor};

    fn params() -> ShootParams {
        ShootParams {
            oid: 1001,
            bvid: "BV1xx411c7mD".to_owned(),
            msg: "你好".to_owned(),
            style: SendStyle::default(),
            progress: Some(12_345),
            checkbox_type: None,
            rnd: 1_700_000_000_000_000,
        }
    }

    fn form(p: &ShootParams) -> Vec<(String, String)> {
        let prepared = shoot_request(p);
        assert_eq!(prepared.path, PATH);
        assert!(prepared.query.is_empty());
        assert_eq!(prepared.csrf, CsrfIn::Body);
        assert_eq!(prepared.idempotency, Idempotency::Unsafe);
        match prepared.body {
            WriteBody::Form(f) => f,
            WriteBody::Json(_) | WriteBody::Multipart { .. } => panic!("发弹幕是表单体"),
        }
    }

    fn pairs(f: &[(String, String)]) -> Vec<(&str, &str)> {
        f.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect()
    }

    #[test]
    fn default_style_matches_baseline_shape() {
        let f = form(&params());
        assert_eq!(
            pairs(&f),
            [
                ("type", "1"),
                ("oid", "1001"),
                ("msg", "你好"),
                ("mode", "1"),
                ("bvid", "BV1xx411c7mD"),
                ("progress", "12345"),
                ("color", "16777215"),
                ("fontsize", "25"),
                ("rnd", "1700000000000000"),
            ]
        );
    }

    #[test]
    fn style_fields_follow_domain_rules() {
        let mut p = params();
        p.style = SendStyle {
            mode: DanmakuMode::Bottom,
            font_size: FontSize::Small,
            color: SendColor::Rgb(0xFE_0302),
        };
        let f = form(&p);
        let get = |k: &str| f.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str());
        assert_eq!(get("mode"), Some("4"));
        assert_eq!(get("fontsize"), Some("18"));
        assert_eq!(get("color"), Some(&*0xFE_0302_u32.to_string()));
        assert_eq!(get("colorful"), None);

        p.style.mode = DanmakuMode::Top;
        p.style.color = SendColor::Colorful;
        let f = form(&p);
        let get = |k: &str| f.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str());
        assert_eq!(get("mode"), Some("5"));
        assert_eq!(get("color"), Some("16777215"));
        // colorful 在 rnd 之后（基线顺序）。
        let keys: Vec<&str> = f.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys[keys.len() - 2..], ["rnd", "colorful"]);
        assert_eq!(get("colorful"), Some("60001"));
    }

    #[test]
    fn optional_keys_are_omitted_or_appended() {
        let mut p = params();
        p.progress = None;
        p.checkbox_type = Some(4);
        p.style.color = SendColor::Colorful;
        let f = form(&p);
        let keys: Vec<&str> = f.iter().map(|(k, _)| k.as_str()).collect();
        assert!(!keys.contains(&"progress"));
        assert!(!keys.contains(&"pool"));
        assert_eq!(keys[keys.len() - 3..], ["rnd", "colorful", "checkbox_type"]);
        assert_eq!(f.last().map(|(_, v)| v.as_str()), Some("4"));
    }

    #[test]
    fn parse_reads_dmid_in_either_form() {
        let ok = parse_shoot(r#"{"code":0,"message":"0","data":{"dmid":123,"dmid_str":"123"}}"#);
        assert_eq!(ok.ok(), Some(ShootResult { dmid: Some(123) }));
        let s = parse_shoot(r#"{"code":0,"data":{"dmid":"456"}}"#);
        assert_eq!(s.ok(), Some(ShootResult { dmid: Some(456) }));
        let none = parse_shoot(r#"{"code":0,"data":{}}"#);
        assert_eq!(none.ok(), Some(ShootResult { dmid: None }));
        let null = parse_shoot(r#"{"code":0,"data":null}"#);
        assert_eq!(null.ok(), Some(ShootResult { dmid: None }));
    }

    #[test]
    fn parse_failure_keeps_server_message() {
        let Err(e) = parse_shoot(r#"{"code":36703,"message":"弹幕发送过快","data":null}"#)
        else {
            panic!("code != 0 应当失败");
        };
        assert!(e.detail().contains("弹幕发送过快"), "{}", e.detail());
    }
}
