//! 动态设置（#621，对应基线 `v0.1.0:lib/pages/setting/models/dyn_settings.dart`）。
//!
//! 项的有无、顺序、默认值照基线。改了之后在哪里生效：
//!
//! - 检查未读动态与周期：`dyn_feed::check_unread`（回到首页时按周期取；启动与
//!   换账号时总取一次，同基线 `MainController`）；
//! - 动态关键词过滤、屏蔽带货动态：关注动态流、空间动态、我的动态、空间搜索
//!   动态每次取数现读（`Settings::dyn_filter`）；
//! - 争议信息、互动内容：之后摆出来的卡片（`dyn_feed::row`）；
//! - 详情页底部操作栏：打开动态 / 专栏详情时读；
//! - 默认动态类型：下次启动进动态页时的标签（基线 `DynamicsController`
//!   建出来时读一次）；
//! - 发布 / 转发反诈：`antifraud.rs`（#612）。

use bili_domain::settings::control;

use super::item::{Item, Kind};
use super::{Dialog, render, set_input, toast, with_state};

const KEY_CHECK: &str = "checkDynamic";
const KEY_PERIOD: &str = "dynamicPeriod";

fn switch(key: &'static str) -> Kind {
    Kind::Switch { key, split: None }
}

/// 「动态展示」的选项（基线 `DynamicsTabType.values.take(4)`）。
const TABS: [&str; 4] = ["全部", "投稿", "番剧", "专栏"];

/// 「检查未读动态」整行：弹检查周期输入框（基线 `_showDynDialog`）。
fn ask_period() {
    let Some(v) = with_state(|s| s.store.settings().int(KEY_PERIOD)) else {
        return;
    };
    set_input(&v.to_string());
    open_period();
}

fn open_period() {
    with_state(|s| {
        s.dialog = Dialog::Prompt {
            title: "检查周期".to_owned(),
            text: String::new(),
            hint: "",
            suffix: "min",
            on_ok: period_ok,
            extra: None,
        };
    });
    render();
}

/// 「确定」：`int.parse` 失败时提示、框不关；成功后不提示（同基线）。
fn period_ok(text: String) {
    let Some(v) = control::parse_custom_int(&text) else {
        toast("请输入有效的数字");
        open_period();
        return;
    };
    super::set_setting(KEY_PERIOD, v);
}

pub fn items() -> Vec<Item> {
    vec![
        Item::new(
            "检查未读动态",
            Kind::Switch {
                key: KEY_CHECK,
                split: Some(ask_period),
            },
        )
        .subtitle("点击设置检查周期(min)"),
        Item::new("显示动态警告/争议信息", switch("showDynDispute")),
        Item::new(
            "动态关键词过滤",
            Kind::Text {
                key: "banWordForDyn",
                hint: "",
                scope: "",
            },
        ),
        Item::new("发布/转发动态反诈", switch("enableCreateDynAntifraud"))
            .subtitle("发布/转发动态后检查动态是否可见"),
        Item::new("屏蔽带货动态", switch("antiGoodsDyn")),
        Item::new("动态/专栏详情页展示底部操作栏", switch("showDynActionBar")),
        Item::new(
            "动态展示",
            Kind::Popup {
                key: "defaultDynamicType",
                labels: &TABS,
            },
        ),
        Item::new("显示动态互动内容", switch("showDynInteraction"))
            .subtitle("开启后则在动态卡片底部显示互动内容（如关注的人点赞、热评等）"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use bili_domain::settings::{HostPlatform, Settings};

    #[test]
    fn order_and_defaults_follow_baseline() {
        let titles: Vec<_> = items().iter().map(|it| it.title).collect();
        assert_eq!(
            titles,
            [
                "检查未读动态",
                "显示动态警告/争议信息",
                "动态关键词过滤",
                "发布/转发动态反诈",
                "屏蔽带货动态",
                "动态/专栏详情页展示底部操作栏",
                "动态展示",
                "显示动态互动内容",
            ]
        );
        let s = Settings::new(HostPlatform::current());
        assert!(s.bool(KEY_CHECK));
        assert_eq!(s.int(KEY_PERIOD), 5);
        assert!(!s.bool("showDynDispute"));
        assert!(s.bool("showDynActionBar"));
        assert!(s.bool("showDynInteraction"));
        assert_eq!(s.int("defaultDynamicType"), 0);
    }
}
