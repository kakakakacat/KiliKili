//! 动态卡片的附加卡与投票面板规则（#491）。
//!
//! 对应基线 `lib/pages/dynamics/widgets/additional_panel.dart` 的预约按钮与
//! `vote.dart` 的 `VotePanel`。这里只收「换宿主不该重写一遍」的决定
//! （AGENTS.md §2）：
//!
//! - 预约卡显不显示、按钮写什么、是不是「已预约」的灰态、能不能点、
//!   预约成功后卡片怎么改（[`reserve_shown`]、[`reserve_button`]、
//!   [`AddReserve::apply`]）；
//! - 投票面板能不能投、标题右侧写「投票选项 / 已结束 / 已完成」、最多选几项、
//!   选满后再点换掉最早选的那项、各项占比与百分比文字（[`VotePanel`]、
//!   [`vote_toggle`]、[`vote_percent_text`]）。
//!
//! Flutter 的预约按钮与投票面板改调这里（FRB `api/dyn_attach.rs`）；Slint
//! 动态页（`app-slint/src/dyn_feed.rs`）同样调这里。

use serde::Serialize;

use crate::dyn_card::AddReserve;
use crate::dynamic::{ReserveAction, VoteInfo};

// ======================================== 预约

/// 预约卡显不显示：`state == -1`（已失效）或没有标题时不画（基线
/// `reserve.state != -1 && reserve.title != null`）。
#[must_use]
pub fn reserve_shown(state: Option<i64>, title: Option<&str>) -> bool {
    state != Some(-1) && title.is_some()
}

/// 预约按钮的输入（基线 `reserve.button`）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReserveButtonInput {
    pub status: Option<i64>,
    pub button_type: Option<i64>,
    pub jump_text: Option<String>,
    pub jump_url: Option<String>,
    pub check_text: Option<String>,
    pub uncheck_text: Option<String>,
    pub disable: Option<i64>,
}

/// 预约按钮怎么摆、点了做什么。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct ReserveButton {
    pub label: String,
    /// 已预约（`status == type`）：没有跳转链接时按钮画成灰态。
    pub reserved: bool,
    /// 有跳转链接：点了按链接跳，不发预约请求。
    pub can_jump: bool,
    /// 能点：有跳转链接，或没被禁用（`uncheck.disable != 1`）。
    pub enabled: bool,
}

/// 预约按钮（基线 `additional_panel.dart` 里 `ADDITIONAL_TYPE_RESERVE` 的
/// `FilledButton.tonal`）。文字优先 `jump_style.text`，否则按是否已预约取
/// `check` / `uncheck` 的文字（缺省「已预约」/「预约」）。
#[must_use]
pub fn reserve_button(input: &ReserveButtonInput) -> ReserveButton {
    let reserved = input.status == input.button_type;
    let can_jump = input.jump_url.as_deref().is_some_and(|u| !u.is_empty());
    let label = match &input.jump_text {
        Some(t) => t.clone(),
        None if reserved => input
            .check_text
            .clone()
            .unwrap_or_else(|| "已预约".to_owned()),
        None => input
            .uncheck_text
            .clone()
            .unwrap_or_else(|| "预约".to_owned()),
    };
    ReserveButton {
        label,
        reserved,
        can_jump,
        enabled: can_jump || input.disable != Some(1),
    }
}

impl AddReserve {
    /// 这张预约卡要不要画（[`reserve_shown`]）。
    #[must_use]
    pub fn shown(&self) -> bool {
        reserve_shown(self.state, self.title.as_deref())
    }

    /// 按钮（没有按钮时 `None`）。
    #[must_use]
    pub fn button(&self) -> Option<ReserveButton> {
        self.has_button.then(|| {
            reserve_button(&ReserveButtonInput {
                status: self.button_status,
                button_type: self.button_type,
                jump_text: self.jump_text.clone(),
                jump_url: self.jump_url.clone(),
                check_text: Some(self.check_text.clone()),
                uncheck_text: Some(self.uncheck_text.clone()),
                disable: self.disable,
            })
        })
    }

