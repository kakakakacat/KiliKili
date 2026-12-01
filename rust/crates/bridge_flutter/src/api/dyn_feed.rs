//! 关注动态流、动态卡片「点开去哪」与折叠的 FRB 导出（#485）。
//!
//! 规则在 `bili_domain::dyn_card`，请求与解析在 `bili_api::dyn_feed`。

use bili_api::dyn_feed;
use bili_domain::dyn_card::{self as domain, DynFeedFilter, DynFilterSettings, DynTab};
use bili_domain::error::{DomainError, ErrorKind};
use flutter_rust_bridge::frb;

use crate::api::{dynamic::DynamicReadContext, init};

/// 一次关注动态流请求。
#[derive(Debug, Clone)]
pub struct DynFeedQuery {
    /// 标签下标，顺序同 `DynamicsTabType`：全部 / 投稿 / 番剧 / 专栏 / UP。
    pub tab: i32,
    /// UP 标签要看的人。
    pub host_mid: Option<i64>,
    pub offset: Option<String>,
    /// 动态关键词过滤（用户正则，忽略大小写），空串关闭。
    pub ban_word: String,
    /// 屏蔽带货动态。
    pub anti_goods: bool,
    /// 本次会话临时屏蔽的 UP 主。
    pub temp_banned: Vec<i64>,
}

/// 过滤后留下的一条动态。
#[derive(Debug, Clone)]
pub struct DynFeedItem {
    pub id_str: Option<String>,
    /// 原始 JSON。**过渡用**：Flutter 卡片组件还在吃 `DynamicItemModel`，
    /// 它另有详情 / 话题 / 空间动态等生产者（#486、#488），随它们一起删。
    pub raw_json: String,
    /// 被折叠，等「展开」才显示。
    pub hidden: bool,
}

#[derive(Debug, Clone)]
pub struct DynFeedData {
    pub items: Vec<DynFeedItem>,
    pub offset: Option<String>,
    pub has_more: Option<bool>,
    /// 总条数。只有空间动态搜索给（#486），其余为 `None`。
    pub total: Option<i64>,
}

impl DynFeedData {
    /// 已过滤的一页 → 导出结构。空间动态 / 动态搜索（#486）共用。
    pub(crate) fn from_raw(raw: dyn_feed::DynFeedRaw) -> Self {
        Self {
            items: raw
                .page
                .items
                .iter()
                .zip(raw.raw_items)
                .map(|(card, raw_json)| DynFeedItem {
                    id_str: card.id_str.clone(),
                    raw_json,
                    hidden: card.is_hidden(),
                })
                .collect(),
            offset: raw.page.offset,
            has_more: raw.page.has_more,
            total: raw.page.total,
        }
    }
}

#[derive(Debug, Clone)]
pub struct DynFeedResult {
    pub data: Option<DynFeedData>,
    pub error_kind: Option<String>,
    pub error_detail: Option<String>,
    pub error_code: Option<i64>,
}

impl DynFeedResult {
    pub(crate) fn error(error: &DomainError) -> Self {
        Self {
            data: None,
            error_kind: Some(error.kind().to_string()),
            error_detail: Some(error.detail().into()),
            error_code: error.code(),
        }
    }
}

/// 关注动态流（`/x/polymer/web-dynamic/v1/feed/all`），已过滤、已自动续取。
pub async fn follow_feed(context: DynamicReadContext, query: DynFeedQuery) -> DynFeedResult {
    let tab = DynTab::from_index(query.tab);
    let settings = DynFilterSettings {
        ban_word: query.ban_word,
        anti_goods: query.anti_goods,
        temp_banned: query.temp_banned,
    };
    let filter = match DynFeedFilter::compile(&settings, tab) {
        Ok(filter) => filter,
        Err(error) => return DynFeedResult::error(&error),
    };
    let (ctx, transport) = context.into_request();
    let host_mid = query.host_mid;
    let offset = query.offset;
    let result = init::runtime()
        .spawn(async move {
            dyn_feed::fetch_feed_all(&transport, &ctx, tab, host_mid, offset, &filter).await
        })
        .await
        .unwrap_or_else(|_| {
            Err(DomainError::new(
                ErrorKind::Protocol,
                "关注动态工作任务未完成",
            ))
        });
    match result {
        Ok(raw) => DynFeedResult {
            data: Some(DynFeedData::from_raw(raw)),
            error_kind: None,
            error_detail: None,
            error_code: None,
        },
        Err(error) => DynFeedResult::error(&error),
    }
}

/// 点「展开」后要变为可见的下标（紧跟其后的 `ids_len` 条，截到末尾）。
#[frb(sync)]
#[must_use]
pub fn dyn_unfold_range(index: u32, ids_len: u32, len: u32) -> Vec<u32> {
    let range = domain::unfold_range(index as usize, ids_len as usize, len as usize);
    range.filter_map(|i| u32::try_from(i).ok()).collect()
}

/// 稿件 / 合集 / 番剧 / 课程卡上「点开去哪」要用的几项。
#[derive(Debug, Clone, Default)]
pub struct DynOpenArchive {
    pub id: Option<i64>,
    pub aid: Option<i64>,
    pub bvid: Option<String>,
    pub cover: Option<String>,
    pub title: Option<String>,
    pub jump_url: Option<String>,
    pub archive_type: Option<i64>,
    pub epid: Option<i64>,
}

