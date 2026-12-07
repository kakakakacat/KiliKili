//! 从 Flutter 0.1.0 的 Hive 数据升级到 Rust 存储（#451，RFC-0001 §7）。
//!
//! 老用户从 Flutter 版换到 Slint 版，第一次启动时读 Flutter 留下的
//! `<应用支持目录>/hive/*.hive`，把登录态、设置、搜索历史、屏蔽规则、本地评论
//! 记录、离线观看进度搬进 Rust 存储。分三步，宿主只负责「在哪找、读完写回」：
//!
//! 1. [`FlutterData::read_dir`]：读盒子文件（格式见 [`crate::hive`]）。
//! 2. [`plan`]：逐个盒子、逐个键定下迁移 / 丢弃，得到 [`Migration`]。每个键的
//!    去向与理由见 `docs/architecture/flutter-hive-migration.md`。
//! 3. [`Migration::apply`]：并进宿主当前的数据（[`Target`]）。
//!
//! 规则：
//!
//! - **只读不删**：Flutter 的文件原样留着，出了问题还能回去用 0.1.0，或用它的
//!   「导出所有数据」走关于页导入。
//! - **已有的不覆盖**：Rust 一侧已经有的值（设置存过的项、同 mid 的账号、已
//!   分配的槽位、已有的设备 buvid、同 rpid 的评论记录、同 cid 的进度、已有的
//!   弹幕屏蔽规则和用户信息缓存）一律保留，只补缺的；黑名单与搜索历史取并集，
//!   原有的在前。于是**可以重复执行**：第二次执行什么都不改（测试钉住）。
//! - **坏一处只丢那一处**：某个键解不开、某个账号缺 `DedeUserID`，只把它记进
//!   [`Migration::dropped`]，别的照迁。
//! - **何时算做过**：宿主把 [`marker`] 存下，之后启动 [`needs_import`] 为假就不再
//!   读 Hive（避免用户在 Slint 里删掉的东西每次启动又被补回来）。没找到 Hive
//!   目录时不存标记。

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use bili_domain::account::{Account, AccountType};
use bili_domain::redact::Redacted;
use bili_domain::settings::{SettingBox, SettingValue, Settings, spec};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::credentials::Credentials;
use crate::hive::{HiveBox, HiveKey, HiveValue, adapter, parse_box};
use crate::import::is_plausible_buvid;

/// Hive 目录在应用支持目录下的名字（基线 `Hive.init(<支持目录>/hive)`）。
pub const HIVE_DIR: &str = "hive";

/// 基线打开的盒子（`GStorage.init` 与 `Accounts.init`）。
pub mod boxes {
    pub const SETTING: &str = "setting";
    pub const VIDEO: &str = "video";
    pub const LOCAL_CACHE: &str = "localCache";
    pub const HISTORY_WORD: &str = "historyWord";
    pub const WATCH_PROGRESS: &str = "watchProgress";
    pub const REPLY: &str = "reply";
    pub const ACCOUNT: &str = "account";
    pub const USER_INFO: &str = "userInfoJson";
    /// 全部，按读取顺序。
    pub const ALL: [&str; 8] = [
        SETTING,
        VIDEO,
        LOCAL_CACHE,
        HISTORY_WORD,
        WATCH_PROGRESS,
        REPLY,
        ACCOUNT,
        USER_INFO,
    ];
}

/// 单个盒子文件的大小上限。基线最大的是评论记录，几 MB；超过这个数多半不是
/// 我们的文件，不往内存里读。
pub const MAX_BOX_BYTES: u64 = 256 * 1024 * 1024;

/// 标记的版本。迁移规则将来要补迁新的东西时加一，[`needs_import`] 会让已经
/// 迁过的再跑一次（规则本身可重复执行，不会覆盖用户在 Slint 里改过的值）。
pub const MARKER_VERSION: i64 = 1;

/// 读到的 Flutter 数据：盒子名（基线的大小写）→ 内容。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FlutterData {
    pub boxes: BTreeMap<&'static str, HiveBox>,
    /// 读文件时的问题（读不了、太大），记进 [`Migration::dropped`]。
    pub read_errors: Vec<(&'static str, String)>,
}

impl FlutterData {
    /// 读一个 Hive 目录。目录不存在、或里面一个认得的盒子文件都没有时为
    /// `None`（没装过 Flutter 版，不算错误）。
    ///
    /// 盒子文件名是小写的盒名加 `.hive`；只有 `.hivec`（压缩到一半退出留下的）
    /// 时读它——与 `hive_ce` 打开盒子时的恢复规则一致，只是不改名。
    #[must_use]
    pub fn read_dir(dir: &Path) -> Option<Self> {
        if !dir.is_dir() {
            return None;
        }
        let mut out = Self::default();
        let mut found = false;
        for name in boxes::ALL {
            let lower = name.to_lowercase();
            let path = [format!("{lower}.hive"), format!("{lower}.hivec")]
                .into_iter()
                .map(|f| dir.join(f))
                .find(|p| p.is_file());
            let Some(path) = path else { continue };
            found = true;
            match read_capped(&path) {
                Ok(bytes) => {
                    out.boxes.insert(name, parse_box(&bytes));
                }
                Err(e) => out.read_errors.push((name, e)),
            }
        }
        found.then_some(out)
    }

