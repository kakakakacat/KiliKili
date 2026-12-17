//! 详情页的横条与列表的虚拟化（#938）：用真实的 `ChipStrip`（分 P / 合集 / 番剧分集）、
//! `PlayAllStrip`（播放列表横排）、`RelatedList`（相关推荐）与 `EpisodePanel`（选集面板），
//! 验证只实例化可见区附近的几条、「滚到当前项」照旧、槽位换了数据之后点到的仍是眼前那一条。
#![allow(clippy::expect_used)]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Model};
use virtual_list::{Config, Sizing};

slint::slint! {
    #[edition = "1.19"]
    import { ChipStrip, RelatedList, DetailFeed } from "../../ui/detail_page.slint";
    import { PlayAllStrip, PlayAll } from "../../ui/play_all.slint";
    import { EpisodePanel, Episodes } from "../../ui/episodes.slint";
    import { MediaAnimation } from "../../ui/media_image.slint";
    import { ScrollView } from "std-widgets.slint";
    export { DetailFeed, PartRow } from "../../ui/detail_page.slint";
    export { PlayAll, PlayAllRow } from "../../ui/play_all.slint";
    export { Episodes, EpisodeRow } from "../../ui/episodes.slint";
    export { Nav } from "../../ui/nav.slint";
    export { VideoCard } from "../../ui/cover_card.slint";
    export { FeedPhase } from "../../ui/feed_grid.slint";
    export { SlotExtent, SlotSize, SlotSpot, SlotView } from "../../ui/virtual_list.slint";

    export global Probe {
        callback chip-picked(int);
    }

    export component StripTest inherits Window {
        width: 400px;
        height: 1000px;
        in property <int> chip-current;
        in property <bool> chip-covers;
        out property <length> chip-step: chips.step;
        out property <length> chip-height: chips.height;
        in-out property <length> chip-scroll <=> chips.scroll;
        out property <length> play-height: play.height;
        out property <length> related-height: related.height;
        in-out property <length> related-scroll <=> related-view.content-y;

        chips := ChipStrip {
            x: 0px;
            y: 0px;
            width: 400px;
            height: self.preferred-height;
            heading: "选集";
            covers: root.chip-covers;
            count: DetailFeed.parts.length;
            slots: DetailFeed.part-slots;
            spots: DetailFeed.part-spots;
            extent: DetailFeed.part-extent;
            reveal-token: DetailFeed.strip-token;
            current: root.chip-current;
            arrange(view, fresh) => {
                return DetailFeed.strip-arrange(false, view, fresh);
            }
            picked(i) => {
                Probe.chip-picked(i);
            }
        }

        play := PlayAllStrip {
            x: 0px;
            y: 300px;
            width: 400px;
            height: self.preferred-height;
        }

        related-view := ScrollView {
            x: 0px;
            y: 400px;
            width: 400px;
            height: 300px;
            content-height: related.preferred-height;
            related := RelatedList {
                width: 400px;
                height: self.preferred-height;
                padding-bottom: 0px;
                viewport: MediaAnimation.clip-area(true, related-view.absolute-position.x, related-view.absolute-position.y, related-view.visible-width, related-view.visible-height);
                moved(distance) => {
                    related-view.content-y -= distance;
                }
            }
        }

        if Episodes.panel-open: EpisodePanel {
            x: 0px;
            y: 700px;
            width: 400px;
            height: 300px;
        }
    }
}

// 同 `qa/slots.rs`：把 `src/slots.rs` 再编一份挂在本模块下。
#[path = "../slots.rs"]
#[allow(clippy::duplicate_mod, clippy::module_inception, dead_code)]
mod slots;

/// 窗口宽，也是各横条的宽。
const WIDTH: f32 = 400.;
/// `PlayAllStrip` 的条目宽与步长（卡宽 + 间距），同 play_all.slint。
const PLAY_ITEM: f32 = 168.;
const PLAY_STEP: f32 = 176.;
/// 选集面板：顶边、高、宽、标题行高与行高，同上面的测试窗口与 episodes.slint。
const PANEL_TOP: f32 = 700.;
const PANEL_HEIGHT: f32 = 300.;
const PANEL_WIDTH: f32 = 320.;
const PANEL_HEAD: f32 = 48.;
// #969 选集面板带封面后行高从 52 加到 64（src/episodes.rs 的 `ROW`）。
const EPISODE_ROW: f32 = 64.;
/// 相关推荐：滚动区顶边与高，行间距同 detail.rs 的 `RELATED_GAP`。
const RELATED_TOP: f32 = 400.;
const RELATED_VIEW: f32 = 300.;
const RELATED_GAP: f32 = 12.;
/// 列表下面的续页页脚（#940）：高 40，与列表隔一个 `RelatedList.spacing`（12）。
const RELATED_FOOTER: f32 = 40. + 12.;

