//! 详情页的分享菜单（#389，基线 `UgcIntroController.actionShareVideo`）。
//!
//! 链接怎么拼（`?p=`、精确分享的 `t=`）在 `bili_core::share_link`，与 Flutter
//! 共用。这里只有宿主的活：剪贴板、浏览器 / 其它 app、系统分享、轻提示。
//!
//! 「分享至动态」（#499，登录了才有）开 #497 的转发面板带上这条稿件；「分享至
//! 消息」（#560，登录了才有）开 [`crate::whisper::pm_share`] 的分享面板，卡片是
//! `bili_domain::im_share::ShareCard::Video`。

#[cfg(not(any(target_os = "android", target_os = "ios")))]
use std::cell::RefCell;

use bili_core::share_link;
use slint::ComponentHandle;

use crate::session::Session;
use crate::{AppWindow, DetailFeed, ShareAction};

/// 移动端才有系统分享（桌面不显示，基线 `PlatformUtils.isMobile` 同）。
const SYSTEM_SHARE: bool = cfg!(any(target_os = "android", target_os = "ios"));

#[cfg(not(any(target_os = "android", target_os = "ios")))]
crate::ui_local::ui_local! {
    /// 剪贴板实例常驻：Linux 上剪贴板内容由持有者进程提供，实例一丢内容就
    /// 跟着没了（arboard 文档的要求）。
    static CLIPBOARD: RefCell<Option<arboard::Clipboard>> = const { RefCell::new(None) };
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, session: std::sync::Arc<Session>) {
    let ui = app.global::<DetailFeed>();
    ui.set_share_system(SYSTEM_SHARE);
    let weak = app.as_weak();
    ui.on_share_prepare(move || {
        let Some(app) = weak.upgrade() else { return };
        let precise = current().is_some_and(|(_, link)| link.precise_url.is_some());
        let ui = app.global::<DetailFeed>();
        ui.set_share_precise(precise);
        ui.set_share_login(session.main_account().is_some());
    });
    let weak = app.as_weak();
    ui.on_share_run(move |action| {
        if let Some(app) = weak.upgrade() {
            share(&app, action);
        }
    });
}

/// 当前视频与它的分享链接；详情还没摆出来时为 `None`。
fn current() -> Option<(crate::detail::ShareTarget, share_link::UgcShareLink)> {
    let target = crate::detail::share_target()?;
    let played = crate::player::position_ms(&target.bvid).and_then(|ms| i64::try_from(ms).ok());
    let link = share_link::ugc(&target.bvid, target.part_index, played);
    Some((target, link))
}

fn share(app: &AppWindow, action: ShareAction) {
    let Some((target, link)) = current() else {
        return;
    };
    match action {
        ShareAction::Copy => copy(app, &link.url),
        ShareAction::CopyPrecise => {
            // 菜单打开之后位置可能归零（换 P、重开），那就退回普通链接。
            copy(app, link.precise_url.as_deref().unwrap_or(&link.url));
        }
        ShareAction::OpenExternal => {
            if let Err(e) = webbrowser::open(&link.url) {
                eprintln!("[share] 打开 {} 失败：{e}", link.url);
                crate::toast::show(app, "打开失败", false);
            }
        }
        ShareAction::Dynamic => crate::dyn_publish::open_repost_video(
            target.aid,
            target.pic,
            &target.title,
            Some(target.up_name),
        ),
        ShareAction::Message => {
            // 基线字面量里封面是 `pic!`：没有就抛错、弹提示。
            let Some(cover) = target.pic else {
                crate::toast::show(app, "这条稿件缺少封面，无法分享", false);
                return;
            };
            crate::whisper::pm_share::open(bili_domain::im_share::ShareCard::Video {
                aid: target.aid,
                title: target.title,
                cover,
                author_name: target.up_name,
                author_mid: target.up_mid,
            });
        }
        ShareAction::System => {
            // 文案与基线一致：「标题 UP主: 名字 - 链接」。
            let text = format!("{} UP主: {} - {}", target.title, target.up_name, link.url);
            system_share(app, &text);
        }
    }
}

