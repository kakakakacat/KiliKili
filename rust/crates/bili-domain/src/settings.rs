//! 设置项表与读写规则（#610，EPIC #356 模块 10）。
//!
//! 宿主共用的「设置是什么」：每一项的键、类型、默认值、取值约束、是否
//! 重启生效（见 [`table`]），以及
//!
//! - **读**：[`Settings::load`] 按基线的读取行为把存储里的原始值收成
//!   有效值——类型不对、枚举下标越界（基线 `values[i]` 会抛）时回退默认值；
//!   数值超出设置页范围但类型对的照样用（基线读的时候不校验）；
//! - **写**：[`Settings::set`] 先校验类型与取值约束，不合法的不落盘；
//! - **装配**：各模块的规则参数（推荐 / 评论 / 动态过滤、手势、红点、空降助手
//!   等）由这里从设置拼出来，宿主不各自拼。`bili_core` 与 `bili_api` 的参数
//!   结构在各自 crate 里按同样方式装配（`bili_core::prefs`、
//!   `bili_api::http::TransportConfig::from_settings`）；
//! - **搜索**：设置搜索页搜哪几个分类、怎么算命中（[`search`]，#629）。
//!
//! 不在这里：文件格式与 JSON 导出 / 导入（`bili_store::settings`，本 crate 不
//! 依赖 serde_json）；设置项的标题、副标题、选项名（界面文案，留在宿主，
//! AGENTS.md §2）。
//!
//! ## 为什么值不收成每项一个字段的结构体
//!
//! 设置页是按表逐项渲染的，导出 / 导入 / 恢复默认也是按表整份走；做成上百个
//! 字段的结构体，这几件事都得再按键写一遍分派。按键取值 + typed 访问器 +
//! 少数带规则的专用访问器，改一项只动表里
//! 一行。

pub mod control;
pub mod search;
pub mod table;

use std::collections::BTreeMap;

pub use table::{
    AUDIO_QUALITY_CODES, CDN_NAMES, CODEC_NAMES, LIVE_QUALITY_CODES, SPONSOR_CATEGORIES,
    SPONSOR_DEFAULT_COLORS, VIDEO_QUALITY_CODES,
};

use crate::dyn_card::DynFilterSettings;
use crate::im_list::{MsgBadgeMode, MsgUnreadTypes};
use crate::play_queue::PlayRepeat;
use crate::player_gesture::GesturePrefs;
use crate::reply_filter::ReplyFilterSettings;
use crate::sponsor_block::skip::{SkipMode, SkipRules};
use crate::video_feed::FeedFilterSettings;

/// 宿主代码里用到的键。只收 Rust 侧要按名字取的那些；完整列表见表本身。
pub mod keys {
    pub const HISTORY_PAUSE: &str = "historyPause";
    pub const ENABLE_QUICK_FAV: &str = "enableQuickFav";
    pub const QUICK_FAV_ID: &str = "quickFavId";
    pub const MINE_TABS: &str = "mineTabs";
    pub const SAVE_REPLY: &str = "saveReply";
    // 发评 / 发动态反诈（#612，`antifraud`）。
    pub const ENABLE_COMM_ANTIFRAUD: &str = "enableCommAntifraud";
    pub const BILI_SEND_COMM_ANTIFRAUD: &str = "biliSendCommAntifraud";
    pub const ENABLE_CREATE_DYN_ANTIFRAUD: &str = "enableCreateDynAntifraud";
    /// 错误日志开关（#614，`bili_store::error_log`），重启生效。
    pub const ENABLE_LOG: &str = "enableLog";
    pub const PLAY_REPEAT: &str = "playRepeat";
    pub const REMEMBERED_PLAYBACK_SPEED: &str = "rememberedPlaybackSpeed";
    pub const RECORD_SEARCH_HISTORY: &str = "recordSearchHistory";
    pub const ENABLE_SPONSOR_BLOCK: &str = "enableSponsorBlock";
    pub const BLOCK_USER_ID: &str = "blockUserID";
    pub const BLOCK_TRACK: &str = "blockTrack";
    // 空降助手设置页（#625）。
    pub const BLOCK_TOAST: &str = "blockToast";
    pub const BLOCK_SERVER: &str = "blockServer";
    pub const BLOCK_LIMIT: &str = "blockLimit";
    pub const BLOCK_SETTINGS: &str = "blockSettings";
    pub const BLOCK_COLOR: &str = "blockColor";
    pub const THEME_MODE: &str = "themeMode";
    pub const LIVE_STREAM: &str = "liveStream";
    pub const FOLLOW_ORDER_TYPE: &str = "followOrderType";
    pub const MAX_CACHE_SIZE: &str = "maxCacheSize";
    pub const AUTO_UPDATE: &str = "autoUpdate";
    pub const CDN_SPEED_TEST: &str = "cdnSpeedTest";
    /// 进直播间自动佩戴粉丝勋章（#1006）。
    pub const AUTO_WEAR_MEDAL: &str = "autoWearMedal";
}

/// 设置存在基线本地存储的哪个箱里。导出 JSON 按箱分组（与基线
/// `exportAllSettings` 同形），[`SettingBox::LocalCache`] 不导出、恢复默认也
/// 不清（基线的导入只清 `setting` 与 `video` 两个箱）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingBox {
    Setting,
    Video,
    LocalCache,
}

impl SettingBox {
    /// 箱名，即导出 JSON 的顶层键。
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Setting => "setting",
            Self::Video => "video",
            Self::LocalCache => "localCache",
        }
    }

    /// 会不会进导出 / 被导入与恢复默认覆盖。
    #[must_use]
    pub const fn exported(self) -> bool {
        !matches!(self, Self::LocalCache)
    }
}

/// 值的类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingType {
    Bool,
    Int,
    Double,
    Str,
    IntList,
    DoubleList,
    StrList,
}

