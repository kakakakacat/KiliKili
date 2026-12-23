//! 宿主的本地存储（RFC §7.2 模块 0「设置的存储」；#362 搜索历史是第一个用户）。
//!
//! 一个 JSON 文件，顶层是 `{键: 值}`。规则不在这里：例如历史的去重与置顶在
//! `bili_domain::search`。
//!
//! **设置**（#610）统一放在 `settings` 键下，键名、类型、默认值、取值约束都按
//! `bili_domain::settings` 的设置项表，读写走 [`Store::settings`] /
//! [`Store::set_setting`]，JSON 形状与导出 / 导入在 `bili_store::settings`。
//! 收口前各页各写各的零散键，打开时按 [`LEGACY`] 读旧写新地迁过去。
//!
//! 留在顶层、不进设置项表的是宿主自己的状态或用户数据，不是「设置」：
//! 窗口几何（`window`，`window.rs`）、搜索历史（`search.history`）、本地黑名单
//! （`black_mids`，随黑名单页的导入导出走）、「我的」页的用户信息缓存
//! （`mine.user_info`）、云端弹幕屏蔽规则的本地副本（`danmaku_filter_rules`，
//! `settings::dm_block`）。
//!
//! 刻意做得很小：
//!
//! - **凭据不放这里**：账号与 buvid 在 `bili_store`（#407，ADR-005 决策一），
//!   宿主一侧见 `credentials.rs`。
//! - **每次写都整份落盘**（先写临时文件再改名，断电不会写出半个文件）。量是
//!   几十条搜索词，不值得做增量或防抖。
//! - **读坏了就当空的**：文件被手改坏或版本不对时，丢掉的只是历史，不该让
//!   程序起不来。坏文件改名留底，便于事后看是怎么坏的。
//!
//! 位置：`KK_STORE` 指定的文件（调试出图用，免得碰到真实数据）；否则是各平台
//! 的应用数据目录下 `KiliKili/slint-store.json`。Android 用 `Context.getFilesDir()`，
//! iOS 用应用容器的 `Library/Application Support`。

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use bili_domain::settings::{HostPlatform, SettingValue, Settings};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

/// 设置在存储文件里的键。
const SETTINGS_KEY: &str = "settings";

pub struct Store {
    path: Option<PathBuf>,
    data: Mutex<Map<String, Value>>,
    settings: Arc<Mutex<Settings>>,
}

/// [`Store::open`] 打开的那份设置，给取数线程读（`Store` 放在 UI 线程的 `Rc`
/// 里，tokio 线程拿不到）。与 `Store` 共用同一把锁，设置页一写就生效。
static SHARED: OnceLock<Arc<Mutex<Settings>>> = OnceLock::new();

/// 本机平台。Android 上按屏幕最短边 ≥ 600dp 算平板（基线 `DeviceUtils.isTablet`，
/// #448）：「横屏适配」「默认全屏方向」等几项的默认值跟着它。
fn host_platform() -> HostPlatform {
    let mut p = HostPlatform::current();
    #[cfg(target_os = "android")]
    if let Some(dp) = crate::android_host::smallest_width_dp() {
        p.tablet = dp >= 600;
    }
    // 与界面用同一个判断：Cheip OS 平板的启动脚本带 `KK_TOUCH=1`（#1049）。
    p.touch = crate::is_touch();
    p
}

/// 当前设置的一份快照，哪个线程都能调（首页推荐过滤 #616）。还没打开
/// 存储时（单元测试）是全默认。
pub fn current_settings() -> Settings {
    SHARED.get().map_or_else(
        || Settings::new(host_platform()),
        |m| m.lock().unwrap_or_else(|e| e.into_inner()).clone(),
    )
}

impl Store {
    /// 打开默认位置的存储；文件不存在时从空开始。
    pub fn open() -> Self {
        let path = std::env::var_os("KK_STORE")
            .map(PathBuf::from)
            .or_else(|| data_dir().map(|d| d.join("KiliKili").join("slint-store.json")));
        let mut data = path.as_deref().map(load).unwrap_or_default();
        if migrate_legacy(&mut data)
            && let Some(path) = &path
            && let Err(e) = save(path, &data)
        {
            eprintln!("本地存储写入失败（{}）：{e}", path.display());
        }
        let store = Self::with_data(path, data);
        let _ = SHARED.set(store.settings.clone());
        store
    }

