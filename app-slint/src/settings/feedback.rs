//! 应用内问题反馈页（#794，页号 [`PAGE`]）。关于页「问题反馈」与日志页菜单
//! 「错误反馈」进来，调用 [`open`]。界面在 `ui/feedback_page.slint`。
//!
//! 规则（载荷、校验、日志脱敏与截断、上报哪些设置、请求与响应、离线队列）都在
//! `bili_domain::feedback` / `bili_api::feedback` / `bili_store::feedback_queue`；
//! 这里只收集平台信息（版本、系统、型号、窗口尺寸）、截图与界面状态。
//!
//! - **截图**默认不附。进页前先把当时的整窗截下来留在内存里（进了反馈页再截就
//!   只能截到反馈页自己）；用户点「当前页面截图」或「从相册选」，先弹隐私提示，
//!   确认后才缩到长边 [`SCREENSHOT_MAX_EDGE`]、编成 JPEG 写到本地存储旁边的
//!   临时文件。离开时不删：草稿（含截图）留到提交成功或用户删掉。
//! - **提交**：每份草稿一个 `client_id`，「现在重试」与启动补发都用同一个，服务端
//!   据此去重。网络不通 / 限频就存进离线队列（[`flush_queue`] 在启动后补发），
//!   被拒（400 / 413）直接告诉用户、表单保留。
//! - **不传账号 id**：载荷里只有「是否登录」；mid、昵称、buvid 只作为脱敏时要抹掉
//!   的已知值交给领域层。
//!
//! 调试：`KK_NAV=…:settings-feedback` 打开本页，`settings-feedback-sheet` 打开
//! 「将要上传的内容」面板，`settings-feedback-text=…` 填描述。

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::feedback::{
    self as rules, Context, DeviceInfo, Draft, Invalid, Kind, REPORTED_SETTINGS,
    SCREENSHOT_MAX_EDGE, SubmitError,
};
use bili_domain::settings::SettingValue;
use bili_store::feedback_queue::{self, Queue};
use slint::{ComponentHandle, Rgba8Pixel, SharedPixelBuffer};

use super::{toast, window, with_state};
use crate::upkeep::{COMMIT_HASH, VERSION};
use crate::{AppWindow, FeedbackUi};

/// 页号（`app.slint` 的 `page`）。
pub const PAGE: i32 = 131;

/// 本机的 `device_id`（安装时随机生成，只给服务端限频用）。
const DEVICE_ID_KEY: &str = "feedback.device_id";
/// 附上的截图存在本地存储旁边的这个文件里，提交成功或删掉时删。
const SHOT_FILE: &str = "feedback_screenshot.jpg";
/// JPEG 质量：界面截图里多是文字，85 看不出糊，体积约为 PNG 的三分之一。
const JPEG_QUALITY: u8 = 85;
/// 启动后多久补发离线队列：避开启动时的首屏请求。
const FLUSH_DELAY: Duration = Duration::from_secs(15);

/// 对话框（与 `FeedbackUi.dialog` 一致）。
mod dialog {
    pub const NONE: i32 = 0;
    pub const PRIVACY: i32 = 1;
    pub const SUCCESS: i32 = 2;
    pub const QUEUED: i32 = 3;
    pub const REJECTED: i32 = 4;
    pub const PREVIEW: i32 = 5;
}

#[derive(Clone, Copy)]
enum Source {
    Snapshot,
    Gallery,
}

#[derive(Default)]
struct Local {
    /// 进页前截下的整窗。
    snapshot: Option<SharedPixelBuffer<Rgba8Pixel>>,
    /// 隐私提示确认后要从哪儿取图。
    source: Option<Source>,
    /// 已附上的截图文件。
    shot: Option<PathBuf>,
    /// 当前草稿的 `client_id`：改了内容才换新的，重试沿用。
    client_id: Option<String>,
    /// 上一次发出去的（草稿指纹、载荷 JSON、截图），「现在重试」用。
    last: Option<(String, String, Option<PathBuf>)>,
}

crate::ui_local::ui_local! {
    static LOCAL: RefCell<Local> = RefCell::new(Local::default());
}

fn with_local<R>(f: impl FnOnce(&mut Local) -> R) -> R {
    LOCAL.with_borrow_mut(f)
}

