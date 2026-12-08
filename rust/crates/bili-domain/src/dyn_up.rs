//! 动态页 UP 主横条的模型与翻页规则（#486）。
//!
//! 对应基线 `v0.1.0:lib/models/dynamics/up.dart` 与 `v0.1.0:lib/pages/dynamics/controller.dart`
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

use crate::dyn_card::DynTab;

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

// ======================================== 点横条里的人

/// 横条里「全部动态」那一项的 mid（基线 `mid: -1`）；也是「还没选过 UP」时
/// 当前项与 UP 标签 `host_mid` 的初值。
pub const ALL_MID: i64 = -1;

/// 点横条里的一项之后宿主该做的事（基线 `DynamicsController.onSelectUp`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct DynUpSelect {
    /// 切到哪个标签：「全部动态」→ 全部，其余 → UP。
    pub tab: DynTab,
    /// 之后的当前项（高亮 / 半透明按它算，见 [`up_item_dimmed`]）。
    pub current_mid: i64,
    /// 之后 UP 标签的 `host_mid`。
    pub host_mid: i64,
    /// UP 标签换了人：回顶并按新 `host_mid` 重取。
    pub reload_up: bool,
    /// 再点当前项：切过去的那个标签回顶并重取。
    pub reload_tab: bool,
    /// 再点「全部动态」：横条也从首屏重取（基线 `singleRefresh`）。
    pub refresh_panel: bool,
}

/// 点横条里的一项（直播中的 UP 除外，那是进直播间）。
///
/// - 点的就是当前项：切到它的标签，那个标签回顶重取；是「全部动态」时
///   横条也重取；
/// - 点了别的 UP：UP 标签换成他、回顶重取，切到 UP 标签；
/// - 点了「全部动态」：只切回全部标签，不重取。
#[must_use]
pub fn select_up(current_mid: i64, host_mid: i64, mid: i64) -> DynUpSelect {
    let tab = if mid == ALL_MID {
        DynTab::All
    } else {
        DynTab::Up
    };
    if current_mid == mid {
        return DynUpSelect {
            tab,
            current_mid,
            host_mid,
            reload_up: false,
            reload_tab: true,
            refresh_panel: mid == ALL_MID,
        };
    }
    let up = mid != ALL_MID;
    DynUpSelect {
        tab,
        current_mid: mid,
        host_mid: if up { mid } else { host_mid },
        reload_up: up,
        reload_tab: false,
        refresh_panel: false,
    }
}

/// 横条里这一项要不要画成半透明（基线 `Opacity(isCurrent ? 1 : 0.6)`）：
/// 直播中的 UP 恒不透明；还停在「全部动态」时全都不透明；否则只有当前项
/// 不透明。
#[must_use]
pub fn up_item_dimmed(current_mid: i64, mid: i64, live: bool) -> bool {
    !(live || current_mid == mid || current_mid == ALL_MID)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn select_other_up_switches_up_tab() {
        let s = select_up(ALL_MID, ALL_MID, 42);
        assert_eq!(s.tab, DynTab::Up);
        assert_eq!((s.current_mid, s.host_mid), (42, 42));
        assert!(s.reload_up && !s.reload_tab && !s.refresh_panel);
        // 从一个 UP 换到另一个。
        let s = select_up(42, 42, 7);
        assert_eq!((s.current_mid, s.host_mid), (7, 7));
        assert!(s.reload_up);
    }

    #[test]
    fn select_all_keeps_host_mid() {
        let s = select_up(42, 42, ALL_MID);
        assert_eq!(s.tab, DynTab::All);
        assert_eq!((s.current_mid, s.host_mid), (ALL_MID, 42));
        assert!(!s.reload_up && !s.reload_tab && !s.refresh_panel);
    }

    #[test]
    fn select_current_reloads() {
        let s = select_up(42, 42, 42);
        assert_eq!(s.tab, DynTab::Up);
        assert!(s.reload_tab && !s.reload_up && !s.refresh_panel);
        let s = select_up(ALL_MID, 42, ALL_MID);
        assert_eq!(s.tab, DynTab::All);
        assert_eq!(s.host_mid, 42);
        assert!(s.reload_tab && s.refresh_panel && !s.reload_up);
    }

    #[test]
    fn dimmed_rule() {
        assert!(!up_item_dimmed(ALL_MID, 5, false));
        assert!(!up_item_dimmed(5, 5, false));
        assert!(up_item_dimmed(5, 6, false));
        assert!(up_item_dimmed(5, ALL_MID, false));
        assert!(!up_item_dimmed(5, 6, true));
    }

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
