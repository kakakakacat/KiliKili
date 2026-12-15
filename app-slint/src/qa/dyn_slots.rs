//! 动态流的虚拟化（#938）：用真实的 `DynItemSlots`，验证四个池加起来只实例化可见区
//! 附近的几张、槽位换了数据之后点到的仍是眼前那一张。
#![allow(clippy::expect_used)]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Model, ModelRc, VecModel};

slint::slint! {
    #[edition = "1.19"]
    import { DynItemSlots, DynFeed } from "../../ui/dyn_page.slint";
    import { MediaAnimation } from "../../ui/media_image.slint";
    import { ScrollView } from "std-widgets.slint";
    export { DynFeed, DynRow, DynPost, DynSlotSet } from "../../ui/dyn_page.slint";
    export { ReplyPicture } from "../../ui/reply_list.slint";
    export { ReplyTextEngine, ReplyTextLayout, ReplyTextSpan } from "../../ui/reply_text.slint";
    export { SlotExtent, SlotSize, SlotSpot, SlotView } from "../../ui/virtual_list.slint";
    export component DynSlotsTest inherits Window {
        width: 400px;
        height: 600px;
        in-out property <length> scroll <=> view.content-y;
        view := ScrollView {
            width: 400px;
            height: 600px;
            content-height: col.preferred-height;
            col := VerticalLayout {
                width: 400px;
                alignment: start;
                // 列表上方的内容（话题页的头图、空间页的资料卡），与列表共用滚动。
                Rectangle { height: 200px; }
                DynItemSlots {
                    viewport: MediaAnimation.clip-area(true, view.absolute-position.x, view.absolute-position.y, view.width, view.height);
                    tab: 0;
                    gap: 10px;
                    glass: true;
                    moved(distance) => { view.content-y -= distance; }
                }
            }
        }
    }
}

// 同 `qa/slots.rs`：把 `src/slots.rs` 再编一份挂在本模块下。
#[path = "../slots.rs"]
#[allow(clippy::duplicate_mod, clippy::module_inception, dead_code)]
mod slots;

const HEADER: f32 = 200.;

/// 同 `dyn_feed::kind_of`（那份认的是主窗口的 `DynRow`，这里是测试窗口的）。
fn kind_of(row: &DynRow) -> usize {
    if row.has_orig {
        0
    } else if row.main.video {
        1
    } else if row.main.pictures.row_count() > 0 {
        2
    } else {
        3
    }
}

/// 四种卡轮着来，正文长短不一。
fn row(id: usize) -> DynRow {
    let text = ModelRc::new(VecModel::from(vec![ReplyTextSpan {
        text: "字".repeat(1 + id * 7 % 9).into(),
        ..Default::default()
    }]));
    let mut main = DynPost {
        name: format!("第 {id} 条").into(),
        has_text: true,
        text,
        ..Default::default()
    };
    let mut item = DynRow::default();
    match id % 4 {
        0 => {
            item.has_orig = true;
            item.orig = main.clone();
        }
        1 => main.video = true,
        2 => {
            main.pictures = ModelRc::new(VecModel::from(vec![ReplyPicture {
                w: 300.,
                h: 200.,
                ..Default::default()
            }]));
        }
        _ => {}
    }
    item.main = main;
    item
}

fn advance() {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(16));
}

struct Page {
    app: DynSlotsTest,
    list: Rc<slots::SlotList<DynRow>>,
    opened: Rc<RefCell<Vec<i32>>>,
}

fn page(count: usize) -> Page {
    let app = DynSlotsTest::new().expect("创建测试窗口");
    let extents = Rc::new(VecModel::from(vec![SlotExtent::default()]));
    let publish = extents.clone();
    let list = Rc::new(slots::SlotList::new(
        virtual_list::Config::measured(260., 600.),
        4,
        kind_of,
        move |extent| publish.set_row_data(0, extent),
    ));
    app.global::<ReplyTextEngine>()
        .on_layout(|spans, _, _, _, _, _, _, _| ReplyTextLayout {
            height: spans
                .iter()
                .map(|s| 20. * s.text.chars().count() as f32)
                .sum(),
            ..Default::default()
        });
    let ui = app.global::<DynFeed>();
    ui.set_slot_extents(extents.into());
    ui.set_slot_sets(
        Rc::new(VecModel::from(vec![DynSlotSet {
            forward_rows: list.rows(0),
            forward_spots: list.spots(0),
            video_rows: list.rows(1),
            video_spots: list.spots(1),
            picture_rows: list.rows(2),
            picture_spots: list.spots(2),
            text_rows: list.rows(3),
            text_spots: list.spots(3),
        }]))
        .into(),
    );
    let l = list.clone();
    ui.on_arrange(move |_, view, fresh| l.arrange(&view, fresh));
    let l = list.clone();
    ui.on_sized(move |_, sized, fresh| l.sized(&sized, fresh));
    let opened = Rc::new(RefCell::new(Vec::new()));
    let out = opened.clone();
    ui.on_open(move |_, index, _| out.borrow_mut().push(index));
    app.show().expect("显示测试窗口");
    advance();
    list.extend((0..count).map(row));
    advance();
    Page { app, list, opened }
}

