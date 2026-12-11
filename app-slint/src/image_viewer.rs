//! 看大图（#799，基线 `v0.1.0:lib/common/widgets/image_viewer/gallery_viewer.dart`）。
//!
//! 界面与手势在 `ui/image_viewer.slint`；这里做宿主的活：
//!
//! - **建图组**：九宫格点下去交来那一组 `ReplyPicture`，缩略图先铺上（已解码，
//!   进场飞的就是它），原图地址按 `bili_core::image_url::original` 从缩略图
//!   地址退回去。
//! - **取原图**：当前张与前后各一张，`Covers::fetch_bytes`（走磁盘缓存）下回
//!   原始字节，在阻塞线程里解码、缩到 [`MAX_EDGE`] 以内；翻远了就放掉，同时
//!   最多留三张原图在内存里。动图不另取：`MediaImage` 按缩略图地址（即原文件）
//!   从动图缓存里取帧。
//! - **操作**：保存 / 保存全部（移动端进相册，桌面弹「另存为」或选文件夹）、
//!   分享（移动端）、复制链接、浏览器打开。都用原图地址，与基线 `downloadImg`
//!   一致。
//!
//! ## 刻意没做的
//!
//! - **超长图分块解码**。原图最长边超过 [`MAX_EDGE`] 时整张等比缩小：一张纹理
//!   再大，部分 GPU（移动端尤甚）就建不出来。1080×8000 这类长图放大后会糊，
//!   要清楚得按视口分块解码，等真机上看到再做。
//! - **iOS 存动图**。`ios_host::save_image_to_gallery` 走 `UIImage`，GIF 存进去
//!   是静图；Android 10 起按原字节写（`android_host::save_bytes_to_gallery`）。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_core::image_url;
use slint::{
    ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel, Weak,
};

use crate::covers::Covers;
use crate::{AppWindow, ImageViewer, ReplyPicture, ViewerImage};

/// 原图解码后最长边的上限（物理像素）。4096 是移动端 GPU 普遍能建的纹理
/// 边长，一张 4096×3072 的 RGBA 约 48 MB，同时最多留三张。
const MAX_EDGE: u32 = 4096;

const PHASE_LOADING: i32 = 0;
const PHASE_READY: i32 = 1;
const PHASE_FAILED: i32 = 2;

type Pixels = SharedPixelBuffer<Rgba8Pixel>;

struct State {
    window: Weak<AppWindow>,
    rt: tokio::runtime::Handle,
    covers: Arc<Covers>,
    model: Rc<VecModel<ViewerImage>>,
    /// 每张的原图地址。
    sources: Vec<String>,
    /// 正在取原图的那几张（同一组里不重复发）。
    loading: Vec<bool>,
    /// 每打开一组加一：上一组的原图晚到了就丢掉。
    generation: u64,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|cell| {
        let mut guard = cell.try_borrow_mut().ok()?;
        guard.as_mut().map(f)
    })
}

fn window() -> Option<AppWindow> {
    with_state(|s| s.window.upgrade()).flatten()
}

fn toast(text: &str) {
    if let Some(app) = window() {
        crate::toast::show(&app, text, false);
    }
}

pub fn install(app: &AppWindow, rt: tokio::runtime::Handle, covers: Arc<Covers>) {
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        model: Rc::new(VecModel::default()),
        sources: Vec::new(),
        loading: Vec::new(),
        generation: 0,
    }));
    let ui = app.global::<ImageViewer>();
    ui.on_show(show);
    ui.on_page(|i| load_around(index(i)));
    ui.on_retry(|i| load(index(i)));
    ui.on_closed(clear);
    ui.on_save(|i| save(vec![index(i)]));
    ui.on_save_all(|| {
        let n = with_state(|s| s.sources.len()).unwrap_or_default();
        save((0..n).collect());
    });
    ui.on_share(|i| share(index(i)));
    ui.on_copy_link(|i| {
        if let (Some(app), Some(url)) = (window(), source(index(i))) {
            crate::share::copy_text(&app, &url, "已复制链接");
        }
    });
    ui.on_browser(|i| {
        if let Some(url) = source(index(i))
            && let Err(e) = webbrowser::open(&url)
        {
            eprintln!("[image_viewer] 打不开浏览器：{e}");
            toast("打不开浏览器");
        }
    });
}

