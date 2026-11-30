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

use bili_domain::account::{Account, AccountType, SlotChange};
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

    /// 接口 `api`（Dart `Api.*` 原值）该用的账号；槽位指向未登录身份、或
    /// 是登录接口时为 `None`。
    pub fn account_for(&self, api: &str) -> Option<Account> {
        let data = self.lock();
        let mid = data.slots().for_request(api)?;
        data.accounts.iter().find(|a| a.mid() == Some(mid)).cloned()
    }

    /// 某个 mid 的账号。
    pub fn account(&self, mid: i64) -> Option<Account> {
        self.lock()
            .accounts
            .iter()
            .find(|a| a.mid() == Some(mid))
            .cloned()
    }

    /// 四个槽位当前各指向谁（日志用）。
    pub fn slots(&self) -> bili_domain::account::AccountSlots {
        self.lock().slots()
    }

    /// 主账号；未登录为 `None`。
    pub fn main_account(&self) -> Option<Account> {
        let data = self.lock();
        let mid = data.slots().get(AccountType::Main)?;
        data.accounts.iter().find(|a| a.mid() == Some(mid)).cloned()
    }

    /// 刚登录的账号并进存储并落盘，返回它的 mid 与槽位变化。cookie 推不出
    /// mid 时什么也不做、返回 `None`。
    ///
    /// 槽位：同 mid 的旧账号原本占的槽位照旧（`AccountSlots::upsert_login`）。
    /// 新账号怎么分配，基线是弹「账号模式」对话框让用户选；Slint 的账号管理
    /// 随 #409，在那之前**四个槽位都还是未登录时整组指向新账号**（等于对话框
    /// 「快速」模式里选它），已经分配过的不动，只在主账号未登录时补上主账号。
    /// #409 做了对话框后这里改成跟基线一样交给用户。
    pub fn login(&self, mut account: Account) -> Option<(i64, SlotChange)> {
        let mid = account.mid()?;
        let mut result = None;
        self.update_if(|c| {
            // 基线 `LoginAccount` 构造时补 `buvid3`（`BiliCookieJar.setBuvid3`，
            // 本地随机生成）；这里沿用 spi 发的匿名 buvid3——同一台设备，
            // 不另造一个。取不到时不补，与基线未补前一样能请求。
            if let Some(b3) = &c.anonymous.buvid3 {
                account.ensure_buvid3(|| b3.expose().clone());
            }
            let mut slots = c.slots();
            slots.upsert_login(&mut c.accounts, account)?;
            let all_anonymous = AccountType::ALL.iter().all(|t| slots.get(*t).is_none());
            let mut change = SlotChange::default();
            for t in AccountType::ALL {
                let assign = if all_anonymous {
                    true
                } else {
                    t == AccountType::Main && slots.get(t).is_none()
                };
                if assign {
                    let c2 = slots.set(&mut c.accounts, t, Some(mid));
                    change.main_logged_in |= c2.main_logged_in;
                }
            }
            result = Some((mid, change));
            Some(())
        });
        result
    }

    /// 删掉账号（主账号登录失效时，基线 `LoginUtils.onLoginMain` 的
    /// `Accounts.deleteAll`）。
    pub fn remove(&self, mid: i64) -> SlotChange {
        let mut change = SlotChange::default();
        self.update_if(|c| {
            let mut slots = c.slots();
            change = slots.remove(&mut c.accounts, &[mid]);
            Some(())
        });
        change
    }

    /// 改一处并整份落盘。落盘失败只打日志：内存里的值照样生效。
    pub fn update(&self, f: impl FnOnce(&mut Credentials)) {
        self.update_if(|c| {
            f(c);
            Some(())
        });
    }

    /// 同 [`Self::update`]，`f` 返回 `None` 时不落盘（什么也没改）。
    fn update_if(&self, f: impl FnOnce(&mut Credentials) -> Option<()>) {
        let snapshot = {
            let mut data = self.lock();
            if f(&mut data).is_none() {
                return;
            }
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::collections::BTreeSet;

    use bili_domain::account::{Account, AccountType};

    use super::CredentialStore;

    fn account(mid: &str) -> Account {
        Account::new(
            [
                ("DedeUserID".to_owned(), mid.to_owned()),
                ("SESSDATA".to_owned(), format!("s{mid}")),
            ],
            Some(format!("ak{mid}")),
            None,
            BTreeSet::new(),
            None,
        )
    }

    #[test]
    fn first_login_takes_every_slot_later_ones_only_fill_main() {
        let store = CredentialStore::in_memory();
        let (mid, change) = store.login(account("1")).unwrap();
        assert_eq!(mid, 1);
        assert!(change.main_logged_in);
        for t in AccountType::ALL {
            assert_eq!(store.slots().get(t), Some(1), "{t:?}");
        }
        // 已经分配过：第二个账号不抢任何槽位（主账号已登录）。
        let (_, change) = store.login(account("2")).unwrap();
        assert!(!change.main_logged_in);
        assert_eq!(store.slots().get(AccountType::Main), Some(1));
        assert_eq!(
            store.account_for("/x/player/wbi/playurl").unwrap().mid(),
            Some(1)
        );
        // 同一账号重新登录：槽位不变，凭据换新。
        let mut again = account("1");
        again.set_cookie("SESSDATA".to_owned(), "new".to_owned());
        store.login(again).unwrap();
        assert_eq!(store.slots().get(AccountType::Video), Some(1));
        assert_eq!(
            store.main_account().unwrap().cookie("SESSDATA"),
            Some("new")
        );
        // 删掉主账号：槽位回到未登录。
        let change = store.remove(1);
        assert!(change.main_logged_out);
        assert!(store.main_account().is_none());
        assert!(store.account_for("/x/web-interface/popular").is_none());
        // 登录接口一律匿名。
        store.login(account("2")).unwrap();
        assert!(
            store
                .account_for("https://passport.bilibili.com/x/passport-tv-login/qrcode/poll")
                .is_none()
        );
    }

    #[test]
    fn login_borrows_the_anonymous_buvid3() {
        let store = CredentialStore::in_memory();
        store.update(|c| {
            c.anonymous.buvid3 = Some(bili_domain::redact::Redacted::new("B3".to_owned()));
        });
        store.login(account("1")).unwrap();
        assert_eq!(store.main_account().unwrap().cookie("buvid3"), Some("B3"));
    }

    #[test]
    fn incomplete_login_is_ignored() {
        let store = CredentialStore::in_memory();
        let a = Account::new(
            [("SESSDATA".to_owned(), "x".to_owned())],
            None,
            None,
            BTreeSet::new(),
            None,
        );
        assert!(store.login(a).is_none());
        assert!(store.main_account().is_none());
    }
}
