//! 消息中心与私信的领域实体（S12 / issue #63）。
//!
//! 对应基线 `v0.1.0:lib/http/msg.dart` 与 `v0.1.0:lib/models_new/msg/**`、
//! `v0.1.0:lib/models_new/{msgfeed_unread,single_unread}/`。
//!
//! ## 三条 feed 为什么不合并成一个类型
//!
//! 「回复我的」「@我的」「收到的赞」在界面上是三个并列的 Tab，响应也长得
//! 很像——但**不一样**，而且差异恰好落在翻页上：
//!
//! - 回复与 @ 是一层 `{cursor, items}`；赞是两段 `{latest, total}`，
//!   `latest` 根本没有游标，`total` 才有；
//! - 回复带 `last_view_at`（用来画「以下为已读」的分隔线），@ 没有；
//! - 赞的一条是**一群人赞了同一个东西**（`users` 是列表、`counts` 是人数），
//!   回复与 @ 的一条只有一个人。
//!
//! 合成一个带一堆 `Option` 的「消息项」，三处调用点都要再问一遍「这个字段
//! 这个 Tab 有没有」，而这正是类型本该替它们答的问题。
//!
//! ## 没有「私信消息」实体
//!
//! 私信的收发在 gRPC 那一侧（`v0.1.0:lib/grpc/im.dart`），实体见
//! [`crate::reply_grpc`] 同级的 IM 模块。本模块只覆盖 REST 的那半边：
//! 消息中心的三条 feed、系统通知、未读数与会话设置。

use serde::Serialize;

/// 三条 feed 共用的翻页游标。
///
/// 三个字段都可能缺：服务端在「没有下一页」时只回 `is_end`。基线把它们
/// 都声明成可空，这里照搬——`id`/`time` 缺失与「等于 0」在翻页上的含义
/// 不同（前者是不要再翻了，后者是从头开始），用 `0` 顶替会把第二页请求
/// 发成第一页。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct FeedCursor {
    pub is_end: Option<bool>,
    pub id: Option<i64>,
    pub time: Option<i64>,
}

/// feed 里的一位用户。
///
/// 三条 feed 的 `user` 子树字段名完全一致（`mid`/`nickname`/`avatar`），
/// 所以共用一个类型；基线为每条 feed 各抄了一个同名的 `User` 类，于是
/// 三个文件里有三个 `User`，import 时要靠路径区分。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct FeedUser {
    pub mid: Option<i64>,
    pub nickname: Option<String>,
    pub avatar: Option<String>,
}

// ------------------------------------------------------------ 回复我的

/// 「回复我的」一页。
#[derive(Debug, Clone, Default, Serialize)]
pub struct ReplyFeed {
    pub cursor: Option<FeedCursor>,
    pub items: Vec<ReplyFeedItem>,
    /// 上次查看的时间戳，界面用它画「以下为已读」的分隔线。
    pub last_view_at: Option<i64>,
}

/// 「回复我的」里的一条。
#[derive(Debug, Clone, Default, Serialize)]
pub struct ReplyFeedItem {
    pub id: Option<i64>,
    pub user: Option<FeedUser>,
    pub item: Option<ReplyFeedContent>,
    pub counts: Option<i64>,
    /// 非 0 表示「还有 N 条类似回复」，界面据此折叠。
    pub is_multi: Option<i64>,
    pub reply_time: Option<i64>,
}

/// 被回复的那条内容。
#[derive(Debug, Clone, Default, Serialize)]
pub struct ReplyFeedContent {
    pub subject_id: Option<i64>,
    pub business_id: Option<i64>,
    pub business: Option<String>,
    pub native_uri: Option<String>,
    pub root_reply_content: Option<String>,
    pub source_content: Option<String>,
    pub target_reply_content: Option<String>,
}

// -------------------------------------------------------------- @ 我的

/// 「@我的」一页。
#[derive(Debug, Clone, Default, Serialize)]
pub struct AtFeed {
    pub cursor: Option<FeedCursor>,
    pub items: Vec<AtFeedItem>,
}

