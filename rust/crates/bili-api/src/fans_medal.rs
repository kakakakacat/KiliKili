//! 粉丝勋章：列表、佩戴 / 取下 / 删除、展示设置与直播间里的「我的勋章」（#1006）。
//!
//! 对应上游 PiliPlus `6a1090102` 的 `LiveHttp.fansMedalPanel` / `userMedalInfo` /
//! `wearFansMedal` / `takeOffFansMedal` / `delFansMedal` / `liveConfigPlugs` /
//! `liveEditPlugs`，模型在上游 `lib/models_new/live/{live_fans_medal,
//! live_config_plugs,live_info_by_user/medal.dart}`。判定（到底、谁在佩戴、
//! 自动佩戴、开关约束）在 [`bili_domain::fans_medal`]。
//!
//! 全部挂在 `api.live.bilibili.com`（base_url 由调用方给），都不签名，鉴权靠
//! Cookie。账号：上游这几条都不在 `apiTypeSet` 里，写操作取的又是
//! `Accounts.main.csrf`，于是一律落主账号（`bili_domain::account` 的兜底）。
//!
//! ## 写操作一览
//!
//! | 写操作 | 表单 | csrf | 幂等 |
//! | --- | --- | --- | --- |
//! | 佩戴 | `medal_id`、`target_id=0`、`room_id=0` | `csrf_token` + `csrf` | `Idempotent` |
//! | 取下 | `target_id=0`、`room_id=0` | 同上 | `Idempotent` |
//! | 删除 | `medal_id` | 同上 | `Unsafe` |
//! | 展示设置 | `key`、`status` | 同上 | `Idempotent` |
//!
//! 佩戴、取下、展示设置都是「置为某状态」，重发无害；删除重发会撞「勋章不存在」，
//! 把一次成功报成失败，且删除不可恢复，所以不自动重发（ADR-013 决策三）。

use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::fans_medal::{FansMedalConfig, FansMedalItem, FansMedalPage, LiveUserMedal};
use bili_domain::live::LiveMedal;
use serde::Deserialize;

use crate::envelope::unwrap_envelope;
use crate::http::{HttpTransport, Idempotency, RequestContext};
use crate::live::MedalDto;
use crate::request::{CsrfIn, PreparedRequest, PreparedWrite, WriteBody};

/// 接口路径（上游 `Api.fansMedalPanel` 等）。主机是 `api.live.bilibili.com`。
pub mod path {
    /// 我的勋章列表。
    pub const PANEL: &str = "/xlive/app-ucenter/v1/fansMedal/panel";
    /// 自己在某个主播下的勋章。
    pub const USER_MEDAL_INFO: &str = "/xlive/app-ucenter/v1/fansMedal/user_medal_info";
    /// 佩戴。
    pub const WEAR: &str = "/xlive/app-ucenter/v1/fansMedal/wear";
    /// 取下。
    pub const TAKE_OFF: &str = "/xlive/app-ucenter/v1/fansMedal/take_off";
    /// 删除。
    pub const DEL: &str = "/xlive/app-ucenter/v1/fansMedal/web_room/del_medal";
    /// 直播实验室开关（读）。
    pub const CONFIG_PLUGS: &str = "/xlive/web-ucenter/v1/labs/ConfigPlugs";
    /// 直播实验室开关（写）。
    pub const EDIT_PLUGS: &str = "/xlive/web-ucenter/v1/labs/EditPlugs";
}

fn kv(k: &str, v: impl Into<String>) -> (String, String) {
    (k.to_owned(), v.into())
}

// ------------------------------------------------------------ 请求构造

/// 勋章列表的第 `page` 页（从 1 起）。
///
/// `room_id` / `target_id`（主播 uid）上游接口留了口子但调用点都不带；给了
/// 才出现在查询串里。
#[must_use]
pub fn panel_request(
    page: i64,
    page_size: i64,
    room_id: Option<i64>,
    target_id: Option<i64>,
) -> PreparedRequest {
    let mut query = vec![
        kv("page", page.to_string()),
        kv("page_size", page_size.to_string()),
    ];
    if let Some(r) = room_id {
        query.push(kv("room_id", r.to_string()));
    }
    if let Some(t) = target_id {
        query.push(kv("target_id", t.to_string()));
    }
    PreparedRequest {
        path: path::PANEL,
        query,
    }
}

