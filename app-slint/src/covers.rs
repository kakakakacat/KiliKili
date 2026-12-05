//! 封面的下载、解码与缓存（RFC §7.2 模块 0「图片加载与缓存」）。
//!
//! Slint 只负责显示：网络、解码、缩放、缓存全在这里。解码出来的是
//! `SharedPixelBuffer`（可跨线程），到 UI 线程才包成 `slint::Image`——后者不是
//! `Send`。
//!
//! 内存里没有的先查磁盘（`disk_cache.rs`，#347），再下载；下载回来、解得开的
//! 才写进磁盘，图床偶尔回的错误页不会被当成封面存下来。
//!
//! ## 刻意没做的
//!
//! - **按显示尺寸请求小图**。图床支持 `@{w}w_{h}h` 让服务端缩放，但 Flutter 的
//!   缩略图规则只插质量参数（`bili_core::image_url::thumbnail`），两边先保持
//!   同一个请求；缩小在本地解码后做。

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use slint::{Rgba8Pixel, SharedPixelBuffer};
use tokio::sync::Semaphore;

use crate::disk_cache::DiskCache;

/// 解码后最长边的上限（物理像素）。卡片最宽 240 逻辑像素，按 2 倍缩放留够，
/// 再大只是白占内存：一张 1920×1080 的 RGBA 是 8 MB，这样缩完不到 1 MB。
const MAX_EDGE: u32 = 640;

/// 内存里最多留多少张。热门一页 20 张，留十页的量；滚回去时不必重新下载。
const CAPACITY: usize = 200;

/// 同时下载的数量。一次翻页 20 张全并发会把连接池挤满，接口请求反而排队。
const CONCURRENCY: usize = 6;

/// 解码好的一张图。
pub type Pixels = SharedPixelBuffer<Rgba8Pixel>;

#[derive(Debug)]
pub struct Covers {
    client: reqwest::Client,
    cache: Mutex<Lru>,
    disk: Option<Arc<DiskCache>>,
    permits: Semaphore,
}

impl Covers {
    /// 登录页无窗口测试不应触碰真实磁盘缓存或启动淘汰线程。
    #[cfg(test)]
    pub(crate) fn in_memory() -> Arc<Self> {
        Arc::new(Self {
            client: reqwest::Client::new(),
            cache: Mutex::new(Lru::default()),
            disk: None,
            permits: Semaphore::new(CONCURRENCY),
        })
    }

    pub fn new() -> Result<Arc<Self>, reqwest::Error> {
        let client = reqwest::Client::builder()
            .user_agent(bili_api::defaults::USER_AGENT)
            .timeout(bili_api::defaults::TIMEOUT)
            .build()?;
        // 启动时的扫目录与超限清理在 `upkeep::install`：上限要先从设置里读出来，
        // 而设置在这之后才打开（#611）。
        let disk = DiskCache::open().map(Arc::new);
        Ok(Arc::new(Self {
            client,
            cache: Mutex::new(Lru::default()),
            disk,
            permits: Semaphore::new(CONCURRENCY),
        }))
    }

    /// 封面的磁盘缓存（移动端没有）。设置里的上限、「缓存大小」与「清除缓存」
    /// 都作用在它上面（`upkeep.rs`）。
    pub fn disk(&self) -> Option<Arc<DiskCache>> {
        self.disk.clone()
    }

    /// 已经在内存里的直接返回，不发请求。
    pub fn cached(&self, url: &str) -> Option<Pixels> {
        self.lock().get(url)
    }

