//! #1034：点击真实 AppWindow 的底栏，验证只对 Windows 的主标签启用短转场。
#![allow(clippy::expect_used)]

use super::click;
use crate::{
    AppWindow, Design, DynFeed, Fav, Mine, Nav, RcmdFeed, window::apply_windows_tab_motion,
};
use slint::{ComponentHandle, PhysicalSize, language::ColorScheme};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

const Y: f32 = 748.;

fn advance(ms: u64) {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
}

struct Fixture {
    app: AppWindow,
    route: Rc<RefCell<Vec<i32>>>,
    refresh: Rc<Cell<u32>>,
    dynamic: Rc<Cell<u32>>,
    fav: Rc<Cell<u32>>,
    mine: Rc<Cell<u32>>,
    system_motion: Rc<Cell<(i32, i32)>>,
    reads: Rc<Cell<u32>>,
}

impl Fixture {
    fn new() -> Self {
        let app = AppWindow::new().expect("创建主窗口");
        app.set_app_font_family("Noto Sans CJK SC".into());
        app.set_app_font_weight(400);
        app.set_page(0);
        app.set_current_tab(1);
        app.set_caption_buttons(true);
        app.set_custom_frame(true);

        apply_windows_tab_motion(&app, 0, 1);
        assert!(app.get_windows_tab_reduce_motion(), "首次查询失败不播放");
        apply_windows_tab_motion(&app, 1, 1);
        assert!(!app.get_windows_tab_reduce_motion());
        let system_motion = Rc::new(Cell::new((1, 1)));
        let reads = Rc::new(Cell::new(0));
        app.on_refresh_windows_tab_motion({
            let weak = app.as_weak();
            let source = Rc::clone(&system_motion);
            let reads = Rc::clone(&reads);
            move || {
                reads.set(reads.get() + 1);
                let (success, enabled) = source.get();
                apply_windows_tab_motion(&weak.unwrap(), success, enabled);
            }
        });

        let route = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&route);
        let weak = app.as_weak();
        // 用测试回调模拟 Rust 同步切页；不接路由的数据拉取，计数看是否多走一次入口。
        app.global::<Nav>().on_switch_root(move |p| {
            sink.borrow_mut().push(p);
            let app = weak.unwrap();
            app.set_nav_dir(0);
            app.set_page(p);
        });
        let refresh = Rc::new(Cell::new(0));
        let sink = Rc::clone(&refresh);
        app.global::<RcmdFeed>()
            .on_refresh(move || sink.set(sink.get() + 1));
        let dynamic = Rc::new(Cell::new(0));
        let sink = Rc::clone(&dynamic);
        app.global::<DynFeed>()
            .on_opened(move || sink.set(sink.get() + 1));
        let fav = Rc::new(Cell::new(0));
        let sink = Rc::clone(&fav);
        app.global::<Fav>()
            .on_open(move || sink.set(sink.get() + 1));
        let mine = Rc::new(Cell::new(0));
        let sink = Rc::clone(&mine);
        app.global::<Mine>()
            .on_open(move || sink.set(sink.get() + 1));

        app.show().expect("显示主窗口");
        app.window().set_size(PhysicalSize::new(1280, 800));
        app.invoke_set_color_scheme(ColorScheme::Light);
        advance(300);
        Self {
            app,
            route,
            refresh,
            dynamic,
            fav,
            mine,
            system_motion,
            reads,
        }
    }

    fn click_tab(&self, x: f32) {
        click(self.app.window(), x, Y);
    }

    fn offset(&self) -> f32 {
        let x = self.app.get_windows_tab_offset();
        assert!(x.is_finite());
        x
    }

    fn capture(&self, name: &str) {
        if let Some(dir) = std::env::var_os("KK_WINDOWS_TAB_SNAPSHOT_DIR") {
            let shot = self.app.window().take_snapshot().expect("截图");
            image::save_buffer(
                std::path::Path::new(&dir).join(format!("{name}.png")),
                shot.as_bytes(),
                shot.width(),
                shot.height(),
                image::ColorType::Rgba8,
            )
            .expect("保存截图");
        }
    }
}

