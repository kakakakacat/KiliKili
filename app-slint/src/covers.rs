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
//! - **按显示尺寸请求小图**。图床支持 `@{w}w_{h}h` 让服务端缩放，但缩略图规则
//!   （`bili_core::image_url::thumbnail`）照基线只插质量参数，先与基线保持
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

// 动图的后台缓存只留文件和静态缩略图。限制原尺寸，避免 Slint 对可见动图
// 合成整幅画布时分配与显示尺寸无关的大缓冲区（#715）。
const MAX_ANIMATION_BYTES: usize = 2 * 1024 * 1024;
const ANIMATION_CACHE_BYTES: usize = 16 * 1024 * 1024;
const MAX_ANIMATION_PIXELS: u64 = 1024 * 1024;

/// 解码好的一张图。
pub type Pixels = SharedPixelBuffer<Rgba8Pixel>;

#[derive(Clone, Debug)]
struct Cover {
    pixels: Pixels,
    animation: Option<Arc<[u8]>>,
}

impl Cover {
    fn animation_bytes(&self) -> usize {
        self.animation.as_ref().map_or(0, |bytes| bytes.len())
    }
}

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
        self.lock().get(url).map(|cover| cover.pixels)
    }

    /// 未命中表示需要在可见时重取，命中但无动图表示继续显示静帧。
    pub fn cached_animation(&self, url: &str) -> Option<Option<Arc<[u8]>>> {
        self.lock().get(url).map(|cover| cover.animation)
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
            let hit =
                tokio::task::spawn_blocking(move || disk.read(&key).and_then(|b| decode(&key, &b)))
                    .await
                    .ok()
                    .flatten();
            if let Some(cover) = hit {
                self.lock().put(url.to_owned(), cover.clone());
                return Some(cover.pixels);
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
        let cover = tokio::task::spawn_blocking(move || {
            let cover = decode(&key, &bytes)?;
            if let Some(disk) = disk {
                disk.write(&key, &bytes);
            }
            Some(cover)
        })
        .await
        .ok()??;
        self.lock().put(url.to_owned(), cover.clone());
        Some(cover.pixels)
    }

    /// 取原始字节，不解码、不进内存缓存（#799 看大图与保存原图）：先查磁盘，
    /// 没有再下载并写盘。原图动辄几 MB，按 [`MAX_EDGE`] 缩过的内存缓存装不下
    /// 它，解码多大由调用方定。下载同样占 [`CONCURRENCY`] 的名额。
    pub async fn fetch_bytes(&self, url: &str) -> Option<Vec<u8>> {
        if let Some(disk) = self.disk.clone() {
            let key = url.to_owned();
            let hit = tokio::task::spawn_blocking(move || disk.read(&key))
                .await
                .ok()
                .flatten();
            if let Some(bytes) = hit {
                return Some(bytes);
            }
        }
        let _permit = self.permits.acquire().await.ok()?;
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
            .ok()?
            .to_vec();
        if let Some(disk) = self.disk.clone() {
            let key = url.to_owned();
            let copy = bytes.clone();
            let _ = tokio::task::spawn_blocking(move || disk.write(&key, &copy)).await;
        }
        Some(bytes)
    }

    /// 取一张大图里的一块（分 P 用视频快照雪碧图补封面，#898）。原图先按原
    /// 尺寸解开再裁，裁完才缩到 [`MAX_EDGE`]，不然雪碧图整张缩过一格就糊了。
    /// 原图字节走磁盘缓存（[`Self::fetch_bytes`]）；裁出的结果不进这里的
    /// 内存缓存（调用方事先不知道框，查不到），由调用方自己留。`pick` 拿原图
    /// 宽高算框，算不出返回 `None`。
    pub async fn load_crop(
        &self,
        url: &str,
        pick: impl FnOnce(u32, u32) -> Option<(u32, u32, u32, u32)> + Send + 'static,
    ) -> Option<Pixels> {
        let bytes = self.fetch_bytes(url).await?;
        tokio::task::spawn_blocking(move || {
            let img = image::load_from_memory(&bytes).ok()?;
            let (x, y, w, h) = pick(img.width(), img.height())?;
            let w = w.min(img.width().saturating_sub(x));
            let h = h.min(img.height().saturating_sub(y));
            if w == 0 || h == 0 {
                return None;
            }
            let img = img.crop_imm(x, y, w, h);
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
        })
        .await
        .ok()?
    }

    /// 读本地图片（离线缓存条目目录里的 `cover.jpg`，#650）。只进内存缓存，
    /// 键是带 `file://` 前缀的路径；读盘与解码挪出 tokio 的工作线程。
    pub async fn load_local(&self, path: std::path::PathBuf) -> Option<Pixels> {
        let key = format!("file://{}", path.display());
        if let Some(hit) = self.cached(&key) {
            return Some(hit);
        }
        let cover = tokio::task::spawn_blocking(move || decode("", &std::fs::read(path).ok()?))
            .await
            .ok()??;
        self.lock().put(key, cover.clone());
        Some(cover.pixels)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Lru> {
        // 缓存里只有图，没有要维持一致性的状态；锁被毒化也照常用。
        self.cache.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn decode(url: &str, bytes: &[u8]) -> Option<Cover> {
    let img = image::load_from_memory(bytes).ok()?;
    let animation = (bytes.len() <= MAX_ANIMATION_BYTES
        && u64::from(img.width()) * u64::from(img.height()) <= MAX_ANIMATION_PIXELS
        && bili_core::image_url::may_animate(url)
        && animation_format(bytes))
    .then(|| Arc::from(bytes));
    let img = if img.width() > MAX_EDGE || img.height() > MAX_EDGE {
        img.thumbnail(MAX_EDGE, MAX_EDGE)
    } else {
        img
    };
    let rgba = img.into_rgba8();
    Some(Cover {
        pixels: SharedPixelBuffer::clone_from_slice(rgba.as_raw(), rgba.width(), rgba.height()),
        animation,
    })
}

fn animation_format(bytes: &[u8]) -> bool {
    bytes.starts_with(b"GIF87a")
        || bytes.starts_with(b"GIF89a")
        || bytes.starts_with(b"RIFF")
            && bytes.get(8..16) == Some(b"WEBPVP8X")
            && bytes.get(20).is_some_and(|flags| flags & 2 != 0)
}

/// 按条数淘汰的 LRU。条数很小（[`CAPACITY`]），线性挪位置足够，不为它引依赖。
#[derive(Debug, Default)]
struct Lru {
    map: HashMap<String, Cover>,
    order: VecDeque<String>,
    animation_bytes: usize,
}

impl Lru {
    fn get(&mut self, key: &str) -> Option<Cover> {
        let hit = self.map.get(key)?.clone();
        self.touch(key);
        Some(hit)
    }

    fn put(&mut self, key: String, value: Cover) {
        self.animation_bytes += value.animation_bytes();
        if let Some(old) = self.map.insert(key.clone(), value) {
            self.animation_bytes -= old.animation_bytes();
            self.touch(&key);
        } else {
            self.order.push_back(key);
        }
        while self.order.len() > CAPACITY || self.animation_bytes > ANIMATION_CACHE_BYTES {
            let Some(old) = self.order.pop_front() else {
                break;
            };
            if let Some(cover) = self.map.remove(&old) {
                self.animation_bytes -= cover.animation_bytes();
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

    fn px() -> Cover {
        Cover {
            pixels: SharedPixelBuffer::new(1, 1),
            animation: None,
        }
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
    fn animation_budget_counts_replacements_and_evictions() {
        let mut lru = Lru::default();
        let animation = Arc::from(vec![0u8; MAX_ANIMATION_BYTES]);
        let cover = Cover {
            animation: Some(animation),
            ..px()
        };
        let count = ANIMATION_CACHE_BYTES / MAX_ANIMATION_BYTES;
        for i in 0..=count {
            lru.put(i.to_string(), cover.clone());
        }
        assert_eq!(lru.animation_bytes, ANIMATION_CACHE_BYTES);
        assert!(lru.get("0").is_none());
        lru.put("1".into(), px());
        assert_eq!(
            lru.animation_bytes,
            ANIMATION_CACHE_BYTES - MAX_ANIMATION_BYTES
        );
    }

    #[test]
    fn decode_shrinks_large_images() {
        let big = image::RgbaImage::new(1920, 1080);
        let mut buf = std::io::Cursor::new(Vec::new());
        assert!(big.write_to(&mut buf, image::ImageFormat::Png).is_ok());
        let out = decode("", buf.get_ref());
        assert!(out.is_some_and(|p| p.pixels.width() == MAX_EDGE && p.pixels.height() == 360));
    }
}