pub fn install(app: &AppWindow) {
    let ui = app.global::<FeedbackUi>();
    ui.set_max_description(i32::try_from(rules::MAX_DESCRIPTION_CHARS).unwrap_or(i32::MAX));
    ui.on_snapshot(|| ask_privacy(Source::Snapshot));
    ui.on_gallery(|| ask_privacy(Source::Gallery));
    ui.on_privacy_ok(privacy_ok);
    ui.on_remove_screenshot(remove_screenshot);
    ui.on_preview_screenshot(|| set_dialog(dialog::PREVIEW));
    ui.on_open_log_sheet(open_log_sheet);
    ui.on_close_log_sheet(|| {
        if let Some(app) = window() {
            app.global::<FeedbackUi>().set_log_sheet(false);
        }
    });
    ui.on_submit(submit);
    ui.on_retry(retry);
    ui.on_copy_id(copy_id);
    ui.on_close_dialog(|| set_dialog(dialog::NONE));
}

/// 打开反馈页。先截下当前页面（进页之后就截不到了）。
pub fn open() {
    let Some(app) = window() else { return };
    crate::player::prepare_snapshot();
    let snapshot = app.window().take_snapshot().ok();
    if snapshot.is_none() {
        eprintln!("[feedback] 截取当前页面失败");
    }
    with_local(|l| l.snapshot = snapshot);
    let ui = app.global::<FeedbackUi>();
    ui.set_auto_info(auto_info(&app).into());
    ui.set_dialog(dialog::NONE);
    ui.set_log_sheet(false);
    crate::nav::open_page(PAGE);
}

fn set_dialog(d: i32) {
    if let Some(app) = window() {
        app.global::<FeedbackUi>().set_dialog(d);
    }
}

// ---------------------------------------------------------------- 设备信息

fn device_info(app: &AppWindow) -> DeviceInfo {
    let size = app.window().size();
    let (os_version, device_model) = platform_device();
    DeviceInfo {
        app_version: VERSION.to_owned(),
        // `upkeep::VERSION_CODE` 还是占位的 1（随 #450 定），传了反而误导。
        version_code: None,
        commit: (!COMMIT_HASH.is_empty() && COMMIT_HASH != "N/A").then(|| COMMIT_HASH.to_owned()),
        platform: std::env::consts::OS.to_owned(),
        arch: std::env::consts::ARCH.to_owned(),
        os_version,
        device_model,
        screen: Some(format!("{}x{}", size.width, size.height)),
        scale: Some(app.window().scale_factor()),
    }
}

/// 系统版本与型号。只有 Android 取（排查最需要的就是机型）；桌面与 iOS 先不取，
/// 平台与架构已经在载荷里。
fn platform_device() -> (Option<String>, Option<String>) {
    #[cfg(target_os = "android")]
    {
        match crate::android_host::device_info() {
            Ok((os, model)) => (Some(os), Some(model)),
            Err(e) => {
                eprintln!("[feedback] 读机型失败：{e}");
                (None, None)
            }
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        (None, None)
    }
}

fn logged_in() -> bool {
    with_state(|s| s.session.main_account().is_some()).unwrap_or(false)
}

/// 「还会自动附带：…」那一行。
fn auto_info(app: &AppWindow) -> String {
    let d = device_info(app);
    let mut parts = vec![format!("版本 {}", d.app_version)];
    parts.push(d.os_version.clone().unwrap_or_else(|| d.platform.clone()));
    if let Some(model) = &d.device_model {
        parts.push(model.clone());
    }
    if let (Some(screen), Some(scale)) = (&d.screen, d.scale) {
        parts.push(format!("{} @{scale:.1}x", screen.replace('x', "×")));
    }
    parts.push("播放相关设置".to_owned());
    parts.push(
        if logged_in() {
            "已登录（不传账号 id）"
        } else {
            "未登录"
        }
        .to_owned(),
    );
    format!("还会自动附带：{}", parts.join(" · "))
}

/// [`REPORTED_SETTINGS`] 的当前值：设置表里有的按表读，不在表里的（播放器
/// 自己存的 `player.*`）读本地存储原文。没设过的不报。
fn reported_settings() -> Vec<(String, String)> {
    with_state(|s| {
        let settings = s.store.settings();
        REPORTED_SETTINGS
            .iter()
            .filter_map(|&k| {
                let v = settings.get(k).map(|v| setting_text(&v)).or_else(|| {
                    s.store.get::<serde_json::Value>(k).map(|v| match v {
                        serde_json::Value::String(s) => s,
                        other => other.to_string(),
                    })
                })?;
                Some((k.to_owned(), v))
            })
            .collect()
    })
    .unwrap_or_default()
}

fn setting_text(v: &SettingValue) -> String {
    fn join<T: ToString>(v: &[T]) -> String {
        v.iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",")
    }
    match v {
        SettingValue::Bool(b) => b.to_string(),
        SettingValue::Int(i) => i.to_string(),
        SettingValue::Double(d) => d.to_string(),
        SettingValue::Str(s) => s.clone(),
        SettingValue::IntList(l) => join(l),
        SettingValue::DoubleList(l) => join(l),
        SettingValue::StrList(l) => l.join(","),
    }
}

