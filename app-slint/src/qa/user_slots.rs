//! 用户列表的虚拟化（#938）：用真实的 `UserSlots`（关注、粉丝、通讯录、黑名单共用），
//! 验证单列与网格都只实例化可见区附近的几行、槽位换了数据之后点到的仍是眼前那一格、
//! 关注页切标签换上另一份列表时按新列表重排。
#![allow(clippy::expect_used)]

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Model, VecModel};
use virtual_list::{Config, Sizing};

slint::slint! {
    #[edition = "1.19"]
    import { UserSlots, UserSlotSet } from "../../ui/follow_page.slint";
    import { SlotView } from "../../ui/virtual_list.slint";
    import { MediaAnimation } from "../../ui/media_image.slint";
    import { ScrollView } from "std-widgets.slint";
    export { FollowCard, UserSlotSet } from "../../ui/follow_page.slint";
    export { SlotExtent, SlotSize, SlotSpot, SlotView } from "../../ui/virtual_list.slint";

    export global UserFeed {
        in property <UserSlotSet> set;
        callback arrange(SlotView, bool) -> length;
        callback clicked(int);
    }

    export component UserSlotsTest inherits Window {
        width: 400px;
        height: 600px;
        in property <int> lanes: 1;
        in-out property <length> scroll <=> view.content-y;
        view := ScrollView {
            width: 400px;
            height: 600px;
            content-height: col.preferred-height;
            col := VerticalLayout {
                width: 400px;
                alignment: start;
                // 关注页列表上方的「共同关注」。
                Rectangle { height: 100px; }
                UserSlots {
                    viewport: MediaAnimation.clip-area(true, view.absolute-position.x, view.absolute-position.y, view.width, view.height);
                    lanes: root.lanes;
                    fixed-size: 66px;
                    set: UserFeed.set;
                    arrange(view, fresh) => { return UserFeed.arrange(view, fresh); }
                    moved(distance) => { view.content-y -= distance; }
                    clicked(i) => { UserFeed.clicked(i); }
                }
            }
        }
    }
}

#[path = "../slots.rs"]
#[allow(clippy::duplicate_mod, clippy::module_inception, dead_code)]
mod slots;

const HEADER: f32 = 100.;
const ROW: f32 = 66.;

fn advance() {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(16));
}

fn card(id: usize) -> FollowCard {
    FollowCard {
        name: format!("第 {id} 人").into(),
        verify: -1,
        ..Default::default()
    }
}

/// 同 `follow::UserSlots`：一份列表、只有一项的总长，revision 按份错开。
struct Users {
    list: Rc<slots::SlotList<FollowCard>>,
    extent: Rc<VecModel<SlotExtent>>,
}

impl Users {
    fn new(salt: i32) -> Self {
        let extent = Rc::new(VecModel::from(vec![SlotExtent::default()]));
        let publish = extent.clone();
        let list = Rc::new(slots::SlotList::new(
            Config {
                sizing: Sizing::Fixed(ROW),
                lanes: 1,
                spacing: 0.,
                cross_spacing: 0.,
                overscan: 400.,
            },
            1,
            |_| 0,
            move |e: SlotExtent| {
                publish.set_row_data(
                    0,
                    SlotExtent {
                        revision: e.revision.wrapping_add(salt),
                        ..e
                    },
                );
            },
        ));
        Self { list, extent }
    }

    fn set(&self) -> UserSlotSet {
        UserSlotSet {
            rows: self.list.rows(0),
            spots: self.list.spots(0),
            extent: self.extent.clone().into(),
        }
    }
}

struct Page {
    app: UserSlotsTest,
    shown: Rc<RefCell<Rc<slots::SlotList<FollowCard>>>>,
    clicked: Rc<RefCell<Vec<i32>>>,
    lanes: Rc<Cell<usize>>,
}

fn page(users: &Users, lanes: usize) -> Page {
    let app = UserSlotsTest::new().expect("创建测试窗口");
    app.set_lanes(i32::try_from(lanes).expect("列数"));
    let shown = Rc::new(RefCell::new(users.list.clone()));
    let ui = app.global::<UserFeed>();
    ui.set_set(users.set());
    let current = shown.clone();
    ui.on_arrange(move |view, fresh| {
        let list = current.borrow().clone();
        list.arrange(&view, fresh)
    });
    let clicked = Rc::new(RefCell::new(Vec::new()));
    let out = clicked.clone();
    ui.on_clicked(move |i| out.borrow_mut().push(i));
    app.show().expect("显示测试窗口");
    advance();
    Page {
        app,
        shown,
        clicked,
        lanes: Rc::new(Cell::new(lanes)),
    }
}

