//! 弹幕设置（#620，对应基线 `v0.1.0:lib/pages/setting/models/dm_settings.dart`）。
//!
//! 项的有无、顺序、默认值照基线：弹幕开关、启用点击弹幕（只在手机上有）、弹幕
//! 行高、显示会员彩色弹幕、合并弹幕；#971 增加服务端人像遮罩开关。末尾多一行「弹幕屏蔽」进弹幕屏蔽页
//! （[`super::dm_block`]）：基线只能从视频页的菜单进，Slint 的视频页还没有那个
//! 菜单，这里补一个入口（#620 范围写明的）。
//!
//! 改了之后在哪生效：都在开下一个视频 / 进直播间时读（[`crate::danmaku`]），同
//! 基线（播放器控制器建出来时读一次）；人像遮罩开关立即生效。「启用点击弹幕」与「显示会员彩色弹幕」
//! 只存设置：Slint 的弹幕层还没有点击菜单与渐变彩色弹幕。

use bili_domain::settings::{SettingValue, control};

use super::item::{Item, Kind};

const MOBILE: bool = cfg!(any(target_os = "android", target_os = "ios"));

fn line_height(text: &str) -> Result<Option<SettingValue>, String> {
    control::danmaku_line_height(text)
        .map(|v| Some(SettingValue::Double(v)))
        .ok_or_else(|| "请输入有效的数字".to_owned())
}

fn switch(key: &'static str) -> Kind {
    Kind::Switch { key, split: None }
}

pub fn items() -> Vec<Item> {
    let mut items =
        vec![Item::new("弹幕开关", switch("enableShowDanmaku")).subtitle("是否展示弹幕")];
    if MOBILE {
        items.push(
            Item::new("启用点击弹幕", switch("enableTapDm"))
                .subtitle("点击弹幕悬停，支持点赞、复制、举报操作"),
        );
    }
    items.extend([
        Item::new(
            "弹幕行高",
            Kind::Input {
                key: "danmakuLineHeight",
                dialog_title: "弹幕行高",
                suffix: "",
                initial: |s| control::decimal_text(s.double("danmakuLineHeight")),
                parse: line_height,
            },
        )
        .subtitle("默认1.6")
        .trailing(|s| control::decimal_text(s.double("danmakuLineHeight"))),
        Item::new("智能防挡弹幕", switch("portraitDanmakuMask"))
            .subtitle("有服务端人像数据时遮蔽人物区域，立即生效")
            .on_change(crate::danmaku::refresh_mask),
        Item::new("显示会员彩色弹幕", switch("showVipDanmaku")),
        Item::new("合并弹幕", switch("mergeDanmaku")).subtitle("合并一段时间内获取到的相同弹幕"),
        Item::new(
            "弹幕屏蔽",
            Kind::Normal {
                tap: Some(super::dm_block::open),
            },
        )
        .subtitle("关键词、正则、用户，云端同步"),
    ]);
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_follows_baseline() {
        let titles: Vec<_> = items().iter().map(|it| it.title).collect();
        let mut want = vec!["弹幕开关"];
        if MOBILE {
            want.push("启用点击弹幕");
        }
        want.extend([
            "弹幕行高",
            "智能防挡弹幕",
            "显示会员彩色弹幕",
            "合并弹幕",
            "弹幕屏蔽",
        ]);
        assert_eq!(titles, want);
    }

    #[test]
    fn line_height_input() {
        assert_eq!(line_height("0.3"), Ok(Some(SettingValue::Double(1.0))));
        assert!(line_height("x").is_err());
    }
}
