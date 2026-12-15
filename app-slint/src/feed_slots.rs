//! 封面卡片网格（`ui/feed_grid.slint` 的 `FeedGrid`）的虚拟化（#938）：只摆可见区
//! 附近的几行，做法同 `slots.rs`。
//!
//! `FeedGrid` 在十来处复用，各处的数据归各自的模块管。每处一个 [`FeedList`]，代替
//! 原来的 `VecModel<VideoCard>`，方法同名；槽位统一放在全局 `FeedSlots` 里按编号取
//! （编号见下面的常量，与 `FeedSlots` 的 `rcmd` 等一一对应）。
//!
//! 推荐流的前几张是轮播（`banner-count`），不进网格：[`FeedList`] 里存全部卡片
//! （界面拿去数条数、给轮播），网格那份从轮播之后开始。

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use slint::{Model, ModelRc, ModelTracker, VecModel};
use virtual_list::{Config, Sizing};

// 写 `super::` 而不是 `crate::`：测试会把本文件挂到测试窗口下面再编一份。
use super::slots::SlotList;
use super::{FeedSlotSet, FeedSlots, SlotExtent, VideoCard};

/// 各处网格的编号，同 `FeedSlots` 里的同名属性。
pub const RCMD: usize = 0;
pub const HOT: usize = 1;
pub const LIVE: usize = 2;
pub const MUSIC: usize = 3;
pub const LIVE_AREA: usize = 4;
pub const LIVE_SEARCH: usize = 5;
pub const LIVE_FOLLOW: usize = 6;
pub const SERIES: usize = 7;
pub const PRECIOUS: usize = 8;
/// 分区排行的第 n 个分区是 `RANK + n`。
pub const RANK: usize = 9;

/// 可见区上下各多摆多远。卡片一行两三百像素，多留一行多，甩快了不露白。
const OVERSCAN: f32 = 400.0;

/// 每个编号眼下摆着的那份网格，和它的「摆着」标记。
type Lists = Rc<RefCell<Vec<Option<(Rc<SlotList<VideoCard>>, Rc<Cell<bool>>)>>>>;

#[derive(Clone)]
struct Registry {
    sets: Rc<VecModel<FeedSlotSet>>,
    extents: Rc<VecModel<SlotExtent>>,
    lists: Lists,
}

crate::ui_local::ui_local! {
    static REGISTRY: RefCell<Option<Registry>> = const { RefCell::new(None) };
}

/// 取（必要时建）这个窗口的那套槽位。换了窗口（测试里一个线程开两个）就重建。
fn registry(ui: &FeedSlots<'_>) -> Registry {
    let current = REGISTRY.with_borrow(Clone::clone);
    if let Some(r) = current {
        let sets = ui.get_sets();
        let ours = sets
            .as_any()
            .downcast_ref::<VecModel<FeedSlotSet>>()
            .is_some_and(|m| std::ptr::eq(m, &*r.sets));
        if ours {
            return r;
        }
    }
    let r = Registry {
        sets: Rc::default(),
        extents: Rc::default(),
        lists: Rc::default(),
    };
    ui.set_sets(r.sets.clone().into());
    ui.set_extents(r.extents.clone().into());
    // 不经任何页面的状态：界面建槽位的途中就会调到，那时页面的 STATE 可能正借着。
    let lists = r.lists.clone();
    ui.on_arrange(move |id, view, fresh| {
        let list = usize::try_from(id)
            .ok()
            .and_then(|id| lists.borrow().get(id).cloned().flatten())
            .map(|(list, _)| list);
        list.map_or(0., |l| l.arrange(&view, fresh))
    });
    REGISTRY.with_borrow_mut(|slot| *slot = Some(r.clone()));
    r
}

/// 一处网格的数据。读写方法与 `VecModel` 同名，下标都是 `items` 里的下标（含轮播）。
pub struct FeedList {
    id: usize,
    registry: Registry,
    all: Rc<VecModel<VideoCard>>,
    grid: Rc<SlotList<VideoCard>>,
    /// 前几张是轮播，不进网格。
    skip: Cell<usize>,
    /// 眼下摆在 `id` 上的是不是这一份（直播分区详情几个子分区轮流用同一个网格）。
    shown: Rc<Cell<bool>>,
    /// 最近一次的总长，换上来时交给界面。
    extent: Rc<RefCell<SlotExtent>>,
    /// 加到 `revision` 上：换上来时总长可能与上一份碰巧相同，靠它让界面重报可见区。
    salt: Rc<Cell<i32>>,
}

impl FeedList {
    /// 建一份并摆到 `id` 上。
    pub fn attach(ui: &FeedSlots<'_>, id: usize) -> Rc<Self> {
        let list = Self::detached(ui, id);
        list.show();
        list
    }