/// 自己（`uid`）在主播 `up_uid` 下的勋章。
#[must_use]
pub fn user_medal_info_request(uid: i64, up_uid: i64) -> PreparedRequest {
    PreparedRequest {
        path: path::USER_MEDAL_INFO,
        query: vec![kv("uid", uid.to_string()), kv("up_uid", up_uid.to_string())],
    }
}

/// 展示设置（读）。
#[must_use]
pub fn config_plugs_request() -> PreparedRequest {
    PreparedRequest {
        path: path::CONFIG_PLUGS,
        query: Vec::new(),
    }
}

fn form(
    path: &'static str,
    form: Vec<(String, String)>,
    idempotency: Idempotency,
) -> PreparedWrite {
    PreparedWrite {
        path,
        query: Vec::new(),
        body: WriteBody::Form(form),
        // 上游 `csrf_token` 与 `csrf` 都带。
        csrf: CsrfIn::BodyWithToken,
        idempotency,
    }
}

/// 佩戴勋章 `medal_id`。`target_id` / `room_id` 上游恒为 0（不限直播间）。
#[must_use]
pub fn wear_request(medal_id: i64) -> PreparedWrite {
    form(
        path::WEAR,
        vec![
            kv("medal_id", medal_id.to_string()),
            kv("target_id", "0"),
            kv("room_id", "0"),
        ],
        Idempotency::Idempotent,
    )
}

/// 取下当前佩戴的勋章（不指定是哪一枚：同一时刻只有一枚）。
#[must_use]
pub fn take_off_request() -> PreparedWrite {
    form(
        path::TAKE_OFF,
        vec![kv("target_id", "0"), kv("room_id", "0")],
        Idempotency::Idempotent,
    )
}

/// 删除勋章 `medal_id`（升级进度清零、不可恢复）。
#[must_use]
pub fn del_request(medal_id: i64) -> PreparedWrite {
    form(
        path::DEL,
        vec![kv("medal_id", medal_id.to_string())],
        Idempotency::Unsafe,
    )
}

/// 改展示设置：`key` 置为 `status`（1 开、0 关），取值见
/// [`FansMedalConfig::toggle`]。
#[must_use]
pub fn edit_plugs_request(key: &str, status: i64) -> PreparedWrite {
    form(
        path::EDIT_PLUGS,
        vec![kv("key", key), kv("status", status.to_string())],
        Idempotency::Idempotent,
    )
}

// ------------------------------------------------------------------ 解析

#[derive(Deserialize)]
struct PanelDto {
    special_list: Option<Vec<PanelItemDto>>,
    list: Option<Vec<PanelItemDto>>,
    #[serde(default, deserialize_with = "crate::lenient::opt_i64")]
    total_number: Option<i64>,
    page_info: Option<PageInfoDto>,
}

#[derive(Deserialize)]
struct PageInfoDto {
    has_more: Option<bool>,
}

#[derive(Deserialize)]
struct PanelItemDto {
    medal: Option<PanelMedalDto>,
    anchor_info: Option<AnchorInfoDto>,
    uinfo_medal: Option<MedalDto>,
}

/// 亲密度这几个是计数，放宽（`lenient` 的判据：解不出来最多少显示一个数）。
/// `wearing_status` 是判别字段，不放宽。
#[derive(Deserialize)]
struct PanelMedalDto {
    #[serde(default, deserialize_with = "crate::lenient::opt_i64")]
    intimacy: Option<i64>,
    #[serde(default, deserialize_with = "crate::lenient::opt_i64")]
    next_intimacy: Option<i64>,
    #[serde(default, deserialize_with = "crate::lenient::opt_i64")]
    today_feed: Option<i64>,
    #[serde(default, deserialize_with = "crate::lenient::opt_i64")]
    day_limit: Option<i64>,
    wearing_status: Option<i64>,
}

#[derive(Deserialize)]
struct AnchorInfoDto {
    nick_name: Option<String>,
}

