//! 关于（#627，设置首页第 [`CATEGORY`] 类；对应基线 `AboutPage`，
//! v0.1.0:lib/pages/about/view.dart，与导入 / 导出对话框
//! v0.1.0:lib/common/widgets/dialog/export_import.dart）。
//!
//! 界面是 ui/about_pane.slint，横屏在设置首页右栏、竖屏进分类二级页（同基线
//! `showAppBar: false` / `/about`）。各行：
//!
//! - **Logo**：连点 5 次、或桌面端右键，弹一个输入框，回车 / 「确定」后把输入的
//!   链接交给站内链接路由（[`crate::link::push_from_url`]，判定在
//!   `bili_domain::link_route`，没有协议的补 `https://` 也在那里）。认不出、
//!   还没迁移的页面照那边的提示。
//! - **手动检查更新**：显示当前版本，点了手动检查更新（[`crate::update_dialog::check`]），长按 /
//!   右键复制版本号。启动时自动检查开关保留原设置键与开启后立即检查的行为。
//! - **构建时间与 commit**：点了开 GitHub 上的这个提交，长按 / 右键复制 hash。
//! - **Source Code / 基于 PiliPlus / 开源许可证 / 问题反馈**：用浏览器打开。
//! - **打开受支持的链接**：只有 Android 有，进系统的「默认打开」设置
//!   （`android_host::open_link_verify_settings`）。
//! - **错误日志**：点了进错误日志页（[`super::logs`]，#628）；长按 / 右键清空日志
//!   （[`crate::error_log::clear`]，同基线不提示）。
//! - **清除缓存**：副标题是缓存大小（`upkeep::cache_size`，规则 #611）；大小还没
//!   算出来时点了不动（同基线），否则确认后清除、提示、重算大小。
//! - **导入 / 导出登录信息、设置**：选项框「导出至剪贴板 / 导出文件至本地 /
//!   输入 / 从剪贴板导入 / 从本地文件导入」。JSON 形状、校验与改哪些数据全在
//!   `bili_store::backup`（#613）：登录信息按 mid 并进凭据
//!   （`import_accounts`），设置整份替换（与 WebDAV 恢复共用
//!   `webdav::apply_json`）。剪贴板导入先预览格式化后的 JSON 再确认；「输入」
//!   解析或导入失败时提示、框不关。
//! - **导入 / 导出所有数据**：zip 数据包（`bili_store::archive`）。导出时选保存
//!   位置；导入时先确认「导入所有数据？」，元数据校验过后有警告（格式更新、
//!   来自别的应用、来自更新的构建号）再问一次「注意」，然后逐项生效：设置、
//!   账号、黑名单、搜索记录由 Rust 改，评论记录交给 [`crate::my_reply`]，自定义
//!   字体写回数据目录并立即应用。某一项失败时提示「导入成功，但…」。
//! - **重置所有设置**：两档（`bili_store::backup::ResetScope`）。Rust 清设置、
//!   凭据、黑名单、搜索记录，其余（评论记录、用户信息缓存、本地观看进度、
//!   窗口几何）按 `ResetPlan` 由这里清。
//!
//! 导入 / 重置之后的生效方式同 WebDAV 恢复（#626）：按需读设置的地方立刻是新
//! 值，启动时读一次的（网络、主题等）下次启动生效，不提示重启（同基线）。
//!
//! 调试：`KK_NAV=…:settings-about` 打开本页（竖屏进二级页），
//! `settings-about-tap=<行名>` 点一行（`logo`、`version`、`build`、`cache`、
//! `accounts`、`settings`、`data`、`reset`、`logs`），`settings-about-hold=<行名>`
//! 长按（`version`、`build`、`logs`），之后的对话框用 `settings-pick=k`、
//! `settings-input=…`、`settings-ok`。`settings-about-export=<路径>` /
//! `settings-about-import=<路径>` 不弹文件框直接导出 / 导入数据包（会真的改数据，
//! 配 `KK_STORE`、`KK_CREDENTIALS` 用）。

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use bili_core::display_format;
use bili_domain::app_update::SOURCE_CODE_URL;
use bili_domain::settings::{HostPlatform, SettingValue, Settings, keys};
use bili_store::Credentials;
use bili_store::archive::{self, ArchiveData, ArchiveWarning, BuildInfo, OpenedArchive, UserData};
use bili_store::backup::{self, ResetScope};
use serde_json::Value;
use slint::ComponentHandle;

