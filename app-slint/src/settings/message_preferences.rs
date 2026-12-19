//! 消息标记与展示偏好；与私信页的服务器推送设置分开。

use bili_domain::settings::Settings;

use super::dynamics::BADGE_MODES;
use super::item::{Item, Kind};

const MSG_TYPES: [&str; 5] = ["私信", "回复我的", "@我", "收到的赞", "系统通知"];

fn msg_types_subtitle(s: &Settings) -> String {
    let names: Vec<&str> = s
        .msg_unread_types()
        .indices()
        .into_iter()
        .filter_map(|i| MSG_TYPES.get(i).copied())
        .collect();
    format!("当前消息类型：{}", names.join("、"))
}

pub fn items() -> Vec<Item> {
    vec![
        Item::new(
            "消息未读标记",
            Kind::Popup {
                key: "msgBadgeMode",
                labels: &BADGE_MODES,
            },
        )
        .on_change(crate::whisper::badge_settings_changed),
        Item::new(
            "消息未读类型",
            Kind::MultiSelect {
                key: "msgUnReadTypeV2",
                labels: &MSG_TYPES,
            },
        )
        .subtitle_with(msg_types_subtitle)
        .read_list(|s| s.msg_unread_types().indices())
        .toast("设置成功")
        .on_change(crate::whisper::badge_settings_changed),
        Item::new(
            "消息页禁用\"收到的赞\"功能",
            Kind::Switch {
                key: "disableLikeMsg",
                split: None,
            },
        )
        .subtitle("禁止打开入口，降低网络社交依赖"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use bili_domain::settings::HostPlatform;

    #[test]
    fn unread_type_preserves_selection_and_subtitle() {
        let mut s = Settings::new(HostPlatform::current());
        assert_eq!(
            msg_types_subtitle(&s),
            "当前消息类型：私信、回复我的、@我、收到的赞、系统通知"
        );
        s.set("msgUnReadTypeV2", vec![1_i64, 4]).ok();
        assert_eq!(msg_types_subtitle(&s), "当前消息类型：回复我的、系统通知");
    }
}
