//! 番剧 / 影视、索引、订阅、直播分区、离线缓存这几处网格与追番时间表横条的虚拟化
//! （#938）。用真实的页面组件，验证 20 条与 500 条时实例化的卡片数基本相同、槽位换了
//! 数据之后点到的仍是眼前那一张。
//!
//! 页面里的布局常量（顶栏多高、左右留白多少）不在这里重抄一遍：先在第一张卡片上点一圈
//! 找到它的左上角，之后的位置都由槽位的坐标和 `arrange` 报来的可见区推出来。
#![allow(clippy::expect_used)]

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use slint::platform::WindowEvent;
use slint::{ComponentHandle, LogicalPosition, Model, ModelRc, VecModel, Window};
use virtual_list::{Config, Sizing};

slint::slint! {
    #[edition = "1.19"]
    import { PgcPage, PgcFeed } from "../../ui/pgc_page.slint";
    import { PgcIndexPage, PgcIndex } from "../../ui/pgc_index.slint";
    import { SubPage, Sub } from "../../ui/sub_page.slint";
    import { LiveAreaPage, LiveTags } from "../../ui/live_area.slint";
    import { OfflineCachePage, OfflineCache } from "../../ui/offline_cache.slint";
    export { PgcFeed, PgcCard, PgcSlots, PgcTabView, TimelineDayView } from "../../ui/pgc_page.slint";
    export { PgcIndex, PgcIndexView } from "../../ui/pgc_index.slint";
    export { Sub, SubCard } from "../../ui/sub_page.slint";
    export { LiveTags, LiveTagItem } from "../../ui/live_area.slint";
    export { OfflineCache, CacheCard } from "../../ui/offline_cache.slint";
    export { FeedPhase, FooterPhase } from "../../ui/feed_grid.slint";
    export { SlotExtent, SlotSize, SlotSpot, SlotView } from "../../ui/virtual_list.slint";

    export component PgcTest inherits Window {
        width: 400px;
        height: 700px;
        PgcPage {
            width: 400px;
            height: 700px;
            tab: PgcFeed.tabs[0];
            index: 0;
        }
    }

    export component PgcIndexTest inherits Window {
        width: 400px;
        height: 700px;
        PgcIndexPage { }
    }

    export component SubTest inherits Window {
        width: 400px;
        height: 700px;
        SubPage { }
    }

    export component LiveAreaTest inherits Window {
        width: 400px;
        height: 700px;
        LiveAreaPage { }
    }

    export component OfflineTest inherits Window {
        width: 400px;
        height: 700px;
        OfflineCachePage { }
    }
}

// 同 `qa/slots.rs`：把 `src/slots.rs` 再编一份挂在本模块下。
#[path = "../slots.rs"]
#[allow(clippy::duplicate_mod, clippy::module_inception, dead_code)]
mod slots;

const WIDTH: f32 = 400.;
const HEIGHT: f32 = 700.;

fn advance() {
    for _ in 0..4 {
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(16));
    }
}

fn grid_config() -> Config {
    Config {
        sizing: Sizing::Fixed(200.),
        lanes: 2,
        spacing: 0.,
        cross_spacing: 0.,
        overscan: 300.,
    }
}

/// 直播分区宫格的排法，同 `feeds::live_area::area_grid_config`。
fn area_config() -> Config {
    Config {
        sizing: Sizing::Fixed(80.),
        lanes: 4,
        spacing: 10.,
        cross_spacing: 10.,
        overscan: 200.,
    }
}

/// 时间表横条的排法，同 `pgc::install`。
fn strip_config() -> Config {
    Config {
        sizing: Sizing::Fixed(96.),
        lanes: 1,
        spacing: 10.,
        cross_spacing: 0.,
        overscan: 300.,
    }
}

