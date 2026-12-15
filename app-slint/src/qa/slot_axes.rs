//! 横向列表与网格的虚拟化（#938）：`SlotRow` 与带列数的 `SlotArea`。验证只实例化可见区
//! 附近的几条、槽位换了数据之后点到的仍是眼前那一条、网格随宽度换列数后不重叠也不跳。
#![allow(clippy::expect_used)]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Model};
use virtual_list::{Config, Sizing};

slint::slint! {
    #[edition = "1.19"]
    import { SlotArea, SlotRow, SlotExtent, SlotSize, SlotSpot, SlotView } from "../../ui/virtual_list.slint";
    import { ScrollView } from "std-widgets.slint";
    export { SlotExtent, SlotSize, SlotSpot, SlotView } from "../../ui/virtual_list.slint";

    export struct Tile { id: int }

    export global StripFeed {
        in property <[Tile]> slots;
        in property <[SlotSpot]> spots;
        in property <SlotExtent> extent;
        callback arrange(SlotView, bool) -> length;
        callback sized(SlotSize, bool);
        callback picked(int, int);
    }

    export global GridFeed {
        in property <[Tile]> slots;
        in property <[SlotSpot]> spots;
        in property <SlotExtent> extent;
        callback arrange(SlotView, bool) -> length;
        callback picked(int, int);
    }

    // 被换上别的数据接着用的条目：点它时报「第几条」和自己手上数据的 id，两者必须一致。
    component TileItem inherits Rectangle {
        in property <int> index;
        in property <Tile> tile;
        callback picked(int, int);
        background: #888;
        TouchArea {
            clicked => {
                root.picked(root.index, root.tile.id);
            }
        }
    }

    export component AxesTest inherits Window {
        width: 800px;
        height: 700px;
        // 网格那一块的宽度，模拟窗口变宽变窄。
        in property <length> grid-width: 400px;
        in-out property <length> strip-scroll <=> strip-view.content-x;
        in-out property <length> grid-scroll <=> grid-view.content-y;
        out property <int> grid-lanes: grid.lanes;
        out property <length> grid-cell: grid.fixed-size;

        // 横向：每条宽度不一，要量。
        strip-view := ScrollView {
            x: 0px;
            y: 0px;
            width: 400px;
            height: 100px;
            content-width: strip.width;
            content-height: 100px;
            strip := SlotRow {
                x: 0px;
                y: 0px;
                height: 100px;
                viewport: {
                    x: strip-view.absolute-position.x,
                    y: strip-view.absolute-position.y,
                    width: strip-view.width,
                    height: strip-view.height,
                };
                extent: StripFeed.extent;
                arrange(view, fresh) => {
                    return StripFeed.arrange(view, fresh);
                }
                moved(distance) => {
                    strip-view.content-x -= distance;
                }
                for tile[i] in StripFeed.slots: TileItem {
                    property <SlotSpot> spot: StripFeed.spots[i];
                    property <SlotSize> measured: { index: spot.index, size: self.width };
                    x: spot.main;
                    y: 0px;
                    width: 60px + Math.mod(tile.id, 5) * 20px;
                    height: parent.height;
                    visible: spot.index >= 0;
                    index: spot.index;
                    tile: tile;
                    picked(index, id) => {
                        StripFeed.picked(index, id);
                    }
                    init => {
                        StripFeed.sized(measured, true);
                    }
                    changed measured => {
                        StripFeed.sized(measured, false);
                    }
                }
            }
        }

        // 网格：列数与格高随宽度变，上方还有一段共用滚动的内容。
        grid-view := ScrollView {
            x: 0px;
            y: 100px;
            width: root.grid-width;
            height: 600px;
            content-height: col.preferred-height;
            col := VerticalLayout {
                width: root.grid-width;
                alignment: start;
                Rectangle { height: 50px; }
                grid := SlotArea {
                    viewport: {
                        x: grid-view.absolute-position.x,
                        y: grid-view.absolute-position.y,
                        width: grid-view.width,
                        height: grid-view.height,
                    };
                    extent: GridFeed.extent;
                    lanes: max(1, floor((self.width + 8px) / 108px));
                    fixed-size: (self.width - 8px * (self.lanes - 1)) / self.lanes + 40px;
                    arrange(view, fresh) => {
                        return GridFeed.arrange(view, fresh);
                    }
                    moved(distance) => {
                        grid-view.content-y -= distance;
                    }
                    for tile[i] in GridFeed.slots: TileItem {
                        property <SlotSpot> spot: GridFeed.spots[i];
                        x: spot.cross;
                        y: spot.main;
                        width: spot.cross-size;
                        height: grid.fixed-size;
                        visible: spot.index >= 0;
                        index: spot.index;
                        tile: tile;
                        picked(index, id) => {
                            GridFeed.picked(index, id);
                        }
                    }
                }
            }
        }
    }
}

