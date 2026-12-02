//! 动态页其余只读接口的 FRB 导出（#486）：UP 主横条、动态详情、空间动态、
//! 空间动态搜索。
//!
//! 规则在 `bili_domain::dyn_up` / `bili_domain::dyn_card`，请求与解析在
//! `bili_api::dyn_read`。

use bili_api::dyn_read::{self as api, DynDetailKey};
use bili_domain::dyn_card::{DynFeedFilter, DynFilterSettings, DynTab};
use bili_domain::dyn_up as domain;
use bili_domain::error::{DomainError, ErrorKind};
use bili_protocol::risk::{RiskTokens, SystemEntropy};
use flutter_rust_bridge::frb;

use crate::api::dyn_feed::{DynFeedData, DynFeedResult};
use crate::api::{dynamic::DynamicReadContext, init};

fn flatten<T>(
    joined: Result<Result<T, DomainError>, tokio::task::JoinError>,
    what: &str,
) -> Result<T, DomainError> {
    joined.unwrap_or_else(|_| {
        Err(DomainError::new(
            ErrorKind::Protocol,
            format!("{what}工作任务未完成"),
        ))
    })
}

// ======================================== UP 主横条

/// 横条翻页状态（`bili_domain::dyn_up::DynUpCursor`）。宿主原样存着、下次
/// 原样传回；只读 `end` 决定还要不要翻页。
#[derive(Debug, Clone)]
pub struct DynUpCursor {
    pub show_all: bool,
    pub offset: Option<String>,
    pub page: i64,
    pub end: bool,
    pub seen: Vec<i64>,
}

impl From<domain::DynUpCursor> for DynUpCursor {
    fn from(c: domain::DynUpCursor) -> Self {
        Self {
            show_all: c.show_all,
            offset: c.offset,
            page: c.page,
            end: c.end,
            seen: c.seen,
        }
    }
}

impl From<DynUpCursor> for domain::DynUpCursor {
    fn from(c: DynUpCursor) -> Self {
        Self {
            show_all: c.show_all,
            offset: c.offset,
            page: c.page,
            end: c.end,
            seen: c.seen,
        }
    }
}

/// 刷新后的初始游标。`show_all` 对应设置项「显示全部关注的 UP」。
#[frb(sync)]
#[must_use]
pub fn dyn_up_cursor_new(show_all: bool) -> DynUpCursor {
    domain::DynUpCursor::new(show_all).into()
}

/// 点横条里一项之后该做的事（`bili_domain::dyn_up::DynUpSelect`）。
#[derive(Debug, Clone)]
pub struct DynUpSelect {
    /// 切到哪个标签：`DynamicsTabType` 的下标（0 全部、4 UP）。
    pub tab_index: i32,
    pub current_mid: i64,
    pub host_mid: i64,
    /// UP 标签换了人：回顶并重取。
    pub reload_up: bool,
    /// 再点当前项：切过去的那个标签回顶并重取。
    pub reload_tab: bool,
    /// 再点「全部动态」：横条也从首屏重取。
    pub refresh_panel: bool,
}

/// 点横条里的一项（直播中的 UP 除外）。`mid` 为 -1 是「全部动态」。
#[frb(sync)]
#[must_use]
pub fn dyn_up_select(current_mid: i64, host_mid: i64, mid: i64) -> DynUpSelect {
    let s = domain::select_up(current_mid, host_mid, mid);
    DynUpSelect {
        tab_index: match s.tab {
            DynTab::All => 0,
            DynTab::Video => 1,
            DynTab::Pgc => 2,
            DynTab::Article => 3,
            DynTab::Up => 4,
        },
        current_mid: s.current_mid,
        host_mid: s.host_mid,
        reload_up: s.reload_up,
        reload_tab: s.reload_tab,
        refresh_panel: s.refresh_panel,
    }
}

/// 横条里这一项要不要画成半透明（`bili_domain::dyn_up::up_item_dimmed`）。
#[frb(sync)]
#[must_use]
pub fn dyn_up_item_dimmed(current_mid: i64, mid: i64, is_live: bool) -> bool {
    domain::up_item_dimmed(current_mid, mid, is_live)
}

/// 横条里的一个人。`is_live` 时 `room_id` 等几项才有值。
#[derive(Debug, Clone)]
pub struct DynUpUser {
    pub mid: i64,
    pub uname: Option<String>,
    pub face: Option<String>,
    pub has_update: Option<bool>,
    pub is_live: bool,
    pub room_id: Option<i64>,
    pub title: Option<String>,
    pub jump_url: Option<String>,
}

impl From<domain::DynUpUser> for DynUpUser {
    fn from(u: domain::DynUpUser) -> Self {
        let live = u.live;
        Self {
            mid: u.mid,
            uname: u.uname,
            face: u.face,
            has_update: u.has_update,
            is_live: live.is_some(),
            room_id: live.as_ref().and_then(|l| l.room_id),
            title: live.as_ref().and_then(|l| l.title.clone()),
            jump_url: live.and_then(|l| l.jump_url),
        }
    }
}

