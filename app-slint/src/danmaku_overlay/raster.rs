//! 把一条弹幕光栅化成一张小图（#789）：排版用 Parley，字形用 skrifa 取轮廓，
//! tiny-skia 填充与描边。
//!
//! 选型（ADR-017 决策二，2026-12-10 `cargo tree -e normal` 实查，五端运行时）：
//!
//! - **Parley**（`app-slint` 已直接依赖，评论排版 `reply_text.rs` 在用）与 Slint
//!   的 `Text` 共用同一个 fontique 字体集合（`slint::fontique_012::shared_collection`），
//!   `fonts.rs` 设的汉字回退、接在 `sans-serif` 末尾的 emoji 字体在这里同样生效，
//!   断字、合字、按字簇回退都与界面一致；
//! - **skrifa**（`i-slint-common` 带进来，五端都在）：取轮廓、COLR 彩色字形、
//!   CBDT / sbix 位图字形；
//! - **tiny-skia 0.12**（`resvg` 带进来，五端都在）：填充、描边（`stroke_path`）、
//!   渐变、混合模式。
//!
//! 没选的：`swash` / `zeno` 在 Android 上只在构建期（`i-slint-compiler`），用它要
//! 新增一项运行时依赖；`skia-safe` 只有 Android / iOS 有，桌面要另写一套，与
//! 「五端一个渲染器」冲突。这套组合不新增任何依赖（`Cargo.lock` 不变）。
//!
//! 外观对齐原 `danmaku.slint`：正文按字号；角标 `(n)` 0.6 倍字号、在正文左边、
//! 底对齐；描边是外描边（`stroke-style: outside`，先画两倍宽的黑色描边、再在上面
//! 填字）；自己发的画一圈 `#4CAF50` 的框（线宽 = max(1, 描边宽)，左右各让 2px）。

use slint::fontique_012::fontique;
use std::collections::HashSet;
use std::hash::Hash;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use skrifa::color::{Brush, ColorPainter, CompositeMode, Extend};
use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::types::{BoundingBox, F2Dot14};
use skrifa::{FontRef, GlyphId, MetadataProvider};
use tiny_skia::{
    BlendMode, Color, FillRule, GradientStop, LinearGradient, Mask, Paint, PathBuilder, Pixmap,
    PixmapPaint, Point, RadialGradient, Shader, SpreadMode, Stroke, SweepGradient, Transform,
};

use bili_core::subtitle_style;

use super::{SpriteKey, SpriteSize};
use crate::subtitle_overlay::{LineBox, SubtitleKey, subtitle_geometry};

/// 一张光栅化好的小图：预乘 alpha 的 RGBA8，第 0 行是顶边。
pub struct Bitmap {
    pub size: SpriteSize,
    pub pixels: Vec<u8>,
}

/// 自己发的框的颜色（基线 canvas_danmaku `selfSend`）。
const SELF_SEND_RGB: u32 = 0x4C_AF_50;
/// 框与文字之间左右各让的距离（逻辑像素）。
const SELF_SEND_PAD: f32 = 2.0;
/// 角标字号相对正文。
const BADGE_SCALE: f32 = 0.6;

/// 一行弹幕各部分在小图里的位置（物理像素）。只依赖测量结果，便于单测。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RowGeometry {
    /// 小图尺寸与四周留边。
    pub size: SpriteSize,
    /// 角标、正文排版框的左上角。
    pub badge: (f32, f32),
    pub text: (f32, f32),
    /// 行框（= 原 Slint 里那个 Rectangle）的尺寸，左上角在 (margin, margin)。
    pub row: (f32, f32),
    /// 自己发的框的线宽；不是自己发的为 `None`。
    pub border: Option<f32>,
}

/// `text` / `badge`：正文、角标排版后的（宽, 高），物理像素；没有角标时
/// `badge` 为 (0, 0)。`stroke`：描边宽（物理像素）。
#[must_use]
pub fn row_geometry(
    text: (f32, f32),
    badge: (f32, f32),
    stroke: f32,
    self_send: bool,
    scale: f32,
) -> RowGeometry {
    // 原来的 HorizontalLayout：自己发的左右各让 2px；高度取两段里高的那个。
    let pad = if self_send {
        SELF_SEND_PAD * scale
    } else {
        0.0
    };
    let row_w = pad + badge.0 + text.0 + pad;
    let row_h = text.1.max(badge.1);
    // 外描边画在排版框外面，留出它的宽度；再多留 1px 给抗锯齿的边。
    let margin = stroke.max(0.0).ceil() as u32 + 1;
    let m = margin as f32;
    RowGeometry {
        size: SpriteSize {
            width: row_w.ceil() as u32 + 2 * margin,
            height: row_h.ceil() as u32 + 2 * margin,
            margin,
        },
        // 角标 `vertical-alignment: bottom`，正文 `center`（行高就是正文高时为 0）。
        badge: (m + pad, m + row_h - badge.1),
        text: (m + pad + badge.0, m + (row_h - text.1) / 2.0),
        row: (row_w, row_h),
        border: self_send.then(|| stroke.max(scale)),
    }
}

/// 工作线程上的排版与光栅化上下文。
pub struct Rasterizer {
    fonts: parley::FontContext,
    shaping: parley::LayoutContext<()>,
}