/// 一个设置值。
#[derive(Debug, Clone, PartialEq)]
pub enum SettingValue {
    Bool(bool),
    Int(i64),
    Double(f64),
    Str(String),
    IntList(Vec<i64>),
    DoubleList(Vec<f64>),
    StrList(Vec<String>),
}

impl SettingValue {
    #[must_use]
    pub const fn ty(&self) -> SettingType {
        match self {
            Self::Bool(_) => SettingType::Bool,
            Self::Int(_) => SettingType::Int,
            Self::Double(_) => SettingType::Double,
            Self::Str(_) => SettingType::Str,
            Self::IntList(_) => SettingType::IntList,
            Self::DoubleList(_) => SettingType::DoubleList,
            Self::StrList(_) => SettingType::StrList,
        }
    }

    /// 按表里的类型收：整数可以当小数用（JSON 里 `240` 与 `240.0` 不总能
    /// 区分），其余必须同类型。
    fn coerce(self, ty: SettingType) -> Option<Self> {
        #[allow(clippy::cast_precision_loss)] // 设置里的整数远小于 2^53
        match (self, ty) {
            (Self::Int(v), SettingType::Double) => Some(Self::Double(v as f64)),
            (Self::IntList(v), SettingType::DoubleList) => {
                Some(Self::DoubleList(v.into_iter().map(|x| x as f64).collect()))
            }
            // 空列表在 JSON 里分不出元素类型，解析方一律给 IntList。
            (Self::IntList(v), SettingType::StrList) if v.is_empty() => {
                Some(Self::StrList(Vec::new()))
            }
            (v, ty) if v.ty() == ty => Some(v),
            _ => None,
        }
    }
}

impl From<bool> for SettingValue {
    fn from(v: bool) -> Self {
        Self::Bool(v)
    }
}
impl From<i64> for SettingValue {
    fn from(v: i64) -> Self {
        Self::Int(v)
    }
}
impl From<f64> for SettingValue {
    fn from(v: f64) -> Self {
        Self::Double(v)
    }
}
impl From<String> for SettingValue {
    fn from(v: String) -> Self {
        Self::Str(v)
    }
}
impl From<&str> for SettingValue {
    fn from(v: &str) -> Self {
        Self::Str(v.to_owned())
    }
}
impl From<Vec<i64>> for SettingValue {
    fn from(v: Vec<i64>) -> Self {
        Self::IntList(v)
    }
}
impl From<Vec<f64>> for SettingValue {
    fn from(v: Vec<f64>) -> Self {
        Self::DoubleList(v)
    }
}
impl From<Vec<String>> for SettingValue {
    fn from(v: Vec<String>) -> Self {
        Self::StrList(v)
    }
}

/// 表里写死的字面量（`const` 里放不了 `String` / `Vec`）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Lit {
    Bool(bool),
    Int(i64),
    Double(f64),
    Str(&'static str),
    IntList(&'static [i64]),
    DoubleList(&'static [f64]),
    StrList(&'static [&'static str]),
}

impl Lit {
    fn value(self) -> SettingValue {
        match self {
            Self::Bool(v) => SettingValue::Bool(v),
            Self::Int(v) => SettingValue::Int(v),
            Self::Double(v) => SettingValue::Double(v),
            Self::Str(v) => SettingValue::Str(v.to_owned()),
            Self::IntList(v) => SettingValue::IntList(v.to_vec()),
            Self::DoubleList(v) => SettingValue::DoubleList(v.to_vec()),
            Self::StrList(v) => SettingValue::StrList(v.iter().map(|s| (*s).to_owned()).collect()),
        }
    }
}

/// 默认值随什么变。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cond {
    /// 基线 `PlatformUtils.isMobile`。
    Mobile,
    /// 触屏设备。基线没有这一条：弹幕字号、描边、字重在基线跟 `Mobile`，桌面取大
    /// 一档是因为隔着桌子看显示器；Linux 平板拿在手里看，要用移动端那一档（#1049）。
    Touch,
    /// 基线 `Platform.isIOS`。
    Ios,
    /// 基线 `Platform.isAndroid`。
    Android,
    /// 基线 `DeviceUtils.isTablet`（窗口最短边 ≥ 600）。
    Tablet,
    /// 移动端的平板。桌面一律算 `Tablet`，而「默认全屏方向」在桌面只有
    /// Cheip OS（锁竖屏的 Linux 平板）用得上，那里要按视频方向转。
    MobileTablet,
    /// 基线 `kDebugMode`。
    Debug,
}

/// 默认值。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DefaultValue {
    Fixed(Lit),
    /// 没有默认值，基线读出来是 `null`。
    Unset,
    /// 条件成立取 `yes`，否则取 `no`。
    Cond {
        cond: Cond,
        yes: Lit,
        no: Lit,
    },
    /// 跟随另一项的当前值。
    SameAs(&'static str),
}

/// 取值约束。
///
/// 读的时候只认「基线读到会抛错」的那几种（[`Self::Index`]、[`Self::IndexSet`]、
/// [`Self::StrChoices`]、[`Self::StrSubset`]：基线用 `values[i]` /
/// `values.byName` 取枚举），不合法就回退默认值；范围与选项只在写的时候查——
/// 基线读的时候不校验，存进去什么就用什么。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Constraint {
    Any,
    IntRange {
        min: i64,
        max: i64,
    },
    DoubleRange {
        min: f64,
        max: f64,
    },
    IntChoices(&'static [i64]),
    /// 枚举序号，`0..n`。
    Index(usize),
    /// 枚举名。
    StrChoices(&'static [&'static str]),
    /// 枚举序号的集合：每个都在 `0..n`、不重复。
    IndexSet(usize),
    /// 枚举名的有序子集：每个都在表里、不重复。
    StrSubset(&'static [&'static str]),
}

