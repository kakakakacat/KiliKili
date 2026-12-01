//! 编辑个人资料的 Dart 导出（issue #458，EPIC #352 模块 6）。
//!
//! 接口在 `bili_api::profile`，两端必须一致的规则（改名扣币、长度上限、
//! 改成功后本地资料怎么变）在 `bili_domain::profile`。请求上下文沿用
//! [`UserContext`]：三条都只用主账号。
//!
//! 头像上传没有走 `api::upload` 那套 begin/await/cancel：基线这里从不取消，
//! 上传期间页面也不可离开前要停的东西；多一套句柄只会多一处泄漏点。

use bili_api::profile;
use bili_domain::profile::{self as rules, ProfileField as DomainField};
use flutter_rust_bridge::frb;

use crate::api::init;
use crate::api::user::{UserContext, flatten};
use crate::api::write::WriteResult;

/// 编辑资料页的资料。字段同基线 `AccountMyInfoData`。
#[derive(Debug, Clone)]
pub struct MyInfo {
    pub mid: Option<i64>,
    pub name: Option<String>,
    pub sign: Option<String>,
    /// 硬币数，可能是小数。
    pub coins: Option<f64>,
    /// `yyyy-MM-dd`。
    pub birthday: Option<String>,
    pub face: Option<String>,
    /// `0` 保密、`1` 男、`2` 女。中文名由宿主查表。
    pub sex: Option<i64>,
}

/// 取资料的结果。
#[derive(Debug, Clone)]
pub struct MyInfoResult {
    pub data: Option<MyInfo>,
    pub error_kind: Option<String>,
    pub error_detail: Option<String>,
    pub error_code: Option<i64>,
}

/// 可改的四项资料。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileField {
    Uname,
    Sign,
    Sex,
    Birthday,
}

impl From<ProfileField> for DomainField {
    fn from(f: ProfileField) -> Self {
        match f {
            ProfileField::Uname => Self::Uname,
            ProfileField::Sign => Self::Sign,
            ProfileField::Sex => Self::Sex,
            ProfileField::Birthday => Self::Birthday,
        }
    }
}

fn to_domain(i: MyInfo) -> rules::MyInfo {
    rules::MyInfo {
        mid: i.mid,
        name: i.name,
        sign: i.sign,
        coins: i.coins,
        birthday: i.birthday,
        face: i.face,
        sex: i.sex,
    }
}

fn from_domain(i: rules::MyInfo) -> MyInfo {
    MyInfo {
        mid: i.mid,
        name: i.name,
        sign: i.sign,
        coins: i.coins,
        birthday: i.birthday,
        face: i.face,
        sex: i.sex,
    }
}

/// 取资料。`context.base_url` 给 app 域，`cookie` 不用给（APP 接口靠
/// `access_key`）。`access_key` 为空时不带。
pub async fn fetch_my_info(
    context: UserContext,
    access_key: Option<String>,
    appkey: String,
    appsec: String,
) -> MyInfoResult {
    let (ctx, transport, ts) = context.split();
    let joined = init::runtime()
        .spawn(async move {
            profile::fetch_my_info(
                &transport,
                &ctx,
                access_key.as_deref(),
                &appkey,
                &appsec,
                ts,
            )
            .await
        })
        .await;
    match flatten(joined) {
        Ok(info) => MyInfoResult {
            data: Some(from_domain(info)),
            error_kind: None,
            error_detail: None,
            error_code: None,
        },
        Err(e) => MyInfoResult {
            data: None,
            error_kind: Some(e.kind().to_string()),
            error_detail: Some(e.detail().to_owned()),
            error_code: e.code(),
        },
    }
}

/// 改一项资料。`context` 给 api 域与主账号 Cookie，不带 csrf。
/// 性别传 `"0"`/`"1"`/`"2"`，生日传 `yyyy-MM-dd`。
///
/// 改昵称失败**不自动重发**：重发会再扣一次硬币。
pub async fn update_profile(
    context: UserContext,
    access_key: String,
    field: ProfileField,
    value: String,
    appkey: String,
    appsec: String,
) -> WriteResult {
    let (ctx, transport, ts) = context.split();
    let joined = init::runtime()
        .spawn(async move {
            profile::update_profile(
                &transport,
                &ctx,
                &access_key,
                field.into(),
                &value,
                &appkey,
                &appsec,
                ts,
            )
            .await
        })
        .await;
    WriteResult::from_result(flatten(joined))
}

/// 上传头像。`context` 要带 csrf（放查询串）。`file_path` 必须是真实路径
/// （裁剪后的临时文件），删不删由调用方定。
pub async fn upload_face(context: UserContext, file_path: String) -> WriteResult {
    let (ctx, transport, _) = context.split();
    let joined = init::runtime()
        .spawn(async move { profile::upload_face(&transport, &ctx, &file_path).await })
        .await;
    WriteResult::from_result(flatten(joined))
}

/// 硬币够不够改一次昵称（6 枚）。硬币数未知按不够。
#[must_use]
#[frb(sync)]
pub fn profile_can_rename(coins: Option<f64>) -> bool {
    rules::can_rename(coins)
}

/// 输入框的长度上限（字符数）。性别、生日没有，返回 `None`。
#[must_use]
#[frb(sync)]
pub fn profile_max_chars(field: ProfileField) -> Option<i64> {
    DomainField::from(field).max_chars()
}

/// 一次修改成功后的本地资料：换掉那一项，改昵称同时扣硬币。
#[must_use]
#[frb(sync)]
pub fn my_info_after_update(info: MyInfo, field: ProfileField, value: String) -> MyInfo {
    from_domain(to_domain(info).with_update(field.into(), &value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn after_update_round_trips_through_the_domain() {
        let info = MyInfo {
            mid: Some(1),
            name: Some("a".into()),
            sign: None,
            coins: Some(7.0),
            birthday: None,
            face: Some("f".into()),
            sex: Some(1),
        };
        let next = my_info_after_update(info, ProfileField::Uname, "b".into());
        assert_eq!(next.name.as_deref(), Some("b"));
        assert_eq!(next.coins, Some(1.0));
        assert_eq!(next.face.as_deref(), Some("f"));
        assert!(!profile_can_rename(next.coins));
        assert_eq!(profile_max_chars(ProfileField::Sign), Some(70));
    }
}