/// 「@我的」里的一条。
#[derive(Debug, Clone, Default, Serialize)]
pub struct AtFeedItem {
    pub id: Option<i64>,
    pub user: Option<FeedUser>,
    pub item: Option<AtFeedContent>,
    pub at_time: Option<i64>,
}

/// @ 发生在哪条内容里。
#[derive(Debug, Clone, Default, Serialize)]
pub struct AtFeedContent {
    pub business: Option<String>,
    pub image: Option<String>,
    pub source_content: Option<String>,
    pub native_uri: Option<String>,
}

// ------------------------------------------------------------ 收到的赞

/// 「收到的赞」一页。两段结构：`latest` 是最近未读的一批（无游标），
/// `total` 是全部（带游标）。界面把两段拼起来显示。
#[derive(Debug, Clone, Default, Serialize)]
pub struct LikeFeed {
    pub latest: Option<LikeLatest>,
    pub total: Option<LikeTotal>,
}

/// 最近未读的一批赞。没有游标——它永远只有一页。
#[derive(Debug, Clone, Default, Serialize)]
pub struct LikeLatest {
    pub items: Vec<LikeFeedItem>,
    pub last_view_at: Option<i64>,
}

/// 全部赞，可翻页。
#[derive(Debug, Clone, Default, Serialize)]
pub struct LikeTotal {
    pub cursor: Option<FeedCursor>,
    pub items: Vec<LikeFeedItem>,
}

/// 「收到的赞」里的一条：**一群人**赞了同一个东西。
#[derive(Debug, Clone, Default, Serialize)]
pub struct LikeFeedItem {
    pub id: Option<i64>,
    /// 点赞的人。顺序即服务端给的顺序，界面按这个顺序排头像。
    pub users: Vec<FeedUser>,
    pub item: Option<LikeFeedContent>,
    /// 总人数。可能大于 `users.len()`——服务端只回前几个人的信息。
    pub counts: Option<i64>,
    pub like_time: Option<i64>,
    /// 这条的「接收通知」开关状态，由 `msg_set_notice` 改。
    pub notice_state: Option<i64>,
}

/// 被赞的那条内容。
#[derive(Debug, Clone, Default, Serialize)]
pub struct LikeFeedContent {
    pub business: Option<String>,
    pub title: Option<String>,
    pub image: Option<String>,
    pub native_uri: Option<String>,
}

// -------------------------------------------------------- 赞的明细页

/// 某一条「收到的赞」展开后的人名单。
#[derive(Debug, Clone, Default, Serialize)]
pub struct LikeDetail {
    pub page: Option<LikeDetailPage>,
    pub card: Option<LikeDetailCard>,
    pub items: Vec<LikeDetailItem>,
}

/// 明细页的翻页状态。只有 `is_end`——这个接口按页码翻，不用游标。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct LikeDetailPage {
    pub is_end: Option<bool>,
}

/// 明细页顶部那张「被赞的是什么」的卡片。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct LikeDetailCard {
    pub business: Option<String>,
    pub title: Option<String>,
}

/// 明细页里的一个人。
#[derive(Debug, Clone, Default, Serialize)]
pub struct LikeDetailItem {
    pub user: Option<FeedUser>,
    pub like_time: Option<i64>,
}

// ---------------------------------------------------------- 系统通知

/// 一条系统通知。
///
/// `content` 在协议里是一段**可能是 JSON 的字符串**：服务端对多端分别给了
/// 文案（`{"web": "...", "android": "..."}`），也可能直接就是纯文本。取哪
/// 一个是「协议没规定、但两端必须一致」的决定，所以解析时就定下来（见
/// `bili_api::msg::parse_sys_msg`），领域实体里只剩最终要显示的那一段。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SysMsgItem {
    pub id: Option<i64>,
    /// 翻页用的游标，同时也是「已读到哪」的标记（`msg_sys_update_cursor`）。
    pub cursor: Option<i64>,
    pub title: Option<String>,
    pub content: Option<String>,
    /// 形如 `2024-01-15 10:35`，服务端已经格式化好，不是时间戳。
    pub time_at: Option<String>,
}

// ---------------------------------------------------------- 未读数