use super::item::{Item, Kind};
use super::{CATEGORY_PAGE, Dialog, render, toast, window, with_state};
use crate::file_dialog::Saved;
use crate::upkeep::{COMMIT_HASH, VERSION, VERSION_CODE, build_time};
use crate::{About, AppWindow};

/// 在设置首页分类里的下标（基线 `SettingType.about`）。
pub const CATEGORY: usize = 10;

/// 基线 `Constants.appName`：数据包 `meta.appName` 用它认「是不是本应用」。
const APP_NAME: &str = "KiliKili";
/// 基线 `Constants.upstreamUrl`。
const UPSTREAM_URL: &str = "https://github.com/bggRGjQaUbCoE/PiliPlus";
/// 连点 Logo 几次弹链接输入框（基线 `_pressCount == 5`）。
const LOGO_PRESSES: u32 = 5;

/// 单项导入导出的对象。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    Accounts,
    Settings,
}

impl Target {
    /// 对话框里的叫法（基线 `title`）。
    const fn title(self) -> &'static str {
        match self {
            Self::Accounts => "登录信息",
            Self::Settings => "设置",
        }
    }
}

/// 本页自己的状态（对话框之间要带过去的东西）。
#[derive(Default)]
struct Local {
    presses: u32,
    /// 选项框 / 输入框正在为哪一项导入导出。
    target: Option<Target>,
    /// 从剪贴板读出、等确认导入的 JSON。
    pending_json: Option<Value>,
    /// 选好、等「导入所有数据？」确认的数据包。
    pending_bytes: Option<Vec<u8>>,
    /// 校验过、等「注意」确认的数据包。
    pending_archive: Option<OpenedArchive>,
}

crate::ui_local::ui_local! {
    static LOCAL: RefCell<Local> = RefCell::new(Local::default());
}

fn with_local<R>(f: impl FnOnce(&mut Local) -> R) -> R {
    LOCAL.with_borrow_mut(f)
}

fn is_desktop() -> bool {
    !cfg!(any(target_os = "android", target_os = "ios"))
}

pub fn install(app: &AppWindow) {
    let ui = app.global::<About>();
    ui.set_version(VERSION.into());
    ui.set_build_text(build_text().into());
    ui.set_android(cfg!(target_os = "android"));
    ui.set_desktop(is_desktop());
    ui.set_source_url(SOURCE_CODE_URL.into());
    ui.set_upstream_url(UPSTREAM_URL.into());
    ui.on_logo_tap(logo_tap);
    ui.on_logo_secondary(ask_link);
    ui.on_check_update(|| crate::update_dialog::check(false));
    ui.on_toggle_auto_update(toggle_auto_update);
    ui.on_copy_version(|| copy(VERSION));
    ui.on_open_commit(|| open_url(&format!("{SOURCE_CODE_URL}/commit/{COMMIT_HASH}")));
    ui.on_copy_commit(|| copy(COMMIT_HASH));
    ui.on_open_link(|i| match i {
        0 => open_url(SOURCE_CODE_URL),
        1 => open_url(UPSTREAM_URL),
        2 => open_url(&format!("{SOURCE_CODE_URL}/blob/main/LICENSE")),
        // 问题反馈（#794）：原先打开仓库的 issues 页，现在进应用内反馈页。
        3 => super::feedback::open(),
        _ => {}
    });
    ui.on_link_verify(link_verify);
    ui.on_open_logs(super::logs::open);
    ui.on_clear_logs(clear_logs);
    ui.on_clear_cache(ask_clear_cache);
    ui.on_accounts(|| ask_io(Target::Accounts));
    ui.on_settings(|| ask_io(Target::Settings));
    ui.on_data(ask_data);
    ui.on_reset(ask_reset);
}