impl Page {
    fn scroll_to(&self, offset: f32) {
        self.app.set_scroll(-offset);
        advance();
    }

    /// 四个池里眼下摆着的（第几条，列表里的位置），从上到下。
    fn spots(&self) -> Vec<(usize, f32)> {
        let mut out: Vec<(usize, f32)> = (0..4)
            .flat_map(|kind| self.list.spots(kind).iter().collect::<Vec<_>>())
            .filter_map(|s| Some((usize::try_from(s.index).ok()?, s.main)))
            .collect();
        out.sort_by_key(|s| s.0);
        out
    }

    fn instances(&self) -> usize {
        (0..4).map(|kind| self.list.rows(kind).row_count()).sum()
    }

    /// 点可见区里每一张卡的顶部，收到的行号必须就是那一张；中间不能缺条。
    fn check(&self) {
        let spots = self.spots();
        assert!(
            spots.windows(2).all(|w| w[0].0 + 1 == w[1].0),
            "中间缺了：{spots:?}"
        );
        let top = HEADER + self.app.get_scroll();
        let mut clicked = 0;
        for (k, (index, at)) in spots.iter().enumerate() {
            // 点卡片露出来那一截的最上沿、贴左边 4：卡片内容都缩进了 12，这里只有
            // 卡片自己的点按区。卡片比可见区还高时顶边可能在可见区外，所以不点顶边。
            let y = (top + at).max(0.) + 4.;
            // 下一张的起点减去缝 10 是这张的底边。
            let bottom = spots.get(k + 1).map_or(600., |next| top + next.1 - 10.);
            if y >= 600. || y + 2. >= bottom {
                continue;
            }
            self.opened.borrow_mut().clear();
            super::click(self.app.window(), 4., y);
            let expected = i32::try_from(*index).expect("行号");
            let opened = self.opened.borrow().clone();
            assert_eq!(opened, [expected], "点 y={y}，列表顶在 {top}，{spots:?}");
            clicked += 1;
        }
        assert!(clicked > 0);
    }
}

#[test]
fn instance_count_does_not_grow_with_the_feed() {
    i_slint_backend_testing::init_no_event_loop();
    let count = |rows: usize| {
        let page = page(rows);
        for step in 0..20 {
            page.scroll_to(150. * step as f32);
        }
        page.instances()
    };
    let (few, many) = (count(20), count(500));
    // 四个池各自按需长，两边允许差几个。
    assert!(few.abs_diff(many) <= 4, "{few} 对 {many}");
    assert!(many < 30, "{many}");
}

#[test]
fn recycled_cards_answer_for_the_card_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    let page = page(300);
    page.check();
    for step in 1..30 {
        page.scroll_to(230. * step as f32);
        page.check();
    }
    page.scroll_to(0.);
    page.check();
    assert_eq!(page.spots()[0], (0, 0.));
}

#[test]
fn refresh_replaces_every_card() {
    i_slint_backend_testing::init_no_event_loop();
    let page = page(100);
    page.scroll_to(3_000.);
    page.list.set_vec((1000..1010).map(row).collect());
    page.scroll_to(0.);
    let names: Vec<String> = (0..4)
        .flat_map(|kind| {
            let rows = page.list.rows(kind);
            let spots = page.list.spots(kind);
            (0..rows.row_count())
                .filter(|&i| spots.row_data(i).is_some_and(|s| s.index >= 0))
                .filter_map(|i| rows.row_data(i))
                .map(|r| r.main.name.to_string())
                .collect::<Vec<_>>()
        })
        .collect();
    assert!(!names.is_empty());
    assert!(names.iter().all(|n| n.starts_with("第 10")), "{names:?}");
    page.check();
}
