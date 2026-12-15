//! 虚拟化核心的行为测试（#935）。`Host` 模拟宿主：按 `binds` 填槽位、把真实尺寸报回来、
//! 把修正量加进滚动位置。

#![allow(clippy::expect_used)]

use virtual_list::{Config, Hold, Sizing, Update, Viewport, VirtualList};

struct Host {
    list: VirtualList,
    /// 每条的真实尺寸。
    real: Vec<f32>,
    view: Viewport,
    /// 各槽位摆着的条目，由 `binds` 填，用来核对 binds 没有漏。
    slots: Vec<Vec<usize>>,
    binds: usize,
}

impl Host {
    fn new(config: Config, real: Vec<f32>, extent: f32) -> Self {
        let mut list = VirtualList::new(config);
        list.splice(0, 0, &vec![0; real.len()], Hold::Flow);
        let view = Viewport {
            offset: 0.,
            extent,
            cross: 300.,
        };
        let mut host = Self {
            list,
            real,
            view,
            slots: Vec::new(),
            binds: 0,
        };
        host.settle();
        host
    }

    fn apply(&mut self, update: &Update) {
        for bind in &update.binds {
            if self.slots.len() <= bind.kind {
                self.slots.resize(bind.kind + 1, Vec::new());
            }
            let pool = &mut self.slots[bind.kind];
            assert!(bind.slot <= pool.len(), "新增的槽位号要连续");
            if bind.slot == pool.len() {
                pool.push(bind.index);
            } else {
                pool[bind.slot] = bind.index;
            }
            self.binds += 1;
        }
    }

    /// 一直排到稳定，同宿主一帧里的循环。
    fn settle(&mut self) {
        for _ in 0..20 {
            self.list.set_viewport(self.view);
            let update = self.list.relayout();
            self.apply(&update);
            let mut changed = false;
            for index in self.shown() {
                changed |= self.list.measure(index, self.real[index]);
            }
            let update = self.list.relayout();
            self.apply(&update);
            self.view.offset += self.list.take_shift();
            if !changed {
                return;
            }
        }
        panic!("排不稳");
    }

    fn scroll(&mut self, by: f32) {
        self.view.offset += by;
        self.settle();
    }

    fn shown(&self) -> Vec<usize> {
        let mut out: Vec<usize> = self.list.slots(0).iter().flatten().copied().collect();
        out.sort_unstable();
        out
    }

    /// `index` 这条离可见区顶边多远。
    fn on_screen(&mut self, index: usize) -> f32 {
        self.list.placement(index).main - self.view.offset
    }

    /// 可见区里没有空洞，槽位内容与核心记的一致。
    fn check(&mut self) {
        let shown = self.shown();
        assert!(!shown.is_empty());
        assert!(shown.windows(2).all(|w| w[0] + 1 == w[1]), "{shown:?}");
        let first = shown[0];
        let last = shown[shown.len() - 1];
        assert!(first == 0 || self.on_screen(first) <= 0.);
        let end = self.on_screen(last) + self.real[last];
        assert!(last + 1 == self.real.len() || end >= self.view.extent);
        for (slot, index) in self.list.slots(0).iter().enumerate() {
            if let Some(index) = index {
                assert_eq!(self.slots[0][slot], *index, "槽位 {slot} 内容过期");
            }
        }
    }
}

fn uneven(n: usize) -> Vec<f32> {
    (0..n).map(|i| 60. + (i * 37 % 200) as f32).collect()
}

fn close(a: f32, b: f32) {
    assert!((a - b).abs() < 0.1, "{a} != {b}");
}

#[test]
fn slot_count_does_not_grow_with_the_list() {
    let config = Config::measured(120., 100.);
    let run = |n| {
        let mut host = Host::new(config, uneven(n), 600.);
        for _ in 0..30 {
            host.scroll(55.);
            host.check();
        }
        host.list.slots(0).len()
    };
    let (few, many) = (run(30), run(500));
    assert_eq!(few, many);
    assert!(many < 20, "{many}");
}

#[test]
fn scrolling_down_then_up_reuses_slots_and_keeps_offsets() {
    let mut host = Host::new(Config::measured(120., 100.), uneven(200), 600.);
    for _ in 0..40 {
        host.scroll(90.);
        host.check();
    }
    let slots = host.list.slots(0).len();
    for _ in 0..40 {
        host.scroll(-90.);
        host.check();
    }
    // 一路量过来的，回到顶上正好归零。
    close(host.view.offset, 0.);
    assert!(host.list.slots(0).len() <= slots + 2);
    let exact: f32 = host.real[..20].iter().sum();
    close(host.list.placement(20).main, exact);
}