    #[cfg(test)]
    pub(crate) fn in_memory() -> Self {
        Self::with_data(None, Map::new())
    }

    fn with_data(path: Option<PathBuf>, data: Map<String, Value>) -> Self {
        let raw = data
            .get(SETTINGS_KEY)
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let (settings, dropped) = bili_store::settings::load(host_platform(), &raw);
        if !dropped.is_empty() {
            eprintln!("设置里这些项读不出来，按默认值：{}", dropped.join("、"));
        }
        Self {
            path,
            data: Mutex::new(data),
            settings: Arc::new(Mutex::new(settings)),
        }
    }

    /// 存储文件所在的目录（导入的字体等跟着放，#623）。
    pub fn dir(&self) -> Option<&Path> {
        self.path.as_deref().and_then(Path::parent)
    }

    /// 当前设置的一份快照。
    pub fn settings(&self) -> Settings {
        self.lock_settings().clone()
    }

    /// 校验后写一项设置并落盘，返回写没写进去。不合法的值（键不认识、类型
    /// 不对、超出范围）只打日志，不写——调用方给的都是界面上选出来的值，走到
    /// 这里多半是代码错误；设置页的自定义输入据此决定提示什么（#615）。
    pub fn set_setting(&self, key: &str, value: impl Into<SettingValue>) -> bool {
        let map = {
            let mut s = self.lock_settings();
            if let Err(e) = s.set(key, value) {
                eprintln!("设置没写进去：{e}");
                return false;
            }
            bili_store::settings::to_map(&s)
        };
        self.set(SETTINGS_KEY, &Value::Object(map));
        true
    }

    /// 删掉一项设置（回到默认值）并落盘。
    pub fn remove_setting(&self, key: &str) {
        let map = {
            let mut s = self.lock_settings();
            if !s.remove(key) {
                return;
            }
            bili_store::settings::to_map(&s)
        };
        self.set(SETTINGS_KEY, &Value::Object(map));
    }

    /// 整份换掉设置并落盘（WebDAV「恢复设置」，#626）。`next` 由
    /// `bili_store::backup::import_settings` 校验过。
    pub fn replace_settings(&self, next: Settings) {
        self.replace_settings_checked(next);
    }

    /// 同上，但返回是否落盘成功。
    fn replace_settings_checked(&self, next: Settings) -> bool {
        let map = {
            let mut s = self.lock_settings();
            *s = next;
            bili_store::settings::to_map(&s)
        };
        self.set_checked(SETTINGS_KEY, &Value::Object(map))
    }

