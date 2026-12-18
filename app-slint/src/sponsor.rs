//! 空降助手（SponsorBlock，#387，EPIC #349 模块 3）。
//!
//! 判定全在业务 crate，这里只按顺序调用并把结果搬上 UI：
//!
//! - 取片段：`bili_api::sponsor_block::fetch_skip_segments`（第三方服务器）
//! - 筛片段、定跳过方式、进度条比例、播放中何时跳 / 提示、起播连跳：
//!   `bili_domain::sponsor_block::skip`
//! - 片段起止的显示格式：`bili_core::display_format::timestamp_ms`
//! - 投票 / 改分类、跳过上报、提交片段（#388）：`bili_api::sponsor_block` 的写
//!   接口；提交面板里分类 × 动作 × 起止的约束：`bili_domain::sponsor_block::submit`
//!
//! - 搬运视频同步（#531）：识别 YouTube 链接在
//!   `bili_domain::sponsor_block::port_video`，查 / 绑定在 `bili_api::sponsor_block`
//!   的 `fetch_port_video` / `post_port_video`
//!
//! 留在宿主的只有分类 / 动作名称、分类说明与提示文案（AGENTS.md §2 允许的字面量）。
//!
//! 开关默认关，与基线 `Pref.enableSponsorBlock` 一致——关着时不向第三方
//! 服务器发任何请求。开关在「其它设置」（#624），其余设置项在空降助手设置页
//! （`settings::sponsor_set`，#625）：
//!
//! - 番剧官方片段来自播放响应，与空降助手的开关独立（#278）。
//! - 开关、各分类的跳过方式与最短时长（`Settings::sponsor_skip_rules`）、颜色
//!   （`Settings::sponsor_colors`）：每次开视频时读（基线 `BlockConfigMixin` 随
//!   播放控制器建一次）；
//! - 跳过提示（`blockToast`）、跳过计数上报（`blockTrack`）：每次跳过时读（基线
//!   `_skipToast` 直接读 `Pref`）；
//! - 服务器地址（`blockServer`）：每次请求时读（基线 `RustSponsorBlock._context`）。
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
use bili_api::sponsor_block::{PortVideo, Submission, Vote};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::sponsor_block::skip::{
    self, PlannedSegment, PositionAction, SkipMode, SkipRules, SkipTracker,
};
use bili_domain::sponsor_block::submit::{self, NewSegment};
use bili_domain::sponsor_block::{SkipSegment, port_video};
use slint::{Color, ComponentHandle, ModelRc, SharedString, VecModel};

use crate::store::Store;
use crate::{
    AppWindow, Player, Sponsor, SponsorCategory, SponsorDraft, SponsorItem, SponsorMark,
    SponsorPrompt,
};

/// 本地 SponsorBlock 用户 ID（基线 `Pref.blockUserID`），第一次用到时生成。
const KEY_USER_ID: &str = bili_domain::settings::keys::BLOCK_USER_ID;
/// 「跳过计数上报」开关（基线 `Pref.blockTrack`）。
const KEY_TRACK: &str = bili_domain::settings::keys::BLOCK_TRACK;
/// 「显示跳过Toast」开关（基线 `Pref.blockToast`）。
const KEY_TOAST: &str = bili_domain::settings::keys::BLOCK_TOAST;
/// 服务器地址（基线 `Pref.blockServer`）。
const KEY_SERVER: &str = bili_domain::settings::keys::BLOCK_SERVER;

/// 动作名称，下标与 `submit::ACTIONS` 一一对应（基线 `ActionType.title`）。
const ACTION_TITLES: [&str; 4] = ["跳过", "静音", "整个视频", "精彩时刻"];

/// 手动跳过提示每隔这么久收起最旧的一条（基线 `Timer.periodic(4s)`）。
const PROMPT_TICK: Duration = Duration::from_secs(4);

