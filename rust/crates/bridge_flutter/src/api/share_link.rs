//! 分享链接的 Dart 导出（#389）。规则在 `bili_core::share_link`。

use bili_core::share_link;
use flutter_rust_bridge::frb;

/// 普通稿件的分享链接。`precise_url` 为空时不显示「精确分享」。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UgcShareLink {
    pub url: String,
    pub precise_url: Option<String>,
}

/// 普通稿件的分享链接。`part_index` 是当前分 P 在 `pages` 里的下标（从 0
/// 数，找不到传空）；`played_ms` 是当前播放位置（毫秒）。
#[frb(sync)]
#[must_use]
pub fn ugc_share_link(
    bvid: String,
    part_index: Option<i32>,
    played_ms: Option<i64>,
) -> UgcShareLink {
    let part = part_index.and_then(|i| usize::try_from(i).ok());
    let link = share_link::ugc(&bvid, part, played_ms);
    UgcShareLink {
        url: link.url,
        precise_url: link.precise_url,
    }
}

/// 番剧 / 影视的分享链接，有播放位置时带 `?t=`（与基线一致）。
#[frb(sync)]
#[must_use]
pub fn pgc_share_url(ep_id: i64, played_ms: Option<i64>) -> String {
    share_link::pgc(ep_id, played_ms)
}
