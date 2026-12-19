//! 未登录会话：匿名设备标识（`buvid3` / `buvid4`）与 WBI 的 mixin key。
//!
//! 基线那边对应 `AnonymousAccount._getBuvid` 与 `WbiSign.getWbiKeys`。
//!
//! - **buvid3 / buvid4** 持久化在凭据存储里（#407，`crate::credentials`）：
//!   第一次运行时向 spi 取一次并存下，之后每次启动直接用存下的，服务端看到的
//!   始终是同一台设备。基线只放在内存的 cookie jar 里、每次启动重取，这里
//!   刻意不跟（见 ADR-005）。没存下（取失败、移动端暂无存储位置）时才每次取。
//! - **mixin key** 按天轮换，缓存规则在 `bili_protocol::keys::MixinKeyCache`；
//!   这里只缓存当次进程内的值。进程跨午夜仍用旧 key 时，服务端会以 -352 之类
//!   的业务错误拒绝，用户点重试会走到下一次 [`Session::get`]——见下面
//!   [`Session::invalidate`] 的调用点。
//!
//! 取 buvid 失败**不阻塞**取数：热门不带也能取到，只是更容易被风控；
//! 取 mixin key 失败则 Web / 桌面端推荐没法签名，那一条明确报错。
//!
//! App 端接口（推荐的 App 来源、直播）的 `buvid` 头是另一个东西：本地生成的
//! 设备 buvid（基线 `LoginUtils.generateBuvid`，存在 `Pref.buvid`），第一次
//! 运行生成后存进凭据存储，之后不再变——换一次等于换一台设备。
//!
//! ## 登录态（#408）
//!
//! 每个请求按接口选账号（`bili_domain::account` 的接口表，#406）：选到已登录
//! 账号时，Web 接口带它的 cookie / 账号头 / csrf，App 与 gRPC 接口带它的
//! `access_key`（拼法在 `bili_api::account_request`）；选到未登录身份时与
//! 之前完全一样。调用点给出的接口串见 [`api`]，账号每次请求时现查，登录、
//! 换账号之后的下一个请求就生效。

use std::sync::{Arc, Mutex};
use std::time::Duration;

use bili_api::http::{HttpGet, HttpTransport, RequestContext, TransportConfig};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::redact::Redacted;

use bili_domain::account::Account;

use crate::credentials::{CredentialStore, fp};

