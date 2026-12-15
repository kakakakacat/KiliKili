//! 直播间聊天区的虚拟化（#938）：用真实的 `ChatPanel`，验证只实例化可见区附近的几条、
//! 槽位换了数据之后点到的仍是眼前那一条、贴着底部时新消息跟到底、往上翻了时新消息
//! 不挪动看着的内容。
#![allow(clippy::expect_used)]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Model, ModelRc, VecModel};

slint::slint! {
    #[edition = "1.19"]
    import { ChatPanel, LiveRoom } from "../../ui/live_room.slint";
    export { LiveRoom, LiveChatRow, LiveScCard } from "../../ui/live_room.slint";
    export { ReplyTextEngine, ReplyTextLayout, ReplyTextRun, ReplyTextSpan } from "../../ui/reply_text.slint";
    export { SlotExtent, SlotSize, SlotSpot, SlotView } from "../../ui/virtual_list.slint";
    export component LiveSlotsTest inherits Window {
        width: 400px;
        height: 600px;
        in-out property <length> scroll <=> panel.scroll-y;
        panel := ChatPanel {
            x: 0px;
            y: 0px;
            width: 400px;
            height: 600px;
            show-input: false;
        }
    }
}

// 把 `src/slots.rs` 再编一份挂在本模块下，做法同 `qa/slots.rs`。
#[path = "../slots.rs"]
#[allow(clippy::duplicate_mod, clippy::module_inception, dead_code)]
mod slots;

/// 聊天列表露出来的高度：面板 600，不显示输入栏时底下还留 12。
const VIEW: f32 = 588.;

struct Page {
    app: LiveSlotsTest,
    list: Rc<slots::SlotList<LiveChatRow>>,
    /// 点到的弹幕链接：（第几条，链接）。
    links: Rc<RefCell<Vec<(i32, String)>>>,
    /// 点到的醒目留言卡片：（来源，第几条）。
    menus: Rc<RefCell<Vec<(i32, i32)>>>,
}

/// 弹幕的行数由字数决定；每 7 条夹一张醒目留言卡片（另一池）。
fn row(id: usize) -> LiveChatRow {
    LiveChatRow {
        sc: id % 7 == 3,
        card: LiveScCard {
            uname: format!("第 {id} 张").into(),
            message: "字".repeat(1 + id % 4 * 12).into(),
            ..Default::default()
        },
        spans: ModelRc::new(VecModel::from(vec![ReplyTextSpan {
            text: format!("第 {id} 条{}", "字".repeat(id * 7 % 23)).into(),
            link: format!("r{id}").into(),
            ..Default::default()
        }])),
        ..Default::default()
    }
}

fn advance() {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(16));
}

/// 量高度、重排要隔一两轮，多走几帧。
fn settle() {
    for _ in 0..6 {
        advance();
    }
}

fn page(count: usize) -> Page {
    let app = LiveSlotsTest::new().expect("创建测试窗口");
    let weak = app.as_weak();
    let list = Rc::new(slots::SlotList::new(
        virtual_list::Config {
            spacing: 8.,
            ..virtual_list::Config::measured(30., 240.)
        },
        2,
        |row: &LiveChatRow| usize::from(row.sc),
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<LiveRoom>().set_chat_extent(extent);
            }
        },
    ));
    // 每 8 个字一行、一行 20；一整行都可点（链接就是整条）。
    app.global::<ReplyTextEngine>()
        .on_layout(|spans, width, _, _, _, _, _, _| {
            let first = spans.row_data(0).unwrap_or_default();
            let chars: usize = spans.iter().map(|s| s.text.chars().count()).sum();
            let height = 20. * (1 + chars / 8) as f32;
            ReplyTextLayout {
                runs: ModelRc::new(VecModel::from(vec![ReplyTextRun {
                    text: first.text,
                    link: first.link,
                    width,
                    height,
                    hit_width: width,
                    emote: -1,
                    ..Default::default()
                }])),
                height,
                ..Default::default()
            }
        });
    let ui = app.global::<LiveRoom>();
    ui.set_chat_bubble_slots(list.rows(0));
    ui.set_chat_bubble_spots(list.spots(0));
    ui.set_chat_card_slots(list.rows(1));
    ui.set_chat_card_spots(list.spots(1));
    let l = list.clone();
    ui.on_chat_arrange(move |view, fresh| l.arrange(&view, fresh));
    let l = list.clone();
    ui.on_chat_sized(move |sized, fresh| l.sized(&sized, fresh));
    let links = Rc::new(RefCell::new(Vec::new()));
    let out = links.clone();
    ui.on_chat_link(move |index, link| out.borrow_mut().push((index, link.to_string())));
    let menus = Rc::new(RefCell::new(Vec::new()));
    let out = menus.clone();
    ui.on_sc_open_menu(move |source, index| out.borrow_mut().push((source, index)));
    app.show().expect("显示测试窗口");
    advance();
    list.extend((0..count).map(row));
    let page = Page {
        app,
        list,
        links,
        menus,
    };
    page.to_bottom();
    page
}

impl Page {
    /// 同 Rust 的「滚到底」请求（`chat-scroll` 加一）。
    fn to_bottom(&self) {
        let ui = self.app.global::<LiveRoom>();
        ui.set_chat_scroll(ui.get_chat_scroll() + 1);
        settle();
    }

    fn scroll_to(&self, offset: f32) {
        self.app.set_scroll(-offset);
        settle();
    }

    fn total(&self) -> f32 {
        self.app.global::<LiveRoom>().get_chat_extent().total
    }

