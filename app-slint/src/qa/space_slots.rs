//! UP 主空间一带的网格 / 列表虚拟化（#938）：用真实的页面组件，验证 20 条与 500 条时
//! 实例化的槽位数基本相同、槽位换了数据之后点到的仍是眼前那一张，以及投稿「定位」按
//! 虚拟化核心的排法给位置。
//!
//! 覆盖三种接法：和资料卡共用整页滚动的标签内容（投稿、专栏、追番、课堂），套在
//! `SubGrid` / `UserGrid` 里的全量页（投币点赞，网页投稿、投稿搜索、合集同此；充电排行，
//! 大航海同此），以及勋章墙弹框里的 `Flickable`。
#![allow(clippy::expect_used)]

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use slint::platform::WindowEvent;
use slint::{ComponentHandle, LogicalPosition, Model};
use virtual_list::{Config, Sizing};

slint::slint! {
    #[edition = "1.19"]
    import { SpaceVideoBody } from "../../ui/space_video.slint";
    import { SpacePostsBody } from "../../ui/space_posts.slint";
    import { SpaceTabsBody } from "../../ui/space_tabs.slint";
    import { SpaceArcPage } from "../../ui/space_home.slint";
    import { UpowerRankPage, MedalWallLayer } from "../../ui/space_rank.slint";
    import { GridMetrics } from "../../ui/fav_page.slint";
    import { MediaAnimation } from "../../ui/media_image.slint";
    import { ScrollView } from "std-widgets.slint";
    export { SpaceVideo, SpaceVideoCard } from "../../ui/space_video.slint";
    export { SpacePosts } from "../../ui/space_posts.slint";
    export { SpaceTabs } from "../../ui/space_tabs.slint";
    export { SpaceArc, SpaceHomeCard } from "../../ui/space_home.slint";
    export { SpaceUpower, SpaceMedalWall, UpowerRow, MedalWallRow } from "../../ui/space_rank.slint";
    export { FavItemCard } from "../../ui/fav_page.slint";
    export { SubCard } from "../../ui/sub_page.slint";
    export { FeedPhase } from "../../ui/feed_grid.slint";
    export { SlotExtent, SlotSize, SlotSpot, SlotView } from "../../ui/virtual_list.slint";

    // 空间页的样子：上面一段资料卡（这里是空白）与标签内容共用一条滚动。`which`：0 投稿、
    // 1 专栏（专栏 / 音频 / 漫画）、2 追番 / 课堂。
    export component BodyTest inherits Window {
        width: 400px;
        height: 600px;
        in property <int> which;
        // 封面网格的版式，与页面里用的同一份，测试按它算点哪里。
        m := GridMetrics {
            w: 400px;
        }
        out property <length> cover-left: m.pad + m.margin;
        out property <int> cover-cols: m.cols;
        out property <length> cover-row: m.cell-h + m.gap-y;
        out property <length> cover-top: m.top;
        out property <length> scroll: sv.content-y;
        property <length> body-h: which == 0 ? video.body-h : which == 1 ? posts.body-h : tabs.body-h;
        sv := ScrollView {
            width: 400px;
            height: 600px;
            content-height: col.preferred-height;
            col := VerticalLayout {
                width: 400px;
                alignment: start;
                Rectangle {
                    height: 100px;
                }
                Rectangle {
                    height: max(240px, root.body-h);
                    video := SpaceVideoBody {
                        width: 400px;
                        height: parent.height;
                        w: 400px;
                        visible: root.which == 0;
                        viewport: MediaAnimation.clip-area(root.which == 0, sv.absolute-position.x, sv.absolute-position.y, sv.visible-width, sv.visible-height);
                        moved(distance) => {
                            sv.content-y -= distance;
                        }
                    }
                    posts := SpacePostsBody {
                        width: 400px;
                        height: parent.height;
                        w: 400px;
                        visible: root.which == 1;
                        viewport: MediaAnimation.clip-area(root.which == 1, sv.absolute-position.x, sv.absolute-position.y, sv.visible-width, sv.visible-height);
                        moved(distance) => {
                            sv.content-y -= distance;
                        }
                    }
                    tabs := SpaceTabsBody {
                        width: 400px;
                        height: parent.height;
                        w: 400px;
                        visible: root.which == 2;
                        viewport: MediaAnimation.clip-area(root.which == 2, sv.absolute-position.x, sv.absolute-position.y, sv.visible-width, sv.visible-height);
                        moved(distance) => {
                            sv.content-y -= distance;
                        }
                    }
                }
            }
        }
    }

    // 自己滚的全量页：网格套在 `SubGrid` / `UserGrid` 里。
    export component ArcTest inherits Window {
        width: 400px;
        height: 600px;
        m := GridMetrics {
            w: 400px;
        }
        out property <length> cover-left: m.pad + m.margin;
        SpaceArcPage {
            width: 400px;
            height: 600px;
        }
    }

    export component UpowerTest inherits Window {
        width: 400px;
        height: 600px;
        UpowerRankPage {
            width: 400px;
            height: 600px;
        }
    }

    export component MedalTest inherits Window {
        width: 400px;
        height: 600px;
        MedalWallLayer {
            width: 400px;
            height: 600px;
        }
    }
}

