//! 全部数据归档（#613）：导出成 zip、从 zip 导入。
//!
//! 照 Flutter `lib/utils/config_archive.dart`：归档里是 `meta.json` 加几份
//! 数据文件，格式与基线互认（0.1.0 导出的包能导进来，这里导出的包 0.1.0 也能
//! 导回去）。
//!
//! | 文件 | 内容 | 导入时 |
//! |---|---|---|
//! | `setting.json` | 设置导出形状（[`crate::backup::export_settings`]） | 两个箱都得在，先恢复默认再整份写入 |
//! | `account.json` | Flutter 账号导出形状 | 按 mid 合并（[`crate::import`]） |
//! | `blacklist.json` | 本地黑名单 mid 数组 | 整份替换 |
//! | `reply.json` | 历史评论（`bili_api::reply_grpc_store` 的导出形状） | 交给宿主并入 |
//! | `search.json` | 搜索历史字符串数组 | 整份替换 |
//! | `customFont.otf` | 自定义字体文件 | 设置里的 `appFont` 是路径时交给宿主写回 |
//!
//! 规则：
//!
//! - **元数据先行**：`meta.json` 缺失、`type` 不对、`formatVersion` 不是整数，
//!   或主版本比本端新，整包拒收，什么都不动。次版本更新、来自别的应用、来自
//!   更新的构建号时给出 [`ArchiveWarning`]，宿主问过用户再继续。
//! - **逐项生效**：各项独立校验、独立生效，某一项坏了记进
//!   [`ApplyOutcome::failures`]，不影响别的项——基线同样逐项 `try`、把错误拼
//!   进提示。每一项内部是「全部校验通过才生效」：坏一处这一项整个不动。
//! - **体积上限 64 MB**：压缩包本身与认得的各项解压后的合计都不得超过。基线
//!   是边导边累计、超了就抛（前面的项已经生效了）；这里在 [`open`] 时就按
//!   实际解压出来的字节数算完，超了整包拒收，不会只导一半。
//!
//! 刻意不做：基线的 `onWarning` 回调。确认对话框是宿主的事，这里把警告随
//! [`open`] 的结果交出去，宿主确认后再调 [`OpenedArchive::apply`]。

use std::collections::BTreeSet;
use std::io::{Cursor, Read, Write};

use bili_domain::settings::{SettingValue, Settings};
use serde_json::{Map, Value};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::credentials::Credentials;
use crate::import::{ImportReport, import_flutter_accounts};
use crate::settings::SettingsImportReport;

pub const META_FILE: &str = "meta.json";
pub const SETTING_FILE: &str = "setting.json";
pub const ACCOUNT_FILE: &str = "account.json";
pub const BLACKLIST_FILE: &str = "blacklist.json";
pub const REPLY_FILE: &str = "reply.json";
pub const SEARCH_FILE: &str = "search.json";
/// 基线 `FontUtils.kFontName`：应用支持目录下的自定义字体文件名。
pub const FONT_FILE: &str = "customFont.otf";

/// `meta.json` 的 `type`。
const ARCHIVE_TYPE: &str = "data_archive";
/// 归档格式版本：主版本变了不兼容，次版本变了只是可能有认不出的项。
pub const FORMAT_MAJOR: u32 = 0x0001;
pub const FORMAT_MINOR: u32 = 0x0000;
/// 压缩包本身、以及解压后合计的上限。
pub const MAX_TOTAL_BYTES: u64 = 64 * 1024 * 1024;

/// 设置里记自定义字体的键：值含 `/` 时是字体文件路径（自定义字体），否则是
/// 系统字体名。
const APP_FONT_KEY: &str = "appFont";

/// 本端的构建信息，写进 `meta.json`，导入时与包里的比对。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildInfo {
    /// 应用名（基线 `Constants.appName`，`KiliKili`）。
    pub app_name: String,
    pub version_code: i64,
    pub version_name: String,
    pub commit_hash: String,
    pub build_time: String,
    /// `desktop` / `pad` / `phone`，见 [`crate::backup::platform_name`]。
    pub platform: String,
}

