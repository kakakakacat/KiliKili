//! 「一页用户」的领域实体（S15 / issue #66）：黑名单、关注列表、粉丝列表。
//!
//! 对应基线 `v0.1.0:lib/models_new/blacklist/` 与 `v0.1.0:lib/models_new/follow/`。
//!
//! 模块叫 `user_list` 而不是 `blacklist`，就是为了等关注、粉丝、同好这几个
//! 同形状的列表搬进来。黑名单先到（#66 第一批），关注与粉丝随后（#66 收尾）。
//!
//! 同好列表（`/x/relation/same/followings`）、已关注的 up（`followed_upper`）
//! 与关注分组（`/x/relation/tag`）还没搬进来（S6 #56 / S7 #57）。它们的响应
//! 形状也是 [`FollowList`]，迁的时候直接复用，不要再造一个。

use serde::Serialize;

/// 一页黑名单。
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct BlackList {
    pub list: Vec<BlackListItem>,
    pub total: Option<i64>,
}

/// 黑名单里的一个人。
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct BlackListItem {
    pub mid: Option<i64>,
    /// 拉黑时间，Unix 秒。
    pub mtime: Option<i64>,
    pub uname: Option<String>,
    pub face: Option<String>,
}

/// 一页关注或粉丝。
///
/// 关注列表与粉丝列表是**同一个响应形状**，服务端只换了路径；基线也用
/// 同一个 `FollowData` 承载两边（`v0.1.0:lib/http/follow.dart`、`v0.1.0:lib/http/fan.dart`）。
/// 这里不按路径拆两个实体，拆了只会得到两个字段完全相同的结构。
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct FollowList {
    pub list: Vec<FollowUser>,
    /// 粉丝/关注总数。分组列表（`/x/relation/tag`）那条路径不给，为 `None`。
    pub total: Option<i64>,
}

/// 列表里的一个人。
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct FollowUser {
    /// 缺失时为 0，与基线 `FollowItemModel.fromJson` 一致——界面拿它拼
    /// 个人页路由，null 和 0 在那里是一回事。
    pub mid: i64,
    /// 关注关系位掩码。基线只用它判 `!= -1`（是否已关注）。
    pub attribute: Option<i64>,
    pub uname: Option<String>,
    pub face: Option<String>,
    pub sign: Option<String>,
    pub official_verify: Option<OfficialVerify>,
}

/// 官方认证。`kind` 对应协议里的 `type`（Rust 关键字，改了名）。
///
/// 定义在这里而不是各自的模块里：搜索结果的用户卡片（`crate::search`）读的
/// 是同一个 `official_verify` 子树，`crate::search::OfficialVerify` 现在是
/// 本类型的再导出。接口里凡是「一个用户」的地方都会带它，再抄一遍只会多
/// 一个要同步维护的点。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct OfficialVerify {
    pub kind: Option<i64>,
    pub desc: Option<String>,
}

/// 一个关注分组。
///
/// 对应基线 `MemberTagItemModel`（`v0.1.0:lib/models/member/tags.dart`）。基线那个
/// 类同时被「关注分组」与「up 主置顶稿件」两处复用，字段是两边的并集；
/// 这里只保留分组这一侧，置顶稿件迁过来时自己起一个实体——两条接口共用
/// 一个「字段各取一半」的结构，正是基线里最容易看错的地方。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct FollowTag {
    pub tagid: Option<i64>,
    pub name: Option<String>,
    /// 组内人数。
    pub count: Option<i64>,
    /// 服务端给的说明文案（如「特别关注」的提示）。
    pub tip: Option<String>,
}

/// 当前登录账号与某个人的关系。
///
/// 对应基线 `RelationData`（`v0.1.0:lib/models_new/relation/data.dart`）。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct Relation {
    /// 关系位掩码。基线用它判是否已关注、是否互关。
    pub attribute: Option<i64>,
    /// 关注时间，Unix 秒。
    pub mtime: Option<i64>,
    /// 这个人被放进了哪几个分组。
    ///
    /// **`None` 与空列表在这条接口上含义不同**：服务端对「没有分组」给的是
    /// `null`，对「在默认分组」给的是 `[0]`，基线的分组选择弹窗据此决定
    /// 默认勾选哪一项。所以这里不做 `unwrap_or_default` 归一。
    pub tag: Option<Vec<i64>>,
    /// 是否特别关注，`1` 为是。
    pub special: Option<i64>,
}