/// 关于不是设置行列表，但搜索仍使用同一个偏好与写入回调。
pub(super) fn auto_update_item() -> Item {
    Item::new(
        "启动时自动检查更新",
        Kind::Switch {
            key: keys::AUTO_UPDATE,
            split: None,
        },
    )
    .subtitle("每次启动时检查是否需要更新")
    .on_change(auto_update_changed)
}

fn toggle_auto_update() {
    let Some(on) = with_state(|s| s.store.settings().bool(keys::AUTO_UPDATE)) else {
        return;
    };
    if super::set_setting(keys::AUTO_UPDATE, SettingValue::Bool(!on)) {
        auto_update_changed();
        render();
    }
}

/// 「检查更新」：打开时查一次（基线 `if (val) Update.checkUpdate(false)`，手动
/// 检查的提示）。
fn auto_update_changed() {
    let on = with_state(|s| s.store.settings().bool(keys::AUTO_UPDATE)).unwrap_or(false);
    if !on {
        return;
    }
    crate::update_dialog::check(false);
}

/// 选中本类时：重算缓存大小（基线 `initState` 里 `getCacheSize`）。
pub fn open() {
    with_local(|l| l.presses = 0);
    refresh_cache_size();
}

/// 「Build Time: …」「Commit Hash: …」两行（基线 `longFormatDs`，本地时区）。
fn build_text() -> String {
    let offset = i64::from(chrono::Local::now().offset().local_minus_utc());
    format!(
        "Build Time: {}\nCommit Hash: {COMMIT_HASH}",
        display_format::full_date_seconds(build_time(), offset)
    )
}

fn copy(text: &str) {
    if let Some(app) = window() {
        crate::share::copy_text(&app, text, "已复制");
    }
}

/// 基线 `PageUtils.launchURL`：系统浏览器。
fn open_url(url: &str) {
    crate::link::launch(url);
}

// ------------------------------------------------------------------ Logo

fn logo_tap() {
    let hit = with_local(|l| {
        l.presses += 1;
        if l.presses == LOGO_PRESSES {
            l.presses = 0;
            true
        } else {
            false
        }
    });
    if hit {
        ask_link();
    }
}

/// 基线 `_showDialog`：一个输入框，提交后按站内链接打开。
fn ask_link() {
    super::set_input("");
    with_state(|s| {
        s.dialog = Dialog::Prompt {
            title: String::new(),
            text: String::new(),
            hint: "",
            suffix: "",
            on_ok: route_link,
            extra: None,
        };
    });
    render();
}

fn route_link(text: String) {
    let text = text.trim();
    if text.is_empty() {
        return;
    }
    // 基线 `routePushFromUrl`（补协议也在 `link_route` 里）。
    crate::link::push_from_url(text);
}

// ------------------------------------------------------------------ 杂项

#[cfg(target_os = "android")]
fn link_verify() {
    if let Err(e) = crate::android_host::open_link_verify_settings() {
        eprintln!("[about] 打开「默认打开」设置失败：{e}");
    }
}

/// 这一行只在 Android 上显示（基线 `if (Platform.isAndroid)`）。
#[cfg(not(target_os = "android"))]
fn link_verify() {}

/// 长按「错误日志」：清空（基线 `LoggerUtils.clearLogs`，不提示）。
fn clear_logs() {
    if !crate::error_log::clear() {
        eprintln!("[about] 错误日志清空失败");
    }
}

fn refresh_cache_size() {
    crate::upkeep::cache_size(|size| {
        if let Some(app) = window() {
            app.global::<About>().set_cache_size(size.into());
        }
    });
}

