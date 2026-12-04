//! 封面的磁盘缓存（RFC §7.2 模块 0「图片加载与缓存」，#347）。
//!
//! 内存 LRU（`covers.rs`）挡住同一次运行里的重复下载，这一层挡住重启后的。
//! 存的是**下载下来的原始字节**（webp / jpg，几十 KB 一张），读出来再解码；
//! 存解码后的 RGBA 会大十几倍。
//!
//! 对齐 Flutter 的 `CacheManager`（`lib/utils/cache_manager.dart`）：
//!
//! - **位置**：系统的缓存目录下 `KiliKili/covers`（Flutter 桌面端是临时目录下
//!   `KiliKili`）。系统清缓存时可以整个删掉，丢的只是封面。
//! - **上限 1 GiB**：`Pref.maxCacheSize` 的默认值。超了按「最近访问时间」淘汰
//!   最旧的，删到上限的 [`TRIM_TO_PERCENT`]%，免得每写一张就扫一次目录。
//!   上限暂时写死，设置模块（10）再做成可调。
//!
//! ## 刻意没做的
//!
//! - **过期时间**。`cached_network_image` 默认 30 天过期重新下载；图床的 URL
//!   与内容一一对应（换封面就换 URL），过期重下只是白费流量，所以只按容量淘汰。
//! - **索引文件**。最近访问时间就记在文件的修改时间上（读命中时刷新），
//!   淘汰时扫一遍目录。缓存目录被人删了、改了也不会和索引对不上。
//! - **移动端**。Android / iOS 的缓存目录要从平台 API 取，随移动端适配再接，
//!   在那之前只有内存缓存（同 `store.rs` 的做法）。
//!
//! 这个模块不依赖 Slint，换宿主时可以原样搬走。

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::SystemTime;

use md5::{Digest, Md5};

/// 默认上限：1 GiB，同 Flutter 的 `Pref.maxCacheSize` 默认值。
pub const DEFAULT_LIMIT: u64 = 1 << 30;

/// 超上限后删到上限的这个百分比。
const TRIM_TO_PERCENT: u64 = 90;

#[derive(Debug)]
pub struct DiskCache {
    dir: PathBuf,
    limit: u64,
    /// 目录里文件的总字节数。启动时扫一遍得出，之后每写一张累加；淘汰时
    /// 重新扫、以实际值为准。扫完之前是 `None`，不触发淘汰。
    used: Mutex<Option<u64>>,
}

impl DiskCache {
    /// 默认位置的缓存；取不到缓存目录（移动端）时返回 `None`。
    ///
    /// `KK_CACHE_DIR` 指定目录（调试出图时别碰真实缓存，也方便验「冷启动」）。
    pub fn open() -> Option<Self> {
        let dir = std::env::var_os("KK_CACHE_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| cache_dir().map(|d| d.join("KiliKili").join("covers")))?;
        Some(Self::with_dir(dir, DEFAULT_LIMIT))
    }

    fn with_dir(dir: PathBuf, limit: u64) -> Self {
        Self {
            dir,
            limit,
            used: Mutex::new(None),
        }
    }

    /// 读一张。命中时刷新它的修改时间，算作「最近访问」。阻塞 IO，在
    /// `spawn_blocking` 里调。
    pub fn read(&self, url: &str) -> Option<Vec<u8>> {
        let path = self.path(url);
        let bytes = std::fs::read(&path).ok()?;
        // 刷新失败（只读介质、权限）不影响这次命中，只是淘汰时它显得旧一些。
        if let Ok(f) = std::fs::File::options().write(true).open(&path) {
            let _ = f.set_modified(SystemTime::now());
        }
        Some(bytes)
    }

    /// 写一张。先写临时文件再改名：进程被杀时不会留下半张图，下次读到的
    /// 要么是完整的、要么没有。阻塞 IO。
    pub fn write(&self, url: &str, bytes: &[u8]) {
        let path = self.path(url);
        let tmp = path.with_extension("tmp");
        let written = std::fs::create_dir_all(&self.dir)
            .and_then(|()| std::fs::write(&tmp, bytes))
            .and_then(|()| std::fs::rename(&tmp, &path));
        if let Err(e) = written {
            let _ = std::fs::remove_file(&tmp);
            eprintln!("封面缓存写入失败（{}）：{e}", self.dir.display());
            return;
        }
        let over = {
            let mut used = self.lock();
            match used.as_mut() {
                Some(n) => {
                    *n += bytes.len() as u64;
                    *n > self.limit
                }
                None => false,
            }
        };
        if over {
            self.trim();
        }
    }

    /// 扫一遍目录、校正已用量，超上限就淘汰最旧的。启动时调一次（在后台
    /// 线程），之后由 [`Self::write`] 在超上限时调。
    pub fn trim(&self) {
        let Ok(dir) = std::fs::read_dir(&self.dir) else {
            // 目录还不存在：第一次运行。
            *self.lock() = Some(0);
            return;
        };
        let mut entries = Vec::new();
        for entry in dir.flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            entries.push(Entry {
                path: entry.path(),
                size: meta.len(),
                modified,
            });
        }
        let target = self.limit * TRIM_TO_PERCENT / 100;
        let (evict, mut remaining) = plan_eviction(entries, self.limit, target);
        for e in evict {
            if std::fs::remove_file(&e.path).is_err() {
                // 删不掉的照样占地方，算回去。
                remaining += e.size;
            }
        }
        *self.lock() = Some(remaining);
    }

