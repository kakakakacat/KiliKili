//! 用 Slint 测试后端驱动真实控件的测试。
//!
//! 每个测试自己用 `slint!` 声明一个小窗口，只引入要测的 `.slint` 组件。
//! Slint 的平台按线程注册，libtest 每个测试一个线程，所以各测试分别
//! `init_no_event_loop()` 不会互相冲突。

mod bottom_sheet;
mod cat_motion;
mod chat_slots;
mod detail_theme;
mod dyn_slots;
mod dyn_up_slots;
mod dyn_video_cover;
mod emote_slots;
mod fast_fling;
mod feed_grid;
mod glass_card;
mod grid_slots;
mod hero_banner;
mod home_refresh;
mod leftover_slots;
mod live_slots;
mod login_panel;
mod messages;
mod mine_tools;
mod msg_slots;
mod offline_cache;
mod player_back;
mod player_layout;
mod player_menu;
mod reply_compose;
mod reply_text;
mod search_page;
mod session_slots;
mod slot_axes;
mod slots;
mod space_slots;
mod strip_slots;
mod tab_grids;
mod tree_walk;
mod user_slots;
mod vertical_slots;
mod window_backing;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod windows_tab_motion;

use slint::platform::{PointerEventButton, WindowEvent};
use slint::{LogicalPosition, Window};

fn click(window: &Window, x: f32, y: f32) {
    let position = LogicalPosition::new(x, y);
    let button = PointerEventButton::Left;
    window.dispatch_event(WindowEvent::PointerPressed { position, button });
    window.dispatch_event(WindowEvent::PointerReleased { position, button });
}
