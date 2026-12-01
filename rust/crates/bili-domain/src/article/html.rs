//! 老专栏 HTML → 正文块（替代 `html_render.dart` 在界面层的边解析边画）。
//!
//! 专栏正文是服务端生成的一小撮固定标签（`p`/`h1-6`/`figure`/`img`/
//! `blockquote`/`ul`/`ol`/`pre`/`hr`/`strong`/`span`/`a`/`br`），所以这里只
//! 写一个够用的宽松解析：不认识的标签当容器往里走，未闭合的标签在父级
//! 闭合时一并收掉，不会因为一处坏标签丢掉整篇。
//!
//! 与基线（flutter_html）的对照：
//!
//! - 段落、小标题、引用、列表、代码、分割线各成一块；
//! - `<img>`：地址取 `src`，没有再取 `data-src`，去掉 `@` 后的裁剪参数；
//!   含 `/mall/` 的商品图不显示；含 `/emote/` 的是表情（22 像素，等于
//!   `20 × 1.1`）；`class` 含 `cut-off` 或 `style` 有 `max-height` 的是图片
//!   分割线；
//! - `h1`/`h2` 21 号粗体，`h3`–`h6` 16 号粗体，`figcaption` 15.75 号居中；
//! - 空白按 HTML 规则折叠，`<br>` 换行，`<pre>` 原样保留；
//! - `<a>` 只上色不可点（同基线）。

use super::{
    ArticleBlock, ArticleBlockKind, ArticleCode, ArticleListItem, ArticleNode, ArticleNodeKind,
    ArticlePic, parse_hex_color,
};

// ======================================== 解析成树

#[derive(Debug, Clone)]
enum Node {
    Element(Element),
    Text(String),
}

#[derive(Debug, Clone, Default)]
struct Element {
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<Node>,
}

impl Element {
    fn attr(&self, key: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    fn has_attr(&self, key: &str) -> bool {
        self.attrs.iter().any(|(k, _)| k == key)
    }

    fn class_has(&self, needle: &str) -> bool {
        self.attr("class").is_some_and(|c| c.contains(needle))
    }
}

const VOID: &[&str] = &[
    "br", "img", "hr", "input", "meta", "link", "source", "wbr", "area", "col", "embed",
];
const RAW_TEXT: &[&str] = &["script", "style"];

fn parse(html: &str) -> Vec<Node> {
    let mut stack: Vec<Element> = vec![Element::default()];
    let bytes = html.as_bytes();
    let mut i = 0;
    let mut text_start = 0;

    let flush_text = |stack: &mut Vec<Element>, raw: &str| {
        if raw.is_empty() {
            return;
        }
        if let Some(top) = stack.last_mut() {
            top.children.push(Node::Text(decode_entities(raw)));
        }
    };

    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        let rest = &html[i..];
        // 注释 / doctype
        if rest.starts_with("<!--") {
            flush_text(&mut stack, &html[text_start..i]);
            let end = rest.find("-->").map_or(html.len(), |p| i + p + 3);
            i = end;
            text_start = i;
            continue;
        }
        if rest.starts_with("<!") || rest.starts_with("<?") {
            flush_text(&mut stack, &html[text_start..i]);
            let end = rest.find('>').map_or(html.len(), |p| i + p + 1);
            i = end;
            text_start = i;
            continue;
        }
        let is_end = rest.starts_with("</");
        let name_start = i + if is_end { 2 } else { 1 };
        let name_len = html[name_start..]
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .unwrap_or(html.len() - name_start);
        if name_len == 0 {
            // 不是标签，当文字。
            i += 1;
            continue;
        }
        flush_text(&mut stack, &html[text_start..i]);
        let name = html[name_start..name_start + name_len].to_ascii_lowercase();
        let (attrs, self_closing, tag_end) = parse_attrs(html, name_start + name_len);
        i = tag_end;
        text_start = i;

        if is_end {
            close(&mut stack, &name);
            continue;
        }
        // 段落 / 列表项遇到同类开头时先收掉上一个（HTML 的隐式闭合）。
        if matches!(name.as_str(), "p" | "li") && stack.last().is_some_and(|top| top.name == name) {
            close(&mut stack, &name);
        }
        let element = Element {
            name: name.clone(),
            attrs,
            children: Vec::new(),
        };
        if self_closing || VOID.contains(&name.as_str()) {
            if let Some(top) = stack.last_mut() {
                top.children.push(Node::Element(element));
            }
            continue;
        }
        if RAW_TEXT.contains(&name.as_str()) {
            // 内容整段跳过（这类内容不显示）。
            let close_tag = format!("</{name}");
            let end = html[i..]
                .to_ascii_lowercase()
                .find(&close_tag)
                .map_or(html.len(), |p| i + p);
            i = html[end..].find('>').map_or(html.len(), |p| end + p + 1);
            text_start = i;
            continue;
        }
        stack.push(element);
    }
    flush_text(&mut stack, &html[text_start..]);
    while stack.len() > 1 {
        pop_into_parent(&mut stack);
    }
    stack.pop().map(|root| root.children).unwrap_or_default()
}

