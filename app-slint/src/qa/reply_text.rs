//! 使用真实 Slint Text 度量和指针事件验证排版与命中，无需联网或 Flutter。
#![allow(clippy::expect_used)]
use slint::platform::WindowEvent;
use slint::{ComponentHandle, LogicalPosition, Model};
use std::cell::RefCell;
use std::rc::Rc;

slint::slint! {
    #[edition = "1.19"]
    import { ReplyText, ReplyTextSpan } from "../../ui/reply_text.slint";
    export { ReplyTextEngine, ReplyTextLayout, ReplyTextRun, ReplyTextSpan } from "../../ui/reply_text.slint";
    export component Measure inherits Window {
        in property <string> value;
        in property <bool> bold;
        in property <float> size: 14;
        out property <float> advance: label.preferred-width / 1px;
        label := Text {
            text: root.value;
            font-family: "sans-serif";
            font-size: root.size * 1px;
            font-weight: root.bold ? 700 : 400;
            wrap: no-wrap;
        }
    }
    export component AppWindow inherits Window {
        width: 320px;
        height: 520px;
        background: #fff8f8;
        default-font-family: "sans-serif";
        in property <[ReplyTextSpan]> spans;
        in property <int> limit;
        in property <float> body-width: 320;
        out property <float> text-height: body.height / 1px;
        callback link(string);
        body := ReplyText {
            x: 0px; y: 0px;
            width: root.body-width * 1px;
            spans: root.spans;
            max-lines: root.limit;
            font-family: root.default-font-family;
            link(url) => { root.link(url); }
        }
    }
}

// 把 `src/reply_text.rs` 再编一份挂在本模块下，让它的 `super::AppWindow` 等指向
// 上面 `slint!` 的测试窗口，而不是整个应用的窗口。重复加载是有意的。
#[path = "../reply_text.rs"]
#[allow(clippy::duplicate_mod, clippy::module_inception)]
mod reply_text;

use crate::fonts;

fn click(app: &AppWindow, x: f32, y: f32) {
    use slint::platform::PointerEventButton;
    app.window().dispatch_event(WindowEvent::PointerPressed {
        position: LogicalPosition::new(x, y),
        button: PointerEventButton::Left,
    });
    app.window().dispatch_event(WindowEvent::PointerReleased {
        position: LogicalPosition::new(x, y),
        button: PointerEventButton::Left,
    });
}