/// 要从日志里抹掉的已知值：主账号 mid、昵称、设备与账号的 buvid。
fn known_secrets() -> Vec<String> {
    with_state(|s| {
        let mut out = Vec::new();
        if let Some(account) = s.session.main_account() {
            if let Some(mid) = account.mid() {
                out.push(mid.to_string());
            }
            if let Some(b) = account.buvid.clone() {
                out.push(b);
            }
            if let Some(name) = s
                .store
                .get::<String>(crate::mine::USER_CACHE_KEY)
                .and_then(|j| bili_api::user::parse_user_info_cache(&j))
                .and_then(|info| info.uname)
            {
                out.push(name);
            }
        }
        out.push(s.session.device_buvid());
        out.retain(|v| !v.trim().is_empty());
        out
    })
    .unwrap_or_default()
}

fn device_id() -> String {
    with_state(|s| {
        if let Some(id) = s
            .store
            .get::<String>(DEVICE_ID_KEY)
            .filter(|v| rules::is_hex_id(v))
        {
            return id;
        }
        let id = random_id();
        s.store.set(DEVICE_ID_KEY, &id);
        id
    })
    .unwrap_or_else(random_id)
}

fn random_id() -> String {
    let mut bytes = [0u8; 16];
    if let Err(e) = getrandom::fill(&mut bytes) {
        // 拿不到系统随机数时退回时间戳：只影响去重与限频的粒度，不影响安全。
        eprintln!("[feedback] 取随机数失败：{e}");
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        bytes = nanos.to_le_bytes();
    }
    rules::hex_id(bytes)
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// 原始日志（未脱敏）：错误日志文件里的全部条目，新的在前。
fn raw_log() -> String {
    crate::error_log::read()
        .iter()
        .map(bili_store::error_log::Report::to_text)
        .collect::<Vec<_>>()
        .join("\n\n")
}

// ---------------------------------------------------------------- 截图

fn ask_privacy(source: Source) {
    if matches!(source, Source::Snapshot) && with_local(|l| l.snapshot.is_none()) {
        toast("截取当前页面失败，可以从相册选");
        return;
    }
    with_local(|l| l.source = Some(source));
    set_dialog(dialog::PRIVACY);
}

fn privacy_ok() {
    set_dialog(dialog::NONE);
    match with_local(|l| l.source.take()) {
        Some(Source::Snapshot) => {
            let Some(buf) = with_local(|l| l.snapshot.clone()) else {
                return;
            };
            process_image(move || {
                image::RgbaImage::from_raw(buf.width(), buf.height(), buf.as_bytes().to_vec())
                    .map(image::DynamicImage::ImageRgba8)
                    .ok_or_else(|| "截图的像素尺寸对不上".to_owned())
            });
        }
        Some(Source::Gallery) => {
            crate::file_dialog::pick_file("选择截图", crate::file_dialog::IMAGES, |path| {
                process_image(move || {
                    image::open(&path).map_err(|e| format!("读不出这张图片，{e}"))
                });
            });
        }
        None => {}
    }
}

/// 在后台线程解码、缩小、编码、写文件，回到界面线程显示缩略图。
fn process_image(load: impl FnOnce() -> Result<image::DynamicImage, String> + Send + 'static) {
    let Some(dest) = with_state(|s| s.store.sibling(SHOT_FILE))
        .flatten()
        .or_else(|| Some(std::env::temp_dir().join(SHOT_FILE)))
    else {
        return;
    };
    let Some(rt) = with_state(|s| s.rt.clone()) else {
        return;
    };
    rt.spawn_blocking(move || {
        let result = load().and_then(|img| encode_shot(&img, &dest).map(|buf| (buf, dest)));
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok((buf, path)) => attach(buf, path),
            Err(e) => {
                eprintln!("[feedback] 附截图失败：{e}");
                toast(&e);
            }
        });
    });
}

