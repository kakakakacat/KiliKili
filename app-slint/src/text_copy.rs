//! 正文的「复制全部 / 自由复制」（#726，RFC-0001 风险 R9 的降级方案）。
//!
//! 复制哪段字（表情写成 `[名称]`、链接留显示的文字、去掉「全文」之类的
//! 入口）在 `bili_domain::copy_text`，私信沿用 `bili_domain::im_chat::copy_text`；
//! 这里只有宿主的活：写剪贴板（[`crate::share::copy_text`]，arboard / Android
//! `ClipboardManager`）、开小菜单与自由复制框（`ui/text_copy.slint`）。
//!
//! 接入：评论（`reply_write.rs`）、动态（`dyn_menu.rs`）、私信
//! （`whisper/detail/send.rs`）在各自的菜单里调 [`copy`] / [`free`]；视频简介
//! 长按走 `TextCopy.offer`，专栏段落长按走 `article.rs` 再调 [`offer`]。

use slint::ComponentHandle;

use crate::{AppWindow, TextCopy};

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow) {
    let ui = app.global::<TextCopy>();
    let weak = app.as_weak();
    ui.on_offer(move |text| {
        if let (Some(app), Some(text)) = (weak.upgrade(), bili_domain::copy_text::plain(&text)) {
            offer(&app, &text);
        }
    });
    let weak = app.as_weak();
    ui.on_copy_all(move || {
        let Some(app) = weak.upgrade() else { return };
        let ui = app.global::<TextCopy>();
        ui.set_menu_open(false);
        copy(&app, &ui.get_text());
    });
    let weak = app.as_weak();
    ui.on_free_copy(move || {
        let Some(app) = weak.upgrade() else { return };
        let ui = app.global::<TextCopy>();
        ui.set_menu_open(false);
        ui.set_dialog_open(true);
    });
}

/// 复制全部：整段写进剪贴板并提示（基线 `Utils.copyText`）。
pub fn copy(app: &AppWindow, text: &str) {
    crate::share::copy_text(app, text, "已复制");
}

/// 自由复制：把这段字放进只读输入框。
pub fn free(app: &AppWindow, text: &str) {
    let ui = app.global::<TextCopy>();
    ui.set_menu_open(false);
    ui.set_text(text.into());
    ui.set_dialog_open(true);
}

/// 没有现成菜单的地方（简介、专栏段落）：开「复制全部 / 自由复制」小菜单。
pub fn offer(app: &AppWindow, text: &str) {
    let ui = app.global::<TextCopy>();
    ui.set_text(text.into());
    ui.set_dialog_open(false);
    ui.set_menu_open(true);
}