impl DynOpenArchive {
    fn into_domain(self) -> domain::DynArchive {
        domain::DynArchive {
            id: self.id,
            aid: self.aid,
            bvid: self.bvid,
            cover: self.cover,
            title: self.title,
            jump_url: self.jump_url,
            archive_type: self.archive_type,
            epid: self.epid,
            ..Default::default()
        }
    }
}

/// 点开去哪的输入（`bili_domain::dyn_card::DynOpenInput`）。
#[derive(Debug, Clone, Default)]
pub struct DynOpenInput {
    /// `DYNAMIC_TYPE_*` 原文。
    pub dyn_type: String,
    pub id_str: Option<String>,
    pub comment_type: Option<i64>,
    pub link_folded: bool,
    pub archive: Option<DynOpenArchive>,
    pub ugc_season: Option<DynOpenArchive>,
    pub pgc: Option<DynOpenArchive>,
    pub courses: Option<DynOpenArchive>,
    pub live_id: Option<i64>,
    pub live_rcmd_room_id: Option<i64>,
    pub subscription_room_id: Option<i64>,
    pub medialist_id: Option<String>,
    pub medialist_cover: Option<String>,
    pub medialist_jump_url: Option<String>,
    /// 卡片上有收藏夹（哪怕各字段都空）。
    pub has_medialist: bool,
}

/// 点开去哪的种类（`bili_domain::dyn_card::DynOpenKind`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DynOpenKind {
    Detail,
    DetailById,
    Opus,
    Article,
    Video,
    UgcSeason,
    PgcEp,
    LiveRoom,
    FavDetail,
    Web,
    Pugv,
    Unsupported,
    Nothing,
}

impl From<domain::DynOpenKind> for DynOpenKind {
    fn from(kind: domain::DynOpenKind) -> Self {
        use domain::DynOpenKind as K;
        match kind {
            K::Detail => Self::Detail,
            K::DetailById => Self::DetailById,
            K::Opus => Self::Opus,
            K::Article => Self::Article,
            K::Video => Self::Video,
            K::UgcSeason => Self::UgcSeason,
            K::PgcEp => Self::PgcEp,
            K::LiveRoom => Self::LiveRoom,
            K::FavDetail => Self::FavDetail,
            K::Web => Self::Web,
            K::Pugv => Self::Pugv,
            K::Unsupported => Self::Unsupported,
            K::Nothing => Self::Nothing,
        }
    }
}

/// 点开去哪的结果，只有与 `kind` 相关的字段有值。
#[derive(Debug, Clone)]
pub struct DynOpenTarget {
    pub kind: DynOpenKind,
    pub id: Option<String>,
    pub bvid: Option<String>,
    pub aid: Option<i64>,
    pub cover: Option<String>,
    pub title: Option<String>,
    /// 稿件其实是番剧：宿主先按 `url` 等尝试番剧跳转，不成再进视频页。
    pub try_pgc: bool,
    pub url: Option<String>,
    pub room_id: Option<i64>,
    pub ep_id: Option<i64>,
    pub season_id: Option<i64>,
    pub media_id: Option<String>,
}

/// 卡片点开去哪。`force_detail` 对应基线 `isPush`（点评论等直接进详情）。
#[frb(sync)]
#[must_use]
pub fn dyn_open_target(input: DynOpenInput, force_detail: bool) -> DynOpenTarget {
    let medialist = input.has_medialist.then(|| domain::DynMedialist {
        id: input.medialist_id,
        cover: input.medialist_cover,
        jump_url: input.medialist_jump_url,
        ..Default::default()
    });
    let input = domain::DynOpenInput {
        dyn_type: input.dyn_type,
        id_str: input.id_str,
        comment_type: input.comment_type,
        link_folded: input.link_folded,
        archive: input.archive.map(DynOpenArchive::into_domain),
        ugc_season: input.ugc_season.map(DynOpenArchive::into_domain),
        pgc: input.pgc.map(DynOpenArchive::into_domain),
        courses: input.courses.map(DynOpenArchive::into_domain),
        live_id: input.live_id,
        live_rcmd_room_id: input.live_rcmd_room_id,
        subscription_room_id: input.subscription_room_id,
        medialist,
    };
    let t = domain::open_target(&input, force_detail);
    DynOpenTarget {
        kind: t.kind.into(),
        id: t.id,
        bvid: t.bvid,
        aid: t.aid,
        cover: t.cover,
        title: t.title,
        try_pgc: t.try_pgc,
        url: t.url,
        room_id: t.room_id,
        ep_id: t.ep_id,
        season_id: t.season_id,
        media_id: t.media_id,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn unfold_range_is_clamped() {
        assert_eq!(dyn_unfold_range(1, 2, 10), vec![2, 3]);
        assert_eq!(dyn_unfold_range(9, 2, 10), Vec::<u32>::new());
    }

    #[test]
    fn open_target_maps_fields() {
        let t = dyn_open_target(
            DynOpenInput {
                dyn_type: "DYNAMIC_TYPE_MEDIALIST".to_owned(),
                has_medialist: true,
                medialist_id: Some("9".to_owned()),
                medialist_jump_url: Some(
                    "https://www.bilibili.com/medialist/detail/ml9".to_owned(),
                ),
                ..Default::default()
            },
            false,
        );
        assert_eq!(t.kind, DynOpenKind::FavDetail);
        assert_eq!(t.media_id.as_deref(), Some("9"));
    }
}
