//! 播放器菜单无操作自动收起（#757 第 28、35 项）。
//!
//! 本仓库的 Slint 编译不带调试信息，`ElementHandle` 用不了，所以全靠坐标：
//! 菜单开着时点它的第三项会回调 `Player.select-speed(2)`，关着时同一点落在
//! 播放区上，什么都不选。
#![allow(clippy::expect_used)]

use slint::{ComponentHandle, SharedString};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

slint::slint! {
    #[edition = "1.19"]
    import { Player, PlayerPhase, VideoPlayer } from "../../ui/player.slint";
    export { Player, PlayerPhase }
    export { Theme } from "../../ui/theme.slint";

    export component PlayerMenuTestWindow inherits Window {
        width: 400px;
        height: 240px;
        VideoPlayer {
            width: parent.width;
            height: parent.height;
        }
    }
}

const W: f32 = 400.;
const H: f32 = 240.;
// 底栏按钮行的竖直中线：底边留 8、按钮高 36（手机档）。
const BAR_Y: f32 = H - 8. - 18.;
// 倍速菜单宽 120、离右边 120；三档时高 3 × 32 + 16，离底 80。第三项的中心。
const ROW3: (f32, f32) = (W - 240. + 60., H - 80. - 112. + 8. + 2. * 32. + 16.);

fn advance(ms: u64) {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
}

fn tap(app: &PlayerMenuTestWindow, x: f32, y: f32) {
    super::click(app.window(), x, y);
    advance(400);
}

/// 菜单此刻开着吗：点第三项，看有没有选中。点中会把菜单关掉。
fn menu_open(app: &PlayerMenuTestWindow, picked: &RefCell<Vec<i32>>) -> bool {
    picked.borrow_mut().clear();
    tap(app, ROW3.0, ROW3.1);
    picked.borrow().contains(&2)
}

#[test]
fn speed_menu_closes_after_five_idle_seconds() {
    i_slint_backend_testing::init_no_event_loop();
    let app = PlayerMenuTestWindow::new().expect("创建播放器测试窗口");
    // 桌面档暂停时控制层常显，省得先点一下叫出来。
    app.global::<Theme>().set_touch(false);
    let player = app.global::<Player>();
    let labels: Vec<SharedString> = ["0.5", "1.0", "2.0"].into_iter().map(Into::into).collect();
    player.set_speed_labels(Rc::new(slint::VecModel::from(labels)).into());
    player.set_speed_text("1.0".into());
    player.set_phase(PlayerPhase::Ready);
    player.set_paused(true);
    let picked = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&picked);
    player.on_select_speed(move |i| sink.borrow_mut().push(i));
    app.show().expect("显示窗口");
    advance(10);

    // 沿底栏右半边找倍速按钮：点开后第三项能选中的那个位置。
    let speed_x = (0..40)
        .map(|i| W - 12. - i as f32 * 5.)
        .find(|&x| {
            tap(&app, x, BAR_Y);
            menu_open(&app, &picked)
        })
        .expect("底栏右边找到倍速按钮");

    tap(&app, speed_x, BAR_Y);
    advance(4000);
    assert!(menu_open(&app, &picked), "不到 5 秒菜单还开着");

    tap(&app, speed_x, BAR_Y);
    advance(5200);
    assert!(!menu_open(&app, &picked), "5 秒无操作菜单应自动收起");
}
