//! 错误日志的宿主一侧（#614，EPIC #356 模块 10）。
//!
//! 行格式、解析、大小上限、报告文本与「哪些业务错误要记」都在
//! `bili_store::error_log`；这里只做平台上的事：决定文件放哪（与本地存储同目录，
//! `KK_STORE` 指到别处时跟着走）、装 panic hook、取本地时间与构建信息。
//!
//! - **开关**：设置 `enableLog`（默认开）只在启动时读一次，同基线「重启生效」。
//!   关着时不装 hook、不记业务错误，但读与清空照常（基线日志页也是这样）。
//! - **记什么**：panic（消息 + backtrace）与 [`report_domain`] 判为未处理的业务
//!   错误（`retry::LoadError` 从 `DomainError` 转换时调）。
//! - 读、清空、复制文本由错误日志页（#628，[`crate::settings::logs`]）接。
//!   不开页面时也可经 `KK_NAV` 调试动作用：`error-log-demo`（记一条 Manual，同
//!   基线调试菜单「引发错误」）、`error-log-read`（把条数与复制文本打到 stderr）、
//!   `error-log-clear`。跑这几个时加 `KK_STORE=<临时文件>`，别写进真实的数据目录。

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use bili_domain::error::ErrorKind;
use bili_store::error_log::{self as rules, AppInfo, BuildInfo, LogFile, LogTime, Report};

use crate::store::Store;

static FILE: OnceLock<LogFile> = OnceLock::new();
static ENABLED: AtomicBool = AtomicBool::new(false);

/// 启动时调一次：定文件位置、读开关，开着就装 panic hook。
pub fn install(store: &Store) {
    let Some(path) = store.sibling(rules::FILE_NAME) else {
        return;
    };
    let _ = FILE.set(LogFile::new(path));
    let enabled = store.settings().bool(rules::ENABLE_KEY);
    ENABLED.store(enabled, Ordering::Relaxed);
    if !enabled {
        return;
    }
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let stack = std::backtrace::Backtrace::force_capture().to_string();
        report(&info.to_string(), Some(&stack));
        previous(info);
    }));
}

/// 记一条。没开日志或没有存储位置时什么也不做；写失败只打到 stderr。
pub fn report(error: &str, stack_trace: Option<&str>) {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    let Some(file) = FILE.get() else {
        return;
    };
    let entry = Report::new(error, stack_trace, now(), app_info());
    if let Err(e) = file.append(&entry) {
        eprintln!("错误日志写入失败（{}）：{e}", file.path().display());
    }
}

/// 业务层返回的错误：规则判为未处理的才记（见 `bili_store::error_log::should_log`）。
pub fn report_domain(kind: ErrorKind, detail: &str, code: Option<i64>) {
    if !rules::should_log(kind) || !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    let stack = std::backtrace::Backtrace::force_capture().to_string();
    report(&rules::domain_error_text(kind, detail, code), Some(&stack));
}

/// 全部条目，新的在前。没有存储位置或读失败时为空。
pub fn read() -> Vec<Report> {
    let Some(file) = FILE.get() else {
        return Vec::new();
    };
    file.read(now()).unwrap_or_else(|e| {
        eprintln!("错误日志读取失败（{}）：{e}", file.path().display());
        Vec::new()
    })
}

/// 清空。成功才返回 `true`（基线失败时不提示「已清空」）。
pub fn clear() -> bool {
    FILE.get().is_some_and(|f| f.clear().is_ok())
}

/// 设备、应用与编译信息（「相关信息」卡片与每条报告里的那份）。
///
/// 构建时间与 commit 读 `build.rs` 注入的 `KK_BUILD_TIME` / `KK_COMMIT_HASH`
/// （#611 加注入；没注入时同基线显示 0 点与 `N/A`）。libmpv 的 API 版本要先
/// 加载库才拿得到，启动时不为它加载，先不写。
pub fn app_info() -> AppInfo {
    AppInfo::new(&BuildInfo {
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        version: env!("CARGO_PKG_VERSION"),
        build_time_secs: option_env!("KK_BUILD_TIME")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0),
        commit_hash: option_env!("KK_COMMIT_HASH").unwrap_or("N/A"),
        utc_offset_secs: utc_offset_secs(),
        mpv_api_version: None,
    })
}

fn now() -> LogTime {
    let now = chrono::Local::now();
    LogTime::from_unix_micros(
        now.timestamp_micros(),
        i64::from(now.offset().local_minus_utc()),
    )
}

fn utc_offset_secs() -> i64 {
    i64::from(chrono::Local::now().offset().local_minus_utc())
}

/// `KK_NAV` 的 `error-log-*` 调试动作（见模块文档）。
pub fn debug_run(action: &str) {
    match action {
        "error-log-demo" => {
            let stack = std::backtrace::Backtrace::force_capture().to_string();
            report("Manual", Some(&stack));
            eprintln!(
                "[error-log] 已记一条（开关 {}）",
                ENABLED.load(Ordering::Relaxed)
            );
        }
        "error-log-read" => {
            let list = read();
            eprintln!("[error-log] {} 条", list.len());
            eprintln!("{}", app_info().copy_text());
            if let Some(first) = list.first() {
                eprintln!("{}", first.copy_text());
            }
            eprintln!(
                "[error-log] 复制全部 {} 字",
                rules::copy_all_text(&list).chars().count()
            );
        }
        "error-log-clear" => eprintln!("[error-log] 清空 {}", clear()),
        _ => eprintln!("[error-log] 不认识的动作 {action}"),
    }
}
