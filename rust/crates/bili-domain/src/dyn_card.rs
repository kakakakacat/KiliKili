//! 动态卡片的 typed 模型与关注动态流的规则（#485）。
//!
//! 对应基线 `v0.1.0:lib/models/dynamics/result.dart` 里 `DynamicItemModel` 那棵
//! 卡片树的「列表卡片」部分，以及原本夹在模型与请求里的几条「两端必须
//! 一致」的决定：
//!
//! - 标签 → 请求参数（[`DynTab::query`]）；
//! - 屏蔽词 / 带货 / 临时屏蔽（[`DynFeedFilter`]）；
//! - 折叠（[`unfold_range`]）；
//! - 卡片「点开去哪」（[`open_target`]）。
//!
//! 解析（JSON → 本模块的结构）在 `bili_api::dyn_feed`：领域层刻意不派生
//! `Deserialize`（见 `video.rs` 的说明）。
//!
//! 详情页专用的 opus 模块列表（`MODULE_TYPE_*`）不在这里，随 #486 / #487。

use std::collections::HashSet;
use std::ops::Range;

use regex::Regex;
use serde::Serialize;

use crate::error::DomainError;
use crate::regex_compat::compile_user_pattern;

// ======================================== 类型枚举

/// 动态类型 `DYNAMIC_TYPE_*`。未收录的类型落到 [`DynType::Unknown`]，
/// 原文另存在 [`DynCard::type_name`]。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
pub enum DynType {
    Forward,
    Av,
    Draw,
    Word,
    Article,
    Live,
    LiveRcmd,
    Pgc,
    PgcUnion,
    UgcSeason,
    CoursesSeason,
    Music,
    Medialist,
    CommonSquare,
    SubscriptionNew,
    None,
    #[default]
    Unknown,
}

impl DynType {
    #[must_use]
    pub fn parse(raw: &str) -> Self {
        match raw {
            "DYNAMIC_TYPE_FORWARD" => Self::Forward,
            "DYNAMIC_TYPE_AV" => Self::Av,
            "DYNAMIC_TYPE_DRAW" => Self::Draw,
            "DYNAMIC_TYPE_WORD" => Self::Word,
            "DYNAMIC_TYPE_ARTICLE" => Self::Article,
            "DYNAMIC_TYPE_LIVE" => Self::Live,
            "DYNAMIC_TYPE_LIVE_RCMD" => Self::LiveRcmd,
            "DYNAMIC_TYPE_PGC" => Self::Pgc,
            "DYNAMIC_TYPE_PGC_UNION" => Self::PgcUnion,
            "DYNAMIC_TYPE_UGC_SEASON" => Self::UgcSeason,
            "DYNAMIC_TYPE_COURSES_SEASON" => Self::CoursesSeason,
            "DYNAMIC_TYPE_MUSIC" => Self::Music,
            "DYNAMIC_TYPE_MEDIALIST" => Self::Medialist,
            "DYNAMIC_TYPE_COMMON_SQUARE" => Self::CommonSquare,
            "DYNAMIC_TYPE_SUBSCRIPTION_NEW" => Self::SubscriptionNew,
            "DYNAMIC_TYPE_NONE" => Self::None,
            _ => Self::Unknown,
        }
    }
}

/// 主体卡片类型 `MAJOR_TYPE_*`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
pub enum MajorType {
    Archive,
    UgcSeason,
    Opus,
    Draw,
    Article,
    Pgc,
    Courses,
    LiveRcmd,
    Live,
    Common,
    UpowerCommon,
    Music,
    Medialist,
    SubscriptionNew,
    Blocked,
    None,
    #[default]
    Unknown,
}

impl MajorType {
    #[must_use]
    pub fn parse(raw: &str) -> Self {
        match raw {
            "MAJOR_TYPE_ARCHIVE" => Self::Archive,
            "MAJOR_TYPE_UGC_SEASON" => Self::UgcSeason,
            "MAJOR_TYPE_OPUS" => Self::Opus,
            "MAJOR_TYPE_DRAW" => Self::Draw,
            "MAJOR_TYPE_ARTICLE" => Self::Article,
            "MAJOR_TYPE_PGC" => Self::Pgc,
            "MAJOR_TYPE_COURSES" => Self::Courses,
            "MAJOR_TYPE_LIVE_RCMD" => Self::LiveRcmd,
            "MAJOR_TYPE_LIVE" => Self::Live,
            "MAJOR_TYPE_COMMON" => Self::Common,
            "MAJOR_TYPE_UPOWER_COMMON" => Self::UpowerCommon,
            "MAJOR_TYPE_MUSIC" => Self::Music,
            "MAJOR_TYPE_MEDIALIST" => Self::Medialist,
            "MAJOR_TYPE_SUBSCRIPTION_NEW" => Self::SubscriptionNew,
            "MAJOR_TYPE_BLOCKED" => Self::Blocked,
            "MAJOR_TYPE_NONE" => Self::None,
            _ => Self::Unknown,
        }
    }
}

/// 附加卡类型 `ADDITIONAL_TYPE_*`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
pub enum AdditionalType {
    Vote,
    Reserve,
    Goods,
    Ugc,
    Match,
    UpowerLottery,
    Common,
    #[default]
    Unknown,
}

impl AdditionalType {
    #[must_use]
    pub fn parse(raw: &str) -> Self {
        match raw {
            "ADDITIONAL_TYPE_VOTE" => Self::Vote,
            "ADDITIONAL_TYPE_RESERVE" => Self::Reserve,
            "ADDITIONAL_TYPE_GOODS" => Self::Goods,
            "ADDITIONAL_TYPE_UGC" => Self::Ugc,
            "ADDITIONAL_TYPE_MATCH" => Self::Match,
            "ADDITIONAL_TYPE_UPOWER_LOTTERY" => Self::UpowerLottery,
            "ADDITIONAL_TYPE_COMMON" => Self::Common,
            _ => Self::Unknown,
        }
    }
}

