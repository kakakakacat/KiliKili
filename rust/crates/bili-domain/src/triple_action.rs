//! 点赞 / 投币 / 一键三连的共用判定（基线
//! `lib/pages/video/introduction/ugc/widgets/triple_mixin.dart` 的 `TripleMixin`
//! 与 `common_intro_controller.dart` 的 `onPayCoin`）。
//!
//! 音频页（#654，[`crate::audio_action`]）与视频详情页（#757，
//! [`crate::video_action`]）是同一个 mixin：按钮的亮灭、计数怎么变、投币前能不能
//! 投、长按多久算三连都一样；两边不同的只有初值从哪来、三连回执长什么样，
//! 各自留在自己的模块里。

/// 长按点赞多久开始三连（基线 `TripleMixin._duration`：移动端 200ms、桌面 255ms）。
#[must_use]
pub fn triple_hold_ms(mobile: bool) -> u64 {
    if mobile { 200 } else { 255 }
}

/// 三连的进度动画时长（基线 `tripleAnimCtr` 的 1200ms），走完才发请求。
pub const TRIPLE_ANIMATION_MS: u64 = 1200;

/// 点赞、投币的状态与计数（基线 `TripleMixin` 的 `hasLike` / `coinNum`，计数是
/// 稿件统计里的 `like` / `coin`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TripleActions {
    pub has_like: bool,
    /// 已投的币数。
    pub coin_num: i64,
    pub like: i64,
    pub coin: i64,
}

/// 点「投币」时怎么办（基线 `TripleMixin.actionCoinVideo`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoinGate {
    /// 提示「达到投币上限啦~」。
    LimitReached,
    /// 开投币框。
    Open {
        /// 只能投 1 枚（非自制，基线没有版权时只给 1 枚那一页）。
        single_only: bool,
        /// 已经投过 1 枚：「2 枚」不可选，框里写「已投1枚硬币」。
        paid_one: bool,
    },
}

/// 三连回来之后（基线 `actionTriple` 的成功分支）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TripleOutcome {
    /// 提示「三连成功」或「投币失败」。
    pub toast: &'static str,
}

impl TripleActions {
    #[must_use]
    pub fn has_coin(&self) -> bool {
        self.coin_num != 0
    }

    /// 已三连（长按点赞时只提示「已完成三连」，不再发请求）。
    #[must_use]
    pub fn has_triple(&self, has_fav: bool) -> bool {
        self.has_like && self.has_coin() && has_fav
    }

    /// 点赞 / 取消点赞成功（基线 `actionLikeVideo`）。`like` 是这次发出去的值。
    pub fn liked(&mut self, like: bool) {
        self.has_like = like;
        self.like += if like { 1 } else { -1 };
    }

    /// 三连之后按钮上那句提示：币投上了是「三连成功」，否则「投币失败」。
    #[must_use]
    pub fn triple_outcome(&self) -> TripleOutcome {
        TripleOutcome {
            toast: if self.has_coin() {
                "三连成功"
            } else {
                "投币失败"
            },
        }
    }

    /// 投币成功（基线 `onPayCoin`）：勾了「同时点赞」且之前没赞时点赞也亮、
    /// 点赞计数加 1。
    pub fn coined(&mut self, coins: i64, with_like: bool) {
        let update_like = !self.has_like && with_like;
        if update_like {
            self.has_like = true;
            self.like += 1;
        }
        self.coin_num += coins;
        self.coin += coins;
    }

    /// 点「投币」（基线 `actionCoinVideo`；没登录的提示由宿主先判）。
    /// `copyright` 是稿件的版权类型（2 是转载）。
    ///
    /// 基线这里还按硬币余额提示「硬币不足」（只提示、照样开框），并在框里按
    /// 余额置灰；余额来自登录后的用户信息，宿主拿不到时不判。
    #[must_use]
    pub fn coin_gate(&self, copyright: i32) -> CoinGate {
        let has_copyright = copyright != 2;
        let limit = (!has_copyright && self.coin_num >= 1) || self.coin_num >= 2;
        if limit {
            return CoinGate::LimitReached;
        }
        CoinGate::Open {
            single_only: !has_copyright,
            paid_one: self.coin_num == 1,
        }
    }
}

/// 投币框里第 `coins` 枚那一项能不能点（基线 `_canPay`，不含余额判断）。
#[must_use]
pub fn can_pay(coins: i64, paid_one: bool) -> bool {
    !(coins == 2 && paid_one)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh() -> TripleActions {
        TripleActions {
            has_like: false,
            coin_num: 0,
            like: 10,
            coin: 5,
        }
    }

    #[test]
    fn like_toggles_the_count() {
        let mut a = fresh();
        a.liked(true);
        assert!(a.has_like);
        assert_eq!(a.like, 11);
        a.liked(false);
        assert!(!a.has_like);
        assert_eq!(a.like, 10);
    }

    #[test]
    fn coin_with_like_lights_like_once() {
        let mut a = fresh();
        a.coined(1, true);
        assert_eq!((a.coin_num, a.coin, a.like), (1, 6, 11));
        assert!(a.has_like);
        a.coined(1, true);
        assert_eq!((a.coin_num, a.coin, a.like), (2, 7, 11));

        let mut a = fresh();
        a.coined(2, false);
        assert!(!a.has_like);
        assert_eq!(a.like, 10);
    }

    #[test]
    fn coin_gate_follows_copyright_and_paid_count() {
        let mut a = TripleActions::default();
        assert_eq!(
            a.coin_gate(1),
            CoinGate::Open {
                single_only: false,
                paid_one: false
            }
        );
        assert_eq!(
            a.coin_gate(2),
            CoinGate::Open {
                single_only: true,
                paid_one: false
            }
        );
        a.coin_num = 1;
        assert_eq!(
            a.coin_gate(1),
            CoinGate::Open {
                single_only: false,
                paid_one: true
            }
        );
        assert_eq!(a.coin_gate(2), CoinGate::LimitReached);
        a.coin_num = 2;
        assert_eq!(a.coin_gate(1), CoinGate::LimitReached);
        assert!(!can_pay(2, true));
        assert!(can_pay(1, true));
        assert!(can_pay(2, false));
    }

    #[test]
    fn has_triple_needs_all_three() {
        let mut a = fresh();
        a.has_like = true;
        a.coin_num = 2;
        assert!(a.has_triple(true));
        assert!(!a.has_triple(false));
        a.coin_num = 0;
        assert!(!a.has_triple(true));
    }

    #[test]
    fn triple_hold_is_shorter_on_mobile() {
        assert_eq!(triple_hold_ms(true), 200);
        assert_eq!(triple_hold_ms(false), 255);
    }
}
