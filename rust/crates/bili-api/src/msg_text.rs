//! 系统通知正文切段（issue #551）。
//!
//! 基线在 `v0.1.0:lib/pages/msg_feed_top/sys_msg/view.dart` 里用一条正则把正文切
//! 成文字与链接，五种记号：
//!
//! | 记号 | 显示 | 去向 |
//! | --- | --- | --- |
//! | `#{文字}{链接}` | 文字 | 链接（去掉 `"`）走 scheme 路由 |
//! | `http(s)://…`、`www.…` | `🔗网页链接` | 原文走 scheme 路由 |
//! | `【av号】` / `【BV号】` | `【` + 号 + `】` | 视频页 |
//! | `（数字）` | `（查看动态）` | 动态详情 |
//!
//! 号换算失败（不是数字、BV 号形状不对、av 号越界）时整段按原文显示。
//! 换算要用 `bili_protocol::bvid`，所以切段放在这里而不是 `bili_domain`；
//! 结果实体见 [`bili_domain::msg_nav`]。
//!
//! ## 与基线正则的语义差异
//!
//! 基线是 JS 语义的正则。为了逐字符一致，这里把 `\s` 换成 JS 的
//! 空白集合、`.` 换成「除 JS 行终止符外任意字符」、`\d` 换成 `[0-9]`。
//! 剩下的差异只在 UTF-16 代理对：JS 的 `.` 吃半个代理对，这里吃整个字符，
//! 只影响「`https://` 后面紧跟一个 emoji 且再无别的字符」这种输入。
//!
//! 另一处有意的差异：基线的 `bv2av` 不校验长度，`【BV12】` 这类残缺号会被
//! 换成一个不存在的 av 号再跳过去；这里按原文显示。

use std::sync::LazyLock;

use bili_domain::msg_nav::{SysMsgLink, SysMsgSegment};
use bili_protocol::bvid;
use regex::Regex;

/// JS 的 `\s`：比 Rust 的 Unicode 空白多 U+FEFF、少 U+0085。
const JS_SPACE: &str = r"\t\n\x0B\x0C\r \x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}";

/// JS 的 `.`：不匹配四个行终止符。
const JS_DOT: &str = r"[^\n\r\x{2028}\x{2029}]";

static SYS_MSG_RE: LazyLock<Regex> = LazyLock::new(|| {
    let s = JS_SPACE;
    let dot = JS_DOT;
    let pattern = format!(
        r"#\{{([^}}]*)\}}\{{([^}}]*)\}}|https?://[^{s}/$.?#]{dot}[^{s}]*|www\.[^{s}/$.?#]{dot}[^{s}]*|【({dot}*?)】|（([0-9]+)）"
    );
    #[allow(clippy::expect_used)]
    Regex::new(&pattern).expect("内置正则必须能编过")
});

/// 网页链接显示成什么。
const WEB_LINK_TEXT: &str = "\u{1F517}网页链接";

/// `（动态 id）` 里那段显示成什么。
const DYNAMIC_TEXT: &str = "查看动态";

/// 把系统通知正文切成文字与链接。相邻的文字段会合并，不产生空文字段。
#[must_use]
pub fn sys_msg_segments(content: &str) -> Vec<SysMsgSegment> {
    let mut out: Vec<SysMsgSegment> = Vec::new();
    let mut last = 0;
    for caps in SYS_MSG_RE.captures_iter(content) {
        let Some(whole) = caps.get(0) else { continue };
        push_plain(&mut out, &content[last..whole.start()]);
        last = whole.end();
        let matched = whole.as_str();

        if let (Some(text), Some(url)) = (caps.get(1), caps.get(2)) {
            let url = url.as_str().replace('"', "");
            out.push(SysMsgSegment::link(text.as_str(), SysMsgLink::Url(url)));
        } else if let Some(id) = caps.get(3) {
            match video_ids(id.as_str()) {
                Some((aid, bvid)) => {
                    push_plain(&mut out, "【");
                    out.push(SysMsgSegment::link(
                        id.as_str(),
                        SysMsgLink::Video { aid, bvid },
                    ));
                    push_plain(&mut out, "】");
                }
                None => push_plain(&mut out, matched),
            }
        } else if let Some(id) = caps.get(4) {
            push_plain(&mut out, "（");
            out.push(SysMsgSegment::link(
                DYNAMIC_TEXT,
                SysMsgLink::Dynamic(id.as_str().to_owned()),
            ));
            push_plain(&mut out, "）");
        } else {
            out.push(SysMsgSegment::link(
                WEB_LINK_TEXT,
                SysMsgLink::Url(matched.to_owned()),
            ));
        }
    }
    push_plain(&mut out, &content[last..]);
    out
}

