//! 粉丝勋章管理与直播间自动佩戴（#1006）。
//!
//! 对应上游 PiliPlus `6a1090102`（feat: fans medal management）与修正
//! `9999f21d4`：`FansMedalController`（勋章列表、佩戴 / 取下 / 删除）、
//! `MedalSettingMixin`（「展示设置」两个开关）、直播间 `_LiveMedalMixin`
//! （进房自动佩戴、发弹幕面板上的勋章按钮）。接口在
//! `bili_api::fans_medal`；这里只放「换宿主也得一样」的判定：
//!
//! - 列表什么时候到底（[`panel_reached_end`]）；
//! - 佩戴 / 取下成功后列表里谁是「佩戴中」（[`mark_worn`] / [`mark_taken_off`]）；
//! - 进直播间要不要自动佩戴、佩戴失败显示什么（[`auto_wear_plan`]）；
//! - 发弹幕面板上的勋章按钮显示什么（[`medal_button`]）；
//! - 佩戴后服务端仍显示别的勋章时的提示（[`shows_other_medal`]）；
//! - 两个展示开关的取值与互相约束（[`FansMedalConfig`]）。
//!
//! 颜色、排版、文案以外的提示语（「需先开启…」）也在这里：两个宿主说的话
//! 不该不一样。

use serde::Serialize;

use crate::live::LiveMedal;

/// 勋章列表每页条数（上游 `LiveHttp.fansMedalPanel` 的 `pageSize = 20`）。
pub const PANEL_PAGE_SIZE: i64 = 20;

/// 勋章列表的一项（上游 `FansMedalItem`）。
///
/// 上游的三层（`medal` / `anchor_info` / `uinfo_medal`）摊平：`medal` 里只有
/// 亲密度与佩戴状态这几个数，`anchor_info` 只有主播昵称。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FansMedalItem {
    /// 协议上在 `uinfo_medal`：名字、等级、勋章 id、主播 uid、颜色。佩戴 / 删除
    /// 用的是这里的 `id`。
    pub medal: LiveMedal,
    /// `anchor_info.nick_name`。
    pub anchor_name: String,
    /// `medal.intimacy`：当前亲密度（「累计」那一列的分子）。
    pub intimacy: i64,
    /// `medal.next_intimacy`：升级所需亲密度。
    pub next_intimacy: i64,
    /// `medal.today_feed`：今日已获得亲密度（「获得」那一列的分子）。
    pub today_feed: i64,
    /// `medal.day_limit`：每日上限。
    pub day_limit: i64,
    /// `medal.wearing_status == 1`。
    pub wearing: bool,
}

/// 勋章列表的一页（上游 `FansMedalData`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct FansMedalPage {
    /// `special_list` 在前、`list` 在后（上游同样拼成一串）。
    pub list: Vec<FansMedalItem>,
    /// `total_number`：勋章总数，标题上的「(n)」和到底判定都用它。
    pub total: Option<i64>,
    /// `page_info.has_more`。
    pub has_more: Option<bool>,
}

/// 勋章列表取完了没有。
///
/// 上游（`CommonListController` + `checkIsEnd`）：本页为空、或已取到的条数
/// 不少于 `total_number`。这里另外认 `has_more == false`——服务端明说没有
/// 下一页时再取一次只会换回一个空页，上游正是靠那个空页才停下。
#[must_use]
pub fn panel_reached_end(page: &FansMedalPage, loaded: usize) -> bool {
    page.list.is_empty()
        || page.has_more == Some(false)
        || page
            .total
            .is_some_and(|t| i64::try_from(loaded).unwrap_or(i64::MAX) >= t)
}

/// 佩戴第 `index` 项成功后：它成为唯一的「佩戴中」。
///
/// 上游只清掉找到的第一个佩戴中的（同一时刻服务端也只认一个）；这里把其余
/// 全清掉，列表里万一有两个（取到一半时别处换过）也不会留着旧的。
pub fn mark_worn(items: &mut [FansMedalItem], index: usize) {
    if index >= items.len() {
        return;
    }
    for (i, item) in items.iter_mut().enumerate() {
        item.wearing = i == index;
    }
}

