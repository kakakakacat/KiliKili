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

/// mpv 字幕（libass）用的中文字体（#877）：`(字体目录, 族名)`，交给
/// `sub-fonts-dir` / `sub-font`。
///
/// 打包的 libmpv 没编进 fontconfig，libass 也没有 Android 字体后端，不给目录就
/// 一个字体都没有，在线 / AI 字幕挂上了却什么都画不出来。这里在缓存目录里放一个
/// 指向系统字体的符号链接；不能把 `sub-fonts-dir` 直接指向 `/system/fonts`，
/// libass 会把目录里的字体全部读进内存。族名取那一面 `name` 表 1 号（libass 0.17
/// 按它和全名匹配，不认 16 号）。
///
/// 先用系统给界面简体中文的字体（`AFontMatcher`），但厂商字体常只覆盖常用汉字
/// （DN-ENG81 的阿里妈妈方圆体没有假名，日文字幕成方框），字幕又不走回退，所以
/// 要求覆盖 [`PROBE`]；不够再按 AOSP 的 Noto Sans CJK 简体那一面等找。
pub fn subtitle_font() -> Option<(std::path::PathBuf, String)> {
    let mut candidates: Vec<(String, Option<u32>)> = Vec::new();
    if let Some((path, index)) = match_han() {
        candidates.push((path, Some(index)));
    }
    // `None`：ttc 里按族名挑简体那一面。
    for path in [
        "/system/fonts/NotoSansCJK-Regular.ttc",
        "/system/fonts/NotoSansSC-Regular.otf",
        "/system/fonts/DroidSansFallbackFull.ttf",
        "/system/fonts/DroidSansFallback.ttf",
    ] {
        if Path::new(path).exists() {
            candidates.push((path.to_owned(), None));
        }
    }
    let mut first = None;
    let mut chosen = None;
    for (path, index) in candidates {
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let Some((index, family, covers)) = inspect(&bytes, index) else {
            continue;
        };
        if covers {
            chosen = Some((path, index, family));
            break;
        }
        first.get_or_insert((path, index, family));
    }
    let (path, index, family) = chosen.or(first)?;
    let dir = crate::android_host::cache_dir()?.join("kk-fonts");
    let ext = Path::new(&path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("ttf");
    let link = dir.join(format!("subtitle.{ext}"));
    let current = std::fs::read_link(&link).ok();
    if current.as_deref() != Some(Path::new(&path)) {
        let made = std::fs::create_dir_all(&dir).and_then(|()| {
            // 系统换了字体（或扩展名变了）就把旧链接都清掉，免得 libass 读两份。
            for entry in std::fs::read_dir(&dir)?.flatten() {
                let _ = std::fs::remove_file(entry.path());
            }
            std::os::unix::fs::symlink(&path, &link)
        });
        if let Err(e) = made {
            eprintln!("[fonts] 字幕字体链接建不起来，在线字幕会不显示：{e}");
            return None;
        }
    }
    eprintln!("[fonts] 字幕字体：{path}（第 {index} 面）族名 {family}");
    Some((dir, family))
}

/// 字幕字体至少要有的字：简体常用字、平假名、片假名（日文 AI 字幕）。
const PROBE: &str = "中文简体あアの";

/// 字体文件里选一面：给了 `index` 就用它，否则挑族名以 " SC" 结尾的那一面
/// （Noto Sans CJK 的 ttc 里简繁日韩各一面）。返回序号、`name` 表 1 号族名
/// （英文优先）、是否覆盖 [`PROBE`]。
fn inspect(bytes: &[u8], index: Option<u32>) -> Option<(u32, String, bool)> {
    use skrifa::MetadataProvider;
    use skrifa::raw::{FileRef, FontRef};
    use skrifa::string::StringId;
    let family = |font: &FontRef| {
        font.localized_strings(StringId::FAMILY_NAME)
            .english_or_first()
            .map(|s| s.to_string())
            .filter(|s| !s.is_empty())
    };
    let (index, font) = match index {
        Some(i) => (i, FontRef::from_index(bytes, i).ok()?),
        None => match FileRef::new(bytes).ok()? {
            FileRef::Font(font) => (0, font),
            FileRef::Collection(c) => (0..c.len())
                .filter_map(|i| Some((i, c.get(i).ok()?)))
                .find(|(_, f)| family(f).is_some_and(|n| n.ends_with(" SC")))?,
        },
    };
    let name = family(&font)?;
    let charmap = font.charmap();
    let covers = PROBE.chars().all(|c| charmap.map(c).is_some());
    Some((index, name, covers))
}
