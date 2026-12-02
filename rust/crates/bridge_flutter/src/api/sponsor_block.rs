//! SponsorBlock 的 Dart 导出。
//!
//! # 本模块是 typed 直连的**样板**（issue #64 / EPIC #67）
//!
//! 与此前七条路径（videoDetail、playurl、danmaku…）的区别：那些返回
//! **JSON 字符串**，Dart 再还原成既有模型；本模块返回 **typed 结构**，
//! Dart 直接消费，对应的 Dart 模型随本次迁移删除。
//!
//! 照抄时请连同下面四条约定一起抄：
//!
//! ## 1. 结果用值表达失败，不用 `Result`
//!
//! FRB 把 `Err` 映射成 Dart 异常，会逼每个调用点写 try/catch，漏一处就把
//! 一条可降级的路径变成线上崩溃。统一形状：
//!
//! ```text
//! XxxResult { data: Option<T>, error_kind, error_detail, error_code }
//! ```
//!
//! - `error_kind`：`network|remote|protocol|auth|storage|player|cancelled`，
//!   给程序做决策；
//! - `error_detail`：**可直接展示**的文案，不含凭据、不含完整 URL；
//! - `error_code`：协议自带的码。bilibili 接口是业务 code，本模块是 HTTP
//!   状态码——调用点要靠它区分 404（没有片段，静默）与其余失败。
//!
//! ## 2. 设置与凭据按请求传入，Rust 不存
//!
//! 服务器地址来自用户设置（基线 `Pref.blockServer`），与 Cookie 同理：
//! 真相源留在 Dart，Rust 每次用完即弃。
//!
//! ## 3. 实体字段保持 `Option`
//!
//! 服务端确实会省字段。在跨 FFI 处收紧成非空，失败模式是整条记录拿不到。
//!
//! ## 4. 迁移 PR 内必须带一次性 parity 测试
//!
//! typed 直连删掉了 Dart 模型，golden fixture 的期望值就失去了外部来源。
//! 办法：在 PR 里用**尚未删除的** Dart 模型解析同一份 fixture，与 Rust
//! 输出逐字段比对，通过后连同旧模型一起删。见
//! `test/services/rust/sponsor_block_parity_test.dart`。

use std::time::Duration;

use bili_api::http::RequestContext;
use bili_api::sponsor_block;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::error::DomainError;
use bili_domain::sponsor_block::{port_video, skip, submit};
use flutter_rust_bridge::frb;

use crate::api::init;
use crate::api::transport::TransportSettings;

/// 一个可跳过片段。字段语义见 `bili_domain::sponsor_block::SkipSegment`。
#[derive(Debug, Clone)]
pub struct SkipSegment {
    pub uuid: String,
    /// 分类名（`sponsor` / `selfpromo` / `interaction` …）。
    ///
    /// 刻意**不是**枚举：服务端随时会加新分类，收成枚举会让新分类变成
    /// 解析错误，整条列表拿不到。
    pub category: String,
    pub action_type: Option<String>,
    /// 起止（毫秒）。
    pub start_ms: i64,
    pub end_ms: i64,
    pub video_duration_ms: Option<f64>,
    pub votes: Option<i64>,
    pub cid: Option<String>,
}

/// 提交者统计。
#[derive(Debug, Clone)]
pub struct SponsorUserInfo {
    pub view_count: i64,
    pub minutes_saved: f64,
    pub segment_count: i64,
}

/// 片段列表的结果。
#[derive(Debug, Clone)]
pub struct SkipSegmentsResult {
    pub data: Option<Vec<SkipSegment>>,
    pub error_kind: Option<String>,
    pub error_detail: Option<String>,
    /// HTTP 状态码。**404 表示这个视频没有片段**，调用点应当静默处理。
    pub error_code: Option<i64>,
}

/// 统计信息的结果。
#[derive(Debug, Clone)]
pub struct SponsorUserInfoResult {
    pub data: Option<SponsorUserInfo>,
    pub error_kind: Option<String>,
    pub error_detail: Option<String>,
    pub error_code: Option<i64>,
}

/// 只关心成败的结果（服务器在线探测）。
#[derive(Debug, Clone)]
pub struct SponsorStatusResult {
    pub ok: bool,
    pub error_kind: Option<String>,
    pub error_detail: Option<String>,
    pub error_code: Option<i64>,
}

