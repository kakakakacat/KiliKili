//! #938 收尾的几处列表：动态详情的转发 / 赞、发动态选话题的搜索结果、离线播放列表、
//! 直播首页「我的关注」横条。用各页真实的槽位组件，验证 20 条与 500 条实例数基本相同、
//! 槽位换了数据之后点到的仍是眼前那一条。
#![allow(clippy::expect_used)]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model, ModelRc, VecModel};
use virtual_list::{Config, Sizing};

slint::slint! {
    #[edition = "1.19"]
    import { RepostSlots, LikeSlots, DynDetail } from "../../ui/dyn_detail.slint";
    import { TopicSlots, DynPubExtra } from "../../ui/dyn_pub_extra.slint";
    import { OfflineList, DetailFeed } from "../../ui/detail_page.slint";
    import { LiveFollowHeader, LiveFeed } from "../../ui/live_page.slint";
    import { MediaAnimation } from "../../ui/media_image.slint";
    import { ScrollView } from "std-widgets.slint";
    export { DynDetail, DynRepostRow, DynUserRow } from "../../ui/dyn_detail.slint";
    export { DynPubExtra, DynTopicRow } from "../../ui/dyn_pub_extra.slint";
    export { DetailFeed, OfflineRow } from "../../ui/detail_page.slint";
    export { LiveFeed, LiveFollowUp } from "../../ui/live_page.slint";
    export { ReplyPicture } from "../../ui/reply_list.slint";
    export { ReplyTextEngine, ReplyTextLayout, ReplyTextSpan } from "../../ui/reply_text.slint";
    export { SlotExtent, SlotSize, SlotSpot, SlotView } from "../../ui/virtual_list.slint";

    // 四个竖向列表叠在同一个滚动区里，每个测试只给其中一个数据，其余总高为 0
    // （离线列表自带上下留白，放在最后）。横条在滚动区下面。
    export component LeftoverTest inherits Window {
        width: 400px;
        height: 800px;
        in-out property <length> scroll <=> view.content-y;
        in-out property <length> follow-scroll <=> follow.strip-scroll;
        view := ScrollView {
            x: 0px;
            y: 0px;
            width: 400px;
            height: 600px;
            content-height: col.preferred-height;
            col := VerticalLayout {
                width: 400px;
                alignment: start;
                // 列表上方的内容（动态卡片、标签），与列表共用滚动。
                Rectangle { height: 200px; }
                RepostSlots {
                    viewport: MediaAnimation.clip-area(true, view.absolute-position.x, view.absolute-position.y, view.width, view.height);
                    moved(distance) => { view.content-y -= distance; }
                }
                LikeSlots {
                    viewport: MediaAnimation.clip-area(true, view.absolute-position.x, view.absolute-position.y, view.width, view.height);
                    moved(distance) => { view.content-y -= distance; }
                }
                TopicSlots {
                    viewport: MediaAnimation.clip-area(true, view.absolute-position.x, view.absolute-position.y, view.width, view.height);
                    moved(distance) => { view.content-y -= distance; }
                }
                OfflineList {
                    viewport: MediaAnimation.clip-area(true, view.absolute-position.x, view.absolute-position.y, view.width, view.height);
                    moved(distance) => { view.content-y -= distance; }
                }
            }
        }
        follow := LiveFollowHeader {
            x: 0px;
            y: 620px;
            width: 400px;
            height: self.needed;
        }
    }
}

// 同 `qa/slots.rs`：把 `src/slots.rs` 再编一份挂在本模块下。
#[path = "../slots.rs"]
#[allow(clippy::duplicate_mod, clippy::module_inception, dead_code)]
mod slots;

const HEADER: f32 = 200.;
const VIEW: f32 = 600.;
const ESTIMATE: f32 = 90.;
const OVERSCAN: f32 = 300.;
/// 离线列表的上留白（`OfflineList.padding-top`）。
const OFFLINE_PAD: f32 = 7.;
/// 横条：`LiveFollowHeader` 的顶边、卡片左边距 + 卡内左边距、卡片顶边 + 横条顶边、步长。
const FOLLOW_TOP: f32 = 620.;
const FOLLOW_LEFT: f32 = 16. + 14.;
const FOLLOW_STRIP_Y: f32 = 4. + 48.;
const FOLLOW_STEP: f32 = 68.;

