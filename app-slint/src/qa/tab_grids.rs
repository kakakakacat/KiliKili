//! 观看记录、稍后再看、收藏（收藏夹网格、收藏夹内容、其余各标签）、搜索结果这几处网格
//! 的虚拟化（#938）：只实例化可见区附近的几行；槽位换了数据之后，点到的仍是眼前那一张；
//! 几份数据轮流摆在同一个网格上（切分类 / 标签），换过去就按新那份重排。
//!
//! 用的都是真实的网格组件与 `src/swap_slots.rs`，接法同各页的宿主代码。
#![allow(clippy::expect_used)]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Model, SharedString};

slint::slint! {
    #[edition = "1.19"]
    import { HistoryGrid, HistoryCard, HistorySlotSet } from "../../ui/history_page.slint";
    import { LaterGrid, LaterCard, LaterSlotSet } from "../../ui/later_page.slint";
    import { FolderGrid, FavGrid, FavFolderCard, FavItemCard, FolderSlotSet, FavItemSlotSet } from "../../ui/fav_page.slint";
    import { FavTabsBody, FavTabs, FavTabCard, FavTabSlotSet } from "../../ui/fav_tabs.slint";
    import { SearchResultPage, SearchResults, ResultItem, ResultSlotSet } from "../../ui/search_result_page.slint";
    import { FeedPhase } from "../../ui/feed_grid.slint";
    import { Nav } from "../../ui/nav.slint";
    import { SlotView } from "../../ui/virtual_list.slint";
    export { SlotExtent, SlotSize, SlotSpot, SlotView } from "../../ui/virtual_list.slint";
    export { HistoryCard, HistorySlotSet, LaterCard, LaterSlotSet, FavFolderCard, FavItemCard }
    export { FolderSlotSet, FavItemSlotSet, FavTabs, FavTabCard, FavTabSlotSet }
    export { SearchResults, ResultItem, ResultSlotSet, FeedPhase, Nav }

    // 各网格叠在同一处，按 `which` 只露一个：0 观看记录、1 稍后再看、2 收藏夹、
    // 3 收藏夹内容、4 收藏其余标签、5 搜索结果。
    export component TabGridsTest inherits Window {
        width: 1000px;
        height: 700px;
        in property <int> which: -1;
        in property <length> grid-width: 400px;
        in property <int> token;
        in property <[HistoryCard]> history-items;
        in property <HistorySlotSet> history-set;
        in property <[LaterCard]> later-items;
        in property <LaterSlotSet> later-set;
        in property <[FavFolderCard]> folder-items;
        in property <FolderSlotSet> folder-set;
        in property <[FavItemCard]> fav-items;
        in property <FavItemSlotSet> fav-set;
        callback clicked(int);
        callback history-arrange(SlotView, bool) -> length;
        callback later-arrange(SlotView, bool) -> length;
        callback folder-arrange(SlotView, bool) -> length;
        callback fav-arrange(SlotView, bool) -> length;

        out property <length> slots-x: which == 0 ? history.slots-x : which == 1 ? later.slots-x
            : which == 2 ? folder.slots-x : which == 3 ? fav.slots-x : which == 4 ? tabs.slots-x : search.slots-x;
        out property <length> slots-y: which == 0 ? history.slots-y : which == 1 ? later.slots-y
            : which == 2 ? folder.slots-y : which == 3 ? fav.slots-y : which == 4 ? tabs.slots-y : search.slots-y;
        public function scroll-pages(n: int) {
            if which == 0 {
                history.scroll-pages(n);
            } else if which == 1 {
                later.scroll-pages(n);
            } else if which == 2 {
                folder.scroll-pages(n);
            } else if which == 3 {
                fav.scroll-pages(n);
            } else if which == 4 {
                tabs.scroll-pages(n);
            } else {
                search.scroll-pages(n);
            }
        }

        history := HistoryGrid {
            x: 0;
            y: 0;
            width: root.grid-width;
            height: root.height;
            visible: root.which == 0;
            active: root.which == 0;
            items: root.history-items;
            set: root.history-set;
            phase: FeedPhase.ready;
            scroll-token: root.token;
            arrange(view, fresh) => {
                return root.history-arrange(view, fresh);
            }
            clicked(i) => {
                root.clicked(i);
            }
        }
        later := LaterGrid {
            x: 0;
            y: 0;
            width: root.grid-width;
            height: root.height;
            visible: root.which == 1;
            active: root.which == 1;
            items: root.later-items;
            set: root.later-set;
            phase: FeedPhase.ready;
            scroll-token: root.token;
            arrange(view, fresh) => {
                return root.later-arrange(view, fresh);
            }
            clicked(i) => {
                root.clicked(i);
            }
        }
        folder := FolderGrid {
            x: 0;
            y: 0;
            width: root.grid-width;
            height: root.height;
            visible: root.which == 2;
            active: root.which == 2;
            items: root.folder-items;
            set: root.folder-set;
            phase: FeedPhase.ready;
            scroll-token: root.token;
            arrange(view, fresh) => {
                return root.folder-arrange(view, fresh);
            }
            clicked(i) => {
                root.clicked(i);
            }
        }
        fav := FavGrid {
            x: 0;
            y: 0;
            width: root.grid-width;
            height: root.height;
            visible: root.which == 3;
            active: root.which == 3;
            items: root.fav-items;
            set: root.fav-set;
            phase: FeedPhase.ready;
            scroll-token: root.token;
            arrange(view, fresh) => {
                return root.fav-arrange(view, fresh);
            }
            clicked(i) => {
                root.clicked(i);
            }
        }
        tabs := FavTabsBody {
            x: 0;
            y: 0;
            width: root.grid-width;
            height: root.height;
            visible: root.which == 4;
            active: root.which == 4;
        }
        search := SearchResultPage {
            x: 0;
            y: 0;
            width: root.grid-width;
            height: root.height;
            visible: root.which == 5;
        }
    }
}

