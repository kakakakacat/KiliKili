//! 关注动态流 `/x/polymer/web-dynamic/v1/feed/all` 与动态卡片解析（#485）。
//!
//! 卡片树按 `serde_json::Value` 手工取字段，口径照抄基线
//! `v0.1.0:lib/models/dynamics/result.dart`：数字字段收数字或数字串（`safeToInt`），
//! 类型不符当没有，不让一个界面用不上的字段把整页判成协议错误
//! （见 [`crate::lenient`] 的讨论）。模型与规则在 `bili_domain::dyn_card`。

use bili_domain::{
    dyn_card::{
        AddCommon, AddGoodsItem, AddMatch, AddReserve, AddUgc, AddUpowerLottery, AddVote,
        AdditionalType, DynAdditional, DynArchive, DynAuthor, DynBasic, DynBlocked, DynCard,
        DynCommon, DynContent, DynCount, DynDispute, DynEmoji, DynFeedFilter, DynFeedPage, DynFold,
        DynFoldUser, DynImage, DynInteraction, DynLive, DynLivePlay, DynMajor, DynMedialist,
        DynMusic, DynOpus, DynStat, DynTab, DynText, DynTopic, DynType, FEED_NO_DATA_CODE,
        MAX_AUTO_CONTINUE, MajorType, RichNode, RichNodeType,
    },
    error::{DomainError, ErrorKind},
};
use serde_json::Value;

use crate::envelope::kind_for_code;
use crate::http::{HttpTransport, RequestContext};
use crate::request::PreparedRequest;

pub const FEED_ALL_PATH: &str = "/x/polymer/web-dynamic/v1/feed/all";

/// 关注动态流的一次请求。
#[must_use]
pub fn feed_all_request(
    tab: DynTab,
    host_mid: Option<i64>,
    offset: Option<&str>,
) -> PreparedRequest {
    PreparedRequest {
        path: FEED_ALL_PATH,
        query: tab.query(host_mid, offset),
    }
}

/// 解出一页（未过滤）。
///
/// 失败文案同基线：`4101132` → 「没有数据」，其余透出服务端 message。
///
/// # Errors
/// 非 JSON、`code != 0`、`data` 不是对象。
pub fn parse_feed_all(body: &str) -> Result<DynFeedPage, DomainError> {
    parse_feed_all_raw(body).map(|raw| raw.page)
}

/// 一页卡片，外加每张卡的原始 JSON（与 `page.items` 一一对应）。
///
/// 原始 JSON 是迁移期的过渡适配留下的：当时卡片组件还在吃基线的
/// `DynamicItemModel`（#486、#488）。现在 Slint 只用
/// `page`；`raw_items` 没有读者，留着只是因为它在几条公开签名里。
#[derive(Debug, Clone, Default)]
pub struct DynFeedRaw {
    pub page: DynFeedPage,
    pub raw_items: Vec<String>,
}