fn ask_clear_cache() {
    let Some(app) = window() else { return };
    // 基线：大小还没算出来时点了不动。
    if app.global::<About>().get_cache_size().is_empty() {
        return;
    }
    open_dialog(Dialog::Confirm {
        title: "提示".to_owned(),
        text: "该操作将清除图片及网络请求缓存数据，确认清除？".to_owned(),
        ok_label: "",
        on_ok: clear_cache,
    });
}

fn clear_cache() {
    toast("正在清除...");
    crate::upkeep::clear_cache(|r| {
        match r {
            Ok(()) => toast("清除成功"),
            Err(e) => toast(&e),
        }
        refresh_cache_size();
    });
}

fn open_dialog(d: Dialog) {
    with_state(|s| s.dialog = d);
    render();
}

// ------------------------------------------------------------ 单项导入导出

const IO_OPTIONS: [&str; 5] = [
    "导出至剪贴板",
    "导出文件至本地",
    "输入",
    "从剪贴板导入",
    "从本地文件导入",
];

fn ask_io(t: Target) {
    with_local(|l| l.target = Some(t));
    open_dialog(Dialog::Menu {
        title: format!("导入/导出{}", t.title()),
        options: IO_OPTIONS.to_vec(),
        on_pick: io_pick,
    });
}

fn target() -> Option<Target> {
    with_local(|l| l.target)
}

fn io_pick(k: usize) {
    let Some(t) = target() else { return };
    match k {
        0 => {
            if let Some(text) = export_text(t) {
                copy(&text);
            }
        }
        1 => export_file(t),
        2 => {
            super::set_input("");
            with_state(|s| {
                s.dialog = Dialog::MultiInput {
                    title: format!("输入{}", t.title()),
                    on_ok: input_ok,
                };
            });
        }
        3 => import_clipboard(t),
        4 => import_file(t),
        _ => {}
    }
}

/// 导出的 JSON（四空格缩进，基线 `Utils.jsonEncoder`）。
fn export_text(t: Target) -> Option<String> {
    with_state(|s| {
        let creds = s.session.credentials().snapshot();
        let v = match t {
            Target::Accounts => backup::export_accounts(&creds),
            Target::Settings => backup::export_settings(&s.store.settings(), &creds),
        };
        backup::pretty(&v)
    })
}

fn stamp() -> String {
    chrono::Local::now().format("%Y%m%d%H%M%S").to_string()
}

/// 基线 `exportToLocalFile` + `StorageUtils.saveBytes2File`。
fn export_file(t: Target) {
    let Some(text) = export_text(t) else { return };
    let stem = match t {
        Target::Accounts => backup::ACCOUNT_FILE_STEM.to_owned(),
        Target::Settings => backup::settings_file_stem(HostPlatform::current()),
    };
    let name = backup::local_file_name(&stem, &stamp(), "json");
    let title = format!("导出{}", t.title());
    let bytes = text.into_bytes();
    crate::file_dialog::save_bytes(
        &title,
        &name,
        ("JSON", "json"),
        bytes,
        |saved| match saved {
            Saved::Done => toast("已保存"),
            Saved::Cancelled => toast("取消保存"),
            Saved::Failed(e) => toast(&format!("保存失败: {e}")),
        },
    );
}

fn parse(text: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|e| format!("解析json失败：{e}"))
}

/// 导入一份（界面线程）。
fn import(t: Target, json: &Value) -> Result<(), String> {
    match t {
        Target::Accounts => import_accounts(json),
        Target::Settings => super::webdav::apply_json(json),
    }
}

/// 基线 `Accounts.importJsonAccount`：按 mid 并进来，之后刷新登录态。
fn import_accounts(json: &Value) -> Result<(), String> {
    let session = with_state(|s| s.session.clone()).ok_or("设置页还没装好")?;
    let mut creds = session.credentials().snapshot();
    let report = bili_store::import::import_accounts(&mut creds, &json.to_string())
        .map_err(|e| e.to_string())?;
    eprintln!(
        "[about] 导入登录信息：新增 {:?}、替换 {:?}",
        report.added, report.replaced
    );
    session.credentials().update(|c| *c = creds);
    accounts_changed();
    Ok(())
}