impl Rasterizer {
    /// `collection`：与界面共用的 Slint 字体集合（`fonts.rs` 在启动时改过它的回退），
    /// 必须由调用方在 **UI 线程**上用 `slint::fontique_012::shared_collection()` 取来再交过来。
    /// 那个函数读的是**当前线程**的 Slint 全局上下文：在工作线程上调，macOS 会因 winit
    /// 只能在主线程建事件循环而崩，其他平台会悄悄另起一个没有回退设置的上下文。
    #[must_use]
    pub fn new(collection: fontique::Collection) -> Self {
        Self {
            fonts: parley::FontContext {
                collection,
                ..Default::default()
            },
            shaping: parley::LayoutContext::new(),
        }
    }

    /// 画一张。字体集合里一个能用的字体都没有时返回 `None`。
    pub fn draw(&mut self, key: &SpriteKey) -> Option<Bitmap> {
        let scale = key.scale();
        let size = key.font_size() * scale;
        let stroke = key.stroke_width() * scale;
        let weight = f32::from(key.font_weight);
        let text = self.layout(&key.text, size, weight);
        let badge =
            (!key.badge.is_empty()).then(|| self.layout(&key.badge, size * BADGE_SCALE, weight));
        let measure = |l: &parley::Layout<()>| (l.full_width(), l.height());
        let geometry = row_geometry(
            measure(&text),
            badge.as_ref().map_or((0.0, 0.0), measure),
            stroke,
            key.self_send,
            scale,
        );
        let mut pixmap = Pixmap::new(geometry.size.width, geometry.size.height)?;
        if let Some(width) = geometry.border {
            draw_border(&mut pixmap, &geometry, width);
        }
        let color = rgb_color(key.rgb, 1.0);
        if let Some(badge) = &badge {
            draw_layout(&mut pixmap, badge, geometry.badge, color, stroke);
        }
        draw_layout(&mut pixmap, &text, geometry.text, color, stroke);
        Some(Bitmap {
            size: geometry.size,
            pixels: pixmap.take(),
        })
    }

    /// 一行弹幕（角标 + 正文；自己发的含左右让边，不含描边）排出来多宽，逻辑像素。
    ///
    /// 与 [`Self::draw`] 同一套排版（同字体集合、同字号字重、同 [`row_geometry`]），
    /// 轨道排布（`bili_danmaku::layout`）拿它判断同轨前后两条会不会叠（#866）。
    /// 按缩放 1 量：Parley 不做 hinting，画的时候乘上窗口缩放，宽度也只是等比放大。
    /// 正文非空却量出 0（字体集合里没有能用的字体）时返回 `None`，调用方去估。
    pub fn measure(
        &mut self,
        text: &str,
        badge: &str,
        font_size: f32,
        font_weight: u16,
        self_send: bool,
    ) -> Option<f32> {
        let weight = f32::from(font_weight);
        // 空串不交给 Parley：它对空串也排出一个非零宽（CI 上实测约 0.35em），
        // 空正文按 0 宽算。
        let text_width = if text.is_empty() {
            0.0
        } else {
            self.layout(text, font_size, weight).full_width()
        };
        if !text.is_empty() && !(text_width.is_finite() && text_width > 0.0) {
            return None;
        }
        let badge_width = if badge.is_empty() {
            0.0
        } else {
            self.layout(badge, font_size * BADGE_SCALE, weight)
                .full_width()
        };
        let g = row_geometry((text_width, 0.0), (badge_width, 0.0), 0.0, self_send, 1.0);
        Some(g.row.0)
    }