    /// 从内存里的文件内容组装（测试与 fixture 用）。
    #[must_use]
    pub fn from_bytes<'a>(files: impl IntoIterator<Item = (&'static str, &'a [u8])>) -> Self {
        Self {
            boxes: files
                .into_iter()
                .map(|(name, bytes)| (name, parse_box(bytes)))
                .collect(),
            read_errors: Vec::new(),
        }
    }

    fn get(&self, name: &str) -> Option<&HiveBox> {
        self.boxes.get(name)
    }
}

fn read_capped(path: &Path) -> Result<Vec<u8>, String> {
    let len = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if len > MAX_BOX_BYTES {
        return Err(format!("文件过大（{len} 字节）"));
    }
    std::fs::read(path).map_err(|e| e.to_string())
}

/// 弹幕屏蔽规则的本地副本（基线 `RuleFilter`）。字段名与 Slint 宿主存储里
/// `danmaku_filter_rules` 的形状一致。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DanmakuFilterCache {
    pub keywords: Vec<String>,
    pub patterns: Vec<String>,
    pub users: Vec<String>,
}

/// 没迁过去的一项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dropped {
    /// 盒子名（基线的大小写）。
    pub box_name: &'static str,
    /// 键；整个盒子的问题为 `*`。
    pub key: String,
    pub reason: String,
}

/// 迁移计划：从 Hive 里认出来的、要并进 Rust 存储的数据。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Migration {
    /// 设置项表里有的键（还没按取值约束收，[`Migration::apply`] 时收）。
    pub settings: Vec<(String, SettingValue)>,
    /// 登录账号，按盒子里的键序；槽位在账号的 `types` 上。
    pub accounts: Vec<Account>,
    /// App 端设备 buvid（基线 `Pref.buvid`，在设置箱或更早版本的本地缓存箱）。
    pub device_buvid: Option<Redacted<String>>,
    pub blacklist: Vec<i64>,
    pub search_history: Vec<String>,
    pub danmaku_filter: Option<DanmakuFilterCache>,
    /// 离线观看进度：cid → 毫秒。
    pub watch_progress: BTreeMap<String, i64>,
    /// 本地评论记录：rpid → 基线存的字节（`reply_grpc_store` 的存储格式）。
    pub replies: BTreeMap<String, Vec<u8>>,
    /// 「我的」页用户信息缓存（`bili_api::user` 的缓存 JSON）。
    pub user_info_cache: Option<String>,
    pub dropped: Vec<Dropped>,
}

/// 设备 buvid 的键（基线 `SettingBoxKey.buvid`）。
const KEY_BUVID: &str = "buvid";
/// 本地缓存箱里的用户数据（基线 `LocalCacheKey`）。
const KEY_BLACK_MIDS: &str = "blackMids";
const KEY_DANMAKU_FILTER: &str = "danmakuFilterRules";
/// 搜索历史（基线 `historyWord` 箱的 `cacheList`）。
const KEY_SEARCH: &str = "cacheList";
/// 用户信息缓存（基线 `userInfoJson` 箱的 `userInfoCache`）。
const KEY_USER_INFO: &str = "userInfoCache";

/// 刻意丢弃的键与理由。
const DISCARDED: &[(&str, &str)] = &[
    ("mixinKey", "WBI 签名缓存，启动后重新获取"),
    ("timeStamp", "WBI 签名缓存，启动后重新获取"),
    ("windowSize", "窗口几何，Slint 自己记（store 的 window 键）"),
    (
        "windowPosition",
        "窗口几何，Slint 自己记（store 的 window 键）",
    ),
    (
        "isWindowMaximized",
        "窗口几何，Slint 自己记（store 的 window 键）",
    ),
];

