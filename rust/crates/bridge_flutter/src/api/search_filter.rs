//! 搜索结果筛选项的 Dart 导出（#363）。表与区间计算在
//! `bili_domain::search_filter`。
//!
//! 每张表的行都直接带上要发给服务端的参数值，Dart 只管把选中那行的字段
//! 原样塞进 `SearchQuery`，不再自己按下标或枚举名换算。

use bili_domain::search_filter as domain;
use flutter_rust_bridge::frb;

/// 只带 `order` 参数的排序项（视频、专栏）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchOrderOption {
    pub label: String,
    /// 原样作为 `order` 发出；空串表示服务端默认排序。
    pub order: String,
}

/// 视频时长档位。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchDurationOption {
    pub label: String,
    pub duration: i32,
}

/// 视频内容分区。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchVideoZoneOption {
    pub label: String,
    /// 为空时不带 `tids`（「全部」）。
    pub tids: Option<i32>,
}

/// 发布时间预设档位。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchPubTimeOption {
    pub label: String,
    /// 为空即「不限」，不带时间参数；否则传给 [`search_pub_time_preset_range`]。
    pub days_back: Option<i32>,
}

/// 用户结果的排序。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchUserOrderOption {
    pub label: String,
    pub order: String,
    pub order_sort: i32,
}

/// 用户分类。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchUserTypeOption {
    pub label: String,
    pub user_type: i32,
}

/// 专栏分区。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchArticleZoneOption {
    pub label: String,
    pub category_id: i32,
}

/// 全部筛选表。每张表的第一行都是默认选中项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchFilterTables {
    pub video_orders: Vec<SearchOrderOption>,
    pub video_durations: Vec<SearchDurationOption>,
    pub video_zones: Vec<SearchVideoZoneOption>,
    pub video_pub_times: Vec<SearchPubTimeOption>,
    pub user_orders: Vec<SearchUserOrderOption>,
    pub user_types: Vec<SearchUserTypeOption>,
    pub article_orders: Vec<SearchOrderOption>,
    pub article_zones: Vec<SearchArticleZoneOption>,
}

/// 发布时间区间（Unix 秒，两端都含），作为 `pubtime_begin_s` /
/// `pubtime_end_s` 发出。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchPubTimeRange {
    pub begin: i64,
    pub end: i64,
}

impl From<domain::PubTimeRange> for SearchPubTimeRange {
    fn from(r: domain::PubTimeRange) -> Self {
        Self {
            begin: r.begin,
            end: r.end,
        }
    }
}

fn orders(t: &[domain::OrderOption]) -> Vec<SearchOrderOption> {
    t.iter()
        .map(|o| SearchOrderOption {
            label: o.label.to_owned(),
            order: o.order.to_owned(),
        })
        .collect()
}

/// 全部筛选表。纯查表，同步调用。
#[frb(sync)]
#[must_use]
pub fn search_filter_tables() -> SearchFilterTables {
    // 时长与用户分类的参数值就是下标（见 domain 的说明），在这里展开成
    // 显式字段，免得宿主再依赖「顺序即协议」这条约定。
    let index = |i: usize| i32::try_from(i).unwrap_or(i32::MAX);
    SearchFilterTables {
        video_orders: orders(&domain::VIDEO_ORDERS),
        video_durations: domain::VIDEO_DURATIONS
            .iter()
            .enumerate()
            .map(|(i, l)| SearchDurationOption {
                label: (*l).to_owned(),
                duration: index(i),
            })
            .collect(),
        video_zones: domain::VIDEO_ZONES
            .iter()
            .map(|z| SearchVideoZoneOption {
                label: z.label.to_owned(),
                tids: z.tids,
            })
            .collect(),
        video_pub_times: domain::VIDEO_PUB_TIMES
            .iter()
            .map(|p| SearchPubTimeOption {
                label: p.label.to_owned(),
                days_back: p.days_back,
            })
            .collect(),
        user_orders: domain::USER_ORDERS
            .iter()
            .map(|o| SearchUserOrderOption {
                label: o.label.to_owned(),
                order: o.order.to_owned(),
                order_sort: o.order_sort,
            })
            .collect(),
        user_types: domain::USER_TYPES
            .iter()
            .enumerate()
            .map(|(i, l)| SearchUserTypeOption {
                label: (*l).to_owned(),
                user_type: index(i),
            })
            .collect(),
        article_orders: orders(&domain::ARTICLE_ORDERS),
        article_zones: domain::ARTICLE_ZONES
            .iter()
            .map(|z| SearchArticleZoneOption {
                label: z.label.to_owned(),
                category_id: z.category_id,
            })
            .collect(),
    }
}

/// 预设档位的区间：`days_back` 天前 00:00:00 到今天 23:59:59（本地时区）。
/// `now` 是 Unix 秒，`utc_offset_secs` 是宿主当前的时区偏移。
#[frb(sync)]
#[must_use]
pub fn search_pub_time_preset_range(
    days_back: i32,
    now: i64,
    utc_offset_secs: i32,
) -> SearchPubTimeRange {
    domain::pub_time_preset_range(days_back, now, utc_offset_secs).into()
}

/// 自定义区间：`begin` 所在日 00:00:00 到 `end` 所在日 23:59:59。
#[frb(sync)]
#[must_use]
pub fn search_pub_time_custom_range(
    begin: i64,
    end: i64,
    utc_offset_secs: i32,
) -> SearchPubTimeRange {
    domain::pub_time_custom_range(begin, end, utc_offset_secs).into()
}

/// 自定义区间两个日期选择器的初值（本月 1 日到今天），只用于显示。
#[frb(sync)]
#[must_use]
pub fn search_pub_time_custom_default(now: i64, utc_offset_secs: i32) -> SearchPubTimeRange {
    domain::pub_time_custom_default(now, utc_offset_secs).into()
}

/// 自定义日期最早可选的那天（本地 00:00:00 的 Unix 秒）。
#[frb(sync)]
#[must_use]
pub fn search_pub_date_min(utc_offset_secs: i32) -> i64 {
    domain::pub_date_min(utc_offset_secs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_valued_params_follow_row_order() {
        let t = search_filter_tables();
        let d: Vec<_> = t.video_durations.iter().map(|o| o.duration).collect();
        assert_eq!(d, [0, 1, 2, 3, 4]);
        let u: Vec<_> = t.user_types.iter().map(|o| o.user_type).collect();
        assert_eq!(u, [0, 1, 2, 3]);
    }

    #[test]
    fn first_row_is_the_default() {
        let t = search_filter_tables();
        assert_eq!(t.video_orders[0].order, "");
        assert_eq!(t.video_zones[0].tids, None);
        assert_eq!(t.video_pub_times[0].days_back, None);
        assert_eq!(t.user_orders[0].order, "");
        assert_eq!(t.article_orders[0].order, "totalrank");
        assert_eq!(t.article_zones[0].category_id, 0);
    }
}
