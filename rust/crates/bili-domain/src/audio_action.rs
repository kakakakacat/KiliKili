//! 音频页的互动判定与各处进音频页的参数（#654，EPIC #357 模块 11）。
//!
//! 移植自基线 `v0.1.0:lib/pages/audio/controller.dart`（`actionLikeVideo` /
//! `actionTriple` / `onPayCoin` / `actionShareVideo`）、
//! `v0.1.0:lib/pages/video/introduction/ugc/widgets/triple_mixin.dart`（投币上限、
//! 长按三连）与各处 `AudioPage.toAudioPage` 的调用点：
//!
//! - **点赞 / 投币 / 三连**：成功后按钮的亮灭与计数怎么变（[`AudioActions`]），
//!   投币前能不能投、能投几枚（[`AudioActions::coin_gate`]）。收藏的亮灭与计数
//!   由宿主的收藏面板管，三连只告诉它「已收藏」。
//! - **分享菜单**：有哪几项（[`share_menu`]）；链接与文案在
//!   `bili_core::share_link::audio` / `audio_share_text`。
//! - **看 MV**：去哪个视频（[`mv_target`]）。
//! - **入口**：视频页「听音频」、动态音频卡、空间投稿音频、收藏夹音频条目各自
//!   带什么参数（[`from_video`]、[`audio_card`]、[`member_space`]）。
//!
//! 宿主只发请求（`bili_api::audio` 的 `thumb_up` / `triple_like` / `coin_add`）、
//! 弹框和提示。

use crate::audio::{AudioDetail, AudioStat};
use crate::audio_queue::{AudioOpenArgs, AudioPlaylistSource, ITEM_TYPE_UGC};
use crate::play_queue::media_type;

/// 音频区稿件（基线动态音频卡、空间音频、收藏夹音频条目都传 `itemType: 3`）。
pub const ITEM_TYPE_AUDIO: i32 = 3;

/// 视频合集进音频页时的 `extraId`（基线 `toAudioPage` 里写死的 8）。
const UGC_SEASON_EXTRA_ID: i64 = 8;

/// 长按点赞多久开始三连（基线 `TripleMixin._duration`：移动端 200ms、桌面 255ms）。
#[must_use]
pub fn triple_hold_ms(mobile: bool) -> u64 {
    if mobile { 200 } else { 255 }
}

/// 三连的进度动画时长（基线 `tripleAnimCtr` 的 1200ms），走完才发请求。
pub const TRIPLE_ANIMATION_MS: u64 = 1200;

/// 点赞、投币的状态与计数（基线 `TripleMixin` 的 `hasLike` / `coinNum` 与
/// `AudioController` 的 `likeCount` / `coinCount`）。切到列表里另一条时按那一条
/// 的统计重建（基线 `_updateCurrItem`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AudioActions {
    pub has_like: bool,
    /// 已投的币数（基线进页面时 `hasCoin ? 2 : 0`）。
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

impl AudioActions {
    #[must_use]
    pub fn from_stat(stat: &AudioStat) -> Self {
        Self {
            has_like: stat.has_like,
            coin_num: if stat.has_coin { 2 } else { 0 },
            like: i64::from(stat.like),
            coin: i64::from(stat.coin),
        }
    }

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