// 把 `src/slots.rs` 再编一份挂在本模块下，让它的 `super::SlotSpot` 等指向上面的测试
// 窗口，做法同 `qa/slots.rs`。
#[path = "../slots.rs"]
#[allow(clippy::duplicate_mod, clippy::module_inception, dead_code)]
mod slots;

/// 横向滚动区的宽度。
const STRIP: f32 = 400.;
/// 网格滚动区在窗口里的顶边、高度，以及列表上方那段内容的高度。
const GRID_TOP: f32 = 100.;
const GRID_HEIGHT: f32 = 600.;
const HEADER: f32 = 50.;
/// 行间距与列间距，与上面 Slint 里算列数用的数一致。
const GAP: f32 = 8.;

struct Page {
    app: AxesTest,
    strip: Rc<slots::SlotList<Tile>>,
    grid: Rc<slots::SlotList<Tile>>,
    picked: Rc<RefCell<Vec<(i32, i32)>>>,
}

fn tile(id: usize) -> Tile {
    Tile {
        id: i32::try_from(id).expect("id"),
    }
}

/// 与上面 Slint 里条目的宽度一致。
fn chip_width(index: usize) -> f32 {
    60. + (index % 5) as f32 * 20.
}

/// 与上面 Slint 里的列数、格宽、格高一致。
fn grid_metrics(width: f32) -> (usize, f32, f32) {
    let lanes = (((width + GAP) / (100. + GAP)).floor() as usize).max(1);
    let cell = (width - GAP * (lanes - 1) as f32) / lanes as f32;
    (lanes, cell, cell + 40.)
}

/// 多推几帧：刚建出来的槽位要等一轮才报真实尺寸。
fn settle() {
    for _ in 0..3 {
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(16));
    }
}

fn click(app: &AxesTest, x: f32, y: f32) {
    super::click(app.window(), x, y);
}

/// 先在测试里调一次 `init_no_event_loop`：一个线程只能初始化一次，而有的测试要开两页。
fn page(strip_count: usize, grid_count: usize) -> Page {
    let app = AxesTest::new().expect("创建测试窗口");
    let weak = app.as_weak();
    let strip = Rc::new(slots::SlotList::new(
        Config {
            spacing: GAP,
            ..Config::measured(100., 100.)
        },
        1,
        |_: &Tile| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<StripFeed>().set_extent(extent);
            }
        },
    ));
    let weak = app.as_weak();
    let grid = Rc::new(slots::SlotList::new(
        // 尺寸与列数在这里只是初值，界面按宽度报来的会盖掉它们。
        Config {
            sizing: Sizing::Fixed(100.),
            lanes: 1,
            spacing: GAP,
            cross_spacing: GAP,
            overscan: 100.,
        },
        1,
        |_: &Tile| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<GridFeed>().set_extent(extent);
            }
        },
    ));
    let picked = Rc::new(RefCell::new(Vec::new()));

    let ui = app.global::<StripFeed>();
    ui.set_slots(strip.rows(0));
    ui.set_spots(strip.spots(0));
    let l = strip.clone();
    ui.on_arrange(move |view, fresh| l.arrange(&view, fresh));
    let l = strip.clone();
    ui.on_sized(move |sized, fresh| l.sized(&sized, fresh));
    let out = picked.clone();
    ui.on_picked(move |index, id| out.borrow_mut().push((index, id)));

    let ui = app.global::<GridFeed>();
    ui.set_slots(grid.rows(0));
    ui.set_spots(grid.spots(0));
    let l = grid.clone();
    ui.on_arrange(move |view, fresh| l.arrange(&view, fresh));
    let out = picked.clone();
    ui.on_picked(move |index, id| out.borrow_mut().push((index, id)));

    app.show().expect("显示测试窗口");
    settle();
    for id in 0..strip_count {
        strip.push(tile(id));
    }
    for id in 0..grid_count {
        grid.push(tile(id));
    }
    settle();
    Page {
        app,
        strip,
        grid,
        picked,
    }
}