/// 调用点用到的接口串：基线 `Api.*` 的**原值**（`bili_domain::account` 的
/// 接口表按原值整串比对，有的带主机）。按它们查出该用哪个账号；与基线同一
/// 张表，测试里钉住每一条落在哪个槽位。标了 `allow(dead_code)` 的那几条，
/// 调用点与同槽位的另一条共用一个上下文（例如推荐页六种列表共用 [`HOT`]），
/// 留在这里是为了让测试证明「共用」成立。
pub mod api {
    // 推荐槽位
    pub const HOT: &str = "/x/web-interface/popular";
    #[allow(dead_code)] // 与同一槽位的常量共用上下文，只在测试里钉住
    pub const RCMD_WEB: &str = "/x/web-interface/wbi/index/top/feed/rcmd";
    pub const RCMD_APP: &str = "https://app.bilibili.com/x/v2/feed/index";
    #[allow(dead_code)] // 与同一槽位的常量共用上下文，只在测试里钉住
    pub const RANK: &str = "/x/web-interface/ranking/v2";
    #[allow(dead_code)] // 与同一槽位的常量共用上下文，只在测试里钉住
    pub const PGC_RANK: &str = "/pgc/web/rank/list";
    #[allow(dead_code)] // 与同一槽位的常量共用上下文，只在测试里钉住
    pub const PGC_SEASON_RANK: &str = "/pgc/season/rank/web/list";
    pub const LIVE_FEED: &str = "https://api.live.bilibili.com/xlive/app-interface/v2/index/feed";
    #[allow(dead_code)] // 与同一槽位的常量共用上下文，只在测试里钉住
    pub const LIVE_SECOND_LIST: &str =
        "https://api.live.bilibili.com/xlive/app-interface/v2/second/getList";
    pub const RELATED: &str = "/x/web-interface/archive/related";
    pub const PGC_INDEX: &str = "/pgc/season/index/result";
    pub const SERIES_ONE: &str = "/x/web-interface/popular/series/one";
    pub const SERIES_LIST: &str = "/x/web-interface/popular/series/list";
    pub const PRECIOUS: &str = "/x/web-interface/popular/precious";
    pub const SEARCH_DEFAULT: &str = "/x/web-interface/wbi/search/default";
    pub const SEARCH_TRENDING: &str = "/x/v2/search/trending/ranking";
    pub const SEARCH_RECOMMEND: &str = "https://app.bilibili.com/x/v2/search/recommend";
    pub const SEARCH_SUGGEST: &str = "/x/web-interface/suggest";
    pub const SEARCH_ALL: &str = "/x/web-interface/wbi/search/all/v2";
    pub const SEARCH_TYPE: &str = "/x/web-interface/wbi/search/type";
    // 网页投稿的投稿搜索（#463），基线 `RustSpace.archiveSearch` 写明走推荐槽位
    pub const SEARCH_ARCHIVE: &str = "/x/space/wbi/arc/search";
    // 记录观看槽位
    pub const VIDEO_VIEW: &str = "/x/web-interface/wbi/view";
    // 网页投稿的合集 / 列表（#463），基线 `RustSpace.seasonWeb` 写明走记录观看槽位
    pub const SEASON_ARCHIVES: &str = "/x/polymer/web-space/seasons_archives_list";
    pub const SERIES_ARCHIVES: &str = "/x/series/archives";
    // 直播间（#566）：取流、H5 房间信息、进房上报，基线 `Api.liveRoomInfo` /
    // `liveRoomInfoH5` / `roomEntryAction`，都挂在直播域上、写全地址。
    pub const LIVE_ROOM_PLAY_INFO: &str =
        "https://api.live.bilibili.com/xlive/web-room/v2/index/getRoomPlayInfo";
    pub const LIVE_ROOM_H5: &str =
        "https://api.live.bilibili.com/xlive/web-room/v1/index/getH5InfoByRoom";
    pub const ROOM_ENTRY_ACTION: &str =
        "https://api.live.bilibili.com/xlive/web-room/v1/index/roomEntryAction";
    // 直播间弹幕（#567）：长连接 token、历史弹幕、屏蔽设置（「记录观看」槽位），
    // 屏蔽发送者与举报弹幕（主账号）。基线 `Api.liveRoomDmToken` /
    // `liveRoomDmPrefetch` / `getLiveInfoByUser` / `liveShieldUser` / `liveDmReport`。
    pub const LIVE_DM_TOKEN: &str =
        "https://api.live.bilibili.com/xlive/web-room/v1/index/getDanmuInfo";
    pub const LIVE_DM_PREFETCH: &str =
        "https://api.live.bilibili.com/xlive/web-room/v1/dM/gethistory";
    pub const LIVE_INFO_BY_USER: &str =
        "https://api.live.bilibili.com/xlive/web-room/v1/index/getInfoByUser";
    pub const LIVE_SHIELD_USER: &str = "https://api.live.bilibili.com/liveact/shield_user";
    // 直播弹幕屏蔽页（#571，主账号），基线 `Api.addShieldKeyword` / `delShieldKeyword`。
    pub const LIVE_ADD_SHIELD_KEYWORD: &str =
        "https://api.live.bilibili.com/xlive/web-ucenter/v1/banned/AddShieldKeyword";
    pub const LIVE_DEL_SHIELD_KEYWORD: &str =
        "https://api.live.bilibili.com/xlive/web-ucenter/v1/banned/DelShieldKeyword";
    pub const LIVE_DM_REPORT: &str =
        "https://api.live.bilibili.com/xlive/web-ucenter/v1/dMReport/Report";
    // 醒目留言（#568）：进房取列表（「记录观看」槽位）与举报（主账号），基线
    // `Api.superChatMsg` / `LiveHttp.superChatReport`。
    pub const LIVE_SC_LIST: &str = "https://api.live.bilibili.com/av/v1/SuperChat/getMessageList";
    pub const LIVE_SC_REPORT: &str = "https://api.live.bilibili.com/av/v1/SuperChat/report";
    // 发弹幕、直播表情（主账号）与点赞上报（「记录观看」槽位）（#569），基线
    // `Api.sendLiveMsg` / `getLiveEmoticons` / `liveLikeReport`。
    pub const LIVE_SEND_MSG: &str = "https://api.live.bilibili.com/msg/send";
    // 视频发弹幕（#766），基线 `Api.shootDanmaku`（不在接口表里，落到主账号）
    pub const SHOOT_DANMAKU: &str = "/x/v2/dm/post";
    pub const LIVE_EMOTICONS: &str =
        "https://api.live.bilibili.com/xlive/web-ucenter/v2/emoticon/GetEmoticons";
    pub const LIVE_LIKE_REPORT: &str =
        "https://api.live.bilibili.com/xlive/app-ucenter/v1/like_info_v3/like/likeReportV3";
    // 直播观看心跳（#1005，「记录观看」槽位），上游 `Api.liveTraceE` / `liveTraceX`。
    pub const LIVE_TRACE_E: &str =
        "https://live-trace.bilibili.com/xlive/data-interface/v1/x25Kn/E";
    #[allow(dead_code)] // 与 `LIVE_TRACE_E` 同槽位、共用上下文，只在测试里钉住
    pub const LIVE_TRACE_X: &str =
        "https://live-trace.bilibili.com/xlive/data-interface/v1/x25Kn/X";
    // 直播间贡献榜（#570，主账号），基线 `Api.liveContributionRank`。
    pub const LIVE_CONTRIBUTION_RANK: &str =
        "https://api.live.bilibili.com/xlive/general-interface/v1/rank/queryContributionRank";
    // 直播「全部标签」页（#572）：分区列表（「推荐」槽位）与我的常用标签的取 / 存
    // （主账号），基线 `Api.liveAreaList` / `getLiveFavTag` / `setLiveFavTag`。
    pub const LIVE_AREA_LIST: &str =
        "https://api.live.bilibili.com/xlive/app-interface/v2/index/getAreaList";
    pub const LIVE_FAV_TAG: &str =
        "https://api.live.bilibili.com/xlive/app-interface/v2/second/get_fav_tag";
    pub const LIVE_SET_FAV_TAG: &str =
        "https://api.live.bilibili.com/xlive/app-interface/v2/second/set_fav_tag";
    // 关注的直播（#575，主账号），基线 `Api.liveFollow`。
    pub const LIVE_FOLLOW: &str = "https://api.live.bilibili.com/xlive/web-ucenter/user/following";
    // 直播分区详情（#573）：同一父分区下的子分区（「推荐」槽位），基线
    // `Api.liveRoomAreaList`。
    pub const LIVE_ROOM_AREA_LIST: &str = "https://api.live.bilibili.com/room/v1/Area/getList";
    // 首页直播卡片「不感兴趣」（#576，「推荐」槽位），基线 `Api.liveFeedback`。
    pub const LIVE_FEEDBACK: &str =
        "https://api.live.bilibili.com/xlive/app-interface/v2/index/feedback";
    // 直播搜索（#574，「推荐」槽位），基线 `Api.liveSearch`。
    pub const LIVE_SEARCH: &str =
        "https://api.live.bilibili.com/xlive/app-interface/v2/search_live";
    // 取流槽位
    pub const PLAY_URL: &str = "/x/player/wbi/playurl";
    // 空间头部的充电排行、大航海与勋章墙（#467），基线 `Api.upowerRank` /
    // `memberGuard` / `liveMedalWall`（后两条挂在直播域上，写全地址同基线）。
    pub const UPOWER_RANK: &str = "/x/upower/up/member/rank/v2";
    pub const MEMBER_GUARD: &str =
        "https://api.live.bilibili.com/xlive/app-ucenter/v1/guard/MainGuardCardAll";
    pub const LIVE_MEDAL_WALL: &str =
        "https://api.live.bilibili.com/xlive/web-ucenter/user/MedalWall";
    // 粉丝勋章（#1006，主账号）：列表、自己在某主播下的勋章、佩戴 / 取下 / 删除、
    // 展示设置的读写。上游 `Api.fansMedalPanel` 等都不在 `apiTypeSet` 里，写操作取的是
    // `Accounts.main.csrf`，同落主账号。
    pub const FANS_MEDAL_PANEL: &str =
        "https://api.live.bilibili.com/xlive/app-ucenter/v1/fansMedal/panel";
    pub const FANS_MEDAL_USER_INFO: &str =
        "https://api.live.bilibili.com/xlive/app-ucenter/v1/fansMedal/user_medal_info";
    pub const FANS_MEDAL_WEAR: &str =
        "https://api.live.bilibili.com/xlive/app-ucenter/v1/fansMedal/wear";
    pub const FANS_MEDAL_TAKE_OFF: &str =
        "https://api.live.bilibili.com/xlive/app-ucenter/v1/fansMedal/take_off";
    pub const FANS_MEDAL_DEL: &str =
        "https://api.live.bilibili.com/xlive/app-ucenter/v1/fansMedal/web_room/del_medal";
    pub const LIVE_CONFIG_PLUGS: &str =
        "https://api.live.bilibili.com/xlive/web-ucenter/v1/labs/ConfigPlugs";
    pub const LIVE_EDIT_PLUGS: &str =
        "https://api.live.bilibili.com/xlive/web-ucenter/v1/labs/EditPlugs";
    // 主账号
    pub const PGC_TIMELINE: &str = "/pgc/web/timeline";
    /// 索引筛选条件（#657）：不在基线的接口表里，落到主账号（同基线）。
    pub const PGC_INDEX_CONDITION: &str = "/pgc/season/index/condition";
    #[allow(dead_code)] // 登录页直接用主账号取，这里只在测试里钉住它归主账号
    pub const USER_INFO: &str = "/x/web-interface/nav";
    // 「我的」页（#421）：计数、收藏夹、稍后再看、订阅。观看记录不走接口表，
    // 用基线 `Accounts.history`（见 `CredentialStore::history_account`）。
    pub const USER_STAT: &str = "/x/web-interface/nav/stat";
    pub const USER_FAV_FOLDER: &str = "/x/v3/fav/folder/created/list";
    pub const SEE_YOU_LATER: &str = "/x/v2/history/toview/web";
    pub const USER_SUB_FOLDER: &str = "/x/v3/fav/folder/collected/list";
    // 稍后再看页（#423）：移除、清空、复制 / 移动到收藏夹与选收藏夹，基线
    // 都是 `Accounts.main`（`RustHistory.toViewDel` / `toViewClear`、
    // `RustFav.allFavFolders` / `copyOrMoveFav` 按路径查表落到主账号）。
    pub const TO_VIEW_DEL: &str = "/x/v2/history/toview/v2/dels";
    pub const TO_VIEW_CLEAR: &str = "/x/v2/history/toview/clear";
    pub const COPY_TO_VIEW: &str = "/x/v2/history/toview/copy";
    pub const MOVE_TO_VIEW: &str = "/x/v2/history/toview/move";
    pub const FAV_FOLDER_ALL: &str = "/x/v3/fav/folder/created/list-all";
    // 收藏夹详情与收藏夹内搜索（#424）：基线 `RustFav` 的这一族按路径查表，
    // 全落到主账号。
    pub const FAV_RESOURCE_LIST: &str = "/x/v3/fav/resource/list";
    pub const FAV_VIDEO: &str = "/x/v3/fav/resource/batch-deal";
    // 详情页快速收藏时「已收藏就全部移出」（#427），基线 `RustFav.unfavAll`。
    pub const UNFAV_ALL: &str = "/x/v3/fav/resource/unfav-all";
    pub const COPY_FAV: &str = "/x/v3/fav/resource/copy";
    pub const MOVE_FAV: &str = "/x/v3/fav/resource/move";
    pub const CLEAN_FAV: &str = "/x/v3/fav/resource/clean";
    pub const DELETE_FOLDER: &str = "/x/v3/fav/folder/del";
    pub const FAV_FAV_FOLDER: &str = "/x/v3/fav/folder/fav";
    pub const UNFAV_FAV_FOLDER: &str = "/x/v3/fav/folder/unfav";
    /// 订阅的合集详情、取消订阅合集（#428）。
    pub const FAV_SEASON_LIST: &str = "/x/space/fav/season/list";
    pub const UNFAV_SEASON: &str = "/x/v3/fav/season/unfav";
    // 新建 / 编辑收藏夹、两种排序、封面上传（#425），基线同样全落到主账号。
    pub const FAV_FOLDER_INFO: &str = "/x/v3/fav/folder/info";
    pub const ADD_FOLDER: &str = "/x/v3/fav/folder/add";
    pub const EDIT_FOLDER: &str = "/x/v3/fav/folder/edit";
    pub const SORT_FAV_FOLDER: &str = "/x/v3/fav/folder/sort";
    pub const SORT_FAV: &str = "/x/v3/fav/resource/sort";
    pub const UPLOAD_IMAGE: &str = "/x/upload/web/image";
    // 三张日志（#412），基线 `Api.loginLog` / `coinLog` / `expLog`
    pub const LOGIN_LOG: &str = "/x/member/web/login/log";
    pub const COIN_LOG: &str = "/x/member/web/coin/log";
    pub const EXP_LOG: &str = "/x/member/web/exp/log";
    // 收藏页其余标签（#426），基线 `Api.favPgc` / `pgcUpdate` / `pgcDel` /
    // `favArticle` / `communityAction` / `noteList` / `userNoteList` / `delNote` /
    // `favTopicList` / `delFavTopic` / `favPugv` / `delFavPugv`
    pub const FAV_PGC: &str = "/x/space/bangumi/follow/list";
    pub const PGC_UPDATE: &str = "/pgc/web/follow/status/update";
    pub const PGC_DEL: &str = "/pgc/web/follow/del";
    pub const FAV_ARTICLE: &str = "/x/polymer/web-dynamic/v1/opus/feed/fav";
    pub const COMMUNITY_ACTION: &str = "/x/community/cosmo/interface/simple_action";
    pub const NOTE_LIST: &str = "/x/note/list";
    pub const USER_NOTE_LIST: &str = "/x/note/publish/list/user";
    pub const DEL_NOTE: &str = "/x/note/del";
    pub const FAV_TOPIC_LIST: &str = "/x/topic/web/fav/list";
    pub const DEL_FAV_TOPIC: &str = "/x/topic/fav/sub/cancel";
    // 话题页（#496），基线 `Api.topicTop` / `topicFeed` / `topicFold` /
    // `dynTopicRcmd` / `addFavTopic` / `likeTopic`
    pub const TOPIC_TOP: &str = "https://app.bilibili.com/x/topic/web/details/top";
    pub const TOPIC_FEED: &str = "/x/polymer/web-dynamic/v1/feed/topic";
    pub const TOPIC_FOLD: &str = "/x/topic/web/details/fold";
    pub const TOPIC_RCMD: &str = "/x/topic/web/dynamic/rcmd";
    pub const ADD_FAV_TOPIC: &str = "/x/topic/fav/sub/add";
    pub const LIKE_TOPIC: &str = "/x/topic/like";
    // 比赛详情与部落（#656），基线 `Api.matchInfo` / `bubble`
    pub const MATCH_INFO: &str = "/x/esports/match/info";
    pub const BUBBLE: &str = "/x/tribee/v1/dyn/all";
    // 音乐详情（#655），基线 `Api.bgmDetail` / `bgmRecommend` / `wishUpdate`；
    // 视频简介的标签行（BGM 入口），基线 `Api.videoTags`
    pub const BGM_DETAIL: &str = "/x/copyright-music-publicity/bgm/detail";
    pub const BGM_RECOMMEND: &str = "/x/copyright-music-publicity/bgm/recommend_list";
    pub const BGM_WISH: &str = "/x/copyright-music-publicity/bgm/wish/update";
    pub const VIDEO_TAGS: &str = "/x/web-interface/view/detail/tag";
    pub const FAV_PUGV: &str = "/pugv/app/web/favorite/page";
    pub const DEL_FAV_PUGV: &str = "/pugv/app/web/favorite/del";
    // 关注 / 粉丝（#429），基线 `Api.followings` / `fans` / `followUpTag` /
    // `followUpGroup` / `followSearch` / `relation` / `relationMod` /
    // `addSpecial` / `delSpecial` / `memberCardInfo`
    pub const FOLLOWINGS: &str = "/x/relation/followings";
    pub const FANS: &str = "/x/relation/fans";
    pub const FOLLOW_UP_TAG: &str = "/x/relation/tags";
    pub const FOLLOW_UP_GROUP: &str = "/x/relation/tag";
    pub const FOLLOW_SEARCH: &str = "/x/relation/followings/search";
    pub const RELATION: &str = "/x/relation";
    pub const RELATION_MOD: &str = "/x/relation/modify";
    pub const ADD_SPECIAL: &str = "/x/relation/tag/special/add";
    pub const DEL_SPECIAL: &str = "/x/relation/tag/special/del";
    pub const MEMBER_CARD_INFO: &str = "/x/web-interface/card";
    // 共同关注与「我关注的人也关注了TA」（#468），基线 `Api.sameFollowing` /
    // `followedUp`（不在接口表里，落到主账号）
    pub const SAME_FOLLOWING: &str = "/x/relation/same/followings";
    pub const FOLLOWED_UP: &str = "/x/relation/followings/followed_upper";
    // 关注分组管理与设置分组面板（#430），基线 `Api.addUsers` /
    // `createFollowTag` / `updateFollowTag` / `delFollowTag` / `sortFollowTag`
    pub const ADD_USERS: &str = "/x/relation/tags/addUsers";
    pub const CREATE_FOLLOW_TAG: &str = "/x/relation/tag/create";
    pub const UPDATE_FOLLOW_TAG: &str = "/x/relation/tag/update";
    pub const DEL_FOLLOW_TAG: &str = "/x/relation/tag/del";
    pub const SORT_FOLLOW_TAG: &str = "/x/relation/tags/update_sort";
    // 黑名单（#431），基线 `Api.blackList`
    pub const BLACK_LIST: &str = "/x/relation/blacks";
    // 播放全部的播放列表（#433），基线 `Api.mediaList`（调用点写死 `Accounts.main`）
    pub const MEDIA_LIST: &str = "/x/v2/medialist/resource/list";
    // 空间「全部合集/列表」（#463），基线 `RustSpace.seasonSeries`（主账号）
    pub const SEASON_SERIES: &str = "/x/polymer/web-space/seasons_series_list";
    // 空间收藏 / 课堂 / 小店（#465），基线 `Api.spaceFav` / `spaceCheese` /
    // `spaceShop`（不在接口表里，落到主账号）
    pub const SPACE_FAV: &str = "/x/v3/fav/folder/space";
    pub const SPACE_CHEESE: &str = "/pugv/app/web/season/page";
    pub const SPACE_SHOP: &str = "https://mall.bilibili.com/community-hub/small_shop/feed/tab/item";
    // 关注动态流（#490），基线 `Api.followDynamic`（不在接口表里，落到主账号）
    pub const FOLLOW_DYNAMIC: &str = "/x/polymer/web-dynamic/v1/feed/all";
    // UP 主横条（#492），基线 `Api.dynUplist` / `followUp`（不在接口表里，落到主账号；
    // 「显示全部关注的 UP」翻页走 `FOLLOWINGS`，也是主账号）
    pub const DYN_UP_PORTAL: &str = "/x/polymer/web-dynamic/v1/portal";
    #[allow(dead_code)] // 与 `DYN_UP_PORTAL` 共用一个上下文，只在测试里钉住
    pub const DYN_UP_LIST: &str = "/x/polymer/web-dynamic/v1/uplist";
    // 空间动态 / 空间动态搜索（#499），基线 `Api.memberDynamic`（不在接口表里，
    // 落到主账号）/ `dynSearch`（「推荐」槽位：不同账号搜索结果可能不一样）
    pub const SPACE_DYNAMIC: &str = "/x/polymer/web-dynamic/v1/feed/space";
    pub const SPACE_DYN_SEARCH: &str = "/x/polymer/web-dynamic/v1/feed/space/search";
}

