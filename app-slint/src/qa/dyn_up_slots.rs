//! 动态页 UP 主列表的虚拟化（#938）：用真实的 `DynUpStrip`（顶部横排）、`DynUpRail`
//!（竖条，常驻或抽屉）与 `DynUpSide`（桌面右栏），验证只实例化可见区附近的几个、
//! 槽位换了数据之后点到的仍是眼前那一个。三种摆法共用一套槽位，测试里也一样：
//! 先后建三个窗口，同一时间只有一个，同 app 里「动态页UP主显示位置」只取一种。
#![allow(clippy::expect_used)]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Model};
use virtual_list::{Config, Sizing};

slint::slint! {
    #[edition = "1.19"]
    import { DynUpStrip, DynUpRail, DynUpSide, DynUp } from "../../ui/dyn_up.slint";
    export { DynUp, DynUpItem } from "../../ui/dyn_up.slint";
    export { SlotExtent, SlotSize, SlotSpot, SlotView } from "../../ui/virtual_list.slint";

    export component StripWindow inherits Window {
        width: 400px;
        height: 100px;
        in-out property <length> scroll <=> view.scroll;
        view := DynUpStrip {
            x: 0px;
            y: 0px;
            width: 400px;
        }
    }

    export component RailWindow inherits Window {
        width: 100px;
        height: 600px;
        in-out property <length> scroll <=> view.scroll;
        view := DynUpRail {
            x: 0px;
            y: 0px;
            height: 600px;
        }
    }

    export component SideWindow inherits Window {
        width: 460px;
        height: 600px;
        in-out property <length> scroll <=> view.scroll;
        view := DynUpSide {
            x: 0px;
            y: 0px;
            width: 460px;
            height: 600px;
        }
    }
}

// 同 `qa/slots.rs`：把 `src/slots.rs` 再编一份挂在本模块下。
#[path = "../slots.rs"]
#[allow(clippy::duplicate_mod, clippy::module_inception, dead_code)]
mod slots;

fn settle() {
    for _ in 0..4 {
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(16));
    }
}

/// 三种摆法：UP 列表在滚动内容里的起点、每项的步长（主轴）、可见区，以及点一项时
/// 副轴上点哪。数同 dyn_up.slint：横排在「全部」「我」两项（各 64 + 间距 9）之后；
/// 竖条每项 76；右栏的滚动区在标题（61）下面，列表在两行（各 68）之后。
#[derive(Clone, Copy)]
enum Layout {
    Strip,
    Rail,
    Side,
}

impl Layout {
    fn start(self) -> f32 {
        match self {
            Self::Strip => 2. * 73.,
            Self::Rail => 2. * 76.,
            Self::Side => 2. * 68.,
        }
    }

    fn step(self) -> f32 {
        match self {
            Self::Strip => 73.,
            Self::Rail => 76.,
            Self::Side => 68.,
        }
    }

    /// 可见区（主轴）的起点与长度，窗口坐标。右栏的列表从标题下面起。
    fn view(self) -> (f32, f32) {
        match self {
            Self::Strip => (0., 400.),
            Self::Rail => (0., 600.),
            Self::Side => (61., 600. - 61.),
        }
    }

    fn cross(self) -> f32 {
        match self {
            Self::Strip => 38.,
            Self::Rail => 32.,
            Self::Side => 120.,
        }
    }
}

/// 一个窗口：三种摆法各一个，测试只关心滚动与点击。
trait View {
    fn window(&self) -> &slint::Window;
    fn set_scroll(&self, v: f32);
    fn ui(&self) -> DynUp<'_>;
}

macro_rules! view {
    ($t:ty) => {
        impl View for $t {
            fn window(&self) -> &slint::Window {
                ComponentHandle::window(self)
            }
            fn set_scroll(&self, v: f32) {
                <$t>::set_scroll(self, v);
            }
            fn ui(&self) -> DynUp<'_> {
                self.global::<DynUp>()
            }
        }
    };
}
view!(StripWindow);
view!(RailWindow);
view!(SideWindow);

struct Page<V: View> {
    app: V,
    layout: Layout,
    list: Rc<slots::SlotList<DynUpItem>>,
    picked: Rc<RefCell<Vec<(i32, i32)>>>,
}

fn up(i: usize) -> DynUpItem {
    DynUpItem {
        name: format!("UP {i}").into(),
        ..Default::default()
    }
}

fn page<V: View + ComponentHandle + 'static>(app: V, layout: Layout, count: usize) -> Page<V> {
    let weak = app.as_weak();
    let list = Rc::new(slots::SlotList::new(
        // 同 dyn_up.rs：尺寸是初值，界面按摆法报来。
        Config {
            sizing: Sizing::Fixed(73.),
            lanes: 1,
            spacing: 0.,
            cross_spacing: 0.,
            overscan: 3. * 73.,
        },
        1,
        |_: &DynUpItem| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.ui().set_up_extent(extent);
            }
        },
    ));
    let picked = Rc::new(RefCell::new(Vec::new()));
    let ui = app.ui();
    ui.set_shown(true);
    ui.set_ups(list.source());
    ui.set_up_slots(list.rows(0));
    ui.set_up_spots(list.spots(0));
    let l = list.clone();
    ui.on_arrange(move |view, fresh| l.arrange(&view, fresh));
    let out = picked.clone();
    ui.on_pick(move |group, i| out.borrow_mut().push((group, i)));
    app.show().expect("显示测试窗口");
    settle();
    list.extend((0..count).map(up));
    settle();
    Page {
        app,
        layout,
        list,
        picked,
    }
}

