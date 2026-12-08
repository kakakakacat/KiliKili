//! Android：问系统简体中文用哪个字体（#764）。
//!
//! NDK 的 `AFontMatcher`（API 29 起）按「族名 + 语言 + 文字」给出系统实际会用的
//! 字体文件与 ttc 序号，与原生控件的选择一致（小米上是 MiSans，AOSP 上是
//! `NotoSansCJK-Regular.ttc` 的简体那一面）。不用 fontique 读 `fonts.xml` 的
//! 结果：它只认 `postScriptName`、不看 `index`，简体会落到日文那一面。
//!
//! minSdk 是 24，所以不直接链这几个符号（API 28 及以下装上就起不来），运行时
//! 从 `libandroid.so` 里 `dlsym`，拿不到就返回 `None`，交给调用处按族名找。

use std::ffi::{CStr, c_char, c_void};
use std::path::Path;
use std::sync::Arc;

use slint::fontique_012::fontique::{self, Blob, FamilyId, SourceKind};

type CreateFn = unsafe extern "C" fn() -> *mut c_void;
type DestroyFn = unsafe extern "C" fn(*mut c_void);
type SetLocalesFn = unsafe extern "C" fn(*mut c_void, *const c_char);
type MatchFn =
    unsafe extern "C" fn(*const c_void, *const c_char, *const u16, u32, *mut u32) -> *mut c_void;
type PathFn = unsafe extern "C" fn(*const c_void) -> *const c_char;
type IndexFn = unsafe extern "C" fn(*const c_void) -> usize;
type CloseFn = unsafe extern "C" fn(*mut c_void);

/// 系统给简体中文的字体在集合里的族；系统扫描没收进来的（如厂商放在别的分区）
/// 读文件注册一次。
pub fn system_han_family(collection: &mut fontique::Collection) -> Option<FamilyId> {
    let (path, index) = match_han()?;
    let path = Path::new(&path);
    let found = collection
        .family_ids()
        .collect::<Vec<_>>()
        .into_iter()
        .find(|&id| {
            collection.family(id).is_some_and(|f| {
                f.fonts().iter().any(|font| {
                    font.index() == index
                        && matches!(font.source().kind(), SourceKind::Path(p) if p.as_ref() == path)
                })
            })
        });
    if found.is_some() {
        return found;
    }
    let bytes = std::fs::read(path).ok()?;
    collection
        .register_fonts(Blob::new(Arc::new(bytes)), None)
        .into_iter()
        .find(|(_, fonts)| fonts.iter().any(|f| f.index() == index))
        .map(|(id, _)| id)
}

/// `AFontMatcher` 对「中文」在 `zh-Hans` 下给出的字体文件与 ttc 序号。
fn match_han() -> Option<(String, u32)> {
    // SAFETY：`libandroid.so` 是系统库，进程里早已加载，`dlopen` 只是取句柄、
    // 不卸载；函数签名照 NDK `font_matcher.h` / `font.h`。
    unsafe {
        let lib = libc::dlopen(c"libandroid.so".as_ptr(), libc::RTLD_NOW);
        if lib.is_null() {
            return None;
        }
        let sym = |name: &CStr| {
            let p = libc::dlsym(lib, name.as_ptr());
            (!p.is_null()).then_some(p)
        };
        let create = std::mem::transmute::<*mut c_void, CreateFn>(sym(c"AFontMatcher_create")?);
        let destroy = std::mem::transmute::<*mut c_void, DestroyFn>(sym(c"AFontMatcher_destroy")?);
        let set_locales =
            std::mem::transmute::<*mut c_void, SetLocalesFn>(sym(c"AFontMatcher_setLocales")?);
        let matcher_match =
            std::mem::transmute::<*mut c_void, MatchFn>(sym(c"AFontMatcher_match")?);
        let font_path = std::mem::transmute::<*mut c_void, PathFn>(sym(c"AFont_getFontFilePath")?);
        let font_index =
            std::mem::transmute::<*mut c_void, IndexFn>(sym(c"AFont_getCollectionIndex")?);
        let font_close = std::mem::transmute::<*mut c_void, CloseFn>(sym(c"AFont_close")?);

        let matcher = create();
        if matcher.is_null() {
            return None;
        }
        set_locales(matcher, c"zh-Hans".as_ptr());
        let text: Vec<u16> = "中文".encode_utf16().collect();
        let mut run = 0u32;
        let font = matcher_match(
            matcher,
            c"sans-serif".as_ptr(),
            text.as_ptr(),
            u32::try_from(text.len()).unwrap_or(0),
            &mut run,
        );
        destroy(matcher);
        if font.is_null() {
            return None;
        }
        let path = font_path(font);
        let result = (!path.is_null()).then(|| {
            (
                CStr::from_ptr(path).to_string_lossy().into_owned(),
                u32::try_from(font_index(font)).unwrap_or(0),
            )
        });
        font_close(font);
        eprintln!("[fonts] 系统给简体中文的字体：{result:?}");
        result
    }
}
