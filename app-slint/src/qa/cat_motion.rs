//! 启动动画与加载动画（#960）：提前退场、到点退场、点按跳过，以及可选的出图。
#![allow(clippy::expect_used)]

use slint::ComponentHandle;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

slint::slint! {
    #[edition = "1.19"]
    import { Palette } from "std-widgets.slint";
    import { CatSplash } from "../../ui/cat_splash.slint";
    import { CatLoading } from "../../ui/cat_loading.slint";
    import { PlayerLoading } from "../../ui/player_loading.slint";
    export { Design } from "../../ui/design.slint";

    export component SplashInputWindow inherits Window {
        width: 320px;
        height: 360px;
        in property <int> variant;
        in property <bool> ready;
        in-out property <bool> covered: true;
        out property <int> clicks;
        out property <int> finishes;
        out property <length> scroll-y: list.content-y;

        TouchArea {
            x: 0px;
            y: 0px;
            width: parent.width;
            height: 60px;
            clicked => { root.clicks += 1; }
        }
        list := Flickable {
            x: 0px;
            y: 60px;
            width: parent.width;
            height: parent.height - self.y;
            content-height: 900px;
            mouse-drag-pan-enabled: true;
            Rectangle { height: 900px; background: #7FB3D5; }
        }
        if root.covered: CatSplash {
            width: parent.width;
            height: parent.height;
            variant: root.variant;
            ready: root.ready;
            floor-y: root.height - 60px;
            finished => {
                root.finishes += 1;
                root.covered = false;
            }
        }
    }

    export component SplashTestWindow inherits Window {
        width: 390px;
        height: 844px;
        in property <int> variant;
        in property <bool> ready;
        in property <bool> dark;
        changed dark => { Palette.color-scheme = root.dark ? ColorScheme.dark : ColorScheme.light; }
        callback finished();
        // 代替首页，看得出哪里已经露出来。
        background: #7FB3D5;
        CatSplash {
            width: parent.width;
            height: parent.height;
            variant: root.variant;
            ready: root.ready;
            floor-y: root.height - 84px;
            finished => { root.finished(); }
        }
    }

    export component LoadingTestWindow inherits Window {
        width: 720px;
        height: 300px;
        in property <bool> dark;
        changed dark => { Palette.color-scheme = root.dark ? ColorScheme.dark : ColorScheme.light; }
        background: root.dark ? #111114 : #F5F6FA;
        HorizontalLayout {
            height: 120px;
            y: 0;
            padding: 12px;
            spacing: 16px;
            for s in [96px, 64px, 40px, 32px, 28px, 22px, 18px]: Rectangle {
                width: s;
                CatLoading { width: s; height: s; }
            }
            for v in [0.35, 0.7, 1]: Rectangle {
                width: 22px;
                CatLoading { width: 22px; height: 22px; indeterminate: false; progress: v; }
            }
        }
        Rectangle {
            y: 120px;
            width: 320px;
            height: 180px;
            background: black;
            PlayerLoading { width: parent.width; height: parent.height; active: true; }
        }
    }
}

fn advance(ms: u64) {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
}

// 平台每个线程只能装一次，调用处先 `init_no_event_loop`。
fn splash(variant: i32) -> (SplashTestWindow, Rc<Cell<u32>>) {
    let app = SplashTestWindow::new().expect("创建启动动画测试窗口");
    app.set_variant(variant);
    let done = Rc::new(Cell::new(0));
    let count = Rc::clone(&done);
    app.on_finished(move || count.set(count.get() + 1));
    advance(20);
    (app, done)
}

#[test]
fn leaves_as_soon_as_home_is_ready() {
    i_slint_backend_testing::init_no_event_loop();
    for variant in [0, 1] {
        let (app, done) = splash(variant);
        advance(100);
        app.set_ready(true);
        advance(20);
        // 退场途中又去加载，不回头。
        app.set_ready(false);
        advance(200);
        assert_eq!(done.get(), 0, "退场动画还没走完");
        advance(300);
        assert_eq!(done.get(), 1);
    }
}

#[test]
fn never_waits_longer_than_the_intro() {
    i_slint_backend_testing::init_no_event_loop();
    for variant in [0, 1] {
        let (_app, done) = splash(variant);
        advance(540);
        advance(100);
        assert_eq!(done.get(), 0);
        advance(450);
        assert_eq!(done.get(), 1);
    }
}

#[test]
fn tap_skips_the_intro() {
    i_slint_backend_testing::init_no_event_loop();
    let (app, done) = splash(0);
    super::click(app.window(), 100., 100.);
    advance(20);
    advance(360);
    assert_eq!(done.get(), 1);
}

#[test]
fn rendered_splash_releases_clicks_and_scrolling() {
    use slint::LogicalPosition;
    use slint::platform::{PointerEventButton, WindowEvent};

    slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
        i_slint_backend_testing::TestingBackendOptions {
            mock_time: true,
            renderer_name: Some("software".into()),
            ..Default::default()
        },
    )))
    .expect("初始化启动遮罩测试后端");

    let uncovered = SplashInputWindow::new().expect("创建无遮挡对照窗口");
    uncovered.set_covered(false);
    uncovered.show().expect("显示无遮挡对照窗口");
    let _ = uncovered.window().take_snapshot().expect("绘制无遮挡对照");
    super::click(uncovered.window(), 100., 30.);
    assert_eq!(uncovered.get_clicks(), 1, "无遮挡时点击应有效");
    uncovered.hide().expect("关闭无遮挡对照窗口");

    for (width, height) in [(320., 360.), (440., 956.), (1280., 720.)] {
        for variant in [0, 1] {
            for reduced in [false, true] {
                for exit in ["ready", "initial-ready", "tap", "timeout"] {
                    let app = SplashInputWindow::new().expect("创建启动遮罩测试窗口");
                    app.window()
                        .set_size(slint::LogicalSize::new(width, height));
                    app.set_variant(variant);
                    app.set_ready(exit == "initial-ready");
                    app.global::<Design>().set_reduce_motion(reduced);
                    app.show().expect("显示启动遮罩测试窗口");
                    // 真机每帧既画画面又推进时钟；只 mock 时间不会覆盖动画渲染的依赖更新。
                    for frame in 0..90 {
                        let _ = app.window().take_snapshot().expect("绘制启动动画");
                        advance(16);
                        if frame == 4 {
                            match exit {
                                "ready" => app.set_ready(true),
                                "tap" => super::click(app.window(), 100., 30.),
                                _ => {}
                            }
                        }
                        if frame == 8 {
                            app.set_ready(false);
                        }
                    }
                    assert!(!app.get_covered(), "遮罩未移除：{variant}/{reduced}/{exit}");
                    assert_eq!(app.get_finishes(), 1);
                    super::click(app.window(), 100., 30.);
                    assert_eq!(
                        app.get_clicks(),
                        1,
                        "退场后点击仍被拦截：{variant}/{reduced}/{exit}"
                    );
                    app.window().dispatch_event(WindowEvent::PointerPressed {
                        position: LogicalPosition::new(160., 280.),
                        button: PointerEventButton::Left,
                    });
                    for step in 1..=5 {
                        advance(20);
                        app.window().dispatch_event(WindowEvent::PointerMoved {
                            position: LogicalPosition::new(160., 280. - step as f32 * 30.),
                        });
                    }
                    app.window().dispatch_event(WindowEvent::PointerReleased {
                        position: LogicalPosition::new(160., 130.),
                        button: PointerEventButton::Left,
                    });
                    assert!(app.get_scroll_y() < 0., "退场后列表仍无法滚动");
                    advance(2_000);
                    assert_eq!(app.get_finishes(), 1, "退场清理只能触发一次");
                    app.hide().expect("关闭启动遮罩测试窗口");
                }
            }
        }
    }
}

