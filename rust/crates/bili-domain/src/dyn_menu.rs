//! 动态卡片的点赞与右上角菜单规则（#493，EPIC #353 模块 7）。
//!
//! 对应基线 `lib/pages/dynamics/widgets/author_panel.dart` 的 `morePanel`、
//! `RequestUtils.onLikeDynamic`，以及 `dynamics_detail/controller.dart` 的
//! 可见范围、互动设置。两端（Flutter 经 FRB `api/dyn_menu.rs`、Slint 动态页）
//! 用同一份：
//!
//! - 菜单有哪几项、什么顺序（[`menu_items`]）：自己 / 别人、登录与否、有没有
//!   评论区、卡片所在页面提供了哪些写操作（[`DynMenuOps`]，同基线各页传进
//!   `AuthorPanel` 的回调）；
//! - 「稍后再看」用哪个稿件（[`watch_later_bvid`]）；
//! - 点赞之后的状态、计数与提示（[`like_toggle`]）；
//! - 可见范围：当前是不是「仅自己可见」、发哪个 action、成功后的标记
//!   （[`pub_setting`]）；
//! - 互动设置两行的文字、能否点、点了发哪个 action（[`reply_setting_rows`]）。

use serde::Serialize;

use crate::dyn_card::{DynCard, DynType};
use crate::reply::ReplyInteract;

/// 菜单里的一项，顺序即基线 `morePanel` 里的顺序。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum DynMenuItem {
    /// 稍后再看（本条或原动态是稿件 / 合集）。
    WatchLater,
    /// 保存动态（截图分享，基线 `SavePanel`）。
    Save,
    /// 分享动态（`opus` 链接）。
    Share,
    /// 分享至消息（评论区是动态 / 图文 / 专栏，且主体没被屏蔽）。
    ShareMsg,
    /// 临时屏蔽这个 UP（本次运行内）。
    TempBlock,
    /// 检查动态（自己的：无账号状态下取一次详情，看是不是被 shadow ban）。
    Check,
    /// 置顶 / 取消置顶（自己的，页面提供时）。
    SetTop,
    /// 互动设置：精选评论、关闭评论（自己的，页面提供时）。
    ReplySetting,
    /// 可见范围（自己的，页面提供时）。
    PubSetting,
    /// 编辑动态（自己的，页面提供时）。
    Edit,
    /// 删除（自己的，页面提供时，要确认）。
    Remove,
    /// 屏蔽（未登录：加进本地黑名单）。
    Block,
    /// 举报（已登录）。
    Report,
    /// 复制正文（#726，基线没有：基线正文可直接拖选，Slint 做不到，见
    /// [`crate::copy_text`]）。追加在末尾，是因为宿主的图标表按枚举顺序取。
    CopyText,
    /// 自由复制：正文放进只读输入框里自己选（#726）。
    FreeCopy,
}

/// 卡片所在页面提供了哪些写操作（基线各页传给 `AuthorPanel` 的回调：传了
/// 才有那一项）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct DynMenuOps {
    pub set_top: bool,
    pub reply_setting: bool,
    pub pub_setting: bool,
    pub edit: bool,
    pub remove: bool,
}

impl DynMenuOps {
    /// 关注动态流（基线 `DynamicsTabPage`：只传了删除）。
    pub const FEED: Self = Self {
        set_top: false,
        reply_setting: false,
        pub_setting: false,
        edit: false,
        remove: true,
    };
    /// 空间动态（基线 `MemberDynamicsPage`：删除、置顶）。
    pub const SPACE: Self = Self {
        set_top: true,
        remove: true,
        ..Self::NONE
    };
    /// 动态详情（基线 `DynamicDetailPage`：可见范围、编辑、互动设置）。
    pub const DETAIL: Self = Self {
        reply_setting: true,
        pub_setting: true,
        edit: true,
        ..Self::NONE
    };
    /// 只读的地方（动态搜索、话题等）。
    pub const NONE: Self = Self {
        set_top: false,
        reply_setting: false,
        pub_setting: false,
        edit: false,
        remove: false,
    };
}

