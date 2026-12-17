//! 楼中楼的线程化视图（#1004）：树的折叠态与可见投影。
//!
//! 树怎么接（上溯、补占位、排序、自动折叠）在 `bili_domain::reply_thread`；
//! 那边的模块文档写明了折叠态与可见投影留在宿主——哪一行被用户点开了是视图
//! 状态，换框架本来就要重写。这里对应基线
//! `v0.1.0:lib/pages/video/reply_reply/tree.dart` 里 `ReplyTree` 的
//! `toggleCollapse` / `appendLeaf` / `remove`。
//!
//! 本文件不碰 Slint：节点只带实体与结构，行（`ReplyRow`）由 `reply.rs` 现画，
//! 这样赞踩之类的改动只改实体，不必两头同步。

use std::collections::HashMap;

use bili_domain::reply_grpc::ReplyEntity;
use bili_domain::reply_thread::{self, ReplyRowReason, ReplyRowSource};

/// 树上的一个节点（基线 `ReplyTreeNode`）。
#[derive(Debug, Clone)]
pub struct Node {
    pub ent: ReplyEntity,
    /// 0 是楼主的直接回复。
    pub depth: i32,
    /// 父节点在 [`Tree::nodes`] 里的下标；`None` 挂在楼主下。
    pub parent: Option<usize>,
    /// 子节点在 [`Tree::nodes`] 里的下标，ctime 升序。
    pub children: Vec<usize>,
    /// 折起来的后代条数；0 表示展开着。
    pub collapsed: i32,
    pub reason: ReplyRowReason,
}

impl Node {
    pub fn is_leaf(&self) -> bool {
        self.children.is_empty()
    }
}

/// 一次折叠 / 展开对可见序的改动：从 `at` 起删掉 `removed` 行，再在 `at`
/// 插进 `inserted` 里这些节点。宿主照着改自己的列表模型。
#[derive(Debug, PartialEq, Eq)]
pub struct Splice {
    pub at: usize,
    pub removed: usize,
    pub inserted: Vec<usize>,
}

/// 删一条之后列表要怎么变（基线 `remove`）。
#[derive(Debug, PartialEq, Eq)]
pub enum Removal {
    /// 有后代：留下「已删除」占位，第 `row` 行重画。
    Placeholder(usize),
    /// 叶子：第 `row` 行整行去掉。
    Gone(usize),
}

/// 整棵树与这一刻看得见的那些（基线 `ReplyTree` 的 `_vis`）。
#[derive(Debug, Default)]
pub struct Tree {
    /// 全部节点，含折起来看不见的。删掉的叶子不从这里摘，只从父节点的
    /// `children` 与 `vis` 里摘，下标因此一直有效。
    pub nodes: Vec<Node>,
    /// 可见序：节点下标的 DFS 前序，折叠节点的子树不在里面。
    vis: Vec<usize>,
}

impl Tree {
    /// 由 `bili_domain::reply_thread::build_entities` 建。`data` 须已按 id 去重。
    /// `data` 为空时为 `None`（空列表不建树）。
    pub fn build(
        data: &[ReplyEntity],
        removed: &HashMap<i64, ReplyEntity>,
        root_id: i64,
        fold_depth: i32,
    ) -> Option<Self> {
        let rows = reply_thread::build_entities(data, removed, root_id, fold_depth)?;
        let mut tree = Self::default();
        for row in rows {
            // 行是 DFS 前序，父一定排在子前面，按下标回指即可。
            let ent = match row.source {
                ReplyRowSource::Data => row.index.and_then(|i| data.get(i)).cloned(),
                ReplyRowSource::Removed => removed.get(&row.id).cloned(),
                ReplyRowSource::Synthetic => row.placeholder,
            };
            let Some(ent) = ent else { continue };
            let index = tree.nodes.len();
            let parent = row.parent.filter(|p| *p < index);
            if let Some(p) = parent {
                tree.nodes[p].children.push(index);
            }
            tree.nodes.push(Node {
                ent,
                depth: row.depth,
                parent,
                children: Vec::new(),
                collapsed: row.collapsed,
                reason: row.reason,
            });
            if row.visible {
                tree.vis.push(index);
            }
        }
        Some(tree)
    }