/// 一份列表和它的观察记录：界面最近一次报来的可见区、点卡片时回调报上来的条目。
struct Probe<T: Clone + 'static> {
    list: Rc<slots::SlotList<T>>,
    view: Rc<RefCell<Option<SlotView>>>,
    picked: Rc<RefCell<Vec<i32>>>,
    /// 竖向：滚动区顶边的窗口 y；横向：滚动区左边的窗口 x。先 [`Self::calibrate`]。
    origin: Cell<f32>,
    /// 横向时点在哪个 y。`None` 是竖向列表。
    row_y: Option<f32>,
}

impl<T: Clone + 'static> Probe<T> {
    fn new(list: Rc<slots::SlotList<T>>, row_y: Option<f32>) -> Self {
        Self {
            list,
            view: Rc::default(),
            picked: Rc::default(),
            origin: Cell::new(0.),
            row_y,
        }
    }

    /// 包一层 `arrange`，顺手记下可见区。
    fn arrange(&self) -> impl Fn(SlotView, bool) -> f32 + 'static {
        let list = self.list.clone();
        let seen = self.view.clone();
        move |view, fresh| {
            if view.extent > 0. {
                *seen.borrow_mut() = Some(view.clone());
            }
            list.arrange(&view, fresh)
        }
    }

    /// 回调报上来的条目记到 `picked`。
    fn recorder(&self) -> impl Fn(i32) + 'static {
        let out = self.picked.clone();
        move |index| out.borrow_mut().push(index)
    }

    fn view(&self) -> SlotView {
        self.view.borrow().clone().expect("界面报过可见区")
    }

    fn instances(&self) -> usize {
        self.list.rows(0).row_count()
    }

    /// 眼下摆着的槽位，按第几条排。
    fn shown(&self) -> Vec<(usize, SlotSpot)> {
        let mut out: Vec<(usize, SlotSpot)> = self
            .list
            .spots(0)
            .iter()
            .filter_map(|s| Some((usize::try_from(s.index).ok()?, s)))
            .collect();
        out.sort_by_key(|s| s.0);
        out
    }

    /// 第一条在副轴上点哪（竖向是 x，横向是 y）。
    fn cross_at(&self, spot: &SlotSpot) -> f32 {
        match self.row_y {
            Some(y) => y,
            None => {
                // 网格占位水平居中，左右各差不到半个列距；点格子偏左一点的地方。
                let view = self.view();
                (WIDTH - view.cross) / 2. + spot.cross + spot.cross_size * 0.4
            }
        }
    }

    fn point(&self, main: f32, cross: f32) -> (f32, f32) {
        if self.row_y.is_some() {
            (main, cross)
        } else {
            (cross, main)
        }
    }

    /// 在第一条上从起点往主轴方向逐点点过去，第一次点中它时就是它的起边。要在它露着
    /// 的时候调。
    fn calibrate(&self, window: &Window) {
        let first = self
            .shown()
            .into_iter()
            .find(|s| s.0 == 0)
            .expect("第一条摆着")
            .1;
        let cross = self.cross_at(&first);
        let span = if self.row_y.is_some() { WIDTH } else { HEIGHT };
        let mut at = 0.;
        while at < span {
            self.picked.borrow_mut().clear();
            let (x, y) = self.point(at, cross);
            super::click(window, x, y);
            if self.picked.borrow().first() == Some(&0) {
                // 起边在窗口里的位置 = 滚动区起边 - 可见区在列表里的位置 + 槽位位置。
                self.origin.set(at + self.view().offset - first.main);
                return;
            }
            at += 2.;
        }
        panic!("没点中第一条");
    }

    /// 点可见区里每一张卡，收到的必须就是它；摆着的条目中间不能缺。
    fn check(&self, window: &Window) {
        let view = self.view();
        let spots = self.shown();
        assert!(!spots.is_empty());
        assert!(
            spots.windows(2).all(|w| w[0].0 + 1 == w[1].0),
            "中间缺了：{spots:?}"
        );
        let start = self.origin.get() - view.offset;
        let mut clicked = 0;
        for (index, spot) in &spots {
            // 卡片沿主轴的 0.4 处：格高含着下面的缝，点在缝上会落空。
            let main = start + spot.main + view.fixed_size * 0.4;
            if !(self.origin.get() + 2.0..self.origin.get() + view.extent - 2.).contains(&main) {
                continue;
            }
            let (x, y) = self.point(main, self.cross_at(spot));
            self.picked.borrow_mut().clear();
            super::click(window, x, y);
            let expected = i32::try_from(*index).expect("行号");
            assert_eq!(
                *self.picked.borrow(),
                [expected],
                "点 ({x}, {y})，可见区 {view:?}，{spots:?}"
            );
            clicked += 1;
        }
        assert!(clicked > 0, "{view:?}，{spots:?}");
    }
}

