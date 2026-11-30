//! 凭据存储的宿主一侧（#407）：决定文件放哪、什么时候读写、打什么日志。
//!
//! 格式、校验、原子落盘、坏文件留底与从 Flutter 导入都在 `bili_store`
//! （ADR-005），两个宿主共用；这里不再有任何规则。
//!
//! 位置：`KK_CREDENTIALS` 指定的文件（调试用，免得碰到真实数据）；否则是应用
//! 数据目录下 `KiliKili/credentials.json`（与 `store.rs` 的设置文件同目录、
//! 分开存：设置可以随手删，凭据不行）。取不到目录（移动端，随移动端适配再定）
//! 时只存在内存里，行为与 #407 之前一样：每次启动重新取。
//!
//! 从 Flutter 导入：启动时设 `KK_IMPORT_ACCOUNTS=<account.json>`（Flutter
//! 「导出数据」zip 里的那一份），可再加 `KK_IMPORT_SETTINGS=<setting.json>`
//! 一并带上设备 buvid。导入前自动备份，失败不改动任何东西。界面入口随账号
//! 管理页（#409）。

use std::path::PathBuf;
use std::sync::Mutex;

use bili_store::credentials::fingerprint;
use bili_store::{AnonymousIds, CredentialFile, Credentials, LoadOutcome};

pub struct CredentialStore {
    file: Option<CredentialFile>,
    data: Mutex<Credentials>,
}

impl CredentialStore {
    /// 打开默认位置的凭据文件，并执行环境变量要求的导入。
    pub fn open() -> Self {
        let path = std::env::var_os("KK_CREDENTIALS")
            .map(PathBuf::from)
            .or_else(|| {
                crate::store::data_dir().map(|d| d.join("KiliKili").join("credentials.json"))
            });
        let Some(path) = path else {
            eprintln!("凭据：没有应用数据目录，本次只存在内存里");
            return Self::in_memory();
        };
        let (file, creds, outcome) = CredentialFile::open(path);
        match &outcome {
            LoadOutcome::Missing | LoadOutcome::Loaded => {}
            LoadOutcome::SetAside { aside, reason } => eprintln!(
                "凭据文件读不出来（{reason}），已改名为 {} 留底，从空开始",
                aside.display()
            ),
            LoadOutcome::Unreadable { reason } => {
                eprintln!("凭据文件读不了（{reason}），本次运行不写盘");
            }
        }
        eprintln!(
            "凭据：{}（{}，账号 {} 个）",
            file.path().display(),
            match outcome {
                LoadOutcome::Missing => "新建",
                LoadOutcome::Loaded => "已读取",
                _ => "从空开始",
            },
            creds.accounts.len()
        );
        let store = Self {
            file: Some(file),
            data: Mutex::new(creds),
        };
        store.import_from_env();
        store
    }

    fn in_memory() -> Self {
        Self {
            file: None,
            data: Mutex::new(Credentials::default()),
        }
    }

    pub fn anonymous(&self) -> AnonymousIds {
        self.lock().anonymous.clone()
    }

    /// 改一处并整份落盘。落盘失败只打日志：内存里的值照样生效。
    pub fn update(&self, f: impl FnOnce(&mut Credentials)) {
        let snapshot = {
            let mut data = self.lock();
            f(&mut data);
            data.clone()
        };
        if let Some(file) = &self.file
            && let Err(e) = file.save(&snapshot)
        {
            eprintln!("凭据写入失败（{}）：{e}", file.path().display());
        }
    }

    fn import_from_env(&self) {
        let Some(accounts) = std::env::var_os("KK_IMPORT_ACCOUNTS") else {
            return;
        };
        let read = |p: &std::ffi::OsStr| {
            std::fs::read_to_string(p)
                .map_err(|e| eprintln!("导入：读不了 {}：{e}", PathBuf::from(p).display()))
                .ok()
        };
        let Some(accounts) = read(&accounts) else {
            return;
        };
        let settings = match std::env::var_os("KK_IMPORT_SETTINGS") {
            Some(p) => match read(&p) {
                Some(s) => Some(s),
                None => return,
            },
            None => None,
        };
        let Some(file) = &self.file else {
            eprintln!("导入：没有凭据文件位置，跳过");
            return;
        };
        let mut data = self.lock();
        match file.import_flutter(&data, &accounts, settings.as_deref()) {
            Ok((next, report, backup)) => {
                *data = next;
                eprintln!(
                    "导入：新增 {:?}、替换 {:?}，设备 buvid {}；备份 {}",
                    report.added,
                    report.replaced,
                    if report.device_buvid_imported {
                        "已导入"
                    } else {
                        "未变"
                    },
                    backup.map_or_else(
                        || "无（原来没有文件）".to_owned(),
                        |b| b.display().to_string()
                    )
                );
                eprintln!("导入后槽位：{:?}", data.slots());
            }
            Err(e) => eprintln!("导入失败，未做任何改动：{e}"),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Credentials> {
        self.data.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// 日志里用的短指纹：只看前后两次是不是同一个值，不打出原值。
pub fn fp(value: Option<&str>) -> String {
    value.map_or_else(|| "无".to_owned(), fingerprint)
}
