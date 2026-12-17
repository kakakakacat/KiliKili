//! 直播只读接口的领域实体（S11a 第一、二批 / issue #61）。
//!
//! 覆盖：分区列表（全部分区、某一级分区下的二级分区、收藏分区）、
//! 列表页（首页推荐、分区二级列表、关注的直播）、H5 房间信息，
//! 以及取流（`liveRoomInfo` 的 `playurl_info`，第二批）。
//!
//! **不在本模块**：
//! - 弹幕长连接（S11b / issue #62）——见 `live_danmaku` 与 ADR-014；
//! - 发弹幕、屏蔽词、点赞上报等写操作的请求——在 `bili_api::live_write`
//!   （#563）；它们用到的举报理由表放在本模块末尾。
//!
//! ## 为什么卡片只有一个类型
//!
//! 基线里首页推荐的列表元素是 `LiveCardList`（外面套一层 `card_data`），
//! 分区二级列表的元素是 `CardLiveItem`（直接就是卡片），于是渲染处要写
//! `if (item is LiveCardList) item.cardData!.smallCardV1! else item` 这样
//! 的运行时类型判断。两者在协议上是同一张卡片，只是一个多包了两层。
//! 这里在解析时就把壳拆掉，两条接口都产出 [`LiveRoomCard`]。

use serde::Serialize;

use crate::reply_action::ReportReason;
use crate::video_feed::FeedFilter;

/// 直播分区。
///
/// `id` 与 `parent_id` 在基线里是 `dynamic`——不同接口给的 JSON 类型不
/// 一致（见 `bili-api` 侧 `number_or_string` 的说明）。这里统一成 `i64`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveArea {
    pub id: i64,
    pub name: Option<String>,
    pub pic: Option<String>,
    pub parent_id: i64,
    pub parent_name: Option<String>,
}

/// 一级分区及其下的二级分区。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveAreaGroup {
    /// 基线缺失时取空串（`json['name'] ?? ''`），这里照搬：分组标题是
    /// TabBar 的文字，`null` 与空串在界面上没有区别。
    pub name: String,
    pub areas: Vec<LiveArea>,
}

/// 直播间卡片。首页推荐、分区二级列表、分区入口、关注区块共用。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveRoomCard {
    pub roomid: Option<i64>,
    pub uid: Option<i64>,
    pub uname: Option<String>,
    pub face: Option<String>,
    pub cover: Option<String>,
    /// 基线是个 getter：`_systemCover ?? cover`，且 `system_cover` 为空串
    /// 时按缺失处理。回落在解析时就做掉——留给宿主会变成
    /// 「每个调用点自己记得回落」，迟早漏一处。
    pub system_cover: Option<String>,
    pub title: Option<String>,
    pub area_name: Option<String>,
    pub area_v2_id: Option<i64>,
    pub area_v2_parent_id: Option<i64>,
    /// 基线 `watched_show.text_large`，形如「1.2万人看过」。
    pub watched_text: Option<String>,
    pub feedback: Vec<LiveFeedback>,
}

/// 卡片上的「不感兴趣」反馈入口。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveFeedback {
    pub title: Option<String>,
    pub subtitle: Option<String>,
    /// 响应里的键是 `type`，Rust 的关键字，故改名。
    pub kind: Option<String>,
    pub reasons: Vec<LiveFeedbackReason>,
}

/// 反馈里的一条理由。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveFeedbackReason {
    pub id: Option<i64>,
    pub name: Option<String>,
    pub id_type: Option<String>,
    pub reason_id: Option<i64>,
}

/// 直播首页推荐的一屏。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveIndexPage {
    /// `card_type == "small_card_v1"` 的那些卡片，即正文列表。
    pub cards: Vec<LiveRoomCard>,
    /// 基线是 `has_more == 0` 判结束，这里直接给布尔。
    pub has_more: bool,
    /// `card_type == "my_idol_v1"`。未登录或没有关注时为 `None`。
    pub follow: Option<LiveFollowSection>,
    /// `card_type == "area_entrance_v3"`，即顶部那排分区入口。
    ///
    /// 服务端不下发时回落到 [`default_area_entrance`]，与基线的
    /// `areaItem ??= LiveCardList.kAreaEntrance` 一致——这排入口是整页
    /// 的导航骨架，缺了页面就只剩一个「推荐」。
    pub area_entrance: Vec<LiveRoomCard>,
}