impl PanelItemDto {
    fn into_domain(self) -> FansMedalItem {
        let m = self.medal;
        let num = |f: fn(&PanelMedalDto) -> Option<i64>| m.as_ref().and_then(f).unwrap_or(0);
        FansMedalItem {
            medal: self
                .uinfo_medal
                .map(MedalDto::into_domain)
                .unwrap_or_default(),
            anchor_name: self
                .anchor_info
                .and_then(|a| a.nick_name)
                .unwrap_or_default(),
            intimacy: num(|m| m.intimacy),
            next_intimacy: num(|m| m.next_intimacy),
            today_feed: num(|m| m.today_feed),
            day_limit: num(|m| m.day_limit),
            wearing: m.as_ref().and_then(|m| m.wearing_status) == Some(1),
        }
    }
}

/// 解析勋章列表。`special_list`（置顶的那几枚）排在 `list` 前面，同上游。
///
/// 上游三层子对象缺一个就抛、整页失败；这里缺了按空值处理——一枚勋章少了
/// 主播昵称不该让整页打不开。佩戴 / 删除要的 id 缺失时由
/// [`bili_domain::fans_medal::medal_id`] 拦下。
///
/// # Errors
/// 信封非 0、JSON 结构不符。
pub fn parse_panel(body: &str) -> Result<FansMedalPage, DomainError> {
    let dto: PanelDto = unwrap_envelope(body)?;
    let list = dto
        .special_list
        .into_iter()
        .flatten()
        .chain(dto.list.into_iter().flatten())
        .map(PanelItemDto::into_domain)
        .collect();
    Ok(FansMedalPage {
        list,
        total: dto.total_number,
        has_more: dto.page_info.and_then(|p| p.has_more),
    })
}

#[derive(Deserialize)]
struct UserMedalDto {
    curr_show: Option<MedalDto>,
    curr_weared_v2: Option<MedalDto>,
    lookup_v2: Option<MedalDto>,
    /// 只看在不在（上游 `json['up_medal'] != null`），内容不用。
    up_medal: Option<serde_json::Value>,
}

/// 解析自己在某个主播下的勋章。
///
/// # Errors
/// 信封非 0、JSON 结构不符。
pub fn parse_user_medal_info(body: &str) -> Result<LiveUserMedal, DomainError> {
    let dto: UserMedalDto = unwrap_envelope(body)?;
    let medal = |m: Option<MedalDto>| -> Option<LiveMedal> { m.map(MedalDto::into_domain) };
    Ok(LiveUserMedal {
        curr_show: medal(dto.curr_show),
        curr_weared: medal(dto.curr_weared_v2),
        lookup: medal(dto.lookup_v2),
        has_medal: dto.up_medal.is_some_and(|v| !v.is_null()),
    })
}

#[derive(Deserialize)]
struct ConfigPlugsDto {
    configs: Option<serde_json::Map<String, serde_json::Value>>,
}

/// 解析展示设置。
///
/// 两个开关是判别字段，缺了判协议错误而不是当成「关」：当成关，用户拨一下
/// 就会把服务端的真实设置覆盖掉（上游缺字段时同样抛）。
///
/// # Errors
/// 信封非 0、缺 `configs` 或其中任一个开关。
pub fn parse_config_plugs(body: &str) -> Result<FansMedalConfig, DomainError> {
    let dto: ConfigPlugsDto = unwrap_envelope(body)?;
    let configs = dto
        .configs
        .ok_or_else(|| DomainError::new(ErrorKind::Protocol, "展示设置缺少 configs"))?;
    let status = |key: &str| -> Result<bool, DomainError> {
        configs
            .get(key)
            .and_then(|c| crate::lenient::i64_at(c, "status"))
            .map(|s| s == 1)
            .ok_or_else(|| {
                DomainError::new(ErrorKind::Protocol, format!("展示设置缺少 {key}.status"))
            })
    };
    Ok(FansMedalConfig {
        close_space_medal: status("close_space_medal")?,
        only_show_wearing: status("only_show_wearing")?,
    })
}

// ------------------------------------------------------------------ 取数

/// 取勋章列表的第 `page` 页。
///
/// # Errors
/// 传输失败、信封非 0、JSON 结构不符。
pub async fn fetch_panel<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    page: i64,
    page_size: i64,
) -> Result<FansMedalPage, DomainError> {
    let body = crate::live::send(
        transport,
        ctx,
        &panel_request(page, page_size, None, None),
        Vec::new(),
    )
    .await?;
    parse_panel(&body)
}