impl<V: View> Page<V> {
    fn scroll(&self, offset: f32) {
        self.app.set_scroll(-offset);
        settle();
    }

    /// 摆着的挨着、盖住可见区，各槽位手上的数据就是那一条，点每个露全了的都是它自己。
    fn check(&self, offset: f32) {
        let layout = self.layout;
        let mut spots: Vec<(usize, f32)> = self
            .list
            .spots(0)
            .iter()
            .filter_map(|s| Some((usize::try_from(s.index).ok()?, s.main)))
            .collect();
        spots.sort_by_key(|s| s.0);
        assert!(!spots.is_empty());
        assert!(
            spots.windows(2).all(|w| w[0].0 + 1 == w[1].0),
            "中间缺了：{spots:?}"
        );
        let rows = self.list.rows(0);
        for (slot, spot) in self.list.spots(0).iter().enumerate() {
            if let Ok(index) = usize::try_from(spot.index) {
                assert_eq!(rows.row_data(slot), self.list.row_data(index));
            }
        }
        let (view_start, view_len) = layout.view();
        // 列表起点在窗口里的位置。
        let origin = view_start + layout.start() - offset;
        let (first, last) = (spots[0], spots[spots.len() - 1]);
        assert!(
            first.0 == 0 || origin + first.1 <= view_start,
            "前面露白：{offset}，{spots:?}"
        );
        assert!(
            last.0 + 1 == self.list.row_count()
                || origin + last.1 + layout.step() >= view_start + view_len,
            "后面露白：{offset}，{spots:?}"
        );
        let mut clicked = 0;
        for (index, main) in &spots {
            let at = origin + main + 30.;
            if !(view_start..view_start + view_len).contains(&at) {
                continue;
            }
            let (x, y) = match layout {
                Layout::Strip => (at, layout.cross()),
                Layout::Rail | Layout::Side => (layout.cross(), at),
            };
            self.picked.borrow_mut().clear();
            super::click(self.app.window(), x, y);
            let index = i32::try_from(*index).expect("下标");
            assert_eq!(*self.picked.borrow(), [(1, index)], "点在 ({x}, {y})");
            clicked += 1;
        }
        assert!(clicked > 0);
    }
}

fn sweep<V: View>(page: &Page<V>) {
    let total = page.list.row_count() as f32 * page.layout.step();
    let (_, view_len) = page.layout.view();
    let max = (page.layout.start() + total - view_len).max(0.);
    page.check(0.);
    for step in 1..30 {
        let offset = (110. * step as f32).min(max);
        page.scroll(offset);
        page.check(offset);
    }
    page.scroll(max);
    page.check(max);
    page.scroll(0.);
    page.check(0.);
}

#[test]
fn up_lists_instance_count_does_not_grow_with_the_list() {
    i_slint_backend_testing::init_no_event_loop();
    let count = |layout: Layout, rows: usize| {
        let slots = |list: &slots::SlotList<DynUpItem>| list.rows(0).row_count();
        match layout {
            Layout::Strip => {
                let page = page(StripWindow::new().expect("窗口"), layout, rows);
                for step in 0..20 {
                    page.scroll(80. * step as f32);
                }
                slots(&page.list)
            }
            Layout::Rail => {
                let page = page(RailWindow::new().expect("窗口"), layout, rows);
                for step in 0..20 {
                    page.scroll(80. * step as f32);
                }
                slots(&page.list)
            }
            Layout::Side => {
                let page = page(SideWindow::new().expect("窗口"), layout, rows);
                for step in 0..20 {
                    page.scroll(80. * step as f32);
                }
                slots(&page.list)
            }
        }
    };
    for layout in [Layout::Strip, Layout::Rail, Layout::Side] {
        let (few, many) = (count(layout, 20), count(layout, 500));
        assert!(few.abs_diff(many) <= 2, "{few} 对 {many}");
        assert!(many < 20, "{many}");
    }
}

#[test]
fn up_strip_recycled_slots_answer_for_the_up_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    sweep(&page(StripWindow::new().expect("窗口"), Layout::Strip, 300));
}

#[test]
fn up_rail_recycled_slots_answer_for_the_up_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    sweep(&page(RailWindow::new().expect("窗口"), Layout::Rail, 300));
}

#[test]
fn up_side_recycled_slots_answer_for_the_up_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    sweep(&page(SideWindow::new().expect("窗口"), Layout::Side, 300));
}
