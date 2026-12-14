//! iOS 的汉字回退（#206）：注册自带的 Noto Sans SC，作为汉字的回退字体。
//!
//! iOS 上 Slint 找不到能画的简体中文字体，没写明字体的中文全是方块：
//! - 苹方（SC/TC/HK/MO 各字重）只有 Apple 的 `hvgl` 轮廓表，没有 `glyf` /
//!   `CFF `，Slint 底下的 fontique / skrifa 画不了。fontique 的 CoreText 后端
//!   因此也没把它列进集合，汉字（`Hani`）的回退列表是空的。2026-12-04 在
//!   iOS 27.3 真机上逐表读出确认过，「从 CoreText 读出苹方再注册」走不通。
//! - 系统里能画的 CJK 字体只有冬青黑体（Hiragino Sans，日文字形），缺
//!   「弹」这类简体专用字。
//!
//! 所以自带一份可变字重的 Noto Sans SC（与思源黑体同源，SIL OFL 1.1，许可证
//! 原文 `fonts/NotoSansSC-OFL.txt`），一个文件覆盖界面用到的 400–700 四个
//! 字重，简繁都全。字体文件不进仓库，由 `tool/fetch-cjk-font.sh` 下载；
//! `build.rs` 在 iOS 构建时检查它在不在。
//!
//! 只把它设为汉字（和注音）的回退：拉丁字母、数字仍用系统字体，日文语境
//! （`ja`）的汉字回退不动。Rust 字体栈哪天支持 `hvgl`，就可以删掉这份字体，
//! 改回用系统的苹方。

use std::sync::Arc;

use super::fontique::{self, Blob, FallbackKey, Script};

/// 编进二进制：iOS 的可执行文件按页映射，只读数据不占常驻内存。
static NOTO_SANS_SC: &[u8] = include_bytes!("../fonts/NotoSansSC-VF.ttf");

/// `Hani` 是 Unicode 给汉字的书写系统；`Bopo`（注音）也只有中文字体有字形。
const SCRIPTS: [[u8; 4]; 2] = [*b"Hani", *b"Bopo"];

/// fontique 按「书写系统 + 语言」分别记回退，语言未知时查不带语言的那一项。
/// 常见的中文语言标签都填上，免得系统语言是 zh-Hans 时又查到空表。
const LOCALES: [&str; 6] = ["zh", "zh-Hans", "zh-CN", "zh-Hant", "zh-TW", "zh-HK"];

pub fn install_han_fallback(collection: &mut fontique::Collection) {
    let registered = collection.register_fonts(Blob::new(Arc::new(NOTO_SANS_SC)), None);
    let Some(&(family, _)) = registered.first() else {
        eprintln!("[fonts] 自带中文字体解析失败，iOS 上的中文会显示成方块（#206）");
        return;
    };
    for script in SCRIPTS {
        let script = Script::from_bytes(script);
        collection.set_fallbacks(FallbackKey::new(script, None), std::iter::once(family));
        for locale in LOCALES {
            collection.set_fallbacks(FallbackKey::from((script, locale)), std::iter::once(family));
        }
    }
}

/// 清掉旧版留下的 mpv 字幕字体缓存（#889，所有者 12-15 决定清掉）。
///
/// #861 起曾把同一份 Noto Sans SC 复制到
/// `Library/Caches/kk-fonts/` 交给 libass；#889 改成自己画字幕后没人再读它。
/// 进程里只做一次，放到后台线程删，不拖启动；目录不在就什么都不做。
pub fn remove_legacy_subtitle_fonts() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let Some(home) = std::env::var_os("HOME") else {
            return;
        };
        let dir = std::path::PathBuf::from(home).join("Library/Caches/kk-fonts");
        let spawned = std::thread::Builder::new()
            .name("kk-fonts-cleanup".into())
            .spawn(move || match std::fs::remove_dir_all(&dir) {
                Ok(()) => eprintln!("[fonts] 已清掉旧的字幕字体缓存 {}", dir.display()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => eprintln!("[fonts] 旧的字幕字体缓存删不掉：{e}"),
            });
        if let Err(e) = spawned {
            eprintln!("[fonts] 起不了清理线程：{e}");
        }
    });
}
