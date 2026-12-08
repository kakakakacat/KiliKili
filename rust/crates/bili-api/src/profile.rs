//! 编辑个人资料的三条接口（issue #458，EPIC #352 模块 6）。
//!
//! 基线是 `v0.1.0:lib/pages/member_profile/view.dart` 里三段裸 `Request()`：
//!
//! | 接口 | 域 | 鉴权 | 体 |
//! | --- | --- | --- | --- |
//! | [`my_info_request`] `/x/v2/account/myinfo` | app | `access_key` + APP 签名 | GET 查询串 |
//! | [`profile_update_request`] `/x/member/app/{项}/update` | api | Cookie + `access_key` + APP 签名 | 表单 |
//! | [`face_upload_request`] `/x/member/web/face/update` | api | Cookie + 查询串 csrf | multipart |
//!
//! 第二条两种鉴权**都带**：路径在 api 域，基线拦截器照常补 Cookie；页面又
//! 自己把 `access_key` 放进表单再做 APP 签名。两样都照抄，少了哪样都没在
//! 真机上验过。
//!
//! 三条都只用主账号（接口表里没有登记，`bili_domain::account` 回退 `main`）。
//!
//! ## 冒充的是 HD 客户端
//!
//! 这一页的固定参数是 HD 版那一组（`android_hd` / `2001100`），与
//! `crate::space` 那组手机版（`android` / `8430300`）**不同**，不要合并——
//! appkey 也是 HD 版的，参数和 appkey 对不上服务端会拒。appkey/appsec 照
//! `crate::user` 的惯例由调用方给。

use bili_domain::error::DomainError;
use bili_domain::profile::{MyInfo, ProfileField};

use crate::http::{HttpTransport, Idempotency, RequestContext};
use crate::request::{CsrfIn, PreparedRequest, PreparedWrite, UploadFile, WriteBody};

pub mod path {
    /// 取资料。挂在 app 域，`base_url` 由调用方给。
    pub const MY_INFO: &str = "/x/v2/account/myinfo";
    pub const UPDATE_UNAME: &str = "/x/member/app/uname/update";
    pub const UPDATE_SIGN: &str = "/x/member/app/sign/update";
    pub const UPDATE_SEX: &str = "/x/member/app/sex/update";
    pub const UPDATE_BIRTHDAY: &str = "/x/member/app/birthday/update";
    pub const FACE_UPDATE: &str = "/x/member/web/face/update";
}

/// HD 客户端的固定参数，顺序同基线。
fn hd_params() -> Vec<(String, String)> {
    [
        ("build", "2001100"),
        ("c_locale", "zh_CN"),
        ("channel", "master"),
        ("mobi_app", "android_hd"),
        ("platform", "android"),
        ("s_locale", "zh_CN"),
        (
            "statistics",
            r#"{"appId":5,"platform":3,"version":"2.0.1","abtest":""}"#,
        ),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect()
}

const fn update_path(field: ProfileField) -> &'static str {
    match field {
        ProfileField::Uname => path::UPDATE_UNAME,
        ProfileField::Sign => path::UPDATE_SIGN,
        ProfileField::Sex => path::UPDATE_SEX,
        ProfileField::Birthday => path::UPDATE_BIRTHDAY,
    }
}

/// 取资料的请求。
///
/// `access_key` 为空时不带——基线拦截器就是这么做的（空串不放进参数），
/// 服务端回未登录，界面显示错误。
#[must_use]
pub fn my_info_request(
    access_key: Option<&str>,
    appkey: &str,
    appsec: &str,
    ts: i64,
) -> PreparedRequest {
    let mut params = hd_params();
    if let Some(key) = access_key.filter(|k| !k.is_empty()) {
        params.push(("access_key".to_owned(), key.to_owned()));
    }
    PreparedRequest {
        path: path::MY_INFO,
        query: bili_protocol::app_sign::sign(&params, appkey, appsec, ts),
    }
}

/// 改一项资料的请求。
///
/// 幂等级别：改昵称要扣 6 枚硬币，重发会再扣一次——`Unsafe`；其余三项是
/// 「置为」，重发落到同一状态。
#[must_use]
pub fn profile_update_request(
    access_key: &str,
    field: ProfileField,
    value: &str,
    appkey: &str,
    appsec: &str,
    ts: i64,
) -> PreparedWrite {
    let mut params = vec![("access_key".to_owned(), access_key.to_owned())];
    params.extend(hd_params());
    params.push((field.form_key().to_owned(), value.to_owned()));
    PreparedWrite {
        path: update_path(field),
        query: Vec::new(),
        body: WriteBody::Form(bili_protocol::app_sign::sign(&params, appkey, appsec, ts)),
        // APP 签名接口不带 csrf；Cookie 由传输层照常带。
        csrf: CsrfIn::None,
        idempotency: if field == ProfileField::Uname {
            Idempotency::Unsafe
        } else {
            Idempotency::Idempotent
        },
    }
}

/// 上传头像的请求。csrf 在**查询串**里，表单另有两项固定字段。
///
/// 与 `crate::upload` 的两条一样定 `Unsafe`：重发会多传一份图，而且查不
/// 到上一次成没成。
#[must_use]
pub fn face_upload_request(file_path: &str) -> PreparedWrite {
    PreparedWrite {
        path: path::FACE_UPDATE,
        query: Vec::new(),
        body: WriteBody::Multipart {
            // 顺序与基线一致：dopost、DisplayRank、face。
            fields: vec![
                ("dopost".to_owned(), "save".to_owned()),
                ("DisplayRank".to_owned(), "10000".to_owned()),
            ],
            file: UploadFile {
                field: "face",
                path: file_path.to_owned(),
            },
        },
        csrf: CsrfIn::Query,
        idempotency: Idempotency::Unsafe,
    }
}

