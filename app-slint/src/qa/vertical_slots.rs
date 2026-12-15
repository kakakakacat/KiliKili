//! 其余竖向列表的虚拟化（#938）：
//!
//! - 缓存面板的写法：两池（一集的大行、各 P 的小卡片），每行多高由 Rust 先算好、照样量给
//!   列表，摆出来的位置必须与 Rust 算的 `y` 一致；
//! - 错误日志页（真实的 `ErrorLogPage`）：卡片高低不一、展开后变高，只实例化可见区附近的
//!   几张。
#![allow(clippy::expect_used)]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Model, ModelRc, VecModel};

slint::slint! {
    #[edition = "1.19"]
    import { ErrorLogPage } from "../../ui/error_log_page.slint";
    import { MediaAnimation } from "../../ui/media_image.slint";
    import { SlotArea, SlotExtent, SlotSpot, SlotView } from "../../ui/virtual_list.slint";
    import { ScrollView } from "std-widgets.slint";
    export { ErrorLogUi, ErrorLogEntry, ErrorLogLine } from "../../ui/error_log_page.slint";
    export { SlotExtent, SlotSize, SlotSpot, SlotView } from "../../ui/virtual_list.slint";

    export struct PanelRow { id: int, part: bool, h: length }

    export global PanelFeed {
        in property <[PanelRow]> item-slots;
        in property <[SlotSpot]> item-spots;
        in property <[PanelRow]> part-slots;
        in property <[SlotSpot]> part-spots;
        in property <SlotExtent> extent;
        callback arrange(SlotView, bool) -> length;
        callback tap(int, int);
    }

    component Row inherits Rectangle {
        in property <int> index;
        in property <PanelRow> data;
        callback tap(int, int);
        background: #888;
        TouchArea {
            clicked => { root.tap(root.index, root.data.id); }
        }
    }

    export component PanelTest inherits Window {
        width: 400px;
        height: 600px;
        in-out property <length> scroll <=> view.content-y;
        view := ScrollView {
            width: 400px;
            height: 600px;
            content-height: area.height;
            area := SlotArea {
                x: 0px;
                y: 0px;
                width: 400px;
                viewport: MediaAnimation.clip-area(true, view.absolute-position.x, view.absolute-position.y, view.width, view.height);
                extent: PanelFeed.extent;
                arrange(view, fresh) => { return PanelFeed.arrange(view, fresh); }
                moved(distance) => { view.content-y -= distance; }
                for r[i] in PanelFeed.item-slots: Row {
                    property <SlotSpot> spot: PanelFeed.item-spots[i];
                    y: spot.main;
                    width: parent.width;
                    height: r.h;
                    visible: spot.index >= 0;
                    index: spot.index;
                    data: r;
                    tap(i, id) => { PanelFeed.tap(i, id); }
                }
                for r[i] in PanelFeed.part-slots: Row {
                    property <SlotSpot> spot: PanelFeed.part-spots[i];
                    y: spot.main;
                    width: parent.width;
                    height: r.h;
                    visible: spot.index >= 0;
                    index: spot.index;
                    data: r;
                    tap(i, id) => { PanelFeed.tap(i, id); }
                }
            }
        }
    }

    export component LogTest inherits Window {
        width: 400px;
        height: 600px;
        ErrorLogPage { }
    }
}

#[path = "../slots.rs"]
#[allow(clippy::duplicate_mod, clippy::module_inception, dead_code)]
mod slots;

fn advance() {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(16));
}

// ─────────────────────────── 缓存面板 ───────────────────────────

const ITEM_H: f32 = 110.;
const ITEM_GAP: f32 = 2.;
const PART_H: f32 = 44.;

/// 每 5 行里一集带 4 个 P（同合集里多 P 的那一集）。
fn panel_row(id: usize) -> PanelRow {
    let part = !id.is_multiple_of(5);
    PanelRow {
        id: i32::try_from(id).expect("行号"),
        part,
        h: if part { PART_H } else { ITEM_H },
    }
}

