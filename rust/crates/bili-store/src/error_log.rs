//! 错误日志（#614，EPIC #356 模块 10）：记录、读取解析、清空与报告文本。
//!
//! 对应 Flutter 的 `lib/services/logger.dart`（日志文件与清空）、
//! `lib/utils/json_file_handler.dart`（一行一条 JSON 追加写）、
//! `lib/pages/setting/pages/logs.dart`（倒序读、解析失败的行、复制文本）与
//! `lib/main.dart` 里 Catcher 的初始化（开关、设备 / 应用 / 编译信息），
//! 行格式即 catcher_2 `Report.toJson` / `Report.fromJson` / `Report.toString`。
//!
//! 宿主只决定文件放在哪（[`FILE_NAME`] 放进它的数据目录）、什么时候记一条
//! （panic、未处理的业务错误），以及把设备与构建信息交进来；格式、解析、
//! 大小上限与报告文本都在这里，换宿主不用重写。
//!
//! 与基线的差异（都写在对应函数上）：
//! - **大小上限**：基线不设上限。这里超过 [`MAX_BYTES`] 时只留最新的、合计不超过
//!   [`KEEP_BYTES`] 的行，单条的错误与栈各截到 [`MAX_FIELD_BYTES`]——panic 循环
//!   不该把磁盘写满。
//! - **栈**：基线用 `PrettyLogPrinter.formatStackString` 解析 Dart 栈帧、折叠
//!   `dart:async` 等帧；Rust 的 backtrace 格式不同，这里只去掉行尾空白与空行。
//! - **解析失败条目**的栈：基线是 Dart 解析器自己的栈，这里没有（显示 `null`）。

use std::fmt::Write as _;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::Deserialize;
use serde::de::{self, Deserializer, MapAccess, Visitor};
use serde_json::Value;

use bili_domain::error::ErrorKind;

/// 日志文件名（基线 `LoggerUtils.getLogsPath` 的 `.pili_logs.json`）。目录由宿主给。
pub const FILE_NAME: &str = ".pili_logs.json";

/// 「开启 / 关闭日志」开关的设置键（基线 `SettingBoxKey.enableLog`，默认开），
/// 重启生效：宿主只在启动时读一次。
pub const ENABLE_KEY: &str = bili_domain::settings::keys::ENABLE_LOG;

/// 文件超过这个大小时，追加前先截掉旧的行（基线无上限）。
pub const MAX_BYTES: u64 = 2 * 1024 * 1024;
/// 截断后最多留下的字节数（只留最新的整行）。
pub const KEEP_BYTES: usize = 1024 * 1024;
/// 单条的错误文本与栈各自的上限，超出部分截掉并注明。
pub const MAX_FIELD_BYTES: usize = 64 * 1024;

/// 应用名（基线 `PackageInfo.appName`）。
pub const APP_NAME: &str = "KiliKili";

/// 本地时间，精确到微秒。对应 Dart `DateTime`（日志里存的是本地时间、不带
/// 时区；读到带 `Z` / 偏移的串时同 Dart 一样当成 UTC，显示时加 `Z`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogTime {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub micros: u32,
    pub utc: bool,
}

impl LogTime {
    /// 读不出时间时的回退（基线 `DateTime.tryParse(...) ?? DateTime(1970)`）。
    pub const FALLBACK: Self = Self {
        year: 1970,
        month: 1,
        day: 1,
        hour: 0,
        minute: 0,
        second: 0,
        micros: 0,
        utc: false,
    };

    /// 由 Unix 微秒与本地时区偏移（秒）算出本地时间。
    #[must_use]
    pub fn from_unix_micros(micros: i64, utc_offset_secs: i64) -> Self {
        let local = micros.saturating_add(utc_offset_secs.saturating_mul(1_000_000));
        let secs = local.div_euclid(1_000_000);
        let sub = local.rem_euclid(1_000_000);
        let days = secs.div_euclid(86_400);
        let tod = secs.rem_euclid(86_400);
        let (year, month, day) = civil_from_days(days);
        Self {
            year,
            month,
            day,
            hour: to_u32(tod / 3600),
            minute: to_u32(tod % 3600 / 60),
            second: to_u32(tod % 60),
            micros: to_u32(sub),
            utc: false,
        }
    }

    /// 写进文件的形式（Dart `toIso8601String`）：`2026-12-05T10:00:00.000`，
    /// 微秒不为 0 时再接三位。
    #[must_use]
    pub fn to_iso(&self) -> String {
        self.format('T')
    }

    /// 报告文本里的形式（Dart `DateTime.toString`）：`2026-12-05 10:00:00.000`。
    #[must_use]
    pub fn to_display(&self) -> String {
        self.format(' ')
    }

    /// 日志卡片上的时间（基线 `DateFormatUtils.longFormatDs`，`yyyy-MM-dd HH:mm:ss`）。
    #[must_use]
    pub fn to_short(&self) -> String {
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }

