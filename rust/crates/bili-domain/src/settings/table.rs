//! 设置项表本体：每一项的键、类型、默认值、取值约束与「重启生效」。
//!
//! 键名、默认值照抄基线（`v0.1.0:lib/utils/storage_key.dart`、
//! `v0.1.0:lib/utils/storage_pref.dart`），取值约束照抄设置页（`v0.1.0:lib/pages/setting/
//! models/*.dart` 里的滑块范围、下拉选项、枚举个数），`need_reboot` 照抄各项
//! 的 `needReboot: true`。键名沿用基线的拼写（含 `alwaysExapndIntroPanel`、
//! `subtitleBgOpaticy` 这类错拼）：它们就是现行的存储键，别顺手改正。
//!
//! 刻意没收进来的键：
//! - `windowSize` / `windowPosition` / `isWindowMaximized`：窗口几何是宿主自己的
//!   状态（Slint 存在 `store.rs` 的 `window` 键）；
//! - `buvid`：设备标识归凭据存储（`bili_store`，ADR-005）；
//! - `blackMids` / `danmakuFilterRules` 等本地缓存箱里的数据：是用户数据而不是
//!   设置，基线的设置导出也不带它们（`historyPause` 例外，见下）。

use super::{Cond, Constraint, DefaultValue, Lit, SettingBox, SettingSpec, SettingType};
use crate::playback_speed::{DEFAULT_LONG_PRESS_SPEED, DEFAULT_PLAY_SPEED, DEFAULT_SPEEDS};

use Constraint::{DoubleRange, Index, IndexSet, IntChoices, IntRange, StrChoices, StrSubset};

/// 设置页「选一个或自定义」的整数项（基线 `getVideoFilterSelectModel`：预设
/// 几档之外还能「自定义」输入，输入框只收数字，所以是非负整数）。预设档位是
/// 界面上的选项，不是取值约束——写成 `IntChoices` 会把自定义的值挡在外面
/// （#615）。
const CUSTOM_INT: Constraint = IntRange {
    min: 0,
    max: i64::MAX,
};

/// 换下来的旧默认值：存储或备份里存着这些值，等于用户从没改过这一项——当初
/// 存进去多半只是点了「重置」（它把当时的默认值原样写回）。读进来时丢掉，
/// 回落到表里的现行默认值；用户自己填的其他值不动。
///
/// 只在旧默认值**已经不能用**时才往这里加（例：空降助手旧服务器停服，#997），
/// 单纯换个更好的默认值不加——那会悄悄改掉用户可能是有意选的值。
pub(super) const RETIRED_DEFAULTS: &[(&str, &str)] = &[("blockServer", "https://www.bsbsb.top")];

const fn spec(key: &'static str, ty: SettingType, default: DefaultValue) -> SettingSpec {
    SettingSpec {
        key,
        store: SettingBox::Setting,
        ty,
        default,
        constraint: Constraint::Any,
        need_reboot: false,
    }
}

const fn b(key: &'static str, v: bool) -> SettingSpec {
    spec(key, SettingType::Bool, DefaultValue::Fixed(Lit::Bool(v)))
}

const fn i(key: &'static str, v: i64) -> SettingSpec {
    spec(key, SettingType::Int, DefaultValue::Fixed(Lit::Int(v)))
}

const fn d(key: &'static str, v: f64) -> SettingSpec {
    spec(
        key,
        SettingType::Double,
        DefaultValue::Fixed(Lit::Double(v)),
    )
}

const fn s(key: &'static str, v: &'static str) -> SettingSpec {
    spec(key, SettingType::Str, DefaultValue::Fixed(Lit::Str(v)))
}

/// 没有默认值（基线读出来是 `null`）。
const fn unset(key: &'static str, ty: SettingType) -> SettingSpec {
    spec(key, ty, DefaultValue::Unset)
}

/// 默认值看平台（`Platform.isIOS`、`PlatformUtils.isMobile` 等）。
const fn by(key: &'static str, ty: SettingType, cond: Cond, yes: Lit, no: Lit) -> SettingSpec {
    spec(key, ty, DefaultValue::Cond { cond, yes, no })
}

/// 默认值是另一项的当前值（例如 `horizontalSeasonPanel` 默认跟随
/// `horizontalScreen`）。
const fn same_as(key: &'static str, ty: SettingType, other: &'static str) -> SettingSpec {
    spec(key, ty, DefaultValue::SameAs(other))
}