    /// 预约 / 取消成功后就地改卡片（基线：`desc2` 换成 `desc_update`、
    /// `reserve_total` 换成 `reserve_update`、按钮状态换成 `final_btn_status`）。
    /// 基线是直接赋值，响应缺的字段会被写成空；这里缺了就保留原值。
    pub fn apply(&mut self, action: &ReserveAction) {
        if let Some(desc) = &action.desc_update {
            self.desc2 = Some(desc.clone());
        }
        if let Some(total) = action.reserve_update {
            self.reserve_total = Some(i64::from(total));
        }
        if let Some(status) = action.final_btn_status {
            self.button_status = Some(i64::from(status));
        }
    }
}

// ======================================== 投票

/// 投票面板的派生状态（基线 `_VotePanelState` 的 `_enabled` /
/// `_showPercentage` / `_maxCnt` / `_percentage`）。
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct VotePanel {
    /// 还能投：自己没投过，且没到截止时间。
    pub can_vote: bool,
    /// 标题行左侧的字：能投「投票选项」，没投过但截止了「已结束」，投过了
    /// 「已完成」。
    pub status_label: String,
    /// 最多选几项：`choice_cnt`，缺省为选项数。
    pub max_choices: usize,
    /// 各选项占比（0–1），与 `options` 一一对应；总票数为 0 时全 0。
    pub percentages: Vec<f64>,
    /// 一打开就显示占比：不能投时显示（基线 `_showPercentage = !_enabled`）。
    pub show_percentage: bool,
}

impl VotePanel {
    /// `now_ms`：当前时间（毫秒）。没有 `end_time` 的投票当已截止——基线
    /// 对它做 `!` 断言、整个面板抛异常打不开，这里退到只读展示。
    #[must_use]
    pub fn new(info: &VoteInfo, now_ms: i64) -> Self {
        let counts: Vec<i64> = info.options.iter().map(|o| o.cnt).collect();
        Self::from_parts(
            info.my_votes.as_deref().unwrap_or_default(),
            info.end_time,
            info.choice_cnt,
            &counts,
            now_ms,
        )
    }

    /// 同 [`Self::new`]，按拆开的字段算（`counts` 是各选项票数，顺序同
    /// `options`）。给手上拿的不是 [`VoteInfo`] 的调用方（FRB）。
    #[must_use]
    pub fn from_parts(
        my_votes: &[i32],
        end_time: Option<i64>,
        choice_cnt: Option<i32>,
        counts: &[i64],
        now_ms: i64,
    ) -> Self {
        let voted = !my_votes.is_empty();
        let open = end_time.is_some_and(|end| end.saturating_mul(1000) > now_ms);
        let can_vote = !voted && open;
        Self {
            can_vote,
            status_label: vote_status_label(can_vote, voted).to_owned(),
            max_choices: vote_max_choices(choice_cnt, counts.len()),
            percentages: vote_percentages(counts),
            show_percentage: !can_vote,
        }
    }
}

/// 标题行左侧的字（见 [`VotePanel::status_label`]）。
#[must_use]
pub const fn vote_status_label(can_vote: bool, voted: bool) -> &'static str {
    if can_vote {
        "投票选项"
    } else if voted {
        "已完成"
    } else {
        "已结束"
    }
}

/// 最多选几项：`choice_cnt`，缺省或非正数时为选项数。基线只判 null；
/// 0 会让「选满」恒成立、一项也选不上，这里一并退到选项数。
#[must_use]
pub fn vote_max_choices(choice_cnt: Option<i32>, options_len: usize) -> usize {
    choice_cnt
        .and_then(|c| usize::try_from(c).ok())
        .filter(|&c| c > 0)
        .unwrap_or(options_len)
}