/// 返回一个字符串的结果（绑定的 YouTube id）。
#[derive(Debug, Clone)]
pub struct SponsorTextResult {
    pub data: Option<String>,
    pub error_kind: Option<String>,
    pub error_detail: Option<String>,
    pub error_code: Option<i64>,
}

/// 一次请求所需的公共参数。
///
/// 单独成结构而不是摊平成七八个参数：本模块有四个导出函数，每个都要这
/// 一组，摊平的话加一个字段要改四处签名，还得同步改 Dart 的四个调用点。
#[derive(Debug, Clone)]
pub struct SponsorBlockContext {
    /// 用户配置的服务器地址（基线 `Pref.blockServer`）。
    pub base_url: String,
    /// 请求头（`origin`、`x-ext-version`，debug 构建下基线不带）。
    pub headers: Vec<(String, String)>,
    pub timeout_ms: u64,
    pub transport: TransportSettings,
}

impl SponsorBlockContext {
    fn split(self) -> (String, RequestContext, ReqwestTransport) {
        let transport = ReqwestTransport::new(self.transport.to_config());
        let ctx = RequestContext {
            // 基地址在这个 API 里是整段可配的，不是路径前缀，因此单独传，
            // RequestContext 里留空。
            base_url: String::new(),
            // SponsorBlock 不认 bilibili 的账号体系，没有 Cookie 可带，
            // 自然也没有 csrf。
            cookie: None,
            csrf: None,
            headers: self.headers,
            timeout: Duration::from_millis(self.timeout_ms),
        };
        (self.base_url, ctx, transport)
    }
}

/// 取一个视频的可跳过片段。
pub async fn fetch_skip_segments(
    context: SponsorBlockContext,
    bvid: String,
    cid: i64,
) -> SkipSegmentsResult {
    let (base_url, ctx, transport) = context.split();
    let result = init::runtime()
        .spawn(async move {
            sponsor_block::fetch_skip_segments(&transport, &ctx, &base_url, &bvid, cid).await
        })
        .await;

    match flatten(result) {
        Ok(segments) => SkipSegmentsResult {
            data: Some(segments.into_iter().map(SkipSegment::from_domain).collect()),
            error_kind: None,
            error_detail: None,
            error_code: None,
        },
        Err(e) => SkipSegmentsResult {
            data: None,
            error_kind: Some(e.kind().to_string()),
            error_detail: Some(e.detail().to_owned()),
            error_code: e.code(),
        },
    }
}

/// 取提交者统计。`values` 是要查询的字段名。
pub async fn fetch_sponsor_user_info(
    context: SponsorBlockContext,
    user_id: String,
    values: Vec<String>,
) -> SponsorUserInfoResult {
    let (base_url, ctx, transport) = context.split();
    let result = init::runtime()
        .spawn(async move {
            sponsor_block::fetch_user_info(&transport, &ctx, &base_url, &user_id, &values).await
        })
        .await;

    match flatten(result) {
        Ok(info) => SponsorUserInfoResult {
            data: Some(SponsorUserInfo {
                view_count: info.view_count,
                minutes_saved: info.minutes_saved,
                segment_count: info.segment_count,
            }),
            error_kind: None,
            error_detail: None,
            error_code: None,
        },
        Err(e) => SponsorUserInfoResult {
            data: None,
            error_kind: Some(e.kind().to_string()),
            error_detail: Some(e.detail().to_owned()),
            error_code: e.code(),
        },
    }
}

/// 探测服务器是否在线。
pub async fn fetch_sponsor_uptime(context: SponsorBlockContext) -> SponsorStatusResult {
    let (base_url, ctx, transport) = context.split();
    let result = init::runtime()
        .spawn(async move { sponsor_block::fetch_uptime_status(&transport, &ctx, &base_url).await })
        .await;

    match flatten(result) {
        Ok(()) => SponsorStatusResult {
            ok: true,
            error_kind: None,
            error_detail: None,
            error_code: None,
        },
        Err(e) => SponsorStatusResult {
            ok: false,
            error_kind: Some(e.kind().to_string()),
            error_detail: Some(e.detail().to_owned()),
            error_code: e.code(),
        },
    }
}

