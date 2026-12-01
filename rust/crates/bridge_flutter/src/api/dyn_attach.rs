//! 动态附加卡（预约按钮）与投票面板规则的 FRB 导出（#491）。
//!
//! 规则在 `bili_domain::dyn_attach`；Slint 动态页调同一份。

use bili_domain::dyn_attach as domain;
use flutter_rust_bridge::frb;

/// 预约按钮的输入（基线 `reserve.button`）。
#[derive(Debug, Clone, Default)]
pub struct DynReserveButtonInput {
    pub status: Option<i64>,
    pub button_type: Option<i64>,
    pub jump_text: Option<String>,
    pub jump_url: Option<String>,
    pub check_text: Option<String>,
    pub uncheck_text: Option<String>,
    pub disable: Option<i64>,
}

/// 预约按钮怎么摆。
#[derive(Debug, Clone)]
pub struct DynReserveButton {
    pub label: String,
    /// 已预约：没有跳转链接时画成灰态。
    pub reserved: bool,
    /// 有跳转链接：点了按链接跳。
    pub can_jump: bool,
    pub enabled: bool,
}

/// 预约卡显不显示（`state != -1` 且有标题）。
#[frb(sync)]
#[must_use]
pub fn dyn_reserve_shown(state: Option<i64>, title: Option<String>) -> bool {
    domain::reserve_shown(state, title.as_deref())
}

/// 预约按钮的文字与状态。
#[frb(sync)]
#[must_use]
pub fn dyn_reserve_button(input: DynReserveButtonInput) -> DynReserveButton {
    let b = domain::reserve_button(&domain::ReserveButtonInput {
        status: input.status,
        button_type: input.button_type,
        jump_text: input.jump_text,
        jump_url: input.jump_url,
        check_text: input.check_text,
        uncheck_text: input.uncheck_text,
        disable: input.disable,
    });
    DynReserveButton {
        label: b.label,
        reserved: b.reserved,
        can_jump: b.can_jump,
        enabled: b.enabled,
    }
}

/// 投票面板的派生状态。
#[derive(Debug, Clone)]
pub struct DynVotePanel {
    pub can_vote: bool,
    /// 「投票选项」「已结束」「已完成」。
    pub status_label: String,
    pub max_choices: u32,
    /// 各选项占比（0–1）。
    pub percentages: Vec<f64>,
    pub show_percentage: bool,
}

/// 投票面板的派生状态。`counts` 是各选项票数（顺序同 `options`），
/// `now_ms` 是当前时间（毫秒）。
#[frb(sync)]
#[must_use]
pub fn dyn_vote_panel(
    my_votes: Vec<i32>,
    end_time: Option<i64>,
    choice_cnt: Option<i32>,
    counts: Vec<i64>,
    now_ms: i64,
) -> DynVotePanel {
    let p = domain::VotePanel::from_parts(&my_votes, end_time, choice_cnt, &counts, now_ms);
    DynVotePanel {
        can_vote: p.can_vote,
        status_label: p.status_label,
        max_choices: u32::try_from(p.max_choices).unwrap_or(u32::MAX),
        percentages: p.percentages,
        show_percentage: p.show_percentage,
    }
}

/// 点一个选项后的已选列表（选满后再选换掉最早选的那项）。
#[frb(sync)]
#[must_use]
pub fn dyn_vote_toggle(selected: Vec<i32>, opt: i32, checked: bool, max: u32) -> Vec<i32> {
    domain::vote_toggle(&selected, opt, checked, max as usize)
}

/// 百分比文字（`33%`）。
#[frb(sync)]
#[must_use]
pub fn dyn_vote_percent_text(p: f64) -> String {
    domain::vote_percent_text(p)
}
