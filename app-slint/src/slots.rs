//! 把共用的虚拟化核心（`virtual_list`，#935）接成 Slint 模型。界面那一半与用法见
//! `ui/virtual_list.slint`。
//!
//! 每种条目类型一组槽位、两个模型：一个装数据，一个装位置。分开是因为滚动中位置常
//! 变、数据不变，合在一起的话每挪一下正文都要重新排版。
//!
//! 数据照旧按「第几条」增删改（方法与 `VecModel` 同名），这里顺手把正摆着的槽位更新掉。

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use slint::{Model, ModelRc, VecModel};
use virtual_list::{Config, Hold, Viewport, VirtualList};

// 写 `super::` 而不是 `crate::`：`qa/slots.rs` 会把本文件挂到测试窗口下面再编一份。
use super::{SlotExtent, SlotSize, SlotSpot, SlotView};

/// 空闲槽位停放的位置。看不见，但动图按坐标判断播不播，得离可见区足够远。
const PARKED: f32 = -1_000_000.;

struct Pool<T: Clone + 'static> {
    rows: Rc<VecModel<T>>,
    spots: Rc<VecModel<SlotSpot>>,
}

impl<T: Clone + 'static> Default for Pool<T> {
    fn default() -> Self {
        Self {
            rows: Rc::default(),
            spots: Rc::default(),
        }
    }
}

pub struct SlotList<T: Clone + 'static> {
    source: Rc<VecModel<T>>,
    /// 下标就是条目类型。
    pools: Vec<Pool<T>>,
    kind_of: fn(&T) -> usize,
    core: RefCell<VirtualList>,
    extent: RefCell<SlotExtent>,
    publish: Box<dyn Fn(SlotExtent)>,
    /// 有槽位刚建出来：它报的高度还没算上 `if` / `for` 里的内容，等一轮再排。
    settling: Cell<bool>,
    /// 收到过能用的可见区。`SlotArea` 建出来时在 `init` 里报的那一次可能落空：
    /// 常驻页面在窗口 `new()` 里就建好了，那时宿主还没装上 `arrange` 回调。之后
    /// 可见区不变就不会再报，所以没收到过时数据一变就请界面重报。
    arranged: Cell<bool>,
}