#[test]
fn measuring_rows_above_does_not_move_what_is_on_screen() {
    let mut host = Host::new(Config::measured(120., 100.), uneven(300), 600.);
    // 一下跳到中间：上面都没量过。
    host.scroll(20_000.);
    host.check();
    for _ in 0..60 {
        let top = host.shown();
        let seen = top
            .into_iter()
            .find(|i| host.list.placement(*i).main >= host.view.offset)
            .expect("可见区里有完整的一条");
        let before = host.on_screen(seen);
        host.scroll(-70.);
        close(host.on_screen(seen), before + 70.);
        host.check();
    }
}

#[test]
fn growing_a_visible_row_pushes_the_rest_down() {
    let mut host = Host::new(Config::measured(120., 100.), vec![100.; 50], 600.);
    host.scroll(250.);
    // 第 2 条露着下半截，点了「查看更多」：它自己的顶边不动。
    let top = host.on_screen(2);
    host.real[2] = 400.;
    host.settle();
    close(host.on_screen(2), top);
    close(host.on_screen(3), top + 400.);
    host.check();
}

#[test]
fn insert_and_remove_rebind_the_right_rows() {
    let mut host = Host::new(Config::measured(100., 0.), vec![100.; 30], 300.);
    host.scroll(500.);
    assert_eq!(host.shown(), [5, 6, 7]);

    // 普通列表：上面插一条，内容往下挪，滚动位置不变。
    host.real.insert(0, 100.);
    host.list.splice(0, 0, &[0], Hold::Flow);
    host.settle();
    close(host.view.offset, 500.);
    assert_eq!(host.shown(), [5, 6, 7]);

    // 聊天：上面插三条，看着的不动。
    let before = host.on_screen(6);
    host.real.splice(0..0, [80.; 3]);
    host.list.splice(0, 0, &[0; 3], Hold::Content);
    host.settle();
    close(host.on_screen(9), before);

    // 删掉看着的一条。
    let binds = host.binds;
    host.real.remove(9);
    host.list.splice(9, 1, &[], Hold::Flow);
    host.settle();
    assert!(host.binds > binds);
    assert_eq!(host.list.len(), host.real.len());
    assert!(host.shown().windows(2).all(|w| w[0] + 1 == w[1]));
}

#[test]
fn width_change_remeasures_without_losing_the_place() {
    let mut host = Host::new(Config::measured(120., 100.), uneven(200), 600.);
    for _ in 0..20 {
        host.scroll(200.);
    }
    let seen = host
        .shown()
        .into_iter()
        .find(|i| host.list.placement(*i).main >= host.view.offset)
        .expect("可见区里有完整的一条");
    let before = host.on_screen(seen);
    host.view.cross = 600.;
    for size in &mut host.real {
        *size *= 0.6;
    }
    host.settle();
    host.check();
    // 锚点是可见区第一条，`seen` 最多被它自己缩掉的高度带着走。
    assert!((host.on_screen(seen) - before).abs() < 130.);
}

#[test]
fn grid_lines_up_rows_and_follows_lane_changes() {
    let config = Config {
        sizing: Sizing::Fixed(100.),
        lanes: 3,
        spacing: 10.,
        cross_spacing: 6.,
        overscan: 0.,
    };
    let mut list = VirtualList::new(config);
    list.splice(0, 0, &[0; 20], Hold::Flow);
    list.set_viewport(Viewport {
        offset: 0.,
        extent: 215.,
        cross: 312.,
    });
    list.relayout();
    close(list.total(), 7. * 110. - 10.);
    assert_eq!(list.slots(0).iter().flatten().count(), 6);
    let last = list.placement(5);
    close(last.main, 110.);
    close(last.cross, 2. * 106.);
    close(last.cross_size, 100.);

    // 滚到第 9 条所在的第 3 行，改成 2 列后这一行还在原处。
    list.set_viewport(Viewport {
        offset: 330.,
        extent: 215.,
        cross: 312.,
    });
    list.relayout();
    list.set_lanes(2);
    close(list.take_shift(), 110.);
    close(list.placement(9).main, 440.);
    // 封面变高同理。
    list.set_viewport(Viewport {
        offset: 440.,
        extent: 215.,
        cross: 312.,
    });
    list.relayout();
    list.set_fixed_size(150.);
    close(list.take_shift(), 200.);
}