    fn lock_settings(&self) -> std::sync::MutexGuard<'_, Settings> {
        self.settings.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        let data = self.lock();
        serde_json::from_value(data.get(key)?.clone()).ok()
    }

    /// 写一个键并落盘。落盘失败只打日志：内存里的值照样生效，本次运行内
    /// 不受影响。
    pub fn set<T: Serialize>(&self, key: &str, value: &T) {
        self.set_checked(key, value);
    }

    /// 同 [`Self::set`]，但返回是否落盘：只有数据确实写入文件才算成功。
    fn set_checked<T: Serialize>(&self, key: &str, value: &T) -> bool {
        let Ok(value) = serde_json::to_value(value) else {
            return false;
        };
        let snapshot = {
            let mut data = self.lock();
            data.insert(key.to_owned(), value);
            data.clone()
        };
        let Some(path) = &self.path else { return false };
        if let Err(e) = save(path, &snapshot) {
            eprintln!("本地存储写入失败（{}）：{e}", path.display());
            return false;
        }
        true
    }

    /// 删掉一个键并落盘（关于页「重置所有数据」清用户信息缓存、观看进度、
    /// 窗口几何，#627）。没有这个键时不落盘。
    pub fn remove(&self, key: &str) {
        let snapshot = {
            let mut data = self.lock();
            if data.remove(key).is_none() {
                return;
            }
            data.clone()
        };
        if let Some(path) = &self.path
            && let Err(e) = save(path, &snapshot)
        {
            eprintln!("本地存储写入失败（{}）：{e}", path.display());
        }
    }

    /// 与本存储同目录的另一个文件（量大、要整份读写的数据单独成文件，例如
    /// 「我的评论」的本地记录，#432）。`KK_STORE` 指到别处时跟着走，调试出图
    /// 不会碰到真实数据。没有存储位置（移动端暂未定）时为 `None`。
    pub fn sibling(&self, file_name: &str) -> Option<PathBuf> {
        self.path.as_deref().map(|p| p.with_file_name(file_name))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Map<String, Value>> {
        self.data.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// 收口前的零散键 → 设置项表的键（#610）。第三项把旧的存法换成表里的
/// 存法（旧值认不出时丢掉，按默认值）。
type Convert = fn(Value) -> Option<Value>;
const LEGACY: &[(&str, &str, Convert)] = &[
    ("history.pause", "historyPause", Some),
    ("fav.quick_enabled", "enableQuickFav", Some),
    ("fav.quick_id", "quickFavId", Some),
    ("mine.tabs", "mineTabs", mine_tabs_to_indices),
    ("save_reply", "saveReply", Some),
    ("play_repeat", "playRepeat", Some),
    ("player.speed", "rememberedPlaybackSpeed", Some),
    ("search.record", "recordSearchHistory", Some),
    ("sponsor_block.enabled", "enableSponsorBlock", Some),
    ("sponsor_block.user_id", "blockUserID", Some),
    ("sponsor_block.track", "blockTrack", Some),
    ("theme.mode", "themeMode", theme_name_to_index),
    ("live.stream", "liveStream", Some),
    (
        "follow.order_attention",
        "followOrderType",
        follow_attention_to_index,
    ),
];

/// 读旧写新：把 [`LEGACY`] 里的旧键挪进 `settings`，删掉旧键。新键已经有值
/// 时以新键为准。返回有没有改动。
fn migrate_legacy(data: &mut Map<String, Value>) -> bool {
    let mut settings = data
        .get(SETTINGS_KEY)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut changed = false;
    for (old, new, convert) in LEGACY {
        let Some(v) = data.remove(*old) else { continue };
        changed = true;
        if !settings.contains_key(*new)
            && let Some(v) = convert(v)
        {
            settings.insert((*new).to_owned(), v);
        }
    }
    if changed {
        data.insert(SETTINGS_KEY.to_owned(), Value::Object(settings));
    }
    changed
}

/// 旧存法是名字列表，表里是 `MineTabType` 下标（顺序 favorite / history /
/// later / sub）。
fn mine_tabs_to_indices(v: Value) -> Option<Value> {
    const NAMES: [&str; 4] = ["favorite", "history", "later", "sub"];
    let list: Vec<i64> = v
        .as_array()?
        .iter()
        .filter_map(|n| NAMES.iter().position(|x| Some(*x) == n.as_str()))
        .filter_map(|i| i64::try_from(i).ok())
        .collect();
    Some(Value::from(list))
}

/// 旧存法是名字，表里是 `ThemeType` 下标（0 浅色、1 深色、2 跟随系统）。
fn theme_name_to_index(v: Value) -> Option<Value> {
    Some(Value::from(match v.as_str()? {
        "light" => 0,
        "dark" => 1,
        "system" => 2,
        _ => return None,
    }))
}

/// 旧存法是「是否按最常访问」，表里是 `FollowOrderType` 下标。
fn follow_attention_to_index(v: Value) -> Option<Value> {
    Some(Value::from(i64::from(v.as_bool()?)))
}

fn load(path: &Path) -> Map<String, Value> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Map::new();
    };
    match serde_json::from_str::<Map<String, Value>>(&text) {
        Ok(map) => map,
        Err(e) => {
            let aside = path.with_extension("json.broken");
            eprintln!(
                "本地存储读不出来，改名为 {} 后从空开始：{e}",
                aside.display()
            );
            let _ = std::fs::rename(path, aside);
            Map::new()
        }
    }
}

fn save(path: &Path, data: &Map<String, Value>) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(data)?)?;
    std::fs::rename(tmp, path)
}

/// 各平台的应用数据目录。只用环境变量，不为它引一个 crate。
pub(crate) fn data_dir() -> Option<PathBuf> {
    let env = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if cfg!(target_os = "windows") {
        env("APPDATA")
    } else if cfg!(any(target_os = "macos", target_os = "ios")) {
        // iOS 的 `HOME` 是应用沙盒根，目录结构与 macOS 相同（#449）。
        env("HOME").map(|h| h.join("Library/Application Support"))
    } else if cfg!(target_os = "android") {
        android_data_dir()
    } else {
        env("XDG_DATA_HOME").or_else(|| env("HOME").map(|h| h.join(".local/share")))
    }
}

