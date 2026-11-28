//! 列表分页的状态机（RFC §7.2 模块 0「通用列表」）。
//!
//! 规则照 Flutter 的 `CommonListController.queryData`：
//!
//! - 页码从 1 开始，**成功且非空**才翻到下一页；
//! - 某一页返回空，视为到底（`endIfNullOrEmpty` 默认 true），之后不再加载更多；
//! - 同一时间只有一个请求在飞；已到底时只有刷新能再发请求；
//! - 刷新把页码与「到底」一起复位。
//!
//! 与基线不同的一点：**刷新会作废在飞的请求**。基线是「正在加载就直接
//! return」，刷新被吞掉；那在下拉刷新里看不出来（手势会等），在桌面上按 F5
//! 时就是一次没反应的按键。这里给每次刷新换一代（generation），旧一代的结果
//! 回来时丢掉。
//!
//! 纯状态，不碰网络也不碰界面，所以能单测。

/// 一次已经发出的请求。结果回来时原样交回 [`Pager::finish`]。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ticket {
    generation: u64,
    pub page: i64,
    /// 首屏（刷新）还是下一页。决定结果是替换还是追加、失败显示在哪。
    pub first: bool,
}

/// 一次请求的结果被怎么处理。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// 已经被一次更新的刷新取代，丢掉。
    Stale,
    /// 首屏数据，替换现有列表。
    Replace,
    /// 下一页，追加到末尾。
    Append,
    /// 首屏失败。
    FirstFailed,
    /// 下一页失败，页码不变，可以重试。
    MoreFailed,
}

#[derive(Debug)]
pub struct Pager {
    generation: u64,
    page: i64,
    end: bool,
    in_flight: bool,
    /// 首屏成功过没有。决定重试是重发首屏还是重发下一页。
    has_first: bool,
}

impl Default for Pager {
    fn default() -> Self {
        Self {
            generation: 0,
            page: 1,
            end: false,
            in_flight: false,
            has_first: false,
        }
    }
}

impl Pager {
    /// 刷新：页码回到 1，作废在飞的请求。
    pub fn refresh(&mut self) -> Ticket {
        self.generation += 1;
        self.page = 1;
        self.end = false;
        self.in_flight = true;
        self.has_first = false;
        Ticket {
            generation: self.generation,
            page: 1,
            first: true,
        }
    }

    /// 加载下一页。正在加载、已经到底、或首屏还没成功时返回 `None`。
    pub fn more(&mut self) -> Option<Ticket> {
        if self.in_flight || self.end || !self.has_first {
            return None;
        }
        self.in_flight = true;
        Some(Ticket {
            generation: self.generation,
            page: self.page,
            first: false,
        })
    }

    /// 重试：首屏没成功过就重新刷新，否则重发下一页。
    pub fn retry(&mut self) -> Option<Ticket> {
        if self.has_first {
            self.more()
        } else {
            Some(self.refresh())
        }
    }

    /// 交回结果。`Ok(n)` 是这一页（过滤之后）的条数。
    pub fn finish(&mut self, ticket: Ticket, result: Result<usize, ()>) -> Outcome {
        if ticket.generation != self.generation {
            return Outcome::Stale;
        }
        self.in_flight = false;
        match result {
            Ok(n) => {
                if n == 0 {
                    self.end = true;
                } else {
                    self.page += 1;
                }
                if ticket.first {
                    self.has_first = true;
                    Outcome::Replace
                } else {
                    Outcome::Append
                }
            }
            Err(()) if ticket.first => Outcome::FirstFailed,
            Err(()) => Outcome::MoreFailed,
        }
    }

    pub const fn is_end(&self) -> bool {
        self.end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_advance_only_on_non_empty_success() {
        let mut p = Pager::default();
        let t = p.refresh();
        assert_eq!(t.page, 1);
        assert_eq!(p.finish(t, Ok(20)), Outcome::Replace);
        let t = p.more().unwrap_or_else(|| panic!("应能加载下一页"));
        assert_eq!(t.page, 2);
        assert_eq!(p.finish(t, Err(())), Outcome::MoreFailed);
        let t = p.retry().unwrap_or_else(|| panic!("应能重试"));
        assert_eq!(t.page, 2, "失败不翻页");
        assert_eq!(p.finish(t, Ok(20)), Outcome::Append);
        assert_eq!(p.more().map(|t| t.page), Some(3));
    }

    #[test]
    fn only_one_request_in_flight() {
        let mut p = Pager::default();
        let t = p.refresh();
        assert!(p.more().is_none(), "首屏在飞时不加载更多");
        p.finish(t, Ok(1));
        assert!(p.more().is_some());
        assert!(p.more().is_none());
    }

    #[test]
    fn an_empty_page_ends_the_list_until_refresh() {
        let mut p = Pager::default();
        let t = p.refresh();
        p.finish(t, Ok(20));
        let t = p.more().unwrap_or_else(|| panic!("应能加载下一页"));
        p.finish(t, Ok(0));
        assert!(p.is_end());
        assert!(p.more().is_none());
        let t = p.refresh();
        assert!(!p.is_end());
        assert_eq!(t.page, 1);
    }

    #[test]
    fn refresh_supersedes_a_request_in_flight() {
        let mut p = Pager::default();
        let first = p.refresh();
        p.finish(first, Ok(20));
        let old = p.more().unwrap_or_else(|| panic!("应能加载下一页"));
        let new = p.refresh();
        assert_eq!(p.finish(old, Ok(20)), Outcome::Stale);
        assert_eq!(p.finish(new, Ok(20)), Outcome::Replace);
        assert_eq!(p.more().map(|t| t.page), Some(2));
    }

    #[test]
    fn retry_before_any_success_refreshes() {
        let mut p = Pager::default();
        let t = p.refresh();
        assert_eq!(p.finish(t, Err(())), Outcome::FirstFailed);
        assert!(p.more().is_none());
        let t = p.retry().unwrap_or_else(|| panic!("应能重试"));
        assert!(t.first);
    }
}
