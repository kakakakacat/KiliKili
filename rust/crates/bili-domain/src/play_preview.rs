//! 取流结果是不是「试看」，以及试看片段播完后该提示什么（#882）。
//!
//! 番剧 / 影视 / 纪录片的一集（#867 起从普通视频入口也能走 PGC 取流），匿名
//! 或非大会员多半只拿到一段试看；专属（充电）视频同理。以前界面上没有任何
//! 标识，片段播完停住，看不出是「试看结束」。
//!
//! 「是否试看」的判定放在这里而不是宿主（AGENTS.md §2）：信号来自好几条
//! 接口、好几个位置，换宿主也得是同一套认法。解析层（`bili_api::playurl`）
//! 只把原始信号原样搬进 [`PreviewSignals`]，由 [`is_preview`] 定结论，结果
//! 落在 `PlayUrl::is_preview`。
//!
//! ## 认哪些信号（任一成立即为试看）
//!
//! | 信号 | 来源 |
//! |---|---|
//! | `is_preview` 为 1 / true | PGC 取流的公开字段（旧 `/pgc/player/web/playurl` 匿名实测 `is_preview: 1`，见 #875；新接口放在 `video_info` 里） |
//! | `play_check.play_detail == "PLAY_PREVIEW"` | playview / PGC 降级接口外层的播放校验 |
//! | 清晰度描述（`accept_description`）含「试看」 | 基线 `v0.1.0:lib/pages/video/controller.dart`：据此弹「该视频为专属视频，仅提供试看」 |
//!
//! 前两条的**位置**没在 playview 上实测过（匿名直接请求被 `-400` 拒，见
//! PR 正文），因此两处都认、缺了不算；认不出时退回「不是试看」——最坏是
//! 不显示角标、结束时照旧显示「已播放结束」，与 #882 之前一致，不会把正片
//! 误标成试看。
//!
//! ## #888 的三条后续规则
//!
//! - **试看原因**（[`PreviewReason`]）：充电专属与番剧 / 影视试看分开提示。
//!   判据是稿件详情的 `is_upower_exclusive`；详情指向番剧分集（`redirect_url`
//!   带 `ep`）的一律按番剧 / 影视算。详情没给就按番剧 / 影视算——提示的是
//!   「大会员或购买」，不会把普通付费内容错说成充电。见 [`preview_reason`]。
//! - **试看播完一律停住**（[`after_end`]）：不论「播放顺序」是哪一档（顺序
//!   播放、列表循环、自动连播、单个循环），试看片段播完都不换下一条、不重播，
//!   停在「试看结束」层。
//! - **从播放区点「登录」后自动重新取流**（[`refetch_after_login`]）：登录是从
//!   这一条的结束层 / 错误层发起的、还停在同一条、取流槽位确实登录上了，才
//!   重新取流。

/// 解析层搬过来的原始信号。各字段缺失即「这条接口没给」。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PreviewSignals<'a> {
    /// `is_preview`：1 / true 为试看。
    pub is_preview: Option<bool>,
    /// `play_check.play_detail`，例如 `PLAY_WHOLE` / `PLAY_PREVIEW`。
    pub play_detail: Option<&'a str>,
    /// 可选清晰度的描述（`accept_description`）。
    pub accept_description: &'a [String],
}

/// 这次取到的流是不是试看片段。规则见模块文档。
#[must_use]
pub fn is_preview(signals: PreviewSignals<'_>) -> bool {
    signals.is_preview == Some(true)
        || signals
            .play_detail
            .is_some_and(|d| d.trim().eq_ignore_ascii_case("PLAY_PREVIEW"))
        || signals
            .accept_description
            .iter()
            .any(|d| d.contains("试看"))
}

/// 为什么只给了试看（#888）。宿主按它换角标与结束层的文案。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PreviewReason {
    /// 番剧 / 影视 / 纪录片：需要大会员或购买。详情没给原因时也归这里。
    #[default]
    VipOrPurchase,
    /// 充电专属稿件：给 UP 主充电后才能看完整版。
    Charge,
}

/// 试看原因的分类。`upower_exclusive` 是稿件详情的 `is_upower_exclusive`
/// （没给即 `None`）；`pgc_episode` 是详情的 `redirect_url` 指向番剧 / 影视
/// 分集（取流带了 `ep_id`）。番剧分集优先：它走的是 PGC 取流，试看与充电
/// 无关。
#[must_use]
pub const fn preview_reason(upower_exclusive: Option<bool>, pgc_episode: bool) -> PreviewReason {
    if !pgc_episode && matches!(upower_exclusive, Some(true)) {
        PreviewReason::Charge
    } else {
        PreviewReason::VipOrPurchase
    }
}

/// 试看片段播完后提示用户怎么看全片。文案在宿主。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewEndPrompt {
    /// 取流账号未登录：引导登录（登录后可能就能看，例如本身是大会员）。
    Login,
    /// 已登录仍是试看：需要开通大会员或单独购买，登录帮不上忙。
    VipOrPurchase,
    /// 充电专属、取流账号未登录（#888）：说明要充电，同时给登录入口
    /// （已经充过电的人登录后就能看）。
    ChargeLogin,
    /// 充电专属、已登录仍是试看（#888）：需要给 UP 主充电。
    Charge,
}

