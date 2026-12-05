//! 番剧 / 影视索引页的筛选状态与查询参数（issue #657）。
//!
//! 基线写在 Dart 的 `PgcIndexController` 与 `PgcIndexPage` 里：筛选条件回来后
//! 每组默认选第一项、排序也选第一项；组数多于 5 时只露一半、可展开；番剧
//! 不传 `index_type`（改传 `season_type=1`），影视按五个固定的 `index_type`
//! 分标签；`has_next` 为空或 0 即到底。这些都是「协议没规定、但两个宿主必须
//! 一致」的决定（AGENTS.md §2），所以收在这里，宿主只负责摆。
//!
//! 标签的文案（「全部」「电影」…）是显示用的字面量，留在宿主，顺序与
//! [`CINEMA_INDEX_TYPES`] 一一对应。

use crate::pgc::{PgcIndexCondition, PgcIndexPage};

/// 影视索引的五个标签的 `index_type`：全部、电影、电视剧、纪录片、综艺
/// （基线 `PgcPage._buildRcmdTitle` 里写死的 `[102, 2, 5, 3, 7]`）。
pub const CINEMA_INDEX_TYPES: [i64; 5] = [102, 2, 5, 3, 7];

/// 组数超过这个值才能展开 / 收起，收起时只露 `组数 / 2`（整除）组。
pub const COLLAPSE_THRESHOLD: usize = 5;

/// 排序那一组在查询串里的键。
pub const ORDER_KEY: &str = "order";

/// 条件接口与结果接口共用的三项固定参数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexScope {
    /// 番剧（`index_type` 为空）传 1，影视不传。
    pub season_type: Option<i64>,
    /// 基线恒为 0。
    pub type_: i64,
    pub index_type: Option<i64>,
}

impl IndexScope {
    /// 按入口给出的 `index_type` 定三项参数：番剧入口不带 `index_type`。
    #[must_use]
    pub const fn new(index_type: Option<i64>) -> Self {
        Self {
            season_type: if index_type.is_none() { Some(1) } else { None },
            type_: 0,
            index_type,
        }
    }
}

/// 一组里的一个选项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexOption {
    /// 显示文字（基线 `name!`，空时给空串）。
    pub name: String,
    /// 选中后写进查询串的值：排序是 `field`，筛选是 `keyword`。
    pub value: Option<String>,
}

/// 一组：排序或某一项筛选（地区、年份…）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexRow {
    /// 查询串里的键：排序是 `order`，筛选是 `field`。
    pub key: String,
    pub options: Vec<IndexOption>,
}

/// 索引页的筛选状态：有哪些组、每组选中了什么。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct IndexFilters {
    rows: Vec<IndexRow>,
    /// 按插入顺序记的「键 → 选中值」，同一个键只留一条（基线是一张 Map）。
    selected: Vec<(String, Option<String>)>,
}

impl IndexFilters {
    /// 从筛选条件建状态：排序在最前（有的话），筛选按接口顺序；每组默认选
    /// 第一项。没有选项的组也占一行（基线的组数把它算进去，只是画成空的）。
    #[must_use]
    pub fn from_condition(cond: &PgcIndexCondition) -> Self {
        let mut rows = Vec::with_capacity(cond.filter.len() + 1);
        if !cond.order.is_empty() {
            rows.push(IndexRow {
                key: ORDER_KEY.to_owned(),
                options: cond
                    .order
                    .iter()
                    .map(|o| IndexOption {
                        name: o.name.clone().unwrap_or_default(),
                        value: o.field.clone(),
                    })
                    .collect(),
            });
        }
        for f in &cond.filter {
            rows.push(IndexRow {
                key: f.field.clone().unwrap_or_default(),
                options: f
                    .values
                    .iter()
                    .map(|v| IndexOption {
                        name: v.name.clone().unwrap_or_default(),
                        value: v.keyword.clone(),
                    })
                    .collect(),
            });
        }
        let defaults: Vec<(String, Option<String>)> = rows
            .iter()
            .map(|r| {
                let value = r.options.first().and_then(|o| o.value.clone());
                (r.key.clone(), value)
            })
            .collect();
        let mut out = Self {
            rows,
            selected: Vec::new(),
        };
        for (key, value) in defaults {
            out.set(key, value);
        }
        out
    }

    #[must_use]
    pub fn rows(&self) -> &[IndexRow] {
        &self.rows
    }

    /// 组数多于 [`COLLAPSE_THRESHOLD`] 时才有「展开 / 收起」。
    #[must_use]
    pub fn collapsible(&self) -> bool {
        self.rows.len() > COLLAPSE_THRESHOLD
    }

    /// 当前该露出几组：能收起且没展开时只露一半（整除）。
    #[must_use]
    pub fn visible_rows(&self, expanded: bool) -> usize {
        if self.collapsible() && !expanded {
            self.rows.len() / 2
        } else {
            self.rows.len()
        }
    }

    /// 第 `row` 组第 `option` 项是否选中：按键查当前值，与该项的值相等即是
    /// （两边都为空也算，同基线 `indexParams[key] == item.field`）。
    #[must_use]
    pub fn is_selected(&self, row: usize, option: usize) -> bool {
        let Some(r) = self.rows.get(row) else {
            return false;
        };
        let Some(o) = r.options.get(option) else {
            return false;
        };
        self.value_of(&r.key) == Some(&o.value)
    }

