//! 分享链接的拼法（#389）。
//!
//! 移植自基线 `UgcIntroController.actionShareVideo`、
//! `PgcIntroController.actionShareVideo` 与 `VideoDetailController.playedTimePos`。
//! 「分 P 大于 1 才带 `?p=`」「精确分享的 `t=` 用秒、保留毫秒」这类规则两个
//! 宿主必须一致，放在这里（AGENTS.md §2）。菜单文案、剪贴板、浏览器、系统
//! 分享面板这些平台调用留在宿主。

/// 分享链接的站点前缀（基线 `HttpString.baseUrl`）。
pub const BASE_URL: &str = "https://www.bilibili.com";

/// 普通稿件的分享链接。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UgcShareLink {
    /// 「复制链接」「其它 app 打开」「系统分享」用的地址。
    pub url: String,
    /// 「精确分享」：带上当前播放位置。没有播放位置（还没播、位置为 0）时为
    /// `None`，基线此时不显示这个按钮。
    pub precise_url: Option<String>,
}

/// 普通稿件：`https://www.bilibili.com/video/<bvid>/`，当前是第二 P 及以后时
/// 再加 `?p=<n>`（`n` 从 1 数）。
///
/// `part_index` 是当前分 P 在 `pages` 里的下标（从 0 数）；找不到当前分 P
/// 时传 `None`，与第一 P 一样不带 `?p=`。`played_ms` 是当前播放位置（毫秒）。
pub fn ugc(bvid: &str, part_index: Option<usize>, played_ms: Option<i64>) -> UgcShareLink {
    let page = part_index.filter(|i| *i > 0);
    let url = match page {
        Some(i) => format!("{BASE_URL}/video/{bvid}/?p={}", i + 1),
        None => format!("{BASE_URL}/video/{bvid}/"),
    };
    let precise_url = time_param(played_ms, page.is_some()).map(|t| format!("{url}{t}"));
    UgcShareLink { url, precise_url }
}

/// 番剧 / 影视：`https://www.bilibili.com/bangumi/play/ep<ep_id>`。
///
/// 与基线一致，有播放位置时**直接带上** `?t=`（基线 PGC 没有单独的「精确分享」
/// 按钮，复制、打开、系统分享用的都是这一个地址）。
pub fn pgc(ep_id: i64, played_ms: Option<i64>) -> String {
    let t = time_param(played_ms, false).unwrap_or_default();
    format!("{BASE_URL}/bangumi/play/ep{ep_id}{t}")
}

/// 直播间的站点前缀（基线 `live_room/view.dart` 菜单里写死的地址）。
pub const LIVE_URL: &str = "https://live.bilibili.com";

/// 直播间：`https://live.bilibili.com/<room_id>`（复制链接、浏览器打开、系统
/// 分享、分享至消息共用，#566）。`room_id` 用取流后服务端给的真实房间号。
pub fn live(room_id: i64) -> String {
    format!("{LIVE_URL}/{room_id}")
}

/// 音频页的分享链接（#646，基线 `AudioController.actionShareVideo`）：视频的
/// 音频是 `https://www.bilibili.com/video/<bvid>`（**不带**末尾斜杠，与稿件页
/// 不同），音频区稿件是 `https://www.bilibili.com/audio/au<oid>`。
///
/// `bvid` 由宿主用 `bili_protocol::bvid::av_to_bv(oid)` 换好传进来（本 crate
/// 不依赖协议层）；视频音频却换不出 BV 号（oid 越界）时退回 `av<oid>`，站点
/// 同样认。`is_ugc` 用 `AudioQueue::is_ugc`。
pub fn audio(is_ugc: bool, oid: i64, bvid: Option<&str>) -> String {
    if !is_ugc {
        return format!("{BASE_URL}/audio/au{oid}");
    }
    match bvid {
        Some(bvid) => format!("{BASE_URL}/video/{bvid}"),
        None => format!("{BASE_URL}/video/av{oid}"),
    }
}