/// 首页的「我的关注」区块。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveFollowSection {
    /// 正在直播的关注数。基线缺失时按 0 算。
    pub total_count: i64,
    pub items: Vec<LiveRoomCard>,
}

/// 分区二级列表的一屏。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveSecondPage {
    /// 该分区的总房间数，用于判断是否已到末页。
    pub count: Option<i64>,
    pub cards: Vec<LiveRoomCard>,
    pub tags: Vec<LiveSecondTag>,
}

/// 分区二级列表的排序标签。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveSecondTag {
    pub name: Option<String>,
    pub sort_type: Option<String>,
}

/// 「我的关注」整页（与首页的关注区块不是同一条接口）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveFollowingPage {
    pub title: Option<String>,
    pub page_size: Option<i64>,
    pub total_page: Option<i64>,
    /// **只含正在直播的**。基线在 `fromJson` 里就按
    /// `live_status == 1` 过滤掉了未开播的，这里照搬：分页的
    /// `page_size` 是服务端按未过滤的条数给的，过滤放到 UI 会让
    /// 「这一页只有两条」看起来像加载失败。
    pub items: Vec<LiveFollowItem>,
    pub count: Option<i64>,
    pub live_count: Option<i64>,
}

/// 关注列表里的一条。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveFollowItem {
    pub roomid: Option<i64>,
    pub uname: Option<String>,
    pub title: Option<String>,
    pub area_name: Option<String>,
    /// 形如「1.2万」，基线 `text_small`。
    pub text_small: Option<String>,
    pub room_cover: Option<String>,
}

/// H5 房间信息：房间 + 主播 + 看过人数。
///
/// 基线分三层（`room_info` / `anchor_info.base_info` / `watched_show`），
/// 调用点因此写出 `roomInfoH5.anchorInfo!.baseInfo!.face` 这样连着两个
/// `!` 的取值。协议上这三层没有各自的含义，摊平成一层后每个字段各自
/// 可空，两处强制解包随之消失。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveRoomH5 {
    pub uid: Option<i64>,
    pub title: Option<String>,
    pub cover: Option<String>,
    pub app_background: Option<String>,
    pub anchor_name: Option<String>,
    pub anchor_face: Option<String>,
    /// `watched_show.text_large`。
    pub watched_text: Option<String>,
    /// `room_info.parent_area_id` / `area_id`：观看心跳的 `id` 要它们（#1005，
    /// 上游 `RoomInfo.parentAreaId` / `areaId`）。
    pub parent_area_id: Option<i64>,
    pub area_id: Option<i64>,
}

/// 一档画质。
///
/// `desc` 的来源**只有** `playurl.g_qn_desc`——那是本次响应自带的码率
/// 描述表。`None` 不表示「这档没有名字」，而表示「本次响应没说」：基线
/// `LiveQuality.fromFormat` 在表里查不到时会回退到客户端内置的静态表
/// （`LiveQuality.fromCode`），内置表再查不到才用 code 的十进制串。
///
/// 那张静态表（原画 10000、蓝光 400、超清 250……）不是协议数据，所以不放
/// 在这里：#564 起它和三级回退一起在 `bili_core::live_play`
/// （`LIVE_QUALITIES` / `live_qn_label`），这里只如实报告响应里有没有说。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveQn {
    pub code: i64,
    pub desc: Option<String>,
}

/// 一个 CDN 节点。拼流地址时 `host + base_url + extra` 三段相连。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveUrlInfo {
    pub host: String,
    pub extra: String,
}

/// 一种编码（avc / hevc / av1）下的全部可选地址。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveCodec {
    pub codec_name: Option<String>,
    /// 服务端实际给的那一档。**以它为准**，不是请求里的 `qn`：请求的
    /// 档位不可用时服务端会自行降档，基线注释「以服务端返回的码率为准」
    /// 说的就是这件事。
    pub current_qn: LiveQn,
    pub accept_qn: Vec<LiveQn>,
    pub base_url: String,
    pub url_info: Vec<LiveUrlInfo>,
}

