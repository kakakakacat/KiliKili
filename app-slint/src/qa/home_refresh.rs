//! 直接点击主窗口，覆盖频道栏和根导航两条入口，不发网络请求。
#![allow(clippy::expect_used)]
use super::click;
use crate::{AppWindow, HotFeed, Nav, RcmdFeed, Theme};
use slint::{ComponentHandle, PhysicalSize, language::ColorScheme};
use std::{cell::Cell, rc::Rc, time::Duration};

fn settle(app: &AppWindow, name: &str) {
    for ms in [20, 500] {
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
    }
    if let Some(dir) = std::env::var_os("KK_HOME_REFRESH_SNAPSHOT_DIR") {
        let shot = app.window().take_snapshot().expect("截取首页");
        image::save_buffer(
            std::path::Path::new(&dir).join(format!("{name}.png")),
            shot.as_bytes(),
            shot.width(),
            shot.height(),
            image::ColorType::Rgba8,
        )
        .expect("保存首页截图");
    }
}

#[test]
fn refresh_active_channel_only_on_home() {
    slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
        i_slint_backend_testing::TestingBackendOptions {
            mock_time: true,
            renderer_name: Some("software".into()),
            ..Default::default()
        },
    )))
    .expect("初始化软件后端");
    let app = AppWindow::new().expect("创建首页");
    app.set_app_font_family("Noto Sans CJK SC".into());
    app.set_app_font_weight(400);
    let recommended = Rc::new(Cell::new(0));
    let hot = Rc::new(Cell::new(0));
    let destination = Rc::new(Cell::new(-1));
    let count = recommended.clone();
    app.global::<RcmdFeed>()
        .on_refresh(move || count.set(count.get() + 1));
    let count = hot.clone();
    app.global::<HotFeed>()
        .on_refresh(move || count.set(count.get() + 1));
    let page = destination.clone();
    app.global::<Nav>().on_switch_root(move |p| page.set(p));
    app.show().expect("显示首页");
    let window = app.window();
    window.set_size(PhysicalSize::new(1280, 800));
    app.invoke_set_color_scheme(ColorScheme::Light);
    settle(&app, "desktop");
    click(window, 1244., 86.);
    assert_eq!(recommended.get(), 1);
    app.set_current_tab(2);
    settle(&app, "hot");
    click(window, 492., 748.);
    assert_eq!(hot.get(), 1);
    assert_eq!(destination.get(), -1);

    app.set_use_side_nav(true);
    app.invoke_set_color_scheme(ColorScheme::Dark);
    settle(&app, "side");
    click(window, 1244., 22.);
    assert_eq!(hot.get(), 2);

    click(window, 36., 370.);
    assert_eq!(hot.get(), 3);

    app.set_use_side_nav(false);
    window.set_size(PhysicalSize::new(390, 844));
    settle(&app, "narrow");
    click(window, 354., 112.);
    assert_eq!(hot.get(), 4);
    app.global::<Theme>().set_touch(true);
    settle(&app, "touch");
    click(window, 72., 790.);
    assert_eq!(hot.get(), 5);
    assert_eq!(app.get_current_tab(), 2);

    app.set_page(39);
    settle(&app, "dynamic");
    click(window, 72., 790.);
    assert_eq!(destination.get(), 0);
    assert_eq!(hot.get(), 5);
    assert_eq!(recommended.get(), 1);
}