/// 正文节点类型 `RICH_TEXT_NODE_TYPE_*`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
pub enum RichNodeType {
    Text,
    Emoji,
    At,
    Topic,
    Bv,
    Av,
    Cv,
    Web,
    Goods,
    Lottery,
    Vote,
    ViewPicture,
    OgvSeason,
    OgvEp,
    Mail,
    #[default]
    Unknown,
}

impl RichNodeType {
    #[must_use]
    pub fn parse(raw: &str) -> Self {
        match raw {
            "RICH_TEXT_NODE_TYPE_TEXT" => Self::Text,
            "RICH_TEXT_NODE_TYPE_EMOJI" => Self::Emoji,
            "RICH_TEXT_NODE_TYPE_AT" => Self::At,
            "RICH_TEXT_NODE_TYPE_TOPIC" => Self::Topic,
            "RICH_TEXT_NODE_TYPE_BV" => Self::Bv,
            "RICH_TEXT_NODE_TYPE_AV" => Self::Av,
            "RICH_TEXT_NODE_TYPE_CV" => Self::Cv,
            "RICH_TEXT_NODE_TYPE_WEB" => Self::Web,
            "RICH_TEXT_NODE_TYPE_GOODS" => Self::Goods,
            "RICH_TEXT_NODE_TYPE_LOTTERY" => Self::Lottery,
            "RICH_TEXT_NODE_TYPE_VOTE" => Self::Vote,
            "RICH_TEXT_NODE_TYPE_VIEW_PICTURE" => Self::ViewPicture,
            "RICH_TEXT_NODE_TYPE_OGV_SEASON" => Self::OgvSeason,
            "RICH_TEXT_NODE_TYPE_OGV_EP" => Self::OgvEp,
            "RICH_TEXT_NODE_TYPE_MAIL" => Self::Mail,
            _ => Self::Unknown,
        }
    }
}

// ======================================== 卡片树

