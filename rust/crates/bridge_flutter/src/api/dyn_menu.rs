//! 动态卡片点赞与右上角菜单规则的 FRB 导出（#493）。
//!
//! 规则在 `bili_domain::dyn_menu`；Slint 动态页调同一份。

use bili_domain::dyn_menu as domain;
use flutter_rust_bridge::frb;

/// 菜单里的一项（顺序即基线 `morePanel` 的顺序）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DynMenuEntry {
    WatchLater,
    Save,
    Share,
    ShareMsg,
    TempBlock,
    Check,
    SetTop,
    ReplySetting,
    PubSetting,
    Edit,
    Remove,
    Block,
    Report,
}

impl From<domain::DynMenuItem> for DynMenuEntry {
    fn from(i: domain::DynMenuItem) -> Self {
        use domain::DynMenuItem as D;
        match i {
            D::WatchLater => Self::WatchLater,
            D::Save => Self::Save,
            D::Share => Self::Share,
            D::ShareMsg => Self::ShareMsg,
            D::TempBlock => Self::TempBlock,
            D::Check => Self::Check,
            D::SetTop => Self::SetTop,
            D::ReplySetting => Self::ReplySetting,
            D::PubSetting => Self::PubSetting,
            D::Edit => Self::Edit,
            D::Remove => Self::Remove,
            D::Block => Self::Block,
            D::Report => Self::Report,
        }
    }
}

/// 决定菜单有哪几项要用到的状态。`set_top` 等五项是所在页面有没有提供
/// 那个写操作（基线传进 `AuthorPanel` 的回调非空）。
#[derive(Debug, Clone, Default)]
pub struct DynMenuArgs {
    pub owner: bool,
    pub logged_in: bool,
    pub has_bvid: bool,
    pub comment_type: Option<i64>,
    pub blocked: bool,
    pub set_top: bool,
    pub reply_setting: bool,
    pub pub_setting: bool,
    pub edit: bool,
    pub remove: bool,
}

/// 右上角菜单有哪几项。
#[frb(sync)]
#[must_use]
pub fn dyn_menu_items(args: DynMenuArgs) -> Vec<DynMenuEntry> {
    domain::menu_items(domain::DynMenuInput {
        ops: domain::DynMenuOps {
            set_top: args.set_top,
            reply_setting: args.reply_setting,
            pub_setting: args.pub_setting,
            edit: args.edit,
            remove: args.remove,
        },
        owner: args.owner,
        logged_in: args.logged_in,
        has_bvid: args.has_bvid,
        comment_type: args.comment_type,
        blocked: args.blocked,
    })
    .into_iter()
    .map(Into::into)
    .collect()
}

/// 点一下赞之后。
#[derive(Debug, Clone)]
pub struct DynLikeToggle {
    /// 发给 `dyn/thumb` 的 `up`：1 点赞、2 取消。
    pub up: i32,
    pub liked: bool,
    pub count: i64,
    pub toast: String,
}

/// 点赞 / 取消赞：按当前状态取反，计数加减一。
#[frb(sync)]
#[must_use]
pub fn dyn_like_toggle(liked: bool, count: Option<i64>) -> DynLikeToggle {
    let t = domain::like_toggle(liked, count);
    DynLikeToggle {
        up: t.up,
        liked: t.liked,
        count: t.count,
        toast: t.toast.to_owned(),
    }
}

/// 可见范围怎么改。
#[derive(Debug, Clone)]
pub struct DynPubSetting {
    pub private: bool,
    pub action: String,
    /// 成功后作者行的标记（`None` 清掉）。
    pub badge_after: Option<String>,
}

/// 可见范围（以作者行有没有 `badge_text` 判断当前是不是「仅自己可见」）。
#[frb(sync)]
#[must_use]
pub fn dyn_pub_setting(badge_text: Option<String>) -> DynPubSetting {
    let p = domain::pub_setting(badge_text.as_deref());
    DynPubSetting {
        private: p.private,
        action: p.action.to_owned(),
        badge_after: p.badge_after.map(str::to_owned),
    }
}

/// 互动设置对话框的一行。
#[derive(Debug, Clone)]
pub struct DynReplySettingRow {
    pub label: String,
    pub enabled: bool,
    pub action: i64,
}

/// 互动设置的两行：精选评论、评论区。参数是 `replyInteraction` 返回的状态。
#[frb(sync)]
#[must_use]
pub fn dyn_reply_setting_rows(
    selection_status: i64,
    selection_can_modify: bool,
    reply_status: i64,
    reply_can_modify: bool,
) -> Vec<DynReplySettingRow> {
    let r = bili_domain::reply::ReplyInteract {
        up_reply_selection: bili_domain::reply::InteractStatus {
            can_modify: selection_can_modify,
            status: selection_status,
        },
        up_reply: bili_domain::reply::InteractStatus {
            can_modify: reply_can_modify,
            status: reply_status,
        },
    };
    domain::reply_setting_rows(&r)
        .into_iter()
        .map(|row| DynReplySettingRow {
            label: row.label.to_owned(),
            enabled: row.enabled,
            action: row.action,
        })
        .collect()
}

/// 置顶菜单项的文字。
#[frb(sync)]
#[must_use]
pub fn dyn_set_top_label(is_top: bool) -> String {
    domain::set_top_label(is_top).to_owned()
}

/// 卡片的分享链接。
#[frb(sync)]
#[must_use]
pub fn dyn_share_url(id_str: String) -> String {
    domain::share_url(&id_str)
}

/// 「仅自己可见」的标记文字（可见范围改成功后写回作者行）。
#[frb(sync)]
#[must_use]
pub fn dyn_private_badge() -> String {
    domain::PRIVATE_BADGE.to_owned()
}
