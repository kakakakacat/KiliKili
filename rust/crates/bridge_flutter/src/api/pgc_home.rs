//! 首页「番剧」「影视」标签参数的 Dart 导出（#343）。表本身在
//! `bili_domain::pgc_home`。

use bili_domain::pgc_home::PgcHomeTab as Domain;
use flutter_rust_bridge::frb;

/// 首页的两个 PGC 标签。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PgcHomeTab {
    Bangumi,
    Cinema,
}

/// 一个标签按协议要用的取值。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PgcHomeTabInfo {
    /// 推荐网格的 `index_type`；为空表示不传。
    pub index_type: Option<i64>,
    /// 「最近追番 / 追剧」列表的 `type`。
    pub follow_type: i64,
    /// 有没有追番时间表（宿主的显示开关另算）。
    pub has_timeline: bool,
}

/// 查一个标签的参数。纯查表，同步调用。
#[frb(sync)]
#[must_use]
pub fn pgc_home_tab_info(tab: PgcHomeTab) -> PgcHomeTabInfo {
    let tab = match tab {
        PgcHomeTab::Bangumi => Domain::Bangumi,
        PgcHomeTab::Cinema => Domain::Cinema,
    };
    PgcHomeTabInfo {
        index_type: tab.index_type(),
        follow_type: tab.follow_type(),
        has_timeline: tab.has_timeline(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cinema_has_index_type_and_no_timeline() {
        let c = pgc_home_tab_info(PgcHomeTab::Cinema);
        assert_eq!(
            (c.index_type, c.follow_type, c.has_timeline),
            (Some(102), 2, false)
        );
        let b = pgc_home_tab_info(PgcHomeTab::Bangumi);
        assert_eq!(
            (b.index_type, b.follow_type, b.has_timeline),
            (None, 1, true)
        );
    }
}
