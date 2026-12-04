//! 私信消息内容的 typed 模型与「点开去哪」（issue #550，EPIC #354 模块 8）。
//!
//! 基线 `lib/pages/whisper_detail/widget/chat_item.dart` 把
//! `ImMessage.content` 这段 JSON 在 Widget 里 `jsonDecode`，再按消息种类
//! 逐类取字段、判失效、拼「作者 · 类型」、决定点开去哪。这些都是换宿主
//! 就要重写一遍的规则（AGENTS.md §2），所以下沉到这里：宿主只按
//! [`MsgBody`] 里有值的那一块画，点击时只按 [`MsgTarget::kind`] 分发。
//!
//! ## 分工
//!
//! - 这里放**实体与纯规则**：分享 V2 的 `source` → 去向、正文按链接与
//!   表情切段。
//! - JSON 的解析在 `bili_api::im_content`——领域层不碰 JSON（与
//!   [`crate::im::ImSession::vip_status`] 同一条线）。
//!
//! ## 刻意留在宿主的
//!
//! 「内容已失效」「--:--」「查看详情」「未匹配到 BV 号」这类固定文案，
//! 以及气泡、尺寸、图片缩略参数——都是展示（AGENTS.md §2「可以留在宿主」）。
//! 「作者 · 类型」那一行**不**留在宿主：类型名是按 `source` 查表得来的，
//! 查表属于必须下沉的那一类。

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;

use crate::im::ImEmote;
use crate::reply_richtext::URL_PATTERN;

/// 点开一条消息（或其中一张子卡）去哪。
///
/// 平铺成「枚举 + 几个 `Option`」而不是带载荷的枚举，理由同
/// [`crate::im::SessionTarget`]：导出面保持语言中立。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub enum MsgTargetKind {
    /// 点了没反应。
    #[default]
    None,
    /// 视频页。宿主先用 [`MsgTarget::bvid`] 换 cid 再进，与基线一致。
    Video,
    /// 动态详情，按动态 id（[`MsgTarget::id`]）。
    Dynamic,
    /// 动态详情，按相簿的 rid（[`MsgTarget::id`]）。基线分享 V2 的
    /// `source == 2`。
    DynamicRid,
    /// 专栏（[`MsgTarget::id`]，`read` 类型）。
    Article,
    /// 番剧，按 ep id（[`MsgTarget::num_id`]）。
    Pgc,
    /// 直播间（[`MsgTarget::num_id`]）。`None` 时什么也不做，与基线
    /// `toLiveRoom(null)` 一致。
    LiveRoom,
    /// 交给应用内 scheme 路由（基线 `PiliScheme.routePushFromUrl`）。
    Scheme,
    /// 16 号卡片里认不出 BV 号的子卡：宿主先提示「未匹配到 BV 号」，再按
    /// 网页打开（基线 `PageUtils.handleWebview`）。
    Web,
    /// 看大图（[`MsgTarget::url`]）。
    Image,
    /// 分享 V2 里不认识的 `source`。宿主提示
    /// `unsupported source type: {source}`。
    UnsupportedShare,
}

/// 去向的参数。按 [`Self::kind`] 取对应的那几个字段。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct MsgTarget {
    pub kind: MsgTargetKind,
    pub aid: Option<i64>,
    /// `Video` 时的 BV 号。分享 V2 没给 bvid 时已经由 aid 换算好。
    pub bvid: Option<String>,
    /// 进视频页时带过去的封面。
    pub cover: Option<String>,
    /// `Dynamic` / `DynamicRid` / `Article` 的 id，原样转成字符串。
    pub id: Option<String>,
    /// `Pgc` 的 ep id、`LiveRoom` 的房间号。
    pub num_id: Option<i64>,
    /// `Scheme` / `Web` / `Image` 的地址。
    pub url: Option<String>,
    /// `UnsupportedShare` 时 `source` 的原文，提示里用。
    pub source: Option<String>,
}

impl MsgTarget {
    #[must_use]
    pub fn none() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn url(kind: MsgTargetKind, url: impl Into<String>) -> Self {
        Self {
            kind,
            url: Some(url.into()),
            ..Self::default()
        }
    }
}