/// Android 没有那些环境变量，用 `Context.getFilesDir()`（#448）。
fn android_data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "android")]
    return crate::android_host::data_dir();
    #[cfg(not(target_os = "android"))]
    None
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("kk-store-test-{}-{name}", std::process::id()))
    }

    #[test]
    fn values_survive_a_reopen() {
        let path = temp("reopen.json");
        let store = Store::with_data(Some(path.clone()), Map::new());
        store.set("words", &vec!["a".to_owned(), "b".to_owned()]);
        let reopened = load(&path);
        assert_eq!(reopened.get("words"), Some(&serde_json::json!(["a", "b"])));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn online_progress_survives_reopen_and_deletion_is_scoped() {
        use crate::player::resume;
        use bili_domain::play_resume::Progress;

        let path = temp("online-progress.json");
        let store = Store::with_data(Some(path.clone()), Map::new());
        let mut progress = Progress::default();
        progress.save("a", 1, 200_000, None, false);
        progress.save("b", 2, 4000, None, false);
        for mid in [None, Some(42)] {
            store.set(&resume::key(mid), &progress);
        }
        let reopened = Store::with_data(Some(path.clone()), load(&path));
        let read = |mid, bvid, cid| {
            reopened
                .get::<Progress>(&resume::key(mid))?
                .start(bvid, cid, None, None, 0, None)
        };
        assert_eq!(read(Some(42), "a", 1), Some(200_000));
        resume::forget(&reopened, Some(42), Some(&["a".to_owned()]));
        assert_eq!(read(Some(42), "a", 1), None);
        assert_eq!(read(Some(42), "b", 2), Some(4000));
        resume::forget(&reopened, Some(42), None);
        assert_eq!(read(Some(42), "b", 2), None);
        assert_eq!(read(None, "a", 1), Some(200_000));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_broken_file_is_set_aside_not_fatal() {
        let path = temp("broken.json");
        std::fs::write(&path, "{not json").expect("write");
        assert!(load(&path).is_empty());
        assert!(!path.exists());
        let aside = path.with_extension("json.broken");
        assert!(aside.exists());
        let _ = std::fs::remove_file(aside);
    }
    #[test]
    fn legacy_keys_move_into_settings() {
        let mut data = serde_json::json!({
            "theme.mode": "dark",
            "mine.tabs": ["history", "favorite", "bogus"],
            "follow.order_attention": true,
            "play_repeat": 3,
            "save_reply": false,
            "search.history": ["a"],
            "settings": {"enableQuickFav": true},
            "fav.quick_enabled": false,
        })
        .as_object()
        .cloned()
        .expect("object");
        assert!(migrate_legacy(&mut data));
        assert!(!migrate_legacy(&mut data));
        assert_eq!(
            data,
            serde_json::json!({
                "search.history": ["a"],
                "settings": {
                    "enableQuickFav": true,
                    "themeMode": 1,
                    "mineTabs": [1, 0],
                    "followOrderType": 1,
                    "playRepeat": 3,
                    "saveReply": false,
                },
            })
            .as_object()
            .cloned()
            .expect("object")
        );
        let store = Store::with_data(None, data);
        let s = store.settings();
        assert_eq!(s.int("themeMode"), 1);
        assert_eq!(s.mine_tabs(), vec![1, 0]);
        assert!(!s.bool("saveReply"));
    }

    #[test]
    fn settings_are_validated_and_persisted() {
        let path = temp("settings.json");
        let store = Store::with_data(Some(path.clone()), Map::new());
        assert!(store.set_setting("retryCount", 3_i64));
        assert!(!store.set_setting("retryCount", 99_i64)); // 超出范围，不写
        assert!(!store.set_setting("nope", true));
        assert_eq!(store.settings().int("retryCount"), 3);
        let reopened = load(&path);
        assert_eq!(
            reopened.get("settings"),
            Some(&serde_json::json!({"retryCount": 3}))
        );
        store.remove_setting("retryCount");
        assert_eq!(store.settings().int("retryCount"), 2);
        let _ = std::fs::remove_file(path);
    }
}
