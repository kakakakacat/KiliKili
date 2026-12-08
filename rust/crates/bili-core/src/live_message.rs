//! 直播间消息流的规则：弹幕条目、聊天列表裁剪、在线人数与开播时长文案、
//! 醒目留言的展示寿命、发弹幕前的拼装（#565）。
//!
//! 基线把这些写在 `v0.1.0:lib/pages/live_room/controller.dart`（`_danmakuListener` /
//! `_trimDm` / `timeWidget`）、`v0.1.0:lib/pages/live_room/superchat/`
//! （`LiveSuperChatState` 的 `displayEndTime`、`SuperChatCard` 的倒计时与到期移除）
//! 和 `v0.1.0:lib/pages/live_room/send_danmaku/view.dart`（`onCustomPublish`）里。
//! 长连接、事件解析与屏蔽掩码早已在 Rust（`bili_api::live_socket`），本模块不做
//! I/O，只把收到的 [`LiveEvent`] 及宿主状态变成宿主能直接用的结果。
//!
//! 设置项（屏蔽彩色弹幕、醒目留言显示方式、全屏浮层开关等）以参数传入；
//! 持久化在设置项表（`bili_domain::settings`），由 `prefs::super_chat_display`
//! 等装配；设置界面在播放器设置（#618、#619）。动画、滚动、计时器本身属于宿主的界面生命周期，
//! 留在宿主：本模块只回答「显示什么、什么时候该移除」。
//!
//! 已有的规则直接复用，不另写一份：在线人数用 [`display_format::count`]；
//! 弹幕 `mode` → 位置用视频弹幕的 `bili_danmaku::layout::kind_of`（宿主拿
//! [`LiveDanmakuEntry::mode`] 去调，bili-core 不依赖 bili-danmaku）。

use crate::display_format;
use bili_domain::live_danmaku::{LiveDanmakuMessage, LiveEvent, LiveEventKind, LiveSuperChat};

// ---------------------------------------------------------------- 弹幕条目

/// 浮动弹幕条目要的东西。聊天区直接用原始 [`LiveDanmakuMessage`]。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveDanmakuEntry {
    pub text: String,
    /// `0xAARRGGBB`，恒不透明。
    pub argb: u32,
    /// 原样的弹幕 `mode`，交给 `bili_danmaku::layout::kind_of` 定位置
    /// （与基线 `DmUtils.getPosition` 相同：4 底、5 顶、7 高级，其余滚动）。
    pub mode: i32,
    /// 自己发的（宿主给它加边框）。
    pub self_send: bool,
}

/// 弹幕条目转换的参数。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DanmakuEntryOptions {
    /// 「屏蔽彩色弹幕」：开了一律白色（基线 `DanmakuOptions.blockColorful`）。
    pub block_colorful: bool,
    /// 已登录时自己的 mid；未登录为 `None`，此时没有「自己发的」。
    pub self_mid: Option<i64>,
}

/// 白色，不透明。
pub const WHITE_ARGB: u32 = 0xFFFF_FFFF;

/// 十进制颜色 → 不透明 ARGB（基线 `DmUtils.decimalToColor`：`Color(c | 0xFF000000)`，
/// 基线的 `Color` 只取低 32 位）。
#[must_use]
pub const fn decimal_to_argb(color: i64) -> u32 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 与基线一样只取低 32 位
    let low = color as u32;
    low | 0xFF00_0000
}

/// 一条直播弹幕 → 浮动弹幕条目（基线 `_danmakuListener` 的 `danmaku` 分支）。
#[must_use]
pub fn danmaku_entry(msg: &LiveDanmakuMessage, opts: DanmakuEntryOptions) -> LiveDanmakuEntry {
    LiveDanmakuEntry {
        text: msg.text.clone(),
        argb: if opts.block_colorful {
            WHITE_ARGB
        } else {
            decimal_to_argb(msg.color)
        },
        // mode 是协议里的小整数；越界的脏数据落到「滚动」，与 kind_of 的兜底一致。
        mode: i32::try_from(msg.mode).unwrap_or(1),
        self_send: opts.self_mid.is_some_and(|mid| mid == msg.mid),
    }
}