impl SettingSpec {
    const fn reboot(mut self) -> Self {
        self.need_reboot = true;
        self
    }

    const fn video(mut self) -> Self {
        self.store = SettingBox::Video;
        self
    }

    const fn local(mut self) -> Self {
        self.store = SettingBox::LocalCache;
        self
    }

    const fn with(mut self, c: Constraint) -> Self {
        self.constraint = c;
        self
    }
}

/// 画质代码（基线 `VideoQuality.values`）。
pub const VIDEO_QUALITY_CODES: &[i64] = &[
    129, 127, 126, 125, 120, 116, 112, 100, 80, 74, 64, 32, 16, 6,
];
/// 音质代码（基线 `AudioQuality.values`）。
pub const AUDIO_QUALITY_CODES: &[i64] = &[30251, 30255, 30250, 30280, 30232, 30216];
/// 直播画质代码（基线 `LiveQuality.values`）。
pub const LIVE_QUALITY_CODES: &[i64] = &[30000, 25000, 20000, 15000, 10000, 400, 250, 150, 80];
/// 编码名（基线 `VideoDecodeFormatType.values` 的 `name`）。
pub const CODEC_NAMES: &[&str] = &["DVH1", "AV1", "HEVC", "AVC"];
/// CDN 标识（基线 `CDNService.values` 的 `name`）。
pub const CDN_NAMES: &[&str] = &[
    "baseUrl",
    "backupUrl",
    "ali",
    "alib",
    "alio1",
    "cos",
    "cosb",
    "coso1",
    "hw",
    "hwb",
    "hwo1",
    "hw_08c",
    "hw_08h",
    "hw_08ct",
    "tf_hw",
    "tf_tx",
    "akamai",
    "aliov",
    "cosov",
    "hwov",
    "hk_bcache",
];
/// 空降助手的片段分类，顺序即基线 `SegmentType.values`（`blockSettings` /
/// `blockColor` 按这个下标存）。
pub const SPONSOR_CATEGORIES: [&str; 12] = [
    "sponsor",
    "selfpromo",
    "exclusive_access",
    "interaction",
    "poi_highlight",
    "intro",
    "outro",
    "preview",
    "padding",
    "filler",
    "music_offtopic",
    "jumpscare",
];
/// 各分类的默认颜色（ARGB，基线 `SegmentType.color`），下标同
/// [`SPONSOR_CATEGORIES`]。`blockColor` 没存、或某一项是空串 / 认不出时用它。
pub const SPONSOR_DEFAULT_COLORS: [u32; 12] = [
    0xff00_d400,
    0xffff_ff00,
    0xff00_8a5c,
    0xffcc_00ff,
    0xffff_1684,
    0xff00_ffff,
    0xff02_02ed,
    0xff00_8fd6,
    0xff22_2222,
    0xff73_00ff,
    0xffff_9900,
    0xffe5_3935,
];

use SettingType::{Bool, Double, DoubleList, Int, IntList, Str, StrList};

