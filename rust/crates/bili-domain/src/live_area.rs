//! 直播「全部标签」页的「我的常用标签」编辑规则（#572）。
//!
//! 对应 Flutter `lib/pages/live_area/`（`LiveAreaController.favInfo` /
//! `setFavTag` 与 `view.dart` 里两处点按的分支）。宿主只管摆放与发请求。
//!
//! - **是否已加入**：先看本页点过的记录（基线 `favInfo[id]`，按分区 id 记），
//!   没点过时看常用列表里有没有「同一个分区」。
//! - **同一个分区**：`id` 与 `parent_id` 都相等。这是迁 Rust 之前 Dart
//!   `AreaItem.operator ==` 的定义；迁移后 FRB 生成的类改成了逐字段相等，
//!   而常用接口不回 `pic`、分区列表回，逐字段比较恒为假，已加入的分区会显示
//!   成「+」、再点就重复加入。这里按迁移前的定义。
//! - **点宫格里的分区**（编辑中）：`id == 0` 的不理；已加入就记成未加入并从
//!   常用里去掉第一个同一分区，否则（常用已取到时）记成已加入并加到末尾。
//! - **点常用里的一项**（编辑中）：去掉这一项，并把它的 id 记成未加入。
//! - **保存**：常用里各项 id 按顺序用逗号连起来（`set_fav_tag` 的 `tags`）。

use std::collections::HashMap;

use crate::live::LiveArea;

/// 两个分区是不是同一个（迁移前 Dart `AreaItem.==`：`id` 与 `parent_id`）。
#[must_use]
pub fn same_area(a: &LiveArea, b: &LiveArea) -> bool {
    a.id == b.id && a.parent_id == b.parent_id
}

/// 宫格里的分区能不能加入 / 移出常用（基线 `item.id != 0`）。
#[must_use]
pub fn can_toggle(area: &LiveArea) -> bool {
    area.id != 0
}

/// 「我的常用标签」的编辑状态。`tags` 为 `None` 表示常用还没取到（加载中或
/// 失败，基线 `favState` 不是 `Success`）。
#[derive(Debug, Default, Clone)]
pub struct LiveFavEditor {
    tags: Option<Vec<LiveArea>>,
    /// 本页点过的分区：id → 是否已加入（基线 `favInfo`）。整页共用，重新取
    /// 常用时也不清（基线如此）。
    marks: HashMap<i64, bool>,
}

impl LiveFavEditor {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 常用取回来了（基线 `favState.value = Success(...)`）。
    pub fn set_tags(&mut self, tags: Vec<LiveArea>) {
        self.tags = Some(tags);
    }

    /// 常用取失败 / 重新加载中（基线 `favState` 为 `Error` / `Loading`）。
    pub fn clear_tags(&mut self) {
        self.tags = None;
    }

    /// 当前常用；没取到时 `None`。
    #[must_use]
    pub fn tags(&self) -> Option<&[LiveArea]> {
        self.tags.as_deref()
    }

    /// 宫格里这个分区是不是已加入（编辑中右上角显示「✓」还是「+」）。
    #[must_use]
    pub fn is_fav(&self, area: &LiveArea) -> bool {
        self.marks.get(&area.id).copied().unwrap_or_else(|| {
            self.tags
                .as_ref()
                .is_some_and(|t| t.iter().any(|x| same_area(x, area)))
        })
    }

    /// 编辑中点宫格里的分区。改了常用就返回 `true`。
    pub fn toggle(&mut self, area: &LiveArea) -> bool {
        if !can_toggle(area) {
            return false;
        }
        if self.is_fav(area) {
            self.marks.insert(area.id, false);
            if let Some(tags) = &mut self.tags
                && let Some(i) = tags.iter().position(|x| same_area(x, area))
            {
                tags.remove(i);
            }
            true
        } else if let Some(tags) = &mut self.tags {
            self.marks.insert(area.id, true);
            tags.push(area.clone());
            true
        } else {
            false
        }
    }

    /// 编辑中点常用里的第 `i` 项：去掉它。越界或常用没取到时不动。
    pub fn remove_at(&mut self, i: usize) -> bool {
        let Some(tags) = &mut self.tags else {
            return false;
        };
        if i >= tags.len() {
            return false;
        }
        let area = tags.remove(i);
        self.marks.insert(area.id, false);
        true
    }

    /// 保存用的 `tags` 参数；常用没取到时 `None`（基线此时只退出编辑、不发请求）。
    #[must_use]
    pub fn save_param(&self) -> Option<String> {
        self.tags.as_ref().map(|t| {
            t.iter()
                .map(|a| a.id.to_string())
                .collect::<Vec<_>>()
                .join(",")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(id: i64, parent_id: i64, pic: Option<&str>) -> LiveArea {
        LiveArea {
            id,
            name: Some(format!("a{id}")),
            pic: pic.map(str::to_owned),
            parent_id,
            parent_name: None,
        }
    }

    #[test]
    fn membership_ignores_fields_other_than_ids() {
        let mut e = LiveFavEditor::new();
        e.set_tags(vec![area(145, 1, None)]);
        assert!(e.is_fav(&area(145, 1, Some("//x.png"))));
        assert!(!e.is_fav(&area(145, 2, None)));
        assert!(!e.is_fav(&area(21, 1, None)));
    }

    #[test]
    fn toggling_adds_to_the_end_and_removes_the_first_match() {
        let mut e = LiveFavEditor::new();
        e.set_tags(vec![area(1, 9, None), area(2, 9, None)]);
        assert!(e.toggle(&area(3, 9, Some("p"))));
        assert_eq!(e.save_param().as_deref(), Some("1,2,3"));
        assert!(e.is_fav(&area(3, 9, None)));
        assert!(e.toggle(&area(1, 9, Some("p"))));
        assert_eq!(e.save_param().as_deref(), Some("2,3"));
        assert!(!e.is_fav(&area(1, 9, None)));
    }

    #[test]
    fn id_zero_and_unloaded_tags_are_ignored() {
        let mut e = LiveFavEditor::new();
        assert!(!e.toggle(&area(5, 1, None)), "常用没取到时不能加入");
        assert_eq!(e.save_param(), None);
        e.set_tags(Vec::new());
        assert!(!e.toggle(&area(0, 1, None)));
        assert_eq!(e.save_param().as_deref(), Some(""));
    }

    #[test]
    fn marks_are_keyed_by_id_and_survive_reloads() {
        let mut e = LiveFavEditor::new();
        e.set_tags(vec![area(7, 1, None)]);
        assert!(e.remove_at(0));
        assert!(!e.remove_at(0));
        assert!(!e.is_fav(&area(7, 1, None)));
        // 重新取到的常用里又有 7，但本页记过「未加入」（基线 favInfo 不清）。
        e.set_tags(vec![area(7, 1, None)]);
        assert!(!e.is_fav(&area(7, 1, None)));
        // 同 id 不同父分区共用一条记录。
        assert!(e.toggle(&area(7, 2, None)));
        assert!(e.is_fav(&area(7, 1, None)));
        assert_eq!(e.save_param().as_deref(), Some("7,7"));
    }
}