/// 音频页「分享」到系统分享面板的文案：`<标题> UP主: <UP 主名> - <链接>`。
pub fn audio_share_text(title: &str, owner_name: &str, url: &str) -> String {
    format!("{title} UP主: {owner_name} - {url}")
}

/// 播放位置参数：`?t=12.345`（地址里已有参数时用 `&`）。位置缺失或不大于 0
/// 时为 `None`。
///
/// 秒数的写法与基线 Dart 的 `ms / 1000` 转字符串一致：整秒写成 `12.0`，
/// 否则去掉小数末尾的 0（`12.5`、`12.345`）。
pub fn time_param(played_ms: Option<i64>, has_params: bool) -> Option<String> {
    let ms = played_ms.filter(|ms| *ms > 0)?;
    let sep = if has_params { '&' } else { '?' };
    let frac = format!("{:03}", ms % 1000);
    let frac = frac.trim_end_matches('0');
    let frac = if frac.is_empty() { "0" } else { frac };
    Some(format!("{sep}t={}.{frac}", ms / 1000))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_links_and_text() {
        assert_eq!(
            audio(true, 170_001, Some("BV17x411w7KC")),
            "https://www.bilibili.com/video/BV17x411w7KC"
        );
        assert_eq!(
            audio(true, 170_001, None),
            "https://www.bilibili.com/video/av170001"
        );
        assert_eq!(
            audio(false, 12_345, Some("ignored")),
            "https://www.bilibili.com/audio/au12345"
        );
        assert_eq!(
            audio_share_text("标题", "某 UP", "https://x.invalid"),
            "标题 UP主: 某 UP - https://x.invalid"
        );
    }

    #[test]
    fn live_room_link_is_the_bare_room_id() {
        assert_eq!(live(21_452_505), "https://live.bilibili.com/21452505");
    }

    #[test]
    fn first_part_has_no_page_param() {
        let link = ugc("BV1xx411c7mD", Some(0), None);
        assert_eq!(link.url, "https://www.bilibili.com/video/BV1xx411c7mD/");
        assert_eq!(link.precise_url, None);
        assert_eq!(ugc("BV1xx411c7mD", None, None).url, link.url);
    }

    #[test]
    fn later_part_counts_from_one() {
        let link = ugc("BV1xx411c7mD", Some(2), Some(61_500));
        assert_eq!(link.url, "https://www.bilibili.com/video/BV1xx411c7mD/?p=3");
        assert_eq!(
            link.precise_url.as_deref(),
            Some("https://www.bilibili.com/video/BV1xx411c7mD/?p=3&t=61.5")
        );
    }

    #[test]
    fn precise_on_first_part_uses_question_mark() {
        let link = ugc("BV1xx411c7mD", Some(0), Some(12_000));
        assert_eq!(
            link.precise_url.as_deref(),
            Some("https://www.bilibili.com/video/BV1xx411c7mD/?t=12.0")
        );
    }

    #[test]
    fn seconds_match_dart_double_to_string() {
        // Dart：`1 / 1000` → 0.001，`12345 / 1000` → 12.345，`100 / 1000` → 0.1。
        assert_eq!(time_param(Some(1), false).as_deref(), Some("?t=0.001"));
        assert_eq!(
            time_param(Some(12_345), false).as_deref(),
            Some("?t=12.345")
        );
        assert_eq!(time_param(Some(100), true).as_deref(), Some("&t=0.1"));
        assert_eq!(
            time_param(Some(3_600_010), false).as_deref(),
            Some("?t=3600.01")
        );
        assert_eq!(time_param(Some(0), false), None);
        assert_eq!(time_param(Some(-5), false), None);
        assert_eq!(time_param(None, false), None);
    }

    #[test]
    fn pgc_carries_time_in_main_url() {
        assert_eq!(
            pgc(123, None),
            "https://www.bilibili.com/bangumi/play/ep123"
        );
        assert_eq!(
            pgc(123, Some(90_250)),
            "https://www.bilibili.com/bangumi/play/ep123?t=90.25"
        );
    }
}
