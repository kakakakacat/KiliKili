//! 推荐流设置（#616，对应基线 `v0.1.0:lib/pages/setting/models/recommend_settings.dart`）。
//!
//! 改了之后在哪里生效：首页推荐的来源、「已关注 UP 豁免」与「保留上次内容」
//! 在 `feeds.rs` 每次请求 / 刷新时读；过滤阈值与关键词经
//! `blacklist::feed_filter_settings`（`Settings::feed_filter`）进首页推荐、热门、
//! 分区与详情页相关视频的取数。都是下一次请求生效，同基线（基线改的是
//! `RecommendFilter` 的静态字段，同样只影响之后的请求）。

use bili_domain::settings::{SettingValue, Settings};
use bili_domain::video_rcmd::RcmdSource;

use super::item::{Item, Kind};
use super::{toast, with_state};

const KEY_SOURCE: &str = "rcmdSource";
/// 旧版本只有 App / Web 二选一时的键，换来源时同步写（基线
/// `_switchRcmdSource`：保证降级后语义一致）。
const KEY_APP_RCMD: &str = "appRcmd";

/// 推荐来源的选项（基线 `RcmdSource` 的下标与 `label`）。桌面端那一项的说明
/// 在基线是选项的副标题，这里的单选行只有一行字，接在名字后面换行显示。
const SOURCES: [(i64, &str); 3] = [
    (0, "App 端"),
    (1, "Web 端"),
    (
        2,
        "桌面端 / PC\n沿用公开的网页推荐接口，按哔哩哔哩官方 Windows 客户端首页实际发送的参数组合请求，不涉及私有接口与设备指纹",
    ),
];

fn source_index(s: &Settings) -> i64 {
    match s.rcmd_source() {
        RcmdSource::App => 0,
        RcmdSource::Web => 1,
        RcmdSource::Desktop => 2,
    }
}

fn source_label(s: &Settings) -> String {
    let i = source_index(s);
    SOURCES
        .iter()
        .find(|c| c.0 == i)
        .and_then(|c| c.1.split('\n').next())
        .unwrap_or_default()
        .to_owned()
}

/// 选了推荐来源之后（基线 `_switchRcmdSource`）：同步旧键、提示、首页推荐按新
/// 来源重取。
fn source_changed() {
    let Some(store) = with_state(|s| s.store.clone()) else {
        return;
    };
    let settings = store.settings();
    let app = settings.int(KEY_SOURCE) == 0;
    store.set_setting(KEY_APP_RCMD, SettingValue::Bool(app));
    toast(&format!("已切换为{}", source_label(&store.settings())));
    crate::feeds::reload_rcmd();
}

pub fn items() -> Vec<Item> {
    vec![
        Item::new(
            "首页推荐来源",
            Kind::Select {
                key: KEY_SOURCE,
                dialog_title: "首页推荐来源",
                choices: &SOURCES,
                read: Some(source_index),
            },
        )
        .subtitle_with(source_label)
        .on_change(source_changed),
        Item::new(
            "保留首页推荐刷新",
            Kind::Switch {
                key: "enableSaveLastData",
                split: None,
            },
        )
        .subtitle("下拉刷新时保留上次内容"),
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
    use bili_domain::settings::HostPlatform;

    #[test]
    fn source_falls_back_to_app_rcmd_and_labels_first_line() {
        let mut s = Settings::new(HostPlatform::current());
        assert_eq!(source_index(&s), 0);
        assert_eq!(source_label(&s), "App 端");
        s.set(KEY_APP_RCMD, false).ok();
        assert_eq!(source_index(&s), 1);
        s.set(KEY_SOURCE, 2_i64).ok();
        assert_eq!(source_label(&s), "桌面端 / PC");
    }

    #[test]
    fn items_follow_baseline_order() {
        let titles: Vec<String> = items().iter().map(Item::display_title).collect();
        assert_eq!(
            titles,
            [
                "首页推荐来源",
                "保留首页推荐刷新",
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
