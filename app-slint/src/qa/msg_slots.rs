//! 消息中心（回复我的 / @我、收到的赞、点赞详情、系统通知）、我的评论、番剧点评的
//! 虚拟化（#938）：用各页真实的槽位组件，验证只实例化可见区附近的几条、槽位换了
//! 数据之后点到的仍是眼前那一条。
#![allow(clippy::expect_used)]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model, ModelRc, VecModel};
use virtual_list::{Config, Sizing};

slint::slint! {
    #[edition = "1.19"]
    import { FeedSlots, MsgFeed } from "../../ui/msg_feed_page.slint";
    import { LikeSlots, LikeUserSlots, SysMsgSlots, MsgLike } from "../../ui/msg_like_page.slint";
    import { MyReplySlots, MyReply } from "../../ui/my_reply.slint";
    import { ReviewSlots, PgcReview } from "../../ui/pgc_review.slint";
    import { MediaAnimation } from "../../ui/media_image.slint";
    import { ScrollView } from "std-widgets.slint";
    export { MsgFeed, MsgFeedRow } from "../../ui/msg_feed_page.slint";
    export { MsgLike, LikeRow, LikeUserRow, SysMsgRow } from "../../ui/msg_like_page.slint";
    export { MyReply, MyReplyRow } from "../../ui/my_reply.slint";
    export { PgcReview, PgcReviewRow } from "../../ui/pgc_review.slint";
    export { ReplyPicture } from "../../ui/reply_list.slint";
    export { ReplyTextEngine, ReplyTextLayout, ReplyTextSpan } from "../../ui/reply_text.slint";
    export { SlotExtent, SlotSize, SlotSpot, SlotView } from "../../ui/virtual_list.slint";

    // 六个列表叠在同一个滚动区里，每个测试只给其中一个数据，其余总高为 0。
    export component MsgSlotsTest inherits Window {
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
                // 列表上方的内容，与列表共用滚动。
                Rectangle { height: 200px; }
                FeedSlots {
                    list: 0;
                    slots: MsgFeed.reply-slots;
                    spots: MsgFeed.reply-spots;
                    extent: MsgFeed.reply-slot-extent;
                    viewport: MediaAnimation.clip-area(true, view.absolute-position.x, view.absolute-position.y, view.width, view.height);
                    moved(distance) => { view.content-y -= distance; }
                }
                LikeSlots {
                    viewport: MediaAnimation.clip-area(true, view.absolute-position.x, view.absolute-position.y, view.width, view.height);
                    moved(distance) => { view.content-y -= distance; }
                }
                LikeUserSlots {
                    viewport: MediaAnimation.clip-area(true, view.absolute-position.x, view.absolute-position.y, view.width, view.height);
                    moved(distance) => { view.content-y -= distance; }
                }
                SysMsgSlots {
                    gap: 10px;
                    viewport: MediaAnimation.clip-area(true, view.absolute-position.x, view.absolute-position.y, view.width, view.height);
                    moved(distance) => { view.content-y -= distance; }
                }
                MyReplySlots {
                    viewport: MediaAnimation.clip-area(true, view.absolute-position.x, view.absolute-position.y, view.width, view.height);
                    moved(distance) => { view.content-y -= distance; }
                }
                ReviewSlots {
                    viewport: MediaAnimation.clip-area(true, view.absolute-position.x, view.absolute-position.y, view.width, view.height);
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
const ESTIMATE: f32 = 120.;
const OVERSCAN: f32 = 300.;

fn advance() {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(16));
}

fn spans(text: &str) -> ModelRc<ReplyTextSpan> {
    ModelRc::new(VecModel::from(vec![ReplyTextSpan {
        text: text.into(),
        ..Default::default()
    }]))
}

/// 长短不一的正文：`ReplyText` 的排版由下面的假引擎按字数给高度。
fn body(id: usize) -> String {
    "字".repeat(1 + id * 7 % 9)
}

/// 一个列表的测试页：哪一种行、怎么点、点了报回来的是第几条。
struct Page<T: Clone + 'static> {
    app: MsgSlotsTest,
    list: Rc<slots::SlotList<T>>,
    hits: Rc<RefCell<Vec<i32>>>,
    /// 点在条目里的哪一横坐标、用哪个键（系统通知只认右键 / 长按）。
    x: f32,
    button: PointerEventButton,
}

fn window() -> (MsgSlotsTest, Rc<RefCell<Vec<i32>>>) {
    let app = MsgSlotsTest::new().expect("创建测试窗口");
    app.global::<ReplyTextEngine>()
        .on_layout(|spans, _, _, _, _, _, _, _| ReplyTextLayout {
            height: spans
                .iter()
                .map(|s| 20. * s.text.chars().count() as f32)
                .sum(),
            ..Default::default()
        });
    (app, Rc::new(RefCell::new(Vec::new())))
}

impl<T: Clone + 'static> Page<T> {
    fn fill(self, rows: impl Iterator<Item = T>) -> Self {
        self.app.show().expect("显示测试窗口");
        advance();
        self.list.extend(rows);
        advance();
        self
    }

    fn scroll_to(&self, offset: f32) {
        self.app.set_scroll(-offset);
        advance();
    }

    fn instances(&self) -> usize {
        self.list.rows(0).row_count()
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

    /// 点可见区里每一条的顶边往下一点，收到的行号必须就是那一条；中间不能缺条。
    fn check(&self) {
        let spots = self.spots();
        assert!(!spots.is_empty(), "一条都没摆出来");
        assert!(
            spots.windows(2).all(|w| w[0].0 + 1 == w[1].0),
            "中间缺了：{spots:?}"
        );
        let top = HEADER + self.app.get_scroll();
        let mut clicked = 0;
        for (index, at) in &spots {
            // 各条目顶边都留了内边距，顶边往下 4 只有条目自己的点按区。
            let y = top + at + 4.;
            if !(0. ..600.).contains(&y) {
                continue;
            }
            self.hits.borrow_mut().clear();
            let position = LogicalPosition::new(self.x, y);
            let window = self.app.window();
            let button = self.button;
            window.dispatch_event(WindowEvent::PointerPressed { position, button });
            window.dispatch_event(WindowEvent::PointerReleased { position, button });
            let expected = i32::try_from(*index).expect("行号");
            let hits = self.hits.borrow().clone();
            assert_eq!(hits, [expected], "点 y={y}，列表顶在 {top}，{spots:?}");
            clicked += 1;
        }
        assert!(clicked > 0);
    }
}

fn slot_list<T: Clone + 'static>(
    config: Config,
    publish: impl Fn(SlotExtent) + 'static,
) -> Rc<slots::SlotList<T>> {
    Rc::new(slots::SlotList::new(config, 1, |_| 0, publish))
}

