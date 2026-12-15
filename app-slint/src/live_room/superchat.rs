//! 直播间③（#568）：醒目留言卡片的摆放与剪贴板文案。
//!
//! 对应基线 `v0.1.0:lib/pages/live_room/superchat/superchat_card.dart` 的 `_build` /
//! `_showMenu`。显示方式、倒计时、到期与全屏浮层的寿命都在
//! `bili_core::live_message`（#565）；这里只把一条 [`LiveSuperChat`] 摆成
//! [`LiveScCard`]。状态（列表、浮层、计时）在上一级 `live_room.rs`。

use bili_core::display_format;
use bili_core::image_url;
use bili_core::live_message::SuperChatCountdown;
use bili_domain::live_danmaku::{LiveSuperChat, LiveSuperChatUser};
use slint::{Color, Image, SharedString};

use crate::LiveScCard;
use crate::slots::SlotList;

/// `#rrggbb` → 颜色（基线 `ColourUtils.parseColor`，补不透明）。基线解析失败时
/// 整张卡抛异常不显示；这里退回 `fallback`，免得一条坏数据弄丢整张卡。
fn color(raw: &str, fallback: Color) -> Color {
    bili_domain::article::parse_hex_color(raw).map_or(fallback, |argb| {
        let [a, r, g, b] = argb.to_be_bytes();
        Color::from_argb_u8(a, r, g, b)
    })
}

fn thumb(url: Option<&str>) -> String {
    url.filter(|u| !u.is_empty())
        .map(|u| image_url::thumbnail(u, image_url::DEFAULT_QUALITY))
        .unwrap_or_default()
}

/// 卡片要加载的图：头像、头像框、右上角背景图（已转缩略图地址；没有的是空串）。
pub(super) fn image_urls(sc: &LiveSuperChat) -> [String; 3] {
    [
        thumb(Some(&sc.user_info.face)),
        thumb(sc.user_info.face_frame.as_deref()),
        thumb(sc.background_image.as_deref()),
    ]
}

/// 一条醒目留言 → 卡片。`countdown` 是 `super_chat_countdown` 的结果：还在倒计时
/// 时右侧显示剩余秒数；常驻（以及刚建出来就已到期）时价格那一行右边显示开始时间
/// （基线 `remains == null` 的分支）。
pub(super) fn card(
    sc: &LiveSuperChat,
    countdown: SuperChatCountdown,
    utc_offset: i64,
    image: impl Fn(&str) -> Option<Image>,
) -> LiveScCard {
    let [face_url, frame_url, bg_url] = image_urls(sc);
    let bottom = color(
        &sc.background_bottom_color,
        Color::from_rgb_u8(0x2A, 0x60, 0xB2),
    );
    let (medal_name, medal_level, medal_bg, medal_fg) = super::medal(sc.medal.as_ref());
    let (remains, time) = match countdown {
        SuperChatCountdown::Remaining(n) => (n.to_string(), String::new()),
        SuperChatCountdown::Persistent | SuperChatCountdown::Expired => (
            String::new(),
            display_format::full_date_seconds(sc.start_time, utc_offset),
        ),
    };
    LiveScCard {
        uname: sc.user_info.uname.clone().into(),
        name_color: color(&sc.user_info.name_color, Color::from_rgb_u8(0, 0, 0)),
        price: format!("￥{}", sc.price).into(),
        remains: remains.into(),
        time: time.into(),
        message: sc.message.clone().into(),
        bg: color(&sc.background_color, Color::from_rgb_u8(0xED, 0xF5, 0xFF)),
        bottom,
        msg_color: color(&sc.message_font_color, Color::from_rgb_u8(0xFF, 0xFF, 0xFF)),
        face: image(&face_url).unwrap_or_default(),
        frame: image(&frame_url).unwrap_or_default(),
        has_frame: !frame_url.is_empty(),
        bg_image: image(&bg_url).unwrap_or_default(),
        face_url: face_url.into(),
        frame_url: frame_url.into(),
        bg_url: bg_url.into(),
        medal_name: medal_name.into(),
        medal_level: medal_level.into(),
        medal_bg,
        medal_fg,
    }
}

/// 只改倒计时那两格（每秒一次，不重建整张卡）。
pub(super) fn set_countdown(
    card: &mut LiveScCard,
    sc: &LiveSuperChat,
    countdown: SuperChatCountdown,
    utc_offset: i64,
) -> bool {
    let (remains, time) = match countdown {
        SuperChatCountdown::Remaining(n) => {
            (SharedString::from(n.to_string()), SharedString::new())
        }
        SuperChatCountdown::Persistent | SuperChatCountdown::Expired => (
            SharedString::new(),
            display_format::full_date_seconds(sc.start_time, utc_offset).into(),
        ),
    };
    if card.remains == remains && card.time == time {
        return false;
    }
    card.remains = remains;
    card.time = time;
    true
}

/// 图加载好了：这张卡用到它就换上，返回有没有改。醒目留言页、聊天区里夹着的
/// 醒目留言行与全屏浮层共用。
pub(super) fn paint_card(card: &mut LiveScCard, url: &str, image: &Image) -> bool {
    let mut changed = false;
    if card.face_url == url {
        card.face = image.clone();
        changed = true;
    }
    if card.frame_url == url {
        card.frame = image.clone();
        changed = true;
    }
    if card.bg_url == url {
        card.bg_image = image.clone();
        changed = true;
    }
    changed
}

pub(super) fn paint_model(model: &SlotList<LiveScCard>, url: &str, image: &Image) {
    for i in 0..model.row_count() {
        if let Some(mut card) = model.row_data(i)
            && paint_card(&mut card, url, image)
        {
            model.set_row_data(i, card);
        }
    }
}