/// 设置项表。顺序无意义（按基线 `SettingBoxKey` 的分组排），键唯一（有单测）。
pub(super) const TABLE: &[SettingSpec] = &[
    // ---------------------------------------------------------------- 播放
    i("btmProgressBehavior", 0).with(Index(4)),
    i("defaultVideoQa", 127).with(IntChoices(VIDEO_QUALITY_CODES)),
    i("defaultVideoQaCellular", 80).with(IntChoices(VIDEO_QUALITY_CODES)),
    i("defaultAudioQa", 30251).with(IntChoices(AUDIO_QUALITY_CODES)),
    i("defaultAudioQaCellular", 30280).with(IntChoices(AUDIO_QUALITY_CODES)),
    // 本端新增（#586 / #617）：「有 HDR/杜比视界时优先」，Wi-Fi 与蜂窝网络共用。
    // 基线没有这一项，画质下拉里直接列 HDR 档位；默认开，与默认上限 8K 一起
    // 对应 `VideoQualityPref::default`。
    b("preferHdr", true),
    b("autoPlayEnable", true),
    // 基线第一次读时按「横屏布局且是平板」写入 none(1)，否则 auto(0)。
    // 与基线不同：桌面取 auto（理由见 `Cond::MobileTablet`）。
    by(
        "fullScreenMode",
        Int,
        Cond::MobileTablet,
        Lit::Int(1),
        Lit::Int(0),
    )
    .with(Index(6)),
    spec(
        "preferCodecs",
        StrList,
        DefaultValue::Fixed(Lit::StrList(&["AVC", "AV1"])),
    )
    .with(StrSubset(CODEC_NAMES)),
    same_as("preferCodecsCellular", StrList, "preferCodecs").with(StrSubset(CODEC_NAMES)),
    d("defaultToastOp", 1.0).with(DoubleRange { min: 0.0, max: 1.0 }),
    i("defaultPicQa", 10).with(IntRange { min: 10, max: 100 }),
    i("previewQuality", 100).with(IntRange { min: 10, max: 100 }),
    b("enableHA", true),
    s("audioOutput", "opensles,aaudio,audiotrack"),
    d("bufferSize", 4.0),
    d("bufferSec", 16.0),
    // 0 表示跟随 bufferSize 的两倍 / 不限制。
    d("liveBufferSize", 0.0),
    d("liveBufferSec", 0.0),
    // 基线 Android 调试包是 `auto-safe`，发布包是下面这个。
    by(
        "hardwareDecoding",
        Str,
        Cond::Android,
        Lit::Str("mediacodec,auto-safe"),
        Lit::Str("auto"),
    ),
    s("videoSync", "display-resample"),
    by(
        "autosync",
        Str,
        Cond::Android,
        Lit::Str("30"),
        Lit::Str("0"),
    ),
    // 基线的 `p1080`（免登录1080P）刻意不收：未登录时固定启用。已存的值加载时按
    // 不认识的键丢掉。
    b("enableAutoEnter", false),
    b("enableAutoExit", true),
    b("enableOnlineTotal", false),
    b("keyboardControl", true),
    // 进直播间自动佩戴该主播的粉丝勋章（#1006，上游 `autoWearMedal`）。
    b("autoWearMedal", false),
    b("pauseOnMinimize", false),
    i("pgcSkipType", 1).with(Index(5)),
    i("audioPlayMode", 1).with(Index(5)),
    by(
        "showBatteryLevel",
        Bool,
        Cond::Mobile,
        Lit::Bool(true),
        Lit::Bool(false),
    ),
    d("playerVolume", 100.0),
    d("maxVolume", 2.0).with(DoubleRange { min: 1.0, max: 3.0 }),
    b("enableVerticalExpand", false),
    b("feedBackEnable", false),
    b("enableLongShowControl", false),
    by(
        "horizontalScreen",
        Bool,
        Cond::Tablet,
        Lit::Bool(true),
        Lit::Bool(false),
    ),
    s("CDNService", "backupUrl").with(StrChoices(CDN_NAMES)),
    b("disableAudioCDN", false),
    b("autoPiP", false),
    b("enableAutoLongPressSpeed", false),
    b("useRelativeSlide", false),
    // 键名就是 sliderOffset（基线 `SettingBoxKey.sliderDuration`）。
    i("sliderOffset", 90).with(CUSTOM_INT),
    // 「双击快退/快进」（#862 起播放器双击只暂停 / 继续，设置页不再列这一项）：
    // 键留着，读到旧存储 / 基线导出的值不报未知键。
    b("enableQuickDouble", true),
    b("fullScreenGestureReverse", false),
    b("enableBackgroundPlay", true),
    // iOS 默认按系统媒体方式退后台不断播；显式保存的选择优先于默认值。
    by(
        "continuePlayInBackground",
        SettingType::Bool,
        Cond::Ios,
        Lit::Bool(true),
        Lit::Bool(false),
    ),
    // ---------------------------------------------------------------- 推荐
    // 成功时替换；只有存过 true 才沿用成功后追加上一批的兼容行为（#1038）。
    b("enableSaveLastData", false),
    i("minDurationForRcmd", 0).with(CUSTOM_INT),
    i("minPlayForRcmd", 0).with(CUSTOM_INT),
    i("minLikeRatioForRecommend", 0).with(CUSTOM_INT),
    b("exemptFilterForFollowed", true),
    s("banWordForRecommend", ""),
    b("applyFilterToRelatedVideos", true),
    b("autoUpdate", true),
    d("maxCacheSize", 1_073_741_824.0),
    b("defaultShowComment", false),
    i("replySortType", 1).with(Index(3)),
    i("reply2SortType", 0).with(Index(3)),
    i("defaultDynamicType", 0).with(Index(5)),
    b("showDynInteraction", true),
    b("enableHotKey", true),
    b("enableSearchRcmd", true),
    b("enableQuickFav", false),
    b("enableWordRe", false),
    b("enableSearchWord", false),
    b("enableSystemProxy", false),
    b("enableAi", false),
    b("disableLikeMsg", false),
    i("defaultHomePage", 0).with(Index(3)),
    b("checkDynamic", true),
    i("dynamicPeriod", 5),
    i("schemeVariant", 10).with(Index(21)),
    b("showViewPoints", true),
    b("showRelatedVideo", true),
    b("showVideoReply", true),
    b("showBangumiReply", true),
    b("alwaysExapndIntroPanel", false),
    b("exapndIntroPanelH", false),
    same_as("horizontalSeasonPanel", Bool, "horizontalScreen"),
    same_as("horizontalMemberPage", Bool, "horizontalScreen"),
    // ≤ 0 表示不限制（见 `Settings::reply_length_limit`）。
    i("replyLengthLimit", 6),
    b("showArgueMsg", true),
    b("reverseFromFirst", true),
    b("badCertificateCallback", false).reboot(),
    b("continuePlayingPart", true),
    b("cdnSpeedTest", true),
    b("horizontalPreview", false),
    s("banWordForReply", ""),
    s("banWordForZone", ""),
    b("openInBrowser", false),
    by(
        "refreshDisplacement",
        Double,
        Cond::Mobile,
        Lit::Double(20.0),
        Lit::Double(40.0),
    )
    .with(DoubleRange {
        min: 10.0,
        max: 100.0,
    }),
    b("showHotRcmd", false).reboot(),
    s("audioNormalization", "0"),
    s("fallbackNormalization", "0"),
    i("superResolutionType", 0).with(Index(3)),
    b("preInitPlayer", false),
    b("mainTabBarView", false).reboot(),
    b("searchSuggestion", true),
    b("showDynDecorate", true),
    b("showMedal", true),
    b("enableLivePhoto", true),
    b("showSeekPreview", true),
    b("showDmChart", false),
    b("enableCommAntifraud", false),
    // 只在 Android 上生效（见 `Settings::bili_send_comm_antifraud`）。
    b("biliSendCommAntifraud", false),
    b("enableCreateDynAntifraud", false),
    b("coinWithLike", false),
    b("isPureBlackTheme", false),
    b("antiGoodsDyn", false),
    b("antiGoodsReply", false),
    b("expandDynLivePanel", false).reboot(),
    // [mass, stiffness, damping]：时长 0.3、无回弹。
    spec(
        "springDescription",
        DoubleList,
        DefaultValue::Fixed(Lit::DoubleList(&[
            1.0,
            438.649_084_492_860_37,
            41.887_902_047_863_91,
        ])),
    ),
    b("enableHttp2", true).reboot(),
    by(
        "slideDismissReplyPage",
        Bool,
        Cond::Ios,
        Lit::Bool(true),
        Lit::Bool(false),
    ),
    b("showFSActionItem", true),
    b("enableShrinkVideoSize", true),
    b("showDynActionBar", true),
    b("darkVideoPage", false),
    b("enableSlideVolumeBrightness", true),
    b("enableScrollVolume", true),
    b("enableSlideFS", true),
    i("retryCount", 2).with(IntRange { min: 0, max: 8 }),
    i("retryDelay", 500).with(IntRange { min: 0, max: 1000 }),
    i("liveQuality", 10000).with(IntChoices(LIVE_QUALITY_CODES)),
    i("liveQualityCellular", 250).with(IntChoices(LIVE_QUALITY_CODES)),
    i("fastForBackwardDuration", 10).with(CUSTOM_INT),
    b("recordSearchHistory", true),
    b("showPgcTimeline", true).reboot(),
    // GetX `Transition.native`。
    i("pageTransition", 15).with(Index(17)),
    b("optTabletNav", true).reboot(),
    s("banWordForDyn", ""),
    b("enableLog", true),
    i("memberTab", 0).with(Index(8)),
    spec(
        "dynamicDetailRatio",
        DoubleList,
        DefaultValue::Fixed(Lit::DoubleList(&[60.0, 40.0])),
    ),
    b("directExitOnBack", false),
    unset("quickFavId", Int),
    b("showFsScreenshotBtn", true),
    b("showFsLockBtn", true),
    b("silentDownImg", false),
    b("showMemberShop", false),
    b("enablePlayAll", true),
    b("enableTapDm", true),
    b("setSystemBrightness", false),
    unset("downloadPath", Str),
    b("cachePlayInfo", true),
    unset("imageSavePath", Str),
    i("followOrderType", 0).with(Index(2)),
    b("enableImgMenu", false),
    b("showDynDispute", false),
    // 基线默认是设备的 touchSlop + 6，由宿主按设备算。
    unset("touchSlopH", Double),
    b("floatingNavBar", false).reboot(),
    b("removeSafeArea", false),
    i("angleDegrees", 30).with(IntRange { min: 10, max: 90 }),
    // [协议名, 封装名, 编码名]，见 `bili_core::live_play::LiveStreamPref`。
    unset("liveStream", StrList),
    b("enableDocProvider", false),
    b("enableEmoteTooltip", false),
    // 基线 `MineTabType.kDefault = {favorite}`。
    spec("mineTabs", IntList, DefaultValue::Fixed(Lit::IntList(&[0]))).with(IndexSet(4)),
    b("blockAtOnlyReply", false),
    unset("blockReplyAtCount", Int),
    b("filterIntro", false),
    b("showRefreshFAB", true).reboot(),
    // ---------------------------------------------------------------- 醒目留言
    i("superChatType", 0).with(Index(3)),
    b("enableFullScreenSC", true),
    d("fullScreenSCOpacity", 1.0).with(DoubleRange { min: 0.1, max: 1.0 }),
    d("fullScreenSCScale", 1.0).with(DoubleRange { min: 0.1, max: 1.0 }),
    d("fullScreenSCWidth", 255.0).with(DoubleRange {
        min: 25.0,
        max: f64::MAX,
    }),
    // ---------------------------------------------------------------- 桌面
    b("minimizeOnExit", true),
    b("showWindowTitleBar", true).reboot(),
    d("desktopVolume", 1.0),
    b("showTrayIcon", true).reboot(),
    d("uiScale", 1.0).with(DoubleRange { min: 0.5, max: 2.0 }),
    // ---------------------------------------------------------------- 字幕
    // 基线的 `subtitlePreferenceV2`（字幕偏好）已删：在线字幕默认显示（#826）。
    // 已存的值加载时按不认识的键丢掉。
    // 在线 / AI 字幕的全局开关（#863）：菜单里关掉就记为关、选一条就记为开，
    // 之后打开的视频照此决定是否自动挂第一条。默认开，同 #826。
    b("onlineSubtitleOn", true),
    b("enableDragSubtitle", false),
    i("subtitlePaddingH", 24),
    i("subtitlePaddingB", 24),
    d("subtitleBgOpaticy", 0.67),
    d("subtitleStrokeWidth", 2.0),
    d("subtitleFontScale", 1.0),
    d("subtitleFontScaleFS", 1.5),
    i("subtitleFontWeight", 5).with(IntRange { min: 0, max: 8 }),
    // ---------------------------------------------------------------- WebDAV
    s("webdavUri", ""),
    s("webdavUsername", ""),
    s("webdavPassword", ""),
    s("webdavDirectory", "/"),
    // ---------------------------------------------------------------- 空降助手
    b("enableSponsorBlock", false),
    // 每个分类的 SkipType 下标，见 `Settings::sponsor_skip_rules`。
    unset("blockSettings", IntList),
    d("blockLimit", 0.0),
    // 每个分类的 RRGGBB，空串表示用默认色。
    unset("blockColor", StrList),
    // 空表示还没生成；基线第一次读时随机生成 32 位十六进制并写回，由宿主做。
    unset("blockUserID", Str),
    b("blockToast", true),
    // 2026-12 起旧默认 `https://www.bsbsb.top` 已停服（#997，上游 `e80cf062c`），
    // 存着旧默认值的按「没设置」读，见 [`RETIRED_DEFAULTS`]。
    s("blockServer", "https://bsb.prts.cc"),
    by(
        "blockTrack",
        Bool,
        Cond::Debug,
        Lit::Bool(false),
        Lit::Bool(true),
    ),
    // ---------------------------------------------------------------- 弹幕
    b("enableShowDanmaku", true),
    b("enableShowLiveDanmaku", true),
    b("pipNoDanmaku", false),
    b("showVipDanmaku", true),
    b("mergeDanmaku", false),
    b("portraitDanmakuMask", false),
    i("danmakuWeight", 0),
    spec(
        "danmakuBlockType",
        IntList,
        DefaultValue::Fixed(Lit::IntList(&[])),
    ),
    d("danmakuShowArea", 0.5),
    d("danmakuOpacity", 1.0),
    by(
        "danmakuFontScale",
        Double,
        Cond::Mobile,
        Lit::Double(1.0),
        Lit::Double(1.4),
    ),
    by(
        "danmakuFontScaleFS",
        Double,
        Cond::Mobile,
        Lit::Double(1.2),
        Lit::Double(1.7),
    ),
    d("danmakuDuration", 7.0),
    d("danmakuStaticDuration", 4.0),
    b("danmakuMassiveMode", false),
    b("danmakuFixedV", false),
    b("danmakuStatic2Scroll", false),
    d("danmakuLineHeight", 1.6).with(DoubleRange {
        min: 1.0,
        max: f64::MAX,
    }),
    by(
        "strokeWidth",
        Double,
        Cond::Mobile,
        Lit::Double(1.5),
        Lit::Double(2.5),
    ),
    by("fontWeight", Int, Cond::Mobile, Lit::Int(5), Lit::Int(6)).with(IntRange { min: 0, max: 8 }),
    // ---------------------------------------------------------------- 代理
    s("systemProxyHost", ""),
    s("systemProxyPort", ""),
    // ---------------------------------------------------------------- 外观
    // ThemeType：0 浅色、1 深色、2 跟随系统。
    i("themeMode", 2).with(Index(3)),
    d("textScale", 1.0),
    unset("appFontWeightV2", Int).with(Index(9)),
    // iOS 上恒为关（见 `Settings::dynamic_color`）。
    b("dynamicColor", false),
    // 保留色板下标 1（经典粉）。
    i("customColor", 1),
    unset("displayMode", Str),
    d("smallCardWidth", 240.0).with(DoubleRange {
        min: 150.0,
        max: 500.0,
    }),
    d("recommendCardWidth", 240.0).with(DoubleRange {
        min: 150.0,
        max: 500.0,
    }),
    same_as("dynamicsWaterfallFlow", Bool, "horizontalScreen").reboot(),
    i("upPanelPosition", 1).with(Index(5)),
    b("dynamicsShowAllFollowedUp", false).reboot(),
    b("useSideBar", false).reboot(),
    b("hideSideBarLabel", false).reboot(),
    b("enableMYBar", true).reboot(),
    by(
        "hideSearchBar",
        Bool,
        Cond::Mobile,
        Lit::Bool(true),
        Lit::Bool(false),
    )
    .reboot(),
    by(
        "hideTabBar",
        Bool,
        Cond::Mobile,
        Lit::Bool(true),
        Lit::Bool(false),
    )
    .reboot(),
    i("barHideType", 1).with(Index(2)),
    unset("tabBarSort", IntList),
    i("dynamicBadgeMode", 2).with(Index(3)),
    i("msgBadgeMode", 2).with(Index(3)),
    // 没存过 = 全勾（见 `Settings::msg_unread_types`）。
    unset("msgUnReadTypeV2", IntList).with(IndexSet(5)),
    unset("navBarSort", IntList),
    b("tempPlayerConf", false),
    unset("reduceLuxColor", Int),
    unset("liveCdnUrl", Str),
    b("saveReply", true).reboot(),
    unset("appFont", Str),
    i("foldDepth", 0).with(IntRange { min: 0, max: 18 }),
    // ---------------------------------------------------------------- 本地缓存箱
    // 基线存在 localCache 箱里，设置导出不带它；Slint 的「观看记录」页与
    // 直播间都读它，所以收进表里统一读写。
    b("historyPause", false).local(),
    // ---------------------------------------------------------------- video 箱
    i("playRepeat", 0).with(Index(5)).video(),
    d("playSpeedDefault", DEFAULT_PLAY_SPEED).video(),
    same_as("rememberedPlaybackSpeed", Double, "playSpeedDefault").video(),
    d("lastNonNormalSpeed", 1.0).video(),
    d("longPressSpeedDefault", DEFAULT_LONG_PRESS_SPEED).video(),
    spec(
        "speedsList",
        DoubleList,
        DefaultValue::Fixed(Lit::DoubleList(&DEFAULT_SPEEDS)),
    )
    .video(),
    i("cacheVideoFit", 1).video(),
];
