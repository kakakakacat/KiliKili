//! 凭据存储的宿主一侧（#407）：决定文件放哪、什么时候读写、打什么日志。
//!
//! 格式、校验、原子落盘、坏文件留底与账号导入都在 `bili_store`
//! （ADR-005）；这里不再有任何规则。
//!
//! 位置：`KK_CREDENTIALS` 指定的文件（调试用，免得碰到真实数据）；否则是应用
//! 数据目录下 `KiliKili/credentials.json`（与 `store.rs` 的设置文件同目录、
//! 分开存：设置可以随手删，凭据不行）。取不到目录时只存在内存里，
//! 行为与 #407 之前一样：每次启动重新取。
//!
//! 导入账号：启动时设 `KK_IMPORT_ACCOUNTS=<account.json>`（关于页
//! 「导出数据」zip 里的那一份），可再加 `KK_IMPORT_SETTINGS=<setting.json>`
//! 一并带上设备 buvid。导入前自动备份，失败不改动任何东西。界面入口在关于页的
//! 「导入/导出登录信息」与「导入/导出所有数据」（#627，`settings/about.rs`）。

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use bili_domain::account::{Account, AccountType, SlotChange};
use bili_store::credentials::fingerprint;
use bili_store::{AnonymousIds, CredentialFile, Credentials, LoadOutcome};

