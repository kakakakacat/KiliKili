//! 动态页 UP 主横条的模型与翻页规则（#486）。
//!
//! 对应基线 `lib/models/dynamics/up.dart` 与 `lib/pages/dynamics/controller.dart`
//! 里横条那一段：
//!
//! - 首屏恒走 `portal`（带直播中的 UP 与第一页 UP 列表）；
//! - 之后按模式翻页：默认模式走 `uplist` 的游标，「显示全部关注的 UP」模式
//!   走关注列表（按最常访问，每页 50）的页码；
//! - 到底：默认模式 `has_more != true` 或游标为空；全部模式本页为空；
//! - 去重：全部模式下后续页去掉首屏 `portal` 已有的 UP（只比首屏，不比
//!   之前翻到的页，同基线）。
//!
//! 游标 [`DynUpCursor`] 是纯数据，宿主原样存着、下次原样传回，不解读其中
//! 字段（`end` 除外：用来决定还要不要发下一页）。

use serde::Serialize;

/// 「显示全部关注的 UP」模式的每页条数。
pub const FOLLOWINGS_PAGE_SIZE: i64 = 50;
/// 「显示全部关注的 UP」模式的排序：最常访问。
pub const FOLLOWINGS_ORDER_TYPE: &str = "attention";

/// 横条里的一个人。直播中的 UP 带 [`DynUpUser::live`]。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct DynUpUser {
    /// 缺失时为 0（基线 `safeToInt(json['mid']) ?? 0`）。
    pub mid: i64,
    pub uname: Option<String>,
    pub face: Option<String>,
    /// 有新动态（小红点）。
    pub has_update: Option<bool>,
    pub live: Option<DynUpLive>,
}

/// 直播中的 UP 额外带的几项。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct DynUpLive {
    pub room_id: Option<i64>,
    pub title: Option<String>,
    pub jump_url: Option<String>,
    pub is_reserve_recall: Option<bool>,
}

/// `portal` / `uplist` / 关注列表解出来的一页（未去重）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct DynUpPage {
    /// 直播中的人数（`live_users.count`，缺失为 0）；只有 `portal` 有。
    pub live_count: Option<i64>,
    /// 直播中的 UP；只有 `portal` 有。
    pub live_users: Vec<DynUpUser>,
    pub up_list: Vec<DynUpUser>,
    pub has_more: Option<bool>,
    pub offset: Option<String>,
}

/// 下一次该发哪条请求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DynUpRequest {
    /// 首屏 `/x/polymer/web-dynamic/v1/portal`。
    Portal,
    /// 默认模式翻页 `/x/polymer/web-dynamic/v1/uplist`。
    UpList { offset: String },
    /// 全部模式翻页：关注列表第 `page` 页。
    Followings { page: i64 },
}

/// 横条的翻页状态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct DynUpCursor {
    /// 「显示全部关注的 UP」（设置项 `dynamicsShowAllFollowedUp`）。
    pub show_all: bool,
    /// `None` 表示下一次是首屏。全部模式首屏之后恒为 `Some("")`。
    pub offset: Option<String>,
    /// 全部模式的关注列表页码，从 1 起。
    pub page: i64,
    /// 已到底，不再翻页。
    pub end: bool,
    /// 全部模式下首屏已有的 UP，后续页按它去重。
    pub seen: Vec<i64>,
}

impl DynUpCursor {
    /// 刷新后的初始状态（基线 `singleRefresh`）。
    #[must_use]
    pub fn new(show_all: bool) -> Self {
        Self {
            show_all,
            offset: None,
            page: 1,
            end: false,
            seen: Vec::new(),
        }
    }

    /// 这次是不是首屏。
    #[must_use]
    pub fn is_first(&self) -> bool {
        self.offset.is_none()
    }

    /// 下一次该发的请求；已到底时为 `None`（首屏不看 `end`）。
    #[must_use]
    pub fn next_request(&self) -> Option<DynUpRequest> {
        match &self.offset {
            None => Some(DynUpRequest::Portal),
            Some(_) if self.end => None,
            Some(_) if self.show_all => Some(DynUpRequest::Followings { page: self.page }),
            Some(offset) => Some(DynUpRequest::UpList {
                offset: offset.clone(),
            }),
        }
    }