    fn at_bottom(&self) -> bool {
        (-self.app.get_scroll() - (self.total() - VIEW).max(0.)).abs() < 1.
    }

    fn instances(&self) -> usize {
        self.list.rows(0).row_count() + self.list.rows(1).row_count()
    }

    /// 眼下摆着的（第几条，列表里的位置，槽位里的数据），从上到下。
    fn spots(&self) -> Vec<(usize, f32, LiveChatRow)> {
        let mut out = Vec::new();
        for kind in 0..2 {
            let rows = self.list.rows(kind);
            for (slot, spot) in self.list.spots(kind).iter().enumerate() {
                let (Ok(index), Some(row)) = (usize::try_from(spot.index), rows.row_data(slot))
                else {
                    continue;
                };
                out.push((index, spot.main, row));
            }
        }
        out.sort_by_key(|s| s.0);
        out
    }

    /// 第 `index` 条眼下在窗口里的 y。
    fn screen_y(&self, index: usize) -> Option<f32> {
        self.spots()
            .into_iter()
            .find(|s| s.0 == index)
            .map(|s| s.1 + self.app.get_scroll())
    }

    /// 摆着的条目连着、各槽位的数据就是它摆的那一条；点可见区里每一条，收到的就是它。
    fn check(&self) {
        let spots = self.spots();
        assert!(!spots.is_empty());
        assert!(
            spots.windows(2).all(|w| w[0].0 + 1 == w[1].0),
            "中间缺了：{:?}",
            spots.iter().map(|s| s.0).collect::<Vec<_>>()
        );
        let scroll = self.app.get_scroll();
        let mut clicked = 0;
        for (index, main, row) in &spots {
            let expected = row_matches(*index, row);
            assert!(expected, "第 {index} 条的槽位里是别的数据");
            let top = main + scroll;
            let at = i32::try_from(*index).expect("行号");
            if row.sc {
                let y = top + 10.;
                if !(0. ..VIEW).contains(&y) {
                    continue;
                }
                self.menus.borrow_mut().clear();
                super::click(self.app.window(), 200., y);
                assert_eq!(*self.menus.borrow(), [(1, at)]);
            } else {
                // 气泡左右各留 12，里面再留 10；上边留 4。
                let y = top + 4. + 5.;
                if !(0. ..VIEW).contains(&y) {
                    continue;
                }
                self.links.borrow_mut().clear();
                super::click(self.app.window(), 60., y);
                assert_eq!(*self.links.borrow(), [(at, format!("r{index}"))]);
            }
            clicked += 1;
        }
        assert!(clicked > 0);
    }
}

fn row_matches(index: usize, row: &LiveChatRow) -> bool {
    let fresh = self::row(index);
    if fresh.sc {
        row.sc && row.card.uname == fresh.card.uname
    } else {
        !row.sc && row.spans.row_data(0).map(|s| s.link) == Some(format!("r{index}").into())
    }
}

#[test]
fn instance_count_does_not_grow_with_the_list() {
    i_slint_backend_testing::init_no_event_loop();
    let count = |rows: usize| {
        let page = page(rows);
        let mut most = page.instances();
        let top = page.total();
        for step in 0..20 {
            page.scroll_to((top - VIEW - 150. * step as f32).max(0.));
            most = most.max(page.instances());
        }
        most
    };
    let (few, many) = (count(20), count(500));
    // 20 条不到一屏加预留，全摆出来；500 条也只多摆到一屏加预留那么多。
    assert!(few <= 20, "{few}");
    assert!(many.abs_diff(few) <= 12, "{few} 对 {many}");
    assert!(many < 40, "{many}");
}

#[test]
fn recycled_slots_answer_for_the_row_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    let page = page(300);
    assert!(page.at_bottom());
    page.check();
    for _ in 0..25 {
        page.scroll_to((-page.app.get_scroll() - 170.).max(0.));
        page.check();
    }
    // 跳到最上面，再往下翻：下面的条目这时才量到高度。
    page.scroll_to(0.);
    page.check();
    for step in 1..25 {
        page.scroll_to(230. * step as f32);
        page.check();
    }
}

#[test]
fn new_rows_follow_the_bottom() {
    i_slint_backend_testing::init_no_event_loop();
    let page = page(100);
    assert!(page.at_bottom());
    for id in 100..120 {
        // Rust 加一条后请求滚到底，但有 500ms 节流，多数时候不请求：贴底靠界面自己。
        page.list.push(row(id));
        settle();
        assert!(page.at_bottom(), "第 {id} 条来了之后不在底部");
        let last = page.spots().last().map(|s| s.0);
        assert_eq!(last, Some(id));
    }
    page.check();
}

#[test]
fn new_rows_leave_a_scrolled_up_view_alone() {
    i_slint_backend_testing::init_no_event_loop();
    let page = page(100);
    let middle = (page.total() - VIEW) / 2.;
    page.scroll_to(middle);
    for paused in [false, true] {
        // 往上翻了 Rust 会置 `chat-paused`（不裁、不请求滚到底）；没置的时候也不该被拽走。
        page.app.global::<LiveRoom>().set_chat_paused(paused);
        settle();
        let watched = page
            .spots()
            .into_iter()
            .find(|s| s.1 + page.app.get_scroll() >= 0.)
            .map(|s| s.0)
            .expect("可见区里有条目");
        let before = page.screen_y(watched).expect("在摆着");
        let count = page.list.row_count();
        for id in count..count + 10 {
            page.list.push(row(id));
            settle();
        }
        assert!(!page.at_bottom());
        let after = page.screen_y(watched).expect("还摆着");
        assert!((after - before).abs() < 0.5, "{before} → {after}");
        page.check();
    }
}
