//! `vendor/i-slint-core` 的 `ensure_tree_instantiated` 补丁（#935）：没有东西要更新时
//! 不再遍历界面树，但该更新的一次都不能漏——每一步改完立刻点，中间不走时钟。
#![allow(clippy::expect_used)]

use std::rc::Rc;
use std::time::Duration;

use slint::platform::WindowEvent;
use slint::private_unstable_api::re_exports::WindowInner;
use slint::{ComponentHandle, LogicalPosition, Model, ModelRc, VecModel};

slint::slint! {
    #[edition = "1.19"]
    import { ListView } from "std-widgets.slint";
    export component WalkTest inherits Window {
        width: 400px;
        height: 400px;
        in-out property <bool> open;
        in-out property <int> step;
        in-out property <bool> in-popup;
        in-out property <int> hits;
        in-out property <int> picked: -1;
        in property <[int]> rows;
        in property <[int]> list;
        in-out property <length> list-y <=> view.content-y;
        public function show-popup() { popup.show(); }
        public function close-popup() { popup.close(); }

        TouchArea {
            x: 0px; y: 0px; width: 200px; height: 50px;
            clicked => { root.open = !root.open; }
        }
        if root.open: TouchArea {
            x: 0px; y: 50px; width: 200px; height: 50px;
            // 建出来时改属性，连锁建出下面两个。
            init => { root.step = 1; }
            clicked => { root.hits += 1; }
        }
        if root.step >= 1: Rectangle {
            x: 0px; y: 0px; width: 1px; height: 1px;
            init => { root.step = 2; }
        }
        if root.step >= 2: TouchArea {
            x: 0px; y: 100px; width: 200px; height: 50px;
            clicked => { root.hits += 10; }
        }
        for row[i] in root.rows: TouchArea {
            x: 0px; y: 150px + i * 20px; width: 200px; height: 20px;
            clicked => { root.picked = row; }
        }
        view := ListView {
            x: 200px; y: 0px; width: 200px; height: 200px;
            for row in root.list: Rectangle {
                height: 40px;
                TouchArea {
                    clicked => { root.picked = row; }
                }
            }
        }
        popup := PopupWindow {
            x: 200px; y: 300px; width: 100px; height: 50px;
            close-policy: no-auto-close;
            Rectangle {
                if root.in-popup: TouchArea {
                    clicked => { root.hits += 100; }
                }
            }
        }
    }
}

fn passes(app: &WalkTest) -> usize {
    WindowInner::from_pub(app.window()).instantiation_passes()
}

fn move_to(app: &WalkTest, x: f32, y: f32) {
    app.window().dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(x, y),
    });
}

fn window() -> (WalkTest, Rc<VecModel<i32>>, Rc<VecModel<i32>>) {
    i_slint_backend_testing::init_no_event_loop();
    let app = WalkTest::new().expect("创建测试窗口");
    let rows = Rc::new(VecModel::from(vec![1, 2]));
    let list = Rc::new(VecModel::from(vec![100, 101]));
    app.set_rows(ModelRc::from(rows.clone()));
    app.set_list(ModelRc::from(list.clone()));
    app.show().expect("显示测试窗口");
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(16));
    (app, rows, list)
}

#[test]
fn moves_without_changes_do_not_walk_the_tree() {
    let (app, rows, _list) = window();
    // 第一下可能带来悬停状态的变化。
    move_to(&app, 10., 300.);
    let before = passes(&app);
    for i in 0..50 {
        move_to(&app, 10. + i as f32, 300.);
    }
    assert_eq!(passes(&app), before);

    // 有变化时照走，走完又停。
    rows.push(3);
    move_to(&app, 11., 300.);
    let after = passes(&app);
    assert!(after > before);
    move_to(&app, 12., 300.);
    assert_eq!(passes(&app), after);
}

#[test]
fn conditions_changed_by_a_click_are_hit_by_the_next_one() {
    let (app, _rows, _list) = window();
    super::click(app.window(), 10., 60.);
    assert_eq!(app.get_hits(), 0);
    super::click(app.window(), 10., 10.);
    super::click(app.window(), 10., 60.);
    assert_eq!(app.get_hits(), 1);
    super::click(app.window(), 10., 110.);
    assert_eq!(app.get_hits(), 11, "init 里改的属性要连锁生效");
    // 关掉之后不再点得到。
    super::click(app.window(), 10., 10.);
    super::click(app.window(), 10., 60.);
    assert_eq!(app.get_hits(), 11);
}

#[test]
fn model_changes_are_hit_immediately() {
    let (app, rows, list) = window();
    super::click(app.window(), 10., 195.);
    assert_eq!(app.get_picked(), -1);
    rows.push(3);
    super::click(app.window(), 10., 195.);
    assert_eq!(app.get_picked(), 3);
    rows.remove(0);
    super::click(app.window(), 10., 155.);
    assert_eq!(app.get_picked(), 2);
    rows.set_row_data(0, 7);
    super::click(app.window(), 10., 155.);
    assert_eq!(app.get_picked(), 7);
    app.set_rows(ModelRc::new(VecModel::from(vec![8])));
    super::click(app.window(), 10., 155.);
    assert_eq!(app.get_picked(), 8);

    // ListView：行增删、滚动。
    list.push(102);
    super::click(app.window(), 250., 100.);
    assert_eq!(app.get_picked(), 102);
    for i in 103..200 {
        list.push(i);
    }
    super::click(app.window(), 250., 180.);
    assert_eq!(app.get_picked(), 104);
    app.set_list_y(-400.);
    super::click(app.window(), 250., 20.);
    assert_eq!(app.get_picked(), 110);
    list.set_vec(vec![500]);
    super::click(app.window(), 250., 20.);
    assert_eq!(app.get_picked(), 500);
    assert_eq!(list.row_count(), 1);
}

#[test]
fn popup_contents_follow_changes() {
    let (app, _rows, _list) = window();
    app.set_in_popup(true);
    app.invoke_show_popup();
    super::click(app.window(), 220., 320.);
    assert_eq!(app.get_hits(), 100);
    app.set_in_popup(false);
    super::click(app.window(), 220., 320.);
    assert_eq!(app.get_hits(), 100);
    app.set_in_popup(true);
    super::click(app.window(), 220., 320.);
    assert_eq!(app.get_hits(), 200);
    app.invoke_close_popup();
    super::click(app.window(), 10., 10.);
    super::click(app.window(), 10., 60.);
    assert_eq!(app.get_hits(), 201);
}