#[derive(Debug, Clone, Default)]
pub struct Anonymous {
    /// `buvid3=…; buvid4=…`；取失败时为 `None`。
    pub cookie: Option<String>,
    /// App 端接口的 `buvid` 头：设备 buvid，见模块文档。
    ///
    /// #336 起先借的是 spi 给的 `buvid3`，App 端推荐照常返回；但直播分区
    /// 列表拿它会 `-352`（#342 实测），于是改回与基线一致的本地生成。
    pub buvid: String,
    /// WBI mixin key；取失败时为 `None`。
    pub mixin_key: Option<String>,
}

pub struct Session {
    cached: Mutex<Option<Anonymous>>,
    /// 首次取数的闸门，见 [`Self::get`]。
    fetching: tokio::sync::Mutex<()>,
    credentials: Arc<CredentialStore>,
    /// 设备 buvid：启动时从凭据存储取，没有就生成并存下；设置页可改（#616）。
    device_buvid: Mutex<String>,
}

impl Session {
    pub fn new(credentials: Arc<CredentialStore>) -> Self {
        let stored = credentials.anonymous();
        let device_buvid = match stored.device_buvid {
            Some(b) => b.into_inner(),
            None => {
                let fresh = generate_device_buvid();
                credentials.update(|c| {
                    c.anonymous.device_buvid = Some(Redacted::new(fresh.clone()));
                });
                fresh
            }
        };
        // 验收「重启后不变」看这一行：两次启动的指纹应相同。
        eprintln!(
            "匿名身份：buvid3 {}、buvid4 {}、设备 buvid {}",
            fp(stored.buvid3.as_ref().map(|b| b.expose().as_str())),
            fp(stored.buvid4.as_ref().map(|b| b.expose().as_str())),
            fp(Some(&device_buvid)),
        );
        Self {
            cached: Mutex::new(None),
            fetching: tokio::sync::Mutex::new(()),
            credentials,
            device_buvid: Mutex::new(device_buvid),
        }
    }