fn advance() {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(16));
}

/// 多推几帧：刚建出来的槽位要等一轮才排好，选集面板的定位计时器也要走一下。
fn settle() {
    for _ in 0..4 {
        advance();
    }
}

/// 同 detail.rs 的 `strip_list`：每张一样宽，宽度由界面报来。
fn fixed(size: f32, spacing: f32, overscan: f32) -> Config {
    Config {
        sizing: Sizing::Fixed(size),
        lanes: 1,
        spacing,
        cross_spacing: 0.,
        overscan,
    }
}

struct Page {
    app: StripTest,
    chips: Rc<slots::SlotList<PartRow>>,
    play: Rc<slots::SlotList<PlayAllRow>>,
    related: Rc<slots::SlotList<VideoCard>>,
    episodes: Rc<slots::SlotList<EpisodeRow>>,
    /// 点到的：横条与播放列表、选集面板报的下标，相关推荐报的 BV 号。
    picked: Rc<RefCell<Vec<i32>>>,
    opened: Rc<RefCell<Vec<String>>>,
}

fn part(i: usize) -> PartRow {
    PartRow {
        title: format!("第 {i} 集").into(),
        ..Default::default()
    }
}

fn page(count: usize, covers: bool) -> Page {
    let app = StripTest::new().expect("创建测试窗口");
    app.set_chip_covers(covers);
    let picked = Rc::new(RefCell::new(Vec::new()));
    let opened = Rc::new(RefCell::new(Vec::new()));

    let weak = app.as_weak();
    let chips = Rc::new(slots::SlotList::new(
        fixed(176., 0., 360.),
        1,
        |_: &PartRow| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<DetailFeed>().set_part_extent(extent);
            }
        },
    ));
    let ui = app.global::<DetailFeed>();
    ui.set_parts(chips.source());
    ui.set_part_slots(chips.rows(0));
    ui.set_part_spots(chips.spots(0));
    let l = chips.clone();
    ui.on_strip_arrange(move |_, view, fresh| l.arrange(&view, fresh));
    let out = picked.clone();
    app.global::<Probe>()
        .on_chip_picked(move |i| out.borrow_mut().push(i));

    let weak = app.as_weak();
    let play = Rc::new(slots::SlotList::new(
        fixed(PLAY_STEP, 0., 360.),
        1,
        |_: &PlayAllRow| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<PlayAll>().set_extent(extent);
            }
        },
    ));
    let ui = app.global::<PlayAll>();
    ui.set_shown(true);
    ui.set_rows(play.source());
    ui.set_slots(play.rows(0));
    ui.set_spots(play.spots(0));
    let l = play.clone();
    ui.on_arrange(move |view, fresh| l.arrange(&view, fresh));
    let out = picked.clone();
    ui.on_pick(move |i| out.borrow_mut().push(i));

    let weak = app.as_weak();
    let related = Rc::new(slots::SlotList::new(
        fixed(88., RELATED_GAP, 300.),
        1,
        |_: &VideoCard| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<DetailFeed>().set_related_extent(extent);
            }
        },
    ));
    let ui = app.global::<DetailFeed>();
    ui.set_related_phase(FeedPhase::Ready);
    ui.set_related(related.source());
    ui.set_related_slots(related.rows(0));
    ui.set_related_spots(related.spots(0));
    let l = related.clone();
    ui.on_related_arrange(move |view, fresh| l.arrange(&view, fresh));
    let out = opened.clone();
    app.global::<Nav>()
        .on_open_video(move |bvid| out.borrow_mut().push(bvid.to_string()));

    let weak = app.as_weak();
    let episodes = Rc::new(slots::SlotList::new(
        fixed(EPISODE_ROW, 0., 4. * EPISODE_ROW),
        1,
        |_: &EpisodeRow| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<Episodes>().set_extent(extent);
            }
        },
    ));
    let ui = app.global::<Episodes>();
    ui.set_rows(episodes.source());
    ui.set_slots(episodes.rows(0));
    ui.set_spots(episodes.spots(0));
    let l = episodes.clone();
    ui.on_arrange(move |view, fresh| l.arrange(&view, fresh));
    let out = picked.clone();
    ui.on_pick(move |i| out.borrow_mut().push(i));

    app.show().expect("显示测试窗口");
    settle();
    chips.set_vec((0..count).map(part).collect());
    play.set_vec(
        (0..count)
            .map(|i| PlayAllRow {
                title: format!("第 {i} 条").into(),
                ..Default::default()
            })
            .collect(),
    );
    related.set_vec(
        (0..count)
            .map(|i| VideoCard {
                title: format!("相关 {i}").into(),
                bvid: format!("BV{i}").into(),
                ..Default::default()
            })
            .collect(),
    );
    episodes.set_vec(
        (0..count)
            .map(|i| EpisodeRow {
                title: format!("第 {i} 话").into(),
                ..Default::default()
            })
            .collect(),
    );
    settle();
    Page {
        app,
        chips,
        play,
        related,
        episodes,
        picked,
        opened,
    }
}

