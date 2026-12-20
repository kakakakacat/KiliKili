//! #1045：视频详情路线在两种窗口宽度共用当前主题表面，并保留视频洞。
#![allow(clippy::expect_used)]

use crate::{AppWindow, DetailFeed, FeedPhase, Player, ReplyFeed, Theme, ThemeColors};
use slint::{Color, ComponentHandle, PhysicalSize, language::ColorScheme};
use std::time::Duration;

#[test]
fn details_and_replies_share_the_selected_theme_surface() {
    slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
        i_slint_backend_testing::TestingBackendOptions {
            mock_time: true,
            renderer_name: Some("software".into()),
            ..Default::default()
        },
    )))
    .expect("初始化软件后端");
    let app = AppWindow::new().expect("创建应用窗口");
    let detail = app.global::<DetailFeed>();
    detail.set_phase(FeedPhase::Ready);
    detail.set_title("详情底色示例".into());
    detail.set_show_reply(true);
    app.global::<ReplyFeed>().set_phase(FeedPhase::Ready);
    app.show().expect("显示应用窗口");
    app.set_page(5);

    for (width, height, touch) in [(520, 780, false), (1280, 800, false), (390, 844, true)] {
        app.window().set_size(PhysicalSize::new(width, height));
        let theme = app.global::<Theme>();
        theme.set_touch(touch);
        for (name, scheme, rgb) in [
            ("light", ColorScheme::Light, [235, 246, 248]),
            ("dark", ColorScheme::Dark, [19, 28, 40]),
            ("black", ColorScheme::Dark, [0, 0, 0]),
        ] {
            let colors = ThemeColors {
                surface: Color::from_rgb_u8(rgb[0], rgb[1], rgb[2]),
                ..if scheme == ColorScheme::Light {
                    theme.get_light_colors()
                } else {
                    theme.get_dark_colors()
                }
            };
            if scheme == ColorScheme::Light {
                theme.set_light_colors(colors);
            } else {
                theme.set_dark_colors(colors);
            }
            app.invoke_set_color_scheme(scheme);
            for (tab, label) in [(0, "intro"), (1, "replies"), (0, "intro-return")] {
                detail.set_tab(tab);
                for ms in [20, 500] {
                    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
                }
                let shot = app.window().take_snapshot().expect("截图");
                for (x, y) in [(2, 3), (2, height - 8)] {
                    let p = shot.as_slice()[(y * width + x) as usize];
                    assert_eq!(
                        [p.r, p.g, p.b, p.a],
                        [rgb[0], rgb[1], rgb[2], 255],
                        "{width}x{height} {name} {label} ({x}, {y})"
                    );
                }
                if let Some(dir) = std::env::var_os("KK_DETAIL_THEME_SNAPSHOT_DIR") {
                    image::save_buffer(
                        std::path::Path::new(&dir).join(format!("{width}-{name}-{label}.png")),
                        shot.as_bytes(),
                        shot.width(),
                        shot.height(),
                        image::ColorType::Rgba8,
                    )
                    .expect("保存详情页截图");
                }
            }
        }
        let player = app.global::<Player>();
        player.set_hole_x(40.);
        player.set_hole_y(80.);
        player.set_hole_width(60.);
        player.set_hole_height(30.);
        player.set_hole(true);
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(50));
        let shot = app.window().take_snapshot().expect("带视频洞的截图");
        assert_eq!(shot.as_slice()[(90 * width + 50) as usize].a, 0);
        assert_eq!(shot.as_slice()[((height - 8) * width + 2) as usize].a, 255);
        player.set_hole(false);
    }
}