    /// 第 `row` 个可见行是哪个节点。
    pub fn node_at(&self, row: usize) -> Option<usize> {
        self.vis.get(row).copied()
    }

    /// 可见序（节点下标）。
    pub fn visible(&self) -> &[usize] {
        &self.vis
    }

    /// 评论 `id` 现在是第几个可见行。
    pub fn row_of(&self, id: i64) -> Option<usize> {
        self.vis.iter().position(|&n| self.nodes[n].ent.id == id)
    }

    /// 第 `row` 行的可见子树在 `vis` 里的末尾（不含）。
    fn subtree_end(&self, row: usize) -> usize {
        let depth = self.nodes[self.vis[row]].depth;
        let mut end = row + 1;
        while end < self.vis.len() && self.nodes[self.vis[end]].depth > depth {
            end += 1;
        }
        end
    }

    /// 切换第 `row` 行的折叠态（基线 `toggleCollapse`）。叶子不动，返回 `None`。
    pub fn toggle(&mut self, row: usize) -> Option<Splice> {
        let n = *self.vis.get(row)?;
        if self.nodes[n].is_leaf() {
            return None;
        }
        let at = row + 1;
        if self.nodes[n].collapsed == 0 {
            let end = self.subtree_end(row);
            self.vis.drain(at..end);
            // 基线记的是这一下藏起来的可见行数（嵌套折叠的不重复算）。
            self.nodes[n].collapsed = i32::try_from(end - at).unwrap_or(i32::MAX).max(1);
            Some(Splice {
                at,
                removed: end - at,
                inserted: Vec::new(),
            })
        } else {
            let mut out = Vec::new();
            for &c in &self.nodes[n].children {
                self.push_visible(c, &mut out);
            }
            self.vis.splice(at..at, out.iter().copied());
            self.nodes[n].collapsed = 0;
            Some(Splice {
                at,
                removed: 0,
                inserted: out,
            })
        }
    }

    /// 按子节点顺序 DFS，跳过嵌套折叠的子树。
    fn push_visible(&self, n: usize, out: &mut Vec<usize>) {
        out.push(n);
        if self.nodes[n].collapsed != 0 {
            return;
        }
        for &c in &self.nodes[n].children {
            self.push_visible(c, out);
        }
    }

    /// 在第 `row` 行下面接一条新回复（基线 `appendLeaf`）；`row` 为 `None`
    /// 时挂在楼主下。新回复一定是兄弟里 ctime 最大的，接在末尾。
    ///
    /// 返回新行插在第几行；父节点折着时看不见，返回 `None`（折叠计数加一）。
    pub fn append(&mut self, row: Option<usize>, ent: ReplyEntity) -> Option<usize> {
        let index = self.nodes.len();
        let Some(row) = row else {
            self.nodes.push(Node {
                ent,
                depth: 0,
                parent: None,
                children: Vec::new(),
                collapsed: 0,
                reason: ReplyRowReason::None,
            });
            self.vis.push(index);
            return Some(self.vis.len() - 1);
        };
        let parent = *self.vis.get(row)?;
        self.nodes.push(Node {
            ent,
            depth: self.nodes[parent].depth + 1,
            parent: Some(parent),
            children: Vec::new(),
            collapsed: 0,
            reason: ReplyRowReason::None,
        });
        // 先算插入位置再挂到父节点下，免得把新节点自己算进子树。
        let at = if self.nodes[parent].collapsed == 0 {
            let at = self.subtree_end(row);
            self.vis.insert(at, index);
            Some(at)
        } else {
            self.nodes[parent].collapsed += 1;
            None
        };
        self.nodes[parent].children.push(index);
        at
    }

