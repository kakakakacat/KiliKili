//! CDN 测速的规则（#611）。
//!
//! 基线在 `v0.1.0:lib/pages/setting/widgets/select_dialog.dart` 的 `CdnSelectDialog`：
//! 取一条固定样片的 1080P 视频流，按下拉框顺序对每个 CDN 用
//! [`crate::cdn::pick_cdn_url`] 拼出地址，逐个限时下载，按「已下载字节 / 用时」
//! 给出速度。下载本身（字节收发）在 `bili_api::cdn_speed`，这里只放**判定**：
//! 何时停、速度怎么算、怎么写、失败怎么说。
//!
//! 换宿主时这些一个字都不会变，所以不留在设置页里。

use std::time::Duration;

use crate::cdn::{CDN_SERVICES, CdnService, pick_cdn_url};

/// 样片：基线写死的那条稿件与分 P。
pub const SAMPLE_BVID: &str = "BV1fK4y1t7hj";
/// 样片的 cid。
pub const SAMPLE_CID: i64 = 196_018_899;
/// 取样片时要的清晰度：基线 `VideoQuality.high1080.code`。
pub const SAMPLE_QN: i64 = 80;

/// 下够这么多就停（基线 `maxSize = 8 * 1024 * 1024`）。
pub const MAX_BYTES: u64 = 8 * 1024 * 1024;

/// 单个 CDN 的时限，也是连接 / 读取超时（基线三处都是 15 秒）。
pub const TIME_LIMIT: Duration = Duration::from_secs(15);

/// 每收到一段数据后的判定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    /// 接着下。
    Continue,
    /// 停下，按已下载的量出速度。
    Done,
    /// 到时限一个字节都没收到：算超时失败。
    TimedOut,
}

/// 基线 `onReceiveProgress` 里的两条分支：先看时限，再看下够了没有。
///
/// 超时的判定是「严格大于」15 秒，下够是「大于等于」8 MiB，与基线一致。
#[must_use]
pub fn progress(downloaded: u64, elapsed: Duration) -> Progress {
    if elapsed > TIME_LIMIT {
        if downloaded > 0 {
            Progress::Done
        } else {
            Progress::TimedOut
        }
    } else if downloaded >= MAX_BYTES {
        Progress::Done
    } else {
        Progress::Continue
    }
}

/// 每个 CDN 要测的地址，按下拉框顺序：`(标识, 地址)`。
///
/// 基线对每个 `CDNService` 调 `VideoUtils.getCdnUrl(playUrls, defaultCDNService: item)`，
/// 那里 `isAudio` 恒为假，于是「音频不换 CDN」开关对测速不起作用——这里干脆
/// 不收那个参数。
#[must_use]
pub fn targets(play_urls: &[String]) -> Vec<(&'static str, String)> {
    CDN_SERVICES
        .iter()
        .map(|(key, _, _)| {
            (
                *key,
                pick_cdn_url(play_urls, CdnService::from_key(key), false, false),
            )
        })
        .collect()
}

/// 速度的写法：`字节 / 微秒` 即 MB/s（十进制兆），三位有效数字，后缀 `MB/s`。
///
/// 基线是 `(downloaded / duration).toStringAsPrecision(3)`，见 [`to_precision`]。
/// 用时为 0（理论上不会出现）时按 1 微秒算，免得写出 `Infinity`。
#[must_use]
pub fn format_speed(downloaded: u64, elapsed: Duration) -> String {
    let micros = elapsed.as_micros().max(1);
    #[allow(clippy::cast_precision_loss)]
    let speed = downloaded as f64 / micros as f64;
    format!("{}MB/s", to_precision(speed, 3))
}

/// 基线 `num.toStringAsPrecision` 的写法：`precision` 位有效数字；指数小于 -6
/// 或不小于 `precision` 时写成 `1.23e+3` 这样的科学计数法。
#[must_use]
pub fn to_precision(value: f64, precision: usize) -> String {
    let precision = precision.max(1);
    if !value.is_finite() {
        return if value.is_nan() {
            "NaN".to_owned()
        } else if value > 0.0 {
            "Infinity".to_owned()
        } else {
            "-Infinity".to_owned()
        };
    }
    // 先按有效数字舍入，再看指数——舍入可能进位（9.995 → 1.00e+1）。
    let sci = format!("{:.*e}", precision - 1, value);
    let Some((mantissa, exp)) = sci.split_once('e') else {
        return sci;
    };
    let exp: i32 = exp.parse().unwrap_or(0);
    let p = i32::try_from(precision).unwrap_or(i32::MAX);
    if exp < -6 || exp >= p {
        let sign = if exp < 0 { '-' } else { '+' };
        return format!("{mantissa}e{sign}{}", exp.unsigned_abs());
    }
    let decimals = usize::try_from(p - 1 - exp).unwrap_or(0);
    format!("{value:.decimals$}")
}

