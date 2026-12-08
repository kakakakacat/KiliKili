//! 离线缓存的宿主一侧（#643、#644）：只做最薄的接线——按平台给出默认下载目录、
//! 读写「缓存路径」设置、调 `bili_store::download` 扫描，给任务引擎
//! （`bili_api::download::engine`）提供账号与开关、把它的事件转回界面线程。
//! 离线缓存页、正在缓存页、搜索页与「缓存路径」在 [`pages`]（#650）。
//!
//! 规则都不在这里：目录命名、分组、排序、搜索与缓存路径的取舍在
//! `bili_domain::download`，`entry.json` 的格式与目录读写在
//! `bili_store::download`。
//!
//! 调试：`KK_NAV=…:download-scan` 扫一遍并打印分组；`download-path=<目录>`
//! 设缓存路径后重新扫描，`download-path-reset` 回到默认目录后重新扫描（目录里
//! 不能有逗号）。配 `KK_STORE` 用，别动真实设置。
//!
//! 任务引擎：`download-engine` 把扫描结果装进引擎并打印队列；
//! `download-add=<BV号>` 取详情、按第 1 P、1080P 建任务；`download-pause`、
//! `download-start=<cid>`、`download-delete=<cid>`。之后引擎的进度与状态打到
//! stderr。
//!
//! 更新（#645）：`download-update=<dm|seg|season|volume|playinfo>` 更新全部
//! 已完成的条目，`…=<项>:<cid>` 只更新那一条，结论打到 stderr（会真的改
//! 缓存目录里的文件，配 `download-path=<临时目录>`）。

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bili_api::download::engine::{self, Engine, Env, Event, PlayAuth, WebApi};
use bili_api::download::{QualityChoice, UgcSeed, ugc_entry};
use bili_api::http::{RequestContext, TransportConfig};
use bili_domain::download::{self as rules, DOWNLOAD_PATH_KEY};
use bili_domain::settings::{HostPlatform, keys};
use bili_store::download::{self as disk, ResolvedRoot};

use crate::session::{Session, api};
use crate::store::Store;

pub mod pages;
pub mod panel;
pub mod play;
pub mod update;

/// 下载时顺带缓存字幕与看点（基线 `Pref.cachePlayInfo`，默认开；开关在
/// 正在缓存页，随 #650）。
const CACHE_PLAY_INFO_KEY: &str = "cachePlayInfo";

/// Flutter 0.1.0 的应用标识：它的应用支持目录按这个取名。
const FLUTTER_APP_ID: &str = "io.github.kakacat.kilikili";

crate::ui_local::ui_local! {
    static STORE: RefCell<Option<Rc<Store>>> = const { RefCell::new(None) };
    static ENGINE: RefCell<Option<Host>> = const { RefCell::new(None) };
    /// 用过 `download-*` 调试动作后，把引擎的事件打到 stderr。
    static DEBUG_LOG: Cell<bool> = const { Cell::new(false) };
    /// 引擎装没装过扫描结果（[`ensure_loaded`]）。
    static LOAD: RefCell<Load> = const { RefCell::new(Load::Idle) };
}

/// 与 `futures_util::future::BoxFuture<T>` 同一个类型（宿主不为此
/// 多依赖一个 crate）。
type BoxFuture<T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send>>;

struct Host {
    engine: Engine,
    env: Arc<HostEnv>,
    rt: tokio::runtime::Handle,
    session: Arc<Session>,
}

/// 引擎要的账号与开关。引擎在运行时线程上调，`Store` 不能跨线程，开关在
/// 界面线程上读好放进来（[`refresh_config`]）。
struct HostEnv {
    session: Arc<Session>,
    sponsor_block: AtomicBool,
}