/// 缩到长边不超过 [`SCREENSHOT_MAX_EDGE`]，编成 JPEG 写到 `dest`；返回缩略图像素。
fn encode_shot(
    img: &image::DynamicImage,
    dest: &Path,
) -> Result<SharedPixelBuffer<Rgba8Pixel>, String> {
    let img = if img.width().max(img.height()) > SCREENSHOT_MAX_EDGE {
        img.resize(
            SCREENSHOT_MAX_EDGE,
            SCREENSHOT_MAX_EDGE,
            image::imageops::FilterType::Triangle,
        )
    } else {
        img.clone()
    };
    let rgb = img.to_rgb8();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY)
        .encode_image(&rgb)
        .map_err(|e| format!("编码截图失败，{e}"))?;
    if out.len() as u64 > rules::MAX_SCREENSHOT_BYTES {
        return Err("截图太大，没有附上".to_owned());
    }
    std::fs::write(dest, &out).map_err(|e| format!("保存截图失败，{e}"))?;
    let rgba = img.to_rgba8();
    Ok(SharedPixelBuffer::clone_from_slice(
        rgba.as_raw(),
        rgba.width(),
        rgba.height(),
    ))
}

fn attach(buf: SharedPixelBuffer<Rgba8Pixel>, path: PathBuf) {
    with_local(|l| {
        l.shot = Some(path);
        l.client_id = None;
    });
    if let Some(app) = window() {
        let ui = app.global::<FeedbackUi>();
        ui.set_screenshot(slint::Image::from_rgba8(buf));
        ui.set_has_screenshot(true);
    }
}

fn remove_screenshot() {
    if let Some(path) = with_local(|l| {
        l.client_id = None;
        l.shot.take()
    }) {
        let _ = std::fs::remove_file(path);
    }
    if let Some(app) = window() {
        let ui = app.global::<FeedbackUi>();
        ui.set_has_screenshot(false);
        ui.set_screenshot(slint::Image::default());
        if ui.get_dialog() == dialog::PREVIEW {
            ui.set_dialog(dialog::NONE);
        }
    }
}

// ---------------------------------------------------------------- 日志预览

/// 「将要上传的内容」：设备信息、设置项与脱敏后的日志，就是会发出去的原文。
fn open_log_sheet() {
    let Some(app) = window() else { return };
    let d = device_info(&app);
    let mut text = format!(
        "版本 {} · {} {} · {}",
        d.app_version,
        d.platform,
        d.os_version.as_deref().unwrap_or(""),
        d.arch
    );
    if let Some(model) = &d.device_model {
        text.push_str(&format!(" · {model}"));
    }
    let settings = reported_settings();
    if !settings.is_empty() {
        let kv: Vec<String> = settings.iter().map(|(k, v)| format!("{k}={v}")).collect();
        text.push_str(&format!("\n设置 {}", kv.join(" · ")));
    }
    let ui = app.global::<FeedbackUi>();
    let summary = if ui.get_attach_log() {
        let reports = crate::error_log::read().len();
        let log = rules::prepare_log(&raw_log(), &known_secrets());
        let size = format!("{:.1} KB", log.len() as f64 / 1024.0);
        text.push_str("\n\n");
        text.push_str(if log.trim().is_empty() {
            "（日志为空）"
        } else {
            &log
        });
        format!(
            "下面就是会发出去的原文：设备信息、设置项与脱敏后的日志（{reports} 条，{size}）。<redacted> 是已被替换的内容。"
        )
    } else {
        "下面就是会发出去的原文：设备信息与设置项。「附带日志」已关，不传日志。".to_owned()
    };
    ui.set_log_summary(summary.into());
    ui.set_log_preview(text.into());
    ui.set_log_sheet(true);
}