/// 取下第 `index` 项成功后（上游 `onTakeOff`）。
pub fn mark_taken_off(items: &mut [FansMedalItem], index: usize) {
    if let Some(item) = items.get_mut(index) {
        item.wearing = false;
    }
}

/// 勋章 id 可用（佩戴 / 删除接口要它）：上游 `id == null || id == 0` 视为没有。
#[must_use]
pub fn medal_id(medal: &LiveMedal) -> Option<i64> {
    medal.id.filter(|id| *id > 0)
}

// ------------------------------------------------------------------ 直播间

/// 自己在某个主播下的勋章情况（上游 `live_info_by_user/medal.dart` 的 `Medal`，
/// 接口 `fansMedal/user_medal_info`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct LiveUserMedal {
    /// `curr_show`：这个直播间里当前显示的勋章（可能是别的主播的，也可能没有）。
    pub curr_show: Option<LiveMedal>,
    /// `curr_weared_v2`：当前佩戴的勋章。
    pub curr_weared: Option<LiveMedal>,
    /// `lookup_v2`：自己在这个主播下的勋章。
    pub lookup: Option<LiveMedal>,
    /// 有这个主播的勋章（上游 `json['up_medal'] != null`）。
    pub has_medal: bool,
}

/// 进直播间时怎么处理勋章（上游 `_handleMedalInfo(isInit: true)`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutoWearPlan {
    /// 不佩戴，按钮上显示这一枚（`curr_show`）。
    Show(Option<LiveMedal>),
    /// 佩戴 `medal`（勋章 id 已确认可用）；成功后显示它，失败显示 `fallback`。
    Wear {
        medal: LiveMedal,
        medal_id: i64,
        fallback: Option<LiveMedal>,
    },
}

/// 进直播间要不要自动佩戴这个主播的勋章。
///
/// 上游：设置 `autoWearMedal` 开着、有这个主播的勋章（`lookup_v2`）、且当前
/// 佩戴的不是这个主播的（按 `ruid` 比）时佩戴。
///
/// 与上游的差别：上游首次取的是 `getInfoByUser`，那里的 `lookup_v2.id` 可能是
/// 0，于是再补取一次 `user_medal_info`；这里首次取的就是 `user_medal_info`，
/// id 仍不可用就不佩戴（上游补取后仍没有 id 时也是放弃、显示 `curr_show`）。
#[must_use]
pub fn auto_wear_plan(info: &LiveUserMedal, enabled: bool) -> AutoWearPlan {
    let show = || AutoWearPlan::Show(info.curr_show.clone());
    if !enabled {
        return show();
    }
    let Some(lookup) = &info.lookup else {
        return show();
    };
    if lookup.ruid == info.curr_weared.as_ref().and_then(|m| m.ruid) {
        return show();
    }
    match medal_id(lookup) {
        Some(id) => AutoWearPlan::Wear {
            medal: lookup.clone(),
            medal_id: id,
            fallback: info.curr_show.clone(),
        },
        None => show(),
    }
}

/// 发弹幕面板上的勋章按钮（上游 `LiveMedalMixin.buildMedalBtn`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MedalButton {
    /// 显示这枚勋章。
    Medal(LiveMedal),
    /// 有这个主播的勋章但没在显示：「未佩戴」。
    Unworn,
    /// 什么都不显示。
    Hidden,
}

/// 按钮显示什么：有正在显示的勋章就显示它，否则有这个主播的勋章就显示
/// 「未佩戴」，都没有就不显示。
#[must_use]
pub fn medal_button(shown: Option<&LiveMedal>, has_medal: bool) -> MedalButton {
    match shown {
        Some(m) => MedalButton::Medal(m.clone()),
        None if has_medal => MedalButton::Unworn,
        None => MedalButton::Hidden,
    }
}

/// 佩戴了 `worn_id` 之后，这个直播间显示的却是另一枚：提示「该直播间不支持
/// 展示其他粉丝牌」（上游 `showMedalList` 里的判断，只在佩戴时看，取下不看）。
#[must_use]
pub fn shows_other_medal(worn_id: i64, shown: Option<&LiveMedal>) -> bool {
    shown.is_some_and(|m| m.id != Some(worn_id))
}

/// [`shows_other_medal`] 为真时的提示语。
pub const OTHER_MEDAL_HINT: &str = "该直播间不支持展示其他粉丝牌";