#[test]
fn cleanup_does_not_require_rendering_the_last_animation_frame() {
    i_slint_backend_testing::init_no_event_loop();
    for variant in [0, 1] {
        for reduced in [false, true] {
            let app = SplashInputWindow::new().expect("创建暂停渲染测试窗口");
            app.set_variant(variant);
            app.global::<Design>().set_reduce_motion(reduced);
            advance(20);
            // 模拟窗口暂时没有重绘：计时到期仍须移除输入遮罩。
            advance(1_000);
            advance(1_000);
            assert!(!app.get_covered());
            assert_eq!(app.get_finishes(), 1);
        }
    }
}

/// 出图：`KK_CAT_SNAPSHOT_DIR=目录 cargo test cat_motion`。
#[test]
fn snapshots() {
    let Some(dir) = std::env::var_os("KK_CAT_SNAPSHOT_DIR") else {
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
    let save = |window: &slint::Window, name: String| {
        let shot = window.take_snapshot().expect("截取 Slint 软件渲染");
        image::save_buffer(
            std::path::Path::new(&dir).join(name),
            shot.as_bytes(),
            shot.width(),
            shot.height(),
            image::ColorType::Rgba8,
        )
        .expect("保存截图");
    };
    for dark in [false, true] {
        let theme = if dark { "dark" } else { "light" };
        for variant in [0, 1] {
            let (app, _done) = splash(variant);
            app.set_dark(dark);
            app.show().expect("显示截图窗口");
            let mut at = 0;
            for t in [0, 160, 440, 660, 740, 820, 880] {
                while at < t {
                    advance(20);
                    at += 20;
                }
                save(app.window(), format!("splash-{variant}-{theme}-{t:03}.png"));
            }
        }
        let app = LoadingTestWindow::new().expect("创建加载动画测试窗口");
        app.set_dark(dark);
        app.show().expect("显示截图窗口");
        advance(200);
        for i in 0..3 {
            save(app.window(), format!("loading-{theme}-{i}.png"));
            advance(500);
        }
    }
}
