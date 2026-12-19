//! 用真实推荐网格验证横滑归属、点击目标与轮播时钟。
#![allow(clippy::expect_used)]
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, ModelRc, SharedString};
use std::{cell::RefCell, rc::Rc, time::Duration};

slint::slint! {
    #[edition = "1.19"]
    import { BannerMotion } from "../../ui/hero_banner.slint";
    import { Palette } from "std-widgets.slint";
    import { FeedGrid, FeedPhase } from "../../ui/feed_grid.slint";
    import { VideoCard } from "../../ui/cover_card.slint";
    import { Design } from "../../ui/design.slint";
    import { TabPager, SwipeZones } from "../../ui/tab_swipe.slint";
    export { Nav } from "../../ui/nav.slint";
    export { VideoCard, Design }
    export component BannerTest inherits Window {
        in property <length> w: 360px; width: w;
        in property <length> h: 800px; height: h;
        background: Design.canvas;
        in property <[VideoCard]> cards;
        in property <bool> dark;
        in property <bool> loading;
        out property <length> banner-left: SwipeZones.zones[SwipeZones.banner].left;
        out property <length> banner-width: SwipeZones.zones[SwipeZones.banner].right - banner-left;
        out property <length> banner-height: SwipeZones.zones[SwipeZones.banner].bottom
            - SwipeZones.zones[SwipeZones.banner].top;
        public function hits-banner(x: length, y: length) -> bool {
            return SwipeZones.hit(SwipeZones.banner, x, y);
        }
        changed dark => { Palette.color-scheme = dark ? ColorScheme.dark : ColorScheme.light; }
        out property <bool> switched;
        TabPager {
            count: 3;
            current: 1;
            select(_) => { root.switched = true; }
            routes-drag(x,y) => { return SwipeZones.hit(SwipeZones.banner,x,y); }
            drag-strip(dx) => { BannerMotion.drag(dx); }
            release-strip(cancel) => { BannerMotion.release(cancel); }
            FeedGrid {
                items: root.cards;
                phase: root.loading ? FeedPhase.loading : FeedPhase.ready;
                v1: true;
                hero: true;
                banner-active: true;
                banner-count: 5;
            }
        }
    }
}

fn advance(ms: u64) {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
}

fn window() -> BannerTest {
    let app = BannerTest::new().expect("创建轮播测试窗口");
    app.set_cards(ModelRc::new(slint::VecModel::from(
        (0..15)
            .map(|i| {
                let rgb = if i % 2 == 0 {
                    [60, 108, 151, 255]
                } else {
                    [185, 85, 114, 255]
                };
                VideoCard {
                    bvid: format!("BV{i}").into(),
                    title: format!("第 {} 条推荐 · 海边漫步与城市风光", i + 1).into(),
                    up_name: "示例作者".into(),
                    view: "2.3万".into(),
                    duration: "12:34".into(),
                    glow: slint::Color::from_rgb_u8(rgb[0], rgb[1], rgb[2]),
                    cover: slint::Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(
                        &rgb, 1, 1,
                    )),
                    ..Default::default()
                }
            })
            .collect::<Vec<_>>(),
    )));
    app.show().expect("显示轮播");
    advance(20);
    app
}

fn drag(app: &BannerTest, end: f32, hold: u64) {
    let button = PointerEventButton::Left;
    let pos = |x| LogicalPosition::new(x, 100.);
    app.window().dispatch_event(WindowEvent::PointerPressed {
        position: pos(280.),
        button,
    });
    for x in [250., end] {
        advance(20);
        app.window()
            .dispatch_event(WindowEvent::PointerMoved { position: pos(x) });
    }
    advance(hold);
    app.window().dispatch_event(WindowEvent::PointerReleased {
        position: pos(end),
        button,
    });
}

