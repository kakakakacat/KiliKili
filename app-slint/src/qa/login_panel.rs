//! 验证登录方式切换和遮罩、面板本体之间的点击分发。
#![allow(clippy::expect_used)]

use slint::ComponentHandle;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

slint::slint! {
    #[edition = "1.19"]
    import { Palette } from "std-widgets.slint";
    import { Login } from "../../ui/login_page.slint";
    import { LoginPanelLayer } from "../../ui/login_panel.slint";
    export { Login }
    export { Theme } from "../../ui/theme.slint";

    export component LoginTestWindow inherits Window {
        width: 390px;
        height: 800px;
        in-out property <bool> dark;
        changed dark => { Palette.color-scheme = root.dark ? ColorScheme.dark : ColorScheme.light; }
        in-out property <length> available-height: root.height;
        in-out property <length> bottom-inset;
        in-out property <bool> compact: true;
        LoginPanelLayer {
            width: parent.width;
            height: parent.height;
            compact: root.compact;
            bottom-inset: root.bottom-inset;
            available-height: root.available-height;
        }
        if root.available-height < root.height: Rectangle {
            y: root.available-height;
            height: root.height - self.y;
            background: #b8bac1;
            Text { text: "模拟键盘占区"; color: #202025; }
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

// 在真实 Slint 控件上模拟键盘占区，验证抬升后命中字段、输入与关闭目标，
// 而不把无界面测试当作 iOS / Android 系统键盘的真机验证。
#[test]
fn keyboard_lifts_sheet_and_hiding_restores_hit_targets() {
    i_slint_backend_testing::init_no_event_loop();
    let app = LoginTestWindow::new().expect("创建键盘避让测试窗口");
    app.global::<Login>().set_tab(3);
    app.set_bottom_inset(34.);
    advance(20);
    advance(400);

    app.set_available_height(466.);
    advance(20);
    // 面板顶边 48，手机号在 191..237；原先该处是关闭遮罩。
    super::click(app.window(), 180., 214.);
    type_text(&app, "138");
    assert_eq!(app.global::<Login>().get_tel(), "138");
    super::click(app.window(), 100., 271.);
    type_text(&app, "1234");
    assert_eq!(app.global::<Login>().get_sms_code(), "1234");

    // 键盘收起后面板回到 y=382，验证码字段回到 582..628。
    app.set_available_height(800.);
    advance(20);
    super::click(app.window(), 100., 605.);
    type_text(&app, "5");
    assert!(app.global::<Login>().get_sms_code().contains('5'));
}

#[test]
fn short_viewport_keeps_focused_password_in_scroll_area() {
    i_slint_backend_testing::init_no_event_loop();
    let app = LoginTestWindow::new().expect("创建横屏避让测试窗口");
    app.global::<Login>().set_tab(2);
    advance(20);
    advance(400);
    super::click(app.window(), 140., 605.);
    type_text(&app, "secret");
    assert_eq!(app.global::<Login>().get_password(), "secret");

    app.set_available_height(225.);
    advance(20);
    let fields: Vec<_> =
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "PillInput")
            .collect();
    assert_eq!(fields.len(), 2);
    let password = &fields[1];
    assert!(password.absolute_position().y >= 143.);
    assert!(password.absolute_position().y + password.size().height <= 225.1);
    // 可用高度仅 225，密码框会自动滚到 179..225 内。
    super::click(app.window(), 140., 202.);
    type_text(&app, "x");
    assert!(app.global::<Login>().get_password().contains('x'));
    assert!(app.global::<Login>().get_username().is_empty());
}

fn type_text(app: &LoginTestWindow, value: &str) {
    use slint::platform::WindowEvent;
    for ch in value.chars() {
        app.window().dispatch_event(WindowEvent::KeyPressed {
            text: ch.to_string().into(),
        });
        app.window().dispatch_event(WindowEvent::KeyReleased {
            text: ch.to_string().into(),
        });
    }
}

#[test]
fn captures_keyboard_layouts_when_requested() {
    let Some(dir) = std::env::var_os("KK_LOGIN_SNAPSHOT_DIR") else {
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
    let app = LoginTestWindow::new().expect("创建截图窗口");
    app.show().expect("显示截图窗口");
    advance(20);
    advance(400);
    for dark in [false, true] {
        app.set_dark(dark);
        for (name, compact, height, tab) in [
            ("phone-hidden", true, 800., 3),
            ("phone-sms", true, 466., 3),
            ("phone-password", true, 466., 2),
            ("phone-cookie", true, 466., 1),
            ("phone-short", true, 225., 2),
            ("desktop-short", false, 350., 2),
        ] {
            app.set_compact(compact);
            app.set_available_height(height);
            app.global::<Login>().set_tab(tab);
            advance(400);
            if name == "phone-short" {
                super::click(app.window(), 140., 210.);
                type_text(&app, "secret");
                advance(20);
            }
            let shot = app.window().take_snapshot().expect("截取 Slint 软件渲染");
            image::save_buffer(
                std::path::Path::new(&dir).join(format!(
                    "{name}-{}.png",
                    if dark { "dark" } else { "light" }
                )),
                shot.as_bytes(),
                shot.width(),
                shot.height(),
                image::ColorType::Rgba8,
            )
            .expect("保存登录布局截图");
        }
    }
}