pub struct CredentialStore {
    file: Option<CredentialFile>,
    data: Mutex<Credentials>,
    /// 「仅本次」无痕模式（#421）：「记录观看」槽位在本次运行里当作未登录，
    /// 不落盘。基线只改内存里的 `Accounts.accountMode`，重启后回到存下的分配。
    incognito_once: AtomicBool,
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
            incognito_once: AtomicBool::new(false),
        };
        store.import_from_env();
        store
    }

    pub(crate) fn in_memory() -> Self {
        Self {
            file: None,
            data: Mutex::new(Credentials::default()),
            incognito_once: AtomicBool::new(false),
        }
    }

    pub fn anonymous(&self) -> AnonymousIds {
        self.lock().anonymous.clone()
    }

    /// 整份凭据的副本（关于页导出登录信息、导入 / 重置前取当前值，#627）。
    /// **里面是明文凭据**，只交给用户选的去处。
    pub fn snapshot(&self) -> Credentials {
        self.lock().clone()
    }

    /// 接口 `api`（基线 `Api.*` 原值）该用的账号；槽位指向未登录身份、或
    /// 是登录接口时为 `None`。
    pub fn account_for(&self, api: &str) -> Option<Account> {
        let data = self.lock();
        let mid = self.effective_slots(&data).for_request(api)?;
        data.accounts.iter().find(|a| a.mid() == Some(mid)).cloned()
    }

    /// 存下的槽位，叠上「仅本次」无痕。
    fn effective_slots(&self, data: &Credentials) -> bili_domain::account::AccountSlots {
        let slots = data.slots();
        if self.incognito_once.load(Ordering::Relaxed) {
            slots.with_anonymous(AccountType::Heartbeat)
        } else {
            slots
        }
    }

    /// 读观看记录用的账号（基线 `Accounts.history`：「记录观看」未登录时回退
    /// 到主账号，无痕模式下也是主账号）。
    pub fn history_account(&self) -> Option<Account> {
        let data = self.lock();
        let mid = self.effective_slots(&data).history()?;
        data.accounts.iter().find(|a| a.mid() == Some(mid)).cloned()
    }

    /// 无痕模式是否开着（基线 `MineController.anonymity`）。
    pub fn incognito(&self) -> bool {
        let data = self.lock();
        self.effective_slots(&data)
            .incognito(!data.accounts.is_empty())
    }

    /// 进入无痕模式：`permanent` 时把「记录观看」槽位改成未登录并落盘（基线
    /// `Accounts.set(heartbeat, AnonymousAccount())`），否则只在本次运行里生效。
    pub fn enter_incognito(&self, permanent: bool) {
        if permanent {
            self.incognito_once.store(false, Ordering::Relaxed);
            self.update(|c| {
                let mut slots = c.slots();
                slots.set(&mut c.accounts, AccountType::Heartbeat, None);
            });
        } else {
            self.incognito_once.store(true, Ordering::Relaxed);
        }
    }

    /// 退出无痕模式：「记录观看」槽位指回主账号并落盘（基线
    /// `Accounts.set(heartbeat, Accounts.main)`）。
    pub fn leave_incognito(&self) {
        self.incognito_once.store(false, Ordering::Relaxed);
        self.update(|c| {
            let mut slots = c.slots();
            let main = slots.get(AccountType::Main);
            slots.set(&mut c.accounts, AccountType::Heartbeat, main);
        });
    }

    /// 有没有存下任何账号（基线 `Accounts.account.isNotEmpty`）。
    pub fn has_accounts(&self) -> bool {
        !self.lock().accounts.is_empty()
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
    /// 页（#409）做了之后仍保留 #408 的做法（待所有者确认）：**四个槽位都还是
    /// 未登录时整组指向新账号**（等于对话框「快速」模式里选它），已经分配过的
    /// 不动，只在主账号未登录时补上主账号；之后可在账号管理页改。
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
        self.remove_all(&[mid])
    }

    /// 删掉若干账号并落盘：指向它们的槽位回到未登录（基线 `Accounts.deleteAll`，
    /// 账号管理的登出，#409）。
    pub fn remove_all(&self, mids: &[i64]) -> SlotChange {
        let mut change = SlotChange::default();
        self.update_if(|c| {
            let mut slots = c.slots();
            change = slots.remove(&mut c.accounts, mids);
            Some(())
        });
        change
    }

    /// 给已存账号 `mid` 写入或覆盖一个 cookie 并落盘；账号不在或值没变时不动。
    ///
    /// 目前只有直播观看心跳用：服务端下发的 `LIVE_BUVID` 记回账号（#1005），
    /// 相当于浏览器 cookie jar 记下 `Set-Cookie`。
    pub fn set_account_cookie(&self, mid: i64, name: &str, value: &str) {
        self.update_if(|c| {
            let account = c.accounts.iter_mut().find(|a| a.mid() == Some(mid))?;
            if account.cookie(name) == Some(value) {
                return None;
            }
            account.set_cookie(name.to_owned(), value.to_owned());
            Some(())
        });
    }

    /// 已存的账号（mid），按存储里的顺序；cookie 不完整的跳过。
    pub fn mids(&self) -> Vec<i64> {
        self.lock()
            .accounts
            .iter()
            .filter_map(Account::mid)
            .collect()
    }

    /// 把槽位 `t` 指向 `mid`（`None` = 未登录）并落盘（基线 `Accounts.set`，
    /// #409）。`mid` 不是已存账号时什么也不做。已经指向它时也不落盘。
    pub fn assign(&self, t: AccountType, mid: Option<i64>) -> SlotChange {
        let mut change = SlotChange::default();
        self.update_if(|c| {
            let mut slots = c.slots();
            if slots.get(t) == mid {
                return None;
            }
            if mid.is_some() && !c.accounts.iter().any(|a| a.mid() == mid) {
                return None;
            }
            change = slots.set(&mut c.accounts, t, mid);
            Some(())
        });
        change
    }

    /// 改一处并整份落盘。落盘失败只打日志：内存里的值照样生效。
    pub fn update(&self, f: impl FnOnce(&mut Credentials)) {
        self.update_checked(f);
    }

    /// 同 [`Self::update`]，但返回是否落盘：没有持久化位置或写入失败时返回 `false`。
    fn update_checked(&self, f: impl FnOnce(&mut Credentials)) -> bool {
        self.update_if_checked(|c| {
            f(c);
            Some(())
        })
    }

    /// 同 [`Self::update`]，`f` 返回 `None` 时不落盘（什么也没改）。
    fn update_if(&self, f: impl FnOnce(&mut Credentials) -> Option<()>) {
        self.update_if_checked(f);
    }

    fn update_if_checked(&self, f: impl FnOnce(&mut Credentials) -> Option<()>) -> bool {
        let snapshot = {
            let mut data = self.lock();
            if f(&mut data).is_none() {
                return true;
            }
            data.clone()
        };
        let Some(file) = &self.file else { return false };
        if let Err(e) = file.save(&snapshot) {
            eprintln!("凭据写入失败（{}）：{e}", file.path().display());
            return false;
        }
        true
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
        match file.import_accounts(&data, &accounts, settings.as_deref()) {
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
    fn incognito_once_is_not_saved_permanent_is() {
        const VIEW: &str = "/x/web-interface/wbi/view";
        let store = CredentialStore::in_memory();
        assert!(!store.incognito(), "没有账号时不算无痕");
        store.login(account("1")).unwrap();
        assert!(!store.incognito());
        store.enter_incognito(false);
        assert!(store.incognito());
        assert!(store.account_for(VIEW).is_none());
        // 只改本次：存下的槽位没动。
        assert_eq!(store.slots().get(AccountType::Heartbeat), Some(1));
        store.leave_incognito();
        assert_eq!(store.account_for(VIEW).unwrap().mid(), Some(1));
        store.enter_incognito(true);
        assert!(store.incognito());
        assert_eq!(store.slots().get(AccountType::Heartbeat), None);
        // 其它槽位不受影响。
        assert_eq!(
            store.account_for("/x/player/wbi/playurl").unwrap().mid(),
            Some(1)
        );
        store.leave_incognito();
        assert!(!store.incognito());
        assert_eq!(store.slots().get(AccountType::Heartbeat), Some(1));
    }

    #[test]
    fn set_account_cookie_adds_to_that_account_only() {
        let store = CredentialStore::in_memory();
        store.login(account("1")).unwrap();
        store.login(account("2")).unwrap();
        store.set_account_cookie(2, "LIVE_BUVID", "AUTO1");
        assert_eq!(
            store.account(2).unwrap().cookie("LIVE_BUVID"),
            Some("AUTO1")
        );
        assert_eq!(store.account(1).unwrap().cookie("LIVE_BUVID"), None);
        // 不存在的账号：什么也不做。
        store.set_account_cookie(3, "LIVE_BUVID", "AUTO2");
        assert_eq!(store.mids(), [1, 2]);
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

    #[test]
    fn assign_moves_one_slot_and_persists_through_the_accounts() {
        let store = CredentialStore::in_memory();
        store.login(account("1")).unwrap();
        store.login(account("2")).unwrap();
        assert_eq!(store.mids(), [1, 2]);
        let change = store.assign(AccountType::Heartbeat, Some(2));
        assert!(!change.main_logged_in && !change.main_logged_out);
        // 槽位记在账号身上：从账号重建出来的槽位表一致（重启后不变）。
        let rebuilt = bili_domain::account::AccountSlots::from_accounts(&store.lock().accounts);
        assert_eq!(rebuilt, store.slots());
        assert_eq!(rebuilt.get(AccountType::Heartbeat), Some(2));
        assert_eq!(rebuilt.get(AccountType::Main), Some(1));
        // 不存在的账号不接。
        store.assign(AccountType::Video, Some(9));
        assert_eq!(store.slots().get(AccountType::Video), Some(1));
        // 主账号设为未登录。
        assert!(store.assign(AccountType::Main, None).main_logged_out);
        assert!(store.main_account().is_none());
        // 多个一起删：指向它们的槽位都回到未登录。
        store.remove_all(&[1, 2]);
        assert!(store.mids().is_empty());
        for t in AccountType::ALL {
            assert_eq!(store.slots().get(t), None, "{t:?}");
        }
    }
}