/// 决定菜单有哪几项要用到的状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DynMenuInput {
    pub ops: DynMenuOps,
    /// 作者是主账号自己（未登录恒为否）。基线调试构建对所有动态都当自己，
    /// 两个宿主都不照搬。
    pub owner: bool,
    /// 主账号已登录。
    pub logged_in: bool,
    /// 能加稍后再看（[`watch_later_bvid`] 有结果）。
    pub has_bvid: bool,
    /// `basic.comment_type`。
    pub comment_type: Option<i64>,
    /// 主体是被屏蔽的内容（`major.blocked` 非空）。
    pub blocked: bool,
    /// 有可复制的正文（[`crate::copy_text::dyn_card`] 有结果，#726）。
    pub has_text: bool,
}

impl DynMenuInput {
    /// 从卡片取 `has_bvid` / `comment_type` / `blocked`，其余按参数。
    #[must_use]
    pub fn from_card(card: &DynCard, ops: DynMenuOps, owner: bool, logged_in: bool) -> Self {
        let major = card.content.as_ref().and_then(|c| c.major.as_ref());
        Self {
            ops,
            owner,
            logged_in,
            has_bvid: watch_later_bvid(card).is_some(),
            comment_type: card.basic.as_ref().and_then(|b| b.comment_type),
            blocked: major.is_some_and(|m| m.blocked.is_some()),
            has_text: crate::copy_text::dyn_card(card).is_some(),
        }
    }
}

/// 评论区类型是动态（17）、图文 / 专栏（11、12）：能「分享至消息」
/// （基线 `BiliUtils.isDynOrArticle`）。
#[must_use]
pub const fn is_dyn_or_article(comment_type: Option<i64>) -> bool {
    matches!(comment_type, Some(11 | 12 | 17))
}

/// 右上角菜单有哪几项（基线 `AuthorPanel.morePanel`）。
#[must_use]
pub fn menu_items(input: DynMenuInput) -> Vec<DynMenuItem> {
    use DynMenuItem as M;
    let mut items = Vec::new();
    if input.has_bvid {
        items.push(M::WatchLater);
    }
    items.extend([M::Save, M::Share]);
    if is_dyn_or_article(input.comment_type) && !input.blocked {
        items.push(M::ShareMsg);
    }
    // 复制两项挨着分享（#726）；没有正文的卡片（纯转发、纯视频）不给。
    if input.has_text {
        items.extend([M::CopyText, M::FreeCopy]);
    }
    items.push(M::TempBlock);
    if input.owner {
        items.push(M::Check);
        let ops = input.ops;
        if ops.set_top {
            items.push(M::SetTop);
        }
        if ops.reply_setting {
            items.push(M::ReplySetting);
        }
        if ops.pub_setting {
            items.push(M::PubSetting);
        }
        if ops.edit {
            items.push(M::Edit);
        }
        if ops.remove {
            items.push(M::Remove);
        }
    }
    items.push(if input.logged_in { M::Report } else { M::Block });
    items
}

/// 「稍后再看」用的稿件：本条是稿件 / 合集就用本条的，否则看转发的原动态
/// （基线 `morePanel` 里的 `getBvid`）。
#[must_use]
pub fn watch_later_bvid(card: &DynCard) -> Option<String> {
    fn own(card: &DynCard) -> Option<String> {
        let major = card.content.as_ref()?.major.as_ref()?;
        let arc = match card.kind {
            DynType::Av => major.archive.as_ref(),
            DynType::UgcSeason => major.ugc_season.as_ref(),
            _ => None,
        }?;
        arc.bvid.clone().filter(|b| !b.is_empty())
    }
    own(card).or_else(|| card.orig.as_deref().and_then(own))
}

/// 点一下赞之后。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DynLikeToggle {
    /// 发给 `dyn/thumb` 的 `up`：1 点赞、2 取消。
    pub up: i32,
    /// 成功后的状态与计数。
    pub liked: bool,
    pub count: i64,
    /// 成功后的提示。
    pub toast: &'static str,
}