/// 取自己在主播 `up_uid` 下的勋章。
///
/// # Errors
/// 传输失败、信封非 0、JSON 结构不符。
pub async fn fetch_user_medal_info<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    uid: i64,
    up_uid: i64,
) -> Result<LiveUserMedal, DomainError> {
    let body = crate::live::send(
        transport,
        ctx,
        &user_medal_info_request(uid, up_uid),
        Vec::new(),
    )
    .await?;
    parse_user_medal_info(&body)
}

/// 取展示设置。
///
/// # Errors
/// 传输失败、信封非 0、缺字段。
pub async fn fetch_config_plugs<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
) -> Result<FansMedalConfig, DomainError> {
    let body = crate::live::send(transport, ctx, &config_plugs_request(), Vec::new()).await?;
    parse_config_plugs(&body)
}

/// 发一条写请求（佩戴、取下、删除、改展示设置），只看信封。
///
/// # Errors
/// 传输、状态码、信封三类失败。
pub async fn send<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    prepared: &PreparedWrite,
) -> Result<(), DomainError> {
    crate::video_write::send_write(transport, ctx, prepared).await
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn panel_query_only_carries_given_filters() {
        let p = panel_request(2, 20, None, None);
        assert_eq!(p.path, path::PANEL);
        assert_eq!(
            p.query,
            vec![kv("page", "2"), kv("page_size", "20")],
            "上游不带 room_id / target_id"
        );
        let p = panel_request(1, 20, Some(7), Some(9));
        assert_eq!(
            p.query,
            vec![
                kv("page", "1"),
                kv("page_size", "20"),
                kv("room_id", "7"),
                kv("target_id", "9"),
            ]
        );
    }

    #[test]
    fn write_forms_match_upstream() {
        let p = wear_request(42);
        assert_eq!(p.path, path::WEAR);
        assert_eq!(p.form_string(), "medal_id=42&target_id=0&room_id=0");
        assert_eq!(p.csrf, CsrfIn::BodyWithToken);
        assert_eq!(p.idempotency, Idempotency::Idempotent);

        let p = take_off_request();
        assert_eq!(p.path, path::TAKE_OFF);
        assert_eq!(p.form_string(), "target_id=0&room_id=0");
        assert_eq!(p.idempotency, Idempotency::Idempotent);

        let p = del_request(42);
        assert_eq!(p.path, path::DEL);
        assert_eq!(p.form_string(), "medal_id=42");
        assert_eq!(p.idempotency, Idempotency::Unsafe);

        let p = edit_plugs_request("only_show_wearing", 1);
        assert_eq!(p.path, path::EDIT_PLUGS);
        assert_eq!(p.form_string(), "key=only_show_wearing&status=1");
        assert_eq!(p.idempotency, Idempotency::Idempotent);
    }

    #[test]
    fn panel_tolerates_missing_sub_objects() {
        let page = parse_panel(
            r#"{"code":0,"message":"0","data":{"list":[{"medal":null}],"total_number":"1"}}"#,
        )
        .expect("ok");
        assert_eq!(page.list.len(), 1);
        assert_eq!(page.list[0].anchor_name, "");
        assert!(!page.list[0].wearing);
        assert_eq!(page.total, Some(1));
        assert_eq!(page.has_more, None);
    }

    #[test]
    fn config_requires_both_switches() {
        let ok = parse_config_plugs(
            r#"{"code":0,"data":{"configs":{"close_space_medal":{"status":0},"only_show_wearing":{"status":1}}}}"#,
        )
        .expect("ok");
        assert!(!ok.close_space_medal);
        assert!(ok.only_show_wearing);
        assert!(
            parse_config_plugs(
                r#"{"code":0,"data":{"configs":{"close_space_medal":{"status":0}}}}"#
            )
            .is_err()
        );
        assert!(parse_config_plugs(r#"{"code":0,"data":{}}"#).is_err());
        assert!(parse_config_plugs(r#"{"code":-101,"message":"账号未登录","data":null}"#).is_err());
    }

    #[test]
    fn user_medal_up_medal_null_means_none() {
        let info = parse_user_medal_info(r#"{"code":0,"data":{"up_medal":null}}"#).expect("ok");
        assert!(!info.has_medal);
        assert_eq!(info.curr_show, None);
    }
}
