//! 「App字体设置」页（#623，页号 [`PAGE`]；对应 Flutter `FontSettingPage`，
//! `lib/pages/setting/pages/font_setting.dart` 与 `lib/utils/font_utils.dart`）。
//! 从外观设置的「App字体设置」进来。
//!
//! 上半是预览，下半是「字体：当前」+ 导入按钮、字体列表（默认、已存的导入字体、
//! 这次导入的（可移除）、系统字体）、字重与字号两条滑杆。顶栏「重置」回到
//! 默认 / w400 / 1.0（不存），「确定」存 `appFont`、`appFontWeightV2`、
//! `textScale` 并返回；选的是导入字体时把字体文件写成 `customFont.otf`，否则删掉它
//! （基线 `_saveFontSetting`）。生效走 [`apply_app_font`]：写窗口的默认字体、
//! 字重与字号倍数。导入的字体照基线存成数据目录里的 `customFont.otf`，`appFont`
//! 存基线那种「时间戳/文件名」；启动时把文件注册进 Slint 的字体集合，按文件里
//! 的真实族名用，文件不在了就删掉 `appFont`（基线 `_initAppFont`）。
//!
//! 与基线的差异：
//! - 字号倍数只作用于没写 font-size 的文字：Slint 的界面几乎处处写了字号，
//!   没有 Flutter `textScaler` 那样的全局缩放（已写进 PR 的已知差异）。
//! - 系统字体列表取自 Slint 的字体集合并按名字排序；基线按平台各自枚举。
//! - 横屏时基线预览在左、列表在右，这里一律上下排。
//! - 移动端还没有数据目录（随 #448），导入的字体存不下来，「确定」时提示。
//!
//! 调试：`KK_NAV=…:settings-font` 打开，`settings-font-pick=n` 点第 n 行、
//! `settings-font-weight=k`、`settings-font-scale=v`、`settings-font-import=<路径>`
//! （不弹文件框）、`settings-font-reset`、`settings-font-save`（会写设置，配
//! `KK_STORE` 用）。

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bili_domain::appearance::font;
use slint::fontique_012::fontique::Blob;
use slint::{ComponentHandle, ModelRc, VecModel};

use super::{toast, window, with_state};
use crate::store::Store;
use crate::{AppWindow, FontRow, FontSetting};

/// 页号（`app.slint` 的 `page`）。
pub const PAGE: i32 = 94;

/// 预览文字（基线按平台换最后一行中文）。
fn sample() -> String {
    let han = if cfg!(target_os = "windows") {
        "中国智造，惠及全球"
    } else if cfg!(any(target_os = "macos", target_os = "ios")) {
        "汉体书写信息技术标准相容"
    } else {
        "我能吞下玻璃而不伤身体"
    };
    format!(
        "abcdefghijklmnopqrstuvwxyz\nABCDEFGHIJKLMNOPQRSTUVWXYZ\n1234567890.:,;'\"(!?)+-*/=\n{han}\n\n注：部分字体可能无法应用"
    )
}

/// 这次导入、还没存的字体。
struct Imported {
    /// 基线的名字（`时间戳/文件名`）。
    name: String,
    /// 文件里的真实族名。
    family: String,
    bytes: Vec<u8>,
}

#[derive(Default)]
struct Local {
    system: Vec<String>,
    /// 已存的导入字体（`appFont` 带 `/`）及其族名。
    saved_custom: Option<(String, String)>,
    imported: Vec<Imported>,
    /// 选中的（`appFont` 的形式），`None` 为默认。
    selected: Option<String>,
    weight: i64,
    scale: f64,
}

/// 列表的一行指向什么。
enum Row {
    Default,
    SavedCustom,
    Imported(usize),
    System(usize),
}

thread_local! {
    static LOCAL: RefCell<Option<Local>> = const { RefCell::new(None) };
}

pub fn install(app: &AppWindow) {
    let ui = app.global::<FontSetting>();
    ui.set_sample(sample().into());
    ui.on_pick(|i| {
        if let Ok(i) = usize::try_from(i) {
            pick(i);
        }
    });
    ui.on_remove(|i| {
        if let Ok(i) = usize::try_from(i) {
            remove(i);
        }
    });
    ui.on_import(import);
    ui.on_weight_moved(|v| set_weight(f64::from(v)));
    ui.on_scale_moved(|v| set_scale(f64::from(v)));
    ui.on_reset(reset);
    ui.on_save(save);
}

/// 外观设置「App字体设置」。
pub fn open() {
    let Some(store) = with_state(|s| s.store.clone()) else {
        return;
    };
    let settings = store.settings();
    let saved = settings.opt_string("appFont");
    let saved_custom = saved
        .as_deref()
        .filter(|n| font::is_custom(n))
        .and_then(|n| resolve_family(&store, n).map(|f| (n.to_owned(), f)));
    // 存的导入字体读不出来时 `resolve_family` 已删了 `appFont`，按默认。
    let selected = saved.filter(|n| !font::is_custom(n) || saved_custom.is_some());
    LOCAL.set(Some(Local {
        system: system_families(),
        saved_custom,
        imported: Vec::new(),
        selected,
        weight: settings
            .opt_int("appFontWeightV2")
            .unwrap_or(font::NORMAL_WEIGHT),
        scale: settings.double("textScale"),
    }));
    publish();
    crate::nav::open_page(PAGE);
}