    /// 取一张图：命中缓存直接返回，否则下载并解码。失败返回 `None`——封面
    /// 取不到时卡片显示底色，不值得为它弹错误。
    pub async fn load(&self, url: &str) -> Option<Pixels> {
        if let Some(hit) = self.cached(url) {
            return Some(hit);
        }
        // 磁盘命中不占下载名额：读盘和解码都很快，不该排在网络请求后面。
        if let Some(disk) = self.disk.clone() {
            let key = url.to_owned();
            let hit = tokio::task::spawn_blocking(move || disk.read(&key).and_then(|b| decode(&b)))
                .await
                .ok()
                .flatten();
            if let Some(pixels) = hit {
                self.lock().put(url.to_owned(), pixels.clone());
                return Some(pixels);
            }
        }
        let _permit = self.permits.acquire().await.ok()?;
        // 排队期间可能已经有人取回了同一张。
        if let Some(hit) = self.cached(url) {
            return Some(hit);
        }
        let bytes = self
            .client
            .get(url)
            .header("referer", bili_api::defaults::WWW_BASE_URL)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .ok()?
            .bytes()
            .await
            .ok()?;
        // 解码与缩放是 CPU 活，写盘是阻塞 IO，都挪出 tokio 的工作线程。
        let disk = self.disk.clone();
        let key = url.to_owned();
        let pixels = tokio::task::spawn_blocking(move || {
            let pixels = decode(&bytes)?;
            if let Some(disk) = disk {
                disk.write(&key, &bytes);
            }
            Some(pixels)
        })
        .await
        .ok()??;
        self.lock().put(url.to_owned(), pixels.clone());
        Some(pixels)
    }

    /// 读本地图片（离线缓存条目目录里的 `cover.jpg`，#650）。只进内存缓存，
    /// 键是带 `file://` 前缀的路径；读盘与解码挪出 tokio 的工作线程。
    pub async fn load_local(&self, path: std::path::PathBuf) -> Option<Pixels> {
        let key = format!("file://{}", path.display());
        if let Some(hit) = self.cached(&key) {
            return Some(hit);
        }
        let pixels = tokio::task::spawn_blocking(move || decode(&std::fs::read(path).ok()?))
            .await
            .ok()??;
        self.lock().put(key, pixels.clone());
        Some(pixels)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Lru> {
        // 缓存里只有图，没有要维持一致性的状态；锁被毒化也照常用。
        self.cache.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn decode(bytes: &[u8]) -> Option<Pixels> {
    let img = image::load_from_memory(bytes).ok()?;
    let img = if img.width() > MAX_EDGE || img.height() > MAX_EDGE {
        img.thumbnail(MAX_EDGE, MAX_EDGE)
    } else {
        img
    };
    let rgba = img.into_rgba8();
    Some(SharedPixelBuffer::clone_from_slice(
        rgba.as_raw(),
        rgba.width(),
        rgba.height(),
    ))
}

/// 按条数淘汰的 LRU。条数很小（[`CAPACITY`]），线性挪位置足够，不为它引依赖。
#[derive(Debug, Default)]
struct Lru {
    map: HashMap<String, Pixels>,
    order: VecDeque<String>,
}

impl Lru {
    fn get(&mut self, key: &str) -> Option<Pixels> {
        let hit = self.map.get(key)?.clone();
        self.touch(key);
        Some(hit)
    }

    fn put(&mut self, key: String, value: Pixels) {
        if self.map.insert(key.clone(), value).is_some() {
            self.touch(&key);
            return;
        }
        self.order.push_back(key);
        while self.order.len() > CAPACITY {
            if let Some(old) = self.order.pop_front() {
                self.map.remove(&old);
            }
        }
    }

    fn touch(&mut self, key: &str) {
        if let Some(pos) = self.order.iter().position(|k| k == key)
            && let Some(k) = self.order.remove(pos)
        {
            self.order.push_back(k);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px() -> Pixels {
        SharedPixelBuffer::new(1, 1)
    }

    #[test]
    fn lru_evicts_the_least_recently_used() {
        let mut lru = Lru::default();
        for i in 0..CAPACITY {
            lru.put(format!("u{i}"), px());
        }
        assert!(lru.get("u0").is_some()); // u0 变成最新
        lru.put("new".to_owned(), px());
        assert!(lru.get("u0").is_some());
        assert!(lru.get("u1").is_none());
        assert_eq!(lru.map.len(), CAPACITY);
    }

    #[test]
    fn decode_shrinks_large_images() {
        let big = image::RgbaImage::new(1920, 1080);
        let mut buf = std::io::Cursor::new(Vec::new());
        assert!(big.write_to(&mut buf, image::ImageFormat::Png).is_ok());
        let out = decode(buf.get_ref());
        assert!(out.is_some_and(|p| p.width() == MAX_EDGE && p.height() == 360));
    }
}
