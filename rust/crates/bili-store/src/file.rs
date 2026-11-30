//! 凭据文件的读写（ADR-005 决策二、三）。
//!
//! - **整份原子落盘**：写同目录临时文件 → `sync_all` → 改名覆盖。断电只会
//!   留下旧文件或新文件，不会有半个。Unix 上文件权限 0600（只有本用户可读）。
//! - **读坏不阻塞启动**：JSON 坏了、版本太新、账号不合法，都把原文件改名为
//!   `<文件名>.broken-<Unix 秒>` 留底，从空开始；留底文件不会被覆盖。
//! - **读不了就不写**：文件存在却读不出来（权限、I/O 错误）时，本次运行只在
//!   内存里用，[`CredentialFile::save`] 什么也不做——否则一次写入就会把读不到
//!   但可能完好的凭据盖掉。
//! - **导入前备份**：[`CredentialFile::import_flutter`] 先把现有文件复制成
//!   `<文件名>.bak-<Unix 秒>`，再在副本上导入、落盘，成功后才交回新值。
//!   落盘失败时内存与磁盘都还是旧的；导入内容本身不对时，用备份文件替换回去
//!   即可回滚（ADR-005「回滚」）。

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::credentials::{self, Credentials};
use crate::import::{self, ImportError, ImportReport};

/// 读的结果。宿主据此打一行日志即可，不需要分支处理。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadOutcome {
    /// 文件不存在，从空开始（第一次运行）。
    Missing,
    Loaded,
    /// 文件坏了，已改名留底，从空开始。
    SetAside {
        aside: PathBuf,
        reason: String,
    },
    /// 文件存在但读不出来；本次运行不写盘。
    Unreadable {
        reason: String,
    },
}

/// 一个凭据文件的位置与是否可写。
#[derive(Debug, Clone)]
pub struct CredentialFile {
    path: PathBuf,
    writable: bool,
}

/// 导入失败的原因。
#[derive(Debug, thiserror::Error)]
pub enum ImportFileError {
    #[error(transparent)]
    Content(#[from] ImportError),
    #[error("备份现有凭据失败：{0}")]
    Backup(std::io::Error),
    #[error("写入凭据失败：{0}")]
    Save(std::io::Error),
    #[error("凭据文件本次运行不可写（启动时读不出来）")]
    ReadOnly,
}

impl CredentialFile {
    /// 打开并读取 `path`。见模块文档的各种情形。
    #[must_use]
    pub fn open(path: PathBuf) -> (Self, Credentials, LoadOutcome) {
        let (creds, outcome) = match std::fs::read_to_string(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                (Credentials::default(), LoadOutcome::Missing)
            }
            Err(e) => (
                Credentials::default(),
                LoadOutcome::Unreadable {
                    reason: e.to_string(),
                },
            ),
            Ok(text) => match credentials::from_json(&text) {
                Ok(creds) => (creds, LoadOutcome::Loaded),
                Err(e) => {
                    let aside = stamped(&path, "broken");
                    match std::fs::rename(&path, &aside) {
                        Ok(()) => (
                            Credentials::default(),
                            LoadOutcome::SetAside {
                                aside,
                                reason: e.to_string(),
                            },
                        ),
                        // 改不了名就不能放心覆盖它，按读不了处理。
                        Err(re) => (
                            Credentials::default(),
                            LoadOutcome::Unreadable {
                                reason: format!("{e}；留底失败：{re}"),
                            },
                        ),
                    }
                }
            },
        };
        let writable = !matches!(outcome, LoadOutcome::Unreadable { .. });
        (Self { path, writable }, creds, outcome)
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    #[must_use]
    pub const fn writable(&self) -> bool {
        self.writable
    }

    /// 整份原子落盘。不可写时什么也不做、返回 `Ok`。
    pub fn save(&self, creds: &Credentials) -> std::io::Result<()> {
        if !self.writable {
            return Ok(());
        }
        write_atomic(&self.path, credentials::to_json(creds).as_bytes())
    }

    /// 从 Flutter 导出的 `account.json`（和可选的 `setting.json`）导入：
    /// 备份 → 在副本上导入 → 落盘 → 交回新值。任何一步失败，`current` 与
    /// 磁盘都不变。返回导入后的凭据、报告，以及备份文件（原来没有文件时为
    /// `None`）。
    pub fn import_flutter(
        &self,
        current: &Credentials,
        accounts_json: &str,
        settings_json: Option<&str>,
    ) -> Result<(Credentials, ImportReport, Option<PathBuf>), ImportFileError> {
        if !self.writable {
            return Err(ImportFileError::ReadOnly);
        }
        let mut next = current.clone();
        let mut report = import::import_flutter_accounts(&mut next, accounts_json)?;
        if let Some(settings) = settings_json {
            report.device_buvid_imported =
                import::import_flutter_device_buvid(&mut next, settings)?;
        }
        let backup = self.backup().map_err(ImportFileError::Backup)?;
        self.save(&next).map_err(ImportFileError::Save)?;
        Ok((next, report, backup))
    }

