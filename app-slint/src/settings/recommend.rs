//! 推荐流设置（#616，对应基线 `v0.1.0:lib/pages/setting/models/recommend_settings.dart`）。
//!
//! 改了之后在哪里生效：「已关注 UP 豁免」与「刷新成功后追加旧内容」
//! 在 `feeds.rs` 每次请求 / 刷新时读；过滤阈值与关键词经
//! `blacklist::feed_filter_settings`（`Settings::feed_filter`）进首页推荐、热门、
//! 分区与详情页相关视频的取数。都是下一次请求生效，同基线（基线改的是
//! `RecommendFilter` 的静态字段，同样只影响之后的请求）。

use super::item::{Item, Kind};

pub fn items() -> Vec<Item> {
    vec![
        Item::new(
            "刷新后追加上一批推荐",
            Kind::Switch {
                key: "enableSaveLastData",
                split: None,
            },
        )
        .subtitle("兼容旧行为：刷新成功后，新内容排在前，上一批的一部分接在后")
        .advanced(),
        Item::new(
            "点赞率",
            Kind::CustomInt {
                key: "minLikeRatioForRecommend",
                presets: &[0, 1, 2, 3, 4],
                suffix: "%",
                filter: true,
                scope: "Web推荐、热门、分区",
            },
        ),
        Item::new(
            "标题关键词过滤",
            Kind::Text {
                key: "banWordForRecommend",
                hint: "",
                scope: "推荐、热门、分区、相关视频",
            },
        ),
        Item::new(
            "分区关键词过滤",
            Kind::Text {
                key: "banWordForZone",
                hint: "",
                scope: "App推荐、热门、分区",
            },
        ),
        Item::new(
            "视频时长",
            Kind::CustomInt {
                key: "minDurationForRcmd",
                presets: &[0, 30, 60, 90, 120],
                suffix: "s",
                filter: true,
                scope: "推荐、相关视频",
            },
        ),
        Item::new(
            "播放量",
            Kind::CustomInt {
                key: "minPlayForRcmd",
                presets: &[0, 50, 100, 500, 1000],
                suffix: "",
                filter: true,
                scope: "推荐、热门、分区、相关视频",
            },
        ),
        Item::new(
            "已关注UP豁免推荐过滤",
            Kind::Switch {
                key: "exemptFilterForFollowed",
                split: None,
            },
        )
        .subtitle("推荐中已关注用户发布的内容不会被过滤"),
        Item::new(
            "过滤器也应用于详情页相关视频",
            Kind::Switch {
                key: "applyFilterToRelatedVideos",
                split: None,
            },
        )
        .subtitle("其它（如热门视频、搜索等）均不受过滤器影响，无法豁免相关视频中的已关注UP"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn items_follow_baseline_order() {
        let titles: Vec<String> = items().iter().map(Item::display_title).collect();
        assert_eq!(
            titles,
            [
                "刷新后追加上一批推荐",
                "点赞率过滤",
                "标题关键词过滤",
                "分区关键词过滤",
                "视频时长过滤",
                "播放量过滤",
                "已关注UP豁免推荐过滤",
                "过滤器也应用于详情页相关视频",
            ]
        );
    }
}
