//! 设置 / 登录信息的单项导入导出与「重置」（#613）。
//!
//! 对应 Flutter 关于页的三项：「导入 / 导出登录信息」「导入 / 导出设置」「重置
//! 所有设置」（`lib/pages/about/view.dart`），以及 WebDAV 备份恢复用的那份设置
//! JSON（`lib/pages/webdav/webdav.dart`）。剪贴板、文件选择、确认框是宿主的
//! 事；这里管 JSON 形状、校验与「改哪些数据」。
//!
//! 与基线的差异（都是更保守的方向）：
//!
//! - 设置导入要求 `setting`、`video` 两个箱**都在**才动手。基线单项导入
//!   （`importAllJsonSettings`）是先清空再 `putAll`，缺一个箱时清空之后才抛，
//!   设置就丢了；数据归档那条路径（`_importSettings`）已经先查两个箱，这里两条
//!   路径统一用后者。
//! - 设置备份里的 `setting.buvid`（App 端设备标识，基线存在设置箱里）归凭据
//!   存储（ADR-005）：导出时从凭据取、导入时写回凭据，不进设置表。

use bili_domain::settings::{HostPlatform, Settings};
use serde::Serialize;
use serde_json::{Map, Value};

use crate::credentials::Credentials;
use crate::import::{ImportError, import_flutter_device_buvid};
use crate::settings::{SettingsImportError, SettingsImportReport};

/// 设置箱里设备 buvid 的键（基线 `SettingBoxKey.buvid`）。
const DEVICE_BUVID_KEY: &str = "buvid";

/// 基线 `DeviceUtils.platformName`：桌面先判，移动端再按平板 / 手机分。
/// 用在 WebDAV 备份文件名与归档的 `meta.platform` 里——同一个 WebDAV 目录下
/// 桌面、平板、手机各存一份，互不覆盖。
#[must_use]
pub const fn platform_name(p: HostPlatform) -> &'static str {
    if !p.mobile {
        "desktop"
    } else if p.tablet {
        "pad"
    } else {
        "phone"
    }
}

/// 基线 `Utils.jsonEncoder`（四空格缩进）：导出到剪贴板 / 文件、WebDAV 备份
/// 都用它，用户打开文件看到的样子与 0.1.0 一致。
#[must_use]
pub fn pretty(v: &Value) -> String {
    let mut out = Vec::new();
    let fmt = serde_json::ser::PrettyFormatter::with_indent(b"    ");
    let mut ser = serde_json::Serializer::with_formatter(&mut out, fmt);
    // 往 Vec 里写 Value 不会失败；万一失败退回紧凑格式。
    if v.serialize(&mut ser).is_err() {
        return v.to_string();
    }
    String::from_utf8(out).unwrap_or_else(|_| v.to_string())
}

/// 本地导出文件名：`kilikili_<名字>_<yyyyMMddHHmmss>.<扩展名>`（基线
/// `exportToLocalFile` / `_exportAllDataToArchive`）。时间戳由宿主按本地时间
/// 格式化好传进来。
#[must_use]
pub fn local_file_name(stem: &str, stamp: &str, ext: &str) -> String {
    format!("kilikili_{stem}_{stamp}.{ext}")
}

/// 设置导出文件名里的「名字」：`setting_<平台>`。
#[must_use]
pub fn settings_file_stem(p: HostPlatform) -> String {
    format!("setting_{}", platform_name(p))
}

/// 登录信息导出文件名里的「名字」。
pub const ACCOUNT_FILE_STEM: &str = "account";
/// 数据归档文件名里的「名字」。
pub const ARCHIVE_FILE_STEM: &str = "data";

/// 设置导出（与基线 `GStorage.exportAllSettings` 同形）：设置表里存过的项，
/// 加上凭据里的设备 buvid（基线它就在设置箱里）。
#[must_use]
pub fn export_settings(settings: &Settings, creds: &Credentials) -> Value {
    let mut v = crate::settings::export(settings);
    if let (Some(buvid), Some(Value::Object(setting))) = (
        creds.anonymous.device_buvid.as_ref(),
        v.get_mut(bili_domain::settings::SettingBox::Setting.name()),
    ) {
        setting.insert(
            DEVICE_BUVID_KEY.to_owned(),
            Value::String(buvid.expose().clone()),
        );
    }
    v
}

