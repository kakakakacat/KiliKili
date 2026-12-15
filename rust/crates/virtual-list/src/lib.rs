//! 所有数据列表共用的虚拟化核心（#935）：哪些条目该摆出来、各摆在哪、由哪个槽位来摆。
//!
//! 思路同 Android RecyclerView：
//!
//! - **槽位**（ViewHolder）按条目类型分池。条目离开可见区（含预留量）后槽位留在池里，
//!   换上同类型的下一条数据接着用，不销毁。
//! - **位置**（LayoutManager）一律按「主轴偏移 + 副轴偏移」给出。主轴是滚动方向，
//!   竖向列表是 y、横向列表是 x，这里不区分。
//! - **尺寸**先估后量：没摆出来过的条目用估值占位，宿主量到真实尺寸后经
//!   [`VirtualList::measure`] 报回来。
//!
//! 只有纯计算，不认识 UI 框架，也不碰条目数据；宿主按 [`Update::binds`] 去填数据。
//!
//! # 滚动位置修正
//!
//! 可见区上方的条目量到真实尺寸后，下面的内容会整体挪动。[`VirtualList::take_shift`]
//! 给出挪动量，宿主把滚动位置加上它，看着的内容就不动。锚点是可见区里第一个**量过的**
//! 条目：往回滚时顶上刚露头的那条还没量过，拿它当锚点的话它一长高就把下面全推走。

use std::ops::Range;

/// 取最近多少条量过的尺寸求平均，当新条目的估值。
const ESTIMATE_SAMPLES: usize = 64;
/// 副轴尺寸变化小于这个数不算变（布局取整的抖动）。
const CROSS_EPSILON: f32 = 0.5;
/// 主轴尺寸变化小于这个数不算变。
const SIZE_EPSILON: f32 = 0.01;

/// 条目主轴尺寸怎么来。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Sizing {
    /// 每条一样大，不用量。
    Fixed(f32),
    /// 各不相同：先按这个值估，量到后记住。有量过的同类条目后改用它们的平均值估。
    Measured { estimate: f32 },
}

/// 列表的排法。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Config {
    pub sizing: Sizing,
    /// 副轴上并排几条：1 是普通列表，大于 1 是网格（同一行按最高的那条对齐）。
    pub lanes: usize,
    /// 主轴方向相邻两行的间距。
    pub spacing: f32,
    /// 副轴方向相邻两列的间距。
    pub cross_spacing: f32,
    /// 可见区前后各多摆多远。
    pub overscan: f32,
}

impl Config {
    /// 单列、尺寸不一的列表。
    #[must_use]
    pub fn measured(estimate: f32, overscan: f32) -> Self {
        Self {
            sizing: Sizing::Measured { estimate },
            lanes: 1,
            spacing: 0.,
            cross_spacing: 0.,
            overscan,
        }
    }
}

/// 可见区，以列表自己的起点为原点。列表上方还有别的内容时 `offset` 是负的。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Viewport {
    /// 可见区起边在列表里的主轴位置。
    pub offset: f32,
    /// 可见区主轴长度；0 表示眼下看不见（页面藏着），保持原样不动。
    pub extent: f32,
    /// 列表的副轴长度。
    pub cross: f32,
}

/// 插入 / 删除发生在可见区上方时，滚动位置怎么办。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    /// 不管，下面的内容跟着挪（普通列表）。
    Flow,
    /// 看着的内容不动，挪动量计入 [`VirtualList::take_shift`]（聊天记录往上翻）。
    Content,
}

/// 一条该摆在哪。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub main: f32,
    pub cross: f32,
    pub cross_size: f32,
}

/// 把 `index` 这条的数据填进 `kind` 池的 `slot` 号槽位。`slot` 等于宿主手上这一池的
/// 长度时是新增一个，同一池里新增的按号连续给出。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bind {
    pub kind: usize,
    pub slot: usize,
    pub index: usize,
}

