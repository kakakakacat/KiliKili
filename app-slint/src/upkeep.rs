//! 设置②的宿主一侧（#611）：缓存上限 / 大小 / 清除、检查更新、CDN 测速。
//!
//! 规则都在 Rust crate 里——缓存在 `bili_core::cache_rules` 与
//! `bili_store::cache_files`，检查更新在 `bili_domain::app_update` 与
//! `bili_api::app_update`，测速在 `bili_core::cdn_speed` 与 `bili_api::cdn_speed`。
//! 这里只把它们按顺序调起来、决定在哪个线程跑、结果交回 UI 线程。
//!
//! 界面不在本单：视频设置里的 CDN 对话框是 #617，「最大缓存大小」与「检查更新」
//! 开关是 #624，关于页的版本、清除缓存是 #627（`settings/about.rs`），检查更新的
//! 提示与新版本弹框是 `update_dialog.rs`（#627）。它们直接调这里的
//! [`cache_size`]、[`clear_cache`]、[`check_update`]、[`cdn_speed_test`]。
//!
//! 调试：`KK_NAV=…:upkeep-cache`（打印缓存大小）、`upkeep-clear`（清除缓存）、
//! `upkeep-update`（手动检查更新，调试构建也查）、`upkeep-cdn`（跑一遍测速，
//! 每行结果打到标准错误）。结果同时弹轻提示。

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::cache_rules::{CacheScope, cache_scope, format_size, max_cache_bytes};
use bili_core::cdn_speed::Outcome;
use bili_domain::app_update::{Release, UpdateCheck};
use bili_domain::settings::keys;
use bili_protocol::risk::SystemEntropy;
use slint::ComponentHandle;
use tokio::runtime::Handle;

use crate::AppWindow;
use crate::covers::Covers;
use crate::disk_cache::DiskCache;
use crate::session::{Session, api};
use crate::store::Store;

/// 版本号（基线 `BuildConfig.versionName`）。基线还有一个 `versionCode`
/// （`+N`），Slint 的打包（#450）还没定要不要，先只给版本名。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// 构建号（基线 `BuildConfig.versionCode`）。只用在数据包的 `meta.versionCode` 与
/// 「来自更新的构建号」那条警告上（#627）：Slint 还没有自己的构建号，先固定为
/// 1。随 #450 定打包的版本号时一起改。
pub const VERSION_CODE: i64 = 1;

/// 构建时间，Unix 秒（`build.rs` 注入，基线 `BuildConfig.buildTime`）。
pub fn build_time() -> i64 {
    env!("KK_BUILD_TIME").parse().unwrap_or(0)
}

/// 构建所在的 commit（`build.rs` 注入，基线 `BuildConfig.commitHash`）。
pub const COMMIT_HASH: &str = env!("KK_COMMIT_HASH");

