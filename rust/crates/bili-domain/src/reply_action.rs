//! 评论区写操作的规则（#386）：点赞 / 点踩后的本地状态、长按菜单里哪几项
//! 出现、举报理由表、回复楼中楼时正文的前缀。
//!
//! 这些原来散在 Flutter 的评论组件里（`zan_grpc.dart`、`reply_item_grpc.dart`
//! 的 `_morePanel`、`report.dart` 的 `ReportOptions.commentReport`、
//! `reply_new/view.dart`）。两个宿主（Flutter、Slint）都要同一套，所以下沉到
//! 这里；文案（「点赞成功」之类）仍在宿主。
//!
//! 请求本身在 `bili_api::reply_write`。

/// 评论的「我的态度」（gRPC `ReplyControl.action`）：0 未操作、1 已赞、2 已踩。
pub mod action {
    pub const NONE: i64 = 0;
    pub const LIKED: i64 = 1;
    pub const DISLIKED: i64 = 2;
}

/// 一条评论的赞踩状态：`action` 见 [`action`]，`like` 是点赞数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplyVote {
    pub action: i64,
    pub like: i64,
}

impl ReplyVote {
    /// 点赞按钮要发的目标状态：已赞时发「取消」，否则发「点赞」。
    #[must_use]
    pub const fn like_target(self) -> bool {
        self.action != action::LIKED
    }

    /// 点踩按钮要发的目标状态：已踩时发「取消」，否则发「点踩」。
    #[must_use]
    pub const fn dislike_target(self) -> bool {
        self.action != action::DISLIKED
    }

    /// 点赞请求成功之后的本地状态（基线 `ZanButtonGrpc.onLikeReply`）。
    ///
    /// 已踩时点赞：服务端会同时撤掉踩，计数加一、状态变「已赞」。
    #[must_use]
    pub const fn after_like(self) -> Self {
        if self.action == action::LIKED {
            Self {
                action: action::NONE,
                like: self.like - 1,
            }
        } else {
            Self {
                action: action::LIKED,
                like: self.like + 1,
            }
        }
    }

    /// 点踩请求成功之后的本地状态（基线 `ZanButtonGrpc.onHateReply`）。
    ///
    /// 已赞时点踩：赞被撤掉，计数减一。
    #[must_use]
    pub const fn after_dislike(self) -> Self {
        if self.action == action::DISLIKED {
            Self {
                action: action::NONE,
                like: self.like,
            }
        } else {
            Self {
                action: action::DISLIKED,
                like: if self.action == action::LIKED {
                    self.like - 1
                } else {
                    self.like
                },
            }
        }
    }
}

/// 长按 / 「更多」菜单里与身份有关的几项（基线 `_morePanel`）。复制等人人都有
/// 的项不在这里。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ReplyMenu {
    /// 删除：我是 UP 主，或这条是我发的。
    pub delete: bool,
    /// 举报：已登录。
    pub report: bool,
    /// 屏蔽（本地黑名单）：未登录时代替举报出现。
    pub block: bool,
    /// 置顶 / 取消置顶：我是 UP 主、且这是根评论列表里的一条（楼中楼与预览
    /// 里的子评论没有）。
    pub top: bool,
    /// 检查评论（#612，反诈自检）：这条是我发的（基线 `item.mid == ownerMid`，
    /// 调试包对所有评论都给，这里不跟）。
    pub check: bool,
}

/// 菜单项。`viewer_mid` 是当前主账号（未登录为 0），`up_mid` 是评论区 UP 主，
/// `author_mid` 是这条评论的作者；`root_list` 为「根评论列表里的一条」。
#[must_use]
pub const fn reply_menu(
    viewer_mid: i64,
    up_mid: i64,
    author_mid: i64,
    root_list: bool,
) -> ReplyMenu {
    let logged_in = viewer_mid != 0;
    ReplyMenu {
        delete: viewer_mid == up_mid || viewer_mid == author_mid,
        report: logged_in,
        block: !logged_in,
        top: root_list && viewer_mid == up_mid,
        check: logged_in && viewer_mid == author_mid,
    }
}

/// 回复楼中楼里某一条时，发出去的正文（基线 `ReplyPage.onCustomPublish`）。
///
/// 回复的是根评论（`target_root == 0`）时原样；回复楼里别人时加上
/// ` 回复 @昵称 : ` 前缀——服务端靠它在楼里显示「回复 @xx」，`parent` 字段
/// 本身不会让界面带上。
#[must_use]
pub fn reply_message(message: &str, target: Option<(&str, i64)>) -> String {
    match target {
        Some((name, root)) if root != 0 => format!(" 回复 @{name} : {message}"),
        _ => message.to_owned(),
    }
}

/// 举报理由的一组（基线 `ReportOptions.commentReport` 的一个键）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportGroup {
    pub title: &'static str,
    pub reasons: Vec<ReportReason>,
}

