//! 空降助手（SponsorBlock，#387，EPIC #349 模块 3）。
//!
//! 判定全在业务 crate，这里只按顺序调用并把结果搬上 UI：
//!
//! - 取片段：`bili_api::sponsor_block::fetch_skip_segments`（第三方服务器）
//! - 筛片段、定跳过方式、进度条比例、播放中何时跳 / 提示、起播连跳：
//!   `bili_domain::sponsor_block::skip`
//! - 片段起止的显示格式：`bili_core::display_format::timestamp_ms`
//!
//! 留在宿主的只有分类名称、颜色与提示文案（AGENTS.md §2 允许的字面量）。
//!
//! 开关默认关，与 Flutter `Pref.enableSponsorBlock` 一致——关着时不向第三方
//! 服务器发任何请求。设置项（分类开关、跳过方式、颜色、最短时长、服务器）
//! 在设置页（模块 10）之前一律取 Flutter 的默认值。
//!
//! 线程：状态只在 UI 线程上碰（thread_local）；取片段在 tokio 上。
//!
//! **重入**：[`on_progress`] 是在播放器的 `with_core` 里同步调的，这时再调
//! `player::seek_to_ms` 会借不到播放器状态而静默失败。所以凡是要 seek 的，
//! 一律丢到下一轮事件循环（`Timer::single_shot(ZERO)`）。

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use bili_api::http::{RequestContext, TransportConfig};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::sponsor_block::SkipSegment;
use bili_domain::sponsor_block::skip::{
    self, PlannedSegment, PositionAction, SkipMode, SkipRules, SkipTracker,
};
use slint::{Color, ComponentHandle, ModelRc, SharedString, VecModel};

use crate::store::Store;
use crate::{AppWindow, Player, Sponsor, SponsorItem, SponsorMark, SponsorPrompt};

const KEY_ENABLED: &str = "sponsor_block.enabled";

/// 手动跳过提示每隔这么久收起最旧的一条（基线 `Timer.periodic(4s)`）。
const PROMPT_TICK: Duration = Duration::from_secs(4);

/// 请求超时，与基线 `RustSponsorBlock._timeoutMs` 一致。
const TIMEOUT: Duration = Duration::from_secs(10);

/// 分类表：key、名称、简称、默认颜色。顺序与 Flutter `SegmentType` 一致。
///
/// 名称是界面文案、颜色是可由用户改的设置默认值，都属宿主（AGENTS.md §2）；
/// 「哪些分类存在」本身随设置页（模块 10）再看要不要收进 Rust。
const CATEGORIES: [(&str, &str, &str, u32); 12] = [
    ("sponsor", "赞助/恰饭", "赞助", 0x00d400),
    ("selfpromo", "无偿/自我推广", "推广", 0xffff00),
    (
        "exclusive_access",
        "独家访问/抢先体验",
        "品牌合作",
        0x008a5c,
    ),
    ("interaction", "三连/互动提醒", "三连提醒", 0xcc00ff),
    ("poi_highlight", "精彩时刻/重点", "精彩时刻", 0xff1684),
    ("intro", "过场/开场动画", "开场动画", 0x00ffff),
    ("outro", "鸣谢/结束画面", "片尾", 0x0202ed),
    ("preview", "回顾/概要", "预览", 0x008fd6),
    ("padding", "填充内容/前黑/后黑", "填充内容", 0x222222),
    ("filler", "离题闲聊/玩笑", "离题", 0x7300ff),
    ("music_offtopic", "音乐:非音乐部分", "非音乐", 0xff9900),
    ("jumpscare", "惊吓片段", "惊吓", 0xe53935),
];

fn category(key: &str) -> (&'static str, &'static str, Color) {
    CATEGORIES.iter().find(|c| c.0 == key).map_or(
        ("未知", "未知", Color::from_rgb_u8(0x88, 0x88, 0x88)),
        |c| (c.1, c.2, Color::from_argb_encoded(0xff00_0000 | c.3)),
    )
}