    fn format(&self, sep: char) -> String {
        let mut s = format!(
            "{:04}-{:02}-{:02}{sep}{:02}:{:02}:{:02}.{:03}",
            self.year,
            self.month,
            self.day,
            self.hour,
            self.minute,
            self.second,
            self.micros / 1000
        );
        if !self.micros.is_multiple_of(1000) {
            let _ = write!(s, "{:03}", self.micros % 1000);
        }
        if self.utc {
            s.push('Z');
        }
        s
    }

    /// 读文件里的时间（Dart `DateTime.tryParse` 的常见子集）：
    /// `YYYY-MM-DD[(T| )HH:MM[:SS[.ffffff]]][Z|±HH[:MM]]`。带时区的换算成 UTC。
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        let b = s.as_bytes();
        if b.len() < 10 || b[4] != b'-' || b[7] != b'-' {
            return None;
        }
        let year: i32 = digits(&s[0..4])?;
        let month: u32 = digits(&s[5..7])?;
        let day: u32 = digits(&s[8..10])?;
        let mut t = Self {
            year,
            month,
            day,
            ..Self::FALLBACK
        };
        let mut rest = &s[10..];
        if let Some(r) = rest.strip_prefix(['T', 't', ' ']) {
            t.hour = digits(r.get(0..2)?)?;
            rest = &r[2..];
            if let Some(r) = rest.strip_prefix(':') {
                t.minute = digits(r.get(0..2)?)?;
                rest = &r[2..];
                if let Some(r) = rest.strip_prefix(':') {
                    t.second = digits(r.get(0..2)?)?;
                    rest = &r[2..];
                    if let Some(r) = rest.strip_prefix(['.', ',']) {
                        let n = r.bytes().take_while(u8::is_ascii_digit).count();
                        if n == 0 {
                            return None;
                        }
                        let frac = &r[..n.min(6)];
                        let v: u32 = digits(frac)?;
                        t.micros = v * 10_u32.pow(6 - u32::try_from(frac.len()).ok()?);
                        rest = &r[n..];
                    }
                }
            }
        }
        let offset_secs: Option<i64> = match rest {
            "" => None,
            "Z" | "z" => Some(0),
            _ => {
                let sign = match rest.as_bytes()[0] {
                    b'+' => 1,
                    b'-' => -1,
                    _ => return None,
                };
                let r = rest[1..].replace(':', "");
                if r.len() != 2 && r.len() != 4 {
                    return None;
                }
                let h: i64 = digits(&r[0..2])?;
                let m: i64 = if r.len() == 4 { digits(&r[2..4])? } else { 0 };
                Some(sign * (h * 3600 + m * 60))
            }
        };
        if !(1..=12).contains(&t.month)
            || t.day == 0
            || t.day > days_in_month(t.year, t.month)
            || t.hour > 23
            || t.minute > 59
            || t.second > 59
        {
            return None;
        }
        if let Some(off) = offset_secs {
            let days = days_from_civil(t.year, t.month, t.day);
            let secs = days * 86_400
                + i64::from(t.hour) * 3600
                + i64::from(t.minute) * 60
                + i64::from(t.second)
                - off;
            let mut u = Self::from_unix_micros(secs * 1_000_000 + i64::from(t.micros), 0);
            u.utc = true;
            return Some(u);
        }
        Some(t)
    }
}

/// 一组参数（设备 / 应用 / 编译信息），保持写入顺序（基线是 Dart 的有序 Map）。
pub type Params = Vec<(String, Value)>;

/// 设备、应用、编译三组信息（基线 `Catcher2` 的 `deviceParameters` /
/// `applicationParameters` / `customParameters`）。每条报告都带一份，日志页
/// 顶上的「相关信息」卡片也显示这一份。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AppInfo {
    pub device: Params,
    pub application: Params,
    pub custom: Params,
}

/// 宿主交进来的构建与平台信息。
#[derive(Debug, Clone, Copy)]
pub struct BuildInfo<'a> {
    /// 操作系统（`std::env::consts::OS`）。
    pub os: &'a str,
    /// CPU 架构（`std::env::consts::ARCH`）。
    pub arch: &'a str,
    /// 版本号（基线 `PackageInfo.version`）。
    pub version: &'a str,
    /// 构建时间，Unix 秒（基线 `BuildConfig.buildTime`，没注入时为 0）。
    pub build_time_secs: i64,
    /// 构建所在 commit（基线 `BuildConfig.commitHash`，没注入时为 `N/A`）。
    pub commit_hash: &'a str,
    /// 本地时区偏移，秒。构建时间按本地时间显示。
    pub utc_offset_secs: i64,
    /// libmpv 的 API 版本（`mpv_client_api_version()`），取不到为 `None`。
    pub mpv_api_version: Option<u32>,
}