    /// 三连成功（基线 `actionTriple`）：点赞亮、收藏亮（宿主转告收藏面板）；
    /// 服务端说币投上了、而之前没投过时币数记 2、计数加 2。点赞计数基线不加，
    /// 照搬。
    pub fn tripled(&mut self, coin_ok: bool) -> TripleOutcome {
        self.has_like = true;
        if coin_ok && !self.has_coin() {
            self.coin_num = 2;
            self.coin += 2;
        }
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

/// 分享菜单除「复制链接」「其它app打开」外的几项（基线 `actionShareVideo`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AudioShareMenu {
    /// 「分享视频」：移动端的系统分享。
    pub system: bool,
    /// 「分享至动态」：登录了才有。
    pub dynamic: bool,
    /// 「分享至消息」：视频的音频且登录了才有。
    pub message: bool,
}

#[must_use]
pub fn share_menu(is_ugc: bool, logged_in: bool, mobile: bool) -> AudioShareMenu {
    AudioShareMenu {
        system: mobile,
        dynamic: logged_in,
        message: is_ugc && logged_in,
    }
}

/// 「看MV」去哪：`(aid, cid)`。有关联稿件且关联的 subId 不空才有这个按钮
/// （基线 `associatedOid != null && associatedSubIds.isNotEmpty`），cid 取第一个。
#[must_use]
pub fn mv_target(detail: &AudioDetail) -> Option<(i64, i64)> {
    if !detail.has_associated_oid {
        return None;
    }
    let cid = *detail.associated_item.sub_id.first()?;
    Some((detail.associated_item.oid, cid))
}

/// 动态音频卡、收藏夹里的音频条目（基线 `itemType: 3`、来源 `audioCard`）。
#[must_use]
pub fn audio_card(oid: i64) -> AudioOpenArgs {
    AudioOpenArgs {
        oid,
        item_type: ITEM_TYPE_AUDIO,
        source: AudioPlaylistSource::AudioCard,
        ..AudioOpenArgs::default()
    }
}

/// UP 主空间的投稿音频（点一条、「播放全部」点第一条，基线 `member_audio`）：
/// 列表 id 是上传者 mid，来源 `memSpace`。
#[must_use]
pub fn member_space(uid: Option<i64>, oid: i64) -> AudioOpenArgs {
    AudioOpenArgs {
        oid,
        id: uid,
        item_type: ITEM_TYPE_AUDIO,
        source: AudioPlaylistSource::MemSpace,
        ..AudioOpenArgs::default()
    }
}

/// 视频页「听音频」（基线 `VideoDetailController.toAudioPage`）。
///
/// - `media_list`：从「播放全部」进来时的 `(列表 type, 列表 id)`
///   （`play_queue::media_type`；基线 `SourceType` 的 `extraId` 与来源）；
/// - 否则有合集时按合集（`extraId` 8、来源 `mediaList`）；
/// - 都没有是 UP 主投稿（`upArchive`）。
///
/// 基线还把视频页已经取到的音频地址带过去直接播；Slint 视频播放器不单独留
/// 音频地址，宿主不带（音频页自己取流）。
#[must_use]
pub fn from_video(
    aid: i64,
    cid: i64,
    season_id: Option<i64>,
    media_list: Option<(i64, i64)>,
) -> AudioOpenArgs {
    let (id, extra_id, source) = match media_list {
        Some((kind, biz_id)) => {
            let (extra, source) = match kind {
                media_type::ARCHIVE => (1, AudioPlaylistSource::MediaList),
                media_type::WATCH_LATER => (2, AudioPlaylistSource::MediaList),
                media_type::FAV => (2, AudioPlaylistSource::UserFavourite),
                // 基线 `SourceType.playlist`（extraId 4）Slint 还没有。
                _ => (4, AudioPlaylistSource::MediaList),
            };
            (Some(biz_id), Some(extra), source)
        }
        None => match season_id {
            Some(id) => (
                Some(id),
                Some(UGC_SEASON_EXTRA_ID),
                AudioPlaylistSource::MediaList,
            ),
            None => (None, None, AudioPlaylistSource::UpArchive),
        },
    };
    AudioOpenArgs {
        oid: aid,
        id,
        sub_id: Some(vec![cid]),
        item_type: ITEM_TYPE_UGC,
        source,
        extra_id,
        audio_url: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{AudioArchive, AudioOwner, AudioPlayItem};

    fn stat(has_like: bool, has_coin: bool) -> AudioStat {
        AudioStat {
            like: 10,
            coin: 5,
            favourite: 3,
            reply: 0,
            share: 0,
            view: 0,
            has_like,
            has_coin,
            has_fav: false,
        }
    }

    #[test]
    fn from_stat_counts_a_paid_coin_as_two() {
        let a = AudioActions::from_stat(&stat(true, true));
        assert_eq!(a.coin_num, 2);
        assert!(a.has_like && a.has_coin());
        assert_eq!((a.like, a.coin), (10, 5));
        assert_eq!(AudioActions::from_stat(&stat(false, false)).coin_num, 0);
    }

    #[test]
    fn like_toggles_the_count() {
        let mut a = AudioActions::from_stat(&stat(false, false));
        a.liked(true);
        assert!(a.has_like);
        assert_eq!(a.like, 11);
        a.liked(false);
        assert!(!a.has_like);
        assert_eq!(a.like, 10);
    }

    #[test]
    fn triple_adds_two_coins_only_when_none_were_paid() {
        let mut a = AudioActions::from_stat(&stat(false, false));
        assert_eq!(a.tripled(true).toast, "三连成功");
        assert_eq!((a.coin_num, a.coin, a.like), (2, 7, 10));
        assert!(a.has_like);

        let mut a = AudioActions::from_stat(&stat(false, false));
        assert_eq!(a.tripled(false).toast, "投币失败");
        assert_eq!((a.coin_num, a.coin), (0, 5));

        let mut a = AudioActions::from_stat(&stat(false, true));
        assert_eq!(a.tripled(true).toast, "三连成功");
        assert_eq!(a.coin, 5);
    }

    #[test]
    fn coin_with_like_lights_like_once() {
        let mut a = AudioActions::from_stat(&stat(false, false));
        a.coined(1, true);
        assert_eq!((a.coin_num, a.coin, a.like), (1, 6, 11));
        assert!(a.has_like);
        a.coined(1, true);
        assert_eq!((a.coin_num, a.coin, a.like), (2, 7, 11));

        let mut a = AudioActions::from_stat(&stat(false, false));
        a.coined(2, false);
        assert!(!a.has_like);
        assert_eq!(a.like, 10);
    }

    #[test]
    fn coin_gate_follows_copyright_and_paid_count() {
        let mut a = AudioActions::default();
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
        let a = AudioActions::from_stat(&stat(true, true));
        assert!(a.has_triple(true));
        assert!(!a.has_triple(false));
        assert!(!AudioActions::from_stat(&stat(true, false)).has_triple(true));
    }

    #[test]
    fn share_menu_items() {
        assert_eq!(share_menu(true, false, false), AudioShareMenu::default());
        let m = share_menu(false, true, true);
        assert!(m.system && m.dynamic && !m.message);
        assert!(share_menu(true, true, false).message);
    }

    fn detail(has_associated_oid: bool, sub_id: Vec<i64>) -> AudioDetail {
        AudioDetail {
            item: AudioPlayItem {
                item_type: 3,
                oid: 1,
                sub_id: vec![1],
            },
            arc: AudioArchive {
                title: String::new(),
                cover: String::new(),
                desc: String::new(),
                duration: 0,
                publish: 0,
                displayed_oid: String::new(),
                copyright: 1,
            },
            parts: Vec::new(),
            owner: AudioOwner {
                mid: 0,
                name: String::new(),
                avatar: String::new(),
                has_name: false,
                has_avatar: false,
            },
            stat: stat(false, false),
            associated_item: AudioPlayItem {
                item_type: 1,
                oid: 99,
                sub_id,
            },
            has_associated_oid,
            has_desc: false,
        }
    }

    #[test]
    fn mv_needs_an_associated_archive_with_parts() {
        assert_eq!(mv_target(&detail(true, vec![7, 8])), Some((99, 7)));
        assert_eq!(mv_target(&detail(true, Vec::new())), None);
        assert_eq!(mv_target(&detail(false, vec![7])), None);
    }

    #[test]
    fn entry_args_match_the_baseline_call_sites() {
        let a = audio_card(5);
        assert_eq!(
            (a.oid, a.id, a.item_type, a.source),
            (5, None, 3, AudioPlaylistSource::AudioCard)
        );
        let a = member_space(Some(9), 5);
        assert_eq!(
            (a.oid, a.id, a.item_type, a.source),
            (5, Some(9), 3, AudioPlaylistSource::MemSpace)
        );
    }

    #[test]
    fn from_video_picks_play_all_then_season_then_up_archive() {
        let a = from_video(1, 2, Some(3), Some((media_type::FAV, 40)));
        assert_eq!(
            (a.id, a.extra_id, a.source, a.sub_id.clone(), a.item_type),
            (
                Some(40),
                Some(2),
                AudioPlaylistSource::UserFavourite,
                Some(vec![2]),
                1
            )
        );
        let a = from_video(1, 2, Some(3), Some((media_type::WATCH_LATER, 50)));
        assert_eq!(
            (a.id, a.extra_id, a.source),
            (Some(50), Some(2), AudioPlaylistSource::MediaList)
        );
        let a = from_video(1, 2, Some(3), Some((media_type::ARCHIVE, 60)));
        assert_eq!(
            (a.id, a.extra_id, a.source),
            (Some(60), Some(1), AudioPlaylistSource::MediaList)
        );
        let a = from_video(1, 2, Some(3), None);
        assert_eq!(
            (a.id, a.extra_id, a.source),
            (Some(3), Some(8), AudioPlaylistSource::MediaList)
        );
        let a = from_video(1, 2, None, None);
        assert_eq!(
            (a.oid, a.id, a.extra_id, a.source),
            (1, None, None, AudioPlaylistSource::UpArchive)
        );
    }

    #[test]
    fn triple_hold_is_shorter_on_mobile() {
        assert_eq!(triple_hold_ms(true), 200);
        assert_eq!(triple_hold_ms(false), 255);
    }
}