fn rows(l: &Local) -> Vec<Row> {
    let mut out = vec![Row::Default];
    if l.saved_custom.is_some() {
        out.push(Row::SavedCustom);
    }
    out.extend((0..l.imported.len()).map(Row::Imported));
    out.extend((0..l.system.len()).map(Row::System));
    out
}

/// 一行的（存的名字, 画它用的族名）。
fn row_font(l: &Local, r: &Row) -> (Option<String>, String) {
    match r {
        Row::Default => (None, String::new()),
        Row::SavedCustom => l
            .saved_custom
            .clone()
            .map_or((None, String::new()), |(n, f)| (Some(n), f)),
        Row::Imported(i) => l.imported.get(*i).map_or((None, String::new()), |f| {
            (Some(f.name.clone()), f.family.clone())
        }),
        Row::System(i) => {
            let n = l.system.get(*i).cloned().unwrap_or_default();
            (Some(n.clone()), n)
        }
    }
}

/// 选中项画预览用的族名。
fn selected_family(l: &Local) -> String {
    let Some(sel) = l.selected.as_deref() else {
        return String::new();
    };
    if !font::is_custom(sel) {
        return sel.to_owned();
    }
    if let Some((n, f)) = &l.saved_custom
        && n == sel
    {
        return f.clone();
    }
    l.imported
        .iter()
        .find(|f| f.name == sel)
        .map(|f| f.family.clone())
        .unwrap_or_default()
}

fn publish() {
    let Some(app) = window() else { return };
    let ui = app.global::<FontSetting>();
    LOCAL.with_borrow(|l| {
        let Some(l) = l.as_ref() else { return };
        let model: Vec<FontRow> = rows(l)
            .iter()
            .map(|r| {
                let (name, family) = row_font(l, r);
                FontRow {
                    label: font::display_name(name.as_deref()).into(),
                    family: family.into(),
                    removable: matches!(r, Row::Imported(_)),
                    selected: name == l.selected,
                }
            })
            .collect();
        ui.set_rows(ModelRc::new(VecModel::from(model)));
        ui.set_current_label(font::display_name(l.selected.as_deref()).into());
        ui.set_preview_family(selected_family(l).into());
        ui.set_weight_index(i32::try_from(l.weight).unwrap_or(3));
        ui.set_preview_weight(font::css_weight(l.weight));
        ui.set_weight_label(font::weight_label(l.weight).into());
        #[allow(clippy::cast_possible_truncation)] // 0.85–1.6
        ui.set_scale(l.scale as f32);
        ui.set_scale_label(font::scale_label(l.scale).into());
    });
}

fn with_local(f: impl FnOnce(&mut Local)) {
    LOCAL.with_borrow_mut(|l| {
        if let Some(l) = l.as_mut() {
            f(l);
        }
    });
    publish();
}

fn pick(i: usize) {
    with_local(|l| {
        if let Some(r) = rows(l).get(i) {
            l.selected = row_font(l, r).0;
        }
    });
}

/// 移除这次导入的一个（基线：正选着它时回到默认）。
fn remove(i: usize) {
    with_local(|l| {
        if let Some(Row::Imported(k)) = rows(l).get(i)
            && *k < l.imported.len()
        {
            let f = l.imported.remove(*k);
            if l.selected.as_deref() == Some(f.name.as_str()) {
                l.selected = None;
            }
        }
    });
}

fn set_weight(v: f64) {
    // 0–8 的整数档。
    #[allow(clippy::cast_possible_truncation)]
    let w = (v.round() as i64).clamp(0, font::MAX_WEIGHT);
    with_local(|l| l.weight = w);
}

fn set_scale(v: f64) {
    with_local(|l| l.scale = font::snap_scale(v));
}

/// 「导入」：系统文件对话框（桌面，模态）。
fn import() {
    let picked = rfd::FileDialog::new()
        .set_title("选择字体")
        .add_filter("字体", &font::EXTENSIONS)
        .pick_files();
    for p in picked.unwrap_or_default() {
        import_file(&p);
    }
}

/// 读入一个字体文件：注册进字体集合（预览要用），选中它（基线选第一个导入的）。
fn import_file(path: &Path) {
    let Ok(bytes) = std::fs::read(path) else {
        toast("读取字体文件失败");
        return;
    };
    let Some(family) = register(bytes.clone()) else {
        toast("不是可用的字体文件");
        return;
    };
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or_default();
    let name = font::custom_name(now, &stem);
    with_local(|l| {
        l.selected = Some(name.clone());
        l.imported.push(Imported {
            name,
            family,
            bytes,
        });
    });
}