/// 宿主常见的顺序：列表先建好（空的），数据进来，之后才第一次报可见区、列数和格高。
/// 往空列表里插入不能把锚点挪出末尾，否则换列数时会算出一大截修正（#938）。
#[test]
fn first_layout_after_filling_an_empty_grid_starts_at_the_top() {
    let mut list = VirtualList::new(Config {
        sizing: Sizing::Fixed(100.),
        lanes: 1,
        spacing: 8.,
        cross_spacing: 8.,
        overscan: 100.,
    });
    list.relayout();
    list.splice(0, 0, &[0; 500], Hold::Flow);
    list.relayout();
    list.set_viewport(Viewport {
        offset: -50.,
        extent: 600.,
        cross: 400.,
    });
    list.set_lanes(3);
    list.set_fixed_size(168.);
    let update = list.relayout();
    close(list.take_shift(), 0.);
    assert!(update.binds.iter().any(|b| b.index == 0), "{update:?}");
    close(list.placement(0).main, 0.);
}

#[test]
fn uneven_grid_row_takes_the_tallest() {
    let mut list = VirtualList::new(Config {
        lanes: 2,
        ..Config::measured(100., 0.)
    });
    list.splice(0, 0, &[0; 4], Hold::Flow);
    assert!(list.measure(0, 80.));
    close(list.placement(2).main, 100.);
    assert!(list.measure(1, 60.));
    close(list.placement(2).main, 80.);
}

#[test]
fn horizontal_strip_is_the_same_math() {
    // 横向：主轴是 x，宽度不一，中间有间距。
    let config = Config {
        spacing: 8.,
        ..Config::measured(90., 50.)
    };
    let mut host = Host::new(config, uneven(80), 390.);
    for _ in 0..50 {
        host.scroll(60.);
    }
    host.check();
    let index = host.shown()[0];
    let exact: f32 = host.real[..index].iter().map(|w| w + 8.).sum();
    close(host.list.placement(index).main, exact);
}

#[test]
fn kinds_have_their_own_pools() {
    let mut list = VirtualList::new(Config {
        sizing: Sizing::Fixed(100.),
        ..Config::measured(0., 0.)
    });
    // 文字、图片交替。
    let kinds: Vec<usize> = (0..40).map(|i| i % 2).collect();
    list.splice(0, 0, &kinds, Hold::Flow);
    let mut view = Viewport {
        offset: 0.,
        extent: 400.,
        cross: 300.,
    };
    for _ in 0..30 {
        list.set_viewport(view);
        for bind in list.relayout().binds {
            assert_eq!(bind.kind, bind.index % 2);
        }
        view.offset += 100.;
    }
    assert_eq!(list.slots(0).len(), 2);
    assert_eq!(list.slots(1).len(), 2);

    // 换了类型就挪到另一池。
    view.offset = 0.;
    list.set_viewport(view);
    list.relayout();
    list.set_kind(0, 1);
    let binds = list.relayout().binds;
    assert!(binds.iter().any(|b| b.index == 0 && b.kind == 1));
    assert!(!list.slots(0).contains(&Some(0)));
}

#[test]
fn hidden_viewport_keeps_the_slots() {
    let mut host = Host::new(Config::measured(100., 0.), vec![100.; 30], 300.);
    host.scroll(500.);
    let shown = host.shown();
    host.list.set_viewport(Viewport::default());
    assert_eq!(host.list.relayout(), Update::default());
    assert_eq!(host.shown(), shown);
}

#[test]
fn list_below_the_fold_is_not_instantiated() {
    let mut list = VirtualList::new(Config::measured(100., 50.));
    list.splice(0, 0, &[0; 10], Hold::Flow);
    // 上面还有 1000 高的内容，列表没露出来。
    list.set_viewport(Viewport {
        offset: -1000.,
        extent: 600.,
        cross: 300.,
    });
    assert!(list.relayout().binds.is_empty());
    close(list.total(), 1000.);
    // 清空后什么都不留。
    list.clear();
    assert!(list.is_empty());
    close(list.total(), 0.);
}

#[test]
fn bad_measurements_are_ignored() {
    let mut list = VirtualList::new(Config::measured(100., 0.));
    list.splice(0, 0, &[0; 2], Hold::Flow);
    assert!(!list.measure(5, 10.));
    assert!(!list.measure(0, f32::NAN));
    assert!(!list.measure(0, -1.));
    close(list.total(), 200.);
}