/// 同 `download::panel::paint_rows`：行高加间距量给列表，返回各行的 `y`。
fn paint(list: &slots::SlotList<PanelRow>, n: usize) -> Vec<f32> {
    list.set_vec((0..n).map(panel_row).collect());
    let mut y = 0.;
    let mut ys = Vec::new();
    for i in 0..n {
        let row = panel_row(i);
        let size = row.h + if row.part { 0. } else { ITEM_GAP };
        list.sized(
            &SlotSize {
                index: i32::try_from(i).expect("行号"),
                size,
            },
            false,
        );
        ys.push(y);
        y += size;
    }
    ys
}

struct Panel {
    app: PanelTest,
    list: Rc<slots::SlotList<PanelRow>>,
    tapped: Rc<RefCell<Vec<(i32, i32)>>>,
}

fn panel() -> Panel {
    let app = PanelTest::new().expect("创建测试窗口");
    let weak = app.as_weak();
    let list = Rc::new(slots::SlotList::new(
        virtual_list::Config::measured(ITEM_H + ITEM_GAP, 300.),
        2,
        |r: &PanelRow| usize::from(r.part),
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<PanelFeed>().set_extent(extent);
            }
        },
    ));
    let ui = app.global::<PanelFeed>();
    ui.set_item_slots(list.rows(0));
    ui.set_item_spots(list.spots(0));
    ui.set_part_slots(list.rows(1));
    ui.set_part_spots(list.spots(1));
    let l = list.clone();
    ui.on_arrange(move |view, fresh| l.arrange(&view, fresh));
    let tapped = Rc::new(RefCell::new(Vec::new()));
    let out = tapped.clone();
    ui.on_tap(move |i, id| out.borrow_mut().push((i, id)));
    app.show().expect("显示测试窗口");
    advance();
    Panel { app, list, tapped }
}

impl Panel {
    fn scroll_to(&self, offset: f32) {
        self.app.set_scroll(-offset);
        advance();
    }

    fn shown(&self) -> Vec<(usize, f32)> {
        let mut out: Vec<(usize, f32)> = (0..2)
            .flat_map(|kind| self.list.spots(kind).iter().collect::<Vec<_>>())
            .filter_map(|s| Some((usize::try_from(s.index).ok()?, s.main)))
            .collect();
        out.sort_by_key(|s| s.0);
        out
    }

    fn instances(&self) -> usize {
        (0..2).map(|kind| self.list.rows(kind).row_count()).sum()
    }

    /// 摆的位置就是 Rust 算的 `y`；点每一行，收到的下标与行里的数据都是它。
    fn check(&self, ys: &[f32]) {
        let shown = self.shown();
        assert!(shown.windows(2).all(|w| w[0].0 + 1 == w[1].0), "{shown:?}");
        let top = self.app.get_scroll();
        let mut hits = 0;
        for (index, main) in &shown {
            assert!(
                (main - ys[*index]).abs() < 0.5,
                "{index}：{main} 对 {}",
                ys[*index]
            );
            let y = top + main + 4.;
            if !(0. ..600.).contains(&y) {
                continue;
            }
            self.tapped.borrow_mut().clear();
            super::click(self.app.window(), 10., y);
            let index = i32::try_from(*index).expect("行号");
            assert_eq!(*self.tapped.borrow(), [(index, index)], "点 y={y}");
            hits += 1;
        }
        assert!(hits > 0);
    }
}

#[test]
fn panel_instance_count_does_not_grow() {
    i_slint_backend_testing::init_no_event_loop();
    let count = |n: usize| {
        let p = panel();
        paint(&p.list, n);
        advance();
        for step in 0..20 {
            p.scroll_to(150. * step as f32);
        }
        p.instances()
    };
    let (few, many) = (count(20), count(500));
    assert!(few.abs_diff(many) <= 4, "{few} 对 {many}");
    assert!(many < 40, "{many}");
}

#[test]
fn panel_rows_sit_where_rust_put_them() {
    i_slint_backend_testing::init_no_event_loop();
    let p = panel();
    let ys = paint(&p.list, 300);
    advance();
    p.check(&ys);
    // 列表总长就是 Rust 算的内容高。
    let last = 299;
    let end = ys[last] + panel_row(last).h;
    let total = p.app.global::<PanelFeed>().get_extent().total;
    assert!((total - end).abs() < 0.5, "{total} 对 {end}");
    for step in 1..30 {
        p.scroll_to(230. * step as f32);
        p.check(&ys);
    }
    // 重开面板（刷新标记时整份重摆）：位置照旧。
    let ys = paint(&p.list, 300);
    p.scroll_to(1_000.);
    p.check(&ys);
}

