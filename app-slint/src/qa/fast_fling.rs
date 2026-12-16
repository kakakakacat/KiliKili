//! `vendor/i-slint-core` 的快甩补丁（#939）：外层 SwipeGestureHandler（`TabPager`）把按下
//! 扣住 100 ms，这段时间里竖向的移动它不要、里面的列表又还没收到按下，于是整段甩动被
//! 吞掉，列表一动不动。移动过了阈值就提前把按下交给里面，列表照常滚动并带惯性。
//!
//! 窗口是最小复现：真实的 `TabPager` 里套一个竖向 Flickable，形状同详情页、首页。
#![allow(clippy::expect_used)]

use std::time::Duration;

use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Window};

slint::slint! {
    #[edition = "1.19"]
    import { TabPager } from "../../ui/tab_swipe.slint";
    export component FlingTest inherits Window {
        width: 400px;
        height: 700px;
        in-out property <int> clicks;
        in-out property <int> selected;
        in-out property <int> pressed-rows;
        out property <length> list-y: list.content-y;
        out property <length> strip-x: strip.content-x;
        // 页面顶上的横条，不在翻页器里（翻页器里的横条靠 `yields` 让路，是应用层的事）。
        strip := Flickable {
            y: 0px;
            height: 100px;
            content-width: 4000px;
        }
        TabPager {
            y: 100px;
            height: 600px;
            count: 2;
            current: root.selected;
            select(i) => { root.selected = i; }
            list := Flickable {
                content-height: 6000px;
                for i in 100: TouchArea {
                    y: i * 60px;
                    height: 60px;
                    pointer-event(e) => {
                        if e.kind == PointerEventKind.down { root.pressed-rows += 1; }
                    }
                    clicked => { root.clicks += 1; }
                }
            }
        }
    }
}

fn setup() -> FlingTest {
    // 每个测试一个线程，平台按线程注册，各自注册不冲突。
    slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
        i_slint_backend_testing::TestingBackendOptions {
            mock_time: true,
            ..Default::default()
        },
    )))
    .expect("初始化测试后端");
    let app = FlingTest::new().expect("创建测试窗口");
    app.show().expect("显示测试窗口");
    app
}

fn tick(ms: u64) {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
}

/// 按下、每 `step_ms` 移一步、抬起，模拟 `adb shell input swipe`。
fn swipe(window: &Window, from: (f32, f32), to: (f32, f32), steps: u32, step_ms: u64) {
    let button = PointerEventButton::Left;
    let at =
        |t: f32| LogicalPosition::new(from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
    window.dispatch_event(WindowEvent::PointerPressed {
        position: at(0.),
        button,
    });
    for i in 1..=steps {
        tick(step_ms);
        window.dispatch_event(WindowEvent::PointerMoved {
            position: at(i as f32 / steps as f32),
        });
    }
    window.dispatch_event(WindowEvent::PointerReleased {
        position: at(1.),
        button,
    });
}

/// 抬手后让惯性跑完。
fn settle() {
    for _ in 0..200 {
        tick(16);
    }
}

#[test]
fn fast_fling_scrolls_with_momentum_in_both_directions() {
    let app = setup();
    let window = app.window();
    // 50 ms 往上甩 300 px：抬手时 100 ms 的扣留还没到期。
    swipe(window, (200., 600.), (200., 300.), 5, 10);
    let released = app.get_list_y();
    assert!(released < -250., "甩动过程中列表应跟手，实际 {released}");
    settle();
    let flung = app.get_list_y();
    assert!(
        flung < released - 100.,
        "抬手后应有惯性，抬手时 {released}，停下 {flung}"
    );
    assert_eq!(app.get_clicks(), 0, "甩动不应点到行");

    // 再往下甩回去。
    swipe(window, (200., 200.), (200., 500.), 5, 10);
    let back = app.get_list_y();
    assert!(
        back > flung + 250.,
        "反向甩动应跟手，甩前 {flung}，抬手 {back}"
    );
    assert_eq!(app.get_clicks(), 0);
}

#[test]
fn tap_and_long_press_still_reach_rows() {
    let app = setup();
    let window = app.window();
    let button = PointerEventButton::Left;
    let position = LogicalPosition::new(200., 190.);
    // 轻点：按下与抬起之间没有移动，照旧在抬起时把按下补给行。
    window.dispatch_event(WindowEvent::PointerPressed { position, button });
    tick(30);
    window.dispatch_event(WindowEvent::PointerReleased { position, button });
    assert_eq!(app.get_clicks(), 1);
    // 按住不动：扣留到期后行才进入按下态（按钮反馈的时机不变）。
    window.dispatch_event(WindowEvent::PointerPressed { position, button });
    tick(50);
    // 手指抖动不到阈值，不提前交出按下。
    window.dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(202., 192.),
    });
    assert_eq!(app.get_pressed_rows(), 1, "上面那次轻点的按下态");
    tick(60);
    assert_eq!(app.get_pressed_rows(), 2, "扣留到期后才按下");
    tick(400);
    window.dispatch_event(WindowEvent::PointerReleased { position, button });
    assert_eq!(app.get_clicks(), 2);
    assert_eq!(app.get_list_y(), 0.);
}

#[test]
fn fast_horizontal_swipe_still_goes_to_the_pager() {
    let app = setup();
    let window = app.window();
    swipe(window, (350., 400.), (50., 400.), 5, 10);
    assert_eq!(app.get_selected(), 1, "快速横甩应翻页");
    assert_eq!(app.get_list_y(), 0.);
    assert_eq!(app.get_clicks(), 0);
}

#[test]
fn fast_fling_on_a_horizontal_strip() {
    let app = setup();
    let window = app.window();
    swipe(window, (350., 50.), (50., 50.), 5, 10);
    let released = app.get_strip_x();
    settle();
    let flung = app.get_strip_x();
    assert!(
        flung < released - 100.,
        "横条快甩应有惯性，抬手时 {released}，停下 {flung}"
    );
    swipe(window, (50., 50.), (350., 50.), 5, 10);
    assert!(app.get_strip_x() > flung + 250.);
}