impl<T: Clone + 'static> SlotList<T> {
    /// `kinds` 种条目，`kind_of` 给出每条是哪一种。`publish` 把总长交给界面
    /// （绑到 `SlotArea` / `SlotRow` 的 `extent`）。
    pub fn new(
        config: Config,
        kinds: usize,
        kind_of: fn(&T) -> usize,
        publish: impl Fn(SlotExtent) + 'static,
    ) -> Self {
        Self {
            source: Rc::default(),
            pools: std::iter::repeat_with(Pool::default).take(kinds).collect(),
            kind_of,
            core: RefCell::new(VirtualList::new(config)),
            extent: RefCell::default(),
            publish: Box::new(publish),
            settling: Cell::new(false),
            arranged: Cell::new(false),
        }
    }

    /// 全部数据。界面只用它的长度，别拿去 `for`。
    pub fn source(&self) -> ModelRc<T> {
        self.source.clone().into()
    }

    /// `kind` 这一种的槽位数据，界面拿它 `for`。
    pub fn rows(&self, kind: usize) -> ModelRc<T> {
        self.pools[kind].rows.clone().into()
    }

    /// 与 [`Self::rows`] 一一对应的位置。
    pub fn spots(&self, kind: usize) -> ModelRc<SlotSpot> {
        self.pools[kind].spots.clone().into()
    }

    pub fn row_count(&self) -> usize {
        self.source.row_count()
    }

    pub fn row_data(&self, index: usize) -> Option<T> {
        self.source.row_data(index)
    }

    /// 第 `index` 条（越界时给末尾）所在行的顶边，以列表自己的起点为原点。给「滚到第 n 条」
    /// 用（空间页投稿的定位、加载上一页后保持位置）。网格按界面最近一次报来的列数、格高
    /// 算；界面还没报过时用 `Config` 里的初值，所以占位要先建出来、报过一次再定位。
    pub fn placement(&self, index: usize) -> f32 {
        self.core.borrow_mut().placement(index).main
    }

    pub fn set_row_data(&self, index: usize, row: T) {
        if index >= self.source.row_count() {
            return;
        }
        let kind = self.kind(&row);
        self.source.set_row_data(index, row.clone());
        let slot = {
            let mut core = self.core.borrow_mut();
            core.set_kind(index, kind);
            core.slots(kind).iter().position(|i| *i == Some(index))
        };
        if let Some(slot) = slot {
            self.pools[kind].rows.set_row_data(slot, row);
        } else {
            self.relayout();
        }
    }

    pub fn push(&self, row: T) {
        self.insert(self.source.row_count(), row);
    }

    /// 一次接上好几条：只排一次（逐条 `push` 的话每条都要重排一遍）。
    pub fn extend(&self, rows: impl IntoIterator<Item = T>) {
        let at = self.source.row_count();
        let rows: Vec<T> = rows.into_iter().collect();
        if rows.is_empty() {
            return;
        }
        let kinds: Vec<usize> = rows.iter().map(|r| self.kind(r)).collect();
        self.source.extend(rows);
        self.core.borrow_mut().splice(at, 0, &kinds, Hold::Flow);
        self.relayout();
    }

    /// 整个换掉（刷新、重摆）。槽位一起丢掉，同 [`Self::clear`]。
    pub fn set_vec(&self, rows: Vec<T>) {
        self.clear();
        self.extend(rows);
    }

    pub fn insert(&self, index: usize, row: T) {
        let kind = self.kind(&row);
        self.source.insert(index, row);
        self.core.borrow_mut().splice(index, 0, &[kind], Hold::Flow);
        self.relayout();
    }

    /// 往最前面接上好几条，看着的内容不动（聊天记录往上翻出更早的一页，#938）。
    ///
    /// 与 [`Self::insert`] 的区别在核心的 `Hold::Content`：插进来的总长记成滚动修正，
    /// 下一次 `arrange` 时经 `moved` 交给外层滚动区（`content-y -= distance`）。
    /// 这时可见区并没变，界面不会自己来报，所以这里请它重报一次；修正量到账之前
    /// 的那次重排核心已按「加过修正」算，槽位不会先按旧位置摆一帧。
    pub fn prepend(&self, rows: Vec<T>) {
        if rows.is_empty() {
            return;
        }
        let kinds: Vec<usize> = rows.iter().map(|r| self.kind(r)).collect();
        // 界面只用 `source` 的长度，整个换掉比逐条 `insert(0, …)` 少发一串通知。
        let mut all = rows;
        all.extend(self.source.iter());
        self.source.set_vec(all);
        self.core.borrow_mut().splice(0, 0, &kinds, Hold::Content);
        self.relayout();
        self.request_arrange();
    }

    pub fn remove(&self, index: usize) -> T {
        let row = self.source.remove(index);
        self.core.borrow_mut().splice(index, 1, &[], Hold::Flow);
        self.relayout();
        row
    }

    /// 清空，槽位一起丢掉。
    pub fn clear(&self) {
        self.source.set_vec(Vec::new());
        self.core.borrow_mut().clear();
        for pool in &self.pools {
            pool.rows.set_vec(Vec::new());
            pool.spots.set_vec(Vec::new());
        }
        self.settling.set(false);
        self.relayout();
    }

    /// 界面报来可见区（`SlotArea` / `SlotRow` 的 `arrange`），返回滚动位置要加上的修正量。
    pub fn arrange(&self, view: &SlotView, fresh: bool) -> f32 {
        if view.extent <= 0. {
            return 0.;
        }
        self.arranged.set(true);
        if !fresh && self.settling.take() {
            // 这一轮里别的槽位可能还没来得及报真实高度，推到下一轮。
            self.request_arrange();
            return 0.;
        }
        {
            let mut core = self.core.borrow_mut();
            core.set_viewport(Viewport {
                offset: view.offset,
                extent: view.extent,
                cross: view.cross,
            });
            // 列数与格高由页面随宽度算好、和宽度一起报来，这里照办，不在 Rust 里再按宽度
            // 推一遍：各页的规则本来就写在 Slint 里、互不相同（按最小列宽取下整、按最大
            // 列宽取上整、紧凑档至少几列……），格高还跟字号、主题尺寸走，搬过来就成了
            // 两处各写一半。两者同在一次报告里，换列数和重排是同一轮，不会先按旧列数
            // 摆一帧。核心的 `set_lanes` / `set_fixed_size` 自己会保住看着的那一行。
            if let Ok(lanes @ 1..) = usize::try_from(view.lanes) {
                core.set_lanes(lanes);
            }
            if view.fixed_size > 0. {
                core.set_fixed_size(view.fixed_size);
            }
        }
        self.relayout();
        self.core.borrow_mut().take_shift()
    }

    /// 界面量到了一条的主轴尺寸（竖向是高、横向是宽）。`fresh`：这个槽位刚建出来。
    pub fn sized(&self, sized: &SlotSize, fresh: bool) {
        // 会在实例化界面树的途中被调到，这里只记下来，不动模型。
        let Ok(index) = usize::try_from(sized.index) else {
            return;
        };
        let changed = self.core.borrow_mut().measure(index, sized.size);
        if fresh {
            self.settling.set(true);
        }
        if changed || fresh {
            self.request_arrange();
        }
    }

    fn kind(&self, row: &T) -> usize {
        (self.kind_of)(row).min(self.pools.len() - 1)
    }

    /// 让界面下一轮再报一次可见区。
    fn request_arrange(&self) {
        let extent = {
            let mut extent = self.extent.borrow_mut();
            extent.revision = extent.revision.wrapping_add(1);
            extent.clone()
        };
        (self.publish)(extent);
    }

    fn relayout(&self) {
        let mut core = self.core.borrow_mut();
        let binds = core.relayout().binds;
        let total = core.total();
        // 先算好再写：写模型会触发界面更新，那时不能还借着 `core`。
        let spots: Vec<Vec<SlotSpot>> = (0..self.pools.len())
            .map(|kind| {
                let slots = core.slots(kind).to_vec();
                slots
                    .into_iter()
                    .map(|index| match index {
                        Some(index) => {
                            let at = core.placement(index);
                            SlotSpot {
                                index: i32::try_from(index).unwrap_or(i32::MAX),
                                main: at.main,
                                cross: at.cross,
                                cross_size: at.cross_size,
                            }
                        }
                        None => SlotSpot {
                            index: -1,
                            main: PARKED,
                            ..SlotSpot::default()
                        },
                    })
                    .collect()
            })
            .collect();
        drop(core);

        for (pool, spots) in self.pools.iter().zip(spots) {
            for (slot, spot) in spots.into_iter().enumerate() {
                if pool.spots.row_data(slot).is_none() {
                    pool.spots.push(spot);
                } else if pool.spots.row_data(slot).as_ref() != Some(&spot) {
                    pool.spots.set_row_data(slot, spot);
                }
            }
        }
        for bind in binds {
            let Some(row) = self.source.row_data(bind.index) else {
                continue;
            };
            let rows = &self.pools[bind.kind].rows;
            if bind.slot < rows.row_count() {
                rows.set_row_data(bind.slot, row);
            } else {
                rows.push(row);
            }
        }

        let changed = {
            let mut extent = self.extent.borrow_mut();
            let changed = extent.total != total;
            extent.total = total;
            changed.then(|| extent.clone())
        };
        if let Some(extent) = changed {
            (self.publish)(extent);
        }
        if !self.arranged.get() && self.source.row_count() > 0 {
            self.request_arrange();
        }
    }
}