/// 凭据整份变了之后：顶栏、「我的」、账号管理页与设置首页跟着重摆。
fn accounts_changed() {
    crate::login::refresh_user(false);
    crate::mine::account_changed();
    crate::accounts::reload();
    super::refresh_account();
}

fn finish_import(t: Target, json: &Value) {
    match import(t, json) {
        Ok(()) => toast("导入成功"),
        Err(e) => toast(&format!("导入失败：{e}")),
    }
}

/// 「输入」的确定：解析失败或导入失败都提示、框不关。
fn input_ok(text: String) -> Result<(), String> {
    let t = target().ok_or_else(String::new)?;
    let json = parse(&text)?;
    import(t, &json).map_err(|e| format!("导入失败：{e}"))?;
    toast("导入成功");
    Ok(())
}

/// 基线 `importFromClipBoard`：先格式化预览，确定后导入。
fn import_clipboard(t: Target) {
    let text = match crate::share::read_text() {
        Ok(text) if !text.is_empty() => text,
        Ok(_) => return toast("剪贴板无数据"),
        Err(e) => return toast(&format!("读取剪贴板失败：{e}")),
    };
    let json = match parse(&text) {
        Ok(v) => v,
        Err(e) => return toast(&e),
    };
    let preview = backup::pretty(&json);
    with_local(|l| l.pending_json = Some(json));
    with_state(|s| {
        s.dialog = Dialog::Review {
            title: format!("是否导入如下{}？", t.title()),
            text: preview,
            on_ok: clipboard_confirmed,
        };
    });
}

fn clipboard_confirmed() {
    let (t, json) = with_local(|l| (l.target, l.pending_json.take()));
    if let (Some(t), Some(json)) = (t, json) {
        finish_import(t, &json);
    }
}

/// 基线 `importFromLocalFile`（json / txt）。
fn import_file(t: Target) {
    let title = format!("导入{}", t.title());
    crate::file_dialog::pick_file(&title, ("JSON", &["json", "txt"]), move |path| {
        import_picked(t, &path);
    });
}

fn import_picked(t: Target, path: &Path) {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => return toast(&format!("导入失败：{e}")),
    };
    match parse(&text) {
        Ok(json) => finish_import(t, &json),
        Err(e) => toast(&e),
    }
}

// ------------------------------------------------------------ 全部数据

fn ask_data() {
    open_dialog(Dialog::Menu {
        title: "导入/导出所有数据".to_owned(),
        options: vec!["导出到压缩包", "从压缩包导入"],
        on_pick: |k| match k {
            0 => export_archive(None),
            1 => pick_archive(None),
            _ => {}
        },
    });
}

/// 本端的构建信息，写进 / 比对数据包的 `meta.json`。
fn build_info() -> BuildInfo {
    BuildInfo {
        app_name: APP_NAME.to_owned(),
        version_code: VERSION_CODE,
        version_name: VERSION.to_owned(),
        commit_hash: COMMIT_HASH.to_owned(),
        build_time: build_time().to_string(),
        platform: backup::platform_name(HostPlatform::current()).to_owned(),
    }
}