fn mode_label(mode: SkipMode) -> &'static str {
    match mode {
        SkipMode::AlwaysSkip => "总是跳过",
        SkipMode::SkipOnce => "跳过一次",
        SkipMode::SkipManually => "手动跳过",
        SkipMode::ShowOnly => "仅显示",
    }
}

/// Flutter 的默认设置：所有分类「跳过一次」，最短时长 0（`Pref.blockSettings`
/// / `Pref.blockLimit` 的默认值）。只做 UGC，`uniform_mode` 不设。
fn default_rules() -> SkipRules {
    SkipRules {
        categories: CATEGORIES
            .iter()
            .map(|c| (c.0.to_owned(), SkipMode::SkipOnce))
            .collect(),
        min_length_ms: 0,
        uniform_mode: None,
    }
}

struct State {
    app: slint::Weak<AppWindow>,
    rt: tokio::runtime::Handle,
    store: Rc<Store>,
    enabled: bool,
    /// 开一次视频加一；在途的片段响应据此认出自己是不是过期的。
    generation: u64,
    /// 当前视频：bvid、cid、取流给的时长。
    target: Option<(String, i64, Option<i64>)>,
    segments: Vec<PlannedSegment>,
    tracker: SkipTracker,
    /// 片段到了之后，第一次拿到播放位置时做一次起播连跳。
    first_pending: bool,
    /// 手动跳过提示：（提示 id，片段下标），最新的在前。
    prompts: Vec<(i32, usize)>,
    next_prompt: i32,
    prompt_timer: slint::Timer,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|cell| {
        let mut guard = cell.try_borrow_mut().ok()?;
        guard.as_mut().map(f)
    })
}

pub fn install(app: &AppWindow, rt: tokio::runtime::Handle, store: Rc<Store>) {
    let enabled = store.get(KEY_ENABLED).unwrap_or(false);
    app.global::<Sponsor>().set_enabled(enabled);
    STATE.with(|cell| {
        *cell.borrow_mut() = Some(State {
            app: app.as_weak(),
            rt,
            store,
            enabled,
            generation: 0,
            target: None,
            segments: Vec::new(),
            tracker: SkipTracker::default(),
            first_pending: false,
            prompts: Vec::new(),
            next_prompt: 0,
            prompt_timer: slint::Timer::default(),
        });
    });

    let s = app.global::<Sponsor>();
    s.on_toggle(toggle);
    s.on_jump(|i| jump(usize::try_from(i).unwrap_or(usize::MAX)));
    s.on_prompt_skip(prompt_skip);
}

/// 播放器拿到了这条视频的流（取流成功）。切 P、换视频都走这里。
pub fn open(bvid: &str, cid: i64, duration_ms: Option<i64>) {
    with_state(|s| {
        reset(s);
        s.target = Some((bvid.to_owned(), cid, duration_ms));
        if s.enabled {
            fetch(s);
        }
    });
}

/// 停播（离开页面、换片前）。
pub fn close() {
    with_state(|s| {
        reset(s);
        s.target = None;
    });
}

fn reset(s: &mut State) {
    s.generation += 1;
    s.segments.clear();
    s.tracker = SkipTracker::default();
    s.first_pending = false;
    s.prompts.clear();
    s.prompt_timer.stop();
    if let Some(app) = s.app.upgrade() {
        let g = app.global::<Sponsor>();
        g.set_marks(ModelRc::default());
        g.set_items(ModelRc::default());
        g.set_prompts(ModelRc::default());
    }
}

fn toggle() {
    with_state(|s| {
        s.enabled = !s.enabled;
        s.store.set(KEY_ENABLED, &s.enabled);
        if let Some(app) = s.app.upgrade() {
            app.global::<Sponsor>().set_enabled(s.enabled);
        }
        reset(s);
        if s.enabled && s.target.is_some() {
            fetch(s);
        }
    });
}