struct State {
    rt: Handle,
    session: Arc<Session>,
    disk: Option<Arc<DiskCache>>,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// 读设置里的缓存上限交给磁盘缓存，再在后台扫一遍目录、超限就清（基线在
/// `CacheManager.ensureInitialized` 时清）。缓存满时有上万个文件，不挡启动。
pub fn install(rt: Handle, session: Arc<Session>, store: &Rc<Store>, covers: &Covers) {
    let disk = covers.disk();
    if let Some(disk) = disk.clone() {
        disk.set_limit(max_cache_bytes(
            store.settings().double(keys::MAX_CACHE_SIZE),
        ));
        std::thread::spawn(move || disk.trim());
    }
    STATE.with(|s| *s.borrow_mut() = Some(State { rt, session, disk }));
}

fn with_state<R>(f: impl FnOnce(&State) -> R) -> Option<R> {
    STATE.with(|s| s.borrow().as_ref().map(f))
}

/// 设置里改了「最大缓存大小」之后调（#624）：新上限立即生效，下一次写入或启动时按它清。
pub fn apply_max_cache_size(store: &Store) {
    with_state(|s| {
        if let Some(disk) = &s.disk {
            disk.set_limit(max_cache_bytes(
                store.settings().double(keys::MAX_CACHE_SIZE),
            ));
        }
    });
}

/// 应用私有的临时目录：只有 iOS 的 `TMPDIR` 是。桌面的临时目录是系统共用的
/// （规则本来就不算它），Android 的 `std::env::temp_dir()` 是 `/data/local/tmp`，
/// 不是应用私有的缓存目录——要 JNI 取 `getCacheDir()`，随移动端适配再接，在那
/// 之前 Android 上只算图片缓存（目前也没有，见 `disk_cache.rs`）。
fn app_temp_dir() -> Option<PathBuf> {
    if cfg!(target_os = "ios") {
        std::env::var_os("TMPDIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    } else {
        None
    }
}

fn is_desktop() -> bool {
    !cfg!(any(target_os = "android", target_os = "ios"))
}

/// 「清除缓存」那一行的副标题要的大小（基线 `loadApplicationCache` + `formatSize`）。
/// 在后台线程算，算完在 UI 线程上调 `done`。
pub fn cache_size(done: impl FnOnce(String) + Send + 'static) {
    let Some(disk) = with_state(|s| s.disk.clone()) else {
        return;
    };
    std::thread::spawn(move || {
        let images = disk.as_ref().map_or(0, |d| d.size());
        let bytes = match (cache_scope(is_desktop()), app_temp_dir()) {
            (CacheScope::TempDir, Some(tmp)) => bili_store::cache_files::dir_size(&tmp),
            _ => images,
        };
        #[allow(clippy::cast_precision_loss)]
        let text = format_size(bytes as f64);
        let _ = slint::invoke_from_event_loop(move || done(text));
    });
}

/// 清除缓存（基线 `clearLibraryCache`）：图片缓存整个清；移动端再清应用临时目录
/// 里除图片缓存以外的东西。`done` 收到 `Err` 时宿主提示错误（基线弹 `err.toString()`）。
pub fn clear_cache(done: impl FnOnce(Result<(), String>) + Send + 'static) {
    let Some(disk) = with_state(|s| s.disk.clone()) else {
        return;
    };
    std::thread::spawn(move || {
        let mut result = disk.as_ref().map_or(Ok(()), |d| d.clear());
        if let (CacheScope::TempDir, Some(tmp)) = (cache_scope(is_desktop()), app_temp_dir()) {
            let keep = disk.as_ref().map(|d| d.dir_path());
            let r = bili_store::cache_files::clear_dir(&tmp, keep.as_deref());
            result = result.and(r);
        }
        let result = result.map_err(|e| e.to_string());
        let _ = slint::invoke_from_event_loop(move || done(result));
    });
}

/// 检查更新的结果。
#[derive(Debug)]
pub enum UpdateOutcome {
    /// 没查：调试构建（基线 `if (kDebugMode) return;`），或网络 / 解析失败——
    /// 基线这两种都静默结束，手动检查也不提示。
    Silent,
    /// 见 [`UpdateCheck`]。
    Checked(UpdateCheck),
}

/// 检查更新（基线 `Update.checkUpdate`）。`force` 让调试构建也查（只给 `KK_NAV`）。
/// 结果在 UI 线程上交给 `done`；文案按「手动 / 自动」由调用方决定（规则见
/// [`UpdateCheck`] 各项的说明）。
pub fn check_update(force: bool, done: impl FnOnce(UpdateOutcome) + Send + 'static) {
    if cfg!(debug_assertions) && !force {
        done(UpdateOutcome::Silent);
        return;
    }
    let Some(rt) = with_state(|s| s.rt.clone()) else {
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
        let outcome = match bili_api::app_update::fetch_latest(&transport).await {
            Ok(latest) => {
                UpdateOutcome::Checked(bili_domain::app_update::judge(build_time(), latest))
            }
            Err(e) => {
                eprintln!("检查更新失败：{e}");
                UpdateOutcome::Silent
            }
        };
        let _ = slint::invoke_from_event_loop(move || done(outcome));
    });
}

/// 点了新版本弹框里的下载按钮（基线 `onDownload`）：按平台挑安装包并用浏览器打开。
///
/// Android 的 ABI 要从平台取，随移动端适配再接；在那之前退回系统名。
pub fn open_download(release: &Release, ext: Option<&str>) {
    use bili_domain::app_update::{
        DownloadTarget, LATEST_RELEASE_URL, download_target, platform_tokens,
    };
    let tokens = platform_tokens(
        std::env::consts::OS,
        std::env::consts::ARCH,
        under_rosetta(),
        &[],
    );
    let url = match download_target(&release.assets, &tokens, ext) {
        DownloadTarget::Asset(url) => url,
        DownloadTarget::LatestPage => LATEST_RELEASE_URL.to_owned(),
        DownloadTarget::Nothing => return,
    };
    if let Err(e) = webbrowser::open(&url) {
        eprintln!("打开下载地址失败：{e}");
    }
}

/// 是不是 Intel 版经 Rosetta 跑在 M 系列芯片上（#967）：此时编译期架构是
/// `x86_64`，要靠 `sysctl.proc_translated` 才知道真实芯片。查不到（Intel Mac
/// 上没有这一项）按否处理。
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn under_rosetta() -> bool {
    use std::ffi::{c_char, c_int, c_void};
    unsafe extern "C" {
        fn sysctlbyname(
            name: *const c_char,
            oldp: *mut c_void,
            oldlenp: *mut usize,
            newp: *mut c_void,
            newlen: usize,
        ) -> c_int;
    }
    let mut translated: c_int = 0;
    let mut len = std::mem::size_of::<c_int>();
    // SAFETY: 名字是以 NUL 结尾的 C 字符串；输出缓冲区是一个 c_int，长度如实传入。
    let rc = unsafe {
        sysctlbyname(
            c"sysctl.proc_translated".as_ptr(),
            (&raw mut translated).cast(),
            &raw mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    rc == 0 && translated == 1
}

#[cfg(not(target_os = "macos"))]
fn under_rosetta() -> bool {
    false
}

/// 跑一遍 CDN 测速（基线 `CdnSelectDialog._startSpeedTest`）：取样片、按下拉框
/// 顺序逐个测，每测完一个在 UI 线程上调 `row(序号, 结果)`。
///
/// 返回任务句柄，对话框关掉时 `abort()`（基线 `dispose` 里取消所有请求）。
/// 取样片失败时基线只打日志、各行停在 `---`，这里同样不调 `row`。
pub fn cdn_speed_test(
    row: impl Fn(usize, Outcome) + Send + Sync + Clone + 'static,
) -> Option<tokio::task::JoinHandle<()>> {
    let (rt, session) = with_state(|s| (s.rt.clone(), s.session.clone()))?;
    Some(rt.spawn(async move {
        let anon = session.get().await;
        let Some(key) = anon.mixin_key.clone() else {
            eprintln!("CDN 测速：WBI 签名密钥获取失败");
            return;
        };
        let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
        let ctx = session.context(&anon, api::PLAY_URL);
        let wts = chrono::Local::now().timestamp();
        let urls = match bili_api::cdn_speed::fetch_sample(
            &transport,
            &ctx,
            &mut SystemEntropy,
            &key,
            wts,
        )
        .await
        {
            Ok(u) => u,
            Err(e) => {
                eprintln!("CDN 测速取样失败：{e}");
                return;
            }
        };
        for (i, (_, url)) in bili_core::cdn_speed::targets(&urls).into_iter().enumerate() {
            let outcome = bili_api::cdn_speed::measure(&url).await;
            let row = row.clone();
            let _ = slint::invoke_from_event_loop(move || row(i, outcome));
        }
    }))
}

/// `KK_NAV=…:upkeep-…`。
pub fn debug_run(app: &AppWindow, action: &str) {
    let weak = app.as_weak();
    let toast = move |text: String| {
        eprintln!("[upkeep] {text}");
        if let Some(app) = weak.upgrade() {
            crate::toast::show(&app, &text, false);
        }
    };
    match action {
        "upkeep-cache" => cache_size(move |s| toast(format!("图片及网络缓存 {s}"))),
        "upkeep-clear" => clear_cache(move |r| {
            toast(match r {
                Ok(()) => "清除成功".to_owned(),
                Err(e) => e,
            });
        }),
        "upkeep-update" => {
            eprintln!(
                "[upkeep] 版本 {VERSION}，构建 {}，commit {COMMIT_HASH}",
                build_time()
            );
            check_update(true, move |o| {
                toast(match o {
                    UpdateOutcome::Silent => "检查更新：失败（静默）".to_owned(),
                    UpdateOutcome::Checked(UpdateCheck::NoData) => {
                        "检查更新失败，GitHub接口未返回数据，请检查网络".to_owned()
                    }
                    UpdateOutcome::Checked(UpdateCheck::UpToDate) => "已是最新版本".to_owned(),
                    UpdateOutcome::Checked(UpdateCheck::Available(r)) => {
                        format!("发现新版本 {}", r.tag_name)
                    }
                });
            });
        }
        "upkeep-cdn" => {
            let names = bili_core::cdn::CDN_SERVICES;
            let _ = cdn_speed_test(move |i, outcome| {
                let name = names.get(i).map_or("?", |(_, n, _)| n);
                let text = outcome.unwrap_or_else(|f| f.message());
                eprintln!("[upkeep] {name}：{text}");
            });
        }
        _ => eprintln!("[upkeep] 不认识的动作 {action}"),
    }
}