// ------------------------------------------------------------------ 展示设置

/// 直播实验室里与勋章有关的两个开关（上游 `ConfigPlusData`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
pub struct FansMedalConfig {
    /// `close_space_medal`：个人空间**不**显示佩戴的勋章。
    pub close_space_medal: bool,
    /// `only_show_wearing`：勋章墙只显示佩戴中的勋章。
    pub only_show_wearing: bool,
}

/// 开关的键（`EditPlugs` 的 `key`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FansMedalConfigKey {
    /// 「个人空间公开显示佩戴的粉丝勋章」。
    CloseSpaceMedal,
    /// 「勋章墙公开显示所有的粉丝勋章」。
    OnlyShowWearing,
}

impl FansMedalConfigKey {
    /// 协议里的键名（上游 `kCloseSpaceMedalKey` / `kOnlyShowWearingKey`）。
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::CloseSpaceMedal => "close_space_medal",
            Self::OnlyShowWearing => "only_show_wearing",
        }
    }
}

/// 第二个开关被第一个挡住时的提示（上游原文）。
pub const WALL_NEEDS_SPACE_HINT: &str = "需先开启\"个人空间公开显示佩戴的粉丝勋章\"";

impl FansMedalConfig {
    /// 「个人空间公开显示佩戴的粉丝勋章」开着没有。
    #[must_use]
    pub const fn space_public(self) -> bool {
        !self.close_space_medal
    }

    /// 「勋章墙公开显示所有的粉丝勋章」开着没有：空间不公开时它也显示为关。
    #[must_use]
    pub const fn wall_public(self) -> bool {
        !self.close_space_medal && !self.only_show_wearing
    }

