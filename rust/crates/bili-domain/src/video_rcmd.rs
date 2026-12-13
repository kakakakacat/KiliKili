//! 首页推荐（#336）：三种来源归一后的条目，以及保留判定。
//!
//! 基线 `VideoHttp.rcmdVideoList`（Web 端 / 桌面端）与 `rcmdVideoListApp`
//! （App 端）各有一个模型（`RcmdVideoItemModel` / `RcmdVideoItemAppModel`），
//! 共享基类 `BaseRcmdVideoItemModel`。这里只有一个 [`RcmdItem`]，字段取两者的
//! 并集；某个来源没有的字段为 `None`。
//!
//! ## 过滤分两步，与基线一致
//!
//! 1. **来源自己的硬过滤**（解析时在 `bili-api` 做）：Web 端只留 `goto == "av"`；
//!    App 端去掉广告（`card_goto` 为 `ad_av` / `ad_web_s`、带 `ad_info`）和
//!    `can_play != 1`。这些条目连实体都不建——基线就是在 `fromJson` 之前
//!    `continue` 掉的。
//! 2. **用户设置的过滤**（[`RcmdItem::kept_by`]）：拉黑、分区屏蔽词（只有
//!    App 端有分区名）、`filterAll`（时长 / 播放 / 点赞率 / 标题），以及
//!    「已关注的 UP 主豁免」。

use serde::Serialize;

use crate::video_feed::FeedFilter;

/// 推荐来源（基线 `RcmdSource`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RcmdSource {
    /// App 端 `/x/v2/feed/index`。
    App,
    /// Web 端 `/x/web-interface/wbi/index/top/feed/rcmd`。
    Web,
    /// 同一个 Web 接口，参数换成官方 Windows 客户端那一组。
    Desktop,
}

/// 首屏把轮播条目放在列表前缀，方便复用封面缓存。后续分页和保留的旧格子
/// 都要避开这个前缀，不能只在首屏去重。
pub const BANNER_LIMIT: usize = 5;

/// 每轮每路选一条可打开且未出现的视频。某一路缺失或重复时由其余来源补足。
#[must_use]
pub fn banner<'a>(
    app: &'a [RcmdItem],
    web: &'a [RcmdItem],
    desktop: &'a [RcmdItem],
) -> Vec<&'a RcmdItem> {
    let mut streams = [app.iter(), web.iter(), desktop.iter()];
    let mut seen = std::collections::HashSet::new();
    let mut result = Vec::new();
    loop {
        let before = result.len();
        for stream in &mut streams {
            if let Some(item) = stream.find(|i| i.video_bvid().is_some_and(|id| seen.insert(id))) {
                result.push(item);
                if result.len() == BANNER_LIMIT {
                    return result;
                }
            }
        }
        if result.len() == before {
            return result;
        }
    }
}

/// 只排除轮播中的稿件，格子之间仍按 Web 原顺序展示。
pub fn grid_allows<'a>(banner_ids: impl Iterator<Item = &'a str>, bvid: &str) -> bool {
    !banner_ids.into_iter().any(|id| id == bvid)
}

/// 一条推荐。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RcmdItem {
    pub aid: Option<i64>,
    pub bvid: Option<String>,
    pub cid: Option<i64>,
    /// `av` / `bangumi` / …。Web 端解析时已只留 `av`。
    pub goto: Option<String>,
    pub uri: Option<String>,
    pub cover: Option<String>,
    pub title: Option<String>,
    /// 秒。基线缺省为 0（App 端 `player_args.duration ?? 0`），这里同样给 0
    /// 而不是 `None`：列表控件按 `> 0` 决定显不显示时长。
    pub duration: i64,
    /// 只有 Web 端有。
    pub pubdate: Option<i64>,
    pub owner_mid: Option<i64>,
    pub owner_name: Option<String>,
    /// 只有 Web 端有。
    pub owner_face: Option<String>,
    pub view: Option<i64>,
    pub like: Option<i64>,
    pub danmaku: Option<i64>,
    /// 推荐理由（「31万点赞」「已关注」之外的那些）。App 端的「竖屏」、
    /// 以及被判成「已关注」的那两种，已按基线清掉。
    pub rcmd_reason: Option<String>,
    pub is_followed: bool,
    /// App 端：`param`（稿件 id 的字符串形态，基线 `int.parse`）。
    pub param: Option<i64>,
    /// App 端番剧卡的右下角文字（`goto == "bangumi"` 时的 `cover_right_text`）。
    pub pgc_badge: Option<String>,
    /// App 端：分区名。只用于分区屏蔽词，不显示。
    pub tname: Option<String>,
    pub desc: Option<String>,
    pub talk_back: Option<String>,
    pub card_type: Option<String>,
    /// App 端「不感兴趣」的两组理由（`three_point_v2`）。没有那一项时为 `None`，
    /// 与空列表区分——基线的菜单据此决定显不显示那一栏。
    pub dislike_reasons: Option<Vec<RcmdReason>>,
    pub feedbacks: Option<Vec<RcmdReason>>,
}

