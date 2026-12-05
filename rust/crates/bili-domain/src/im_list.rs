//! 私信会话列表（消息页）的规则（issue #553）。
//!
//! 基线把这些决定写在 Flutter 的页面与控制器里：
//!
//! - 顶部四个消息入口的顺序、各自的未读数从哪一项取、「收到的赞」关掉时
//!   怎么办（`whisper/controller.dart` 的 `msgFeedTopItems` 与
//!   `queryMsgFeedUnread`）；
//! - 顶栏消息红点要查哪几项（`main/controller.dart` 的 `queryUnreadMsg`）；
//! - 长按 / 右键菜单有哪几项（`whisper/widgets/item.dart`）；
//! - 点一条会话去哪（同上的 `onTap`）；
//! - 置顶 / 免打扰 / 标为已读成功后列表怎么改（`common_whisper_controller.dart`）；
//! - 「…」菜单里「UP 主小助手」打开谁、用哪张头像（`three_dot_ext.dart`）。
//!
//! 换掉宿主时这些都得原样存在，按 AGENTS.md §2 下沉到这里。Flutter 已冻结
//! （#582），冻结的 `lib/` 不改接；调用方是 Slint 的消息页。

use serde::Serialize;

use crate::im::{ImSession, SessionTargetKind, UnreadStyle};
use crate::msg::{FeedBadgeSelection, MsgFeedUnread};

// ------------------------------------------------------ 顶栏红点

/// 消息红点的显示方式（基线 `DynamicBadgeMode`，消息与动态共用这个枚举）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub enum MsgBadgeMode {
    /// 不显示，也不查。
    Hidden,
    /// 只画一个点。
    Point,
    /// 画数字。基线默认值。
    #[default]
    Number,
}

/// 红点要算哪几项（基线 `MsgUnReadType`，设置页逐项勾选）。默认全勾。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[allow(clippy::struct_excessive_bools)]
pub struct MsgUnreadTypes {
    /// 私信。
    pub pm: bool,
    pub reply: bool,
    pub at: bool,
    pub like: bool,
    pub sys_msg: bool,
}

impl Default for MsgUnreadTypes {
    fn default() -> Self {
        Self {
            pm: true,
            reply: true,
            at: true,
            like: true,
            sys_msg: true,
        }
    }
}

impl MsgUnreadTypes {
    /// 勾着的几项的 `MsgUnReadType` 下标（升序，设置「消息未读类型」多选框的
    /// 初值）。
    #[must_use]
    pub fn indices(self) -> Vec<usize> {
        [self.pm, self.reply, self.at, self.like, self.sys_msg]
            .iter()
            .enumerate()
            .filter(|(_, on)| **on)
            .map(|(i, _)| i)
            .collect()
    }

    fn is_empty(self) -> bool {
        !(self.pm || self.reply || self.at || self.like || self.sys_msg)
    }
}

/// 这一轮红点要发哪几个请求。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MsgBadgePlan {
    /// 要不要查私信未读（不查就按 0 算）。
    pub pm: bool,
    /// 消息中心那一项按什么勾选集算；`None` 是一项都不算、不发请求（按 0 算）。
    pub feed: Option<FeedBadgeSelection>,
}

/// 顶栏消息红点这一轮怎么查。`None` 是不查、直接清掉红点。
///
/// 基线 `queryUnreadMsg`：没登录、一项都没勾、或模式是「隐藏」时清掉红点；
/// 否则私信与消息中心各查一次。「赞」是两级开关（勾了 like 且没开
/// `disableLikeMsg`）。消息中心一项都不算时不发请求，结果同样是 0
/// （基线判的是「除私信外还勾了别的没有」，多发一次再加 0）。登录与否由
/// 宿主判。
#[must_use]
pub fn msg_badge_plan(
    types: MsgUnreadTypes,
    mode: MsgBadgeMode,
    disable_like: bool,
) -> Option<MsgBadgePlan> {
    if types.is_empty() || mode == MsgBadgeMode::Hidden {
        return None;
    }
    let pick = FeedBadgeSelection {
        reply: types.reply,
        at: types.at,
        like: types.like && !disable_like,
        sys_msg: types.sys_msg,
    };
    let any = pick.reply || pick.at || pick.like || pick.sys_msg;
    Some(MsgBadgePlan {
        pm: types.pm,
        feed: any.then_some(pick),
    })
}

