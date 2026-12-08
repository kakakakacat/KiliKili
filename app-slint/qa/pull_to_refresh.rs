//! 验证下拉与横向翻页、列表滚动的手势分工。
#![allow(clippy::expect_used)]

use i_slint_backend_testing::{TestingBackend, TestingBackendOptions, mock_elapsed_time};
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition};
use std::time::Duration;

slint::slint! {
    #[edition = "1.19"]
    import { PullToRefresh } from "../ui/pull_to_refresh.slint";
    import { TabPager } from "../ui/tab_swipe.slint";
    export { PullRefreshSettings } from "../ui/pull_to_refresh.slint";
    export { Theme } from "../ui/theme.slint";

    export component PullTestWindow inherits Window {
        width: 320px;
        height: 360px;
        background: #ffffff;

        in-out property <int> refreshes;
        in-out property <bool> refreshing;
        in-out property <bool> accept: true;
        in-out property <int> tab;
        in-out property <length> scroll-y <=> list.content-y;

        TabPager {
            current: root.tab;
            count: 2;
            select(i) => { root.tab = i; }

            PullToRefresh {
                at-top: list.content-y >= -0.5px;
                refreshing: root.refreshing;
                refresh => {
                    root.refreshes += 1;
                    root.refreshing = root.accept;
                }
                list := Flickable {
                    content-height: 900px;
                    mouse-drag-pan-enabled: true;
                    Rectangle { height: 900px; TouchArea { } }
                }
            }
        }
    }
}

fn advance(ms: u64) {
    mock_elapsed_time(Duration::from_millis(ms));
}

fn drag(app: &PullTestWindow, start: (f32, f32), end: (f32, f32)) {
    let (x, y) = start;
    let (u, v) = end;
    app.window().dispatch_event(WindowEvent::PointerPressed {
        position: LogicalPosition::new(x, y),
        button: PointerEventButton::Left,
    });
    // 父层横滑控件先把按下事件延迟 100ms，再交给嵌套的刷新控件。
    advance(120);
    for step in 1..=4 {
        let t = step as f32 / 4.;
        app.window().dispatch_event(WindowEvent::PointerMoved {
            position: LogicalPosition::new(x + (u - x) * t, y + (v - y) * t),
        });
        advance(20);
    }
    app.window().dispatch_event(WindowEvent::PointerReleased {
        position: LogicalPosition::new(u, v),
        button: PointerEventButton::Left,
    });
}

fn indicator_visible(app: &PullTestWindow) -> bool {
    let buffer = app.window().take_snapshot().expect("读取测试窗口");
    let width = buffer.width() as usize;
    let center = width / 2;
    (0..100).any(|row| {
        let p = buffer.as_slice()[row * width + center];
        [p.r, p.g, p.b] != [255; 3]
    })
}

#[test]
fn refresh_holds_until_complete_and_respects_scroll_and_page_gestures() {
    slint::platform::set_platform(Box::new(TestingBackend::new(TestingBackendOptions {
        mock_time: true,
        threading: false,
        renderer_name: Some("software".into()),
    })))
    .expect("启动 Slint 测试平台");
    let app = PullTestWindow::new().expect("创建刷新测试窗口");
    app.show().expect("显示测试窗口");
    app.global::<Theme>().set_touch(true);
    advance(200);
    assert!(!indicator_visible(&app));

    drag(&app, (140., 30.), (140., 95.));
    assert_eq!(app.get_refreshes(), 0);
    advance(200);
    assert!(!indicator_visible(&app));

    drag(&app, (140., 30.), (140., 240.));
    advance(200);
    assert_eq!(app.get_refreshes(), 1);
    assert!(indicator_visible(&app));
    drag(&app, (140., 30.), (140., 240.));
    assert_eq!(app.get_refreshes(), 1);
    app.set_refreshing(false);
    let _ = indicator_visible(&app);
    advance(200);
    assert!(!indicator_visible(&app));

    app.global::<PullRefreshSettings>().set_displacement(0.);
    drag(&app, (140., 30.), (140., 240.));
    advance(200);
    assert_eq!(app.get_refreshes(), 2);
    assert!(!indicator_visible(&app));
    app.set_refreshing(false);

    app.window().dispatch_event(WindowEvent::PointerScrolled {
        position: LogicalPosition::new(140., 150.),
        delta_x: 0.,
        delta_y: -170.,
    });
    advance(250);
    assert!(app.get_scroll_y() < 0.);
    assert_eq!(app.get_refreshes(), 2);
    drag(&app, (140., 30.), (140., 240.));
    advance(200);
    assert_eq!(app.get_scroll_y(), 0.);
    assert_eq!(app.get_refreshes(), 2);

    drag(&app, (240., 160.), (90., 160.));
    advance(350);
    assert_eq!(app.get_tab(), 1);
    assert_eq!(app.get_refreshes(), 2);

    app.set_accept(false);
    app.global::<PullRefreshSettings>().set_displacement(40.);
    drag(&app, (140., 30.), (140., 240.));
    assert_eq!(app.get_refreshes(), 3);
    assert!(!app.get_refreshing());
    let _ = indicator_visible(&app);
    advance(200);
    assert!(!indicator_visible(&app));

    app.global::<Theme>().set_touch(false);
    drag(&app, (140., 30.), (140., 240.));
    advance(200);
    assert_eq!(app.get_refreshes(), 3);
}
