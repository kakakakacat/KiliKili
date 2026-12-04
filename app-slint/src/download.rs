//! 离线缓存的宿主一侧（#643）：只做最薄的接线——按平台给出默认下载目录、读写
//! 「缓存路径」设置、调 `bili_store::download` 扫描。离线缓存页、正在缓存页与
//! 设置页里的「缓存路径」一项随 #650 接上；任务引擎随 #644。
//!
//! 规则都不在这里：目录命名、分组、排序、搜索与缓存路径的取舍在
//! `bili_domain::download`，`entry.json` 的格式与目录读写在
//! `bili_store::download`。
//!
//! 调试：`KK_NAV=…:download-scan` 扫一遍并打印分组；`download-path=<目录>`
//! 设缓存路径后重新扫描，`download-path-reset` 回到默认目录后重新扫描（目录里
//! 不能有逗号）。配 `KK_STORE` 用，别动真实设置。

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use bili_domain::download::{self as rules, DOWNLOAD_PATH_KEY};
use bili_domain::settings::HostPlatform;
use bili_store::download::{self as disk, ResolvedRoot};

use crate::store::Store;

/// Flutter 0.1.0 的应用标识：它的应用支持目录按这个取名。
const FLUTTER_APP_ID: &str = "io.github.kakacat.kilikili";

thread_local! {
    static STORE: RefCell<Option<Rc<Store>>> = const { RefCell::new(None) };
}

pub fn install(store: Rc<Store>) {
    STORE.with(|s| *s.borrow_mut() = Some(store));
}

fn store() -> Option<Rc<Store>> {
    STORE.with(|s| s.borrow().clone())
}

/// 默认下载目录：Flutter 0.1.0 的 `<应用支持目录>/download`（`path_provider`
/// 的 `getApplicationSupportDirectory`），升级后旧缓存还在原处。
///
/// - macOS：Flutter 版是沙盒应用，目录在它的容器里；
/// - Windows：`%APPDATA%\<CompanyName>\<ProductName>`（`windows/runner/Runner.rc`）；
/// - Linux：`$XDG_DATA_HOME/<APPLICATION_ID>`；
/// - Android / iOS：目录随移动端适配再定（同 `store.rs`），先不给。
fn default_root() -> Option<PathBuf> {
    let env = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let support = if cfg!(target_os = "windows") {
        env("APPDATA").map(|d| d.join(FLUTTER_APP_ID).join("kilikili"))
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|h| {
            h.join("Library/Containers")
                .join(FLUTTER_APP_ID)
                .join("Data/Library/Application Support")
                .join(FLUTTER_APP_ID)
        })
    } else if cfg!(any(target_os = "android", target_os = "ios")) {
        None
    } else {
        env("XDG_DATA_HOME")
            .or_else(|| env("HOME").map(|h| h.join(".local/share")))
            .map(|d| d.join(FLUTTER_APP_ID))
    };
    support.map(|d| d.join(rules::DOWNLOAD_DIR))
}

/// 当前的下载根目录。用户设的路径建不出来时退回默认并删掉这项设置（同基线）。
pub fn root() -> Option<ResolvedRoot> {
    let store = store()?;
    let default = default_root()?;
    let custom = store.settings().opt_string(DOWNLOAD_PATH_KEY);
    let desktop = !HostPlatform::current().mobile;
    let resolved = disk::resolve_root(desktop, custom.as_deref(), &default);
    if let Some(reason) = &resolved.rejected_custom {
        eprintln!("缓存路径不可用，改用默认目录：{reason}");
        store.remove_setting(DOWNLOAD_PATH_KEY);
    }
    Some(resolved)
}

/// 设置页「设置新路径」（基线 `_showDownPathDialog`）：路径没变不写。
pub fn set_custom_root(path: &str) {
    let Some(store) = store() else {
        return;
    };
    if store.settings().opt_string(DOWNLOAD_PATH_KEY).as_deref() == Some(path) {
        return;
    }
    store.set_setting(DOWNLOAD_PATH_KEY, path);
}

/// 设置页「重置」：删掉这项设置，回到默认目录。
pub fn reset_root() {
    if let Some(store) = store() {
        store.remove_setting(DOWNLOAD_PATH_KEY);
    }
}

/// 扫一遍并按离线缓存页的分组打印。扫描在调用线程上做（只给调试用）。
fn print_scan() {
    let Some(root) = root() else {
        eprintln!("[download] 这个平台还没有下载目录");
        return;
    };
    eprintln!("[download] 根目录 {}", root.path.display());
    let scan = match disk::scan(&root.path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[download] 扫描失败：{e}");
            return;
        }
    };
    for (path, reason) in &scan.skipped {
        eprintln!("[download] 跳过 {}：{reason}", path.display());
    }
    let facts: Vec<_> = scan.completed.iter().map(|e| e.info.facts()).collect();
    let groups = rules::group(&facts);
    eprintln!(
        "[download] 已完成 {} 条（{} 组），未完成 {} 条",
        scan.completed.len(),
        groups.len(),
        scan.pending.len()
    );
    for g in &groups {
        let head = &scan.completed[g.pages[0].head];
        let title = head
            .info
            .season_info
            .as_ref()
            .map_or(head.info.title.as_str(), |s| s.title.as_str());
        eprintln!(
            "[download]   {title}：{} 格 {} 个视频",
            g.pages.len(),
            g.entry_count()
        );
    }
}

pub fn debug_run(action: &str) {
    if let Some(path) = action.strip_prefix("download-path=") {
        set_custom_root(path);
    } else if action == "download-path-reset" {
        reset_root();
    } else if action != "download-scan" {
        eprintln!("[download] 不认识的动作 {action}");
        return;
    }
    print_scan();
}