impl AppInfo {
    /// 拼出三组信息。字段名与基线一致（编译信息三项照基线 `main.dart`）；
    /// 设备信息基线按平台取一长串（机型、系统版本…），Slint 宿主只有平台与架构。
    #[must_use]
    pub fn new(b: &BuildInfo<'_>) -> Self {
        let s = |v: &str| Value::String(v.to_owned());
        let mut custom = vec![
            (
                "Build Time".to_owned(),
                s(&LogTime::from_unix_micros(
                    b.build_time_secs.saturating_mul(1_000_000),
                    b.utc_offset_secs,
                )
                .to_short()),
            ),
            ("Commit Hash".to_owned(), s(b.commit_hash)),
        ];
        if let Some(v) = b.mpv_api_version {
            custom.push((
                "MPV Api Version".to_owned(),
                s(&format!("{}.{}", v >> 16, v & 0xFFFF)),
            ));
        }
        Self {
            device: vec![
                ("platform".to_owned(), s(b.os)),
                ("arch".to_owned(), s(b.arch)),
            ],
            application: vec![
                ("version".to_owned(), s(b.version)),
                ("appName".to_owned(), s(APP_NAME)),
            ],
            custom,
        }
    }

    /// 「相关信息」卡片的复制文本（基线 `Report(...).formatInfo()` 包进 ```）。
    #[must_use]
    pub fn copy_text(&self) -> String {
        format!("```\n{}```", format_info(self))
    }

    /// 「相关信息」卡片展开后的三段（基线 `_InfoCard._buildMapSection`）：
    /// 依次是设备、应用、编译信息（[`InfoGroup`]），空的一组整段不显示；每项是
    /// （键, 值的文本），值照基线 `toString()`，null 显示成 `null`、不跳过
    /// （与复制文本 [`Self::copy_text`] 跳过 null / 空串不同，基线就是这样）。
    #[must_use]
    pub fn sections(&self) -> Vec<(InfoGroup, Vec<(String, String)>)> {
        [
            (InfoGroup::Device, &self.device),
            (InfoGroup::Application, &self.application),
            (InfoGroup::Custom, &self.custom),
        ]
        .into_iter()
        .filter(|(_, params)| !params.is_empty())
        .map(|(group, params)| {
            let rows = params
                .iter()
                .map(|(k, v)| (k.clone(), value_text(v)))
                .collect();
            (group, rows)
        })
        .collect()
    }
}

/// 「相关信息」卡片的三段。标题文案由宿主给（基线「设备信息」「应用信息」
/// 「编译信息」）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InfoGroup {
    Device,
    Application,
    Custom,
}

/// 一条错误报告（基线 catcher_2 `Report`）。
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub error: String,
    pub stack_trace: Option<String>,
    pub date_time: LogTime,
    pub info: AppInfo,
}

impl Report {
    /// 新记一条。错误与栈超过 [`MAX_FIELD_BYTES`] 时截断。
    #[must_use]
    pub fn new(error: &str, stack_trace: Option<&str>, date_time: LogTime, info: AppInfo) -> Self {
        Self {
            error: clip(error),
            stack_trace: stack_trace.map(clip),
            date_time,
            info,
        }
    }

    /// 写进文件的一行（不带换行，基线 `jsonEncode(report.toJson(...))`）：
    /// 键序 `error`、`dateTime`、`stackTrace`（有才写）、三组参数（非空才写）。
    #[must_use]
    pub fn to_line(&self) -> String {
        // `serde_json::Map` 不保序（按键排序），外层与参数组都手拼。
        let mut out = String::from("{");
        push_field(&mut out, "error", &json_str(&self.error));
        push_field(&mut out, "dateTime", &json_str(&self.date_time.to_iso()));
        if let Some(st) = &self.stack_trace {
            push_field(&mut out, "stackTrace", &json_str(st));
        }
        for (key, params) in [
            ("deviceParameters", &self.info.device),
            ("applicationParameters", &self.info.application),
            ("customParameters", &self.info.custom),
        ] {
            if !params.is_empty() {
                push_field(&mut out, key, &params_json(params));
            }
        }
        out.push('}');
        out
    }

    /// 解析一行（基线 `Report.fromJson(jsonDecode(line))`）。
    ///
    /// # Errors
    /// 不是 JSON 对象、`dateTime` 不是字符串、参数组不是对象时返回错误说明。
    pub fn from_line(line: &str) -> Result<Self, String> {
        let raw: RawReport = serde_json::from_str(line).map_err(|e| e.to_string())?;
        let date_time = match raw.date_time {
            None => LogTime::FALLBACK,
            Some(Value::String(s)) => LogTime::parse(&s).unwrap_or(LogTime::FALLBACK),
            Some(other) => return Err(format!("dateTime 不是字符串：{other}")),
        };
        Ok(Self {
            error: raw
                .error
                .as_ref()
                .map_or_else(|| "null".to_owned(), value_text),
            stack_trace: raw.stack_trace.as_ref().map(value_text),
            date_time,
            info: AppInfo {
                device: raw.device.map(|p| p.0).unwrap_or_default(),
                application: raw.application.map(|p| p.0).unwrap_or_default(),
                custom: raw.custom.map(|p| p.0).unwrap_or_default(),
            },
        })
    }

