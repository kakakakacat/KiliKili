//! 图文混排：文字里夹着表情图（#385）。
//!
//! Slint 的 `StyledText` 不能在行内放图片。这里的做法相当于 Android 自定义
//! View 的 onMeasure / onLayout：Rust 用 parley（Slint 自己排字用的同一个库、
//! 同一个版本、同一套系统字体）把文字和表情占位（parley 的 `InlineBox`，对应
//! Android 的 `ImageSpan`）一起按给定宽度换行，算出每一行里每段文字、每个
//! 表情的坐标；Slint 只按坐标摆 `StyledText`（单行）与 `Image`。链接、深浅色、
//! 高分屏缩放仍由 Slint 管。
//!
//! 两边量出来的字宽要一致，所以排版参数照抄 Slint（`i-slint-core` 的
//! `textlayout/sharedparley/shaping.rs`）：字体族 `system-ui, sans-serif`，行高
//! 是首选字体的自然行高比（`(ascent + descent + leading) / em`），换行规则
//! `WordBreak::Normal` + `OverflowWrap::Anywhere`。对不上时的表现是某行文字比
//! 算的略宽：每段文字的框多留了 [`SLACK`]，最坏是与后面的表情挤近一点，不会
//! 被截掉或折行。
//!
//! 只有带表情的正文走这里；纯文字仍是一整块 `StyledText`，由 Slint 自己换行。

use std::borrow::Cow;
use std::cell::RefCell;
use std::ops::Range;

use parley::fontique::GenericFamily;
use parley::style::{FontFamily, FontFamilyName, FontWeight, LineHeight, OverflowWrap, WordBreak};
use parley::{
    FontContext, InlineBox, InlineBoxKind, Layout, LayoutContext, PositionedLayoutItem,
    StyleProperty, VerticalAlign,
};

/// 每段文字的框比量出来的宽多留的余量（逻辑像素），见模块文档。
const SLACK: f32 = 4.0;

/// 正文的一段。
#[derive(Debug, Clone, PartialEq)]
pub enum Span {
    Text {
        text: String,
        /// 可点：`kk:N` 链接的 N。
        link: Option<usize>,
        bold: bool,
    },
    /// 表情：显示地址与边长（逻辑像素）。
    Emote { url: String, size: f32 },
}