/// 设置导入失败：设置与凭据都没改。
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum BackupImportError {
    #[error("设置数据格式不正确")]
    NotABackup,
    #[error(transparent)]
    DeviceBuvid(#[from] ImportError),
}

impl From<SettingsImportError> for BackupImportError {
    fn from(_: SettingsImportError) -> Self {
        Self::NotABackup
    }
}

/// 设置导入：两个箱都得是对象；先恢复默认再整份写入（本地缓存箱保留），
/// 认不出的键、类型不对的值跳过并列进报告。`setting.buvid` 写回 `creds`
/// （在设置生效之前校验，不合法时整次不动）。返回新设置，宿主落盘。
///
/// # Errors
/// 形状不对，或设备 buvid 不合法。
pub fn import_settings(
    current: &Settings,
    creds: &mut Credentials,
    backup: &Value,
) -> Result<(Settings, SettingsImportReport), BackupImportError> {
    let obj = backup.as_object().ok_or(BackupImportError::NotABackup)?;
    let setting_box = bili_domain::settings::SettingBox::Setting.name();
    let video_box = bili_domain::settings::SettingBox::Video.name();
    let (Some(Value::Object(setting)), Some(Value::Object(_))) =
        (obj.get(setting_box), obj.get(video_box))
    else {
        return Err(BackupImportError::NotABackup);
    };

    let mut next_creds = creds.clone();
    let mut backup = backup.clone();
    if let Some(buvid) = setting.get(DEVICE_BUVID_KEY) {
        let one = Value::Object(Map::from_iter([(
            DEVICE_BUVID_KEY.to_owned(),
            buvid.clone(),
        )]));
        import_flutter_device_buvid(&mut next_creds, &one.to_string())?;
        if let Some(Value::Object(s)) = backup.get_mut(setting_box) {
            s.remove(DEVICE_BUVID_KEY);
        }
    }
    let (next, report) = crate::settings::import(current, &backup)?;
    *creds = next_creds;
    Ok((next, report))
}

/// 登录信息导出（基线 `Accounts.account.toMap()` 经 `jsonEncode`）：
/// `{"<mid>": {"cookies": {名: 值}, "accessKey", "refresh", "buvid", "type": [槽位下标]}}`，
/// 能被 [`crate::import::import_flutter_accounts`] 与 Flutter 0.1.0 读回。
///
/// **输出里是明文凭据**，只该交给用户选的去处（剪贴板、文件、归档）。
#[must_use]
pub fn export_accounts(creds: &Credentials) -> Value {
    let opt = |v: Option<String>| v.map_or(Value::Null, Value::String);
    let mut out = Map::new();
    for a in &creds.accounts {
        let Some(mid) = a.mid() else { continue };
        let cookies: Map<String, Value> = a
            .cookies()
            .map(|(n, v)| (n.to_owned(), Value::String(v.to_owned())))
            .collect();
        let mut obj = Map::new();
        obj.insert("cookies".to_owned(), Value::Object(cookies));
        obj.insert(
            "accessKey".to_owned(),
            opt(a.access_key.as_ref().map(|v| v.expose().clone())),
        );
        obj.insert(
            "refresh".to_owned(),
            opt(a.refresh.as_ref().map(|v| v.expose().clone())),
        );
        obj.insert("buvid".to_owned(), opt(a.buvid.clone()));
        obj.insert(
            "type".to_owned(),
            Value::from(a.types.iter().map(|t| t.index()).collect::<Vec<_>>()),
        );
        out.insert(mid.to_string(), Value::Object(obj));
    }
    Value::Object(out)
}

/// 黑名单页导出文件名里的「名字」（基线就是驼峰的 `blackMids`）。
pub const BLACKLIST_FILE_STEM: &str = "blackMids";

/// 黑名单页「导入」（基线 `lib/pages/blacklist/view.dart`）：元素都得是整数
/// （基线 `Set<int>.from`），**并入**现有名单、保序去重——与数据归档里的整份
/// 替换不同。返回新加的个数。
///
/// # Errors
/// 不是数组或有非整数元素时，名单不变。
pub fn import_blacklist(current: &mut Vec<i64>, json: &Value) -> Result<usize, String> {
    let incoming = crate::archive::parse_blacklist(json)?;
    let before = current.len();
    for mid in incoming {
        if !current.contains(&mid) {
            current.push(mid);
        }
    }
    Ok(current.len() - before)
}

/// 关于页「重置所有设置」的两档。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResetScope {
    /// 「重置可导出的设置」：基线清 `setting`、`video` 两个箱。
    ExportableSettings,
    /// 「重置所有数据（含登录信息）」：基线 `GStorage.clear()`，清全部箱。
    AllData,
}