/// 横条的一页（已去重）。
#[derive(Debug, Clone)]
pub struct DynUpPanelData {
    /// 这是首屏：宿主整体替换；否则把 `up_list` 追加到已有列表后面。
    pub first: bool,
    /// 直播中的人数；只有首屏有。
    pub live_count: Option<i64>,
    pub live_users: Vec<DynUpUser>,
    pub up_list: Vec<DynUpUser>,
    /// 推进后的游标，下次原样传回。
    pub cursor: DynUpCursor,
}

#[derive(Debug, Clone)]
pub struct DynUpPanelResult {
    /// 已到底时为 `None` 且没有错误。
    pub data: Option<DynUpPanelData>,
    pub error_kind: Option<String>,
    pub error_detail: Option<String>,
    pub error_code: Option<i64>,
}

/// 按游标取横条的下一页。`vmid` 是当前登录账号的 mid（只有「显示全部
/// 关注的 UP」模式翻页时用）。失败时游标不变，宿主保留旧游标即可。
pub async fn dyn_up_panel(
    context: DynamicReadContext,
    cursor: DynUpCursor,
    vmid: i64,
) -> DynUpPanelResult {
    let (ctx, transport) = context.into_request();
    let mut cursor: domain::DynUpCursor = cursor.into();
    let first = cursor.is_first();
    let joined = init::runtime()
        .spawn(async move {
            let page = api::fetch_up_panel(&transport, &ctx, &mut cursor, vmid).await?;
            Ok::<_, DomainError>((page, cursor))
        })
        .await;
    match flatten(joined, "UP 主横条") {
        Ok((Some(page), cursor)) => DynUpPanelResult {
            data: Some(DynUpPanelData {
                first,
                live_count: page.live_count,
                live_users: page.live_users.into_iter().map(Into::into).collect(),
                up_list: page.up_list.into_iter().map(Into::into).collect(),
                cursor: cursor.into(),
            }),
            error_kind: None,
            error_detail: None,
            error_code: None,
        },
        Ok((None, _)) => DynUpPanelResult {
            data: None,
            error_kind: None,
            error_detail: None,
            error_code: None,
        },
        Err(e) => DynUpPanelResult {
            data: None,
            error_kind: Some(e.kind().to_string()),
            error_detail: Some(e.detail().to_owned()),
            error_code: e.code(),
        },
    }
}

// ======================================== 动态详情

/// 详情按 `id` 取，或按 `rid`（+ `dyn_type`）取；两者都给时用 `id`。
#[derive(Debug, Clone)]
pub struct DynDetailQuery {
    pub id: Option<String>,
    pub rid: Option<String>,
    pub dyn_type: Option<i64>,
    /// 已登录且不是「清掉 Cookie 看看别人能不能看到」时传。
    pub csrf: Option<String>,
}

/// 一条动态详情。
#[derive(Debug, Clone)]
pub struct DynDetailData {
    pub id_str: Option<String>,
    /// 原始 JSON。**过渡用**：详情页还在吃 `DynamicItemModel`（同
    /// `DynFeedItem::raw_json`，随 #487 / #488 删）。
    pub raw_json: String,
    /// 该进图文阅读页而不是动态详情页（评论区类型 12）。
    pub opens_as_article: bool,
}

#[derive(Debug, Clone)]
pub struct DynDetailResult {
    pub data: Option<DynDetailData>,
    pub error_kind: Option<String>,
    pub error_detail: Option<String>,
    pub error_code: Option<i64>,
}

impl DynDetailResult {
    fn error(e: &DomainError) -> Self {
        Self {
            data: None,
            error_kind: Some(e.kind().to_string()),
            error_detail: Some(e.detail().to_owned()),
            error_code: e.code(),
        }
    }
}

/// 动态详情（`/x/polymer/web-dynamic/v1/detail`）。
pub async fn dyn_detail(context: DynamicReadContext, query: DynDetailQuery) -> DynDetailResult {
    let key = match (query.id, query.rid) {
        (Some(id), _) => DynDetailKey::Id(id),
        (None, Some(rid)) => DynDetailKey::Rid {
            rid,
            dyn_type: query.dyn_type,
        },
        (None, None) => {
            return DynDetailResult::error(&DomainError::new(ErrorKind::Protocol, "动态 id 缺失"));
        }
    };
    let csrf = query.csrf;
    let (ctx, transport) = context.into_request();
    let joined = init::runtime()
        .spawn(async move { api::fetch_detail(&transport, &ctx, &key, csrf.as_deref()).await })
        .await;
    match flatten(joined, "动态详情") {
        Ok(d) => DynDetailResult {
            data: Some(DynDetailData {
                id_str: d.card.id_str.clone(),
                opens_as_article: d.card.opens_as_article(),
                raw_json: d.raw,
            }),
            error_kind: None,
            error_detail: None,
            error_code: None,
        },
        Err(e) => DynDetailResult::error(&e),
    }
}