// ---------------------------------------------------------------- 提交

fn invalid_text(e: Invalid) -> String {
    match e {
        Invalid::EmptyDescription => "请先写一下遇到的问题".to_owned(),
        Invalid::DescriptionTooLong => format!("描述最多 {} 字", rules::MAX_DESCRIPTION_CHARS),
        Invalid::ContactTooLong => format!("联系方式最多 {} 字", rules::MAX_CONTACT_CHARS),
    }
}

fn submit() {
    let Some(app) = window() else { return };
    let ui = app.global::<FeedbackUi>();
    if ui.get_busy() {
        return;
    }
    let draft = Draft {
        kind: if ui.get_kind() == 1 {
            Kind::Suggestion
        } else {
            Kind::Bug
        },
        description: ui.get_description().to_string(),
        contact: ui.get_contact().to_string(),
        logged_in: logged_in(),
        log: ui.get_attach_log().then(raw_log),
    };
    // 同一份草稿（没改过）重复点提交时沿用 client_id，服务端不会多出一条。
    let fingerprint = format!(
        "{:?}\u{0}{}\u{0}{}\u{0}{}",
        draft.kind,
        draft.description,
        draft.contact,
        draft.log.is_some()
    );
    let client_id = with_local(|l| match &l.client_id {
        Some(id) if l.last.as_ref().is_some_and(|(fp, _, _)| *fp == fingerprint) => id.clone(),
        _ => {
            let id = random_id();
            l.client_id = Some(id.clone());
            id
        }
    });
    let device = device_info(&app);
    let settings = reported_settings();
    let secrets = known_secrets();
    let device_id = device_id();
    let ctx = Context {
        client_id: &client_id,
        device_id: &device_id,
        created_at: now_secs(),
        device: &device,
        settings: &settings,
        known_secrets: &secrets,
    };
    let payload = match rules::build(&draft, &ctx) {
        Ok(p) => p,
        Err(e) => {
            toast(&invalid_text(e));
            return;
        }
    };
    let json = match bili_api::feedback::payload_json(&payload) {
        Ok(j) => j,
        Err(e) => {
            eprintln!("[feedback] {e:?}");
            toast("提交失败");
            return;
        }
    };
    let shot = with_local(|l| {
        l.last = Some((fingerprint, json.clone(), l.shot.clone()));
        l.shot.clone()
    });
    send(client_id, json, shot);
}

fn retry() {
    set_dialog(dialog::NONE);
    let Some((client_id, json, shot)) = with_local(|l| {
        let id = l.client_id.clone()?;
        let (_, json, shot) = l.last.clone()?;
        Some((id, json, shot))
    }) else {
        return;
    };
    send(client_id, json, shot);
}

fn queue() -> Option<Queue> {
    with_state(|s| s.store.sibling(feedback_queue::DIR_NAME))
        .flatten()
        .map(Queue::new)
}

fn send(client_id: String, json: String, shot: Option<PathBuf>) {
    let Some(rt) = with_state(|s| s.rt.clone()) else {
        return;
    };
    if let Some(app) = window() {
        app.global::<FeedbackUi>().set_busy(true);
    }
    rt.spawn(async move {
        let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
        let shot_str = shot.as_deref().and_then(Path::to_str).map(str::to_owned);
        let result =
            bili_api::feedback::submit_json(&transport, json.clone(), shot_str.as_deref()).await;
        let _ = slint::invoke_from_event_loop(move || finish(&client_id, json, shot, result));
    });
}