    /// 画一句字幕（#889）：按换行宽度自动换行、逐行居中，白字；有底色时
    /// 每行后面一块黑底，否则黑色描边。内容为空、或字体集合里一个能用的
    /// 字体都没有时 `None`。
    ///
    /// 整形与双向文字交给 Parley（harfrust 整形、ICU 断行与双向）：阿拉伯文
    /// 这类从右到左的段落按段落方向排、逐行居中，印地语、泰文的字形组合
    /// 也由它完成，这里只按排好的字形画。
    pub fn draw_subtitle(&mut self, key: &SubtitleKey) -> Option<Bitmap> {
        use parley::style::{FontFamily, FontFamilyName, GenericFamily};
        let scale = key.scale();
        let text: &str = &key.text;
        if text.trim().is_empty() {
            return None;
        }
        let families = vec![
            FontFamilyName::Generic(GenericFamily::SystemUi),
            FontFamilyName::Generic(GenericFamily::SansSerif),
        ];
        let mut builder = self
            .shaping
            .ranged_builder(&mut self.fonts, text, 1.0, false);
        builder.push_default(parley::StyleProperty::FontFamily(FontFamily::List(
            families.into(),
        )));
        builder.push_default(parley::StyleProperty::FontSize(key.font_size() * scale));
        builder.push_default(parley::StyleProperty::FontWeight(parley::FontWeight::new(
            f32::from(key.font_weight),
        )));
        builder.push_default(parley::StyleProperty::LineHeight(
            parley::LineHeight::FontSizeRelative(subtitle_style::LINE_HEIGHT),
        ));
        builder.push_default(parley::StyleProperty::LetterSpacing(
            subtitle_style::LETTER_SPACING * scale,
        ));
        builder.push_default(parley::StyleProperty::WordSpacing(
            subtitle_style::WORD_SPACING * scale,
        ));
        // 放不下的长词（网址、没有空格的长串）也折行，不冲出换行宽度（Flutter
        // `Text` 同样会在词内折）。
        builder.push_default(parley::StyleProperty::OverflowWrap(
            parley::OverflowWrap::BreakWord,
        ));
        let mut layout = builder.build(text);
        layout.break_all_lines(Some(key.wrap_width() * scale));
        layout.align(
            parley::Alignment::Center,
            parley::AlignmentOptions::default(),
        );
        let rtl = layout.is_rtl();
        let lines: Vec<LineBox> = layout
            .lines()
            .map(|line| {
                let m = line.metrics();
                // 行尾挂出去的空白不算：从左到右时挂在右边，从右到左时挂在左边
                // （Parley 的对齐就是这么算的，见 `parley::layout::alignment`）。
                let visible = m.advance - m.hanging_advance;
                let left = if rtl {
                    m.offset + m.hanging_advance
                } else {
                    m.offset
                };
                LineBox {
                    left,
                    right: left + visible,
                    top: m.block_min_coord,
                    bottom: m.block_max_coord,
                }
            })
            .collect();
        // 描边（基线 Flutter `PaintingStyle.stroke`）居中压在轮廓上、画在填充
        // 下面，露在外面的是一半；`draw_layout` 的描边宽是「露在外面的宽度」。
        let stroke = key.stroke_width().map_or(0.0, |w| w * scale / 2.0);
        let geometry = subtitle_geometry(&lines, stroke)?;
        let mut pixmap = Pixmap::new(geometry.size.width, geometry.size.height)?;
        if let Some(alpha) = key.background_alpha() {
            let mut paint = Paint::default();
            paint.set_color(rgb_color(0, alpha));
            // 行与行的底首尾相接：取整到像素、不抗锯齿，接缝处不会叠出一条深线。
            paint.anti_alias = false;
            for line in &lines {
                let (ox, oy) = geometry.origin;
                let top = (line.top + oy).round();
                let bottom = (line.bottom + oy).round();
                let left = (line.left + ox).floor();
                let right = (line.right + ox).ceil();
                if let Some(rect) =
                    tiny_skia::Rect::from_ltrb(left, top, right.max(left + 1.0), bottom)
                {
                    pixmap.fill_rect(rect, &paint, Transform::identity(), None);
                }
            }
        }
        draw_layout(&mut pixmap, &layout, geometry.origin, Color::WHITE, stroke);
        Some(Bitmap {
            size: geometry.size,
            pixels: pixmap.take(),
        })
    }

    fn layout(&mut self, text: &str, size: f32, weight: f32) -> parley::Layout<()> {
        use parley::style::{FontFamily, FontFamilyName, GenericFamily};
        // 与 Slint `Text` 的默认字体、`reply_text.rs` 的写法一致。
        let families = vec![
            FontFamilyName::Generic(GenericFamily::SystemUi),
            FontFamilyName::Generic(GenericFamily::SansSerif),
        ];
        let mut builder = self
            .shaping
            .ranged_builder(&mut self.fonts, text, 1.0, false);
        builder.push_default(parley::StyleProperty::FontFamily(FontFamily::List(
            families.into(),
        )));
        builder.push_default(parley::StyleProperty::FontSize(size));
        builder.push_default(parley::StyleProperty::FontWeight(parley::FontWeight::new(
            weight,
        )));
        let mut layout = builder.build(text);
        layout.break_all_lines(None);
        layout
    }
}

fn rgb_color(rgb: u32, alpha: f32) -> Color {
    let [_, r, g, b] = rgb.to_be_bytes();
    let mut c = Color::from_rgba8(r, g, b, 255);
    c.apply_opacity(alpha);
    c
}

/// 自己发的那圈框：画在行框里面（Slint `Rectangle` 的边框往里长）。
fn draw_border(pixmap: &mut Pixmap, g: &RowGeometry, width: f32) {
    let m = g.size.margin as f32;
    let (w, h) = g.row;
    let half = width / 2.0;
    let Some(rect) = tiny_skia::Rect::from_xywh(
        m + half,
        m + half,
        (w - width).max(0.0),
        (h - width).max(0.0),
    ) else {
        return;
    };
    let path = PathBuilder::from_rect(rect);
    let mut paint = Paint::default();
    paint.set_color(rgb_color(SELF_SEND_RGB, 1.0));
    paint.anti_alias = true;
    let stroke = Stroke {
        width,
        ..Stroke::default()
    };
    pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
}