/// 一种封装格式（flv / ts / fmp4）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveFormat {
    pub format_name: Option<String>,
    pub codec: Vec<LiveCodec>,
}

/// 一种传输协议（http_stream / http_hls）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveStream {
    pub protocol_name: Option<String>,
    pub format: Vec<LiveFormat>,
}

/// 取流响应。
///
/// ## 两层空壳摊平了
///
/// 协议上是 `playurl_info.playurl.stream`，两层都可空，基线因此写出
/// `response.playurlInfo?.playurl` 再判 null。这两层没有各自的含义，
/// 摊平成 [`streams`](Self::streams) 一个字段。
///
/// 代价是「`playurl` 为 null」与「`playurl.stream` 为空数组」在这里都
/// 表现为空列表。这不丢信息：两种情况对调用方是同一件事——没有可播的
/// 地址。基线反而在第二种情况下会崩（`stream.getOrFirst(0)` 对空列表
/// 取元素），摊平后调用方只需判一次空。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveRoomPlayInfo {
    pub room_id: Option<i64>,
    pub short_id: Option<i64>,
    pub uid: Option<i64>,
    pub is_portrait: Option<bool>,
    /// 1 为直播中。其余值（0 未开播、2 轮播）都不可取流。
    pub live_status: Option<i64>,
    pub live_time: Option<i64>,
    pub streams: Vec<LiveStream>,
}

/// 粉丝勋章。
///
/// **这是跨切片共享的实体**：本模块的贡献榜与勋章墙产出它，而
/// `SUPER_CHAT_MESSAGE` 与弹幕长连接里的每条消息也带同一结构（S11b /
/// issue #62）。
///
/// 字段名去掉了协议里的 `v2_` 前缀：那是上游的字段版本号，不是语义。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct LiveMedal {
    pub name: Option<String>,
    pub level: Option<i64>,
    pub id: Option<i64>,
    /// 勋章对应主播的 uid。
    pub ruid: Option<i64>,
    /// `v2_medal_color_start`，渐变起始色。
    pub color_start: Option<String>,
    /// `v2_medal_color_text`，文字色。
    pub color_text: Option<String>,
}

/// 直播间表情包里的一个表情。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveEmoticon {
    pub emoji: Option<String>,
    pub url: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub emoticon_unique: Option<String>,
}

/// 一个表情包（房间专属、通用等，由 `pkg_type` 区分）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveEmotePackage {
    pub emoticons: Vec<LiveEmoticon>,
    pub pkg_type: Option<i64>,
    pub current_cover: Option<String>,
}

/// 直播搜索结果里的一个直播间。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveSearchRoom {
    pub roomid: Option<i64>,
    pub cover: Option<String>,
    pub title: Option<String>,
    /// 主播名。
    pub name: Option<String>,
    pub face: Option<String>,
    /// `watched_show.text_large`。基线那层单字段的壳
    /// （`WatchedShow`）在这里摊平，与 [`LiveRoomCard`] 一致。
    pub watched_text: Option<String>,
}

/// 直播搜索结果里的一个主播。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveSearchUser {
    pub roomid: Option<i64>,
    pub name: Option<String>,
    pub face: Option<String>,
    /// 1 为直播中。
    pub live_status: Option<i64>,
    pub area_name: Option<String>,
    pub fans_num: Option<i64>,
}

/// 直播搜索的一页。
///
/// 协议上 `room` 与 `user` 各是一层 `{list, total_*}` 的壳，且**同一次
/// 请求只会有其中一个非空**（由 `type` 参数决定）。这里摊平成四个字段，
/// 空的那一侧是空列表 + `None`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveSearchData {
    pub rooms: Vec<LiveSearchRoom>,
    pub total_room: Option<i64>,
    pub users: Vec<LiveSearchUser>,
    pub total_user: Option<i64>,
}

