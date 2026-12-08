//! 编辑个人资料（issue #458，EPIC #352 模块 6）。
//!
//! 基线在 `v0.1.0:lib/pages/member_profile/view.dart` 里直接发请求、就地改模型；
//! 这里收的是**两端必须一致**的那几条规则，接口本身在 `bili_api::profile`：
//!
//! - 改昵称要花 [`UNAME_COST_COINS`] 枚硬币，硬币不够不让改；改成功后本地
//!   的硬币数跟着扣；
//! - 昵称、签名的长度上限（[`ProfileField::max_chars`]）；
//! - 四项资料各自的接口路径段与表单键（签名那项键名是 `user_sign`，不是
//!   `sign`——`sign` 是 APP 签名本身的字段，撞上就签不对）。
//!
//! 性别的中文名（男 / 女 / 保密）是文案，留在宿主。

use serde::{Deserialize, Serialize};

/// 改一次昵称花的硬币数。基线写死的 6，服务端也按它扣。
pub const UNAME_COST_COINS: f64 = 6.0;

/// 编辑资料页的资料（`/x/v2/account/myinfo` 的 `data`）。
///
/// 只收基线 `AccountMyInfoData` 的七个字段，别的没人读。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MyInfo {
    pub mid: Option<i64>,
    pub name: Option<String>,
    pub sign: Option<String>,
    /// 硬币数，可能是小数（投币有 0.5 的情形）。
    pub coins: Option<f64>,
    /// `yyyy-MM-dd`。
    pub birthday: Option<String>,
    pub face: Option<String>,
    /// `0` 保密、`1` 男、`2` 女。
    pub sex: Option<i64>,
}

/// 可改的四项资料。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileField {
    Uname,
    Sign,
    Sex,
    Birthday,
}

impl ProfileField {
    /// 接口路径里的那一段：`/x/member/app/{段}/update`。
    #[must_use]
    pub const fn path_segment(self) -> &'static str {
        match self {
            Self::Uname => "uname",
            Self::Sign => "sign",
            Self::Sex => "sex",
            Self::Birthday => "birthday",
        }
    }

    /// 表单里放新值的键。签名那项是 `user_sign`：`sign` 已经被 APP 签名占了。
    #[must_use]
    pub const fn form_key(self) -> &'static str {
        match self {
            Self::Uname => "uname",
            Self::Sign => "user_sign",
            Self::Sex => "sex",
            Self::Birthday => "birthday",
        }
    }

    /// 输入框的长度上限（字符数），只有两项文字有。基线是
    /// `LengthLimitingTextInputFormatter(16 / 70)`。
    #[must_use]
    pub const fn max_chars(self) -> Option<i64> {
        match self {
            Self::Uname => Some(16),
            Self::Sign => Some(70),
            Self::Sex | Self::Birthday => None,
        }
    }
}

/// 硬币够不够改一次昵称。
///
/// 硬币数未知时按「不够」处理：基线在这里对 `null` 直接 `!`，会抛异常，
/// 而放行的结果是一次必然失败、还可能扣币的请求。
#[must_use]
pub fn can_rename(coins: Option<f64>) -> bool {
    coins.is_some_and(|c| c >= UNAME_COST_COINS)
}

impl MyInfo {
    /// 一次修改成功之后的本地资料：换掉那一项；改昵称同时扣硬币。
    ///
    /// 性别的值解析不了时不动原值——那说明调用方传错了，宁可显示旧值也
    /// 不显示一个编出来的。
    #[must_use]
    pub fn with_update(&self, field: ProfileField, value: &str) -> Self {
        let mut next = self.clone();
        match field {
            ProfileField::Uname => {
                next.name = Some(value.to_owned());
                next.coins = self.coins.map(|c| c - UNAME_COST_COINS);
            }
            ProfileField::Sign => next.sign = Some(value.to_owned()),
            ProfileField::Birthday => next.birthday = Some(value.to_owned()),
            ProfileField::Sex => {
                if let Ok(sex) = value.parse() {
                    next.sex = Some(sex);
                }
            }
        }
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> MyInfo {
        MyInfo {
            mid: Some(1),
            name: Some("旧名".into()),
            sign: Some("旧签名".into()),
            coins: Some(10.5),
            birthday: Some("2000-01-01".into()),
            face: Some("https://example.invalid/f.jpg".into()),
            sex: Some(0),
        }
    }

    #[test]
    fn renaming_needs_six_coins() {
        assert!(can_rename(Some(6.0)));
        assert!(can_rename(Some(100.0)));
        assert!(!can_rename(Some(5.5)));
        assert!(!can_rename(None), "硬币数未知按不够处理");
    }

    #[test]
    fn rename_deducts_coins_and_others_do_not() {
        let after = sample().with_update(ProfileField::Uname, "新名");
        assert_eq!(after.name.as_deref(), Some("新名"));
        assert_eq!(after.coins, Some(4.5));

        let after = sample().with_update(ProfileField::Sign, "新签名");
        assert_eq!(after.sign.as_deref(), Some("新签名"));
        assert_eq!(after.coins, Some(10.5));

        let after = sample().with_update(ProfileField::Birthday, "1999-12-31");
        assert_eq!(after.birthday.as_deref(), Some("1999-12-31"));

        let after = sample().with_update(ProfileField::Sex, "2");
        assert_eq!(after.sex, Some(2));
        let after = sample().with_update(ProfileField::Sex, "x");
        assert_eq!(after.sex, Some(0), "解析不了的性别不改原值");
    }

    /// 签名那项的表单键不能是 `sign`：那是 APP 签名的字段。
    #[test]
    fn sign_field_does_not_collide_with_app_sign() {
        assert_eq!(ProfileField::Sign.form_key(), "user_sign");
        assert_eq!(ProfileField::Sign.path_segment(), "sign");
        assert_eq!(ProfileField::Uname.max_chars(), Some(16));
        assert_eq!(ProfileField::Sign.max_chars(), Some(70));
        assert_eq!(ProfileField::Sex.max_chars(), None);
    }
}