/// 正文里的一段。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub enum TextSegmentKind {
    #[default]
    Plain,
    /// 链接。点开交给 scheme 路由（基线 `PiliScheme.routePushFromUrl`）。
    Link,
    /// 表情图。[`TextSegment::text`] 是原文 `[xxx]`，长按 / 复制时用。
    Emote,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct TextSegment {
    pub kind: TextSegmentKind,
    pub text: String,
    /// `Emote` 时的图：有 gif 用 gif。
    pub emote_url: Option<String>,
    /// `Emote` 时协议给的尺寸倍数（基线乘 22 逻辑像素，像素数留给宿主）。
    pub emote_size: i32,
}

/// 图片消息（含自定义表情）。宽高原样给，缩放规则是布局，留宿主。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct MsgPicture {
    pub url: String,
    pub width: f64,
    pub height: f64,
    /// 点开看大图（`Image`）。
    pub target: MsgTarget,
}

/// 各种分享卡（分享 V2、视频卡、专栏卡、直播分享卡）共用的一张卡。
///
/// 哪些字段有值随种类变，宿主按 [`crate::im::MsgKind`] 分支画。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct MsgCard {
    pub cover: Option<String>,
    /// 专栏卡的多张封面。
    pub covers: Vec<String>,
    /// 标题。分享 V2 / 直播卡缺省时是 `None`，宿主按空串画（基线
    /// `?? ""`）；专栏卡空串已归一成 `None`，宿主不画这一行。
    pub title: Option<String>,
    /// 分享 V2 专栏（`source == 6`）的第二行粗体标题，空串已归一成 `None`。
    pub headline: Option<String>,
    /// 专栏卡的摘要，空串已归一成 `None`。
    pub summary: Option<String>,
    /// 灰色小字那一行：「作者 · 类型」，已按 `source` 查好类型名。
    pub subtitle: Option<String>,
    /// 视频卡：`times == 0` 判为失效（基线如此）。失效时宿主画
    /// 「内容已失效」与「--:--」。
    pub invalid: bool,
    /// 视频卡的时长，已格式化。失效时为 `None`。
    pub duration: Option<String>,
    /// 视频卡附带的那段文字，已切段。空表示没有。
    pub attach: Vec<TextSegment>,
    pub target: MsgTarget,
}

/// 通知消息（10）里的一行「标题 / 内容」。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct MsgNotifyModule {
    pub title: String,
    pub detail: String,
}

/// 通知消息底部的跳转。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct MsgNotifyJump {
    /// 空串已归一成 `None`，宿主此时显示「查看详情」。
    pub text: Option<String>,
    pub target: MsgTarget,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct MsgNotify {
    pub title: String,
    /// 空串已归一成 `None`。
    pub text: Option<String>,
    pub modules: Vec<MsgNotifyModule>,
    /// 按 `jump_uri`、`jump_uri_2`、`jump_uri_3` 的顺序，只收有地址的。
    pub jumps: Vec<MsgNotifyJump>,
}

/// 图片卡（13）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct MsgPictureCard {
    pub pic_url: Option<String>,
    /// 有 `jump_url` 时是 `Scheme`，否则 `None`（点了没反应）。
    pub target: MsgTarget,
}

/// 16 号卡片里的一张子卡。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct MsgSubCard {
    pub cover: Option<String>,
    pub field1: String,
    pub field2: String,
    pub field3: String,
    /// 跳转地址里认得出 BV 号就是 `Video`，否则 `Web`。
    pub target: MsgTarget,
}

/// 16 号多子卡。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct MsgMultiCard {
    pub main_title: String,
    pub sub_cards: Vec<MsgSubCard>,
}

/// 一条消息解出来的内容。按 [`crate::im::MsgKind`] 只有对应的那一块有值。
///
/// `fallback == true` 时宿主原样显示 `ImMessage::content`（基线 `def`），
/// `error` 有值时附上种类与错误（基线 `def(err:)` 的调试文案）。撤回、
/// 不支持的种类、非直播的通用分享卡走这条；内容缺了必需字段、解不开时
/// 也走这条——基线是 Widget 里抛异常被 `catch` 住，这里是返回值。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct MsgBody {
    /// 文字消息的正文。
    pub text: Vec<TextSegment>,
    pub picture: Option<MsgPicture>,
    /// 分享 V2 / 视频卡 / 专栏卡 / 直播分享卡。
    pub card: Option<MsgCard>,
    pub notify: Option<MsgNotify>,
    /// 提示条：各行已用 `\n` 连好。
    pub tip: Option<String>,
    pub picture_card: Option<MsgPictureCard>,
    pub multi_card: Option<MsgMultiCard>,
    pub fallback: bool,
    pub error: Option<String>,
}

