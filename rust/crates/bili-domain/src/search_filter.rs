//! 搜索结果的筛选项（issue #363）。
//!
//! 基线是 Dart 的三份枚举（迁移前的 `lib/models/common/search/`
//! `video_search_type.dart` / `user_search_type.dart` /
//! `article_search_type.dart`）与 `SearchVideoController` 里的发布时间
//! 区间计算。每个选项的名称与它要发给服务端的参数值一一对应，是「协议
//! 没规定、但两个宿主必须一致」的查表（AGENTS.md §2），所以放在这里，
//! Flutter 与 Slint 都读这一份。做法同 [`crate::rank_zone`]。
//!
//! 名称随表一起放，理由与分区表相同：拆开就得在两个宿主里各维护一份
//! 「第 n 个选项叫什么」。
//!
//! ## 刻意没搬的
//!
//! Dart 端的 `SearchType` 仍供 Flutter 的 GetX tag 和 referer 使用；#364
//! 将 Slint 七个标签的顺序与协议名定在本模块的 `SEARCH_TABS`。Flutter 原页
//! 只有六个标签（视频通过综合筛选进入），Slint 按 #364 明确要求单列视频。

/// 搜索结果页标签。下标、文案与服务端的 search_type 在这里成组维护。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchTab {
    pub label: &'static str,
    pub search_type: &'static str,
}

pub const SEARCH_TABS: [SearchTab; 7] = [
    SearchTab {
        label: "综合",
        search_type: "all",
    },
    SearchTab {
        label: "视频",
        search_type: "video",
    },
    SearchTab {
        label: "番剧",
        search_type: "media_bangumi",
    },
    SearchTab {
        label: "直播",
        search_type: "live_room",
    },
    SearchTab {
        label: "用户",
        search_type: "bili_user",
    },
    SearchTab {
        label: "专栏",
        search_type: "article",
    },
    SearchTab {
        label: "影视",
        search_type: "media_ft",
    },
];

/// 一个只带 `order` 参数的排序项（视频与专栏的排序）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrderOption {
    pub label: &'static str,
    /// 原样作为 `order` 查询参数发出。空串表示服务端默认排序。
    pub order: &'static str,
}

/// 视频结果的排序（基线 `ArchiveFilterType`）。
///
/// 「默认排序」发空串而不是 `totalrank`：基线的点击回调写的是
/// `order = e == .totalrank ? '' : e.name`。专栏的「综合排序」则真的发
/// `totalrank`（见 [`ARTICLE_ORDERS`]），两者不能合并成一张表。
pub const VIDEO_ORDERS: [OrderOption; 6] = [
    OrderOption {
        label: "默认排序",
        order: "",
    },
    OrderOption {
        label: "播放多",
        order: "click",
    },
    OrderOption {
        label: "新发布",
        order: "pubdate",
    },
    OrderOption {
        label: "弹幕多",
        order: "dm",
    },
    OrderOption {
        label: "收藏多",
        order: "stow",
    },
    OrderOption {
        label: "评论多",
        order: "scores",
    },
];

/// 视频时长档位（基线 `VideoDurationType`）。`duration` 参数就是档位的
/// 下标，所以表的**顺序本身就是协议**，不能调。
pub const VIDEO_DURATIONS: [&str; 5] =
    ["全部时长", "0-10分钟", "10-30分钟", "30-60分钟", "60分钟+"];

/// 视频内容分区的一行（基线 `VideoZoneType`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoZone {
    pub label: &'static str,
    /// `tids` 参数；「全部」不带这个参数。
    pub tids: Option<i32>,
}

const fn zone(label: &'static str, tids: i32) -> VideoZone {
    VideoZone {
        label,
        tids: Some(tids),
    }
}

/// 视频内容分区，顺序即界面上的顺序。
///
/// 这里的 `tids` 是搜索接口的老分区号，与首页分区排行榜的 `rid`
/// （[`crate::rank_zone`]，1000 起的新分区号）不是同一套编号。
pub const VIDEO_ZONES: [VideoZone; 22] = [
    VideoZone {
        label: "全部",
        tids: None,
    },
    zone("动画", 1),
    zone("番剧", 13),
    zone("国创", 167),
    zone("音乐", 3),
    zone("舞蹈", 129),
    zone("游戏", 4),
    zone("知识", 36),
    zone("科技", 188),
    zone("运动", 234),
    zone("汽车", 223),
    zone("生活", 160),
    zone("美食", 221),
    zone("动物", 217),
    zone("鬼畜", 119),
    zone("时尚", 115),
    zone("资讯", 202),
    zone("娱乐", 5),
    zone("影视", 181),
    zone("记录", 177),
    zone("电影", 23),
    zone("电视", 11),
];

