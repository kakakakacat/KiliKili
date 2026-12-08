//! 验证登录方式切换和遮罩、面板本体之间的点击分发。
#![allow(clippy::expect_used)]

use slint::ComponentHandle;
use std::cell::RefCell;
use std::rc::Rc;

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

    // 面板从 y=382 开始，依次点击短信、选中的短信、密码、Cookie 和扫码。
    for x in [150., 150., 235., 320., 65.] {
        super::click(app.window(), x, 478.);
    }
    assert_eq!(*selected.borrow(), [3, 2, 1, 0]);
    assert_eq!(login.get_tab(), 0);

    super::click(app.window(), 195., 418.);
    assert!(closed.borrow().is_empty());
    super::click(app.window(), 20., 100.);
    super::click(app.window(), 360., 413.);
    assert_eq!(closed.borrow().len(), 2);
}