    /// 文件名取 URL 的 MD5：URL 里有 `/`、`@`、`?`，长度也不定，不能直接当文件名。
    fn path(&self, url: &str) -> PathBuf {
        let digest = Md5::digest(url.as_bytes());
        let name: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        self.dir.join(name)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<u64>> {
        self.used.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[cfg(test)]
    fn dir(&self) -> &std::path::Path {
        &self.dir
    }
}

#[derive(Debug)]
struct Entry {
    path: PathBuf,
    size: u64,
    modified: SystemTime,
}

/// 决定删哪些：总量不超过 `limit` 就一个不删；超了从最旧的删起，删到不超过
/// `target`。返回要删的与删完剩下的总字节数。
fn plan_eviction(mut entries: Vec<Entry>, limit: u64, target: u64) -> (Vec<Entry>, u64) {
    let mut total: u64 = entries.iter().map(|e| e.size).sum();
    if total <= limit {
        return (Vec::new(), total);
    }
    entries.sort_by_key(|e| e.modified);
    let mut evict = Vec::new();
    for e in entries {
        if total <= target {
            break;
        }
        total -= e.size;
        evict.push(e);
    }
    (evict, total)
}

/// 各平台的缓存目录。只用环境变量，不为它引一个 crate（同 `store.rs`）。
fn cache_dir() -> Option<PathBuf> {
    let env = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if cfg!(target_os = "windows") {
        env("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|h| h.join("Library/Caches"))
    } else if cfg!(target_os = "android") {
        android_cache_dir()
    } else if cfg!(target_os = "ios") {
        None
    } else {
        env("XDG_CACHE_HOME").or_else(|| env("HOME").map(|h| h.join(".cache")))
    }
}

/// Android 用 `Context.getCacheDir()` 同一个位置（#448）。
fn android_cache_dir() -> Option<PathBuf> {
    #[cfg(target_os = "android")]
    return crate::android_host::cache_dir();
    #[cfg(not(target_os = "android"))]
    None
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn entry(name: &str, size: u64, age_secs: u64) -> Entry {
        Entry {
            path: PathBuf::from(name),
            size,
            modified: SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000 - age_secs),
        }
    }

    fn temp_dir(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("kk-disk-cache-{}-{name}", std::process::id()))
    }

    #[test]
    fn nothing_is_evicted_under_the_limit() {
        let (evict, total) = plan_eviction(vec![entry("a", 40, 1), entry("b", 60, 2)], 100, 90);
        assert!(evict.is_empty());
        assert_eq!(total, 100);
    }

    #[test]
    fn the_oldest_go_first_until_under_the_target() {
        let entries = vec![
            entry("new", 30, 1),
            entry("oldest", 30, 30),
            entry("old", 30, 20),
            entry("mid", 30, 10),
        ];
        let (evict, total) = plan_eviction(entries, 100, 60);
        let names: Vec<_> = evict
            .iter()
            .map(|e| e.path.to_str().unwrap_or(""))
            .collect();
        assert_eq!(names, ["oldest", "old"]);
        assert_eq!(total, 60);
    }

    #[test]
    fn a_written_cover_reads_back_after_reopen() {
        let dir = temp_dir("roundtrip");
        let cache = DiskCache::with_dir(dir.clone(), DEFAULT_LIMIT);
        cache.write("https://i0.hdslb.com/bfs/a.jpg@.webp", b"bytes");
        let reopened = DiskCache::with_dir(dir.clone(), DEFAULT_LIMIT);
        assert_eq!(
            reopened
                .read("https://i0.hdslb.com/bfs/a.jpg@.webp")
                .as_deref(),
            Some(&b"bytes"[..])
        );
        assert_eq!(reopened.read("https://i0.hdslb.com/bfs/b.jpg"), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn writing_past_the_limit_evicts_the_least_recently_read() {
        let dir = temp_dir("evict");
        let cache = DiskCache::with_dir(dir.clone(), 25);
        cache.trim();
        cache.write("a", &[0; 10]);
        cache.write("b", &[0; 10]);
        // 让 a 的访问时间晚于 b：读命中会刷新修改时间。
        let old = SystemTime::now() - Duration::from_secs(60);
        let set = |key: &str, t: SystemTime| {
            std::fs::File::options()
                .write(true)
                .open(cache.path(key))
                .expect("open")
                .set_modified(t)
                .expect("set_modified");
        };
        set("a", old);
        set("b", old);
        assert!(cache.read("a").is_some());
        cache.write("c", &[0; 10]);
        assert!(cache.read("a").is_some(), "刚读过的留着");
        assert!(cache.read("b").is_none(), "最久没读的被删");
        assert!(cache.read("c").is_some());
        assert_eq!(std::fs::read_dir(cache.dir()).expect("dir").count(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }
}