    /// 建一份，先不摆（要摆时调 [`Self::show`]）。
    pub fn detached(ui: &FeedSlots<'_>, id: usize) -> Rc<Self> {
        let registry = registry(ui);
        let shown = Rc::new(Cell::new(false));
        let extent = Rc::new(RefCell::new(SlotExtent::default()));
        let salt = Rc::new(Cell::new(0));
        let publish = {
            let (shown, extent, salt) = (shown.clone(), extent.clone(), salt.clone());
            let extents = registry.extents.clone();
            move |e: SlotExtent| {
                *extent.borrow_mut() = e.clone();
                if shown.get() && id < extents.row_count() {
                    extents.set_row_data(id, salted(e, salt.get()));
                }
            }
        };
        let grid = Rc::new(SlotList::new(
            // 格高与列数由页面按宽度算好报来（`fixed-size` / `lanes`），这里只是初值。
            // 间距算进格子里（见 feed_grid.slint），核心不另留。
            Config {
                sizing: Sizing::Fixed(300.),
                lanes: 1,
                spacing: 0.,
                cross_spacing: 0.,
                overscan: OVERSCAN,
            },
            1,
            |_: &VideoCard| 0,
            publish,
        ));
        Rc::new(Self {
            id,
            registry,
            all: Rc::default(),
            grid,
            skip: Cell::new(0),
            shown,
            extent,
            salt,
        })
    }

    /// 把这一份摆到自己的编号上，顶掉原来那份。
    pub fn show(&self) {
        let r = &self.registry;
        while r.sets.row_count() <= self.id {
            r.sets.push(FeedSlotSet::default());
            r.extents.push(SlotExtent::default());
        }
        {
            let mut lists = r.lists.borrow_mut();
            if lists.len() <= self.id {
                lists.resize(self.id + 1, None);
            }
            // 同一编号上原来那份不再往界面写总长。
            if let Some((_, shown)) = &lists[self.id] {
                shown.set(false);
            }
            lists[self.id] = Some((self.grid.clone(), self.shown.clone()));
        }
        self.salt.set(self.salt.get().wrapping_add(1 << 16));
        self.shown.set(true);
        r.sets.set_row_data(
            self.id,
            FeedSlotSet {
                rows: self.grid.rows(0),
                spots: self.grid.spots(0),
            },
        );
        let extent = salted(self.extent.borrow().clone(), self.salt.get());
        r.extents.set_row_data(self.id, extent);
    }

    /// 全部卡片，绑到 `FeedGrid` 的 `items`。
    pub fn items(&self) -> ModelRc<VideoCard> {
        self.all.clone().into()
    }

    pub fn row_count(&self) -> usize {
        self.all.row_count()
    }

    pub fn row_data(&self, index: usize) -> Option<VideoCard> {
        self.all.row_data(index)
    }

    pub fn set_row_data(&self, index: usize, row: VideoCard) {
        if index >= self.all.row_count() {
            return;
        }
        self.all.set_row_data(index, row.clone());
        if let Some(at) = index.checked_sub(self.skip.get()) {
            self.grid.set_row_data(at, row);
        }
    }

    pub fn push(&self, row: VideoCard) {
        self.extend([row]);
    }

    pub fn extend(&self, rows: impl IntoIterator<Item = VideoCard>) {
        let rows: Vec<VideoCard> = rows.into_iter().collect();
        let from = self.all.row_count();
        // 还没满轮播的那几张不进网格。
        let into_grid = self.skip.get().saturating_sub(from).min(rows.len());
        self.grid.extend(rows[into_grid..].iter().cloned());
        self.all.extend(rows);
    }

    /// 整个换掉，轮播张数不变。
    pub fn set_vec(&self, rows: Vec<VideoCard>) {
        self.set_vec_with_banner(rows, self.skip.get());
    }

    /// 整个换掉，前 `banner` 张是轮播（推荐刷新时轮播张数跟着变）。
    pub fn set_vec_with_banner(&self, rows: Vec<VideoCard>, banner: usize) {
        self.skip.set(banner);
        self.grid
            .set_vec(rows.iter().skip(banner).cloned().collect());
        self.all.set_vec(rows);
    }

    pub fn insert(&self, index: usize, row: VideoCard) {
        let skip = self.skip.get();
        if index < skip {
            // 插进轮播里会把一张挤进网格，少见，整个重排。
            let mut rows: Vec<VideoCard> = self.all.iter().collect();
            rows.insert(index.min(rows.len()), row);
            self.set_vec(rows);
            return;
        }
        self.all.insert(index, row.clone());
        self.grid.insert(index - skip, row);
    }

    pub fn remove(&self, index: usize) -> VideoCard {
        let skip = self.skip.get();
        if index < skip {
            let mut rows: Vec<VideoCard> = self.all.iter().collect();
            let row = rows.remove(index);
            self.skip.set(skip - 1);
            self.set_vec(rows);
            return row;
        }
        self.grid.remove(index - skip);
        self.all.remove(index)
    }

    pub fn clear(&self) {
        self.set_vec_with_banner(Vec::new(), 0);
    }
}

/// 让只认 `Model` 的地方（`feeds::set_cover` 等）也能直接写；写进来的同样同步到网格。
impl Model for FeedList {
    type Data = VideoCard;

    fn row_count(&self) -> usize {
        self.all.row_count()
    }

    fn row_data(&self, row: usize) -> Option<VideoCard> {
        self.all.row_data(row)
    }

    fn set_row_data(&self, row: usize, data: VideoCard) {
        Self::set_row_data(self, row, data);
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        self.all.model_tracker()
    }
}

fn salted(mut extent: SlotExtent, salt: i32) -> SlotExtent {
    extent.revision = extent.revision.wrapping_add(salt);
    extent
}