// 同 `qa/slots.rs`：把 `src/slots.rs` 再编一份挂在本模块下。
#[path = "../slots.rs"]
#[allow(clippy::duplicate_mod, clippy::module_inception, dead_code)]
mod slots;

/// 同 `space::grid_slots`（那份发布到主窗口的全局，这里是测试窗口的）。
fn grid<T: Clone + 'static>(publish: impl Fn(SlotExtent) + 'static) -> Rc<slots::SlotList<T>> {
    Rc::new(slots::SlotList::new(
        Config {
            sizing: Sizing::Fixed(200.),
            lanes: 1,
            spacing: 0.,
            cross_spacing: 0.,
            overscan: 600.,
        },
        1,
        |_: &T| 0,
        publish,
    ))
}

/// 标签内容里列表上方那段资料卡的高度（`BodyTest`）。
const HEADER: f32 = 100.;
/// 全量页标题栏的高度（`TopBar`）。
const TOP_BAR: f32 = 52.;

fn advance(ms: u64) {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
}

fn settle() {
    for _ in 0..4 {
        advance(16);
    }
}

/// 一个列表的探针：数据、界面最近报来的可见区，以及点到了第几条。
struct Probe<T: Clone + 'static, C: ComponentHandle> {
    app: C,
    list: Rc<slots::SlotList<T>>,
    /// 界面最近一次报来的 `SlotView.offset`：可见区顶边在列表里的位置。
    offset: Rc<Cell<f32>>,
    clicked: Rc<RefCell<Vec<i32>>>,
    name: fn(&T) -> String,
    /// 可见区的上下边与条目左边（窗口坐标），以及在条目里往右、往下点多远。
    top: f32,
    bottom: f32,
    left: f32,
    poke: (f32, f32),
}