// 把 `src/slots.rs`、`src/swap_slots.rs` 再编一份挂在本模块下，让它们的 `super::` 指向
// 上面的测试窗口，做法同 `qa/slots.rs`。
#[path = "../slots.rs"]
#[allow(clippy::duplicate_mod, clippy::module_inception, dead_code)]
mod slots;

#[path = "../swap_slots.rs"]
#[allow(clippy::duplicate_mod, dead_code)]
mod swap_slots;

use swap_slots::{Stage, SwapList};

const HEIGHT: f32 = 700.;

fn settle() {
    for _ in 0..3 {
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(16));
    }
}

/// 测试窗口与各处网格眼下摆的那份（同宿主各页的 `Stage`）。
struct Env {
    app: TabGridsTest,
    /// 点到的下标：各网格的 `clicked`、收藏标签的 `FavTabs.clicked`、搜索结果的
    /// `Nav.open-video("BV<下标>")` 都记到这里。
    clicked: Rc<RefCell<Vec<i32>>>,
    history: Stage<HistoryCard>,
    later: Stage<LaterCard>,
    folder: Stage<FavFolderCard>,
    fav: Stage<FavItemCard>,
    tabs: Stage<FavTabCard>,
    search: Stage<ResultItem>,
}

fn new_env() -> Env {
    let app = TabGridsTest::new().expect("创建测试窗口");
    let clicked = Rc::new(RefCell::new(Vec::new()));
    let out = clicked.clone();
    app.on_clicked(move |i| out.borrow_mut().push(i));
    let out = clicked.clone();
    app.global::<FavTabs>()
        .on_clicked(move |i| out.borrow_mut().push(i));
    let out = clicked.clone();
    app.global::<Nav>().on_open_video(move |bvid| {
        let i = bvid
            .strip_prefix("BV")
            .and_then(|n| n.parse().ok())
            .expect("BV 号是测试给的");
        out.borrow_mut().push(i);
    });

    let history = Stage::default();
    let s = history.clone();
    app.on_history_arrange(move |v, f| s.arrange(&v, f));
    let later = Stage::default();
    let s = later.clone();
    app.on_later_arrange(move |v, f| s.arrange(&v, f));
    let folder = Stage::default();
    let s = folder.clone();
    app.on_folder_arrange(move |v, f| s.arrange(&v, f));
    let fav = Stage::default();
    let s = fav.clone();
    app.on_fav_arrange(move |v, f| s.arrange(&v, f));
    let tabs = Stage::default();
    let s = tabs.clone();
    app.global::<FavTabs>()
        .on_arrange(move |v, f| s.arrange(&v, f));
    let search = Stage::default();
    let s = search.clone();
    app.global::<SearchResults>()
        .on_arrange(move |v, f| s.arrange(&v, f));

    app.show().expect("显示测试窗口");
    settle();
    Env {
        app,
        clicked,
        history,
        later,
        folder,
        fav,
        tabs,
        search,
    }
}