impl Constraint {
    /// 读的时候也要查的那部分。
    fn readable(self, v: &SettingValue) -> bool {
        match (self, v) {
            (Self::Index(n), SettingValue::Int(i)) => index_ok(*i, n),
            (Self::IndexSet(n), SettingValue::IntList(l)) => l.iter().all(|i| index_ok(*i, n)),
            (Self::StrChoices(c), SettingValue::Str(s)) => c.contains(&s.as_str()),
            (Self::StrSubset(c), SettingValue::StrList(l)) => {
                l.iter().all(|s| c.contains(&s.as_str()))
            }
            _ => true,
        }
    }

    /// 写的时候的完整校验。
    fn writable(self, v: &SettingValue) -> bool {
        let finite = match v {
            SettingValue::Double(d) => d.is_finite(),
            SettingValue::DoubleList(l) => l.iter().all(|d| d.is_finite()),
            _ => true,
        };
        finite
            && self.readable(v)
            && match (self, v) {
                (Self::IntRange { min, max }, SettingValue::Int(i)) => (min..=max).contains(i),
                (Self::DoubleRange { min, max }, SettingValue::Double(d)) => *d >= min && *d <= max,
                (Self::IntChoices(c), SettingValue::Int(i)) => c.contains(i),
                (Self::IndexSet(_), SettingValue::IntList(l)) => no_dup(l),
                (Self::StrSubset(_), SettingValue::StrList(l)) => no_dup(l),
                _ => true,
            }
    }
}

fn index_ok(i: i64, n: usize) -> bool {
    usize::try_from(i).is_ok_and(|i| i < n)
}

fn no_dup<T: PartialEq>(l: &[T]) -> bool {
    l.iter().enumerate().all(|(i, x)| !l[..i].contains(x))
}

/// 一项设置的定义。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SettingSpec {
    /// 存储键，沿用基线的键名，一字不差。
    pub key: &'static str,
    pub store: SettingBox,
    pub ty: SettingType,
    pub default: DefaultValue,
    pub constraint: Constraint,
    /// 改了要重启才生效（基线 `needReboot: true`），设置页据此提示。
    pub need_reboot: bool,
}

/// 整张表。
#[must_use]
pub fn all() -> &'static [SettingSpec] {
    table::TABLE
}

/// 按键找定义。
#[must_use]
pub fn spec(key: &str) -> Option<&'static SettingSpec> {
    table::TABLE.iter().find(|s| s.key == key)
}

/// 宿主所在平台，决定平台相关的默认值。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct HostPlatform {
    pub mobile: bool,
    /// 主要用手指操作、拿在手里看。移动端都是；Linux 上的平板（Cheip OS）系统是
    /// 桌面那一套，只有宿主知道，由宿主改成 `true`。
    pub touch: bool,
    pub ios: bool,
    pub android: bool,
    /// 基线按窗口最短边 ≥ 600 判平板。桌面窗口几乎总满足（默认 1180×720），
    /// 所以桌面取 `true`。
    pub tablet: bool,
    pub debug: bool,
}

impl HostPlatform {
    /// 按编译目标推断。平板与否在移动端要看屏幕，这里按手机算，宿主拿到
    /// 屏幕尺寸后自己改 `tablet`。
    #[must_use]
    pub const fn current() -> Self {
        let ios = cfg!(target_os = "ios");
        let android = cfg!(target_os = "android");
        Self {
            mobile: ios || android,
            touch: ios || android,
            ios,
            android,
            tablet: !(ios || android),
            debug: cfg!(debug_assertions),
        }
    }

    const fn holds(self, c: Cond) -> bool {
        match c {
            Cond::Mobile => self.mobile,
            Cond::Touch => self.touch,
            Cond::Ios => self.ios,
            Cond::Android => self.android,
            Cond::Tablet => self.tablet,
            Cond::MobileTablet => self.mobile && self.tablet,
            Cond::Debug => self.debug,
        }
    }
}

/// 写入失败的原因。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SettingError {
    #[error("没有这一项设置：{0}")]
    UnknownKey(String),
    #[error("设置 {key} 的类型不对，应为 {expected:?}")]
    WrongType { key: String, expected: SettingType },
    #[error("设置 {0} 的值超出允许范围")]
    OutOfRange(String),
}

/// 一份设置：平台 + 用户改过的那些项（只放合法值）。
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    platform: HostPlatform,
    values: BTreeMap<&'static str, SettingValue>,
}

impl Settings {
    /// 全部取默认值。
    #[must_use]
    pub const fn new(platform: HostPlatform) -> Self {
        Self {
            platform,
            values: BTreeMap::new(),
        }
    }

    /// 从存储里的原始值收出一份设置。返回值第二项是丢掉的键（认不出、类型
    /// 不对、枚举越界），宿主可以打日志。
    pub fn load<I, K>(platform: HostPlatform, raw: I) -> (Self, Vec<String>)
    where
        I: IntoIterator<Item = (K, SettingValue)>,
        K: AsRef<str>,
    {
        let mut s = Self::new(platform);
        let mut dropped = Vec::new();
        for (k, v) in raw {
            if !s.put_raw(k.as_ref(), v) {
                dropped.push(k.as_ref().to_owned());
            }
        }
        (s, dropped)
    }

    #[must_use]
    pub const fn platform(&self) -> HostPlatform {
        self.platform
    }

    /// 用户存过的值（没存过为 `None`）。
    #[must_use]
    pub fn stored(&self, key: &str) -> Option<&SettingValue> {
        self.values.get(key)
    }

    /// 存过的全部项，按键排序。
    pub fn iter_stored(&self) -> impl Iterator<Item = (&'static SettingSpec, &SettingValue)> {
        self.values.iter().filter_map(|(k, v)| Some((spec(k)?, v)))
    }