/// 查稿件绑定的 YouTube 视频 id。
pub async fn fetch_port_video(
    context: SponsorBlockContext,
    bvid: String,
    cid: i64,
) -> SponsorTextResult {
    let (base_url, ctx, transport) = context.split();
    let result = init::runtime()
        .spawn(async move {
            sponsor_block::fetch_port_video(&transport, &ctx, &base_url, &bvid, cid).await
        })
        .await;

    match flatten(result) {
        Ok(id) => SponsorTextResult {
            data: Some(id),
            error_kind: None,
            error_detail: None,
            error_code: None,
        },
        Err(e) => SponsorTextResult {
            data: None,
            error_kind: Some(e.kind().to_string()),
            error_detail: Some(e.detail().to_owned()),
            error_code: e.code(),
        },
    }
}

/// 把稿件绑定到 YouTube 视频（搬运视频同步，#531）。成功时 `data` 是服务端
/// 给的 UUID。`duration_ms` 是稿件时长（毫秒），按基线四舍五入成整数秒。
pub async fn sponsor_post_port_video(
    context: SponsorBlockContext,
    bvid: String,
    cid: i64,
    ytb_id: String,
    user_id: String,
    duration_ms: i64,
) -> SponsorTextResult {
    let (base_url, ctx, transport) = context.split();
    let port = sponsor_block::PortVideo {
        bvid,
        cid,
        ytb_id,
        user_id,
        duration_sec: port_video::duration_sec(duration_ms),
    };
    let result = init::runtime()
        .spawn(
            async move { sponsor_block::post_port_video(&transport, &ctx, &base_url, &port).await },
        )
        .await;

    match flatten(result) {
        Ok(uuid) => SponsorTextResult {
            data: Some(uuid),
            error_kind: None,
            error_detail: None,
            error_code: None,
        },
        Err(e) => SponsorTextResult {
            data: None,
            error_kind: Some(e.kind().to_string()),
            error_detail: Some(e.detail().to_owned()),
            error_code: e.code(),
        },
    }
}

/// 链接里的 YouTube 视频 id；不是 YouTube 视频链接时为 `None`（基线
/// `UgcIntroPanel.youtubeRegExp`）。
#[frb(sync)]
#[must_use]
pub fn sponsor_youtube_id(url: String) -> Option<String> {
    port_video::youtube_video_id(&url)
}

/// 把 `JoinHandle` 的两层结果压平。
///
/// 任务 panic 或运行时关闭时**不**把 panic 传给 Dart：宿主 App 不该因为
/// 一条可降级的取数路径而崩溃。
fn flatten<T>(
    joined: Result<Result<T, DomainError>, tokio::task::JoinError>,
) -> Result<T, DomainError> {
    match joined {
        Ok(inner) => inner,
        Err(e) => Err(DomainError::new(
            bili_domain::error::ErrorKind::Network,
            format!("取数任务未完成: {e}"),
        )),
    }
}

impl SkipSegment {
    pub(crate) fn from_domain(s: bili_domain::sponsor_block::SkipSegment) -> Self {
        Self {
            uuid: s.uuid,
            category: s.category,
            action_type: s.action_type,
            start_ms: s.start_ms,
            end_ms: s.end_ms,
            video_duration_ms: s.video_duration_ms,
            votes: s.votes,
            cid: s.cid,
        }
    }
}

impl SkipSegment {
    fn to_domain(&self) -> bili_domain::sponsor_block::SkipSegment {
        bili_domain::sponsor_block::SkipSegment {
            uuid: self.uuid.clone(),
            category: self.category.clone(),
            action_type: self.action_type.clone(),
            start_ms: self.start_ms,
            end_ms: self.end_ms,
            video_duration_ms: self.video_duration_ms,
            votes: self.votes,
            cid: self.cid.clone(),
        }
    }
}

// ---------------------------------------------------------------------------
// 跳过判定（#387）。判据全在 `bili_domain::sponsor_block::skip`，这里只做形状
// 转换。四个函数都是 `#[frb(sync)]`：纯计算、量是十来条片段，而
// `sponsor_on_position` 每秒调一次，返回 Future 会让跳过晚一拍。
//
// 跟踪状态（哪些片段已跳过、上次的整秒）存在 Dart，每次原样传进来再存回去，
// 与 `danmaku_progress_step` 的游标同一个做法：桥接层不留全局表，片段列表随
// 页面走，页面销毁时没有东西要清。
//
// 跳过方式用 `u8` 而不是导出枚举：取值就是 Flutter `SkipType` 的序号（Hive
// 里存的也是它），本桥接层至今不导出枚举（AGENTS.md §2「纯数据结构」）。
// ---------------------------------------------------------------------------