/// 被屏蔽的一个用户。
///
/// 写操作（增删屏蔽用户，`liveShieldUser`）的回执也是本结构
/// （`bili_api::live_write::parse_shield_user`，#563）——ADR-011 补充七的
/// 做法，读写共用一个类型就没有两边漂移的机会。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveShieldUser {
    pub uid: i64,
    pub uname: String,
}

/// 房间的屏蔽设置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveShieldInfo {
    pub shield_users: Vec<LiveShieldUser>,
    pub keywords: Vec<String>,
}

/// 贡献榜的一项。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveContributionRankItem {
    pub uid: Option<i64>,
    pub name: Option<String>,
    pub face: Option<String>,
    pub score: Option<i64>,
    /// 协议上在 `uinfo.medal`。
    pub medal: Option<LiveMedal>,
}

/// 贡献榜的四个榜（基线 `LiveContributionRankType`），按标签顺序。
///
/// 请求时 [`Self::kind`] 与 [`Self::switch_name`] **必须成对**带上：只带其一
/// 服务端回一个空榜而不是报错。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveContributionRankType {
    Online,
    Daily,
    Weekly,
    Monthly,
}

impl LiveContributionRankType {
    /// 标签顺序（基线 `values`）。
    pub const ALL: [Self; 4] = [Self::Online, Self::Daily, Self::Weekly, Self::Monthly];

    /// 标签上的字（基线 `title`）。
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Online => "在线榜",
            Self::Daily => "日榜",
            Self::Weekly => "周榜",
            Self::Monthly => "月榜",
        }
    }

    /// 请求的 `type`（基线枚举名 `name`）。
    #[must_use]
    pub const fn kind(self) -> &'static str {
        match self {
            Self::Online => "online_rank",
            Self::Daily => "daily_rank",
            Self::Weekly => "weekly_rank",
            Self::Monthly => "monthly_rank",
        }
    }

    /// 请求的 `switch`（基线 `sw1tch`）。
    #[must_use]
    pub const fn switch_name(self) -> &'static str {
        match self {
            Self::Online => "contribution_rank",
            Self::Daily => "today_rank",
            Self::Weekly => "current_week_rank",
            Self::Monthly => "current_month_rank",
        }
    }

    /// 条目末尾显示贡献值：只有在线榜（基线 `showScore = type == online_rank`）。
    #[must_use]
    pub const fn shows_score(self) -> bool {
        matches!(self, Self::Online)
    }
}

/// 勋章墙的一项。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveMedalWallItem {
    /// `medal_info.wearing_status`，1 为正在佩戴。基线那层单字段的壳
    /// （`MedalInfo`）在这里摊平。
    pub wearing_status: Option<i64>,
    pub target_name: Option<String>,
    pub target_icon: Option<String>,
    pub link: Option<String>,
    /// 1 为该主播正在直播。
    pub live_status: Option<i64>,
    pub official: Option<i64>,
    /// 协议上在 `uinfo_medal`。
    pub medal: Option<LiveMedal>,
}

/// 某个用户的勋章墙。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveMedalWall {
    pub list: Vec<LiveMedalWallItem>,
    pub count: Option<i64>,
    /// 墙主的昵称。
    pub name: Option<String>,
    pub icon: Option<String>,
}

/// 分区入口的兜底数据。
///
/// 逐条复制自基线 `CardDataItem.kAreaEntrance`（`card_data_item.dart`）。
/// 这是一份**客户端内置的导航表**而非协议数据，之所以跟着接口一起迁：
/// 它只在 `area_entrance_v3` 缺失时才用得上，判断缺失的地方在这里。
///
/// `area_v2_id == 0` 表示「该一级分区下不限二级分区」，不是缺省值。
#[must_use]
pub fn default_area_entrance() -> Vec<LiveRoomCard> {
    const ENTRIES: [(i64, i64, &str); 14] = [
        (0, 0, "人气"),
        (0, 9, "虚拟主播"),
        (0, 14, "聊天室"),
        (145, 1, "颜值"),
        (0, 1, "娱乐"),
        (86, 2, "英雄联盟"),
        (35, 3, "王者荣耀"),
        (0, 5, "电台"),
        (89, 2, "CS2"),
        (0, 15, "互动玩法"),
        (0, 6, "单机游戏"),
        (21, 1, "视频唱见"),
        (301_000, 301, "帮我玩"),
        (1013, 1, "团播"),
    ];

    ENTRIES
        .iter()
        .map(|&(area_id, parent_id, title)| LiveRoomCard {
            roomid: None,
            uid: None,
            uname: None,
            face: None,
            cover: None,
            system_cover: None,
            title: Some(title.to_owned()),
            area_name: None,
            area_v2_id: Some(area_id),
            area_v2_parent_id: Some(parent_id),
            watched_text: None,
            feedback: Vec::new(),
        })
        .collect()
}