    /// 生效值：存过的，否则默认值。没有默认值（基线 `null`）或键不认识时为
    /// `None`。
    #[must_use]
    pub fn get(&self, key: &str) -> Option<SettingValue> {
        self.get_depth(key, 0)
    }

    fn get_depth(&self, key: &str, depth: u8) -> Option<SettingValue> {
        if let Some(v) = self.values.get(key) {
            return Some(v.clone());
        }
        match spec(key)?.default {
            DefaultValue::Fixed(l) => Some(l.value()),
            DefaultValue::Unset => None,
            DefaultValue::Cond { cond, yes, no } => Some(if self.platform.holds(cond) {
                yes.value()
            } else {
                no.value()
            }),
            // 表里只有一层跟随；深度限制只防手误写出环。
            DefaultValue::SameAs(other) if depth < 4 => self.get_depth(other, depth + 1),
            DefaultValue::SameAs(_) => None,
        }
    }

    /// 默认值（不看存过的值）。
    #[must_use]
    pub fn default_of(&self, key: &str) -> Option<SettingValue> {
        Self::new(self.platform).get_depth(key, 0)
    }

    /// 校验后写入。
    ///
    /// # Errors
    /// 键不认识、类型不对、超出取值约束时返回错误，原值不变。
    pub fn set(&mut self, key: &str, value: impl Into<SettingValue>) -> Result<(), SettingError> {
        let sp = spec(key).ok_or_else(|| SettingError::UnknownKey(key.to_owned()))?;
        let v = value
            .into()
            .coerce(sp.ty)
            .ok_or_else(|| SettingError::WrongType {
                key: key.to_owned(),
                expected: sp.ty,
            })?;
        if !sp.constraint.writable(&v) {
            return Err(SettingError::OutOfRange(key.to_owned()));
        }
        self.values.insert(sp.key, v);
        Ok(())
    }

    /// 按**读取**规则收一个值（导入用）：类型不对、枚举越界时不收并返回
    /// `false`；超出设置页范围但类型对的照收——基线导入不校验，存进去的值
    /// 读出来照样用。
    ///
    /// 存着 [`table::RETIRED_DEFAULTS`] 里的旧默认值时按「没设置」收：删掉这一项、
    /// 返回 `true`（不算读不出来）。
    pub fn put_raw(&mut self, key: &str, value: SettingValue) -> bool {
        if let SettingValue::Str(v) = &value
            && table::RETIRED_DEFAULTS
                .iter()
                .any(|(k, old)| *k == key && v.trim_end_matches('/') == *old)
        {
            self.values.remove(key);
            return true;
        }
        match spec(key).and_then(|sp| Some((sp, value.coerce(sp.ty)?))) {
            Some((sp, v)) if sp.constraint.readable(&v) => {
                self.values.insert(sp.key, v);
                true
            }
            _ => false,
        }
    }

    /// 删掉一项（恢复默认）。返回原来有没有存过。
    pub fn remove(&mut self, key: &str) -> bool {
        self.values.remove(key).is_some()
    }

    /// 恢复默认：清掉会导出的那些箱（`setting`、`video`），本地缓存箱的
    /// 项保留——与基线导入时只清这两个箱一致。
    pub fn reset(&mut self) {
        self.values
            .retain(|k, _| spec(k).is_some_and(|s| !s.store.exported()));
    }

    // ------------------------------------------------------ typed 访问器
    //
    // 键不在表里或类型对不上是代码错误（单测钉住了宿主用到的键），这时给
    // 该类型的零值，不 panic。

    #[must_use]
    pub fn bool(&self, key: &str) -> bool {
        matches!(self.get(key), Some(SettingValue::Bool(true)))
    }

    #[must_use]
    pub fn int(&self, key: &str) -> i64 {
        self.opt_int(key).unwrap_or_default()
    }

    #[must_use]
    pub fn opt_int(&self, key: &str) -> Option<i64> {
        match self.get(key)? {
            SettingValue::Int(v) => Some(v),
            _ => None,
        }
    }

    #[must_use]
    pub fn double(&self, key: &str) -> f64 {
        self.opt_double(key).unwrap_or_default()
    }

    #[must_use]
    pub fn opt_double(&self, key: &str) -> Option<f64> {
        match self.get(key)? {
            SettingValue::Double(v) => Some(v),
            _ => None,
        }
    }

    #[must_use]
    pub fn string(&self, key: &str) -> String {
        self.opt_string(key).unwrap_or_default()
    }

    #[must_use]
    pub fn opt_string(&self, key: &str) -> Option<String> {
        match self.get(key)? {
            SettingValue::Str(v) => Some(v),
            _ => None,
        }
    }

    #[must_use]
    pub fn int_list(&self, key: &str) -> Option<Vec<i64>> {
        match self.get(key)? {
            SettingValue::IntList(v) => Some(v),
            _ => None,
        }
    }

    #[must_use]
    pub fn double_list(&self, key: &str) -> Option<Vec<f64>> {
        match self.get(key)? {
            SettingValue::DoubleList(v) => Some(v),
            _ => None,
        }
    }

    #[must_use]
    pub fn str_list(&self, key: &str) -> Option<Vec<String>> {
        match self.get(key)? {
            SettingValue::StrList(v) => Some(v),
            _ => None,
        }
    }

    // ------------------------------------------------------ 带规则的访问器

    /// 评论折叠行数（基线 `Pref.replyLengthLimit`）：≤ 0 表示不折叠。
    #[must_use]
    pub fn reply_length_limit(&self) -> Option<i64> {
        Some(self.int("replyLengthLimit")).filter(|n| *n > 0)
    }

    /// 动态取色（基线 `Pref.dynamicColor`）：iOS 上恒关。
    #[must_use]
    pub fn dynamic_color(&self) -> bool {
        !self.platform.ios && self.bool("dynamicColor")
    }