/// 从读到的数据定出迁移计划。不会失败：认不出的都记进 `dropped`。
#[must_use]
pub fn plan(data: &FlutterData) -> Migration {
    let mut m = Migration::default();
    for (name, e) in &data.read_errors {
        m.discard(*name, "*", format!("读不了：{e}"));
    }
    for (name, b) in &data.boxes {
        if b.truncated {
            m.discard(
                *name,
                "*",
                "文件有损坏的帧，之后的内容读不出（Hive 打开时同样会丢掉）",
            );
        }
        for (key, reason) in &b.unreadable {
            m.discard(*name, &key.to_string(), format!("值解不开：{reason}"));
        }
    }
    plan_settings(data, &mut m);
    if let Some(b) = data.get(boxes::HISTORY_WORD) {
        for (key, v) in &b.entries {
            match (key.as_str(), v.as_str_list()) {
                (Some(KEY_SEARCH), Some(list)) => m.search_history = list,
                (Some(KEY_SEARCH), None) => {
                    m.discard(boxes::HISTORY_WORD, KEY_SEARCH, "不是字符串列表")
                }
                _ => m.discard(boxes::HISTORY_WORD, &key.to_string(), "基线不读这个键"),
            }
        }
    }
    if let Some(b) = data.get(boxes::WATCH_PROGRESS) {
        for (key, v) in &b.entries {
            match v.as_int() {
                Some(ms) => {
                    m.watch_progress.insert(key.to_string(), ms);
                }
                None => m.discard(boxes::WATCH_PROGRESS, &key.to_string(), "进度不是整数"),
            }
        }
    }
    if let Some(b) = data.get(boxes::REPLY) {
        for (key, v) in &b.entries {
            match v {
                HiveValue::Bytes(bytes) => {
                    m.replies.insert(key.to_string(), bytes.clone());
                }
                _ => m.discard(boxes::REPLY, &key.to_string(), "不是字节串"),
            }
        }
    }
    if let Some(b) = data.get(boxes::ACCOUNT) {
        for key in &b.order {
            let Some(v) = b.entries.get(key) else {
                continue;
            };
            match login_account(key, v) {
                Ok(a) => m.accounts.push(a),
                Err(reason) => m.discard(boxes::ACCOUNT, &key.to_string(), reason),
            }
        }
    }
    if let Some(b) = data.get(boxes::USER_INFO) {
        for (key, v) in &b.entries {
            match (key.as_str(), v.as_str()) {
                (Some(KEY_USER_INFO), Some(json)) => m.user_info_cache = Some(json.to_owned()),
                _ => m.discard(
                    boxes::USER_INFO,
                    &key.to_string(),
                    "不是 JSON 字符串（更早版本的二进制缓存，基线同样不认）",
                ),
            }
        }
    }
    m
}

/// 设置三箱：设置项表里有的迁移，用户数据另行归位，其余丢弃。
fn plan_settings(data: &FlutterData, m: &mut Migration) {
    let homes = [
        (boxes::SETTING, SettingBox::Setting),
        (boxes::VIDEO, SettingBox::Video),
        (boxes::LOCAL_CACHE, SettingBox::LocalCache),
    ];
    // 键 → (是否在表里登记的那个箱, 值)。同一个键出现在两个箱里时（基线换过
    // 箱的项），登记的那个箱优先。
    let mut picked: BTreeMap<String, (bool, SettingValue)> = BTreeMap::new();
    let mut buvid: Option<(bool, String)> = None;
    for (name, home) in homes {
        let Some(b) = data.get(name) else { continue };
        for (key, v) in &b.entries {
            let HiveKey::Str(key) = key else {
                m.discard(name, &key.to_string(), "设置箱里不该有整数键");
                continue;
            };
            if key == KEY_BUVID {
                // 基线 `Pref.buvid`：设置箱优先，本地缓存箱是更早版本的位置。
                match v.as_str() {
                    Some(s) if is_plausible_buvid(s) => {
                        let primary = name == boxes::SETTING;
                        if buvid.as_ref().is_none_or(|(p, _)| !p && primary) {
                            buvid = Some((primary, s.to_owned()));
                        }
                    }
                    _ => m.discard(name, key, "设备 buvid 不合法"),
                }
                continue;
            }
            if name == boxes::LOCAL_CACHE && key == KEY_BLACK_MIDS {
                match v.as_int_list() {
                    Some(list) => m.blacklist = dedup(list),
                    None => m.discard(name, key, "不是整数集合"),
                }
                continue;
            }
            if name == boxes::LOCAL_CACHE && key == KEY_DANMAKU_FILTER {
                match v {
                    HiveValue::RuleFilter {
                        keywords,
                        patterns,
                        users,
                    } => {
                        m.danmaku_filter = Some(DanmakuFilterCache {
                            keywords: keywords.clone(),
                            patterns: patterns.clone(),
                            users: users.clone(),
                        });
                    }
                    _ => m.discard(name, key, "不是 RuleFilter"),
                }
                continue;
            }
            if let Some((_, reason)) = DISCARDED.iter().find(|(k, _)| *k == key.as_str()) {
                m.discard(name, key, *reason);
                continue;
            }
            let Some(sp) = spec(key) else {
                m.discard(name, key, "Slint 没有这一项设置（已删除或改名的旧键）");
                continue;
            };
            let Some(value) = setting_value(v) else {
                m.discard(name, key, "值的类型不认识");
                continue;
            };
            let at_home = sp.store == home;
            match picked.get(key.as_str()) {
                Some((true, _)) => {}
                Some((false, _)) if !at_home => {}
                _ => {
                    picked.insert(key.clone(), (at_home, value));
                }
            }
        }
    }
    m.settings = picked.into_iter().map(|(k, (_, v))| (k, v)).collect();
    m.device_buvid = buvid.map(|(_, b)| Redacted::new(b));
}