/// 直播列表的一屏来自哪条接口，以及那条接口给的「到底」线索。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveFeedEndHint {
    /// 首页推荐：[`LiveIndexPage::has_more`]。
    Index { has_more: bool },
    /// 分区二级列表：[`LiveSecondPage::count`]。
    Second { count: Option<i64> },
}

/// 一屏非空的结果回来之后，直播列表是否已经到底。
///
/// 规则照基线 `LiveController`（`customHandleResponse` + `checkIsEnd`）：
///
/// - 首页推荐**只在刷新那一屏**看 `has_more`，翻页时不看——基线是写在
///   `if (isRefresh)` 里的。照搬而不「修」：翻页时服务端的 `has_more`
///   没验证过可信，改了可能让列表提前停住；
/// - 分区列表看累计条数（含这一屏）是否已达 `count`，每屏都看；
///   `count` 缺失时不判到底。
///
/// 空的一屏算到底由宿主的通用分页负责（基线 `endIfNullOrEmpty`），不在这里。
#[must_use]
pub fn live_feed_reached_end(hint: LiveFeedEndHint, first_page: bool, loaded: usize) -> bool {
    match hint {
        LiveFeedEndHint::Index { has_more } => first_page && !has_more,
        LiveFeedEndHint::Second { count } => {
            count.is_some_and(|c| i64::try_from(loaded).unwrap_or(i64::MAX) >= c)
        }
    }
}

/// 去掉拉黑主播（按卡片的 `uid`）的直播间卡片，用于首页直播推荐与分区二级
/// 列表（#999，上游 `2039619c4`：`LiveIndexData` / `LiveSecondData` 解析时跳过）。
///
/// 首页的「我的关注」与顶部分区入口不过：前者是用户自己关注的人，后者
/// 没有主播。这一屏过滤后变空时，宿主的通用分页按到底处理——与上游在解析
/// 时过滤、随后 `endIfNullOrEmpty` 的行为一致，刻意没为整屏都被拉黑这种
/// 极端情况多翻一页。
pub fn retain_unblocked_rooms(cards: &mut Vec<LiveRoomCard>, filter: &FeedFilter) {
    cards.retain(|c| !filter.blocks_mid(c.uid));
}

// ------------------------------------------------------------ 举报理由

/// 直播弹幕 / 醒目留言的举报理由表（基线 `ReportOptions.liveDanmakuReport`，
/// 只有一组、组名为空），顺序即界面顺序。`code` 是弹幕举报的 `reason_id`。
///
/// 两条举报接口都要的是**文案**（`reason`），弹幕举报另带码；醒目留言举报
/// 把文案同时填进 `reason` 与 `reason_id`（基线如此，照抄）。文案由
/// [`live_report_reason_label`] 按码查，宿主不必各自留一份表。
///
/// 选了哪条理由都不显示补充说明框（基线 `liveDanmakuReportCheck` 恒为
/// `false`）。
#[must_use]
pub fn live_report_reasons() -> Vec<ReportReason> {
    vec![
        r(1, "违法违规"),
        r(2, "低俗色情"),
        r(3, "垃圾广告"),
        r(4, "辱骂引战"),
        r(5, "政治敏感"),
        r(6, "青少年不良信息"),
        r(0, "其他"),
    ]
}

const fn r(code: i64, label: &'static str) -> ReportReason {
    ReportReason { code, label }
}