/// 请求超时，与基线 `RustSponsorBlock._timeoutMs` 一致。
const TIMEOUT: Duration = Duration::from_secs(10);

/// 分类表：key、名称、简称、说明（设置页用）。顺序与基线 `SegmentType` 一致。
///
/// 名称与说明是界面文案，属宿主（AGENTS.md §2）。「哪些分类、什么顺序」与默认
/// 颜色在 Rust（`bili_domain::settings::{SPONSOR_CATEGORIES,
/// SPONSOR_DEFAULT_COLORS}`，#625），这里的 key 顺序由单测对齐。
pub(crate) const CATEGORIES: [(&str, &str, &str, &str); 12] = [
    (
        "sponsor",
        "赞助/恰饭",
        "赞助",
        "付费推广、推荐和直接广告。不是自我推广或免费提及他们喜欢的商品/创作者/网站/产品。",
    ),
    (
        "selfpromo",
        "无偿/自我推广",
        "推广",
        "类似于 “赞助广告” ，但无报酬或是自我推广。包括有关商品、捐赠的部分或合作者的信息。",
    ),
    (
        "exclusive_access",
        "独家访问/抢先体验",
        "品牌合作",
        "仅用于对整个视频进行标记。适用于展示UP主免费或获得补贴后使用的产品、服务或场地的视频。",
    ),
    (
        "interaction",
        "三连/互动提醒",
        "三连提醒",
        "视频中间简短提醒观众来一键三连或关注。 如果片段较长，或是有具体内容，则应分类为自我推广。",
    ),
    (
        "poi_highlight",
        "精彩时刻/重点",
        "精彩时刻",
        "大部分人都在寻找的空降时间。类似于“封面在12:34”的评论。",
    ),
    (
        "intro",
        "过场/开场动画",
        "开场动画",
        "没有实际内容的间隔片段。可以是暂停、静态帧或重复动画。不适用于包含内容的过场。",
    ),
    (
        "outro",
        "鸣谢/结束画面",
        "片尾",
        "致谢画面或片尾画面。不包含内容的结尾。",
    ),
    (
        "preview",
        "回顾/概要",
        "预览",
        "展示此视频或同系列视频将出现的画面集锦，片段中所有内容都将在之后的正片中再次出现。",
    ),
    (
        "padding",
        "填充内容/前黑/后黑",
        "填充内容",
        "搬运视频片头片尾的纯粹填充内容，如黑屏或无关画面，与视频主体内容无实际意义和关联。",
    ),
    (
        "filler",
        "离题闲聊/玩笑",
        "离题",
        "仅作为填充内容或增添趣味而添加的离题片段，这些内容对理解视频的主要内容并非必需。这不包括提供背景信息或上下文的片段。这是一个非常激进的分类，适用于当你不想看'娱乐性'内容的时候。",
    ),
    (
        "music_offtopic",
        "音乐:非音乐部分",
        "非音乐",
        "仅用于音乐视频。此分类只能用于音乐视频中未包括于其他分类的部分。",
    ),
    (
        "jumpscare",
        "惊吓片段",
        "惊吓",
        "突发大音量、跳脸、恐怖音效及意外惊吓。",
    ),
];

crate::ui_local::ui_local! {
    /// 各分类的颜色（ARGB），开视频时按设置读（基线 `BlockConfigMixin.blockColor`）。
    static COLORS: std::cell::Cell<[u32; 12]> =
        const { std::cell::Cell::new(bili_domain::settings::SPONSOR_DEFAULT_COLORS) };
}

fn category(key: &str) -> (&'static str, &'static str, Color) {
    let colors = COLORS.get();
    CATEGORIES
        .iter()
        .zip(colors)
        .find(|(c, _)| c.0 == key)
        .map_or(
            ("未知", "未知", Color::from_rgb_u8(0x88, 0x88, 0x88)),
            |(c, argb)| (c.1, c.2, Color::from_argb_encoded(argb)),
        )
}