    /// 取会话；第一次调用时联网取。并发的首次调用排队、只取一次：buvid
    /// 取回来要存下，各取一次会让同一次运行里的请求带着不同的 buvid。
    pub async fn get(&self) -> Anonymous {
        if let Some(hit) = self.lock().clone() {
            return hit;
        }
        let _gate = self.fetching.lock().await;
        if let Some(hit) = self.lock().clone() {
            return hit;
        }
        let fresh = self.fetch().await;
        // 两样都没取到时不缓存，下一次再试。
        if fresh.cookie.is_some() || fresh.mixin_key.is_some() {
            *self.lock() = Some(fresh.clone());
        }
        fresh
    }

    /// 丢掉缓存（例如签名被拒、疑似跨天换了 key 时），下一次 [`Self::get`]
    /// 重新取。
    pub fn invalidate(&self) {
        *self.lock() = None;
    }

    /// 未登录身份的请求上下文，带上会话 cookie。只给不按账号走的请求用
    /// （登录接口自己有 `bili_api::defaults::login_context`）；其余一律
    /// [`Self::context`]。
    pub fn anonymous_context(anon: &Anonymous) -> RequestContext {
        let mut ctx = bili_api::defaults::anonymous_context();
        ctx.cookie = anon.cookie.clone().map(Redacted::new);
        ctx
    }