fn advance() {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(16));
}

fn spans(text: &str) -> ModelRc<ReplyTextSpan> {
    ModelRc::new(VecModel::from(vec![ReplyTextSpan {
        text: text.into(),
        ..Default::default()
    }]))
}

fn window() -> (LeftoverTest, Rc<RefCell<Vec<i32>>>) {
    let app = LeftoverTest::new().expect("创建测试窗口");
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

fn slot_list<T: Clone + 'static>(
    config: Config,
    publish: impl Fn(SlotExtent) + 'static,
) -> Rc<slots::SlotList<T>> {
    Rc::new(slots::SlotList::new(config, 1, |_| 0, publish))
}

fn fixed(size: f32) -> Config {
    Config {
        sizing: Sizing::Fixed(size),
        ..Config::measured(size, OVERSCAN)
    }
}

/// 一个竖向列表的测试页。
struct Page<T: Clone + 'static> {
    app: LeftoverTest,
    list: Rc<slots::SlotList<T>>,
    hits: Rc<RefCell<Vec<i32>>>,
    /// 列表顶边离滚动内容顶边多远。
    top: f32,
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

    /// 眼下摆着的（第几条，列表里的位置），按条目排。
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
        let top = self.top + self.app.get_scroll();
        let mut clicked = 0;
        for (index, at) in &spots {
            // 各条目顶边都留了内边距，顶边往下 4 只有条目自己的点按区。
            let y = top + at + 4.;
            if !(0. ..VIEW).contains(&y) {
                continue;
            }
            self.hits.borrow_mut().clear();
            click(&self.app, 200., y);
            let expected = i32::try_from(*index).expect("行号");
            let hits = self.hits.borrow().clone();
            assert_eq!(hits, [expected], "点 y={y}，列表顶在 {top}，{spots:?}");
            clicked += 1;
        }
        assert!(clicked > 0);
    }
}

fn click(app: &LeftoverTest, x: f32, y: f32) {
    let position = LogicalPosition::new(x, y);
    let button = PointerEventButton::Left;
    let window = app.window();
    window.dispatch_event(WindowEvent::PointerPressed { position, button });
    window.dispatch_event(WindowEvent::PointerReleased { position, button });
}