// ---------------------------------------------------------------- 聊天裁剪

/// 聊天区保留的条数（基线 `_kMaxChatCount`）。
pub const MAX_CHAT_COUNT: usize = 500;
/// 未裁剪的条数超过它才裁（基线 `_kTrimCount = _kMaxChatCount + 50`）。
pub const TRIM_COUNT: usize = MAX_CHAT_COUNT + 50;
/// 用户正在看的位置离裁剪终点要超过这么多条才裁，免得把眼前的内容裁掉
/// （基线 `_kSafeTrimIndex`）。
pub const SAFE_TRIM_INDEX: usize = 200;

/// 聊天列表裁剪的小状态机（基线 `_trimDm` / `_trimDmIndex`）。
///
/// 基线不真的删元素（删了列表下标会整体移动、滚动位置跳），而是把
/// `[已裁到, 终点)` 置空，列表从「已裁到」开始显示。这里同样只给出要置空的
/// 区间，怎么置空由宿主决定。每加一条消息**之前**调一次 [`ChatTrim::before_add`]。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ChatTrim {
    trimmed: usize,
}

impl ChatTrim {
    #[must_use]
    pub const fn new() -> Self {
        Self { trimmed: 0 }
    }

    /// 已经裁到的下标：`[0, trimmed)` 都已置空，列表从这里开始显示。
    #[must_use]
    pub const fn trimmed(&self) -> usize {
        self.trimmed
    }

    /// `len` 是当前条数，`visible_index` 是用户当前看到的那条的下标
    /// （基线 `chatSimpleIndex`，由列表构建时回写）。该裁时返回要置空的区间，
    /// 并记下新的起点；用户还停在旧内容附近时不裁，返回 `None`。
    pub fn before_add(
        &mut self,
        len: usize,
        visible_index: usize,
    ) -> Option<std::ops::Range<usize>> {
        if len.saturating_sub(self.trimmed) <= TRIM_COUNT {
            return None;
        }
        let end = len - MAX_CHAT_COUNT;
        // 基线：(chatSimpleIndex - endIndex) > _kSafeTrimIndex，有符号比较。
        if visible_index <= end || visible_index - end <= SAFE_TRIM_INDEX {
            return None;
        }
        let range = self.trimmed..end;
        self.trimmed = end;
        Some(range)
    }

    /// 换房间 / 清空列表时复位。
    pub fn reset(&mut self) {
        self.trimmed = 0;
    }
}

// ---------------------------------------------------------------- 文案

/// 在线人数（基线 `NumUtils.numFormat(event.count)`；没有数时是「0」）。
#[must_use]
pub fn online_count(count: Option<i64>) -> String {
    count.map_or_else(|| "0".to_owned(), display_format::count)
}

/// 开播时长文案多久刷新一次（基线 `Timer.periodic(5 分钟)`）。
pub const LIVE_TIME_REFRESH_SECS: u64 = 5 * 60;

/// 开播时长：`live_time` 是开播时刻（秒），`now_ms` 是当前毫秒。
/// 没有开播时刻时不显示（`None`）；不足一分钟是「刚刚开播」，否则「开播x小时y分钟」
/// （基线 `timeWidget` + `DurationUtils.formatDurationBetween`）。
#[must_use]
pub fn live_duration_label(live_time: Option<i64>, now_ms: i64) -> Option<String> {
    let start = live_time?;
    let d = time_duration(now_ms.saturating_sub(start.saturating_mul(1000)));
    Some(if d.is_empty() {
        "刚刚开播".to_owned()
    } else {
        format!("开播{d}")
    })
}

/// 基线 `DurationUtils.formatTimeDuration`：年按 365 天、月按 30 天，各段为 0 不写。
///
/// 逐位照搬基线的整数语义：`inDays` / `inHours` / `inMinutes` 向零截断，
/// `%` 结果恒非负。所以本机时钟比开播时刻早（负时长）时也和基线写出同样的字。
fn time_duration(ms: i64) -> String {
    let in_days = ms / 86_400_000;
    let days_left = in_days.rem_euclid(365);
    let years = in_days / 365;
    let months = days_left / 30;
    let days = days_left.rem_euclid(30);
    let hours = (ms / 3_600_000).rem_euclid(24);
    let minutes = (ms / 60_000).rem_euclid(60);
    let mut out = String::new();
    for (n, unit) in [
        (years, "年"),
        (months, "月"),
        (days, "天"),
        (hours, "小时"),
        (minutes, "分钟"),
    ] {
        if n > 0 {
            out.push_str(&n.to_string());
            out.push_str(unit);
        }
    }
    out
}

