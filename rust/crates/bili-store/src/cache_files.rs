//! 缓存目录的大小统计与清除（#611，基线 `v0.1.0:lib/utils/cache_manager.dart`）。
//!
//! 只做文件系统这一层；统计哪些目录、清哪些在 `bili_core::cache_rules`
//! （`bili_core` 不碰 IO，宿主又不该自己写遍历），宿主只给出目录在哪。
//! 都是阻塞 IO，宿主放到后台线程调。

use std::io;
use std::path::Path;

/// 目录下所有文件的总字节数（递归）。目录不存在算 0；读不了的条目跳过——
/// 基线遇错整个返回 0，这里少算几个文件比整行显示 0 更接近实际。
#[must_use]
pub fn dir_size(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0;
    for entry in entries.flatten() {
        // 不跟符号链接：链出去的东西不归这个缓存目录。
        let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if meta.is_dir() {
            total += dir_size(&entry.path());
        } else if meta.is_file() {
            total += meta.len();
        }
    }
    total
}

/// 清空目录里的东西（目录本身留着），`keep` 指向的子目录跳过。
///
/// 基线 `clearLibraryCache` 清临时目录时跳过图片缓存目录（那个由缓存管理器
/// 自己清，它还记着索引）。目录不存在算清完。删不掉的条目不中断，删完返回
/// 第一个错误，让宿主提示「清除失败」。
///
/// # Errors
/// 读目录失败（不存在除外），或有条目删不掉。
pub fn clear_dir(dir: &Path, keep: Option<&Path>) -> io::Result<()> {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let mut first_err = None;
    for entry in entries.flatten() {
        let path = entry.path();
        if keep.is_some_and(|k| k == path) {
            continue;
        }
        let removed = match std::fs::symlink_metadata(&path) {
            Ok(m) if m.is_dir() => std::fs::remove_dir_all(&path),
            Ok(_) => std::fs::remove_file(&path),
            Err(e) => Err(e),
        };
        if let Err(e) = removed
            && e.kind() != io::ErrorKind::NotFound
        {
            first_err.get_or_insert(e);
        }
    }
    first_err.map_or(Ok(()), Err)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn temp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("kk-cache-files-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn size_is_recursive_and_missing_is_zero() {
        let d = temp("size");
        std::fs::write(d.join("a"), [0; 10]).unwrap();
        std::fs::create_dir_all(d.join("sub/deeper")).unwrap();
        std::fs::write(d.join("sub/deeper/b"), [0; 5]).unwrap();
        assert_eq!(dir_size(&d), 15);
        assert_eq!(dir_size(&d.join("missing")), 0);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn clear_keeps_the_directory_and_the_kept_child() {
        let d = temp("clear");
        std::fs::write(d.join("a"), [0; 10]).unwrap();
        std::fs::create_dir_all(d.join("images")).unwrap();
        std::fs::write(d.join("images/x"), [0; 3]).unwrap();
        std::fs::create_dir_all(d.join("other")).unwrap();
        std::fs::write(d.join("other/y"), [0; 3]).unwrap();
        clear_dir(&d, Some(&d.join("images"))).unwrap();
        assert!(d.is_dir());
        assert_eq!(dir_size(&d), 3);
        assert!(d.join("images/x").exists());
        clear_dir(&d, None).unwrap();
        assert_eq!(dir_size(&d), 0);
        assert!(clear_dir(&d.join("missing"), None).is_ok());
        let _ = std::fs::remove_dir_all(d);
    }
}