fn fetch(s: &mut State) {
    let Some((bvid, cid, _)) = s.target.clone() else {
        return;
    };
    let generation = s.generation;
    s.rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let ctx = RequestContext {
            base_url: String::new(),
            cookie: None,
            csrf: None,
            // 上游 wiki 要求的公用头（基线 `RustSponsorBlock._context`）。
            headers: vec![
                ("origin".to_owned(), "KiliKili".to_owned()),
                (
                    "x-ext-version".to_owned(),
                    env!("CARGO_PKG_VERSION").to_owned(),
                ),
            ],
            timeout: TIMEOUT,
        };
        let result = bili_api::sponsor_block::fetch_skip_segments(
            &transport,
            &ctx,
            bili_api::sponsor_block::DEFAULT_BASE_URL,
            &bvid,
            cid,
        )
        .await;
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok(raw) => with_state(|s| apply(s, generation, &raw)).unwrap_or(()),
            // 404 是「这个视频没有片段」，不是故障；其余失败基线也只在 debug
            // 构建提示，这里同样只打日志。
            Err(e) if e.code() == Some(404) => {}
            Err(e) => eprintln!("[sponsor] 取片段失败：{}", e.detail()),
        });
    });
}

fn apply(s: &mut State, generation: u64, raw: &[SkipSegment]) {
    if generation != s.generation || raw.is_empty() {
        return;
    }
    let duration = s.target.as_ref().and_then(|t| t.2);
    s.segments = skip::plan_segments(raw, &default_rules());
    s.tracker = SkipTracker::new(s.segments.len());
    s.first_pending = true;
    let marks = skip::progress_marks(&s.segments, skip::video_duration_ms(raw, duration));
    let Some(app) = s.app.upgrade() else { return };
    let g = app.global::<Sponsor>();
    #[allow(clippy::cast_possible_truncation)]
    let marks: Vec<SponsorMark> = marks
        .iter()
        .zip(&s.segments)
        .map(|(m, seg)| SponsorMark {
            start: m.start as f32,
            end: m.end as f32,
            color: category(&seg.category).2,
        })
        .collect();
    g.set_marks(ModelRc::from(Rc::new(VecModel::from(marks))));
    show_items(s, &app);
}

fn show_items(s: &State, app: &AppWindow) {
    let items: Vec<SponsorItem> = s
        .segments
        .iter()
        .map(|seg| {
            let (title, _, color) = category(&seg.category);
            SponsorItem {
                title: title.into(),
                color,
                range: format!(
                    "{} 至 {}",
                    bili_core::display_format::timestamp_ms(seg.start_ms),
                    bili_core::display_format::timestamp_ms(seg.end_ms)
                )
                .into(),
                mode: mode_label(seg.mode).into(),
                can_jump: seg.end_ms != 0,
                show_only: seg.mode == SkipMode::ShowOnly,
            }
        })
        .collect();
    app.global::<Sponsor>()
        .set_items(ModelRc::from(Rc::new(VecModel::from(items))));
}

/// 播放器的进度快照（已过滤掉起播 / 重开时的 0）。在播放器的 `with_core` 里
/// 调用，见模块文档的「重入」。
pub fn on_progress(position_ms: u64) {
    let position = i64::try_from(position_ms).unwrap_or(i64::MAX);
    with_state(|s| {
        if s.segments.is_empty() {
            return;
        }
        if std::mem::take(&mut s.first_pending) {
            // 基线在起播前算（`playerInit` 里 `seek ??= getFirstSegment()`），
            // 起点是 0；这里片段多半比流晚到，于是在第一次拿到位置时补做。
            // 已经播过了目标点（片段来得太晚）就不往回拽，只记下已跳过。
            let (target, skipped) = s.tracker.first_segment(&mut s.segments, 0);
            if let Some(app) = s.app.upgrade() {
                show_items(s, &app);
            }
            for &i in &skipped {
                skipped_toast(s, i);
            }
            if let Some(target) = target.filter(|t| *t > position) {
                deferred_seek(target);
                return;
            }
        }
        match s.tracker.on_position(&s.segments, position) {
            PositionAction::None => {}
            PositionAction::Skip(i) => {
                deferred_seek(s.segments[i].end_ms);
                skipped_toast(s, i);
            }
            PositionAction::Prompt(i) => add_prompt(s, i),
        }
    });
}