/// 当前的服务器地址（基线 `Pref.blockServer`，每次请求时读）。任何线程都能调。
pub(crate) fn base_url() -> String {
    crate::store::current_settings().string(KEY_SERVER)
}

/// 分类的名称（离线缓存「空降片段」框，#651）；不认识的写「未知」。
pub(crate) fn category_title(key: &str) -> &'static str {
    CATEGORIES
        .iter()
        .find(|c| c.0 == key)
        .map_or("未知", |c| c.1)
}

fn mode_label(mode: SkipMode) -> &'static str {
    match mode {
        SkipMode::AlwaysSkip => "总是跳过",
        SkipMode::SkipOnce => "跳过一次",
        SkipMode::SkipManually => "手动跳过",
        SkipMode::ShowOnly => "仅显示",
    }
}

struct State {
    app: slint::Weak<AppWindow>,
    rt: tokio::runtime::Handle,
    store: Rc<Store>,
    /// 两种来源的跳过规则，开视频时按设置读。
    rules: SkipRules,
    /// 开一次视频加一；在途的片段响应据此认出自己是不是过期的。
    generation: u64,
    /// 当前视频：bvid、cid、取流给的时长。
    target: Option<(String, i64, Option<i64>)>,
    /// 服务端给的原始片段（含提交后回传的），算进度条时长要用。
    raw: Vec<SkipSegment>,
    segments: Vec<PlannedSegment>,
    tracker: SkipTracker,
    /// 播放器最近一次报的位置与时长（毫秒），提交面板「设为当前」用。
    position_ms: i64,
    duration_ms: i64,
    /// 提交面板里的待提交片段（基线 `postList`，换视频不清，与基线一致）。
    drafts: Vec<NewSegment>,
    posting: bool,
    /// 片段到了之后，第一次拿到播放位置时做一次起播连跳。
    first_pending: bool,
    /// 手动跳过提示：（提示 id，片段下标），最新的在前。
    prompts: Vec<(i32, usize)>,
    next_prompt: i32,
    prompt_timer: slint::Timer,
    /// 搬运视频同步（#531）：查绑定中或确认框开着时的那条链接。
    port: Option<PendingPort>,
}

/// 一次「搬运视频同步」：点的链接、要绑定的稿件与 YouTube 视频。
#[derive(Debug, Clone)]
struct PendingPort {
    generation: u64,
    url: String,
    bvid: String,
    cid: i64,
    ytb_id: String,
    duration_ms: i64,
    /// 查到的绑定就是这个 YouTube 视频（确认框只是告知）。
    bound: bool,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|cell| {
        let mut guard = cell.try_borrow_mut().ok()?;
        guard.as_mut().map(f)
    })
}