fn close(stack: &mut Vec<Element>, name: &str) {
    // 栈里没有这个标签就忽略这个闭合标签。
    if let Some(pos) = stack.iter().rposition(|e| e.name == name)
        && pos > 0
    {
        while stack.len() > pos {
            pop_into_parent(stack);
        }
    }
}

fn pop_into_parent(stack: &mut Vec<Element>) {
    if let Some(done) = stack.pop()
        && let Some(parent) = stack.last_mut()
    {
        parent.children.push(Node::Element(done));
    }
}

/// 从标签名之后解析属性，返回 (属性, 是否自闭合, `>` 之后的位置)。
fn parse_attrs(html: &str, mut i: usize) -> (Vec<(String, String)>, bool, usize) {
    let bytes = html.as_bytes();
    let mut attrs = Vec::new();
    let mut self_closing = false;
    loop {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            return (attrs, self_closing, i);
        }
        match bytes[i] {
            b'>' => return (attrs, self_closing, i + 1),
            b'/' => {
                self_closing = true;
                i += 1;
                continue;
            }
            _ => {}
        }
        self_closing = false;
        let key_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && !matches!(bytes[i], b'=' | b'>' | b'/')
        {
            i += 1;
        }
        let key = html[key_start..i].to_ascii_lowercase();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let quote = bytes[i];
                let start = i + 1;
                let end = bytes[start..]
                    .iter()
                    .position(|b| *b == quote)
                    .map_or(bytes.len(), |p| start + p);
                value = decode_entities(&html[start..end]);
                i = (end + 1).min(bytes.len());
            } else {
                let start = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
                    i += 1;
                }
                value = decode_entities(&html[start..i]);
            }
        }
        if key.is_empty() {
            i += 1;
        } else {
            attrs.push((key, value));
        }
    }
}