/// 私信未读数的各个分桶。
///
/// 八个字段全部给默认值 0 而不是 `Option`：它们是计数，`null` 与 0 在界面
/// 上是同一件事（不显示红点），基线也是 `json['x'] ?? 0`。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SingleUnread {
    pub unfollow_unread: i64,
    pub follow_unread: i64,
    pub unfollow_push_msg: i64,
    pub dustbin_push_msg: i64,
    pub dustbin_unread: i64,
    pub biz_msg_unfollow_unread: i64,
    pub biz_msg_follow_unread: i64,
    pub custom_unread: i64,
}

impl SingleUnread {
    /// 私信这一项算进红点的总数。
    ///
    /// 基线把这个加法写在 `v0.1.0:lib/pages/main/controller.dart` 的 `_msgUnread`
    /// 里。**哪几个桶算进红点是产品决定**，不是展示细节：换掉宿主框架
    /// 时它得原样存在，所以按 AGENTS.md §2 的判据下沉到这里。
    ///
    /// 算六项，**刻意漏掉两个 `dustbin_*`**——垃圾桶里的消息不提醒。这是
    /// 基线的既有行为，不是这次迁移的判断；如果哪天认为该算，改这里一处，
    /// 而不是改调用点。
    #[must_use]
    pub fn badge_count(&self) -> i64 {
        self.follow_unread
            + self.unfollow_unread
            + self.biz_msg_follow_unread
            + self.biz_msg_unfollow_unread
            + self.unfollow_push_msg
            + self.custom_unread
    }
}

/// 消息中心四个 Tab 的未读数。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct MsgFeedUnread {
    pub at: i64,
    pub like: i64,
    pub reply: i64,
    pub sys_msg: i64,
}

/// 消息中心入口的红点要算哪几个 Tab。
///
/// 用户在设置页逐项勾选（基线 `Pref.msgUnReadTypes` 与
/// `Pref.disableLikeMsg`），所以这是**输入**而不是常量。做成结构体而不是
/// 四个 bool 参数：四个同类型的位置参数传反了编译器不会说话，而「@ 和赞
/// 调了个个儿」在界面上只是数字小了一点，不会有人注意到。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FeedBadgeSelection {
    pub reply: bool,
    pub at: bool,
    pub like: bool,
    pub sys_msg: bool,
}

impl MsgFeedUnread {
    /// 消息中心入口上那个数字。
    ///
    /// 与 [`SingleUnread::badge_count`] 同理，这条加法属于 Rust；但它比
    /// 私信那条多一层：**算哪几项由用户勾选**，所以选择集从外面传进来。
    ///
    /// 基线把「赞」的开关做成了两级（先看 `msgUnReadTypes` 里有没有 like，
    /// 再看 `disableLikeMsg` 有没有关掉），这里合并成
    /// [`FeedBadgeSelection::like`] 一个布尔——两级的与运算在调用点一眼
    /// 看得见，拆成两个字段只会让这里多一个要解释的参数。
    #[must_use]
    pub fn badge_count(&self, pick: FeedBadgeSelection) -> i64 {
        let mut n = 0;
        if pick.reply {
            n += self.reply;
        }
        if pick.at {
            n += self.at;
        }
        if pick.like {
            n += self.like;
        }
        if pick.sys_msg {
            n += self.sys_msg;
        }
        n
    }
}

// ------------------------------------------------------ 私信会话设置

/// 一位 IM 用户的资料。私信设置页顶部那张卡片用它。
///
/// `vip`/`pendant`/`official` 三棵子树在基线里复用了 `model_avatar.dart`
/// 的公共类型，而那几个类型还有别的切片在用——这里只取**这张卡片实际
/// 显示的那几个字段**，不把整棵公共子树搬过来：搬了就得和 S6/S7 抢同一
/// 组共享类型的所有权，而这张卡片只画了头像、会员色和认证标。
///
/// 字段名跟的是**基线实际读的那几个**（`BaseOfficialVerify` 读 `type` 与
/// `desc`，不是 `role`/`title`）。`desc` 没取：`PendantAvatar` 只要
/// `officialType` 画那个小标，`desc` 在这张卡片上没有落点。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ImUserInfo {
    pub mid: Option<i64>,
    pub name: Option<String>,
    pub face: Option<String>,
    pub sign: Option<String>,
    /// 会员状态：0 无、>0 是会员。基线对缺失当作 0。
    pub vip_status: Option<i64>,
    /// 会员类型：2 是年度及以上，昵称才染色。
    pub vip_type: Option<i64>,
    /// 挂件图。没有挂件时服务端给空串，解析时已归一成 `None`。
    pub pendant_image: Option<String>,
    /// 认证类型：-1 无认证、0 个人、1 机构。
    pub official_type: Option<i64>,
}