    /// 接口 `api`（[`api`] 里的常量）该用的账号；未登录身份为 `None`。
    ///
    /// 设 `KK_LOG_ACCOUNT=1` 时每次选账号打一行（mid 与 cookie 指纹，不打原值），
    /// 用来核对「这条接口带的是哪个账号的凭据」。
    pub fn account_for(&self, api: &str) -> Option<Account> {
        let account = self.credentials.account_for(api);
        if log_account() {
            match &account {
                Some(a) => eprintln!(
                    "[account] {api} → mid {:?}（SESSDATA {}、access_key {}）",
                    a.mid(),
                    fp(a.cookie("SESSDATA")),
                    fp(a.access_key.as_ref().map(|k| k.expose().as_str())),
                ),
                None => eprintln!("[account] {api} → 未登录"),
            }
        }
        account
    }

    /// 接口 `api` 的 Web 请求上下文：选到已登录账号就带它的凭据，否则同
    /// [`Self::anonymous_context`]。
    pub fn context(&self, anon: &Anonymous, api: &str) -> RequestContext {
        self.account_for(api)
            .and_then(|a| bili_api::account_request::web_context(&a))
            .unwrap_or_else(|| Self::anonymous_context(anon))
    }

    /// App 接口的 `access_key` 与 `buvid`（两者必须来自同一个账号，基线
    /// `RustLive._identity` 的注释）。
    pub fn app_identity(&self, anon: &Anonymous, api: &str) -> (Option<String>, String) {
        let account = self.account_for(api);
        (
            bili_api::account_request::access_key(account.as_ref()),
            bili_api::account_request::app_buvid(account.as_ref(), &anon.buvid).to_owned(),
        )
    }