/// 一段排版好的文字画进 `pixmap`，排版框左上角在 `origin`。
fn draw_layout(
    pixmap: &mut Pixmap,
    layout: &parley::Layout<()>,
    origin: (f32, f32),
    color: Color,
    stroke: f32,
) {
    // 先收齐轮廓字形，描边整段一起画在下面，免得后一个字的描边压住前一个字。
    let mut outlines: Vec<(tiny_skia::Path, Option<f32>)> = Vec::new();
    let mut colored: Vec<ColorGlyph> = Vec::new();
    for line in layout.lines() {
        for item in line.items() {
            let parley::PositionedLayoutItem::GlyphRun(run) = item else {
                continue;
            };
            collect_run(&run, origin, &mut outlines, &mut colored);
        }
    }
    let mut paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    if stroke > 0.0 {
        paint.set_color(Color::BLACK);
        let s = Stroke {
            // 外描边：两倍宽居中描，内半圈被随后的填充盖住。
            width: stroke * 2.0,
            line_join: tiny_skia::LineJoin::Round,
            ..Stroke::default()
        };
        for (path, _) in &outlines {
            pixmap.stroke_path(path, &paint, &s, Transform::identity(), None);
        }
    }
    paint.set_color(color);
    for (path, embolden) in &outlines {
        pixmap.fill_path(path, &paint, FillRule::Winding, Transform::identity(), None);
        if let Some(width) = embolden {
            let s = Stroke {
                width: *width,
                line_join: tiny_skia::LineJoin::Round,
                ..Stroke::default()
            };
            pixmap.stroke_path(path, &paint, &s, Transform::identity(), None);
        }
    }
    for glyph in colored {
        glyph.draw(pixmap, color);
    }
}

/// 彩色字形（emoji）：不描边，与 Slint 的 `Text` 一致（描边只对轮廓字形）。
struct ColorGlyph {
    font: parley::FontData,
    coords: Vec<NormalizedCoord>,
    id: GlyphId,
    size: f32,
    x: f32,
    baseline: f32,
}

fn collect_run(
    run: &parley::GlyphRun<'_, ()>,
    origin: (f32, f32),
    outlines: &mut Vec<(tiny_skia::Path, Option<f32>)>,
    colored: &mut Vec<ColorGlyph>,
) {
    let r = run.run();
    let font_data = r.font();
    let Ok(font) = FontRef::from_index(font_data.data.as_ref(), font_data.index) else {
        return;
    };
    let size = r.font_size();
    let coords: Vec<NormalizedCoord> = r
        .normalized_coords()
        .iter()
        .map(|c| F2Dot14::from_bits(c.to_bits()))
        .collect();
    let location = LocationRef::new(&coords);
    // 字体没有粗体时 Parley 要求「合成加粗」：同色描一圈（Skia 假粗体的宽度：
    // 9px 时字号的 1/24，36px 起 1/32，中间线性插值）。
    let embolden = r.synthesis().embolden().then(|| fake_bold_width(size));
    let outline_glyphs = font.outline_glyphs();
    let color_glyphs = font.color_glyphs();
    let strikes = font.bitmap_strikes();
    for g in run.positioned_glyphs() {
        let id = GlyphId::new(g.id);
        let x = origin.0 + g.x;
        let baseline = origin.1 + g.y;
        if color_glyphs.get(id).is_some()
            || (!strikes.is_empty() && strikes.glyph_for_size(Size::new(size), id).is_some())
        {
            colored.push(ColorGlyph {
                font: font_data.clone(),
                coords: coords.clone(),
                id,
                size,
                x,
                baseline,
            });
            continue;
        }
        let Some(outline) = outline_glyphs.get(id) else {
            continue;
        };
        let mut pen = Pen::new(Transform::from_translate(x, baseline));
        if outline
            .draw(DrawSettings::unhinted(Size::new(size), location), &mut pen)
            .is_ok()
            && let Some(path) = pen.finish()
        {
            outlines.push((path, embolden));
        }
    }
}

fn fake_bold_width(size: f32) -> f32 {
    let t = ((size - 9.0) / (36.0 - 9.0)).clamp(0.0, 1.0);
    size * (1.0 / 24.0 + (1.0 / 32.0 - 1.0 / 24.0) * t)
}

impl ColorGlyph {
    fn draw(&self, pixmap: &mut Pixmap, foreground: Color) {
        let Ok(font) = FontRef::from_index(self.font.data.as_ref(), self.font.index) else {
            return;
        };
        let location = LocationRef::new(&self.coords);
        if let Some(glyph) = font.color_glyphs().get(self.id) {
            let upem = f32::from(font.metrics(Size::unscaled(), location).units_per_em.max(1));
            let s = self.size / upem;
            // 字体单位（y 朝上）→ 小图像素（y 朝下）。
            let base = Transform::from_row(s, 0.0, 0.0, -s, self.x, self.baseline);
            let mut painter = ColrPainter::new(pixmap, &font, location, base, foreground);
            // 画坏了（字体数据有问题）就空着，不影响同一条弹幕的其他字。
            let _ = glyph.paint(location, &mut painter);
            painter.finish();
            return;
        }
        let strikes = font.bitmap_strikes();
        let Some(bitmap) = strikes.glyph_for_size(Size::new(self.size), self.id) else {
            return;
        };
        let image = match bitmap.data {
            skrifa::bitmap::BitmapData::Png(data) => Pixmap::decode_png(data).ok(),
            skrifa::bitmap::BitmapData::Bgra(data) => {
                bgra_pixmap(data, bitmap.width, bitmap.height)
            }
            // 单色位图字形（EBDT）弹幕里用不到，跳过。
            skrifa::bitmap::BitmapData::Mask(_) => None,
        };
        let Some(image) = image else { return };
        // 摆法照 skrifa 注释里引的 Skia（fontations 的 bitmap.rs）。
        let bs = self.size / bitmap.ppem_y.max(1.0);
        let upem = f32::from(font.metrics(Size::unscaled(), location).units_per_em.max(1));
        let fs = self.size / upem;
        let (left, top) = match bitmap.placement_origin {
            skrifa::bitmap::Origin::TopLeft => (
                self.x + bitmap.inner_bearing_x * bs,
                self.baseline - bitmap.inner_bearing_y * bs,
            ),
            skrifa::bitmap::Origin::BottomLeft => {
                let bottom = self.baseline - (bitmap.bearing_y * fs + bitmap.inner_bearing_y * bs);
                (
                    self.x + bitmap.bearing_x * fs + bitmap.inner_bearing_x * bs,
                    bottom - image.height() as f32 * bs,
                )
            }
        };
        let paint = PixmapPaint {
            quality: tiny_skia::FilterQuality::Bicubic,
            ..PixmapPaint::default()
        };
        pixmap.draw_pixmap(
            0,
            0,
            image.as_ref(),
            &paint,
            Transform::from_row(bs, 0.0, 0.0, bs, left, top),
            None,
        );
    }
}