fn repost_page(count: usize) -> Page<DynRepostRow> {
    let (app, hits) = window();
    let weak = app.as_weak();
    let list = slot_list(Config::measured(ESTIMATE, OVERSCAN), move |extent| {
        if let Some(app) = weak.upgrade() {
            app.global::<DynDetail>().set_repost_extent(extent);
        }
    });
    let ui = app.global::<DynDetail>();
    ui.set_reposts(list.source());
    ui.set_repost_slots(list.rows(0));
    ui.set_repost_spots(list.spots(0));
    // 转发与赞共用一个全局，只理自己那一列（赞那列空着，也会来报）。
    let l = list.clone();
    ui.on_arrange(move |tab, view, fresh| {
        if tab == 0 {
            l.arrange(&view, fresh)
        } else {
            0.
        }
    });
    let l = list.clone();
    ui.on_sized(move |tab, sized, fresh| {
        if tab == 0 {
            l.sized(&sized, fresh);
        }
    });
    let out = hits.clone();
    ui.on_open_row(move |tab, index| {
        assert_eq!(tab, 0);
        out.borrow_mut().push(index);
    });
    Page {
        app,
        list,
        hits,
        top: HEADER,
    }
    .fill((0..count).map(|id| DynRepostRow {
        name: format!("第 {id} 条").into(),
        time: "今天".into(),
        has_text: id % 5 != 0,
        text: spans(&"字".repeat(1 + id * 7 % 9)),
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

fn like_page(count: usize) -> Page<DynUserRow> {
    let (app, hits) = window();
    let weak = app.as_weak();
    let list = slot_list(Config::measured(60., OVERSCAN), move |extent| {
        if let Some(app) = weak.upgrade() {
            app.global::<DynDetail>().set_like_extent(extent);
        }
    });
    let ui = app.global::<DynDetail>();
    ui.set_likes(list.source());
    ui.set_like_slots(list.rows(0));
    ui.set_like_spots(list.spots(0));
    let l = list.clone();
    ui.on_arrange(move |tab, view, fresh| {
        if tab == 2 {
            l.arrange(&view, fresh)
        } else {
            0.
        }
    });
    let l = list.clone();
    ui.on_sized(move |tab, sized, fresh| {
        if tab == 2 {
            l.sized(&sized, fresh);
        }
    });
    let out = hits.clone();
    ui.on_open_user(move |tab, index| {
        assert_eq!(tab, 2);
        out.borrow_mut().push(index);
    });
    Page {
        app,
        list,
        hits,
        top: HEADER,
    }
    .fill((0..count).map(|id| DynUserRow {
        name: format!("第 {id} 位").into(),
        // 有签名的行高一些。
        sign: if id % 3 == 0 {
            "".into()
        } else {
            "签名".into()
        },
        ..Default::default()
    }))
}

fn topic_page(count: usize) -> Page<DynTopicRow> {
    let (app, hits) = window();
    let weak = app.as_weak();
    let list = slot_list(fixed(58.), move |extent| {
        if let Some(app) = weak.upgrade() {
            app.global::<DynPubExtra>().set_topic_extent(extent);
        }
    });
    let ui = app.global::<DynPubExtra>();
    ui.set_topic_rows(list.source());
    ui.set_topic_slots(list.rows(0));
    ui.set_topic_spots(list.spots(0));
    let l = list.clone();
    ui.on_topic_arrange(move |view, fresh| l.arrange(&view, fresh));
    let out = hits.clone();
    ui.on_topic_pick(move |index| out.borrow_mut().push(index));
    Page {
        app,
        list,
        hits,
        top: HEADER,
    }
    .fill((0..count).map(|id| DynTopicRow {
        name: format!("话题 {id}").into(),
        stat: "1万浏览".into(),
    }))
}

fn offline_page(count: usize) -> Page<OfflineRow> {
    let (app, hits) = window();
    let weak = app.as_weak();
    let list = slot_list(fixed(112.), move |extent| {
        if let Some(app) = weak.upgrade() {
            app.global::<DetailFeed>().set_offline_extent(extent);
        }
    });
    let ui = app.global::<DetailFeed>();
    ui.set_offline_rows(list.source());
    ui.set_offline_slots(list.rows(0));
    ui.set_offline_spots(list.spots(0));
    let l = list.clone();
    ui.on_offline_arrange(move |view, fresh| l.arrange(&view, fresh));
    let out = hits.clone();
    ui.on_offline_pick(move |index| out.borrow_mut().push(index));
    Page {
        app,
        list,
        hits,
        top: HEADER + OFFLINE_PAD,
    }
    .fill((0..count).map(|id| OfflineRow {
        title: format!("第 {id} 条").into(),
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
    // 赞一行只有 55 高，20 条一共 1100，可见区加上下预留就全摆得下：这时 500 条比 20 条
    // 多摆两三个是预留区里的，不是随条数涨。
    assert!(few.abs_diff(many) <= 3, "{few} 对 {many}");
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
    // 跳到没去过的地方，再往回滚：上方不定高的条目这时才量到高度。
    page.scroll_to(15_000.);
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
fn repost_instances_do_not_grow() {
    i_slint_backend_testing::init_no_event_loop();
    assert_bounded(repost_page, 150.);
}

#[test]
fn repost_recycled_rows_answer_for_the_row_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    assert_recycled(repost_page, 170.);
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
fn topic_instances_do_not_grow() {
    i_slint_backend_testing::init_no_event_loop();
    assert_bounded(topic_page, 150.);
}

#[test]
fn topic_recycled_rows_answer_for_the_row_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    assert_recycled(topic_page, 170.);
}

#[test]
fn offline_instances_do_not_grow() {
    i_slint_backend_testing::init_no_event_loop();
    assert_bounded(offline_page, 150.);
}

#[test]
fn offline_recycled_rows_answer_for_the_row_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    assert_recycled(offline_page, 170.);
}

// ─────────────────────────── 直播关注条（横向） ───────────────────────────

struct Strip {
    app: LeftoverTest,
    list: Rc<slots::SlotList<LiveFollowUp>>,
    taps: Rc<RefCell<Vec<i32>>>,
}

fn follow_strip(count: usize) -> Strip {
    let (app, taps) = window();
    let weak = app.as_weak();
    // 同 feeds.rs 的 `follow_strip`：每格 68（头像 56 + 间隔 12）。
    let list = slot_list(
        Config {
            sizing: Sizing::Fixed(FOLLOW_STEP),
            ..Config::measured(FOLLOW_STEP, 200.)
        },
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<LiveFeed>().set_follow_extent(extent);
            }
        },
    );
    let ui = app.global::<LiveFeed>();
    ui.set_follow_ups(list.source());
    ui.set_follow_slots(list.rows(0));
    ui.set_follow_spots(list.spots(0));
    ui.set_follow_total(i32::try_from(count).expect("人数"));
    ui.set_follow_shown(true);
    let l = list.clone();
    ui.on_follow_arrange(move |view, fresh| l.arrange(&view, fresh));
    let out = taps.clone();
    ui.on_follow_room(move |index| out.borrow_mut().push(index));
    app.show().expect("显示测试窗口");
    advance();
    list.extend((0..count).map(|id| LiveFollowUp {
        name: format!("主播 {id}").into(),
        ..Default::default()
    }));
    advance();
    Strip { app, list, taps }
}

impl Strip {
    fn scroll_to(&self, offset: f32) {
        self.app.set_follow_scroll(-offset);
        advance();
    }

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

    /// 点横条里露着的每个头像，收到的必须是那一个人。
    fn check(&self) {
        let spots = self.spots();
        assert!(!spots.is_empty(), "一个都没摆出来");
        assert!(
            spots.windows(2).all(|w| w[0].0 + 1 == w[1].0),
            "中间缺了：{spots:?}"
        );
        let left = FOLLOW_LEFT + self.app.get_follow_scroll();
        let y = FOLLOW_TOP + FOLLOW_STRIP_Y + 26.;
        let mut clicked = 0;
        for (index, at) in &spots {
            let x = left + at + 28.;
            // 横条宽 400 - 2 × 30。
            if !(FOLLOW_LEFT + 4. ..400. - FOLLOW_LEFT - 4.).contains(&x) {
                continue;
            }
            self.taps.borrow_mut().clear();
            click(&self.app, x, y);
            let expected = i32::try_from(*index).expect("序号");
            let taps = self.taps.borrow().clone();
            assert_eq!(taps, [expected], "点 x={x}，{spots:?}");
            clicked += 1;
        }
        assert!(clicked > 0);
    }
}

#[test]
fn follow_strip_instances_do_not_grow() {
    i_slint_backend_testing::init_no_event_loop();
    let count = |n: usize| {
        let strip = follow_strip(n);
        for k in 0..20 {
            strip.scroll_to(100. * k as f32);
        }
        strip.list.rows(0).row_count()
    };
    let (few, many) = (count(20), count(500));
    assert!(few.abs_diff(many) <= 2, "{few} 对 {many}");
    assert!(many < 20, "{many}");
}

#[test]
fn follow_strip_recycled_avatars_answer_for_the_one_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    let strip = follow_strip(300);
    strip.check();
    for k in 1..20 {
        strip.scroll_to(150. * k as f32);
        strip.check();
    }
    strip.scroll_to(10_000.);
    strip.check();
    strip.scroll_to(0.);
    strip.check();
    assert_eq!(strip.spots()[0], (0, 0.));
}