    /// 解析失败的那一行变成的条目（基线 `'Parse log failed: $e\n\n\n$i'`，
    /// 时间取现在、不带参数）。
    #[must_use]
    pub fn parse_failed(error: &str, line: &str, now: LogTime) -> Self {
        Self {
            error: format!("Parse log failed: {error}\n\n\n{line}"),
            stack_trace: None,
            date_time: now,
            info: AppInfo::default(),
        }
    }

    /// 栈的各行（基线 `PrettyLogPrinter.formatStackString`；没有栈为 `None`）。
    /// 只去掉行尾空白与空行，Rust 的 backtrace 不做 Dart 那套帧折叠。
    #[must_use]
    pub fn stack_lines(&self) -> Option<Vec<String>> {
        self.stack_trace.as_ref().map(|st| {
            st.lines()
                .map(str::trim_end)
                .filter(|l| !l.trim().is_empty())
                .map(str::to_owned)
                .collect()
        })
    }

    /// 栈的各行，每行带「是不是本应用自己的帧」（日志页上加粗高亮那些行，基线
    /// 是含 `(package:<appName>` 的行，见 [`is_app_frame`]）。没有栈或栈全是空行
    /// 时为 `None`（基线这时不显示「堆栈跟踪」一节）。
    #[must_use]
    pub fn stack_rows(&self) -> Option<Vec<(String, bool)>> {
        let lines = self.stack_lines()?;
        if lines.is_empty() {
            return None;
        }
        Some(
            lines
                .into_iter()
                .map(|l| {
                    let own = is_app_frame(&l);
                    (l, own)
                })
                .collect(),
        )
    }

    /// 报告全文（基线 `Report.toString`）。
    #[must_use]
    pub fn to_text(&self) -> String {
        let stack = self
            .stack_lines()
            .map_or_else(|| "null".to_owned(), |l| l.join("\n"));
        format!(
            "{}------- TIME -------\n{}\n------- ERROR -------\n{}\n------- STACK TRACE -------\n{}\n",
            format_info(&self.info),
            self.date_time.to_display(),
            self.error,
            stack
        )
    }

    /// 单条「复制」的文本（基线 ``'```\n$report```'``）。
    #[must_use]
    pub fn copy_text(&self) -> String {
        format!("```\n{}```", self.to_text())
    }
}

/// 本应用自己的 crate（Rust backtrace 里的符号前缀）。宿主 crate 是
/// `kilikili_slint`，业务层是 `rust/crates/` 下的各个 crate。
const APP_CRATES: [&str; 10] = [
    "kilikili_slint::",
    "bili_api::",
    "bili_core::",
    "bili_danmaku::",
    "bili_domain::",
    "bili_grpc::",
    "bili_protocol::",
    "bili_store::",
    "cast_dlna::",
    "player_interp::",
];

/// 栈里的这一行是不是本应用自己的帧（基线 `i.contains('(package:${Constants.appName}')`）。
/// Rust 的 backtrace 一帧是「序号: 符号」加一行「at 文件:行:列」，这里只认符号行
/// 里的本应用 crate 路径（含 `<kilikili_slint::X as Trait>::f` 这种写法）。
#[must_use]
pub fn is_app_frame(line: &str) -> bool {
    APP_CRATES.iter().any(|c| {
        line.match_indices(c).any(|(i, _)| {
            // 前一个字符不能是标识符的一部分（`foo_bili_api::` 不算）。
            line[..i]
                .chars()
                .next_back()
                .is_none_or(|ch| !(ch.is_alphanumeric() || ch == '_'))
        })
    })
}

/// 「复制日志」的文本：各条全文空一行连起来，包进 ```（基线
/// ``'```\n${logsContent.join('\n\n')}```'``）。顺序同列表（新的在前）。
#[must_use]
pub fn copy_all_text(reports: &[Report]) -> String {
    let body: Vec<String> = reports.iter().map(Report::to_text).collect();
    format!("```\n{}```", body.join("\n\n"))
}

/// 解析整个文件：逐行解析、倒序（新的在前），坏行变成「Parse log failed」条目。
#[must_use]
pub fn parse_file(content: &str, now: LogTime) -> Vec<Report> {
    content
        .lines()
        .rev()
        .map(|line| Report::from_line(line).unwrap_or_else(|e| Report::parse_failed(&e, line, now)))
        .collect()
}

/// 业务层返回的错误里，哪些算「未处理」、要记进日志。
///
/// 基线只记 Catcher 兜到的未捕获异常：网络不通、服务端回错误码、未登录、
/// 主动取消这些都在页面上处理掉了，不进日志；进日志的是响应结构对不上、
/// 本地存储出错、做不到与基线等价这类本不该发生的情况（Dart 侧多半是解析时
/// 抛出的类型异常，没人接）。播放器错误在播放页上显示，同样不记。
#[must_use]
pub const fn should_log(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::Protocol | ErrorKind::Storage | ErrorKind::Unsupported
    )
}