    /// 收下一页，推进游标，返回去重后的这一页。
    ///
    /// 规则逐条对应基线 `DynamicsController.customHandleResponse`。
    #[must_use]
    pub fn apply(&mut self, mut page: DynUpPage) -> DynUpPage {
        let first = self.is_first();
        if self.show_all {
            if page.up_list.is_empty() {
                self.end = true;
            }
        } else {
            self.offset.clone_from(&page.offset);
            if page.has_more != Some(true) || page.offset.as_deref().is_none_or(str::is_empty) {
                self.end = true;
            }
        }
        if first {
            if self.show_all {
                self.offset = Some(String::new());
                self.seen = page.up_list.iter().map(|u| u.mid).collect();
            } else if self.offset.is_none() {
                // 基线的 `_offset` 为 null 时下一次又是首屏；它同时已判到底，
                // 不会再翻页。这里落成空串，免得「到底」后被当成首屏重发。
                self.offset = Some(String::new());
            }
        } else {
            if self.show_all {
                self.page += 1;
                page.up_list.retain(|u| !self.seen.contains(&u.mid));
            }
            if self.offset.is_none() {
                self.offset = Some(String::new());
            }
        }
        page
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn user(mid: i64) -> DynUpUser {
        DynUpUser {
            mid,
            ..Default::default()
        }
    }

    fn page(mids: &[i64], has_more: Option<bool>, offset: Option<&str>) -> DynUpPage {
        DynUpPage {
            up_list: mids.iter().copied().map(user).collect(),
            has_more,
            offset: offset.map(str::to_owned),
            ..Default::default()
        }
    }

    #[test]
    fn default_mode_follows_uplist_cursor() {
        let mut c = DynUpCursor::new(false);
        assert_eq!(c.next_request(), Some(DynUpRequest::Portal));
        let out = c.apply(page(&[1, 2], Some(true), Some("o1")));
        assert_eq!(out.up_list.len(), 2);
        assert_eq!(
            c.next_request(),
            Some(DynUpRequest::UpList {
                offset: "o1".to_owned()
            })
        );
        // 默认模式不去重。
        let out = c.apply(page(&[2, 3], Some(true), Some("o2")));
        assert_eq!(out.up_list.len(), 2);
        assert!(!c.end);
        let _ = c.apply(page(&[4], Some(false), Some("o3")));
        assert!(c.end);
        assert_eq!(c.next_request(), None);
    }

    #[test]
    fn default_mode_ends_on_empty_offset() {
        let mut c = DynUpCursor::new(false);
        let _ = c.apply(page(&[1], Some(true), Some("")));
        assert!(c.end);
        assert_eq!(c.next_request(), None);

        let mut c = DynUpCursor::new(false);
        let _ = c.apply(page(&[1], Some(true), None));
        assert!(c.end);
        assert_eq!(c.next_request(), None);
    }

    #[test]
    fn show_all_mode_pages_followings_and_dedups_against_first_page() {
        let mut c = DynUpCursor::new(true);
        assert_eq!(c.next_request(), Some(DynUpRequest::Portal));
        // 首屏的 has_more / offset 在全部模式下不看。
        let _ = c.apply(page(&[1, 2], Some(false), None));
        assert!(!c.end);
        assert_eq!(c.next_request(), Some(DynUpRequest::Followings { page: 1 }));
        let out = c.apply(page(&[2, 3, 1, 4], None, None));
        assert_eq!(
            out.up_list.iter().map(|u| u.mid).collect::<Vec<_>>(),
            [3, 4]
        );
        assert_eq!(c.next_request(), Some(DynUpRequest::Followings { page: 2 }));
        // 只比首屏：第一页翻到的 3 在第二页仍会出现。
        let out = c.apply(page(&[3, 5], None, None));
        assert_eq!(
            out.up_list.iter().map(|u| u.mid).collect::<Vec<_>>(),
            [3, 5]
        );
        // 原页为空才到底；去重后为空不算。
        let out = c.apply(page(&[1], None, None));
        assert!(out.up_list.is_empty());
        assert!(!c.end);
        let _ = c.apply(page(&[], None, None));
        assert!(c.end);
        assert_eq!(c.next_request(), None);
    }

    #[test]
    fn show_all_mode_ends_when_first_page_empty() {
        let mut c = DynUpCursor::new(true);
        let _ = c.apply(page(&[], Some(true), Some("x")));
        assert!(c.end);
        assert_eq!(c.next_request(), None);
    }

    #[test]
    fn refresh_resets() {
        let c = DynUpCursor::new(true);
        assert_eq!(c.page, 1);
        assert!(c.seen.is_empty());
        assert!(c.is_first());
    }
}