fn feed_page(count: usize) -> Page<MsgFeedRow> {
    let (app, hits) = window();
    let weak = app.as_weak();
    let list = slot_list(Config::measured(ESTIMATE, OVERSCAN), move |extent| {
        if let Some(app) = weak.upgrade() {
            app.global::<MsgFeed>().set_reply_slot_extent(extent);
        }
    });
    let ui = app.global::<MsgFeed>();
    ui.set_reply_items(list.source());
    ui.set_reply_slots(list.rows(0));
    ui.set_reply_spots(list.spots(0));
    let l = list.clone();
    ui.on_arrange(move |_, view, fresh| l.arrange(&view, fresh));
    let l = list.clone();
    ui.on_sized(move |_, sized, fresh| l.sized(&sized, fresh));
    let out = hits.clone();
    ui.on_clicked(move |_, index| out.borrow_mut().push(index));
    Page {
        app,
        list,
        hits,
        x: 200.,
        button: PointerEventButton::Left,
    }
    .fill((0..count).map(|id| MsgFeedRow {
        title: spans(&format!("第 {id} 条")),
        content: spans(&body(id)),
        has_content: true,
        target: if id % 3 == 0 {
            "被回复的那条".into()
        } else {
            "".into()
        },
        time: "今天".into(),
        ..Default::default()
    }))
}