/// 各选项占比（基线 `_cnt2Percentage`）：总票数为 0 时全 0。负数票数按 0。
#[must_use]
pub fn vote_percentages(counts: &[i64]) -> Vec<f64> {
    let total: i64 = counts.iter().map(|&c| c.max(0)).sum();
    if total == 0 {
        return vec![0.0; counts.len()];
    }
    #[allow(clippy::cast_precision_loss)] // 票数远小于 2^53
    counts
        .iter()
        .map(|&c| c.max(0) as f64 / total as f64)
        .collect()
}

/// 百分比文字：`(p * 100).toStringAsFixed(0)` 加 `%`（四舍五入，远离零）。
#[must_use]
pub fn vote_percent_text(p: f64) -> String {
    format!("{}%", (p * 100.0).round())
}

/// 点一个选项后的已选列表（基线 `_onSelected`）：
///
/// - 选中且已选满、它又不在列表里：去掉最早选的那项再加上它；
/// - 选中：追加（已在列表里不重复加）；
/// - 取消：去掉。
#[must_use]
pub fn vote_toggle(selected: &[i32], opt: i32, on: bool, max: usize) -> Vec<i32> {
    let mut out = selected.to_vec();
    if on {
        if out.contains(&opt) {
            return out;
        }
        if out.len() >= max && !out.is_empty() {
            out.remove(0);
        }
        out.push(opt);
    } else {
        out.retain(|&o| o != opt);
    }
    out
}

/// 「已选 / 最多」计数文字（基线 `'${groupValue.length} / $_maxCnt'`）。
#[must_use]
pub fn vote_counter_text(selected: usize, max: usize) -> String {
    format!("{selected} / {max}")
}

