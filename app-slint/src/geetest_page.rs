//! #410：桌面与移动探针共用极验页面，避免配置与脚本加载路径分叉。
use bili_domain::login::CaptchaRegistration;
use std::time::{SystemTime, UNIX_EPOCH};

// 固定 URL 的解析失败属于程序常量错误，不是用户或网络输入。
#[allow(clippy::expect_used)]
pub fn html(registration: &CaptchaRegistration) -> String {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let callback = format!("geetest_{ts}");
    let mut url = reqwest::Url::parse("https://api.geetest.com/gettype.php")
        .expect("固定的极验 URL 必须有效");
    url.query_pairs_mut()
        .append_pair("gt", &registration.gt)
        .append_pair("callback", &callback);
    let config = serde_json::json!({
        "gt": registration.gt,
        "challenge": registration.challenge,
        "offline": false,
        "new_captcha": true,
        "product": "bind",
        "width": "100%",
        "https": true,
        "protocol": "https://"
    })
    .to_string()
    .replace('<', "\\u003c");
    include_str!("geetest.html")
        .replace("__CONFIG__", &config)
        .replace("__CALLBACK__", &callback)
        .replace("__GETTYPE_URL__", url.as_str())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn registration_is_kept_as_one_group_in_page() {
        let page = html(&CaptchaRegistration {
            gt: "gt<&".into(),
            challenge: "challenge<&".into(),
            token: "secret-token".into(),
        });
        assert!(page.contains("gt%3C%26"));
        let config = page
            .split("C=Object.assign(")
            .nth(1)
            .unwrap()
            .split(",data.data)")
            .next()
            .unwrap();
        let parsed: serde_json::Value = serde_json::from_str(config).unwrap();
        assert_eq!(parsed["gt"], "gt<&");
        assert_eq!(parsed["challenge"], "challenge<&");
        assert!(!config.contains('<'));
        assert!(!page.contains("secret-token"));
    }
}