fn finish(
    client_id: &str,
    json: String,
    shot: Option<PathBuf>,
    result: Result<rules::Receipt, SubmitError>,
) {
    let Some(app) = window() else { return };
    let ui = app.global::<FeedbackUi>();
    ui.set_busy(false);
    match result {
        Ok(receipt) => {
            if let Some(q) = queue() {
                q.remove(client_id);
            }
            clear_form(&ui);
            ui.set_result_id(receipt.id.into());
            ui.set_dialog(dialog::SUCCESS);
        }
        Err(e) if e.should_queue() => {
            eprintln!("[feedback] 提交失败，存进队列：{e:?}");
            let saved = queue().is_some_and(|q| {
                q.enqueue(client_id, json, shot.as_deref(), now_secs())
                    .inspect_err(|e| eprintln!("[feedback] 存队列失败：{e}"))
                    .is_ok()
            });
            let text = match (&e, saved) {
                (_, false) => "网络不通或服务繁忙，也没能存到本机。填写的内容还在，可以稍后再试。",
                (SubmitError::RateLimited { .. }, true) => {
                    "提交太频繁了。反馈已存在本机，下次打开应用时会自动补发，不会重复。"
                }
                _ => "网络不通或服务繁忙。反馈已存在本机，下次打开应用时会自动补发，不会重复。",
            };
            ui.set_result_text(text.into());
            ui.set_dialog(dialog::QUEUED);
        }
        Err(e) => {
            eprintln!("[feedback] 服务端拒收：{e:?}");
            ui.set_result_text(
                "内容太大或格式不对（截图过大时可去掉截图再试）。填写的内容还在，不会丢。".into(),
            );
            ui.set_dialog(dialog::REJECTED);
        }
    }
}

/// 提交成功后清空草稿（截图文件已经上传，删掉）。
fn clear_form(ui: &FeedbackUi<'_>) {
    ui.set_kind(0);
    ui.set_description("".into());
    ui.set_contact("".into());
    ui.set_attach_log(true);
    let shot = with_local(|l| {
        l.client_id = None;
        l.last = None;
        l.shot.take()
    });
    if let Some(path) = shot {
        let _ = std::fs::remove_file(path);
    }
    ui.set_has_screenshot(false);
    ui.set_screenshot(slint::Image::default());
}

fn copy_id() {
    if let Some(app) = window() {
        let id = app.global::<FeedbackUi>().get_result_id();
        crate::share::copy_text(&app, &id, "已复制反馈编号");
    }
}

/// 启动后补发离线队列：按入队先后逐条发，成功或被拒的删掉；遇到发不出去的就
/// 停（多半整体不通，下次启动再试）。没有存储位置时什么也不做。
pub fn flush_queue() {
    let Some(q) = queue() else { return };
    let Some(rt) = with_state(|s| s.rt.clone()) else {
        return;
    };
    rt.spawn(async move {
        tokio::time::sleep(FLUSH_DELAY).await;
        let pending = q.pending(now_secs());
        if pending.is_empty() {
            return;
        }
        let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
        for p in pending {
            let shot = p.screenshot.as_deref().and_then(Path::to_str);
            match bili_api::feedback::submit_json(&transport, p.entry.payload.clone(), shot).await {
                Ok(r) => {
                    eprintln!("[feedback] 补发成功：{}", r.id);
                    q.remove(&p.entry.client_id);
                }
                Err(e) if e.should_queue() => {
                    eprintln!("[feedback] 补发失败，下次再试：{e:?}");
                    break;
                }
                Err(e) => {
                    eprintln!("[feedback] 补发被拒，丢掉：{e:?}");
                    q.remove(&p.entry.client_id);
                }
            }
        }
    });
}

/// 调试（`KK_NAV` 的 `settings-feedback…`），见模块文档。
pub fn debug_run(rest: &str) -> bool {
    if rest.is_empty() {
        open();
    } else if rest == "-sheet" {
        open_log_sheet();
    } else if let Some(t) = rest.strip_prefix("-text=") {
        if let Some(app) = window() {
            app.global::<FeedbackUi>().set_description(t.into());
        }
    } else {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setting_text_joins_lists() {
        assert_eq!(setting_text(&SettingValue::IntList(vec![1, 2])), "1,2");
        assert_eq!(setting_text(&SettingValue::Bool(true)), "true");
        assert_eq!(
            setting_text(&SettingValue::StrList(vec!["a".into(), "b".into()])),
            "a,b"
        );
    }

    #[test]
    fn random_ids_are_valid_hex() {
        assert!(rules::is_hex_id(&random_id()));
    }
}
