//! 播放器设置（#618，对应 Flutter `lib/pages/setting/models/play_settings.dart`）。
//!
//! 设置项的有无、顺序、默认值、取值范围与平台显隐同基线。「倍速设置」与「全屏
//! SuperChat 设置」两个子页随 #619，这里先占位、点了提示。
//!
//! 改了之后在哪里生效：
//! - 双击快退/快进、左右侧滑动调节亮度/音量、中间滑动进出全屏、全屏手势反向、
//!   滑动快进/快退使用相对时长与时长：触屏手势每次按下时读
//!   （`player/gesture.rs`，规则 `bili_domain::player_gesture::GesturePrefs`）。
//! - 双击快进/快退时长：方向键与双击快退快进每一步读（`player::step_seek`）。
//! - 启用键盘控制：启动时与改了之后摆到播放器上（`player::apply_settings`）。
//! - 视频页显示相关视频、显示视频警告/争议信息：打开详情页时读（`detail.rs`）。
//! - SuperChat 显示类型：进直播间时读（`live_room.rs`）。
//! - 播放顺序：改了立刻换（`play_all::reload_repeat`），与播放列表面板里切的是
//!   同一项。
//!
//! 其余各项 Slint 宿主还没有对应的能力（截图、电量、画中画、后台播放、系统
//! 亮度、滚轮音量、超分辨率、音量均衡、高能进度条、缩略图预览、字幕偏好、
//! 横屏侧栏、自动进出全屏等），现在只存值，随对应功能接上；见 PR #618 的
//! 已知差异。
//!
//! 平台显隐（基线的平台分支）：「倾斜角度阈值」「音量均衡」在 Android 与调试
//! 构建；「调节系统亮度」「画中画不加载弹幕」只在 Android；「播放器音量」在
//! 移动端与调试构建，否则是「最高音量」；「最小化时暂停/还原时播放」只在桌面；
//! 「后台播放」「后台音频服务」只在移动端；「后台画中画」在 Android / iOS
//! （基线还要看系统支不支持画中画，Slint 没有画中画，按平台列出、只存值）。

use std::cell::RefCell;

use bili_domain::settings::{HostPlatform, SettingValue, Settings, control};

use super::item::{Item, Kind};
use super::{Dialog, render, set_input, toast, with_state};
use crate::play_all::REPEAT_LABELS;

/// 基线 `SuperResolutionType` 的名字。
const SUPER_RESOLUTION: [(i64, &str); 3] = [(0, "禁用"), (1, "效率"), (2, "画质")];

/// 基线 `SubtitlePrefType` 的说明。
const SUBTITLE_PREF: [(i64, &str); 4] = [
    (0, "默认不显示字幕"),
    (1, "优先选择非自动生成(ai)字幕"),
    (2, "跳过自动生成(ai)字幕，选择第一个可用字幕"),
    (3, "静音时等同第二项，非静音时等同第三项"),
];

/// 基线 `FullScreenMode` 的说明（`kScreenRatio = 1.2`）。
const FULLSCREEN_MODE: [(i64, &str); 6] = [
    (0, "按视频方向（默认）"),
    (1, "不改变当前方向"),
    (2, "强制竖屏"),
    (3, "强制横屏"),
    (4, "屏幕长宽比<1.2或为竖屏视频时竖屏，否则横屏"),
    (5, "忽略系统方向锁定，强制按重力转屏（仅安卓）"),
];

/// 基线 `SuperChatType` 的名字。
const SUPER_CHAT_TYPE: [&str; 3] = ["有效时间内显示", "常驻显示", "不显示"];

/// 基线 `BtmProgressBehavior` 的名字。
const BTM_PROGRESS: [&str; 4] = ["始终展示", "始终隐藏", "仅全屏时展示", "仅全屏时隐藏"];

