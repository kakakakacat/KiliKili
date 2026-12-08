//! 缓存的统计、清除与超限清理规则（#611）。
//!
//! 基线在 `v0.1.0:lib/utils/cache_manager.dart`（统计与清除）、
//! `cached_network_image_ce` 的 `DefaultCacheManager._cleanupOldFiles`（超限
//! 清理）和 `v0.1.0:lib/utils/extension/num_ext.dart` 的 `formatSize`（大小的写法）。
//! 目录遍历与删文件是 IO，在 `bili_store::cache_files`；这里只放规则。

/// 「最大缓存大小」的默认值：1 GiB（基线 `Pref.maxCacheSize` 的 `1 << 30`）。
pub const DEFAULT_MAX_CACHE_SIZE: u64 = 1 << 30;

/// 设置里存的「最大缓存大小」（`maxCacheSize`，字节，基线存 `num`）折成字节数。
///
/// 基线拿它 `toInt()` 后交给缓存管理器，`<= 0` 的含义是「一律清空」；
/// 负数、NaN 在这里都折成 0，走同一条分支。
#[must_use]
pub fn max_cache_bytes(stored: f64) -> u64 {
    if stored.is_nan() || stored <= 0.0 {
        return 0;
    }
    // f64 → u64 的 `as` 会饱和，超大值不会溢出。
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let bytes = stored.trunc() as u64;
    bytes
}

/// 「最大缓存大小」对话框的输入（单位 MB）折成要存的字节数。
///
/// 基线 `num.parse(valueStr) * 1024 * 1024`：输入框只放行数字与小数点、最多
/// 6 个字符，解析失败弹出错误、不存。返回 `None` 即解析失败。
#[must_use]
pub fn max_cache_size_from_mb(input: &str) -> Option<f64> {
    let value: f64 = input.trim().parse().ok()?;
    value.is_finite().then_some(value * 1024.0 * 1024.0)
}

/// 大小的写法：逐级除以 1024，单位 `B K M G T P`，保留两位小数。
///
/// 与基线 `formatSize` 一致：`0` 写作 `0.00B`，`1536` 写作 `1.50K`；两位小数
/// 恰好落在 .5 上时进位（基线 `toStringAsFixed` 的行为，Rust 的 `{:.2}` 是
/// 银行家舍入，`1152` 字节会差出 `1.12K` / `1.13K`）。
#[must_use]
pub fn format_size(bytes: f64) -> String {
    const UNITS: [&str; 6] = ["B", "K", "M", "G", "T", "P"];
    let mut value = bytes;
    let mut index = 0;
    while value >= 1024.0 {
        index += 1;
        value /= 1024.0;
        if index == UNITS.len() - 1 {
            break;
        }
    }
    format!("{}{}", to_fixed_2(value), UNITS[index])
}

/// 两位小数，恰好 .5 时远离零进位。
fn to_fixed_2(value: f64) -> String {
    let scaled = value * 100.0;
    // 只有乘 100 没丢精度、且正好落在 .5 上才算「恰好一半」。
    #[allow(clippy::float_cmp)]
    let tie = scaled.fract().abs() == 0.5 && scaled / 100.0 == value;
    if tie {
        let rounded = if value >= 0.0 {
            scaled.ceil()
        } else {
            scaled.floor()
        };
        return format!("{:.2}", rounded / 100.0);
    }
    format!("{value:.2}")
}

/// 一个缓存文件：大小与「最近使用」的先后（数值越小越旧，单位由宿主定）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheEntry<K> {
    pub key: K,
    pub size: u64,
    pub last_used: u64,
}