fn decode_entities(raw: &str) -> String {
    if !raw.contains('&') {
        return raw.to_owned();
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        rest = &rest[pos..];
        let end = rest[1..].find(';').map(|p| p + 1).filter(|p| *p <= 10);
        let decoded = end.and_then(|end| {
            let entity = &rest[1..end];
            let ch = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" | "#39" => Some('\''),
                "nbsp" => Some('\u{a0}'),
                _ => entity
                    .strip_prefix("#x")
                    .or_else(|| entity.strip_prefix("#X"))
                    .and_then(|h| u32::from_str_radix(h, 16).ok())
                    .or_else(|| entity.strip_prefix('#').and_then(|d| d.parse().ok()))
                    .and_then(char::from_u32),
            };
            ch.map(|c| (c, end))
        });
        match decoded {
            Some((c, end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

// ======================================== 树 → 块

const BLOCK_TAGS: &[&str] = &[
    "p",
    "div",
    "section",
    "article",
    "figure",
    "figcaption",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "blockquote",
    "ul",
    "ol",
    "li",
    "pre",
    "hr",
    "table",
    "header",
    "footer",
    "main",
    "body",
    "html",
];

const BODY_FONT: f64 = 16.0;
const H12_FONT: f64 = 21.0;
const CAPTION_FONT: f64 = 15.75;
/// 表情 22 像素 = 宿主的 `20 × size`。
const EMOTE_SIZE: f64 = 1.1;

/// 老专栏正文 HTML 转成正文块。
#[must_use]
pub fn html_to_blocks(html: &str) -> Vec<ArticleBlock> {
    let nodes = parse(html);
    let mut out = Vec::new();
    let mut inline = Inline::splitting(BODY_FONT);
    walk_blocks(&nodes, &mut out, &mut inline);
    inline.flush(&mut out, ArticleBlockKind::Text, 0);
    out
}

fn is_block(node: &Node) -> bool {
    match node {
        Node::Element(e) => BLOCK_TAGS.contains(&e.name.as_str()) || is_block_image(e),
        Node::Text(_) => false,
    }
}

fn is_block_image(e: &Element) -> bool {
    e.name == "img" && !image_url(e).is_some_and(|u| u.contains("/emote/"))
}

fn walk_blocks(nodes: &[Node], out: &mut Vec<ArticleBlock>, pending: &mut Inline) {
    for node in nodes {
        if !is_block(node) {
            pending.push_node(node, Style::default(), out);
            continue;
        }
        pending.flush(out, ArticleBlockKind::Text, 0);
        let Node::Element(e) = node else { continue };
        block_element(e, out);
    }
}

fn block_element(e: &Element, out: &mut Vec<ArticleBlock>) {
    match e.name.as_str() {
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            let size = if matches!(e.name.as_str(), "h1" | "h2") {
                H12_FONT
            } else {
                BODY_FONT
            };
            let mut inline = Inline::new(size);
            let style = Style {
                bold: true,
                ..Style::default()
            };
            inline.push_children(&e.children, style, out);
            inline.flush(out, ArticleBlockKind::Heading, align_of(e));
        }
        "p" => {
            let mut inline = Inline::splitting(BODY_FONT);
            inline.push_children(&e.children, Style::default(), out);
            inline.flush(out, ArticleBlockKind::Text, align_of(e));
        }
        "hr" => out.push(ArticleBlock::new(ArticleBlockKind::Line)),
        "img" => push_image(e, out),
        "figcaption" => {
            let mut inline = Inline::new(CAPTION_FONT);
            inline.push_children(&e.children, Style::default(), out);
            inline.flush(out, ArticleBlockKind::Text, 1);
        }
        "blockquote" => {
            let mut inline = Inline::new(BODY_FONT);
            push_quote(&e.children, &mut inline, out);
            inline.flush(out, ArticleBlockKind::Quote, 0);
        }
        "ul" | "ol" => {
            let mut block = ArticleBlock::new(ArticleBlockKind::List);
            let ordered = e.name == "ol";
            let mut order = 0;
            for child in &e.children {
                let Node::Element(li) = child else { continue };
                if li.name != "li" {
                    continue;
                }
                order += 1;
                let mut inline = Inline::new(BODY_FONT);
                inline.push_children(&li.children, Style::default(), out);
                let nodes = inline.take();
                if nodes.is_empty() {
                    continue;
                }
                block.list_items.push(ArticleListItem {
                    level: 1,
                    order: if ordered { order } else { 0 },
                    nodes,
                });
            }
            if !block.list_items.is_empty() {
                out.push(block);
            }
        }
        "pre" => {
            let content = e
                .attr("codecontent")
                .map_or_else(|| raw_text(&e.children), str::to_owned);
            let lang = e
                .attr("class")
                .and_then(|c| {
                    c.split_whitespace()
                        .find(|w| w.starts_with("language-") || w.starts_with("lang-"))
                })
                .map(|w| {
                    w.strip_prefix("lang-")
                        .map_or_else(|| w.to_owned(), |l| format!("language-{l}"))
                })
                .unwrap_or_default();
            if !content.trim().is_empty() {
                let mut block = ArticleBlock::new(ArticleBlockKind::Code);
                block.code = Some(ArticleCode::new(content, lang));
                out.push(block);
            }
        }
        // figure / div / section / li 等容器：往里走。
        _ => {
            let mut inline = Inline::splitting(BODY_FONT);
            walk_blocks(&e.children, out, &mut inline);
            inline.flush(out, ArticleBlockKind::Text, align_of(e));
        }
    }
}

fn push_quote(children: &[Node], inline: &mut Inline, out: &mut Vec<ArticleBlock>) {
    for child in children {
        match child {
            Node::Element(e) if BLOCK_TAGS.contains(&e.name.as_str()) && e.name != "hr" => {
                if !inline.nodes.is_empty() {
                    inline.newline();
                }
                push_quote(&e.children, inline, out);
            }
            other => inline.push_node(other, Style::default(), out),
        }
    }
}

fn raw_text(children: &[Node]) -> String {
    let mut s = String::new();
    for child in children {
        match child {
            Node::Text(t) => s.push_str(t),
            Node::Element(e) if e.name == "br" => s.push('\n'),
            Node::Element(e) => s.push_str(&raw_text(&e.children)),
        }
    }
    s
}

fn align_of(e: &Element) -> i64 {
    let style = e.attr("style").unwrap_or_default().replace(' ', "");
    let class = e.attr("class").unwrap_or_default();
    if style.contains("text-align:center") || class.contains("align-center") {
        1
    } else if style.contains("text-align:right") || class.contains("align-right") {
        2
    } else {
        0
    }
}

/// 图片地址：有 `src` 属性就用它（哪怕为空，同基线），否则 `data-src`；
/// 去掉 `@` 之后的裁剪参数。
fn image_url(e: &Element) -> Option<String> {
    let raw = if e.has_attr("src") {
        e.attr("src")
    } else {
        e.attr("data-src")
    }?;
    let url = raw.split('@').next().unwrap_or(raw);
    (!url.is_empty()).then(|| url.to_owned())
}

fn max_height(e: &Element) -> Option<f64> {
    let style = e.attr("style")?.replace(' ', "");
    let pos = style.find("max-height:")?;
    let digits: String = style[pos + "max-height:".len()..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    let rest = &style[pos + "max-height:".len() + digits.len()..];
    (rest.starts_with("px") && !digits.is_empty())
        .then(|| digits.parse().ok())
        .flatten()
}

fn dimension(e: &Element, keys: &[&str]) -> Option<f64> {
    keys.iter()
        .find_map(|k| e.attr(k))
        .and_then(|v| v.trim_end_matches("px").parse::<f64>().ok())
        .filter(|v| *v > 0.0)
}

fn push_image(e: &Element, out: &mut Vec<ArticleBlock>) {
    let Some(url) = image_url(e) else { return };
    if url.contains("/mall/") {
        return;
    }
    let height = max_height(e);
    if e.class_has("cut-off") || height.is_some() {
        let mut block = ArticleBlock::new(ArticleBlockKind::Line);
        block.pics.push(ArticlePic::new(url, None, height));
        out.push(block);
        return;
    }
    let mut block = ArticleBlock::new(ArticleBlockKind::Pic);
    block.pics.push(ArticlePic::new(
        url,
        dimension(e, &["width", "data-width", "data-w"]),
        dimension(e, &["height", "data-height", "data-h"]),
    ));
    out.push(block);
}

// ======================================== 行内

#[derive(Debug, Clone, Default)]
struct Style {
    bold: bool,
    italic: bool,
    strike: bool,
    color: Option<u32>,
    href: Option<String>,
}

#[derive(Debug)]
struct Inline {
    font_size: f64,
    /// 遇到块级标签时断开成新块（段落、顶层）；`false` 时当行内容器
    /// （列表项、小标题、引用里的 `<p>`）。
    split_blocks: bool,
    nodes: Vec<ArticleNode>,
    /// 上一个字符是不是空白（折叠用）。
    last_space: bool,
}

impl Inline {
    fn new(font_size: f64) -> Self {
        Self {
            font_size,
            split_blocks: false,
            nodes: Vec::new(),
            last_space: true,
        }
    }

    fn splitting(font_size: f64) -> Self {
        Self {
            split_blocks: true,
            ..Self::new(font_size)
        }
    }

    fn push_children(&mut self, children: &[Node], style: Style, out: &mut Vec<ArticleBlock>) {
        for child in children {
            self.push_node(child, style.clone(), out);
        }
    }

    fn push_node(&mut self, node: &Node, mut style: Style, out: &mut Vec<ArticleBlock>) {
        match node {
            Node::Text(t) => self.push_text(t, &style),
            Node::Element(e) => match e.name.as_str() {
                "br" => self.newline(),
                "img" => {
                    let Some(url) = image_url(e) else { return };
                    if url.contains("/mall/") {
                        return;
                    }
                    if url.contains("/emote/") {
                        self.last_space = false;
                        self.nodes.push(ArticleNode {
                            kind: ArticleNodeKind::Emoji,
                            text: e.attr("alt").unwrap_or_default().to_owned(),
                            font_size: self.font_size,
                            emoji_url: Some(url),
                            emoji_size: EMOTE_SIZE,
                            ..ArticleNode::default()
                        });
                    } else {
                        // 段内的大图：先把前面的字收成一段。
                        self.flush(out, ArticleBlockKind::Text, 0);
                        push_image(e, out);
                    }
                }
                name if self.split_blocks && BLOCK_TAGS.contains(&name) => {
                    self.flush(out, ArticleBlockKind::Text, 0);
                    block_element(e, out);
                }
                _ => {
                    match e.name.as_str() {
                        "strong" | "b" => style.bold = true,
                        "em" | "i" => style.italic = true,
                        "s" | "del" | "strike" => style.strike = true,
                        "a" => style.href = e.attr("href").map(str::to_owned),
                        _ => {}
                    }
                    if let Some(color) = e.attr("style").and_then(style_color) {
                        style.color = Some(color);
                    }
                    self.push_children(&e.children, style, out);
                }
            },
        }
    }

    fn push_text(&mut self, raw: &str, style: &Style) {
        let mut text = String::with_capacity(raw.len());
        for c in raw.chars() {
            if c.is_whitespace() && c != '\u{a0}' {
                if !self.last_space {
                    text.push(' ');
                    self.last_space = true;
                }
            } else {
                text.push(c);
                self.last_space = false;
            }
        }
        if text.is_empty() {
            return;
        }
        // 链接：同基线只上主色、**不可点**（flutter_html 没给 onLinkTap）；
        // 地址留在 `jump_url`，要不要可点等所有者定（#487）。
        let href = style
            .href
            .as_deref()
            .filter(|h| !h.is_empty())
            .map(normalize_href);
        let node = ArticleNode {
            kind: if href.is_some() {
                ArticleNodeKind::Rich
            } else {
                ArticleNodeKind::Word
            },
            text,
            font_size: self.font_size,
            bold: style.bold,
            italic: style.italic,
            strikethrough: style.strike,
            color: style.color,
            jump_url: href,
            emoji_size: 1.0,
            ..ArticleNode::default()
        };
        // 同样式的相邻文字并成一个节点。
        if let Some(last) = self.nodes.last_mut()
            && same_style(last, &node)
        {
            last.text.push_str(&node.text);
            return;
        }
        self.nodes.push(node);
    }

    fn newline(&mut self) {
        // 换行前的尾随空格去掉。
        if let Some(last) = self.nodes.last_mut()
            && last.kind != ArticleNodeKind::Emoji
            && last.text.ends_with(' ')
        {
            last.text.pop();
        }
        self.push_raw("\n");
        self.last_space = true;
    }

    fn push_raw(&mut self, text: &str) {
        if let Some(last) = self.nodes.last_mut()
            && last.kind == ArticleNodeKind::Word
        {
            last.text.push_str(text);
            return;
        }
        self.nodes.push(ArticleNode {
            text: text.to_owned(),
            font_size: self.font_size,
            emoji_size: 1.0,
            ..ArticleNode::default()
        });
    }

    /// 取走攒下的节点（首尾空白已裁）。
    fn take(&mut self) -> Vec<ArticleNode> {
        let mut nodes = std::mem::take(&mut self.nodes);
        self.last_space = true;
        if let Some(first) = nodes.first_mut()
            && first.kind != ArticleNodeKind::Emoji
        {
            first.text = first.text.trim_start().to_owned();
        }
        if let Some(last) = nodes.last_mut()
            && last.kind != ArticleNodeKind::Emoji
        {
            last.text = last.text.trim_end().to_owned();
        }
        nodes.retain(|n| n.kind == ArticleNodeKind::Emoji || !n.text.is_empty());
        nodes
    }

    fn flush(&mut self, out: &mut Vec<ArticleBlock>, kind: ArticleBlockKind, align: i64) {
        let nodes = self.take();
        if nodes.is_empty() {
            return;
        }
        let mut block = ArticleBlock::new(kind);
        block.align = align;
        block.nodes = nodes;
        out.push(block);
    }
}

fn same_style(a: &ArticleNode, b: &ArticleNode) -> bool {
    a.kind != ArticleNodeKind::Emoji
        && a.kind == b.kind
        && a.bold == b.bold
        && a.italic == b.italic
        && a.strikethrough == b.strikethrough
        && a.color == b.color
        && a.jump_url == b.jump_url
        && (a.font_size - b.font_size).abs() < f64::EPSILON
}

/// 协议相对地址补成 https。
fn normalize_href(href: &str) -> String {
    if href.starts_with("//") {
        format!("https:{href}")
    } else {
        href.to_owned()
    }
}

/// 行内 `style` 里的 `color`（只认 `#rrggbb` 与 `rgb(r,g,b)`）。
fn style_color(style: &str) -> Option<u32> {
    let compact = style.replace(' ', "").to_ascii_lowercase();
    let value = compact
        .split(';')
        .find_map(|decl| decl.strip_prefix("color:"))?;
    if value.starts_with('#') && value.len() == 7 {
        return parse_hex_color(value);
    }
    let inner = value.strip_prefix("rgb(")?.strip_suffix(')')?;
    let mut parts = inner.split(',').map(|p| p.parse::<u8>().ok());
    let (r, g, b) = (parts.next()??, parts.next()??, parts.next()??);
    Some(0xFF00_0000 | (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn texts(block: &ArticleBlock) -> String {
        block.nodes.iter().map(|n| n.text.as_str()).collect()
    }

    #[test]
    fn paragraphs_headings_and_inline_styles() {
        let blocks = html_to_blocks(
            "<h1>标题</h1><p>普通 <strong>粗体</strong> <a href=\"//b23.tv/x\">链接</a><br/>第二行&amp;</p>\
             <p style=\"text-align: center\"><span style=\"color: #ff0000\">红</span></p>",
        );
        assert_eq!(blocks.len(), 3);
        assert_eq!(blocks[0].kind, ArticleBlockKind::Heading);
        assert!(blocks[0].nodes[0].bold);
        assert!((blocks[0].nodes[0].font_size - H12_FONT).abs() < f64::EPSILON);
        assert_eq!(texts(&blocks[1]), "普通 粗体 链接\n第二行&");
        let link = blocks[1]
            .nodes
            .iter()
            .find(|n| n.kind == ArticleNodeKind::Rich)
            .unwrap();
        assert_eq!(link.jump_url.as_deref(), Some("https://b23.tv/x"));
        assert_eq!(link.tap, None);
        assert_eq!(link.rich_type, None);
        assert_eq!(blocks[2].align, 1);
        assert_eq!(blocks[2].nodes[0].color, Some(0xFFFF_0000));
    }

    #[test]
    fn images_emotes_and_cut_off_lines() {
        let blocks = html_to_blocks(
            "<figure class=\"img-box\"><img data-src=\"//i0.hdslb.com/a.jpg@1e_1c.webp\" width=\"100\" height=\"300\"><figcaption>图注</figcaption></figure>\
             <p>前<img src=\"//i0.hdslb.com/emote/x.png\" alt=\"[doge]\">后</p>\
             <figure><img class=\"cut-off-5\" data-src=\"//i0.hdslb.com/line.png\"></figure>\
             <p><img src=\"//i0.hdslb.com/mall/goods.png\"></p><hr>",
        );
        let kinds: Vec<_> = blocks.iter().map(|b| b.kind).collect();
        assert_eq!(
            kinds,
            vec![
                ArticleBlockKind::Pic,
                ArticleBlockKind::Text,
                ArticleBlockKind::Text,
                ArticleBlockKind::Line,
                ArticleBlockKind::Line,
            ]
        );
        let pic = &blocks[0].pics[0];
        assert_eq!(pic.url, "//i0.hdslb.com/a.jpg");
        assert!(pic.is_long_pic);
        assert_eq!(blocks[1].align, 1);
        assert!((blocks[1].nodes[0].font_size - CAPTION_FONT).abs() < f64::EPSILON);
        let emote = &blocks[2].nodes[1];
        assert_eq!(emote.kind, ArticleNodeKind::Emoji);
        assert_eq!(emote.text, "[doge]");
        assert_eq!(blocks[3].pics[0].url, "//i0.hdslb.com/line.png");
        assert!(blocks[4].pics.is_empty());
    }

    #[test]
    fn quote_list_and_code() {
        let blocks = html_to_blocks(
            "<blockquote><p>一</p><p>二</p></blockquote>\
             <ol><li>甲</li><li><p>乙</p></li></ol><ul><li>丙<li>丁</ul>\
             <figure class=\"code-box\"><pre class=\"language-rust\" codecontent=\"fn a() {}\n\">ignored</pre></figure>\
             <pre class=\"lang-js\">let a = 1 &lt; 2;</pre>",
        );
        assert_eq!(blocks[0].kind, ArticleBlockKind::Quote);
        assert_eq!(texts(&blocks[0]), "一\n二");
        assert_eq!(blocks[1].list_items.len(), 2);
        assert_eq!(blocks[1].list_items[1].order, 2);
        assert_eq!(blocks[2].list_items.len(), 2);
        assert_eq!(blocks[2].list_items[1].order, 0);
        let code = blocks[3].code.as_ref().unwrap();
        assert_eq!(code.content, "fn a() {}\n");
        assert_eq!(code.languages, vec!["rust"]);
        let code = blocks[4].code.as_ref().unwrap();
        assert_eq!(code.content, "let a = 1 < 2;");
        assert_eq!(code.lang, "language-js");
    }

    #[test]
    fn bare_text_and_broken_markup_survive() {
        let blocks =
            html_to_blocks("只有文字 <b>没闭合 <p>新段</div>尾巴<!-- c --><script>x</script>");
        let all: Vec<String> = blocks.iter().map(texts).collect();
        assert_eq!(all, vec!["只有文字 没闭合", "新段尾巴"]);
        assert!(html_to_blocks("").is_empty());
        assert!(html_to_blocks("   ").is_empty());
    }
}