impl<T: Clone + 'static, C: ComponentHandle> Probe<T, C> {
    /// 接上 `arrange`：记下可见区，再交给 `SlotList`。
    fn arrange(
        list: &Rc<slots::SlotList<T>>,
        offset: &Rc<Cell<f32>>,
    ) -> impl Fn(SlotView, bool) -> f32 + 'static {
        let (list, offset) = (list.clone(), offset.clone());
        move |view, fresh| {
            if view.extent > 0. {
                offset.set(view.offset);
            }
            list.arrange(&view, fresh)
        }
    }

    fn clicker(clicked: &Rc<RefCell<Vec<i32>>>) -> impl Fn(i32) + 'static {
        let clicked = clicked.clone();
        move |index| clicked.borrow_mut().push(index)
    }

    fn instances(&self) -> usize {
        self.list.rows(0).row_count()
    }

    /// 在可见区中间滚一下滚轮（正数往下）。
    fn wheel(&self, dy: f32) {
        self.app
            .window()
            .dispatch_event(WindowEvent::PointerScrolled {
                position: LogicalPosition::new(200., f32::midpoint(self.top, self.bottom)),
                delta_x: 0.,
                delta_y: -dy,
            });
        advance(200);
        settle();
    }

    /// 摆着的每个槽位，数据都得是它报的那一条；可见区里每一张都点一下，收到的行号必须
    /// 就是那一张。
    fn check(&self) {
        let rows = self.list.rows(0);
        let spots = self.list.spots(0);
        let mut shown = Vec::new();
        for slot in 0..spots.row_count() {
            let spot = spots.row_data(slot).expect("槽位位置");
            let Ok(index) = usize::try_from(spot.index) else {
                continue;
            };
            let row = rows.row_data(slot).expect("槽位数据");
            assert_eq!((self.name)(&row), index.to_string(), "槽位 {slot}");
            shown.push((index, spot));
        }
        shown.sort_by_key(|s| s.0);
        assert!(
            shown.windows(2).all(|w| w[0].0 + 1 == w[1].0),
            "中间缺了：{shown:?}"
        );
        let mut clicked = 0;
        for (index, spot) in &shown {
            let y = self.top + spot.main - self.offset.get() + self.poke.1;
            if !(self.top..self.bottom - 4.).contains(&y) {
                continue;
            }
            let x = self.left + spot.cross + self.poke.0;
            self.clicked.borrow_mut().clear();
            super::click(self.app.window(), x, y);
            let expected = i32::try_from(*index).expect("行号");
            assert_eq!(
                *self.clicked.borrow(),
                [expected],
                "点 ({x}, {y})，可见区顶在列表的 {}",
                self.offset.get()
            );
            clicked += 1;
        }
        assert!(clicked > 0, "可见区里没有可点的：{shown:?}");
    }

    /// 一路往下滚，每一步都核对一遍；返回途中实例化过的槽位数。
    fn walk(&self, steps: usize) -> usize {
        self.check();
        let mut moved = false;
        for _ in 0..steps {
            let before = self.offset.get();
            self.wheel(450.);
            moved |= self.offset.get() > before;
            self.check();
        }
        assert!(moved, "滚不动");
        self.instances()
    }
}

fn video_card(i: usize) -> SpaceVideoCard {
    SpaceVideoCard {
        title: i.to_string().into(),
        ..Default::default()
    }
}

fn home_card(i: usize) -> SpaceHomeCard {
    SpaceHomeCard {
        title: i.to_string().into(),
        ..Default::default()
    }
}

/// 投稿网格（`CoverSlots`，与资料卡共用滚动）。
fn video(count: usize) -> Probe<SpaceVideoCard, BodyTest> {
    let app = BodyTest::new().expect("创建测试窗口");
    app.set_which(0);
    let weak = app.as_weak();
    let list = grid(move |extent| {
        if let Some(app) = weak.upgrade() {
            app.global::<SpaceVideo>().set_slot_extent(extent);
        }
    });
    let offset = Rc::new(Cell::new(0.));
    let clicked = Rc::new(RefCell::new(Vec::new()));
    let ui = app.global::<SpaceVideo>();
    ui.set_supported(true);
    ui.set_phase(FeedPhase::Ready);
    ui.set_items(list.source());
    ui.set_slots(list.rows(0));
    ui.set_spots(list.spots(0));
    ui.on_arrange(Probe::<SpaceVideoCard, BodyTest>::arrange(&list, &offset));
    ui.on_clicked(Probe::<SpaceVideoCard, BodyTest>::clicker(&clicked));
    app.show().expect("显示测试窗口");
    settle();
    list.extend((0..count).map(video_card));
    settle();
    // 列表上方：资料卡与「共N视频 · 播放全部 …… 排序」那一行（40）。
    let top_of_grid = HEADER + 40. + app.get_cover_top();
    let left = app.get_cover_left();
    Probe {
        app,
        list,
        offset,
        clicked,
        name: |c| c.title.to_string(),
        top: 0.,
        bottom: 600.,
        left,
        poke: (10., 10.),
    }
    .shifted(top_of_grid)
}