    /// 用户把开关 `key` 拨向 `public`：要发的 `(key, status)`。
    ///
    /// 界面上的开关是「公开」，协议上的是「关闭 / 只显示佩戴中」，所以
    /// `status = !public`（上游 `setConfigPlus(key, status: !value)`）。
    ///
    /// # Errors
    /// 空间不公开时拨勋章墙那个：返回 [`WALL_NEEDS_SPACE_HINT`]，不发请求。
    pub fn toggle(
        self,
        key: FansMedalConfigKey,
        public: bool,
    ) -> Result<(&'static str, i64), &'static str> {
        if key == FansMedalConfigKey::OnlyShowWearing && self.close_space_medal {
            return Err(WALL_NEEDS_SPACE_HINT);
        }
        Ok((key.key(), i64::from(!public)))
    }

    /// 写成功后把 `status` 记回来。
    pub fn apply(&mut self, key: FansMedalConfigKey, status: i64) {
        let on = status == 1;
        match key {
            FansMedalConfigKey::CloseSpaceMedal => self.close_space_medal = on,
            FansMedalConfigKey::OnlyShowWearing => self.only_show_wearing = on,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn medal(id: i64, ruid: i64) -> LiveMedal {
        LiveMedal {
            name: Some(format!("牌{id}")),
            level: Some(3),
            id: Some(id),
            ruid: Some(ruid),
            color_start: Some("#5762A799".into()),
            color_text: Some("#FFFFFF".into()),
        }
    }

    fn item(id: i64, wearing: bool) -> FansMedalItem {
        FansMedalItem {
            medal: medal(id, id * 10),
            anchor_name: format!("主播{id}"),
            intimacy: 0,
            next_intimacy: 0,
            today_feed: 0,
            day_limit: 0,
            wearing,
        }
    }

    #[test]
    fn panel_end_by_empty_total_or_has_more() {
        let mut p = FansMedalPage {
            list: vec![item(1, false)],
            total: Some(3),
            has_more: Some(true),
        };
        assert!(!panel_reached_end(&p, 1));
        assert!(panel_reached_end(&p, 3));
        p.has_more = Some(false);
        assert!(panel_reached_end(&p, 1));
        p.has_more = None;
        p.total = None;
        assert!(!panel_reached_end(&p, 1));
        p.list.clear();
        assert!(panel_reached_end(&p, 1));
    }

    #[test]
    fn wear_leaves_exactly_one_wearing() {
        let mut items = vec![item(1, true), item(2, false), item(3, true)];
        mark_worn(&mut items, 1);
        assert_eq!(
            items.iter().map(|i| i.wearing).collect::<Vec<_>>(),
            [false, true, false]
        );
        mark_worn(&mut items, 9);
        assert!(items[1].wearing);
        mark_taken_off(&mut items, 1);
        assert!(items.iter().all(|i| !i.wearing));
    }

    #[test]
    fn medal_id_rejects_zero_and_missing() {
        assert_eq!(medal_id(&medal(5, 1)), Some(5));
        assert_eq!(medal_id(&medal(0, 1)), None);
        let mut m = medal(5, 1);
        m.id = None;
        assert_eq!(medal_id(&m), None);
    }

    #[test]
    fn auto_wear_only_when_enabled_and_not_already_this_anchor() {
        let info = LiveUserMedal {
            curr_show: Some(medal(1, 10)),
            curr_weared: Some(medal(1, 10)),
            lookup: Some(medal(2, 20)),
            has_medal: true,
        };
        assert_eq!(
            auto_wear_plan(&info, false),
            AutoWearPlan::Show(Some(medal(1, 10)))
        );
        assert_eq!(
            auto_wear_plan(&info, true),
            AutoWearPlan::Wear {
                medal: medal(2, 20),
                medal_id: 2,
                fallback: Some(medal(1, 10)),
            }
        );
        // 已经戴着这个主播的。
        let same = LiveUserMedal {
            curr_weared: Some(medal(2, 20)),
            curr_show: Some(medal(2, 20)),
            ..info.clone()
        };
        assert_eq!(
            auto_wear_plan(&same, true),
            AutoWearPlan::Show(Some(medal(2, 20)))
        );
        // 没有这个主播的勋章。
        let none = LiveUserMedal {
            lookup: None,
            has_medal: false,
            ..info.clone()
        };
        assert_eq!(
            auto_wear_plan(&none, true),
            AutoWearPlan::Show(Some(medal(1, 10)))
        );
        // 什么都没戴：照样佩戴。
        let bare = LiveUserMedal {
            curr_show: None,
            curr_weared: None,
            ..info.clone()
        };
        assert!(matches!(
            auto_wear_plan(&bare, true),
            AutoWearPlan::Wear { fallback: None, .. }
        ));
        // id 不可用：不佩戴。
        let mut no_id = info;
        if let Some(l) = no_id.lookup.as_mut() {
            l.id = Some(0);
        }
        assert_eq!(
            auto_wear_plan(&no_id, true),
            AutoWearPlan::Show(Some(medal(1, 10)))
        );
    }

    #[test]
    fn button_prefers_shown_then_unworn() {
        assert_eq!(
            medal_button(Some(&medal(1, 10)), false),
            MedalButton::Medal(medal(1, 10))
        );
        assert_eq!(medal_button(None, true), MedalButton::Unworn);
        assert_eq!(medal_button(None, false), MedalButton::Hidden);
    }

    #[test]
    fn other_medal_hint_only_when_a_different_one_shows() {
        assert!(!shows_other_medal(2, Some(&medal(2, 20))));
        assert!(shows_other_medal(2, Some(&medal(1, 10))));
        assert!(!shows_other_medal(2, None));
    }

    #[test]
    fn config_switches_and_constraint() {
        let mut c = FansMedalConfig::default();
        assert!(c.space_public());
        assert!(c.wall_public());
        // 关「空间公开」= close_space_medal 置 1。
        assert_eq!(
            c.toggle(FansMedalConfigKey::CloseSpaceMedal, false),
            Ok(("close_space_medal", 1))
        );
        c.apply(FansMedalConfigKey::CloseSpaceMedal, 1);
        assert!(!c.space_public());
        assert!(!c.wall_public());
        assert_eq!(
            c.toggle(FansMedalConfigKey::OnlyShowWearing, true),
            Err(WALL_NEEDS_SPACE_HINT)
        );
        c.apply(FansMedalConfigKey::CloseSpaceMedal, 0);
        assert_eq!(
            c.toggle(FansMedalConfigKey::OnlyShowWearing, false),
            Ok(("only_show_wearing", 1))
        );
        c.apply(FansMedalConfigKey::OnlyShowWearing, 1);
        assert!(c.space_public());
        assert!(!c.wall_public());
    }
}