/// 一种网格的接法。
struct Case<T: Clone + 'static> {
    name: &'static str,
    which: i32,
    width: f32,
    /// 第 i 条，标题是 `前缀 + i`。
    row: fn(usize, &str) -> T,
    title: fn(&T) -> SharedString,
    /// 点哪里：相对格子左上角（`spot.cross`, `spot.main`）的偏移，落在封面上、避开按钮。
    dx: f32,
    dy: f32,
    stage: fn(&Env) -> &Stage<T>,
    /// 把这一份交给界面（同各页宿主的 `publish`）。
    bind: fn(&Env, &SwapList<T>),
}

fn history_case() -> Case<HistoryCard> {
    Case {
        name: "观看记录",
        which: 0,
        width: 400.,
        row: |i, p| HistoryCard {
            title: format!("{p}{i}").into(),
            ..Default::default()
        },
        title: |r| r.title.clone(),
        dx: 30.,
        dy: 30.,
        stage: |e| &e.history,
        bind: |e, l| {
            e.app.set_history_items(l.items());
            e.app.set_history_set(HistorySlotSet {
                rows: l.rows(),
                spots: l.spots(),
                extent: l.extent(),
            });
        },
    }
}

fn later_case() -> Case<LaterCard> {
    Case {
        name: "稍后再看",
        which: 1,
        width: 400.,
        row: |i, p| LaterCard {
            title: format!("{p}{i}").into(),
            ..Default::default()
        },
        title: |r| r.title.clone(),
        dx: 30.,
        dy: 30.,
        stage: |e| &e.later,
        bind: |e, l| {
            e.app.set_later_items(l.items());
            e.app.set_later_set(LaterSlotSet {
                rows: l.rows(),
                spots: l.spots(),
                extent: l.extent(),
            });
        },
    }
}

fn folder_case() -> Case<FavFolderCard> {
    Case {
        name: "收藏夹",
        which: 2,
        width: 400.,
        row: |i, p| FavFolderCard {
            title: format!("{p}{i}").into(),
            ..Default::default()
        },
        title: |r| r.title.clone(),
        dx: 30.,
        dy: 30.,
        stage: |e| &e.folder,
        bind: |e, l| {
            e.app.set_folder_items(l.items());
            e.app.set_folder_set(FolderSlotSet {
                rows: l.rows(),
                spots: l.spots(),
                extent: l.extent(),
            });
        },
    }
}

/// 收藏夹内容：窄屏是一列横排卡，宽屏是卡片网格。
fn fav_case(width: f32) -> Case<FavItemCard> {
    Case {
        name: "收藏夹内容",
        which: 3,
        width,
        row: |i, p| FavItemCard {
            title: format!("{p}{i}").into(),
            ..Default::default()
        },
        title: |r| r.title.clone(),
        dx: 40.,
        dy: 30.,
        stage: |e| &e.fav,
        bind: |e, l| {
            e.app.set_fav_items(l.items());
            e.app.set_fav_set(FavItemSlotSet {
                rows: l.rows(),
                spots: l.spots(),
                extent: l.extent(),
            });
        },
    }
}

/// 收藏的其余标签：0 追番（封面卡）、2 专栏（横排行）、4 话题（小胶囊）。
fn tabs_case(mode: i32) -> Case<FavTabCard> {
    Case {
        name: "收藏标签",
        which: 4,
        width: 400.,
        row: |i, p| FavTabCard {
            title: format!("{p}{i}").into(),
            ..Default::default()
        },
        title: |r| r.title.clone(),
        dx: 20.,
        dy: if mode == 4 { 15. } else { 30. },
        stage: |e| &e.tabs,
        bind: |e, l| {
            let ui = e.app.global::<FavTabs>();
            ui.set_phase(FeedPhase::Ready);
            ui.set_items(l.items());
            ui.set_slots(FavTabSlotSet {
                rows: l.rows(),
                spots: l.spots(),
                extent: l.extent(),
            });
        },
    }
}