/// Hive 值 → 设置值。类型是否对得上表，由 [`Settings::put_raw`] 再收一次。
fn setting_value(v: &HiveValue) -> Option<SettingValue> {
    // 空列表分不出元素类型：同 JSON 那边，一律给 IntList，表里要的是字符串
    // 列表 / 小数列表时由 `coerce` 转。
    if is_empty_list(v) {
        return Some(SettingValue::IntList(Vec::new()));
    }
    Some(match v {
        HiveValue::Bool(b) => SettingValue::Bool(*b),
        HiveValue::Int(i) => SettingValue::Int(*i),
        HiveValue::Double(d) => SettingValue::Double(*d),
        HiveValue::Str(s) => SettingValue::Str(s.clone()),
        HiveValue::IntList(l) => SettingValue::IntList(l.clone()),
        HiveValue::DoubleList(l) => SettingValue::DoubleList(l.clone()),
        HiveValue::StrList(l) => SettingValue::StrList(l.clone()),
        HiveValue::List(l) => {
            if let Some(ints) = v.as_int_list() {
                SettingValue::IntList(ints)
            } else if let Some(strs) = v.as_str_list() {
                SettingValue::StrList(strs)
            } else {
                SettingValue::DoubleList(
                    l.iter()
                        .map(|x| match x {
                            HiveValue::Int(i) => Some(int_to_f64(*i)),
                            HiveValue::Double(d) => Some(*d),
                            _ => None,
                        })
                        .collect::<Option<Vec<_>>>()?,
                )
            }
        }
        _ => return None,
    })
}

const fn is_empty_list(v: &HiveValue) -> bool {
    match v {
        HiveValue::IntList(l) => l.is_empty(),
        HiveValue::DoubleList(l) => l.is_empty(),
        HiveValue::StrList(l) => l.is_empty(),
        HiveValue::List(l) => l.is_empty(),
        _ => false,
    }
}

#[allow(clippy::cast_precision_loss)] // 设置里的整数远小于 2^53
const fn int_to_f64(i: i64) -> f64 {
    i as f64
}

/// 去重保序（基线 `Set<int>`）。
fn dedup(list: Vec<i64>) -> Vec<i64> {
    let mut seen = BTreeSet::new();
    list.into_iter().filter(|x| seen.insert(*x)).collect()
}

/// `account` 箱的一项（`LoginAccountAdapter`）：字段 0 cookie、1 accessKey、
/// 2 refresh、3 槽位列表、4 buvid。主键必须与 cookie 里的 `DedeUserID` 一致
/// （基线就是用它当主键的）。
fn login_account(key: &HiveKey, v: &HiveValue) -> Result<Account, String> {
    let HiveValue::Object { type_id, fields } = v else {
        return Err("不是 LoginAccount".to_owned());
    };
    if *type_id != adapter::LOGIN_ACCOUNT {
        return Err("不是 LoginAccount".to_owned());
    }
    let field = |i: u8| fields.iter().find(|(n, _)| *n == i).map(|(_, v)| v);
    let cookies = match field(0) {
        Some(HiveValue::Map(pairs)) => pairs
            .iter()
            .map(|(k, v)| match (k, v) {
                (HiveValue::Str(k), HiveValue::Str(v)) => Ok((k.clone(), v.clone())),
                _ => Err("cookie 不是字符串对".to_owned()),
            })
            .collect::<Result<Vec<_>, _>>()?,
        _ => return Err("缺少 cookie".to_owned()),
    };
    let opt_str = |i: u8| -> Result<Option<String>, String> {
        match field(i) {
            None | Some(HiveValue::Null) => Ok(None),
            Some(HiveValue::Str(s)) => Ok(Some(s.clone())),
            Some(_) => Err(format!("字段 {i} 不是字符串")),
        }
    };
    let types = match field(3) {
        None | Some(HiveValue::Null) => BTreeSet::new(),
        Some(HiveValue::List(items)) => items
            .iter()
            .map(|t| match t {
                // 基线 `AccountTypeAdapter.read`：越界的下标当主账号。
                HiveValue::Enum { type_id, index } if *type_id == adapter::ACCOUNT_TYPE => {
                    Ok(AccountType::from_index(usize::from(*index)).unwrap_or(AccountType::Main))
                }
                _ => Err("槽位不是 AccountType".to_owned()),
            })
            .collect::<Result<BTreeSet<_>, _>>()?,
        Some(_) => return Err("槽位不是列表".to_owned()),
    };
    let account = Account::new(cookies, opt_str(1)?, opt_str(2)?, types, opt_str(4)?);
    let identity = account.identity().ok_or("cookie 里没有有效的 DedeUserID")?;
    if key.as_str() != Some(identity.mid_str.as_str()) {
        return Err("主键与 cookie 里的 DedeUserID 不一致".to_owned());
    }
    Ok(account)
}

