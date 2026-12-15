//! 评论列表的虚拟化（#935）：用真实的 `ReplyList`，验证只实例化可见区附近的几条、
//! 槽位换了数据之后点到的仍是眼前那一条。
#![allow(clippy::expect_used)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Model, ModelRc, VecModel};

slint::slint! {
    #[edition = "1.19"]
    import { ReplyList, ReplyFeed } from "../../ui/reply_list.slint";
    import { ReplyWrite } from "../../ui/reply_write.slint";
    import { MediaAnimation } from "../../ui/media_image.slint";
    import { FeedPhase } from "../../ui/feed_grid.slint";
    import { ScrollView } from "std-widgets.slint";
    export { ReplyFeed, ReplyRow, ReplyPicture } from "../../ui/reply_list.slint";
    export { ReplyTextEngine, ReplyTextLayout, ReplyTextSpan } from "../../ui/reply_text.slint";
    export { SlotExtent, SlotSize, SlotSpot, SlotView } from "../../ui/virtual_list.slint";
    export { ReplyWrite, FeedPhase }
    export component SlotsTest inherits Window {
        width: 400px;
        height: 600px;
        in property <bool> shown: true;
        in-out property <length> scroll <=> view.content-y;
        out property <length> content: view.content-height;
        view := ScrollView {
            width: 400px;
            height: 600px;
            content-height: col.preferred-height;
            col := VerticalLayout {
                width: 400px;
                alignment: start;
                // 列表上方的内容，与列表共用滚动。
                Rectangle { height: 200px; }
                ReplyList {
                    host: "test";
                    show-sort: false;
                    show-compose: false;
                    media-viewport: MediaAnimation.clip-area(root.shown, view.absolute-position.x, view.absolute-position.y, view.width, view.height);
                    moved(distance) => { view.content-y -= distance; }
                }
            }
        }
    }
}

// 把 `src/slots.rs` 再编一份挂在本模块下，让它的 `super::SlotSpot` 等指向上面的测试
// 窗口。重复加载是有意的，做法同 `qa/reply_text.rs`。
#[path = "../slots.rs"]
#[allow(clippy::duplicate_mod, clippy::module_inception, dead_code)]
mod slots;

const HEADER: f32 = 200.;

struct Page {
    app: SlotsTest,
    list: Rc<slots::SlotList<ReplyRow>>,
    replied: Rc<RefCell<Vec<(i32, i32)>>>,
    /// 界面报来的实测高度，按第几条记。
    heights: Rc<RefCell<HashMap<usize, f32>>>,
}

/// 正文高度由 `text` 的字数决定；每隔几条带一张图，图在 `if` 里，比条目晚一步建出来。
fn row(id: usize) -> ReplyRow {
    ReplyRow {
        name: format!("第 {id} 条").into(),
        message: ModelRc::new(VecModel::from(vec![ReplyTextSpan {
            text: "字".repeat(1 + id * 7 % 9).into(),
            ..Default::default()
        }])),
        pictures: if id % 4 == 1 {
            ModelRc::new(VecModel::from(vec![ReplyPicture {
                w: 300.,
                h: 200.,
                ..Default::default()
            }]))
        } else {
            ModelRc::default()
        },
        ..Default::default()
    }
}

fn advance() {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(16));
}

/// 先在测试里调一次 `init_no_event_loop`：一个线程只能初始化一次，而有的测试要开两页。
fn page(count: usize) -> Page {
    let app = SlotsTest::new().expect("创建测试窗口");
    let weak = app.as_weak();
    let list = Rc::new(slots::SlotList::new(
        virtual_list::Config::measured(150., 300.),
        1,
        |_: &ReplyRow| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<ReplyFeed>().set_slot_extent(extent);
            }
        },
    ));
    app.global::<ReplyTextEngine>()
        .on_layout(|spans, _, _, _, _, _, _, _| ReplyTextLayout {
            height: spans
                .iter()
                .map(|s| 20. * s.text.chars().count() as f32)
                .sum(),
            ..Default::default()
        });
    let ui = app.global::<ReplyFeed>();
    ui.set_items(list.source());
    ui.set_slots(list.rows(0));
    ui.set_spots(list.spots(0));
    ui.set_phase(FeedPhase::Ready);
    ui.set_host("test".into());
    let l = list.clone();
    ui.on_arrange(move |_, view, fresh| l.arrange(&view, fresh));
    let l = list.clone();
    let heights = Rc::new(RefCell::new(HashMap::new()));
    let seen = heights.clone();
    ui.on_sized(move |_, sized, fresh| {
        if let Ok(index) = usize::try_from(sized.index) {
            seen.borrow_mut().insert(index, sized.size);
        }
        l.sized(&sized, fresh);
    });
    let replied = Rc::new(RefCell::new(Vec::new()));
    let out = replied.clone();
    app.global::<ReplyWrite>()
        .on_reply_to(move |list, index| out.borrow_mut().push((list, index)));
    app.show().expect("显示测试窗口");
    advance();
    for id in 0..count {
        list.push(row(id));
    }
    advance();
    Page {
        app,
        list,
        replied,
        heights,
    }
}