/// 排好的一块。
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub kind: PieceKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PieceKind {
    /// 一行里的一段文字，已拼成 CommonMark。
    Text(String),
    /// 表情的显示地址。
    Emote(String),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Flow {
    pub pieces: Vec<Piece>,
    pub height: f32,
}

pub fn has_emote(spans: &[Span]) -> bool {
    spans.iter().any(|s| matches!(s, Span::Emote { .. }))
}

/// 整段拼成 CommonMark（表情丢掉；带表情的正文请用 [`layout`]）。
pub fn markdown(spans: &[Span]) -> String {
    let mut out = String::new();
    for span in spans {
        if let Span::Text { text, link, bold } = span {
            push_markdown(&mut out, text, *link, *bold);
        }
    }
    out
}

fn push_markdown(out: &mut String, text: &str, link: Option<usize>, bold: bool) {
    if text.is_empty() {
        return;
    }
    // 只有真在行首（整段开头或硬换行之后）的空格才要保住。
    let line_start = out.is_empty() || out.ends_with('\n');
    let body = escape(text, line_start);
    match (link, bold) {
        (Some(n), _) => out.push_str(&format!("[{body}](kk:{n})")),
        (None, true) => out.push_str(&format!("**{body}**")),
        (None, false) => out.push_str(&body),
    }
}

/// 把用户文本转成 CommonMark 里的字面文本。
///
/// - 所有 ASCII 标点前加反斜杠（CommonMark 允许转义任意 ASCII 标点），于是
///   `*`、`_`、`[`、`<`、`#`、行首的 `-` / `1.` / `>` 都不再是标记；
/// - 换行写成硬换行（`\` + 换行），否则会被并成一个空格；
/// - 行首空格换成不换行空格，否则缩进四格会变成代码块、少于四格会被吃掉。
///
/// `line_start`：`text` 是不是从行首开始。
fn escape(text: &str, mut line_start: bool) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for c in text.chars() {
        match c {
            '\n' => {
                out.push_str("\\\n");
                line_start = true;
                continue;
            }
            '\r' => continue,
            ' ' | '\t' if line_start => out.push('\u{a0}'),
            c if c.is_ascii_punctuation() => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
        if c != ' ' && c != '\t' {
            line_start = false;
        }
    }
    out
}

struct Engine {
    fonts: FontContext,
    layouts: LayoutContext<()>,
    /// `(字号, 行高比, 单行文字的基线距顶)`，按字号缓存。
    metrics: Vec<(f32, f32, f32)>,
}

thread_local! {
    // 系统字体扫描要几十到上百毫秒，整个进程只做一次（第一条带表情的评论时）。
    static ENGINE: RefCell<Option<Engine>> = const { RefCell::new(None) };
}

const FAMILIES: &[FontFamilyName<'static>] = &[
    FontFamilyName::Generic(GenericFamily::SystemUi),
    FontFamilyName::Generic(GenericFamily::SansSerif),
];

impl Engine {
    fn new() -> Self {
        Self {
            fonts: FontContext::new(),
            layouts: LayoutContext::new(),
            metrics: Vec::new(),
        }
    }

    /// 同 Slint：行高 = 首选字体的自然行高比 × 字号。用拉丁字母量，量到的
    /// 就是 `system-ui` 首选的那个字体，与 Slint 不带字符查字体的结果一致。
    fn metrics(&mut self, font_size: f32) -> (f32, f32) {
        if let Some(&(_, ratio, baseline)) = self.metrics.iter().find(|m| m.0 == font_size) {
            return (ratio, baseline);
        }
        let probe = |engine: &mut Self, line_height: Option<LineHeight>| {
            let mut b = engine
                .layouts
                .ranged_builder(&mut engine.fonts, "a", 1.0, false);
            b.push_default(FontFamily::List(Cow::Borrowed(FAMILIES)));
            b.push_default(StyleProperty::FontSize(font_size));
            if let Some(lh) = line_height {
                b.push_default(StyleProperty::LineHeight(lh));
            }
            let mut layout: Layout<()> = b.build("a");
            layout.break_all_lines(None);
            layout
                .lines()
                .next()
                .map(|l| (l.metrics().line_height, l.metrics().baseline))
                .unwrap_or((font_size * 1.2, font_size))
        };
        let (natural, _) = probe(self, None);
        let ratio = natural / font_size;
        let (_, baseline) = probe(self, Some(LineHeight::FontSizeRelative(ratio)));
        self.metrics.push((font_size, ratio, baseline));
        (ratio, baseline)
    }
}

/// 按宽度 `width` 排版。`max_lines` 为 `Some(n)` 时只留前 n 行（楼中楼预览）。
pub fn layout(spans: &[Span], font_size: f32, width: f32, max_lines: Option<usize>) -> Flow {
    ENGINE.with_borrow_mut(|engine| {
        let engine = engine.get_or_insert_with(Engine::new);
        layout_with(engine, spans, font_size, width, max_lines)
    })
}

fn layout_with(
    engine: &mut Engine,
    spans: &[Span],
    font_size: f32,
    width: f32,
    max_lines: Option<usize>,
) -> Flow {
    let (ratio, text_baseline) = engine.metrics(font_size);
    let line_height = ratio * font_size;

    // 文字拼成一串；表情不占字符，只在它的位置插一个 InlineBox。
    let mut text = String::new();
    let mut ranges: Vec<(Range<usize>, usize)> = Vec::new(); // 文字段在串里的范围 → spans 下标
    let mut boxes: Vec<(usize, f32, &str)> = Vec::new(); // (位置, 边长, 地址)
    for (i, span) in spans.iter().enumerate() {
        match span {
            Span::Text { text: t, .. } => {
                let start = text.len();
                text.push_str(t);
                ranges.push((start..text.len(), i));
            }
            Span::Emote { url, size } => boxes.push((text.len(), *size, url)),
        }
    }

    let mut b = engine
        .layouts
        .ranged_builder(&mut engine.fonts, &text, 1.0, false);
    b.push_default(FontFamily::List(Cow::Borrowed(FAMILIES)));
    b.push_default(StyleProperty::FontSize(font_size));
    b.push_default(StyleProperty::LineHeight(LineHeight::FontSizeRelative(
        ratio,
    )));
    b.push_default(StyleProperty::WordBreak(WordBreak::Normal));
    b.push_default(StyleProperty::OverflowWrap(OverflowWrap::Anywhere));
    for (range, i) in &ranges {
        if let Span::Text { bold: true, .. } = spans[*i] {
            b.push(StyleProperty::FontWeight(FontWeight::BOLD), range.clone());
        }
    }
    for (id, (index, size, _)) in boxes.iter().enumerate() {
        b.push_inline_box(InlineBox {
            id: id as u64,
            kind: InlineBoxKind::InFlow,
            index: *index,
            width: *size,
            height: *size,
            baseline: None,
            vertical_align: VerticalAlign::MIDDLE,
        });
    }
    let mut layout: Layout<()> = b.build(&text);
    layout.break_all_lines(Some(width.max(1.0)));

    let mut flow = Flow::default();
    for (n, line) in layout.lines().enumerate() {
        if max_lines.is_some_and(|max| n >= max) {
            break;
        }
        let metrics = line.metrics();
        let line_range = line.text_range();
        let text_y = metrics.baseline - text_baseline;
        // 一行按表情切成几段文字：段的范围由表情位置切行的范围得到，段的
        // x 取段里第一个字形串的起点。
        let mut chunk_x: Option<f32> = None;
        let mut chunk_end_x = 0.0_f32;
        let mut cut = line_range.start;
        let flush = |flow: &mut Flow, x: Option<f32>, end_x: f32, range: Range<usize>| {
            let Some(x) = x else { return };
            let range = trim_newlines(&text, range);
            if range.is_empty() {
                return;
            }
            let md = chunk_markdown(spans, &ranges, range);
            if md.is_empty() {
                return;
            }
            flow.pieces.push(Piece {
                x,
                y: text_y,
                w: (end_x - x).max(0.0) + SLACK,
                h: line_height,
                kind: PieceKind::Text(md),
            });
        };
        for item in line.items() {
            match item {
                PositionedLayoutItem::GlyphRun(run) => {
                    chunk_x.get_or_insert(run.offset());
                    chunk_end_x = run.offset() + run.advance();
                }
                PositionedLayoutItem::InlineBox(ib) => {
                    let Some(&(index, _, url)) =
                        usize::try_from(ib.id).ok().and_then(|i| boxes.get(i))
                    else {
                        continue;
                    };
                    flush(&mut flow, chunk_x.take(), chunk_end_x, cut..index);
                    cut = index;
                    flow.pieces.push(Piece {
                        x: ib.x,
                        y: ib.y,
                        w: ib.width,
                        h: ib.height,
                        kind: PieceKind::Emote(url.to_owned()),
                    });
                }
            }
        }
        flush(&mut flow, chunk_x.take(), chunk_end_x, cut..line_range.end);
        flow.height += metrics.line_height;
    }
    flow
}

fn trim_newlines(text: &str, mut range: Range<usize>) -> Range<usize> {
    let bytes = text.as_bytes();
    while range.end > range.start && matches!(bytes[range.end - 1], b'\n' | b'\r') {
        range.end -= 1;
    }
    while range.start < range.end && matches!(bytes[range.start], b'\n' | b'\r') {
        range.start += 1;
    }
    range
}

/// 一行里 `range` 这一截文字拼成 CommonMark：与哪些段相交，就按那些段的
/// 样式输出相交的部分。
fn chunk_markdown(spans: &[Span], ranges: &[(Range<usize>, usize)], range: Range<usize>) -> String {
    let mut out = String::new();
    for (r, i) in ranges {
        let start = r.start.max(range.start);
        let end = r.end.min(range.end);
        if start >= end {
            continue;
        }
        if let Span::Text { text, link, bold } = &spans[*i] {
            push_markdown(
                &mut out,
                &text[start - r.start..end - r.start],
                *link,
                *bold,
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(t: &str) -> Span {
        Span::Text {
            text: t.to_owned(),
            link: None,
            bold: false,
        }
    }

    fn emote() -> Span {
        Span::Emote {
            url: "e".to_owned(),
            size: 20.0,
        }
    }

    #[test]
    fn escaped_text_parses_back_to_itself() {
        for raw in [
            "普通文本",
            "*加粗* _斜体_ `代码` [链接](x) <b>标签</b> &amp;",
            "# 标题\n- 列表\n1. 有序\n> 引用",
            "    缩进四格\n\n空行之后",
            "反斜杠 \\ 结尾\\",
            "(h:)mm:ss 12:34 ~删除线~ | 表格 |",
        ] {
            let md = escape(raw, true);
            assert!(
                slint::StyledText::from_markdown(&md).is_ok(),
                "转义后应当能解析：{raw:?} → {md:?}"
            );
        }
    }

    #[test]
    fn newlines_become_hard_breaks_and_indent_is_kept() {
        assert_eq!(escape("a\n  b", true), "a\\\n\u{a0}\u{a0}b");
        assert_eq!(escape("1.", true), "1\\.");
        assert_eq!(escape(" 看", false), " 看");
    }

    #[test]
    fn chunk_keeps_link_and_bold_of_the_part_it_covers() {
        let spans = vec![
            Span::Text {
                text: "置顶".into(),
                link: None,
                bold: true,
            },
            text(" 看"),
            Span::Text {
                text: "BV1xx".into(),
                link: Some(3),
                bold: false,
            },
        ];
        let ranges = vec![(0..6, 0), (6..10, 1), (10..15, 2)];
        assert_eq!(
            chunk_markdown(&spans, &ranges, 3..12),
            "**顶** 看[BV](kk:3)"
        );
    }

    #[test]
    fn emotes_flow_inline_and_wrap() {
        // 一行放得下：文字、表情、文字在同一行，表情夹在两段文字中间。
        let flow = layout(&[text("哈哈"), emote(), text("好")], 14.0, 400.0, None);
        let kinds: Vec<_> = flow
            .pieces
            .iter()
            .map(|p| match &p.kind {
                PieceKind::Text(t) => t.clone(),
                PieceKind::Emote(_) => "<e>".to_owned(),
            })
            .collect();
        assert_eq!(kinds, ["哈哈", "<e>", "好"]);
        let (a, e, b) = (&flow.pieces[0], &flow.pieces[1], &flow.pieces[2]);
        assert!(a.x < e.x && e.x < b.x, "{flow:?}");
        assert!(e.x >= a.x + a.w - SLACK - 0.5, "表情在文字之后：{flow:?}");
        assert!(flow.height >= 20.0);

        // 窄到一行只放几个字：表情跟在折行后的最后几个字后面，而不是整段之后另起一行。
        let long = "一二三四五六七八九十".repeat(3);
        let flow = layout(&[text(&long), emote()], 14.0, 100.0, None);
        let (Some(e), Some(last_text)) = (
            flow.pieces
                .iter()
                .find(|p| matches!(p.kind, PieceKind::Emote(_))),
            flow.pieces
                .iter()
                .rfind(|p| matches!(p.kind, PieceKind::Text(_))),
        ) else {
            panic!("应当有文字也有表情：{flow:?}");
        };
        assert!(flow.pieces.len() > 3, "应当折成多行：{flow:?}");
        assert!(
            (e.y + e.h / 2.0 - (last_text.y + last_text.h / 2.0)).abs() < 8.0,
            "表情与最后一行文字同一行：{flow:?}"
        );
    }

    #[test]
    fn max_lines_cuts_the_rest() {
        let long = "一二三四五六七八九十".repeat(6);
        let all = layout(&[text(&long), emote()], 14.0, 100.0, None);
        let two = layout(&[text(&long), emote()], 14.0, 100.0, Some(2));
        assert!(two.pieces.len() == 2 && all.pieces.len() > 2, "{two:?}");
        assert!(two.height < all.height);
    }
}