impl<T: Clone + 'static, C: ComponentHandle> Probe<T, C> {
    /// 与资料卡共用滚动时，`offset` 以列表顶为原点；列表顶在内容里的位置 `at` 已经算在
    /// 里面了，不用另外加。这里只核对一下：刚建出来、还没滚的时候列表顶就在 `at`。
    fn shifted(self, at: f32) -> Self {
        assert!(
            (self.offset.get() + at).abs() < 0.5,
            "列表顶应在 {at}，可见区顶在列表的 {}",
            self.offset.get()
        );
        self
    }
}

/// 专栏网格（`SlotArea`，行距算进格高）。
fn posts(count: usize) -> Probe<SpaceHomeCard, BodyTest> {
    let app = BodyTest::new().expect("创建测试窗口");
    app.set_which(1);
    let weak = app.as_weak();
    let list = grid(move |extent| {
        if let Some(app) = weak.upgrade() {
            app.global::<SpacePosts>().set_row_extent(extent);
        }
    });
    let offset = Rc::new(Cell::new(0.));
    let clicked = Rc::new(RefCell::new(Vec::new()));
    let ui = app.global::<SpacePosts>();
    ui.set_kind(0);
    ui.set_phase(FeedPhase::Ready);
    ui.set_rows(list.source());
    ui.set_row_slots(list.rows(0));
    ui.set_row_spots(list.spots(0));
    ui.on_arrange_rows(Probe::<SpaceHomeCard, BodyTest>::arrange(&list, &offset));
    ui.on_clicked(Probe::<SpaceHomeCard, BodyTest>::clicker(&clicked));
    app.show().expect("显示测试窗口");
    settle();
    ui.set_count(i32::try_from(count).expect("条数"));
    list.extend((0..count).map(home_card));
    settle();
    Probe {
        app,
        list,
        offset,
        clicked,
        name: |c| c.title.to_string(),
        top: 0.,
        bottom: 600.,
        left: 0.,
        poke: (10., 10.),
    }
    // 专栏顶上留 7。
    .shifted(HEADER + 7.)
}

/// 追番（`SlotArea`）或课堂（`CoverSlots`）。
fn tabs(kind: i32, count: usize) -> (Probe<SpaceHomeCard, BodyTest>, Rc<slots::SlotList<SubCard>>) {
    let app = BodyTest::new().expect("创建测试窗口");
    app.set_which(2);
    let weak = app.as_weak();
    let pgc = grid(move |extent| {
        if let Some(app) = weak.upgrade() {
            app.global::<SpaceTabs>().set_pgc_extent(extent);
        }
    });
    let weak = app.as_weak();
    let cheese: Rc<slots::SlotList<SubCard>> = grid(move |extent| {
        if let Some(app) = weak.upgrade() {
            app.global::<SpaceTabs>().set_cheese_extent(extent);
        }
    });
    let offset = Rc::new(Cell::new(0.));
    let clicked = Rc::new(RefCell::new(Vec::new()));
    let ui = app.global::<SpaceTabs>();
    ui.set_kind(kind);
    ui.set_phase(FeedPhase::Ready);
    ui.set_pgc(pgc.source());
    ui.set_pgc_slots(pgc.rows(0));
    ui.set_pgc_spots(pgc.spots(0));
    ui.set_cheese(cheese.source());
    ui.set_cheese_slots(cheese.rows(0));
    ui.set_cheese_spots(cheese.spots(0));
    let arrange_pgc = Probe::<SpaceHomeCard, BodyTest>::arrange(&pgc, &offset);
    let arrange_cheese = Probe::<SubCard, BodyTest>::arrange(&cheese, &offset);
    ui.on_arrange(move |which, view, fresh| {
        if which == 0 {
            arrange_pgc(view, fresh)
        } else {
            arrange_cheese(view, fresh)
        }
    });
    ui.on_clicked(Probe::<SpaceHomeCard, BodyTest>::clicker(&clicked));
    app.show().expect("显示测试窗口");
    settle();
    ui.set_count(i32::try_from(count).expect("条数"));
    if kind == 1 {
        pgc.extend((0..count).map(home_card));
    } else {
        cheese.extend((0..count).map(|i| SubCard {
            title: i.to_string().into(),
            ..Default::default()
        }));
    }
    settle();
    let probe = Probe {
        left: 0.,
        app,
        list: pgc,
        offset,
        clicked,
        name: |c| c.title.to_string(),
        top: 0.,
        bottom: 600.,
        poke: (10., 10.),
    };
    (probe, cheese)
}