/// 「不感兴趣 / 反馈」里的一条理由。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RcmdReason {
    pub id: Option<i64>,
    pub name: Option<String>,
    pub toast: Option<String>,
}

impl RcmdItem {
    /// 点这张卡要打开的普通视频（UGC 详情页）的 BV 号；不是普通视频时为
    /// `None`。基线 `VideoCardV.onPushDetail`：只有 `goto == "av"` 进视频页，
    /// `bangumi` 进番剧页、`picture` 走动态的 uri，其余按 uri 路由——那些页面
    /// 各属别的模块，宿主先不响应。
    #[must_use]
    pub fn video_bvid(&self) -> Option<&str> {
        if self.goto.as_deref() == Some("av") {
            self.bvid.as_deref().filter(|b| !b.is_empty())
        } else {
            None
        }
    }

    /// 按用户设置判定是否保留。基线：拉黑 / 分区（在 `_filter*Rcmd` 里）+
    /// `RecommendFilter.filterWithExempt`。
    #[must_use]
    pub fn kept_by(&self, filter: &FeedFilter, exempt_followed: bool) -> bool {
        if filter.blocks_mid(self.owner_mid) || filter.matches_zone_name(self.tname.as_deref()) {
            return false;
        }
        // filterWithExempt：已关注且开了豁免，`filterAll` 整个跳过。
        if self.is_followed && exempt_followed {
            return true;
        }
        let duration = Some(self.duration);
        !(filter.matches_duration_secs(duration)
            || filter.matches_like_ratio_of(self.view, self.like)
            || filter.matches_title_text(self.title.as_deref()))
    }
}

/// 一次刷新最多请求几次（基线 `RcmdController._maxRequests`）。
///
/// 「攒够一屏」：App 端每次只给十来条，大屏一屏放不下，于是刷新时连续请求、
/// 攒够 `min_count` 再一起换上。上限防的是服务端持续给很少、或大半被过滤时
/// 刷请求。
pub const MAX_REQUESTS_PER_REFRESH: u32 = 4;

/// 「保留上次数据」：新卡在前，旧卡接在后面；旧列表已超过 200 条时只留
/// 前 50 条（基线 `RcmdController._appendLastData`）。返回旧列表要留几条。
#[must_use]
pub const fn keep_last_count(previous_len: usize) -> usize {
    if previous_len > 200 { 50 } else { previous_len }
}