impl MsgBody {
    /// 原样显示 `content`。
    #[must_use]
    pub fn fallback() -> Self {
        Self {
            fallback: true,
            ..Self::default()
        }
    }

    /// 原样显示 `content`，并附上解析失败的原因。
    #[must_use]
    pub fn failed(error: impl Into<String>) -> Self {
        Self {
            fallback: true,
            error: Some(error.into()),
            ..Self::default()
        }
    }
}

/// 分享 V2 的 `source` 取值。基线注释与
/// `RequestUtils.pmShare` 的那张表（bilibili-API-collect 的
/// `private_msg_content.md`）。
pub mod share_source {
    pub const ALBUM: i64 = 2;
    pub const VIDEO: i64 = 5;
    pub const ARTICLE: i64 = 6;
    pub const DYNAMIC: i64 = 11;
    pub const PGC_EP: i64 = 16;
}

/// 分享 V2 按 `source` 查的类型名，拼在「作者 · 类型」里。
///
/// 番剧（16）基线就没有类型名，只显示作者。
#[must_use]
pub fn share_v2_type_name(source: Option<i64>) -> Option<&'static str> {
    match source? {
        share_source::ALBUM => Some("相簿"),
        share_source::VIDEO => Some("视频"),
        share_source::ARTICLE => Some("专栏"),
        share_source::DYNAMIC => Some("动态"),
        _ => None,
    }
}

/// 灰色小字那一行。基线 `'${author}${type != null ? ' · $type' : ''}'`。
#[must_use]
pub fn author_line(author: &str, type_name: Option<&str>) -> String {
    match type_name {
        Some(t) => format!("{author} · {t}"),
        None => author.to_owned(),
    }
}

/// 基线 `IdUtils.bvRegex`：`bv1[0-9a-zA-Z]{9}`，不分大小写，取第一个。
static BV_RE: LazyLock<Regex> = LazyLock::new(|| {
    #[allow(clippy::expect_used)]
    Regex::new("(?i)bv1[0-9a-zA-Z]{9}").expect("BV 号正则是常量")
});

/// 从任意文本里找第一个 BV 号，原样返回（不改大小写，与基线一致）。
#[must_use]
pub fn find_bvid(text: &str) -> Option<&str> {
    BV_RE.find(text).map(|m| m.as_str())
}

/// 16 号子卡点开去哪：跳转地址里有 BV 号就进视频，否则按网页开。
#[must_use]
pub fn sub_card_target(jump_url: &str, cover: Option<&str>) -> MsgTarget {
    match find_bvid(jump_url) {
        Some(bvid) => MsgTarget {
            kind: MsgTargetKind::Video,
            bvid: Some(bvid.to_owned()),
            cover: cover.map(str::to_owned),
            ..MsgTarget::default()
        },
        None => MsgTarget::url(MsgTargetKind::Web, jump_url),
    }
}

/// 把正文按「链接 / 表情」切段。基线 `msgTypeText_1`。
///
/// 一页消息共用一份表情表，所以做成先建好、再逐条切。
#[derive(Debug)]
pub struct TextSegmenter {
    regex: Regex,
    /// 原文 → (图, 尺寸倍数)。同名取第一个（基线 `??=`）。
    emotes: HashMap<String, (String, i32)>,
}

impl TextSegmenter {
    /// 用一页的表情表建切段器。
    ///
    /// 正则是「链接 | 各表情原文」的并集，与基线同序：链接在前。Rust
    /// `regex` 的并集是最左优先、同位置按书写顺序，与 Dart `RegExp` 一致。
    /// 表情多到撞上正则体积上限时退化成只认链接——宁可少画几个表情，也不
    /// 把整条消息变成错误（同 [`crate::reply_richtext`] 的取舍）。
    #[must_use]
    pub fn new(emotes: &[ImEmote]) -> Self {
        let mut map: HashMap<String, (String, i32)> = HashMap::new();
        let mut keys: Vec<&str> = Vec::new();
        for e in emotes {
            if !map.contains_key(&e.text) {
                let url = e.gif_url.clone().unwrap_or_else(|| e.url.clone());
                map.insert(e.text.clone(), (url, e.size));
                keys.push(&e.text);
            }
        }
        let mut pattern = URL_PATTERN.to_owned();
        for k in &keys {
            pattern.push('|');
            pattern.push_str(&regex::escape(k));
        }
        let regex = Regex::new(&pattern).unwrap_or_else(|_| url_only());
        Self { regex, emotes: map }
    }