/// 返回键（`nav::back`）：开着就播退场，吃掉这次返回。
pub fn close_top() -> bool {
    let Some(app) = window() else { return false };
    let ui = app.global::<ImageViewer>();
    if !ui.get_open() {
        return false;
    }
    ui.invoke_request_close();
    true
}

fn index(i: i32) -> usize {
    usize::try_from(i).unwrap_or_default()
}

fn source(i: usize) -> Option<String> {
    with_state(|s| s.sources.get(i).cloned()).flatten()
}

fn show(pics: ModelRc<ReplyPicture>, start: i32) {
    let rows: Vec<ViewerImage> = pics
        .iter()
        .map(|p| ViewerImage {
            still: p.image.clone(),
            full: Image::default(),
            url: p.url.clone(),
            w: p.w,
            h: p.h,
            phase: PHASE_LOADING,
        })
        .collect();
    if rows.is_empty() {
        return;
    }
    let start = index(start).min(rows.len() - 1);
    let sources: Vec<String> = pics.iter().map(|p| image_url::original(&p.url)).collect();
    let Some(app) = with_state(|s| {
        s.generation += 1;
        s.loading = vec![false; rows.len()];
        s.sources = sources;
        s.model = Rc::new(VecModel::from(rows));
        s.window.upgrade().map(|app| (app, s.model.clone()))
    })
    .flatten() else {
        return;
    };
    let (app, model) = app;
    let ui = app.global::<ImageViewer>();
    ui.set_images(ModelRc::from(model));
    ui.set_index(i32::try_from(start).unwrap_or_default());
    ui.set_open(true);
    load_around(start);
}

/// 退场播完：整组放掉。
fn clear() {
    let app = with_state(|s| {
        s.generation += 1;
        s.loading.clear();
        s.sources.clear();
        s.model = Rc::new(VecModel::default());
        s.window.upgrade()
    })
    .flatten();
    if let Some(app) = app {
        app.global::<ImageViewer>()
            .set_images(ModelRc::from(Rc::new(VecModel::<ViewerImage>::default())));
    }
}

/// 取第 `at` 张与前后各一张的原图，更远的放掉（回到缩略图）。
fn load_around(at: usize) {
    let n = with_state(|s| s.model.row_count()).unwrap_or_default();
    for i in 0..n {
        if i.abs_diff(at) <= 1 {
            load(i);
        } else {
            with_state(|s| {
                if let Some(mut row) = s.model.row_data(i)
                    && row.full.size().width > 0
                {
                    row.full = Image::default();
                    row.phase = PHASE_LOADING;
                    s.model.set_row_data(i, row);
                }
                if let Some(flag) = s.loading.get_mut(i) {
                    *flag = false;
                }
            });
        }
    }
}

fn load(i: usize) {
    let job = with_state(|s| {
        let mut row = s.model.row_data(i)?;
        if s.loading.get(i).copied().unwrap_or(true)
            || (row.phase == PHASE_READY && row.full.size().width > 0)
        {
            return None;
        }
        s.loading[i] = true;
        if row.phase != PHASE_LOADING {
            row.phase = PHASE_LOADING;
            s.model.set_row_data(i, row);
        }
        Some((
            s.rt.clone(),
            s.covers.clone(),
            s.window.clone(),
            s.sources.get(i)?.clone(),
            s.generation,
        ))
    })
    .flatten();
    let Some((rt, covers, weak, url, generation)) = job else {
        return;
    };
    rt.spawn(async move {
        let pixels = match covers.fetch_bytes(&url).await {
            Some(bytes) => tokio::task::spawn_blocking(move || decode(&bytes))
                .await
                .ok()
                .flatten(),
            None => None,
        };
        let _ = weak.upgrade_in_event_loop(move |app| finish(&app, generation, i, pixels));
    });
}

