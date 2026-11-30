//! 评论正文的行内排版（#384）：共用 Slint 字体集合，计算单行片段与点击矩形。

use crate::{AppWindow, ReplyTextEngine, ReplyTextLayout, ReplyTextRun, ReplyTextSpan};
use slint::{ComponentHandle, Model, ModelRc, VecModel};

pub fn model(spans: Vec<Span>) -> ModelRc<ReplyTextSpan> {
    ModelRc::new(VecModel::from(
        spans
            .into_iter()
            .map(|s| ReplyTextSpan {
                text: s.text.into(),
                link: s.link.into(),
                bold: s.bold,
            })
            .collect::<Vec<_>>(),
    ))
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
    app.global::<ReplyTextEngine>()
        .on_layout(move |spans, width, max_lines, family, size| {
            let spans = spans
                .iter()
                .map(|s| Span {
                    text: s.text.into(),
                    link: s.link.into(),
                    bold: s.bold,
                })
                .collect();
            let mut cache = std::collections::HashMap::new();
            let flow = layout(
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
            ReplyTextLayout {
                height: flow.height,
                line_height: flow.line_height,
                runs: ModelRc::new(VecModel::from(
                    flow.runs
                        .into_iter()
                        .map(|r| ReplyTextRun {
                            text: directional_text(&r.span.text, r.rtl).into(),
                            link: r.span.link.into(),
                            bold: r.span.bold,
                            x: r.x,
                            y: r.y,
                            width: r.width,
                            hit_width: r.hit_width,
                            hit_x: r.hit_x,
                        })
                        .collect::<Vec<_>>(),
                )),
            }
        });
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub link: String,
    pub bold: bool,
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
            && previous.link == first.link
            && previous.bold == first.bold
        {
            previous.text.push_str(&text);
        } else {
            normalized.push(Span {
                text,
                link: first.link.clone(),
                bold: first.bold,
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
                    continue;
                }
                for span in unit {
                    let source_start = piece_offset;
                    piece_offset += span.text.len();
                    // 软换行分隔空格留在本行，超出右边缘的部分不搬到下一行。
                    // 显式段首缩进和 NBSP 仍按普通文本保留。
                    let w = measure(&span.text, span.bold).0.min((width - x).max(0.));
                    let hit_width = measure(span.text.trim_end(), span.bold).0.min(w);
                    flow.runs.push(Run {
                        span,
                        x,
                        y: line as f32 * line_height,
                        width: w,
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
    flow.height = (if max_lines > 0 {
        (line + 1).min(max_lines)
    } else {
        line + 1
    }) as f32
        * line_height;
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
                        && previous.link == run.span.link
                        && previous.bold == run.span.bold
                    {
                        previous.text.push_str(part);
                    } else {
                        pieces.push(Span {
                            text: part.into(),
                            link: run.span.link.clone(),
                            bold: run.span.bold,
                        });
                    }
                }
                offset = end;
            }
            if rtl {
                pieces.reverse();
            }
            for span in pieces {
                let w = measure(&directional_text(&span.text, rtl), span.bold)
                    .0
                    .min((width - x).max(0.));
                let hit_width = measure(&directional_text(span.text.trim_end(), rtl), span.bold)
                    .0
                    .min(w);
                out.push(Run {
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
        width += measure(text, span.bold).0;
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
                },
                Span {
                    text: "עולם".into(),
                    link: "kk:2".into(),
                    bold: false,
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
}