/// 业务错误写进日志的错误文本：`<分类>: <详情>`，有业务码时接 ` (code <码>)`。
#[must_use]
pub fn domain_error_text(kind: ErrorKind, detail: &str, code: Option<i64>) -> String {
    match code {
        Some(c) => format!("{kind}: {detail} (code {c})"),
        None => format!("{kind}: {detail}"),
    }
}

/// 基线 `Report.formatInfo`：三段标题，值为 null 或空串的项不写。
fn format_info(info: &AppInfo) -> String {
    let mut s = String::new();
    for (title, params) in [
        ("DEVICE INFO", &info.device),
        ("APP INFO", &info.application),
        ("CUSTOM INFO", &info.custom),
    ] {
        let _ = writeln!(s, "------- {title} -------");
        for (k, v) in params {
            if v.is_null() {
                continue;
            }
            let text = value_text(v);
            if !text.is_empty() {
                let _ = writeln!(s, "{k}: {text}");
            }
        }
    }
    s
}

/// 日志文件。追加、读、清空都经同一把锁（基线 `JsonFileHandler._future` 串行化）。
#[derive(Debug)]
pub struct LogFile {
    path: PathBuf,
    lock: Mutex<()>,
}

impl LogFile {
    #[must_use]
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            lock: Mutex::new(()),
        }
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 追加一条。文件超过 [`MAX_BYTES`] 时先只留最新的 [`KEEP_BYTES`]。
    ///
    /// # Errors
    /// 目录建不出、文件写不进时返回 I/O 错误（宿主打一行到 stderr 即可）。
    pub fn append(&self, report: &Report) -> io::Result<()> {
        let _g = self
            .lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let line = report.to_line();
        let len = std::fs::metadata(&self.path).map_or(0, |m| m.len());
        if len.saturating_add(line.len() as u64 + 1) > MAX_BYTES {
            let content = std::fs::read(&self.path)?;
            let kept = keep_tail(&content, KEEP_BYTES.saturating_sub(line.len() + 1));
            let tmp = self.path.with_extension("json.tmp");
            std::fs::write(&tmp, kept)?;
            std::fs::rename(&tmp, &self.path)?;
        }
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        f.write_all(format!("{line}\n").as_bytes())?;
        f.flush()
    }

    /// 读出全部条目，新的在前。文件不存在当作空。
    ///
    /// # Errors
    /// 文件存在却读不出来时返回 I/O 错误。
    pub fn read(&self, now: LogTime) -> io::Result<Vec<Report>> {
        let _g = self
            .lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match std::fs::read(&self.path) {
            Ok(bytes) => Ok(parse_file(&String::from_utf8_lossy(&bytes), now)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }

    /// 清空（基线 `LoggerUtils.clearLogs`：截成 0 字节，文件留着）。
    ///
    /// # Errors
    /// 写不进时返回 I/O 错误，宿主据此不提示「已清空」。
    pub fn clear(&self) -> io::Result<()> {
        let _g = self
            .lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&self.path, [])
    }
}

/// 只留结尾若干整行，合计不超过 `budget` 字节。
fn keep_tail(content: &[u8], budget: usize) -> Vec<u8> {
    if content.len() <= budget {
        return content.to_vec();
    }
    let start = content.len() - budget;
    // 从 start 往后找第一个换行，之后才是完整的行。
    match content[start..].iter().position(|&b| b == b'\n') {
        Some(i) => content[start + i + 1..].to_vec(),
        None => Vec::new(),
    }
}

fn clip(s: &str) -> String {
    if s.len() <= MAX_FIELD_BYTES {
        return s.to_owned();
    }
    let mut end = MAX_FIELD_BYTES;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n…（已截断，原长 {} 字节）", &s[..end], s.len())
}

/// Dart 里 `value.toString()` 的近似：字符串原样，其余按 JSON 文本。
fn value_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn json_str(s: &str) -> String {
    Value::String(s.to_owned()).to_string()
}

fn push_field(out: &mut String, key: &str, value: &str) {
    if out.len() > 1 {
        out.push(',');
    }
    out.push_str(&json_str(key));
    out.push(':');
    out.push_str(value);
}

fn params_json(params: &Params) -> String {
    let mut out = String::from("{");
    for (k, v) in params {
        push_field(&mut out, k, &v.to_string());
    }
    out.push('}');
    out
}

#[derive(Deserialize)]
struct RawReport {
    error: Option<Value>,
    #[serde(rename = "dateTime")]
    date_time: Option<Value>,
    #[serde(rename = "stackTrace")]
    stack_trace: Option<Value>,
    #[serde(rename = "deviceParameters")]
    device: Option<Ordered>,
    #[serde(rename = "applicationParameters")]
    application: Option<Ordered>,
    #[serde(rename = "customParameters")]
    custom: Option<Ordered>,
}