/// 搜索结果：窄屏一列横排卡；宽屏「视频」分类是卡片网格。
fn search_case(width: f32) -> Case<ResultItem> {
    Case {
        name: "搜索结果",
        which: 5,
        width,
        row: |i, p| ResultItem {
            title: format!("{p}{i}").into(),
            bvid: format!("BV{i}").into(),
            ..Default::default()
        },
        title: |r| r.title.clone(),
        dx: 30.,
        dy: 30.,
        stage: |e| &e.search,
        bind: |e, l| {
            let ui = e.app.global::<SearchResults>();
            ui.set_phase(FeedPhase::Ready);
            ui.set_items(l.items());
            ui.set_slots(ResultSlotSet {
                rows: l.rows(),
                spots: l.spots(),
                extent: l.extent(),
            });
        },
    }
}

impl<T: Clone + 'static> Case<T> {
    /// 换上这一份（同宿主切分类 / 标签：整组换、滚回顶）。
    fn show(&self, env: &Env, list: &SwapList<T>) {
        env.app.set_grid_width(self.width);
        env.app.set_which(self.which);
        (self.stage)(env).show(list);
        (self.bind)(env, list);
        env.app.set_token(env.app.get_token() + 1);
        settle();
    }

    fn filled(&self, env: &Env, count: usize, prefix: &str) -> SwapList<T> {
        let list = SwapList::default();
        self.show(env, &list);
        list.extend((0..count).map(|i| (self.row)(i, prefix)));
        settle();
        list
    }

    fn scroll(&self, env: &Env, pages: usize) {
        for _ in 0..pages {
            env.app.invoke_scroll_pages(1);
            settle();
        }
    }

    /// 每个摆着的槽位：手上的数据就是那一条；露在列表里的点它，收到的就是它。
    /// `top`：列表可见区的上沿（滚在顶上时网格的位置），再往上是页面头部。
    fn check(&self, env: &Env, list: &SwapList<T>, prefix: &str, top: f32) {
        let (left, origin) = (env.app.get_slots_x(), env.app.get_slots_y());
        let rows = list.rows();
        let mut clicked = 0;
        for (slot, spot) in list.spots().iter().enumerate() {
            let Ok(index) = usize::try_from(spot.index) else {
                continue;
            };
            let row = rows.row_data(slot).expect("槽位有数据");
            assert_eq!(
                (self.title)(&row).as_str(),
                format!("{prefix}{index}"),
                "{}：槽位 {slot}",
                self.name
            );
            let (x, y) = (left + spot.cross + self.dx, origin + spot.main + self.dy);
            if !(0. ..self.width).contains(&x) || !(top + 4. ..HEIGHT - 4.).contains(&y) {
                continue;
            }
            env.clicked.borrow_mut().clear();
            super::click(env.app.window(), x, y);
            let index = i32::try_from(index).expect("下标");
            assert_eq!(
                *env.clicked.borrow(),
                [index],
                "{}：点在 ({x}, {y})",
                self.name
            );
            clicked += 1;
        }
        assert!(clicked > 0, "{}：一张都没点到", self.name);
    }

    fn instances(&self, env: &Env, count: usize) -> usize {
        let list = self.filled(env, count, "第");
        self.scroll(env, 10);
        list.rows().row_count()
    }

    fn assert_flat_instances(&self) {
        let env = new_env();
        self.prepare(&env);
        flat(self.name, || {
            [20, 500, 2000].map(|count| self.instances(&env, count))
        });
    }

    fn assert_clicks(&self) {
        let env = new_env();
        self.prepare(&env);
        let list = self.filled(&env, 500, "第");
        let top = env.app.get_slots_y();
        self.check(&env, &list, "第", top);
        for _ in 0..8 {
            self.scroll(&env, 1);
            self.check(&env, &list, "第", top);
        }
    }

    /// 搜索结果页的分类：当前是「视频」（宽屏出网格）。别的网格用不到，设了也无妨。
    fn prepare(&self, env: &Env) {
        let ui = env.app.global::<SearchResults>();
        ui.set_tabs(slint::ModelRc::new(slint::VecModel::from(vec![
            SharedString::from("综合"),
            SharedString::from("视频"),
        ])));
        ui.set_current(1);
    }
}