/// 要导出的数据。各项的 JSON 形状由调用方按上表准备好。
#[derive(Debug, Clone, PartialEq)]
pub struct ArchiveData {
    /// 设置导出形状（`{"setting": {…}, "video": {…}}`）。
    pub settings: Value,
    /// Flutter 账号导出形状（[`crate::import::export_flutter_accounts`]）。
    pub accounts: Value,
    pub blacklist: Vec<i64>,
    /// 历史评论的导出 JSON；宿主没开评论记录或导不出来时为 `None`，整项不带
    /// （基线：导不出就不往包里塞半份）。
    pub reply: Option<String>,
    pub search: Vec<String>,
    /// 自定义字体文件的内容；没有自定义字体时为 `None`。
    pub font: Option<Vec<u8>>,
}

/// 整包被拒的原因。数据一处都没改。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ArchiveError {
    #[error("数据包过大")]
    TooLarge,
    #[error("不是有效的数据包（{0}）")]
    BadZip(String),
    #[error("不是有效的数据包（缺少 {META_FILE}）")]
    MissingMeta,
    #[error("不是有效的数据包")]
    BadMeta,
    #[error("不是有效的数据包（缺少合法的 formatVersion）")]
    BadFormatVersion,
    #[error("数据包格式过新（{major}.{minor}），请升级应用后再导入")]
    FormatTooNew { major: u32, minor: u32 },
    #[error("导出失败：{0}")]
    Write(String),
}

/// 需要用户确认才继续的情况。文案由宿主拼（AGENTS.md §2），这里只给判定和
/// 要填进去的值。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArchiveWarning {
    /// 同一主版本、更新的次版本：部分数据可能认不出。
    NewerFormat { major: u32, minor: u32 },
    /// 来自别的应用（`appName` 不同；缺失时为 `None`，基线显示 `null`）。
    OtherApp { app_name: Option<String> },
    /// 来自更新的构建号：部分数据可能还原不对。
    NewerBuild {
        version_name: Option<String>,
        version_code: i64,
    },
}

/// 某一项没导进去。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemFailure {
    /// 包里的文件名（基线提示里也是用文件名指认）。
    pub file: &'static str,
    pub reason: String,
}

/// 校验过元数据、解压完认得的各项，等宿主确认后生效。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenedArchive {
    pub warnings: Vec<ArchiveWarning>,
    /// 按基线的生效顺序：设置、账号、黑名单、评论、搜索、字体。
    entries: Vec<(&'static str, Vec<u8>)>,
}

/// 导入要改的数据：宿主把当前值借进来，[`OpenedArchive::apply`] 原地改。
#[derive(Debug)]
pub struct UserData<'a> {
    pub settings: &'a mut Settings,
    pub credentials: &'a mut Credentials,
    /// 本地黑名单，按加入顺序。
    pub blacklist: &'a mut Vec<i64>,
    pub search_history: &'a mut Vec<String>,
}

/// 要宿主自己写回的字体。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontRestore {
    /// 设置里的 `appFont`（字体文件路径，作字体族名用）。
    pub family: String,
    pub bytes: Vec<u8>,
}

/// 导入的结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApplyOutcome {
    pub failures: Vec<ItemFailure>,
    pub settings: Option<SettingsImportReport>,
    pub accounts: Option<ImportReport>,
    /// 历史评论的 JSON（已确认是数组），宿主用 `reply_grpc_store` 并入；宿主
    /// 没开评论记录时忽略（基线 `GStorage.reply == null` 时跳过）。
    pub reply: Option<String>,
    pub font: Option<FontRestore>,
}

impl ApplyOutcome {
    /// 基线的结尾提示：每项一行 `文件名：原因`，全部成功时为空串。
    #[must_use]
    pub fn failure_text(&self) -> String {
        self.failures
            .iter()
            .map(|f| format!("{}：{}\n", f.file, f.reason))
            .collect()
    }
}

/// `formatVersion`：高 16 位主版本、低 16 位次版本。
#[must_use]
pub const fn format_version(major: u32, minor: u32) -> u32 {
    (major << 16) | minor
}

fn split_format(v: i64) -> (u32, u32) {
    // 基线 `_version >>> 16` 与 `& 0xFFFF`；Dart int 是 64 位，主版本取到 48 位。
    let major = u32::try_from((v as u64) >> 16).unwrap_or(u32::MAX);
    let minor = u32::try_from(v & 0xFFFF).unwrap_or(0);
    (major, minor)
}