fn like_page(count: usize) -> Page<LikeRow> {
    let (app, hits) = window();
    let weak = app.as_weak();
    let list = slot_list(Config::measured(ESTIMATE, OVERSCAN), move |extent| {
        if let Some(app) = weak.upgrade() {
            app.global::<MsgLike>().set_slot_extent(extent);
        }
    });
    let ui = app.global::<MsgLike>();
    ui.set_items(list.source());
    ui.set_slots(list.rows(0));
    ui.set_spots(list.spots(0));
    // 三个列表共用一个全局，只理自己那一列（其余两列空着，也会来报）。
    let l = list.clone();
    ui.on_arrange(move |k, view, fresh| if k == 0 { l.arrange(&view, fresh) } else { 0. });
    let l = list.clone();
    ui.on_sized(move |k, sized, fresh| {
        if k == 0 {
            l.sized(&sized, fresh);
        }
    });
    let out = hits.clone();
    ui.on_clicked(move |_, index| out.borrow_mut().push(index));
    Page {
        app,
        list,
        hits,
        x: 200.,
        button: PointerEventButton::Left,
    }
    .fill((0..count).map(|id| LikeRow {
        title: spans(&format!("第 {id} 条")),
        face_count: 1 + i32::try_from(id % 4).expect("头像数"),
        subtitle: body(id).into(),
        time: "今天".into(),
        ..Default::default()
    }))
}

fn like_user_page(count: usize) -> Page<LikeUserRow> {
    let (app, hits) = window();
    let weak = app.as_weak();
    let list = slot_list(
        Config {
            sizing: Sizing::Fixed(69.),
            ..Config::measured(69., OVERSCAN)
        },
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<MsgLike>().set_detail_slot_extent(extent);
            }
        },
    );
    let ui = app.global::<MsgLike>();
    ui.set_detail_items(list.source());
    ui.set_detail_slots(list.rows(0));
    ui.set_detail_spots(list.spots(0));
    let l = list.clone();
    ui.on_arrange(move |k, view, fresh| if k == 1 { l.arrange(&view, fresh) } else { 0. });
    let out = hits.clone();
    ui.on_face_clicked(move |_, index| out.borrow_mut().push(index));
    Page {
        app,
        list,
        hits,
        x: 200.,
        button: PointerEventButton::Left,
    }
    .fill((0..count).map(|id| LikeUserRow {
        name: format!("第 {id} 位").into(),
        time: "今天".into(),
        ..Default::default()
    }))
}

fn sys_page(count: usize) -> Page<SysMsgRow> {
    let (app, hits) = window();
    let weak = app.as_weak();
    let list = slot_list(Config::measured(ESTIMATE, OVERSCAN), move |extent| {
        if let Some(app) = weak.upgrade() {
            app.global::<MsgLike>().set_sys_slot_extent(extent);
        }
    });
    let ui = app.global::<MsgLike>();
    ui.set_sys_items(list.source());
    ui.set_sys_slots(list.rows(0));
    ui.set_sys_spots(list.spots(0));
    let l = list.clone();
    ui.on_arrange(move |k, view, fresh| if k == 2 { l.arrange(&view, fresh) } else { 0. });
    let l = list.clone();
    ui.on_sized(move |k, sized, fresh| {
        if k == 2 {
            l.sized(&sized, fresh);
        }
    });
    let out = hits.clone();
    ui.on_long_pressed(move |_, index| out.borrow_mut().push(index));
    Page {
        app,
        list,
        hits,
        x: 200.,
        // 系统通知点了不做事，长按 / 右键出删除。
        button: PointerEventButton::Right,
    }
    .fill((0..count).map(|id| SysMsgRow {
        title: format!("第 {id} 条").into(),
        content: spans(&body(id)),
        time: "今天".into(),
        ..Default::default()
    }))
}

fn my_reply_page(count: usize) -> Page<MyReplyRow> {
    let (app, hits) = window();
    let weak = app.as_weak();
    let list = slot_list(Config::measured(ESTIMATE, OVERSCAN), move |extent| {
        if let Some(app) = weak.upgrade() {
            app.global::<MyReply>().set_slot_extent(extent);
        }
    });
    let ui = app.global::<MyReply>();
    ui.set_items(list.source());
    ui.set_slots(list.rows(0));
    ui.set_spots(list.spots(0));
    let l = list.clone();
    ui.on_arrange(move |view, fresh| l.arrange(&view, fresh));
    let l = list.clone();
    ui.on_sized(move |sized, fresh| l.sized(&sized, fresh));
    let out = hits.clone();
    ui.on_open_item(move |index| out.borrow_mut().push(index));
    Page {
        app,
        list,
        hits,
        x: 200.,
        button: PointerEventButton::Left,
    }
    .fill((0..count).map(|id| MyReplyRow {
        name: format!("第 {id} 条").into(),
        message: spans(&body(id)),
        // 每隔几条带一张图，图在 `if` 里，比条目晚一步建出来。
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
    }))
}