/// 在 `(x, y)` 处滚一下滚轮，等它排好。`dx` / `dy` 是内容要往前走多远。
fn wheel(window: &Window, x: f32, y: f32, dx: f32, dy: f32) {
    window.dispatch_event(WindowEvent::PointerScrolled {
        position: LogicalPosition::new(x, y),
        delta_x: -dx,
        delta_y: -dy,
    });
    advance();
}

/// 一页的通用操作：怎么建、怎么滚。
trait Harness {
    type Row: Clone + 'static;
    fn window(&self) -> &Window;
    fn probe(&self) -> &Probe<Self::Row>;
    /// 在列表上滚 `distance`（负数往回）。
    fn scroll(&self, distance: f32) {
        wheel(self.window(), WIDTH / 2., HEIGHT * 0.7, 0., distance);
    }
}

/// 20、100、500 条各滚 20 下：500 条实例化的卡片数与 100 条基本相同，也不比一屏多出
/// 多少（`cap`）。20 条在一些页上不满一屏，全摆出来也比 500 条少，只要求不更多。
fn instances_stay_flat<H: Harness>(
    build: impl Fn(usize) -> H,
    step: f32,
    slack: usize,
    cap: usize,
) {
    let count = |rows: usize| {
        let page = build(rows);
        for _ in 0..20 {
            page.scroll(step);
        }
        page.probe().instances()
    };
    let (few, some, many) = (count(20), count(100), count(500));
    assert!(few <= many, "{few} 对 {many}");
    assert!(some.abs_diff(many) <= slack, "{some} 对 {many}");
    assert!(many <= cap, "{many}");
}

/// 往下滚一段查一次，跳回顶上再查；每次点到的都得是眼前那一张。
fn recycled_cells_answer<H: Harness>(page: &H, step: f32) {
    let probe = page.probe();
    probe.calibrate(page.window());
    probe.check(page.window());
    for _ in 0..25 {
        page.scroll(step);
        probe.check(page.window());
    }
    page.scroll(-1_000_000.);
    probe.check(page.window());
}

// ---------------------------------------------------------------- 番剧 / 影视

fn pgc_card(id: usize) -> PgcCard {
    PgcCard {
        title: format!("第 {id} 部").into(),
        // 点卡片报的是季 id：第几条加一（0 表示没有）。
        season_id: i32::try_from(id + 1).expect("id"),
        ..Default::default()
    }
}

struct PgcHarness {
    app: PgcTest,
    grid: Probe<PgcCard>,
    strip: Probe<PgcCard>,
}

impl Harness for PgcHarness {
    type Row = PgcCard;
    fn window(&self) -> &Window {
        self.app.window()
    }
    fn probe(&self) -> &Probe<PgcCard> {
        &self.grid
    }
}

/// 时间表横条里卡片的 y：时间表在页顶下 8，卡片行在它的标题与胶囊行下面 92。
const STRIP_Y: f32 = 8. + 48. + 44. + 50.;

