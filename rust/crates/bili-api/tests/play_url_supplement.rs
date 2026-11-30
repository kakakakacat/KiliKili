//! 取流补档（#370，基线 `_supplementVideoQualities`）：首次取流缺了低于最高档
//! 的某一档时按那一档再取一次并入；补档失败不影响首次结果。

#![allow(clippy::expect_used)]

use std::sync::Mutex;
use std::time::Duration;

use bili_api::client::fetch_play_url_supplemented;
use bili_api::http::{HttpGet, HttpPost, HttpResponse, HttpTransport, RequestContext};
use bili_api::request::PlayUrlParams;
use bili_domain::error::DomainError;
use bili_domain::video::VideoType;
use bili_protocol::risk::SystemEntropy;

const FIRST: &str = r#"{"code":0,"message":"0","data":{
    "quality":112,
    "support_formats":[{"quality":112},{"quality":80},{"quality":64}],
    "dash":{"video":[
        {"id":112,"base_url":"https://a.invalid/112","codecs":"avc1"},
        {"id":64,"base_url":"https://a.invalid/64","codecs":"avc1"}
    ],"audio":[]}}}"#;

const EXTRA: &str = r#"{"code":0,"message":"0","data":{
    "quality":80,
    "dash":{"video":[
        {"id":80,"base_url":"https://a.invalid/80","codecs":"avc1"},
        {"id":64,"base_url":"https://a.invalid/64","codecs":"avc1"}
    ],"audio":[]}}}"#;

/// 按请求里的 `qn` 回不同的响应；`extra` 为 `None` 时补档那次回业务错误。
struct Scripted {
    extra: Option<&'static str>,
    seen_qn: Mutex<Vec<String>>,
}

impl HttpTransport for Scripted {
    async fn get(&self, request: HttpGet) -> Result<HttpResponse, DomainError> {
        let qn = request
            .url
            .split(['?', '&'])
            .find_map(|kv| kv.strip_prefix("qn="))
            .unwrap_or_default()
            .to_owned();
        self.seen_qn.lock().expect("锁").push(qn.clone());
        let body = if qn == "129" {
            FIRST
        } else {
            self.extra
                .unwrap_or(r#"{"code":-404,"message":"啥都木有"}"#)
        };
        Ok(HttpResponse {
            status: 200,
            body: body.to_owned(),
        })
    }

    async fn post(&self, _: HttpPost) -> Result<HttpResponse, DomainError> {
        unreachable!("取流只有 GET")
    }
}

fn context() -> RequestContext {
    RequestContext {
        base_url: "https://example.invalid".into(),
        cookie: None,
        csrf: None,
        headers: vec![],
        timeout: Duration::from_secs(10),
    }
}

fn params() -> PlayUrlParams {
    PlayUrlParams {
        avid: None,
        bvid: Some("BV1xx411c7mD".into()),
        ep_id: None,
        season_id: None,
        cid: 1,
        qn: 129,
        video_type: VideoType::Ugc,
        try_look: true,
        voice_balance: false,
        language: None,
        fallback: false,
    }
}

fn ids(play: &bili_domain::playurl::PlayUrl) -> Vec<i64> {
    play.dash
        .as_ref()
        .and_then(|d| d.video.as_ref())
        .map(|v| v.iter().map(|s| s.id).collect())
        .unwrap_or_default()
}

#[tokio::test]
async fn missing_quality_is_fetched_and_merged() {
    let transport = Scripted {
        extra: Some(EXTRA),
        seen_qn: Mutex::default(),
    };
    let play = fetch_play_url_supplemented(
        &transport,
        &context(),
        &params(),
        &mut SystemEntropy,
        "ea1db124af3c7062474693fa704f4ff8",
        1_702_204_169,
    )
    .await
    .expect("取流");
    assert_eq!(*transport.seen_qn.lock().expect("锁"), vec!["129", "80"]);
    assert_eq!(ids(&play), vec![112, 80, 64]);
}

#[tokio::test]
async fn failed_supplement_keeps_the_first_result() {
    let transport = Scripted {
        extra: None,
        seen_qn: Mutex::default(),
    };
    let play = fetch_play_url_supplemented(
        &transport,
        &context(),
        &params(),
        &mut SystemEntropy,
        "ea1db124af3c7062474693fa704f4ff8",
        1_702_204_169,
    )
    .await
    .expect("补档失败不影响起播");
    assert_eq!(ids(&play), vec![112, 64]);
}
