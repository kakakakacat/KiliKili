//! 系统文件对话框（#448）。
//!
//! 桌面走 rfd（macOS NSOpenPanel、Windows IFileDialog、Linux xdg-desktop-portal）。
//! rfd 没有 Android 后端，那边要走 SAF（`ACTION_OPEN_DOCUMENT` /
//! `ACTION_CREATE_DOCUMENT`）经 JNI 回调，还没接：Android 上一律当作用户取消，
//! 调用方照旧提示「取消保存」之类。随 #448 的系统胶水一起补，补上后删掉这段说明。
//! iOS 同样没有 rfd 后端（要 `UIDocumentPickerViewController` 异步回调），#449 也
//! 还没接，一律当作取消。
use std::path::{Path, PathBuf};

/// 常用的图片扩展名（各页基线一致）。
pub const IMAGES: (&str, &[&str]) = ("图片", &["jpg", "jpeg", "png", "webp", "gif", "bmp"]);

/// 选一个文件。`filter` 是（显示名，扩展名）。
pub fn pick_file(title: &str, filter: (&str, &[&str])) -> Option<PathBuf> {
    pick(title, filter, false).and_then(|p| p.into_iter().next())
}

/// 选多个文件。
pub fn pick_files(title: &str, filter: (&str, &[&str])) -> Option<Vec<PathBuf>> {
    pick(title, filter, true)
}

fn pick(title: &str, filter: (&str, &[&str]), multiple: bool) -> Option<Vec<PathBuf>> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let dialog = rfd::FileDialog::new()
            .set_title(title)
            .add_filter(filter.0, filter.1);
        if multiple {
            dialog.pick_files()
        } else {
            dialog.pick_file().map(|p| vec![p])
        }
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let _ = (title, filter, multiple);
        None
    }
}

/// 选一个文件夹，`start` 是起始目录（不存在就不设）。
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

/// 选保存位置。`filter` 是（显示名，扩展名）。
pub fn save_file(title: &str, file_name: &str, filter: (&str, &str)) -> Option<PathBuf> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        rfd::FileDialog::new()
            .set_title(title)
            .set_file_name(file_name)
            .add_filter(filter.0, &[filter.1])
            .save_file()
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let _ = (title, file_name, filter);
        None
    }
}