/// 导出成 zip。`export_time` 是 ISO 8601 时间（基线
/// `DateTime.now().toIso8601String()`），由宿主给。
///
/// # Errors
/// 只有 zip 编码本身失败（内存写入，实际不会发生）。
pub fn export(
    data: &ArchiveData,
    build: &BuildInfo,
    export_time: &str,
) -> Result<Vec<u8>, ArchiveError> {
    let mut files: Vec<&str> = vec![SETTING_FILE, ACCOUNT_FILE, BLACKLIST_FILE];
    if data.reply.is_some() {
        files.push(REPLY_FILE);
    }
    files.push(SEARCH_FILE);
    if data.font.is_some() {
        files.push(FONT_FILE);
    }
    let meta = serde_json::json!({
        "type": ARCHIVE_TYPE,
        "formatVersion": format_version(FORMAT_MAJOR, FORMAT_MINOR),
        "appName": build.app_name,
        "versionCode": build.version_code,
        "versionName": build.version_name,
        "commitHash": build.commit_hash,
        "buildTime": build.build_time,
        "platform": build.platform,
        "exportTime": export_time,
        "files": files,
    });

    // 与基线写入顺序一致：设置、账号、黑名单、评论、字体、搜索、meta。
    let mut entries: Vec<(&str, Vec<u8>)> = vec![
        (SETTING_FILE, data.settings.to_string().into_bytes()),
        (ACCOUNT_FILE, data.accounts.to_string().into_bytes()),
        (
            BLACKLIST_FILE,
            Value::from(data.blacklist.clone()).to_string().into_bytes(),
        ),
    ];
    if let Some(reply) = &data.reply {
        entries.push((REPLY_FILE, reply.clone().into_bytes()));
    }
    if let Some(font) = &data.font {
        entries.push((FONT_FILE, font.clone()));
    }
    entries.push((
        SEARCH_FILE,
        Value::from(data.search.clone()).to_string().into_bytes(),
    ));
    entries.push((META_FILE, meta.to_string().into_bytes()));

    let err = |e: &dyn std::fmt::Display| ArchiveError::Write(e.to_string());
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, bytes) in entries {
        zip.start_file(name, opts).map_err(|e| err(&e))?;
        zip.write_all(&bytes).map_err(|e| err(&e))?;
    }
    Ok(zip.finish().map_err(|e| err(&e))?.into_inner())
}

/// 打开一个数据包：校验元数据、解压认得的各项，并算出要用户确认的警告。
///
/// # Errors
/// 见 [`ArchiveError`]；出错时什么都没改。
pub fn open(bytes: &[u8], build: &BuildInfo) -> Result<OpenedArchive, ArchiveError> {
    if bytes.len() as u64 > MAX_TOTAL_BYTES {
        return Err(ArchiveError::TooLarge);
    }
    let mut zip =
        ZipArchive::new(Cursor::new(bytes)).map_err(|e| ArchiveError::BadZip(e.to_string()))?;

    let mut budget = MAX_TOTAL_BYTES;
    // meta 不计入合计（基线也只累计数据项），但单独也受上限约束。
    let mut meta_budget = MAX_TOTAL_BYTES;
    let meta =
        read_entry(&mut zip, META_FILE, &mut meta_budget)?.ok_or(ArchiveError::MissingMeta)?;
    let meta: Value = serde_json::from_slice(&meta).map_err(|_| ArchiveError::BadMeta)?;
    let meta = meta
        .as_object()
        .filter(|m| m.get("type").and_then(Value::as_str) == Some(ARCHIVE_TYPE))
        .ok_or(ArchiveError::BadMeta)?;
    // 基线只认 Dart int：JSON 里的小数（哪怕是 65536.0）也不算。
    let format = meta
        .get("formatVersion")
        .and_then(Value::as_i64)
        .ok_or(ArchiveError::BadFormatVersion)?;
    let (major, minor) = split_format(format);
    if major > FORMAT_MAJOR {
        return Err(ArchiveError::FormatTooNew { major, minor });
    }
    let warnings = warnings_of(meta, major, minor, build);

    let mut entries = Vec::new();
    for name in [
        SETTING_FILE,
        ACCOUNT_FILE,
        BLACKLIST_FILE,
        REPLY_FILE,
        SEARCH_FILE,
        FONT_FILE,
    ] {
        if let Some(data) = read_entry(&mut zip, name, &mut budget)? {
            entries.push((name, data));
        }
    }
    Ok(OpenedArchive { warnings, entries })
}

