//! 粉丝勋章接口的 golden 快照与请求面（#1006）。
//!
//! fixture 全部手工构造，来源与脱敏见 `tests/fixtures/fans_medal/README.md`。
//! 写操作不对线上发：用记录请求的传输桩钉住地址、表单、csrf 位置与重试策略。
//!
//! 重新生成快照：
//! ```sh
//! UPDATE_GOLDEN=1 cargo test -p bili-api --test fans_medal_golden
//! ```

#![allow(clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use bili_api::fans_medal;
use bili_api::http::{
    HttpGet, HttpPost, HttpResponse, HttpTransport, Idempotency, PostBody, RequestContext,
    RetryPolicy,
};
use bili_domain::error::DomainError;
use bili_domain::redact::Redacted;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/fans_medal")
        .join(name)
}

fn check(raw_name: &str, snapshot_name: &str, parse: impl Fn(&str) -> serde_json::Value) {
    let raw = fs::read_to_string(fixture(raw_name)).expect("raw fixture 可读");
    let got = parse(&raw);
    let snapshot_path = fixture(snapshot_name);
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        let pretty = serde_json::to_string_pretty(&got).expect("可序列化");
        fs::write(&snapshot_path, format!("{pretty}\n")).expect("快照可写");
        return;
    }
    let expected: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(&snapshot_path).expect("缺少快照，用 UPDATE_GOLDEN=1 重新生成"),
    )
    .expect("快照必须是合法 JSON");
    assert_eq!(got, expected, "{raw_name} 的解析结果与冻结快照不一致");
}

fn value<T: serde::Serialize>(v: &T) -> serde_json::Value {
    serde_json::to_value(v).expect("实体可序列化")
}

#[test]
fn panel_matches_the_frozen_snapshot() {
    check("panel.raw.json", "panel.rust.json", |raw| {
        value(&fans_medal::parse_panel(raw).expect("样本应解析成功"))
    });
}

#[test]
fn user_medal_info_matches_the_frozen_snapshot() {
    check(
        "user_medal_info.raw.json",
        "user_medal_info.rust.json",
        |raw| value(&fans_medal::parse_user_medal_info(raw).expect("样本应解析成功")),
    );
    check(
        "user_medal_info_none.raw.json",
        "user_medal_info_none.rust.json",
        |raw| value(&fans_medal::parse_user_medal_info(raw).expect("样本应解析成功")),
    );
}

#[test]
fn config_plugs_matches_the_frozen_snapshot() {
    check("config_plugs.raw.json", "config_plugs.rust.json", |raw| {
        value(&fans_medal::parse_config_plugs(raw).expect("样本应解析成功"))
    });
}

// ------------------------------------------------------------ 请求面

/// 记下每条请求，统一回一个成功信封。
#[derive(Default)]
struct Recording {
    gets: Mutex<Vec<HttpGet>>,
    posts: Mutex<Vec<HttpPost>>,
}

impl HttpTransport for Recording {
    async fn get(&self, req: HttpGet) -> Result<HttpResponse, DomainError> {
        self.gets.lock().expect("锁").push(req);
        Ok(HttpResponse {
            status: 200,
            body: fs::read_to_string(fixture("panel.raw.json")).expect("fixture"),
        })
    }

    async fn post(&self, req: HttpPost) -> Result<HttpResponse, DomainError> {
        self.posts.lock().expect("锁").push(req);
        Ok(HttpResponse {
            status: 200,
            body: r#"{"code":0,"message":"0","ttl":1,"data":{}}"#.to_owned(),
        })
    }
}

fn ctx() -> RequestContext {
    RequestContext {
        base_url: "https://api.live.bilibili.com".into(),
        cookie: Some(Redacted::new("SESSDATA=placeholder; bili_jct=tok".into())),
        csrf: Some(Redacted::new("tok".into())),
        headers: Vec::new(),
        timeout: Duration::from_secs(1),
    }
}

fn form(req: &HttpPost) -> Vec<(String, String)> {
    match &req.body {
        PostBody::Form(f) => f.clone(),
        other => panic!("应为表单体，实际 {other:?}"),
    }
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

#[tokio::test]
async fn panel_get_hits_the_live_host_with_paging() {
    let t = Recording::default();
    let page = fans_medal::fetch_panel(&t, &ctx(), 2, 20)
        .await
        .expect("ok");
    assert_eq!(page.list.len(), 3);
    let gets = t.gets.lock().expect("锁");
    assert_eq!(
        gets[0].url,
        "https://api.live.bilibili.com/xlive/app-ucenter/v1/fansMedal/panel?page=2&page_size=20"
    );
}

#[tokio::test]
async fn writes_carry_csrf_token_then_csrf() {
    let t = Recording::default();
    let c = ctx();
    for prepared in [
        fans_medal::wear_request(900_002),
        fans_medal::take_off_request(),
        fans_medal::del_request(900_003),
        fans_medal::edit_plugs_request("close_space_medal", 1),
    ] {
        fans_medal::send(&t, &c, &prepared).await.expect("ok");
    }
    let posts = t.posts.lock().expect("锁");
    let base = "https://api.live.bilibili.com/xlive";
    assert_eq!(
        posts[0].url,
        format!("{base}/app-ucenter/v1/fansMedal/wear")
    );
    assert_eq!(
        form(&posts[0]),
        pairs(&[
            ("medal_id", "900002"),
            ("target_id", "0"),
            ("room_id", "0"),
            ("csrf_token", "tok"),
            ("csrf", "tok"),
        ])
    );
    assert_eq!(
        posts[1].url,
        format!("{base}/app-ucenter/v1/fansMedal/take_off")
    );
    assert_eq!(
        form(&posts[1]),
        pairs(&[
            ("target_id", "0"),
            ("room_id", "0"),
            ("csrf_token", "tok"),
            ("csrf", "tok"),
        ])
    );
    assert_eq!(
        posts[2].url,
        format!("{base}/app-ucenter/v1/fansMedal/web_room/del_medal")
    );
    assert_eq!(
        form(&posts[2]),
        pairs(&[
            ("medal_id", "900003"),
            ("csrf_token", "tok"),
            ("csrf", "tok")
        ])
    );
    // 删除不可恢复，重发会把成功报成失败：不许自动重试。
    assert_eq!(
        posts[2].retry_policy,
        RetryPolicy::Write(Idempotency::Unsafe)
    );
    assert_eq!(
        posts[3].url,
        format!("{base}/web-ucenter/v1/labs/EditPlugs")
    );
    assert_eq!(
        form(&posts[3]),
        pairs(&[
            ("key", "close_space_medal"),
            ("status", "1"),
            ("csrf_token", "tok"),
            ("csrf", "tok"),
        ])
    );
}