impl Env for HostEnv {
    fn play_auth(&self) -> BoxFuture<Result<PlayAuth, String>> {
        let session = self.session.clone();
        Box::pin(async move {
            let anon = session.get().await;
            let mixin_key = anon
                .mixin_key
                .clone()
                .ok_or_else(|| "WBI 签名密钥获取失败".to_owned())?;
            // 取流归「取流」槽位的账号（AGENTS.md §3、#408）。
            Ok(PlayAuth {
                ctx: session.context(&anon, api::PLAY_URL),
                mixin_key,
                logged_in: session.account_for(api::PLAY_URL).is_some(),
            })
        })
    }

    fn danmaku_context(&self) -> BoxFuture<Result<RequestContext, String>> {
        let session = self.session.clone();
        Box::pin(async move {
            let anon = session.get().await;
            Ok(session.grpc_context(&anon))
        })
    }

    fn sponsor_block_enabled(&self) -> bool {
        self.sponsor_block.load(Ordering::Relaxed)
    }

    fn sponsor_block_server(&self) -> (RequestContext, String) {
        (
            crate::sponsor::request_context(),
            crate::sponsor::base_url(),
        )
    }

    fn web_auth(&self, which: WebApi) -> BoxFuture<Result<PlayAuth, String>> {
        let session = self.session.clone();
        Box::pin(async move {
            let anon = session.get().await;
            let mixin_key = anon
                .mixin_key
                .clone()
                .ok_or_else(|| "WBI 签名密钥获取失败".to_owned())?;
            let (ctx, logged_in) = match which {
                // 基线 `RustVideoPage.playInfo` 固定用主账号。
                WebApi::PlayInfo => {
                    let main = session.main_account();
                    let ctx = main
                        .as_ref()
                        .and_then(bili_api::account_request::web_context)
                        .unwrap_or_else(|| Session::anonymous_context(&anon));
                    (ctx, main.is_some())
                }
                WebApi::VideoDetail => (
                    session.context(&anon, api::VIDEO_VIEW),
                    session.account_for(api::VIDEO_VIEW).is_some(),
                ),
            };
            Ok(PlayAuth {
                ctx,
                mixin_key,
                logged_in,
            })
        })
    }

    fn main_logged_in(&self) -> bool {
        self.session.main_account().is_some()
    }
}

enum Load {
    Idle,
    /// 扫描中，扫完依次调这些。
    Loading(Vec<Box<dyn FnOnce()>>),
    Done,
}

/// 引擎装好扫描结果之后再调 `done`（基线 `waitForInitialization`）：头一次
/// 用到时在后台扫下载目录（没下完的进等待队列、下完的记 cid 去重）。
pub fn ensure_loaded(done: impl FnOnce() + 'static) {
    let (run_now, start) = LOAD.with_borrow_mut(|l| match l {
        Load::Done => (Some(done), false),
        Load::Loading(waiting) => {
            waiting.push(Box::new(done));
            (None, false)
        }
        Load::Idle => {
            *l = Load::Loading(vec![Box::new(done)]);
            (None, true)
        }
    });
    if let Some(done) = run_now {
        done();
        return;
    }
    if !start {
        return;
    }
    let rt = ENGINE.with(|e| e.borrow().as_ref().map(|h| h.rt.clone()));
    let (Some(rt), Some(root)) = (rt, root()) else {
        finish_load();
        return;
    };
    rt.spawn(async move {
        let path = root.path;
        let scan = tokio::task::spawn_blocking(move || disk::scan(&path)).await;
        let _ = slint::invoke_from_event_loop(move || {
            match scan {
                Ok(Ok(scan)) => {
                    if let Some(engine) = engine() {
                        engine.load(scan.pending, completed_cids(&scan.completed));
                    }
                    // 离线缓存页的列表（基线 `downloadList`）。
                    pages::set_completed(scan.completed);
                }
                Ok(Err(e)) => eprintln!("[download] 扫描失败：{e}"),
                Err(e) => eprintln!("[download] 扫描中断：{e}"),
            }
            finish_load();
        });
    });
}

fn completed_cids(completed: &[disk::LocalEntry]) -> Vec<i64> {
    completed
        .iter()
        .filter_map(|e| bili_api::download::entry_cid(&e.info))
        .collect()
}