/// 「复制 SC 信息」（基线 `Utils.jsonEncoder`：四空格缩进，字段顺序照抄）。
/// 给人看的剪贴板文案，同其他文案留在宿主。
pub(super) fn info_json(sc: &LiveSuperChat) -> String {
    #[derive(serde::Serialize)]
    struct User<'a> {
        face: &'a str,
        face_frame: Option<&'a str>,
        uname: &'a str,
        name_color: &'a str,
    }
    #[derive(serde::Serialize)]
    struct Medal<'a> {
        name: Option<&'a str>,
        level: Option<i64>,
        id: Option<i64>,
        ruid: Option<i64>,
        color_start: Option<&'a str>,
        color_text: Option<&'a str>,
    }
    #[derive(serde::Serialize)]
    struct Info<'a> {
        id: i64,
        uid: i64,
        message: &'a str,
        price: i64,
        room_id: i64,
        background_image: Option<&'a str>,
        background_color: &'a str,
        background_bottom_color: &'a str,
        background_price_color: &'a str,
        message_font_color: &'a str,
        start_time: i64,
        end_time: i64,
        token: &'a str,
        ts: i64,
        user_info: User<'a>,
        #[serde(skip_serializing_if = "Option::is_none")]
        medal: Option<Medal<'a>>,
    }
    let info = Info {
        id: sc.id,
        uid: sc.uid,
        message: &sc.message,
        price: sc.price,
        room_id: sc.room_id,
        background_image: sc.background_image.as_deref(),
        background_color: &sc.background_color,
        background_bottom_color: &sc.background_bottom_color,
        background_price_color: &sc.background_price_color,
        message_font_color: &sc.message_font_color,
        start_time: sc.start_time,
        end_time: sc.end_time,
        token: &sc.token,
        ts: sc.ts,
        user_info: User {
            face: &sc.user_info.face,
            face_frame: sc.user_info.face_frame.as_deref(),
            uname: &sc.user_info.uname,
            name_color: &sc.user_info.name_color,
        },
        medal: sc.medal.as_ref().map(|m| Medal {
            name: m.name.as_deref(),
            level: m.level,
            id: m.id,
            ruid: m.ruid,
            color_start: m.color_start.as_deref(),
            color_text: m.color_text.as_deref(),
        }),
    };
    let mut out = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
    let mut ser = serde_json::Serializer::with_formatter(&mut out, formatter);
    if serde::Serialize::serialize(&info, &mut ser).is_err() {
        return String::new();
    }
    String::from_utf8(out).unwrap_or_default()
}

/// 调试出图用的一条假留言（基线 `LiveSuperChatState.random`，只在调试版的
/// 「add superchat」按钮里用）。`seq` 让每条的 id 不同。
pub(super) fn demo(seq: i64, room_id: i64, now: i64) -> LiveSuperChat {
    LiveSuperChat {
        id: -seq,
        uid: 0,
        price: 66,
        background_image: None,
        background_color: "#EDF5FF".to_owned(),
        background_bottom_color: "#2A60B2".to_owned(),
        background_price_color: "#7497CD".to_owned(),
        message_font_color: "#FFFFFF".to_owned(),
        start_time: now,
        end_time: now + 5,
        message: "这是一条用于预览的醒目留言。".to_owned(),
        token: String::new(),
        ts: now,
        user_info: LiveSuperChatUser {
            face: String::new(),
            face_frame: None,
            uname: "UNAME".to_owned(),
            name_color: "#000000".to_owned(),
        },
        medal: Some(bili_domain::live::LiveMedal {
            name: Some("Medal".to_owned()),
            level: Some(seq % 40),
            id: Some(123),
            ruid: Some(456),
            color_start: Some("#4C7DFF99".to_owned()),
            color_text: Some("#FFFFFF".to_owned()),
        }),
        room_id,
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)] // 前提不成立时就该崩掉并指出原因
mod tests {
    use super::*;

    #[test]
    fn info_json_keeps_the_baseline_order_and_indent() {
        let mut sc = demo(1, 9, 1_700_000_000);
        sc.medal = None;
        let json = info_json(&sc);
        assert!(json.starts_with("{\n    \"id\": -1,\n    \"uid\": 0,\n    \"message\""));
        let keys: Vec<usize> = [
            "\"room_id\"",
            "\"background_image\"",
            "\"message_font_color\"",
            "\"token\"",
            "\"user_info\"",
            "\"face_frame\"",
        ]
        .iter()
        .map(|k| json.find(k).expect("字段缺失"))
        .collect();
        assert!(keys.windows(2).all(|w| w[0] < w[1]));
        assert!(json.contains("\"background_image\": null"));
        // 没有勋章时不写这一项（基线 `if (item.data.medal case final medal?)`）。
        assert!(!json.contains("\"medal\""));
    }

    #[test]
    fn card_shows_countdown_or_start_time_like_the_baseline() {
        let sc = demo(2, 9, 1_700_000_000);
        let c = card(&sc, SuperChatCountdown::Remaining(4), 0, |_| None);
        assert_eq!((c.remains.as_str(), c.time.as_str()), ("4", ""));
        assert_eq!(c.price.as_str(), "￥66");
        assert_eq!(c.bottom, Color::from_rgb_u8(0x2A, 0x60, 0xB2));
        let c = card(&sc, SuperChatCountdown::Persistent, 0, |_| None);
        assert_eq!(c.remains.as_str(), "");
        assert_eq!(c.time.as_str(), "2023-11-14 22:13:20");
        // 坏颜色退回默认，不丢卡。
        let mut bad = sc;
        bad.background_bottom_color = "red".to_owned();
        let c = card(&bad, SuperChatCountdown::Persistent, 0, |_| None);
        assert_eq!(c.bottom, Color::from_rgb_u8(0x2A, 0x60, 0xB2));
    }
}
