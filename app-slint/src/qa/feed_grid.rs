//! 封面网格（`FeedGrid`）的虚拟化（#938）：只实例化可见区附近的几行；槽位换了数据之后，
//! 点到的仍是眼前那一张；推荐流的轮播那几张不进网格，下标照旧对得上。
#![allow(clippy::expect_used)]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Model};

slint::slint! {
    #[edition = "1.19"]
    import { FeedGrid, FeedPhase, FeedSlots } from "../../ui/feed_grid.slint";
    import { VideoCard } from "../../ui/cover_card.slint";
    import { Nav } from "../../ui/nav.slint";
    export { FeedSlots, FeedSlotSet } from "../../ui/feed_grid.slint";
    export { SlotExtent, SlotSize, SlotSpot, SlotView } from "../../ui/virtual_list.slint";
    export { VideoCard, Nav }

    export component FeedGridTest inherits Window {
        width: 400px;
        height: 700px;
        in property <[VideoCard]> cards;
        in property <bool> v1;
        in property <int> banner;
        out property <length> slots-x: grid.slots-x;
        out property <length> slots-y: grid.slots-y;
        callback tapped(int);
        public function scroll-pages(n: int) {
            grid.scroll-pages(n);
        }
        grid := FeedGrid {
            width: root.width;
            height: root.height;
            items: root.cards;
            slots: FeedSlots.rcmd;
            phase: FeedPhase.ready;
            v1: root.v1;
            hero: root.banner > 0;
            banner-count: root.banner;
            tappable: true;
            tapped(i) => {
                root.tapped(i);
            }
        }
    }
}

// 把 `src/slots.rs`、`src/feed_slots.rs` 再编一份挂在本模块下，让它们的 `super::` 指向
// 上面的测试窗口，做法同 `qa/slots.rs`。
#[path = "../slots.rs"]
#[allow(clippy::duplicate_mod, clippy::module_inception, dead_code)]
mod slots;

#[path = "../feed_slots.rs"]
#[allow(clippy::duplicate_mod, dead_code)]
mod feed_slots;

use feed_slots::FeedList;

struct Page {
    app: FeedGridTest,
    list: Rc<FeedList>,
    opened: Rc<RefCell<Vec<String>>>,
    tapped: Rc<RefCell<Vec<i32>>>,
}

/// 第 i 张：`bvid` 为空的走 `tapped(下标)`，否则走 `Nav.open-video(bvid)`。
fn card(i: usize, with_bvid: bool) -> VideoCard {
    VideoCard {
        bvid: if with_bvid {
            format!("BV{i}").into()
        } else {
            "".into()
        },
        title: format!("第 {i} 张").into(),
        ..Default::default()
    }
}

fn settle() {
    for _ in 0..3 {
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(16));
    }
}

fn page(count: usize, v1: bool, banner: usize, with_bvid: bool) -> Page {
    let app = FeedGridTest::new().expect("创建测试窗口");
    let list = FeedList::attach(&app.global::<FeedSlots>(), feed_slots::RCMD);
    app.set_cards(list.items());
    app.set_v1(v1);
    app.set_banner(i32::try_from(banner).expect("张数"));
    let opened = Rc::new(RefCell::new(Vec::new()));
    let out = opened.clone();
    app.global::<Nav>()
        .on_open_video(move |bvid| out.borrow_mut().push(bvid.to_string()));
    let tapped = Rc::new(RefCell::new(Vec::new()));
    let out = tapped.clone();
    app.on_tapped(move |i| out.borrow_mut().push(i));
    app.show().expect("显示测试窗口");
    settle();
    list.set_vec_with_banner((0..count).map(|i| card(i, with_bvid)).collect(), banner);
    settle();
    Page {
        app,
        list,
        opened,
        tapped,
    }
}

impl Page {
    fn set(&self) -> FeedSlotSet {
        self.app
            .global::<FeedSlots>()
            .get_sets()
            .row_data(feed_slots::RCMD)
            .expect("有这一套槽位")
    }

    fn instances(&self) -> usize {
        self.set().rows.row_count()
    }

    /// 每个摆着的槽位：手上的数据就是 `items` 里那一张；露在窗口里的点它中间，
    /// 收到的就是它。
    fn check(&self, with_bvid: bool, banner: usize) {
        let set = self.set();
        let (left, top) = (self.app.get_slots_x(), self.app.get_slots_y());
        let mut clicked = 0;
        for (slot, spot) in set.spots.iter().enumerate() {
            let Ok(index) = usize::try_from(spot.index) else {
                continue;
            };
            let at = index + banner;
            let row = set.rows.row_data(slot).expect("槽位有数据");
            assert_eq!(row.title, format!("第 {at} 张"), "槽位 {slot}");
            // 格子左上角往里一点：卡片顶上有几像素留白，左边可能有边距。
            let (x, y) = (left + spot.cross + 40., top + spot.main + 60.);
            if !(0. ..400.).contains(&x) || !(0. ..700.).contains(&y) {
                continue;
            }
            self.opened.borrow_mut().clear();
            self.tapped.borrow_mut().clear();
            super::click(self.app.window(), x, y);
            if with_bvid {
                assert_eq!(
                    *self.opened.borrow(),
                    [format!("BV{at}")],
                    "点在 ({x}, {y})"
                );
            } else {
                let at = i32::try_from(at).expect("下标");
                assert_eq!(*self.tapped.borrow(), [at], "点在 ({x}, {y})");
            }
            clicked += 1;
        }
        assert!(clicked > 0, "一张都没点到");
    }
}

#[test]
fn instance_count_does_not_grow_with_the_list() {
    i_slint_backend_testing::init_no_event_loop();
    let count = |rows: usize| {
        let page = page(rows, true, 0, true);
        for _ in 0..10 {
            page.app.invoke_scroll_pages(1);
            settle();
        }
        page.instances()
    };
    let (few, many) = (count(20), count(500));
    assert!(few.abs_diff(many) <= 4, "{few} 对 {many}");
    assert!(many < 40, "{many}");
}

#[test]
fn recycled_cards_answer_for_the_card_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    for v1 in [true, false] {
        let page = page(500, v1, 0, true);
        page.check(true, 0);
        for _ in 0..8 {
            page.app.invoke_scroll_pages(1);
            settle();
            page.check(true, 0);
        }
    }
}

#[test]
fn banner_cards_stay_out_of_the_grid() {
    i_slint_backend_testing::init_no_event_loop();
    let page = page(300, true, 3, false);
    page.check(false, 3);
    // 封面回来时按 `items` 的下标写，网格里那张（网格第 7 张）跟着变。
    let mut c = page.list.row_data(10).expect("第 10 张");
    c.title = "换过".into();
    page.list.set_row_data(10, c);
    let set = page.set();
    assert!(
        set.spots
            .iter()
            .zip(set.rows.iter())
            .any(|(s, r)| s.index == 7 && r.title == "换过")
    );
    // 刷新后轮播张数变了，网格从新的位置开始。
    page.list
        .set_vec_with_banner((0..200).map(|i| card(i, false)).collect(), 5);
    page.app.set_banner(5);
    settle();
    page.check(false, 5);
    for _ in 0..5 {
        page.app.invoke_scroll_pages(1);
        settle();
        page.check(false, 5);
    }
}