/// 一个 CDN 测失败的原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// 服务器回了非 2xx。
    Status(u16),
    /// 时限内一个字节也没收到。
    TimedOut,
    /// 其他错误（连不上、地址拼不出等），带原始描述。
    Other(String),
}

impl Failure {
    /// 那一行要显示的字。
    ///
    /// 基线：4xx 说「此视频可能无法替换为该CDN」（换 host 后签名对不上，多是
    /// 403/404），其余照搬错误描述，描述为空时说「测速失败」。基线超时抛的是
    /// `TimeoutException('测速超时')`，`toString()` 写作 `TimeoutException: 测速超时`；
    /// 这里只留后半句，前缀是异常的类名，对用户没有意义。
    #[must_use]
    pub fn message(&self) -> String {
        let text = match self {
            Self::Status(code) if (400..500).contains(code) => {
                return "此视频可能无法替换为该CDN".to_owned();
            }
            Self::Status(code) => format!("HTTP {code}"),
            Self::TimedOut => "测速超时".to_owned(),
            Self::Other(detail) => detail.trim().to_owned(),
        };
        if text.is_empty() {
            "测速失败".to_owned()
        } else {
            text
        }
    }
}

/// 一个 CDN 的结果：成功是速度那一行字，失败是 [`Failure`]。
pub type Outcome = Result<String, Failure>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stops_once_enough_bytes_arrive() {
        let t = Duration::from_secs(3);
        assert_eq!(progress(MAX_BYTES - 1, t), Progress::Continue);
        assert_eq!(progress(MAX_BYTES, t), Progress::Done);
    }

    #[test]
    fn time_limit_is_strictly_greater_than_fifteen_seconds() {
        assert_eq!(progress(1, TIME_LIMIT), Progress::Continue);
        let over = TIME_LIMIT + Duration::from_micros(1);
        assert_eq!(progress(1, over), Progress::Done);
        assert_eq!(progress(0, over), Progress::TimedOut);
    }

    #[test]
    fn speed_is_bytes_per_microsecond_with_three_significant_digits() {
        // 8 MiB / 2 秒 = 4.194304 MB/s
        assert_eq!(format_speed(MAX_BYTES, Duration::from_secs(2)), "4.19MB/s");
        assert_eq!(format_speed(1_000, Duration::from_secs(1)), "0.00100MB/s");
        assert_eq!(format_speed(12_345_678, Duration::from_secs(1)), "12.3MB/s");
        assert_eq!(format_speed(0, Duration::ZERO), "0.00MB/s");
    }

    #[test]
    fn to_precision_matches_baseline() {
        assert_eq!(to_precision(123.456, 3), "123");
        assert_eq!(to_precision(1234.5, 3), "1.23e+3");
        assert_eq!(to_precision(9.996, 3), "10.0");
        assert_eq!(to_precision(999.6, 3), "1.00e+3");
        assert_eq!(to_precision(0.000_001_234, 3), "0.00000123");
        assert_eq!(to_precision(0.000_000_123_4, 3), "1.23e-7");
        assert_eq!(to_precision(0.0, 3), "0.00");
    }

    #[test]
    fn targets_follow_the_dropdown_order() {
        let urls = vec![
            "https://upos-sz-mirrorcos.bilivideo.com/upgcxcode/1/2/a.m4s?x=1".to_owned(),
            "https://upos-sz-mirrorhw.bilivideo.com/upgcxcode/1/2/a.m4s?x=1".to_owned(),
        ];
        let t = targets(&urls);
        assert_eq!(t.len(), CDN_SERVICES.len());
        assert_eq!(t[0], ("baseUrl", urls[0].clone()));
        assert_eq!(t[1], ("backupUrl", urls[0].clone()));
        assert_eq!(t[2].0, "ali");
        assert!(
            t[2].1
                .starts_with("https://upos-sz-mirrorali.bilivideo.com/")
        );
    }

    #[test]
    fn failure_messages() {
        assert_eq!(Failure::Status(403).message(), "此视频可能无法替换为该CDN");
        assert_eq!(Failure::Status(503).message(), "HTTP 503");
        assert_eq!(Failure::TimedOut.message(), "测速超时");
        assert_eq!(Failure::Other("  ".into()).message(), "测速失败");
        assert_eq!(Failure::Other("连接被拒绝".into()).message(), "连接被拒绝");
    }
}