/// 与某人的会话设置。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SessionSs {
    /// 关注状态。128 是「已拉黑」，`None` 表示没有关系。
    pub follow_status: Option<i64>,
    /// 内容推送开关：1 开、0 关。
    pub push_setting: Option<i64>,
    /// 是否显示推送开关。某些账号类型没有这个开关。
    pub show_push_setting: Option<i64>,
}

/// 对某个 uid 的免打扰设置。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct MsgDndSetting {
    /// 1 为接收消息提醒，0 为免打扰。
    pub setting: Option<i64>,
}

#[cfg(test)]
mod tests {
    use super::{FeedBadgeSelection, MsgFeedUnread, SingleUnread};

    /// 用 2 的幂当桶值：漏算或多算哪一个，从差值一眼看得出是哪个桶。
    const UNREAD: SingleUnread = SingleUnread {
        follow_unread: 1,
        unfollow_unread: 2,
        biz_msg_follow_unread: 4,
        biz_msg_unfollow_unread: 8,
        unfollow_push_msg: 16,
        custom_unread: 32,
        dustbin_push_msg: 64,
        dustbin_unread: 128,
    };

    #[test]
    fn pm_badge_sums_the_six_buckets_the_baseline_sums() {
        assert_eq!(UNREAD.badge_count(), 63);
    }

    #[test]
    fn dustbin_buckets_stay_out_of_the_badge() {
        // 垃圾桶里的两项合计 192。它们进了红点的话这里会是 255。
        assert_eq!(UNREAD.badge_count(), 63, "垃圾桶不该提醒");
    }

    const FEED: MsgFeedUnread = MsgFeedUnread {
        at: 1,
        like: 2,
        reply: 4,
        sys_msg: 8,
    };

    #[test]
    fn feed_badge_counts_only_what_the_user_picked() {
        let all = FeedBadgeSelection {
            reply: true,
            at: true,
            like: true,
            sys_msg: true,
        };
        assert_eq!(FEED.badge_count(all), 15);

        let no_like = FeedBadgeSelection { like: false, ..all };
        assert_eq!(FEED.badge_count(no_like), 13, "关掉赞应当正好少 2");

        assert_eq!(
            FEED.badge_count(FeedBadgeSelection::default()),
            0,
            "一项都没勾时不显示红点"
        );
    }
}

/// 本次进入分类前的新消息标记。优先采用服务端已读时间；没有时间边界的
/// @ / 系统通知按倒序列表和进入前的未读数定位，翻页不能重新从零计数。
/// latest 是赞接口明确给出的未读段；零时间表示该条缺时间，才退到计数。
pub fn feed_unread_flags(
    times: &[i64],
    last_view_at: Option<i64>,
    unread_count: Option<i64>,
    offset: u64,
    latest: bool,
) -> Vec<bool> {
    times
        .iter()
        .enumerate()
        .map(|(index, time)| {
            if latest {
                return true;
            }
            if let Some(boundary) = last_view_at.filter(|v| *v > 0)
                && *time > 0
            {
                return *time > boundary;
            }
            unread_count.is_some_and(|count| {
                count > 0 && offset.saturating_add(index as u64) < count as u64
            })
        })
        .collect()
}

