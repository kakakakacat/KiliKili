//! 合成响应测试：校验请求锚点与失败回退，不冒充线上评论抓包。
#![allow(clippy::expect_used)]

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Duration;

use bili_api::grpc::{decode_frame, frame_request};
use bili_api::grpc_reply::{ReplyMode, fetch_main_jump, fetch_thread_jump};
use bili_api::http::{
    HttpBytesResponse, HttpGet, HttpPost, HttpResponse, HttpTransport, PostBody, RequestContext,
};
use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::reply_filter::{ReplyFilter, ReplyFilterSettings};
use bili_grpc::bilibili::main::community::reply::v1 as pb;
use prost::Message;

const ROOT: i64 = 9_000_000_001;
const CHILD: i64 = 9_000_000_002;

type ExpectedResponse = (Option<i64>, Result<HttpBytesResponse, DomainError>);
struct Scripted(Mutex<VecDeque<ExpectedResponse>>);

impl HttpTransport for Scripted {
    async fn get(&self, _: HttpGet) -> Result<HttpResponse, DomainError> {
        unreachable!("评论使用 gRPC")
    }

    async fn post(&self, _: HttpPost) -> Result<HttpResponse, DomainError> {
        unreachable!("评论使用二进制 POST")
    }

    async fn post_bytes(&self, req: HttpPost) -> Result<HttpBytesResponse, DomainError> {
        let PostBody::Bytes { data, .. } = req.body else {
            unreachable!("二进制帧")
        };
        let bytes = decode_frame(&data).expect("请求帧");
        let id = if req.url.ends_with("/MainList") {
            pb::MainListReq::decode(bytes.as_slice())
                .expect("主评请求")
                .rpid
        } else {
            let request = pb::DetailListReq::decode(bytes.as_slice()).expect("楼中楼请求");
            assert_eq!(request.root, Some(ROOT));
            request.rpid
        };
        let (expected, response) = self
            .0
            .lock()
            .expect("请求锁")
            .pop_front()
            .expect("预期请求");
        assert_eq!(id, expected);
        response
    }
}

fn response(msg: impl Message) -> HttpBytesResponse {
    HttpBytesResponse {
        status: 200,
        headers: vec![("grpc-status".into(), "0".into())],
        body: frame_request(&msg.encode_to_vec()).expect("响应帧"),
    }
}

fn ctx() -> RequestContext {
    RequestContext {
        base_url: "https://example.invalid".into(),
        cookie: None,
        csrf: None,
        headers: Vec::new(),
        timeout: Duration::from_secs(1),
    }
}

fn item(id: i64) -> pb::ReplyInfo {
    pb::ReplyInfo {
        id: Some(id),
        ..Default::default()
    }
}

fn filter() -> ReplyFilter {
    ReplyFilter::compile(&ReplyFilterSettings::default()).expect("评论过滤")
}

#[tokio::test]
async fn forwards_main_anchor_and_checks_the_matching_64_bit_id() {
    let t = Scripted(Mutex::new(
        [(
            Some(ROOT),
            Ok(response(pb::MainListReply {
                replies: vec![item(1), item(ROOT)],
                ..Default::default()
            })),
        )]
        .into(),
    ));
    let page = fetch_main_jump(&t, &ctx(), &filter(), 7, 1, ROOT, ReplyMode::Hot)
        .await
        .expect("主评");
    assert_eq!(
        page.replies.iter().map(|r| r.id).collect::<Vec<_>>(),
        [1, ROOT]
    );
    assert!(t.0.lock().expect("剩余请求").is_empty());
}

#[tokio::test]
async fn missing_child_restores_regular_thread_with_same_parent() {
    let t = Scripted(Mutex::new(
        [
            (
                Some(CHILD),
                Ok(response(pb::DetailListReply {
                    root: Some(item(ROOT)),
                    ..Default::default()
                })),
            ),
            (
                Some(0),
                Ok(response(pb::DetailListReply {
                    root: Some(pb::ReplyInfo {
                        replies: vec![item(13)],
                        ..item(ROOT)
                    }),
                    ..Default::default()
                })),
            ),
        ]
        .into(),
    ));
    let page = fetch_thread_jump(&t, &ctx(), &filter(), 7, 1, ROOT, CHILD, ReplyMode::Time)
        .await
        .expect("仍可浏览主评论");
    assert_eq!(page.root.id, ROOT);
    assert_eq!(page.replies.iter().map(|r| r.id).collect::<Vec<_>>(), [13]);
}

#[tokio::test]
async fn failed_network_does_not_replace_anchor_with_an_ordinary_request() {
    let t = Scripted(Mutex::new(
        [(
            Some(ROOT),
            Err(DomainError::new(ErrorKind::Network, "timeout")),
        )]
        .into(),
    ));
    let error = fetch_main_jump(&t, &ctx(), &filter(), 7, 1, ROOT, ReplyMode::Hot)
        .await
        .expect_err("保留可重试的网络错误");
    assert_eq!(error.kind(), ErrorKind::Network);
}