impl Migration {
    fn discard(&mut self, box_name: &'static str, key: &str, reason: impl Into<String>) {
        self.dropped.push(Dropped {
            box_name,
            key: key.to_owned(),
            reason: reason.into(),
        });
    }

    /// 什么都没认出来（空目录、全是坏文件）。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.settings.is_empty()
            && self.accounts.is_empty()
            && self.device_buvid.is_none()
            && self.blacklist.is_empty()
            && self.search_history.is_empty()
            && self.danmaku_filter.is_none()
            && self.watch_progress.is_empty()
            && self.replies.is_empty()
            && self.user_info_cache.is_none()
    }

    /// 并进宿主当前的数据。见模块文档的「已有的不覆盖」。
    #[must_use]
    pub fn apply(&self, t: &mut Target<'_>) -> ApplyReport {
        let mut r = ApplyReport::default();
        for (key, value) in &self.settings {
            if t.settings.stored(key).is_some() {
                r.settings_kept.push(key.clone());
            } else if t.settings.put_raw(key, value.clone()) {
                r.settings_imported += 1;
            } else {
                r.settings_rejected.push(key.clone());
            }
        }

        merge_accounts(t.credentials, &self.accounts, &mut r);
        if t.credentials.anonymous.device_buvid.is_none()
            && let Some(b) = &self.device_buvid
        {
            t.credentials.anonymous.device_buvid = Some(b.clone());
            r.device_buvid = true;
        }

        for mid in &self.blacklist {
            if !t.blacklist.contains(mid) {
                t.blacklist.push(*mid);
                r.blacklist_added += 1;
            }
        }
        for word in &self.search_history {
            if !t.search_history.contains(word) {
                t.search_history.push(word.clone());
                r.search_added += 1;
            }
        }
        if t.danmaku_filter.is_none() && self.danmaku_filter.is_some() {
            t.danmaku_filter.clone_from(&self.danmaku_filter);
            r.danmaku_filter = true;
        }
        for (cid, ms) in &self.watch_progress {
            if !t.watch_progress.contains_key(cid) {
                t.watch_progress.insert(cid.clone(), *ms);
                r.watch_progress_added += 1;
            }
        }
        for (rpid, bytes) in &self.replies {
            if !t.replies.contains_key(rpid) {
                t.replies.insert(rpid.clone(), bytes.clone());
                r.replies_added += 1;
            }
        }
        if t.user_info_cache.is_none() && self.user_info_cache.is_some() {
            t.user_info_cache.clone_from(&self.user_info_cache);
            r.user_info_cache = true;
        }
        r
    }
}

/// 账号：同 mid 的保留 Rust 一侧的；新账号追加，带来的槽位只占还空着的
/// （Hive 里几个账号争同一槽位时排在后面的胜，同 `import_flutter_accounts`）。
fn merge_accounts(creds: &mut Credentials, incoming: &[Account], r: &mut ApplyReport) {
    let mut claimed: BTreeSet<AccountType> = creds
        .accounts
        .iter()
        .flat_map(|a| a.types.iter().copied())
        .collect();
    let mut fresh: Vec<Account> = Vec::new();
    for account in incoming {
        let Some(mid) = account.mid() else { continue };
        if creds.accounts.iter().any(|a| a.mid() == Some(mid)) {
            r.accounts_kept.push(mid);
        } else {
            fresh.push(account.clone());
        }
    }
    for account in fresh.iter_mut().rev() {
        account.types.retain(|t| !claimed.contains(t));
        claimed.extend(account.types.iter().copied());
    }
    for account in fresh {
        if let Some(mid) = account.mid() {
            r.accounts_added.push(mid);
        }
        creds.accounts.push(account);
    }
}