// ---------------------------------------------------------------- 醒目留言

/// 醒目留言显示方式（基线 `SuperChatType`，默认 `valid`）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SuperChatMode {
    /// 有效时间内显示：到期移除。
    #[default]
    Valid,
    /// 常驻显示：不倒计时、不移除。
    Persist,
    /// 不显示：不拉列表、不收长连接里的醒目留言。
    Disable,
}

impl SuperChatMode {
    /// 是否显示醒目留言（基线 `showSuperChat`）。
    #[must_use]
    pub const fn shows(self) -> bool {
        !matches!(self, Self::Disable)
    }

    /// 存储里的下标 → 显示方式（基线按 `SuperChatType.index` 存）；越界回默认。
    #[must_use]
    pub const fn from_index(i: i64) -> Self {
        match i {
            1 => Self::Persist,
            2 => Self::Disable,
            _ => Self::Valid,
        }
    }
}

/// 全屏浮层的展示寿命（秒）：浮层最多停 10 秒，但不超过留言本身的到期时刻。
pub const FULLSCREEN_SUPER_CHAT_SECS: i64 = 10;

/// 决定一条新到的醒目留言要不要上全屏浮层用的宿主状态。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FullscreenSuperChatContext {
    pub mode: SuperChatMode,
    /// 设置「全屏时显示醒目留言浮层」（基线 `Pref.enableFullScreenSC`）。
    pub enabled: bool,
    /// Android 画中画中不显示。其他平台恒 `false`。
    pub in_system_pip: bool,
    /// 播放器弹幕开关（基线 `plPlayerController.showDanmaku`）。
    pub show_danmaku: bool,
    pub is_fullscreen: bool,
    /// 桌面小窗（基线 `isDesktopPip`）。
    pub is_desktop_pip: bool,
}

/// 新到的醒目留言要上全屏浮层时，返回浮层的到期时刻（秒）；不上浮层为 `None`
/// （基线 `_danmakuListener` 的 `superChat` 分支：`min(endTime, now + 10)`）。
#[must_use]
pub fn fullscreen_super_chat_end(
    sc: &LiveSuperChat,
    ctx: FullscreenSuperChatContext,
    now_secs: i64,
) -> Option<i64> {
    let show = ctx.mode.shows()
        && ctx.enabled
        && !ctx.in_system_pip
        && ctx.show_danmaku
        && (ctx.is_fullscreen || ctx.is_desktop_pip);
    show.then(|| sc.end_time.min(now_secs + FULLSCREEN_SUPER_CHAT_SECS))
}

/// 醒目留言卡片此刻的状态（基线 `SuperChatCard` 的倒计时）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuperChatCountdown {
    /// 常驻：不显示倒计时、不移除。
    Persistent,
    /// 还剩这么多秒（> 0）。宿主每秒重算一次。
    Remaining(i64),
    /// 到期，该移除。基线到期后再等 1 秒才真的移除（[`SUPER_CHAT_REMOVE_DELAY_MS`]）。
    Expired,
}

/// 到期后延迟多久移除（基线 `LiveSuperChatRemoval` 的 1 秒）。
pub const SUPER_CHAT_REMOVE_DELAY_MS: u64 = 1000;

/// `display_end` 是展示到期时刻（列表里是留言的 `end_time`，浮层是
/// [`fullscreen_super_chat_end`] 的结果）。
#[must_use]
pub fn super_chat_countdown(
    mode: SuperChatMode,
    display_end: i64,
    now_secs: i64,
) -> SuperChatCountdown {
    if mode == SuperChatMode::Persist {
        return SuperChatCountdown::Persistent;
    }
    let left = display_end.saturating_sub(now_secs);
    if left > 0 {
        SuperChatCountdown::Remaining(left)
    } else {
        SuperChatCountdown::Expired
    }
}

