//! 用 Slint 测试后端驱动真实控件的测试（#384 评论排版、#727 底部弹窗）。
//!
//! 每个测试自己用 `slint!` 声明一个小窗口，只引入要测的 `.slint` 组件。
//! Slint 的平台按线程注册，libtest 每个测试一个线程，所以各测试分别
//! `init_no_event_loop()` 不会互相冲突。

mod bottom_sheet;
mod reply_text;
