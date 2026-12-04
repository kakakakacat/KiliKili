//! 宿主的本地存储（RFC §7.2 模块 0「设置的存储」；#362 搜索历史是第一个用户）。
//!
//! 一个 JSON 文件，顶层是 `{键: 值}`。只放宿主自己的状态（搜索历史、开关），
//! 规则不在这里：例如历史的去重与置顶在 `bili_domain::search`。
//!
//! 刻意做得很小：
//!
//! - **不和 Flutter 的 Hive 共用、也不迁它的数据。** 两个宿主不会装在同一台
//!   机器上同时用。**凭据不放这里**：账号与 buvid 在 `bili_store`（#407，
//!   ADR-005 决策一），宿主一侧见 `credentials.rs`。设置要不要也并进两个宿主
//!   共用的 crate，随 Flutter 设置迁移再定（ADR-005 选项 E）。
//! - **每次写都整份落盘**（先写临时文件再改名，断电不会写出半个文件）。量是
//!   几十条搜索词，不值得做增量或防抖。
//! - **读坏了就当空的**：文件被手改坏或版本不对时，丢掉的只是历史，不该让
//!   程序起不来。坏文件改名留底，便于事后看是怎么坏的。
//!
//! 位置：`KK_STORE` 指定的文件（调试出图用，免得碰到真实数据）；否则是各平台
//! 的应用数据目录下 `KiliKili/slint-store.json`。移动端的目录随模块 3 的移动端
//! 适配再定，在那之前取不到就只存在内存里。

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

pub struct Store {
    path: Option<PathBuf>,
    data: Mutex<Map<String, Value>>,
}

impl Store {
    /// 打开默认位置的存储；文件不存在时从空开始。
    pub fn open() -> Self {
        let path = std::env::var_os("KK_STORE")
            .map(PathBuf::from)
            .or_else(|| data_dir().map(|d| d.join("KiliKili").join("slint-store.json")));
        let data = path.as_deref().map(load).unwrap_or_default();
        Self {
            path,
            data: Mutex::new(data),
        }
    }

    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        let data = self.lock();
        serde_json::from_value(data.get(key)?.clone()).ok()
    }

    /// 写一个键并落盘。落盘失败只打日志：内存里的值照样生效，本次运行内
    /// 不受影响。
    pub fn set<T: Serialize>(&self, key: &str, value: &T) {
        let Ok(value) = serde_json::to_value(value) else {
            return;
        };
        let snapshot = {
            let mut data = self.lock();
            data.insert(key.to_owned(), value);
            data.clone()
        };
        if let Some(path) = &self.path
            && let Err(e) = save(path, &snapshot)
        {
            eprintln!("本地存储写入失败（{}）：{e}", path.display());
        }
    }

    /// 删掉一个键并落盘（键本来就没有时什么也不做）。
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
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|h| h.join("Library/Application Support"))
    } else if cfg!(target_os = "android") {
        android_data_dir()
    } else if cfg!(target_os = "ios") {
        None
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
        let store = Store {
            path: Some(path.clone()),
            data: Mutex::new(Map::new()),
        };
        store.set("words", &vec!["a".to_owned(), "b".to_owned()]);
        let reopened = load(&path);
        assert_eq!(reopened.get("words"), Some(&serde_json::json!(["a", "b"])));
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
}
