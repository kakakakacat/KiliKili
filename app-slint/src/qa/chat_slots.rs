//! 私信聊天记录的虚拟化（#938）：用真实的 `ChatList`，验证只实例化可见区附近的几条、
//! 槽位换了数据之后点到的仍是眼前那一条、往上翻出更早的一页（插在最前）后看着的那条
//! 不动、贴底时新消息跟到底而没贴底时不打扰。
#![allow(clippy::expect_used)]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model, ModelRc, VecModel};

slint::slint! {
    #[edition = "1.19"]
    import { ChatList, WhisperChat } from "../../ui/whisper_detail.slint";
    export { WhisperChat, ChatRow } from "../../ui/whisper_detail.slint";
    export { ReplyTextEngine, ReplyTextLayout, ReplyTextSpan } from "../../ui/reply_text.slint";
    export { SlotExtent, SlotSize, SlotSpot, SlotView } from "../../ui/virtual_list.slint";
    export { FeedPhase, FooterPhase } from "../../ui/feed_grid.slint";
    export component ChatTest inherits Window {
        width: 400px;
        height: 600px;
        in-out property <length> scroll <=> list.scroll-y;
        out property <length> extent: list.scroll-extent;
        list := ChatList {
            x: 0px;
            y: 0px;
            width: 400px;
            height: 600px;
            page-active: true;
        }
    }
}

#[path = "../slots.rs"]
#[allow(clippy::duplicate_mod, clippy::module_inception, dead_code)]
mod slots;

/// 列表上边留的空（`Inbox.gutter`：内容间距 16 × 0.875）。
const PAD: f32 = 14.;

struct Chat {
    app: ChatTest,
    list: Rc<slots::SlotList<ChatRow>>,
    /// 点到的（池, 第几条）：0 气泡（右键出菜单）、1 图片卡（点开）。
    hits: Rc<RefCell<Vec<(usize, i32)>>>,
}

/// 大多是对方的文字气泡（字数定高度），每五条一张占整行的图片卡（另一池）。
/// 不带时间行，条目顶上就是气泡 / 图片本身，点顶边往下几像素就点在它上面。
fn row(id: usize) -> ChatRow {
    if id % 5 == 3 {
        #[allow(clippy::cast_precision_loss)]
        let ratio = 0.3 + (id % 3) as f32 * 0.1;
        ChatRow {
            kind: 6,
            pic_ratio: ratio,
            ..Default::default()
        }
    } else {
        ChatRow {
            kind: 0,
            text: ModelRc::new(VecModel::from(vec![ReplyTextSpan {
                text: "字".repeat(1 + id * 7 % 9).into(),
                ..Default::default()
            }])),
            ..Default::default()
        }
    }
}

fn rows(ids: std::ops::Range<usize>) -> Vec<ChatRow> {
    ids.map(row).collect()
}

fn settle() {
    for _ in 0..6 {
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(16));
    }
}

/// 先在测试里调一次 `init_no_event_loop`。
fn chat(count: usize) -> Chat {
    let app = ChatTest::new().expect("创建测试窗口");
    let weak = app.as_weak();
    let list = Rc::new(slots::SlotList::new(
        virtual_list::Config {
            spacing: 12.,
            ..virtual_list::Config::measured(80., 300.)
        },
        2,
        |r: &ChatRow| usize::from(!(r.kind <= 2 || r.kind == 4)),
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<WhisperChat>().set_slot_extent(extent);
            }
        },
    ));
    app.global::<ReplyTextEngine>()
        .on_layout(|spans, _, _, _, _, _, _, _| ReplyTextLayout {
            height: spans
                .iter()
                .map(|s| 20. * s.text.chars().count() as f32)
                .sum(),
            content_width: 200.,
            ..Default::default()
        });
    let ui = app.global::<WhisperChat>();
    ui.set_items(list.source());
    ui.set_bubble_slots(list.rows(0));
    ui.set_bubble_spots(list.spots(0));
    ui.set_card_slots(list.rows(1));
    ui.set_card_spots(list.spots(1));
    let l = list.clone();
    ui.on_arrange(move |view, fresh| l.arrange(&view, fresh));
    let l = list.clone();
    ui.on_sized(move |sized, fresh| l.sized(&sized, fresh));
    let hits = Rc::new(RefCell::new(Vec::new()));
    let out = hits.clone();
    ui.on_menu(move |index| out.borrow_mut().push((0, index)));
    let out = hits.clone();
    ui.on_open(move |index, _| out.borrow_mut().push((1, index)));
    app.show().expect("显示测试窗口");
    settle();
    ui.set_phase(FeedPhase::Ready);
    list.prepend(rows(0..count));
    ui.set_scroll_token(ui.get_scroll_token() + 1);
    settle();
    Chat { app, list, hits }
}

impl Chat {
    /// 眼下摆着的（池, 第几条, 列表里的位置），按第几条排。
    fn spots(&self) -> Vec<(usize, usize, f32)> {
        let mut out: Vec<(usize, usize, f32)> = (0..2)
            .flat_map(|kind| {
                self.list
                    .spots(kind)
                    .iter()
                    .filter_map(move |s| Some((kind, usize::try_from(s.index).ok()?, s.main)))
                    .collect::<Vec<_>>()
            })
            .collect();
        out.sort_by_key(|s| s.1);
        out
    }