/// 解压一项，从 `budget` 里扣掉实际字节数；超了整包拒收。没有这一项为
/// `None`。按实际读出的字节算，不信头里写的大小（防伪造头的压缩炸弹）。
fn read_entry(
    zip: &mut ZipArchive<Cursor<&[u8]>>,
    name: &str,
    budget: &mut u64,
) -> Result<Option<Vec<u8>>, ArchiveError> {
    let file = match zip.by_name(name) {
        Ok(f) => f,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(e) => return Err(ArchiveError::BadZip(e.to_string())),
    };
    let limit = (*budget).min(MAX_TOTAL_BYTES);
    let mut out = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut out)
        .map_err(|e| ArchiveError::BadZip(e.to_string()))?;
    let n = out.len() as u64;
    if n > limit {
        return Err(ArchiveError::TooLarge);
    }
    *budget -= n.min(*budget);
    Ok(Some(out))
}

fn warnings_of(
    meta: &Map<String, Value>,
    major: u32,
    minor: u32,
    build: &BuildInfo,
) -> Vec<ArchiveWarning> {
    let mut out = Vec::new();
    if major == FORMAT_MAJOR && minor > FORMAT_MINOR {
        out.push(ArchiveWarning::NewerFormat { major, minor });
    }
    let app = meta.get("appName");
    if app.and_then(Value::as_str) != Some(build.app_name.as_str()) {
        out.push(ArchiveWarning::OtherApp {
            app_name: app.map(|v| match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            }),
        });
    }
    if let Some(code) = meta.get("versionCode").and_then(safe_to_int)
        && code > build.version_code
    {
        out.push(ArchiveWarning::NewerBuild {
            version_name: meta
                .get("versionName")
                .and_then(Value::as_str)
                .map(str::to_owned),
            version_code: code,
        });
    }
    out
}

/// 基线 `safeToInt`：整数照用、字符串按整数解析、小数截断。
fn safe_to_int(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| {
            let f = n.as_f64()?;
            // 截断（Dart `toInt`）；超出 i64 的大数当作认不出。
            #[allow(clippy::cast_possible_truncation)]
            (f.is_finite() && f.abs() < 9.2e18).then(|| f.trunc() as i64)
        }),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

impl OpenedArchive {
    /// 包里有哪些认得的项（按生效顺序）。
    pub fn files(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.entries.iter().map(|(n, _)| *n)
    }

    /// 逐项生效。见模块文档。
    #[must_use]
    pub fn apply(self, t: &mut UserData<'_>) -> ApplyOutcome {
        let mut out = ApplyOutcome::default();
        let mut font = None;
        for (name, data) in self.entries {
            if name == FONT_FILE {
                // 字体放最后：要看导入后的 `appFont`。
                font = Some(data);
                continue;
            }
            let result = (|| -> Result<(), String> {
                let json: Value = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
                match name {
                    SETTING_FILE => {
                        let (next, report) =
                            crate::backup::import_settings(t.settings, t.credentials, &json)
                                .map_err(|e| e.to_string())?;
                        *t.settings = next;
                        out.settings = Some(report);
                    }
                    ACCOUNT_FILE => {
                        out.accounts = Some(
                            import_flutter_accounts(t.credentials, &json.to_string())
                                .map_err(|e| e.to_string())?,
                        );
                    }
                    BLACKLIST_FILE => *t.blacklist = parse_blacklist(&json)?,
                    REPLY_FILE => {
                        if !json.is_array() {
                            return Err("评论数据格式不正确".to_owned());
                        }
                        out.reply = Some(String::from_utf8_lossy(&data).into_owned());
                    }
                    SEARCH_FILE => *t.search_history = parse_search(&json)?,
                    _ => {}
                }
                Ok(())
            })();
            if let Err(reason) = result {
                out.failures.push(ItemFailure { file: name, reason });
            }
        }
        if let Some(bytes) = font {
            match t.settings.get(APP_FONT_KEY) {
                Some(SettingValue::Str(family)) if family.contains('/') => {
                    out.font = Some(FontRestore { family, bytes });
                }
                _ => out.failures.push(ItemFailure {
                    file: FONT_FILE,
                    reason: "无法获取字体名".to_owned(),
                }),
            }
        }
        out
    }
}

