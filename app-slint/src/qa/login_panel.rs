//! 验证登录方式切换和遮罩、面板本体之间的点击分发。
#![allow(clippy::expect_used)]

use slint::ComponentHandle;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

slint::slint! {
    #[edition = "1.19"]
    import { Login } from "../../ui/login_page.slint";
    import { LoginPanelLayer } from "../../ui/login_panel.slint";
    export { Login }

    export component LoginTestWindow inherits Window {
        width: 390px;
        height: 800px;
        LoginPanelLayer {
            width: parent.width;
            height: parent.height;
            compact: true;
        }
    }
}

#[test]
fn switches_login_methods_once_and_only_dismisses_at_close_targets() {
    i_slint_backend_testing::init_no_event_loop();
    let app = LoginTestWindow::new().expect("创建登录面板测试窗口");
    let login = app.global::<Login>();
    let selected = Rc::new(RefCell::new(Vec::new()));
    let closed = Rc::new(RefCell::new(Vec::new()));

    let weak = app.as_weak();
    let selections = Rc::clone(&selected);
    login.on_select_tab(move |tab| {
        selections.borrow_mut().push(tab);
        weak.unwrap().global::<Login>().set_tab(tab);
    });
    let closes = Rc::clone(&closed);
    login.on_close_panel(move || closes.borrow_mut().push(()));

    // 先让进场动画走完（#757 第 25 项：面板从底边滑上来）。
    advance(20);
    advance(400);

    // 面板从 y=382 开始，依次点击短信、选中的短信、密码、Cookie 和扫码。
    for x in [150., 150., 235., 320., 65.] {
        super::click(app.window(), x, 478.);
    }
    assert_eq!(*selected.borrow(), [3, 2, 1, 0]);
    assert_eq!(login.get_tab(), 0);

    super::click(app.window(), 195., 418.);
    advance(400);
    assert!(closed.borrow().is_empty());
    // 点遮罩：先播收起动画，走完才关。
    super::click(app.window(), 20., 100.);
    assert!(closed.borrow().is_empty());
    advance(400);
    assert_eq!(closed.borrow().len(), 1);
}

#[test]
fn close_button_dismisses_after_slide_out() {
    i_slint_backend_testing::init_no_event_loop();
    let app = LoginTestWindow::new().expect("创建登录面板测试窗口");
    let closed = Rc::new(RefCell::new(0));
    let closes = Rc::clone(&closed);
    app.global::<Login>()
        .on_close_panel(move || *closes.borrow_mut() += 1);
    advance(20);
    advance(400);
    super::click(app.window(), 360., 413.);
    advance(400);
    assert_eq!(*closed.borrow(), 1);
}

fn advance(ms: u64) {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
}