/// CBDT 的 32 位位图：预乘的 BGRA → tiny-skia 的预乘 RGBA。
fn bgra_pixmap(data: &[u8], width: u32, height: u32) -> Option<Pixmap> {
    let len = width as usize * height as usize * 4;
    let mut rgba = data.get(..len)?.to_vec();
    for px in rgba.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    Pixmap::from_vec(rgba, tiny_skia::IntSize::from_wh(width, height)?)
}

/// skrifa 的轮廓 → tiny-skia 的路径。字体单位 y 朝上，`transform` 已含翻转。
struct Pen {
    builder: PathBuilder,
    transform: Transform,
    flip: bool,
}

impl Pen {
    /// `transform` 把字形坐标（y 朝上，已按字号缩放）映射到小图。
    fn new(transform: Transform) -> Self {
        Self {
            builder: PathBuilder::new(),
            transform,
            flip: true,
        }
    }

    /// 已含 y 翻转的变换（COLR 剪裁用）。
    fn raw(transform: Transform) -> Self {
        Self {
            builder: PathBuilder::new(),
            transform,
            flip: false,
        }
    }

    fn map(&self, x: f32, y: f32) -> (f32, f32) {
        let y = if self.flip { -y } else { y };
        let mut p = Point::from_xy(x, y);
        self.transform.map_point(&mut p);
        (p.x, p.y)
    }

    fn finish(self) -> Option<tiny_skia::Path> {
        self.builder.finish()
    }
}

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.map(x, y);
        self.builder.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.map(x, y);
        self.builder.line_to(x, y);
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        let (cx0, cy0) = self.map(cx0, cy0);
        let (x, y) = self.map(x, y);
        self.builder.quad_to(cx0, cy0, x, y);
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let (cx0, cy0) = self.map(cx0, cy0);
        let (cx1, cy1) = self.map(cx1, cy1);
        let (x, y) = self.map(x, y);
        self.builder.cubic_to(cx0, cy0, cx1, cy1, x, y);
    }
    fn close(&mut self) {
        self.builder.close();
    }
}

/// COLR（v0 / v1）彩色字形画到 tiny-skia 上。skrifa 负责遍历绘制树，这里只
/// 实现变换栈、剪裁栈（遮罩相交）、填充与图层合成。
struct ColrPainter<'p, 'f> {
    /// 图层栈：第 0 层是要画进去的那张；`push_layer` 压一张透明的新图。
    target: &'p mut Pixmap,
    layers: Vec<(Pixmap, CompositeMode)>,
    transforms: Vec<Transform>,
    clips: Vec<Mask>,
    font: &'p FontRef<'f>,
    location: LocationRef<'p>,
    palette: Vec<Color>,
    foreground: Color,
}

impl<'p, 'f> ColrPainter<'p, 'f> {
    fn new(
        target: &'p mut Pixmap,
        font: &'p FontRef<'f>,
        location: LocationRef<'p>,
        base: Transform,
        foreground: Color,
    ) -> Self {
        let palette = font
            .color_palettes()
            .get(0)
            .map(|p| {
                p.colors()
                    .iter()
                    .map(|c| Color::from_rgba8(c.red, c.green, c.blue, c.alpha))
                    .collect()
            })
            .unwrap_or_default();
        Self {
            target,
            layers: Vec::new(),
            transforms: vec![base],
            clips: Vec::new(),
            font,
            location,
            palette,
            foreground,
        }
    }

    fn transform(&self) -> Transform {
        self.transforms.last().copied().unwrap_or_default()
    }

    fn canvas(&mut self) -> &mut Pixmap {
        match self.layers.last_mut() {
            Some((p, _)) => p,
            None => self.target,
        }
    }

    fn color(&self, palette_index: u16, alpha: f32) -> Color {
        // 0xFFFF 是「用文字颜色」。
        let mut c = if palette_index == 0xFFFF {
            self.foreground
        } else {
            self.palette
                .get(usize::from(palette_index))
                .copied()
                .unwrap_or(Color::BLACK)
        };
        c.apply_opacity(alpha);
        c
    }