pub fn install(app: &AppWindow, rt: tokio::runtime::Handle, store: Rc<Store>) {
    let settings = store.settings();
    let rules = settings.sponsor_skip_rules();
    COLORS.set(settings.sponsor_colors());
    app.global::<Sponsor>().set_enabled(rules.sponsor_enabled);
    STATE.with(|cell| {
        *cell.borrow_mut() = Some(State {
            app: app.as_weak(),
            rt,
            store,
            rules,
            generation: 0,
            target: None,
            raw: Vec::new(),
            segments: Vec::new(),
            tracker: SkipTracker::default(),
            position_ms: 0,
            duration_ms: 0,
            drafts: Vec::new(),
            posting: false,
            first_pending: false,
            prompts: Vec::new(),
            next_prompt: 0,
            prompt_timer: slint::Timer::default(),
            port: None,
        });
    });

    let s = app.global::<Sponsor>();
    s.on_jump(|i| jump(usize::try_from(i).unwrap_or(usize::MAX)));
    s.on_prompt_skip(prompt_skip);
    s.on_vote(|i, up| vote(usize::try_from(i).unwrap_or(usize::MAX), up));
    s.on_change_category(|i, c| {
        change_category(
            usize::try_from(i).unwrap_or(usize::MAX),
            usize::try_from(c).unwrap_or(usize::MAX),
        );
    });
    s.on_post_open(post_open);
    s.on_post_close(|| {
        with_state(|s| {
            if let Some(app) = s.app.upgrade() {
                app.global::<Sponsor>().set_post_visible(false);
            }
        });
    });
    s.on_draft_add(|| {
        edit_drafts(|s| {
            s.drafts
                .insert(0, NewSegment::at_position(sec(s.position_ms)))
        })
    });
    s.on_draft_remove(|i| {
        edit_drafts(|s| {
            if let Ok(i) = usize::try_from(i)
                && i < s.drafts.len()
            {
                s.drafts.remove(i);
            }
        });
    });
    s.on_draft_bound(|i, is_start, to_current| {
        edit_drafts(|s| {
            let value = if to_current {
                sec(s.position_ms)
            } else if is_start {
                0.0
            } else {
                sec(s.duration_ms)
            };
            if let Some(d) = usize::try_from(i).ok().and_then(|i| s.drafts.get_mut(i)) {
                d.set_bound(is_start, value);
            }
        });
    });
    s.on_draft_category(|i, c| {
        edit_drafts(|s| {
            let key = usize::try_from(c)
                .ok()
                .and_then(|c| CATEGORIES.get(c))
                .map(|c| c.0);
            if let (Some(d), Some(key)) = (
                usize::try_from(i).ok().and_then(|i| s.drafts.get_mut(i)),
                key,
            ) {
                d.set_category(key);
            }
        });
    });
    s.on_draft_action(|i, a| {
        edit_drafts(|s| {
            let action = usize::try_from(a).ok().and_then(|a| submit::ACTIONS.get(a));
            if let (Some(d), Some(action)) = (
                usize::try_from(i).ok().and_then(|i| s.drafts.get_mut(i)),
                action,
            ) {
                d.set_action(action);
            }
        });
    });
    s.on_submit(submit_drafts);
    s.on_port_answer(port_answer);

    publish_categories(&s);
    let actions: Vec<SharedString> = ACTION_TITLES.iter().map(|&t| t.into()).collect();
    s.set_actions(ModelRc::from(Rc::new(VecModel::from(actions))));
}

/// 提交面板与改分类菜单里的分类表（颜色随设置）。
fn publish_categories(g: &Sponsor<'_>) {
    let categories: Vec<SponsorCategory> = CATEGORIES
        .iter()
        .map(|c| SponsorCategory {
            title: c.1.into(),
            color: category(c.0).2,
        })
        .collect();
    g.set_categories(ModelRc::from(Rc::new(VecModel::from(categories))));
}

#[allow(clippy::cast_precision_loss)]
fn sec(ms: i64) -> f64 {
    ms as f64 / 1000.0
}

/// 上游 wiki 要求的公用头（基线 `RustSponsorBlock._context`）。
pub(crate) fn request_context() -> RequestContext {
    RequestContext {
        base_url: String::new(),
        cookie: None,
        csrf: None,
        headers: vec![
            ("origin".to_owned(), "KiliKili".to_owned()),
            (
                "x-ext-version".to_owned(),
                env!("CARGO_PKG_VERSION").to_owned(),
            ),
        ],
        timeout: TIMEOUT,
    }
}

/// 本地用户 ID，没有就生成一个存起来（基线 `Pref.blockUserID` 的 getter）。
fn user_id(s: &State) -> String {
    user_id_or_create(&s.store)
}

/// 同 [`user_id`]，给设置页用（#625）。
pub(crate) fn user_id_or_create(store: &Store) -> String {
    if let Some(id) = store
        .settings()
        .opt_string(KEY_USER_ID)
        .filter(|id| !id.is_empty())
    {
        return id;
    }
    let id = random_user_id();
    store.set_setting(KEY_USER_ID, id.as_str());
    id
}

