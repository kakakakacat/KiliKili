//! 能轮流摆在同一个网格上的列表（#938）：观看记录 / 稍后再看的各分类、收藏的各标签、
//! 搜索结果的各分类，都是「每个标签一份数据、界面只有一个网格」。
//!
//! 每份数据一个 [`SwapList`]（代替原来的 `VecModel`，读写方法同名，经 `Deref` 到
//! [`SlotList`]）；界面那边每种行类型一个 `XxxSlotSet { rows, spots, extent }`，切标签
//! 时宿主把整组换上去，同时用 [`Stage::show`] 记下眼下摆的是哪一份，界面报来的可见区
//! 交给它。做法同关注页（#948 的 `follow::UserSlots`），这里写成泛型：各页的行类型
//! 不同（`HistoryCard`、`LaterCard`……）。只有一份数据的页面（搜索观看记录等）也照
//! 这样接，写法统一。
//!
//! 网格的列数与格高都由页面按宽度算好报来（`SlotArea` 的 `lanes` / `fixed-size`），
//! 间距算进格子里，所以这里的 `Config` 只是初值，各页共用一份。

use std::cell::RefCell;
use std::ops::Deref;
use std::rc::Rc;
use std::sync::atomic::{AtomicI32, Ordering};

use slint::{Model, ModelRc, VecModel};
use virtual_list::{Config, Sizing};

// 写 `super::` 而不是 `crate::`：测试会把本文件挂到测试窗口下面再编一份。
use super::slots::SlotList;
use super::{SlotExtent, SlotSpot, SlotView};

/// 可见区上下各多摆多远。卡片一行两三百像素，多留一行多，甩快了不露白。
const OVERSCAN: f32 = 400.0;

/// 每份列表的 revision 错开一大截：换上另一份时 revision 必然变，`SlotArea` 才会重报
/// 可见区，不会沿用新那份上次停在的位置。用原子量而不是 `thread_local!`：安卓上
/// TLS 键有限（见 `ui_local`），这里也不需要每线程一份。
static SALT: AtomicI32 = AtomicI32::new(1 << 20);

/// 一份网格数据。
pub struct SwapList<T: Clone + 'static> {
    list: Rc<SlotList<T>>,
    /// 只有一项的总长：连同数据整组换掉（`XxxSlotSet.extent`）。
    extent: Rc<VecModel<SlotExtent>>,
}

fn single<T>(_: &T) -> usize {
    0
}

impl<T: Clone + 'static> Default for SwapList<T> {
    fn default() -> Self {
        let salt = SALT.fetch_add(1 << 20, Ordering::Relaxed);
        let extent = Rc::new(VecModel::from(vec![SlotExtent {
            revision: salt,
            ..SlotExtent::default()
        }]));
        let publish = extent.clone();
        let list = Rc::new(SlotList::new(
            Config {
                sizing: Sizing::Fixed(300.),
                lanes: 1,
                spacing: 0.,
                cross_spacing: 0.,
                overscan: OVERSCAN,
            },
            1,
            single::<T>,
            move |e: SlotExtent| {
                publish.set_row_data(
                    0,
                    SlotExtent {
                        revision: e.revision.wrapping_add(salt),
                        ..e
                    },
                );
            },
        ));
        Self { list, extent }
    }
}

impl<T: Clone + 'static> SwapList<T> {
    /// 全部数据，绑到界面的 `items`（只用来数条数、按下标取一条）。
    pub fn items(&self) -> ModelRc<T> {
        self.list.source()
    }

    /// 槽位的数据，给 `XxxSlotSet.rows`。
    pub fn rows(&self) -> ModelRc<T> {
        self.list.rows(0)
    }

    /// 槽位的位置，给 `XxxSlotSet.spots`。
    pub fn spots(&self) -> ModelRc<SlotSpot> {
        self.list.spots(0)
    }

    /// 总长，给 `XxxSlotSet.extent`。
    pub fn extent(&self) -> ModelRc<SlotExtent> {
        self.extent.clone().into()
    }

    /// 全部数据拷一份（原来的 `VecModel::iter().collect()`）。
    pub fn to_vec(&self) -> Vec<T> {
        (0..self.list.row_count())
            .filter_map(|i| self.list.row_data(i))
            .collect()
    }
}

impl<T: Clone + 'static> Deref for SwapList<T> {
    type Target = SlotList<T>;
    fn deref(&self) -> &Self::Target {
        &self.list
    }
}

/// 一个网格眼下摆的是哪一份。界面的 `arrange` 回调捕获一份、宿主状态里存一份；
/// `arrange` 从这里取，不经页面的 STATE：界面建槽位的途中就会调到，那时 STATE 可能
/// 正借着。
pub struct Stage<T: Clone + 'static>(Rc<RefCell<Option<Rc<SlotList<T>>>>>);

impl<T: Clone + 'static> Default for Stage<T> {
    fn default() -> Self {
        Self(Rc::default())
    }
}

impl<T: Clone + 'static> Clone for Stage<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T: Clone + 'static> Stage<T> {
    /// 换上这一份（同时要把它的 `XxxSlotSet` 交给界面）。
    pub fn show(&self, list: &SwapList<T>) {
        *self.0.borrow_mut() = Some(list.list.clone());
    }

    /// 什么也不摆（还没有数据的标签）。
    pub fn clear(&self) {
        *self.0.borrow_mut() = None;
    }

    /// 界面报来可见区（`SlotArea` 的 `arrange`）。
    pub fn arrange(&self, view: &SlotView, fresh: bool) -> f32 {
        let list = self.0.borrow().clone();
        list.map_or(0., |l| l.arrange(view, fresh))
    }
}