/// 跳过设置。字段语义见 `bili_domain::sponsor_block::skip::SkipRules`。
#[derive(Debug, Clone)]
pub struct SponsorSkipRules {
    /// 启用的分类与跳过方式（`SkipType` 序号）。「禁用」的分类不要放进来。
    pub categories: Vec<(String, u8)>,
    pub min_length_ms: i64,
    /// 番剧影视片头片尾的统一跳过方式（`Pref.pgcSkipType` 序号）；UGC 传 `None`。
    pub uniform_mode: Option<u8>,
}

/// 生效的一条片段。
#[derive(Debug, Clone)]
pub struct PlannedSkipSegment {
    pub uuid: String,
    pub category: String,
    pub start_ms: i64,
    pub end_ms: i64,
    /// `SkipType` 序号（0..=3，不会是「禁用」）。
    pub mode: u8,
}

/// 进度条上的一段，比例 `0.0..=1.0`。
#[derive(Debug, Clone, Copy)]
pub struct SponsorProgressMark {
    pub start: f64,
    pub end: f64,
}

/// [`sponsor_skip_plan`] 的结果。`marks` 与 `segments` 下标一一对应，时长
/// 拿不到时为空。
#[derive(Debug, Clone)]
pub struct SponsorSkipPlan {
    pub segments: Vec<PlannedSkipSegment>,
    pub marks: Vec<SponsorProgressMark>,
}

/// [`sponsor_skip_on_position`] 的结果。
#[derive(Debug, Clone)]
pub struct SponsorPositionStep {
    /// 0：不做事；1：seek 到 `segments[index]` 的终点并提示已跳过；2：弹出
    /// `segments[index]` 的手动跳过按钮。
    pub action: u8,
    pub index: u32,
    /// 跟踪状态，调用方原样存回。
    pub handled: Vec<bool>,
    /// `-1` 表示还没处理过任何位置。
    pub last_sec: i64,
}

/// [`sponsor_skip_first_segment`] 的结果。
#[derive(Debug, Clone)]
pub struct SponsorFirstSegment {
    /// 按起点排好序的片段，调用方用它替换手上的列表（基线是原地排序，之后
    /// 的判定按新顺序走）。
    pub segments: Vec<PlannedSkipSegment>,
    pub handled: Vec<bool>,
    /// 新的起播点；`None` 表示不用动。
    pub start_ms: Option<i64>,
    /// 被跳过的片段在**排序后**列表里的下标，用于提示与上报。
    pub skipped: Vec<u32>,
}

fn plan_from_domain(p: skip::PlannedSegment) -> PlannedSkipSegment {
    PlannedSkipSegment {
        uuid: p.uuid,
        category: p.category,
        start_ms: p.start_ms,
        end_ms: p.end_ms,
        mode: p.mode.code(),
    }
}

/// 宿主传回来的 mode 只可能是 [`plan_from_domain`] 给出去的值；万一被改坏，
/// 当「仅显示」处理——最不打扰用户的一种。
fn plan_to_domain(p: &PlannedSkipSegment) -> skip::PlannedSegment {
    skip::PlannedSegment {
        uuid: p.uuid.clone(),
        category: p.category.clone(),
        start_ms: p.start_ms,
        end_ms: p.end_ms,
        mode: skip::SkipMode::from_code(p.mode).unwrap_or(skip::SkipMode::ShowOnly),
    }
}

fn tracker(handled: Vec<bool>, last_sec: i64) -> skip::SkipTracker {
    skip::SkipTracker {
        handled,
        last_sec: (last_sec >= 0).then_some(last_sec),
    }
}

/// 按设置筛出生效片段，并算出进度条比例。
///
/// `fallback_duration_ms` 是取流给的时长（基线 `timeLength`），第一条片段
/// 自带时长时不用它。
#[frb(sync)]
#[must_use]
pub fn sponsor_skip_plan(
    segments: Vec<SkipSegment>,
    rules: SponsorSkipRules,
    fallback_duration_ms: Option<i64>,
) -> SponsorSkipPlan {
    let raw: Vec<_> = segments.iter().map(SkipSegment::to_domain).collect();
    let rules = skip::SkipRules {
        categories: rules
            .categories
            .into_iter()
            .filter_map(|(c, m)| Some((c, skip::SkipMode::from_code(m)?)))
            .collect(),
        min_length_ms: rules.min_length_ms,
        uniform_mode: rules.uniform_mode.and_then(skip::SkipMode::from_code),
    };
    let planned = skip::plan_segments(&raw, &rules);
    let marks = skip::progress_marks(
        &planned,
        skip::video_duration_ms(&raw, fallback_duration_ms),
    )
    .into_iter()
    .map(|m| SponsorProgressMark {
        start: m.start,
        end: m.end,
    })
    .collect();
    SponsorSkipPlan {
        segments: planned.into_iter().map(plan_from_domain).collect(),
        marks,
    }
}

