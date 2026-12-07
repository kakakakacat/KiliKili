//! 评论正文的行内排版（#384）：共用 Slint 字体集合，计算单行片段与点击矩形。
//!
//! 表情（#385）是行内的一个方块：片段文字是一个对象替换符 U+FFFC（断行规则
//! 允许它前后折行），宽高都是表情边长；所在行按最高的表情加高，文字与表情在
//! 行内竖直居中（同基线 `PlaceholderAlignment.middle`）。

// 用 `super::` 而不是 `crate::`：`src/qa/reply_text.rs` 用 `#[path]` 把本文件
// 再编一份，挂在它自己用 `slint!` 声明的测试窗口下面，那份的 `super` 是测试模块。
use super::{AppWindow, ReplyTextEngine, ReplyTextLayout, ReplyTextRun, ReplyTextSpan};
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel};

/// 表情片段的占位文字。
pub const EMOTE_TEXT: &str = "\u{fffc}";

/// 没有表情的片段（详情页简介 #531、`src/qa/reply_text.rs`）。
pub fn model(spans: Vec<Span>) -> ModelRc<ReplyTextSpan> {
    model_with_images(spans, |_| None)
}

/// 同 [`model`]，表情图已在缓存里的（`image` 按地址查）直接填上。
pub fn model_with_images(
    spans: Vec<Span>,
    image: impl Fn(&str) -> Option<Image>,
) -> ModelRc<ReplyTextSpan> {
    ModelRc::new(VecModel::from(
        spans
            .into_iter()
            .map(|s| {
                let (emote_size, emote, emote_url) = match s.emote {
                    Some(e) => (e.size, image(&e.url).unwrap_or_default(), e.url.into()),
                    None => (0., Image::default(), Default::default()),
                };
                ReplyTextSpan {
                    text: s.text.into(),
                    link: s.link.into(),
                    bold: s.bold,
                    emote_size,
                    emote,
                    emote_url,
                    color: argb(s.style.color),
                    dark_color: argb(s.style.dark_color),
                    italic: s.style.italic,
                    strike: s.style.strike,
                }
            })
            .collect::<Vec<_>>(),
    ))
}

/// `None` 是透明色，界面据此回到默认色。
fn argb(c: Option<u32>) -> slint::Color {
    c.map_or(
        slint::Color::from_argb_encoded(0),
        slint::Color::from_argb_encoded,
    )
}

fn from_argb(c: slint::Color) -> Option<u32> {
    (c.alpha() > 0).then(|| c.as_argb_encoded())
}

/// 一张表情图回来了：填进用到它的片段，返回是否填了。只改图，排版不变。
pub fn paint(model: &ModelRc<ReplyTextSpan>, url: &str, image: &Image) -> bool {
    let mut hit = false;
    for i in 0..model.row_count() {
        if let Some(mut s) = model.row_data(i)
            && s.emote_size > 0.
            && s.emote_url.as_str() == url
        {
            s.emote = image.clone();
            model.set_row_data(i, s);
            hit = true;
        }
    }
    hit
}