// ------------------------------------------------------ 顶部四个入口

/// 消息页顶部的一个入口。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum MsgFeedEntry {
    /// 回复我的。
    Reply,
    /// @我。
    At,
    /// 收到的赞。
    Like,
    /// 系统通知。
    SysMsg,
}

/// 四个入口的顺序（基线 `msgFeedTopItems`）。
pub const MSG_FEED_ENTRIES: [MsgFeedEntry; 4] = [
    MsgFeedEntry::Reply,
    MsgFeedEntry::At,
    MsgFeedEntry::Like,
    MsgFeedEntry::SysMsg,
];

impl MsgFeedEntry {
    /// 能不能点。只有「收到的赞」会被设置关掉，关掉时点了提示「已禁用」。
    #[must_use]
    pub fn enabled(self, disable_like: bool) -> bool {
        !(self == Self::Like && disable_like)
    }

    /// 入口上的未读数。「收到的赞」关掉时恒为 0。
    #[must_use]
    pub fn unread(self, unread: &MsgFeedUnread, disable_like: bool) -> i64 {
        match self {
            Self::Reply => unread.reply,
            Self::At => unread.at,
            Self::Like if disable_like => 0,
            Self::Like => unread.like,
            Self::SysMsg => unread.sys_msg,
        }
    }
}

// ------------------------------------------------------ 会话条目

/// 头像右下角的角标（基线 `PendantAvatar` 的 `badgeType`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum AvatarBadge {
    None,
    /// 个人认证。
    Person,
    /// 机构认证。
    Institution,
    /// 大会员。
    Vip,
}

/// 认证优先：有认证类型（≥ 0）就按认证画（0 个人、1 机构、其余不画），
/// 没有认证才看会员状态。
#[must_use]
pub fn avatar_badge(official_type: Option<i32>, vip_status: Option<i64>) -> AvatarBadge {
    match official_type {
        Some(0) => AvatarBadge::Person,
        Some(1) => AvatarBadge::Institution,
        Some(t) if t >= 0 => AvatarBadge::None,
        _ if vip_status.is_some_and(|v| v > 0) => AvatarBadge::Vip,
        _ => AvatarBadge::None,
    }
}

/// 昵称要不要染成会员色：会员有效且是年度及以上（`vip_type == 2`）。
#[must_use]
pub fn name_vip_colored(session: &ImSession) -> bool {
    session.vip_status.unwrap_or(0) > 0 && session.vip_type == Some(2)
}

// ------------------------------------------------------ 会话菜单

/// 长按 / 右键一条会话弹出的一项。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum SessionAction {
    /// 置顶 / 移除置顶（看 `is_pinned`）。
    TogglePin,
    /// 标为已读。
    MarkRead,
    /// 开启 / 关闭免打扰（看 `is_muted`）。
    ToggleMute,
    /// 删除（先确认「确定删除该对话？」）。
    Delete,
}

/// 一条会话的菜单项，按显示顺序。
///
/// 基线：置顶对所有会话都有；其余三项只给私聊。「标为已读」只在有未读时
/// 出现（基线调试包恒出现，这里按发布包）。
#[must_use]
pub fn session_actions(session: &ImSession) -> Vec<SessionAction> {
    let mut out = vec![SessionAction::TogglePin];
    if session.target.kind == SessionTargetKind::Private {
        if session.unread_style != UnreadStyle::None {
            out.push(SessionAction::MarkRead);
        }
        out.push(SessionAction::ToggleMute);
        out.push(SessionAction::Delete);
    }
    out
}

/// 免打扰接口的 `setting`：当前已开就传 0（关），否则 1（开）。
#[must_use]
pub fn dnd_setting(currently_muted: bool) -> i64 {
    i64::from(!currently_muted)
}