/// 一个槽位的位置，`SlotSpot` 去掉 index，好按值拷来拷去。
#[derive(Debug, Clone, Copy)]
struct Spot {
    main: f32,
    cross: f32,
    cross_size: f32,
}

/// 眼下摆着的槽位：（第几条，位置），按第几条排。
fn shown(list: &slots::SlotList<Tile>) -> Vec<(usize, Spot)> {
    let mut out: Vec<(usize, Spot)> = list
        .spots(0)
        .iter()
        .filter_map(|s| {
            Some((
                usize::try_from(s.index).ok()?,
                Spot {
                    main: s.main,
                    cross: s.cross,
                    cross_size: s.cross_size,
                },
            ))
        })
        .collect();
    out.sort_by_key(|s| s.0);
    out
}

fn close(a: f32, b: f32, what: &str) {
    assert!((a - b).abs() < 0.5, "{what}：{a} 对 {b}");
}

impl Page {
    fn scroll_strip(&self, offset: f32) {
        self.app.set_strip_scroll(-offset);
        settle();
    }

    fn scroll_grid(&self, offset: f32) {
        self.app.set_grid_scroll(-offset);
        settle();
    }

    fn resize_grid(&self, width: f32) {
        self.app.set_grid_width(width);
        settle();
    }

    /// 点一下，收到的必须是（第几条，那一条的数据）且两者一致。
    fn expect_pick(&self, x: f32, y: f32, index: usize) {
        self.picked.borrow_mut().clear();
        click(&self.app, x, y);
        let index = i32::try_from(index).expect("行号");
        assert_eq!(*self.picked.borrow(), [(index, index)], "点在 ({x}, {y})");
    }

    /// 横向：挨着摆、两头不露白，点每条可见的都是它自己。
    fn check_strip(&self) {
        let spots = shown(&self.strip);
        assert!(!spots.is_empty());
        assert!(
            spots.windows(2).all(|w| w[0].0 + 1 == w[1].0),
            "中间缺了：{spots:?}"
        );
        let left = self.app.get_strip_scroll();
        let count = self.strip.row_count();
        let (first, last) = (spots[0], spots[spots.len() - 1]);
        assert!(
            first.0 == 0 || left + first.1.main <= 0.,
            "左边露白：{left}，{spots:?}"
        );
        assert!(
            last.0 + 1 == count || left + last.1.main + chip_width(last.0) >= STRIP,
            "右边露白：{left}，{spots:?}"
        );
        for pair in spots.windows(2) {
            close(
                pair[1].1.main,
                pair[0].1.main + chip_width(pair[0].0) + GAP,
                "没挨着",
            );
        }
        let mut clicked = 0;
        for (index, spot) in &spots {
            let x = left + spot.main + chip_width(*index) / 2.;
            if (0. ..STRIP).contains(&x) {
                self.expect_pick(x, 50., *index);
                clicked += 1;
            }
        }
        assert!(clicked > 0);
    }