/// 一档重置要清哪些数据。[`reset`] 清掉 [`crate::archive::UserData`] 里借进来的
/// 那几项，其余的由宿主按标记清。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct ResetPlan {
    /// 设置表里会导出的项（`setting`、`video` 箱）。
    pub settings: bool,
    /// 设置表里本地缓存箱的项（如 `historyPause`）。
    pub settings_local: bool,
    /// 窗口几何。基线存在 `setting` 箱里，两档都会清；Slint 存在宿主存储里。
    pub window_geometry: bool,
    /// 全部登录账号与匿名身份（含设备 buvid）。
    pub credentials: bool,
    /// 本地黑名单（基线在本地缓存箱）。
    pub blacklist: bool,
    /// 搜索历史（基线 `historyWord` 箱）。
    pub search_history: bool,
    /// 记下的历史评论（基线 `reply` 箱）。
    pub replies: bool,
    /// 用户信息缓存（基线 `userInfo` 箱）。
    pub user_info: bool,
    /// 视频观看进度（基线 `watchProgress` 箱）。
    pub watch_progress: bool,
}

impl ResetScope {
    #[must_use]
    pub const fn plan(self) -> ResetPlan {
        let all = matches!(self, Self::AllData);
        ResetPlan {
            settings: true,
            settings_local: all,
            window_geometry: true,
            credentials: all,
            blacklist: all,
            search_history: all,
            replies: all,
            user_info: all,
            watch_progress: all,
        }
    }
}