/// App 端封面角上的计数是写好的字（「37.8万」「-」），基线
/// `NumUtils.parseNum` 把它还原成数字：取第一段 `[\d.]+`，后面跟「千 / 万 /
/// 亿」就乘上去，向零截断；`"-"` 与解析失败都是 0。
///
/// 推荐理由里的「1万点赞」也走这条（基线从里面抠点赞数）。
#[must_use]
pub fn parse_count_text(text: &str) -> i64 {
    if text == "-" {
        return 0;
    }
    let bytes = text.as_bytes();
    let Some(start) = bytes.iter().position(|b| b.is_ascii_digit() || *b == b'.') else {
        return 0;
    };
    let end = bytes[start..]
        .iter()
        .position(|b| !(b.is_ascii_digit() || *b == b'.'))
        .map_or(bytes.len(), |n| start + n);
    // 基线的 double.parse 认不了「1.2.3」或单独的「.」，那时基线进 catch 返回 0。
    let Ok(number) = text[start..end].parse::<f64>() else {
        return 0;
    };
    let unit = match text[end..].chars().next() {
        Some('千') => 1_000.0,
        Some('万') => 10_000.0,
        Some('亿') => 100_000_000.0,
        _ => 1.0,
    };
    #[allow(clippy::cast_possible_truncation)] // 与基线的 toInt() 一样向零截断
    let n = (number * unit) as i64;
    n
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::video_feed::FeedFilterSettings;

    #[test]
    fn only_av_cards_open_the_video_page() {
        assert_eq!(item().video_bvid(), Some("BV1Fixture01"));
        let bangumi = RcmdItem {
            goto: Some("bangumi".to_owned()),
            ..item()
        };
        assert_eq!(bangumi.video_bvid(), None);
        let empty = RcmdItem {
            bvid: Some(String::new()),
            ..item()
        };
        assert_eq!(empty.video_bvid(), None);
    }

    #[test]
    fn banner_interleaves_unique_videos_and_handles_missing_sources() {
        let videos = |ids: &str| {
            ids.chars()
                .map(|id| RcmdItem {
                    bvid: Some(id.to_string()),
                    ..item()
                })
                .collect::<Vec<_>>()
        };
        let app = videos("adc");
        let web = videos("abdefg");
        let desktop = videos("cff");
        let ids = |items: Vec<&RcmdItem>| {
            items
                .into_iter()
                .filter_map(RcmdItem::video_bvid)
                .collect::<String>()
        };
        assert_eq!(ids(banner(&app, &web, &desktop)), "abcde");
        assert_eq!(ids(banner(&[], &web, &[])), "abdef");
        let invalid = RcmdItem {
            goto: None,
            ..item()
        };
        assert_eq!(ids(banner(&[invalid], &[], &desktop)), "cf");
        assert!(banner(&[], &[], &[]).is_empty());
        assert!(!grid_allows(["a", "b"].into_iter(), "b"));
        assert!(grid_allows(["a", "b"].into_iter(), "c"));
    }

    fn item() -> RcmdItem {
        RcmdItem {
            aid: Some(1),
            bvid: Some("BV1Fixture01".to_owned()),
            cid: Some(2),
            goto: Some("av".to_owned()),
            uri: None,
            cover: None,
            title: Some("普通标题".to_owned()),
            duration: 30,
            pubdate: None,
            owner_mid: Some(7),
            owner_name: Some("UP".to_owned()),
            owner_face: None,
            view: Some(100),
            like: Some(1),
            danmaku: Some(0),
            rcmd_reason: None,
            is_followed: false,
            param: None,
            pgc_badge: None,
            tname: Some("鬼畜调教".to_owned()),
            desc: None,
            talk_back: None,
            card_type: None,
            dislike_reasons: None,
            feedbacks: None,
        }
    }

    fn filter(s: FeedFilterSettings) -> FeedFilter {
        FeedFilter::compile(&s).expect("规则可编译")
    }

    #[test]
    fn default_settings_keep_everything() {
        assert!(item().kept_by(&filter(FeedFilterSettings::default()), false));
    }

    #[test]
    fn blocked_and_zone_are_not_exempt_even_when_followed() {
        let mut followed = item();
        followed.is_followed = true;
        let f = filter(FeedFilterSettings {
            blocked_mids: vec![7],
            ..Default::default()
        });
        assert!(!followed.kept_by(&f, true));
        let f = filter(FeedFilterSettings {
            ban_word_zone: "鬼畜".to_owned(),
            ..Default::default()
        });
        assert!(!followed.kept_by(&f, true));
    }

    #[test]
    fn followed_ups_skip_filter_all_only_when_exempt() {
        let mut followed = item();
        followed.is_followed = true;
        let f = filter(FeedFilterSettings {
            min_duration: 60,
            ..Default::default()
        });
        assert!(!item().kept_by(&f, true));
        assert!(followed.kept_by(&f, true));
        assert!(!followed.kept_by(&f, false));
    }

    #[test]
    fn zero_duration_is_not_filtered_by_min_duration() {
        let mut i = item();
        i.duration = 0;
        let f = filter(FeedFilterSettings {
            min_duration: 60,
            ..Default::default()
        });
        assert!(i.kept_by(&f, false));
    }

    #[test]
    fn keep_last_count_matches_the_baseline() {
        assert_eq!(keep_last_count(0), 0);
        assert_eq!(keep_last_count(200), 200);
        assert_eq!(keep_last_count(201), 50);
    }

    #[test]
    fn count_text_parses_like_num_utils() {
        assert_eq!(parse_count_text("37.8万"), 378_000);
        assert_eq!(parse_count_text("1162"), 1162);
        assert_eq!(parse_count_text("-"), 0);
        assert_eq!(parse_count_text("1万点赞"), 10_000);
        assert_eq!(parse_count_text("1.5亿"), 150_000_000);
        assert_eq!(parse_count_text("2千"), 2000);
        assert_eq!(parse_count_text("竖屏"), 0);
        assert_eq!(parse_count_text(""), 0);
        assert_eq!(parse_count_text("1.2.3万"), 0);
    }
}