fn label_of(choices: &[(i64, &'static str)], v: i64) -> &'static str {
    choices.iter().find(|c| c.0 == v).map_or("", |c| c.1)
}

fn switch(title: &'static str, key: &'static str) -> Item {
    Item::new(title, Kind::Switch { key, split: None })
}

/// 子页还没迁移过来的占位项（随 #619）。
fn todo_speed() {
    toast("「倍速设置」还没迁移到这个版本（#619）");
}

fn todo_fs_sc() {
    toast("「全屏 SuperChat 设置」还没迁移到这个版本（#619）");
}

/// 基线 `showVolumeDialog`：100%–300%，40 档，整数。
fn volume_slider(key: &'static str, scale: f64) -> Kind {
    Kind::RangeSlider {
        key,
        min: 100.0,
        max: 300.0,
        divisions: Some(40),
        precise: 0,
        suffix: "%",
        scale,
        store_precise: 2,
    }
}

/// 「双击快进/快退时长」与「滑动快进/快退时长」（基线
/// `getVideoFilterSelectModel(isFilter: false)`）。
fn seek_choice(key: &'static str, presets: &'static [i64], suffix: &'static str) -> Kind {
    Kind::CustomInt {
        key,
        presets,
        suffix,
        filter: false,
        scope: "",
    }
}

#[allow(clippy::too_many_lines)] // 一张平铺的设置项表
pub fn items() -> Vec<Item> {
    let p = HostPlatform::current();
    let desktop = !p.mobile;
    // 基线在建列表时按「滑动快进/快退使用相对时长」定后缀。
    let relative = crate::store::current_settings().bool("useRelativeSlide");
    let mut out = vec![
        Item::new(
            "倍速设置",
            Kind::Normal {
                tap: Some(todo_speed),
            },
        )
        .subtitle("设置视频播放速度"),
    ];
    if p.debug || p.android {
        out.push(
            Item::new(
                "倾斜角度阈值",
                Kind::Slider {
                    key: "angleDegrees",
                    divisions: Some(90),
                    precise: 0,
                    suffix: "°",
                },
            )
            .subtitle_with(|s| format!("当前:「{}°」", s.int("angleDegrees"))),
        );
        out.push(
            Item::new(
                "音量均衡",
                Kind::Normal {
                    tap: Some(|| ask_norm(false)),
                },
            )
            .subtitle_with(norm_subtitle),
        );
    }
    out.extend([
        Item::new(
            "超分辨率",
            Kind::Select {
                key: "superResolutionType",
                dialog_title: "超分辨率",
                choices: &SUPER_RESOLUTION,
                read: None,
            },
        )
        .subtitle_with(|s| {
            format!(
                "当前:「{}」\n默认设置对番剧生效, 其他视频默认关闭\n超分辨率需要启用硬件解码, 若启用硬件解码后仍然不生效, 尝试切换硬件解码器为 auto-copy",
                label_of(&SUPER_RESOLUTION, s.int("superResolutionType"))
            )
        }),
        switch("自动播放", "autoPlayEnable").subtitle("进入详情页自动播放"),
        switch("全屏显示锁定按钮", "showFsLockBtn"),
        switch("全屏显示截图按钮", "showFsScreenshotBtn"),
        switch("全屏显示电池电量", "showBatteryLevel"),
        switch("双击快退/快进", "enableQuickDouble")
            .subtitle("左侧双击快退/右侧双击快进，关闭则双击均为暂停/播放"),
        switch("左右侧滑动调节亮度/音量", "enableSlideVolumeBrightness"),
        switch("滚轮调节音量", "enableScrollVolume"),
    ]);
    if p.android {
        out.push(switch("调节系统亮度", "setSystemBrightness"));
    }
    out.extend([
        switch("中间滑动进入/退出全屏", "enableSlideFS"),
        switch("提前初始化播放器", "preInitPlayer").subtitle("相对减少手动播放加载时间"),
        switch("滑动跳转预览视频缩略图", "showSeekPreview"),
        switch("显示高能进度条", "showDmChart")
            .subtitle("高能进度条反应了在时域上，单位时间内弹幕发送量的变化趋势"),
        switch("启用双指缩小视频", "enableShrinkVideoSize"),
        switch("启用拖拽字幕调整底部边距", "enableDragSubtitle"),
        switch("视频页显示相关视频", "showRelatedVideo"),
        switch("默认展开视频简介", "alwaysExapndIntroPanel"),
        switch("横屏自动展开视频简介", "exapndIntroPanelH"),
        switch("横屏分P/合集列表显示在Tab栏", "horizontalSeasonPanel"),
        switch("横屏播放页在侧栏打开UP主页", "horizontalMemberPage"),
        switch("横屏在侧栏打开图片预览", "horizontalPreview"),
        switch("显示视频警告/争议信息", "showArgueMsg"),
        switch("显示视频分段信息", "showViewPoints"),
        switch("显示继续播放分P提示", "continuePlayingPart"),
        switch("分P/合集：倒序播放从首集开始播放", "reverseFromFirst")
            .subtitle("开启则自动切换为倒序首集，否则保持当前集"),
    ]);
    if p.debug || p.mobile {
        out.push(
            Item::new("播放器音量", volume_slider("playerVolume", 1.0))
                .subtitle_with(|s| format!("当前:「{:.0}%」", s.double("playerVolume"))),
        );
    } else {
        out.push(
            Item::new("最高音量", volume_slider("maxVolume", 100.0))
                .subtitle_with(|s| format!("当前:「{:.0}%」", s.double("maxVolume") * 100.0))
                .on_change(max_volume_changed),
        );
    }
    out.extend([
        Item::new(
            "双击快进/快退时长",
            seek_choice("fastForBackwardDuration", &[5, 10, 15], "s"),
        ),
        switch("滑动快进/快退使用相对时长", "useRelativeSlide"),
        Item::new(
            "滑动快进/快退时长",
            seek_choice(
                "sliderOffset",
                &[25, 50, 90, 100],
                if relative { "%" } else { "s" },
            ),
        )
        .subtitle("从播放器一端滑到另一端的快进/快退时长"),
        Item::new(
            "自动启用字幕",
            Kind::Select {
                key: "subtitlePreferenceV2",
                dialog_title: "字幕选择偏好",
                choices: &SUBTITLE_PREF,
                read: None,
            },
        )
        .subtitle_with(|s| {
            format!(
                "当前选择偏好：{}",
                label_of(&SUBTITLE_PREF, s.int("subtitlePreferenceV2"))
            )
        }),
    ]);
    if desktop {
        out.push(switch("最小化时暂停/还原时播放", "pauseOnMinimize"));
    }
    out.extend([
        switch("启用键盘控制", "keyboardControl").on_change(crate::player::apply_settings),
        Item::new(
            "SuperChat (醒目留言) 显示类型",
            Kind::Popup {
                key: "superChatType",
                labels: &SUPER_CHAT_TYPE,
            },
        ),
        Item::new(
            "全屏 SuperChat 设置",
            Kind::Normal {
                tap: Some(todo_fs_sc),
            },
        )
        .subtitle("全屏 SuperChat (醒目留言) 大小、不透明度、缩放设置"),
        switch("竖屏扩大展示", "enableVerticalExpand")
            .subtitle("小屏竖屏视频宽高比由16:9扩大至1:1（不支持收起）；横屏适配时，扩大至9:16"),
        switch("自动全屏", "enableAutoEnter").subtitle("视频开始播放时进入全屏"),
        switch("自动退出全屏", "enableAutoExit").subtitle("视频结束播放时退出全屏"),
        switch("延长播放控件显示时间", "enableLongShowControl")
            .subtitle("开启后延长至30秒，便于屏幕阅读器滑动切换控件焦点"),
    ]);
    if p.mobile {
        out.push(switch("后台播放", "continuePlayInBackground").subtitle("进入后台时继续播放"));
    }
    if p.android || p.ios {
        out.push(
            switch("后台画中画", "autoPiP")
                .subtitle("进入后台时以小窗形式（PiP）播放")
                .on_change(pip_changed),
        );
    }
    if p.android {
        out.push(
            switch("画中画不加载弹幕", "pipNoDanmaku")
                .subtitle("当弹幕开关开启时，小窗屏蔽弹幕以获得较好的体验"),
        );
    }
    out.extend([
        switch("全屏手势反向", "fullScreenGestureReverse")
            .subtitle("默认播放器中部向上滑动进入全屏，向下退出\n开启后向下全屏，向上退出"),
        switch("全屏展示点赞/投币/收藏等操作按钮", "showFSActionItem"),
        switch("观看人数", "enableOnlineTotal").subtitle("展示同时在看人数"),
        Item::new(
            "默认全屏方向",
            Kind::Select {
                key: "fullScreenMode",
                dialog_title: "默认全屏方向",
                choices: &FULLSCREEN_MODE,
                read: None,
            },
        )
        .subtitle_with(|s| {
            format!(
                "当前全屏方向：{}",
                label_of(&FULLSCREEN_MODE, s.int("fullScreenMode"))
            )
        }),
        Item::new(
            "底部进度条展示",
            Kind::Popup {
                key: "btmProgressBehavior",
                labels: &BTM_PROGRESS,
            },
        ),
    ]);
    if p.mobile {
        out.push(
            switch("后台音频服务", "enableBackgroundPlay").subtitle("避免画中画没有播放暂停功能"),
        );
    }
    out.extend([
        Item::new(
            "播放顺序",
            Kind::Popup {
                key: "playRepeat",
                labels: &REPEAT_LABELS,
            },
        )
        .on_change(crate::play_all::reload_repeat),
        switch("播放器设置仅对当前生效", "tempPlayerConf")
            .subtitle("弹幕、字幕及部分设置中没有的设置除外"),
    ]);
    out
}

/// 基线 `_showMaxVolumeDialog`：桌面音量高于新的上限时压到上限。
fn max_volume_changed() {
    with_state(|s| {
        let st = s.store.settings();
        let max = st.double("maxVolume");
        if st.double("desktopVolume") > max {
            s.store
                .set_setting("desktopVolume", SettingValue::Double(max));
        }
    });
}

/// 基线 Android 上打开「后台画中画」而「后台音频服务」关着时提示。
fn pip_changed() {
    if !HostPlatform::current().android {
        return;
    }
    let warn = with_state(|s| {
        let st = s.store.settings();
        st.bool("autoPiP") && !st.bool("enableBackgroundPlay")
    })
    .unwrap_or(false);
    if warn {
        toast("建议开启后台音频服务");
    }
}

// ------------------------------------------------------------- 音量均衡

const NORM_KEY: &str = "audioNormalization";
const NORM_FALLBACK_KEY: &str = "fallbackNormalization";

/// 基线 `AudioNormalization.getTitleFromConfig`（加上对话框里的「自定义参数」）。
fn norm_title(v: &str) -> &str {
    match v {
        "0" => "禁用",
        "1" => "预设 dynaudnorm",
        "2" => "预设 loudnorm",
        control::AUDIO_NORM_CUSTOM => "自定义参数",
        _ => v,
    }
}

fn norm_subtitle(s: &Settings) -> String {
    let main = s.string(NORM_KEY);
    let fallback = s.string(NORM_FALLBACK_KEY);
    let tail = if fallback == "0" {
        String::new()
    } else {
        format!("，无参数时:「{}」", norm_title(&fallback))
    };
    format!("当前:「{}」{tail}", norm_title(&main))
}

thread_local! {
    /// 开着的音量均衡对话框：是不是兜底那一问、各选项的值。
    static NORM: RefCell<(bool, Vec<String>)> = const { RefCell::new((false, Vec::new())) };
}

fn norm_key(fallback: bool) -> &'static str {
    if fallback {
        NORM_FALLBACK_KEY
    } else {
        NORM_KEY
    }
}

/// 弹「音量均衡」（或兜底的「服务器无loudnorm配置时使用」）单选框。
fn ask_norm(fallback: bool) {
    let Some(current) = with_state(|s| s.store.settings().string(norm_key(fallback))) else {
        return;
    };
    let values = control::audio_norm_choices(&current, fallback);
    let options = values.iter().map(|v| norm_title(v).to_owned()).collect();
    let selected = values
        .iter()
        .position(|v| *v == current)
        .and_then(|i| i32::try_from(i).ok())
        .unwrap_or(-1);
    NORM.with(|n| *n.borrow_mut() = (fallback, values));
    with_state(|s| {
        s.dialog = Dialog::Choice {
            title: if fallback {
                "服务器无loudnorm配置时使用"
            } else {
                "音量均衡"
            }
            .to_owned(),
            options,
            selected,
            on_pick: norm_picked,
        };
    });
    render();
}

fn norm_picked(k: usize) {
    let Some((fallback, v)) = NORM.with(|n| {
        let n = n.borrow();
        n.1.get(k).map(|v| (n.0, v.clone()))
    }) else {
        return;
    };
    if v == control::AUDIO_NORM_CUSTOM {
        set_input("");
        with_state(|s| {
            s.dialog = Dialog::Prompt {
                title: "自定义参数".to_owned(),
                text: "等同于 --lavfi-complex=\"[aid1] 参数 [ao]\"".to_owned(),
                on_ok: if fallback {
                    norm_custom_fallback
                } else {
                    norm_custom_main
                },
            };
        });
        render();
        return;
    }
    norm_save(fallback, v, false);
}

fn norm_custom_main(text: String) {
    norm_save(false, text, true);
}

fn norm_custom_fallback(text: String) {
    norm_save(true, text, true);
}

/// 存下选的值（或自定义参数），按基线决定要不要接着问兜底。
fn norm_save(fallback: bool, value: String, custom: bool) {
    let ask = control::audio_norm_asks_fallback(&value, custom, fallback);
    with_state(|s| {
        s.store
            .set_setting(norm_key(fallback), SettingValue::Str(value));
    });
    if ask {
        ask_norm(true);
    } else {
        render();
    }
}

#[cfg(test)]
#[allow(clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn items_follow_baseline_order() {
        let p = HostPlatform::current();
        let titles: Vec<String> = items().iter().map(Item::display_title).collect();
        let mut want = vec!["倍速设置"];
        if p.debug || p.android {
            want.extend(["倾斜角度阈值", "音量均衡"]);
        }
        want.extend([
            "超分辨率",
            "自动播放",
            "全屏显示锁定按钮",
            "全屏显示截图按钮",
            "全屏显示电池电量",
            "双击快退/快进",
            "左右侧滑动调节亮度/音量",
            "滚轮调节音量",
        ]);
        if p.android {
            want.push("调节系统亮度");
        }
        want.extend([
            "中间滑动进入/退出全屏",
            "提前初始化播放器",
            "滑动跳转预览视频缩略图",
            "显示高能进度条",
            "启用双指缩小视频",
            "启用拖拽字幕调整底部边距",
            "视频页显示相关视频",
            "默认展开视频简介",
            "横屏自动展开视频简介",
            "横屏分P/合集列表显示在Tab栏",
            "横屏播放页在侧栏打开UP主页",
            "横屏在侧栏打开图片预览",
            "显示视频警告/争议信息",
            "显示视频分段信息",
            "显示继续播放分P提示",
            "分P/合集：倒序播放从首集开始播放",
        ]);
        want.push(if p.debug || p.mobile {
            "播放器音量"
        } else {
            "最高音量"
        });
        want.extend([
            "双击快进/快退时长",
            "滑动快进/快退使用相对时长",
            "滑动快进/快退时长",
            "自动启用字幕",
        ]);
        if !p.mobile {
            want.push("最小化时暂停/还原时播放");
        }
        want.extend([
            "启用键盘控制",
            "SuperChat (醒目留言) 显示类型",
            "全屏 SuperChat 设置",
            "竖屏扩大展示",
            "自动全屏",
            "自动退出全屏",
            "延长播放控件显示时间",
        ]);
        if p.mobile {
            want.push("后台播放");
        }
        if p.android || p.ios {
            want.push("后台画中画");
        }
        if p.android {
            want.push("画中画不加载弹幕");
        }
        want.extend([
            "全屏手势反向",
            "全屏展示点赞/投币/收藏等操作按钮",
            "观看人数",
            "默认全屏方向",
            "底部进度条展示",
        ]);
        if p.mobile {
            want.push("后台音频服务");
        }
        want.extend(["播放顺序", "播放器设置仅对当前生效"]);
        assert_eq!(titles, want);
    }

    #[test]
    fn every_item_points_at_a_real_setting() {
        for it in items() {
            let key = match it.kind {
                Kind::Normal { .. } => continue,
                Kind::Switch { key, .. }
                | Kind::Select { key, .. }
                | Kind::Popup { key, .. }
                | Kind::CustomInt { key, .. }
                | Kind::Slider { key, .. }
                | Kind::RangeSlider { key, .. } => key,
                _ => panic!("播放器设置不该有这种控件：{}", it.title),
            };
            assert!(
                bili_domain::settings::spec(key).is_some(),
                "设置项表里没有 {key}"
            );
        }
        for key in [NORM_KEY, NORM_FALLBACK_KEY, "desktopVolume"] {
            assert!(bili_domain::settings::spec(key).is_some(), "{key}");
        }
    }

    #[test]
    fn subtitles_follow_baseline() {
        let mut s = Settings::new(HostPlatform::current());
        let sub = |s: &Settings, title: &str| {
            items()
                .iter()
                .find(|it| it.title == title)
                .map(|it| it.display_subtitle(s))
                .unwrap_or_default()
        };
        assert_eq!(sub(&s, "自动启用字幕"), "当前选择偏好：默认不显示字幕");
        assert_eq!(
            sub(&s, "双击快进/快退时长"),
            "当前双击快进/快退时长:「10s」"
        );
        assert_eq!(
            sub(&s, "滑动快进/快退时长"),
            "从播放器一端滑到另一端的快进/快退时长"
        );
        assert!(sub(&s, "超分辨率").starts_with("当前:「禁用」\n默认设置对番剧生效"));
        assert_eq!(norm_subtitle(&s), "当前:「禁用」");
        s.set(NORM_KEY, "2").ok();
        s.set(NORM_FALLBACK_KEY, "1").ok();
        assert_eq!(
            norm_subtitle(&s),
            "当前:「预设 loudnorm」，无参数时:「预设 dynaudnorm」"
        );
        s.set(NORM_KEY, "loudnorm=I=-14").ok();
        assert!(norm_subtitle(&s).starts_with("当前:「loudnorm=I=-14」"));
    }

    #[test]
    fn enum_labels_match_table_ranges() {
        for (key, n) in [
            ("superResolutionType", SUPER_RESOLUTION.len()),
            ("subtitlePreferenceV2", SUBTITLE_PREF.len()),
            ("fullScreenMode", FULLSCREEN_MODE.len()),
            ("superChatType", SUPER_CHAT_TYPE.len()),
            ("btmProgressBehavior", BTM_PROGRESS.len()),
            ("playRepeat", REPEAT_LABELS.len()),
        ] {
            let mut s = Settings::new(HostPlatform::current());
            let last = i64::try_from(n).unwrap_or(0) - 1;
            assert!(s.set(key, last).is_ok(), "{key} 最后一档写不进");
            assert!(s.set(key, last + 1).is_err(), "{key} 档数和表对不上");
        }
    }
}