#[test]
fn root_bottom_clicks_animate_only_windows_content() {
    slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
        i_slint_backend_testing::TestingBackendOptions {
            mock_time: true,
            renderer_name: Some("software".into()),
            ..Default::default()
        },
    )))
    .expect("初始化软件后端");
    let f = Fixture::new();
    f.capture("win-home");
    f.click_tab(591.);
    assert_eq!(f.app.get_page(), 39);
    let start = f.offset();
    assert!((12. ..=28.1).contains(&start), "动态从右侧进入：{start}");
    f.capture("win-dynamic-start");
    advance(55);
    let mid = f.offset();
    assert!(0. < mid && mid < start, "页面动效在过程中：{mid}");
    f.capture("win-dynamic-mid");

    // 从底栏最左侧点击：如果底栏被页面一起右移，这个点会点空。
    f.click_tab(444.);
    assert_eq!(f.app.get_page(), 0);
    assert!(f.offset() < 0.);
    // 再点底栏最右侧；即使刚接到左移，最新一项照样收下。
    f.click_tab(836.);
    assert_eq!(f.app.get_page(), 10);
    assert!((12. ..=28.1).contains(&f.offset()));
    f.click_tab(690.);
    assert_eq!(f.app.get_page(), 15);
    assert!(f.offset() < 0.);
    f.app.window().set_size(PhysicalSize::new(1050, 760));
    assert!((-28.1..=0.).contains(&f.offset()));
    advance(220);
    assert_eq!(f.offset(), 0.);
    assert_eq!(f.app.get_page(), 15);
    assert_eq!(*f.route.borrow(), [39, 0, 10, 15]);
    assert_eq!((f.dynamic.get(), f.mine.get(), f.fav.get()), (1, 1, 1));
    f.capture("win-fav-settled");

    f.app.window().set_size(PhysicalSize::new(1280, 800));
    advance(20);
    let reads = f.reads.get();
    f.click_tab(690.);
    assert_eq!(*f.route.borrow(), [39, 0, 10, 15]);
    assert_eq!(f.reads.get(), reads, "同项重选不读系统");
    assert_eq!(f.offset(), 0.);
    f.click_tab(492.);
    advance(220);
    f.click_tab(492.);
    assert_eq!(f.refresh.get(), 1, "首页重选仍只刷新一次");
    assert_eq!(f.reads.get(), reads + 1, "只在切换异项时读系统");
    assert_eq!(f.offset(), 0.);

    f.click_tab(591.);
    assert!(f.offset() > 0.);
    f.app.global::<Design>().set_reduce_motion(true);
    assert_eq!(f.offset(), 0., "开启减少动效后原转场也立即落位");
    f.click_tab(690.);
    assert_eq!(f.app.get_page(), 15);
    assert_eq!(f.offset(), 0.);
    f.capture("win-reduced-motion");
    f.app.global::<Design>().set_reduce_motion(false);
    advance(220);

    // 不另行设置 Slint 输入，模拟系统刚变化：点击会在决定是否播放前读取。
    f.system_motion.set((1, 0));
    f.click_tab(836.);
    assert_eq!(f.app.get_page(), 10);
    assert_eq!(f.offset(), 0., "系统关闭动画后的第一次点击也应无动效");
    f.system_motion.set((0, 1));
    f.click_tab(492.);
    assert_eq!(f.app.get_page(), 0);
    assert_eq!(f.offset(), 0., "读取失败保留上一次禁用值");
    f.system_motion.set((-1, -1)); // Win32 BOOL 只区分零与非零。
    f.click_tab(591.);
    assert!(f.offset() > 0., "设置恢复后无需重启");
    apply_windows_tab_motion(&f.app, 1, 0);
    assert_eq!(f.offset(), 0., "重新获焦读到禁用值会立即落位");
    apply_windows_tab_motion(&f.app, 1, 1);
    assert_eq!(f.offset(), 0., "不恢复被取消的旧动画");

    let reads = f.reads.get();
    f.app.invoke_switch_root(0);
    assert_eq!(f.app.get_page(), 0);
    assert_eq!(f.offset(), 0., "程序内切根页不走底栏动效");
    f.app.set_use_side_nav(true);
    advance(220);
    click(f.app.window(), 36., 430.);
    assert_eq!(f.app.get_page(), 39, "点击实际侧栏的动态入口");
    assert_eq!(f.offset(), 0., "侧栏不走底栏动效");

    f.app.set_use_side_nav(false);
    f.app.set_caption_buttons(false);
    f.app.set_custom_frame(false);
    advance(220);
    f.click_tab(690.);
    assert_eq!(f.app.get_page(), 15);
    assert_eq!(f.offset(), 0., "其他平台不走 Windows 动效");
    f.capture("other-fav");
    assert_eq!(f.reads.get(), reads, "程序路由、侧栏、其他平台均不读系统");
}