    /// 发评论后用 B 站自己的反诈检测（基线 `Pref.biliSendCommAntifraud`）：只在
    /// Android 上有。
    #[must_use]
    pub fn bili_send_comm_antifraud(&self) -> bool {
        self.platform.android && self.bool(keys::BILI_SEND_COMM_ANTIFRAUD)
    }

    /// 「我的」页横条（基线 `Pref.mineTabs`，`MineTabType` 下标，去重保序）。
    #[must_use]
    pub fn mine_tabs(&self) -> Vec<i64> {
        let mut out: Vec<i64> = Vec::new();
        for i in self.int_list(keys::MINE_TABS).unwrap_or_default() {
            if !out.contains(&i) {
                out.push(i);
            }
        }
        out
    }

    /// 播完之后（基线 `Pref.playRepeat`）。
    #[must_use]
    pub fn play_repeat(&self) -> PlayRepeat {
        PlayRepeat::from_index(self.int(keys::PLAY_REPEAT))
    }

    /// 消息红点的显示方式（基线 `Pref.msgBadgeMode`）。
    #[must_use]
    pub fn msg_badge_mode(&self) -> MsgBadgeMode {
        badge_mode(self.int("msgBadgeMode"))
    }

    /// 动态红点的显示方式（基线 `Pref.dynamicBadgeMode`）。
    #[must_use]
    pub fn dynamic_badge_mode(&self) -> MsgBadgeMode {
        badge_mode(self.int("dynamicBadgeMode"))
    }

    /// 消息红点算哪几项（基线 `Pref.msgUnReadTypeV2`）：没存过 = 全勾。
    #[must_use]
    pub fn msg_unread_types(&self) -> MsgUnreadTypes {
        let Some(list) = self.int_list("msgUnReadTypeV2") else {
            return MsgUnreadTypes::default();
        };
        MsgUnreadTypes {
            pm: list.contains(&0),
            reply: list.contains(&1),
            at: list.contains(&2),
            like: list.contains(&3),
            sys_msg: list.contains(&4),
        }
    }

    /// 首页推荐与相关推荐的过滤参数（基线 `RecommendFilter` 读的那几项）。
    /// 黑名单是用户数据，不在设置里，由宿主传入。
    #[must_use]
    pub fn feed_filter(&self, blocked_mids: Vec<i64>) -> FeedFilterSettings {
        FeedFilterSettings {
            blocked_mids,
            ban_word_rcmd: self.string("banWordForRecommend"),
            ban_word_zone: self.string("banWordForZone"),
            min_duration: self.int("minDurationForRcmd"),
            min_play: self.int("minPlayForRcmd"),
            min_like_ratio: self.int("minLikeRatioForRecommend"),
            apply_to_related: self.bool("applyFilterToRelatedVideos"),
        }
    }

    /// 评论过滤参数。`intro` 是稿件简介，只在「过滤与简介相同的评论」开着时
    /// 生效（基线 `Pref.filterIntro`）。
    #[must_use]
    pub fn reply_filter(
        &self,
        blocked_mids: Vec<i64>,
        intro: Option<String>,
    ) -> ReplyFilterSettings {
        ReplyFilterSettings {
            blocked_mids,
            anti_goods: self.bool("antiGoodsReply"),
            block_at_only: self.bool("blockAtOnlyReply"),
            block_at_count: self.opt_int("blockReplyAtCount"),
            ban_word: self.string("banWordForReply"),
            intro: intro.filter(|_| self.bool("filterIntro")),
        }
    }

    /// 动态过滤参数。`temp_banned` 是本次会话的临时屏蔽，由宿主传入。
    #[must_use]
    pub fn dyn_filter(&self, temp_banned: Vec<i64>) -> DynFilterSettings {
        DynFilterSettings {
            ban_word: self.string("banWordForDyn"),
            anti_goods: self.bool("antiGoodsDyn"),
            temp_banned,
        }
    }

    /// 播放器手势。
    #[must_use]
    pub fn gesture_prefs(&self) -> GesturePrefs {
        GesturePrefs {
            slide_volume_brightness: self.bool("enableSlideVolumeBrightness"),
            slide_fullscreen: self.bool("enableSlideFS"),
            fullscreen_reverse: self.bool("fullScreenGestureReverse"),
            relative_slide: self.bool("useRelativeSlide"),
            slider_duration: self.int("sliderOffset"),
        }
    }

    /// 空降助手与番剧官方片段的规则（两个来源的设置相互独立）。
    ///
    /// `blockSettings` 没存过、或比分类表还长（基线判为坏数据）时全部「跳过
    /// 一次」；短了的话缺的分类也是「跳过一次」。下标认不出的分类按「跳过
    /// 一次」（基线 `values[i]` 会抛），「禁用」(4) 的分类不进表。
    #[must_use]
    pub fn sponsor_skip_rules(&self) -> SkipRules {
        let categories = SPONSOR_CATEGORIES
            .iter()
            .zip(self.sponsor_skip_codes())
            .filter_map(|(key, code)| {
                if code == SPONSOR_SKIP_DISABLED {
                    return None;
                }
                let mode = SkipMode::from_code(code).unwrap_or(SkipMode::SkipOnce);
                Some(((*key).to_owned(), mode))
            })
            .collect();
        #[allow(clippy::cast_possible_truncation)] // 秒数的设置值，远在 i64 内
        let min_length_ms = (self.double(keys::BLOCK_LIMIT) * 1000.0).round() as i64;
        SkipRules {
            sponsor_enabled: self.bool(keys::ENABLE_SPONSOR_BLOCK),
            categories,
            min_length_ms,
            pgc_mode: u8::try_from(self.int("pgcSkipType"))
                .ok()
                .and_then(SkipMode::from_code),
        }
    }
}

/// 「禁用」在 `blockSettings` 里的下标（基线 `SkipType.disable.index`）。
pub const SPONSOR_SKIP_DISABLED: u8 = 4;