/// 播放位置变化时判定要不要跳 / 提示。
#[frb(sync)]
#[must_use]
pub fn sponsor_skip_on_position(
    segments: Vec<PlannedSkipSegment>,
    handled: Vec<bool>,
    last_sec: i64,
    position_ms: i64,
) -> SponsorPositionStep {
    let segs: Vec<_> = segments.iter().map(plan_to_domain).collect();
    let mut t = tracker(handled, last_sec);
    let (action, index) = match t.on_position(&segs, position_ms) {
        skip::PositionAction::None => (0, 0),
        skip::PositionAction::Skip(i) => (1, i),
        skip::PositionAction::Prompt(i) => (2, i),
    };
    SponsorPositionStep {
        action,
        index: u32::try_from(index).unwrap_or(u32::MAX),
        handled: t.handled,
        last_sec: t.last_sec.unwrap_or(-1),
    }
}

/// 起播时连着开头的可跳片段一起跳过，给出新的起播点。
#[frb(sync)]
#[must_use]
pub fn sponsor_skip_first_segment(
    segments: Vec<PlannedSkipSegment>,
    handled: Vec<bool>,
    start_ms: i64,
) -> SponsorFirstSegment {
    let mut segs: Vec<_> = segments.iter().map(plan_to_domain).collect();
    let mut t = tracker(handled, -1);
    let (start_ms, skipped) = t.first_segment(&mut segs, start_ms);
    SponsorFirstSegment {
        segments: segs.into_iter().map(plan_from_domain).collect(),
        handled: t.handled,
        start_ms,
        skipped: skipped
            .into_iter()
            .map(|i| u32::try_from(i).unwrap_or(u32::MAX))
            .collect(),
    }
}

// ---------------------------------------------------------------------------
// 写接口与提交面板的编辑规则（#388）。
//
// 写接口都不需要 bilibili 登录，身份是本地生成的 SponsorBlock userID，由
// Dart 从设置里读出来按请求传入（与服务器地址同理，Rust 不存）。幂等定级与
// 请求面见 `bili_api::sponsor_block` 的写接口段落。
//
// 编辑规则是 `#[frb(sync)]`：纯计算，点一下下拉框算一次。
// ---------------------------------------------------------------------------

/// 一条待提交的片段。字段语义见 `bili_domain::sponsor_block::submit::NewSegment`。
#[derive(Debug, Clone)]
pub struct SponsorNewSegment {
    /// 起止（秒）。
    pub start_sec: f64,
    pub end_sec: f64,
    pub category: String,
    pub action_type: String,
}

impl SponsorNewSegment {
    fn to_domain(&self) -> submit::NewSegment {
        submit::NewSegment {
            start_sec: self.start_sec,
            end_sec: self.end_sec,
            category: self.category.clone(),
            action_type: self.action_type.clone(),
        }
    }

    fn from_domain(s: submit::NewSegment) -> Self {
        Self {
            start_sec: s.start_sec,
            end_sec: s.end_sec,
            category: s.category,
            action_type: s.action_type,
        }
    }
}

/// 一次提交的参数。字段语义见 `bili_api::sponsor_block::Submission`。
#[derive(Debug, Clone)]
pub struct SponsorSubmission {
    pub bvid: String,
    pub cid: i64,
    pub user_id: String,
    pub user_agent: String,
    pub video_duration_sec: f64,
    pub segments: Vec<SponsorNewSegment>,
}

fn status_result(r: Result<(), DomainError>) -> SponsorStatusResult {
    match r {
        Ok(()) => SponsorStatusResult {
            ok: true,
            error_kind: None,
            error_detail: None,
            error_code: None,
        },
        Err(e) => SponsorStatusResult {
            ok: false,
            error_kind: Some(e.kind().to_string()),
            error_detail: Some(e.detail().to_owned()),
            error_code: e.code(),
        },
    }
}

