//! 视频详情页的点赞 / 投币 / 一键三连（#757）。
//!
//! 移植自基线 `lib/pages/video/introduction/ugc/controller.dart` 的
//! `queryAllStatus` / `actionLikeVideo` / `actionTriple`，与
//! `common_intro_controller.dart` 的 `onPayCoin`。按钮怎么变、投币前能不能投、
//! 长按多久算三连与音频页是同一套（[`crate::triple_action`]），这里只有视频自己
//! 的部分：初值来自 `archive/relation`，三连回执是三个各自的布尔
//! （[`UgcTriple`]），点赞提示用服务端的文案。
//!
//! 宿主只发请求（`bili_api::video_write` 的 `like_request` / `coin_request` /
//! `ugc_triple_request`，`bili_api::video_page::fetch_relation`）、弹框和提示。

use crate::pgc::EpisodeCommunity;
use crate::triple_action::TripleActions;
use crate::video_page::VideoRelation;
use crate::video_write::{PgcTriple, UgcTriple};

/// 进详情页时的初值：详情接口给的计数，再叠上关系接口说的状态（基线
/// `queryAllStatus`：已赞时点赞计数至少为 1）。关系没查到（未登录、请求失败）
/// 时传 `None`，按钮全灭。
#[must_use]
pub fn video_actions(like: i64, coin: i64, relation: Option<&VideoRelation>) -> TripleActions {
    let Some(r) = relation else {
        return TripleActions {
            has_like: false,
            coin_num: 0,
            like,
            coin,
        };
    };
    TripleActions {
        has_like: r.like,
        coin_num: r.coin,
        like: if r.like { like.max(1) } else { like },
        coin,
    }
}

/// 点赞 / 取消点赞成功后的提示（基线 `newVal ? response : '取消赞'`）。服务端
/// 没给文案时用基线的兜底「操作成功」（`RustVideoWrite.likeVideo`）。
#[must_use]
pub fn like_toast(like: bool, server: Option<&str>) -> String {
    if !like {
        return "取消赞".to_owned();
    }
    server
        .filter(|t| !t.is_empty())
        .unwrap_or("操作成功")
        .to_owned()
}

/// 三连回来之后：提示与「收藏是否这次亮了」。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoTripleOutcome {
    /// 「三连成功」或「投币失败」。
    pub toast: &'static str,
    /// 服务端说收藏生效了：宿主把收藏按钮点亮、计数加一（基线
    /// `response.fav == true && !hasFav`，「之前没收藏」由收藏面板判）。
    pub fav: bool,
}

/// 三连成功（基线 UGC `actionTriple`）：三项各看各的回执——点赞生效且之前没赞
/// 时点亮、计数加一；投币生效且之前没投时币数记 2、计数加 2。部分成功是正常
/// 结果（三连在协议上不是原子操作）。
pub fn video_tripled(a: &mut TripleActions, t: &UgcTriple) -> VideoTripleOutcome {
    if t.like == Some(true) && !a.has_like {
        a.has_like = true;
        a.like += 1;
    }
    if t.coin == Some(true) && !a.has_coin() {
        a.coin_num = 2;
        a.coin += 2;
    }
    VideoTripleOutcome {
        toast: a.triple_outcome().toast,
        fav: t.fav == Some(true),
    }
}

/// 番剧（#905）进页 / 换集时的初值：季的计数，再叠上本集的
/// `episode/community`（基线 PGC `queryPgcLikeCoinFav`：已赞时点赞计数至少为 1，
/// 币数照服务端）。没查到（未登录、失败）时传 `None`，按钮全灭。
#[must_use]
pub fn pgc_actions(like: i64, coin: i64, community: Option<&EpisodeCommunity>) -> TripleActions {
    let Some(c) = community else {
        return TripleActions {
            has_like: false,
            coin_num: 0,
            like,
            coin,
        };
    };
    let has_like = c.like == Some(1);
    TripleActions {
        has_like,
        coin_num: c.coin_number.unwrap_or(0),
        like: if has_like { like.max(1) } else { like },
        coin,
    }
}

/// 本集是否已收藏（基线 `response.favorite == 1`）。
#[must_use]
pub fn pgc_faved(community: &EpisodeCommunity) -> bool {
    community.favorite == Some(1)
}