fn pgc_page(count: usize, episodes: usize) -> PgcHarness {
    let app = PgcTest::new().expect("创建测试窗口");
    // 网格与横条的总长各放一个模型，分开报。
    let grid_extent = Rc::new(VecModel::from(vec![SlotExtent::default()]));
    let strip_extent = Rc::new(VecModel::from(vec![SlotExtent::default()]));
    let publish = grid_extent.clone();
    let grid = Probe::new(
        Rc::new(slots::SlotList::new(
            grid_config(),
            1,
            |_: &PgcCard| 0,
            move |e| {
                publish.set_row_data(0, e);
            },
        )),
        None,
    );
    let publish = strip_extent.clone();
    let strip = Probe::new(
        Rc::new(slots::SlotList::new(
            strip_config(),
            1,
            |_: &PgcCard| 0,
            move |e| {
                publish.set_row_data(0, e);
            },
        )),
        Some(STRIP_Y),
    );
    let ui = app.global::<PgcFeed>();
    let set = |l: &slots::SlotList<PgcCard>| PgcSlots {
        rows: l.rows(0),
        spots: l.spots(0),
    };
    ui.set_grids(ModelRc::new(VecModel::from(vec![set(&grid.list)])));
    ui.set_strips(ModelRc::new(VecModel::from(vec![set(&strip.list)])));
    ui.set_grid_extents(grid_extent.into());
    ui.set_strip_extents(strip_extent.into());
    let arrange = grid.arrange();
    ui.on_arrange_grid(move |_, view, fresh| arrange(view, fresh));
    let arrange = strip.arrange();
    ui.on_arrange_strip(move |_, view, fresh| arrange(view, fresh));
    let grid_picked = grid.recorder();
    let strip_picked = strip.recorder();
    // 季 id 是第几条加一；分集 id 只有横条的卡有，用来分清点的是哪一边。
    ui.on_open(move |season, ep| {
        if ep > 0 {
            strip_picked(season - 1);
        } else {
            grid_picked(season - 1);
        }
    });

    let day_cards: Vec<PgcCard> = (0..episodes)
        .map(|id| PgcCard {
            ep_id: 1,
            ..pgc_card(id)
        })
        .collect();
    let days = vec![TimelineDayView {
        label: "12-15 今天".into(),
        episodes: ModelRc::new(VecModel::from(day_cards.clone())),
    }];
    ui.set_tabs(ModelRc::new(VecModel::from(vec![PgcTabView {
        visited: true,
        has_timeline: episodes > 0,
        phase: FeedPhase::Ready,
        footer: FooterPhase::End,
        items: grid.list.source(),
        timeline_phase: FeedPhase::Ready,
        days: ModelRc::new(VecModel::from(days)),
        timeline_token: 1,
        ..Default::default()
    }])));
    app.show().expect("显示测试窗口");
    advance();
    grid.list.extend((0..count).map(pgc_card));
    strip.list.extend(day_cards);
    advance();
    PgcHarness { app, grid, strip }
}

#[test]
fn pgc_grid_instance_count_does_not_grow() {
    i_slint_backend_testing::init_no_event_loop();
    instances_stay_flat(|rows| pgc_page(rows, 0), 150., 3, 30);
}

#[test]
fn pgc_grid_recycled_cells_answer_for_the_card_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    let page = pgc_page(500, 0);
    recycled_cells_answer(&page, 430.);
}

/// 时间表横条：滚轮横着滚。
struct StripHarness(PgcHarness);

impl Harness for StripHarness {
    type Row = PgcCard;
    fn window(&self) -> &Window {
        self.0.app.window()
    }
    fn probe(&self) -> &Probe<PgcCard> {
        &self.0.strip
    }
    fn scroll(&self, distance: f32) {
        wheel(self.window(), WIDTH / 2., STRIP_Y, distance, 0.);
    }
}

#[test]
fn pgc_timeline_strip_instance_count_does_not_grow() {
    i_slint_backend_testing::init_no_event_loop();
    instances_stay_flat(|rows| StripHarness(pgc_page(6, rows)), 90., 2, 12);
}

