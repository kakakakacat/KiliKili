//! 软键盘占高的胶水（#868）：app.slint 把窗口的 `virtual-keyboard-*` 折成
//! 「从窗口底边往上挡了多高」经 `SoftKeyboard.report` 报过来，滤成目标占高
//! 写回 `SoftKeyboard.covered`。
//!
//! 怎么滤是规则，在 `bili_core::soft_keyboard`；这里只给它时钟，并在它等动画
//! 终点超时的时候用定时器叫它收尾。

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use bili_core::soft_keyboard::KeyboardInsetFilter;
use slint::ComponentHandle;

use crate::{AppWindow, SoftKeyboard};

pub fn install(app: &AppWindow) {
    let start = Instant::now();
    let filter = Rc::new(RefCell::new(KeyboardInsetFilter::new()));
    let timer = Rc::new(slint::Timer::default());
    let weak = app.as_weak();
    app.global::<SoftKeyboard>().on_report(move |covered| {
        let now = elapsed_ms(start);
        let (target, deadline) = {
            let mut f = filter.borrow_mut();
            let target = f.observe(covered, now);
            (target, f.deadline())
        };
        publish(&weak, target);
        match deadline {
            Some(deadline) => {
                let filter = Rc::clone(&filter);
                let weak = weak.clone();
                timer.start(
                    slint::TimerMode::SingleShot,
                    Duration::from_millis(deadline.saturating_sub(now)),
                    move || {
                        let target = filter.borrow_mut().settle(elapsed_ms(start));
                        publish(&weak, target);
                    },
                );
            }
            None => timer.stop(),
        }
    });
}

fn publish(weak: &slint::Weak<AppWindow>, covered: f32) {
    if let Some(app) = weak.upgrade() {
        app.global::<SoftKeyboard>().set_covered(covered);
    }
}

fn elapsed_ms(start: Instant) -> u64 {
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
}
