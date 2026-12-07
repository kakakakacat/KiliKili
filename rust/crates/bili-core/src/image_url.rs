//! 图片地址的改写规则（#335）。
//!
//! 移植自基线 `ImageUtils.thumbnailUrl` 与 `http2https`。B 站图床认 `@` 后面
//! 那串处理参数，基线在里面插一个质量参数 `_{q}q` 并默认转 webp。「插在哪、
//! 缺省补什么」是对图床协议的理解，换宿主不该重写（AGENTS.md §2）。
//!
//! Flutter 那边仍用 Dart 那份：`NetworkImgLayer` 被几百处界面引用，随页面迁到
//! Slint 时一起删。

/// 基线 `GlobalData().imgQuality` 的默认值（设置项 `defaultPicQa`）。
///
/// 设置页还没迁过来，Slint 首页用这个默认值；迁设置时改成从设置里读。
pub const DEFAULT_QUALITY: u32 = 10;

/// 在图片地址里插入质量参数，并把 `http://` / `//` 开头改成 `https://`。
///
/// 规则与基线逐字一致：
/// - `quality == 100` 时原样（只做 https 改写）。
/// - 找最左边一个满足「`@` 后面是若干段 `数字+字母[_]`，再往后要么结束、要么
///   以 `.` 开头」的 `@`（基线的正则 `(@(\d+[a-z]_?)*)(\..*)?$`，不分大小写）：
///   在那串参数后面加 `_{q}q`，后缀沿用原有的、没有就补 `.webp`。
/// - 找不到这样的 `@`，就在末尾补 `@{q}q.webp`。
#[must_use]
pub fn thumbnail(src: &str, quality: u32) -> String {
    if quality == 100 {
        return http_to_https(src);
    }
    let rewritten = match find_params(src) {
        Some(params_end) => {
            let (head, tail) = src.split_at(params_end);
            let suffix = if tail.is_empty() { ".webp" } else { tail };
            format!("{head}_{quality}q{suffix}")
        }
        None => format!("{src}@{quality}q.webp"),
    };
    http_to_https(&rewritten)
}

/// 有可能是动图的路径。图床处理参数会把原始动图转成静帧，
/// 所以需要和原始文件扩展名分开判断。
#[must_use]
pub fn may_animate(url: &str) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or_default();
    let file = path.rsplit('/').next().unwrap_or_default();
    let name = file.split('@').next().unwrap_or_default();
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("gif") || ext.eq_ignore_ascii_case("webp"))
}

/// 表情、配图和装扮保留 GIF / WebP 原始帧。普通静态格式照常用缩略图。
#[must_use]
pub fn animated_thumbnail(src: &str, quality: u32) -> String {
    if may_animate(src) {
        let query = src.find(['?', '#']).unwrap_or(src.len());
        let (path, suffix) = src.split_at(query);
        let file = path.rfind('/').map_or(0, |slash| slash + 1);
        if let Some(params) = path[file..].find('@') {
            return http_to_https(&format!("{}{suffix}", &path[..file + params]));
        }
        return http_to_https(src);
    }
    thumbnail(src, quality)
}

/// 返回参数串结束的位置：最左边一个合格的 `@` 后面那串参数的末尾。
/// 那个位置之后要么是串尾，要么是 `.`。
fn find_params(src: &str) -> Option<usize> {
    let bytes = src.as_bytes();
    src.match_indices('@')
        .map(|(at, _)| skip_params(bytes, at + 1))
        .find(|&end| end == bytes.len() || bytes[end] == b'.')
}

/// 从 `i` 起尽量多地吃掉 `\d+[a-zA-Z]_?`，返回停下的位置。
///
/// 贪心就够了，不需要回溯：每段都不含 `.`，少吃一段只会让剩下的部分以数字
/// 开头，不可能变成「结束或以 `.` 开头」。
fn skip_params(bytes: &[u8], mut i: usize) -> usize {
    loop {
        let start = i;
        let mut j = i;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if j == start || j >= bytes.len() || !bytes[j].is_ascii_alphabetic() {
            return i;
        }
        j += 1;
        if j < bytes.len() && bytes[j] == b'_' {
            j += 1;
        }
        i = j;
    }
}