/// 解析取资料的响应。
///
/// # Errors
/// 信封失败沿用统一分类。
pub fn parse_my_info(body: &str) -> Result<MyInfo, DomainError> {
    crate::envelope::unwrap_envelope(body)
}

/// 取资料。
///
/// # Errors
/// 传输、状态码、信封三类失败。
pub async fn fetch_my_info<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    access_key: Option<&str>,
    appkey: &str,
    appsec: &str,
    ts: i64,
) -> Result<MyInfo, DomainError> {
    let req = my_info_request(access_key, appkey, appsec, ts);
    let body = crate::client::send(transport, ctx, &req).await?;
    parse_my_info(&body)
}

/// 改一项资料。成功只看 `code == 0`，没有载荷。
///
/// # Errors
/// 传输、状态码、信封三类失败；服务端的拒绝理由（昵称已被占用等）在
/// `detail` 里。
#[allow(clippy::too_many_arguments)]
pub async fn update_profile<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    access_key: &str,
    field: ProfileField,
    value: &str,
    appkey: &str,
    appsec: &str,
    ts: i64,
) -> Result<(), DomainError> {
    let req = profile_update_request(access_key, field, value, appkey, appsec, ts);
    let body = crate::client::send_write(transport, ctx, &req).await?;
    crate::envelope::check_envelope(&body)
}

/// 上传头像。成功只看 `code == 0`；新头像地址要重新取一次资料。
///
/// # Errors
/// 文件打不开或超过本地上限、传输失败、信封失败。
pub async fn upload_face<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    file_path: &str,
) -> Result<(), DomainError> {
    let body = crate::client::send_write(transport, ctx, &face_upload_request(file_path)).await?;
    crate::envelope::check_envelope(&body)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    const KEY: &str = "appkey0";
    const SEC: &str = "appsec0";

    fn get<'a>(pairs: &'a [(String, String)], k: &str) -> Option<&'a str> {
        pairs
            .iter()
            .find(|(key, _)| key == k)
            .map(|(_, v)| v.as_str())
    }

    #[test]
    fn my_info_is_app_signed_with_hd_params() {
        let req = my_info_request(Some("ak"), KEY, SEC, 1_700_000_000);
        assert_eq!(req.path, path::MY_INFO);
        assert_eq!(get(&req.query, "access_key"), Some("ak"));
        assert_eq!(get(&req.query, "mobi_app"), Some("android_hd"));
        assert_eq!(get(&req.query, "build"), Some("2001100"));
        assert_eq!(get(&req.query, "appkey"), Some(KEY));
        assert_eq!(get(&req.query, "ts"), Some("1700000000"));
        assert_eq!(req.query.last().map(|(k, _)| k.as_str()), Some("sign"));
    }

    /// 基线拦截器对空 access_key 不放进参数。
    #[test]
    fn my_info_omits_a_blank_access_key() {
        for key in [None, Some("")] {
            let req = my_info_request(key, KEY, SEC, 1);
            assert_eq!(get(&req.query, "access_key"), None);
        }
    }

    #[test]
    fn update_puts_the_value_under_the_field_key() {
        let cases = [
            (ProfileField::Uname, path::UPDATE_UNAME, "uname"),
            (ProfileField::Sign, path::UPDATE_SIGN, "user_sign"),
            (ProfileField::Sex, path::UPDATE_SEX, "sex"),
            (ProfileField::Birthday, path::UPDATE_BIRTHDAY, "birthday"),
        ];
        for (field, path, key) in cases {
            let req = profile_update_request("ak", field, "v", KEY, SEC, 1);
            assert_eq!(req.path, path);
            assert_eq!(req.csrf, CsrfIn::None, "APP 签名接口不带 csrf");
            let form = req.form_fields().expect("表单体");
            assert_eq!(get(form, key), Some("v"));
            assert_eq!(get(form, "access_key"), Some("ak"));
            assert_eq!(
                get(form, "statistics").map(|s| s.contains("\"appId\":5")),
                Some(true)
            );
            assert_eq!(form.last().map(|(k, _)| k.as_str()), Some("sign"));
        }
    }

    /// 改昵称扣硬币，重发会再扣——不许自动重试。
    #[test]
    fn only_renaming_is_unsafe() {
        let idem = |f| profile_update_request("ak", f, "v", KEY, SEC, 1).idempotency;
        assert_eq!(idem(ProfileField::Uname), Idempotency::Unsafe);
        assert_eq!(idem(ProfileField::Sign), Idempotency::Idempotent);
        assert_eq!(idem(ProfileField::Sex), Idempotency::Idempotent);
        assert_eq!(idem(ProfileField::Birthday), Idempotency::Idempotent);
    }

    #[test]
    fn face_upload_shape() {
        let req = face_upload_request("/home/someone/IMG_0001.jpg");
        assert_eq!(req.path, path::FACE_UPDATE);
        assert_eq!(req.csrf, CsrfIn::Query);
        assert_eq!(req.idempotency, Idempotency::Unsafe);
        assert_eq!(
            req.form_string(),
            "dopost=save&DisplayRank=10000&face=<file>"
        );
    }

    #[test]
    fn write_failures_carry_the_server_message() {
        let err = crate::envelope::check_envelope(r#"{"code":40014,"message":"昵称已存在"}"#)
            .expect_err("非零即失败");
        assert_eq!(err.code(), Some(40014));
        assert!(err.detail().contains("昵称已存在"));
    }
}
