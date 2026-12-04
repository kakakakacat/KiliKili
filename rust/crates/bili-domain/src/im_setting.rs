//! 私信会话设置页（「聊天设置」）的规则（#558，EPIC #354 模块 8）。
//!
//! 对应 Flutter `WhisperLinkSettingController` / `WhisperLinkSettingPage`：
//! 三个开关（接收消息推送、置顶聊天、消息免打扰）与「加入黑名单」各自
//! 显示成什么、点了发什么、要不要先确认、成功后状态怎么改。宿主只管发请求
//! 与摆界面。
//!
//! 两个开关的取值跟字面意思是反的，照基线：
//! - 推送：`push_setting == 0` 时开关是开的（接收），关掉发 `1`。
//! - 免打扰：`setting == 1` 时开关是开的（免打扰），关掉发 `0`。

use serde::Serialize;

use crate::im_list;
use crate::msg::{ImUserInfo, MsgDndSetting, SessionSs};

/// `follow_status` 里「已拉黑」的值。
pub const FOLLOW_STATUS_BLOCKED: i64 = 128;

/// `relation/modify` 的 `act`：拉黑。
pub const ACT_BLOCK: i64 = 5;
/// `relation/modify` 的 `act`：解除拉黑。
pub const ACT_UNBLOCK: i64 = 6;
/// 这一页发 `relation/modify` 的 `re_src`（基线 `reSrc: 11`）。
pub const RE_SRC: i64 = 11;

/// 点一个开关之后做什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Toggle {
    /// 发给服务端的值：推送是 `setting`，拉黑是 `act`。
    pub value: i64,
    /// 先弹确认框（文案由宿主给）。
    pub confirm: bool,
}

/// 显不显示「接收消息推送」（基线 `showPushSetting == 1`）。
#[must_use]
pub fn push_shown(ss: &SessionSs) -> bool {
    ss.show_push_setting == Some(1)
}

/// 「接收消息推送」开关是不是开着（基线 `pushSetting == 0`）。
#[must_use]
pub fn push_on(ss: &SessionSs) -> bool {
    ss.push_setting == Some(0)
}

/// 点「接收消息推送」：开着时要先确认、发 `1`；关着时直接发 `0`。
#[must_use]
pub fn push_toggle(ss: &SessionSs) -> Toggle {
    let on = push_on(ss);
    Toggle {
        value: i64::from(on),
        confirm: on,
    }
}

/// 推送设置成功后就地改（基线 `_patchSessionSs(pushSetting:)`）。
pub fn apply_push(ss: &mut SessionSs, setting: i64) {
    ss.push_setting = Some(setting);
}

/// 「加入黑名单」开关是不是开着（`follow_status == 128`）。
#[must_use]
pub fn blocked(ss: &SessionSs) -> bool {
    ss.follow_status == Some(FOLLOW_STATUS_BLOCKED)
}

/// 点「加入黑名单」：已拉黑时直接解除；否则先确认再拉黑。
#[must_use]
pub fn block_toggle(ss: &SessionSs) -> Toggle {
    if blocked(ss) {
        Toggle {
            value: ACT_UNBLOCK,
            confirm: false,
        }
    } else {
        Toggle {
            value: ACT_BLOCK,
            confirm: true,
        }
    }
}

/// 拉黑 / 解除成功后就地改：拉黑记 128，解除清掉关系（基线
/// `_patchSessionSs(followStatus: 128)` / `clearFollowStatus: true`）。
pub fn apply_block(ss: &mut SessionSs, act: i64) {
    ss.follow_status = (act == ACT_BLOCK).then_some(FOLLOW_STATUS_BLOCKED);
}

/// 「消息免打扰」开关：列表为空时不显示（`None`），否则看第一条的
/// `setting == 1`。
#[must_use]
pub fn muted(dnd: &[MsgDndSetting]) -> Option<bool> {
    dnd.first().map(|d| d.setting == Some(1))
}

/// 点「消息免打扰」要发的 `setting`（同会话列表的菜单）。
#[must_use]
pub fn mute_setting(currently_muted: bool) -> i64 {
    im_list::dnd_setting(currently_muted)
}

/// 免打扰设置成功后就地改第一条（基线 `response[0] = MsgDndSetting(...)`）。
pub fn apply_mute(dnd: &mut [MsgDndSetting], setting: i64) {
    if let Some(first) = dnd.first_mut() {
        first.setting = Some(setting);
    }
}