/// 「本次新消息」标记的快照（基线 `FeedUnreadSnapshot`，#554 下沉）。
///
/// feed 取数会推进服务端的已读状态，所以**进入前**要先存一份未读数；标记
/// 一直保留到下次刷新 / 进入，不能随服务端清零消失。规则：
///
/// - 每轮（进入或刷新后）只取一次未读数（[`Self::needs_capture`] /
///   [`Self::capture`]），取失败也算取过（计数为 `None`，不再猜）；
/// - `last_view_at` 只认第一页给的（翻页时服务端回的已经是推进后的值）；
/// - 翻页时下标接着上一页往下数（[`feed_unread_flags`] 的 `offset`）。
///
/// 宿主只负责取未读数、把每页的 id 与时间交进来，再按 [`Self::contains`]
/// 画标签。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FeedUnreadSnapshot {
    captured: bool,
    count: Option<i64>,
    offset: u64,
    last_view_at: Option<i64>,
    ids: std::collections::BTreeSet<i64>,
}

impl FeedUnreadSnapshot {
    /// 这一轮还没取过未读数。
    #[must_use]
    pub fn needs_capture(&self) -> bool {
        !self.captured
    }

    /// 记下进入前的未读数（取失败传 `None`）。一轮只认第一次。
    pub fn capture(&mut self, count: Option<i64>) {
        if self.captured {
            return;
        }
        self.count = count;
        self.captured = true;
    }

    /// 刷新：下一页起重新取未读数、重新从零数，旧标记清掉。
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// 收下一页：`item_ids` 与 `times` 一一对应（缺时间传 0），`last_view_at`
    /// 只在第一页生效，`latest` 见 [`feed_unread_flags`]。
    pub fn add(
        &mut self,
        item_ids: &[Option<i64>],
        times: &[i64],
        last_view_at: Option<i64>,
        latest: bool,
    ) {
        if self.offset == 0 {
            self.last_view_at = last_view_at;
        }
        let flags = feed_unread_flags(times, self.last_view_at, self.count, self.offset, latest);
        for (flag, id) in flags.iter().zip(item_ids) {
            if let (true, Some(id)) = (flag, id) {
                self.ids.insert(*id);
            }
        }
        self.offset = self.offset.saturating_add(item_ids.len() as u64);
    }

    /// 这一条是不是本次新消息。
    #[must_use]
    pub fn contains(&self, id: i64) -> bool {
        self.ids.contains(&id)
    }
}

#[cfg(test)]
mod unread_tests {
    use super::{FeedUnreadSnapshot, feed_unread_flags};

    #[test]
    fn boundary_wins_and_equal_time_is_read() {
        assert_eq!(
            feed_unread_flags(&[102, 100, 99, 0], Some(100), Some(4), 0, false),
            [true, false, false, true]
        );
    }

    #[test]
    fn count_fallback_continues_across_pages_and_does_not_guess_on_failure() {
        assert_eq!(
            feed_unread_flags(&[0; 3], None, Some(4), 0, false),
            [true; 3]
        );
        assert_eq!(
            feed_unread_flags(&[0; 3], None, Some(4), 3, false),
            [true, false, false]
        );
        for count in [None, Some(0), Some(-1)] {
            assert_eq!(
                feed_unread_flags(&[0; 2], Some(0), count, 0, false),
                [false; 2]
            );
        }
    }

    #[test]
    fn latest_is_authoritative_and_offset_cannot_overflow() {
        assert_eq!(
            feed_unread_flags(&[1, 0], Some(2), Some(0), 0, true),
            [true; 2]
        );
        assert_eq!(
            feed_unread_flags(&[0; 2], None, Some(1), u64::MAX, false),
            [false; 2]
        );
    }

    #[test]
    fn snapshot_keeps_first_page_boundary_and_counts_across_pages() {
        let mut s = FeedUnreadSnapshot::default();
        assert!(s.needs_capture());
        s.capture(Some(3));
        s.capture(Some(0));
        assert!(!s.needs_capture(), "一轮只取一次");
        // 第一页带边界：按时间判；缺时间的退到计数。
        s.add(&[Some(1), Some(2), None], &[105, 90, 0], Some(100), false);
        assert!(s.contains(1));
        assert!(!s.contains(2));
        // 第二页服务端回的边界已推进，不认；下标从 3 接着数，计数 3 已用完。
        s.add(&[Some(4)], &[0], Some(200), false);
        assert!(!s.contains(4));

        s.reset();
        assert!(s.needs_capture());
        assert!(!s.contains(1), "刷新清掉旧标记");
        // 取失败：不猜。
        s.capture(None);
        s.add(&[Some(7)], &[0], None, false);
        assert!(!s.contains(7));
    }
}

