//! 轻提示：显示一行字，2 秒后自动消失；新提示顶掉旧的（基线 SmartDialog
//! 的 toast 同样是覆盖式）。

use std::cell::RefCell;
use std::time::Duration;

use slint::ComponentHandle;

use crate::{AppWindow, Toast};

const SHOW_FOR: Duration = Duration::from_secs(2);

crate::ui_local::ui_local! {
    static TIMER: RefCell<slint::Timer> = RefCell::new(slint::Timer::default());
}

/// 在 UI 线程上调用。`raised`：全屏播放时显示得高一些。
pub fn show(app: &AppWindow, text: &str, raised: bool) {
    let t = app.global::<Toast>();
    t.set_text(text.into());
    t.set_raised(raised);
    t.set_shown(true);
    let weak = app.as_weak();
    TIMER.with(|timer| {
        timer
            .borrow()
            .start(slint::TimerMode::SingleShot, SHOW_FOR, move || {
                if let Some(app) = weak.upgrade() {
                    app.global::<Toast>().set_shown(false);
                }
            });
    });
}
