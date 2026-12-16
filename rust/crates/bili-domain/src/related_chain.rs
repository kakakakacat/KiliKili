//! 播放页相关推荐的续页（#940）：「相关的相关」。
//!
//! ## 为什么是这个形状
//!
//! 网页端 `/x/web-interface/archive/related` 一次固定给一批（约 40 条），
//! 没有翻页参数。App 端 gRPC 的 `viewunite.v1.View/RelatesFeed` 看起来能翻页，
//! 但 2026-12-16 实测：未登录时不管用 HD、安卓手机还是 iPhone 的身份，`View`
//! 回的 `RelateConfig` 都只有 `valid_show_m/n = 80`，没有 `pagination` 与
//! `can_load_more`，`RelatesFeed` 也只回一批、不带游标——至少未登录拿不到续页。
//! 所有者选了不依赖登录的做法：列表到底后，依次拿已经摆出来的条目当种子，
//! 再取**它们的**相关推荐，去重后接在后面。
//!
//! 种子按摆出来的先后排队（广度优先）：靠前的条目与当前视频最相关，越往后
//! 才越发散。
//!
//! 本模块只管「下一个种子是谁、哪些条目算新的」，不发请求；取数在
//! `bili_api::video_feed::fetch_related_more`。

use std::collections::{HashSet, VecDeque};

use crate::video_feed::FeedVideoItem;

/// 相关推荐的续页状态：已出现过的条目与还没用过的种子。
#[derive(Debug, Clone, Default)]
pub struct RelatedChain {
    /// 已经出现过的条目（含当前视频本身），按 [`key`] 记。
    seen: HashSet<String>,
    /// 还没取过相关推荐的种子（BV 号），先进先出。
    seeds: VecDeque<String>,
}

/// 去重用的键：BV 号优先，没有时用 aid。两者都没有的条目不去重——认不出
/// 是谁，宁可多摆一条也不误删。
fn key(item: &FeedVideoItem) -> Option<String> {
    item.bvid
        .as_deref()
        .filter(|b| !b.is_empty())
        .map(str::to_owned)
        .or_else(|| item.aid.map(|aid| format!("av{aid}")))
}

impl RelatedChain {
    /// 以当前视频起头：它自己不该再出现在推荐里。
    #[must_use]
    pub fn new(current_bvid: &str) -> Self {
        let mut seen = HashSet::new();
        if !current_bvid.is_empty() {
            seen.insert(current_bvid.to_owned());
        }
        Self {
            seen,
            seeds: VecDeque::new(),
        }
    }

    /// 收下一批：去掉出现过的，返回新的那些（顺序不变）。新条目里能打开
    /// 详情页的（[`FeedVideoItem::video_bvid`]）排进种子队尾；番剧 / 影视
    /// 那种跳 PGC 的照样摆，但不当种子——它没有普通视频的相关推荐。
    pub fn accept(&mut self, items: Vec<FeedVideoItem>) -> Vec<FeedVideoItem> {
        let mut fresh = Vec::with_capacity(items.len());
        for item in items {
            if let Some(k) = key(&item)
                && !self.seen.insert(k)
            {
                continue;
            }
            if let Some(bvid) = item.video_bvid() {
                self.seeds.push_back(bvid.to_owned());
            }
            fresh.push(item);
        }
        fresh
    }

    /// 取出下一个种子；没有了返回 `None`。
    pub fn next_seed(&mut self) -> Option<String> {
        self.seeds.pop_front()
    }

    /// 种子取失败时放回队首，下次（重试）还从它取，顺序不乱。
    pub fn requeue(&mut self, seed: String) {
        self.seeds.push_front(seed);
    }

    /// 还有没有种子可取。为假即「没有更多了」。
    #[must_use]
    pub fn has_more(&self) -> bool {
        !self.seeds.is_empty()
    }
}

#[cfg(test)]
// 测试里 expect 是对的：前提不成立时就该崩掉并指出原因。
#[allow(clippy::expect_used)]
mod tests {
    use super::RelatedChain;
    use crate::video_feed::{FeedOwner, FeedStat, FeedVideoItem};

    fn item(bvid: Option<&str>, aid: Option<i64>) -> FeedVideoItem {
        FeedVideoItem {
            aid,
            cid: None,
            bvid: bvid.map(str::to_owned),
            videos: None,
            tid: None,
            tname: None,
            copyright: None,
            cover: None,
            title: None,
            pubdate: None,
            ctime: None,
            desc: None,
            state: None,
            duration: None,
            owner: FeedOwner {
                mid: None,
                name: None,
                face: None,
            },
            stat: FeedStat {
                view: None,
                like: None,
                danmaku: None,
                reply: None,
                favorite: None,
                coin: None,
                share: None,
                now_rank: None,
                his_rank: None,
                dislike: None,
                vt: None,
                vv: None,
            },
            dimension: None,
            first_frame: None,
            pub_location: None,
            redirect_url: None,
            progress: None,
            badge_kind: None,
            pgc_label: None,
        }
    }

    fn bvids(items: &[FeedVideoItem]) -> Vec<&str> {
        items.iter().filter_map(|i| i.bvid.as_deref()).collect()
    }

    #[test]
    fn drops_the_current_video_and_repeats() {
        let mut chain = RelatedChain::new("BV0");
        let first = chain.accept(vec![
            item(Some("BV0"), None),
            item(Some("BV1"), None),
            item(Some("BV2"), None),
            item(Some("BV1"), None),
        ]);
        assert_eq!(bvids(&first), ["BV1", "BV2"]);
        let second = chain.accept(vec![item(Some("BV2"), None), item(Some("BV3"), None)]);
        assert_eq!(bvids(&second), ["BV3"], "后来的批次也和前面的去重");
    }

    #[test]
    fn seeds_follow_the_order_items_were_shown() {
        let mut chain = RelatedChain::new("BV0");
        chain.accept(vec![item(Some("BV1"), None), item(Some("BV2"), None)]);
        chain.accept(vec![item(Some("BV3"), None)]);
        assert_eq!(chain.next_seed().as_deref(), Some("BV1"));
        assert_eq!(chain.next_seed().as_deref(), Some("BV2"));
        assert_eq!(chain.next_seed().as_deref(), Some("BV3"));
        assert!(!chain.has_more());
        assert_eq!(chain.next_seed(), None);
    }

    #[test]
    fn a_failed_seed_goes_back_to_the_front() {
        let mut chain = RelatedChain::new("BV0");
        chain.accept(vec![item(Some("BV1"), None), item(Some("BV2"), None)]);
        let seed = chain.next_seed().expect("有种子");
        chain.requeue(seed);
        assert_eq!(chain.next_seed().as_deref(), Some("BV1"));
    }

    #[test]
    fn pgc_items_are_shown_but_never_seeds() {
        let mut chain = RelatedChain::new("BV0");
        let mut pgc = item(Some("BV9"), None);
        pgc.redirect_url = Some("https://www.bilibili.com/bangumi/play/ep1".into());
        let fresh = chain.accept(vec![pgc]);
        assert_eq!(fresh.len(), 1);
        assert!(!chain.has_more());
    }

    #[test]
    fn falls_back_to_aid_and_keeps_unidentifiable_items() {
        let mut chain = RelatedChain::new("");
        let fresh = chain.accept(vec![
            item(None, Some(7)),
            item(None, Some(7)),
            item(None, None),
            item(None, None),
        ]);
        assert_eq!(fresh.len(), 3, "aid 相同的去掉，认不出的两条都留");
    }
}