#[test]
fn real_text_metrics_and_clicks_survive_reflow_and_preview_clipping() {
    if std::env::var_os("KK_TEXT_SNAPSHOT").is_none() {
        i_slint_backend_testing::init_no_event_loop();
    } else {
        slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
            i_slint_backend_testing::TestingBackendOptions {
                renderer_name: Some("software".into()),
                ..Default::default()
            },
        )))
        .expect("测试前提必须成立");
    }
    let app = AppWindow::new().expect("测试前提必须成立");
    fonts::install();
    reply_text::install(&app);
    let measure = Measure::new().expect("创建参考 Text");
    for size in [14., 28.] {
        measure.set_size(size);
        for bold in [false, true] {
            measure.set_bold(bold);
            for text in ["Hello ", "中文，", "e\u{301}", "12:34", "👩‍👩‍👧‍👦", "高中👁👁，"]
            {
                measure.set_value(text.into());
                let input = reply_text::model(vec![reply_text::Span {
                    text: text.into(),
                    bold,
                    link: String::new(),
                    emote: None,
                    ..Default::default()
                }]);
                let flow = app.global::<ReplyTextEngine>().invoke_layout(
                    input,
                    10000.,
                    0,
                    "sans-serif".into(),
                    size,
                    0,
                    false,
                    "".into(),
                );
                // Slint preferred-width 向上取整；排字仍保留浮点推进宽度。
                let actual: f32 = flow.runs.iter().map(|r| r.width).sum();
                assert!(
                    (actual.ceil() - measure.get_advance()).abs() < 0.1,
                    "字宽必须与 Slint Text 一致：{text:?}, {size}, bold={bold}, {actual} vs {}",
                    measure.get_advance()
                );
            }
        }
    }
    let spans = reply_text::model(vec![
        reply_text::Span {
            text: "置顶 ".into(),
            bold: true,
            ..Default::default()
        },
        reply_text::Span {
            text: "中文、👩‍👩‍👧‍👦 e\u{301}，后面是链接：".into(),
            ..Default::default()
        },
        reply_text::Span {
            text: "@昵称 ".into(),
            link: "kk:1".into(),
            bold: false,
            emote: None,
            ..Default::default()
        },
        reply_text::Span {
            text: "https://example.invalid/abcdefghijklmnopqrstuvwxyz 12:34 #话题#".into(),
            link: "kk:7".into(),
            bold: false,
            emote: None,
            ..Default::default()
        },
        reply_text::Span {
            text: "，后续正文\n\n    *普通文本* <b>不是标签</b>".into(),
            ..Default::default()
        },
    ]);
    app.set_spans(spans.clone());
    let hits = Rc::new(RefCell::new(Vec::new()));
    app.on_link({
        let hits = hits.clone();
        move |url| hits.borrow_mut().push(url.to_string())
    });
    let height = app.get_text_height();
    assert!(
        height > 30. && height < 300.,
        "不应将多行正文的高度当成单行高度：{height}"
    );
    let wide = app.global::<ReplyTextEngine>().invoke_layout(
        spans.clone(),
        320.,
        0,
        "sans-serif".into(),
        14.,
        0,
        false,
        "".into(),
    );
    for run in wide
        .runs
        .iter()
        .filter(|r| !r.link.is_empty() && r.hit_width > 0.)
    {
        click(
            &app,
            run.x + run.hit_width / 2.,
            run.y + wide.line_height / 2.,
        );
        assert_eq!(
            hits.borrow().last().map(String::as_str),
            Some(run.link.as_str())
        );
    }
    assert!(hits.borrow().iter().any(|s| s == "kk:1"));
    assert!(hits.borrow().iter().any(|s| s == "kk:7"));
    hits.borrow_mut().clear();
    click(&app, 319., 500.);
    assert!(hits.borrow().is_empty(), "正文之外不应触发链接");
    app.set_body_width(160.);
    assert!(app.get_text_height() > height, "窄屏必须重新换行");
    app.set_limit(2);
    assert!(app.get_text_height() <= 2. * wide.line_height + 0.1);
    hits.borrow_mut().clear();
    click(&app, 10., 3. * wide.line_height);
    assert!(hits.borrow().is_empty(), "第三行的链接不能命中");
    app.set_limit(0);
    app.set_body_width(320.);
    assert!((app.get_text_height() - height).abs() < 0.1);

    // RTL 片段的尾随空白在左侧，命中矩形必须随视觉顺序移动。
    let rtl = reply_text::model(vec![
        reply_text::Span {
            text: "שלום ".into(),
            link: "kk:1".into(),
            bold: false,
            emote: None,
            ..Default::default()
        },
        reply_text::Span {
            text: "עולם".into(),
            link: "kk:2".into(),
            bold: false,
            emote: None,
            ..Default::default()
        },
    ]);
    app.set_spans(rtl.clone());
    let _ = app.get_text_height();
    let flow = app.global::<ReplyTextEngine>().invoke_layout(
        rtl,
        320.,
        0,
        "sans-serif".into(),
        14.,
        0,
        false,
        "".into(),
    );
    for run in flow.runs.iter() {
        hits.borrow_mut().clear();
        click(
            &app,
            run.x + run.hit_x + run.hit_width / 2.,
            run.y + flow.line_height / 2.,
        );
        assert_eq!(
            hits.borrow().last().map(String::as_str),
            Some(run.link.as_str())
        );
        if run.hit_x > 0.1 {
            hits.borrow_mut().clear();
            click(&app, run.x + run.hit_x / 2., run.y + flow.line_height / 2.);
            assert!(hits.borrow().is_empty(), "RTL 行尾空白不能命中链接");
        }
    }
    app.set_spans(spans);
    let _ = app.get_text_height();

    // 表情（#385）：行内占一个边长的方块，所在行按表情加高，图回来后就地填。
    let emote = reply_text::model_with_images(
        vec![
            reply_text::Span {
                text: "前面".into(),
                ..Default::default()
            },
            reply_text::Span::emote("e".into(), 40.),
            reply_text::Span {
                text: "后面".into(),
                ..Default::default()
            },
        ],
        |_| None,
    );
    let flow = app.global::<ReplyTextEngine>().invoke_layout(
        emote.clone(),
        320.,
        0,
        "sans-serif".into(),
        14.,
        0,
        false,
        "".into(),
    );
    let pic = flow
        .runs
        .iter()
        .find(|r| r.emote == 1)
        .expect("应有表情片段");
    assert_eq!((pic.width, pic.height, pic.y), (40., 40., 0.));
    assert!(pic.text.is_empty(), "表情不画占位字");
    assert!((flow.height - 40.).abs() < 0.1, "行高应按表情加高");
    let text = flow.runs.iter().find(|r| r.emote < 0).expect("应有文字");
    assert!(
        (text.y - (40. - text.height) / 2.).abs() < 0.1,
        "文字竖直居中"
    );
    let image = slint::Image::from_rgba8(slint::SharedPixelBuffer::new(1, 1));
    assert!(reply_text::paint(&emote, "e", &image));
    assert!(!reply_text::paint(&emote, "x", &image));
    assert_eq!(emote.row_data(1).expect("表情片段").emote.size().width, 1);

    if let Some(path) = std::env::var_os("KK_TEXT_SNAPSHOT") {
        app.show().expect("测试前提必须成立");
        let shot = app.window().take_snapshot().expect("测试前提必须成立");
        image::save_buffer(
            path,
            shot.as_bytes(),
            shot.width(),
            shot.height(),
            image::ColorType::Rgba8,
        )
        .expect("测试前提必须成立");
    }
}