impl PreviewEndPrompt {
    /// 结束层要不要给「登录」入口。
    #[must_use]
    pub const fn offers_login(self) -> bool {
        matches!(self, Self::Login | Self::ChargeLogin)
    }
}

/// 试看结束时给哪种提示。`logged_in` 看的是**取流槽位**的账号
/// （AGENTS.md §3，`bili_domain::account` 的 `Accounts.video`），与
/// `play_failure::classify` 同一个口径。
#[must_use]
pub const fn end_prompt(reason: PreviewReason, logged_in: bool) -> PreviewEndPrompt {
    match (reason, logged_in) {
        (PreviewReason::VipOrPurchase, false) => PreviewEndPrompt::Login,
        (PreviewReason::VipOrPurchase, true) => PreviewEndPrompt::VipOrPurchase,
        (PreviewReason::Charge, false) => PreviewEndPrompt::ChargeLogin,
        (PreviewReason::Charge, true) => PreviewEndPrompt::Charge,
    }
}

/// 播完后接着做什么（#888）。定时关闭「播完再停」由宿主先问，优先于它。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterEnd {
    /// 停在末尾（显示结束层）。
    Stop,
    /// 从头重播这一条（单个循环）。
    Replay,
    /// 换下一条（顺序播放 / 列表循环 / 自动连播）。
    Advance,
}

/// 按「播放顺序」与「这次是不是试看」定播完的去向。试看片段一律停住
/// （所有者 2026-12-14 选 B）：换下一条会让「试看结束」一闪而过，重播则
/// 永远看不到结束提示。
#[must_use]
pub fn after_end(repeat: crate::play_queue::PlayRepeat, preview: bool) -> AfterEnd {
    use crate::play_queue::PlayRepeat;
    if preview {
        AfterEnd::Stop
    } else if repeat == PlayRepeat::SingleCycle {
        AfterEnd::Replay
    } else if repeat.advances_on_end() {
        AfterEnd::Advance
    } else {
        AfterEnd::Stop
    }
}

/// 登录成功后要不要对当前视频重新取流（#888）。
///
/// `asked_for` 是点「登录」时（结束层 / 错误层）播放器的请求号，`current`
/// 是现在的请求号——换了视频就不再管；`play_logged_in` 是登录后**取流槽位**
/// 有没有账号（新账号没被分到取流槽位时重取也没用）。
#[must_use]
pub fn refetch_after_login(asked_for: Option<u64>, current: u64, play_logged_in: bool) -> bool {
    asked_for == Some(current) && play_logged_in
}

/// 播放区的结束态（#864 的「已播放结束」与 #882 的「试看结束」合并成一个
/// 判定，宿主只按结果切层）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndScreen {
    /// 不显示结束态。
    None,
    /// 通用的「已播放结束」+「重播」（#864）。
    Ended,
    /// 「试看结束」，附带该引导登录还是提示大会员 / 购买。
    PreviewEnded(PreviewEndPrompt),
}

/// 何时显示结束态沿用 [`crate::player::shows_end_screen`]（只认后端报告的
/// Ended、直播不显示、播完后自动接着播了也不显示）；显示时试看片段换成
/// 「试看结束」。
///
/// 试看片段播完的去向由 [`after_end`] 定为一律停住（#888），所以只要是试看，
/// 播完就会走到「试看结束」。`preview` 为 `None` 即不是试看。
#[must_use]
pub fn end_screen(
    state: crate::player::PlaybackState,
    live: bool,
    outcome: Option<crate::player::EndOutcome>,
    preview: Option<PreviewReason>,
    logged_in: bool,
) -> EndScreen {
    if !crate::player::shows_end_screen(state, live, outcome) {
        EndScreen::None
    } else if let Some(reason) = preview {
        EndScreen::PreviewEnded(end_prompt(reason, logged_in))
    } else {
        EndScreen::Ended
    }
}