    /// 把现有文件复制成带时间戳的备份；没有文件时返回 `None`。
    pub fn backup(&self) -> std::io::Result<Option<PathBuf>> {
        if !self.path.exists() {
            return Ok(None);
        }
        let to = stamped(&self.path, "bak");
        std::fs::copy(&self.path, &to)?;
        Ok(Some(to))
    }
}

/// `<文件名>.<tag>-<Unix 秒>`；同一秒内已有就再加序号，留底文件互不覆盖。
fn stamped(path: &Path, tag: &str) -> PathBuf {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let name = path.file_name().map_or_else(
        || "credentials".into(),
        |n| n.to_string_lossy().into_owned(),
    );
    let mut candidate = path.with_file_name(format!("{name}.{tag}-{secs}"));
    let mut n = 1;
    while candidate.exists() {
        candidate = path.with_file_name(format!("{name}.{tag}-{secs}-{n}"));
        n += 1;
    }
    candidate
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let name = path.file_name().map_or_else(
        || "credentials".into(),
        |n| n.to_string_lossy().into_owned(),
    );
    let tmp = path.with_file_name(format!("{name}.tmp"));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use bili_domain::redact::Redacted;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "kk-bili-store-{}-{name}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn siblings(dir: &Path, prefix: &str) -> Vec<PathBuf> {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with(prefix))
            .collect()
    }

    #[test]
    fn missing_file_starts_empty_and_saves() {
        let dir = TempDir::new("missing");
        let path = dir.0.join("sub").join("credentials.json");
        let (file, creds, outcome) = CredentialFile::open(path.clone());
        assert_eq!(outcome, LoadOutcome::Missing);
        assert_eq!(creds, Credentials::default());
        let mut creds = creds;
        creds.anonymous.device_buvid = Some(Redacted::new("XYDEV".to_owned()));
        file.save(&creds).unwrap();
        let (_, back, outcome) = CredentialFile::open(path.clone());
        assert_eq!(outcome, LoadOutcome::Loaded);
        assert_eq!(back, creds);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        assert!(siblings(&dir.0.join("sub"), "credentials.json.tmp").is_empty());
    }

    #[test]
    fn broken_file_is_set_aside_and_never_overwritten() {
        let dir = TempDir::new("broken");
        let path = dir.0.join("credentials.json");
        for round in 0..2 {
            std::fs::write(&path, format!("{{broken {round}")).unwrap();
            let (file, creds, outcome) = CredentialFile::open(path.clone());
            assert!(file.writable());
            assert_eq!(creds, Credentials::default());
            let LoadOutcome::SetAside { aside, .. } = outcome else {
                panic!("应留底：{outcome:?}");
            };
            assert_eq!(
                std::fs::read_to_string(aside).unwrap(),
                format!("{{broken {round}")
            );
            assert!(!path.exists());
        }
        assert_eq!(siblings(&dir.0, "credentials.json.broken-").len(), 2);
    }

    #[test]
    fn too_new_file_is_set_aside_too() {
        let dir = TempDir::new("new");
        let path = dir.0.join("credentials.json");
        std::fs::write(&path, r#"{"schema_version": 99}"#).unwrap();
        let (_, _, outcome) = CredentialFile::open(path);
        assert!(matches!(outcome, LoadOutcome::SetAside { .. }));
    }

    #[test]
    fn import_backs_up_and_failure_changes_nothing() {
        let dir = TempDir::new("import");
        let path = dir.0.join("credentials.json");
        let (file, mut creds, _) = CredentialFile::open(path.clone());
        creds.anonymous.device_buvid = Some(Redacted::new("XYOLD".to_owned()));
        file.save(&creds).unwrap();
        let before = std::fs::read_to_string(&path).unwrap();

        let err = file
            .import_flutter(&creds, r#"{"1": 2}"#, None)
            .unwrap_err();
        assert!(matches!(err, ImportFileError::Content(_)));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        assert!(siblings(&dir.0, "credentials.json.bak-").is_empty());

        let accounts = r#"{"7": {"cookies": {"DedeUserID": "7"}, "type": [0]}}"#;
        let (next, report, backup) = file
            .import_flutter(&creds, accounts, Some(r#"{"buvid": "XYNEW"}"#))
            .unwrap();
        assert_eq!(report.added, [7]);
        assert!(report.device_buvid_imported);
        assert_eq!(std::fs::read_to_string(backup.unwrap()).unwrap(), before);
        let (_, reread, _) = CredentialFile::open(path);
        assert_eq!(reread, next);
    }
}
