//! 用脱敏的 Hive 目录 fixture 验收 Flutter 0.1.0 → Rust 存储的首次启动迁移
//! （#451）：登录态、主要设置、搜索历史、屏蔽规则都过来了，重复执行结果不变。
//!
//! fixture 由 `fixtures/hive/gen_fixture.py` 按 hive_ce 2.23 的写法生成，mid、
//! cookie、token、buvid 都是假值。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use std::path::PathBuf;

use bili_domain::account::AccountType;
use bili_domain::settings::{HostPlatform, SettingValue, Settings};
use bili_store::Credentials;
use bili_store::flutter_hive::{
    ApplyReport, DanmakuFilterCache, FlutterData, Migration, Target, boxes, plan,
};

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/hive")
}

#[derive(Default)]
struct Host {
    settings: Option<Settings>,
    creds: Credentials,
    blacklist: Vec<i64>,
    search: Vec<String>,
    dm: Option<DanmakuFilterCache>,
    progress: BTreeMap<String, i64>,
    replies: BTreeMap<String, Vec<u8>>,
    user: Option<String>,
}

impl Host {
    fn apply(&mut self, m: &Migration) -> ApplyReport {
        let settings = self
            .settings
            .get_or_insert_with(|| Settings::new(HostPlatform::current()));
        m.apply(&mut Target {
            settings,
            credentials: &mut self.creds,
            blacklist: &mut self.blacklist,
            search_history: &mut self.search,
            danmaku_filter: &mut self.dm,
            watch_progress: &mut self.progress,
            replies: &mut self.replies,
            user_info_cache: &mut self.user,
        })
    }
}

fn migrated() -> (Host, Migration, ApplyReport) {
    let data = FlutterData::read_dir(&fixture_dir()).expect("fixture 目录应有盒子文件");
    assert!(data.read_errors.is_empty());
    assert_eq!(data.boxes.len(), boxes::ALL.len());
    let m = plan(&data);
    let mut host = Host::default();
    let report = host.apply(&m);
    (host, m, report)
}

#[test]
fn login_state_comes_through() {
    let (host, _, report) = migrated();
    assert_eq!(report.accounts_added, [10_000_001, 10_000_002]);
    let slots = host.creds.slots();
    assert_eq!(slots.get(AccountType::Main), Some(10_000_001));
    assert_eq!(slots.get(AccountType::Heartbeat), Some(10_000_001));
    assert_eq!(slots.get(AccountType::Recommend), Some(10_000_002));
    assert_eq!(slots.get(AccountType::Video), Some(10_000_001));
    let first = &host.creds.accounts[0];
    assert_eq!(first.cookie("SESSDATA"), Some("REDACTED-SESSDATA-1"));
    assert_eq!(first.cookies().count(), 6);
    assert_eq!(
        first.access_key.as_ref().map(|k| k.expose().as_str()),
        Some("REDACTED-ACCESS-KEY-1")
    );
    assert_eq!(
        first.buvid.as_deref(),
        Some("XY000000000000000000000000000000000001")
    );
    assert!(host.creds.accounts[1].access_key.is_none());
    assert_eq!(
        host.creds
            .anonymous
            .device_buvid
            .as_ref()
            .map(|b| b.expose().as_str()),
        Some("XY0000000000000000000000000000000FAKE")
    );
}

#[test]
fn main_settings_come_through() {
    let (host, _, report) = migrated();
    let s = host.settings.unwrap();
    // 后写的帧覆盖先写的。
    assert_eq!(s.int("themeMode"), 1);
    assert_eq!(s.int("defaultVideoQa"), 80);
    assert!(!s.bool("enableHA"));
    assert_eq!(
        s.stored("preferCodecs"),
        Some(&SettingValue::StrList(vec![
            "HEVC".to_owned(),
            "AVC".to_owned()
        ]))
    );
    assert_eq!(
        s.stored("mineTabs"),
        Some(&SettingValue::IntList(vec![0, 2]))
    );
    assert!((s.double("uiScale") - 1.25).abs() < f64::EPSILON);
    // video 箱与本地缓存箱里的设置。
    assert_eq!(s.int("playRepeat"), 2);
    assert_eq!(
        s.stored("speedsList"),
        Some(&SettingValue::DoubleList(vec![0.5, 1.0, 1.5, 2.0]))
    );
    assert!(s.bool("historyPause"));
    // 被删除帧删掉的不迁。
    assert!(s.stored("enableLog").is_none());
    assert!(report.settings_rejected.is_empty(), "{report:?}");
}

#[test]
fn local_data_comes_through() {
    let (host, m, _) = migrated();
    assert_eq!(host.blacklist, [20_000_001, 20_000_002]);
    assert_eq!(host.search, ["测试关键词", "keyword"]);
    assert_eq!(
        host.dm,
        Some(DanmakuFilterCache {
            keywords: vec!["剧透".to_owned()],
            patterns: vec!["^测试.*$".to_owned()],
            users: vec!["FAKEHASH".to_owned()],
        })
    );
    assert_eq!(host.progress.get("30000001"), Some(&12_345));
    assert_eq!(host.progress.get("30000002"), Some(&0));
    assert_eq!(host.replies.get("40000001"), Some(&vec![8, 1]));
    assert_eq!(
        host.user.as_deref(),
        Some(r#"{"mid":10000001,"uname":"FAKE-USER"}"#)
    );
    let mut dropped: Vec<(&str, &str)> = m
        .dropped
        .iter()
        .map(|d| (d.box_name, d.key.as_str()))
        .collect();
    dropped.sort_unstable();
    assert_eq!(
        dropped,
        [
            (boxes::LOCAL_CACHE, "mixinKey"),
            (boxes::LOCAL_CACHE, "timeStamp"),
            (boxes::SETTING, "oldRemovedKey"),
            (boxes::SETTING, "windowSize"),
        ]
    );
}

#[test]
fn running_again_changes_nothing() {
    let (mut host, m, _) = migrated();
    let before = (
        host.settings.clone(),
        host.creds.clone(),
        host.blacklist.clone(),
        host.search.clone(),
        host.dm.clone(),
        host.progress.clone(),
        host.replies.clone(),
        host.user.clone(),
    );
    // 再从磁盘读一遍、再迁一遍。
    let again = plan(&FlutterData::read_dir(&fixture_dir()).unwrap());
    assert_eq!(again, m);
    let report = host.apply(&again);
    assert!(!report.changed(), "{report:?}");
    assert_eq!(
        before,
        (
            host.settings.clone(),
            host.creds.clone(),
            host.blacklist.clone(),
            host.search.clone(),
            host.dm.clone(),
            host.progress.clone(),
            host.replies.clone(),
            host.user.clone(),
        )
    );
}
