//! 在 Slint 的测试窗口中验证一次手势如何在面板和列表间交接。
#![allow(clippy::expect_used)]

use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition};
use std::time::Duration;

slint::slint! {
    #[edition = "1.19"]
    import { BottomSheet } from "../../ui/bottom_sheet.slint";
    export { Theme } from "../../ui/theme.slint";

    export component SheetTestWindow inherits Window {
        width: 320px;
        height: 1000px;
        out property <length> list-top: list.absolute-position.y;
        out property <length> list-position: list.content-y;
        out property <bool> dismissed;
        in-out property <length> saved-position: 1px;

        BottomSheet {
            remember-scroll: true;
            saved-scroll-y <=> root.saved-position;
            scroll-start: self.handle-height;
            scroll-height: list.height;
            scroll-content-height: list.content-height;
            scroll-y <=> list.content-y;
            dismiss => { root.dismissed = true; }

            list := Flickable {
                mouse-drag-pan-enabled: false;
                content-height: 2000px;
                Rectangle {
                    height: 2000px;
                    TouchArea { }
                }
            }
        }
    }
}

fn press(window: &SheetTestWindow, y: f32) {
    window.window().dispatch_event(WindowEvent::PointerPressed {
        position: LogicalPosition::new(160., y),
        button: PointerEventButton::Left,
    });
    advance(20);
}

fn move_to(window: &SheetTestWindow, y: f32) {
    window.window().dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(160., y),
    });
    advance(20);
}

fn release(window: &SheetTestWindow, y: f32) {
    // 去掉速度投影，分别检查手势结束和吸附。
    advance(120);
    window
        .window()
        .dispatch_event(WindowEvent::PointerReleased {
            position: LogicalPosition::new(160., y),
            button: PointerEventButton::Left,
        });
    advance(SETTLE_MS);
}

/// 进场与松手落位的最长时长（`Motion.enter` 280 ms、`Motion.settle` 封顶
/// 300 ms，#769）再留一点余量。
const SETTLE_MS: u64 = 320;

fn advance(ms: u64) {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
}

#[test]
fn drag_crosses_both_scroll_boundaries_without_losing_the_gesture() {
    i_slint_backend_testing::init_no_event_loop();
    let app = SheetTestWindow::new().expect("创建底部弹窗测试窗口");
    app.global::<Theme>().set_touch(true);
    // 出现动画（#757 第 4 项）：先让 1 ms 的进场计时器触发，再等升起动画
    // （`Motion.enter`）走完。
    advance(1);
    advance(SETTLE_MS);
    assert_eq!(app.get_list_top(), 335.);

    // 同一条手势先把面板拉到整屏，多出来的 80px 才滚列表。
    press(&app, 480.);
    move_to(&app, 240.);
    move_to(&app, 100.);
    assert_eq!(app.get_list_top(), 35.);
    assert_eq!(app.get_list_position(), -80.);
    release(&app, 100.);

    // 下拉先回到列表顶端，余下的 35px 交给面板。
    press(&app, 100.);
    move_to(&app, 215.);
    assert_eq!(app.get_list_top(), 70.);
    assert_eq!(app.get_list_position(), 0.);
    release(&app, 215.);
    assert_eq!(app.get_list_top(), 35.);

    // 面板低于初始档的一半时吸附到关闭。
    press(&app, 100.);
    move_to(&app, 980.);
    release(&app, 980.);
    assert!(app.get_dismissed());

    // 桌面拖手柄扩大弹窗，滚轮只改变列表。
    let desktop = SheetTestWindow::new().expect("创建桌面模式测试窗口");
    advance(1);
    advance(SETTLE_MS);
    press(&desktop, 320.);
    move_to(&desktop, 90.);
    release(&desktop, 90.);
    assert_eq!(desktop.get_list_top(), 35.);
    desktop
        .window()
        .dispatch_event(WindowEvent::PointerScrolled {
            position: LogicalPosition::new(160., 160.),
            delta_x: 0.,
            delta_y: -120.,
        });
    advance(200);
    assert_eq!(desktop.get_list_top(), 35.);
    assert!(desktop.get_list_position() < 0.);
    assert_eq!(desktop.get_saved_position(), desktop.get_list_position());

    let reopened = SheetTestWindow::new().expect("重开测试窗口");
    reopened.set_saved_position(desktop.get_saved_position());
    advance(1);
    advance(SETTLE_MS);
    // 恢复滚动位置的 1 ms 计时器要等列表有了高度（升起动画中途）才启动，
    // 再推一下它才触发。
    advance(1);
    assert_eq!(reopened.get_list_position(), desktop.get_saved_position());
}