#[test]
fn carousel_swipes_pause_and_resume_without_switching_tabs() {
    i_slint_backend_testing::init_no_event_loop();
    let app = window();
    let opened = Rc::new(RefCell::new(SharedString::new()));
    let output = opened.clone();
    app.global::<Nav>()
        .on_open_video(move |id| *output.borrow_mut() = id);
    let check = |expected: &str| {
        *opened.borrow_mut() = SharedString::new();
        super::click(app.window(), 160., 100.);
        assert_eq!(opened.borrow().as_str(), expected);
        assert!(!app.get_switched());
    };
    check("BV0");
    advance(5000);
    advance(320);
    check("BV1");
    drag(&app, 200., 120);
    advance(320);
    check("BV1");
    drag(&app, 200., 10);
    advance(320);
    check("BV2");
    advance(6000);
    check("BV2");
    advance(1800);
    advance(320);
    check("BV3");
    app.global::<Design>().set_reduce_motion(true);
    drag(&app, 50., 120);
    check("BV4");
    drag(&app, 50., 120);
    check("BV0");
}

fn resize(app: &BannerTest, w: u32, h: u32) {
    app.set_w(w as f32);
    app.set_h(h as f32);
    app.window().set_size(slint::PhysicalSize::new(w, h));
    advance(30);
}

#[test]
fn banner_keeps_its_ratio_when_the_viewport_clamps_height() {
    i_slint_backend_testing::init_no_event_loop();
    let app = window();
    let opened = Rc::new(RefCell::new(SharedString::new()));
    let output = opened.clone();
    app.global::<Nav>()
        .on_open_video(move |id| *output.borrow_mut() = id);
    for (w, h, left, width, height) in [
        (390, 844, 16., 358., 223.75),
        (834, 1194, 32., 770., 385.),
        (1194, 834, 180., 834., 417.),
        (1920, 1080, 420., 1080., 540.),
        (2560, 512, 1024., 512., 256.),
        (1200, 320, 400., 400., 200.),
    ] {
        resize(&app, w, h);
        // The production carousel registers its drawn bounds with the page's gesture router.
        assert!((app.get_banner_left() - left).abs() < 0.1, "{w}×{h} left");
        assert!(
            (app.get_banner_width() - width).abs() < 0.1,
            "{w}×{h} width"
        );
        assert!(
            (app.get_banner_height() - height).abs() < 0.1,
            "{w}×{h} height"
        );
        assert!(!app.invoke_hits_banner(left - 2., 80.));
        assert!(app.invoke_hits_banner(left + 2., 80.));
        assert!(app.invoke_hits_banner(left + width - 2., 80.));
        assert!(!app.invoke_hits_banner(left + width + 2., 80.));

        *opened.borrow_mut() = SharedString::new();
        super::click(app.window(), left - 2., 80.);
        assert!(opened.borrow().is_empty());
        super::click(app.window(), left + width / 2., 80.);
        assert_eq!(opened.borrow().as_str(), "BV0");
    }
}

#[test]
fn capture_banner_when_requested() {
    let Some(dir) = std::env::var_os("KK_BANNER_SNAPSHOT_DIR") else {
        return;
    };
    slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
        i_slint_backend_testing::TestingBackendOptions {
            mock_time: true,
            renderer_name: Some("software".into()),
            ..Default::default()
        },
    )))
    .expect("初始化软件截图后端");
    for (w, h) in [
        (390, 844),
        (834, 1194),
        (1194, 834),
        (1920, 1080),
        (2560, 512),
    ] {
        let app = window();
        resize(&app, w, h);
        for (name, dark) in [
            ("loading", false),
            ("light", false),
            ("dark", true),
            ("transition", true),
        ] {
            app.set_loading(name == "loading");
            if name == "transition" {
                advance(5000);
                advance(30);
            }
            app.set_dark(dark);
            advance(30);
            let shot = app.window().take_snapshot().expect("轮播截图");
            image::save_buffer(
                std::path::Path::new(&dir).join(format!("banner-{w}-{name}.png")),
                shot.as_bytes(),
                shot.width(),
                shot.height(),
                image::ColorType::Rgba8,
            )
            .expect("保存截图");
        }
        app.hide().expect("关闭窗口");
    }
}