// ─────────────────────────── 错误日志 ───────────────────────────

struct Log {
    app: LogTest,
    list: Rc<slots::SlotList<ErrorLogEntry>>,
}

fn entry(id: usize, expanded: bool) -> ErrorLogEntry {
    ErrorLogEntry {
        error: format!("错误 {id}：{}", "很长的说明".repeat(id % 7)).into(),
        time: "2026-12-15 12:00:00".into(),
        expanded,
        stack: ModelRc::new(VecModel::from(vec![
            ErrorLogLine {
                text: "at kilikili::main".into(),
                own: true,
            };
            if expanded { 6 } else { 0 }
        ])),
    }
}

fn log() -> Log {
    let app = LogTest::new().expect("创建测试窗口");
    let weak = app.as_weak();
    let list = Rc::new(slots::SlotList::new(
        virtual_list::Config {
            spacing: 12.,
            ..virtual_list::Config::measured(90., 400.)
        },
        1,
        |_| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<ErrorLogUi>().set_slot_extent(extent);
            }
        },
    ));
    let ui = app.global::<ErrorLogUi>();
    ui.set_entries(list.source());
    ui.set_slots(list.rows(0));
    ui.set_spots(list.spots(0));
    let l = list.clone();
    ui.on_arrange(move |view, fresh| l.arrange(&view, fresh));
    let l = list.clone();
    ui.on_sized(move |sized, fresh| l.sized(&sized, fresh));
    app.show().expect("显示测试窗口");
    advance();
    Log { app, list }
}

impl Log {
    fn settle(&self) {
        for _ in 0..4 {
            advance();
            // 读一次总长，让界面把挂着的 `changed` 跑完。
            let _ = self.app.global::<ErrorLogUi>().get_slot_extent();
        }
    }

    /// 摆出来的几张从上到下紧挨着（间距 12），不重叠也不留缝。
    fn check(&self) {
        let rows = self.list.rows(0);
        let spots = self.list.spots(0);
        let mut shown: Vec<(usize, f32, bool)> = (0..spots.row_count())
            .filter_map(|slot| {
                let spot = spots.row_data(slot)?;
                let row = rows.row_data(slot)?;
                Some((usize::try_from(spot.index).ok()?, spot.main, row.expanded))
            })
            .collect();
        shown.sort_by_key(|a| a.0);
        assert!(shown.len() > 1, "{shown:?}");
        assert!(shown.windows(2).all(|w| w[0].0 + 1 == w[1].0), "{shown:?}");
        assert!(shown.windows(2).all(|w| w[1].1 > w[0].1 + 12.), "{shown:?}");
    }
}

#[test]
fn log_instance_count_does_not_grow() {
    i_slint_backend_testing::init_no_event_loop();
    let count = |n: usize| {
        let log = log();
        log.list.set_vec((0..n).map(|i| entry(i, false)).collect());
        log.settle();
        log.check();
        log.list.rows(0).row_count()
    };
    let (few, many) = (count(20), count(500));
    assert!(few.abs_diff(many) <= 2, "{few} 对 {many}");
    assert!(many < 20, "{many}");
}

#[test]
fn expanded_entry_grows_in_place() {
    i_slint_backend_testing::init_no_event_loop();
    let log = log();
    log.list
        .set_vec((0..100).map(|i| entry(i, false)).collect());
    log.settle();
    let before = log.app.global::<ErrorLogUi>().get_slot_extent().total;
    // 同 `settings::logs::toggle`：展开第 1 张，换成带堆栈的那份数据。
    log.list.set_row_data(1, entry(1, true));
    log.settle();
    log.check();
    let after = log.app.global::<ErrorLogUi>().get_slot_extent().total;
    assert!(after > before + 50., "{before} → {after}");
    let rows = log.list.rows(0);
    let spots = log.list.spots(0);
    let expanded: Vec<i32> = (0..rows.row_count())
        .filter(|&slot| rows.row_data(slot).is_some_and(|r| r.expanded))
        .filter_map(|slot| spots.row_data(slot).map(|s| s.index))
        .collect();
    assert_eq!(expanded, [1], "展开状态串到别的槽位了");
}