/// 点赞 / 取消赞（基线 `onLikeDynamic`）：按当前状态取反，计数加减一。
#[must_use]
pub fn like_toggle(liked: bool, count: Option<i64>) -> DynLikeToggle {
    let count = count.unwrap_or(0);
    if liked {
        DynLikeToggle {
            up: 2,
            liked: false,
            count: count - 1,
            toast: "取消赞",
        }
    } else {
        DynLikeToggle {
            up: 1,
            liked: true,
            count: count + 1,
            toast: "点赞成功",
        }
    }
}

/// 「仅自己可见」的标记（基线写回 `badge_text`）。
pub const PRIVATE_BADGE: &str = "仅自己可见";

/// 可见范围怎么改。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DynPubSetting {
    /// 当前是「仅自己可见」（基线以作者行有没有 `badge_text` 判断）。
    pub private: bool,
    /// 发给 `private_pub_setting` 的 action。
    pub action: &'static str,
    /// 成功后作者行的标记（`None` 清掉）。
    pub badge_after: Option<&'static str>,
}

/// 可见范围：对话框里只有「切到另一边」那一项能点。
#[must_use]
pub fn pub_setting(badge_text: Option<&str>) -> DynPubSetting {
    let private = badge_text.is_some();
    DynPubSetting {
        private,
        action: if private { "public_pub" } else { "private_pub" },
        badge_after: if private { None } else { Some(PRIVATE_BADGE) },
    }
}

/// 互动设置对话框的一行。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DynReplySettingRow {
    pub label: &'static str,
    /// 当前账号能不能改（不能时灰掉）。
    pub enabled: bool,
    /// 发给 `reply/subject/modify` 的 action。
    pub action: i64,
}

/// 互动设置的两行（基线 `onSetReplySubject` 的对话框）：精选评论（开 1 / 停 2）、
/// 评论区（关 3 / 恢复 4）。
#[must_use]
pub fn reply_setting_rows(r: &ReplyInteract) -> [DynReplySettingRow; 2] {
    let selection = r.up_reply_selection.status == 1;
    let reply = r.up_reply.status == 1;
    [
        DynReplySettingRow {
            label: if selection {
                "停止评论精选"
            } else {
                "开启评论精选"
            },
            enabled: r.up_reply_selection.can_modify,
            action: if selection { 2 } else { 1 },
        },
        DynReplySettingRow {
            label: if reply {
                "关闭评论"
            } else {
                "恢复评论"
            },
            enabled: r.up_reply.can_modify,
            action: if reply { 3 } else { 4 },
        },
    ]
}

/// 卡片的分享链接（基线 `${HttpString.opusBaseUrl}/${item.idStr}`）。
#[must_use]
pub fn share_url(id_str: &str) -> String {
    format!("https://www.bilibili.com/opus/{id_str}")
}

/// 置顶菜单项的文字（基线 `'${isTop ? '取消' : ''}置顶'`）。
#[must_use]
pub const fn set_top_label(is_top: bool) -> &'static str {
    if is_top { "取消置顶" } else { "置顶" }
}

/// 卡片右上角的置顶标签文字（基线 `ModuleTag(text: '置顶')`）。
pub const TOP_TAG: &str = "置顶";