#[test]
fn pgc_timeline_strip_recycled_cards_answer_for_the_card_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    let page = StripHarness(pgc_page(6, 300));
    recycled_cells_answer(&page, 230.);
}

// ---------------------------------------------------------------- 番剧索引

struct IndexHarness {
    app: PgcIndexTest,
    grid: Probe<PgcCard>,
}

impl Harness for IndexHarness {
    type Row = PgcCard;
    fn window(&self) -> &Window {
        self.app.window()
    }
    fn probe(&self) -> &Probe<PgcCard> {
        &self.grid
    }
}

fn index_page(count: usize) -> IndexHarness {
    let app = PgcIndexTest::new().expect("创建测试窗口");
    let extent = Rc::new(VecModel::from(vec![SlotExtent::default()]));
    let publish = extent.clone();
    let grid = Probe::new(
        Rc::new(slots::SlotList::new(
            grid_config(),
            1,
            |_: &PgcCard| 0,
            move |e| {
                publish.set_row_data(0, e);
            },
        )),
        None,
    );
    let ui = app.global::<PgcIndex>();
    ui.set_grids(ModelRc::new(VecModel::from(vec![PgcSlots {
        rows: grid.list.rows(0),
        spots: grid.list.spots(0),
    }])));
    ui.set_grid_extents(extent.into());
    let arrange = grid.arrange();
    ui.on_arrange(move |_, view, fresh| arrange(view, fresh));
    let picked = grid.recorder();
    ui.on_open(move |season, _| picked(season - 1));
    ui.set_tabs(ModelRc::new(VecModel::from(vec![PgcIndexView {
        cond_phase: FeedPhase::Ready,
        phase: FeedPhase::Ready,
        footer: FooterPhase::End,
        items: grid.list.source(),
        ..Default::default()
    }])));
    app.show().expect("显示测试窗口");
    advance();
    grid.list.extend((0..count).map(pgc_card));
    advance();
    IndexHarness { app, grid }
}

#[test]
fn pgc_index_instance_count_does_not_grow() {
    i_slint_backend_testing::init_no_event_loop();
    instances_stay_flat(index_page, 150., 5, 30);
}

#[test]
fn pgc_index_recycled_cells_answer_for_the_card_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    let page = index_page(500);
    recycled_cells_answer(&page, 430.);
}

// ---------------------------------------------------------------- 订阅

struct SubHarness {
    app: SubTest,
    grid: Probe<SubCard>,
}

impl Harness for SubHarness {
    type Row = SubCard;
    fn window(&self) -> &Window {
        self.app.window()
    }
    fn probe(&self) -> &Probe<SubCard> {
        &self.grid
    }
}

fn sub_page(count: usize) -> SubHarness {
    let app = SubTest::new().expect("创建测试窗口");
    let weak = app.as_weak();
    let grid = Probe::new(
        Rc::new(slots::SlotList::new(
            grid_config(),
            1,
            |_: &SubCard| 0,
            move |e| {
                if let Some(app) = weak.upgrade() {
                    app.global::<Sub>().set_extent(e);
                }
            },
        )),
        None,
    );
    let ui = app.global::<Sub>();
    ui.set_items(grid.list.source());
    ui.set_slots(grid.list.rows(0));
    ui.set_spots(grid.list.spots(0));
    ui.on_arrange(grid.arrange());
    ui.on_clicked(grid.recorder());
    ui.set_phase(FeedPhase::Ready);
    ui.set_footer(FooterPhase::End);
    app.show().expect("显示测试窗口");
    advance();
    grid.list.extend((0..count).map(|id| SubCard {
        title: format!("第 {id} 个").into(),
        ..Default::default()
    }));
    advance();
    SubHarness { app, grid }
}

#[test]
fn sub_instance_count_does_not_grow() {
    i_slint_backend_testing::init_no_event_loop();
    instances_stay_flat(sub_page, 150., 5, 30);
}

