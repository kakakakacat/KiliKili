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