/// 「重置」：默认字体、w400、1.0，不存（基线同）。
fn reset() {
    with_local(|l| {
        l.selected = None;
        l.weight = font::NORMAL_WEIGHT;
        l.scale = 1.0;
    });
}

fn save() {
    let Some(store) = with_state(|s| s.store.clone()) else {
        return;
    };
    let Some((selected, bytes, weight, scale)) = LOCAL.with_borrow(|l| {
        l.as_ref().map(|l| {
            let bytes = l.selected.as_deref().and_then(|sel| {
                l.imported
                    .iter()
                    .find(|f| f.name == sel)
                    .map(|f| f.bytes.clone())
            });
            (l.selected.clone(), bytes, l.weight, l.scale)
        })
    }) else {
        return;
    };
    let before = store.settings().opt_string("appFont");
    if selected != before {
        let file = custom_font_file(&store);
        match (&selected, bytes, &file) {
            (Some(n), Some(bytes), Some(file)) if font::is_custom(n) => {
                if let Some(dir) = file.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                if std::fs::write(file, bytes).is_err() {
                    toast("保存字体文件失败");
                    return;
                }
            }
            (Some(n), _, _) if font::is_custom(n) => {
                toast("保存字体文件失败");
                return;
            }
            (_, _, Some(file)) => {
                let _ = std::fs::remove_file(file);
            }
            _ => {}
        }
    }
    match &selected {
        Some(n) => store.set_setting("appFont", n.as_str()),
        None => {
            store.remove_setting("appFont");
            true
        }
    };
    store.set_setting("appFontWeightV2", weight);
    store.set_setting("textScale", scale);
    crate::nav::back();
    if let Some(app) = window() {
        apply_app_font(&app, &store);
    }
}

/// 导入的字体存在哪（基线 `FontUtils.fontFile`）。没有数据目录（移动端还没接）时为空。
fn custom_font_file(store: &Store) -> Option<PathBuf> {
    store.dir().map(|d| d.join(font::CUSTOM_FONT_FILE))
}

/// 把字体文件注册进 Slint 的共享字体集合，返回文件里第一个族名。
fn register(bytes: Vec<u8>) -> Option<String> {
    let mut collection = slint::fontique_012::shared_collection();
    let fams = collection.register_fonts(Blob::new(Arc::new(bytes)), None);
    let id = fams.first()?.0;
    collection.family_name(id).map(str::to_owned)
}

/// 系统里装的字体族（字体设置页的列表）。
fn system_families() -> Vec<String> {
    let mut collection = slint::fontique_012::shared_collection();
    font::system_list(collection.family_names())
}

/// `appFont` 对应的、能交给 Slint 的族名：系统字体就是它本身；导入的字体读
/// `customFont.otf` 注册后取真实族名，读不到时删掉这一项（基线 `_initAppFont`）。
fn resolve_family(store: &Store, name: &str) -> Option<String> {
    if !font::is_custom(name) {
        return Some(name.to_owned());
    }
    let family = custom_font_file(store)
        .and_then(|p| std::fs::read(p).ok())
        .and_then(register);
    if family.is_none() {
        store.remove_setting("appFont");
    }
    family
}

/// 按设置写窗口的默认字体、字重与字号倍数（基线 `ThemeUtils.getThemeData` 的
/// `fontFamily` / `fontWeight` 与 `MyApp._builder` 的 `textScaler`）。
pub fn apply_app_font(app: &AppWindow, store: &Store) {
    let settings = store.settings();
    let family = settings
        .opt_string("appFont")
        .and_then(|n| resolve_family(store, &n))
        .unwrap_or_default();
    app.set_app_font_family(family.into());
    // 没存字重时不写（0 = Slint 的默认字重，与基线 normal 一样是 400）。
    let weight = settings
        .opt_int("appFontWeightV2")
        .map_or(0, font::css_weight);
    app.set_app_font_weight(weight);
    #[allow(clippy::cast_possible_truncation)] // 0.85–1.6
    app.set_app_text_scale(settings.double("textScale") as f32);
}

/// 调试（`KK_NAV` 的 `settings-font…`），见模块文档。
pub fn debug_run(rest: &str) -> bool {
    match rest {
        "" => open(),
        "-reset" => reset(),
        "-save" => save(),
        _ => {
            if let Some(n) = rest.strip_prefix("-pick=").and_then(|n| n.parse().ok()) {
                pick(n);
            } else if let Some(v) = rest.strip_prefix("-weight=").and_then(|n| n.parse().ok()) {
                set_weight(v);
            } else if let Some(v) = rest.strip_prefix("-scale=").and_then(|n| n.parse().ok()) {
                set_scale(v);
            } else if let Some(p) = rest.strip_prefix("-import=") {
                import_file(Path::new(p));
            } else {
                return false;
            }
        }
    }
    true
}