/// 一个举报理由：`code` 是发给服务端的 `reason`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReportReason {
    pub code: i64,
    /// 带 `*` 的表示必须填补充说明（基线就是这么标的）。
    pub label: &'static str,
}

const fn r(code: i64, label: &'static str) -> ReportReason {
    ReportReason { code, label }
}

/// 评论的举报理由表，顺序即界面顺序。
#[must_use]
pub fn comment_report_groups() -> Vec<ReportGroup> {
    vec![
        ReportGroup {
            title: "违反法律法规",
            reasons: vec![
                r(9, "违法违规"),
                r(2, "色情"),
                r(10, "低俗"),
                r(12, "赌博诈骗"),
                r(23, "违法信息外链"),
            ],
        },
        ReportGroup {
            title: "谣言类不实信息",
            reasons: vec![
                r(19, "涉政谣言"),
                r(22, "虚假不实信息*"),
                r(20, "涉社会事件谣言"),
            ],
        },
        ReportGroup {
            title: "侵犯个人权益",
            reasons: vec![r(7, "人身攻击"), r(15, "侵犯隐私")],
        },
        ReportGroup {
            title: "有害社区环境",
            reasons: vec![
                r(1, "垃圾广告"),
                r(4, "引战"),
                r(5, "剧透"),
                r(3, "刷屏"),
                r(8, "视频不相关"),
                r(18, "违规抽奖"),
                r(17, "青少年不良信息"),
            ],
        },
        ReportGroup {
            title: "其他",
            reasons: vec![r(0, "其他*")],
        },
    ]
}

/// 选了理由之后显示补充说明输入框（基线 `withContentReply`：选了就显示）。
#[must_use]
pub const fn report_with_content(reason: Option<i64>) -> bool {
    reason.is_some()
}

/// 补充说明必填（基线 `contentRequiredReply`：「其他」与「虚假不实信息」）。
#[must_use]
pub const fn report_content_required(reason: Option<i64>) -> bool {
    matches!(reason, Some(0 | 22))
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn v(action: i64, like: i64) -> ReplyVote {
        ReplyVote { action, like }
    }

    #[test]
    fn like_toggles_and_overrides_dislike() {
        assert!(v(0, 3).like_target());
        assert_eq!(v(0, 3).after_like(), v(1, 4));
        assert!(!v(1, 4).like_target());
        assert_eq!(v(1, 4).after_like(), v(0, 3));
        // 已踩时点赞：踩被撤掉，变成已赞、计数加一。
        assert!(v(2, 3).like_target());
        assert_eq!(v(2, 3).after_like(), v(1, 4));
    }

    #[test]
    fn dislike_toggles_and_drops_like() {
        assert!(v(0, 3).dislike_target());
        assert_eq!(v(0, 3).after_dislike(), v(2, 3));
        assert!(!v(2, 3).dislike_target());
        assert_eq!(v(2, 3).after_dislike(), v(0, 3));
        assert_eq!(v(1, 4).after_dislike(), v(2, 3));
    }

    #[test]
    fn menu_follows_baseline() {
        // 未登录：没有删除、置顶，屏蔽代替举报。
        let m = reply_menu(0, 7, 9, true);
        assert_eq!(
            m,
            ReplyMenu {
                delete: false,
                report: false,
                block: true,
                top: false,
                check: false,
            }
        );
        // 自己的评论可删，不是 UP 主不能置顶。
        let m = reply_menu(9, 7, 9, true);
        assert!(m.delete && m.report && !m.block && !m.top && m.check);
        // UP 主：别人的评论也能删，根列表里能置顶，楼中楼里不能。
        assert!(reply_menu(7, 7, 9, true).top);
        assert!(reply_menu(7, 7, 9, true).delete);
        assert!(!reply_menu(7, 7, 9, false).top);
        // 路人：只能举报。
        let m = reply_menu(5, 7, 9, true);
        assert!(!m.delete && m.report && !m.top && !m.check);
    }

    #[test]
    fn reply_prefix_only_inside_a_thread() {
        assert_eq!(reply_message("好", None), "好");
        assert_eq!(reply_message("好", Some(("张三", 0))), "好");
        assert_eq!(reply_message("好", Some(("张三", 42))), " 回复 @张三 : 好");
    }

    #[test]
    fn report_table_matches_baseline() {
        let groups = comment_report_groups();
        let codes: Vec<i64> = groups
            .iter()
            .flat_map(|g| g.reasons.iter().map(|r| r.code))
            .collect();
        assert_eq!(
            codes,
            [
                9, 2, 10, 12, 23, 19, 22, 20, 7, 15, 1, 4, 5, 3, 8, 18, 17, 0
            ]
        );
        assert!(report_content_required(Some(0)));
        assert!(report_content_required(Some(22)));
        assert!(!report_content_required(Some(9)));
        assert!(!report_content_required(None));
        assert!(report_with_content(Some(9)));
        assert!(!report_with_content(None));
    }
}