/// 导出到压缩包（基线 `_exportAllDataToArchive`）。`path` 给了就不弹对话框（调试）。
fn export_archive(path: Option<PathBuf>) {
    let name = backup::local_file_name(backup::ARCHIVE_FILE_STEM, &stamp(), "zip");
    let Some(data) = with_state(|s| {
        let creds = s.session.credentials().snapshot();
        let settings = s.store.settings();
        ArchiveData {
            settings: backup::export_settings(&settings, &creds),
            accounts: backup::export_accounts(&creds),
            blacklist: crate::blacklist::blocked_mids(),
            reply: crate::my_reply::export_all(),
            search: crate::search::history(),
            font: super::font_pick::custom_font_file(&s.store).and_then(|p| std::fs::read(p).ok()),
        }
    }) else {
        return;
    };
    // 基线 `DateTime.now().toIso8601String()`：本地时间、毫秒、不带时区。
    let now = chrono::Local::now()
        .format("%Y-%m-%dT%H:%M:%S%.3f")
        .to_string();
    let bytes = match archive::export(&data, &build_info(), &now) {
        Ok(bytes) => bytes,
        Err(e) => return toast(&format!("导出失败：{e}")),
    };
    // 基线导出成功不提示。
    let Some(path) = path else {
        crate::file_dialog::save_bytes(
            "导出所有数据",
            &name,
            ("ZIP", "zip"),
            bytes,
            |saved| match saved {
                Saved::Done => {}
                Saved::Cancelled => toast("取消保存"),
                Saved::Failed(e) => toast(&format!("导出失败：{e}")),
            },
        );
        return;
    };
    if let Err(e) = std::fs::write(&path, bytes) {
        toast(&format!("导出失败：{e}"));
        let _ = std::fs::remove_file(&path);
    }
}

/// 从压缩包导入（基线 `_importAllDataFromArchive`）：选文件、读出来、先确认。
/// `path` 给了就不弹对话框（调试）。
fn pick_archive(path: Option<PathBuf>) {
    let Some(path) = path else {
        crate::file_dialog::pick_file("从压缩包导入", ("ZIP", &["zip"]), |p| {
            pick_archive(Some(p));
        });
        return;
    };
    let bytes = match read_limited(&path) {
        Ok(b) => b,
        Err(e) => return toast(&format!("导入失败：{e}")),
    };
    with_local(|l| l.pending_bytes = Some(bytes));
    open_dialog(Dialog::Confirm {
        title: "导入所有数据？".to_owned(),
        text: "将用压缩包内的设置、账号信息、历史评论、搜索记录、黑名单、自定义字体覆盖当前数据，此操作不可撤销。".to_owned(),
        ok_label: "继续",
        on_ok: archive_confirmed,
    });
}

/// 读数据包。超过上限的不整个读进内存（`archive::open` 反正会拒收）。
fn read_limited(path: &Path) -> Result<Vec<u8>, String> {
    let len = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if len > archive::MAX_TOTAL_BYTES {
        return Err(archive::ArchiveError::TooLarge.to_string());
    }
    std::fs::read(path).map_err(|e| e.to_string())
}

fn archive_confirmed() {
    let Some(bytes) = with_local(|l| l.pending_bytes.take()) else {
        return;
    };
    let opened = match archive::open(&bytes, &build_info()) {
        Ok(o) => o,
        Err(e) => return toast(&format!("导入失败：{e}")),
    };
    let warning = warning_text(&opened.warnings);
    if warning.is_empty() {
        apply_archive(opened);
        return;
    }
    with_local(|l| l.pending_archive = Some(opened));
    with_state(|s| {
        s.dialog = Dialog::Confirm {
            title: "注意".to_owned(),
            text: warning,
            ok_label: "继续",
            on_ok: warning_confirmed,
        };
    });
}

fn warning_confirmed() {
    if let Some(opened) = with_local(|l| l.pending_archive.take()) {
        apply_archive(opened);
    }
}