pub fn install(app: &AppWindow) {
    // 不能另建隐藏 Window 测字：Android 后端复用唯一窗口，会替换宿主的 item tree。
    // 使用 Slint 公开的、按版本隔离的 Fontique 接口；Parley 与 Slint 同为 0.12。
    // 自己的 FontContext 也避免在 Slint 布局回调里重借渲染器的字体上下文。
    let mut fonts = parley::FontContext {
        collection: slint::fontique_012::shared_collection(),
        ..Default::default()
    };
    let mut shaping = parley::LayoutContext::<()>::new();
    app.global::<ReplyTextEngine>().on_layout(
        move |spans, width, max_lines, family, size, align| {
            let spans = spans
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let emote = (s.emote_size > 0.).then(|| Emote {
                        url: String::new(),
                        size: s.emote_size,
                        source: i,
                    });
                    Span {
                        text: if emote.is_some() {
                            EMOTE_TEXT.into()
                        } else {
                            s.text.into()
                        },
                        link: s.link.into(),
                        bold: s.bold,
                        emote,
                        style: SpanStyle {
                            color: from_argb(s.color),
                            dark_color: from_argb(s.dark_color),
                            italic: s.italic,
                            strike: s.strike,
                        },
                    }
                })
                .collect();
            let mut cache = std::collections::HashMap::new();
            let mut flow = layout(
                spans,
                width,
                usize::try_from(max_lines).unwrap_or(0),
                |text, bold| {
                    *cache.entry((text.to_owned(), bold)).or_insert_with(|| {
                        use parley::style::{FontFamily, FontFamilyName, GenericFamily};
                        let mut families = Vec::new();
                        if !family.is_empty() {
                            families.push(FontFamilyName::named(family.as_str()));
                        }
                        families.extend([
                            FontFamilyName::Generic(GenericFamily::SystemUi),
                            FontFamilyName::Generic(GenericFamily::SansSerif),
                        ]);
                        let mut builder = shaping.ranged_builder(&mut fonts, text, 1., false);
                        builder.push_default(parley::StyleProperty::FontFamily(FontFamily::List(
                            families.into(),
                        )));
                        builder.push_default(parley::StyleProperty::FontSize(size));
                        builder.push_default(parley::StyleProperty::FontWeight(
                            parley::FontWeight::new(if bold { 700. } else { 400. }),
                        ));
                        let mut measured = builder.build(text);
                        measured.break_all_lines(None);
                        (measured.full_width(), measured.height())
                    })
                },
            );
            align_lines(&mut flow, width, align);
            ReplyTextLayout {
                truncated: flow.truncated,
                content_width: flow.runs.iter().map(|r| r.x + r.width).fold(0., f32::max),
                height: flow.height,
                line_height: flow.line_height,
                runs: ModelRc::new(VecModel::from(
                    flow.runs
                        .into_iter()
                        .map(|r| ReplyTextRun {
                            text: if r.span.emote.is_some() {
                                Default::default()
                            } else {
                                directional_text(&r.span.text, r.rtl).into()
                            },
                            link: r.span.link.into(),
                            bold: r.span.bold,
                            color: argb(r.span.style.color),
                            dark_color: argb(r.span.style.dark_color),
                            italic: r.span.style.italic,
                            strike: r.span.style.strike,
                            x: r.x,
                            y: r.y,
                            width: r.width,
                            height: r.height,
                            hit_width: r.hit_width,
                            hit_x: r.hit_x,
                            emote: r
                                .span
                                .emote
                                .and_then(|e| i32::try_from(e.source).ok())
                                .unwrap_or(-1),
                        })
                        .collect::<Vec<_>>(),
                )),
            }
        },
    );
}