/// #532：emoji 字体接在 sans-serif 末尾，且只接一次。
#[test]
fn emoji_family_follows_sans_serif_once() {
    use slint::fontique_012::fontique::{Collection, CollectionOptions, GenericFamily};
    let mut c = Collection::new(CollectionOptions {
        shared: false,
        system_fonts: true,
    });
    let emoji: Vec<_> = c.generic_families(GenericFamily::Emoji).collect();
    let sans: Vec<_> = c.generic_families(GenericFamily::SansSerif).collect();
    fonts::append_emoji_to_sans_serif(&mut c);
    fonts::append_emoji_to_sans_serif(&mut c);
    let after: Vec<_> = c.generic_families(GenericFamily::SansSerif).collect();
    // 原有的在前、顺序不变；系统族在「自设的」之后还会再列一遍，只看前缀。
    assert_eq!(after[..sans.len()], sans[..]);
    for id in &emoji {
        // 只看我们自设的那份（前缀之后不再出现第二次）。
        assert!(
            !after[sans.len()..].contains(id) || !sans.contains(id),
            "emoji 字体已在 sans-serif 里时不再追加"
        );
        assert!(
            after[sans.len()..].iter().filter(|x| *x == id).count() <= 1,
            "emoji 字体只接一次"
        );
        // Linux 的 fontconfig 已把 emoji 字体列进 sans-serif，那就不动它的位置。
        if !sans.contains(id) {
            assert!(
                after.iter().position(|x| x == id) >= Some(sans.len()),
                "emoji 字体在正文字体之后"
            );
        }
    }
}
