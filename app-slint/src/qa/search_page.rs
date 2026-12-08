//! 验证键盘输入、空查询与提交后的跳转参数。
#![allow(clippy::expect_used)]

use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, SharedString, Window};
use std::cell::RefCell;
use std::rc::Rc;

slint::slint! {
    #[edition = "1.19"]
    import { SearchFeed, SearchPage } from "../../ui/search_page.slint";
    export { SearchFeed }

    export component SearchTestWindow inherits Window {
        width: 420px;
        height: 640px;
        callback searched(string);
        SearchPage {
            width: parent.width;
            height: parent.height;
            searched(word) => { root.searched(word); }
        }
    }
}

fn key(window: &Window, text: SharedString) {
    window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    window.dispatch_event(WindowEvent::KeyReleased { text });
}

#[test]
fn enter_opens_results_only_for_a_resolved_search_term() {
    i_slint_backend_testing::init_no_event_loop();
    let app = SearchTestWindow::new().expect("创建搜索测试窗口");
    let feed = app.global::<SearchFeed>();
    feed.set_show_trending(false);
    feed.set_show_discover(false);

    let edits = Rc::new(RefCell::new(Vec::new()));
    let submissions = Rc::new(RefCell::new(Vec::new()));
    let results = Rc::new(RefCell::new(Vec::new()));
    let recorded_edits = Rc::clone(&edits);
    feed.on_edited(move |word| recorded_edits.borrow_mut().push(word));
    let recorded_submissions = Rc::clone(&submissions);
    feed.on_submit(move |word| {
        recorded_submissions.borrow_mut().push(word.clone());
        if word.is_empty() {
            word
        } else {
            "resolved".into()
        }
    });
    let recorded_results = Rc::clone(&results);
    app.on_searched(move |word| recorded_results.borrow_mut().push(word));

    super::click(app.window(), 110., 28.);
    key(app.window(), Key::Return.into());
    assert!(results.borrow().is_empty());
    key(app.window(), "a".into());
    key(app.window(), "b".into());
    assert_eq!(*edits.borrow(), ["a", "ab"]);
    key(app.window(), Key::Return.into());
    assert_eq!(*submissions.borrow(), ["", "ab"]);
    assert_eq!(*results.borrow(), ["resolved"]);
}