    fn stops(&self, stops: &[skrifa::color::ColorStop]) -> Vec<GradientStop> {
        stops
            .iter()
            .map(|s| GradientStop::new(s.offset, self.color(s.palette_index, s.alpha)))
            .collect()
    }

    fn push_mask(&mut self, path: Option<tiny_skia::Path>) {
        let (w, h) = (self.target.width(), self.target.height());
        let Some(mut mask) = Mask::new(w, h) else {
            return;
        };
        if let Some(path) = path {
            mask.fill_path(&path, FillRule::Winding, true, Transform::identity());
        }
        if let Some(outer) = self.clips.last() {
            for (a, b) in mask.data_mut().iter_mut().zip(outer.data()) {
                *a = ((u16::from(*a) * u16::from(*b) + 127) / 255) as u8;
            }
        }
        self.clips.push(mask);
    }

    fn finish(mut self) {
        while !self.layers.is_empty() {
            self.pop_layer();
        }
    }
}

impl ColorPainter for ColrPainter<'_, '_> {
    fn push_transform(&mut self, t: skrifa::color::Transform) {
        let t = Transform::from_row(t.xx, t.yx, t.xy, t.yy, t.dx, t.dy);
        let next = self.transform().pre_concat(t);
        self.transforms.push(next);
    }

    fn pop_transform(&mut self) {
        if self.transforms.len() > 1 {
            self.transforms.pop();
        }
    }

    fn push_clip_glyph(&mut self, glyph_id: GlyphId) {
        let mut pen = Pen::raw(self.transform());
        let path = self.font.outline_glyphs().get(glyph_id).and_then(|g| {
            g.draw(
                DrawSettings::unhinted(Size::unscaled(), self.location),
                &mut pen,
            )
            .ok()?;
            pen.finish()
        });
        self.push_mask(path);
    }

    fn push_clip_box(&mut self, b: BoundingBox<f32>) {
        let path = tiny_skia::Rect::from_ltrb(b.x_min, b.y_min, b.x_max, b.y_max)
            .map(PathBuilder::from_rect)
            .and_then(|p| p.transform(self.transform()));
        self.push_mask(path);
    }

    fn pop_clip(&mut self) {
        self.clips.pop();
    }

    fn fill(&mut self, brush: Brush<'_>) {
        let t = self.transform();
        let spread = |e: Extend| match e {
            Extend::Repeat => SpreadMode::Repeat,
            Extend::Reflect => SpreadMode::Reflect,
            _ => SpreadMode::Pad,
        };
        let shader = match brush {
            Brush::Solid {
                palette_index,
                alpha,
            } => Some(Shader::SolidColor(self.color(palette_index, alpha))),
            Brush::LinearGradient {
                p0,
                p1,
                color_stops,
                extend,
            } => LinearGradient::new(
                Point::from_xy(p0.x, p0.y),
                Point::from_xy(p1.x, p1.y),
                self.stops(color_stops),
                spread(extend),
                t,
            ),
            Brush::RadialGradient {
                c0,
                r0,
                c1,
                r1,
                color_stops,
                extend,
            } => RadialGradient::new(
                Point::from_xy(c0.x, c0.y),
                r0,
                Point::from_xy(c1.x, c1.y),
                r1,
                self.stops(color_stops),
                spread(extend),
                t,
            ),
            Brush::SweepGradient {
                c0,
                start_angle,
                end_angle,
                color_stops,
                extend,
            } => SweepGradient::new(
                Point::from_xy(c0.x, c0.y),
                start_angle,
                end_angle,
                self.stops(color_stops),
                spread(extend),
                t,
            ),
        };
        let Some(shader) = shader else { return };
        let paint = Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        };
        let (w, h) = (self.target.width() as f32, self.target.height() as f32);
        let Some(rect) = tiny_skia::Rect::from_xywh(0.0, 0.0, w, h) else {
            return;
        };
        let clip = self.clips.last().cloned();
        self.canvas()
            .fill_rect(rect, &paint, Transform::identity(), clip.as_ref());
    }

    fn push_layer(&mut self, mode: CompositeMode) {
        let (w, h) = (self.target.width(), self.target.height());
        if let Some(p) = Pixmap::new(w, h) {
            self.layers.push((p, mode));
        }
    }

    fn pop_layer(&mut self) {
        let Some((layer, mode)) = self.layers.pop() else {
            return;
        };
        let paint = PixmapPaint {
            blend_mode: blend_mode(mode),
            ..PixmapPaint::default()
        };
        self.canvas()
            .draw_pixmap(0, 0, layer.as_ref(), &paint, Transform::identity(), None);
    }
}