// ---------------------------------------------------------------- 事件分派

/// 一条长连接事件对宿主意味着什么（基线 `_danmakuListener` 的分支）。
#[derive(Debug, Clone, PartialEq)]
pub enum LiveMessageAction<'a> {
    /// 进聊天区，并按 `entry` 上浮动弹幕。
    Danmaku {
        msg: &'a LiveDanmakuMessage,
        entry: LiveDanmakuEntry,
    },
    /// 插到醒目留言列表最前，并进聊天区；`fullscreen_end` 有值时上全屏浮层。
    SuperChat {
        sc: &'a LiveSuperChat,
        fullscreen_end: Option<i64>,
    },
    /// 「xx人看过」文案，原样显示；`None` 时隐藏。
    Watched(Option<&'a str>),
    /// 在线人数，已格式化。
    OnlineCount(String),
    /// 新标题；没有时是空串。
    Title(&'a str),
    /// 什么也不做（醒目留言关闭、事件缺字段）。
    Ignore,
}

/// 事件 → 宿主动作。宿主只负责按动作改界面。
#[must_use]
pub fn dispatch<'a>(
    event: &'a LiveEvent,
    entry: DanmakuEntryOptions,
    fullscreen: FullscreenSuperChatContext,
    now_secs: i64,
) -> LiveMessageAction<'a> {
    match event.kind {
        LiveEventKind::Danmaku => event
            .danmaku
            .as_ref()
            .map_or(LiveMessageAction::Ignore, |msg| {
                LiveMessageAction::Danmaku {
                    msg,
                    entry: danmaku_entry(msg, entry),
                }
            }),
        LiveEventKind::SuperChat => match &event.super_chat {
            Some(sc) if fullscreen.mode.shows() => LiveMessageAction::SuperChat {
                sc,
                fullscreen_end: fullscreen_super_chat_end(sc, fullscreen, now_secs),
            },
            _ => LiveMessageAction::Ignore,
        },
        LiveEventKind::WatchedChange => LiveMessageAction::Watched(event.text.as_deref()),
        LiveEventKind::OnlineRankCount => LiveMessageAction::OnlineCount(online_count(event.count)),
        LiveEventKind::RoomChange => LiveMessageAction::Title(event.text.as_deref().unwrap_or("")),
    }
}

// ---------------------------------------------------------------- 发送拼装

/// 编辑框里的一段（基线 `RichTextField` 的 `items`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComposeSegment<'a> {
    /// 普通文字（含表情的原文）。
    Text(&'a str),
    /// 回复某条弹幕的 @ 段：`raw` 是对方 mid 的十进制串，`dmid` 是那条弹幕的 id。
    At { raw: &'a str, dmid: &'a str },
}

/// 发弹幕接口要的正文与回复目标。没有 @ 时 `reply_mid = 0`、`reply_dmid` 为空。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveSendDraft {
    pub msg: String,
    pub reply_mid: i64,
    pub reply_dmid: String,
}