/// 一条动态。
///
/// **转发递归的终止条件**（#150）：[`DynCard::orig`] 只解一层。服务端把
/// 「转发的转发」平铺成指向最初那条的转发，原动态本身不再带 `orig`；万一
/// 带了也丢弃，不让一条畸形响应把解析拖进深递归。
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct DynCard {
    pub id_str: Option<String>,
    pub kind: DynType,
    /// `type` 原文，未知类型靠它诊断。
    pub type_name: Option<String>,
    /// 服务端的 `visible`。`Some(false)` 表示被折叠、先不显示。
    pub visible: Option<bool>,
    pub basic: Option<DynBasic>,
    pub author: Option<DynAuthor>,
    pub content: Option<DynContent>,
    pub stat: Option<DynStat>,
    /// `module_tag.text`（如「置顶」），空串当没有。
    pub tag: Option<String>,
    pub fold: Option<DynFold>,
    pub interaction: Vec<DynInteraction>,
    pub dispute: Option<DynDispute>,
    pub orig: Option<Box<DynCard>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct DynBasic {
    pub comment_id_str: Option<String>,
    pub comment_type: Option<i64>,
    pub rid_str: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct DynAuthor {
    pub mid: Option<i64>,
    pub name: Option<String>,
    pub face: Option<String>,
    pub pub_action: Option<String>,
    /// 空串当没有（基线 `nonNullOrEmptyString`）。
    pub pub_time: Option<String>,
    /// 只收正数。
    pub pub_ts: Option<i64>,
    /// `AUTHOR_TYPE_*` 原文。
    pub author_type: Option<String>,
    pub is_top: Option<bool>,
    pub badge_text: Option<String>,
    pub vip_status: Option<i64>,
    /// 2 为年度大会员（昵称用粉色，基线 `vip.type == 2`，#490）。
    pub vip_type: Option<i64>,
    pub official_type: Option<i64>,
    pub pendant_image: Option<String>,
    pub decorate_card_url: Option<String>,
    pub decorate_fan_number: Option<String>,
    pub decorate_fan_color: Option<String>,
}

/// `module_dynamic`。
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct DynContent {
    pub desc: Option<DynText>,
    pub major: Option<DynMajor>,
    pub additional: Option<DynAdditional>,
    pub topic: Option<DynTopic>,
}

/// 正文：纯文本加节点列表。
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct DynText {
    pub text: Option<String>,
    pub nodes: Vec<RichNode>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct RichNode {
    pub kind: RichNodeType,
    pub type_name: Option<String>,
    pub orig_text: Option<String>,
    pub text: Option<String>,
    pub rid: Option<String>,
    pub jump_url: Option<String>,
    pub emoji: Option<DynEmoji>,
    pub pics: Vec<DynImage>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct DynEmoji {
    /// webp → gif → icon，取第一个非空的。
    pub url: Option<String>,
    /// 缺省 1。
    pub size: f64,
    pub jump_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct DynImage {
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub src: Option<String>,
    pub url: Option<String>,
    pub live_url: Option<String>,
    pub size: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct DynTopic {
    pub id: Option<i64>,
    pub name: Option<String>,
    pub jump_url: Option<String>,
}

/// `module_dynamic.major`。服务端按 `type` 只填其中一项。
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct DynMajor {
    pub kind: MajorType,
    pub type_name: Option<String>,
    pub archive: Option<DynArchive>,
    pub ugc_season: Option<DynArchive>,
    pub pgc: Option<DynArchive>,
    pub courses: Option<DynArchive>,
    pub opus: Option<DynOpus>,
    pub live_rcmd: Option<DynLivePlay>,
    pub live: Option<DynLive>,
    pub none_tips: Option<String>,
    pub common: Option<DynCommon>,
    pub upower_common: Option<DynCommon>,
    pub music: Option<DynMusic>,
    pub medialist: Option<DynMedialist>,
    /// `subscription_new.live_rcmd` 里的直播。
    pub subscription_live: Option<DynLivePlay>,
    pub blocked: Option<DynBlocked>,
}

/// 稿件 / 合集 / 番剧 / 课程共用的卡片。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct DynArchive {
    pub id: Option<i64>,
    pub aid: Option<i64>,
    pub bvid: Option<String>,
    pub cover: Option<String>,
    pub title: Option<String>,
    pub desc: Option<String>,
    pub duration_text: Option<String>,
    pub jump_url: Option<String>,
    /// 角标；基线把「投稿视频」当没有。
    pub badge: Option<String>,
    pub play: Option<String>,
    pub danmaku: Option<String>,
    /// 稿件 `type`：2 表示其实是番剧。
    pub archive_type: Option<i64>,
    pub epid: Option<i64>,
    pub season_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct DynOpus {
    pub title: Option<String>,
    pub summary: Option<DynText>,
    pub pics: Vec<DynImage>,
    pub jump_url: Option<String>,
    /// `fold_action == ["全文"]`：卡片上要显示「全文」并跳详情。
    pub redirect: bool,
}

/// 直播间（`live_rcmd.content` 是一段 JSON 字符串，里面的 `live_play_info`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct DynLivePlay {
    pub room_id: Option<i64>,
    pub live_status: Option<i64>,
    pub title: Option<String>,
    pub cover: Option<String>,
    pub area_name: Option<String>,
    pub watched_text: Option<String>,
}

/// `major.live`（老式直播卡）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct DynLive {
    pub id: Option<i64>,
    pub title: Option<String>,
    pub cover: Option<String>,
    pub desc_first: Option<String>,
    pub live_state: Option<i64>,
    pub badge: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct DynCommon {
    pub id: Option<String>,
    /// 标题前缀（基线 `titlePrefix`，如「活动 · 」），直接拼在标题前。
    pub title_prefix: Option<String>,
    pub title: Option<String>,
    pub desc: Option<String>,
    pub cover: Option<String>,
    pub jump_url: Option<String>,
    pub badge: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct DynMusic {
    pub id: Option<i64>,
    pub title: Option<String>,
    pub cover: Option<String>,
    pub label: Option<String>,
    pub jump_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct DynMedialist {
    /// 基线是 `dynamic`；统一成字符串。
    pub id: Option<String>,
    pub title: Option<String>,
    pub sub_title: Option<String>,
    pub cover: Option<String>,
    pub jump_url: Option<String>,
    pub badge: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct DynBlocked {
    pub blocked_type: Option<i64>,
    pub title: Option<String>,
    pub hint_message: Option<String>,
    pub bg_img_day: Option<String>,
    pub bg_img_dark: Option<String>,
    pub button_text: Option<String>,
    pub button_jump_url: Option<String>,
}

/// `module_dynamic.additional`。
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct DynAdditional {
    pub kind: AdditionalType,
    pub type_name: Option<String>,
    pub vote: Option<AddVote>,
    pub ugc: Option<AddUgc>,
    pub reserve: Option<AddReserve>,
    pub goods: Vec<AddGoodsItem>,
    pub upower_lottery: Option<AddUpowerLottery>,
    /// 基线丢弃 `sub_type == "game"` 的通用卡。
    pub common: Option<AddCommon>,
    pub match_card: Option<AddMatch>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct AddVote {
    pub vote_id: Option<i64>,
    /// `title`，空则退到 `desc`。
    pub title: Option<String>,
    pub join_num: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct AddUgc {
    pub title: Option<String>,
    pub cover: Option<String>,
    pub desc_second: Option<String>,
    pub jump_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct AddReserve {
    pub rid: Option<i64>,
    pub title: Option<String>,
    pub state: Option<i64>,
    pub reserve_total: Option<i64>,
    pub desc1: Option<String>,
    pub desc2: Option<String>,
    pub desc3: Option<String>,
    /// `desc3` 的链接（礼物行可点）。
    pub desc3_jump_url: Option<String>,
    /// 有没有 `button`（基线 `reserve.button != null`）。
    pub has_button: bool,
    pub button_status: Option<i64>,
    pub button_type: Option<i64>,
    /// 缺省「已预约」。
    pub check_text: String,
    /// 缺省「预约」。
    pub uncheck_text: String,
    pub disable: Option<i64>,
    pub jump_text: Option<String>,
    pub jump_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct AddGoodsItem {
    pub name: Option<String>,
    pub cover: Option<String>,
    pub price: Option<String>,
    pub jump_desc: Option<String>,
    pub jump_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct AddUpowerLottery {
    pub title: Option<String>,
    pub desc: Option<String>,
    pub hint: Option<String>,
    pub jump_url: Option<String>,
    pub button_text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct AddCommon {
    pub title: Option<String>,
    pub cover: Option<String>,
    pub desc1: Option<String>,
    pub desc2: Option<String>,
    pub jump_url: Option<String>,
    pub button_text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct AddMatch {
    pub title: Option<String>,
    pub sub_title: Option<String>,
    /// `center_top` 各段用空格连起来（比分），空串当没有。
    pub center_top: Option<String>,
    pub center_bottom: Option<String>,
    pub left_team: Option<String>,
    pub left_pic: Option<String>,
    pub right_team: Option<String>,
    pub right_pic: Option<String>,
    pub jump_url: Option<String>,
    /// 有 `button` 时的文字（`jump_style.text`，缺省空串）与链接。
    pub button_text: Option<String>,
    pub button_jump_url: Option<String>,
}

/// 转发 / 评论 / 点赞 / 收藏计数。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct DynStat {
    pub comment: Option<DynCount>,
    pub forward: Option<DynCount>,
    pub like: Option<DynCount>,
    pub favorite: Option<DynCount>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct DynCount {
    /// 只收非负数。
    pub count: Option<i64>,
    /// 点赞态：布尔、数字或 `"STATE_LIKE"` 都认。
    pub status: Option<bool>,
}

/// `module_fold`：本条之后紧跟的 `ids.len()` 条先隐藏。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct DynFold {
    pub ids: Vec<String>,
    pub statement: Option<String>,
    pub users: Vec<DynFoldUser>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct DynFoldUser {
    pub mid: Option<i64>,
    pub name: Option<String>,
    pub face: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct DynInteraction {
    pub interaction_type: Option<i64>,
    pub desc: Option<DynText>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct DynDispute {
    pub title: Option<String>,
    pub desc: Option<String>,
    pub jump_url: Option<String>,
}

/// 一页关注动态（已过滤）。
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct DynFeedPage {
    pub items: Vec<DynCard>,
    pub offset: Option<String>,
    pub has_more: Option<bool>,
    pub total: Option<i64>,
}

impl DynCard {
    /// 被折叠、要等「展开」才显示（基线 `visible == false`）。
    #[must_use]
    pub fn is_hidden(&self) -> bool {
        self.visible == Some(false)
    }

    fn additional_kind(&self) -> Option<AdditionalType> {
        self.content
            .as_ref()
            .and_then(|c| c.additional.as_ref())
            .map(|a| a.kind)
    }

    /// 按 id 取到详情后，该进图文阅读页而不是动态详情页：评论区类型是
    /// 12（图文）。基线 `PageUtils.pushDynFromId`（#486）。
    #[must_use]
    pub fn opens_as_article(&self) -> bool {
        self.basic.as_ref().and_then(|b| b.comment_type) == Some(12)
    }

    /// 这条动态的评论区（[`reply_target`]）。
    #[must_use]
    pub fn reply_target(&self) -> Option<DynReplyTarget> {
        let basic = self.basic.as_ref()?;
        reply_target(basic.comment_type, basic.comment_id_str.as_deref())
    }

    /// 屏蔽词匹配的文本：图文标题 + 摘要 + 正文 + 稿件 / 合集 / 番剧 / 课程
    /// 标题，按基线 `DynamicsDataModel._getMatchText` 的顺序直接拼接。
    #[must_use]
    pub fn match_text(&self) -> String {
        let mut out = String::new();
        let Some(content) = &self.content else {
            return out;
        };
        let major = content.major.as_ref();
        if let Some(opus) = major.and_then(|m| m.opus.as_ref()) {
            out.push_str(opus.title.as_deref().unwrap_or(""));
            out.push_str(
                opus.summary
                    .as_ref()
                    .and_then(|s| s.text.as_deref())
                    .unwrap_or(""),
            );
        }
        out.push_str(
            content
                .desc
                .as_ref()
                .and_then(|d| d.text.as_deref())
                .unwrap_or(""),
        );
        if let Some(major) = major {
            let arc = match major.kind {
                MajorType::Archive => major.archive.as_ref(),
                MajorType::UgcSeason => major.ugc_season.as_ref(),
                MajorType::Pgc => major.pgc.as_ref(),
                MajorType::Courses => major.courses.as_ref(),
                _ => None,
            };
            out.push_str(arc.and_then(|a| a.title.as_deref()).unwrap_or(""));
        }
        out
    }

    fn author_mid(&self) -> Option<i64> {
        self.author.as_ref().and_then(|a| a.mid)
    }
}

// ======================================== 标签与请求参数

/// 动态页的五个标签。顺序同基线 `DynamicsTabType`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum DynTab {
    All,
    Video,
    Pgc,
    Article,
    Up,
}

/// 关注动态流请求的 `features`，与基线 `Constants.dynFeatures` 逐字相同。
pub const FEED_FEATURES: &str = "itemOpusStyle,listOnlyfans,opusBigCover,onlyfansVote,decorationCard,onlyfansAssetsV2,forwardListHidden,ugcDelete,onlyfansQaCard,commentsNewVersion,avatarAutoTheme,sunflowerStyle,cardsEnhance,eva3CardOpus,eva3CardVideo,eva3CardComment,eva3CardVote,eva3CardUser";

/// 「没有数据」的业务码：基线把它换成固定文案，不透出服务端 message。
pub const FEED_NO_DATA_CODE: i64 = 4_101_132;

/// 自动续取的上限。基线遇到「整页被过滤光且还有下一页」时无条件递归，
/// 这里给个上限，免得一个过于宽泛的屏蔽词让请求一直打下去。
pub const MAX_AUTO_CONTINUE: usize = 10;

impl DynTab {
    /// 标签名，即请求里的 `type` 值（基线 `type.name`）。
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Video => "video",
            Self::Pgc => "pgc",
            Self::Article => "article",
            Self::Up => "up",
        }
    }

    /// 按基线顺序的下标 → 标签。越界当「全部」。
    #[must_use]
    pub const fn from_index(index: i32) -> Self {
        match index {
            1 => Self::Video,
            2 => Self::Pgc,
            3 => Self::Article,
            4 => Self::Up,
            _ => Self::All,
        }
    }

    /// 关注动态流的查询参数（不含 WBI 签名）：UP 标签走 `host_mid`，其余
    /// 走 `type`；`offset` 为空不带；`features` 恒带。
    #[must_use]
    pub fn query(self, host_mid: Option<i64>, offset: Option<&str>) -> Vec<(String, String)> {
        let mut q = Vec::with_capacity(3);
        if self == Self::Up {
            if let Some(mid) = host_mid {
                q.push(("host_mid".to_owned(), mid.to_string()));
            }
        } else {
            q.push(("type".to_owned(), self.name().to_owned()));
        }
        if let Some(offset) = offset {
            q.push(("offset".to_owned(), offset.to_owned()));
        }
        q.push(("features".to_owned(), FEED_FEATURES.to_owned()));
        q
    }
}

// ======================================== 过滤

/// 过滤设置。由动态设置装配（`Settings::dyn_filter`，#621）；[`Default`] 是全关。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DynFilterSettings {
    /// 动态关键词过滤（用户正则，忽略大小写）；空串表示关闭。
    pub ban_word: String,
    /// 屏蔽带货动态。
    pub anti_goods: bool,
    /// 本次会话里临时屏蔽的 UP 主。
    pub temp_banned: Vec<i64>,
}

/// 编译好的过滤器。
#[derive(Debug, Clone)]
pub struct DynFeedFilter {
    ban_word: Option<Regex>,
    anti_goods: bool,
    temp_banned: HashSet<i64>,
}

impl DynFeedFilter {
    /// UP 标签不按临时屏蔽过滤（基线 `type != up`）：看的就是那个人。
    ///
    /// # Errors
    /// 屏蔽词用了两端语义不同或 Rust 编不过的构造时报错，与评论 / 推荐
    /// 屏蔽词同一口径：报错好过让用户屏蔽过的内容悄悄出现。
    pub fn compile(settings: &DynFilterSettings, tab: DynTab) -> Result<Self, DomainError> {
        Ok(Self {
            ban_word: if settings.ban_word.is_empty() {
                None
            } else {
                Some(compile_user_pattern(&settings.ban_word, "动态关键词过滤")?)
            },
            anti_goods: settings.anti_goods,
            temp_banned: if tab == DynTab::Up {
                HashSet::new()
            } else {
                settings.temp_banned.iter().copied().collect()
            },
        })
    }

    /// 这条动态是否要被移除。顺序同基线：带货 → 屏蔽词（先原动态再本条）
    /// → 临时屏蔽（只看本条作者）。
    #[must_use]
    pub fn removes(&self, card: &DynCard) -> bool {
        if self.anti_goods
            && (card.orig.as_ref().and_then(|o| o.additional_kind()) == Some(AdditionalType::Goods)
                || card.additional_kind() == Some(AdditionalType::Goods))
        {
            return true;
        }
        if let Some(re) = &self.ban_word {
            if card
                .orig
                .as_ref()
                .is_some_and(|o| re.is_match(&o.match_text()))
            {
                return true;
            }
            if re.is_match(&card.match_text()) {
                return true;
            }
        }
        !self.temp_banned.is_empty()
            && card
                .author_mid()
                .is_some_and(|mid| self.temp_banned.contains(&mid))
    }

    /// 过滤一页。返回 `(留下的, 是否该自动续取下一页)`：原页非空、过滤后
    /// 为空且 `has_more` 时续取（基线 `loadNext = hasMore`）。
    #[must_use]
    pub fn apply(&self, items: Vec<DynCard>, has_more: Option<bool>) -> (Vec<DynCard>, bool) {
        let (keep, load_next) = self.keep_mask(&items, has_more);
        let kept = items
            .into_iter()
            .zip(keep)
            .filter_map(|(c, k)| k.then_some(c))
            .collect();
        (kept, load_next)
    }

    /// 同 [`Self::apply`]，只给出每条留不留，供要同时过滤平行数组的调用方。
    #[must_use]
    pub fn keep_mask(&self, items: &[DynCard], has_more: Option<bool>) -> (Vec<bool>, bool) {
        let keep: Vec<bool> = items.iter().map(|c| !self.removes(c)).collect();
        let load_next = !items.is_empty() && !keep.contains(&true) && has_more == Some(true);
        (keep, load_next)
    }
}

// ======================================== 折叠

/// 点「展开」后要变为可见的下标：紧跟在第 `index` 条之后的 `ids_len` 条，
/// 截到列表末尾。
#[must_use]
pub fn unfold_range(index: usize, ids_len: usize, len: usize) -> Range<usize> {
    let start = index.saturating_add(1).min(len);
    let end = index.saturating_add(1).saturating_add(ids_len).min(len);
    start..end
}

// ======================================== 点开去哪

/// 点开卡片要去的地方。宿主按 [`DynOpenKind`] 分支，只做导航与平台调用。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
pub enum DynOpenKind {
    /// 动态详情页（带着卡片本身去）。
    #[default]
    Detail,
    /// 正文链接被折叠过：按 id 重新取详情再进。
    DetailById,
    /// 图文（opus）阅读页，`id` 是动态 id。
    Opus,
    /// 专栏阅读页，`id` 是动态 id（基线同样以 opus 方式打开）。
    Article,
    /// 稿件。`try_pgc` 时宿主先按 `url` 尝试番剧跳转，失败再进视频页。
    Video,
    /// 合集：按 `aid` 进视频页。
    UgcSeason,
    /// 番剧分集 `ep_id`。
    PgcEp,
    /// 直播间 `room_id`。
    LiveRoom,
    /// 收藏夹详情 `media_id`。
    FavDetail,
    /// 网页 `url`。
    Web,
    /// 课程 `season_id`。
    Pugv,
    /// 暂不支持（老式番剧动态），宿主提示。
    Unsupported,
    /// 什么也不做（例如收藏夹卡没有链接）。
    Nothing,
}

/// [`open_target`] 的结果。只有与 `kind` 相关的字段有值。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct DynOpenTarget {
    pub kind: DynOpenKind,
    pub id: Option<String>,
    pub bvid: Option<String>,
    pub aid: Option<i64>,
    pub cover: Option<String>,
    pub title: Option<String>,
    pub try_pgc: bool,
    pub url: Option<String>,
    pub room_id: Option<i64>,
    pub ep_id: Option<i64>,
    pub season_id: Option<i64>,
    pub media_id: Option<String>,
}

/// 点开去哪的输入。从 [`DynCard`] 取（[`DynCard::open_input`]），也可由
/// 宿主从别的来源（详情、空间动态）的卡片填——那几处还没下沉。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DynOpenInput {
    pub dyn_type: String,
    pub id_str: Option<String>,
    pub comment_type: Option<i64>,
    /// 正文里的网页链接被折叠成了「网页链接」。
    pub link_folded: bool,
    pub archive: Option<DynArchive>,
    pub ugc_season: Option<DynArchive>,
    pub pgc: Option<DynArchive>,
    pub courses: Option<DynArchive>,
    pub live_id: Option<i64>,
    pub live_rcmd_room_id: Option<i64>,
    pub subscription_room_id: Option<i64>,
    pub medialist: Option<DynMedialist>,
}

impl DynCard {
    /// 取点开去哪的输入。`link_folded` 是渲染正文时才知道的，由宿主给。
    #[must_use]
    pub fn open_input(&self, link_folded: bool) -> DynOpenInput {
        let major = self.content.as_ref().and_then(|c| c.major.as_ref());
        DynOpenInput {
            dyn_type: self.type_name.clone().unwrap_or_default(),
            id_str: self.id_str.clone(),
            comment_type: self.basic.as_ref().and_then(|b| b.comment_type),
            link_folded,
            archive: major.and_then(|m| m.archive.clone()),
            ugc_season: major.and_then(|m| m.ugc_season.clone()),
            pgc: major.and_then(|m| m.pgc.clone()),
            courses: major.and_then(|m| m.courses.clone()),
            live_id: major.and_then(|m| m.live.as_ref()).and_then(|l| l.id),
            live_rcmd_room_id: major
                .and_then(|m| m.live_rcmd.as_ref())
                .and_then(|l| l.room_id),
            subscription_room_id: major
                .and_then(|m| m.subscription_live.as_ref())
                .and_then(|l| l.room_id),
            medialist: major.and_then(|m| m.medialist.clone()),
        }
    }
}

/// 点开卡片去哪（基线 `PageUtils.pushDynDetail`）。
///
/// `force_detail` 对应基线的 `isPush`（点评论按钮等）：不看类型，直接进
/// 详情 / 图文页。
///
/// 与基线的一处差别：基线在类型对得上、卡片却缺数据时用 `!` 断言直接
/// 抛异常（多数场景什么也不发生）；这里退回动态详情，至少能打开。
#[must_use]
pub fn open_target(input: &DynOpenInput, force_detail: bool) -> DynOpenTarget {
    let detail = || {
        if input.comment_type == Some(12) {
            DynOpenTarget {
                kind: DynOpenKind::Opus,
                id: input.id_str.clone(),
                ..Default::default()
            }
        } else if input.link_folded {
            DynOpenTarget {
                kind: DynOpenKind::DetailById,
                id: input.id_str.clone(),
                ..Default::default()
            }
        } else {
            DynOpenTarget {
                kind: DynOpenKind::Detail,
                id: input.id_str.clone(),
                ..Default::default()
            }
        }
    };
    if force_detail {
        return detail();
    }
    let simple = |kind| DynOpenTarget {
        kind,
        ..Default::default()
    };
    match DynType::parse(&input.dyn_type) {
        DynType::Av => match &input.archive {
            Some(arc) if arc.bvid.is_some() && arc.cover.is_some() => DynOpenTarget {
                kind: DynOpenKind::Video,
                bvid: arc.bvid.clone(),
                aid: arc.aid,
                cover: arc.cover.clone(),
                title: arc.title.clone(),
                try_pgc: arc.archive_type == Some(2),
                url: arc.jump_url.clone(),
                ..Default::default()
            },
            _ => detail(),
        },
        DynType::Article => DynOpenTarget {
            kind: DynOpenKind::Article,
            id: input.id_str.clone(),
            ..Default::default()
        },
        DynType::Pgc => simple(DynOpenKind::Unsupported),
        DynType::Live => match input.live_id {
            Some(room_id) => DynOpenTarget {
                kind: DynOpenKind::LiveRoom,
                room_id: Some(room_id),
                ..Default::default()
            },
            None => detail(),
        },
        DynType::LiveRcmd => match input.live_rcmd_room_id {
            Some(room_id) => DynOpenTarget {
                kind: DynOpenKind::LiveRoom,
                room_id: Some(room_id),
                ..Default::default()
            },
            None => detail(),
        },
        DynType::SubscriptionNew => match input.subscription_room_id {
            Some(room_id) => DynOpenTarget {
                kind: DynOpenKind::LiveRoom,
                room_id: Some(room_id),
                ..Default::default()
            },
            None => detail(),
        },
        DynType::UgcSeason => match &input.ugc_season {
            Some(season) if season.aid.is_some() && season.cover.is_some() => DynOpenTarget {
                kind: DynOpenKind::UgcSeason,
                aid: season.aid,
                cover: season.cover.clone(),
                title: season.title.clone(),
                ..Default::default()
            },
            _ => detail(),
        },
        DynType::PgcUnion => match input.pgc.as_ref().and_then(|p| p.epid) {
            Some(ep_id) => DynOpenTarget {
                kind: DynOpenKind::PgcEp,
                ep_id: Some(ep_id),
                ..Default::default()
            },
            // 基线：有 pgc 但没 epid 什么也不做。
            None if input.pgc.is_some() => simple(DynOpenKind::Nothing),
            None => detail(),
        },
        DynType::Medialist => match &input.medialist {
            Some(ml) => match &ml.jump_url {
                Some(url) if url.contains("medialist/detail/ml") => DynOpenTarget {
                    kind: DynOpenKind::FavDetail,
                    media_id: ml.id.clone(),
                    cover: ml.cover.clone(),
                    ..Default::default()
                },
                Some(url) => DynOpenTarget {
                    kind: DynOpenKind::Web,
                    url: Some(url.clone()),
                    ..Default::default()
                },
                None => simple(DynOpenKind::Nothing),
            },
            None => simple(DynOpenKind::Nothing),
        },
        DynType::CoursesSeason => match &input.courses {
            Some(c) => DynOpenTarget {
                kind: DynOpenKind::Pugv,
                season_id: c.id,
                ..Default::default()
            },
            None => detail(),
        },
        _ => detail(),
    }
}

/// 在动态详情页里点顶部那张卡本身还跳不跳（基线 `DynamicPanel` 的 `isDetail`
/// 分支）：只有稿件、合集、番剧、课程、直播、直播推荐、收藏夹这几类会跳去
/// 各自的页面，其余（会进详情的，就是这一页自己）什么也不做。
#[must_use]
pub const fn opens_from_detail(kind: DynType) -> bool {
    matches!(
        kind,
        DynType::Av
            | DynType::UgcSeason
            | DynType::PgcUnion
            | DynType::Pgc
            | DynType::Live
            | DynType::LiveRcmd
            | DynType::Medialist
            | DynType::CoursesSeason
    )
}

/// 动态详情的评论区：评论区 id（`oid`）与评论区类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct DynReplyTarget {
    pub oid: i64,
    pub kind: i64,
}

/// 动态详情的评论区按什么打开（基线 `DynamicDetailController.onInit`）：卡片
/// `basic` 里的 `comment_type` 非 0、`comment_id_str` 非空且是整数时直接用；
/// 否则返回 `None`，由宿主按 id 取一次详情，再用详情的 `basic` 判一次。
///
/// 与基线的一处差别：基线对解析不了的 `comment_id_str` 直接 `int.parse` 抛异常
/// （评论区一直转圈）；这里当作没有，走取详情那条路。
#[must_use]
pub fn reply_target(
    comment_type: Option<i64>,
    comment_id_str: Option<&str>,
) -> Option<DynReplyTarget> {
    let kind = comment_type.filter(|&t| t != 0)?;
    let oid = comment_id_str.filter(|s| !s.is_empty())?.parse().ok()?;
    Some(DynReplyTarget { oid, kind })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn only_media_cards_open_from_detail() {
        let yes = [
            "DYNAMIC_TYPE_AV",
            "DYNAMIC_TYPE_UGC_SEASON",
            "DYNAMIC_TYPE_PGC_UNION",
            "DYNAMIC_TYPE_PGC",
            "DYNAMIC_TYPE_LIVE",
            "DYNAMIC_TYPE_LIVE_RCMD",
            "DYNAMIC_TYPE_MEDIALIST",
            "DYNAMIC_TYPE_COURSES_SEASON",
        ];
        for t in yes {
            assert!(opens_from_detail(DynType::parse(t)), "{t}");
        }
        for t in [
            "DYNAMIC_TYPE_WORD",
            "DYNAMIC_TYPE_DRAW",
            "DYNAMIC_TYPE_FORWARD",
            "DYNAMIC_TYPE_ARTICLE",
            "DYNAMIC_TYPE_COMMON_SQUARE",
            "DYNAMIC_TYPE_MUSIC",
            "DYNAMIC_TYPE_WHATEVER",
            "",
        ] {
            assert!(!opens_from_detail(DynType::parse(t)), "{t}");
        }
    }

    #[test]
    fn reply_target_needs_a_type_and_a_numeric_id() {
        let t = |ty, id| reply_target(ty, id);
        assert_eq!(
            t(Some(11), Some("123")),
            Some(DynReplyTarget { oid: 123, kind: 11 })
        );
        assert_eq!(
            t(Some(17), Some("9007199254740993")),
            Some(DynReplyTarget {
                oid: 9_007_199_254_740_993,
                kind: 17
            })
        );
        assert_eq!(t(None, Some("123")), None);
        assert_eq!(t(Some(0), Some("123")), None);
        assert_eq!(t(Some(11), None), None);
        assert_eq!(t(Some(11), Some("")), None);
        assert_eq!(t(Some(11), Some("abc")), None);
        let card = DynCard {
            basic: Some(DynBasic {
                comment_id_str: Some("42".to_owned()),
                comment_type: Some(1),
                rid_str: None,
            }),
            ..DynCard::default()
        };
        assert_eq!(
            card.reply_target(),
            Some(DynReplyTarget { oid: 42, kind: 1 })
        );
        assert_eq!(DynCard::default().reply_target(), None);
    }

    fn card(id: &str, mid: i64) -> DynCard {
        DynCard {
            id_str: Some(id.to_owned()),
            kind: DynType::Word,
            type_name: Some("DYNAMIC_TYPE_WORD".to_owned()),
            author: Some(DynAuthor {
                mid: Some(mid),
                ..Default::default()
            }),
            content: Some(DynContent {
                desc: Some(DynText {
                    text: Some(format!("正文{id}")),
                    nodes: vec![],
                }),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn with_goods(mut c: DynCard) -> DynCard {
        c.content.get_or_insert_with(Default::default).additional = Some(DynAdditional {
            kind: AdditionalType::Goods,
            ..Default::default()
        });
        c
    }

    #[test]
    fn tab_query_matches_baseline() {
        let q = DynTab::Video.query(Some(1), Some("abc"));
        assert_eq!(q[0], ("type".to_owned(), "video".to_owned()));
        assert_eq!(q[1], ("offset".to_owned(), "abc".to_owned()));
        assert_eq!(q[2].0, "features");
        let q = DynTab::Up.query(Some(42), None);
        assert_eq!(q[0], ("host_mid".to_owned(), "42".to_owned()));
        assert_eq!(q.len(), 2);
        assert_eq!(DynTab::from_index(3), DynTab::Article);
        assert_eq!(DynTab::from_index(9), DynTab::All);
    }

    #[test]
    fn filter_goods_banword_temp() {
        let settings = DynFilterSettings {
            ban_word: "广告|SALE".to_owned(),
            anti_goods: true,
            temp_banned: vec![7],
        };
        let f = DynFeedFilter::compile(&settings, DynTab::All).unwrap();
        assert!(f.removes(&with_goods(card("1", 1))));
        let mut fwd = card("2", 1);
        fwd.orig = Some(Box::new(with_goods(card("3", 2))));
        assert!(f.removes(&fwd), "原动态带货也算");
        let mut ad = card("4", 1);
        ad.content.as_mut().unwrap().desc.as_mut().unwrap().text = Some("限时 sale".to_owned());
        assert!(f.removes(&ad), "屏蔽词忽略大小写");
        assert!(f.removes(&card("5", 7)), "临时屏蔽");
        assert!(!f.removes(&card("6", 8)));

        let up = DynFeedFilter::compile(&settings, DynTab::Up).unwrap();
        assert!(!up.removes(&card("5", 7)), "UP 标签不按临时屏蔽过滤");
    }

    #[test]
    fn filter_off_by_default() {
        let f = DynFeedFilter::compile(&DynFilterSettings::default(), DynTab::All).unwrap();
        assert!(!f.removes(&with_goods(card("1", 1))));
    }

    #[test]
    fn divergent_ban_word_is_rejected() {
        let settings = DynFilterSettings {
            ban_word: r"\d+".to_owned(),
            ..Default::default()
        };
        assert!(DynFeedFilter::compile(&settings, DynTab::All).is_err());
    }

    #[test]
    fn match_text_order() {
        let mut c = card("1", 1);
        let content = c.content.as_mut().unwrap();
        content.major = Some(DynMajor {
            kind: MajorType::Archive,
            archive: Some(DynArchive {
                title: Some("稿件".to_owned()),
                ..Default::default()
            }),
            opus: Some(DynOpus {
                title: Some("标题".to_owned()),
                summary: Some(DynText {
                    text: Some("摘要".to_owned()),
                    nodes: vec![],
                }),
                ..Default::default()
            }),
            ..Default::default()
        });
        assert_eq!(c.match_text(), "标题摘要正文1稿件");
    }

    #[test]
    fn apply_reports_load_next() {
        let settings = DynFilterSettings {
            temp_banned: vec![1],
            ..Default::default()
        };
        let f = DynFeedFilter::compile(&settings, DynTab::All).unwrap();
        let (kept, next) = f.apply(vec![card("1", 1)], Some(true));
        assert!(kept.is_empty() && next);
        let (_, next) = f.apply(vec![card("1", 1)], Some(false));
        assert!(!next);
        let (_, next) = f.apply(vec![], Some(true));
        assert!(!next, "原页本来就空不续取");
        let (kept, next) = f.apply(vec![card("1", 1), card("2", 2)], Some(true));
        assert_eq!(kept.len(), 1);
        assert!(!next);
    }

    #[test]
    fn unfold_range_clamps() {
        assert_eq!(unfold_range(2, 3, 10), 3..6);
        assert_eq!(unfold_range(8, 3, 10), 9..10);
        assert_eq!(unfold_range(9, 3, 10), 10..10);
    }

    fn input(t: &str) -> DynOpenInput {
        DynOpenInput {
            dyn_type: t.to_owned(),
            id_str: Some("100".to_owned()),
            ..Default::default()
        }
    }

    #[test]
    fn open_target_by_type() {
        let mut av = input("DYNAMIC_TYPE_AV");
        av.archive = Some(DynArchive {
            bvid: Some("BV1".to_owned()),
            cover: Some("c".to_owned()),
            archive_type: Some(2),
            jump_url: Some("//www.bilibili.com/bangumi/play/ep1".to_owned()),
            ..Default::default()
        });
        let t = open_target(&av, false);
        assert_eq!(t.kind, DynOpenKind::Video);
        assert!(t.try_pgc);
        assert_eq!(open_target(&av, true).kind, DynOpenKind::Detail);

        assert_eq!(
            open_target(&input("DYNAMIC_TYPE_ARTICLE"), false).kind,
            DynOpenKind::Article
        );
        assert_eq!(
            open_target(&input("DYNAMIC_TYPE_PGC"), false).kind,
            DynOpenKind::Unsupported
        );
        let mut live = input("DYNAMIC_TYPE_LIVE_RCMD");
        live.live_rcmd_room_id = Some(5);
        assert_eq!(open_target(&live, false).room_id, Some(5));

        let mut ml = input("DYNAMIC_TYPE_MEDIALIST");
        ml.medialist = Some(DynMedialist {
            id: Some("9".to_owned()),
            jump_url: Some("https://www.bilibili.com/medialist/detail/ml9".to_owned()),
            ..Default::default()
        });
        assert_eq!(open_target(&ml, false).kind, DynOpenKind::FavDetail);
        ml.medialist.as_mut().unwrap().jump_url = Some("https://x".to_owned());
        assert_eq!(open_target(&ml, false).kind, DynOpenKind::Web);

        let mut pgc = input("DYNAMIC_TYPE_PGC_UNION");
        pgc.pgc = Some(DynArchive::default());
        assert_eq!(open_target(&pgc, false).kind, DynOpenKind::Nothing);
        pgc.pgc.as_mut().unwrap().epid = Some(3);
        assert_eq!(open_target(&pgc, false).ep_id, Some(3));

        let mut word = input("DYNAMIC_TYPE_WORD");
        assert_eq!(open_target(&word, false).kind, DynOpenKind::Detail);
        word.link_folded = true;
        assert_eq!(open_target(&word, false).kind, DynOpenKind::DetailById);
        word.comment_type = Some(12);
        assert_eq!(open_target(&word, false).kind, DynOpenKind::Opus);

        // 缺数据退回详情而不是崩。
        assert_eq!(
            open_target(&input("DYNAMIC_TYPE_AV"), false).kind,
            DynOpenKind::Detail
        );
    }
}