/// 附加卡上的「N人参与」（基线 `'${NumUtils.numFormat(vote.joinNum)}人参与'`）
/// 的数字部分在宿主用 `display_format::count`；领域层不依赖 `bili_core`，
/// 这里只给后缀，免得两端各写一个字面量。
pub const VOTE_JOIN_SUFFIX: &str = "人参与";

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::dynamic::VoteOption;

    fn info(my: Option<Vec<i32>>, end: Option<i64>, counts: &[i64]) -> VoteInfo {
        VoteInfo {
            choice_cnt: None,
            default_share: None,
            desc: None,
            end_time: end,
            status: None,
            uid: None,
            vote_id: Some(1),
            join_num: 0,
            title: None,
            ctime: None,
            my_votes: my,
            options: counts
                .iter()
                .enumerate()
                .map(|(i, &c)| VoteOption {
                    opt_idx: Some(i32::try_from(i).unwrap() + 1),
                    opt_desc: Some(format!("选项{i}")),
                    cnt: c,
                    img_url: None,
                })
                .collect(),
            options_cnt: None,
            voter_level: None,
            face: None,
            name: None,
            vote_type: None,
            vote_publisher: None,
            duration: None,
            only_fans_level: None,
        }
    }

    #[test]
    fn panel_states() {
        let now = 1_700_000_000_000;
        let open = VotePanel::new(&info(None, Some(1_700_000_100), &[1, 3]), now);
        assert!(open.can_vote);
        assert!(!open.show_percentage);
        assert_eq!(open.status_label, "投票选项");
        assert_eq!(open.max_choices, 2);
        assert_eq!(open.percentages, vec![0.25, 0.75]);

        let ended = VotePanel::new(&info(Some(vec![]), Some(1_699_999_999), &[0, 0]), now);
        assert!(!ended.can_vote);
        assert!(ended.show_percentage);
        assert_eq!(ended.status_label, "已结束");
        assert_eq!(ended.percentages, vec![0.0, 0.0]);

        let done = VotePanel::new(&info(Some(vec![1]), Some(1_700_000_100), &[1]), now);
        assert!(!done.can_vote);
        assert_eq!(done.status_label, "已完成");

        // 没有截止时间：只读展示（基线会抛异常）。
        let no_end = VotePanel::new(&info(None, None, &[1]), now);
        assert!(!no_end.can_vote);
        assert_eq!(no_end.status_label, "已结束");
    }

    #[test]
    fn max_choices() {
        assert_eq!(vote_max_choices(Some(3), 5), 3);
        assert_eq!(vote_max_choices(None, 5), 5);
        assert_eq!(vote_max_choices(Some(0), 5), 5);
        assert_eq!(vote_max_choices(Some(-1), 4), 4);
    }

    #[test]
    fn toggle_replaces_oldest_when_full() {
        assert_eq!(vote_toggle(&[], 1, true, 1), vec![1]);
        assert_eq!(vote_toggle(&[1], 2, true, 1), vec![2]);
        assert_eq!(vote_toggle(&[1, 2], 3, true, 2), vec![2, 3]);
        assert_eq!(vote_toggle(&[1, 2], 3, true, 3), vec![1, 2, 3]);
        assert_eq!(vote_toggle(&[1, 2], 1, false, 2), vec![2]);
        assert_eq!(vote_toggle(&[1, 2], 2, true, 2), vec![1, 2]);
    }

    #[test]
    fn percent_text_rounds_half_away_from_zero() {
        assert_eq!(vote_percent_text(0.0), "0%");
        assert_eq!(vote_percent_text(0.125), "13%");
        assert_eq!(vote_percent_text(1.0 / 3.0), "33%");
        assert_eq!(vote_percent_text(1.0), "100%");
        assert_eq!(vote_counter_text(1, 3), "1 / 3");
    }

    #[test]
    fn reserve_button_rules() {
        let base = ReserveButtonInput {
            status: Some(1),
            button_type: Some(2),
            check_text: Some("已预约".into()),
            uncheck_text: Some("预约".into()),
            ..Default::default()
        };
        let b = reserve_button(&base);
        assert_eq!(b.label, "预约");
        assert!(!b.reserved && !b.can_jump && b.enabled);

        let reserved = reserve_button(&ReserveButtonInput {
            status: Some(2),
            ..base.clone()
        });
        assert_eq!(reserved.label, "已预约");
        assert!(reserved.reserved);

        let disabled = reserve_button(&ReserveButtonInput {
            disable: Some(1),
            ..base.clone()
        });
        assert!(!disabled.enabled);

        let jump = reserve_button(&ReserveButtonInput {
            jump_text: Some("去看看".into()),
            jump_url: Some("https://example.invalid/x".into()),
            disable: Some(1),
            ..base.clone()
        });
        assert_eq!(jump.label, "去看看");
        assert!(jump.can_jump && jump.enabled);

        // 文字缺省。
        let bare = reserve_button(&ReserveButtonInput::default());
        assert_eq!(bare.label, "已预约");
        assert!(bare.reserved);
    }

    #[test]
    fn reserve_shown_and_apply() {
        assert!(reserve_shown(Some(0), Some("直播预约")));
        assert!(!reserve_shown(Some(-1), Some("直播预约")));
        assert!(!reserve_shown(Some(0), None));

        let mut r = AddReserve {
            title: Some("直播预约".into()),
            desc2: Some("10人预约".into()),
            reserve_total: Some(10),
            button_status: Some(1),
            button_type: Some(2),
            has_button: true,
            check_text: "已预约".into(),
            uncheck_text: "预约".into(),
            ..Default::default()
        };
        assert_eq!(r.button().unwrap().label, "预约");
        r.apply(&ReserveAction {
            final_btn_status: Some(2),
            reserve_update: Some(11),
            desc_update: Some("11人预约".into()),
        });
        assert_eq!(r.desc2.as_deref(), Some("11人预约"));
        assert_eq!(r.reserve_total, Some(11));
        assert_eq!(r.button().unwrap().label, "已预约");
        r.apply(&ReserveAction {
            final_btn_status: None,
            reserve_update: None,
            desc_update: None,
        });
        assert_eq!(r.reserve_total, Some(11));

        let no_btn = AddReserve {
            has_button: false,
            ..r
        };
        assert!(no_btn.button().is_none());
    }
}