    /// 选中第 `row` 组第 `option` 项。下标越界时返回 `false`、什么也不改；
    /// 否则返回 `true`——基线点了就重新查，哪怕点的是已经选中的那项。
    pub fn choose(&mut self, row: usize, option: usize) -> bool {
        let Some(r) = self.rows.get(row) else {
            return false;
        };
        let Some(o) = r.options.get(option) else {
            return false;
        };
        let (key, value) = (r.key.clone(), o.value.clone());
        self.set(key, value);
        true
    }

    /// 结果接口的筛选参数，按插入顺序。
    ///
    /// 与基线的一处差异：选中值为空时基线把它拼成字符串 `"null"` 发出去
    /// （`'${e.value}'`），这里直接不带这个键。
    #[must_use]
    pub fn query(&self) -> Vec<(String, String)> {
        self.selected
            .iter()
            .filter_map(|(k, v)| v.as_ref().map(|v| (k.clone(), v.clone())))
            .collect()
    }

    fn value_of(&self, key: &str) -> Option<&Option<String>> {
        self.selected.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    fn set(&mut self, key: String, value: Option<String>) {
        if let Some(slot) = self.selected.iter_mut().find(|(k, _)| *k == key) {
            slot.1 = value;
        } else {
            self.selected.push((key, value));
        }
    }
}

/// 这一页之后还有没有：`has_next` 为空或 0 即到底（基线 `getDataList`）。
#[must_use]
pub fn index_reached_end(page: &PgcIndexPage) -> bool {
    matches!(page.has_next, None | Some(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pgc::{PgcConditionFilter, PgcConditionOrder, PgcConditionValue};

    fn value(name: &str, keyword: &str) -> PgcConditionValue {
        PgcConditionValue {
            keyword: Some(keyword.to_owned()),
            name: Some(name.to_owned()),
        }
    }

    fn filter(field: &str, values: Vec<PgcConditionValue>) -> PgcConditionFilter {
        PgcConditionFilter {
            field: Some(field.to_owned()),
            name: None,
            values,
        }
    }

    fn order(name: &str, field: &str) -> PgcConditionOrder {
        PgcConditionOrder {
            field: Some(field.to_owned()),
            name: Some(name.to_owned()),
            sort: None,
        }
    }

    fn sample(filters: usize) -> PgcIndexCondition {
        PgcIndexCondition {
            filter: (0..filters)
                .map(|i| {
                    filter(
                        &format!("f{i}"),
                        vec![value("全部", "-1"), value(&format!("v{i}"), &i.to_string())],
                    )
                })
                .collect(),
            order: vec![order("追番人数", "3"), order("更新时间", "0")],
        }
    }

    #[test]
    fn scope_follows_the_entry() {
        assert_eq!(
            IndexScope::new(None),
            IndexScope {
                season_type: Some(1),
                type_: 0,
                index_type: None
            }
        );
        assert_eq!(
            IndexScope::new(Some(2)),
            IndexScope {
                season_type: None,
                type_: 0,
                index_type: Some(2)
            }
        );
    }

    #[test]
    fn defaults_pick_the_first_of_each_row_with_order_first() {
        let f = IndexFilters::from_condition(&sample(2));
        assert_eq!(f.rows().len(), 3);
        assert_eq!(f.rows()[0].key, "order");
        assert_eq!(
            f.query(),
            vec![
                ("order".to_owned(), "3".to_owned()),
                ("f0".to_owned(), "-1".to_owned()),
                ("f1".to_owned(), "-1".to_owned()),
            ]
        );
        assert!(f.is_selected(0, 0));
        assert!(!f.is_selected(0, 1));
    }

    #[test]
    fn choosing_updates_in_place() {
        let mut f = IndexFilters::from_condition(&sample(2));
        assert!(f.choose(2, 1));
        assert!(f.is_selected(2, 1));
        assert!(!f.is_selected(2, 0));
        assert_eq!(f.query()[2], ("f1".to_owned(), "1".to_owned()));
        assert_eq!(f.query().len(), 3, "同一个键不重复");
        assert!(!f.choose(9, 0));
        assert!(!f.choose(0, 9));
    }

    #[test]
    fn collapse_only_above_five_rows() {
        let f = IndexFilters::from_condition(&sample(4));
        assert_eq!(f.rows().len(), 5);
        assert!(!f.collapsible());
        assert_eq!(f.visible_rows(false), 5);

        let f = IndexFilters::from_condition(&sample(6));
        assert_eq!(f.rows().len(), 7);
        assert!(f.collapsible());
        assert_eq!(f.visible_rows(false), 3);
        assert_eq!(f.visible_rows(true), 7);
    }

    #[test]
    fn no_order_means_filters_only_and_empty_rows_still_count() {
        let cond = PgcIndexCondition {
            filter: vec![
                filter("area", vec![]),
                filter("year", vec![value("全部", "-1")]),
            ],
            order: vec![],
        };
        let f = IndexFilters::from_condition(&cond);
        assert_eq!(f.rows().len(), 2);
        assert_eq!(f.query(), vec![("year".to_owned(), "-1".to_owned())]);
    }

    #[test]
    fn end_when_has_next_is_missing_or_zero() {
        let page = |h| PgcIndexPage {
            has_next: h,
            list: vec![],
        };
        assert!(index_reached_end(&page(None)));
        assert!(index_reached_end(&page(Some(0))));
        assert!(!index_reached_end(&page(Some(1))));
    }
}