/// 复制并提示「已复制」（基线 `Utils.copyText`）。
fn copy(app: &AppWindow, text: &str) {
    copy_text(app, text, "已复制");
}

/// 复制并弹出给定的提示（登录页复制二维码链接也用，#408）。
pub fn copy_text(app: &AppWindow, text: &str, toast: &str) {
    match write_text(text) {
        Ok(()) => {
            eprintln!("[share] 已复制 {text}");
            crate::toast::show(app, toast, false);
        }
        Err(e) => {
            eprintln!("[share] 复制失败：{e}");
            crate::toast::show(app, "复制失败", false);
        }
    }
}

/// 写剪贴板。Android / iOS 没有 arboard 后端，走 `ClipboardManager`（#448）/
/// `UIPasteboard`（#449）。
fn write_text(text: &str) -> Result<(), String> {
    #[cfg(target_os = "android")]
    return crate::android_host::set_clipboard(text);
    #[cfg(target_os = "ios")]
    return crate::ios_host::set_clipboard(text);
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    CLIPBOARD.with_borrow_mut(|slot| {
        if slot.is_none() {
            *slot = Some(arboard::Clipboard::new().map_err(|e| e.to_string())?);
        }
        match slot.as_mut() {
            Some(c) => c.set_text(text).map_err(|e| e.to_string()),
            None => Err("剪贴板不可用".to_owned()),
        }
    })
}

/// 读剪贴板里的文字（「我的评论」从剪贴板导入，#432）。没有文字时为空串。
pub fn read_text() -> Result<String, String> {
    #[cfg(target_os = "android")]
    return crate::android_host::clipboard_text();
    #[cfg(target_os = "ios")]
    return crate::ios_host::clipboard_text();
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    CLIPBOARD.with_borrow_mut(|slot| {
        if slot.is_none() {
            *slot = Some(arboard::Clipboard::new().map_err(|e| e.to_string())?);
        }
        match slot.as_mut() {
            Some(c) => match c.get_text() {
                Ok(t) => Ok(t),
                Err(arboard::Error::ContentNotAvailable) => Ok(String::new()),
                Err(e) => Err(e.to_string()),
            },
            None => Err("剪贴板不可用".to_owned()),
        }
    })
}

/// 移动端系统分享面板（基线 `Utils.shareText`）。Android 走 `ACTION_SEND`
/// （#448），iOS 弹 `UIActivityViewController`（#449）；失败时退回复制文案。
pub fn system_share(app: &AppWindow, text: &str) {
    #[cfg(target_os = "android")]
    if let Err(e) = crate::android_host::share_text(text) {
        eprintln!("[share] 系统分享失败，改为复制：{e}");
    } else {
        return;
    }
    #[cfg(target_os = "ios")]
    match crate::ios_host::share_text(text) {
        Ok(()) => return,
        Err(e) => eprintln!("[share] 系统分享失败，改为复制：{e}"),
    }
    copy(app, text);
}

/// 调试（`KK_NAV=…:share=copy`）：直接执行一个分享动作，打印剪贴板读回的内容。
pub fn debug_run(app: &AppWindow, action: &str) {
    let action = match action {
        "copy" => ShareAction::Copy,
        "copy-precise" => ShareAction::CopyPrecise,
        "open-external" => ShareAction::OpenExternal,
        "system" => ShareAction::System,
        "message" => ShareAction::Message,
        "menu" => {
            let ui = app.global::<DetailFeed>();
            ui.invoke_share_prepare();
            ui.set_debug_share_menu(ui.get_debug_share_menu() + 1);
            return;
        }
        _ => return,
    };
    share(app, action);
    let back = read_text().ok();
    eprintln!("[share] 剪贴板读回：{back:?}");
}