#[test]
fn sub_recycled_cells_answer_for_the_card_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    let page = sub_page(500);
    recycled_cells_answer(&page, 430.);
}

// ---------------------------------------------------------------- 直播分区

struct LiveAreaHarness {
    app: LiveAreaTest,
    grid: Probe<LiveTagItem>,
}

impl Harness for LiveAreaHarness {
    type Row = LiveTagItem;
    fn window(&self) -> &Window {
        self.app.window()
    }
    fn probe(&self) -> &Probe<LiveTagItem> {
        &self.grid
    }
}

fn live_area_page(count: usize) -> LiveAreaHarness {
    let app = LiveAreaTest::new().expect("创建测试窗口");
    let weak = app.as_weak();
    let grid = Probe::new(
        Rc::new(slots::SlotList::new(
            area_config(),
            1,
            |_: &LiveTagItem| 0,
            move |e| {
                if let Some(app) = weak.upgrade() {
                    app.global::<LiveTags>().set_extent(e);
                }
            },
        )),
        None,
    );
    let ui = app.global::<LiveTags>();
    ui.set_items(grid.list.source());
    ui.set_slots(grid.list.rows(0));
    ui.set_spots(grid.list.spots(0));
    ui.on_arrange(grid.arrange());
    ui.on_tap_item(grid.recorder());
    ui.set_phase(FeedPhase::Ready);
    ui.set_groups(ModelRc::new(VecModel::from(vec!["全部".into()])));
    app.show().expect("显示测试窗口");
    advance();
    grid.list.extend((0..count).map(|id| LiveTagItem {
        name: format!("分区 {id}").into(),
        ..Default::default()
    }));
    advance();
    LiveAreaHarness { app, grid }
}

#[test]
fn live_area_instance_count_does_not_grow() {
    i_slint_backend_testing::init_no_event_loop();
    instances_stay_flat(live_area_page, 90., 8, 60);
}

#[test]
fn live_area_recycled_cells_answer_for_the_cell_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    let page = live_area_page(500);
    recycled_cells_answer(&page, 230.);
}

// ---------------------------------------------------------------- 离线缓存

struct OfflineHarness {
    app: OfflineTest,
    grid: Probe<CacheCard>,
}

impl Harness for OfflineHarness {
    type Row = CacheCard;
    fn window(&self) -> &Window {
        self.app.window()
    }
    fn probe(&self) -> &Probe<CacheCard> {
        &self.grid
    }
}

fn offline_page(count: usize) -> OfflineHarness {
    let app = OfflineTest::new().expect("创建测试窗口");
    let weak = app.as_weak();
    let grid = Probe::new(
        Rc::new(slots::SlotList::new(
            grid_config(),
            1,
            |_: &CacheCard| 0,
            move |e| {
                if let Some(app) = weak.upgrade() {
                    app.global::<OfflineCache>().set_extent(e);
                }
            },
        )),
        None,
    );
    let ui = app.global::<OfflineCache>();
    ui.set_items(grid.list.source());
    ui.set_slots(grid.list.rows(0));
    ui.set_spots(grid.list.spots(0));
    ui.on_arrange(grid.arrange());
    ui.on_clicked(grid.recorder());
    ui.set_loading(false);
    app.show().expect("显示测试窗口");
    advance();
    grid.list.extend((0..count).map(|id| CacheCard {
        title: format!("第 {id} 条").into(),
        ..Default::default()
    }));
    advance();
    OfflineHarness { app, grid }
}

#[test]
fn offline_cache_instance_count_does_not_grow() {
    i_slint_backend_testing::init_no_event_loop();
    instances_stay_flat(offline_page, 150., 5, 30);
}

#[test]
fn offline_cache_recycled_cells_answer_for_the_card_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    let page = offline_page(500);
    recycled_cells_answer(&page, 430.);
}