/// 播放区要不要显示「试看」角标：试看片段、且不是直播 / 本地离线文件。
/// 出错或还没取到流时宿主自己不会传 `preview = true`。
#[must_use]
pub const fn shows_badge(preview: bool, live: bool, local: bool) -> bool {
    preview && !live && !local
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::{EndOutcome, PlaybackState};

    fn descs(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn no_signal_is_not_preview() {
        assert!(!is_preview(PreviewSignals::default()));
        let d = descs(&["高清 1080P", "高清 720P"]);
        assert!(!is_preview(PreviewSignals {
            is_preview: Some(false),
            play_detail: Some("PLAY_WHOLE"),
            accept_description: &d,
        }));
    }

    #[test]
    fn is_preview_flag_wins() {
        assert!(is_preview(PreviewSignals {
            is_preview: Some(true),
            ..PreviewSignals::default()
        }));
    }

    #[test]
    fn play_check_preview_detected() {
        assert!(is_preview(PreviewSignals {
            play_detail: Some("PLAY_PREVIEW"),
            ..PreviewSignals::default()
        }));
        assert!(is_preview(PreviewSignals {
            play_detail: Some(" play_preview "),
            ..PreviewSignals::default()
        }));
    }

    #[test]
    fn baseline_accept_description_rule() {
        let d = descs(&["试看 1080P", "高清 720P"]);
        assert!(is_preview(PreviewSignals {
            accept_description: &d,
            ..PreviewSignals::default()
        }));
    }

    #[test]
    fn prompt_follows_play_slot_login() {
        let vip = PreviewReason::VipOrPurchase;
        assert_eq!(end_prompt(vip, false), PreviewEndPrompt::Login);
        assert_eq!(end_prompt(vip, true), PreviewEndPrompt::VipOrPurchase);
        let charge = PreviewReason::Charge;
        assert_eq!(end_prompt(charge, false), PreviewEndPrompt::ChargeLogin);
        assert_eq!(end_prompt(charge, true), PreviewEndPrompt::Charge);
        assert!(PreviewEndPrompt::Login.offers_login());
        assert!(PreviewEndPrompt::ChargeLogin.offers_login());
        assert!(!PreviewEndPrompt::VipOrPurchase.offers_login());
        assert!(!PreviewEndPrompt::Charge.offers_login());
    }

    #[test]
    fn charge_reason_only_for_upower_exclusive_ugc() {
        assert_eq!(preview_reason(Some(true), false), PreviewReason::Charge);
        assert_eq!(
            preview_reason(Some(false), false),
            PreviewReason::VipOrPurchase
        );
        assert_eq!(preview_reason(None, false), PreviewReason::VipOrPurchase);
        // 番剧分集走 PGC 取流，与充电无关。
        assert_eq!(
            preview_reason(Some(true), true),
            PreviewReason::VipOrPurchase
        );
    }

    #[test]
    fn preview_always_stops_after_end() {
        use crate::play_queue::PlayRepeat;
        for repeat in PlayRepeat::ALL {
            assert_eq!(after_end(repeat, true), AfterEnd::Stop, "{repeat:?}");
        }
        assert_eq!(after_end(PlayRepeat::Pause, false), AfterEnd::Stop);
        assert_eq!(after_end(PlayRepeat::SingleCycle, false), AfterEnd::Replay);
        assert_eq!(after_end(PlayRepeat::ListOrder, false), AfterEnd::Advance);
        assert_eq!(after_end(PlayRepeat::ListCycle, false), AfterEnd::Advance);
        assert_eq!(
            after_end(PlayRepeat::AutoPlayRelated, false),
            AfterEnd::Advance
        );
    }

    #[test]
    fn refetch_only_for_same_request_with_play_slot_logged_in() {
        assert!(refetch_after_login(Some(3), 3, true));
        // 没从播放区点登录。
        assert!(!refetch_after_login(None, 3, true));
        // 点完登录又换了视频。
        assert!(!refetch_after_login(Some(2), 3, true));
        // 新账号没分到取流槽位。
        assert!(!refetch_after_login(Some(3), 3, false));
    }

    #[test]
    fn end_screen_switches_to_preview_end() {
        let stopped = Some(EndOutcome::Stopped);
        let vip = Some(PreviewReason::VipOrPurchase);
        let charge = Some(PreviewReason::Charge);
        assert_eq!(
            end_screen(PlaybackState::Ended, false, stopped, None, false),
            EndScreen::Ended
        );
        assert_eq!(
            end_screen(PlaybackState::Ended, false, stopped, vip, false),
            EndScreen::PreviewEnded(PreviewEndPrompt::Login)
        );
        assert_eq!(
            end_screen(PlaybackState::Ended, false, stopped, vip, true),
            EndScreen::PreviewEnded(PreviewEndPrompt::VipOrPurchase)
        );
        assert_eq!(
            end_screen(PlaybackState::Ended, false, stopped, charge, false),
            EndScreen::PreviewEnded(PreviewEndPrompt::ChargeLogin)
        );
        assert_eq!(
            end_screen(PlaybackState::Ended, false, stopped, charge, true),
            EndScreen::PreviewEnded(PreviewEndPrompt::Charge)
        );
    }

    #[test]
    fn end_screen_keeps_864_gating() {
        let vip = Some(PreviewReason::VipOrPurchase);
        assert_eq!(
            end_screen(PlaybackState::Playing, false, None, vip, false),
            EndScreen::None
        );
        assert_eq!(
            end_screen(PlaybackState::Ended, false, None, vip, false),
            EndScreen::None
        );
        assert_eq!(
            end_screen(
                PlaybackState::Ended,
                false,
                Some(EndOutcome::Continued),
                vip,
                false
            ),
            EndScreen::None
        );
        assert_eq!(
            end_screen(
                PlaybackState::Ended,
                true,
                Some(EndOutcome::Stopped),
                vip,
                false
            ),
            EndScreen::None
        );
    }

    #[test]
    fn badge_only_for_online_vod_preview() {
        assert!(shows_badge(true, false, false));
        assert!(!shows_badge(false, false, false));
        assert!(!shows_badge(true, true, false));
        assert!(!shows_badge(true, false, true));
    }
}