// ------------------------------------------------------ 点开去哪

/// 点一条会话之后做什么。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum SessionOpen {
    /// 私信详情，对方 mid。
    Private(i64),
    /// 二级会话列表，已映射好的页面类型。
    Secondary(i32),
    /// 系统通知页。
    SysMsg,
    /// 只提示这句话（映射不出页面的折叠 / 系统会话，提示枚举名）。
    Toast(String),
    /// 什么也不做（群聊、客服、未知；私聊缺 mid）。
    None,
}

impl SessionOpen {
    /// 点完回来要不要刷新列表（基线 `onReturn`）：真的进了某一页才刷新。
    #[must_use]
    pub fn refresh_on_return(&self) -> bool {
        matches!(self, Self::Private(_) | Self::Secondary(_) | Self::SysMsg)
    }
}

/// 系统会话里唯一有去处的那一种的枚举名。
const SYSTEM_TYPE_NAME: &str = "SESSION_TYPE_SYSTEM";

/// 点一条会话去哪（基线 `WhisperSessionItem.onTap`）。
#[must_use]
pub fn session_open(session: &ImSession) -> SessionOpen {
    let t = &session.target;
    let unknown = || {
        SessionOpen::Toast(
            t.type_name
                .clone()
                .unwrap_or_else(|| "未知会话类型".to_owned()),
        )
    };
    match t.kind {
        SessionTargetKind::Private => t.talker_uid.map_or(SessionOpen::None, SessionOpen::Private),
        SessionTargetKind::Fold => t
            .fold_page_type
            .map_or_else(unknown, SessionOpen::Secondary),
        SessionTargetKind::System if t.type_name.as_deref() == Some(SYSTEM_TYPE_NAME) => {
            SessionOpen::SysMsg
        }
        SessionTargetKind::System => unknown(),
        SessionTargetKind::Group | SessionTargetKind::Customer | SessionTargetKind::Unknown => {
            SessionOpen::None
        }
    }
}

// ------------------------------------------------------ 写成功后改列表

/// 置顶 / 取消置顶成功后改列表：改标记，置顶时挪到最前（取消置顶时基线
/// 不调整顺序）。`index` 越界什么也不做。
pub fn apply_pinned(list: &mut Vec<ImSession>, index: usize, pinned: bool) {
    let Some(item) = list.get_mut(index) else {
        return;
    };
    item.is_pinned = pinned;
    if pinned {
        let item = list.remove(index);
        list.insert(0, item);
    }
}

/// 标为已读成功后清掉一条的未读。
pub fn clear_unread(session: &mut ImSession) {
    session.unread_style = UnreadStyle::None;
    session.unread_number = 0;
}

/// 一键已读成功后清掉整页的未读（基线只改有未读的那几条，结果相同）。
pub fn clear_all_unread(list: &mut [ImSession]) {
    for s in list.iter_mut() {
        if s.unread_style != UnreadStyle::None {
            clear_unread(s);
        }
    }
}

// ------------------------------------------------------ UP 主小助手

/// 「…」菜单里「UP 主小助手」打开的私信对象。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UpHelperTarget {
    pub talker_id: i64,
    /// 头像：两个已知小助手用固定图，其余用菜单项自带的图标。
    pub face: Option<String>,
}