/// 按码查举报理由的文案。不在表里返回 `None`。
#[must_use]
pub fn live_report_reason_label(code: i64) -> Option<&'static str> {
    live_report_reasons()
        .into_iter()
        .find(|x| x.code == code)
        .map(|x| x.label)
}

#[cfg(test)]
// 测试里 expect 是正确做法：前提不成立时就该崩掉并指出原因。
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn blocked_streamers_are_dropped() {
        let room = |uid| LiveRoomCard {
            roomid: Some(1),
            uid,
            uname: None,
            face: None,
            cover: None,
            system_cover: None,
            title: None,
            area_name: None,
            area_v2_id: None,
            area_v2_parent_id: None,
            watched_text: None,
            feedback: Vec::new(),
        };
        let filter = FeedFilter::compile(&crate::video_feed::FeedFilterSettings {
            blocked_mids: vec![2],
            ..Default::default()
        })
        .expect("没有正则");
        let mut cards = vec![room(Some(1)), room(Some(2)), room(None)];
        retain_unblocked_rooms(&mut cards, &filter);
        let uids: Vec<_> = cards.iter().map(|c| c.uid).collect();
        assert_eq!(uids, [Some(1), None], "没有 uid 的卡不当成被拉黑");
    }

    #[test]
    fn index_end_is_only_judged_on_the_first_page() {
        let no_more = LiveFeedEndHint::Index { has_more: false };
        assert!(live_feed_reached_end(no_more, true, 20));
        assert!(
            !live_feed_reached_end(no_more, false, 40),
            "翻页不看 has_more"
        );
        let more = LiveFeedEndHint::Index { has_more: true };
        assert!(!live_feed_reached_end(more, true, 20));
    }

    #[test]
    fn second_list_ends_when_loaded_reaches_count() {
        let hint = |count| LiveFeedEndHint::Second { count };
        assert!(!live_feed_reached_end(hint(Some(45)), true, 20));
        assert!(live_feed_reached_end(hint(Some(45)), false, 45));
        assert!(live_feed_reached_end(hint(Some(40)), false, 60));
        assert!(
            !live_feed_reached_end(hint(None), false, 1000),
            "缺 count 不判到底"
        );
    }

    #[test]
    fn default_area_entrance_matches_the_baseline_table() {
        let entries = default_area_entrance();
        assert_eq!(entries.len(), 14, "基线内置 14 个分区入口");

        // 第一个是「人气」，它的两个 id 都是 0——既是列表头也是
        // 「不选任何分区」的那一项，写错会让首页默认落到别的分区。
        assert_eq!(entries[0].title.as_deref(), Some("人气"));
        assert_eq!(entries[0].area_v2_id, Some(0));
        assert_eq!(entries[0].area_v2_parent_id, Some(0));

        // 「颜值」是少数几个二级 id 非 0 的，拿它钉住「0 不是缺省值」。
        let beauty = entries
            .iter()
            .find(|e| e.title.as_deref() == Some("颜值"))
            .expect("基线表里有颜值");
        assert_eq!(beauty.area_v2_id, Some(145));
        assert_eq!(beauty.area_v2_parent_id, Some(1));
    }

    #[test]
    fn live_report_reasons_match_baseline() {
        let codes: Vec<i64> = live_report_reasons().iter().map(|x| x.code).collect();
        assert_eq!(codes, [1, 2, 3, 4, 5, 6, 0]);
        assert_eq!(live_report_reason_label(0), Some("其他"));
        assert_eq!(live_report_reason_label(6), Some("青少年不良信息"));
        assert_eq!(live_report_reason_label(7), None);
    }

    #[test]
    fn contribution_rank_types_match_the_baseline_enum() {
        let table: Vec<_> = LiveContributionRankType::ALL
            .iter()
            .map(|t| (t.title(), t.kind(), t.switch_name(), t.shows_score()))
            .collect();
        assert_eq!(
            table,
            [
                ("在线榜", "online_rank", "contribution_rank", true),
                ("日榜", "daily_rank", "today_rank", false),
                ("周榜", "weekly_rank", "current_week_rank", false),
                ("月榜", "monthly_rank", "current_month_rank", false),
            ]
        );
    }
}