fn finish(app: &AppWindow, generation: u64, i: usize, pixels: Option<Pixels>) {
    let current = index(app.global::<ImageViewer>().get_index());
    with_state(|s| {
        if s.generation != generation {
            return;
        }
        if let Some(flag) = s.loading.get_mut(i) {
            *flag = false;
        }
        // 晚到时已经翻远了：不留这张原图。
        if i.abs_diff(current) > 1 {
            return;
        }
        let Some(mut row) = s.model.row_data(i) else {
            return;
        };
        match pixels {
            Some(p) => {
                row.full = Image::from_rgba8(p);
                row.phase = PHASE_READY;
            }
            None => row.phase = PHASE_FAILED,
        }
        s.model.set_row_data(i, row);
    });
}

fn decode(bytes: &[u8]) -> Option<Pixels> {
    let img = image::load_from_memory(bytes).ok()?;
    let img = if img.width() > MAX_EDGE || img.height() > MAX_EDGE {
        img.resize(MAX_EDGE, MAX_EDGE, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let rgba = img.into_rgba8();
    Some(SharedPixelBuffer::clone_from_slice(
        rgba.as_raw(),
        rgba.width(),
        rgba.height(),
    ))
}

/// 扩展名 → MIME（存相册用）。认不出的按 JPEG。
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn mime(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    match ext.as_deref() {
        Some("png") => "image/png",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("bmp") => "image/bmp",
        _ => "image/jpeg",
    }
}

/// 下载第 `which` 几张的原图，回到 UI 线程再存。
fn save(which: Vec<usize>) {
    let job = with_state(|s| {
        let items: Vec<(String, String)> = which
            .iter()
            .filter_map(|&i| s.sources.get(i))
            .map(|url| (url.clone(), image_url::file_name(url)))
            .collect();
        (s.rt.clone(), s.covers.clone(), s.window.clone(), items)
    });
    let Some((rt, covers, weak, items)) = job else {
        return;
    };
    if items.is_empty() {
        return;
    }
    if items.len() > 1 {
        toast("正在保存…");
    }
    rt.spawn(async move {
        let mut files = Vec::with_capacity(items.len());
        let mut missing = 0usize;
        for (url, name) in items {
            match covers.fetch_bytes(&url).await {
                Some(bytes) => files.push((name, bytes)),
                None => missing += 1,
            }
        }
        let _ = weak.upgrade_in_event_loop(move |app| store(&app, files, missing));
    });
}

fn store(app: &AppWindow, files: Vec<(String, Vec<u8>)>, missing: usize) {
    if files.is_empty() {
        crate::toast::show(app, "保存失败，原图取不到", false);
        return;
    }
    let total = files.len() + missing;
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let mut saved = 0usize;
        let mut last_error = String::new();
        for (name, bytes) in &files {
            match save_to_gallery(name, bytes) {
                Ok(()) => saved += 1,
                Err(e) => {
                    eprintln!("[image_viewer] 存相册失败：{e}");
                    last_error = e;
                }
            }
        }
        let text = if saved == 0 {
            format!("保存失败，{last_error}")
        } else if total == 1 {
            "已保存到相册".to_owned()
        } else if saved == total {
            format!("已保存 {saved} 张到相册")
        } else {
            format!("已保存 {saved} 张，{} 张失败", total - saved)
        };
        crate::toast::show(app, &text, false);
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let weak = app.as_weak();
        if total == 1 {
            let Some((name, bytes)) = files.into_iter().next() else {
                return;
            };
            let ext = name
                .rsplit_once('.')
                .map_or_else(|| "jpg".to_owned(), |(_, e)| e.to_owned());
            let label = ext.to_ascii_uppercase();
            crate::file_dialog::save_bytes(
                "保存图片",
                &name,
                (&label, &ext),
                bytes,
                move |r| {
                    let text = match r {
                        crate::file_dialog::Saved::Done => "已保存".to_owned(),
                        crate::file_dialog::Saved::Cancelled => "取消保存".to_owned(),
                        crate::file_dialog::Saved::Failed(e) => format!("保存失败，{e}"),
                    };
                    if let Some(app) = weak.upgrade() {
                        crate::toast::show(&app, &text, false);
                    }
                },
            );
            return;
        }
        let Some(dir) = crate::file_dialog::pick_folder("保存全部图片", None) else {
            crate::toast::show(app, "取消保存", false);
            return;
        };
        let mut saved = 0usize;
        for (name, bytes) in &files {
            match std::fs::write(dir.join(name), bytes) {
                Ok(()) => saved += 1,
                Err(e) => eprintln!("[image_viewer] 写 {name} 失败：{e}"),
            }
        }
        let text = if saved == total {
            format!("已保存 {saved} 张")
        } else {
            format!("已保存 {saved} 张，{} 张失败", total - saved)
        };
        crate::toast::show(app, &text, false);
    }
}

#[cfg(target_os = "android")]
fn save_to_gallery(name: &str, bytes: &[u8]) -> Result<(), String> {
    let dir = crate::android_host::cache_dir()
        .ok_or("找不到缓存目录")?
        .join("saving");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    crate::android_host::save_bytes_to_gallery(bytes, name, mime(name), &dir.join(name))
}

#[cfg(target_os = "ios")]
fn save_to_gallery(name: &str, bytes: &[u8]) -> Result<(), String> {
    let dir = std::env::temp_dir().join("image_viewer");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(name);
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    let result = crate::ios_host::save_image_to_gallery(&path);
    let _ = std::fs::remove_file(&path);
    result
}

/// 系统分享（移动端）：原图写进分享目录交给系统面板。
fn share(i: usize) {
    let job = with_state(|s| {
        let url = s.sources.get(i)?.clone();
        Some((s.rt.clone(), s.covers.clone(), s.window.clone(), url))
    })
    .flatten();
    let Some((rt, covers, weak, url)) = job else {
        return;
    };
    let name = image_url::file_name(&url);
    rt.spawn(async move {
        let bytes = covers.fetch_bytes(&url).await;
        let _ = weak.upgrade_in_event_loop(move |app| {
            let result = match bytes {
                Some(bytes) => share_bytes(&name, &bytes),
                None => Err("原图取不到".to_owned()),
            };
            if let Err(e) = result {
                eprintln!("[image_viewer] 分享失败：{e}");
                crate::toast::show(&app, &format!("分享失败，{e}"), false);
            }
        });
    });
}

fn share_bytes(name: &str, bytes: &[u8]) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        // 分享目录只留这一张（FileProvider 只开放这个目录，同 `save_card.rs`）。
        let dir = crate::android_host::share_dir().ok_or("找不到缓存目录")?;
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join(name);
        std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
        crate::android_host::share_image(&path)
    }
    #[cfg(target_os = "ios")]
    {
        // 分享面板异步读文件，不删；放在系统会清理的临时目录里，同名覆盖。
        let dir = std::env::temp_dir().join("image_viewer");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join(name);
        std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
        crate::ios_host::share_file(&path)
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        // 桌面的操作里没有「分享」（基线同），走不到这里。
        let _ = (name, bytes);
        Err("桌面端没有系统分享".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mime_follows_the_extension() {
        assert_eq!(mime("a.PNG"), "image/png");
        assert_eq!(mime("a.gif"), "image/gif");
        assert_eq!(mime("a.jpeg"), "image/jpeg");
        assert_eq!(mime("noext"), "image/jpeg");
    }

    #[test]
    fn decode_caps_the_longest_edge() {
        let img = image::RgbaImage::new(MAX_EDGE * 2, 10);
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap_or_default();
        let out = decode(png.get_ref());
        assert!(out.is_some_and(|p| p.width() == MAX_EDGE && p.height() == 5));
    }
}
