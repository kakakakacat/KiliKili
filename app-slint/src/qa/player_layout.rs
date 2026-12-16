//! 开播时播放区重报尺寸（#966）。
//!
//! 切回缓存里的视频时，停播与开播在同一个事件里：`phase` 从 `idle` 又回到
//! `loading`，`if` 求值时一直为真，播放区不重建。Rust 停播时清掉了尺寸，得靠
//! `Player.layout-request` 让播放区再报一次。
#![allow(clippy::expect_used)]

use slint::ComponentHandle;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

slint::slint! {
    #[edition = "1.19"]
    import { Player, PlayerPhase, VideoPlayer } from "../../ui/player.slint";
    export { Player, PlayerPhase }

    export component PlayerLayoutTestWindow inherits Window {
        width: 400px;
        height: 240px;
        // 与详情页的 `if root.has-player` 同形。
        if Player.phase != PlayerPhase.idle: VideoPlayer {
            width: parent.width;
            height: parent.height;
        }
    }
}

fn settle() {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(16));
}

#[test]
fn restarting_in_one_event_reports_the_layout_again() {
    i_slint_backend_testing::init_no_event_loop();
    let app = PlayerLayoutTestWindow::new().expect("创建播放区测试窗口");
    let player = app.global::<Player>();
    let sizes = Rc::new(RefCell::new(Vec::new()));
    let places = Rc::new(RefCell::new(0));
    let sink = Rc::clone(&sizes);
    player.on_surface_resized(move |w, h| sink.borrow_mut().push((w, h)));
    let sink = Rc::clone(&places);
    player.on_layer_geometry(move |_, _, _, _, _, _, _| *sink.borrow_mut() += 1);

    player.set_phase(PlayerPhase::Loading);
    app.show().expect("显示窗口");
    // 取一次元素树，让 `if` 里的播放区建出来。
    super::click(app.window(), 1., 1.);
    settle();
    assert_eq!(sizes.borrow().last(), Some(&(400., 240.)), "首次开播要报");

    // 前提：只有 phase 在同一个事件里来回，播放区自己不会再报。
    sizes.borrow_mut().clear();
    *places.borrow_mut() = 0;
    player.set_phase(PlayerPhase::Idle);
    player.set_phase(PlayerPhase::Loading);
    super::click(app.window(), 1., 1.);
    settle();
    assert!(sizes.borrow().is_empty(), "播放区没有重建");

    player.set_phase(PlayerPhase::Idle);
    player.set_layout_request(player.get_layout_request() + 1);
    player.set_phase(PlayerPhase::Loading);
    super::click(app.window(), 1., 1.);
    settle();
    assert_eq!(*sizes.borrow(), [(400., 240.)], "再次开播要重报尺寸");
    assert_eq!(*places.borrow(), 1, "位置也要重报");
}