impl Settings {
    /// 各分类的跳过方式下标（基线 `Pref.blockSettings`：0 总是跳过、1 跳过一次、
    /// 2 手动跳过、3 仅显示、[`SPONSOR_SKIP_DISABLED`] 禁用），下标同
    /// [`SPONSOR_CATEGORIES`]。
    ///
    /// 没存过、或比分类表还长（基线判为坏数据）时全部「跳过一次」；短了的话缺的
    /// 分类也是「跳过一次」；认不出的下标按「跳过一次」（基线 `values[i]` 会抛）。
    #[must_use]
    pub fn sponsor_skip_codes(&self) -> [u8; 12] {
        let list = self
            .int_list(keys::BLOCK_SETTINGS)
            .filter(|l| l.len() <= SPONSOR_CATEGORIES.len())
            .unwrap_or_default();
        std::array::from_fn(|i| {
            list.get(i)
                .and_then(|&c| u8::try_from(c).ok())
                .filter(|&c| c <= SPONSOR_SKIP_DISABLED)
                .unwrap_or(1)
        })
    }

    /// 各分类的颜色（ARGB，基线 `Pref.blockColor`），下标同 [`SPONSOR_CATEGORIES`]。
    ///
    /// `blockColor` 没存过或长度不是分类数时全用默认色；某一项是空串或不是
    /// 十六进制时那一项用默认色。存的是 `RRGGBB`，前面补 `FF` 当不透明度（基线
    /// `int.tryParse('FF$e', radix: 16)`，结果取低 32 位）。
    #[must_use]
    pub fn sponsor_colors(&self) -> [u32; 12] {
        let list = self
            .str_list(keys::BLOCK_COLOR)
            .filter(|l| l.len() == SPONSOR_CATEGORIES.len());
        let Some(list) = list else {
            return SPONSOR_DEFAULT_COLORS;
        };
        std::array::from_fn(|i| {
            let e = list[i].as_str();
            if e.is_empty() {
                return SPONSOR_DEFAULT_COLORS[i];
            }
            // 基线的 `int` 是 64 位，`Color(int)` 只留低 32 位。
            #[allow(clippy::cast_possible_truncation)]
            u64::from_str_radix(&format!("FF{e}"), 16)
                .ok()
                .map_or(SPONSOR_DEFAULT_COLORS[i], |v| v as u32)
        })
    }
}

fn badge_mode(i: i64) -> MsgBadgeMode {
    match i {
        0 => MsgBadgeMode::Hidden,
        1 => MsgBadgeMode::Point,
        _ => MsgBadgeMode::Number,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::float_cmp)]
mod tests {
    use super::*;

    fn desktop() -> HostPlatform {
        HostPlatform {
            mobile: false,
            touch: false,
            ios: false,
            android: false,
            tablet: true,
            debug: false,
        }
    }

    fn phone_ios() -> HostPlatform {
        HostPlatform {
            mobile: true,
            touch: true,
            ios: true,
            android: false,
            tablet: false,
            debug: false,
        }
    }

    #[test]
    fn keys_are_unique_and_defaults_typed() {
        let s = Settings::new(desktop());
        for (i, sp) in all().iter().enumerate() {
            assert!(
                !all()[..i].iter().any(|o| o.key == sp.key),
                "重复的键 {}",
                sp.key
            );
            if let Some(v) = s.get(sp.key) {
                assert_eq!(v.ty(), sp.ty, "{} 的默认值类型不对", sp.key);
                assert!(sp.constraint.writable(&v), "{} 的默认值不合约束", sp.key);
            }
        }
    }

    #[test]
    fn host_keys_exist() {
        for k in [
            keys::HISTORY_PAUSE,
            keys::ENABLE_QUICK_FAV,
            keys::QUICK_FAV_ID,
            keys::MINE_TABS,
            keys::SAVE_REPLY,
            keys::ENABLE_COMM_ANTIFRAUD,
            keys::BILI_SEND_COMM_ANTIFRAUD,
            keys::ENABLE_CREATE_DYN_ANTIFRAUD,
            keys::PLAY_REPEAT,
            keys::REMEMBERED_PLAYBACK_SPEED,
            keys::RECORD_SEARCH_HISTORY,
            keys::ENABLE_SPONSOR_BLOCK,
            keys::BLOCK_USER_ID,
            keys::BLOCK_TRACK,
            keys::BLOCK_TOAST,
            keys::BLOCK_SERVER,
            keys::BLOCK_LIMIT,
            keys::BLOCK_SETTINGS,
            keys::BLOCK_COLOR,
            keys::THEME_MODE,
            keys::LIVE_STREAM,
            keys::FOLLOW_ORDER_TYPE,
        ] {
            assert!(spec(k).is_some(), "{k}");
        }
    }

    #[test]
    fn baseline_defaults() {
        let s = Settings::new(desktop());
        assert_eq!(s.int("retryCount"), 2);
        assert_eq!(s.int("retryDelay"), 500);
        assert_eq!(s.int("defaultVideoQa"), 127);
        assert_eq!(s.double("bufferSize"), 4.0);
        assert_eq!(s.double("danmakuFontScale"), 1.4);
        assert!(!s.bool("hideSearchBar"));
        assert_eq!(s.int("themeMode"), 2);
        assert_eq!(s.opt_int("quickFavId"), None);
        assert_eq!(s.mine_tabs(), vec![0]);
        assert_eq!(s.int("fullScreenMode"), 0);
        assert!(s.bool("blockTrack"));
        let m = Settings::new(phone_ios());
        assert_eq!(m.double("danmakuFontScale"), 1.0);
        assert!(m.bool("hideSearchBar"));
        assert!(m.bool("slideDismissReplyPage"));
        assert_eq!(m.int("fullScreenMode"), 0);
        let t = Settings::new(HostPlatform {
            tablet: true,
            ..phone_ios()
        });
        assert_eq!(t.int("fullScreenMode"), 1);
        assert!(spec("enableHttp2").unwrap().need_reboot);
        assert!(!spec("retryCount").unwrap().need_reboot);
    }