    /// 删掉第 `row` 行（基线 `remove`）：有后代的留「已删除」占位，保住子树；
    /// 叶子整行摘掉。
    pub fn remove(&mut self, row: usize) -> Option<Removal> {
        let n = *self.vis.get(row)?;
        if !self.nodes[n].is_leaf() {
            self.nodes[n].reason = ReplyRowReason::Deleted;
            return Some(Removal::Placeholder(row));
        }
        self.vis.remove(row);
        if let Some(p) = self.nodes[n].parent {
            self.nodes[p].children.retain(|&c| c != n);
        }
        Some(Removal::Gone(row))
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn ent(id: i64, parent: i64, dialog: i64, ctime: i64) -> ReplyEntity {
        ReplyEntity {
            id,
            root: 1,
            parent,
            dialog,
            ctime,
            ..Default::default()
        }
    }

    /// 楼主 1 下：10 → 11 → 12，10 → 13；20 独立一轮。
    fn sample() -> Tree {
        let data = vec![
            ent(10, 1, 10, 1),
            ent(11, 10, 10, 2),
            ent(12, 11, 10, 3),
            ent(13, 10, 10, 4),
            ent(20, 1, 20, 5),
        ];
        Tree::build(&data, &HashMap::new(), 1, 0).expect("非空")
    }

    fn ids(t: &Tree) -> Vec<i64> {
        t.visible().iter().map(|&n| t.nodes[n].ent.id).collect()
    }

    #[test]
    fn empty_data_builds_nothing() {
        assert!(Tree::build(&[], &HashMap::new(), 1, 0).is_none());
    }

    #[test]
    fn builds_preorder_with_depths() {
        let t = sample();
        assert_eq!(ids(&t), vec![10, 11, 12, 13, 20]);
        let depths: Vec<i32> = t.visible().iter().map(|&n| t.nodes[n].depth).collect();
        assert_eq!(depths, vec![0, 1, 2, 1, 0]);
        assert_eq!(t.row_of(13), Some(3));
    }

    #[test]
    fn toggle_hides_and_restores_the_subtree() {
        let mut t = sample();
        let s = t.toggle(0).expect("有子节点");
        assert_eq!((s.at, s.removed, s.inserted.len()), (1, 3, 0));
        assert_eq!(ids(&t), vec![10, 20]);
        assert_eq!(t.nodes[t.node_at(0).expect("有这一行")].collapsed, 3);
        let s = t.toggle(0).expect("有子节点");
        assert_eq!((s.at, s.removed, s.inserted.len()), (1, 0, 3));
        assert_eq!(ids(&t), vec![10, 11, 12, 13, 20]);
    }

    #[test]
    fn expanding_keeps_nested_folds_folded() {
        let mut t = sample();
        t.toggle(1); // 折起 11
        assert_eq!(ids(&t), vec![10, 11, 13, 20]);
        t.toggle(0); // 折起 10
        t.toggle(0); // 展开 10
        assert_eq!(ids(&t), vec![10, 11, 13, 20]);
    }

    #[test]
    fn leaf_does_not_toggle() {
        let mut t = sample();
        assert!(t.toggle(2).is_none());
    }

    #[test]
    fn append_goes_to_the_end_of_the_visible_subtree() {
        let mut t = sample();
        let at = t.append(Some(0), ent(14, 10, 10, 9));
        assert_eq!(at, Some(4));
        assert_eq!(ids(&t), vec![10, 11, 12, 13, 14, 20]);
        let at = t.append(None, ent(30, 1, 30, 10));
        assert_eq!(at, Some(6));
    }

    #[test]
    fn append_under_a_folded_parent_only_counts() {
        let mut t = sample();
        t.toggle(0);
        assert_eq!(t.append(Some(0), ent(14, 10, 10, 9)), None);
        assert_eq!(t.nodes[t.node_at(0).expect("有这一行")].collapsed, 4);
        t.toggle(0);
        assert_eq!(ids(&t), vec![10, 11, 12, 13, 14, 20]);
    }

    #[test]
    fn remove_keeps_a_placeholder_for_inner_nodes() {
        let mut t = sample();
        assert_eq!(t.remove(1), Some(Removal::Placeholder(1)));
        assert_eq!(
            t.nodes[t.node_at(1).expect("有这一行")].reason,
            ReplyRowReason::Deleted
        );
        assert_eq!(t.remove(2), Some(Removal::Gone(2)));
        assert_eq!(ids(&t), vec![10, 11, 13, 20]);
        // 11 没了子节点，再删就整行摘掉。
        assert_eq!(t.remove(1), Some(Removal::Gone(1)));
        assert_eq!(ids(&t), vec![10, 13, 20]);
    }
}