fn blend_mode(mode: CompositeMode) -> BlendMode {
    match mode {
        CompositeMode::Clear => BlendMode::Clear,
        CompositeMode::Src => BlendMode::Source,
        CompositeMode::Dest => BlendMode::Destination,
        CompositeMode::DestOver => BlendMode::DestinationOver,
        CompositeMode::SrcIn => BlendMode::SourceIn,
        CompositeMode::DestIn => BlendMode::DestinationIn,
        CompositeMode::SrcOut => BlendMode::SourceOut,
        CompositeMode::DestOut => BlendMode::DestinationOut,
        CompositeMode::SrcAtop => BlendMode::SourceAtop,
        CompositeMode::DestAtop => BlendMode::DestinationAtop,
        CompositeMode::Xor => BlendMode::Xor,
        CompositeMode::Plus => BlendMode::Plus,
        CompositeMode::Screen => BlendMode::Screen,
        CompositeMode::Overlay => BlendMode::Overlay,
        CompositeMode::Darken => BlendMode::Darken,
        CompositeMode::Lighten => BlendMode::Lighten,
        CompositeMode::ColorDodge => BlendMode::ColorDodge,
        CompositeMode::ColorBurn => BlendMode::ColorBurn,
        CompositeMode::HardLight => BlendMode::HardLight,
        CompositeMode::SoftLight => BlendMode::SoftLight,
        CompositeMode::Difference => BlendMode::Difference,
        CompositeMode::Exclusion => BlendMode::Exclusion,
        CompositeMode::Multiply => BlendMode::Multiply,
        CompositeMode::HslHue => BlendMode::Hue,
        CompositeMode::HslSaturation => BlendMode::Saturation,
        CompositeMode::HslColor => BlendMode::Color,
        CompositeMode::HslLuminosity => BlendMode::Luminosity,
        _ => BlendMode::SourceOver,
    }
}

// ------------------------------------------------------------------ 工作线程

/// 一种要光栅化的小图（弹幕一条、字幕一句，#889）：键本身就是画它要的全部
/// 输入。弹幕与字幕各起一个工作线程，长句字幕排版时不会卡住弹幕的小图。
pub trait Job: Clone + Eq + Hash + Send + 'static {
    /// 工作线程名。
    const THREAD: &'static str;
    /// 在工作线程上画一张；画不出来（没有可用字体、内容为空）时 `None`。
    fn draw(&self, raster: &mut Rasterizer) -> Option<Bitmap>;
}

impl Job for SpriteKey {
    const THREAD: &'static str = "danmaku-raster";
    fn draw(&self, raster: &mut Rasterizer) -> Option<Bitmap> {
        raster.draw(self)
    }
}

type Done<K> = Arc<Mutex<Vec<(K, Option<Bitmap>)>>>;

/// 光栅化工作线程的客户端（由出帧流水线持有）。同一张图在途时不重复请求；
/// 画不出来的记住、不再请求。
pub struct Worker<K: Job> {
    tx: Option<mpsc::Sender<K>>,
    done: Done<K>,
    /// 请求过、还没取走的；画失败的一直留在这里。
    pending: HashSet<K>,
    wake: Arc<dyn Fn() + Send + Sync>,
    /// UI 线程上取来的字体集合，交给工作线程（见 [`Rasterizer::new`]）。
    collection: fontique::Collection,
}

impl<K: Job> Worker<K> {
    /// `wake`：一批画完后在工作线程上调一次，让出帧那边重画。
    /// `collection` 必须是 UI 线程上用 `slint::fontique_012::shared_collection()`
    /// 取来的（见 [`Rasterizer::new`]）；本身可以在任何线程上建（Android 的渲染
    /// 线程就是在自己线程上建的，ADR-017）。
    pub fn new(wake: Arc<dyn Fn() + Send + Sync>, collection: fontique::Collection) -> Self {
        Self {
            tx: None,
            done: Arc::default(),
            pending: HashSet::new(),
            wake,
            collection,
        }
    }

    /// 请求画一张（已在途的忽略）。线程第一次用到时才起。
    pub fn request(&mut self, key: &K) {
        if self.pending.contains(key) {
            return;
        }
        let tx = self.tx.get_or_insert_with(|| {
            spawn(
                self.done.clone(),
                self.wake.clone(),
                self.collection.clone(),
            )
        });
        if tx.send(key.clone()).is_ok() {
            self.pending.insert(key.clone());
        } else {
            // 线程没了（不该发生）：下次重起。
            self.tx = None;
        }
    }

    /// 有画好、还没取走的。
    pub fn has_ready(&self) -> bool {
        self.done.lock().is_ok_and(|d| !d.is_empty())
    }

    /// 取走画好的。
    pub fn take_ready(&mut self) -> Vec<(K, Bitmap)> {
        let done = match self.done.lock() {
            Ok(mut d) => std::mem::take(&mut *d),
            Err(_) => return Vec::new(),
        };
        done.into_iter()
            .filter_map(|(key, bitmap)| {
                let bitmap = bitmap?;
                self.pending.remove(&key);
                Some((key, bitmap))
            })
            .collect()
    }
}

