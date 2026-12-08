//! 首次启动从 Flutter 0.1.0 的 Hive 数据迁移（#451）。
//!
//! 读哪些盒子、每个键迁不迁、怎么并进已有数据，全在
//! `bili_store::flutter_hive`（清单见 `docs/architecture/flutter-hive-migration.md`）；
//! 这里只决定 Hive 目录在哪、什么时候调、把结果写回宿主存储的各个键。
//!
//! - **时机**：`Store` 与凭据打开之后、`Session` 与各页面装上之前（设备 buvid
//!   要赶在 `Session::new` 生成新的之前，黑名单 / 搜索历史 / 屏蔽规则要赶在
//!   各自的页面读存储之前）。
//! - **只做一次**：成功后在存储里记 [`MARKER_KEY`]，之后启动不再读 Hive。没找到
//!   Hive 目录时不记，下次启动再看一眼（只是一次 `stat`）。
//! - **失败不挡启动**：任何一步出错（含 panic）只打日志，程序照常起来；已经写回
//!   的部分不回滚——迁移规则本身可重复执行，下次启动会补上没写成的部分。
//!
//! 调试：`KK_FLUTTER_HIVE=<hive 目录>` 指定目录并无视标记（重复执行验收用）。
//! 平台目录见 `download::flutter_support_dir`：Android / iOS 上 Slint 版的应用 ID
//! 与 Flutter 版不同，读不到它的私有目录，暂不迁（用关于页的「导入所有数据」）。

use std::collections::{BTreeMap, HashMap};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;

use bili_api::reply_grpc_store;
use bili_store::flutter_hive::{self, DanmakuFilterCache, FlutterData, Target};
use serde_json::Value;

use crate::credentials::CredentialStore;
use crate::store::Store;

/// 「迁过了」标记在宿主存储里的键。
const MARKER_KEY: &str = "legacy.flutter_import";

/// 需要时迁移一次。不会失败、不会 panic 出去。
pub fn run(store: &Store, credentials: &CredentialStore) {
    if catch_unwind(AssertUnwindSafe(|| migrate(store, credentials))).is_err() {
        eprintln!("[legacy_import] 迁移 Flutter 数据时出错，已跳过，本次照常启动");
    }
}

fn hive_dir() -> Option<PathBuf> {
    crate::download::flutter_support_dir().map(|d| d.join(flutter_hive::HIVE_DIR))
}

fn migrate(store: &Store, credentials: &CredentialStore) {
    let forced = std::env::var_os("KK_FLUTTER_HIVE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    if forced.is_none() && !flutter_hive::needs_import(store.get::<Value>(MARKER_KEY).as_ref()) {
        return;
    }
    let Some(dir) = forced.or_else(hive_dir) else {
        return;
    };
    let Some(data) = FlutterData::read_dir(&dir) else {
        return;
    };
    let readable = data.read_errors.is_empty()
        && data
            .boxes
            .values()
            .all(|b| !b.truncated && b.unreadable.is_empty());
    eprintln!("[legacy_import] 找到 Flutter 数据：{}", dir.display());
    let mut m = flutter_hive::plan(&data);
    // 评论记录文件整份按导出格式写，有一条解不开整份就写不出去；解不开的
    // 先剔掉（基线列表页同样跳过解不开的）。
    m.replies
        .retain(|_, bytes| reply_grpc_store::decode_stored(bytes).is_ok());

    let mut settings = store.settings();
    let mut creds = credentials.snapshot();
    let mut blacklist: Vec<i64> = store.get(crate::blacklist::KEY).unwrap_or_default();
    let mut search: Vec<String> = store.get(crate::search::KEY_HISTORY).unwrap_or_default();
    let mut dm: Option<DanmakuFilterCache> = store.get(crate::settings::dm_block::STORE_KEY);
    let mut progress: BTreeMap<String, i64> = store
        .get::<HashMap<String, i64>>(crate::download::play::PROGRESS_KEY)
        .unwrap_or_default()
        .into_iter()
        .collect();
    let reply_path = store.sibling(crate::my_reply::FILE_NAME);
    let mut replies = reply_path
        .as_deref()
        .map(crate::my_reply::load)
        .unwrap_or_default();
    let mut user: Option<String> = store.get(crate::mine::USER_CACHE_KEY);

    let report = m.apply(&mut Target {
        settings: &mut settings,
        credentials: &mut creds,
        blacklist: &mut blacklist,
        search_history: &mut search,
        danmaku_filter: &mut dm,
        watch_progress: &mut progress,
        replies: &mut replies,
        user_info_cache: &mut user,
    });

    let mut persisted = true;
    if report.settings_imported > 0 {
        persisted &= store.replace_settings_checked(settings);
    }
    if !report.accounts_added.is_empty() || report.device_buvid {
        persisted &= credentials.update_checked(|c| *c = creds);
    }
    if report.blacklist_added > 0 {
        persisted &= store.set_checked(crate::blacklist::KEY, &blacklist);
    }
    if report.search_added > 0 {
        persisted &= store.set_checked(crate::search::KEY_HISTORY, &search);
    }
    if report.danmaku_filter
        && let Some(dm) = &dm
    {
        persisted &= store.set_checked(crate::settings::dm_block::STORE_KEY, dm);
    }
    if report.watch_progress_added > 0 {
        persisted &= store.set_checked(crate::download::play::PROGRESS_KEY, &progress);
    }
    if report.replies_added > 0 {
        if let Some(path) = &reply_path {
            if let Err(e) = crate::my_reply::write_records(path, &replies) {
                eprintln!(
                    "[legacy_import] 评论记录写入失败（{}）：{e}",
                    path.display()
                );
                persisted = false;
            }
        } else {
            persisted = false;
        }
    }
    if report.user_info_cache
        && let Some(user) = &user
    {
        persisted &= store.set_checked(crate::mine::USER_CACHE_KEY, user);
    }

    for d in &m.dropped {
        eprintln!(
            "[legacy_import] 未迁移 {}.{}：{}",
            d.box_name, d.key, d.reason
        );
    }
    eprintln!("[legacy_import] {}", report.summary());
    if persisted && readable {
        if !store.set_checked(MARKER_KEY, &flutter_hive::marker(&report, m.dropped.len())) {
            eprintln!("[legacy_import] 完成标记写入失败，下次启动将重试");
        }
    } else {
        eprintln!("[legacy_import] 有源文件或目标文件读写失败，下次启动将重试");
    }
}