/// 超限清理要删哪些。
///
/// 基线 `_cleanupOldFiles`：
/// - 上限 `<= 0`：整个清空；
/// - 总量不超过上限：一个不删；
/// - 超了：从最旧的删起，删一个减一个，**减到严格小于上限的一半**为止。
///
/// 一口气删到一半而不是刚好压线，是为了不必每写一个文件就清一次。
/// 返回要删的与删完剩下的总字节数。
#[must_use]
pub fn plan_eviction<K>(mut entries: Vec<CacheEntry<K>>, limit: u64) -> (Vec<CacheEntry<K>>, u64) {
    let mut total: u64 = entries.iter().map(|e| e.size).sum();
    if limit == 0 {
        return (entries, 0);
    }
    if total <= limit {
        return (Vec::new(), total);
    }
    let half = limit / 2;
    entries.sort_by_key(|e| e.last_used);
    let mut evict = Vec::new();
    for e in entries {
        total = total.saturating_sub(e.size);
        evict.push(e);
        if total < half {
            break;
        }
    }
    (evict, total)
}

/// 「清除缓存」与「缓存大小」覆盖哪些目录。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheScope {
    /// 只算图片缓存目录。
    ImagesOnly,
    /// 整个临时目录（图片缓存也在里面，单独清）。
    TempDir,
}

/// 基线 `loadApplicationCache` / `clearLibraryCache`：桌面端只管图片缓存
/// （桌面的临时目录是系统共用的，不能整个算进来、更不能清）；移动端的临时目录
/// 是应用私有的，整个算、整个清。
#[must_use]
pub const fn cache_scope(is_desktop: bool) -> CacheScope {
    if is_desktop {
        CacheScope::ImagesOnly
    } else {
        CacheScope::TempDir
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(key: &'static str, size: u64, last_used: u64) -> CacheEntry<&'static str> {
        CacheEntry {
            key,
            size,
            last_used,
        }
    }

    #[test]
    fn format_size_matches_baseline() {
        assert_eq!(format_size(0.0), "0.00B");
        assert_eq!(format_size(1023.0), "1023.00B");
        assert_eq!(format_size(1024.0), "1.00K");
        assert_eq!(format_size(1536.0), "1.50K");
        assert_eq!(format_size(1152.0), "1.13K");
        assert_eq!(format_size(1_073_741_824.0), "1.00G");
        // 到 P 为止不再往上进。
        assert_eq!(format_size(1024f64.powi(6)), "1024.00P");
    }

    #[test]
    fn stored_max_size() {
        assert_eq!(max_cache_bytes(1_073_741_824.0), DEFAULT_MAX_CACHE_SIZE);
        assert_eq!(max_cache_bytes(-1.0), 0);
        assert_eq!(max_cache_bytes(f64::NAN), 0);
        assert_eq!(max_cache_bytes(10.9), 10);
    }

    #[test]
    fn dialog_input_is_megabytes() {
        assert_eq!(max_cache_size_from_mb("1"), Some(1_048_576.0));
        assert_eq!(max_cache_size_from_mb("0.5"), Some(524_288.0));
        assert_eq!(max_cache_size_from_mb(""), None);
        assert_eq!(max_cache_size_from_mb("abc"), None);
    }

    #[test]
    fn nothing_is_evicted_under_the_limit() {
        let (evict, total) = plan_eviction(vec![e("a", 40, 1), e("b", 60, 2)], 100);
        assert!(evict.is_empty());
        assert_eq!(total, 100);
    }

    #[test]
    fn evicts_oldest_until_strictly_below_half() {
        let entries = vec![
            e("new", 30, 4),
            e("oldest", 30, 1),
            e("old", 30, 2),
            e("mid", 30, 3),
        ];
        // 120 > 100：删 oldest → 90，删 old → 60，删 mid → 30 < 50 停。
        let (evict, total) = plan_eviction(entries, 100);
        let keys: Vec<_> = evict.iter().map(|e| e.key).collect();
        assert_eq!(keys, ["oldest", "old", "mid"]);
        assert_eq!(total, 30);
    }

    #[test]
    fn zero_limit_empties_everything() {
        let (evict, total) = plan_eviction(vec![e("a", 1, 1), e("b", 2, 2)], 0);
        assert_eq!(evict.len(), 2);
        assert_eq!(total, 0);
    }

    #[test]
    fn desktop_only_counts_images() {
        assert_eq!(cache_scope(true), CacheScope::ImagesOnly);
        assert_eq!(cache_scope(false), CacheScope::TempDir);
    }
}