/// 迁移要改的数据：宿主把当前值借进来，[`Migration::apply`] 原地改。
#[derive(Debug)]
pub struct Target<'a> {
    pub settings: &'a mut Settings,
    pub credentials: &'a mut Credentials,
    /// 本地黑名单，按加入顺序。
    pub blacklist: &'a mut Vec<i64>,
    pub search_history: &'a mut Vec<String>,
    pub danmaku_filter: &'a mut Option<DanmakuFilterCache>,
    pub watch_progress: &'a mut BTreeMap<String, i64>,
    pub replies: &'a mut BTreeMap<String, Vec<u8>>,
    pub user_info_cache: &'a mut Option<String>,
}

/// 迁了什么。只含计数、键名与 mid，可以进日志。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApplyReport {
    pub settings_imported: usize,
    /// Rust 一侧已经存过、保留原值的设置。
    pub settings_kept: Vec<String>,
    /// 类型对不上或枚举越界、按默认值的设置。
    pub settings_rejected: Vec<String>,
    pub accounts_added: Vec<i64>,
    /// Rust 一侧已有同 mid 账号、没动的。
    pub accounts_kept: Vec<i64>,
    pub device_buvid: bool,
    pub blacklist_added: usize,
    pub search_added: usize,
    pub danmaku_filter: bool,
    pub watch_progress_added: usize,
    pub replies_added: usize,
    pub user_info_cache: bool,
}

impl ApplyReport {
    /// 有没有改动（宿主据此决定要不要落盘）。
    #[must_use]
    pub fn changed(&self) -> bool {
        self.settings_imported > 0
            || !self.accounts_added.is_empty()
            || self.device_buvid
            || self.blacklist_added > 0
            || self.search_added > 0
            || self.danmaku_filter
            || self.watch_progress_added > 0
            || self.replies_added > 0
            || self.user_info_cache
    }

    /// 一行摘要，给日志用。
    #[must_use]
    pub fn summary(&self) -> String {
        format!(
            "设置 {} 项（保留已有 {}、无效 {}），账号新增 {}（保留已有 {}），设备 buvid {}，\
             黑名单 +{}，搜索历史 +{}，弹幕屏蔽规则 {}，观看进度 +{}，评论记录 +{}，用户信息缓存 {}",
            self.settings_imported,
            self.settings_kept.len(),
            self.settings_rejected.len(),
            self.accounts_added.len(),
            self.accounts_kept.len(),
            yes_no(self.device_buvid),
            self.blacklist_added,
            self.search_added,
            yes_no(self.danmaku_filter),
            self.watch_progress_added,
            self.replies_added,
            yes_no(self.user_info_cache),
        )
    }
}

const fn yes_no(b: bool) -> &'static str {
    if b { "已迁" } else { "未动" }
}

/// 存进宿主存储的「迁过了」标记。
#[must_use]
pub fn marker(report: &ApplyReport, dropped: usize) -> Value {
    json!({
        "version": MARKER_VERSION,
        "settings": report.settings_imported,
        "accounts": report.accounts_added.len(),
        "dropped": dropped,
    })
}