/// 对方信息卡的副标题：`UID: <mid>`，有签名时换行接签名。
#[must_use]
pub fn user_subtitle(user: &ImUserInfo) -> String {
    let mid = user
        .mid
        .map_or_else(|| "null".to_owned(), |m| m.to_string());
    match user.sign.as_deref() {
        Some(sign) if !sign.is_empty() => format!("UID: {mid}\n{sign}"),
        _ => format!("UID: {mid}"),
    }
}

/// 昵称要不要染成会员色：会员有效且是年度及以上（同会话列表）。
#[must_use]
pub fn name_vip_colored(user: &ImUserInfo) -> bool {
    user.vip_status.unwrap_or(0) > 0 && user.vip_type == Some(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ss(follow: Option<i64>, push: Option<i64>, show: Option<i64>) -> SessionSs {
        SessionSs {
            follow_status: follow,
            push_setting: push,
            show_push_setting: show,
        }
    }

    #[test]
    fn push_switch_is_on_when_setting_is_zero() {
        assert!(push_shown(&ss(None, Some(0), Some(1))));
        assert!(!push_shown(&ss(None, Some(0), Some(0))));
        assert!(!push_shown(&ss(None, Some(0), None)));
        assert!(push_on(&ss(None, Some(0), Some(1))));
        assert!(!push_on(&ss(None, Some(1), Some(1))));
        assert!(!push_on(&ss(None, None, Some(1))));
    }

    #[test]
    fn turning_push_off_asks_first_and_sends_one() {
        let on = ss(None, Some(0), Some(1));
        assert_eq!(
            push_toggle(&on),
            Toggle {
                value: 1,
                confirm: true
            }
        );
        let off = ss(None, Some(1), Some(1));
        assert_eq!(
            push_toggle(&off),
            Toggle {
                value: 0,
                confirm: false
            }
        );
        let mut s = on;
        apply_push(&mut s, 1);
        assert!(!push_on(&s));
        assert_eq!(s.show_push_setting, Some(1));
    }

    #[test]
    fn block_asks_first_unblock_does_not() {
        let free = ss(Some(2), None, None);
        assert!(!blocked(&free));
        assert_eq!(
            block_toggle(&free),
            Toggle {
                value: ACT_BLOCK,
                confirm: true
            }
        );
        let black = ss(Some(128), None, None);
        assert!(blocked(&black));
        assert_eq!(
            block_toggle(&black),
            Toggle {
                value: ACT_UNBLOCK,
                confirm: false
            }
        );
    }

    #[test]
    fn block_result_patches_follow_status() {
        let mut s = ss(Some(2), Some(0), Some(1));
        apply_block(&mut s, ACT_BLOCK);
        assert_eq!(s.follow_status, Some(128));
        apply_block(&mut s, ACT_UNBLOCK);
        assert_eq!(s.follow_status, None);
        assert_eq!(s.push_setting, Some(0));
    }

    #[test]
    fn mute_reads_and_patches_the_first_entry() {
        assert_eq!(muted(&[]), None);
        let mut dnd = vec![MsgDndSetting { setting: Some(1) }];
        assert_eq!(muted(&dnd), Some(true));
        assert_eq!(mute_setting(true), 0);
        apply_mute(&mut dnd, 0);
        assert_eq!(muted(&dnd), Some(false));
        assert_eq!(mute_setting(false), 1);
        assert_eq!(muted(&[MsgDndSetting { setting: None }]), Some(false));
    }

    #[test]
    fn subtitle_appends_sign_on_a_new_line() {
        let mut u = ImUserInfo {
            mid: Some(42),
            ..ImUserInfo::default()
        };
        assert_eq!(user_subtitle(&u), "UID: 42");
        u.sign = Some(String::new());
        assert_eq!(user_subtitle(&u), "UID: 42");
        u.sign = Some("签名".to_owned());
        assert_eq!(user_subtitle(&u), "UID: 42\n签名");
    }

    #[test]
    fn vip_color_needs_annual_vip() {
        let mut u = ImUserInfo {
            vip_status: Some(1),
            vip_type: Some(2),
            ..ImUserInfo::default()
        };
        assert!(name_vip_colored(&u));
        u.vip_type = Some(1);
        assert!(!name_vip_colored(&u));
        u.vip_type = Some(2);
        u.vip_status = None;
        assert!(!name_vip_colored(&u));
    }
}