// ------------------------------------------------------ 关注 / 粉丝页的判定（#429）
//
// 基线在 `v0.1.0:lib/pages/follow/`、`v0.1.0:lib/pages/fan/`；调用方是
// Slint 的 `app-slint/src/follow.rs`。

/// 是不是用户自建的关注分组（能改名、删除、排序）。基线
/// `BiliUtils.isCustomFollowTag`：「全部关注」（无 id）、默认分组（`0`）、
/// 特别关注（`-10`）、悄悄关注（`-2`）是服务端固定的那几个。
#[must_use]
pub fn is_custom_follow_tag(tagid: Option<i64>) -> bool {
    tagid.is_some_and(|t| t != 0 && t != -10 && t != -2)
}

/// 关注列表的排序（基线 `FollowOrderType`）：接口 `order_type` 的取值。
/// 空串＝最近关注，`attention`＝最常访问。
#[must_use]
pub fn follow_order_type(attention: bool) -> &'static str {
    if attention { "attention" } else { "" }
}

/// 关注列表里的这个人现在是不是「已关注」（按钮显示「已关注」还是「关注」）。
/// 基线 `FollowItem`：`attribute != -1`，缺失也算已关注。
#[must_use]
pub fn follow_user_is_following(attribute: Option<i64>) -> bool {
    attribute != Some(-1)
}

/// 关注 / 取关之后的结果码（基线 `RequestUtils.actionRelationMod` 回调的
/// 参数）：关注成功、移出特别关注、设置分组后为 [`MOD_FOLLOWED`]，取消关注为
/// [`MOD_UNFOLLOWED`]，加入特别关注为 [`MOD_SPECIAL_ADDED`]。
pub const MOD_FOLLOWED: i64 = 2;
/// 见 [`MOD_FOLLOWED`]。
pub const MOD_UNFOLLOWED: i64 = 0;
/// 见 [`MOD_FOLLOWED`]。
pub const MOD_SPECIAL_ADDED: i64 = -10;

/// 关注列表里一行在关注 / 取关之后的 `attribute`（基线 `FollowChildPage`
/// 的 `afterMod`：取关记成 `-1`，其余记成 `0`）。只用来配合
/// [`follow_user_is_following`] 切按钮，不是服务端的真实位掩码。
#[must_use]
pub fn follow_attribute_after_mod(code: i64) -> i64 {
    if code == MOD_UNFOLLOWED { -1 } else { 0 }
}

/// `relation/modify` 的 `act`：关注、取关、移除粉丝（基线
/// `RequestUtils.actionRelationMod` 与 `FansController.onRemoveFan`）。
pub const RELATION_ACT_FOLLOW: i64 = 1;
/// 见 [`RELATION_ACT_FOLLOW`]。
pub const RELATION_ACT_UNFOLLOW: i64 = 2;
/// 见 [`RELATION_ACT_FOLLOW`]。
pub const RELATION_ACT_REMOVE_FAN: i64 = 7;
/// 关注页、粉丝页发 `relation/modify` 时的 `re_src`（基线写死的 11）。
pub const RELATION_RE_SRC_LIST: i64 = 11;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_tags_exclude_the_fixed_ones() {
        for fixed in [None, Some(0), Some(-10), Some(-2)] {
            assert!(!is_custom_follow_tag(fixed), "{fixed:?}");
        }
        assert!(is_custom_follow_tag(Some(12345)));
        assert!(is_custom_follow_tag(Some(-1)));
    }

    #[test]
    fn order_type_values() {
        assert_eq!(follow_order_type(false), "");
        assert_eq!(follow_order_type(true), "attention");
    }

    #[test]
    fn following_flag_and_after_mod() {
        assert!(follow_user_is_following(None));
        assert!(follow_user_is_following(Some(2)));
        assert!(!follow_user_is_following(Some(-1)));
        assert_eq!(follow_attribute_after_mod(MOD_UNFOLLOWED), -1);
        assert!(!follow_user_is_following(Some(follow_attribute_after_mod(
            MOD_UNFOLLOWED
        ))));
        for code in [MOD_FOLLOWED, MOD_SPECIAL_ADDED] {
            assert!(follow_user_is_following(Some(follow_attribute_after_mod(
                code
            ))));
        }
    }
}
