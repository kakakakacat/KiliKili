//! 评论设置（#621，对应基线 `v0.1.0:lib/pages/setting/models/reply_settings.dart`）。
//!
//! 项的有无、顺序、默认值照基线；「使用『哔哩发评反诈』检查评论」只在 Android 上有。
//!
//! 改了之后在哪里生效（同基线，都是之后的请求 / 下一次打开）：
//!
//! - 过滤（带货、@ 数量、只含 @、复制简介、关键词）：评论区每次取数现读
//!   （`blacklist::reply_filter_settings` → `Settings::reply_filter`）；
//! - 评论折叠行数、评论区搜索关键词、评论 / 楼中楼排序：评论区换一个评论区或
//!   打开一楼时读（`reply.rs`）；
//! - 显示视频评论、默认展示评论区：打开视频详情时读（`detail.rs`）；
//! - 记录评论：`my_reply.rs`（重启生效）；发评反诈：`antifraud.rs`（#612）。
//!
//! 只存设置、Slint 还没有对应界面的：「显示番剧评论」（还没有番剧详情页）、
//! 「线程式评论折叠阈值」（还没有楼中楼的树状视图）。

use bili_domain::settings::{SettingValue, Settings, control};

use super::item::{Item, Kind};

const ANDROID: bool = cfg!(target_os = "android");

fn switch(key: &'static str) -> Kind {
    Kind::Switch { key, split: None }
}

/// 评论 / 楼中楼排序的选项（基线 `ReplySortType.values.take(2)` 的 `label`）。
const SORT: [&str; 2] = ["按时间", "按热度"];

/// 「评论折叠行数」（基线 `_showReplyLengthDialog`：只收数字，`int.parse` 失败
/// 提示、框不关；0 也照存，读的时候算不折叠）。
fn reply_length(text: &str) -> Result<Option<SettingValue>, String> {
    control::parse_custom_int(text)
        .map(|v| Some(SettingValue::Int(v)))
        .ok_or_else(|| "请输入有效的数字".to_owned())
}

/// 「屏蔽评论@数量」（基线 `_showReplyAtBlockDialog`）：大于 0 存，0 等同「禁用」
/// （删掉这一项）。
fn at_count(text: &str) -> Result<Option<SettingValue>, String> {
    let v = control::parse_custom_int(text).ok_or_else(|| "请输入有效的数字".to_owned())?;
    Ok((v > 0).then_some(SettingValue::Int(v)))
}

fn at_count_subtitle(s: &Settings) -> String {
    s.opt_int("blockReplyAtCount")
        .map_or_else(|| "禁用".to_owned(), |n| format!("屏蔽{n}个@及以上的评论"))
}

pub fn items() -> Vec<Item> {
    let mut items = vec![
        Item::new("显示视频评论", switch("showVideoReply")),
        Item::new("显示番剧评论", switch("showBangumiReply")),
        Item::new(
            "评论折叠行数",
            Kind::Input {
                key: "replyLengthLimit",
                dialog_title: "评论折叠行数",
                suffix: "行",
                initial: |s| s.int("replyLengthLimit").to_string(),
                parse: reply_length,
            },
        )
        .subtitle("0行为不折叠")
        // 基线显示的是「折叠到几行」（0 时是 null）；这里直接显示存的数。
        .trailing(|s| format!("{}行", s.int("replyLengthLimit"))),
        Item::new("记录评论", switch("saveReply")),
        Item::new("发评反诈", switch("enableCommAntifraud")).subtitle("发送评论后检查评论是否可见"),
    ];
    if ANDROID {
        items.push(Item::new(
            "使用「哔哩发评反诈」检查评论",
            switch("biliSendCommAntifraud"),
        ));
    }
    items.extend([
        Item::new("屏蔽带货评论", switch("antiGoodsReply")),
        Item::new(
            "屏蔽评论@数量",
            Kind::Input {
                key: "blockReplyAtCount",
                dialog_title: "屏蔽@的数量",
                suffix: "",
                initial: |s| {
                    s.opt_int("blockReplyAtCount")
                        .map(|n| n.to_string())
                        .unwrap_or_default()
                },
                parse: at_count,
            },
        )
        .subtitle_with(at_count_subtitle)
        .remove_button("禁用"),
        Item::new("屏蔽只包含@的评论", switch("blockAtOnlyReply")),
        Item::new("屏蔽复制简介评论", switch("filterIntro")),
        Item::new(
            "评论关键词过滤",
            Kind::Text {
                key: "banWordForReply",
                hint: "",
                scope: "",
            },
        ),
        Item::new(
            "线程式评论折叠阈值",
            Kind::Slider {
                key: "foldDepth",
                divisions: Some(19),
                precise: 0,
                suffix: "",
            },
        )
        .subtitle_with(|s| format!("当前：「{}」，0为不折叠", s.int("foldDepth"))),
        Item::new("评论区搜索关键词", switch("enableWordRe")).subtitle("展示评论区搜索关键词"),
        Item::new("默认展示评论区", switch("defaultShowComment"))
            .subtitle("在视频详情页默认切换至评论区页（仅Tab型布局）"),
        Item::new(
            "评论展示",
            Kind::Popup {
                key: "replySortType",
                labels: &SORT,
            },
        ),
        Item::new(
            "楼中楼评论展示",
            Kind::Popup {
                key: "reply2SortType",
                labels: &SORT,
            },
        ),
    ]);
    items
}

#[cfg(test)]
mod tests {
    use super::*;
    use bili_domain::settings::HostPlatform;

    #[test]
    fn order_follows_baseline() {
        let titles: Vec<_> = items().iter().map(|it| it.title).collect();
        let mut want = vec![
            "显示视频评论",
            "显示番剧评论",
            "评论折叠行数",
            "记录评论",
            "发评反诈",
        ];
        if ANDROID {
            want.push("使用「哔哩发评反诈」检查评论");
        }
        want.extend([
            "屏蔽带货评论",
            "屏蔽评论@数量",
            "屏蔽只包含@的评论",
            "屏蔽复制简介评论",
            "评论关键词过滤",
            "线程式评论折叠阈值",
            "评论区搜索关键词",
            "默认展示评论区",
            "评论展示",
            "楼中楼评论展示",
        ]);
        assert_eq!(titles, want);
    }

    #[test]
    fn inputs_follow_baseline() {
        assert_eq!(reply_length("0"), Ok(Some(SettingValue::Int(0))));
        assert!(reply_length("x").is_err());
        assert_eq!(at_count("3"), Ok(Some(SettingValue::Int(3))));
        assert_eq!(at_count("0"), Ok(None));
        assert!(at_count("").is_err());
    }

    #[test]
    fn defaults_and_subtitles() {
        let mut s = Settings::new(HostPlatform::current());
        assert_eq!(at_count_subtitle(&s), "禁用");
        s.set("blockReplyAtCount", 4_i64).ok();
        assert_eq!(at_count_subtitle(&s), "屏蔽4个@及以上的评论");
        // 基线默认：评论按热度、楼中楼按时间。
        assert_eq!(s.int("replySortType"), 1);
        assert_eq!(s.int("reply2SortType"), 0);
    }
}