/// 基线 `ConfigArchive._warningOf` 的文案，每条一行。
fn warning_text(warnings: &[ArchiveWarning]) -> String {
    let null = |v: Option<&str>| v.unwrap_or("null").to_owned();
    warnings
        .iter()
        .map(|w| match w {
            ArchiveWarning::NewerFormat { major, minor } => {
                format!("此数据包使用更新的归档格式（{major}.{minor}），部分数据可能无法识别")
            }
            ArchiveWarning::OtherApp { app_name } => format!(
                "此数据包来自「{}」，与当前应用不同，可能不完全兼容",
                null(app_name.as_deref())
            ),
            ArchiveWarning::NewerBuild {
                version_name,
                version_code,
            } => format!(
                "此数据包来自更新版本（v{}，构建号 {version_code}），当前应用较旧（v{VERSION}，构建号 {VERSION_CODE}），部分数据可能无法正确还原",
                null(version_name.as_deref())
            ),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// 逐项生效并写回（界面线程）。
fn apply_archive(opened: OpenedArchive) {
    let Some((store, session)) = with_state(|s| (s.store.clone(), s.session.clone())) else {
        return;
    };
    let mut settings = store.settings();
    let mut creds = session.credentials().snapshot();
    let before_buvid = creds.anonymous.device_buvid.clone();
    let mut blacklist = crate::blacklist::blocked_mids();
    let mut search = crate::search::history();
    let outcome = opened.apply(&mut UserData {
        settings: &mut settings,
        credentials: &mut creds,
        blacklist: &mut blacklist,
        search_history: &mut search,
    });
    if let Some(r) = &outcome.settings
        && !r.skipped.is_empty()
    {
        eprintln!(
            "[about] 导入设置：这些项没认出来，跳过：{}",
            r.skipped.join("、")
        );
    }
    let mut failures = outcome.failure_text();

    store.replace_settings(settings);
    let device_buvid = creds.anonymous.device_buvid.clone();
    session.credentials().update(|c| *c = creds);
    if device_buvid != before_buvid
        && let Some(buvid) = device_buvid
    {
        session.set_device_buvid(buvid.expose().clone());
    }
    crate::blacklist::replace_all(blacklist);
    crate::search::replace_history(search);
    if let Some(reply) = &outcome.reply
        && let Err(e) = crate::my_reply::import_all(reply)
    {
        failures.push_str(&format!("{}：{e}\n", archive::REPLY_FILE));
    }
    if let Some(font) = outcome.font {
        let written = super::font_pick::custom_font_file(&store)
            .ok_or_else(|| "没有数据目录".to_owned())
            .and_then(|p| std::fs::write(p, font.bytes).map_err(|e| e.to_string()));
        if let Err(e) = written {
            failures.push_str(&format!("{}：{e}\n", archive::FONT_FILE));
        }
    }
    if let Some(app) = window() {
        super::font_pick::apply_app_font(&app, &store);
    }
    accounts_changed();
    render();
    if failures.is_empty() {
        toast("导入成功");
    } else {
        toast(&format!("导入成功，但{failures}"));
    }
}

// ------------------------------------------------------------------ 重置

fn ask_reset() {
    open_dialog(Dialog::Menu {
        title: "是否重置所有设置？".to_owned(),
        options: vec!["重置可导出的设置", "重置所有数据（含登录信息）"],
        on_pick: |k| match k {
            0 => reset(ResetScope::ExportableSettings),
            1 => reset(ResetScope::AllData),
            _ => {}
        },
    });
}

fn reset(scope: ResetScope) {
    let Some((store, session)) = with_state(|s| (s.store.clone(), s.session.clone())) else {
        return;
    };
    let mut settings: Settings = store.settings();
    let mut creds: Credentials = session.credentials().snapshot();
    let mut blacklist = crate::blacklist::blocked_mids();
    let mut search = crate::search::history();
    let plan = backup::reset(
        scope,
        &mut UserData {
            settings: &mut settings,
            credentials: &mut creds,
            blacklist: &mut blacklist,
            search_history: &mut search,
        },
    );
    if plan.settings || plan.settings_local {
        store.replace_settings(settings);
    }
    if plan.credentials {
        session.credentials().update(|c| *c = creds);
        // 匿名身份（buvid3 / buvid4 与会话）一起丢了：下一次请求重新取。设备
        // buvid 在内存里沿用到退出，下次启动按「没有就生成」换新的（基线清箱后
        // 同样要到下次读才重新生成）。
        session.invalidate();
        accounts_changed();
    }
    if plan.blacklist {
        crate::blacklist::replace_all(blacklist);
    }
    if plan.search_history {
        crate::search::replace_history(search);
    }
    if plan.replies {
        crate::my_reply::clear_all();
    }
    if plan.user_info {
        store.remove(crate::mine::USER_CACHE_KEY);
    }
    if plan.watch_progress {
        store.remove(crate::download::play::PROGRESS_KEY);
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    if plan.window_geometry {
        crate::window::forget();
    }
    render();
    toast("重置成功");
}

// ------------------------------------------------------------------ 调试

/// 调试入口（`settings-about…`，见模块说明）。
pub fn debug_run(rest: &str) -> bool {
    if rest.is_empty() {
        super::select(CATEGORY);
        if let Some(app) = window() {
            let size = app.window().size();
            if size.width <= size.height {
                crate::nav::open_page(CATEGORY_PAGE);
            }
        }
    } else if let Some(row) = rest.strip_prefix("-tap=") {
        let Some(app) = window() else { return true };
        let ui = app.global::<About>();
        match row {
            "logo" => ui.invoke_logo_tap(),
            "version" => ui.invoke_check_update(),
            "build" => ui.invoke_open_commit(),
            "cache" => ui.invoke_clear_cache(),
            "accounts" => ui.invoke_accounts(),
            "settings" => ui.invoke_settings(),
            "data" => ui.invoke_data(),
            "reset" => ui.invoke_reset(),
            "logs" => ui.invoke_open_logs(),
            _ => return false,
        }
    } else if let Some(row) = rest.strip_prefix("-hold=") {
        let Some(app) = window() else { return true };
        let ui = app.global::<About>();
        match row {
            "version" => ui.invoke_copy_version(),
            "build" => ui.invoke_copy_commit(),
            "logs" => ui.invoke_clear_logs(),
            _ => return false,
        }
    } else if let Some(p) = rest.strip_prefix("-export=") {
        export_archive(Some(PathBuf::from(p)));
    } else if let Some(p) = rest.strip_prefix("-import=") {
        pick_archive(Some(PathBuf::from(p)));
    } else {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warnings_follow_baseline_wording() {
        let text = warning_text(&[
            ArchiveWarning::NewerFormat { major: 1, minor: 2 },
            ArchiveWarning::OtherApp { app_name: None },
            ArchiveWarning::NewerBuild {
                version_name: Some("0.2.0".to_owned()),
                version_code: 9,
            },
        ]);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(
            lines[0],
            "此数据包使用更新的归档格式（1.2），部分数据可能无法识别"
        );
        assert_eq!(
            lines[1],
            "此数据包来自「null」，与当前应用不同，可能不完全兼容"
        );
        assert!(lines[2].starts_with("此数据包来自更新版本（v0.2.0，构建号 9），当前应用较旧（v"));
        assert!(warning_text(&[]).is_empty());
    }

    /// 本端导出的数据包本端能打开、不带警告（应用名、构建号与自己一致）。
    #[test]
    fn own_archive_opens_without_warnings() -> Result<(), Box<dyn std::error::Error>> {
        let settings = Settings::new(HostPlatform::current());
        let creds = Credentials::default();
        let data = ArchiveData {
            settings: backup::export_settings(&settings, &creds),
            accounts: backup::export_accounts(&creds),
            blacklist: vec![1, 2],
            reply: None,
            search: vec!["a".to_owned()],
            font: None,
        };
        let bytes = archive::export(&data, &build_info(), "2026-12-06T00:00:00.000")?;
        let opened = archive::open(&bytes, &build_info())?;
        assert!(opened.warnings.is_empty());
        Ok(())
    }

    #[test]
    fn io_options_follow_baseline_order() {
        assert_eq!(
            IO_OPTIONS,
            [
                "导出至剪贴板",
                "导出文件至本地",
                "输入",
                "从剪贴板导入",
                "从本地文件导入"
            ]
        );
        assert_eq!(Target::Accounts.title(), "登录信息");
        assert_eq!(Target::Settings.title(), "设置");
    }
}