/// 拼装要发的弹幕（基线 `onCustomPublish` 在 `message == null` 时的分支）：
/// @ 段不进正文，取它的 mid 与弹幕 id（有多个时最后一个生效）；其余段按顺序拼成正文。
///
/// @ 段的 mid 不是整数时返回 `None`、不发送——基线 `int.parse` 在这里抛异常，
/// 同样发不出去。
#[must_use]
pub fn assemble_send(segments: &[ComposeSegment<'_>]) -> Option<LiveSendDraft> {
    let mut draft = LiveSendDraft {
        msg: String::new(),
        reply_mid: 0,
        reply_dmid: String::new(),
    };
    for seg in segments {
        match *seg {
            ComposeSegment::Text(t) => draft.msg.push_str(t),
            ComposeSegment::At { raw, dmid } => {
                draft.reply_mid = raw.parse().ok()?;
                dmid.clone_into(&mut draft.reply_dmid);
            }
        }
    }
    Some(draft)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bili_domain::live_danmaku::LiveSuperChatUser;

    fn msg(mid: i64, color: i64, mode: i64) -> LiveDanmakuMessage {
        LiveDanmakuMessage {
            id: "dm1".into(),
            mid,
            dm_type: 0,
            ts: 0,
            ct: String::new(),
            color,
            mode,
            name: "n".into(),
            text: "hello".into(),
            segments: vec![],
            emotes: vec![],
            uemote: None,
            reply: None,
            medal: None,
        }
    }

    fn sc(end_time: i64) -> LiveSuperChat {
        LiveSuperChat {
            id: 1,
            uid: 2,
            price: 30,
            background_image: None,
            background_color: String::new(),
            background_bottom_color: String::new(),
            background_price_color: String::new(),
            message_font_color: String::new(),
            start_time: 0,
            end_time,
            message: "sc".into(),
            token: String::new(),
            ts: 0,
            user_info: LiveSuperChatUser {
                face: String::new(),
                face_frame: None,
                uname: String::new(),
                name_color: String::new(),
            },
            medal: None,
            room_id: 3,
        }
    }

    #[test]
    fn entry_color_and_self_send() {
        let m = msg(42, 0x00FF_6699, 5);
        let e = danmaku_entry(&m, DanmakuEntryOptions::default());
        assert_eq!(e.argb, 0xFFFF_6699);
        assert_eq!(e.mode, 5);
        assert!(!e.self_send, "未登录没有自己发的");
        let opts = DanmakuEntryOptions {
            block_colorful: true,
            self_mid: Some(42),
        };
        let e = danmaku_entry(&m, opts);
        assert_eq!(e.argb, WHITE_ARGB);
        assert!(e.self_send);
        let other = DanmakuEntryOptions {
            self_mid: Some(7),
            ..opts
        };
        assert!(!danmaku_entry(&m, other).self_send);
        // 只取低 32 位
        assert_eq!(decimal_to_argb(0x1_0000_0012), 0xFF00_0012);
        assert_eq!(danmaku_entry(&msg(1, 0, i64::MAX), opts).mode, 1);
    }

    #[test]
    fn trim_thresholds() {
        let mut t = ChatTrim::new();
        // 未超过 550 不裁
        assert_eq!(t.before_add(550, 549), None);
        // 551 条：终点 51，用户须看到下标 > 251
        assert_eq!(t.before_add(551, 251), None);
        assert_eq!(t.before_add(551, 0), None, "看着最前面的旧内容时不裁");
        assert_eq!(t.before_add(551, 252), Some(0..51));
        assert_eq!(t.trimmed(), 51);
        // 裁后要再多出 550 条以上才裁
        assert_eq!(t.before_add(601, 600), None);
        assert_eq!(t.before_add(602, 600), Some(51..102));
        t.reset();
        assert_eq!(t.trimmed(), 0);
    }

    #[test]
    fn counts_and_live_time() {
        assert_eq!(online_count(None), "0");
        assert_eq!(online_count(Some(12_345)), "1.2万");
        assert_eq!(live_duration_label(None, 0), None);
        assert_eq!(
            live_duration_label(Some(100), 100_000 + 59_999).as_deref(),
            Some("刚刚开播")
        );
        let h = 3_600_000;
        assert_eq!(
            live_duration_label(Some(0), 2 * h + 5 * 60_000).as_deref(),
            Some("开播2小时5分钟")
        );
        assert_eq!(
            live_duration_label(Some(0), (400 * 24 + 1) * h).as_deref(),
            Some("开播1年1月5天1小时")
        );
        // 负时长与基线同样写成 55 分钟
        assert_eq!(
            live_duration_label(Some(300), 0).as_deref(),
            Some("开播55分钟")
        );
    }

    #[test]
    fn super_chat_lifetime() {
        let ctx = FullscreenSuperChatContext {
            mode: SuperChatMode::Valid,
            enabled: true,
            in_system_pip: false,
            show_danmaku: true,
            is_fullscreen: true,
            is_desktop_pip: false,
        };
        assert_eq!(fullscreen_super_chat_end(&sc(1_000), ctx, 100), Some(110));
        assert_eq!(fullscreen_super_chat_end(&sc(105), ctx, 100), Some(105));
        let windowed = FullscreenSuperChatContext {
            is_fullscreen: false,
            ..ctx
        };
        assert_eq!(fullscreen_super_chat_end(&sc(1_000), windowed, 100), None);
        let desktop_pip = FullscreenSuperChatContext {
            is_desktop_pip: true,
            ..windowed
        };
        assert_eq!(
            fullscreen_super_chat_end(&sc(1_000), desktop_pip, 100),
            Some(110)
        );
        for off in [
            FullscreenSuperChatContext {
                enabled: false,
                ..ctx
            },
            FullscreenSuperChatContext {
                in_system_pip: true,
                ..ctx
            },
            FullscreenSuperChatContext {
                show_danmaku: false,
                ..ctx
            },
            FullscreenSuperChatContext {
                mode: SuperChatMode::Disable,
                ..ctx
            },
        ] {
            assert_eq!(fullscreen_super_chat_end(&sc(1_000), off, 100), None);
        }

        assert_eq!(
            super_chat_countdown(SuperChatMode::Valid, 110, 100),
            SuperChatCountdown::Remaining(10)
        );
        assert_eq!(
            super_chat_countdown(SuperChatMode::Valid, 100, 100),
            SuperChatCountdown::Expired
        );
        assert_eq!(
            super_chat_countdown(SuperChatMode::Persist, 0, 100),
            SuperChatCountdown::Persistent
        );
        assert_eq!(SuperChatMode::from_index(1), SuperChatMode::Persist);
        assert_eq!(SuperChatMode::from_index(9), SuperChatMode::Valid);
        assert!(!SuperChatMode::Disable.shows());
    }

    #[test]
    fn dispatch_branches() {
        let ctx = FullscreenSuperChatContext::default();
        let ev = |kind, text: Option<&str>, count| LiveEvent {
            kind,
            danmaku: None,
            super_chat: None,
            text: text.map(str::to_owned),
            count,
        };
        let e = ev(LiveEventKind::RoomChange, None, None);
        assert_eq!(
            dispatch(&e, DanmakuEntryOptions::default(), ctx, 0),
            LiveMessageAction::Title("")
        );
        let e = ev(LiveEventKind::OnlineRankCount, None, Some(20_000));
        assert_eq!(
            dispatch(&e, DanmakuEntryOptions::default(), ctx, 0),
            LiveMessageAction::OnlineCount("2万".into())
        );
        let e = ev(LiveEventKind::Danmaku, None, None);
        assert_eq!(
            dispatch(&e, DanmakuEntryOptions::default(), ctx, 0),
            LiveMessageAction::Ignore
        );
        let mut e = ev(LiveEventKind::SuperChat, None, None);
        e.super_chat = Some(sc(50));
        assert!(matches!(
            dispatch(&e, DanmakuEntryOptions::default(), ctx, 0),
            LiveMessageAction::SuperChat {
                fullscreen_end: None,
                ..
            }
        ));
        let off = FullscreenSuperChatContext {
            mode: SuperChatMode::Disable,
            ..ctx
        };
        assert_eq!(
            dispatch(&e, DanmakuEntryOptions::default(), off, 0),
            LiveMessageAction::Ignore
        );
    }

    #[test]
    fn send_assembly() {
        let d = assemble_send(&[
            ComposeSegment::Text("a"),
            ComposeSegment::At {
                raw: "12",
                dmid: "x",
            },
            ComposeSegment::Text("b"),
            ComposeSegment::At {
                raw: "34",
                dmid: "y",
            },
        ]);
        assert_eq!(
            d,
            Some(LiveSendDraft {
                msg: "ab".into(),
                reply_mid: 34,
                reply_dmid: "y".into(),
            })
        );
        assert_eq!(
            assemble_send(&[ComposeSegment::Text("hi")]),
            Some(LiveSendDraft {
                msg: "hi".into(),
                reply_mid: 0,
                reply_dmid: String::new(),
            })
        );
        assert_eq!(
            assemble_send(&[ComposeSegment::At {
                raw: "abc",
                dmid: "x"
            }]),
            None
        );
    }
}