/// 按行对齐（#495 图文段落的 `align`）：1 居中、2 靠右，其余不动。
pub fn align_lines(flow: &mut Flow, width: f32, align: i32) {
    if align != 1 && align != 2 {
        return;
    }
    let mut start = 0;
    while start < flow.runs.len() {
        let y = flow.runs[start].y;
        let top = y + flow.runs[start].height;
        let mut end = start;
        // 同一行的片段：竖直区间相交（表情与文字高度不同、各自居中）。
        while end < flow.runs.len()
            && flow.runs[end].y < top
            && flow.runs[end].y + flow.runs[end].height > y
        {
            end += 1;
        }
        let end = end.max(start + 1);
        let right = flow.runs[start..end]
            .iter()
            .map(|r| r.x + r.hit_x + r.hit_width)
            .fold(0., f32::max);
        let shift = (width - right).max(0.) / if align == 1 { 2. } else { 1. };
        for r in &mut flow.runs[start..end] {
            r.x += shift;
        }
        start = end;
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Span {
    pub text: String,
    pub link: String,
    pub bold: bool,
    /// 表情（#385）；此时 `text` 是 [`EMOTE_TEXT`]。
    pub emote: Option<Emote>,
    /// 图文正文（#495）的颜色、斜体、删除线；评论不用，全是默认。
    pub style: SpanStyle,
}

/// 片段的附加样式（#495）。只影响绘制，不参与测宽（斜体与正体等宽近似）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SpanStyle {
    /// 浅色 / 深色主题下的文字颜色（ARGB，`None` 用默认色）。
    pub color: Option<u32>,
    pub dark_color: Option<u32>,
    pub italic: bool,
    pub strike: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Emote {
    /// 图片地址（建模型用，排版不看）。
    pub url: String,
    /// 边长，逻辑像素。
    pub size: f32,
    /// 排版输入里的片段下标，界面据此找图。
    pub source: usize,
}

impl Span {
    pub fn emote(url: String, size: f32) -> Self {
        Self {
            text: EMOTE_TEXT.into(),
            emote: Some(Emote {
                url,
                size,
                source: 0,
            }),
            ..Self::default()
        }
    }
}

/// 一段（或其中一截）的宽度：表情按边长，文字实测。
fn width_of(span: &Span, text: &str, measure: &mut impl FnMut(&str, bool) -> (f32, f32)) -> f32 {
    match &span.emote {
        Some(e) if !text.is_empty() => e.size,
        Some(_) => 0.,
        None => measure(text, span.bold).0,
    }
}

/// 两段能否并成一段（表情不并）。
fn same_style(a: &Span, b: &Span) -> bool {
    a.emote.is_none()
        && b.emote.is_none()
        && a.link == b.link
        && a.bold == b.bold
        && a.style == b.style
}

pub fn paragraphs(spans: Vec<Span>) -> Vec<Vec<Span>> {
    let mut lines = Vec::new();
    let mut current = Vec::new();
    let mut after_cr = false;
    for span in spans {
        let mut start = 0;
        for (offset, ch) in span.text.char_indices() {
            if matches!(ch, '\r' | '\n' | '\u{85}' | '\u{2028}' | '\u{2029}') {
                append(&span, &span.text[start..offset], &mut current);
                if !(ch == '\n' && after_cr) {
                    lines.push(std::mem::take(&mut current));
                }
                after_cr = ch == '\r';
                start = offset + ch.len_utf8();
            } else {
                after_cr = false;
            }
        }
        append(&span, &span.text[start..], &mut current);
    }
    lines.push(current);
    lines.into_iter().map(normalize_paragraph).collect()
}

fn append(style: &Span, text: &str, out: &mut Vec<Span>) {
    if !text.is_empty() {
        out.push(Span {
            text: text.into(),
            link: style.link.clone(),
            bold: style.bold,
            emote: style.emote.clone(),
            style: style.style,
        });
    }
}

fn normalize_paragraph(spans: Vec<Span>) -> Vec<Span> {
    use unicode_segmentation::UnicodeSegmentation;
    let text: String = spans.iter().map(|s| s.text.as_str()).collect();
    let mut normalized: Vec<Span> = Vec::new();
    let ends = text.grapheme_indices(true).map(|(i, g)| i + g.len());
    for pieces in split_units(&spans, ends) {
        let Some(first) = pieces.first() else {
            continue;
        };
        // 组合符或 ZWJ 不能独立整形；跨样式字素沿用首字符的样式与动作。
        let text: String = pieces.iter().map(|s| s.text.as_str()).collect();
        if let Some(previous) = normalized.last_mut()
            && same_style(previous, first)
        {
            previous.text.push_str(&text);
        } else {
            normalized.push(Span {
                text,
                link: first.link.clone(),
                bold: first.bold,
                emote: first.emote.clone(),
                style: first.style,
            });
        }
    }
    split_units(
        &normalized,
        unicode_linebreak::linebreaks(&text).map(|(end, _)| end),
    )
    .into_iter()
    .flatten()
    .collect()
}

#[derive(Debug)]
pub struct Run {
    pub span: Span,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    /// 文字为行高，表情为边长。
    pub height: f32,
    pub hit_width: f32,
    pub hit_x: f32,
    pub rtl: bool,
    pub source_start: usize,
}

#[derive(Debug, Default)]
pub struct Flow {
    pub runs: Vec<Run>,
    pub height: f32,
    pub line_height: f32,
    /// 超过 `max_lines` 被截掉了（评论折叠行数的「查看更多」，#621）。
    pub truncated: bool,
}

/// 每个输出都是单行 Text，命中宽度不包含尾随空白。
/// `measure` 由宿主提供真实字体度量，单测可传确定性的度量函数。
pub fn layout(
    spans: Vec<Span>,
    width: f32,
    max_lines: usize,
    mut measure: impl FnMut(&str, bool) -> (f32, f32),
) -> Flow {
    use unicode_segmentation::UnicodeSegmentation;
    if width <= 0. || !width.is_finite() {
        return Flow::default();
    }
    let paragraphs = paragraphs(spans);
    let base_height = measure("Mg国", false).1;
    let line_height = paragraphs
        .iter()
        .flatten()
        .filter(|s| s.emote.is_none())
        .map(|s| measure(&s.text, s.bold).1)
        .fold(base_height, f32::max)
        .max(1.);
    let mut flow = Flow {
        line_height,
        ..Flow::default()
    };
    let mut x = 0.;
    let mut line = 0;
    for (paragraph_index, spans) in paragraphs.into_iter().enumerate() {
        if paragraph_index > 0 {
            x = 0.;
            line += 1;
        }
        let run_start = flow.runs.len();
        let mut source_offset = 0;
        let text: String = spans.iter().map(|s| s.text.as_str()).collect();
        let breaks = unicode_linebreak::linebreaks(&text).map(|(end, _)| end);
        for unit in split_units(&spans, breaks) {
            let unit_width = visible_width(&unit, &mut measure);
            // 常规换行只在完整段落的 Unicode 断点发生，样式边界不提供断点。
            let units = if unit_width > width {
                let text: String = unit.iter().map(|s| s.text.as_str()).collect();
                let ends = text.grapheme_indices(true).map(|(i, g)| i + g.len());
                split_units(&unit, ends)
            } else {
                vec![unit]
            };
            for unit in units {
                let mut piece_offset = source_offset;
                source_offset += unit.iter().map(|s| s.text.len()).sum::<usize>();
                let w = visible_width(&unit, &mut measure);
                if x > 0. && x + w > width + 0.01 {
                    x = 0.;
                    line += 1;
                }
                if max_lines > 0 && line >= max_lines {
                    flow.truncated = true;
                    continue;
                }
                for span in unit {
                    let source_start = piece_offset;
                    piece_offset += span.text.len();
                    // 软换行分隔空格留在本行，超出右边缘的部分不搬到下一行。
                    // 显式段首缩进和 NBSP 仍按普通文本保留。
                    let w = width_of(&span, &span.text, &mut measure).min((width - x).max(0.));
                    let hit_width = width_of(&span, span.text.trim_end(), &mut measure).min(w);
                    flow.runs.push(Run {
                        span,
                        x,
                        // 先记行号，排完再按各行高度换成坐标。
                        y: line as f32,
                        width: w,
                        height: line_height,
                        hit_width,
                        hit_x: 0.,
                        rtl: false,
                        source_start,
                    });
                    x += w;
                }
            }
        }
        let paragraph_runs = flow.runs.split_off(run_start);
        flow.runs
            .extend(visual_order(paragraph_runs, &text, width, &mut measure));
    }
    let lines = if max_lines > 0 {
        (line + 1).min(max_lines)
    } else {
        line + 1
    };
    // 有表情的行按最高的表情加高，行内各段竖直居中。
    let mut heights = vec![line_height; lines];
    for r in &flow.runs {
        if let Some(e) = &r.span.emote
            && let Some(h) = heights.get_mut(r.y as usize)
        {
            *h = h.max(e.size);
        }
    }
    let mut tops = Vec::with_capacity(lines);
    let mut top = 0.;
    for h in &heights {
        tops.push(top);
        top += h;
    }
    for r in &mut flow.runs {
        let i = (r.y as usize).min(lines - 1);
        let own = r.span.emote.as_ref().map_or(line_height, |e| e.size);
        r.y = tops[i] + (heights[i] - own) / 2.;
        r.height = own;
    }
    flow.height = top;
    flow
}

/// Text 自己只知道一个片段的方向；段落级的视觉顺序必须在分配坐标前确定。
fn visual_order(
    runs: Vec<Run>,
    text: &str,
    width: f32,
    measure: &mut impl FnMut(&str, bool) -> (f32, f32),
) -> Vec<Run> {
    let bidi = unicode_bidi::BidiInfo::new(text, None);
    if !bidi.has_rtl() {
        return runs;
    }
    let Some(paragraph) = bidi.paragraphs.first() else {
        return runs;
    };
    let mut out = Vec::new();
    let mut logical = runs.into_iter().peekable();
    while let Some(first) = logical.next() {
        let y = first.y;
        let mut line = vec![first];
        while logical.peek().is_some_and(|r| r.y == y) {
            if let Some(run) = logical.next() {
                line.push(run);
            }
        }
        let start = line[0].source_start;
        let end = line
            .last()
            .map_or(start, |r| r.source_start + r.span.text.len());
        let (levels, visual) = bidi.visual_runs(paragraph, start..end);
        let mut x = 0.;
        for range in visual {
            let rtl = levels[range.start].is_rtl();
            let mut offset = start;
            let mut pieces: Vec<Span> = Vec::new();
            for run in &line {
                let end = offset + run.span.text.len();
                let lo = range.start.max(offset);
                let hi = range.end.min(end);
                if lo < hi {
                    let part = &run.span.text[lo - offset..hi - offset];
                    if let Some(previous) = pieces.last_mut()
                        && same_style(previous, &run.span)
                    {
                        previous.text.push_str(part);
                    } else {
                        pieces.push(Span {
                            text: part.into(),
                            link: run.span.link.clone(),
                            bold: run.span.bold,
                            emote: run.span.emote.clone(),
                            style: run.span.style,
                        });
                    }
                }
                offset = end;
            }
            if rtl {
                pieces.reverse();
            }
            for span in pieces {
                let w = if span.emote.is_some() {
                    width_of(&span, &span.text, measure)
                } else {
                    measure(&directional_text(&span.text, rtl), span.bold).0
                }
                .min((width - x).max(0.));
                let hit_width = if span.emote.is_some() {
                    w
                } else {
                    measure(&directional_text(span.text.trim_end(), rtl), span.bold)
                        .0
                        .min(w)
                };
                out.push(Run {
                    height: line[0].height,
                    span,
                    x,
                    y,
                    width: w,
                    hit_width,
                    hit_x: if rtl { w - hit_width } else { 0. },
                    rtl,
                    source_start: range.start,
                });
                x += w;
            }
        }
    }
    out
}

fn directional_text(text: &str, rtl: bool) -> String {
    // 可见片段不能重新猜方向，尤其括号需继承整段解析出的镜像方向。
    format!(
        "{}{}\u{2069}",
        if rtl { '\u{2067}' } else { '\u{2066}' },
        text
    )
}

/// 只扣除普通折行分隔符，NBSP 等不可断空白不在此列。
fn visible_width(unit: &[Span], measure: &mut impl FnMut(&str, bool) -> (f32, f32)) -> f32 {
    let mut trailing = true;
    let mut width = 0.;
    for span in unit.iter().rev() {
        let text = if trailing {
            span.text.trim_end_matches([' ', '\t'])
        } else {
            &span.text
        };
        trailing = trailing && text.is_empty();
        width += width_of(span, text, measure);
    }
    width
}

/// 完整段落的断点映射回样式片段；不会把样式边界误当换行机会。
fn split_units(spans: &[Span], ends: impl Iterator<Item = usize>) -> Vec<Vec<Span>> {
    let mut out = Vec::new();
    let mut index = 0;
    let mut span_start = 0;
    let mut start = 0;
    for end in ends {
        let mut unit = Vec::new();
        while let Some(span) = spans.get(index) {
            let span_end = span_start + span.text.len();
            let hi = end.min(span_end);
            if start < hi {
                unit.push(Span {
                    text: span.text[start - span_start..hi - span_start].into(),
                    link: span.link.clone(),
                    bold: span.bold,
                    emote: span.emote.clone(),
                    style: span.style,
                });
                start = hi;
            }
            if span_end > end {
                break;
            }
            index += 1;
            span_start = span_end;
            if span_end == end {
                break;
            }
        }
        if !unit.is_empty() {
            out.push(unit);
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn align_centers_and_right_aligns_each_line() {
        let measure = |t: &str, _| (10. * t.chars().count() as f32, 10.);
        let mut flow = layout(vec![plain("ab")], 100., 0, measure);
        align_lines(&mut flow, 100., 1);
        assert!((flow.runs[0].x - 40.).abs() < 0.01);
        let mut flow = layout(vec![plain("ab")], 100., 0, measure);
        align_lines(&mut flow, 100., 2);
        assert!((flow.runs[0].x - 80.).abs() < 0.01);
        let mut flow = layout(vec![plain("ab")], 100., 0, measure);
        align_lines(&mut flow, 100., 0);
        assert!(flow.runs[0].x.abs() < 0.01);
    }

    #[test]
    fn max_lines_marks_truncated() {
        let measure = |t: &str, _| (10. * t.chars().count() as f32, 10.);
        let three = || vec![plain("a\nb\nc")];
        assert!(layout(three(), 100., 2, measure).truncated);
        assert!(!layout(three(), 100., 3, measure).truncated);
        assert!(!layout(three(), 100., 0, measure).truncated);
    }

    fn plain(text: &str) -> Span {
        Span {
            text: text.into(),
            ..Span::default()
        }
    }

    fn texts(lines: &[Vec<Span>]) -> Vec<String> {
        lines
            .iter()
            .map(|line| line.iter().map(|s| s.text.as_str()).collect())
            .collect()
    }

    #[test]
    fn preserves_literal_text_and_indentation() {
        let raw = "    *粗体* _斜体_ [链接](x) <b>标签</b> &amp; \\ 👩‍👩‍👧‍👦 e\u{301}";
        let lines = paragraphs(vec![plain(raw)]);
        assert_eq!(texts(&lines), [raw]);
    }

    #[test]
    fn preserves_blank_lines_and_newlines_across_styles() {
        let lines = paragraphs(vec![plain("a\r"), plain("\n\nb\rc\n")]);
        assert_eq!(texts(&lines), ["a", "", "b", "c", ""]);
    }

    #[test]
    fn every_wrapped_piece_keeps_its_link_and_weight() {
        let lines = paragraphs(vec![Span {
            text: "@昵称 一个非常长的视频链接 👩‍👩‍👧‍👦 e\u{301}".into(),
            link: "kk:7".into(),
            bold: true,
            emote: None,
            style: SpanStyle::default(),
        }]);
        let pieces = &lines[0];
        assert!(pieces.len() > 2);
        assert!(pieces.iter().all(|s| s.link == "kk:7" && s.bold));
        assert!(pieces.iter().any(|s| s.text.contains("👩‍👩‍👧‍👦")));
        assert!(pieces.iter().any(|s| s.text.contains("e\u{301}")));
    }

    fn measured(text: &str, _bold: bool) -> (f32, f32) {
        use unicode_segmentation::UnicodeSegmentation;
        let visible: String = text
            .chars()
            .filter(|c| !matches!(c, '\u{2066}' | '\u{2067}' | '\u{2069}'))
            .collect();
        (visible.graphemes(true).count() as f32 * 10., 20.)
    }

    #[test]
    fn long_link_continues_inline_and_blank_tails_are_not_clickable() {
        let flow = layout(
            vec![
                Span {
                    text: "abcdefghij".into(),
                    link: "kk:7".into(),
                    bold: false,
                    emote: None,
                    style: SpanStyle::default(),
                },
                plain("后"),
                plain(" "),
            ],
            40.,
            0,
            measured,
        );
        assert_eq!(flow.height, 60.);
        assert_eq!(flow.runs.last().expect("应有输出片段").x, 20.);
        assert!(flow.runs.iter().all(|r| r.x + r.width <= 40.));
        let link_runs: Vec<_> = flow
            .runs
            .iter()
            .filter(|r| !r.span.link.is_empty())
            .collect();
        assert_eq!(link_runs.len(), 10);
        assert!(link_runs.iter().all(|r| r.span.link == "kk:7"));
        let blank = flow.runs.last().expect("应有输出片段");
        assert_eq!(blank.hit_width, 10.);
    }

    #[test]
    fn preview_omits_third_line_links_and_counts_empty_lines() {
        let flow = layout(
            vec![
                plain("第一行\n\n"),
                Span {
                    text: "隐藏链接".into(),
                    link: "kk:8".into(),
                    bold: false,
                    emote: None,
                    style: SpanStyle::default(),
                },
            ],
            100.,
            2,
            measured,
        );
        assert_eq!(flow.height, 40.);
        assert!(flow.runs.iter().all(|r| r.span.link.is_empty()));
    }

    #[test]
    fn word_breaks_are_computed_across_style_boundaries() {
        let flow = layout(
            vec![
                plain("a "),
                Span {
                    text: "ab".into(),
                    link: "kk:1".into(),
                    bold: false,
                    emote: None,
                    style: SpanStyle::default(),
                },
                plain("cd"),
            ],
            50.,
            0,
            measured,
        );
        assert_eq!(flow.runs[1].x, 0.);
        assert_eq!(flow.runs[1].y, 20.);
        assert_eq!(flow.runs[2].x, 20.);
    }

    #[test]
    fn resizing_reflows_without_splitting_graphemes() {
        let spans = vec![plain("👩‍👩‍👧‍👦e\u{301}中文")];
        let narrow = layout(spans.clone(), 10., 0, measured);
        assert_eq!(narrow.height, 80.);
        assert_eq!(narrow.runs[0].span.text, "👩‍👩‍👧‍👦");
        assert_eq!(narrow.runs[1].span.text, "e\u{301}");
        let wide = layout(spans, 100., 0, measured);
        assert_eq!(wide.height, 20.);
    }

    #[test]
    fn soft_wrap_consumes_separators_without_adding_a_blank_line() {
        let flow = layout(vec![plain("Hello world")], 50., 0, measured);
        assert_eq!(flow.height, 40.);
        let rendered: String = flow
            .runs
            .iter()
            .filter(|r| r.y == 20.)
            .map(|r| r.span.text.as_str())
            .collect();
        assert_eq!(rendered, "world");
    }

    #[test]
    fn rtl_direction_is_kept_for_brackets_on_a_soft_wrapped_line() {
        let flow = layout(vec![plain("שלום (abc)")], 50., 0, measured);
        let bracket = flow
            .runs
            .iter()
            .find(|r| r.span.text == "(")
            .expect("括号应独立于拉丁段");
        assert!(
            bracket.rtl,
            "括号必须继承完整段落的RTL方向，不能重新推断为LTR"
        );
        assert_eq!(bracket.y, 20.);
    }

    #[test]
    fn rtl_words_keep_visual_order_and_link_ids() {
        let flow = layout(
            vec![
                Span {
                    text: "שלום ".into(),
                    link: "kk:1".into(),
                    bold: false,
                    emote: None,
                    style: SpanStyle::default(),
                },
                Span {
                    text: "עולם".into(),
                    link: "kk:2".into(),
                    bold: false,
                    emote: None,
                    style: SpanStyle::default(),
                },
            ],
            200.,
            0,
            measured,
        );
        assert_eq!(flow.runs[0].span.link, "kk:2");
        assert_eq!(flow.runs[0].x, 0.);
        assert_eq!(flow.runs[1].span.link, "kk:1");
    }

    #[test]
    fn style_boundaries_do_not_split_a_grapheme() {
        let flow = layout(
            vec![
                plain("e"),
                Span {
                    text: "\u{301}".into(),
                    link: "kk:2".into(),
                    bold: true,
                    emote: None,
                    style: SpanStyle::default(),
                },
            ],
            20.,
            0,
            measured,
        );
        assert_eq!(flow.runs.len(), 1);
        assert_eq!(flow.runs[0].span.text, "e\u{301}");
    }

    #[test]
    fn latin_words_and_cjk_punctuation_stay_together() {
        let lines = paragraphs(vec![plain("Hello world! 中文，测试。")]);
        let pieces: Vec<_> = lines[0].iter().map(|s| s.text.as_str()).collect();
        assert!(pieces.contains(&"Hello "));
        assert!(pieces.contains(&"world! "));
        assert!(!pieces.iter().any(|s| s.starts_with(['，', '。'])));
    }

    #[test]
    fn emote_takes_its_size_and_raises_only_its_line() {
        // 每字 10、行高 20；宽 50：「abc」+ 30 的表情放不下，表情折到第二行。
        let flow = layout(
            vec![plain("abc"), Span::emote("u".into(), 30.), plain("de\nf")],
            50.,
            0,
            measured,
        );
        let emote = flow
            .runs
            .iter()
            .find(|r| r.span.emote.is_some())
            .expect("应有表情");
        assert_eq!(
            (emote.x, emote.y, emote.width, emote.height),
            (0., 20., 30., 30.)
        );
        let d = flow
            .runs
            .iter()
            .find(|r| r.span.text.starts_with('d'))
            .expect("应有 d");
        assert_eq!((d.x, d.y), (30., 25.), "同一行的文字竖直居中");
        let f = flow.runs.last().expect("应有 f");
        assert_eq!(f.y, 50.);
        assert_eq!(flow.height, 70., "20 + 30 + 20");
    }

    #[test]
    fn emote_is_never_merged_and_preview_limit_counts_tall_lines() {
        let flow = layout(
            vec![
                Span::emote("a".into(), 40.),
                Span::emote("b".into(), 40.),
                plain("x"),
            ],
            50.,
            1,
            measured,
        );
        assert_eq!(flow.runs.len(), 1, "第二个表情换行后被截掉");
        assert_eq!(flow.height, 40.);
    }
}
