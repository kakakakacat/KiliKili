//! 在真实动态流卡片上测出封面边界，覆盖大屏布局、转发和窄屏。
//! 设置 KK_DYN_COVER_SNAPSHOT_DIR 可同时导出 Slint 实际画面。
#![allow(clippy::expect_used)]

use std::{cell::Cell, rc::Rc, time::Duration};

use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};

slint::slint! {
    #[edition = "1.19"]
    import { DynCard, DynRow } from "../../ui/dyn_page.slint";
    import { Palette } from "std-widgets.slint";
    import { Design } from "../../ui/design.slint";
    export { DynFeed, DynPost, DynRow } from "../../ui/dyn_page.slint";

    export component DynCoverTest inherits Window {
        in property <length> window-w;
        in property <length> window-h;
        in property <length> card-w;
        in property <bool> compact;
        in property <bool> dark;
        in property <DynRow> fixture-row;
        width: window-w;
        height: window-h;
        background: Design.canvas;
        changed dark => { Palette.color-scheme = dark ? ColorScheme.dark : ColorScheme.light; }
        card := DynCard {
            x: root.compact ? 16px : 32px;
            y: 32px;
            width: root.card-w;
            item: root.fixture-row;
            compact: root.compact;
            index: 3;
        }
    }
}

const COVER: [u8; 4] = [38, 126, 154, 255];

fn row(forward: bool) -> DynRow {
    let video = DynPost {
        name: "示例作者".into(),
        video: true,
        video_title: "测试视频：封面标题和时长".into(),
        video_duration: "04:35".into(),
        video_badge: "充电专属".into(),
        video_cover: Image::from_rgba8(SharedPixelBuffer::clone_from_slice(&COVER, 1, 1)),
        ..Default::default()
    };
    if forward {
        DynRow {
            has_orig: true,
            main: DynPost {
                name: "转发者".into(),
                ..Default::default()
            },
            orig: video,
            ..Default::default()
        }
    } else {
        DynRow {
            main: video,
            ..Default::default()
        }
    }
}

fn cover_bounds(image: &SharedPixelBuffer<Rgba8Pixel>) -> (u32, u32, u32, u32) {
    let mut x0 = image.width();
    let mut y0 = image.height();
    let mut x1 = 0;
    let mut y1 = 0;
    for (y, line) in image
        .as_bytes()
        .chunks_exact(image.width() as usize * 4)
        .enumerate()
    {
        for (x, pixel) in line.as_chunks::<4>().0.iter().enumerate() {
            if *pixel == COVER {
                let x = x as u32;
                let y = y as u32;
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x + 1);
                y1 = y1.max(y + 1);
            }
        }
    }
    assert!(x0 < x1 && y0 < y1, "截图中未绘制视频封面");
    (x0, y0, x1, y1)
}

#[test]
fn dynamic_video_cover_keeps_readable_ratio_and_existing_clicks() {
    slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
        i_slint_backend_testing::TestingBackendOptions {
            mock_time: true,
            renderer_name: Some("software".into()),
            ..Default::default()
        },
    )))
    .expect("初始化软件截图后端");
    // 卡宽按动态流边距和 1024px 起的右栏扣除；保留断点两侧以及超宽窗口。
    for (w, h, card_w, compact) in [
        (390, 844, 358, true),
        (834, 1194, 770, false),
        (1023, 760, 959, false),
        (1024, 760, 576, false),
        (1100, 760, 652, false),
        (1194, 834, 724, false),
        (1440, 900, 891, false),
        (2560, 1080, 1912, false),
    ] {
        for (forward, dark) in [(false, false), (true, true)] {
            let app = DynCoverTest::new().expect("创建动态卡窗口");
            app.set_window_w(w as f32);
            app.set_window_h(h as f32);
            app.set_card_w(card_w as f32);
            app.set_compact(compact);
            app.set_dark(dark);
            app.set_fixture_row(row(forward));
            app.show().expect("显示动态卡");
            app.window().set_size(slint::PhysicalSize::new(w, h));
            i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(32));

            let shot = app.window().take_snapshot().expect("抓取动态卡截图");
            let (x0, y0, x1, y1) = cover_bounds(&shot);
            let x = if compact { 30 } else { 52 } + if forward { 12 } else { 0 };
            let inner =
                card_w as f32 - if compact { 28. } else { 40. } - if forward { 24. } else { 0. };
            let height = if compact {
                inner * 174. / 358.
            } else {
                (inner * 262. / 852.).min(262.)
            };
            let width = if compact { inner } else { height * 2. };
            let tag = format!("{w}×{h}, 转发={forward}");
            assert!(x0.abs_diff(x) <= 1, "{tag}: 封面未靠左");
            assert!(((x1 - x0) as f32 - width).abs() <= 2., "{tag}: 封面宽度");
            assert!(((y1 - y0) as f32 - height).abs() <= 2., "{tag}: 封面高度");

            let opened = Rc::new(Cell::new(None));
            let output = opened.clone();
            app.global::<DynFeed>()
                .on_open(move |_, index, orig| output.set(Some((index, orig))));
            for (x, y) in [(x1 - 10, y0 + 35), (x0 + 20, y1 + 16)] {
                opened.set(None);
                super::click(app.window(), x as f32, y as f32);
                assert_eq!(opened.get(), Some((3, forward)), "{tag}: 封面或标题点击");
            }

            if let Some(dir) = std::env::var_os("KK_DYN_COVER_SNAPSHOT_DIR") {
                let name = if forward {
                    "forward-dark"
                } else {
                    "direct-light"
                };
                image::save_buffer(
                    std::path::Path::new(&dir).join(format!("dynamic-{w}x{h}-{name}.png")),
                    shot.as_bytes(),
                    shot.width(),
                    shot.height(),
                    image::ColorType::Rgba8,
                )
                .expect("保存动态卡截图");
            }
            app.hide().expect("关闭动态卡窗口");
        }
    }
}