// ------------------------------------------- 收到的赞 / 系统通知的翻页（#555）

impl LikeFeed {
    /// 「收到的赞」这一页之后还有没有下一页（基线 `LikeMeController`）。
    ///
    /// 只看 `total` 段：`cursor.is_end` 为真，或 `total.items` 是空列表就算
    /// 到底。`total` 整段缺时基线的 `isNullOrEmpty == true` 不成立，**不算**
    /// 到底——照搬，下一页带着空游标再取一次。
    #[must_use]
    pub fn reached_end(&self) -> bool {
        self.total.as_ref().is_some_and(|t| {
            t.cursor.as_ref().and_then(|c| c.is_end) == Some(true) || t.items.is_empty()
        })
    }
}

/// 点赞详情取完一页后到没到底（基线 `LikeDetailController`）。
///
/// `loaded` 是加上这一页之后的总条数，`page_len` 是这一页的条数。空页到底
/// （基线 `endIfNullOrEmpty`）；否则凑够 `counts` 人到底。基线不看响应里的
/// `page.is_end`，照搬。
#[must_use]
pub fn like_detail_reached_end(loaded: usize, page_len: usize, counts: i64) -> bool {
    page_len == 0 || i64::try_from(loaded).unwrap_or(i64::MAX) >= counts
}

/// 系统通知一页的两个游标（基线 `SysMsgController`）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SysMsgCursors {
    /// 下一页请求带的游标：本页最后一条的 `cursor`；空页不变（`None`）。
    pub next: Option<i64>,
    /// 要回写的已读游标（`update_cursor`）：只在第一页、且非空时给，取
    /// 第一条（最新）的 `cursor`。
    pub ack: Option<i64>,
}

/// 见 [`SysMsgCursors`]。`first_page` 是「请求时游标为空」。
#[must_use]
pub fn sys_msg_cursors(items: &[SysMsgItem], first_page: bool) -> SysMsgCursors {
    SysMsgCursors {
        next: items.last().and_then(|i| i.cursor),
        ack: if first_page {
            items.first().and_then(|i| i.cursor)
        } else {
            None
        },
    }
}

#[cfg(test)]
mod paging_tests {
    use super::*;

    fn like(id: i64) -> LikeFeedItem {
        LikeFeedItem {
            id: Some(id),
            ..LikeFeedItem::default()
        }
    }

    #[test]
    fn like_feed_end_only_looks_at_total() {
        let mut feed = LikeFeed::default();
        assert!(!feed.reached_end(), "total 整段缺不算到底");
        feed.total = Some(LikeTotal {
            cursor: None,
            items: vec![like(1)],
        });
        assert!(!feed.reached_end());
        feed.total = Some(LikeTotal {
            cursor: Some(FeedCursor {
                is_end: Some(true),
                ..FeedCursor::default()
            }),
            items: vec![like(1)],
        });
        assert!(feed.reached_end());
        feed.total = Some(LikeTotal::default());
        assert!(feed.reached_end(), "空列表到底");
    }

    #[test]
    fn like_detail_ends_on_empty_page_or_enough_people() {
        assert!(like_detail_reached_end(10, 0, 30));
        assert!(!like_detail_reached_end(20, 20, 30));
        assert!(like_detail_reached_end(30, 10, 30));
        assert!(
            like_detail_reached_end(5, 5, 0),
            "counts 缺（0）时一页就到底"
        );
    }

    #[test]
    fn sys_msg_cursors_take_last_for_next_and_first_for_ack() {
        let items = [
            SysMsgItem {
                cursor: Some(30),
                ..SysMsgItem::default()
            },
            SysMsgItem {
                cursor: Some(10),
                ..SysMsgItem::default()
            },
        ];
        assert_eq!(
            sys_msg_cursors(&items, true),
            SysMsgCursors {
                next: Some(10),
                ack: Some(30)
            }
        );
        assert_eq!(sys_msg_cursors(&items, false).ack, None);
        assert_eq!(sys_msg_cursors(&[], true), SysMsgCursors::default());
    }
}