/// 发布时间的预设档位（基线 `VideoPubTimeType`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PubTimePreset {
    pub label: &'static str,
    /// 起始日比今天早几天；`None` 为「不限」，不带时间参数。
    ///
    /// 「最近一周」是 6 而不是 7：区间两端都含当天，6 天前到今天正好 7 个
    /// 自然日。半年同理是 179。基线就是这么算的。
    pub days_back: Option<i32>,
}

/// 发布时间的预设档位，顺序即界面上的顺序。
pub const VIDEO_PUB_TIMES: [PubTimePreset; 4] = [
    PubTimePreset {
        label: "不限",
        days_back: None,
    },
    PubTimePreset {
        label: "最近一天",
        days_back: Some(0),
    },
    PubTimePreset {
        label: "最近一周",
        days_back: Some(6),
    },
    PubTimePreset {
        label: "最近半年",
        days_back: Some(179),
    },
];

/// 用户结果的排序（基线 `UserOrderType`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UserOrder {
    pub label: &'static str,
    /// `order` 参数，空串为默认排序。
    pub order: &'static str,
    /// `order_sort` 参数：0 由高到低，1 由低到高。
    pub order_sort: i32,
}

/// 用户结果的排序，顺序即界面上的顺序。
pub const USER_ORDERS: [UserOrder; 5] = [
    UserOrder {
        label: "默认排序",
        order: "",
        order_sort: 0,
    },
    UserOrder {
        label: "粉丝数由高到低",
        order: "fans",
        order_sort: 0,
    },
    UserOrder {
        label: "粉丝数由低到高",
        order: "fans",
        order_sort: 1,
    },
    UserOrder {
        label: "Lv等级由高到低",
        order: "level",
        order_sort: 0,
    },
    UserOrder {
        label: "Lv等级由低到高",
        order: "level",
        order_sort: 1,
    },
];

/// 用户分类（基线 `UserType`）。`user_type` 参数就是下标，顺序即协议。
pub const USER_TYPES: [&str; 4] = ["全部用户", "UP主", "普通用户", "认证用户"];

/// 专栏结果的排序（基线 `ArticleOrderType`，`order` 即枚举名）。
pub const ARTICLE_ORDERS: [OrderOption; 5] = [
    OrderOption {
        label: "综合排序",
        order: "totalrank",
    },
    OrderOption {
        label: "最新发布",
        order: "pubdate",
    },
    OrderOption {
        label: "最多点击",
        order: "click",
    },
    OrderOption {
        label: "最多喜欢",
        order: "attention",
    },
    OrderOption {
        label: "最多评论",
        order: "scores",
    },
];

/// 专栏分区的一行（基线 `ArticleZoneType`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArticleZone {
    pub label: &'static str,
    /// `category_id` 参数；「全部分区」是 0，照样发出。
    pub category_id: i32,
}

/// 专栏分区，顺序即界面上的顺序（不按 id 排：游戏 1 排在动画 2 之后）。
pub const ARTICLE_ZONES: [ArticleZone; 9] = [
    ArticleZone {
        label: "全部分区",
        category_id: 0,
    },
    ArticleZone {
        label: "动画",
        category_id: 2,
    },
    ArticleZone {
        label: "游戏",
        category_id: 1,
    },
    ArticleZone {
        label: "影视",
        category_id: 28,
    },
    ArticleZone {
        label: "生活",
        category_id: 3,
    },
    ArticleZone {
        label: "兴趣",
        category_id: 29,
    },
    ArticleZone {
        label: "轻小说",
        category_id: 16,
    },
    ArticleZone {
        label: "科技",
        category_id: 17,
    },
    ArticleZone {
        label: "笔记",
        category_id: 41,
    },
];

// ---------------------------------------------------------------------------
// 发布时间区间
// ---------------------------------------------------------------------------

/// 发布时间区间，Unix 秒，两端都含：`begin` 是起始日 00:00:00，`end` 是
/// 结束日 23:59:59（都按宿主的本地时区）。直接作为 `pubtime_begin_s` /
/// `pubtime_end_s` 发出。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PubTimeRange {
    pub begin: i64,
    pub end: i64,
}