/// 投币 / 点赞全量页（`SubGrid` 里的 `CoverSlots`）。
fn arc(count: usize) -> Probe<FavItemCard, ArcTest> {
    let app = ArcTest::new().expect("创建测试窗口");
    let weak = app.as_weak();
    let list = grid(move |extent| {
        if let Some(app) = weak.upgrade() {
            app.global::<SpaceArc>().set_slot_extent(extent);
        }
    });
    let offset = Rc::new(Cell::new(0.));
    let clicked = Rc::new(RefCell::new(Vec::new()));
    let ui = app.global::<SpaceArc>();
    ui.set_phase(FeedPhase::Ready);
    ui.set_items(list.source());
    ui.set_slots(list.rows(0));
    ui.set_spots(list.spots(0));
    ui.on_arrange(Probe::<FavItemCard, ArcTest>::arrange(&list, &offset));
    ui.on_clicked(Probe::<FavItemCard, ArcTest>::clicker(&clicked));
    app.show().expect("显示测试窗口");
    settle();
    list.extend((0..count).map(|i| FavItemCard {
        title: i.to_string().into(),
        ..Default::default()
    }));
    settle();
    let left = app.get_cover_left();
    Probe {
        app,
        list,
        offset,
        clicked,
        name: |c| c.title.to_string(),
        top: TOP_BAR,
        bottom: 600.,
        left,
        poke: (10., 10.),
    }
}

/// 充电排行（`UserGrid` 里的 `SlotArea`）。
fn upower(count: usize) -> Probe<UpowerRow, UpowerTest> {
    let app = UpowerTest::new().expect("创建测试窗口");
    let weak = app.as_weak();
    let list = grid(move |extent| {
        if let Some(app) = weak.upgrade() {
            app.global::<SpaceUpower>().set_slot_extent(extent);
        }
    });
    let offset = Rc::new(Cell::new(0.));
    let clicked = Rc::new(RefCell::new(Vec::new()));
    let ui = app.global::<SpaceUpower>();
    ui.set_phase(FeedPhase::Ready);
    ui.set_items(list.source());
    ui.set_slots(list.rows(0));
    ui.set_spots(list.spots(0));
    ui.on_arrange(Probe::<UpowerRow, UpowerTest>::arrange(&list, &offset));
    ui.on_clicked(Probe::<UpowerRow, UpowerTest>::clicker(&clicked));
    app.show().expect("显示测试窗口");
    settle();
    list.extend((0..count).map(|i| UpowerRow {
        name: i.to_string().into(),
        ..Default::default()
    }));
    settle();
    Probe {
        app,
        list,
        offset,
        clicked,
        name: |r| r.name.to_string(),
        top: TOP_BAR,
        bottom: 600.,
        left: 0.,
        poke: (200., 10.),
    }
}