/// 换了缓存路径之后重读已完成列表（基线 `initDownloadList`：只重读
/// `downloadList`，不动等待队列）。读完换掉引擎去重用的 cid、刷新离线缓存页。
fn reload_completed() {
    let rt = ENGINE.with(|e| e.borrow().as_ref().map(|h| h.rt.clone()));
    let (Some(rt), Some(root)) = (rt, root()) else {
        return;
    };
    rt.spawn(async move {
        let path = root.path;
        let scan = tokio::task::spawn_blocking(move || disk::scan(&path)).await;
        let _ = slint::invoke_from_event_loop(move || match scan {
            Ok(Ok(scan)) => {
                if let Some(engine) = engine() {
                    engine.reset_completed(completed_cids(&scan.completed));
                }
                pages::set_completed(scan.completed);
            }
            Ok(Err(e)) => eprintln!("[download] 扫描失败：{e}"),
            Err(e) => eprintln!("[download] 扫描中断：{e}"),
        });
    });
}

fn finish_load() {
    let waiting = LOAD.with_borrow_mut(|l| match std::mem::replace(l, Load::Done) {
        Load::Loading(w) => w,
        Load::Idle | Load::Done => Vec::new(),
    });
    for done in waiting {
        done();
    }
}

/// 建任务引擎（会话建好之后调）。事件切回界面线程再分发（[`dispatch`]），
/// 并接上详情页的缓存面板（#649）与离线缓存各页（#650）。
pub fn install_engine(
    app: &crate::AppWindow,
    rt: tokio::runtime::Handle,
    session: Arc<Session>,
    covers: Arc<crate::covers::Covers>,
) {
    panel::install(app, rt.clone(), covers.clone());
    pages::install(app, rt.clone(), covers.clone());
    play::install(app, rt.clone(), covers);
    let env = Arc::new(HostEnv {
        session: session.clone(),
        sponsor_block: AtomicBool::new(false),
    });
    let engine = Engine::new(
        rt.clone(),
        engine::Config::default(),
        env.clone(),
        |event| {
            let _ = slint::invoke_from_event_loop(move || dispatch(&event));
        },
    );
    ENGINE.with(|e| {
        *e.borrow_mut() = Some(Host {
            engine,
            env,
            rt,
            session,
        });
    });
    refresh_config();
}

/// 当前的任务引擎（界面接上后取快照、调操作）。
pub fn engine() -> Option<Engine> {
    ENGINE.with(|e| e.borrow().as_ref().map(|h| h.engine.clone()))
}

/// 把设置里的画质偏好、编码、CDN、试看与空降助手开关同步给引擎。设置变了
/// 由设置页调（#650）；每次建任务前也会调一次。
pub fn refresh_config() {
    let Some(store) = store() else {
        return;
    };
    let settings = store.settings();
    ENGINE.with(|e| {
        if let Some(h) = e.borrow().as_ref() {
            h.env
                .sponsor_block
                .store(settings.bool(keys::ENABLE_SPONSOR_BLOCK), Ordering::Relaxed);
            h.engine.set_config(engine::Config {
                transport: TransportConfig::default(),
                prefs: bili_core::prefs::play_prefs(&settings, false),
                p1080: settings.bool("p1080"),
                cache_play_info: settings.bool(CACHE_PLAY_INFO_KEY),
            });
        }
    });
}

fn dispatch(event: &Event) {
    if DEBUG_LOG.with(Cell::get) {
        match event {
            Event::Completed(local) => {
                eprintln!("[download] 完成 {}", local.entry_dir.display());
            }
            Event::Changed => {
                if let Some(engine) = engine() {
                    for t in engine.snapshot().tasks.iter().filter(|t| t.is_current) {
                        eprintln!(
                            "[download] 当前 cid={} {} {}/{}",
                            t.cid,
                            t.status.message(),
                            t.downloaded_bytes,
                            t.total_bytes
                        );
                    }
                }
            }
        }
    }
    // 缓存面板的下载标记（#649）；离线缓存页与正在缓存页（#650）按快照刷新。
    panel::engine_changed();
    match event {
        Event::Completed(local) => pages::completed((**local).clone()),
        Event::Changed => pages::engine_changed(),
    }
}

