//! 表情面板的虚拟化（#938）：评论 / 私信 / 发布动态共用的 `EmotePanel` 与直播间的
//! `EmoteGrid`。验证只实例化可见区附近的几格、槽位换了数据之后点到的仍是眼前那一格、
//! 面板变宽变窄换列数后格子不重叠也不错位。
#![allow(clippy::expect_used)]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Model, ModelRc, VecModel};
use virtual_list::{Config, Sizing};

slint::slint! {
    #[edition = "1.19"]
    import { EmotePanel, ReplyWrite } from "../../ui/reply_write.slint";
    import { EmoteGrid, LiveSend } from "../../ui/live_send.slint";
    export { ReplyWrite, EmoteCell, EmotePack } from "../../ui/reply_write.slint";
    export { LiveSend, LiveEmoteCell, LiveEmotePack } from "../../ui/live_send.slint";
    export { FeedPhase } from "../../ui/feed_grid.slint";
    export { SlotExtent, SlotSize, SlotSpot, SlotView } from "../../ui/virtual_list.slint";

    export component EmoteTest inherits Window {
        width: 600px;
        height: 400px;
        in property <length> panel-width: 400px;
        in-out property <length> scroll <=> panel.scroll-y;
        panel := EmotePanel {
            x: 0px;
            y: 0px;
            width: root.panel-width;
            height: 400px;
            picked(pack, index) => {
                ReplyWrite.emote-pick(pack, index);
            }
        }
    }

    export component LiveEmoteTest inherits Window {
        width: 400px;
        height: 300px;
        in-out property <length> scroll <=> grid.scroll-y;
        grid := EmoteGrid {
            x: 0px;
            y: 0px;
            width: 400px;
            height: 300px;
        }
    }
}

// 把 `src/slots.rs` 再编一份挂在本模块下，做法同 `qa/slots.rs`。
#[path = "../slots.rs"]
#[allow(clippy::duplicate_mod, clippy::module_inception, dead_code)]
mod slots;

fn advance() {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(16));
}

fn settle() {
    for _ in 0..4 {
        advance();
    }
}

fn fixed(size: f32, gap: f32) -> Config {
    Config {
        sizing: Sizing::Fixed(size),
        lanes: 1,
        spacing: gap,
        cross_spacing: gap,
        overscan: 128.,
    }
}

/// 槽位里的数据就是它摆的那一条：`text` 记着第几格。
fn slots_hold_their_rows<T: Clone + 'static>(
    list: &slots::SlotList<T>,
    text: impl Fn(&T) -> String,
) {
    let rows = list.rows(0);
    for (slot, spot) in list.spots(0).iter().enumerate() {
        if spot.index >= 0 {
            let row = rows.row_data(slot).expect("槽位有数据");
            assert_eq!(text(&row), spot.index.to_string(), "第 {slot} 个槽位");
        }
    }
}

// ─────────────────────────── 评论的表情面板 ───────────────────────────

/// 一格 64（普通表情）、左边留 8；露出来的高度是面板 400 减去下面的组图标 44。
const CELL: f32 = 64.;
const GRID_VIEW: f32 = 356.;

struct Panel {
    app: EmoteTest,
    list: Rc<slots::SlotList<EmoteCell>>,
    picked: Rc<RefCell<Vec<(i32, i32)>>>,
}

fn panel(count: usize) -> Panel {
    let app = EmoteTest::new().expect("创建测试窗口");
    let weak = app.as_weak();
    let list = Rc::new(slots::SlotList::new(
        fixed(CELL, 0.),
        1,
        |_: &EmoteCell| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<ReplyWrite>().set_emote_extent(extent);
            }
        },
    ));
    let ui = app.global::<ReplyWrite>();
    ui.set_emote_slots(list.rows(0));
    ui.set_emote_spots(list.spots(0));
    let l = list.clone();
    ui.on_emote_arrange(move |view, fresh| l.arrange(&view, fresh));
    let picked = Rc::new(RefCell::new(Vec::new()));
    let out = picked.clone();
    ui.on_emote_pick(move |pack, index| out.borrow_mut().push((pack, index)));
    ui.set_emote_packs(ModelRc::new(VecModel::from(vec![EmotePack::default()])));
    ui.set_emote_pack(0);
    ui.set_emote_phase(FeedPhase::Ready);
    app.show().expect("显示测试窗口");
    advance();
    list.set_vec(
        (0..count)
            .map(|i| EmoteCell {
                text: i.to_string().into(),
                is_text: true,
                ..Default::default()
            })
            .collect(),
    );
    settle();
    Panel { app, list, picked }
}

impl Panel {
    fn cols(&self) -> usize {
        ((self.app.get_panel_width() - 16.) / CELL).floor().max(1.) as usize
    }

    fn scroll_to(&self, offset: f32) {
        self.app.set_scroll(-offset);
        settle();
    }

    /// 摆着的每一格都在它该在的行列上；点露全的那几格，收到的就是它。
    fn check(&self) {
        slots_hold_their_rows(&self.list, |c| c.text.to_string());
        let cols = self.cols();
        let scroll = self.app.get_scroll();
        let mut shown: Vec<usize> = Vec::new();
        let mut clicked = 0;
        for spot in self.list.spots(0).iter() {
            let Ok(index) = usize::try_from(spot.index) else {
                continue;
            };
            shown.push(index);
            let (row, col) = (index / cols, index % cols);
            assert!(
                (spot.main - row as f32 * CELL).abs() < 0.5,
                "{index}：{spot:?}"
            );
            assert!(
                (spot.cross - col as f32 * CELL).abs() < 0.5,
                "{index}：{spot:?}"
            );
            let y = 8. + spot.main + scroll + CELL / 2.;
            if !(0. ..GRID_VIEW).contains(&y) {
                continue;
            }
            self.picked.borrow_mut().clear();
            super::click(self.app.window(), 8. + spot.cross + CELL / 2., y);
            let at = i32::try_from(index).expect("下标");
            assert_eq!(*self.picked.borrow(), [(0, at)]);
            clicked += 1;
        }
        shown.sort_unstable();
        assert!(
            shown.windows(2).all(|w| w[0] + 1 == w[1]),
            "中间缺了：{shown:?}"
        );
        assert!(clicked > 0);
    }
}

