//! 列表卡片上的计数与时长怎么写成字（#335）。
//!
//! 移植自基线 `NumUtils.numFormat` 与 `DurationUtils.formatDuration`。
//! 「几位开始用万、保留几位小数、整数时去掉 `.0`」是阈值与舍入规则，换宿主
//! 不该重写一遍（AGENTS.md §2），所以放这里；Slint 首页直接用。
//!
//! Flutter 那边仍用 Dart 的两份：它们被几十处界面调用，随页面迁到 Slint 时
//! 一起删，不为了这两个函数单独改一轮 Dart。
//!
//! 「万」「亿」两个字随结果一起返回，而不是拆成「数值 + 单位枚举」交给宿主拼：
//! 本项目只有中文界面，拆开只会让每个宿主多写一遍拼接，换不来什么。

/// 计数：`< 1 万` 原样，`≥ 1 万` 写成「x.x万」，`≥ 1 亿` 写成「x.x亿」，
/// 保留一位小数，整数时不带 `.0`。
///
/// 与基线一致的细节：
/// - 舍入是 `(x * 10).round() / 10`（Dart `toPrecision(1)`），**四舍五入，
///   远离零**——`99999` 是「10万」，不是「9.9万」。
/// - 阈值看的是原始值，所以 `99_999_999` 是「10000万」而不是「1亿」。基线就是
///   这样显示的，这里不替它「修」。
#[must_use]
pub fn count(n: i64) -> String {
    const YI: i64 = 100_000_000;
    const WAN: i64 = 10_000;
    if n >= YI {
        scaled(n, YI, "亿")
    } else if n >= WAN {
        scaled(n, WAN, "万")
    } else {
        n.to_string()
    }
}

fn scaled(n: i64, unit: i64, label: &str) -> String {
    #[allow(clippy::cast_precision_loss)] // 计数远小于 2^53
    let tenths = (n as f64 / unit as f64 * 10.0).round();
    #[allow(clippy::cast_possible_truncation)] // 上一行已经取整，且量级很小
    let tenths = tenths as i64;
    if tenths % 10 == 0 {
        format!("{}{label}", tenths / 10)
    } else {
        format!("{}.{}{label}", tenths / 10, tenths % 10)
    }
}

/// 时长：`mm:ss`，满一小时写成 `hh:mm:ss`，各段补零到两位；`0` 秒是 `00:00`。
///
/// 只收整数秒：列表接口给的都是整数。基线还有一条浮点分支（秒数带三位小数），
/// 那是播放器进度条用的，不在这里。负数按 0 处理——基线没有这个分支，
/// 但负的时长只可能是脏数据，写成「-1:-1」没有意义。
#[must_use]
pub fn duration(seconds: i64) -> String {
    let s = seconds.max(0);
    let (h, m, s) = (s / 3600, s % 3600 / 60, s % 60);
    if h == 0 {
        format!("{m:02}:{s:02}")
    } else {
        format!("{h:02}:{m:02}:{s:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_below_ten_thousand_are_verbatim() {
        assert_eq!(count(0), "0");
        assert_eq!(count(9_999), "9999");
    }

    #[test]
    fn counts_use_wan_and_yi_with_one_decimal() {
        assert_eq!(count(10_000), "1万");
        assert_eq!(count(12_345), "1.2万");
        assert_eq!(count(12_500), "1.3万"); // 四舍五入，与 Dart round() 一致
        assert_eq!(count(99_999), "10万");
        assert_eq!(count(1_234_567), "123.5万");
        assert_eq!(count(100_000_000), "1亿");
        assert_eq!(count(150_000_000), "1.5亿");
    }

    #[test]
    fn the_threshold_looks_at_the_raw_value_like_the_baseline() {
        assert_eq!(count(99_999_999), "10000万");
    }

    #[test]
    fn durations_pad_to_two_digits() {
        assert_eq!(duration(0), "00:00");
        assert_eq!(duration(5), "00:05");
        assert_eq!(duration(65), "01:05");
        assert_eq!(duration(3_599), "59:59");
        assert_eq!(duration(3_600), "01:00:00");
        assert_eq!(duration(36_061), "10:01:01");
    }

    #[test]
    fn negative_durations_are_zero() {
        assert_eq!(duration(-1), "00:00");
    }
}