/// 还要不要导入：没有标记、或标记的版本比本端旧。
#[must_use]
pub fn needs_import(marker: Option<&Value>) -> bool {
    marker
        .and_then(|m| m.get("version"))
        .and_then(Value::as_i64)
        .is_none_or(|v| v < MARKER_VERSION)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::hive::encode::{frame, put};
    use bili_domain::settings::HostPlatform;

    fn s(v: &str) -> HiveValue {
        HiveValue::Str(v.to_owned())
    }

    fn account_value(mid: &str, slots: &[u8]) -> HiveValue {
        HiveValue::Object {
            type_id: adapter::LOGIN_ACCOUNT,
            fields: vec![
                (
                    0,
                    HiveValue::Map(vec![
                        (s("DedeUserID"), s(mid)),
                        (s("SESSDATA"), s(&format!("sess-{mid}"))),
                        (s("bili_jct"), s(&format!("jct-{mid}"))),
                    ]),
                ),
                (1, s(&format!("ak-{mid}"))),
                (2, HiveValue::Null),
                (
                    3,
                    HiveValue::List(
                        slots
                            .iter()
                            .map(|i| HiveValue::Enum {
                                type_id: adapter::ACCOUNT_TYPE,
                                index: *i,
                            })
                            .collect(),
                    ),
                ),
                (4, HiveValue::Null),
            ],
        }
    }

    fn sample() -> FlutterData {
        let mut setting = Vec::new();
        put(&mut setting, "autoPlayEnable", &HiveValue::Bool(true));
        put(&mut setting, "buvid", &s("XYTESTBUVID"));
        put(
            &mut setting,
            "windowSize",
            &HiveValue::DoubleList(vec![1.0, 2.0]),
        );
        put(&mut setting, "noSuchKeyAnyMore", &HiveValue::Int(1));
        let mut local = Vec::new();
        put(&mut local, "blackMids", &HiveValue::IntList(vec![3, 1, 3]));
        put(
            &mut local,
            "danmakuFilterRules",
            &HiveValue::RuleFilter {
                keywords: vec!["kw".to_owned()],
                patterns: vec!["re".to_owned()],
                users: vec!["u".to_owned()],
            },
        );
        put(&mut local, "mixinKey", &s("cache"));
        let mut words = Vec::new();
        put(
            &mut words,
            "cacheList",
            &HiveValue::StrList(vec!["b".to_owned(), "a".to_owned()]),
        );
        let mut progress = Vec::new();
        put(&mut progress, "123", &HiveValue::Int(4500));
        let mut account = Vec::new();
        put(&mut account, "1", &account_value("1", &[0, 1]));
        put(&mut account, "2", &account_value("2", &[0]));
        put(&mut account, "3", &account_value("4", &[2]));
        let mut reply = Vec::new();
        put(&mut reply, "99", &HiveValue::Bytes(vec![8, 1]));
        reply.extend(frame(
            &HiveKey::Str("98".to_owned()),
            Some(&HiveValue::Bytes(vec![8, 2])),
        ));
        FlutterData::from_bytes([
            (boxes::SETTING, setting.as_slice()),
            (boxes::LOCAL_CACHE, local.as_slice()),
            (boxes::HISTORY_WORD, words.as_slice()),
            (boxes::WATCH_PROGRESS, progress.as_slice()),
            (boxes::ACCOUNT, account.as_slice()),
            (boxes::REPLY, reply.as_slice()),
        ])
    }

    struct Owned {
        settings: Settings,
        creds: Credentials,
        blacklist: Vec<i64>,
        search: Vec<String>,
        dm: Option<DanmakuFilterCache>,
        progress: BTreeMap<String, i64>,
        replies: BTreeMap<String, Vec<u8>>,
        user: Option<String>,
    }

    impl Owned {
        fn new() -> Self {
            Self {
                settings: Settings::new(HostPlatform::current()),
                creds: Credentials::default(),
                blacklist: Vec::new(),
                search: Vec::new(),
                dm: None,
                progress: BTreeMap::new(),
                replies: BTreeMap::new(),
                user: None,
            }
        }

        fn apply(&mut self, m: &Migration) -> ApplyReport {
            m.apply(&mut Target {
                settings: &mut self.settings,
                credentials: &mut self.creds,
                blacklist: &mut self.blacklist,
                search_history: &mut self.search,
                danmaku_filter: &mut self.dm,
                watch_progress: &mut self.progress,
                replies: &mut self.replies,
                user_info_cache: &mut self.user,
            })
        }
    }

    #[test]
    fn plan_sorts_every_key() {
        let m = plan(&sample());
        assert_eq!(
            m.settings,
            vec![("autoPlayEnable".to_owned(), SettingValue::Bool(true))]
        );
        assert_eq!(
            m.device_buvid.as_ref().map(|b| b.expose().as_str()),
            Some("XYTESTBUVID")
        );
        assert_eq!(m.blacklist, [3, 1]);
        assert_eq!(m.search_history, ["b", "a"]);
        assert_eq!(m.danmaku_filter.as_ref().unwrap().keywords, ["kw"]);
        assert_eq!(m.watch_progress.get("123"), Some(&4500));
        assert_eq!(m.replies.len(), 2);
        assert_eq!(m.accounts.len(), 2);
        let dropped: Vec<(&str, &str)> = m
            .dropped
            .iter()
            .map(|d| (d.box_name, d.key.as_str()))
            .collect();
        assert!(dropped.contains(&(boxes::SETTING, "windowSize")));
        assert!(dropped.contains(&(boxes::SETTING, "noSuchKeyAnyMore")));
        assert!(dropped.contains(&(boxes::LOCAL_CACHE, "mixinKey")));
        // 主键 3 的 cookie 写着 4：不收。
        assert!(dropped.contains(&(boxes::ACCOUNT, "3")));
    }

    #[test]
    fn applying_twice_changes_nothing_the_second_time() {
        let m = plan(&sample());
        let mut t = Owned::new();
        let first = t.apply(&m);
        assert!(first.changed());
        assert_eq!(first.accounts_added, [1, 2]);
        // 两个账号都要主账号：后面的胜。
        let slots = t.creds.slots();
        assert_eq!(slots.get(AccountType::Main), Some(2));
        assert_eq!(slots.get(AccountType::Heartbeat), Some(1));
        let snapshot = (
            t.settings.clone(),
            t.creds.clone(),
            t.blacklist.clone(),
            t.search.clone(),
            t.dm.clone(),
            t.progress.clone(),
            t.replies.clone(),
        );
        let second = t.apply(&m);
        assert!(!second.changed(), "{second:?}");
        assert_eq!(
            snapshot,
            (
                t.settings.clone(),
                t.creds.clone(),
                t.blacklist.clone(),
                t.search.clone(),
                t.dm.clone(),
                t.progress.clone(),
                t.replies.clone(),
            )
        );
    }

    #[test]
    fn account_slots_follow_hive_insertion_order() {
        let mut bytes = Vec::new();
        put(&mut bytes, "9", &account_value("9", &[0]));
        put(&mut bytes, "10", &account_value("10", &[0]));
        let m = plan(&FlutterData::from_bytes([(
            boxes::ACCOUNT,
            bytes.as_slice(),
        )]));
        let mut t = Owned::new();
        let _ = t.apply(&m);
        assert_eq!(t.creds.slots().get(AccountType::Main), Some(10));
    }

    #[test]
    fn existing_rust_data_wins() {
        let m = plan(&sample());
        let mut t = Owned::new();
        t.settings.set("autoPlayEnable", false).unwrap();
        t.blacklist = vec![1, 7];
        t.search = vec!["a".to_owned()];
        t.creds.anonymous.device_buvid = Some(Redacted::new("XYMINE".to_owned()));
        t.creds.accounts.push(Account::new(
            [
                ("DedeUserID".to_owned(), "2".to_owned()),
                ("SESSDATA".to_owned(), "mine".to_owned()),
            ],
            None,
            None,
            BTreeSet::from([AccountType::Video]),
            None,
        ));
        t.dm = Some(DanmakuFilterCache::default());
        let r = t.apply(&m);
        assert_eq!(r.settings_kept, ["autoPlayEnable"]);
        assert!(!t.settings.bool("autoPlayEnable"));
        assert_eq!(t.blacklist, [1, 7, 3]);
        assert_eq!(t.search, ["a", "b"]);
        assert_eq!(
            t.creds.anonymous.device_buvid.as_ref().unwrap().expose(),
            "XYMINE"
        );
        assert_eq!(r.accounts_kept, [2]);
        assert_eq!(r.accounts_added, [1]);
        let mine = t
            .creds
            .accounts
            .iter()
            .find(|a| a.mid() == Some(2))
            .unwrap();
        assert_eq!(mine.cookie("SESSDATA"), Some("mine"));
        // 账号 1 带来主账号与记录观看；视频槽位本来就是账号 2 的。
        let slots = t.creds.slots();
        assert_eq!(slots.get(AccountType::Main), Some(1));
        assert_eq!(slots.get(AccountType::Video), Some(2));
        assert_eq!(t.dm, Some(DanmakuFilterCache::default()));
    }

    #[test]
    fn out_of_range_values_fall_back_to_default() {
        let mut setting = Vec::new();
        // 主题模式只有 0..=2。
        put(&mut setting, "themeMode", &HiveValue::Int(9));
        put(&mut setting, "autoPlayEnable", &s("yes"));
        let m = plan(&FlutterData::from_bytes([(
            boxes::SETTING,
            setting.as_slice(),
        )]));
        let mut t = Owned::new();
        let r = t.apply(&m);
        assert_eq!(r.settings_rejected, ["autoPlayEnable", "themeMode"]);
        assert_eq!(r.settings_imported, 0);
        assert!(t.settings.stored("themeMode").is_none());
        assert!(t.settings.stored("autoPlayEnable").is_none());
    }

    #[test]
    fn local_cache_buvid_is_used_only_without_the_setting_one() {
        let mut local = Vec::new();
        put(&mut local, "buvid", &s("XYOLD"));
        let only_local = plan(&FlutterData::from_bytes([(
            boxes::LOCAL_CACHE,
            local.as_slice(),
        )]));
        assert_eq!(only_local.device_buvid.as_ref().unwrap().expose(), "XYOLD");
        let mut setting = Vec::new();
        put(&mut setting, "buvid", &s("XYNEW"));
        let both = plan(&FlutterData::from_bytes([
            (boxes::SETTING, setting.as_slice()),
            (boxes::LOCAL_CACHE, local.as_slice()),
        ]));
        assert_eq!(both.device_buvid.as_ref().unwrap().expose(), "XYNEW");
    }

    #[test]
    fn marker_controls_reruns() {
        assert!(needs_import(None));
        let m = marker(&ApplyReport::default(), 0);
        assert!(!needs_import(Some(&m)));
        assert!(needs_import(Some(&json!({"version": 0}))));
    }

    #[test]
    fn read_dir_without_hive_files_is_none() {
        let dir = std::env::temp_dir().join(format!("kk-hive-empty-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(FlutterData::read_dir(&dir).is_none());
        assert!(FlutterData::read_dir(&dir.join("missing")).is_none());
        std::fs::remove_dir_all(&dir).ok();
    }
}