/// 基线 `Set<int>.from(list)`：元素都得是整数，去重保序。
pub(crate) fn parse_blacklist(json: &Value) -> Result<Vec<i64>, String> {
    let list = json.as_array().ok_or("黑名单应是数组")?;
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(list.len());
    for v in list {
        let mid = v.as_i64().ok_or_else(|| format!("{v} 不是整数"))?;
        if seen.insert(mid) {
            out.push(mid);
        }
    }
    Ok(out)
}

/// 基线 `List<String>.from(list)`：元素都得是字符串，原样保留（含重复）。
fn parse_search(json: &Value) -> Result<Vec<String>, String> {
    json.as_array()
        .ok_or("搜索记录应是数组")?
        .iter()
        .map(|v| {
            v.as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("{v} 不是字符串"))
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use bili_domain::settings::HostPlatform;
    use serde_json::json;

    fn platform() -> HostPlatform {
        HostPlatform {
            mobile: false,
            ios: false,
            android: false,
            tablet: true,
            debug: false,
        }
    }

    fn build() -> BuildInfo {
        BuildInfo {
            app_name: "KiliKili".to_owned(),
            version_code: 10,
            version_name: "0.2.0".to_owned(),
            commit_hash: "abc".to_owned(),
            build_time: "0".to_owned(),
            platform: "desktop".to_owned(),
        }
    }

    fn account_json(mid: &str) -> Value {
        json!({mid: {"cookies": {"DedeUserID": mid, "SESSDATA": "s"},
            "accessKey": null, "refresh": null, "buvid": null, "type": [0]}})
    }

    fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in files {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    fn meta(extra: &Value) -> Vec<u8> {
        let mut m = json!({"type": "data_archive", "formatVersion": 65536,
            "appName": "KiliKili", "versionCode": 10, "versionName": "0.2.0"});
        for (k, v) in extra.as_object().unwrap() {
            m[k] = v.clone();
        }
        m.to_string().into_bytes()
    }

    #[test]
    fn round_trip() {
        let mut settings = Settings::new(platform());
        settings.set("retryCount", 3_i64).unwrap();
        settings.set("appFont", "/fonts/a.otf").unwrap();
        let data = ArchiveData {
            settings: crate::settings::export(&settings),
            accounts: account_json("7"),
            blacklist: vec![3, 1],
            reply: Some("[]".to_owned()),
            search: vec!["a".to_owned(), "b".to_owned()],
            font: Some(vec![1, 2, 3]),
        };
        let bytes = export(&data, &build(), "2026-12-05T00:00:00.000").unwrap();
        let opened = open(&bytes, &build()).unwrap();
        assert!(opened.warnings.is_empty());
        assert_eq!(
            opened.files().collect::<Vec<_>>(),
            [
                SETTING_FILE,
                ACCOUNT_FILE,
                BLACKLIST_FILE,
                REPLY_FILE,
                SEARCH_FILE,
                FONT_FILE
            ]
        );

        let mut s = Settings::new(platform());
        let mut creds = Credentials::default();
        let mut black = vec![9];
        let mut search = vec!["x".to_owned()];
        let out = opened.apply(&mut UserData {
            settings: &mut s,
            credentials: &mut creds,
            blacklist: &mut black,
            search_history: &mut search,
        });
        assert_eq!(out.failures, []);
        assert_eq!(out.failure_text(), "");
        assert_eq!(s.int("retryCount"), 3);
        assert_eq!(creds.accounts.len(), 1);
        assert_eq!(black, [3, 1]);
        assert_eq!(search, ["a", "b"]);
        assert_eq!(out.reply.as_deref(), Some("[]"));
        assert_eq!(
            out.font,
            Some(FontRestore {
                family: "/fonts/a.otf".to_owned(),
                bytes: vec![1, 2, 3]
            })
        );

        // meta 的 files 只列真有的项。
        let mut zip = ZipArchive::new(Cursor::new(bytes.as_slice())).unwrap();
        let mut text = String::new();
        zip.by_name(META_FILE)
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        let m: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(m["formatVersion"], 65536);
        assert_eq!(
            m["files"],
            json!([
                "setting.json",
                "account.json",
                "blacklist.json",
                "reply.json",
                "search.json",
                "customFont.otf"
            ])
        );
    }

    #[test]
    fn meta_is_checked_first() {
        let cases: [(Vec<u8>, ArchiveError); 5] = [
            (zip_of(&[(SETTING_FILE, b"{}")]), ArchiveError::MissingMeta),
            (zip_of(&[(META_FILE, b"{")]), ArchiveError::BadMeta),
            (
                zip_of(&[(META_FILE, &meta(&json!({"type": "x"})))]),
                ArchiveError::BadMeta,
            ),
            (
                zip_of(&[(META_FILE, &meta(&json!({"formatVersion": "65536"})))]),
                ArchiveError::BadFormatVersion,
            ),
            (
                zip_of(&[(META_FILE, &meta(&json!({"formatVersion": 0x0002_0003})))]),
                ArchiveError::FormatTooNew { major: 2, minor: 3 },
            ),
        ];
        for (bytes, want) in cases {
            assert_eq!(open(&bytes, &build()), Err(want));
        }
        assert!(matches!(
            open(b"not a zip", &build()),
            Err(ArchiveError::BadZip(_))
        ));
    }

    #[test]
    fn warnings() {
        let bytes = zip_of(&[(
            META_FILE,
            &meta(&json!({"formatVersion": 0x0001_0002, "appName": "PiliPlus",
                "versionCode": "11", "versionName": "9.9"})),
        )]);
        assert_eq!(
            open(&bytes, &build()).unwrap().warnings,
            [
                ArchiveWarning::NewerFormat { major: 1, minor: 2 },
                ArchiveWarning::OtherApp {
                    app_name: Some("PiliPlus".to_owned())
                },
                ArchiveWarning::NewerBuild {
                    version_name: Some("9.9".to_owned()),
                    version_code: 11
                },
            ]
        );
        let bytes = zip_of(&[(
            META_FILE,
            br#"{"type":"data_archive","formatVersion":65536}"#,
        )]);
        assert_eq!(
            open(&bytes, &build()).unwrap().warnings,
            [ArchiveWarning::OtherApp { app_name: None }]
        );
    }

    #[test]
    fn items_fail_independently() {
        let bytes = zip_of(&[
            (META_FILE, &meta(&json!({}))),
            (SETTING_FILE, br#"{"setting": {"retryCount": 4}}"#), // 缺 video 箱
            (ACCOUNT_FILE, account_json("5").to_string().as_bytes()),
            (BLACKLIST_FILE, b"[1, \"2\"]"),
            (REPLY_FILE, b"{}"),
            (SEARCH_FILE, br#"["q", "q"]"#),
            (FONT_FILE, b"font"),
        ]);
        let mut s = Settings::new(platform());
        s.set("retryCount", 1_i64).unwrap();
        let mut creds = Credentials::default();
        let mut black = vec![9];
        let mut search = Vec::new();
        let out = open(&bytes, &build()).unwrap().apply(&mut UserData {
            settings: &mut s,
            credentials: &mut creds,
            blacklist: &mut black,
            search_history: &mut search,
        });
        let failed: Vec<_> = out.failures.iter().map(|f| f.file).collect();
        assert_eq!(
            failed,
            [SETTING_FILE, BLACKLIST_FILE, REPLY_FILE, FONT_FILE]
        );
        assert_eq!(s.int("retryCount"), 1); // 设置没动
        assert_eq!(black, [9]); // 黑名单没动
        assert_eq!(creds.accounts.len(), 1);
        assert_eq!(search, ["q", "q"]);
        assert!(
            out.failure_text()
                .ends_with("customFont.otf：无法获取字体名\n")
        );
    }

    #[test]
    fn size_limit_counts_real_bytes() {
        // 解压后超过上限：整包拒收（deflate 把 64 MB 的零压得很小）。
        let big = vec![b' '; usize::try_from(MAX_TOTAL_BYTES).unwrap() + 1];
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        zip.start_file(META_FILE, opts).unwrap();
        zip.write_all(&meta(&json!({}))).unwrap();
        zip.start_file(SEARCH_FILE, opts).unwrap();
        zip.write_all(&big).unwrap();
        let bytes = zip.finish().unwrap().into_inner();
        assert!((bytes.len() as u64) < MAX_TOTAL_BYTES);
        assert_eq!(open(&bytes, &build()), Err(ArchiveError::TooLarge));
    }
}