/// 开头的 `http://` 或 `//`（不分大小写）改成 `https://`。基线 `http2https`。
#[must_use]
pub fn http_to_https(src: &str) -> String {
    let lower = src.get(..7).map(str::to_ascii_lowercase);
    if lower.as_deref() == Some("http://") {
        format!("https://{}", &src[7..])
    } else if let Some(rest) = src.strip_prefix("//") {
        format!("https://{rest}")
    } else {
        src.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COVER: &str = "http://i0.hdslb.com/bfs/archive/abc.jpg";

    #[test]
    fn animated_thumbnail_preserves_the_original_animation() {
        assert_eq!(
            animated_thumbnail("//i0.hdslb.com/a.GIF@40w.webp", 10),
            "https://i0.hdslb.com/a.GIF"
        );
        assert_eq!(
            animated_thumbnail("https://i0.hdslb.com/a.webp?x=1", 10),
            "https://i0.hdslb.com/a.webp?x=1"
        );
        assert_eq!(animated_thumbnail(COVER, 10), thumbnail(COVER, 10));
        assert!(!may_animate("https://i0.hdslb.com/a.jpg@10q.webp"));
    }

    #[test]
    fn a_plain_url_gets_quality_and_webp_appended() {
        assert_eq!(
            thumbnail(COVER, 10),
            "https://i0.hdslb.com/bfs/archive/abc.jpg@10q.webp"
        );
    }

    #[test]
    fn existing_params_get_the_quality_inserted_and_keep_their_suffix() {
        assert_eq!(
            thumbnail("https://i0.hdslb.com/x.jpg@480w_270h_1c.png", 10),
            "https://i0.hdslb.com/x.jpg@480w_270h_1c_10q.png"
        );
        assert_eq!(
            thumbnail("https://i0.hdslb.com/x.jpg@480w_270h", 10),
            "https://i0.hdslb.com/x.jpg@480w_270h_10q.webp"
        );
    }

    #[test]
    fn letters_in_params_are_case_insensitive() {
        assert_eq!(
            thumbnail("https://i0.hdslb.com/x.jpg@480W", 10),
            "https://i0.hdslb.com/x.jpg@480W_10q.webp"
        );
    }

    #[test]
    fn a_bare_at_sign_counts_as_an_empty_param_list() {
        // 基线正则里参数串可以是零段：`@` 直接接 `.` 或串尾也算匹配。
        assert_eq!(
            thumbnail("https://i0.hdslb.com/x.jpg@.webp", 10),
            "https://i0.hdslb.com/x.jpg@_10q.webp"
        );
    }

    #[test]
    fn an_at_sign_that_is_not_followed_by_params_is_ignored() {
        assert_eq!(
            thumbnail("https://i0.hdslb.com/a@b/x.jpg", 10),
            "https://i0.hdslb.com/a@b/x.jpg@10q.webp"
        );
    }

    #[test]
    fn quality_one_hundred_only_rewrites_the_scheme() {
        assert_eq!(
            thumbnail(COVER, 100),
            "https://i0.hdslb.com/bfs/archive/abc.jpg"
        );
    }

    #[test]
    fn scheme_rewrite_matches_http2https() {
        assert_eq!(
            http_to_https("//i0.hdslb.com/a.jpg"),
            "https://i0.hdslb.com/a.jpg"
        );
        assert_eq!(
            http_to_https("HTTP://i0.hdslb.com/a.jpg"),
            "https://i0.hdslb.com/a.jpg"
        );
        assert_eq!(
            http_to_https("https://i0.hdslb.com/a.jpg"),
            "https://i0.hdslb.com/a.jpg"
        );
    }
}