fn deferred_seek(target_ms: i64) {
    let target = u64::try_from(target_ms).unwrap_or(0);
    slint::Timer::single_shot(Duration::ZERO, move || crate::player::seek_to_ms(target));
}

fn toast(s: &State, text: &str) {
    if let Some(app) = s.app.upgrade() {
        let raised = app.global::<Player>().get_fullscreen();
        crate::toast::show(&app, text, raised);
    }
}

/// 基线 `_skipToast`：「跳过提示」开关默认开。跳过计数上报在 #388。
fn skipped_toast(s: &State, i: usize) {
    if let Some(seg) = s.segments.get(i) {
        toast(s, &format!("已跳过{}片段", category(&seg.category).1));
    }
}

fn add_prompt(s: &mut State, index: usize) {
    if s.prompts.iter().any(|p| p.1 == index) {
        return;
    }
    s.next_prompt += 1;
    s.prompts.insert(0, (s.next_prompt, index));
    show_prompts(s);
    if !s.prompt_timer.running() {
        s.prompt_timer
            .start(slint::TimerMode::Repeated, PROMPT_TICK, || {
                with_state(|s| {
                    s.prompts.pop();
                    if s.prompts.is_empty() {
                        s.prompt_timer.stop();
                    }
                    show_prompts(s);
                });
            });
    }
}

fn show_prompts(s: &State) {
    let Some(app) = s.app.upgrade() else { return };
    let rows: Vec<SponsorPrompt> = s
        .prompts
        .iter()
        .filter_map(|&(id, i)| {
            let seg = s.segments.get(i)?;
            Some(SponsorPrompt {
                id,
                text: SharedString::from(format!("跳过: {}", category(&seg.category).1)),
            })
        })
        .collect();
    app.global::<Sponsor>()
        .set_prompts(ModelRc::from(Rc::new(VecModel::from(rows))));
}

/// 点了手动跳过提示：跳到片段终点，收起这条提示。
fn prompt_skip(id: i32) {
    let target = with_state(|s| {
        let pos = s.prompts.iter().position(|p| p.0 == id)?;
        let (_, i) = s.prompts.remove(pos);
        if s.prompts.is_empty() {
            s.prompt_timer.stop();
        }
        show_prompts(s);
        let end = s.segments.get(i)?.end_ms;
        skipped_toast(s, i);
        Some(end)
    })
    .flatten();
    if let Some(end) = target {
        crate::player::seek_to_ms(u64::try_from(end).unwrap_or(0));
    }
}

/// 片段列表的跳过 / 跳至按钮（基线 `onSkip(item, isSkip: !showOnly)`）。
fn jump(index: usize) {
    let target = with_state(|s| {
        let seg = s.segments.get(index)?;
        let short = category(&seg.category).1;
        if seg.mode == SkipMode::ShowOnly {
            toast(s, &format!("已跳至{short}"));
        } else {
            toast(s, &format!("已跳过{short}片段"));
        }
        Some(seg.end_ms)
    })
    .flatten();
    if let Some(end) = target {
        crate::player::seek_to_ms(u64::try_from(end).unwrap_or(0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_category_has_a_name_and_the_defaults_cover_them_all() {
        assert_eq!(default_rules().categories.len(), CATEGORIES.len());
        assert_eq!(category("sponsor").1, "赞助");
        assert_eq!(category("brand_new").0, "未知");
    }
}
