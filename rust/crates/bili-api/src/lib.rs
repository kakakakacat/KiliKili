//! 数据层：接口请求的**构造**、响应 DTO 与到领域实体的映射。
//!
//! RFC-0001 §16.6 把 bili-api 归入 data 层的 HTTP Adapter。**请求长什么样**
//! 与**响应变成什么**都是可被纯函数测试的两端；中间的字节收发走
//! [`http::HttpTransport`] 这个 Port，实现见 `transport_reqwest`（feature
//! `reqwest-transport`）。
//!
//! ## 历史：Stage 1 为什么不含 HTTP 客户端
//!
//! 迁移初期（Stage 1）基线持有一整套传输设施：Cookie/账号管理、buvid
//! 激活、HTTP/2、重试拦截器、风控请求头（见 `v0.1.0:lib/http/init.dart`）。
//! 当时的分工是 **基线发请求，Rust 解析**，shadow mode 比对同一份响应
//! 字节在两种实现下的规范化结果。后来 Rust 接管了传输（issue #7）；
//! 不少模块文档里「与基线逐字段一致」的要求
//! 就是从这段比对来的。
//!
//! ## 分层边界
//!
//! DTO（`#[derive(Deserialize)]` 的那些类型）是**协议的形状**，只在本
//! crate 内可见；对外只返回 `bili_domain` 的实体。接口加字段、改类型、
//! 换嵌套层级都止步于此。

pub mod account_request;
pub mod antifraud;
pub mod app_update;
pub mod article;
pub mod audio;
pub mod cdn_speed;
pub mod client;
pub mod danmaku;
pub mod danmaku_filter;
pub mod danmaku_mask;
pub mod danmaku_send;
pub mod defaults;
pub mod dm_view;
pub mod download;
pub mod dyn_feed;
pub mod dyn_list;
pub mod dyn_publish;
pub mod dyn_read;
pub mod dynamic;
pub mod envelope;
pub mod fans_medal;
pub mod fav;
pub mod feedback;
pub mod follow;
pub mod grpc;
pub mod grpc_danmaku;
pub mod grpc_im;
pub mod grpc_metadata;
pub mod grpc_reply;
pub mod grpc_space;
pub mod history;
pub mod http;
pub mod im_content;
pub mod lenient;
pub mod live;
pub mod live_danmaku;
#[cfg(feature = "reqwest-transport")]
pub mod live_socket;
pub mod live_subtitle;
pub mod live_trace;
pub mod live_write;
pub mod login;
pub mod match_info;
pub mod msg;
pub mod msg_text;
pub mod music;
pub mod nav;
pub mod pgc;
pub mod playurl;
pub mod profile;
pub(crate) mod protobuf;
pub mod relation;
pub mod reply;
pub mod reply_grpc_store;
pub mod reply_write;
pub mod request;
pub mod search;
pub mod search_suggest;
pub mod search_text;
pub mod short_link;
pub mod space;
pub mod sponsor_block;
pub mod subtitle;
#[cfg(feature = "reqwest-transport")]
pub mod transport_reqwest;
pub mod tv_play_url;
pub mod upload;
pub mod user;
pub mod user_list;
pub mod video_detail;
pub mod video_feed;
pub mod video_page;
pub mod video_rcmd;
pub mod video_write;
pub mod webdav;