/// 从菜单项的 `url` 里取对方 mid（基线正则 `/(\d{3,})` 的第一处匹配），
/// 取不到（或数字溢出）就是 `None`，点了没反应。
#[must_use]
pub fn up_helper_target(url: Option<&str>, icon: Option<&str>) -> Option<UpHelperTarget> {
    let url = url?;
    let bytes = url.as_bytes();
    let digits = bytes.iter().enumerate().find_map(|(i, b)| {
        if *b != b'/' {
            return None;
        }
        let rest = &url[i + 1..];
        let n = rest.bytes().take_while(u8::is_ascii_digit).count();
        (n >= 3).then(|| &rest[..n])
    })?;
    let talker_id: i64 = digits.parse().ok()?;
    let face = match talker_id {
        844_424_930_131_966 => Some(
            "https://message.biliimg.com/bfs/im/489a63efadfb202366c2f88853d2217b5ddc7a13.png"
                .to_owned(),
        ),
        844_424_930_131_964 => Some(
            "https://i0.hdslb.com/bfs/im_new/58eda511672db078466e7ab8db22a95c1503684976.png"
                .to_owned(),
        ),
        _ => icon.map(str::to_owned),
    };
    Some(UpHelperTarget { talker_id, face })
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::im::SessionTarget;

    #[test]
    fn unread_type_indices() {
        assert_eq!(MsgUnreadTypes::default().indices(), vec![0, 1, 2, 3, 4]);
        let t = MsgUnreadTypes {
            pm: false,
            like: false,
            ..MsgUnreadTypes::default()
        };
        assert_eq!(t.indices(), vec![1, 2, 4]);
    }

    fn private(talker: i64, unread: UnreadStyle) -> ImSession {
        ImSession {
            target: SessionTarget {
                kind: SessionTargetKind::Private,
                talker_uid: Some(talker),
                ..SessionTarget::default()
            },
            unread_style: unread,
            unread_number: 3,
            ..ImSession::default()
        }
    }

    #[test]
    fn avatar_badge_prefers_official_then_vip() {
        assert_eq!(avatar_badge(Some(0), Some(1)), AvatarBadge::Person);
        assert_eq!(avatar_badge(Some(1), None), AvatarBadge::Institution);
        assert_eq!(avatar_badge(Some(2), Some(1)), AvatarBadge::None);
        assert_eq!(avatar_badge(None, Some(1)), AvatarBadge::Vip);
        assert_eq!(avatar_badge(Some(-1), Some(1)), AvatarBadge::Vip);
        assert_eq!(avatar_badge(None, Some(0)), AvatarBadge::None);
        let mut s = ImSession {
            vip_status: Some(1),
            vip_type: Some(2),
            ..ImSession::default()
        };
        assert!(name_vip_colored(&s));
        s.vip_type = Some(1);
        assert!(!name_vip_colored(&s));
    }

    #[test]
    fn badge_plan_follows_query_unread_msg() {
        let all = MsgUnreadTypes::default();
        let plan = msg_badge_plan(all, MsgBadgeMode::Number, false).expect("查");
        assert!(plan.pm);
        assert_eq!(
            plan.feed,
            Some(FeedBadgeSelection {
                reply: true,
                at: true,
                like: true,
                sys_msg: true
            })
        );
        assert_eq!(msg_badge_plan(all, MsgBadgeMode::Hidden, false), None);
        let none = MsgUnreadTypes {
            pm: false,
            reply: false,
            at: false,
            like: false,
            sys_msg: false,
        };
        assert_eq!(msg_badge_plan(none, MsgBadgeMode::Number, false), None);
        // 只勾了赞、又关掉了赞：不查消息中心。
        let like_only = MsgUnreadTypes { like: true, ..none };
        assert_eq!(
            msg_badge_plan(like_only, MsgBadgeMode::Point, true),
            Some(MsgBadgePlan {
                pm: false,
                feed: None
            })
        );
    }

    #[test]
    fn entries_keep_baseline_order_and_like_switch() {
        let u = MsgFeedUnread {
            at: 1,
            like: 2,
            reply: 4,
            sys_msg: 8,
        };
        let counts: Vec<i64> = MSG_FEED_ENTRIES
            .iter()
            .map(|e| e.unread(&u, false))
            .collect();
        assert_eq!(counts, [4, 1, 2, 8]);
        assert_eq!(MsgFeedEntry::Like.unread(&u, true), 0);
        assert!(!MsgFeedEntry::Like.enabled(true));
        assert!(MsgFeedEntry::Reply.enabled(true));
    }

    #[test]
    fn menu_items_depend_on_kind_and_unread() {
        assert_eq!(
            session_actions(&private(1, UnreadStyle::Dot)),
            [
                SessionAction::TogglePin,
                SessionAction::MarkRead,
                SessionAction::ToggleMute,
                SessionAction::Delete
            ]
        );
        assert_eq!(
            session_actions(&private(1, UnreadStyle::None)),
            [
                SessionAction::TogglePin,
                SessionAction::ToggleMute,
                SessionAction::Delete
            ]
        );
        let fold = ImSession {
            target: SessionTarget {
                kind: SessionTargetKind::Fold,
                ..SessionTarget::default()
            },
            unread_style: UnreadStyle::Number,
            ..ImSession::default()
        };
        assert_eq!(session_actions(&fold), [SessionAction::TogglePin]);
        assert_eq!(dnd_setting(true), 0);
        assert_eq!(dnd_setting(false), 1);
    }

    #[test]
    fn open_follows_on_tap() {
        assert_eq!(
            session_open(&private(7, UnreadStyle::None)),
            SessionOpen::Private(7)
        );
        let mut s = ImSession::default();
        s.target.kind = SessionTargetKind::Fold;
        s.target.fold_page_type = Some(3);
        assert_eq!(session_open(&s), SessionOpen::Secondary(3));
        s.target.fold_page_type = None;
        s.target.type_name = Some("SESSION_TYPE_X".to_owned());
        assert_eq!(
            session_open(&s),
            SessionOpen::Toast("SESSION_TYPE_X".to_owned())
        );
        s.target.kind = SessionTargetKind::System;
        s.target.type_name = Some("SESSION_TYPE_SYSTEM".to_owned());
        assert_eq!(session_open(&s), SessionOpen::SysMsg);
        s.target.type_name = None;
        assert_eq!(
            session_open(&s),
            SessionOpen::Toast("未知会话类型".to_owned())
        );
        s.target.kind = SessionTargetKind::Group;
        assert_eq!(session_open(&s), SessionOpen::None);
        assert!(!SessionOpen::None.refresh_on_return());
        assert!(SessionOpen::SysMsg.refresh_on_return());
    }

    #[test]
    fn pin_moves_to_top_only_when_pinning() {
        let mut list = vec![
            private(1, UnreadStyle::None),
            private(2, UnreadStyle::None),
            private(3, UnreadStyle::None),
        ];
        apply_pinned(&mut list, 2, true);
        let order: Vec<_> = list.iter().map(|s| s.target.talker_uid).collect();
        assert_eq!(order, [Some(3), Some(1), Some(2)]);
        assert!(list[0].is_pinned);
        apply_pinned(&mut list, 0, false);
        assert_eq!(list[0].target.talker_uid, Some(3));
        assert!(!list[0].is_pinned);
        apply_pinned(&mut list, 9, true);
        assert_eq!(list.len(), 3);
    }

    #[test]
    fn clear_all_unread_resets_counts() {
        let mut list = vec![
            private(1, UnreadStyle::Number),
            private(2, UnreadStyle::None),
        ];
        clear_all_unread(&mut list);
        assert_eq!(list[0].unread_style, UnreadStyle::None);
        assert_eq!(list[0].unread_number, 0);
        // 本来就没有未读的那条不动（它的数字基线也不改）。
        assert_eq!(list[1].unread_number, 3);
    }

    #[test]
    fn up_helper_takes_first_long_number_after_slash() {
        assert_eq!(
            up_helper_target(Some("bilibili://im/12/844424930131966?x=1"), Some("i")),
            Some(UpHelperTarget {
                talker_id: 844_424_930_131_966,
                face: Some(
                    "https://message.biliimg.com/bfs/im/489a63efadfb202366c2f88853d2217b5ddc7a13.png"
                        .to_owned()
                ),
            })
        );
        assert_eq!(
            up_helper_target(Some("https://x/a/123"), Some("icon")),
            Some(UpHelperTarget {
                talker_id: 123,
                face: Some("icon".to_owned())
            })
        );
        assert_eq!(up_helper_target(Some("https://x/12"), None), None);
        assert_eq!(up_helper_target(None, None), None);
        assert_eq!(
            up_helper_target(Some("/99999999999999999999999"), None),
            None,
            "溢出时基线 int.parse 会抛异常，点了没反应"
        );
    }
}
