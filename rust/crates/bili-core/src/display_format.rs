//! 列表卡片上的计数与时长怎么写成字（#335）。
//!
//! 移植自基线 `NumUtils.numFormat`、`DurationUtils.formatDuration` 与
//! `DateFormatUtils.dateFormat`。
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

/// 千分位：`1234567` 是 `1,234,567`，不满 1000 原样（基线
/// `NumUtils.formatPositiveDecimal`，只给非负数用）。
#[must_use]
pub fn grouped(n: i64) -> String {
    let digits = n.to_string();
    if n < 1000 {
        return digits;
    }
    let head = match digits.len() % 3 {
        0 => 3,
        r => r,
    };
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    out.push_str(&digits[..head]);
    for chunk in digits.as_bytes()[head..].chunks(3) {
        out.push(',');
        out.extend(chunk.iter().map(|&b| char::from(b)));
    }
    out
}

/// 一段时长的中文写法：`N年N月N天N小时N分钟`，为 0 的段不写，不满一分钟是
/// 空串（基线 `DurationUtils.formatTimeDuration`：一年按 365 天、一月按 30 天）。
#[must_use]
pub fn time_span_minutes(minutes: i64) -> String {
    let m = minutes.max(0);
    let days = m / 1440;
    let left = days % 365;
    let parts = [
        (days / 365, "年"),
        (left / 30, "月"),
        (left % 30, "天"),
        (m / 60 % 24, "小时"),
        (m % 60, "分钟"),
    ];
    parts
        .iter()
        .filter(|(v, _)| *v > 0)
        .map(|(v, unit)| format!("{v}{unit}"))
        .collect()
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

/// 带毫秒的时间点：`mm:ss.sss`，满一小时写成 `hh:mm:ss.sss`；`0` 是 `00:00`。
///
/// 就是上面 [`duration`] 文档里提到的基线浮点分支（`DurationUtils.formatDuration`
/// 收到 `ms / 1000` 时走它），空降助手的片段列表用它显示起止。秒的部分是
/// `toStringAsFixed(3).padLeft(6, '0')`，所以整秒也写成 `05.000`；只有恰好
/// 为 0 时走基线最前面的 `00:00` 特判。负数按 0 处理。
#[must_use]
pub fn timestamp_ms(ms: i64) -> String {
    let ms = ms.max(0);
    if ms == 0 {
        return "00:00".to_owned();
    }
    let (h, m) = (ms / 3_600_000, ms % 3_600_000 / 60_000);
    let rest = ms % 60_000;
    let secs = format!("{:02}.{:03}", rest / 1000, rest % 1000);
    if h == 0 {
        format!("{m:02}:{secs}")
    } else {
        format!("{h:02}:{m:02}:{secs}")
    }
}

/// 发布时间：「刚刚 / N分钟前 / N小时前 / 昨天 HH:mm / N天前 / MM-dd /
/// yyyy-MM-dd」。基线 `DateFormatUtils.dateFormat`（不带自定义格式的那种用法）。
///
/// `time` 与 `now` 是 Unix 秒；`utc_offset_secs` 是本地时区相对 UTC 的偏移，
/// 由宿主给——「昨天」「今年」按本地日历算，而取时区是平台的事。
/// `time == 0` 是接口的「没有」，返回空串。
///
/// 与基线一致的细节：
/// - 前三档按**时间差**（截断到整分钟/整小时），之后按**日历日**之差；
///   所以 23 小时前写「23小时前」而不是「昨天」，而 26 小时前、跨了两个
///   午夜时是「2天前」。
/// - 未来的时间（时钟偏差）落在「刚刚」。
#[must_use]
pub fn relative_date(time: i64, now: i64, utc_offset_secs: i64) -> String {
    relative_date_styled(time, now, utc_offset_secs, false)
}

/// 同 [`relative_date`]，但超过三天后的日期不补零、年份只留两位：
/// `M-d` / `yy-M-d`。首页推荐卡片用这一种（基线 `VideoCardV` 传给
/// `dateFormat` 的 `short` / `long`）。
#[must_use]
pub fn relative_date_compact(time: i64, now: i64, utc_offset_secs: i64) -> String {
    relative_date_styled(time, now, utc_offset_secs, true)
}

/// 同 [`relative_date`]，但不是今年的写完整日期时间 `yyyy-MM-dd HH:mm`（基线
/// `dateFormat(…, long: longFormatD)`，音频页的发布时间用，#653）。
#[must_use]
pub fn relative_date_long(time: i64, now: i64, utc_offset_secs: i64) -> String {
    let text = relative_date(time, now, utc_offset_secs);
    // 只有「不是今年」那一档带四位年份（`yyyy-MM-dd`，第 5 个字符是 `-`），
    // 换成带时分的完整写法；其余几档原样。
    if text.len() == 10 && text.as_bytes().get(4) == Some(&b'-') {
        full_date(time, utc_offset_secs)
    } else {
        text
    }
}

fn relative_date_styled(time: i64, now: i64, utc_offset_secs: i64, compact: bool) -> String {
    if time == 0 {
        return String::new();
    }
    let diff = now - time;
    if diff < 60 {
        return "刚刚".to_owned();
    }
    if diff < 3600 {
        return format!("{}分钟前", diff / 60);
    }
    if diff < 86_400 {
        return format!("{}小时前", diff / 3600);
    }
    let local = time + utc_offset_secs;
    let local_now = now + utc_offset_secs;
    let (day, today) = (local.div_euclid(86_400), local_now.div_euclid(86_400));
    let day_diff = today - day;
    if day_diff == 1 {
        let secs = local.rem_euclid(86_400);
        return format!("昨天 {:02}:{:02}", secs / 3600, secs % 3600 / 60);
    }
    if day_diff < 4 {
        return format!("{day_diff}天前");
    }
    let (y, m, d) = civil_from_days(day);
    let (now_y, _, _) = civil_from_days(today);
    match (y == now_y, compact) {
        (true, false) => format!("{m:02}-{d:02}"),
        (false, false) => format!("{y}-{m:02}-{d:02}"),
        (true, true) => format!("{m}-{d}"),
        (false, true) => format!("{:02}-{m}-{d}", y.rem_euclid(100)),
    }
}

/// 完整日期时间 `yyyy-MM-dd HH:mm`（本地时区），详情页的发布时间用。基线
/// `DateFormatUtils.format`（默认的 `longFormatD`）。`time == 0` 是接口的
/// 「没有」，返回空串，与基线一致。
#[must_use]
pub fn full_date(time: i64, utc_offset_secs: i64) -> String {
    if time == 0 {
        return String::new();
    }
    let local = time + utc_offset_secs;
    let (y, m, d) = civil_from_days(local.div_euclid(86_400));
    let secs = local.rem_euclid(86_400);
    format!(
        "{y}-{m:02}-{d:02} {:02}:{:02}",
        secs / 3600,
        secs % 3600 / 60
    )
}

/// 带秒的完整日期时间 `yyyy-MM-dd HH:mm:ss`（本地时区），黑名单的「添加时间」
/// 用（#431）。基线 `DateFormatUtils.format(…, format: longFormatDs)`。
/// `time == 0` 是接口的「没有」，返回空串，同 [`full_date`]。
#[must_use]
pub fn full_date_seconds(time: i64, utc_offset_secs: i64) -> String {
    if time == 0 {
        return String::new();
    }
    let secs = (time + utc_offset_secs).rem_euclid(60);
    format!("{}:{secs:02}", full_date(time, utc_offset_secs))
}

/// 两位年份的日期时间 `yy-MM-dd HH:mm`（本地时区），赛事卡的开赛时间用
/// （#656）。基线 `DateFormatUtils.format(…, format: DateFormat('yy-MM-dd HH:mm'))`。
/// `time == 0` 是接口的「没有」，返回空串，同 [`full_date`]。
#[must_use]
pub fn short_year_date_time(time: i64, utc_offset_secs: i64) -> String {
    if time == 0 {
        return String::new();
    }
    let local = time + utc_offset_secs;
    let (y, m, d) = civil_from_days(local.div_euclid(86_400));
    let secs = local.rem_euclid(86_400);
    format!(
        "{:02}-{m:02}-{d:02} {:02}:{:02}",
        y.rem_euclid(100),
        secs / 3600,
        secs % 3600 / 60
    )
}

/// 月-日 `MM-dd`（本地时区），音乐页热度曲线的横轴用（#655）。基线
/// `DateFormatUtils.shortFormat`（`DateFormat('MM-dd')`），喂的是秒级时间戳
/// （`date * 1000` 当毫秒）。不对 0 特判：曲线上的点不会是 0，基线也不判。
#[must_use]
pub fn month_day(time: i64, utc_offset_secs: i64) -> String {
    let (_, m, d) = civil_from_days((time + utc_offset_secs).div_euclid(86_400));
    format!("{m:02}-{d:02}")
}

/// 观看记录卡片上的观看时间（本地时区）。基线 `DateFormatUtils.chatFormat`
/// 的 `isHistory: true` 分支：当天「今天 HH:mm」、前一天「昨天 HH:mm」，
/// 今年内 `MM-dd HH:mm`，更早 `yyyy-MM-dd HH:mm`。按**日历日**判，未来的
/// 时间（时钟偏差）不算今天。`time == 0` 是接口的「没有」，返回空串。
#[must_use]
pub fn history_date(time: i64, now: i64, utc_offset_secs: i64) -> String {
    if time == 0 {
        return String::new();
    }
    let local = time + utc_offset_secs;
    let (day, today) = (
        local.div_euclid(86_400),
        (now + utc_offset_secs).div_euclid(86_400),
    );
    let secs = local.rem_euclid(86_400);
    let hm = format!("{:02}:{:02}", secs / 3600, secs % 3600 / 60);
    if day == today {
        return format!("今天 {hm}");
    }
    if day == today - 1 {
        return format!("昨天 {hm}");
    }
    let (y, m, d) = civil_from_days(day);
    let (now_y, _, _) = civil_from_days(today);
    if y == now_y {
        format!("{m:02}-{d:02} {hm}")
    } else {
        format!("{y}-{m:02}-{d:02} {hm}")
    }
}

/// 私信详情里每条消息上方的时间（本地时区）。基线 `DateFormatUtils.chatFormat`
/// 的默认分支：当天 `HH:mm`、前一天「昨天 HH:mm」，其余 `yyyy-MM-dd HH:mm`
/// （不分今年与否）。按**日历日**判，同 [`history_date`]。`time == 0` 返回空串。
#[must_use]
pub fn chat_date(time: i64, now: i64, utc_offset_secs: i64) -> String {
    if time == 0 {
        return String::new();
    }
    let local = time + utc_offset_secs;
    let (day, today) = (
        local.div_euclid(86_400),
        (now + utc_offset_secs).div_euclid(86_400),
    );
    let secs = local.rem_euclid(86_400);
    let hm = format!("{:02}:{:02}", secs / 3600, secs % 3600 / 60);
    if day == today {
        return hm;
    }
    if day == today - 1 {
        return format!("昨天 {hm}");
    }
    let (y, m, d) = civil_from_days(day);
    format!("{y}-{m:02}-{d:02} {hm}")
}

/// 视频简介的纯文本：普通文本原样，`@用户` 片段前面补 `@`，其余类型丢掉。
/// 基线 `UgcIntroPanel.buildDesc`（`type` 1 / 2）。链接高亮与点击跳转是
/// 界面的事，这里只管拼出哪些字。
#[must_use]
pub fn video_desc(segments: &[bili_domain::video::DescSegment]) -> String {
    let mut out = String::new();
    for seg in segments {
        let text = seg.raw_text.as_deref().unwrap_or_default();
        match seg.r#type {
            Some(1) => out.push_str(text),
            Some(2) => {
                out.push('@');
                out.push_str(text);
            }
            _ => {}
        }
    }
    out
}