/// 空间动态置顶 / 取消置顶成功后，列表怎么变（基线
/// `MemberDynamicsController.onSetTop`）：先把第一条的置顶标记清掉（基线认定
/// 原来置顶的那条在第一条）；置顶时再给这条打上标记并挪到第一条。取消置顶
/// 不挪位置。`was_top` 是操作前这条是不是置顶。
///
/// 现在只有 Slint 在用：Flutter 的空间动态列表还是 Dart `DynamicItemModel`，
/// `MemberDynamicsController.onSetTop` 暂留同一套 Dart 实现，随动态卡片改接
/// FRB（删 `DynamicItemModel`）时改调这里（#499）。
pub fn apply_space_set_top(cards: &mut Vec<DynCard>, id: &str, was_top: bool) {
    fn mark(card: &mut DynCard, top: bool) {
        card.tag = top.then(|| TOP_TAG.to_owned());
        if let Some(a) = card.author.as_mut() {
            a.is_top = Some(top);
        }
    }
    if let Some(first) = cards.first_mut() {
        mark(first, false);
    }
    if was_top {
        return;
    }
    if let Some(i) = cards.iter().position(|c| c.id_str.as_deref() == Some(id)) {
        let mut card = cards.remove(i);
        mark(&mut card, true);
        cards.insert(0, card);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::dyn_card::{DynArchive, DynBasic, DynBlocked, DynContent, DynMajor, MajorType};
    use crate::reply::InteractStatus;

    fn video(bvid: &str) -> DynCard {
        DynCard {
            kind: DynType::Av,
            content: Some(DynContent {
                major: Some(DynMajor {
                    kind: MajorType::Archive,
                    archive: Some(DynArchive {
                        bvid: Some(bvid.to_owned()),
                        ..DynArchive::default()
                    }),
                    ..DynMajor::default()
                }),
                ..DynContent::default()
            }),
            ..DynCard::default()
        }
    }

    #[test]
    fn watch_later_takes_own_then_orig() {
        assert_eq!(watch_later_bvid(&video("BV1a")).as_deref(), Some("BV1a"));
        let forward = DynCard {
            kind: DynType::Forward,
            orig: Some(Box::new(video("BV1b"))),
            ..DynCard::default()
        };
        assert_eq!(watch_later_bvid(&forward).as_deref(), Some("BV1b"));
        assert_eq!(watch_later_bvid(&DynCard::default()), None);
        // 类型不是稿件时不看 archive。
        let mut word = video("BV1c");
        word.kind = DynType::Word;
        assert_eq!(watch_later_bvid(&word), None);
    }

    #[test]
    fn menu_for_others_and_guests() {
        use DynMenuItem as M;
        let guest = DynMenuInput::default();
        assert_eq!(
            menu_items(guest),
            [M::Save, M::Share, M::TempBlock, M::Block]
        );
        let other = DynMenuInput {
            logged_in: true,
            has_bvid: true,
            comment_type: Some(17),
            ..guest
        };
        assert_eq!(
            menu_items(other),
            [
                M::WatchLater,
                M::Save,
                M::Share,
                M::ShareMsg,
                M::TempBlock,
                M::Report
            ]
        );
        // 稿件的评论区类型是 1：不能分享至消息；主体被屏蔽也不能。
        let av = DynMenuInput {
            comment_type: Some(1),
            ..other
        };
        assert!(!menu_items(av).contains(&M::ShareMsg));
        let blocked = DynMenuInput {
            blocked: true,
            ..other
        };
        assert!(!menu_items(blocked).contains(&M::ShareMsg));
        // 有正文才有两项复制，挨在分享后面（#726）。
        let text = DynMenuInput {
            has_text: true,
            ..guest
        };
        assert_eq!(
            menu_items(text),
            [
                M::Save,
                M::Share,
                M::CopyText,
                M::FreeCopy,
                M::TempBlock,
                M::Block
            ]
        );
    }

    #[test]
    fn owner_items_follow_the_page() {
        use DynMenuItem as M;
        let me = DynMenuInput {
            owner: true,
            logged_in: true,
            comment_type: Some(17),
            ..DynMenuInput::default()
        };
        let head = [M::Save, M::Share, M::ShareMsg, M::TempBlock, M::Check];
        let feed = menu_items(DynMenuInput {
            ops: DynMenuOps::FEED,
            ..me
        });
        assert_eq!(feed[..5], head);
        assert_eq!(feed[5..], [M::Remove, M::Report]);
        let space = menu_items(DynMenuInput {
            ops: DynMenuOps::SPACE,
            ..me
        });
        assert_eq!(space[5..], [M::SetTop, M::Remove, M::Report]);
        let detail = menu_items(DynMenuInput {
            ops: DynMenuOps::DETAIL,
            ..me
        });
        assert_eq!(
            detail[5..],
            [M::ReplySetting, M::PubSetting, M::Edit, M::Report]
        );
        // 只读的地方：自己的也只有「检查动态」。
        assert_eq!(menu_items(me)[5..], [M::Report]);
    }

    #[test]
    fn input_from_card() {
        let mut card = video("BV1a");
        card.basic = Some(DynBasic {
            comment_type: Some(1),
            ..DynBasic::default()
        });
        let input = DynMenuInput::from_card(&card, DynMenuOps::FEED, false, true);
        assert!(input.has_bvid && !input.blocked);
        assert_eq!(input.comment_type, Some(1));
        if let Some(m) = card.content.as_mut().and_then(|c| c.major.as_mut()) {
            m.blocked = Some(DynBlocked::default());
        }
        assert!(DynMenuInput::from_card(&card, DynMenuOps::FEED, false, true).blocked);
        // 纯视频动态没有正文，不给复制；带一句话就有。
        assert!(!input.has_text);
        if let Some(c) = card.content.as_mut() {
            c.desc = Some(crate::dyn_card::DynText {
                text: Some("一句话".to_owned()),
                nodes: Vec::new(),
            });
        }
        assert!(DynMenuInput::from_card(&card, DynMenuOps::FEED, false, true).has_text);
    }

    #[test]
    fn like_flips_state_and_count() {
        let on = like_toggle(false, Some(9));
        assert_eq!(
            (on.up, on.liked, on.count, on.toast),
            (1, true, 10, "点赞成功")
        );
        let off = like_toggle(true, Some(10));
        assert_eq!(
            (off.up, off.liked, off.count, off.toast),
            (2, false, 9, "取消赞")
        );
        assert_eq!(like_toggle(false, None).count, 1);
    }

    #[test]
    fn pub_setting_flips_badge() {
        let p = pub_setting(None);
        assert_eq!(
            (p.private, p.action, p.badge_after),
            (false, "private_pub", Some(PRIVATE_BADGE))
        );
        let p = pub_setting(Some("仅自己可见"));
        assert_eq!(
            (p.private, p.action, p.badge_after),
            (true, "public_pub", None)
        );
    }

    #[test]
    fn reply_setting_actions() {
        let r = ReplyInteract {
            up_reply_selection: InteractStatus {
                can_modify: true,
                status: 1,
            },
            up_reply: InteractStatus {
                can_modify: false,
                status: 0,
            },
        };
        let [sel, reply] = reply_setting_rows(&r);
        assert_eq!(
            (sel.label, sel.enabled, sel.action),
            ("停止评论精选", true, 2)
        );
        assert_eq!(
            (reply.label, reply.enabled, reply.action),
            ("恢复评论", false, 4)
        );
    }

    #[test]
    fn labels_and_links() {
        assert_eq!(share_url("123"), "https://www.bilibili.com/opus/123");
        assert_eq!(set_top_label(true), "取消置顶");
        assert_eq!(set_top_label(false), "置顶");
    }

    fn card(id: &str, top: bool) -> DynCard {
        DynCard {
            id_str: Some(id.to_owned()),
            tag: top.then(|| TOP_TAG.to_owned()),
            author: Some(crate::dyn_card::DynAuthor {
                is_top: Some(top),
                ..Default::default()
            }),
            ..DynCard::default()
        }
    }

    fn ids(cards: &[DynCard]) -> Vec<(&str, Option<&str>, Option<bool>)> {
        cards
            .iter()
            .map(|c| {
                (
                    c.id_str.as_deref().unwrap_or_default(),
                    c.tag.as_deref(),
                    c.author.as_ref().and_then(|a| a.is_top),
                )
            })
            .collect()
    }

    #[test]
    fn space_set_top_moves_to_front_and_clears_old_top() {
        let mut cards = vec![card("a", true), card("b", false), card("c", false)];
        apply_space_set_top(&mut cards, "c", false);
        assert_eq!(
            ids(&cards),
            [
                ("c", Some("置顶"), Some(true)),
                ("a", None, Some(false)),
                ("b", None, Some(false)),
            ]
        );
    }

    #[test]
    fn space_cancel_top_clears_first_without_moving() {
        let mut cards = vec![card("a", true), card("b", false)];
        apply_space_set_top(&mut cards, "a", true);
        assert_eq!(
            ids(&cards),
            [("a", None, Some(false)), ("b", None, Some(false))]
        );
        // 找不到这条时也只清第一条（基线同）。
        let mut cards = vec![card("a", true)];
        apply_space_set_top(&mut cards, "x", false);
        assert_eq!(ids(&cards), [("a", None, Some(false))]);
        apply_space_set_top(&mut Vec::new(), "x", false);
    }
}