/// 番剧三连成功（基线 PGC `actionTriple`）：回执是三个 0 / 1，各看各的；规则与
/// UGC 相同（点赞生效且之前没赞时点亮、计数加一；投币生效且之前没投时币数记
/// 2、计数加 2）。
pub fn pgc_tripled(a: &mut TripleActions, t: &PgcTriple) -> VideoTripleOutcome {
    if t.like == Some(1) && !a.has_like {
        a.has_like = true;
        a.like += 1;
    }
    if t.coin == Some(1) && !a.has_coin() {
        a.coin_num = 2;
        a.coin += 2;
    }
    VideoTripleOutcome {
        toast: a.triple_outcome().toast,
        fav: t.favorite == Some(1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rel(like: bool, coin: i64) -> VideoRelation {
        VideoRelation {
            like,
            coin,
            ..VideoRelation::default()
        }
    }

    #[test]
    fn initial_state_follows_the_relation() {
        let a = video_actions(10, 5, Some(&rel(true, 1)));
        assert!(a.has_like);
        assert_eq!((a.coin_num, a.like, a.coin), (1, 10, 5));

        // 已赞而计数还是 0（详情接口有缓存）时至少显示 1。
        assert_eq!(video_actions(0, 0, Some(&rel(true, 0))).like, 1);

        let a = video_actions(10, 5, None);
        assert!(!a.has_like && !a.has_coin());
    }

    #[test]
    fn like_toast_uses_the_server_text_only_when_liking() {
        assert_eq!(like_toast(true, Some("点赞成功")), "点赞成功");
        assert_eq!(like_toast(true, None), "操作成功");
        assert_eq!(like_toast(true, Some("")), "操作成功");
        assert_eq!(like_toast(false, Some("点赞成功")), "取消赞");
    }

    #[test]
    fn triple_applies_each_receipt_separately() {
        let full = UgcTriple {
            like: Some(true),
            coin: Some(true),
            fav: Some(true),
            multiply: Some(2),
        };
        let mut a = video_actions(10, 5, Some(&rel(false, 0)));
        let o = video_tripled(&mut a, &full);
        assert_eq!(o.toast, "三连成功");
        assert!(o.fav && a.has_like);
        assert_eq!((a.like, a.coin_num, a.coin), (11, 2, 7));

        // 已赞、已投过：计数不重复加。
        let mut a = video_actions(10, 5, Some(&rel(true, 1)));
        assert_eq!(video_tripled(&mut a, &full).toast, "三连成功");
        assert_eq!((a.like, a.coin_num, a.coin), (10, 1, 5));

        // 币没投上：提示投币失败，点赞照样生效。
        let partial = UgcTriple {
            like: Some(true),
            coin: Some(false),
            fav: None,
            multiply: None,
        };
        let mut a = video_actions(10, 5, Some(&rel(false, 0)));
        let o = video_tripled(&mut a, &partial);
        assert_eq!(o.toast, "投币失败");
        assert!(!o.fav && a.has_like && !a.has_coin());
    }

    fn community(like: i64, coin: i64, fav: i64) -> EpisodeCommunity {
        EpisodeCommunity {
            like: Some(like),
            coin_number: Some(coin),
            favorite: Some(fav),
            is_original: None,
        }
    }

    #[test]
    fn pgc_initial_state_follows_the_episode_community() {
        let a = pgc_actions(0, 5, Some(&community(1, 2, 1)));
        assert!(a.has_like);
        assert_eq!((a.coin_num, a.like, a.coin), (2, 1, 5));
        assert!(pgc_faved(&community(0, 0, 1)));
        assert!(!pgc_faved(&community(1, 1, 0)));
        let a = pgc_actions(3, 4, None);
        assert!(!a.has_like && !a.has_coin());
    }

    #[test]
    fn pgc_triple_reads_zero_one_receipts() {
        let t = PgcTriple {
            coin: Some(1),
            coin_number: None,
            favorite: Some(1),
            fmid: None,
            follow: None,
            like: Some(1),
            relation: None,
        };
        let mut a = pgc_actions(10, 5, Some(&community(0, 0, 0)));
        let o = pgc_tripled(&mut a, &t);
        assert_eq!(o.toast, "三连成功");
        assert!(o.fav && a.has_like);
        assert_eq!((a.like, a.coin_num, a.coin), (11, 2, 7));

        let none = PgcTriple {
            coin: Some(0),
            favorite: Some(0),
            like: Some(0),
            ..t
        };
        let mut a = pgc_actions(10, 5, None);
        let o = pgc_tripled(&mut a, &none);
        assert_eq!(o.toast, "投币失败");
        assert!(!o.fav && !a.has_like);
    }
}