/// 20 条、500 条、2000 条各翻十屏后的实例数：500 与 2000 基本相同、都有上限；20 条
/// 与 500 条也基本相同——除非 20 条连一屏加预摆的那段都摆不满（宽屏网格、话题胶囊
/// 一屏能放二三十格），那时 20 条就是全摆出来，不会更多。
fn flat(name: &str, counts: impl FnOnce() -> [usize; 3]) {
    let [few, many, more] = counts();
    assert!(
        few.abs_diff(many) <= 6 || (few == 20 && many > few),
        "{name}：{few} 对 {many}"
    );
    assert!(many.abs_diff(more) <= 6, "{name}：{many} 对 {more}");
    assert!(more < 90, "{name}：{more}");
}

fn set_mode(env: &Env, mode: i32) {
    env.app.global::<FavTabs>().set_mode(mode);
}

#[test]
fn instance_count_does_not_grow_with_the_list() {
    i_slint_backend_testing::init_no_event_loop();
    history_case().assert_flat_instances();
    later_case().assert_flat_instances();
    folder_case().assert_flat_instances();
    fav_case(400.).assert_flat_instances();
    fav_case(1000.).assert_flat_instances();
    for mode in [0, 2, 4] {
        let env = new_env();
        set_mode(&env, mode);
        let case = tabs_case(mode);
        flat(case.name, || {
            [20, 500, 2000].map(|count| case.instances(&env, count))
        });
    }
    search_case(400.).assert_flat_instances();
    search_case(1000.).assert_flat_instances();
}

#[test]
fn recycled_cells_answer_for_the_item_on_screen() {
    i_slint_backend_testing::init_no_event_loop();
    history_case().assert_clicks();
    later_case().assert_clicks();
    folder_case().assert_clicks();
    fav_case(400.).assert_clicks();
    fav_case(1000.).assert_clicks();
    for mode in [0, 2, 4] {
        let env = new_env();
        set_mode(&env, mode);
        let case = tabs_case(mode);
        let list = case.filled(&env, 500, "第");
        let top = env.app.get_slots_y();
        case.check(&env, &list, "第", top);
        for _ in 0..8 {
            case.scroll(&env, 1);
            case.check(&env, &list, "第", top);
        }
    }
    search_case(400.).assert_clicks();
    search_case(1000.).assert_clicks();
}

/// 几份数据轮流摆在同一个网格上（观看记录切分类、收藏切标签、搜索切分类）：换过去
/// 就按新那份重排，换回来照旧对得上；没摆着的那份接着收数据也不会串到界面上。
#[test]
fn switching_lists_rearranges_the_grid() {
    i_slint_backend_testing::init_no_event_loop();

    let env = new_env();
    let case = history_case();
    let a = case.filled(&env, 500, "甲");
    let top = env.app.get_slots_y();
    case.scroll(&env, 5);
    case.check(&env, &a, "甲", top);
    // 换到一份从没摆过的。
    let b = SwapList::default();
    case.show(&env, &b);
    b.extend((0..300).map(|i| (case.row)(i, "乙")));
    settle();
    case.check(&env, &b, "乙", top);
    case.scroll(&env, 3);
    case.check(&env, &b, "乙", top);
    // 甲藏着时又接上一页。
    a.extend((500..520).map(|i| (case.row)(i, "甲")));
    settle();
    case.check(&env, &b, "乙", top);
    // 换回甲（滚回顶）。
    case.show(&env, &a);
    case.check(&env, &a, "甲", top);
    case.scroll(&env, 4);
    case.check(&env, &a, "甲", top);
    assert_eq!(env.app.get_history_items().row_count(), 520);

    let env = new_env();
    set_mode(&env, 0);
    let case = tabs_case(0);
    let a = case.filled(&env, 200, "甲");
    let top = env.app.get_slots_y();
    case.scroll(&env, 4);
    let b = case.filled(&env, 50, "乙");
    case.check(&env, &b, "乙", top);
    case.show(&env, &a);
    case.check(&env, &a, "甲", top);

    let env = new_env();
    let case = search_case(1000.);
    case.prepare(&env);
    let a = case.filled(&env, 300, "甲");
    let top = env.app.get_slots_y();
    case.scroll(&env, 6);
    let b = case.filled(&env, 300, "乙");
    case.check(&env, &b, "乙", top);
    case.show(&env, &a);
    case.check(&env, &a, "甲", top);
}