/// 1970-01-01 起的天数 → 公历年月日。Howard Hinnant 的 `civil_from_days`，
/// 为一个函数不值得引入日期库。
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2026-11-28 12:00:00 +08:00
    const NOW: i64 = 1_795_838_400;
    const CST: i64 = 8 * 3600;

    #[test]
    fn full_date_is_local_minutes() {
        assert_eq!(full_date(0, CST), "");
        assert_eq!(full_date(NOW, CST), "2026-11-28 12:00");
        assert_eq!(full_date(NOW - 12 * 3600 - 1, CST), "2026-11-27 23:59");
    }

    #[test]
    fn short_year_date_time_keeps_two_digit_year() {
        assert_eq!(short_year_date_time(0, CST), "");
        assert_eq!(short_year_date_time(NOW, CST), "26-11-28 12:00");
        // 2005-01-02 03:04 +08:00：年份补零。
        assert_eq!(short_year_date_time(1_104_606_240, CST), "05-01-02 03:04");
    }

    #[test]
    fn month_day_is_local() {
        assert_eq!(month_day(NOW, CST), "11-28");
        assert_eq!(month_day(NOW - 12 * 3600 - 1, CST), "11-27");
    }

    #[test]
    fn full_date_seconds_appends_seconds() {
        assert_eq!(full_date_seconds(0, CST), "");
        assert_eq!(full_date_seconds(NOW, CST), "2026-11-28 12:00:00");
        assert_eq!(
            full_date_seconds(NOW - 12 * 3600 - 1, CST),
            "2026-11-27 23:59:59"
        );
    }

    #[test]
    fn history_date_by_calendar_day() {
        // NOW 是本地 2026-11-28 12:00。
        assert_eq!(history_date(0, NOW, CST), "");
        assert_eq!(history_date(NOW - 12 * 3600, NOW, CST), "今天 00:00");
        assert_eq!(history_date(NOW - 12 * 3600 - 1, NOW, CST), "昨天 23:59");
        assert_eq!(history_date(NOW - 36 * 3600 - 1, NOW, CST), "11-26 23:59");
        assert_eq!(
            history_date(NOW - 365 * 86_400, NOW, CST),
            "2025-11-28 12:00"
        );
        // 未来一天（时钟偏差）不算今天。
        assert_eq!(history_date(NOW + 86_400, NOW, CST), "11-29 12:00");
    }

    #[test]
    fn chat_date_today_yesterday_full() {
        // NOW 是本地 2026-11-28 12:00。
        assert_eq!(chat_date(0, NOW, CST), "");
        assert_eq!(chat_date(NOW - 12 * 3600, NOW, CST), "00:00");
        assert_eq!(chat_date(NOW - 12 * 3600 - 1, NOW, CST), "昨天 23:59");
        // 今年内也带年份（与观看记录不同）。
        assert_eq!(chat_date(NOW - 36 * 3600 - 1, NOW, CST), "2026-11-26 23:59");
        assert_eq!(chat_date(NOW + 86_400, NOW, CST), "2026-11-29 12:00");
    }

    #[test]
    fn desc_joins_text_and_mentions() {
        use bili_domain::video::DescSegment;
        let seg = |t: i64, s: &str| DescSegment {
            raw_text: Some(s.to_owned()),
            r#type: Some(t),
            biz_id: None,
        };
        assert_eq!(
            video_desc(&[
                seg(1, "感谢 "),
                seg(2, "某人"),
                seg(1, " 的素材"),
                seg(3, "丢")
            ]),
            "感谢 @某人 的素材"
        );
    }

    #[test]
    fn relative_dates_follow_the_baseline_tiers() {
        assert_eq!(relative_date(0, NOW, CST), "");
        assert_eq!(relative_date(NOW - 59, NOW, CST), "刚刚");
        assert_eq!(relative_date(NOW + 30, NOW, CST), "刚刚");
        assert_eq!(relative_date(NOW - 60, NOW, CST), "1分钟前");
        assert_eq!(relative_date(NOW - 3599, NOW, CST), "59分钟前");
        assert_eq!(relative_date(NOW - 3600, NOW, CST), "1小时前");
        assert_eq!(relative_date(NOW - 86_399, NOW, CST), "23小时前");
        // 前一天 08:30（本地）
        assert_eq!(relative_date(NOW - 86_400 - 12_600, NOW, CST), "昨天 08:30");
        assert_eq!(relative_date(NOW - 2 * 86_400, NOW, CST), "2天前");
        assert_eq!(relative_date(NOW - 3 * 86_400, NOW, CST), "3天前");
        assert_eq!(relative_date(NOW - 4 * 86_400, NOW, CST), "11-24");
        // 2025-12-31 23:00 +08:00
        assert_eq!(relative_date(1_767_193_200, NOW, CST), "2025-12-31");
    }

    #[test]
    fn long_dates_add_the_time_for_other_years() {
        assert_eq!(relative_date_long(NOW - 4 * 86_400, NOW, CST), "11-24");
        assert_eq!(relative_date_long(NOW - 60, NOW, CST), "1分钟前");
        assert_eq!(
            relative_date_long(1_767_193_200, NOW, CST),
            "2025-12-31 23:00"
        );
        assert_eq!(relative_date_long(0, NOW, CST), "");
    }

    #[test]
    fn compact_dates_drop_padding_and_century() {
        assert_eq!(relative_date_compact(NOW - 4 * 86_400, NOW, CST), "11-24");
        assert_eq!(relative_date_compact(NOW - 25 * 86_400, NOW, CST), "11-3");
        assert_eq!(relative_date_compact(1_767_193_200, NOW, CST), "25-12-31");
        // 2005-03-04 12:00 +08:00
        assert_eq!(relative_date_compact(1_109_908_800, NOW, CST), "05-3-4");
        assert_eq!(relative_date_compact(NOW - 60, NOW, CST), "1分钟前");
    }

    #[test]
    fn calendar_days_use_the_local_offset() {
        // 11-28 07:00 → 11-29 09:00（+08:00），相隔 26 小时。按本地日历是
        // 「昨天」；按 UTC 日历（11-27 23:00 → 11-29 01:00）会算成两天。
        let t = NOW - 5 * 3600;
        let now = NOW + 21 * 3600;
        assert_eq!(relative_date(t, now, CST), "昨天 07:00");
        assert_eq!(relative_date(t, now, 0), "2天前");
    }

    #[test]
    fn civil_dates_round_trip() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_421), (2025, 11, 29));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
    }

    #[test]
    fn counts_below_ten_thousand_are_verbatim() {
        assert_eq!(count(0), "0");
        assert_eq!(count(9_999), "9999");
    }

    #[test]
    fn grouped_and_time_span_follow_baseline() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1000), "1,000");
        assert_eq!(grouped(123_456), "123,456");
        assert_eq!(grouped(1_234_567), "1,234,567");
        assert_eq!(time_span_minutes(0), "");
        assert_eq!(time_span_minutes(59), "59分钟");
        assert_eq!(time_span_minutes(60), "1小时");
        assert_eq!(time_span_minutes(1441), "1天1分钟");
        assert_eq!(time_span_minutes(1440 * 400 + 61), "1年1月5天1小时1分钟");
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
    fn timestamps_keep_three_decimals_like_the_float_branch() {
        assert_eq!(timestamp_ms(0), "00:00");
        assert_eq!(timestamp_ms(5_000), "00:05.000");
        assert_eq!(timestamp_ms(83_456), "01:23.456");
        assert_eq!(timestamp_ms(3_723_004), "01:02:03.004");
        assert_eq!(timestamp_ms(-1), "00:00");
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
