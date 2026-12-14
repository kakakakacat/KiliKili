//! 写评论 / 发弹幕面板：只有认领了评论区的那一层建面板，软键盘弹起时面板贴着
//! 键盘上沿（#757 第 41 项）；面板随键盘挪动带 250 ms 动画（#880），所以改了
//! 键盘位置要先把动画走完再点。
//!
//! 这里模拟的是 `SoftKeyboard.top`（app.slint 按窗口的 `virtual-keyboard-*`
//! 经 Rust 去抖后算出的值，#868），不是 Android / iOS 系统键盘本身；焦点在
//! 几个输入框之间来回换导致键盘闪退那一半，靠「没认主的那层根本不建面板」
//! 来保证。
#![allow(clippy::expect_used)]

use slint::ComponentHandle;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

slint::slint! {
    #[edition = "1.19"]
    import { ReplyWrite, ReplyWriteLayer } from "../../ui/reply_write.slint";
    import { DanmakuSend, DanmakuSendLayer } from "../../ui/danmaku_send.slint";
    import { SoftKeyboard } from "../../ui/soft_keyboard.slint";
    export { ReplyWrite, DanmakuSend, SoftKeyboard }

    export component ComposeTestWindow inherits Window {
        width: 780px;
        height: 800px;
        in-out property <bool> danmaku;
        // 左半边是认领了评论区的页面，右半边是另一个常驻、没认领的页面。
        ReplyWriteLayer {
            x: 0;
            width: 390px;
            height: 800px;
            owned: true;
        }
        ReplyWriteLayer {
            x: 390px;
            width: 390px;
            height: 800px;
            owned: false;
        }
        if root.danmaku: DanmakuSendLayer {
            x: 0;
            width: 390px;
            height: 800px;
        }
    }
}

fn advance(ms: u64) {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
}

/// 面板随键盘挪动的动画是 250 ms（#880），再留一点余量。
const KB_ANIM_MS: u64 = 300;

struct Counts {
    send: Rc<Cell<u32>>,
    close: Rc<Cell<u32>>,
}

fn open_compose(app: &ComposeTestWindow) -> Counts {
    let ui = app.global::<ReplyWrite>();
    let send = Rc::new(Cell::new(0));
    let close = Rc::new(Cell::new(0));
    let s = Rc::clone(&send);
    ui.on_send(move || s.set(s.get() + 1));
    let c = Rc::clone(&close);
    ui.on_close_compose(move || c.set(c.get() + 1));
    ui.set_compose_title("发表评论".into());
    ui.set_compose_text("hi".into());
    ui.set_compose_open(true);
    advance(20);
    advance(400);
    Counts { send, close }
}

// 面板高 48 + 120 + 48，「发送」在最下一行右端（右边距 12，键宽约 64）。
const SEND_X: f32 = 346.;

#[test]
fn only_the_owning_layer_builds_the_compose_sheet() {
    i_slint_backend_testing::init_no_event_loop();
    let app = ComposeTestWindow::new().expect("创建写评论测试窗口");
    let n = open_compose(&app);

    // 没认主的那层：同一位置上既没有面板也没有遮罩。
    super::click(app.window(), 390. + SEND_X, 776.);
    assert_eq!(n.send.get(), 0);
    assert_eq!(n.close.get(), 0);

    // 认主的那层照常能发。
    super::click(app.window(), SEND_X, 776.);
    assert_eq!(n.send.get(), 1);
}

#[test]
fn keyboard_lifts_compose_sheet_above_its_top_edge() {
    i_slint_backend_testing::init_no_event_loop();
    let app = ComposeTestWindow::new().expect("创建写评论测试窗口");
    let n = open_compose(&app);

    // 键盘上沿在 500：面板下沿贴到 500，「发送」在 476 附近。没让位时这里是遮罩，
    // 点了会关面板。
    app.global::<SoftKeyboard>().set_top(500.);
    advance(KB_ANIM_MS);
    super::click(app.window(), SEND_X, 476.);
    assert_eq!(n.send.get(), 1);
    assert_eq!(n.close.get(), 0);

    // 上方只剩 200（横屏手机）：输入框压到 104，面板顶在 0，「发送」仍在键盘上面。
    app.global::<SoftKeyboard>().set_top(200.);
    advance(KB_ANIM_MS);
    super::click(app.window(), SEND_X, 176.);
    assert_eq!(n.send.get(), 2);

    // 键盘收起：回到底边。
    app.global::<SoftKeyboard>().set_top(100_000.);
    advance(KB_ANIM_MS);
    super::click(app.window(), SEND_X, 776.);
    assert_eq!(n.send.get(), 3);
}

#[test]
fn keyboard_lifts_danmaku_sheet_above_its_top_edge() {
    i_slint_backend_testing::init_no_event_loop();
    let app = ComposeTestWindow::new().expect("创建发弹幕测试窗口");
    let ui = app.global::<DanmakuSend>();
    let send = Rc::new(Cell::new(0));
    let close = Rc::new(Cell::new(0));
    let s = Rc::clone(&send);
    ui.on_send(move || s.set(s.get() + 1));
    let c = Rc::clone(&close);
    ui.on_close(move || c.set(c.get() + 1));
    ui.set_text("hi".into());
    ui.set_can_send(true);
    app.set_danmaku(true);
    advance(20);
    advance(400);

    // 面板一行高 56，「发送」是右端的胶囊键（右边距 10、宽约 56）。键盘上沿在 500
    // 时面板顶在 444，键在 454..490。
    app.global::<SoftKeyboard>().set_top(500.);
    advance(KB_ANIM_MS);
    super::click(app.window(), 352., 472.);
    assert_eq!(send.get(), 1);
    assert_eq!(close.get(), 0);
}