/// 动态详情的评论区（`bili_domain::dyn_card::reply_target`）。
#[derive(Debug, Clone, Copy)]
pub struct DynReplyTarget {
    pub oid: i64,
    pub reply_type: i64,
}

/// 卡片 `basic` 的 `comment_type` / `comment_id_str` 能不能直接打开评论区；
/// `None` 时宿主按 id 取一次详情，再用详情的这两个字段判一次（#494）。
#[frb(sync)]
#[must_use]
pub fn dyn_reply_target(
    comment_type: Option<i64>,
    comment_id_str: Option<String>,
) -> Option<DynReplyTarget> {
    bili_domain::dyn_card::reply_target(comment_type, comment_id_str.as_deref()).map(|t| {
        DynReplyTarget {
            oid: t.oid,
            reply_type: t.kind,
        }
    })
}

/// 动态详情页里点顶部那张卡还跳不跳（`dyn_card::opens_from_detail`）。
/// `dyn_type` 是 `type` 原文。
#[frb(sync)]
#[must_use]
pub fn dyn_opens_from_detail(dyn_type: String) -> bool {
    bili_domain::dyn_card::opens_from_detail(bili_domain::dyn_card::DynType::parse(&dyn_type))
}

// ======================================== 空间动态与空间搜索

/// 空间动态 / 动态搜索的过滤设置：同关注动态流的屏蔽词与带货，不按临时
/// 屏蔽过滤（基线这两处不传 `tempBannedList`）。
fn space_filter(ban_word: String, anti_goods: bool) -> Result<DynFeedFilter, DomainError> {
    DynFeedFilter::compile(
        &DynFilterSettings {
            ban_word,
            anti_goods,
            temp_banned: Vec::new(),
        },
        DynTab::All,
    )
}

fn feed_result(r: Result<bili_api::dyn_feed::DynFeedRaw, DomainError>) -> DynFeedResult {
    match r {
        Ok(raw) => DynFeedResult {
            data: Some(DynFeedData::from_raw(raw)),
            error_kind: None,
            error_detail: None,
            error_code: None,
        },
        Err(e) => DynFeedResult::error(&e),
    }
}

/// 空间动态一页（`/x/polymer/web-dynamic/v1/feed/space`），已过滤、已自动
/// 续取。`context` 要带 WBI `mixin_key` 与 `wts`。`offset` 首页传空串。
pub async fn space_dynamic(
    context: DynamicReadContext,
    mid: i64,
    offset: String,
    ban_word: String,
    anti_goods: bool,
) -> DynFeedResult {
    let filter = match space_filter(ban_word, anti_goods) {
        Ok(f) => f,
        Err(e) => return DynFeedResult::error(&e),
    };
    let (ctx, transport, mixin_key, wts) = context.into_signed();
    let joined = init::runtime()
        .spawn(async move {
            api::fetch_space(
                &transport,
                &ctx,
                mid,
                offset,
                &filter,
                &mixin_key,
                wts,
                || RiskTokens::generate(&mut SystemEntropy),
            )
            .await
        })
        .await;
    feed_result(flatten(joined, "空间动态"))
}

/// 空间动态搜索一页（`/x/polymer/web-dynamic/v1/feed/space/search`），已
/// 过滤，不自动续取。`offset` 首页传空串。
pub async fn space_dynamic_search(
    context: DynamicReadContext,
    mid: i64,
    page: i64,
    offset: String,
    keyword: String,
    ban_word: String,
    anti_goods: bool,
) -> DynFeedResult {
    let filter = match space_filter(ban_word, anti_goods) {
        Ok(f) => f,
        Err(e) => return DynFeedResult::error(&e),
    };
    let (ctx, transport) = context.into_request();
    let joined = init::runtime()
        .spawn(async move {
            api::fetch_space_search(&transport, &ctx, mid, page, &offset, &keyword, &filter).await
        })
        .await;
    feed_result(flatten(joined, "动态搜索"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_round_trips() {
        let c = dyn_up_cursor_new(true);
        assert!(c.show_all);
        assert_eq!(c.page, 1);
        assert!(c.offset.is_none());
        let back: domain::DynUpCursor = c.into();
        assert_eq!(back, domain::DynUpCursor::new(true));
    }

    #[test]
    fn live_user_maps_fields() {
        let u: DynUpUser = domain::DynUpUser {
            mid: 3,
            live: Some(domain::DynUpLive {
                room_id: Some(9),
                ..Default::default()
            }),
            ..Default::default()
        }
        .into();
        assert!(u.is_live);
        assert_eq!(u.room_id, Some(9));
    }
}
