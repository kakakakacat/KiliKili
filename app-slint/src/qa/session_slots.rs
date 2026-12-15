//! 私信会话列表的虚拟化（#938）：用真实的 `SessionList`，验证只实例化可见区附近的几行、
//! 槽位换了数据之后点到的仍是眼前那一行。
#![allow(clippy::expect_used)]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Model};

slint::slint! {
    #[edition = "1.19"]
    import { SessionList, Whisper } from "../../ui/whisper_page.slint";
    import { FeedPhase } from "../../ui/feed_grid.slint";
    export { Whisper, SessionCard } from "../../ui/whisper_page.slint";
    export { SlotExtent, SlotSize, SlotSpot, SlotView } from "../../ui/virtual_list.slint";
    export { FeedPhase }
    export component SessionTest inherits Window {
        width: 400px;
        height: 600px;
        in-out property <length> scroll <=> list.scroll-y;
        list := SessionList {
            x: 0px;
            y: 0px;
            width: 400px;
            height: 600px;
            page-active: true;
            list: 1;
            items: Whisper.sec-items;
            phase: FeedPhase.ready;
            top-pad: 0px;
        }
    }
}

#[path = "../slots.rs"]
#[allow(clippy::duplicate_mod, clippy::module_inception, dead_code)]
mod slots;

struct Page {
    app: SessionTest,
    list: Rc<slots::SlotList<SessionCard>>,
    clicked: Rc<RefCell<Vec<(i32, i32)>>>,
}

fn card(id: usize) -> SessionCard {
    SessionCard {
        peer: id.to_string().into(),
        name: format!("第 {id} 个会话").into(),
        ..Default::default()
    }
}

fn settle() {
    for _ in 0..4 {
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(16));
    }
}

/// 先在测试里调一次 `init_no_event_loop`。
fn page(count: usize) -> Page {
    let app = SessionTest::new().expect("创建测试窗口");
    let weak = app.as_weak();
    let list = Rc::new(slots::SlotList::new(
        virtual_list::Config {
            sizing: virtual_list::Sizing::Fixed(72.),
            ..virtual_list::Config::measured(72., 216.)
        },
        1,
        |_: &SessionCard| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<Whisper>().set_sec_slot_extent(extent);
            }
        },
    ));
    let ui = app.global::<Whisper>();
    ui.set_sec_items(list.source());
    ui.set_sec_slots(list.rows(0));
    ui.set_sec_spots(list.spots(0));
    let l = list.clone();
    ui.on_arrange(move |_, view, fresh| l.arrange(&view, fresh));
    let clicked = Rc::new(RefCell::new(Vec::new()));
    let out = clicked.clone();
    ui.on_clicked(move |l, index| out.borrow_mut().push((l, index)));
    app.show().expect("显示测试窗口");
    settle();
    list.extend((0..count).map(card));
    settle();
    Page { app, list, clicked }
}

impl Page {
    fn scroll_to(&self, offset: f32) {
        self.app.set_scroll(-offset);
        settle();
    }

    /// 眼下摆着的（第几条，列表里的位置），从上到下。
    fn spots(&self) -> Vec<(usize, f32)> {
        let mut out: Vec<(usize, f32)> = self
            .list
            .spots(0)
            .iter()
            .filter_map(|s| Some((usize::try_from(s.index).ok()?, s.main)))
            .collect();
        out.sort_by_key(|s| s.0);
        out
    }

    /// 点可见区里每一行的中间，回来的行号必须就是那一行；行高一致、挨着摆。
    fn check(&self) {
        let spots = self.spots();
        assert!(
            spots.windows(2).all(|w| w[0].0 + 1 == w[1].0),
            "中间缺了：{spots:?}"
        );
        let step = spots[1].1 - spots[0].1;
        assert!(
            spots
                .windows(2)
                .all(|w| (w[1].1 - w[0].1 - step).abs() < 0.5),
            "{spots:?}"
        );
        let scroll = self.app.get_scroll();
        let mut clicked = 0;
        for (index, main) in spots {
            let y = main + scroll + step / 2.;
            if !(0. ..600.).contains(&y) {
                continue;
            }
            self.clicked.borrow_mut().clear();
            super::click(self.app.window(), 200., y);
            let expected = i32::try_from(index).expect("行号");
            assert_eq!(*self.clicked.borrow(), [(1, expected)], "y = {y}");
            clicked += 1;
        }
        assert!(clicked > 0);
    }
}

#[test]
fn session_instance_count_does_not_grow_with_the_list() {
    i_slint_backend_testing::init_no_event_loop();
    let count = |rows: usize| {
        let page = page(rows);
        for step in 0..20 {
            page.scroll_to(100. * step as f32);
        }
        page.list.rows(0).row_count()
    };
    let (few, many) = (count(20), count(500));
    assert!(few.abs_diff(many) <= 1, "{few} 对 {many}");
    assert!(many < 20, "{many}");
}

#[test]
fn recycled_session_rows_answer_for_the_row_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    let page = page(300);
    page.check();
    for step in 1..30 {
        page.scroll_to(170. * step as f32);
        page.check();
    }
    page.scroll_to(0.);
    page.check();
    assert_eq!(page.spots()[0], (0, 0.));
}
