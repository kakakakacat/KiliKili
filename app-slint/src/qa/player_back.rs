//! #1031：真实详情页上的返回键不随 Windows 视频控件隐藏。
#![allow(clippy::expect_used)]

use slint::{ComponentHandle, LogicalPosition, PhysicalSize, platform::WindowEvent};
use std::{cell::Cell, rc::Rc, time::Duration};

slint::slint! {
    #[edition = "1.19"]
    import { DetailPage, DetailFeed } from "../../ui/detail_page.slint";
    import { FeedPhase } from "../../ui/feed_grid.slint";
    import { Player, PlayerPhase } from "../../ui/player.slint";
    import { CaptionStrip } from "../../ui/title_bar.slint";
    import { Design } from "../../ui/design.slint";
    import { Theme } from "../../ui/theme.slint";
    import { Palette } from "std-widgets.slint";
    export { DetailFeed, FeedPhase, Player, PlayerPhase, Theme }

    export component PlayerBackTest inherits Window {
        in property <length> w; width: w;
        in property <length> h; height: h;
        in property <bool> windows;
        in property <bool> dark;
        changed dark => { Palette.color-scheme = dark ? ColorScheme.dark : ColorScheme.light; }
        background: Design.canvas;
        callback back();
        callback caption-close();
        // 与 AppWindow 相同：正文让出 Windows 标题栏，全屏时铺到窗口边缘。
        property <length> caption: root.windows && !Player.fullscreen ? 32px : 0px;
        DetailPage {
            y: root.caption;
            width: parent.width;
            height: parent.height - root.caption;
            windows-player-back: root.windows;
            back => { root.back(); }
        }
        if root.caption > 0px: CaptionStrip {
            y: 0px;
            height: root.caption;
            width: parent.width;
            buttons: true;
            close => { root.caption-close(); }
        }
    }
}

fn advance(ms: u64) {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
}

struct Page {
    app: PlayerBackTest,
    back: Rc<Cell<u32>>,
    exit_fullscreen: Rc<Cell<u32>>,
    caption_close: Rc<Cell<u32>>,
    refresh: Rc<Cell<u32>>,
    controls_shown: Rc<Cell<bool>>,
    player_top: Rc<Cell<(f32, f32, f32)>>,
}

impl Page {
    fn new(w: u32, h: u32, windows: bool, touch: bool) -> Self {
        let app = PlayerBackTest::new().expect("创建详情测试窗口");
        app.set_w(w as f32);
        app.set_h(h as f32);
        app.set_windows(windows);
        app.window().set_size(PhysicalSize::new(w, h));
        app.global::<Theme>().set_touch(touch);
        let detail = app.global::<DetailFeed>();
        detail.set_phase(FeedPhase::Ready);
        detail.set_title("示例视频".into());
        let player = app.global::<Player>();
        player.set_title("示例视频".into());
        player.set_phase(PlayerPhase::Ready);
        player.set_paused(true);
        player.set_double_tap_ms(250);

        let back = Rc::new(Cell::new(0));
        let sink = Rc::clone(&back);
        app.on_back(move || sink.set(sink.get() + 1));
        let exit_fullscreen = Rc::new(Cell::new(0));
        let sink = Rc::clone(&exit_fullscreen);
        player.on_toggle_fullscreen(move || sink.set(sink.get() + 1));
        let caption_close = Rc::new(Cell::new(0));
        let sink = Rc::clone(&caption_close);
        app.on_caption_close(move || sink.set(sink.get() + 1));
        let refresh = Rc::new(Cell::new(0));
        let sink = Rc::clone(&refresh);
        detail.on_refresh(move || sink.set(sink.get() + 1));
        let controls_shown = Rc::new(Cell::new(false));
        let sink = Rc::clone(&controls_shown);
        player.on_controls_shown(move |shown| sink.set(shown));
        let player_top = Rc::new(Cell::new((0., 0., 0.)));
        let sink = Rc::clone(&player_top);
        player.on_layer_geometry(move |x, y, w, _, _, _, _| sink.set((x, y, w)));

        app.show().expect("显示详情窗口");
        advance(350);
        Self {
            app,
            back,
            exit_fullscreen,
            caption_close,
            refresh,
            controls_shown,
            player_top,
        }
    }