/// 眼下摆着的（第几条，主轴位置），按第几条排。
fn shown(spots: &slint::ModelRc<SlotSpot>) -> Vec<(usize, f32)> {
    let mut out: Vec<(usize, f32)> = spots
        .iter()
        .filter_map(|s| Some((usize::try_from(s.index).ok()?, s.main)))
        .collect();
    out.sort_by_key(|s| s.0);
    out
}

/// 摆着的槽位，各自手上的数据都得是那一条的（换了数据不能留着上一条的）。
fn check_bound<T: Clone + PartialEq + std::fmt::Debug + 'static>(list: &slots::SlotList<T>) {
    let rows = list.rows(0);
    for (slot, spot) in list.spots(0).iter().enumerate() {
        let Ok(index) = usize::try_from(spot.index) else {
            continue;
        };
        assert_eq!(
            rows.row_data(slot),
            list.row_data(index),
            "第 {slot} 个槽位"
        );
    }
}

/// 挨着摆、中间不缺。
fn check_contiguous(spots: &[(usize, f32)]) {
    assert!(!spots.is_empty());
    assert!(
        spots.windows(2).all(|w| w[0].0 + 1 == w[1].0),
        "中间缺了：{spots:?}"
    );
}

fn close(a: f32, b: f32, what: &str) {
    assert!((a - b).abs() < 0.5, "{what}：{a} 对 {b}");
}

impl Page {
    fn click(&self, x: f32, y: f32) {
        super::click(self.app.window(), x, y);
    }

    fn expect_pick(&self, x: f32, y: f32, index: usize) {
        self.picked.borrow_mut().clear();
        self.click(x, y);
        let index = i32::try_from(index).expect("下标");
        assert_eq!(*self.picked.borrow(), [index], "点在 ({x}, {y})");
    }

    /// 横条滚到第 `current` 张：同 `ChipStrip.reveal`，当前项左边留半格，到末尾不再往右。
    fn chip_scroll(&self, current: usize) -> f32 {
        let step = self.app.get_chip_step();
        let content = self.chips.row_count() as f32 * step;
        if current == 0 {
            0.
        } else {
            (current as f32 * step - step / 2.)
                .min(content - WIDTH)
                .max(0.)
        }
    }

    /// 横条：摆着的挨着、盖住可见区，点每张露全了的都是它自己，当前项就在眼前。
    fn check_chips(&self, current: usize) {
        let step = self.app.get_chip_step();
        let left = self.chip_scroll(current);
        let spots = shown(&self.chips.spots(0));
        check_contiguous(&spots);
        check_bound(&self.chips);
        for (index, main) in &spots {
            close(*main, *index as f32 * step, "位置");
        }
        let (first, last) = (spots[0].0, spots[spots.len() - 1].0);
        assert!(first as f32 * step <= left, "左边露白：{left}，{spots:?}");
        assert!(
            last + 1 == self.chips.row_count() || (last + 1) as f32 * step >= left + WIDTH,
            "右边露白：{left}，{spots:?}"
        );
        assert!(
            spots.iter().any(|s| s.0 == current),
            "当前项没摆出来：{spots:?}"
        );
        // 条子贴着组件底边；卡宽比步长窄，点卡的左半边。
        let y = self.app.get_chip_height() - 20.;
        let mut clicked = 0;
        for (index, main) in &spots {
            let x = main - left + 30.;
            if (0. ..WIDTH).contains(&x) {
                self.expect_pick(x, y, *index);
                clicked += 1;
            }
        }
        assert!(clicked > 0);
    }