/// `【…】` 里的号换成 (aid, bvid)。基线：以 `BV` 开头按 BV 号，否则按十进制
/// av 号；换算失败返回 `None`。
fn video_ids(id: &str) -> Option<(i64, String)> {
    if id.starts_with("BV") {
        let aid = bvid::bv_to_av(id)?;
        Some((aid, id.to_owned()))
    } else {
        let aid: i64 = id.parse().ok()?;
        let bvid = bvid::av_to_bv(aid)?;
        Some((aid, bvid))
    }
}

fn push_plain(out: &mut Vec<SysMsgSegment>, text: &str) {
    if text.is_empty() {
        return;
    }
    if let Some(prev) = out.last_mut()
        && prev.link.is_none()
    {
        prev.text.push_str(text);
        return;
    }
    out.push(SysMsgSegment::plain(text));
}

#[cfg(test)]
mod tests {
    use super::sys_msg_segments;
    use bili_domain::msg_nav::{SysMsgLink, SysMsgSegment};

    fn plain(t: &str) -> SysMsgSegment {
        SysMsgSegment::plain(t)
    }

    fn url(t: &str, u: &str) -> SysMsgSegment {
        SysMsgSegment::link(t, SysMsgLink::Url(u.to_owned()))
    }

    #[test]
    fn plain_text_stays_one_segment() {
        assert_eq!(sys_msg_segments("你好"), [plain("你好")]);
        assert!(sys_msg_segments("").is_empty());
    }

    #[test]
    fn hash_link_uses_its_text_and_strips_quotes() {
        assert_eq!(
            sys_msg_segments(r#"请看#{活动规则}{"https://www.bilibili.com/a"}。"#),
            [
                plain("请看"),
                url("活动规则", "https://www.bilibili.com/a"),
                plain("。"),
            ]
        );
        // 空文字也照样是一段链接，与基线一致。
        assert_eq!(sys_msg_segments("#{}{x}"), [url("", "x")]);
    }

    #[test]
    fn bare_links_become_web_link_label() {
        assert_eq!(
            sys_msg_segments("详见 https://b23.tv/abc 与 www.bilibili.com/x。"),
            [
                plain("详见 "),
                url("\u{1F517}网页链接", "https://b23.tv/abc"),
                plain(" 与 "),
                url("\u{1F517}网页链接", "www.bilibili.com/x。"),
            ]
        );
        // 协议后第一个字符不能是 `/`，且至少两个字符。
        assert_eq!(sys_msg_segments("http:///x"), [plain("http:///x")]);
        assert_eq!(sys_msg_segments("http://a"), [plain("http://a")]);
    }

    #[test]
    fn video_ids_link_with_both_ids() {
        let bv = "BV1xx411c7mD";
        let Some(aid) = bili_protocol::bvid::bv_to_av(bv) else {
            panic!("样本 BV 号应当能换算");
        };
        let video = SysMsgSegment::link(
            bv,
            SysMsgLink::Video {
                aid,
                bvid: bv.to_owned(),
            },
        );
        assert_eq!(
            sys_msg_segments(&format!("稿件【{bv}】已通过")),
            [plain("稿件【"), video, plain("】已通过")]
        );

        let segs = sys_msg_segments(&format!("【{aid}】"));
        assert_eq!(
            segs[1].link,
            Some(SysMsgLink::Video {
                aid,
                bvid: bv.to_owned()
            })
        );
        assert_eq!(segs[1].text, aid.to_string());
    }

    #[test]
    fn unparseable_ids_stay_as_text() {
        for s in ["【活动】", "【】", "【BV12】", "【99999999999999999999】"] {
            assert_eq!(sys_msg_segments(s), [plain(s)], "{s}");
        }
    }

    #[test]
    fn dynamic_id_becomes_view_dynamic() {
        assert_eq!(
            sys_msg_segments("你的动态（123456）被举报"),
            [
                plain("你的动态（"),
                SysMsgSegment::link("查看动态", SysMsgLink::Dynamic("123456".to_owned())),
                plain("）被举报"),
            ]
        );
        assert_eq!(sys_msg_segments("（abc）"), [plain("（abc）")]);
    }

    #[test]
    fn brackets_do_not_cross_lines() {
        assert_eq!(sys_msg_segments("【a\nb】"), [plain("【a\nb】")]);
    }
}