    /// 网格：列数与宽度对得上，每格都在自己的行列上（于是不重叠），可见的整行都在，
    /// 点每格都是它自己。
    fn check_grid(&self) {
        let width = self.app.get_grid_width();
        let (lanes, cell, height) = grid_metrics(width);
        assert_eq!(
            usize::try_from(self.app.get_grid_lanes()).expect("列数"),
            lanes
        );
        close(self.app.get_grid_cell(), height, "格高");
        let spots = shown(&self.grid);
        assert!(!spots.is_empty());
        assert!(
            spots.windows(2).all(|w| w[0].0 + 1 == w[1].0),
            "中间缺了：{spots:?}"
        );
        for (index, spot) in &spots {
            let (row, lane) = (index / lanes, index % lanes);
            close(spot.cross, lane as f32 * (cell + GAP), "列位置");
            close(spot.cross_size, cell, "格宽");
            close(spot.main, row as f32 * (height + GAP), "行位置");
        }
        let count = self.grid.row_count();
        let (first, last) = (spots[0], spots[spots.len() - 1]);
        assert_eq!(first.0 % lanes, 0, "第一行不完整：{spots:?}");
        assert!(
            (last.0 + 1) % lanes == 0 || last.0 + 1 == count,
            "最后一行不完整：{spots:?}"
        );
        // 列表顶边在窗口里的位置。
        let top = GRID_TOP + HEADER + self.app.get_grid_scroll();
        assert!(
            first.0 == 0 || top + first.1.main <= GRID_TOP,
            "顶上露白：{top}，{spots:?}"
        );
        assert!(
            last.0 + 1 == count || top + last.1.main + height >= GRID_TOP + GRID_HEIGHT,
            "底下露白：{top}，{spots:?}"
        );
        let mut clicked = 0;
        for (index, spot) in &spots {
            let (x, y) = (spot.cross + cell / 2., top + spot.main + height / 2.);
            if (GRID_TOP..GRID_TOP + GRID_HEIGHT).contains(&y) {
                self.expect_pick(x, y, *index);
                clicked += 1;
            }
        }
        assert!(clicked > 0);
    }
}

#[test]
fn strip_instance_count_does_not_grow_with_the_list() {
    i_slint_backend_testing::init_no_event_loop();
    let count = |rows: usize| {
        let page = page(rows, 0);
        for step in 0..20 {
            page.scroll_strip(90. * step as f32);
        }
        page.strip.rows(0).row_count()
    };
    let (few, many) = (count(20), count(500));
    // 长的那条在右边缘多出预留区里的一条。
    assert!(few.abs_diff(many) <= 2, "{few} 对 {many}");
    assert!(many < 12, "{many}");
}

#[test]
fn strip_recycled_slots_answer_for_the_chip_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    let page = page(300, 0);
    page.check_strip();
    for step in 1..30 {
        page.scroll_strip(130. * step as f32);
        page.check_strip();
    }
    // 跳到没去过的地方，再往回滚：左边的条目这时才量到宽度。
    page.scroll_strip(20_000.);
    page.check_strip();
    for _ in 0..20 {
        page.scroll_strip(-page.app.get_strip_scroll() - 130.);
        page.check_strip();
    }
    page.scroll_strip(0.);
    page.check_strip();
}

#[test]
fn grid_instance_count_does_not_grow_with_the_list() {
    i_slint_backend_testing::init_no_event_loop();
    let count = |rows: usize| {
        let page = page(0, rows);
        for step in 0..20 {
            page.scroll_grid(60. * step as f32);
        }
        page.grid.rows(0).row_count()
    };
    let (few, many) = (count(20), count(500));
    let (lanes, _, _) = grid_metrics(400.);
    assert!(few.abs_diff(many) <= lanes, "{few} 对 {many}");
    assert!(many < 30, "{many}");
}

#[test]
fn grid_recycled_slots_answer_for_the_cell_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    let page = page(0, 500);
    page.check_grid();
    for step in 1..30 {
        page.scroll_grid(230. * step as f32);
        page.check_grid();
    }
    page.scroll_grid(0.);
    page.check_grid();
}

#[test]
fn grid_follows_width_without_moving_the_screen() {
    i_slint_backend_testing::init_no_event_loop();
    let page = page(0, 500);
    page.scroll_grid(3_000.);
    page.check_grid();
    for width in [700., 260., 520., 400.] {
        // 可见区顶上那一行（含它下面的间距）留在原处，换列数后它的第一格还在那个高度。
        let (lanes, _, height) = grid_metrics(page.app.get_grid_width());
        let top = GRID_TOP + HEADER + page.app.get_grid_scroll();
        let row = ((GRID_TOP - top) / (height + GAP)).floor() as usize;
        let anchor = row * lanes;
        let before = top + row as f32 * (height + GAP);

        page.resize_grid(width);
        page.check_grid();
        let at = shown(&page.grid)
            .into_iter()
            .find(|s| s.0 == anchor)
            .expect("还摆着")
            .1
            .main;
        let after = GRID_TOP + HEADER + page.app.get_grid_scroll() + at;
        close(after, before, &format!("宽 {width}"));
    }
}