/// [`VirtualList::relayout`] 的结果。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Update {
    /// 要换数据的槽位。没列出来的槽位数据不变，位置可能变。
    pub binds: Vec<Bind>,
}

/// 见 crate 文档。
#[derive(Debug, Clone)]
pub struct VirtualList {
    config: Config,
    viewport: Viewport,
    kinds: Vec<usize>,
    sizes: Vec<f32>,
    /// 与 `sizes` 对应：真量过的，不是估的。
    known: Vec<bool>,
    /// 每一行的起点，最后多一个：末行之后的下一行起点（含间距）。用 f64 累加，几千条
    /// 之后 f32 的误差会让相邻条目露缝。
    offsets: Vec<f64>,
    /// 从哪一行起 `offsets` 过期了。
    stale_from: usize,
    /// 每一类的槽位，各自摆着哪一条；`None` 是空闲。
    pools: Vec<Vec<Option<usize>>>,
    anchor: usize,
    shift: f64,
}

impl VirtualList {
    #[must_use]
    pub fn new(config: Config) -> Self {
        Self {
            config: Config {
                lanes: config.lanes.max(1),
                ..config
            },
            viewport: Viewport::default(),
            kinds: Vec::new(),
            sizes: Vec::new(),
            known: Vec::new(),
            offsets: vec![0.],
            stale_from: 0,
            pools: Vec::new(),
            anchor: 0,
            shift: 0.,
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.sizes.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.sizes.is_empty()
    }

    /// 全部条目占的主轴长度。
    pub fn total(&mut self) -> f32 {
        if self.is_empty() {
            return 0.;
        }
        (self.row_start(self.rows()) - f64::from(self.config.spacing)) as f32
    }

    /// `index` 这条的位置，也用来滚动定位。越界时给末尾。
    pub fn placement(&mut self, index: usize) -> Placement {
        let lanes = self.config.lanes;
        let gap = self.config.cross_spacing;
        let cross_size = ((self.viewport.cross - gap * (lanes - 1) as f32) / lanes as f32).max(0.);
        let index = index.min(self.len());
        Placement {
            main: self.row_start(index / lanes) as f32,
            cross: (index % lanes) as f32 * (cross_size + gap),
            cross_size,
        }
    }

    /// `kind` 这一池的槽位，按号排列，各自摆着哪一条；`None` 是空闲的。
    #[must_use]
    pub fn slots(&self, kind: usize) -> &[Option<usize>] {
        self.pools.get(kind).map_or(&[], Vec::as_slice)
    }

    /// 清空，连槽位一起丢（换了一批完全不同的数据）。可见区保留。
    pub fn clear(&mut self) {
        let mut fresh = Self::new(self.config);
        fresh.viewport = self.viewport;
        *self = fresh;
    }

    /// 从 `at` 起删掉 `removed` 条、插入 `kinds` 这些。越界的部分忽略。
    pub fn splice(&mut self, at: usize, removed: usize, kinds: &[usize], hold: Hold) {
        let at = at.min(self.len());
        let removed = removed.min(self.len() - at);
        let added = kinds.len();
        let held = self.anchor.min(self.len());
        let before = self.row_start(held / self.config.lanes);

        let sizes: Vec<f32> = kinds.iter().map(|kind| self.estimate(*kind)).collect();
        let fixed = matches!(self.config.sizing, Sizing::Fixed(_));
        self.kinds.splice(at..at + removed, kinds.iter().copied());
        self.sizes.splice(at..at + removed, sizes);
        self.known
            .splice(at..at + removed, std::iter::repeat_n(fixed, added));
        self.mark_stale(at);

        let moved = |index: usize| {
            if index < at {
                Some(index)
            } else if index < at + removed {
                None
            } else {
                Some(index - removed + added)
            }
        };
        for slot in self.pools.iter_mut().flatten() {
            *slot = slot.and_then(moved);
        }
        // 锚点自己被删时由补到它位置上的那条接替。锚点原本不指着任何一条（空列表、
        // 还没排过）时不跟着挪：否则往空列表里插 n 条，锚点会被当成插入点之后的那条
        // 挪到 n、越过末尾，之后换列数、换格高按它算出一大截修正，把可见区推出列表。
        self.anchor = if held < self.len() - added + removed {
            moved(held).unwrap_or(at)
        } else {
            held.min(self.len().saturating_sub(1))
        };
        if hold == Hold::Content {
            self.shift += self.row_start(self.anchor / self.config.lanes) - before;
        }
    }

    /// 换掉 `index` 这条的类型（数据更新后结构变了）。尺寸重新估。
    pub fn set_kind(&mut self, index: usize, kind: usize) {
        if self.kinds.get(index).is_some_and(|old| *old != kind) {
            self.splice(index, 1, &[kind], Hold::Flow);
        }
    }

    /// 宿主量到了 `index` 这条的真实主轴尺寸。变了返回 true，之后要 [`Self::relayout`]。
    pub fn measure(&mut self, index: usize, size: f32) -> bool {
        if matches!(self.config.sizing, Sizing::Fixed(_))
            || index >= self.len()
            || !size.is_finite()
            || size < 0.
        {
            return false;
        }
        self.known[index] = true;
        if (self.sizes[index] - size).abs() < SIZE_EPSILON {
            return false;
        }
        let row = index / self.config.lanes;
        let before = self.row_size(row);
        self.sizes[index] = size;
        if row < self.anchor / self.config.lanes {
            self.shift += f64::from(self.row_size(row) - before);
        }
        self.mark_stale(index);
        true
    }

    /// 固定尺寸变了（窗口宽度变化后封面跟着变高）。对不定尺寸的列表没有作用。
    pub fn set_fixed_size(&mut self, size: f32) {
        if !matches!(self.config.sizing, Sizing::Fixed(old) if old != size) {
            return;
        }
        let row = self.anchor.min(self.len().saturating_sub(1)) / self.config.lanes;
        let before = self.row_start(row);
        self.config.sizing = Sizing::Fixed(size);
        self.sizes.fill(size);
        self.mark_stale(0);
        self.shift += self.row_start(row) - before;
    }

    /// 网格换列数。看着的那一行留在原处。
    pub fn set_lanes(&mut self, lanes: usize) {
        let lanes = lanes.max(1);
        if lanes == self.config.lanes {
            return;
        }
        let anchor = self.anchor.min(self.len().saturating_sub(1));
        let before = self.row_start(anchor / self.config.lanes);
        self.config.lanes = lanes;
        self.mark_stale(0);
        self.shift += self.row_start(anchor / lanes) - before;
    }

    /// 滚动或可见区变了。副轴变了的话量过的尺寸都不再可信，留着当估值、等重新量。
    pub fn set_viewport(&mut self, viewport: Viewport) {
        if viewport.extent <= 0. {
            return;
        }
        if (viewport.cross - self.viewport.cross).abs() > CROSS_EPSILON
            && matches!(self.config.sizing, Sizing::Measured { .. })
        {
            self.known.fill(false);
        }
        self.viewport = viewport;
    }

    /// 还没交给宿主的滚动修正量，取走即清零。正数表示看着的内容往主轴正方向挪了，
    /// 滚动位置要加上它。
    pub fn take_shift(&mut self) -> f32 {
        std::mem::take(&mut self.shift) as f32
    }

    /// 按眼下的可见区重新分配槽位。看不见时（`extent` 为 0）不动。
    pub fn relayout(&mut self) -> Update {
        if self.viewport.extent <= 0. {
            return Update::default();
        }
        // 修正量还没被宿主加进滚动位置，先按加过的算，免得来回折腾。
        let top = f64::from(self.viewport.offset) + self.shift;
        let bottom = top + f64::from(self.viewport.extent);
        let overscan = f64::from(self.config.overscan);
        let range = self.items_between(top - overscan, bottom + overscan);
        self.anchor = self.pick_anchor(top, bottom);

        let mut shown = vec![false; range.len()];
        for (kind, pool) in self.pools.iter_mut().enumerate() {
            for slot in pool {
                let Some(index) = *slot else { continue };
                if range.contains(&index) && self.kinds[index] == kind {
                    shown[index - range.start] = true;
                } else {
                    *slot = None;
                }
            }
        }
        let mut binds = Vec::new();
        for index in range.clone().filter(|index| !shown[index - range.start]) {
            let kind = self.kinds[index];
            if self.pools.len() <= kind {
                self.pools.resize_with(kind + 1, Vec::new);
            }
            let pool = &mut self.pools[kind];
            let slot = pool.iter().position(Option::is_none).unwrap_or_else(|| {
                pool.push(None);
                pool.len() - 1
            });
            pool[slot] = Some(index);
            binds.push(Bind { kind, slot, index });
        }
        Update { binds }
    }

    fn rows(&self) -> usize {
        self.len().div_ceil(self.config.lanes)
    }

    fn row_size(&self, row: usize) -> f32 {
        let start = row * self.config.lanes;
        let end = (start + self.config.lanes).min(self.len());
        self.sizes[start.min(end)..end]
            .iter()
            .copied()
            .fold(0., f32::max)
    }

    fn mark_stale(&mut self, index: usize) {
        self.stale_from = self.stale_from.min(index / self.config.lanes);
    }

    fn refresh_offsets(&mut self) {
        let rows = self.rows();
        let from = self.stale_from.min(rows);
        self.offsets.truncate(from + 1);
        let mut at = self.offsets.last().copied().unwrap_or(0.);
        for row in from..rows {
            at += f64::from(self.row_size(row)) + f64::from(self.config.spacing);
            self.offsets.push(at);
        }
        self.stale_from = usize::MAX;
    }

    /// 第 `row` 行的起点；超出末行时是末行之后。
    fn row_start(&mut self, row: usize) -> f64 {
        if self.stale_from != usize::MAX {
            self.refresh_offsets();
        }
        self.offsets[row.min(self.offsets.len() - 1)]
    }

    /// 与 `[from, to)` 有交集的条目。
    fn items_between(&mut self, from: f64, to: f64) -> Range<usize> {
        let rows = self.rows();
        if rows == 0 {
            return 0..0;
        }
        let _ = self.row_start(0);
        // 行 r 占 [offsets[r], offsets[r + 1])，间距算在前一行里。
        let first = self.offsets[1..].partition_point(|end| *end <= from);
        let last = self.offsets[..rows].partition_point(|start| *start < to);
        let lanes = self.config.lanes;
        let end = (last * lanes).min(self.len());
        (first * lanes).min(end)..end
    }

    fn pick_anchor(&mut self, top: f64, bottom: f64) -> usize {
        let visible = self.items_between(top, bottom);
        if visible.is_empty() {
            // 整个列表都在可见区之前（已经滚过头）或之后。
            return if top > 0. {
                self.len().saturating_sub(1)
            } else {
                0
            };
        }
        visible
            .clone()
            .find(|index| self.known[*index])
            .unwrap_or(visible.start)
    }

    /// 新条目先按多大占位。定下后不随别的条目再变，否则滚动中总长一直在跳。
    fn estimate(&self, kind: usize) -> f32 {
        let fallback = match self.config.sizing {
            Sizing::Fixed(size) => return size,
            Sizing::Measured { estimate } => estimate,
        };
        let (mut sum, mut count) = (0., 0u16);
        for index in (0..self.len())
            .rev()
            .filter(|index| self.known[*index] && self.kinds[*index] == kind)
            .take(ESTIMATE_SAMPLES)
        {
            sum += self.sizes[index];
            count += 1;
        }
        if count == 0 {
            fallback
        } else {
            sum / f32::from(count)
        }
    }
}