pub fn install(store: Rc<Store>) {
    STORE.with(|s| *s.borrow_mut() = Some(store));
}

fn store() -> Option<Rc<Store>> {
    STORE.with(|s| s.borrow().clone())
}

/// 默认下载目录：桌面与 iOS 在应用支持目录；Android 在应用专属的外部文件
/// 目录（基线 `getExternalStorageDirectory()`，#448）。
pub(crate) fn default_root() -> Option<PathBuf> {
    if cfg!(target_os = "android") {
        android_external_files_dir().map(|d| d.join(rules::DOWNLOAD_DIR))
    } else {
        flutter_support_dir().map(|d| d.join(rules::DOWNLOAD_DIR))
    }
}

/// Flutter 0.1.0 的应用支持目录（`path_provider` 的
/// `getApplicationSupportDirectory`）。Hive 数据（#451，`legacy_import.rs`）
/// 在它下面；Android 的下载目录另在应用专属外部存储。
///
/// - macOS：Flutter 版是沙盒应用，目录在它的容器里；
/// - Windows：`%APPDATA%\<CompanyName>\<ProductName>`（`windows/runner/Runner.rc`）；
/// - Linux：`$XDG_DATA_HOME/<APPLICATION_ID>`；
/// - Android / iOS：只读当前应用的私有目录。正式包沿用 Flutter 的应用 ID /
///   bundle ID 后，这就是原目录；`.slint` 测试包读不到旧包目录。
pub(crate) fn flutter_support_dir() -> Option<PathBuf> {
    let env = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if cfg!(target_os = "windows") {
        env("APPDATA").map(|d| d.join(FLUTTER_APP_ID).join("kilikili"))
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|h| {
            h.join("Library/Containers")
                .join(FLUTTER_APP_ID)
                .join("Data/Library/Application Support")
                .join(FLUTTER_APP_ID)
        })
    } else if cfg!(target_os = "android") {
        crate::store::data_dir()
    } else if cfg!(target_os = "ios") {
        env("HOME").map(|h| h.join("Library/Application Support"))
    } else {
        env("XDG_DATA_HOME")
            .or_else(|| env("HOME").map(|h| h.join(".local/share")))
            .map(|d| d.join(FLUTTER_APP_ID))
    }
}