fn spawn<K: Job>(
    done: Done<K>,
    wake: Arc<dyn Fn() + Send + Sync>,
    collection: fontique::Collection,
) -> mpsc::Sender<K> {
    let (tx, rx) = mpsc::channel::<K>();
    let spawned = std::thread::Builder::new()
        .name(K::THREAD.into())
        .spawn(move || {
            let mut raster = Rasterizer::new(collection);
            while let Ok(first) = rx.recv() {
                // 一次收完排队的，画完只唤醒一次。
                let mut batch = vec![first];
                batch.extend(rx.try_iter());
                let drawn: Vec<_> = batch
                    .into_iter()
                    .map(|key| {
                        let bitmap = key.draw(&mut raster);
                        (key, bitmap)
                    })
                    .collect();
                if let Ok(mut d) = done.lock() {
                    d.extend(drawn);
                }
                wake();
            }
        });
    if let Err(e) = spawned {
        eprintln!("[{}] 光栅化线程起不来：{e}", K::THREAD);
    }
    tx
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::danmaku_overlay::{Item, Style};

    #[test]
    fn plain_row_has_margins_for_the_stroke() {
        let g = row_geometry((100.0, 30.0), (0.0, 0.0), 2.5, false, 2.0);
        // 描边 2.5 → 留 3 + 1 = 4。
        assert_eq!(g.size.margin, 4);
        assert_eq!((g.size.width, g.size.height), (108, 38));
        assert_eq!(g.text, (4.0, 4.0));
        assert_eq!(g.border, None);
    }

    #[test]
    fn badge_sits_left_and_bottom_aligned() {
        let g = row_geometry((100.0, 30.0), (20.0, 18.0), 0.0, false, 1.0);
        assert_eq!(g.size.margin, 1);
        assert_eq!(g.row, (120.0, 30.0));
        assert_eq!(g.badge, (1.0, 1.0 + 12.0));
        assert_eq!(g.text, (21.0, 1.0));
    }

    #[test]
    fn self_send_pads_and_draws_at_least_a_pixel_wide_border() {
        let g = row_geometry((100.0, 30.0), (0.0, 0.0), 0.0, true, 2.0);
        // 左右各让 2 逻辑像素 = 4 物理像素。
        assert_eq!(g.row, (108.0, 30.0));
        assert_eq!(g.text, (1.0 + 4.0, 1.0));
        // 不描边时框是 1 逻辑像素。
        assert_eq!(g.border, Some(2.0));
        let thick = row_geometry((100.0, 30.0), (0.0, 0.0), 6.0, true, 2.0);
        assert_eq!(thick.border, Some(6.0));
    }

    #[test]
    fn fake_bold_follows_skia_ratio() {
        assert!((fake_bold_width(9.0) - 9.0 / 24.0).abs() < 1e-5);
        assert!((fake_bold_width(36.0) - 36.0 / 32.0).abs() < 1e-5);
        assert!((fake_bold_width(72.0) - 72.0 / 32.0).abs() < 1e-5);
    }

    #[test]
    fn measure_matches_the_drawn_row() {
        let mut raster = Rasterizer::new(fontique::Collection::new(fontique::CollectionOptions {
            shared: true,
            system_fonts: true,
        }));
        // 空正文不靠字体：只有自己发的左右各让 2。
        assert_eq!(raster.measure("", "", 20.0, 700, false), Some(0.0));
        assert_eq!(raster.measure("", "", 20.0, 700, true), Some(4.0));
        // 机器上有字体时（CI 容器里可能没有），量出来的宽度与画出来的行框一致。
        let Some(plain) = raster.measure("Ab弹幕", "(3)", 20.0, 700, false) else {
            return;
        };
        let mine = raster.measure("Ab弹幕", "(3)", 20.0, 700, true);
        assert!(mine.is_some_and(|w| (w - plain - 4.0).abs() < 1e-3));
        let longer = raster.measure("Ab弹幕Ab弹幕", "(3)", 20.0, 700, false);
        assert!(longer.is_some_and(|w| w > plain));
        let item = Item {
            text: "Ab弹幕".into(),
            badge: "(3)".into(),
            rgb: 0xff_ff_ff,
            x: 0.0,
            y: 0.0,
            speed: 0.0,
            start_ms: 0,
            end_ms: 1,
            self_send: false,
            style: Style {
                font_size: 20.0,
                font_weight: 700,
                stroke_width: 0.0,
            },
        };
        let Some(bitmap) = raster.draw(&SpriteKey::new(&item, 1.0)) else {
            panic!("建不出小图");
        };
        // 小图 = 行框向上取整 + 两边各 1px 留边。
        let drawn = bitmap.size.width - 2 * bitmap.size.margin;
        assert_eq!(drawn, plain.ceil() as u32);
    }

    #[test]
    fn rasterizes_text_with_system_fonts() {
        // 测试线程上没有 Slint 平台（macOS 上也建不起来），直接用系统字体建集合。
        let mut raster = Rasterizer::new(fontique::Collection::new(fontique::CollectionOptions {
            shared: true,
            system_fonts: true,
        }));
        let item = Item {
            text: "Ab弹幕".into(),
            badge: "(3)".into(),
            rgb: 0xff_ff_ff,
            x: 0.0,
            y: 0.0,
            speed: 0.0,
            start_ms: 0,
            end_ms: 1,
            self_send: true,
            style: Style {
                font_size: 20.0,
                font_weight: 700,
                stroke_width: 1.0,
            },
        };
        let Some(bitmap) = raster.draw(&SpriteKey::new(&item, 2.0)) else {
            panic!("建不出小图");
        };
        let SpriteSize { width, height, .. } = bitmap.size;
        assert_eq!(bitmap.pixels.len(), width as usize * height as usize * 4);
        // 自己发的框总会画出来，不依赖机器上有没有字体。
        assert!(bitmap.pixels.as_chunks::<4>().0.iter().any(|p| p[3] > 0));
        assert!(height >= 2 * bitmap.size.margin);
    }
}