async fn vote(
    context: SponsorBlockContext,
    uuid: String,
    user_id: String,
    vote: sponsor_block::Vote,
) -> SponsorStatusResult {
    let (base_url, ctx, transport) = context.split();
    let result = init::runtime()
        .spawn(async move {
            sponsor_block::vote_on_segment(&transport, &ctx, &base_url, &uuid, &user_id, &vote)
                .await
        })
        .await;
    status_result(flatten(result))
}

/// 给片段投赞成（`up`）或反对票。
pub async fn sponsor_vote(
    context: SponsorBlockContext,
    uuid: String,
    user_id: String,
    up: bool,
) -> SponsorStatusResult {
    let v = if up {
        sponsor_block::Vote::Up
    } else {
        sponsor_block::Vote::Down
    };
    vote(context, uuid, user_id, v).await
}

/// 投票把片段改成 `category` 分类。
pub async fn sponsor_change_category(
    context: SponsorBlockContext,
    uuid: String,
    user_id: String,
    category: String,
) -> SponsorStatusResult {
    vote(
        context,
        uuid,
        user_id,
        sponsor_block::Vote::Category(category),
    )
    .await
}

/// 上报一次跳过（服务端的跳过计数）。由宿主按「跳过计数上报」开关决定调不调。
pub async fn sponsor_report_viewed(
    context: SponsorBlockContext,
    uuid: String,
) -> SponsorStatusResult {
    let (base_url, ctx, transport) = context.split();
    let result = init::runtime()
        .spawn(
            async move { sponsor_block::report_viewed(&transport, &ctx, &base_url, &uuid).await },
        )
        .await;
    status_result(flatten(result))
}

/// 提交片段。成功时 `data` 是服务端回传的新片段，调用方并进当前列表。
pub async fn sponsor_post_segments(
    context: SponsorBlockContext,
    submission: SponsorSubmission,
) -> SkipSegmentsResult {
    let (base_url, ctx, transport) = context.split();
    let submission = sponsor_block::Submission {
        bvid: submission.bvid,
        cid: submission.cid,
        user_id: submission.user_id,
        user_agent: submission.user_agent,
        video_duration_sec: submission.video_duration_sec,
        segments: submission
            .segments
            .iter()
            .map(SponsorNewSegment::to_domain)
            .collect(),
    };
    let result = init::runtime()
        .spawn(async move {
            sponsor_block::post_segments(&transport, &ctx, &base_url, &submission).await
        })
        .await;
    match flatten(result) {
        Ok(segments) => SkipSegmentsResult {
            data: Some(segments.into_iter().map(SkipSegment::from_domain).collect()),
            error_kind: None,
            error_detail: None,
            error_code: None,
        },
        Err(e) => SkipSegmentsResult {
            data: None,
            error_kind: Some(e.kind().to_string()),
            error_detail: Some(e.detail().to_owned()),
            error_code: e.code(),
        },
    }
}

/// 分类允许的动作（`skip` / `mute` / `full` / `poi`）。未知分类为空。
#[frb(sync)]
#[must_use]
pub fn sponsor_allowed_actions(category: String) -> Vec<String> {
    submit::allowed_actions(&category)
        .iter()
        .map(|a| (*a).to_owned())
        .collect()
}

/// 改起点（`is_start`）或终点。
#[frb(sync)]
#[must_use]
pub fn sponsor_segment_set_bound(
    segment: SponsorNewSegment,
    is_start: bool,
    value: f64,
) -> SponsorNewSegment {
    let mut s = segment.to_domain();
    s.set_bound(is_start, value);
    SponsorNewSegment::from_domain(s)
}

/// 改分类，连带修正动作与起止。
#[frb(sync)]
#[must_use]
pub fn sponsor_segment_set_category(
    segment: SponsorNewSegment,
    category: String,
) -> SponsorNewSegment {
    let mut s = segment.to_domain();
    s.set_category(&category);
    SponsorNewSegment::from_domain(s)
}

/// 改动作，连带修正起止。不在分类允许表里的动作原样返回。
#[frb(sync)]
#[must_use]
pub fn sponsor_segment_set_action(segment: SponsorNewSegment, action: String) -> SponsorNewSegment {
    let mut s = segment.to_domain();
    s.set_action(&action);
    SponsorNewSegment::from_domain(s)
}