    #[test]
    fn danmaku_size_follows_touch_not_mobile() {
        let danmaku = |s: &Settings| {
            (
                s.double("danmakuFontScale"),
                s.double("danmakuFontScaleFS"),
                s.double("strokeWidth"),
                s.int("fontWeight"),
            )
        };
        assert_eq!(danmaku(&Settings::new(desktop())), (1.4, 1.7, 2.5, 6));
        assert_eq!(danmaku(&Settings::new(phone_ios())), (1.0, 1.2, 1.5, 5));
        let mut tablet = Settings::new(HostPlatform {
            touch: true,
            ..desktop()
        });
        assert_eq!(danmaku(&tablet), (1.0, 1.2, 1.5, 5));
        // 其他跟着移动端走的默认值不受触屏影响。
        for spec in all() {
            if ![
                "danmakuFontScale",
                "danmakuFontScaleFS",
                "strokeWidth",
                "fontWeight",
            ]
            .contains(&spec.key)
            {
                assert_eq!(
                    tablet.get(spec.key),
                    Settings::new(desktop()).get(spec.key),
                    "{}",
                    spec.key
                );
            }
        }
        // 用户自己存过的值优先。
        tablet.set("danmakuFontScaleFS", 1.7).unwrap();
        assert_eq!(tablet.double("danmakuFontScaleFS"), 1.7);
    }

    #[test]
    fn continued_background_play_is_an_ios_default_not_a_forced_setting() {
        let key = "continuePlayInBackground";
        let mut ios = Settings::new(phone_ios());
        assert!(ios.bool(key));
        ios.set(key, false).unwrap();
        assert!(!ios.bool(key));
        assert!(
            !Settings::new(HostPlatform {
                ios: false,
                android: true,
                ..phone_ios()
            })
            .bool(key)
        );
        assert!(!Settings::new(desktop()).bool(key));
    }

    #[test]
    fn same_as_follows_the_other_setting() {
        let mut s = Settings::new(desktop());
        assert!(s.bool("horizontalSeasonPanel"));
        s.set("horizontalScreen", false).unwrap();
        assert!(!s.bool("horizontalSeasonPanel"));
        s.set("horizontalSeasonPanel", true).unwrap();
        assert!(s.bool("horizontalSeasonPanel"));
        s.set("preferCodecs", vec!["HEVC".to_owned()]).unwrap();
        assert_eq!(s.str_list("preferCodecsCellular").unwrap(), vec!["HEVC"]);
        s.set("playSpeedDefault", 1.5).unwrap();
        assert_eq!(s.double(keys::REMEMBERED_PLAYBACK_SPEED), 1.5);
    }

    #[test]
    fn writes_are_validated() {
        let mut s = Settings::new(desktop());
        assert_eq!(
            s.set("nope", true),
            Err(SettingError::UnknownKey("nope".into()))
        );
        assert!(matches!(
            s.set("retryCount", true),
            Err(SettingError::WrongType { .. })
        ));
        assert_eq!(
            s.set("retryCount", 9_i64),
            Err(SettingError::OutOfRange("retryCount".into()))
        );
        assert!(s.set("defaultVideoQa", 1_i64).is_err());
        assert!(s.set("defaultVideoQa", 80_i64).is_ok());
        // 「选一个或自定义」的项预设之外也能写（#615），负数不行。
        assert!(s.set("minPlayForRcmd", 70_i64).is_ok());
        assert!(s.set("minPlayForRcmd", -1_i64).is_err());
        assert!(s.set("themeMode", 3_i64).is_err());
        assert!(s.set("uiScale", f64::NAN).is_err());
        assert!(s.set("mineTabs", vec![1_i64, 1]).is_err());
        assert!(s.set("preferCodecs", vec!["H266".to_owned()]).is_err());
        assert!(s.set("CDNService", "ali").is_ok());
        // 整数可以写进小数项。
        assert!(s.set("uiScale", 2_i64).is_ok());
        assert_eq!(s.double("uiScale"), 2.0);
        assert_eq!(s.int("retryCount"), 2);
    }

    #[test]
    fn reads_fall_back_like_the_baseline() {
        let raw = vec![
            ("retryCount", SettingValue::Bool(true)), // 类型不对 → 默认
            ("retryDelay", SettingValue::Int(5000)),  // 超出滑块范围但类型对 → 照用
            ("themeMode", SettingValue::Int(7)),      // 枚举越界 → 默认
            ("CDNService", SettingValue::Str("x".into())), // byName 认不出 → 默认
            ("uiScale", SettingValue::Int(1)),        // 整数当小数
            ("whatever", SettingValue::Int(1)),       // 不认识 → 丢
        ];
        let (s, dropped) = Settings::load(desktop(), raw);
        assert_eq!(s.int("retryCount"), 2);
        assert_eq!(s.int("retryDelay"), 5000);
        assert_eq!(s.int("themeMode"), 2);
        assert_eq!(s.string("CDNService"), "backupUrl");
        assert_eq!(s.double("uiScale"), 1.0);
        assert_eq!(
            dropped,
            vec!["retryCount", "themeMode", "CDNService", "whatever"]
        );
    }