    /// 第 `index` 条的顶边在窗口里的 y；没摆出来时 `None`。
    fn screen_y(&self, index: usize) -> Option<f32> {
        self.spots()
            .into_iter()
            .find(|s| s.1 == index)
            .map(|s| PAD + self.head() + s.2 + self.app.get_scroll())
    }

    /// 顶上「加载中 / 失败」那一行的高度（`ChatList.head`）。
    fn head(&self) -> f32 {
        match self.app.global::<WhisperChat>().get_footer() {
            FooterPhase::Loading | FooterPhase::Error => 40.,
            _ => 0.,
        }
    }

    fn at_bottom(&self) -> bool {
        (self.app.get_scroll() + self.app.get_extent()).abs() < 0.5
    }

    fn scroll_to(&self, scroll: f32) {
        self.app.set_scroll(scroll);
        settle();
    }

    fn instances(&self) -> usize {
        self.list.rows(0).row_count() + self.list.rows(1).row_count()
    }

    /// 点可见区里每一条的顶边，回来的行号必须就是那一条；并确认中间不缺。
    fn check(&self) {
        let spots = self.spots();
        assert!(
            spots.windows(2).all(|w| w[0].1 + 1 == w[1].1),
            "中间缺了：{spots:?}"
        );
        let mut clicked = 0;
        for (kind, index, _) in spots {
            let y = self.screen_y(index).expect("摆着的") + 4.;
            if !(0. ..596.).contains(&y) {
                continue;
            }
            self.hits.borrow_mut().clear();
            let position = LogicalPosition::new(200., y);
            let button = if kind == 0 {
                PointerEventButton::Right
            } else {
                PointerEventButton::Left
            };
            let window = self.app.window();
            window.dispatch_event(WindowEvent::PointerPressed { position, button });
            window.dispatch_event(WindowEvent::PointerReleased { position, button });
            let expected = i32::try_from(index).expect("行号");
            assert_eq!(*self.hits.borrow(), [(kind, expected)], "y = {y}");
            clicked += 1;
        }
        assert!(clicked > 0);
    }
}

#[test]
fn chat_instance_count_does_not_grow_with_the_list() {
    i_slint_backend_testing::init_no_event_loop();
    let count = |n: usize| {
        let chat = chat(n);
        assert!(chat.at_bottom(), "首屏要落在最底下");
        let bottom = chat.app.get_scroll();
        for step in 0..20 {
            chat.scroll_to((bottom + 100. * step as f32).min(0.));
        }
        chat.instances()
    };
    let (few, many) = (count(20), count(500));
    assert!(few.abs_diff(many) <= 2, "{few} 对 {many}");
    assert!(many < 25, "{many}");
}

#[test]
fn recycled_chat_slots_answer_for_the_message_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    let chat = chat(300);
    chat.check();
    let bottom = chat.app.get_scroll();
    for step in 1..30 {
        chat.scroll_to((bottom + 170. * step as f32).min(0.));
        chat.check();
    }
}

#[test]
fn older_page_keeps_the_message_on_screen_in_place() {
    i_slint_backend_testing::init_no_event_loop();
    let chat = chat(40);
    let ui = chat.app.global::<WhisperChat>();
    // 往上翻到中段（不再贴底），挑一条摆在屏幕中间附近的。
    chat.scroll_to(chat.app.get_scroll() + 900.);
    assert!(!chat.at_bottom());
    // 翻页中：顶上出现「加载中」，列表整体下挪，滚动位置跟着补。
    ui.set_footer(FooterPhase::Loading);
    settle();
    let (_, index, _) = chat
        .spots()
        .into_iter()
        .find(|s| {
            chat.screen_y(s.1)
                .is_some_and(|y| (150. ..450.).contains(&y))
        })
        .expect("屏幕中间有一条");
    let before = chat.screen_y(index).expect("摆着的");

    // 更早的一页插在最前，同时「加载中」收起。
    chat.list.prepend(rows(1000..1030));
    ui.set_footer(FooterPhase::Idle);
    settle();
    let after = chat.screen_y(index + 30).expect("原来那条还摆着");
    assert!((after - before).abs() < 0.5, "{before} → {after}");
    chat.check();

    // 再翻一页，这回没有「加载中」那一行。
    let before = after;
    chat.list.prepend(rows(2000..2025));
    settle();
    let after = chat.screen_y(index + 55).expect("原来那条还摆着");
    assert!((after - before).abs() < 0.5, "{before} → {after}");
    chat.check();
}

#[test]
fn new_message_follows_only_when_at_the_bottom() {
    i_slint_backend_testing::init_no_event_loop();
    let chat = chat(40);
    assert!(chat.at_bottom());
    chat.list.push(row(1));
    settle();
    assert!(chat.at_bottom(), "贴底时新消息要跟到底");
    let last = chat.list.row_count() - 1;
    assert!(chat.screen_y(last).is_some(), "最新那条摆出来了");

    chat.scroll_to(chat.app.get_scroll() + 500.);
    assert!(!chat.at_bottom());
    let (_, index, _) = chat
        .spots()
        .into_iter()
        .find(|s| {
            chat.screen_y(s.1)
                .is_some_and(|y| (150. ..450.).contains(&y))
        })
        .expect("屏幕中间有一条");
    let before = chat.screen_y(index).expect("摆着的");
    let scroll = chat.app.get_scroll();
    chat.list.push(row(2));
    settle();
    assert!((chat.app.get_scroll() - scroll).abs() < 0.5, "没贴底时不挪");
    let after = chat.screen_y(index).expect("还摆着");
    assert!((after - before).abs() < 0.5, "{before} → {after}");
}