impl Page {
    fn scroll_to(&self, offset: f32) {
        self.app.set_scroll(-offset);
        advance();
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

    /// 点可见区里每一条的「回复」，收到的行号必须就是那一条；并确认没有露白。
    fn check(&self) {
        let spots = self.spots();
        assert!(
            spots.windows(2).all(|w| w[0].0 + 1 == w[1].0),
            "中间缺了：{spots:?}"
        );
        let top = HEADER + self.app.get_scroll();
        let count = self.list.row_count();
        let (first, last) = (spots[0], spots[spots.len() - 1]);
        let heights = self.heights.borrow().clone();
        assert!(
            first.0 == 0 || top + first.1 <= 0.,
            "顶上露白：列表顶在 {top}，{spots:?}"
        );
        assert!(
            last.0 + 1 == count || top + last.1 + heights[&last.0] >= 600.,
            "底下露白：列表顶在 {top}，{spots:?}，高度 {heights:?}"
        );
        // 挨着摆，不重叠也不留缝。
        for pair in spots.windows(2) {
            let bottom = pair[0].1 + heights[&pair[0].0];
            assert!(
                (pair[1].1 - bottom).abs() < 0.5,
                "没挨着：{spots:?}，高度 {heights:?}"
            );
        }
        let mut clicked = 0;
        for pair in spots.windows(2) {
            // 操作行是每条的最后一行：底边留 8，行高 28；「回复」排在赞、踩后面。
            let y = top + pair[1].1 - 8. - 14.;
            if !(0. ..600.).contains(&y) {
                continue;
            }
            self.replied.borrow_mut().clear();
            super::click(self.app.window(), 150., y);
            let expected = i32::try_from(pair[0].0).expect("行号");
            assert_eq!(*self.replied.borrow(), [(0, expected)], "{spots:?}");
            clicked += 1;
        }
        assert!(clicked > 0);
    }
}

#[test]
fn instance_count_does_not_grow_with_the_list() {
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
fn recycled_slots_answer_for_the_comment_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    let page = page(300);
    page.check();
    for step in 1..30 {
        page.scroll_to(170. * step as f32);
        page.check();
    }
    // 跳到没去过的地方，再往回滚：上方的条目这时才量到高度。
    page.scroll_to(20_000.);
    page.check();
    for _ in 0..20 {
        page.scroll_to(-page.app.get_scroll() - 170.);
        page.check();
    }
    page.scroll_to(0.);
    page.check();
    assert_eq!(page.spots()[0], (0, 0.));
}

#[test]
fn rows_above_settle_without_moving_the_screen() {
    i_slint_backend_testing::init_no_event_loop();
    let page = page(300);
    page.scroll_to(20_000.);
    for _ in 0..30 {
        let top = HEADER + page.app.get_scroll();
        let (index, at) = *page
            .spots()
            .iter()
            .find(|s| top + s.1 >= 0.)
            .expect("可见区里有完整的一条");
        let before = top + at;
        page.scroll_to(-page.app.get_scroll() - 120.);
        let at = page
            .spots()
            .iter()
            .find(|s| s.0 == index)
            .expect("还摆着")
            .1;
        let after = HEADER + page.app.get_scroll() + at;
        assert!((after - before - 120.).abs() < 0.5, "{before} → {after}");
    }
}

#[test]
fn edits_reach_the_slots() {
    i_slint_backend_testing::init_no_event_loop();
    let page = page(60);
    page.scroll_to(900.);
    page.list.insert(0, row(1000));
    advance();
    page.check();
    page.list.remove(page.spots()[2].0);
    advance();
    page.check();

    // 改一条看着的：槽位里的数据跟着变，正文变长后下面的让开。
    let index = page.spots()[2].0;
    let mut changed = row(5);
    changed.like = "99".into();
    page.list.set_row_data(index, changed);
    advance();
    let slot = page
        .list
        .spots(0)
        .iter()
        .position(|s| s.index == i32::try_from(index).expect("行号"))
        .expect("还摆着");
    let shown = page.list.rows(0).row_data(slot).expect("槽位有数据");
    assert_eq!(shown.like, "99");

    page.list.clear();
    advance();
    assert_eq!(page.list.rows(0).row_count(), 0);
    assert!(page.app.get_content() < 600.);
}

#[test]
fn leaving_and_returning_keeps_depth_and_content_height() {
    i_slint_backend_testing::init_no_event_loop();
    let page = page(200);
    for step in 0..40 {
        page.scroll_to(150. * step as f32);
    }
    let (content, spots) = (page.app.get_content(), page.spots());
    // 页面藏起来，别的页面认走评论区，再回来（#782、#869）。
    page.app.set_shown(false);
    advance();
    assert_eq!(page.spots(), spots);
    let depth = page.app.get_scroll();
    page.app.global::<ReplyFeed>().set_host("other".into());
    advance();
    page.app.global::<ReplyFeed>().set_host("test".into());
    page.app.set_shown(true);
    advance();
    assert_eq!(page.app.get_content(), content);
    page.app.set_scroll(depth);
    advance();
    assert_eq!(page.spots(), spots);
    page.check();
}