const DAY: i64 = 86_400;

/// 自定义日期最早能选到哪天：2009-06-26，B 站上线日。基线写在日期选择器
/// 的 `firstDate` 上。返回该日本地 00:00:00 的 Unix 秒。
#[must_use]
pub const fn pub_date_min(utc_offset_secs: i32) -> i64 {
    days_from_civil(2009, 6, 26) * DAY - utc_offset_secs as i64
}

/// `now`（Unix 秒）在本地时区落在哪一天，以 1970-01-01 起的天数计。
const fn local_day(now: i64, utc_offset_secs: i32) -> i64 {
    (now + utc_offset_secs as i64).div_euclid(DAY)
}

const fn range_of_days(begin_day: i64, end_day: i64, utc_offset_secs: i32) -> PubTimeRange {
    let off = utc_offset_secs as i64;
    PubTimeRange {
        begin: begin_day * DAY - off,
        end: end_day * DAY + DAY - 1 - off,
    }
}

/// 预设档位的区间：`days_back` 天前的 00:00:00 到今天 23:59:59。
///
/// 时区只取一个偏移量，所以在有夏令时的时区里，起始日若在另一侧，会与
/// 基线（Dart 按日期各自换算）差一小时。主要用户所在的东八区没有夏令时；
/// 而为这一小时把完整的时区库拉进领域层不划算。
#[must_use]
pub const fn pub_time_preset_range(days_back: i32, now: i64, utc_offset_secs: i32) -> PubTimeRange {
    let today = local_day(now, utc_offset_secs);
    range_of_days(today - days_back as i64, today, utc_offset_secs)
}

/// 自定义区间：`begin` 所在日的 00:00:00 到 `end` 所在日的 23:59:59。
/// 两个参数可以是对应日期里的任意时刻（日期选择器给的通常是 0 点）。
#[must_use]
pub const fn pub_time_custom_range(begin: i64, end: i64, utc_offset_secs: i32) -> PubTimeRange {
    range_of_days(
        local_day(begin, utc_offset_secs),
        local_day(end, utc_offset_secs),
        utc_offset_secs,
    )
}

/// 自定义区间的初始值：本月 1 日到今天。基线在 `SearchVideoController.onInit`
/// 里这么初始化两个日期选择器；它只是选择器的初值，选之前不生效。
#[must_use]
pub const fn pub_time_custom_default(now: i64, utc_offset_secs: i32) -> PubTimeRange {
    let today = local_day(now, utc_offset_secs);
    let (y, m, _) = civil_from_days(today);
    range_of_days(days_from_civil(y, m, 1), today, utc_offset_secs)
}

// Howard Hinnant 的 days_from_civil / civil_from_days（公历，任意年份）。
// 只为上面「本月 1 日」与「2009-06-26」两处要用，不值得引入日期库。

pub(crate) const fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

const fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 东八区。
    const CST: i32 = 8 * 3600;

    /// 2026-11-29 15:30:00 +08:00。
    const NOW: i64 = 1_795_937_400;

    #[test]
    fn civil_round_trips() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2000, 3, 1), 11_017);
        for d in [-800_000, -1, 0, 59, 60, 11_016, 20_000, 2_000_000] {
            let (y, m, dd) = civil_from_days(d);
            assert_eq!(days_from_civil(y, m, dd), d, "{d}");
        }
        assert_eq!(civil_from_days(local_day(NOW, CST)), (2026, 11, 29));
    }

    #[test]
    fn preset_ranges_match_the_dart_baseline() {
        // 2026-11-29 23:59:59 +08:00
        let end = 1_795_967_999;
        let day = pub_time_preset_range(0, NOW, CST);
        assert_eq!(
            day,
            PubTimeRange {
                begin: 1_795_881_600,
                end
            }
        );
        // 6 天前：2026-11-23 00:00:00 +08:00
        assert_eq!(pub_time_preset_range(6, NOW, CST).begin, 1_795_363_200);
        // 179 天前跨了月：2026-06-03 00:00:00 +08:00
        let half = pub_time_preset_range(179, NOW, CST);
        assert_eq!(
            civil_from_days((half.begin + i64::from(CST)) / DAY),
            (2026, 6, 3)
        );
        assert_eq!(half.end, end);
    }

    #[test]
    fn local_day_follows_the_offset_not_utc() {
        // 2026-11-29 00:30 +08:00 在 UTC 还是 11-28。
        let early = 1_795_883_400;
        assert_eq!(civil_from_days(local_day(early, CST)), (2026, 11, 29));
        assert_eq!(civil_from_days(local_day(early, 0)), (2026, 11, 28));
        // 西半球（负偏移）也按本地日算。
        let r = pub_time_preset_range(0, early, -5 * 3600);
        assert_eq!(r.end - r.begin, DAY - 1);
    }

    #[test]
    fn custom_range_snaps_to_whole_days() {
        let r = pub_time_custom_range(NOW - 3 * DAY, NOW, CST);
        assert_eq!(r.begin, 1_795_881_600 - 3 * DAY);
        assert_eq!(r.end, 1_795_967_999);
    }

    #[test]
    fn custom_default_starts_on_the_first_of_the_month() {
        let r = pub_time_custom_default(NOW, CST);
        assert_eq!(
            civil_from_days((r.begin + i64::from(CST)) / DAY),
            (2026, 11, 1)
        );
        assert_eq!(r.end, 1_795_967_999);
        // 1 月 1 日不能退到上一年。
        let jan1 = days_from_civil(2027, 1, 1) * DAY - i64::from(CST) + 3600;
        let r = pub_time_custom_default(jan1, CST);
        assert_eq!(
            civil_from_days((r.begin + i64::from(CST)) / DAY),
            (2027, 1, 1)
        );
    }

    #[test]
    fn pub_date_min_is_the_launch_day() {
        // 2009-06-26 00:00:00 +08:00
        assert_eq!(pub_date_min(CST), 1_245_945_600);
    }

    #[test]
    fn tables_match_the_dart_baseline() {
        // 逐项对照迁移前的三份 `*_search_type.dart`。
        let orders = |t: &[OrderOption]| t.iter().map(|o| (o.label, o.order)).collect::<Vec<_>>();
        assert_eq!(
            orders(&VIDEO_ORDERS),
            [
                ("默认排序", ""),
                ("播放多", "click"),
                ("新发布", "pubdate"),
                ("弹幕多", "dm"),
                ("收藏多", "stow"),
                ("评论多", "scores"),
            ]
        );
        assert_eq!(
            orders(&ARTICLE_ORDERS),
            [
                ("综合排序", "totalrank"),
                ("最新发布", "pubdate"),
                ("最多点击", "click"),
                ("最多喜欢", "attention"),
                ("最多评论", "scores"),
            ]
        );
        let zones: Vec<_> = VIDEO_ZONES.iter().map(|z| (z.label, z.tids)).collect();
        assert_eq!(zones[0], ("全部", None));
        assert_eq!(zones[2], ("番剧", Some(13)));
        assert_eq!(zones[21], ("电视", Some(11)));
        let users: Vec<_> = USER_ORDERS
            .iter()
            .map(|o| (o.order, o.order_sort))
            .collect();
        assert_eq!(
            users,
            [
                ("", 0),
                ("fans", 0),
                ("fans", 1),
                ("level", 0),
                ("level", 1)
            ]
        );
        let articles: Vec<_> = ARTICLE_ZONES.iter().map(|z| z.category_id).collect();
        assert_eq!(articles, [0, 2, 1, 28, 3, 29, 16, 17, 41]);
        let pubs: Vec<_> = VIDEO_PUB_TIMES.iter().map(|p| p.days_back).collect();
        assert_eq!(pubs, [None, Some(0), Some(6), Some(179)]);
    }

    #[test]
    fn labels_are_unique_within_each_table() {
        fn uniq(labels: &[&str]) {
            for (i, a) in labels.iter().enumerate() {
                assert!(!labels[i + 1..].contains(a), "{a}");
            }
        }
        uniq(&VIDEO_ORDERS.map(|o| o.label));
        uniq(&VIDEO_DURATIONS);
        uniq(&VIDEO_ZONES.map(|z| z.label));
        uniq(&VIDEO_PUB_TIMES.map(|p| p.label));
        uniq(&USER_ORDERS.map(|o| o.label));
        uniq(&USER_TYPES);
        uniq(&ARTICLE_ORDERS.map(|o| o.label));
        uniq(&ARTICLE_ZONES.map(|z| z.label));
    }
}