fn review_page(count: usize) -> Page<PgcReviewRow> {
    let (app, hits) = window();
    let weak = app.as_weak();
    let list = slot_list(Config::measured(ESTIMATE, OVERSCAN), move |extent| {
        if let Some(app) = weak.upgrade() {
            app.global::<PgcReview>().set_slot_extent(extent);
        }
    });
    let ui = app.global::<PgcReview>();
    ui.set_rows(list.source());
    ui.set_slots(list.rows(0));
    ui.set_spots(list.spots(0));
    let l = list.clone();
    ui.on_arrange(move |view, fresh| l.arrange(&view, fresh));
    let l = list.clone();
    ui.on_sized(move |sized, fresh| l.sized(&sized, fresh));
    let out = hits.clone();
    ui.on_open(move |index| out.borrow_mut().push(index));
    Page {
        app,
        list,
        hits,
        x: 300.,
        button: PointerEventButton::Left,
    }
    .fill((0..count).map(|id| PgcReviewRow {
        name: format!("第 {id} 条").into(),
        title: if id % 3 == 0 {
            "长评标题".into()
        } else {
            "".into()
        },
        content: "正文".repeat(1 + id * 7 % 30).into(),
        stars: 4,
        ..Default::default()
    }))
}

/// 20 条与 500 条各翻 20 步，实例数基本相同且不多。
fn assert_bounded<T: Clone + 'static>(make: fn(usize) -> Page<T>, step: f32) {
    let count = |rows: usize| {
        let page = make(rows);
        for k in 0..20 {
            page.scroll_to(step * k as f32);
        }
        page.instances()
    };
    let (few, many) = (count(20), count(500));
    assert!(few.abs_diff(many) <= 2, "{few} 对 {many}");
    assert!(many < 30, "{many}");
}

/// 往下翻、跳远处、再往回翻，每一步都点一遍眼前的每一条。
fn assert_recycled<T: Clone + 'static>(make: fn(usize) -> Page<T>, step: f32) {
    let page = make(300);
    page.check();
    for k in 1..30 {
        page.scroll_to(step * k as f32);
        page.check();
    }
    // 跳到没去过的地方，再往回滚：上方的条目这时才量到高度。
    page.scroll_to(20_000.);
    page.check();
    for _ in 0..15 {
        page.scroll_to(-page.app.get_scroll() - step);
        page.check();
    }
    page.scroll_to(0.);
    page.check();
    assert_eq!(page.spots()[0], (0, 0.));
}

#[test]
fn msg_feed_instances_do_not_grow() {
    i_slint_backend_testing::init_no_event_loop();
    assert_bounded(feed_page, 150.);
}

#[test]
fn msg_feed_recycled_rows_answer_for_the_row_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    assert_recycled(feed_page, 170.);
}

#[test]
fn like_instances_do_not_grow() {
    i_slint_backend_testing::init_no_event_loop();
    assert_bounded(like_page, 150.);
}

#[test]
fn like_recycled_rows_answer_for_the_row_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    assert_recycled(like_page, 170.);
}

#[test]
fn like_user_instances_do_not_grow() {
    i_slint_backend_testing::init_no_event_loop();
    assert_bounded(like_user_page, 150.);
}

#[test]
fn like_user_recycled_rows_answer_for_the_row_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    assert_recycled(like_user_page, 170.);
}

#[test]
fn sys_msg_instances_do_not_grow() {
    i_slint_backend_testing::init_no_event_loop();
    assert_bounded(sys_page, 150.);
}

#[test]
fn sys_msg_recycled_rows_answer_for_the_row_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    assert_recycled(sys_page, 170.);
}

#[test]
fn my_reply_instances_do_not_grow() {
    i_slint_backend_testing::init_no_event_loop();
    assert_bounded(my_reply_page, 150.);
}

#[test]
fn my_reply_recycled_rows_answer_for_the_row_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    assert_recycled(my_reply_page, 170.);
}

#[test]
fn pgc_review_instances_do_not_grow() {
    i_slint_backend_testing::init_no_event_loop();
    assert_bounded(review_page, 150.);
}

#[test]
fn pgc_review_recycled_rows_answer_for_the_row_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    assert_recycled(review_page, 170.);
}
