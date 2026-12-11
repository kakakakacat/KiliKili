//! 图片地址的改写规则（#335）。
//!
//! 移植自基线 `ImageUtils.thumbnailUrl` 与 `http2https`。B 站图床认 `@` 后面
//! 那串处理参数，基线在里面插一个质量参数 `_{q}q` 并默认转 webp。「插在哪、
//! 缺省补什么」是对图床协议的理解，换宿主不该重写（AGENTS.md §2）。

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

/// 原图地址（#799 看大图、保存）：去掉文件名后面 `@` 起的那串图床处理参数
/// （缩放、质量、转码），并改成 https。查询串原样保留。
///
/// 评论配图在列表里存的是缩略图地址（[`thumbnail`] / [`animated_thumbnail`]
/// 的结果），看大图与保存都要回到原图：基线 `downloadImg` 存的就是去参数的
/// 原地址。
#[must_use]
pub fn original(src: &str) -> String {
    let query = src.find(['?', '#']).unwrap_or(src.len());
    let (path, suffix) = src.split_at(query);
    let file = path.rfind('/').map_or(0, |slash| slash + 1);
    let path = match path[file..].find('@') {
        Some(at) => &path[..file + at],
        None => path,
    };
    http_to_https(&format!("{path}{suffix}"))
}

/// 保存时的文件名：原图地址最后一段（不含查询串与 `@` 参数），同基线
/// `Utils.getFileName`。取不出名字或没有扩展名时补成 `.jpg`，免得系统相册
/// 与「另存为」认不出类型。
#[must_use]
pub fn file_name(src: &str) -> String {
    let url = original(src);
    let path = url.split(['?', '#']).next().unwrap_or_default();
    let name = path.rsplit('/').next().unwrap_or_default();
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() => name.to_owned(),
        _ if name.is_empty() => "image.jpg".to_owned(),
        _ => format!("{name}.jpg"),
    }
}

/// 文件扩展名是 GIF（评论缩略图上的「GIF」角标，#799）。
///
/// 与 [`may_animate`] 不同，WebP 不算：图床的 WebP 多半是静图，角标只给
/// 确定是动图的格式，免得静图也挂着「GIF」。
#[must_use]
pub fn is_gif(url: &str) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or_default();
    let name = path.rsplit('/').next().unwrap_or_default();
    let name = name.split('@').next().unwrap_or_default();
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("gif"))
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

    #[test]
    fn original_strips_the_processing_params() {
        assert_eq!(
            original("//i0.hdslb.com/bfs/new_dyn/a.jpg@1048w_!web-dynamic.webp"),
            "https://i0.hdslb.com/bfs/new_dyn/a.jpg"
        );
        assert_eq!(
            original("http://i0.hdslb.com/x.png@10q.webp?t=1"),
            "https://i0.hdslb.com/x.png?t=1"
        );
        assert_eq!(
            original("https://i0.hdslb.com/a.gif"),
            "https://i0.hdslb.com/a.gif"
        );
        // 目录名里的 `@` 不动，只认最后一段。
        assert_eq!(original("https://h/a@b/c.jpg"), "https://h/a@b/c.jpg");
    }

    #[test]
    fn file_name_comes_from_the_last_segment() {
        assert_eq!(
            file_name("https://i0.hdslb.com/bfs/a/b1.jpg@10q.webp"),
            "b1.jpg"
        );
        assert_eq!(file_name("https://i0.hdslb.com/a/b2.GIF?x=1"), "b2.GIF");
        assert_eq!(file_name("https://i0.hdslb.com/a/noext"), "noext.jpg");
        assert_eq!(file_name("https://i0.hdslb.com/a/"), "image.jpg");
    }

    #[test]
    fn only_gif_counts_as_gif() {
        assert!(is_gif("https://i0.hdslb.com/a.GIF"));
        assert!(is_gif("https://i0.hdslb.com/a.gif@100w.webp"));
        assert!(!is_gif("https://i0.hdslb.com/a.webp"));
        assert!(!is_gif("https://i0.hdslb.com/a.jpg@10q.webp"));
    }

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