/// 保序读一个 JSON 对象（`serde_json::Map` 默认按键排序）。
struct Ordered(Params);

impl<'de> Deserialize<'de> for Ordered {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Ordered;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("an object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Ordered, A::Error> {
                let mut out: Params = Vec::new();
                while let Some((k, v)) = map.next_entry::<String, Value>()? {
                    // 重复键取后一个（同 Dart `jsonDecode`），位置留在第一次出现处。
                    if let Some(slot) = out.iter_mut().find(|(ek, _)| *ek == k) {
                        slot.1 = v;
                    } else {
                        out.push((k, v));
                    }
                }
                Ok(Ordered(out))
            }
        }
        d.deserialize_map(V).map_err(de::Error::custom)
    }
}

fn digits<T: std::str::FromStr>(s: &str) -> Option<T> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn to_u32(v: i64) -> u32 {
    u32::try_from(v).unwrap_or(0)
}

fn is_leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        2 if is_leap(y) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Howard Hinnant 的 days_from_civil：公历日期 → 1970-01-01 起的天数。
fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = i64::from(y) - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(m);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// 天数 → 公历日期（days_from_civil 的逆）。
fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (i32::try_from(y).unwrap_or(1970), to_u32(m), to_u32(d))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use serde_json::json;

    fn t(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32, us: u32) -> LogTime {
        LogTime {
            year: y,
            month: mo,
            day: d,
            hour: h,
            minute: mi,
            second: s,
            micros: us,
            utc: false,
        }
    }

    fn info() -> AppInfo {
        AppInfo::new(&BuildInfo {
            os: "macos",
            arch: "aarch64",
            version: "0.1.0",
            build_time_secs: 1_764_900_000,
            commit_hash: "abc123",
            utc_offset_secs: 8 * 3600,
            mpv_api_version: Some((2 << 16) | 5),
        })
    }

    #[test]
    fn info_sections_skip_empty_groups_and_keep_null() {
        let s = info().sections();
        let groups: Vec<InfoGroup> = s.iter().map(|(g, _)| *g).collect();
        assert_eq!(
            groups,
            [InfoGroup::Device, InfoGroup::Application, InfoGroup::Custom]
        );
        assert_eq!(
            s[0].1,
            [
                ("platform".to_owned(), "macos".to_owned()),
                ("arch".to_owned(), "aarch64".to_owned())
            ]
        );
        assert_eq!(s[2].1[2], ("MPV Api Version".to_owned(), "2.5".to_owned()));

        let sparse = AppInfo {
            application: vec![("a".to_owned(), Value::Null), ("b".to_owned(), json!(3))],
            ..AppInfo::default()
        };
        let s = sparse.sections();
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].0, InfoGroup::Application);
        assert_eq!(
            s[0].1,
            [
                ("a".to_owned(), "null".to_owned()),
                ("b".to_owned(), "3".to_owned())
            ]
        );
        assert!(AppInfo::default().sections().is_empty());
    }

    #[test]
    fn app_frames_are_recognised() {
        assert!(is_app_frame(
            "   3: kilikili_slint::error_log::install::{{closure}}"
        ));
        assert!(is_app_frame("  12: bili_api::video::fetch"));
        assert!(is_app_frame(
            "   4: <bili_store::Foo as core::fmt::Debug>::fmt"
        ));
        assert!(!is_app_frame("   0: std::backtrace::Backtrace::create"));
        assert!(!is_app_frame("             at ./src/error_log.rs:42:21"));
        assert!(!is_app_frame("   5: foo_bili_api::x"));
    }

    #[test]
    fn stack_rows_mark_own_frames() {
        let r = Report::new(
            "boom",
            Some("   0: std::panicking::begin\n\n   1: kilikili_slint::run\n"),
            t(2026, 12, 5, 0, 0, 0, 0),
            AppInfo::default(),
        );
        assert_eq!(
            r.stack_rows(),
            Some(vec![
                ("   0: std::panicking::begin".to_owned(), false),
                ("   1: kilikili_slint::run".to_owned(), true),
            ])
        );
        let blank = Report::new(
            "x",
            Some(" \n\n"),
            t(2026, 1, 1, 0, 0, 0, 0),
            AppInfo::default(),
        );
        assert_eq!(blank.stack_rows(), None);
        let none = Report::new("x", None, t(2026, 1, 1, 0, 0, 0, 0), AppInfo::default());
        assert_eq!(none.stack_rows(), None);
    }

    #[test]
    fn time_formats_like_dart() {
        let x = t(2026, 12, 5, 9, 3, 7, 12_000);
        assert_eq!(x.to_iso(), "2026-12-05T09:03:07.012");
        assert_eq!(x.to_display(), "2026-12-05 09:03:07.012");
        assert_eq!(x.to_short(), "2026-12-05 09:03:07");
        assert_eq!(
            t(2026, 1, 1, 0, 0, 0, 12_345).to_iso(),
            "2026-01-01T00:00:00.012345"
        );
    }

    #[test]
    fn time_from_unix_applies_offset() {
        // 2025-12-05 02:00:00 UTC = 10:00 北京时间。
        let x = LogTime::from_unix_micros(1_764_900_000_000_000, 8 * 3600);
        assert_eq!(x.to_iso(), "2025-12-05T10:00:00.000");
        assert_eq!(LogTime::from_unix_micros(0, 0), LogTime::FALLBACK);
        assert_eq!(
            LogTime::from_unix_micros(-1, 0).to_iso(),
            "1969-12-31T23:59:59.999999"
        );
    }

    #[test]
    fn time_parses_iso_and_falls_back() {
        assert_eq!(
            LogTime::parse("2026-12-05T09:03:07.012345"),
            Some(t(2026, 12, 5, 9, 3, 7, 12_345))
        );
        assert_eq!(
            LogTime::parse("2026-12-05"),
            Some(t(2026, 12, 5, 0, 0, 0, 0))
        );
        assert_eq!(
            LogTime::parse("2026-12-05 09:03"),
            Some(t(2026, 12, 5, 9, 3, 0, 0))
        );
        let z = LogTime::parse("2026-12-05T09:03:07+08:00").unwrap();
        assert!(z.utc);
        assert_eq!(z.to_display(), "2026-12-05 01:03:07.000Z");
        assert_eq!(LogTime::parse("2026-02-30"), None);
        assert_eq!(LogTime::parse("garbage"), None);
        assert_eq!(LogTime::parse(""), None);
    }

    #[test]
    fn app_info_fields() {
        let i = info();
        assert_eq!(
            i.device,
            vec![
                ("platform".to_owned(), json!("macos")),
                ("arch".to_owned(), json!("aarch64"))
            ]
        );
        assert_eq!(i.application[0], ("version".to_owned(), json!("0.1.0")));
        assert_eq!(
            i.custom[0],
            ("Build Time".to_owned(), json!("2025-12-05 10:00:00"))
        );
        assert_eq!(i.custom[1], ("Commit Hash".to_owned(), json!("abc123")));
        assert_eq!(i.custom[2], ("MPV Api Version".to_owned(), json!("2.5")));
        assert_eq!(
            i.copy_text(),
            "```\n------- DEVICE INFO -------\nplatform: macos\narch: aarch64\n\
             ------- APP INFO -------\nversion: 0.1.0\nappName: KiliKili\n\
             ------- CUSTOM INFO -------\nBuild Time: 2025-12-05 10:00:00\n\
             Commit Hash: abc123\nMPV Api Version: 2.5\n```"
        );
    }

    #[test]
    fn line_round_trips_in_key_order() {
        let r = Report::new("boom", Some("a\nb"), t(2026, 12, 5, 9, 0, 0, 0), info());
        let line = r.to_line();
        assert!(line.starts_with(
            r#"{"error":"boom","dateTime":"2026-12-05T09:00:00.000","stackTrace":"a\nb","deviceParameters":{"platform":"macos","arch":"aarch64"}"#
        ));
        assert!(!line.contains('\n'));
        assert_eq!(Report::from_line(&line).unwrap(), r);
    }

    #[test]
    fn empty_groups_and_missing_stack_are_omitted() {
        let r = Report::new("e", None, LogTime::FALLBACK, AppInfo::default());
        assert_eq!(
            r.to_line(),
            r#"{"error":"e","dateTime":"1970-01-01T00:00:00.000"}"#
        );
    }

    #[test]
    fn from_line_tolerates_like_dart() {
        // 缺 error → "null"；缺 / 坏时间 → 1970；非字符串的值按 JSON 文本。
        let r = Report::from_line(r#"{"dateTime":"nope","stackTrace":null}"#).unwrap();
        assert_eq!(r.error, "null");
        assert_eq!(r.date_time, LogTime::FALLBACK);
        assert_eq!(r.stack_trace, None);
        let r = Report::from_line(r#"{"error":42}"#).unwrap();
        assert_eq!(r.error, "42");
        // 类型不对的直接算解析失败（Dart 的类型转换异常）。
        assert!(Report::from_line(r#"{"error":"x","dateTime":1}"#).is_err());
        assert!(Report::from_line(r#"{"error":"x","deviceParameters":[]}"#).is_err());
        assert!(Report::from_line("[1]").is_err());
        assert!(Report::from_line("").is_err());
    }

    #[test]
    fn parse_file_newest_first_with_failed_rows() {
        let a = Report::new("a", None, t(2026, 1, 1, 0, 0, 0, 0), AppInfo::default());
        let b = Report::new("b", None, t(2026, 1, 2, 0, 0, 0, 0), AppInfo::default());
        let now = t(2026, 12, 5, 0, 0, 0, 0);
        let content = format!("{}\nbad line\n{}\n", a.to_line(), b.to_line());
        let list = parse_file(&content, now);
        assert_eq!(list.len(), 3);
        assert_eq!(list[0], b);
        assert!(list[1].error.starts_with("Parse log failed: "));
        assert!(list[1].error.ends_with("\n\n\nbad line"));
        assert_eq!(list[1].date_time, now);
        assert_eq!(list[2], a);
        assert!(parse_file("", now).is_empty());
    }

    #[test]
    fn report_text_matches_catcher_to_string() {
        let mut i = info();
        i.custom.push(("Empty".to_owned(), json!("")));
        i.custom.push(("Null".to_owned(), Value::Null));
        let r = Report::new(
            "boom",
            Some("  f1  \n\n f2\n"),
            t(2026, 12, 5, 9, 0, 0, 0),
            i,
        );
        let text = r.to_text();
        assert!(text.ends_with(
            "------- TIME -------\n2026-12-05 09:00:00.000\n\
             ------- ERROR -------\nboom\n\
             ------- STACK TRACE -------\n  f1\n f2\n"
        ));
        assert!(!text.contains("Empty:"));
        assert!(!text.contains("Null:"));
        let none = Report::new("e", None, LogTime::FALLBACK, AppInfo::default());
        assert_eq!(
            none.to_text(),
            "------- DEVICE INFO -------\n------- APP INFO -------\n------- CUSTOM INFO -------\n\
             ------- TIME -------\n1970-01-01 00:00:00.000\n------- ERROR -------\ne\n\
             ------- STACK TRACE -------\nnull\n"
        );
        assert_eq!(none.copy_text(), format!("```\n{}```", none.to_text()));
        assert_eq!(
            copy_all_text(&[none.clone(), none.clone()]),
            format!("```\n{0}\n\n{0}```", none.to_text())
        );
        assert_eq!(copy_all_text(&[]), "```\n```");
    }

    #[test]
    fn long_fields_are_clipped() {
        let big = "错".repeat(MAX_FIELD_BYTES);
        let r = Report::new(&big, Some(&big), LogTime::FALLBACK, AppInfo::default());
        assert!(r.error.len() < MAX_FIELD_BYTES + 100);
        assert!(r.error.contains("已截断"));
        assert!(r.stack_trace.unwrap().contains("已截断"));
    }

    #[test]
    fn only_unexpected_domain_errors_are_logged() {
        assert!(should_log(ErrorKind::Protocol));
        assert!(should_log(ErrorKind::Storage));
        assert!(should_log(ErrorKind::Unsupported));
        for k in [
            ErrorKind::Network,
            ErrorKind::Remote,
            ErrorKind::Auth,
            ErrorKind::Player,
            ErrorKind::Cancelled,
        ] {
            assert!(!should_log(k), "{k:?}");
        }
        let text = domain_error_text(ErrorKind::Protocol, "x", Some(-1));
        assert!(text.ends_with(": x (code -1)"), "{text}");
    }

    #[test]
    fn keep_tail_keeps_whole_newest_lines() {
        assert_eq!(keep_tail(b"aa\nbb\ncc\n", 100), b"aa\nbb\ncc\n");
        assert_eq!(keep_tail(b"aa\nbb\ncc\n", 5), b"cc\n");
        assert_eq!(keep_tail(b"aa\nbb\ncc\n", 6), b"cc\n");
        assert_eq!(keep_tail(b"aa\nbb\ncc\n", 7), b"bb\ncc\n");
        assert!(keep_tail(b"aaaa", 2).is_empty());
    }

    #[test]
    fn file_append_read_clear_and_cap() {
        let dir = std::env::temp_dir().join(format!("kk-error-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = LogFile::new(dir.join(FILE_NAME));
        let now = LogTime::FALLBACK;
        assert!(file.read(now).unwrap().is_empty());
        let r1 = Report::new("one", None, t(2026, 1, 1, 0, 0, 0, 0), info());
        let r2 = Report::new("two", Some("s"), t(2026, 1, 2, 0, 0, 0, 0), info());
        file.append(&r1).unwrap();
        file.append(&r2).unwrap();
        assert_eq!(file.read(now).unwrap(), vec![r2.clone(), r1]);

        // 写满后只留最新的一段，且每行都完整可解析。
        let big = Report::new(
            &"x".repeat(60_000),
            None,
            LogTime::FALLBACK,
            AppInfo::default(),
        );
        for _ in 0..40 {
            file.append(&big).unwrap();
        }
        let len = std::fs::metadata(file.path()).unwrap().len();
        assert!(len <= MAX_BYTES, "{len}");
        let list = file.read(now).unwrap();
        assert!(
            list.iter()
                .all(|r| !r.error.starts_with("Parse log failed"))
        );
        assert!(!list.contains(&r2));

        file.clear().unwrap();
        assert!(file.read(now).unwrap().is_empty());
        assert!(file.path().exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