    fn tap(&self, x: f32, y: f32) {
        super::click(self.app.window(), x, y);
        advance(350);
    }

    fn hide_mouse_controls(&self) {
        self.app.global::<Player>().set_paused(false);
        self.app.window().dispatch_event(WindowEvent::PointerMoved {
            position: LogicalPosition::new(29., 16.),
        });
        advance(2700);
        advance(350);
        assert!(!self.controls_shown.get(), "视频控件已经收起");
    }
}

#[test]
fn windows_page_back_stays_clickable_after_video_controls_hide() {
    i_slint_backend_testing::init_no_event_loop();
    for w in [1100, 520] {
        let page = Page::new(w, 780, true, false);
        let (x, y, _) = page.player_top.get();
        assert!(y >= 80., "视频从页面顶栏下开始");
        page.tap(x + 25., y + 26.);
        assert_eq!(page.back.get(), 0, "视频控件内没有第二个返回键");
        page.hide_mouse_controls();
        page.tap(29., 56.);
        assert_eq!(page.back.get(), 1, "页面返回不依赖视频控件可见性");
        page.tap(w as f32 - 20., 16.);
        assert_eq!(page.caption_close.get(), 1, "窗口关闭按钮不受影响");
        assert_eq!(page.back.get(), 1);
    }
}

#[test]
fn narrow_windows_more_and_fullscreen_exit_remain_in_the_video_controls() {
    i_slint_backend_testing::init_no_event_loop();
    let page = Page::new(520, 780, true, false);
    let (x, y, w) = page.player_top.get();
    page.tap(x + w - 26., y + 28.);
    // 「听音频 / 投屏 / 定时关闭 / 缓存 / 刷新」：点击第五行验证还是原回调。
    page.tap(x + w - 90., y + 52. + 8. + 4. * 44. + 22.);
    assert_eq!(page.refresh.get(), 1);

    page.app.global::<Player>().set_fullscreen(true);
    advance(350);
    page.tap(28., 28.);
    assert_eq!(page.exit_fullscreen.get(), 1, "全屏返回先退全屏");
    assert_eq!(page.back.get(), 0);
}

#[test]
fn non_windows_still_uses_the_original_video_back_button() {
    i_slint_backend_testing::init_no_event_loop();
    let desktop = Page::new(1100, 780, false, false);
    desktop.tap(29., 24.);
    assert_eq!(desktop.back.get(), 0);
    let (x, y, _) = desktop.player_top.get();
    desktop.tap(x + 25., y + 26.);
    assert_eq!(desktop.back.get(), 1);
    desktop.app.hide().expect("关闭桌面测试窗口");

    let mobile = Page::new(390, 844, false, true);
    let (x, y, w) = mobile.player_top.get();
    assert!(y < 1., "手机仍是沉浸播放区，不新增顶栏");
    mobile.tap(x + w / 2., y + 100.);
    advance(350);
    mobile.tap(x + 25., y + 26.);
    assert_eq!(mobile.back.get(), 1);
}

#[test]
fn capture_player_back_when_requested() {
    let Some(dir) = std::env::var_os("KK_PLAYER_BACK_SNAPSHOT_DIR") else {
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
    for (name, w, h, windows, touch, fullscreen, hide_controls) in [
        ("windows-wide", 1100, 780, true, false, false, true),
        ("windows-narrow", 520, 780, true, false, false, true),
        ("windows-fullscreen", 1280, 720, true, false, true, false),
        ("other-desktop", 1100, 780, false, false, false, false),
        ("mobile", 390, 844, false, true, false, false),
    ] {
        let page = Page::new(w, h, windows, touch);
        page.app.global::<Player>().set_fullscreen(fullscreen);
        if touch {
            page.tap(w as f32 / 2., 100.);
        }
        if hide_controls {
            page.hide_mouse_controls();
        }
        for (scheme, dark) in [("light", false), ("dark", true)] {
            page.app.set_dark(dark);
            advance(350);
            let shot = page.app.window().take_snapshot().expect("截图");
            image::save_buffer(
                std::path::Path::new(&dir).join(format!("{name}-{scheme}.png")),
                shot.as_bytes(),
                shot.width(),
                shot.height(),
                image::ColorType::Rgba8,
            )
            .expect("保存截图");
        }
        page.app.hide().expect("关闭测试窗口");
    }
}