    /// 切一段正文。拼起来等于原文。
    #[must_use]
    pub fn segment(&self, text: &str) -> Vec<TextSegment> {
        let mut out = Vec::new();
        let mut last = 0;
        for m in self.regex.find_iter(text) {
            if m.start() > last {
                out.push(plain(&text[last..m.start()]));
            }
            let s = m.as_str();
            // 基线按「是不是以 `[` 开头」分辨表情与链接，不是按命中了哪个
            // 分支——原样照抄，表情原文不以 `[` 开头时也会被当成链接。
            if s.starts_with('[') {
                match self.emotes.get(s) {
                    Some((url, size)) => out.push(TextSegment {
                        kind: TextSegmentKind::Emote,
                        text: s.to_owned(),
                        emote_url: Some(url.clone()),
                        emote_size: *size,
                    }),
                    None => out.push(plain(s)),
                }
            } else {
                out.push(TextSegment {
                    kind: TextSegmentKind::Link,
                    text: s.to_owned(),
                    ..TextSegment::default()
                });
            }
            last = m.end();
        }
        if last < text.len() {
            out.push(plain(&text[last..]));
        }
        out
    }
}

fn plain(s: &str) -> TextSegment {
    TextSegment {
        kind: TextSegmentKind::Plain,
        text: s.to_owned(),
        ..TextSegment::default()
    }
}

#[allow(clippy::expect_used)]
fn url_only() -> Regex {
    Regex::new(URL_PATTERN).expect("URL 正则是常量")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn emote(text: &str, url: &str, gif: Option<&str>, size: i32) -> ImEmote {
        ImEmote {
            text: text.to_owned(),
            url: url.to_owned(),
            size,
            gif_url: gif.map(str::to_owned),
        }
    }

    #[test]
    fn text_is_split_into_links_emotes_and_plain() {
        let s = TextSegmenter::new(&[
            emote("[笑]", "https://e/1.png", None, 1),
            emote("[哭]", "https://e/2.png", Some("https://e/2.gif"), 2),
            emote("[笑]", "https://e/dup.png", None, 9),
        ]);
        let segs = s.segment("看 https://b23.tv/x [笑][哭][未知]");
        let kinds: Vec<_> = segs.iter().map(|s| (s.kind, s.text.as_str())).collect();
        assert_eq!(
            kinds,
            vec![
                (TextSegmentKind::Plain, "看 "),
                (TextSegmentKind::Link, "https://b23.tv/x"),
                (TextSegmentKind::Plain, " "),
                (TextSegmentKind::Emote, "[笑]"),
                (TextSegmentKind::Emote, "[哭]"),
                (TextSegmentKind::Plain, "[未知]"),
            ]
        );
        // 同名取第一个；有 gif 用 gif。
        assert_eq!(segs[3].emote_url.as_deref(), Some("https://e/1.png"));
        assert_eq!(segs[3].emote_size, 1);
        assert_eq!(segs[4].emote_url.as_deref(), Some("https://e/2.gif"));
    }

    #[test]
    fn segments_join_back_to_the_original() {
        let s = TextSegmenter::new(&[]);
        let text = "a http://x.y/z b";
        let joined: String = s.segment(text).into_iter().map(|s| s.text).collect();
        assert_eq!(joined, text);
    }

    #[test]
    fn share_v2_type_names_follow_the_baseline_table() {
        assert_eq!(share_v2_type_name(Some(2)), Some("相簿"));
        assert_eq!(share_v2_type_name(Some(5)), Some("视频"));
        assert_eq!(share_v2_type_name(Some(6)), Some("专栏"));
        assert_eq!(share_v2_type_name(Some(11)), Some("动态"));
        assert_eq!(share_v2_type_name(Some(16)), None);
        assert_eq!(share_v2_type_name(None), None);
        assert_eq!(author_line("UP", Some("视频")), "UP · 视频");
        assert_eq!(author_line("UP", None), "UP");
    }

    #[test]
    fn sub_card_without_bvid_opens_as_web() {
        let t = sub_card_target("https://www.bilibili.com/video/BV1xx411c7mD?p=1", Some("c"));
        assert_eq!(t.kind, MsgTargetKind::Video);
        assert_eq!(t.bvid.as_deref(), Some("BV1xx411c7mD"));
        assert_eq!(t.cover.as_deref(), Some("c"));
        let t = sub_card_target("https://example.com/a", None);
        assert_eq!(t.kind, MsgTargetKind::Web);
        assert_eq!(t.url.as_deref(), Some("https://example.com/a"));
    }
}