    /// 直播 App 接口的身份（基线 `RustLive._identity`）。
    pub fn live_identity(
        &self,
        anon: &Anonymous,
        api: &str,
        ts: i64,
    ) -> bili_api::live::AppIdentity {
        let account = self.account_for(api);
        bili_api::account_request::live_identity(account.as_ref(), &anon.buvid, ts)
    }

    /// 主账号（顶栏头像、gRPC 用）。
    pub fn main_account(&self) -> Option<Account> {
        self.credentials.main_account()
    }

    /// 设备 buvid（登录接口的 `buvid` / `local_id` 用它，基线
    /// `AnonymousAccount().buvid`）。
    pub fn device_buvid(&self) -> String {
        self.device_buvid
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// 改设备 buvid（设置页「buvid设置」，基线 `AnonymousAccount().buvid = …`）：
    /// 存进凭据，已取到的会话一并换上，之后的请求立即用新值。
    pub fn set_device_buvid(&self, buvid: String) {
        self.credentials.update(|c| {
            c.anonymous.device_buvid = Some(Redacted::new(buvid.clone()));
        });
        if let Some(anon) = self.lock().as_mut() {
            anon.buvid.clone_from(&buvid);
        }
        *self.device_buvid.lock().unwrap_or_else(|e| e.into_inner()) = buvid;
    }

    pub fn credentials(&self) -> &Arc<CredentialStore> {
        &self.credentials
    }

    /// App gRPC 的请求上下文（弹幕 #380、评论 #382），基地址
    /// `app.bilibili.com`。基线 `RustGrpc.context` 一律用 `Accounts.main`（gRPC
    /// 不走接口表）：未登录时 `access_key` 为空、`buvid` 是设备 buvid；会话值
    /// 每次随机八位。
    pub fn grpc_context(&self, anon: &Anonymous) -> RequestContext {
        let account = self.main_account();
        let identity = bili_api::grpc_metadata::GrpcIdentity {
            access_key: bili_api::account_request::access_key(account.as_ref()).map(Redacted::new),
            buvid: bili_api::account_request::app_buvid(account.as_ref(), &anon.buvid).to_owned(),
            session_id: bili_protocol::login_ids::random_string(
                &mut bili_protocol::risk::SystemEntropy,
                8,
            ),
        };
        RequestContext {
            base_url: bili_api::video_rcmd::APP_BASE_URL.to_owned(),
            cookie: None,
            csrf: None,
            headers: bili_api::grpc_metadata::headers(&identity),
            timeout: Duration::from_secs(10),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Anonymous>> {
        self.cached.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Session {
    async fn fetch(&self) -> Anonymous {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let base = bili_api::defaults::anonymous_context();
        let stored = self.credentials.anonymous();
        let cookie = match (stored.buvid3, stored.buvid4) {
            (Some(b3), Some(b4)) => Some((b3.into_inner(), b4.into_inner())),
            _ => {
                let spi = transport
                    .get(HttpGet {
                        url: format!("{}{}", base.base_url, bili_api::defaults::SPI_PATH),
                        headers: base.all_headers(),
                        timeout: Duration::from_secs(10),
                    })
                    .await
                    .ok()
                    .and_then(|r| bili_api::defaults::parse_spi(&r.body).ok());
                if let Some((b3, b4)) = &spi {
                    eprintln!(
                        "匿名身份：新取 buvid3 {}、buvid4 {}",
                        fp(Some(b3)),
                        fp(Some(b4))
                    );
                    self.credentials.update(|c| {
                        c.anonymous.buvid3 = Some(Redacted::new(b3.clone()));
                        c.anonymous.buvid4 = Some(Redacted::new(b4.clone()));
                    });
                }
                spi
            }
        }
        .map(|(b3, b4)| format!("buvid3={b3}; buvid4={b4}"));
        let mut ctx = base;
        ctx.cookie = cookie.clone().map(Redacted::new);
        let mixin_key = bili_api::nav::fetch_mixin_key(&transport, &ctx).await.ok();
        Anonymous {
            cookie,
            buvid: self.device_buvid(),
            mixin_key,
        }
    }
}

fn log_account() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("KK_LOG_ACCOUNT").is_ok_and(|v| v == "1"))
}

/// 生成设备 buvid。系统随机源不可用时退回全零字节——那只会让所有这样的
/// 设备共用一个 buvid（更容易被风控），不影响请求能否发出。
pub fn generate_device_buvid() -> String {
    let mut bytes = [0u8; 16];
    if let Err(e) = getrandom::fill(&mut bytes) {
        eprintln!("取随机数失败，设备 buvid 用全零：{e}");
    }
    bili_api::defaults::app_buvid(bytes)
}

#[cfg(test)]
mod tests {
    use bili_domain::account::{AccountType, RequestAccount, request_account};

    use super::api;

    /// 调用点的接口串一个字都不能错：错了不报错，只会悄悄落到主账号。
    #[test]
    fn api_strings_land_in_the_baseline_slots() {
        let slot = |p: &str| match request_account(p) {
            RequestAccount::Slot(t) => t,
            RequestAccount::Anonymous => panic!("{p} 是登录接口"),
        };
        for p in [
            api::HOT,
            api::RCMD_WEB,
            api::RCMD_APP,
            api::RANK,
            api::PGC_RANK,
            api::PGC_SEASON_RANK,
            api::LIVE_FEED,
            api::LIVE_SECOND_LIST,
            api::RELATED,
            api::PGC_INDEX,
            api::SERIES_ONE,
            api::SERIES_LIST,
            api::PRECIOUS,
            api::SEARCH_DEFAULT,
            api::SEARCH_TRENDING,
            api::SEARCH_RECOMMEND,
            api::SEARCH_SUGGEST,
            api::SEARCH_ALL,
            api::SEARCH_TYPE,
            api::SEARCH_ARCHIVE,
            api::SPACE_DYN_SEARCH,
            api::BGM_RECOMMEND,
        ] {
            assert_eq!(slot(p), AccountType::Recommend, "{p}");
        }
        assert_eq!(slot(api::VIDEO_VIEW), AccountType::Heartbeat);
        assert_eq!(slot(api::SEASON_ARCHIVES), AccountType::Heartbeat);
        assert_eq!(slot(api::SERIES_ARCHIVES), AccountType::Heartbeat);
        assert_eq!(slot(api::LIVE_ROOM_PLAY_INFO), AccountType::Heartbeat);
        assert_eq!(slot(api::LIVE_ROOM_H5), AccountType::Heartbeat);
        assert_eq!(slot(api::ROOM_ENTRY_ACTION), AccountType::Heartbeat);
        assert_eq!(slot(api::LIVE_DM_TOKEN), AccountType::Heartbeat);
        assert_eq!(slot(api::LIVE_DM_PREFETCH), AccountType::Heartbeat);
        assert_eq!(slot(api::LIVE_INFO_BY_USER), AccountType::Heartbeat);
        assert_eq!(slot(api::LIVE_SHIELD_USER), AccountType::Main);
        assert_eq!(slot(api::MATCH_INFO), AccountType::Main);
        assert_eq!(slot(api::BUBBLE), AccountType::Main);
        assert_eq!(slot(api::BGM_DETAIL), AccountType::Main);
        assert_eq!(slot(api::BGM_WISH), AccountType::Main);
        assert_eq!(slot(api::VIDEO_TAGS), AccountType::Main);
        assert_eq!(slot(api::LIVE_DM_REPORT), AccountType::Main);
        assert_eq!(slot(api::LIVE_SC_LIST), AccountType::Heartbeat);
        assert_eq!(slot(api::LIVE_SC_REPORT), AccountType::Main);
        assert_eq!(slot(api::LIVE_SEND_MSG), AccountType::Main);
        assert_eq!(slot(api::SHOOT_DANMAKU), AccountType::Main);
        assert_eq!(slot(api::LIVE_EMOTICONS), AccountType::Main);
        assert_eq!(slot(api::LIVE_LIKE_REPORT), AccountType::Heartbeat);
        assert_eq!(slot(api::LIVE_TRACE_E), AccountType::Heartbeat);
        assert_eq!(slot(api::LIVE_TRACE_X), AccountType::Heartbeat);
        assert_eq!(slot(api::LIVE_CONTRIBUTION_RANK), AccountType::Main);
        assert_eq!(slot(api::LIVE_AREA_LIST), AccountType::Recommend);
        assert_eq!(slot(api::LIVE_FOLLOW), AccountType::Main);
        assert_eq!(slot(api::LIVE_FAV_TAG), AccountType::Main);
        assert_eq!(slot(api::LIVE_SET_FAV_TAG), AccountType::Main);
        assert_eq!(slot(api::LIVE_ROOM_AREA_LIST), AccountType::Recommend);
        assert_eq!(slot(api::LIVE_FEEDBACK), AccountType::Recommend);
        assert_eq!(slot(api::LIVE_SEARCH), AccountType::Recommend);
        for p in [
            api::FANS_MEDAL_PANEL,
            api::FANS_MEDAL_USER_INFO,
            api::FANS_MEDAL_WEAR,
            api::FANS_MEDAL_TAKE_OFF,
            api::FANS_MEDAL_DEL,
            api::LIVE_CONFIG_PLUGS,
            api::LIVE_EDIT_PLUGS,
        ] {
            assert_eq!(slot(p), AccountType::Main, "{p}");
        }
        assert_eq!(slot(api::PLAY_URL), AccountType::Video);
        assert_eq!(slot(api::PGC_TIMELINE), AccountType::Main);
        assert_eq!(slot(api::PGC_INDEX_CONDITION), AccountType::Main);
        assert_eq!(slot(api::USER_INFO), AccountType::Main);
        for p in [
            api::LOGIN_LOG,
            api::COIN_LOG,
            api::EXP_LOG,
            api::USER_STAT,
            api::USER_FAV_FOLDER,
            api::SEE_YOU_LATER,
            api::USER_SUB_FOLDER,
            api::TO_VIEW_DEL,
            api::TO_VIEW_CLEAR,
            api::COPY_TO_VIEW,
            api::MOVE_TO_VIEW,
            api::FAV_FOLDER_ALL,
            api::FAV_RESOURCE_LIST,
            api::FAV_VIDEO,
            api::UNFAV_ALL,
            api::COPY_FAV,
            api::MOVE_FAV,
            api::CLEAN_FAV,
            api::DELETE_FOLDER,
            api::FAV_FAV_FOLDER,
            api::UNFAV_FAV_FOLDER,
            api::FAV_SEASON_LIST,
            api::UNFAV_SEASON,
            api::FAV_FOLDER_INFO,
            api::ADD_FOLDER,
            api::EDIT_FOLDER,
            api::SORT_FAV_FOLDER,
            api::SORT_FAV,
            api::UPLOAD_IMAGE,
            api::FAV_PGC,
            api::PGC_UPDATE,
            api::PGC_DEL,
            api::FAV_ARTICLE,
            api::COMMUNITY_ACTION,
            api::NOTE_LIST,
            api::USER_NOTE_LIST,
            api::DEL_NOTE,
            api::FAV_TOPIC_LIST,
            api::DEL_FAV_TOPIC,
            api::FAV_PUGV,
            api::DEL_FAV_PUGV,
            api::FOLLOWINGS,
            api::FANS,
            api::FOLLOW_UP_TAG,
            api::FOLLOW_UP_GROUP,
            api::FOLLOW_SEARCH,
            api::RELATION,
            api::RELATION_MOD,
            api::ADD_SPECIAL,
            api::DEL_SPECIAL,
            api::MEMBER_CARD_INFO,
            api::SAME_FOLLOWING,
            api::FOLLOWED_UP,
            api::ADD_USERS,
            api::CREATE_FOLLOW_TAG,
            api::UPDATE_FOLLOW_TAG,
            api::DEL_FOLLOW_TAG,
            api::SORT_FOLLOW_TAG,
            api::BLACK_LIST,
            api::MEDIA_LIST,
            api::FOLLOW_DYNAMIC,
            api::DYN_UP_PORTAL,
            api::DYN_UP_LIST,
            api::SPACE_DYNAMIC,
            api::SEASON_SERIES,
            api::SPACE_FAV,
            api::SPACE_CHEESE,
            api::SPACE_SHOP,
        ] {
            assert_eq!(slot(p), AccountType::Main, "{p}");
        }
    }
}