/// 新生成一个用户 ID（基线 `Digest(16 个随机字节)`，设置页的「随机」也用它）。
pub(crate) fn random_user_id() -> String {
    let mut bytes = [0u8; 16];
    if getrandom::fill(&mut bytes).is_err() {
        // 拿不到系统熵源时退回时间戳：ID 只用来让服务端认出「同一个人」，
        // 不是凭据。
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        bytes = nanos.to_le_bytes();
    }
    submit::user_id_from_bytes(bytes)
}

/// 播放器拿到了这条视频的流（取流成功）。切 P、换视频都走这里。
pub fn open(bvid: &str, cid: i64, duration_ms: Option<i64>) {
    open_with_official(bvid, cid, duration_ms, &[]);
}

/// 正片接口已给出官方片段时，先装上，不必等第三方片段请求。
pub fn open_with_official(
    bvid: &str,
    cid: i64,
    duration_ms: Option<i64>,
    official_clips: &[SkipSegment],
) {
    with_state(|s| {
        reset(s);
        s.target = Some((bvid.to_owned(), cid, duration_ms));
        let generation = s.generation;
        apply(s, generation, official_clips);
        if s.rules.sponsor_enabled {
            fetch(s);
        }
    });
}

/// 离线条目只读缓存（#652），不发第三方请求；两种来源仍各看自己的设置。
pub fn open_local(bvid: &str, cid: i64, duration_ms: Option<i64>, segments: &[SkipSegment]) {
    with_state(|s| {
        reset(s);
        s.target = Some((bvid.to_owned(), cid, duration_ms));
        let generation = s.generation;
        apply(s, generation, segments);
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
    load_config(s);
    s.generation += 1;
    // 换了视频：在查的、开着的「搬运视频同步」都作废（#531）。
    s.port = None;
    s.raw.clear();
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
        g.set_port_text(SharedString::new());
    }
}

/// 按设置重读开关、跳过规则与颜色（开视频、停播时；基线 `BlockConfigMixin`
/// 随播放控制器建一次）。
fn load_config(s: &mut State) {
    let settings = s.store.settings();
    s.rules = settings.sponsor_skip_rules();
    let colors = settings.sponsor_colors();
    let recolor = colors != COLORS.get();
    COLORS.set(colors);
    if let Some(app) = s.app.upgrade() {
        let g = app.global::<Sponsor>();
        g.set_enabled(s.rules.sponsor_enabled);
        if recolor {
            publish_categories(&g);
        }
    }
}

fn fetch(s: &mut State) {
    let Some((bvid, cid, _)) = s.target.clone() else {
        return;
    };
    let generation = s.generation;
    s.rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let ctx = request_context();
        let result =
            bili_api::sponsor_block::fetch_skip_segments(&transport, &ctx, &base_url(), &bvid, cid)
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
    // 迟到的第三方片段只追加，不能在已有官方片段的提示显示后重新排序下标。
    s.first_pending |= s.segments.is_empty();
    append(s, raw);
}

/// 把一批片段**并入**当前列表（基线 `handleSBData`：提交片段后服务端回传的
/// 片段追加在已有片段之后）。
fn append(s: &mut State, raw: &[SkipSegment]) {
    let added = skip::plan_segments(raw, &s.rules);
    s.raw.extend_from_slice(raw);
    s.tracker
        .handled
        .extend(std::iter::repeat_n(false, added.len()));
    s.segments.extend(added);
    let duration = s.target.as_ref().and_then(|t| t.2);
    let marks = skip::progress_marks(&s.segments, skip::video_duration_ms(&s.raw, duration));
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
                can_vote: s.rules.sponsor_enabled && seg.sponsor_uuid().is_some(),
            }
        })
        .collect();
    app.global::<Sponsor>()
        .set_items(ModelRc::from(Rc::new(VecModel::from(items))));
}

