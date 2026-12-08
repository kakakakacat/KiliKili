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
//! - **上限**：设置里的「最大缓存大小」（`maxCacheSize`，默认 1 GiB），启动时由
//!   [`crate::upkeep`] 读设置后 [`DiskCache::set_limit`]。超了按「最近访问时间」
//!   淘汰最旧的，删到上限的一半以下；删多少、上限为 0 时整个清空，规则在
//!   `bili_core::cache_rules::plan_eviction`（#611，同基线 `_cleanupOldFiles`）。
//!   基线只在启动时清一次，这里写入超限时也清——会话里一直刷首页时磁盘不至于
//!   涨过上限太多。
//!
//! ## 刻意没做的
//!
//! - **过期时间**。`cached_network_image` 默认 30 天过期重新下载；图床的 URL
//!   与内容一一对应（换封面就换 URL），过期重下只是白费流量，所以只按容量淘汰。
//! - **索引文件**。最近访问时间就记在文件的修改时间上（读命中时刷新），
//!   淘汰时扫一遍目录。缓存目录被人删了、改了也不会和索引对不上。
//! - **移动端的平台 API**。Android 的缓存目录经 JNI 取 `getCacheDir()`（#448）；
//!   iOS 的 `HOME` 就是沙盒根，直接拼 `Library/Caches`（#449），不调 UIKit。
//!
//! 这个模块不依赖 Slint，换宿主时可以原样搬走。

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use bili_core::cache_rules::{CacheEntry, DEFAULT_MAX_CACHE_SIZE, plan_eviction};
use md5::{Digest, Md5};

#[derive(Debug)]
pub struct DiskCache {
    dir: PathBuf,
    limit: AtomicU64,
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
        Some(Self::with_dir(dir, DEFAULT_MAX_CACHE_SIZE))
    }

    fn with_dir(dir: PathBuf, limit: u64) -> Self {
        Self {
            dir,
            limit: AtomicU64::new(limit),
            used: Mutex::new(None),
        }
    }

    /// 改上限（字节）。不立即清理，下一次 [`Self::trim`] 或写入时按新值算。
    pub fn set_limit(&self, limit: u64) {
        self.limit.store(limit, Ordering::Relaxed);
    }

    fn limit(&self) -> u64 {
        self.limit.load(Ordering::Relaxed)
    }

    /// 缓存目录现在多大（字节）。扫一遍目录，阻塞 IO。
    pub fn size(&self) -> u64 {
        let size = bili_store::cache_files::dir_size(&self.dir);
        *self.lock() = Some(size);
        size
    }

    /// 清空（基线「清除缓存」的 `manager.emptyCache()`）。阻塞 IO。
    pub fn clear(&self) -> std::io::Result<()> {
        let result = bili_store::cache_files::clear_dir(&self.dir, None);
        // 删不掉的照样占地方：以清完之后的实际大小为准。
        let left = bili_store::cache_files::dir_size(&self.dir);
        *self.lock() = Some(left);
        result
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
                    *n > self.limit()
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
            let last_used = modified
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_or(0, |d| u64::try_from(d.as_micros()).unwrap_or(u64::MAX));
            entries.push(CacheEntry {
                key: entry.path(),
                size: meta.len(),
                last_used,
            });
        }
        let (evict, mut remaining) = plan_eviction(entries, self.limit());
        for e in evict {
            if std::fs::remove_file(&e.key).is_err() {
                // 删不掉的照样占地方，算回去。
                remaining += e.size;
            }
        }
        *self.lock() = Some(remaining);
    }

    /// 缓存目录。清应用临时目录时要跳过它（它由 [`Self::clear`] 自己清）。
    pub fn dir_path(&self) -> PathBuf {
        self.dir.clone()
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

/// 各平台的缓存目录。只用环境变量，不为它引一个 crate（同 `store.rs`）。
fn cache_dir() -> Option<PathBuf> {
    let env = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if cfg!(target_os = "windows") {
        env("LOCALAPPDATA")
    } else if cfg!(any(target_os = "macos", target_os = "ios")) {
        // iOS 的 `HOME` 是应用沙盒根（#449）；`Library/Caches` 系统空间紧张时会清。
        env("HOME").map(|h| h.join("Library/Caches"))
    } else if cfg!(target_os = "android") {
        android_cache_dir()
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

    fn temp_dir(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("kk-disk-cache-{}-{name}", std::process::id()))
    }

    #[test]
    fn a_written_cover_reads_back_after_reopen() {
        let dir = temp_dir("roundtrip");
        let cache = DiskCache::with_dir(dir.clone(), DEFAULT_MAX_CACHE_SIZE);
        cache.write("https://i0.hdslb.com/bfs/a.jpg@.webp", b"bytes");
        let reopened = DiskCache::with_dir(dir.clone(), DEFAULT_MAX_CACHE_SIZE);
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
        // 超限后删到上限的一半（12）以下：删掉最旧的 b（20）就够了。
        cache.write("a", &[0; 4]);
        cache.write("b", &[0; 20]);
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
        cache.write("c", &[0; 4]);
        assert!(cache.read("a").is_some(), "刚读过的留着");
        assert!(cache.read("b").is_none(), "最久没读的被删");
        assert!(cache.read("c").is_some());
        assert_eq!(std::fs::read_dir(cache.dir()).expect("dir").count(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }
}