fn android_external_files_dir() -> Option<PathBuf> {
    #[cfg(target_os = "android")]
    return crate::android_host::external_files_dir();
    #[cfg(not(target_os = "android"))]
    None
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

/// 扫一遍，把没下完的装进引擎（基线启动时 `_readDownloadList`）。
fn load_engine() -> Option<PathBuf> {
    let root = root()?;
    let engine = engine()?;
    match disk::scan(&root.path) {
        Ok(scan) => {
            engine.load(scan.pending, completed_cids(&scan.completed));
            pages::set_completed(scan.completed);
            LOAD.with_borrow_mut(|l| {
                if matches!(l, Load::Idle) {
                    *l = Load::Done;
                }
            });
        }
        Err(e) => eprintln!("[download] 扫描失败：{e}"),
    }
    Some(root.path)
}

fn print_queue() {
    let Some(engine) = engine() else {
        eprintln!("[download] 任务引擎还没建");
        return;
    };
    let snap = engine.snapshot();
    eprintln!("[download] 队列 {} 条", snap.tasks.len());
    for t in &snap.tasks {
        eprintln!(
            "[download]   cid={} {}「{}」{} {}/{}{}",
            t.cid,
            t.quality,
            t.title,
            t.status.message(),
            t.downloaded_bytes,
            t.total_bytes,
            if t.is_current { "（当前）" } else { "" }
        );
    }
}

/// 调试用：取详情、按第 1 P 建任务（下载面板随 #645）。
fn debug_add(bvid: &str) {
    let Some((rt, session)) = ENGINE.with(|e| {
        e.borrow()
            .as_ref()
            .map(|h| (h.rt.clone(), h.session.clone()))
    }) else {
        eprintln!("[download] 任务引擎还没建");
        return;
    };
    refresh_config();
    let bvid = bvid.to_owned();
    rt.spawn(async move {
        let anon = session.get().await;
        let Some(key) = anon.mixin_key.clone() else {
            eprintln!("[download] WBI 签名密钥获取失败");
            return;
        };
        let transport =
            bili_api::transport_reqwest::ReqwestTransport::new(TransportConfig::default());
        let ctx = session.context(&anon, api::VIDEO_VIEW);
        let wts = chrono::Local::now().timestamp();
        let detail =
            match bili_api::client::fetch_video_detail(&transport, &ctx, &bvid, &key, wts).await {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("[download] 取详情失败：{e}");
                    return;
                }
            };
        let _ = slint::invoke_from_event_loop(move || {
            let Some(page) = detail.pages.as_ref().and_then(|p| p.first()) else {
                eprintln!("[download] 详情里没有分 P");
                return;
            };
            let (Some(cid), Some(avid)) = (page.cid, detail.aid) else {
                eprintln!("[download] 详情里没有 cid / aid");
                return;
            };
            let seed = UgcSeed {
                cid,
                page: page.page.unwrap_or(1),
                from: page.from.clone(),
                part: page.part.clone(),
                vid: page.vid.clone(),
                duration_secs: page.duration.unwrap_or(0),
                title: detail.title.clone().unwrap_or_default(),
                cover: detail.pic.clone().unwrap_or_default(),
                avid,
                bvid: detail.bvid.clone().unwrap_or(bvid),
                danmaku_count: detail.stat.as_ref().and_then(|s| s.danmaku).unwrap_or(0),
                owner_id: detail.owner.as_ref().and_then(|o| o.mid),
                owner_name: detail.owner.as_ref().and_then(|o| o.name.clone()),
                season_info: None,
            };
            let entry = ugc_entry(
                seed,
                QualityChoice {
                    video: 80,
                    audio: None,
                },
                chrono::Local::now().timestamp_millis(),
            );
            let (Some(root), Some(engine)) = (root(), engine()) else {
                return;
            };
            match engine.add(&root.path, entry) {
                Ok(outcome) => eprintln!("[download] 建任务 cid={cid}：{outcome:?}"),
                Err(e) => eprintln!("[download] 建任务失败：{e}"),
            }
        });
    });
}

fn debug_engine(action: &str) -> bool {
    let engine = engine();
    if action == "download-engine" {
        if let Some(root) = load_engine() {
            eprintln!("[download] 引擎已装入 {}", root.display());
        }
    } else if let Some(bvid) = action.strip_prefix("download-add=") {
        debug_add(bvid);
    } else if action == "download-pause" {
        if let Some(e) = engine {
            e.cancel(false, false);
        }
    } else if let Some(cid) = action.strip_prefix("download-start=") {
        if let (Some(e), Ok(cid)) = (engine, cid.parse()) {
            e.queue_download(cid);
        }
    } else if let Some(cid) = action.strip_prefix("download-delete=") {
        if let (Some(e), Ok(cid)) = (engine, cid.parse()) {
            e.delete(cid, false);
        }
    } else if let Some(arg) = action.strip_prefix("download-update=") {
        update::debug_run(arg);
        return true;
    } else {
        return false;
    }
    print_queue();
    true
}

pub fn debug_run(action: &str) {
    DEBUG_LOG.with(|d| d.set(true));
    if let Some(rest) = action.strip_prefix("download-panel") {
        panel::debug_run(rest);
        return;
    }
    if debug_engine(action) {
        return;
    }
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
