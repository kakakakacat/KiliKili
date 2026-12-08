//! 系统文件对话框（#448）。
//!
//! 桌面走 rfd（macOS NSOpenPanel、Windows IFileDialog、Linux xdg-desktop-portal），
//! 模态、当场回调。Android 走 SAF（`ACTION_OPEN_DOCUMENT` / `ACTION_CREATE_DOCUMENT`，
//! Java 那半在 `MainActivity.kt`）：结果要等别的 Activity 回来，Slint 线程又不能
//! 停下来等（会和 android-activity 的生命周期互等卡死），所以接口一律是回调。
//!
//! - 选文件：Android 把选中的文件拷进缓存目录（保留原文件名），回调拿到的是
//!   那份拷贝的路径；取消时不回调。
//! - 存文件：调用方先把内容准备好，交给 [`save_bytes`]；Android 先写进缓存目录，
//!   用户选好位置后由 Java 拷过去。
//! - 选文件夹（离线缓存路径）只在桌面有：基线移动端不给改（`resolve_root`
//!   在移动端也不认自定义路径），Android 上 [`pick_folder`] 恒为 `None`。
//!
//! iOS 也没有 rfd 后端，走 UIKit（#449，ObjC 那半在 `ios/bridge.m` §6）：选图从
//! 相册（PHPicker），选别的从文件 App（UIDocumentPicker），都拷进临时目录再回调；
//! 存文件先写进临时目录，再「存储到文件」。选文件夹同 Android 不给。
use std::path::{Path, PathBuf};

/// 常用的图片扩展名（各页基线一致）。
pub const IMAGES: (&str, &[&str]) = ("图片", &["jpg", "jpeg", "png", "webp", "gif", "bmp"]);

/// 选一个文件。`filter` 是（显示名，扩展名）。取消时不调 `done`。
pub fn pick_file(title: &str, filter: (&str, &[&str]), done: impl FnOnce(PathBuf) + 'static) {
    pick(title, filter, false, move |paths| {
        if let Some(p) = paths.into_iter().next() {
            done(p);
        }
    });
}

/// 选多个文件。取消时不调 `done`。
pub fn pick_files(title: &str, filter: (&str, &[&str]), done: impl FnOnce(Vec<PathBuf>) + 'static) {
    pick(title, filter, true, done);
}

fn pick(
    title: &str,
    filter: (&str, &[&str]),
    multiple: bool,
    done: impl FnOnce(Vec<PathBuf>) + 'static,
) {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let dialog = rfd::FileDialog::new()
            .set_title(title)
            .add_filter(filter.0, filter.1);
        let picked = if multiple {
            dialog.pick_files()
        } else {
            dialog.pick_file().map(|p| vec![p])
        };
        if let Some(paths) = picked.filter(|p| !p.is_empty()) {
            done(paths);
        }
    }
    #[cfg(target_os = "android")]
    {
        let _ = title;
        let mimes = pick_mime_types(filter.1);
        crate::android_host::pick_documents(&mimes, multiple, move |paths| {
            if let Some(paths) = paths {
                done(paths);
            }
        });
    }
    #[cfg(target_os = "ios")]
    {
        let _ = title;
        let images = pick_mime_types(filter.1)
            .iter()
            .all(|m| m.starts_with("image/"));
        crate::ios_host::pick(images, multiple, move |paths| {
            if let Some(paths) = paths {
                done(paths);
            }
        });
    }
}

/// 选一个文件夹，`start` 是起始目录（不存在就不设）。只在桌面有。
pub fn pick_folder(title: &str, start: Option<&Path>) -> Option<PathBuf> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let mut dialog = rfd::FileDialog::new().set_title(title);
        if let Some(dir) = start.filter(|d| d.is_dir()) {
            dialog = dialog.set_directory(dir);
        }
        dialog.pick_folder()
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let _ = (title, start);
        None
    }
}

/// 选保存位置（桌面）。`filter` 是（显示名，扩展名）。Android 用 [`save_bytes`]。
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub fn save_file(title: &str, file_name: &str, filter: (&str, &str)) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title(title)
        .set_file_name(file_name)
        .add_filter(filter.0, &[filter.1])
        .save_file()
}