/// 按档重置借进来的数据，返回整份计划（宿主照着清剩下的）。
pub fn reset(scope: ResetScope, data: &mut crate::archive::UserData<'_>) -> ResetPlan {
    let plan = scope.plan();
    if plan.settings_local {
        *data.settings = Settings::new(data.settings.platform());
    } else if plan.settings {
        data.settings.reset();
    }
    if plan.credentials {
        *data.credentials = Credentials::default();
    }
    if plan.blacklist {
        data.blacklist.clear();
    }
    if plan.search_history {
        data.search_history.clear();
    }
    plan
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use bili_domain::redact::Redacted;
    use serde_json::json;

    fn desktop() -> HostPlatform {
        HostPlatform {
            mobile: false,
            ios: false,
            android: false,
            tablet: true,
            debug: false,
        }
    }

    #[test]
    fn platform_names() {
        let mut p = desktop();
        assert_eq!(platform_name(p), "desktop");
        p.mobile = true;
        assert_eq!(platform_name(p), "pad");
        p.tablet = false;
        assert_eq!(platform_name(p), "phone");
        assert_eq!(
            local_file_name(&settings_file_stem(desktop()), "20261205010203", "json"),
            "kilikili_setting_desktop_20261205010203.json"
        );
    }

    #[test]
    fn pretty_uses_four_spaces() {
        assert_eq!(
            pretty(&json!({"a": [1]})),
            "{\n    \"a\": [\n        1\n    ]\n}"
        );
    }

    #[test]
    fn settings_round_trip_with_device_buvid() {
        let mut s = Settings::new(desktop());
        s.set("retryCount", 4_i64).unwrap();
        let mut creds = Credentials::default();
        creds.anonymous.device_buvid = Some(Redacted::new("XYDEV".to_owned()));
        let v = export_settings(&s, &creds);
        assert_eq!(
            v,
            json!({"setting": {"retryCount": 4, "buvid": "XYDEV"}, "video": {}})
        );

        let mut other = Credentials::default();
        let (back, report) = import_settings(&Settings::new(desktop()), &mut other, &v).unwrap();
        assert_eq!(back, s);
        assert!(report.skipped.is_empty());
        assert_eq!(
            other
                .anonymous
                .device_buvid
                .as_ref()
                .map(|b| b.expose().as_str()),
            Some("XYDEV")
        );
    }

    #[test]
    fn settings_import_needs_both_boxes() {
        let s = Settings::new(desktop());
        let mut creds = Credentials::default();
        for bad in [
            json!({"setting": {}}),
            json!({"video": {}}),
            json!({"setting": [], "video": {}}),
            json!([]),
        ] {
            assert_eq!(
                import_settings(&s, &mut creds, &bad),
                Err(BackupImportError::NotABackup)
            );
        }
        // 设备 buvid 不合法：设置也不动。
        assert!(matches!(
            import_settings(
                &s,
                &mut creds,
                &json!({"setting": {"buvid": "a b"}, "video": {}})
            ),
            Err(BackupImportError::DeviceBuvid(_))
        ));
        assert_eq!(creds, Credentials::default());
    }

    #[test]
    fn accounts_round_trip() {
        let mut creds = Credentials::default();
        crate::import::import_flutter_accounts(
            &mut creds,
            r#"{"5": {"cookies": {"DedeUserID": "5", "SESSDATA": "s"},
                "accessKey": "a", "refresh": null, "buvid": "XY", "type": [0, 2]}}"#,
        )
        .unwrap();
        let v = export_accounts(&creds);
        assert_eq!(
            v,
            json!({"5": {"cookies": {"DedeUserID": "5", "SESSDATA": "s"},
                "accessKey": "a", "refresh": null, "buvid": "XY", "type": [0, 2]}})
        );
        let mut again = Credentials::default();
        crate::import::import_flutter_accounts(&mut again, &v.to_string()).unwrap();
        assert_eq!(again, creds);
    }

    #[test]
    fn blacklist_import_merges() {
        let mut black = vec![3, 1];
        assert_eq!(import_blacklist(&mut black, &json!([1, 5, 5, 2])), Ok(2));
        assert_eq!(black, [3, 1, 5, 2]);
        assert!(import_blacklist(&mut black, &json!([1, "2"])).is_err());
        assert!(import_blacklist(&mut black, &json!({})).is_err());
        assert_eq!(black, [3, 1, 5, 2]);
    }

    #[test]
    fn reset_scopes() {
        let mut s = Settings::new(desktop());
        s.set("retryCount", 4_i64).unwrap();
        s.set("historyPause", true).unwrap();
        let mut creds = Credentials::default();
        creds.anonymous.device_buvid = Some(Redacted::new("XY".to_owned()));
        let mut black = vec![1];
        let mut search = vec!["a".to_owned()];
        let mut data = crate::archive::UserData {
            settings: &mut s,
            credentials: &mut creds,
            blacklist: &mut black,
            search_history: &mut search,
        };
        let plan = reset(ResetScope::ExportableSettings, &mut data);
        assert!(!plan.credentials && plan.window_geometry);
        assert_eq!(data.settings.int("retryCount"), 2);
        assert!(data.settings.bool("historyPause"));
        assert_eq!(*data.blacklist, [1]);
        assert!(data.credentials.anonymous.device_buvid.is_some());

        let plan = reset(ResetScope::AllData, &mut data);
        assert!(plan.credentials && plan.replies && plan.watch_progress);
        assert!(!data.settings.bool("historyPause"));
        assert!(data.blacklist.is_empty() && data.search_history.is_empty());
        assert_eq!(*data.credentials, Credentials::default());
    }
}