#[test]
fn emote_panel_instances_do_not_grow_with_the_pack() {
    i_slint_backend_testing::init_no_event_loop();
    let count = |cells: usize| {
        let panel = panel(cells);
        let mut most = panel.list.rows(0).row_count();
        for step in 0..20 {
            panel.scroll_to(90. * step as f32);
            most = most.max(panel.list.rows(0).row_count());
        }
        most
    };
    let (few, some, many) = (count(20), count(200), count(500));
    // 20 格不到一屏，全摆出来；再多也只摆一屏加预留（约 10 行 × 6 列）。
    assert_eq!(few, 20);
    assert_eq!(some, many);
    assert!(many <= 72, "{many}");
}

#[test]
fn emote_panel_recycled_cells_answer_for_the_cell_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    let panel = panel(400);
    panel.check();
    for step in 1..20 {
        panel.scroll_to(150. * step as f32);
        panel.check();
    }
    // 换成另一组（Rust 换组时整组 `set_vec`）：旧槽位接着用，点到的是新的那一格。
    panel.list.set_vec(
        (0..90)
            .map(|i| EmoteCell {
                text: i.to_string().into(),
                is_text: true,
                ..Default::default()
            })
            .collect(),
    );
    panel.scroll_to(0.);
    panel.check();
}

#[test]
fn emote_panel_reflows_when_the_width_changes() {
    i_slint_backend_testing::init_no_event_loop();
    let panel = panel(400);
    panel.scroll_to(1200.);
    panel.check();
    // 400 宽 6 列（(400 - 16) / 64），272 宽 4 列，再回来。
    for width in [272., 400., 336.] {
        panel.app.set_panel_width(width);
        settle();
        panel.check();
    }
}

// ─────────────────────────── 直播间的表情面板 ───────────────────────────

/// 直播表情格：每格不超过 60 宽、行高 56，间距 8，四周留 12；露出的高度是面板 300
/// 减去下面的组图标 41。
const LIVE_CELL_W: f32 = 60.;
const LIVE_CELL_H: f32 = 56.;
const LIVE_VIEW: f32 = 259.;

#[test]
fn live_emote_grid_recycles_and_stays_small() {
    i_slint_backend_testing::init_no_event_loop();
    let app = LiveEmoteTest::new().expect("创建测试窗口");
    let weak = app.as_weak();
    let list = Rc::new(slots::SlotList::new(
        fixed(40., 8.),
        1,
        |_: &LiveEmoteCell| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<LiveSend>().set_emote_extent(extent);
            }
        },
    ));
    let ui = app.global::<LiveSend>();
    ui.set_emote_slots(list.rows(0));
    ui.set_emote_spots(list.spots(0));
    let l = list.clone();
    ui.on_emote_arrange(move |view, fresh| l.arrange(&view, fresh));
    let picked = Rc::new(RefCell::new(Vec::new()));
    let out = picked.clone();
    ui.on_emote_pick(move |pack, index| out.borrow_mut().push((pack, index)));
    ui.set_packs(ModelRc::new(VecModel::from(vec![LiveEmotePack {
        cell_w: LIVE_CELL_W,
        cell_h: LIVE_CELL_H,
        img_w: 40.,
        img_h: 40.,
        ..Default::default()
    }])));
    ui.set_pack(0);
    ui.set_emote_phase(1);
    app.show().expect("显示测试窗口");
    advance();
    list.set_vec(
        (0..500)
            .map(|i| LiveEmoteCell {
                url: i.to_string().into(),
                ..Default::default()
            })
            .collect(),
    );
    settle();
    // 列数：内宽 376，每格不超过 60、间距 8 的最少列数是 6，列宽 (376 - 40) / 6 = 56。
    let (cols, col_w) = (6usize, 56f32);
    let mut most = 0;
    for step in 0..25 {
        app.set_scroll(-(130. * step as f32));
        settle();
        most = most.max(list.rows(0).row_count());
        slots_hold_their_rows(&list, |c| c.url.to_string());
        let scroll = app.get_scroll();
        let mut clicked = 0;
        for spot in list.spots(0).iter() {
            let Ok(index) = usize::try_from(spot.index) else {
                continue;
            };
            let (row, col) = (index / cols, index % cols);
            assert!((spot.main - row as f32 * (LIVE_CELL_H + 8.)).abs() < 0.5);
            assert!((spot.cross - col as f32 * (col_w + 8.)).abs() < 0.5);
            assert!((spot.cross_size - col_w).abs() < 0.5);
            let y = 12. + spot.main + scroll + LIVE_CELL_H / 2.;
            if !(0. ..LIVE_VIEW).contains(&y) {
                continue;
            }
            picked.borrow_mut().clear();
            super::click(app.window(), 12. + spot.cross + col_w / 2., y);
            let at = i32::try_from(index).expect("下标");
            assert_eq!(*picked.borrow(), [(0, at)]);
            clicked += 1;
        }
        assert!(clicked > 0);
    }
    // 500 格只摆一屏加预留：约 (259 + 2 × 100) / 64 ≈ 8 行 × 6 列。
    assert!(most <= 66, "{most}");
}