/// [`save_bytes`] 的结果。
pub enum Saved {
    Done,
    Cancelled,
    Failed(String),
}

/// 弹「另存为」，把 `bytes` 存到用户选的位置。`filter` 是（显示名，扩展名）。
pub fn save_bytes(
    title: &str,
    file_name: &str,
    filter: (&str, &str),
    bytes: Vec<u8>,
    done: impl FnOnce(Saved) + 'static,
) {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let Some(path) = save_file(title, file_name, filter) else {
            return done(Saved::Cancelled);
        };
        done(match std::fs::write(&path, bytes) {
            Ok(()) => Saved::Done,
            Err(e) => {
                let _ = std::fs::remove_file(&path);
                Saved::Failed(e.to_string())
            }
        });
    }
    #[cfg(target_os = "android")]
    {
        use crate::android_host::{self, SaveStatus};
        let _ = title;
        let Some(dir) = android_host::cache_dir().map(|d| d.join("saving")) else {
            return done(Saved::Failed("找不到缓存目录".to_owned()));
        };
        let src = dir.join(file_name);
        if let Err(e) = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&src, bytes)) {
            return done(Saved::Failed(e.to_string()));
        }
        android_host::create_document(&src, file_name, mime_type(filter.1), move |status| {
            done(match status {
                SaveStatus::Saved => Saved::Done,
                SaveStatus::Cancelled => Saved::Cancelled,
                SaveStatus::Failed(e) => Saved::Failed(e),
            });
        });
    }
    #[cfg(target_os = "ios")]
    {
        use crate::ios_host::{self, SaveStatus};
        let _ = (title, filter);
        // 文件名就是用户在文件 App 里看到的名字，不能加前缀去重，所以每次清空
        // 目录；同一时间只有一个存储面板（`ios_host::export`），不会删到别人的。
        let dir = std::env::temp_dir().join("saving");
        let _ = std::fs::remove_dir_all(&dir);
        let src = dir.join(file_name);
        if let Err(e) = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&src, bytes)) {
            return done(Saved::Failed(e.to_string()));
        }
        let written = src.clone();
        ios_host::export(&src, move |status| {
            let _ = std::fs::remove_file(&written);
            done(match status {
                SaveStatus::Saved => Saved::Done,
                SaveStatus::Cancelled => Saved::Cancelled,
                SaveStatus::Failed(e) => Saved::Failed(e),
            });
        });
    }
}

/// 扩展名 → SAF 过滤用的 MIME。图片按扩展名逐个给；别的（JSON、字体、压缩包）
/// 在不少文件管理器里 MIME 认不准，会被灰掉选不了，一律放开成 `*/*`，内容
/// 对不对由调用方读的时候判（基线 `file_picker` 按扩展名过滤，SAF 没有这种过滤）。
#[cfg_attr(not(any(target_os = "android", target_os = "ios")), allow(dead_code))]
fn pick_mime_types(extensions: &[&str]) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for ext in extensions {
        let mime = mime_type(ext);
        if !mime.starts_with("image/") {
            return vec!["*/*"];
        }
        if !out.contains(&mime) {
            out.push(mime);
        }
    }
    if out.is_empty() { vec!["*/*"] } else { out }
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn mime_type(ext: &str) -> &'static str {
    match ext.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "json" => "application/json",
        "txt" => "text/plain",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_map_to_their_mime_types() {
        assert_eq!(
            pick_mime_types(IMAGES.1),
            [
                "image/jpeg",
                "image/png",
                "image/webp",
                "image/gif",
                "image/bmp"
            ]
        );
    }

    #[test]
    fn anything_but_images_opens_everything() {
        assert_eq!(pick_mime_types(&["json", "txt"]), ["*/*"]);
        assert_eq!(pick_mime_types(&["ttf", "otf"]), ["*/*"]);
        assert_eq!(pick_mime_types(&[]), ["*/*"]);
    }
}
