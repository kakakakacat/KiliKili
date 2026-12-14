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

/// 试看片段播完后提示用户怎么看全片。文案在宿主。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewEndPrompt {
    /// 取流账号未登录：引导登录（登录后可能就能看，例如本身是大会员）。
    Login,
    /// 已登录仍是试看：需要开通大会员或单独购买，登录帮不上忙。
    VipOrPurchase,
}

/// 试看结束时给哪种提示。`logged_in` 看的是**取流槽位**的账号
/// （AGENTS.md §3，`bili_domain::account` 的 `Accounts.video`），与
/// `play_failure::classify` 同一个口径。
#[must_use]
pub const fn end_prompt(logged_in: bool) -> PreviewEndPrompt {
    if logged_in {
        PreviewEndPrompt::VipOrPurchase
    } else {
        PreviewEndPrompt::Login
    }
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
/// 「自动接着播了就不提示试看结束」是刻意的保守做法：与 #864 一致，换下一条
/// 前不闪遮罩；代价是开着自动连播时试看结束会直接跳到下一条，见 PR 正文的
/// 选项。
#[must_use]
pub fn end_screen(
    state: crate::player::PlaybackState,
    live: bool,
    outcome: Option<crate::player::EndOutcome>,
    preview: bool,
    logged_in: bool,
) -> EndScreen {
    if !crate::player::shows_end_screen(state, live, outcome) {
        EndScreen::None
    } else if preview {
        EndScreen::PreviewEnded(end_prompt(logged_in))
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
        assert_eq!(end_prompt(false), PreviewEndPrompt::Login);
        assert_eq!(end_prompt(true), PreviewEndPrompt::VipOrPurchase);
    }

    #[test]
    fn end_screen_switches_to_preview_end() {
        let stopped = Some(EndOutcome::Stopped);
        assert_eq!(
            end_screen(PlaybackState::Ended, false, stopped, false, false),
            EndScreen::Ended
        );
        assert_eq!(
            end_screen(PlaybackState::Ended, false, stopped, true, false),
            EndScreen::PreviewEnded(PreviewEndPrompt::Login)
        );
        assert_eq!(
            end_screen(PlaybackState::Ended, false, stopped, true, true),
            EndScreen::PreviewEnded(PreviewEndPrompt::VipOrPurchase)
        );
    }

    #[test]
    fn end_screen_keeps_864_gating() {
        assert_eq!(
            end_screen(PlaybackState::Playing, false, None, true, false),
            EndScreen::None
        );
        assert_eq!(
            end_screen(PlaybackState::Ended, false, None, true, false),
            EndScreen::None
        );
        assert_eq!(
            end_screen(
                PlaybackState::Ended,
                false,
                Some(EndOutcome::Continued),
                true,
                false
            ),
            EndScreen::None
        );
        assert_eq!(
            end_screen(
                PlaybackState::Ended,
                true,
                Some(EndOutcome::Stopped),
                true,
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