    #[test]
    fn retired_defaults_read_as_unset() {
        // #997：点过「重置」的人存着空降助手的旧默认地址，读进来回落到新默认。
        for old in ["https://www.bsbsb.top", "https://www.bsbsb.top/"] {
            let (s, dropped) = Settings::load(
                desktop(),
                [(keys::BLOCK_SERVER, SettingValue::Str(old.into()))],
            );
            assert!(dropped.is_empty());
            assert!(s.stored(keys::BLOCK_SERVER).is_none());
            assert_eq!(s.string(keys::BLOCK_SERVER), "https://bsb.prts.cc");
        }
        // 用户自己填的服务器不动。
        let (s, _) = Settings::load(
            desktop(),
            [(
                keys::BLOCK_SERVER,
                SettingValue::Str("https://bsb.example.org".into()),
            )],
        );
        assert_eq!(s.string(keys::BLOCK_SERVER), "https://bsb.example.org");
    }

    #[test]
    fn recommendation_refresh_replaces_unless_legacy_append_was_saved() {
        let key = "enableSaveLastData";
        let fresh = Settings::new(desktop());
        assert_eq!(fresh.stored(key), None);
        assert!(!fresh.bool(key));
        for enabled in [true, false] {
            let (mut old, dropped) = Settings::load(desktop(), [(key, enabled.into())]);
            assert!(dropped.is_empty());
            assert_eq!(old.bool(key), enabled);
            assert_eq!(old.stored(key), Some(&SettingValue::Bool(enabled)));
            assert!(old.remove(key));
            assert!(!old.bool(key));
        }
    }

    #[test]
    fn reset_keeps_local_cache() {
        let mut s = Settings::new(desktop());
        s.set(keys::HISTORY_PAUSE, true).unwrap();
        s.set(keys::PLAY_REPEAT, 2_i64).unwrap();
        s.set("retryCount", 0_i64).unwrap();
        s.reset();
        assert!(s.bool(keys::HISTORY_PAUSE));
        assert_eq!(s.play_repeat(), PlayRepeat::from_index(0));
        assert_eq!(s.int("retryCount"), 2);
        assert!(s.remove(keys::HISTORY_PAUSE));
        assert!(!s.remove(keys::HISTORY_PAUSE));
    }

    #[test]
    fn rules_with_special_reads() {
        let mut s = Settings::new(desktop());
        assert_eq!(s.reply_length_limit(), Some(6));
        s.set("replyLengthLimit", 0_i64).unwrap();
        assert_eq!(s.reply_length_limit(), None);

        s.set("dynamicColor", true).unwrap();
        assert!(s.dynamic_color());
        let (ios, _) = Settings::load(phone_ios(), [("dynamicColor", SettingValue::Bool(true))]);
        assert!(!ios.dynamic_color());

        s.set("biliSendCommAntifraud", true).unwrap();
        assert!(!s.bili_send_comm_antifraud());

        assert_eq!(s.msg_unread_types(), MsgUnreadTypes::default());
        s.set("msgUnReadTypeV2", vec![0_i64, 3]).unwrap();
        let t = s.msg_unread_types();
        assert!(t.pm && t.like && !t.reply && !t.at && !t.sys_msg);
        assert_eq!(s.msg_badge_mode(), MsgBadgeMode::Number);
        s.set("msgBadgeMode", 0_i64).unwrap();
        assert_eq!(s.msg_badge_mode(), MsgBadgeMode::Hidden);
    }

    #[test]
    fn assembles_module_params() {
        let mut s = Settings::new(desktop());
        s.set("minLikeRatioForRecommend", 3_i64).unwrap();
        s.set("banWordForRecommend", "广告").unwrap();
        let f = s.feed_filter(vec![7]);
        assert_eq!(f.blocked_mids, vec![7]);
        assert_eq!(f.min_like_ratio, 3);
        assert_eq!(f.ban_word_rcmd, "广告");
        assert!(f.apply_to_related);

        let r = s.reply_filter(vec![], Some("简介".into()));
        assert_eq!(r.intro, None);
        s.set("filterIntro", true).unwrap();
        s.set("blockReplyAtCount", 3_i64).unwrap();
        let r = s.reply_filter(vec![], Some("简介".into()));
        assert_eq!(r.intro.as_deref(), Some("简介"));
        assert_eq!(r.block_at_count, Some(3));

        let d = s.dyn_filter(vec![1]);
        assert_eq!(
            d,
            DynFilterSettings {
                ban_word: String::new(),
                anti_goods: false,
                temp_banned: vec![1],
            }
        );

        assert_eq!(s.gesture_prefs(), GesturePrefs::default());
        s.set("sliderOffset", 50_i64).unwrap();
        assert_eq!(s.gesture_prefs().slider_duration, 50);
    }

    #[test]
    fn sponsor_rules_follow_block_settings() {
        let mut s = Settings::new(desktop());
        let r = s.sponsor_skip_rules();
        assert_eq!(r.categories.len(), 12);
        assert!(r.categories.iter().all(|(_, m)| *m == SkipMode::SkipOnce));
        assert_eq!(r.min_length_ms, 0);
        assert!(!r.sponsor_enabled);
        assert_eq!(r.pgc_mode, Some(SkipMode::SkipOnce));

        s.set(keys::ENABLE_SPONSOR_BLOCK, true).unwrap();
        s.set("pgcSkipType", 4_i64).unwrap();
        s.set("blockSettings", vec![0_i64, 4, 9]).unwrap();
        s.set("blockLimit", 1.5).unwrap();
        let r = s.sponsor_skip_rules();
        assert_eq!(r.categories.len(), 11);
        assert_eq!(
            r.categories[0],
            ("sponsor".to_owned(), SkipMode::AlwaysSkip)
        );
        assert_eq!(
            r.categories[1],
            ("exclusive_access".to_owned(), SkipMode::SkipOnce)
        );
        assert_eq!(r.min_length_ms, 1500);
        assert!(r.sponsor_enabled);
        assert_eq!(r.pgc_mode, None);

        s.set("blockSettings", vec![0_i64; 13]).unwrap();
        assert!(
            s.sponsor_skip_rules()
                .categories
                .iter()
                .all(|(_, m)| *m == SkipMode::SkipOnce)
        );
    }
}