impl Page {
    fn scroll_to(&self, offset: f32) {
        self.app.set_scroll(-offset);
        advance();
    }

    fn show(&self, users: &Users) {
        *self.shown.borrow_mut() = users.list.clone();
        self.app.global::<UserFeed>().set_set(users.set());
        advance();
    }

    /// 点可见区里每一格，收到的必须是那一格的下标、手上的数据也是那个人；中间不能缺。
    fn check(&self) {
        let list = self.shown.borrow().clone();
        let lanes = self.lanes.get();
        let spots = list.spots(0);
        let rows = list.rows(0);
        let mut shown: Vec<(usize, SlotSpot, FollowCard)> = (0..spots.row_count())
            .filter_map(|slot| {
                let spot = spots.row_data(slot)?;
                let index = usize::try_from(spot.index).ok()?;
                Some((index, spot, rows.row_data(slot)?))
            })
            .collect();
        shown.sort_by_key(|s| s.0);
        assert!(
            shown.windows(2).all(|w| w[0].0 + 1 == w[1].0),
            "中间缺了：{:?}",
            shown.iter().map(|s| s.0).collect::<Vec<_>>()
        );
        let top = HEADER + self.app.get_scroll();
        let mut hits = 0;
        for (index, spot, row) in &shown {
            assert_eq!(row.name, card(*index).name, "槽位里的数据串了");
            // 网格：同一行的几格高度相同、横着排开。
            let expected = (index / lanes) as f32 * ROW;
            assert!(
                (spot.main - expected).abs() < 0.5,
                "{index} 在 {}",
                spot.main
            );
            let y = top + spot.main + 20.;
            if !(0. ..600.).contains(&y) {
                continue;
            }
            self.clicked.borrow_mut().clear();
            super::click(self.app.window(), spot.cross + 4., y);
            let expected = i32::try_from(*index).expect("下标");
            assert_eq!(*self.clicked.borrow(), [expected], "点 y={y}");
            hits += 1;
        }
        assert!(hits > 0);
    }

    fn instances(&self) -> usize {
        self.shown.borrow().rows(0).row_count()
    }
}

#[test]
fn instance_count_does_not_grow_with_the_list() {
    i_slint_backend_testing::init_no_event_loop();
    for lanes in [1, 2] {
        let count = |n: usize| {
            let users = Users::new(1 << 20);
            let page = page(&users, lanes);
            users.list.extend((0..n).map(card));
            advance();
            for step in 0..20 {
                page.scroll_to(100. * step as f32);
            }
            page.instances()
        };
        // 网格按行摆：比的是 20 行与 500 条。
        let (few, many) = (count(20 * lanes), count(500));
        assert!(
            few.abs_diff(many) <= 2 * lanes,
            "{lanes} 列：{few} 对 {many}"
        );
        assert!(many < 30 * lanes, "{lanes} 列：{many}");
    }
}

#[test]
fn recycled_rows_answer_for_the_row_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    for lanes in [1, 2] {
        let users = Users::new(1 << 20);
        let page = page(&users, lanes);
        users.list.extend((0..300).map(card));
        advance();
        page.check();
        for step in 1..25 {
            page.scroll_to(170. * step as f32);
            page.check();
        }
        page.scroll_to(0.);
        page.check();
    }
}

#[test]
fn switching_lists_arranges_the_new_one() {
    i_slint_backend_testing::init_no_event_loop();
    let first = Users::new(1 << 20);
    let second = Users::new(2 << 20);
    let page = page(&first, 1);
    first.list.extend((0..200).map(card));
    second.list.extend((0..200).map(card));
    advance();
    // 先在第一份滚下去，切到第二份（它从没摆过）；再滚回顶、切回第一份。
    page.scroll_to(3_000.);
    page.check();
    page.show(&second);
    page.check();
    page.scroll_to(0.);
    page.check();
    page.show(&first);
    page.check();
}