/// 勋章墙（弹框里 `Flickable` 中的 `SlotArea`）。弹框宽 352、高 552，居中。
fn medal(count: usize) -> Probe<MedalWallRow, MedalTest> {
    let app = MedalTest::new().expect("创建测试窗口");
    let weak = app.as_weak();
    let list = grid(move |extent| {
        if let Some(app) = weak.upgrade() {
            app.global::<SpaceMedalWall>().set_slot_extent(extent);
        }
    });
    let offset = Rc::new(Cell::new(0.));
    let clicked = Rc::new(RefCell::new(Vec::new()));
    let ui = app.global::<SpaceMedalWall>();
    ui.set_shown(true);
    ui.set_items(list.source());
    ui.set_slots(list.rows(0));
    ui.set_spots(list.spots(0));
    ui.on_arrange(Probe::<MedalWallRow, MedalTest>::arrange(&list, &offset));
    ui.on_clicked(Probe::<MedalWallRow, MedalTest>::clicker(&clicked));
    app.show().expect("显示测试窗口");
    settle();
    list.extend((0..count).map(|i| MedalWallRow {
        name: i.to_string().into(),
        ..Default::default()
    }));
    advance(500);
    settle();
    Probe {
        app,
        list,
        offset,
        clicked,
        name: |r| r.name.to_string(),
        top: 24.,
        bottom: 576.,
        left: 24.,
        // 头像另有点按区，点行中间偏右。
        poke: (200., 30.),
    }
}

/// 20 条与 500 条一路滚到底附近，实例化的槽位数基本相同。
fn same_instances(few: usize, many: usize, what: &str) {
    assert!(many < 60, "{what}：500 条实例化了 {many} 个槽位");
    assert!(few.abs_diff(many) <= 20, "{what}：{few} 对 {many}");
}

#[test]
fn video_grid_recycles_and_locates() {
    i_slint_backend_testing::init_no_event_loop();
    let few = video(20).walk(3);
    let page = video(500);
    let many = page.walk(12);
    same_instances(few, many, "投稿");

    // 定位：核心给的位置就是那一张所在行的顶边，列数是界面报过去的。
    let cols = usize::try_from(page.app.get_cover_cols()).expect("列数");
    let row = page.app.get_cover_row();
    assert!(cols > 1, "测试宽度下应是多列：{cols}");
    for i in [0, 1, 37, 120, 499] {
        let expected = (i / cols) as f32 * row;
        assert!(
            (page.list.placement(i) - expected).abs() < 0.5,
            "第 {i} 张：{} 对 {expected}",
            page.list.placement(i)
        );
    }

    // 刷新：整批换掉后摆出来的都是新数据。
    page.list
        .set_vec((0..30).map(video_card).collect::<Vec<_>>());
    page.wheel(-100_000.);
    page.check();
}

#[test]
fn posts_rows_recycle() {
    i_slint_backend_testing::init_no_event_loop();
    let few = posts(20).walk(2);
    let many = posts(500).walk(12);
    same_instances(few, many, "专栏");
}

#[test]
fn bangumi_and_cheese_grids_recycle() {
    i_slint_backend_testing::init_no_event_loop();
    // 追番：网格左边留 12。
    let pgc = |count| {
        let (mut probe, _) = tabs(1, count);
        probe.left = 12.;
        probe.shifted(HEADER + 12.)
    };
    let few = pgc(20).walk(2);
    let many = pgc(500).walk(12);
    same_instances(few, many, "追番");

    // 课堂：卡片换成课堂的，探针也换过去。
    let cheese = |count| {
        let (probe, cheese) = tabs(2, count);
        let left = probe.app.get_cover_left();
        let top = HEADER + 7. + probe.app.get_cover_top();
        Probe {
            app: probe.app,
            list: cheese,
            offset: probe.offset,
            clicked: probe.clicked,
            name: |c: &SubCard| c.title.to_string(),
            top: 0.,
            bottom: 600.,
            left,
            poke: (10., 10.),
        }
        .shifted(top)
    };
    let few = cheese(20).walk(2);
    let many = cheese(500).walk(12);
    same_instances(few, many, "课堂");
}

#[test]
fn full_page_grids_recycle() {
    i_slint_backend_testing::init_no_event_loop();
    let few = arc(20).walk(2);
    let many = arc(500).walk(12);
    same_instances(few, many, "投币点赞");

    let few = upower(20).walk(1);
    let many = upower(500).walk(12);
    same_instances(few, many, "充电排行");

    let few = medal(20).walk(1);
    let many = medal(500).walk(12);
    same_instances(few, many, "勋章墙");
}