/// 播放器的进度快照（已过滤掉起播 / 重开时的 0）。在播放器的 `with_core` 里
/// 调用，见模块文档的「重入」。
pub fn on_progress(position_ms: u64, duration_ms: u64) {
    let position = i64::try_from(position_ms).unwrap_or(i64::MAX);
    with_state(|s| {
        s.position_ms = position;
        s.duration_ms = i64::try_from(duration_ms).unwrap_or(i64::MAX);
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

/// 基线 `_skipToast`：「显示跳过Toast」开着时提示；「跳过计数上报」开着时顺带
/// 上报一次（#388，失败静默，基线同）。两个开关都是跳过时现读（基线读 `Pref`）。
fn skipped_toast(s: &State, i: usize) {
    if let Some(seg) = s.segments.get(i) {
        let settings = s.store.settings();
        if settings.bool(KEY_TOAST) {
            toast(s, &format!("已跳过{}片段", category(&seg.category).1));
        }
        if settings.bool(KEY_TRACK)
            && let Some(uuid) = seg.sponsor_uuid().map(str::to_owned)
        {
            s.rt.spawn(async move {
                let transport = ReqwestTransport::new(TransportConfig::default());
                let r = bili_api::sponsor_block::report_viewed(
                    &transport,
                    &request_context(),
                    &base_url(),
                    &uuid,
                )
                .await;
                if let Err(e) = r {
                    eprintln!("[sponsor] 跳过上报失败：{}", e.detail());
                }
            });
        }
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
        if seg.mode == SkipMode::ShowOnly {
            toast(s, &format!("已跳至{}", category(&seg.category).1));
        } else {
            // 基线 `onSkip(isSkip: true)` 走 `_skipToast`，同样会上报。
            skipped_toast(s, index);
        }
        Some(seg.end_ms)
    })
    .flatten();
    if let Some(end) = target {
        crate::player::seek_to_ms(u64::try_from(end).unwrap_or(0));
    }
}

// ---------------------------------------------------------------------------
// 投票与提交（#388）
// ---------------------------------------------------------------------------

/// 片段列表第 `index` 项的赞成 / 反对票（基线 `_doVote`）。
fn vote(index: usize, up: bool) {
    send_vote(
        index,
        if up { Vote::Up } else { Vote::Down },
        "投票成功",
        "投票失败",
    );
}

/// 片段列表第 `index` 项改成第 `cat` 个分类（基线 `_showCategoryDialog`）。
fn change_category(index: usize, cat: usize) {
    let Some(key) = CATEGORIES.get(cat).map(|c| c.0) else {
        return;
    };
    send_vote(
        index,
        Vote::Category(key.to_owned()),
        "类别更改成功",
        "类别更改失败",
    );
}

fn send_vote(index: usize, vote: Vote, ok_text: &'static str, err_text: &'static str) {
    with_state(|s| {
        if !s.rules.sponsor_enabled {
            return;
        }
        let Some(uuid) = s
            .segments
            .get(index)
            .and_then(PlannedSegment::sponsor_uuid)
            .map(str::to_owned)
        else {
            return;
        };
        let user = user_id(s);
        s.rt.spawn(async move {
            let transport = ReqwestTransport::new(TransportConfig::default());
            let r = bili_api::sponsor_block::vote_on_segment(
                &transport,
                &request_context(),
                &base_url(),
                &uuid,
                &user,
                &vote,
            )
            .await;
            let text = match r {
                Ok(()) => ok_text.to_owned(),
                Err(e) => format!("{err_text}: {}", e.detail()),
            };
            let _ = slint::invoke_from_event_loop(move || {
                with_state(|s| toast(s, &text));
            });
        });
    });
}

/// 打开提交面板；列表空着时先放一条「0 到当前位置」（基线 `onBlock`）。
fn post_open() {
    edit_drafts(|s| {
        if s.drafts.is_empty() {
            s.drafts.push(NewSegment::at_position(sec(s.position_ms)));
        }
    });
    with_state(|s| {
        if let Some(app) = s.app.upgrade() {
            app.global::<Sponsor>().set_post_visible(true);
        }
    });
}

/// 改一下待提交列表再整表刷新到界面。
fn edit_drafts(f: impl FnOnce(&mut State)) {
    with_state(|s| {
        f(s);
        show_drafts(s);
    });
}

fn show_drafts(s: &State) {
    let Some(app) = s.app.upgrade() else { return };
    let rows: Vec<SponsorDraft> = s
        .drafts
        .iter()
        .map(|d| {
            let cat = CATEGORIES.iter().position(|c| c.0 == d.category);
            let (title, _, color) = category(&d.category);
            let action = submit::ACTIONS.iter().position(|a| *a == d.action_type);
            let allowed = submit::allowed_actions(&d.category);
            let allowed: Vec<bool> = submit::ACTIONS
                .iter()
                .map(|a| allowed.contains(a))
                .collect();
            #[allow(clippy::cast_possible_truncation)]
            let ms = |v: f64| (v * 1000.0).round() as i64;
            SponsorDraft {
                start: bili_core::display_format::timestamp_ms(ms(d.start_sec)).into(),
                end: bili_core::display_format::timestamp_ms(ms(d.end_sec)).into(),
                show_range: !d.is_whole_video(),
                point: d.is_point(),
                category: cat.and_then(|c| i32::try_from(c).ok()).unwrap_or(-1),
                category_title: title.into(),
                color,
                action: action.and_then(|a| i32::try_from(a).ok()).unwrap_or(-1),
                action_title: action.map_or("", |a| ACTION_TITLES[a]).into(),
                allowed: ModelRc::from(Rc::new(VecModel::from(allowed))),
            }
        })
        .collect();
    let g = app.global::<Sponsor>();
    g.set_drafts(ModelRc::from(Rc::new(VecModel::from(rows))));
    g.set_posting(s.posting);
}

/// 确认后提交（基线 `_onPost`）。成功：提示、清空、关面板、把回传片段并进
/// 当前列表；失败：提示原因，列表留着。
fn submit_drafts() {
    with_state(|s| {
        if s.posting || s.drafts.is_empty() {
            return;
        }
        let Some((bvid, cid, _)) = s.target.clone() else {
            toast(s, "提交失败: 没有在播的视频");
            return;
        };
        let submission = Submission {
            bvid,
            cid,
            user_id: user_id(s),
            // 基线 release 构建的 userAgent。
            user_agent: format!("KiliKili/{}", env!("CARGO_PKG_VERSION")),
            video_duration_sec: sec(s.duration_ms),
            segments: s.drafts.clone(),
        };
        s.posting = true;
        show_drafts(s);
        let generation = s.generation;
        s.rt.spawn(async move {
            let transport = ReqwestTransport::new(TransportConfig::default());
            let r = bili_api::sponsor_block::post_segments(
                &transport,
                &request_context(),
                &base_url(),
                &submission,
            )
            .await;
            let _ = slint::invoke_from_event_loop(move || {
                with_state(|s| {
                    s.posting = false;
                    match r {
                        Ok(added) => {
                            toast(s, "提交成功");
                            s.drafts.clear();
                            if let Some(app) = s.app.upgrade() {
                                app.global::<Sponsor>().set_post_visible(false);
                            }
                            // 换了视频就不并了：回传的是上一条视频的片段。
                            if generation == s.generation {
                                append(s, &added);
                            }
                        }
                        Err(e) => toast(s, &format!("提交失败: {}", e.detail())),
                    }
                    show_drafts(s);
                });
            });
        });
    });
}

// ---------------------------------------------------------------------------
// 搬运视频同步（#531）
// ---------------------------------------------------------------------------

/// 简介里的链接被点了（基线 `UgcIntroPanel.buildDesc`）。空降助手开着、时长
/// 已知、又是 YouTube 视频链接时接手：先查这个稿件绑了哪个 YouTube 视频，
/// 再弹确认框。返回 `false` 时调用方照常打开链接。
pub fn desc_link(url: &str) -> bool {
    with_state(|s| {
        if !s.rules.sponsor_enabled {
            return false;
        }
        let Some((bvid, cid, time_length)) = s.target.clone() else {
            return false;
        };
        // 基线 `timeLength ?? durationInMilliseconds`，> 0 才走这一步。
        let duration_ms = time_length.unwrap_or(s.duration_ms);
        if duration_ms <= 0 {
            return false;
        }
        let Some(ytb_id) = port_video::youtube_video_id(url) else {
            return false;
        };
        if s.port.is_some() {
            // 上一次还在查或确认框开着：吞掉这次点击。
            return true;
        }
        let generation = s.generation;
        s.port = Some(PendingPort {
            generation,
            url: url.to_owned(),
            bvid: bvid.clone(),
            cid,
            ytb_id: ytb_id.clone(),
            duration_ms,
            bound: false,
        });
        s.rt.spawn(async move {
            let transport = ReqwestTransport::new(TransportConfig::default());
            let r = bili_api::sponsor_block::fetch_port_video(
                &transport,
                &request_context(),
                &base_url(),
                &bvid,
                cid,
            )
            .await;
            // 查不到（404 / 失败）按「没绑定」处理，与基线一致。
            let bound = r.is_ok_and(|id| id == ytb_id);
            let _ = slint::invoke_from_event_loop(move || {
                with_state(|s| show_port(s, generation, bound));
            });
        });
        true
    })
    .unwrap_or(false)
}

fn show_port(s: &mut State, generation: u64, bound: bool) {
    let Some(port) = s.port.as_mut().filter(|p| p.generation == generation) else {
        return;
    };
    port.bound = bound;
    let text = if bound {
        format!("该视频已绑定到此YouTube视频({})", port.ytb_id)
    } else {
        format!("是否将该视频绑定到此YouTube视频({})", port.ytb_id)
    };
    if let Some(app) = s.app.upgrade() {
        app.global::<Sponsor>().set_port_text(text.into());
    }
}

/// 确认框的回答。没绑定又点了确认就提交绑定；其余情况（取消、已绑定）照旧
/// 打开链接——基线就是这么走的。
fn port_answer(ok: bool) {
    let Some(port) = with_state(|s| {
        if let Some(app) = s.app.upgrade() {
            app.global::<Sponsor>().set_port_text(SharedString::new());
        }
        s.port.take()
    })
    .flatten() else {
        return;
    };
    if !ok || port.bound {
        // 基线：不提交搬运就照常 `handleWebview` 打开这条链接。
        crate::link::handle_webview(&port.url, false);
        return;
    }
    with_state(|s| {
        let body = PortVideo {
            bvid: port.bvid,
            cid: port.cid,
            ytb_id: port.ytb_id,
            user_id: user_id(s),
            duration_sec: port_video::duration_sec(port.duration_ms),
        };
        s.rt.spawn(async move {
            let transport = ReqwestTransport::new(TransportConfig::default());
            let r = bili_api::sponsor_block::post_port_video(
                &transport,
                &request_context(),
                &base_url(),
                &body,
            )
            .await;
            let text = match r {
                Ok(_) => "提交搬运视频成功".to_owned(),
                Err(e) => format!("提交搬运视频失败: {}", e.detail()),
            };
            let _ = slint::invoke_from_event_loop(move || {
                with_state(|s| toast(s, &text));
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categories_follow_the_rust_table() {
        let keys: Vec<&str> = CATEGORIES.iter().map(|c| c.0).collect();
        assert_eq!(keys, bili_domain::settings::SPONSOR_CATEGORIES);
        assert_eq!(category("sponsor").1, "赞助");
        assert_eq!(category("brand_new").0, "未知");
    }
}