/// 见 [`parse_feed_all`]。
///
/// # Errors
/// 同 [`parse_feed_all`]。
pub fn parse_feed_all_raw(body: &str) -> Result<DynFeedRaw, DomainError> {
    let value: Value = serde_json::from_str(body)
        .map_err(|_| DomainError::new(ErrorKind::Protocol, "关注动态响应不是 JSON"))?;
    let code = value.get("code").and_then(Value::as_i64).unwrap_or(-1);
    if code != 0 {
        let detail = if code == FEED_NO_DATA_CODE {
            "没有数据".to_owned()
        } else {
            value
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        return Err(DomainError::with_code(kind_for_code(code), detail, code));
    }
    let data = value
        .get("data")
        .filter(|d| d.is_object())
        .ok_or_else(|| DomainError::new(ErrorKind::Protocol, "关注动态缺少 data"))?;
    let rows: Vec<&Value> = array(data, "items").collect();
    Ok(DynFeedRaw {
        page: DynFeedPage {
            items: rows.iter().map(|row| parse_card(row)).collect(),
            offset: string(data, "offset"),
            has_more: data.get("has_more").and_then(Value::as_bool),
            total: int(data, "total"),
        },
        raw_items: rows.iter().map(|row| row.to_string()).collect(),
    })
}

/// 解一页并过滤；整页被过滤光且还有下一页时自动续取（最多
/// [`MAX_AUTO_CONTINUE`] 次）。
///
/// # Errors
/// 传输、信封或结构错误。
pub async fn fetch_feed_all<T: HttpTransport>(
    transport: &T,
    ctx: &RequestContext,
    tab: DynTab,
    host_mid: Option<i64>,
    offset: Option<String>,
    filter: &DynFeedFilter,
) -> Result<DynFeedRaw, DomainError> {
    let mut offset = offset;
    let mut continued = 0;
    loop {
        let request = feed_all_request(tab, host_mid, offset.as_deref());
        let body = crate::client::send(transport, ctx, &request).await?;
        let raw = parse_feed_all_raw(&body)?;
        let (keep, load_next) = filter.keep_mask(&raw.page.items, raw.page.has_more);
        if load_next && continued < MAX_AUTO_CONTINUE {
            continued += 1;
            offset = raw.page.offset;
            continue;
        }
        let DynFeedRaw { page, raw_items } = raw;
        let (items, raw_items) = page
            .items
            .into_iter()
            .zip(raw_items)
            .zip(keep)
            .filter_map(|(pair, k)| k.then_some(pair))
            .unzip();
        return Ok(DynFeedRaw {
            page: DynFeedPage { items, ..page },
            raw_items,
        });
    }
}

// ======================================== 卡片

/// 解一条动态卡片。`orig` 只解一层（见 [`DynCard`] 的说明）。
#[must_use]
pub fn parse_card(value: &Value) -> DynCard {
    parse_card_at(value, 0)
}

fn parse_card_at(value: &Value, depth: u8) -> DynCard {
    let type_name = string(value, "type");
    let modules = value.get("modules").filter(|m| m.is_object());
    let module = |key: &str| modules.and_then(|m| obj(m, key));
    DynCard {
        id_str: string(value, "id_str"),
        kind: type_name.as_deref().map(DynType::parse).unwrap_or_default(),
        type_name,
        visible: value.get("visible").and_then(Value::as_bool),
        basic: obj(value, "basic").map(|b| DynBasic {
            comment_id_str: string(b, "comment_id_str"),
            comment_type: int(b, "comment_type"),
            rid_str: string(b, "rid_str"),
        }),
        author: module("module_author").map(parse_author),
        content: module("module_dynamic").map(parse_content),
        stat: module("module_stat").map(|s| DynStat {
            comment: obj(s, "comment").map(parse_count),
            forward: obj(s, "forward").map(parse_count),
            like: obj(s, "like").map(parse_count),
            favorite: obj(s, "favorite").map(parse_count),
        }),
        tag: module("module_tag").and_then(|t| non_empty(t, "text")),
        fold: module("module_fold").map(|f| DynFold {
            ids: array(f, "ids")
                .filter_map(|v| match v {
                    Value::String(s) => Some(s.clone()),
                    Value::Number(n) => Some(n.to_string()),
                    _ => None,
                })
                .collect(),
            statement: string(f, "statement"),
            users: array(f, "users")
                .map(|u| DynFoldUser {
                    mid: int(u, "mid"),
                    name: string(u, "name"),
                    face: string(u, "face"),
                })
                .collect(),
        }),
        interaction: module("module_interaction")
            .map(|m| {
                array(m, "items")
                    .map(|i| DynInteraction {
                        interaction_type: int(i, "type"),
                        desc: obj(i, "desc").map(parse_text),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        dispute: module("module_dispute").map(|d| DynDispute {
            title: string(d, "title"),
            desc: string(d, "desc"),
            jump_url: string(d, "jump_url"),
        }),
        orig: if depth == 0 {
            obj(value, "orig").map(|o| Box::new(parse_card_at(o, depth + 1)))
        } else {
            None
        },
    }
}

pub(crate) fn parse_author(a: &Value) -> DynAuthor {
    let decorate = obj(a, "decorate").or_else(|| obj(a, "decoration_card"));
    let fan = decorate.and_then(|d| obj(d, "fan"));
    DynAuthor {
        mid: int(a, "mid"),
        name: string(a, "name"),
        face: string(a, "face"),
        pub_action: string(a, "pub_action"),
        pub_time: non_empty(a, "pub_time"),
        pub_ts: int(a, "pub_ts").filter(|ts| *ts > 0),
        author_type: string(a, "type"),
        is_top: a.get("is_top").and_then(Value::as_bool),
        badge_text: obj(a, "icon_badge").and_then(|b| non_empty(b, "text")),
        // 基线 `Vip.status`：`status` → `vipStatus` → 0。
        vip_status: obj(a, "vip").map(|v| {
            int(v, "status")
                .or_else(|| int(v, "vipStatus"))
                .unwrap_or(0)
        }),
        // 基线 `Vip.type`：`type` → `vipType`。
        vip_type: obj(a, "vip").and_then(|v| int(v, "type").or_else(|| int(v, "vipType"))),
        official_type: obj(a, "official_verify")
            .or_else(|| obj(a, "official"))
            .and_then(|o| int(o, "type")),
        pendant_image: obj(a, "pendant").and_then(|p| non_empty(p, "image")),
        decorate_card_url: decorate.and_then(|d| string(d, "card_url")),
        decorate_fan_number: fan
            .and_then(|f| string(f, "num_str").or_else(|| string(f, "num_desc"))),
        decorate_fan_color: fan.and_then(|f| string(f, "color")),
    }
}

pub(crate) fn parse_count(c: &Value) -> DynCount {
    DynCount {
        count: int(c, "count").filter(|n| *n >= 0),
        status: match c.get("status") {
            Some(Value::Bool(b)) => Some(*b),
            Some(Value::Number(n)) => Some(n.as_i64() == Some(1)),
            Some(Value::String(s)) => Some(s == "STATE_LIKE"),
            _ => None,
        },
    }
}

fn parse_content(d: &Value) -> DynContent {
    DynContent {
        desc: obj(d, "desc").map(parse_text),
        major: obj(d, "major").map(parse_major),
        additional: obj(d, "additional").map(parse_additional),
        topic: obj(d, "topic").map(|t| DynTopic {
            id: int(t, "id"),
            name: string(t, "name"),
            jump_url: string(t, "jump_url"),
        }),
    }
}

fn parse_text(t: &Value) -> DynText {
    DynText {
        text: string(t, "text"),
        nodes: array(t, "rich_text_nodes").map(parse_node).collect(),
    }
}

fn parse_node(n: &Value) -> RichNode {
    let type_name = string(n, "type");
    RichNode {
        kind: type_name
            .as_deref()
            .map(RichNodeType::parse)
            .unwrap_or_default(),
        type_name,
        orig_text: string(n, "orig_text"),
        text: string(n, "text"),
        rid: string(n, "rid"),
        jump_url: string(n, "jump_url"),
        emoji: obj(n, "emoji").map(|e| DynEmoji {
            url: non_empty(e, "webp_url")
                .or_else(|| non_empty(e, "gif_url"))
                .or_else(|| non_empty(e, "icon_url")),
            size: e.get("size").and_then(Value::as_f64).unwrap_or(1.0),
            jump_url: string(e, "jump_url"),
        }),
        pics: array(n, "pics").map(parse_image).collect(),
    }
}

fn parse_image(p: &Value) -> DynImage {
    DynImage {
        width: int(p, "width"),
        height: int(p, "height"),
        src: string(p, "src"),
        url: string(p, "url"),
        live_url: string(p, "live_url"),
        size: p.get("size").and_then(Value::as_f64),
    }
}

fn badge(v: &Value) -> Option<String> {
    obj(v, "badge")
        .and_then(|b| string(b, "text"))
        .filter(|t| t != "投稿视频")
}

fn parse_archive(a: &Value) -> DynArchive {
    let stat = obj(a, "stat");
    DynArchive {
        id: int(a, "id"),
        aid: int(a, "aid"),
        // 基线：没有 bvid 时用 epid 的字符串（番剧卡靠它做 hero tag）。
        bvid: string(a, "bvid").or_else(|| int(a, "epid").map(|e| e.to_string())),
        cover: string(a, "cover"),
        title: string(a, "title"),
        desc: string(a, "desc"),
        duration_text: string(a, "duration_text"),
        jump_url: string(a, "jump_url"),
        badge: badge(a),
        play: stat.and_then(|s| string(s, "play")),
        danmaku: stat.and_then(|s| string(s, "danmaku")),
        archive_type: int(a, "type"),
        epid: int(a, "epid"),
        season_id: int(a, "season_id"),
    }
}

/// `live_rcmd.content` 是一段 JSON 字符串。
fn parse_live_play(holder: &Value) -> Option<DynLivePlay> {
    let content = holder.get("content")?.as_str()?;
    let parsed: Value = serde_json::from_str(content).ok()?;
    let info = obj(&parsed, "live_play_info")?;
    Some(DynLivePlay {
        room_id: int(info, "room_id"),
        live_status: int(info, "live_status"),
        title: string(info, "title"),
        cover: string(info, "cover"),
        area_name: string(info, "area_name"),
        watched_text: obj(info, "watched_show").and_then(|w| string(w, "text_large")),
    })
}

fn parse_common(c: &Value) -> DynCommon {
    DynCommon {
        id: string(c, "id").or_else(|| int(c, "id").map(|i| i.to_string())),
        title_prefix: string(c, "title_prefix"),
        title: string(c, "title"),
        desc: string(c, "desc"),
        cover: string(c, "cover"),
        jump_url: string(c, "jump_url"),
        badge: badge(c),
    }
}

pub(crate) fn parse_blocked(b: &Value) -> DynBlocked {
    let bg = obj(b, "bg_img");
    let button = obj(b, "button");
    DynBlocked {
        blocked_type: int(b, "blocked_type"),
        title: string(b, "title"),
        hint_message: string(b, "hint_message"),
        bg_img_day: bg.and_then(|i| string(i, "img_day")),
        bg_img_dark: bg.and_then(|i| string(i, "img_dark")),
        button_text: button.and_then(|x| string(x, "text")),
        button_jump_url: button.and_then(|x| string(x, "jump_url")),
    }
}

fn parse_major(m: &Value) -> DynMajor {
    let type_name = string(m, "type");
    DynMajor {
        kind: type_name
            .as_deref()
            .map(MajorType::parse)
            .unwrap_or_default(),
        type_name,
        archive: obj(m, "archive").map(parse_archive),
        ugc_season: obj(m, "ugc_season").map(parse_archive),
        pgc: obj(m, "pgc").map(parse_archive),
        courses: obj(m, "courses").map(parse_archive),
        opus: obj(m, "opus").map(|o| DynOpus {
            title: string(o, "title"),
            summary: obj(o, "summary").map(parse_text),
            pics: array(o, "pics").map(parse_image).collect(),
            jump_url: string(o, "jump_url"),
            redirect: matches!(
                o.get("fold_action").and_then(Value::as_array).map(Vec::as_slice),
                Some([Value::String(s)]) if s == "全文"
            ),
        }),
        live_rcmd: obj(m, "live_rcmd").and_then(parse_live_play),
        live: obj(m, "live").map(|l| DynLive {
            id: int(l, "id"),
            title: string(l, "title"),
            cover: string(l, "cover"),
            desc_first: string(l, "desc_first"),
            live_state: int(l, "live_state"),
            badge: badge(l),
        }),
        none_tips: obj(m, "none").and_then(|n| string(n, "tips")),
        common: obj(m, "common").map(parse_common),
        upower_common: obj(m, "upower_common").map(parse_common),
        music: obj(m, "music").map(|x| DynMusic {
            id: int(x, "id"),
            title: string(x, "title"),
            cover: string(x, "cover"),
            label: string(x, "label"),
            jump_url: string(x, "jump_url"),
        }),
        medialist: obj(m, "medialist").map(|x| DynMedialist {
            id: string(x, "id").or_else(|| int(x, "id").map(|i| i.to_string())),
            title: string(x, "title"),
            sub_title: string(x, "sub_title"),
            cover: string(x, "cover"),
            jump_url: string(x, "jump_url"),
            badge: badge(x),
        }),
        subscription_live: obj(m, "subscription_new")
            .and_then(|s| obj(s, "live_rcmd"))
            .and_then(parse_live_play),
        blocked: obj(m, "blocked").map(parse_blocked),
    }
}

fn desc_text(v: &Value, key: &str) -> Option<String> {
    obj(v, key).and_then(|d| string(d, "text"))
}

fn button_text(v: &Value) -> Option<String> {
    obj(v, "button").and_then(|b| {
        string(b, "text").or_else(|| obj(b, "jump_style").and_then(|j| string(j, "text")))
    })
}

fn parse_additional(a: &Value) -> DynAdditional {
    let type_name = string(a, "type");
    DynAdditional {
        kind: type_name
            .as_deref()
            .map(AdditionalType::parse)
            .unwrap_or_default(),
        type_name,
        vote: obj(a, "vote").map(|v| AddVote {
            vote_id: int(v, "vote_id"),
            title: non_empty(v, "title").or_else(|| non_empty(v, "desc")),
            join_num: int(v, "join_num"),
        }),
        ugc: obj(a, "ugc").map(|u| AddUgc {
            title: string(u, "title"),
            cover: string(u, "cover"),
            desc_second: string(u, "desc_second"),
            jump_url: string(u, "jump_url"),
        }),
        reserve: obj(a, "reserve").map(|r| {
            let button = obj(r, "button");
            AddReserve {
                rid: int(r, "rid"),
                title: string(r, "title"),
                state: int(r, "state"),
                reserve_total: int(r, "reserve_total"),
                desc1: desc_text(r, "desc1"),
                desc2: desc_text(r, "desc2"),
                desc3: desc_text(r, "desc3"),
                desc3_jump_url: obj(r, "desc3").and_then(|d| string(d, "jump_url")),
                has_button: button.is_some(),
                button_status: button.and_then(|b| int(b, "status")),
                button_type: button.and_then(|b| int(b, "type")),
                check_text: button
                    .and_then(|b| obj(b, "check"))
                    .and_then(|c| string(c, "text"))
                    .unwrap_or_else(|| "已预约".to_owned()),
                uncheck_text: button
                    .and_then(|b| obj(b, "uncheck"))
                    .and_then(|c| string(c, "text"))
                    .unwrap_or_else(|| "预约".to_owned()),
                disable: button
                    .and_then(|b| obj(b, "uncheck"))
                    .and_then(|c| int(c, "disable")),
                jump_text: button
                    .and_then(|b| obj(b, "jump_style"))
                    .and_then(|j| string(j, "text")),
                jump_url: button.and_then(|b| string(b, "jump_url")),
            }
        }),
        goods: obj(a, "goods")
            .map(|g| {
                array(g, "items")
                    .map(|i| AddGoodsItem {
                        name: string(i, "name"),
                        cover: string(i, "cover"),
                        price: string(i, "price"),
                        jump_desc: string(i, "jump_desc"),
                        jump_url: string(i, "jump_url"),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        upower_lottery: obj(a, "upower_lottery").map(|u| AddUpowerLottery {
            title: string(u, "title"),
            desc: desc_text(u, "desc"),
            hint: desc_text(u, "hint"),
            jump_url: string(u, "jump_url"),
            button_text: button_text(u),
        }),
        common: obj(a, "common")
            .filter(|c| c.get("sub_type").and_then(Value::as_str) != Some("game"))
            .map(|c| AddCommon {
                title: string(c, "title"),
                cover: string(c, "cover"),
                desc1: string(c, "desc1"),
                desc2: string(c, "desc2"),
                jump_url: string(c, "jump_url"),
                button_text: button_text(c),
            }),
        match_card: obj(a, "match").map(|m| {
            let info = obj(m, "match_info");
            let team = |key: &str, field: &str| {
                info.and_then(|i| obj(i, key))
                    .and_then(|t| string(t, field))
            };
            AddMatch {
                title: info.and_then(|i| string(i, "title")),
                sub_title: info.and_then(|i| string(i, "sub_title")),
                center_top: info
                    .and_then(|i| i.get("center_top"))
                    .and_then(Value::as_array)
                    .map(|parts| {
                        parts
                            .iter()
                            .filter_map(|p| match p {
                                Value::String(s) => Some(s.clone()),
                                Value::Number(n) => Some(n.to_string()),
                                _ => None,
                            })
                            .collect::<Vec<_>>()
                            .join(" ")
                    })
                    .filter(|s| !s.is_empty()),
                center_bottom: info.and_then(|i| string(i, "center_bottom")),
                left_team: team("left_team", "name"),
                left_pic: team("left_team", "pic"),
                right_team: team("right_team", "name"),
                right_pic: team("right_team", "pic"),
                jump_url: string(m, "jump_url"),
                button_text: obj(m, "button").map(|b| {
                    obj(b, "jump_style")
                        .and_then(|j| string(j, "text"))
                        .unwrap_or_default()
                }),
                button_jump_url: obj(m, "button").and_then(|b| string(b, "jump_url")),
            }
        }),
    }
}

// ======================================== 取值小工具

pub(crate) fn obj<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v.get(key).filter(|x| x.is_object())
}

pub(crate) fn array<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    v.get(key)
        .and_then(Value::as_array)
        .map(|a| a.iter())
        .into_iter()
        .flatten()
}

pub(crate) fn string(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn non_empty(v: &Value, key: &str) -> Option<String> {
    string(v, key).filter(|s| !s.is_empty())
}

/// 基线 `safeToInt`：整数、整数串、浮点（截断）都收。
pub(crate) fn int(v: &Value, key: &str) -> Option<i64> {
    match v.get(key)? {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use bili_domain::dyn_card::{DynFilterSettings, DynOpenKind, open_target, unfold_range};

    const RAW: &str = include_str!("../tests/fixtures/dyn_feed/feed_all.raw.json");
    const EXPECTED: &str = include_str!("../tests/fixtures/dyn_feed/feed_all.expected.json");

    #[test]
    fn golden_parse() {
        let page = parse_feed_all(RAW).unwrap();
        let got = serde_json::to_value(&page).unwrap();
        let want: Value = serde_json::from_str(EXPECTED).unwrap();
        if got != want {
            panic!(
                "解析结果与 golden 不符；实际:\n{}",
                serde_json::to_string_pretty(&got).unwrap()
            );
        }
    }

    #[test]
    fn fixture_types_cover_issue_list() {
        let page = parse_feed_all(RAW).unwrap();
        let kinds: Vec<DynType> = page.items.iter().map(|c| c.kind).collect();
        for k in [
            DynType::Forward,
            DynType::Av,
            DynType::Draw,
            DynType::Word,
            DynType::Article,
            DynType::LiveRcmd,
            DynType::PgcUnion,
            DynType::UgcSeason,
            DynType::CoursesSeason,
            DynType::Medialist,
            DynType::SubscriptionNew,
        ] {
            assert!(kinds.contains(&k), "fixture 缺 {k:?}");
        }
    }

    #[test]
    fn fixture_filter_and_fold() {
        let page = parse_feed_all(RAW).unwrap();
        // 带货 + 屏蔽词 + 临时屏蔽。
        let settings = DynFilterSettings {
            ban_word: "抽奖".to_owned(),
            anti_goods: true,
            temp_banned: vec![20_000_003],
        };
        let filter = DynFeedFilter::compile(&settings, DynTab::All).unwrap();
        let ids: Vec<_> = page
            .items
            .iter()
            .filter(|c| filter.removes(c))
            .filter_map(|c| c.id_str.clone())
            .collect();
        assert_eq!(
            ids,
            [
                "1000000000000000003",
                "1000000000000000004",
                "1000000000000000011"
            ]
        );

        let fold_at = page.items.iter().position(|c| c.fold.is_some()).unwrap();
        let fold = page.items[fold_at].fold.as_ref().unwrap();
        let range = unfold_range(fold_at, fold.ids.len(), page.items.len());
        assert!(range.clone().all(|i| page.items[i].is_hidden()));
    }

    #[test]
    fn fixture_open_targets() {
        let page = parse_feed_all(RAW).unwrap();
        let kinds: Vec<DynOpenKind> = page
            .items
            .iter()
            .map(|c| open_target(&c.open_input(false), false).kind)
            .collect();
        let want = include_str!("../tests/fixtures/dyn_feed/open_kinds.txt");
        let got: Vec<String> = kinds.iter().map(|k| format!("{k:?}")).collect();
        assert_eq!(got.join("\n"), want.trim());
    }

    #[test]
    fn no_data_code_and_message() {
        let err = parse_feed_all(r#"{"code":4101132,"message":"x"}"#).unwrap_err();
        assert_eq!(err.detail(), "没有数据");
        assert_eq!(err.code(), Some(4_101_132));
        let err = parse_feed_all(r#"{"code":-101,"message":"账号未登录"}"#).unwrap_err();
        assert_eq!(err.detail(), "账号未登录");
        assert_eq!(err.kind(), ErrorKind::Auth);
    }

    #[test]
    fn orig_recursion_stops_at_one_level() {
        let raw = r#"{"id_str":"1","type":"DYNAMIC_TYPE_FORWARD","orig":{"id_str":"2","type":"DYNAMIC_TYPE_FORWARD","orig":{"id_str":"3"}}}"#;
        let card = parse_card(&serde_json::from_str(raw).unwrap());
        let orig = card.orig.unwrap();
        assert_eq!(orig.id_str.as_deref(), Some("2"));
        assert!(orig.orig.is_none());
    }

    struct Pages {
        bodies: std::sync::Mutex<Vec<String>>,
        urls: std::sync::Mutex<Vec<String>>,
    }

    impl HttpTransport for Pages {
        async fn get(
            &self,
            request: crate::http::HttpGet,
        ) -> Result<crate::http::HttpResponse, DomainError> {
            self.urls.lock().unwrap().push(request.url);
            let body = self.bodies.lock().unwrap().remove(0);
            Ok(crate::http::HttpResponse { status: 200, body })
        }

        async fn post(
            &self,
            _request: crate::http::HttpPost,
        ) -> Result<crate::http::HttpResponse, DomainError> {
            Err(DomainError::new(ErrorKind::Protocol, "不该发 POST"))
        }
    }

    fn page_body(id: &str, mid: i64, offset: &str, has_more: bool) -> String {
        format!(
            r#"{{"code":0,"data":{{"has_more":{has_more},"offset":"{offset}","items":[{{"id_str":"{id}","type":"DYNAMIC_TYPE_WORD","modules":{{"module_author":{{"mid":{mid}}}}}}}]}}}}"#
        )
    }

    #[test]
    fn auto_continue_when_page_filtered_out() {
        let t = Pages {
            bodies: std::sync::Mutex::new(vec![
                page_body("1", 7, "o1", true),
                page_body("2", 8, "o2", true),
            ]),
            urls: std::sync::Mutex::new(vec![]),
        };
        let ctx = RequestContext {
            base_url: "https://api.example.invalid".to_owned(),
            cookie: None,
            csrf: None,
            headers: vec![],
            timeout: std::time::Duration::from_secs(1),
        };
        let filter = DynFeedFilter::compile(
            &DynFilterSettings {
                temp_banned: vec![7],
                ..Default::default()
            },
            DynTab::All,
        )
        .unwrap();
        let out = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(fetch_feed_all(&t, &ctx, DynTab::All, None, None, &filter))
            .unwrap();
        assert_eq!(out.page.items.len(), 1);
        assert_eq!(out.page.items[0].id_str.as_deref(), Some("2"));
        assert_eq!(out.raw_items.len(), 1);
        assert!(out.raw_items[0].contains("\"id_str\":\"2\""));
        assert_eq!(out.page.offset.as_deref(), Some("o2"));
        let urls = t.urls.lock().unwrap();
        assert_eq!(urls.len(), 2);
        assert!(urls[1].contains("offset=o1"));
    }

    #[test]
    fn request_query() {
        let r = feed_all_request(DynTab::Up, Some(5), Some("o"));
        assert_eq!(r.path, FEED_ALL_PATH);
        assert_eq!(r.query[0], ("host_mid".to_owned(), "5".to_owned()));
    }
}