    /// 播放列表横排：同 `PlayAllStrip.reveal`，当前项贴左边，到末尾不再往右。
    fn check_play(&self, current: usize) {
        let content = self.play.row_count() as f32 * PLAY_STEP;
        let left = (current as f32 * PLAY_STEP).min(content - WIDTH).max(0.);
        let spots = shown(&self.play.spots(0));
        check_contiguous(&spots);
        check_bound(&self.play);
        assert!(spots.iter().any(|s| s.0 == current));
        let y = 300. + self.app.get_play_height() - 28.;
        let mut clicked = 0;
        for (index, main) in &spots {
            let x = main - left + PLAY_ITEM / 2.;
            if (0. ..WIDTH).contains(&x) {
                self.expect_pick(x, y, *index);
                clicked += 1;
            }
        }
        assert!(clicked > 0);
    }

    fn scroll_related(&self, offset: f32) {
        self.app.set_related_scroll(-offset);
        settle();
    }

    /// 相关推荐：摆着的盖住可见区，点每行露在滚动区里的都是它自己。
    fn check_related(&self) {
        let count = self.related.row_count();
        let total = self.app.global::<DetailFeed>().get_related_extent().total;
        let row = (total - RELATED_GAP * (count - 1) as f32) / count as f32;
        // 列表在 `RelatedList` 里续页页脚的上面（标题与间距在上，#940 起下面有页脚）。
        let top = RELATED_TOP + self.app.get_related_height() - RELATED_FOOTER - total
            + self.app.get_related_scroll();
        let spots = shown(&self.related.spots(0));
        check_contiguous(&spots);
        check_bound(&self.related);
        let (first, last) = (spots[0], spots[spots.len() - 1]);
        assert!(
            first.0 == 0 || top + first.1 <= RELATED_TOP,
            "顶上露白：{top}，{spots:?}"
        );
        assert!(
            last.0 + 1 == count || top + last.1 + row >= RELATED_TOP + RELATED_VIEW,
            "底下露白：{top}，{spots:?}"
        );
        let mut clicked = 0;
        for (index, main) in &spots {
            let y = top + main + row / 2.;
            if (RELATED_TOP..RELATED_TOP + RELATED_VIEW).contains(&y) {
                self.opened.borrow_mut().clear();
                self.click(WIDTH / 2., y);
                assert_eq!(*self.opened.borrow(), [format!("BV{index}")], "点在 {y}");
                clicked += 1;
            }
        }
        assert!(clicked > 0);
    }

    /// 重开选集面板，停在 `offset`（同返回时恢复位置：`saved-scroll-y` 为负）。
    fn open_episodes(&self, offset: f32) {
        let ui = self.app.global::<Episodes>();
        ui.set_panel_open(false);
        settle();
        ui.set_saved_scroll_y(-offset);
        ui.set_panel_open(true);
        settle();
    }

    /// 选集面板：摆着的挨着、盖住可见区，点每行都是它自己。
    fn check_episodes(&self, offset: f32) {
        let height = PANEL_HEIGHT - PANEL_HEAD;
        let content = self.episodes.row_count() as f32 * EPISODE_ROW;
        let offset = offset.min(content - height).max(0.);
        let spots = shown(&self.episodes.spots(0));
        check_contiguous(&spots);
        check_bound(&self.episodes);
        let (first, last) = (spots[0], spots[spots.len() - 1]);
        assert!(first.1 <= offset, "顶上露白：{offset}，{spots:?}");
        assert!(
            last.0 + 1 == self.episodes.row_count() || last.1 + EPISODE_ROW >= offset + height,
            "底下露白：{offset}，{spots:?}"
        );
        let top = PANEL_TOP + PANEL_HEAD - offset;
        let x = WIDTH - PANEL_WIDTH + 40.;
        let mut clicked = 0;
        for (index, main) in &spots {
            let y = top + main + EPISODE_ROW / 2.;
            if (PANEL_TOP + PANEL_HEAD..PANEL_TOP + PANEL_HEIGHT).contains(&y) {
                self.expect_pick(x, y, *index);
                clicked += 1;
            }
        }
        assert!(clicked > 0);
    }
}

#[test]
fn chip_strip_instance_count_does_not_grow_with_the_list() {
    i_slint_backend_testing::init_no_event_loop();
    let count = |rows: usize| {
        let page = page(rows, true);
        for current in 0..20 {
            page.app.set_chip_current(current);
            settle();
        }
        page.chips.rows(0).row_count()
    };
    let (few, many) = (count(20), count(500));
    assert!(few.abs_diff(many) <= 2, "{few} 对 {many}");
    assert!(many < 12, "{many}");
}

#[test]
fn chip_strip_follows_current_and_answers_for_the_chip_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    for covers in [true, false] {
        let page = page(300, covers);
        page.check_chips(0);
        for current in [3, 40, 41, 120, 7, 299, 150, 0] {
            page.app
                .set_chip_current(i32::try_from(current).expect("下标"));
            settle();
            page.check_chips(current);
        }
    }
}

#[test]
fn chip_strip_returns_to_current_when_the_batch_changes() {
    i_slint_backend_testing::init_no_event_loop();
    let page = page(300, true);
    page.app.set_chip_current(120);
    settle();
    page.check_chips(120);
    // 用户把横条拖到了别处。
    page.app.set_chip_scroll(-3_000.);
    settle();
    // 换视频：条数与当前项都没变，只换了数据。光换数据不动（槽位模型还是那一个），
    // Rust 报了整批换过（`strip-token`）才滚回当前项。
    page.chips.set_vec(
        (0..300)
            .map(|i| PartRow {
                title: format!("另一条的第 {i} 集").into(),
                ..Default::default()
            })
            .collect(),
    );
    settle();
    close(-page.app.get_chip_scroll(), 3_000., "没报之前不动");
    page.app.global::<DetailFeed>().set_strip_token(1);
    settle();
    close(
        -page.app.get_chip_scroll(),
        page.chip_scroll(120),
        "滚回当前项",
    );
    page.check_chips(120);
    assert_eq!(
        page.chips.row_data(120).map(|r| r.title.to_string()),
        Some("另一条的第 120 集".to_owned())
    );
}

#[test]
fn play_all_strip_follows_current_and_reuses_slots() {
    i_slint_backend_testing::init_no_event_loop();
    let count = |rows: usize| {
        let page = page(rows, false);
        let ui = page.app.global::<PlayAll>();
        for current in 0..20 {
            ui.set_current(current);
            ui.set_scroll_token(current + 1);
            settle();
        }
        page.play.rows(0).row_count()
    };
    let (few, many) = (count(20), count(500));
    assert!(few.abs_diff(many) <= 2, "{few} 对 {many}");
    assert!(many < 12, "{many}");

    let page = page(300, false);
    let ui = page.app.global::<PlayAll>();
    for (token, current) in [5, 80, 81, 299, 12, 0].into_iter().enumerate() {
        ui.set_current(i32::try_from(current).expect("下标"));
        ui.set_scroll_token(i32::try_from(token + 1).expect("序号"));
        settle();
        page.check_play(current);
    }
}

#[test]
fn related_list_instance_count_does_not_grow_with_the_list() {
    i_slint_backend_testing::init_no_event_loop();
    let count = |rows: usize| {
        let page = page(rows, false);
        for step in 0..20 {
            page.scroll_related(90. * step as f32);
        }
        page.related.rows(0).row_count()
    };
    let (few, many) = (count(20), count(500));
    assert!(few.abs_diff(many) <= 2, "{few} 对 {many}");
    assert!(many < 15, "{many}");
}

#[test]
fn related_list_recycled_slots_answer_for_the_row_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    let page = page(200, false);
    page.check_related();
    for step in 1..25 {
        page.scroll_related(170. * step as f32);
        page.check_related();
    }
    page.scroll_related(0.);
    page.check_related();
}

#[test]
fn episode_panel_restores_position_and_reuses_slots() {
    i_slint_backend_testing::init_no_event_loop();
    let count = |rows: usize| {
        let page = page(rows, false);
        for step in 0..20 {
            page.open_episodes(130. * step as f32);
        }
        page.episodes.rows(0).row_count()
    };
    let (few, many) = (count(20), count(500));
    assert!(few.abs_diff(many) <= 2, "{few} 对 {many}");
    assert!(many < 20, "{many}");

    let page = page(500, false);
    for offset in [0., 700., 701., 20_000., 3_000., 26_000., 0.] {
        page.open_episodes(offset);
        page.check_episodes(offset);
    }
}

#[test]
fn episode_panel_opens_at_current() {
    i_slint_backend_testing::init_no_event_loop();
    let page = page(500, false);
    let ui = page.app.global::<Episodes>();
    // `saved-scroll-y` 为正：头一次打开，按当前集定位（当前行在上三分之一处）。
    for current in [0, 250, 499] {
        ui.set_panel_open(false);
        settle();
        ui.set_current(current);
        ui.set_saved_scroll_y(1.);
        ui.set_panel_open(true);
        settle();
        let height = PANEL_HEIGHT - PANEL_HEAD;
        let offset = current as f32 * EPISODE_ROW - height / 3.;
        page.check_episodes(offset);
        assert!(
            shown(&page.episodes.spots(0))
                .iter()
                .any(|s| s.0 == usize::try_from(current).expect("下标"))
        );
    }
}
