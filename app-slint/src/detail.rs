//! 视频详情页（RFC §7.2 模块 3，#369）：简介、分 P、合集与相关推荐。
//!
//! 接口、签名、解析都是现成的 Rust：详情 `bili_api::client::fetch_video_detail`
//! （基线的 Rust 取数路径用的也是它），相关推荐
//! `bili_api::video_feed::fetch_related`。字怎么写在 `bili_core::display_format`
//! （计数、时长、完整日期、简介拼接）。这里只有宿主的活：何时发请求、结果怎么
//! 摆到 `DetailFeed` 上。
//!
//! 两条请求并发发出，相关推荐失败不拖累详情（基线也是两个控制器各管各的）。
//!
//! 返回栈（`nav.rs`）回到一条看过的视频时，从这里的小缓存直接摆出来，不重新
//! 请求——基线的页面栈每层都活着，回来时内容原样还在。
//!
//! 未登录（AGENTS.md §3 的账号选择：详情用 `heartbeat` 账号）。登录是模块 4。
//!
//! 线程模型同 `popular.rs`：状态只在 UI 线程上动，跨线程只传 `Send` 的数据。

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::transport_reqwest::ReqwestTransport;
use bili_api::video_feed;
use bili_core::video_tag::{self, TagChip, TagTap};
use bili_core::{display_format, image_url, strip_cover};
use bili_domain::related_chain::RelatedChain;
use bili_domain::space_rules;
use bili_domain::video::VideoDetail;
use bili_domain::video_feed::FeedFilter;
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::Covers;
use crate::feeds::{CardData, hot_card, set_cover, to_card};
use crate::retry::LoadError;
use crate::session::{Session, api};
use crate::slots::SlotList;
use crate::{
    AppWindow, DetailFeed, FeedPhase, FooterPhase, PartRow, SlotExtent, SlotView, VideoCard,
};

/// 缓存最近几条详情，返回时直接摆。一路点相关推荐再一路退回来，常见深度
/// 不过几层。
const CACHE: usize = 8;

/// 设置「视频页显示相关视频」（基线 `SettingBoxKey.showRelatedVideo`，#618）。
const KEY_SHOW_RELATED: &str = "showRelatedVideo";
/// 设置「显示视频警告/争议信息」（基线 `SettingBoxKey.showArgueMsg`，#618）。
const KEY_SHOW_ARGUE: &str = "showArgueMsg";
/// 评论设置「显示视频评论」与「默认展示评论区」（#621，基线 `showVideoReply` /
/// `defaultShowComment`）。
pub(crate) const KEY_SHOW_REPLY: &str = "showVideoReply";
const KEY_DEFAULT_COMMENT: &str = "defaultShowComment";

/// 跨线程传回来的详情（`Image` 不是 `Send`，只带地址）。
#[derive(Debug, Clone, Default)]
struct Loaded {
    title: String,
    up_name: String,
    face_url: String,
    view: String,
    danmaku: String,
    date: String,
    bvid: String,
    avid: String,
    desc: String,
    argue: String,
    like: String,
    coin: String,
    favorite: String,
    /// 收藏数原值：收藏面板（#427）按它加减。
    favorite_count: i64,
    share: String,
    cover_url: String,
    /// 封面原图地址（分享至动态的预览，#499；`cover_url` 已缩过）。
    pic: Option<String>,
    duration: String,
    vertical: bool,
    parts: Vec<Part>,
    season_title: String,
    season: Vec<Part>,
    season_current: i32,
    /// 合集标题行右边的「第几集/共几集」（#398，基线按所在小节数）；定位不到为空。
    season_position: String,
    /// 评论区要的（#382）：稿件 aid、UP 主 mid、时长（毫秒）、评论数。
    aid: i64,
    up_mid: i64,
    duration_ms: Option<i64>,
    reply_count: String,
    /// 稿件简介原文（「屏蔽复制简介评论」，基线 `response.desc?.trim()`）。
    intro: Option<String>,
    /// 稿件默认的 cid：分 P 到头跳到外层列表时按它定位（基线 `seasonCid`，#433）。
    cid: Option<i64>,
    /// 合集 id（「听音频」按合集列出，#654，基线 `ugcSeason?.id`）。
    season_id: Option<i64>,
    /// 原始详情：缓存面板（#649）按它列行、建任务。
    raw: Option<Arc<VideoDetail>>,
    /// 简介下方的标签行（#655，基线 `_buildTags`）：写什么、点了去哪在
    /// `bili_core::video_tag`。取失败为空（基线 `dataOrNull`）。
    tags: Vec<TagChip>,
}

#[derive(Debug, Clone, Default)]
struct Part {
    title: String,
    duration: String,
    /// 合集条目要打开的视频；分 P 为空。
    bvid: String,
    /// 分 P 的 cid，#370 接播放器时据此取流。
    cid: Option<i64>,
    /// 封面候选（缩过的地址，依次退）：分 P 首帧→稿件封面，合集该集封面→
    /// 首帧→合集封面（#769、#894，规则在 `bili_core::strip_cover`）。
    covers: Vec<String>,
    /// 分 P 缺首帧（#898）：先拿视频快照裁一格，取不到再用 `covers`。
    shot: bool,
}

/// 横条（分 P、合集、番剧的选季 / 分集 / 花絮）每张卡一样宽，宽度由界面随窗口宽报来
/// （`ChipStrip.step`，卡宽 + 间距），这里只是初值。
const STRIP_STEP: f32 = 176.;
/// 横条可见区左右各多摆多远：两张卡上下。
const STRIP_OVERSCAN: f32 = 360.;
/// 相关推荐每行的高度由界面按封面宽报来，这里只是初值；行间距 12 与
/// `RelatedList` 的 `spacing` 一致。
const RELATED_ROW: f32 = 88.;
const RELATED_GAP: f32 = 12.;
const RELATED_OVERSCAN: f32 = 300.;

/// 一条横条的数据与槽位（#938）。界面那一半见 detail_page.slint 的 `ChipStrip`。
pub(crate) fn strip_list(publish: impl Fn(SlotExtent) + 'static) -> Rc<SlotList<PartRow>> {
    Rc::new(SlotList::new(
        virtual_list::Config {
            sizing: virtual_list::Sizing::Fixed(STRIP_STEP),
            lanes: 1,
            spacing: 0.,
            cross_spacing: 0.,
            overscan: STRIP_OVERSCAN,
        },
        1,
        |_: &PartRow| 0,
        publish,
    ))
}

/// 分 P 与合集横条整批换了数据：横条滚回当前项。条数与当前项都没变时 `ChipStrip`
/// 自己认不出来（槽位模型还是那一个），由这里报。
fn bump_strips(s: &mut State) {
    s.strip_token = s.strip_token.wrapping_add(1);
    if let Some(app) = s.window.upgrade() {
        app.global::<DetailFeed>().set_strip_token(s.strip_token);
    }
}

/// 眼下摆出来的是第几张到第几张（含预留区）；一张都没摆时为 `None`。
fn shown_range(list: &SlotList<PartRow>) -> Option<(i64, i64)> {
    list.spots(0)
        .iter()
        .filter(|s| s.index >= 0)
        .map(|s| i64::from(s.index))
        .fold(None, |range, i| match range {
            None => Some((i, i)),
            Some((a, b)) => Some((a.min(i), b.max(i))),
        })
}

/// 按界面报来的可见区排横条。返回滚动修正量，以及要补封面的范围——没有新摆出来的
/// 就为 `None`。拖过头时可见区只剩一截，摆着的会变少，那也不用补。
///
/// 不能每次排完都发补封面的任务（#962）：winit 后端每跑完一个 `invoke_from_event_loop`
/// 任务就推进一次动画，惯性、回弹途中可见区随之又变、又排、又发任务，主线程空转到动画
/// 停下为止（iPhone 16 Pro Max 上实测一帧里排了 71 万次，卡 1.9 秒）。
///
/// 只比这一次排之前和之后，不另记「上次补过的范围」：整批换数据（[`Strip::set`]）时槽位
/// 当场就重排了，那时摆着的由 `show` 补；记下来的范围反而会把新数据误当成补过的。
fn arrange_strip(
    list: &SlotList<PartRow>,
    view: &SlotView,
    fresh: bool,
) -> (f32, Option<(i64, i64)>) {
    let before = shown_range(list);
    let distance = list.arrange(view, fresh);
    let after = shown_range(list);
    let grown = after.filter(|a| before.is_none_or(|b| a.0 < b.0 || a.1 > b.1));
    (distance, grown)
}

/// 一条横条（分 P、合集）的模型和封面状态（#894）：封面按可见区按需取，
/// 取过的行记一下，来回滑不重复发请求。
struct Strip {
    model: Rc<SlotList<PartRow>>,
    /// 每行的封面候选，与 `model` 同序。
    covers: Vec<Vec<String>>,
    /// 已经发过请求（或已贴上）的行。
    asked: Vec<bool>,
    /// 要先用视频快照补封面的行（#898）：`(bvid, cid)`；其余为 `None`。
    shots: Vec<Option<(String, i64)>>,
}

impl Strip {
    fn new(model: Rc<SlotList<PartRow>>) -> Self {
        Self {
            model,
            covers: Vec::new(),
            asked: Vec::new(),
            shots: Vec::new(),
        }
    }

    /// `bvid`：分 P 所属的稿件（取快照要用）。
    fn set(&mut self, parts: &[Part], bvid: &str) {
        self.model.set_vec(part_rows(parts));
        self.covers = parts.iter().map(|p| p.covers.clone()).collect();
        self.asked = vec![false; parts.len()];
        self.shots = parts
            .iter()
            .map(|p| {
                p.cid
                    .filter(|_| p.shot && !bvid.is_empty())
                    .map(|cid| (bvid.to_owned(), cid))
            })
            .collect();
    }
}

/// 哪一条横条（Slint 侧 `DetailFeed.strip-arrange` 的第一个参数）。
#[derive(Clone, Copy)]
enum StripKind {
    Parts,
    Season,
}

/// 一条视频的全部结果：详情必须有，相关推荐可以失败。
#[derive(Debug, Clone)]
struct Entry {
    bvid: String,
    detail: Loaded,
    related: Result<Vec<CardData>, LoadError>,
    /// 相关推荐续页的种子与已摆条目（#940）。续页回来时连同 `related` 一起更新，
    /// 退回这条视频时接着往下取。
    chain: RelatedChain,
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    /// 相关推荐（#938 起只摆可见区附近几行）。
    related: Rc<SlotList<VideoCard>>,
    /// 分 P 横条（#894 起带封面，封面取回后逐行补上，所以留着模型）。
    parts: Strip,
    /// 合集横条（#769 起带封面）。
    season: Strip,
    /// 分 P 与合集整批换数据的次数（`DetailFeed.strip-token`）。
    strip_token: i32,
    /// 快照裁出的分 P 封面（#898），按 cid 留着：退回看过的视频不必再取。
    /// 每张只有一格大小；条数超过 [`SHOT_CACHE`] 时整个清掉。
    shot_covers: HashMap<i64, crate::covers::Pixels>,
    /// 当前这一页的 BV 号。
    current: String,
    /// 每发一次请求加一；回来时对不上就丢掉（返回 / 再点别的视频时旧请求
    /// 可能还在飞）。
    generation: u64,
    /// 换视频时让页面滚回顶部。
    scroll_token: i32,
    cache: Vec<Entry>,
    /// 播放器正在播的 `(bvid, cid)`（#373）。同一条再摆一次（刷新、缓存命中）
    /// 时据此不重新开播。
    playing: Option<(String, i64)>,
    /// 从观看记录点进来时要续播的位置（#422），摆出那一条时用掉。
    resume: Option<(String, Resume)>,
    comment_jump: Option<bili_domain::reply_jump::ReplyJump>,
    /// UP 主那一行的「n粉丝    n视频」（#459），按 mid 记住，返回时不再取。
    up_stats: Vec<(i64, String)>,
    /// 关注按钮（#700）：当前 UP 主的 mid 与关系值（`space_rules` 的取值）。
    relation: Option<(i64, i64)>,
    /// 当前这条的相关推荐续页（#940）。续页请求在途时被拿走（`None`），回来再放回。
    chain: Option<RelatedChain>,
}

/// 续播：停在哪一 P、从哪里起播（#422）。
#[derive(Debug, Clone, Copy, Default)]
pub struct Resume {
    /// 记录里的 cid；没有时按 `page`。
    pub cid: Option<i64>,
    /// 记录里的分 P 序号，1 起。
    pub page: Option<i64>,
    /// 起播位置，毫秒（`HistoryItem::playback_progress_ms`）。
    pub start_ms: Option<i64>,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let ui = app.global::<DetailFeed>();
    let weak = app.as_weak();
    let related = Rc::new(SlotList::new(
        virtual_list::Config {
            sizing: virtual_list::Sizing::Fixed(RELATED_ROW),
            lanes: 1,
            spacing: RELATED_GAP,
            cross_spacing: 0.,
            overscan: RELATED_OVERSCAN,
        },
        1,
        |_: &VideoCard| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<DetailFeed>().set_related_extent(extent);
            }
        },
    ));
    ui.set_related(related.source());
    ui.set_related_slots(related.rows(0));
    ui.set_related_spots(related.spots(0));
    let weak = app.as_weak();
    let parts = Strip::new(strip_list(move |extent| {
        if let Some(app) = weak.upgrade() {
            app.global::<DetailFeed>().set_part_extent(extent);
        }
    }));
    ui.set_parts(parts.model.source());
    ui.set_part_slots(parts.model.rows(0));
    ui.set_part_spots(parts.model.spots(0));
    let weak = app.as_weak();
    let season = Strip::new(strip_list(move |extent| {
        if let Some(app) = weak.upgrade() {
            app.global::<DetailFeed>().set_season_extent(extent);
        }
    }));
    ui.set_season(season.model.source());
    ui.set_season_slots(season.model.rows(0));
    ui.set_season_spots(season.model.spots(0));
    // 槽位的可见区（#938）。不经 `with_state`：界面建槽位的途中就会调到，那时 STATE
    // 可能正借着，所以把两条横条直接捕获进来。排完按摆出来的那几张补封面（#894），
    // 补封面要借 STATE，挪到下一轮事件循环。
    let strips = [parts.model.clone(), season.model.clone()];
    ui.on_strip_arrange(move |season, view, fresh| {
        let list = &strips[usize::from(season)];
        let (distance, changed) = arrange_strip(list, &view, fresh);
        if let Some((first, last)) = changed {
            let kind = if season {
                StripKind::Season
            } else {
                StripKind::Parts
            };
            let _ = slint::invoke_from_event_loop(move || {
                with_state(|s| load_strip(s, kind, first, last));
            });
        }
        distance
    });
    let list = related.clone();
    ui.on_related_arrange(move |view, fresh| list.arrange(&view, fresh));
    ui.on_related_more(related_more);
    ui.on_retry(|| reload(false));
    ui.on_refresh(|| reload(true));
    ui.on_select_part(select_part);
    // 简介里的链接（#531）：空降助手先看是不是要「搬运视频同步」，不接手就照常打开。
    ui.on_desc_link(|url| {
        if !crate::sponsor::desc_link(&url) {
            // 基线 `PageUtils.handleWebview(matchStr)`。
            crate::link::handle_webview(&url, false);
        }
    });
    ui.on_up_clicked(|| {
        let up = with_state(|s| {
            s.cache
                .iter()
                .find(|e| e.bvid == s.current)
                .map(|e| (e.detail.up_mid, e.detail.aid))
        })
        .flatten();
        // 带上这条稿件，空间的投稿列表能定位到它（#462，基线 `from_view_aid`）。
        if let Some((mid, aid)) = up {
            crate::nav::open_space_from(mid, aid);
        }
    });
    ui.on_tag_clicked(tag_clicked);
    // 关注按钮（#700）：流程与空间页同一套（src/space_action.rs）。
    ui.on_follow(|| {
        if let Some((mid, status)) = with_state(|s| s.relation).flatten() {
            crate::space_action::follow_user(mid, status);
        }
    });
    // 调试出图：`KK_DETAIL_TAB=1` 进详情页直接停在评论标签（#382）。
    if std::env::var("KK_DETAIL_TAB").is_ok_and(|v| v == "1") {
        ui.set_tab(1);
    }
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        related,
        parts,
        season,
        strip_token: 0,
        shot_covers: HashMap::new(),
        current: String::new(),
        generation: 0,
        scroll_token: 0,
        cache: Vec::new(),
        playing: None,
        resume: None,
        comment_jump: None,
        up_stats: Vec::new(),
        relation: None,
        chain: None,
    }));
}

/// 同 [`open`]，但停在记录里的那一 P、从记录的进度起播（#422）。
pub fn open_at(bvid: &str, resume: Resume) {
    with_state(|s| {
        s.resume = Some((bvid.to_owned(), resume));
        // 同一条正在播也要按记录的位置重开。
        if s.playing.as_ref().is_some_and(|(b, _)| b == bvid) {
            s.playing = None;
        }
    });
    open(bvid);
}

/// 摆出一条视频：缓存里有就直接摆，没有就请求。
pub fn open(bvid: &str) {
    open_with_comment(bvid, None);
}

pub fn open_comment(bvid: &str, resume: Option<Resume>, jump: bili_domain::reply_jump::ReplyJump) {
    if let Some(resume) = resume {
        with_state(|s| {
            s.resume = Some((bvid.to_owned(), resume));
            if s.playing.as_ref().is_some_and(|(b, _)| b == bvid) {
                s.playing = None;
            }
        });
    }
    open_with_comment(bvid, Some(jump));
}

fn open_with_comment(bvid: &str, jump: Option<bili_domain::reply_jump::ReplyJump>) {
    crate::reply::cancel_jump();
    // 从离线播放回到网络视频（返回栈里的上一条）：先记进度、退出离线模式。
    crate::download::play::leave();
    // 从番剧页（#903）回到普通视频：番剧那边不再记在播。
    crate::pgc_detail::deactivate();
    let hit = with_state(|s| {
        s.generation += 1;
        s.comment_jump = jump;
        let changed = s.current != bvid;
        s.current = bvid.to_owned();
        s.scroll_token = s.scroll_token.wrapping_add(1);
        if let Some(app) = s.window.upgrade() {
            app.set_detail_scroll_token(s.scroll_token);
            app.global::<DetailFeed>().set_pgc(false);
            // 换了一条视频：标签回到默认（基线每条视频一个新页面，
            // `initialIndex: defaultShowComment ? 1 : 0`）。
            if changed || jump.is_some() {
                let settings = crate::store::current_settings();
                // 调试出图的 `KK_DETAIL_TAB=1` 照旧停在评论标签。
                let debug = std::env::var("KK_DETAIL_TAB").is_ok_and(|v| v == "1");
                let comment = (jump.is_some() || debug || settings.bool(KEY_DEFAULT_COMMENT))
                    && settings.bool(KEY_SHOW_REPLY);
                app.global::<DetailFeed>().set_tab(i32::from(comment));
            }
        }
        // 换了视频：旧的先停，别在新详情回来之前接着出声。
        let switching = s.playing.as_ref().is_some_and(|(b, _)| b != bvid);
        if switching {
            s.playing = None;
        }
        (switching, s.cache.iter().find(|e| e.bvid == bvid).cloned())
    });
    let Some((switching, hit)) = hit else { return };
    if switching {
        eprintln!("[detail] 换片，先停旧的");
        crate::player::stop();
    }
    crate::play_all::sync(bvid);
    match hit {
        Some(entry) => show(&entry),
        None => fetch_into_page(bvid, true),
    }
}

/// 重试 / 刷新当前这一条。刷新时旧内容留着直到新的回来。
fn reload(keep: bool) {
    if crate::pgc_detail::active() {
        crate::pgc_detail::reload(keep);
        return;
    }
    let Some(bvid) = with_state(|s| {
        s.generation += 1;
        s.cache.retain(|e| e.bvid != s.current);
        s.current.clone()
    }) else {
        return;
    };
    if !bvid.is_empty() {
        fetch_into_page(&bvid, !keep);
    }
}

fn fetch_into_page(bvid: &str, clear: bool) {
    let Some(job) = with_state(|s| {
        let app = s.window.upgrade()?;
        let ui = app.global::<DetailFeed>();
        if clear {
            ui.set_phase(FeedPhase::Loading);
            ui.set_related_phase(FeedPhase::Loading);
            s.related.set_vec(Vec::new());
            clear_more(s, &ui);
        }
        Some((s.generation, s.rt.clone(), s.session.clone()))
    })
    .flatten() else {
        return;
    };
    let (generation, rt, session) = job;
    let bvid = bvid.to_owned();
    rt.spawn(async move {
        // 失败时自动重试（#376）。失败多半是跨天换了 WBI key 或会话没
        // 取到，每次失败都让下一次重新取会话。详情不是列表，不判空。
        let (sess, id) = (&session, bvid.as_str());
        let result = crate::retry::auto_retry(
            "视频详情",
            true,
            |_: &Entry| false,
            || async move {
                let r = fetch(sess, id).await;
                if r.is_err() {
                    sess.invalidate();
                }
                r
            },
        )
        .await;
        let _ = slint::invoke_from_event_loop(move || finish(generation, bvid, result));
    });
}

fn clock() -> (i64, i64) {
    let now = chrono::Local::now();
    (now.timestamp(), i64::from(now.offset().local_minus_utc()))
}

async fn fetch(session: &Session, bvid: &str) -> Result<Entry, LoadError> {
    let anon = session.get().await;
    let mixin_key = anon
        .mixin_key
        .clone()
        .ok_or(LoadError::from("WBI 签名密钥获取失败"))?;
    let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
    // 详情归「记录观看」槽位、相关推荐归「推荐」，两个上下文（#408）。
    let ctx = session.context(&anon, api::VIDEO_VIEW);
    let related_ctx = session.context(&anon, api::RELATED);
    let clock = clock();
    // 相关推荐同基线也按本地屏蔽集合过滤（#431）。
    let filter = FeedFilter::compile(&crate::blacklist::feed_filter_settings())?;
    // 设置「视频页显示相关视频」关着时不取（基线 `showRelatedVideo`，#618）。
    let show_related = crate::store::current_settings().bool(KEY_SHOW_RELATED);
    let (detail, related) = tokio::join!(
        bili_api::client::fetch_video_detail(&transport, &ctx, bvid, &mixin_key, clock.0),
        async {
            if !show_related {
                return Ok(Vec::new());
            }
            // 相关推荐是列表，单独按列表的规则重试（#376）。
            crate::retry::auto_retry("相关推荐", true, Vec::is_empty, || {
                video_feed::fetch_related(&transport, &related_ctx, &filter, bvid)
            })
            .await
        },
    );
    let detail = detail?;
    // 标签行（#655，基线 `queryVideoTags`）：带上稿件的 cid；失败只是不画。
    let tags_ctx = session.context(&anon, api::VIDEO_TAGS);
    let tags = bili_api::user::fetch_video_tags(&transport, &tags_ctx, bvid, detail.cid)
        .await
        .map(|t| video_tag::chips(&t))
        .unwrap_or_else(|e| {
            eprintln!("[detail] 标签：{}", e.detail());
            Vec::new()
        });
    let mut detail = loaded(&detail, clock.1);
    detail.tags = tags;
    // 首批也过一遍续页的去重（#940）：去掉当前视频本身与重复条目，种子从这里起。
    let mut chain = RelatedChain::new(bvid);
    let related = related
        .map(|items| {
            chain
                .accept(items)
                .iter()
                .map(|i| hot_card(i, clock))
                .collect()
        })
        .map_err(LoadError::from);
    Ok(Entry {
        bvid: bvid.to_owned(),
        detail,
        related,
        chain,
    })
}

fn count(n: Option<i64>) -> String {
    n.map(display_format::count).unwrap_or_default()
}

fn duration(d: Option<i64>) -> String {
    d.filter(|d| *d > 0)
        .map(display_format::duration)
        .unwrap_or_default()
}

fn loaded(d: &VideoDetail, utc_offset: i64) -> Loaded {
    let stat = d.stat.as_ref();
    let bvid = d.bvid.clone().unwrap_or_default();
    let pic = d.pic.as_deref();
    let parts = d
        .pages
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(|p| Part {
            title: p.part.clone().unwrap_or_default(),
            duration: duration(p.duration),
            bvid: String::new(),
            cid: p.cid,
            covers: strip_cover::part_candidates(p.first_frame.as_deref(), pic),
            shot: strip_cover::part_needs_shot(p.first_frame.as_deref()),
        })
        .collect();
    let sections = d
        .ugc_season
        .as_ref()
        .and_then(|s| s.sections.as_deref())
        .unwrap_or_default();
    // 当前这条在合集里的位置（#398）：按稿件 cid 定位（基线 `seasonCid`；
    // Slint 还没有分 P 倒序，所以就是 `d.cid`）。
    let position = bili_domain::play_queue::season_position(
        &sections
            .iter()
            .map(|sec| {
                sec.episodes
                    .as_deref()
                    .unwrap_or_default()
                    .iter()
                    .map(|ep| ep.cid)
                    .collect()
            })
            .collect::<Vec<Vec<Option<i64>>>>(),
        d.cid,
    );
    let (season_title, season) = d.ugc_season.as_ref().map_or_else(Default::default, |s| {
        let rows: Vec<Part> = sections
            .iter()
            .flat_map(|sec| sec.episodes.as_deref().unwrap_or_default())
            .map(|ep| Part {
                title: ep.title.clone().unwrap_or_default(),
                duration: duration(
                    ep.arc
                        .as_ref()
                        .and_then(|a| a.duration)
                        .or_else(|| ep.page.as_ref().and_then(|p| p.duration)),
                ),
                bvid: ep.bvid.clone().unwrap_or_default(),
                cid: ep.cid,
                covers: strip_cover::episode_candidates(
                    ep.arc.as_ref().and_then(|a| a.pic.as_deref()),
                    ep.page.as_ref().and_then(|p| p.first_frame.as_deref()),
                    s.cover.as_deref(),
                ),
                shot: false,
            })
            .collect();
        (s.title.clone().unwrap_or_default(), rows)
    });
    // 高亮与横条滚动的目标；cid 缺失时退回按 bvid 找。
    let season_current = position
        .map(|p| p.flat)
        .or_else(|| season.iter().position(|p| p.bvid == bvid))
        .and_then(|i| i32::try_from(i).ok())
        .unwrap_or(-1);
    let season_position = position
        .map(|p| format!("{}/{}", p.index + 1, p.section_len))
        .unwrap_or_default();
    let owner = d.owner.as_ref();
    Loaded {
        title: d.title.clone().unwrap_or_default(),
        up_name: owner.and_then(|o| o.name.clone()).unwrap_or_default(),
        face_url: owner
            .and_then(|o| o.face.as_deref())
            .filter(|f| !f.is_empty())
            .map(|f| image_url::thumbnail(f, image_url::DEFAULT_QUALITY))
            .unwrap_or_default(),
        view: count(stat.and_then(|s| s.view)),
        danmaku: count(stat.and_then(|s| s.danmaku)),
        date: d
            .pubdate
            .map(|t| display_format::full_date(t, utc_offset))
            .unwrap_or_default(),
        avid: d.aid.map(|a| format!("av{a}")).unwrap_or_default(),
        bvid,
        desc: d.desc_v2.as_deref().filter(|v| !v.is_empty()).map_or_else(
            || d.desc.clone().unwrap_or_default(),
            display_format::video_desc,
        ),
        argue: d.argue_msg.clone().unwrap_or_default(),
        like: stat
            .map(|s| display_format::count(s.like))
            .unwrap_or_default(),
        coin: stat
            .map(|s| display_format::count(s.coin))
            .unwrap_or_default(),
        favorite: stat
            .map(|s| display_format::count(s.favorite))
            .unwrap_or_default(),
        favorite_count: stat.map_or(0, |s| s.favorite),
        share: count(stat.and_then(|s| s.share)),
        cover_url: d
            .pic
            .as_deref()
            .filter(|p| !p.is_empty())
            .map(|p| image_url::thumbnail(p, image_url::DEFAULT_QUALITY))
            .unwrap_or_default(),
        pic: d.pic.clone().filter(|p| !p.is_empty()),
        duration: duration(d.duration),
        vertical: d.dimension.is_some_and(|dim| dim.is_vertical()),
        parts,
        season_title,
        season,
        season_current,
        season_position,
        aid: d.aid.unwrap_or(0),
        up_mid: owner.and_then(|o| o.mid).unwrap_or(0),
        duration_ms: d.duration.filter(|d| *d > 0).map(|d| d * 1000),
        reply_count: count(stat.and_then(|s| s.reply)),
        intro: d.desc.as_deref().map(|t| t.trim().to_owned()),
        cid: d.cid,
        season_id: d.ugc_season.as_ref().and_then(|s| s.id),
        raw: Some(Arc::new(d.clone())),
        tags: Vec::new(),
    }
}

/// 点了简介下方的第 `index` 枚标签（#655，基线 `_buildTags` 的 `onTap`）：
/// BGM 进音乐详情、话题进话题页、其余按标签名搜索。
fn tag_clicked(index: i32) {
    if crate::pgc_detail::active() {
        crate::pgc_detail::tag_clicked(index);
        return;
    }
    let tap = with_state(|s| {
        let entry = s.cache.iter().find(|e| e.bvid == s.current)?;
        entry
            .detail
            .tags
            .get(usize::try_from(index).ok()?)?
            .tap
            .clone()
    })
    .flatten();
    match tap {
        Some(TagTap::Music(id)) => crate::music::open(&id),
        Some(TagTap::Topic(id)) => crate::topic::open(&id.to_string(), ""),
        Some(TagTap::Search(word)) => {
            if let Some(app) = with_state(|s| s.window.upgrade()).flatten() {
                app.global::<crate::SearchFeed>()
                    .set_result_keyword(word.clone().into());
                crate::nav::open_page(4);
                app.global::<crate::SearchResults>()
                    .invoke_open(word.into());
            }
        }
        None => {}
    }
}

fn finish(generation: u64, bvid: String, result: Result<Entry, LoadError>) {
    let ok = with_state(|s| {
        if generation != s.generation || bvid != s.current {
            return None;
        }
        match result {
            Ok(entry) => {
                s.cache.retain(|e| e.bvid != entry.bvid);
                s.cache.push(entry.clone());
                if s.cache.len() > CACHE {
                    s.cache.remove(0);
                }
                Some(Ok(entry))
            }
            Err(e) => Some(Err(e)),
        }
    })
    .flatten();
    match ok {
        Some(Ok(entry)) => show(&entry),
        Some(Err(e)) => with_state(|s| {
            if let Some(app) = s.window.upgrade() {
                let ui = app.global::<DetailFeed>();
                ui.set_phase(FeedPhase::Error);
                ui.set_error(e.into());
            }
        })
        .unwrap_or_default(),
        None => {}
    }
}

fn part_rows(parts: &[Part]) -> Vec<PartRow> {
    parts
        .iter()
        .map(|p| PartRow {
            title: p.title.clone().into(),
            duration: p.duration.clone().into(),
            bvid: p.bvid.clone().into(),
            cover: Image::default(),
            cover_url: p.covers.first().cloned().unwrap_or_default().into(),
            badge: SharedString::new(),
            badge_tone: 0,
        })
        .collect()
}

/// 贴一行横条封面。`key` 是该行的第一候选（`cover_url`）：行已换成别的
/// 视频（换视频、列表重摆）时对不上就丢，不串图。
fn set_part_cover(model: &SlotList<PartRow>, row: usize, key: &str, px: &crate::covers::Pixels) {
    if let Some(mut r) = model.row_data(row)
        && r.cover_url.as_str() == key
    {
        r.cover = Image::from_rgba8(px.clone());
        model.set_row_data(row, r);
    }
}

/// 选集面板（#969）取一张封面：候选依次试，先看缓存（命中时当场回调），
/// 取到后在 UI 线程上回调 `done`；全都取不到就不回调。
pub fn fetch_cover(urls: Vec<String>, done: impl FnOnce(crate::covers::Pixels) + Send + 'static) {
    let Some((covers, rt)) = with_state(|s| (s.covers.clone(), s.rt.clone())) else {
        return;
    };
    if let Some(px) = urls.iter().find_map(|u| covers.cached(u)) {
        done(px);
        return;
    }
    rt.spawn(async move {
        for url in &urls {
            if let Some(px) = covers.load(url).await {
                let _ = slint::invoke_from_event_loop(move || done(px));
                return;
            }
        }
    });
}

/// [`State::shot_covers`] 的条数上限。
const SHOT_CACHE: usize = 300;

/// 横条可见第 `first`～`last` 项时，把附近还没取的封面取上（#894）。
/// 每行按候选顺序取，前一张取不到（缺失、失败）就退到下一张；分 P 缺首帧
/// 的先拿视频快照裁一格（#898）。
fn load_strip(s: &mut State, kind: StripKind, first: i64, last: i64) {
    let strip = match kind {
        StripKind::Parts => &mut s.parts,
        StripKind::Season => &mut s.season,
    };
    let mut pending = Vec::new();
    for row in strip_cover::rows_to_load(strip.covers.len(), first, last) {
        if strip.asked[row] {
            continue;
        }
        strip.asked[row] = true;
        let urls = strip.covers[row].clone();
        let shot = strip.shots[row].clone();
        let Some(key) = urls.first().cloned() else {
            continue;
        };
        let hit = match &shot {
            Some((_, cid)) => s.shot_covers.get(cid).cloned(),
            None => urls.iter().find_map(|u| s.covers.cached(u)),
        };
        if let Some(px) = hit {
            set_part_cover(&strip.model, row, &key, &px);
            continue;
        }
        pending.push((row, key, urls, shot));
    }
    for (row, key, urls, shot) in pending {
        let covers = s.covers.clone();
        let session = s.session.clone();
        s.rt.spawn(async move {
            let paint = move |px: crate::covers::Pixels, cid: Option<i64>| {
                let key = key.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| {
                        if let Some(cid) = cid {
                            if s.shot_covers.len() >= SHOT_CACHE {
                                s.shot_covers.clear();
                            }
                            s.shot_covers.insert(cid, px.clone());
                        }
                        let strip = match kind {
                            StripKind::Parts => &s.parts,
                            StripKind::Season => &s.season,
                        };
                        set_part_cover(&strip.model, row, &key, &px);
                    });
                });
            };
            if let Some((bvid, cid)) = shot
                && let Some(px) = shot_cover(&session, &covers, &bvid, cid).await
            {
                paint(px, Some(cid));
                return;
            }
            for url in &urls {
                if let Some(px) = covers.load(url).await {
                    paint(px, None);
                    return;
                }
            }
        });
    }
}

/// 拿视频快照第一张雪碧图裁一格当分 P 封面（#898）；接口失败、没有快照、
/// 图取不到都返回 `None`，由调用方退回稿件封面。裁哪格见
/// `bili_core::strip_cover::shot_cover_tile`。
async fn shot_cover(
    session: &Session,
    covers: &Covers,
    bvid: &str,
    cid: i64,
) -> Option<crate::covers::Pixels> {
    let anon = session.get().await;
    let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
    let ctx = session.context(&anon, bili_api::video_page::path::VIDEO_SHOT);
    let shot = bili_api::video_page::fetch_video_shot(&transport, &ctx, bvid, cid)
        .await
        .ok()?;
    let sheet = shot.images.first()?.clone();
    let total = shot.index.len();
    covers
        .load_crop(&sheet, move |w, h| {
            strip_cover::shot_cover_tile(
                w,
                h,
                shot.img_x_len,
                shot.img_y_len,
                shot.img_x_size,
                shot.img_y_size,
                total,
            )
            .map(|r| (r.x, r.y, r.width, r.height))
        })
        .await
}

/// 把一条结果摆到页面上，并开始取它的图。
/// 简介按链接切成片段（#531）；链接的识别式与评论、基线 `urlRegExp` 同源。
fn desc_spans(desc: &str) -> ModelRc<crate::ReplyTextSpan> {
    let spans = bili_domain::reply_richtext::split_urls(desc)
        .into_iter()
        .map(|(text, link)| crate::reply_text::Span {
            text: text.to_owned(),
            link: if link { text.to_owned() } else { String::new() },
            ..crate::reply_text::Span::default()
        })
        .collect();
    crate::reply_text::model(spans)
}

fn show(entry: &Entry) {
    let jump = with_state(|s| (s.current == entry.bvid).then(|| s.comment_jump.take()))
        .flatten()
        .flatten();
    let raw = entry.detail.raw.as_deref();
    // 番剧 / 影视的一集（详情带 `redirect_url`）：原地换成番剧详情播放页（#904，
    // 基线 `viewPgcFromUri(redirectUrl, off: true)`）。#875 那时番剧页还没迁，
    // 是留在这里带着分集 id 按 PGC 取流兜底的。
    if let Some(url) = raw.and_then(|d| d.redirect_url.as_deref())
        && crate::nav::replace_video_with_pgc(url)
    {
        return;
    }
    // 是否充电专属（#888）用于试看提示。必须在下面开播之前登记。
    let upower_exclusive = raw.and_then(|d| d.is_upower_exclusive);
    crate::player::note_detail(&entry.bvid, upower_exclusive);
    let start = with_state(|s| {
        let app = s.window.upgrade()?;
        let ui = app.global::<DetailFeed>();
        let d = &entry.detail;
        ui.set_title(d.title.clone().into());
        ui.set_up_name(d.up_name.clone().into());
        ui.set_view(d.view.clone().into());
        ui.set_danmaku(d.danmaku.clone().into());
        ui.set_date(d.date.clone().into());
        ui.set_bvid(d.bvid.clone().into());
        ui.set_avid(d.avid.clone().into());
        ui.set_desc(d.desc.clone().into());
        ui.set_desc_spans(desc_spans(&d.desc));
        ui.set_tags(ModelRc::new(VecModel::from(
            d.tags
                .iter()
                .map(|t| SharedString::from(t.label.as_str()))
                .collect::<Vec<_>>(),
        )));
        // 设置「显示视频警告/争议信息」与「视频页显示相关视频」（#618）。
        let settings = crate::store::current_settings();
        ui.set_argue(if settings.bool(KEY_SHOW_ARGUE) {
            d.argue.clone().into()
        } else {
            SharedString::new()
        });
        ui.set_show_related(settings.bool(KEY_SHOW_RELATED));
        // 「显示视频评论」关着：只有简介一个标签（基线 `showReply`）。
        let show_reply = settings.bool(KEY_SHOW_REPLY);
        ui.set_show_reply(show_reply);
        if !show_reply {
            ui.set_tab(0);
        }
        ui.set_like(d.like.clone().into());
        ui.set_coin(d.coin.clone().into());
        ui.set_favorite(d.favorite.clone().into());
        ui.set_share(d.share.clone().into());
        ui.set_duration(d.duration.clone().into());
        ui.set_vertical(d.vertical);
        s.parts.set(&d.parts, &entry.bvid);
        // 从观看记录点进来：停在记录的那一 P（基线 `onPushHistory`）。
        let resume = match s.resume.take() {
            Some((bvid, r)) if bvid == entry.bvid => Some(r),
            other => {
                s.resume = other;
                None
            }
        };
        let part = resume.map_or(0, |r| {
            let cids: Vec<Option<i64>> = d.parts.iter().map(|p| p.cid).collect();
            bili_domain::mine::resume_part(&cids, r.cid, r.page)
        });
        ui.set_current_part(i32::try_from(part).unwrap_or(0));
        ui.set_season_title(d.season_title.clone().into());
        s.season.set(&d.season, "");
        ui.set_season_current(d.season_current);
        bump_strips(s);
        ui.set_season_position(d.season_position.clone().into());
        ui.set_cover(Image::default());
        ui.set_up_face(Image::default());
        ui.set_phase(FeedPhase::Ready);
        clear_more(s, &ui);
        match &entry.related {
            Ok(cards) => {
                s.related
                    .set_vec(cards.iter().cloned().map(to_card).collect::<Vec<_>>());
                ui.set_related_phase(FeedPhase::Ready);
                s.chain = Some(entry.chain.clone());
                if !entry.chain.has_more() {
                    ui.set_related_footer(FooterPhase::End);
                }
            }
            Err(_) => {
                s.related.set_vec(Vec::new());
                ui.set_related_phase(FeedPhase::Error);
            }
        }
        load_images(s, &d.cover_url, &d.face_url);
        // 横条先取当前项附近的与眼下摆着的那几张；之后滑动时由 `strip-arrange` 补。
        let at = i64::try_from(part).unwrap_or(0);
        load_strip(s, StripKind::Parts, at, at);
        let season = i64::from(d.season_current.max(0));
        load_strip(s, StripKind::Season, season, season);
        for kind in [StripKind::Parts, StripKind::Season] {
            let shown = match kind {
                StripKind::Parts => shown_range(&s.parts.model),
                StripKind::Season => shown_range(&s.season.model),
            };
            if let Some((first, last)) = shown {
                load_strip(s, kind, first, last);
            }
        }
        // 进详情页即播第一 P（基线同）；从观看记录来的播记录那一 P。cid 缺失时
        // 交给播放器自己取详情。
        let target = (
            entry.bvid.clone(),
            d.parts.get(part).and_then(|p| p.cid).unwrap_or(0),
        );
        if s.playing.as_ref() != Some(&target) {
            s.playing = Some(target.clone());
            let start_ms = resume.and_then(|r| {
                bili_domain::play_resume::explicit_start(r.cid, target.1, r.start_ms)
            });
            Some((target, start_ms, resume.is_none()))
        } else {
            None
        }
    })
    .flatten();
    let d = &entry.detail;
    load_up_stat(d.up_mid);
    load_relation(d.up_mid);
    // 收藏按钮的高亮与计数（#427）：同一条再摆一次时保留本页的增减。
    crate::fav_panel::bind(d.aid, d.favorite_count);
    // 点赞 / 投币 / 三连（#757）：同上，同一条保留本页点过的状态。
    crate::video_actions::bind(&entry.bvid, d.aid, d.raw.as_deref());
    // 换了稿件就关缓存面板（#649）。
    crate::download::panel::bind(d.aid);
    let reply_tab = with_state(|s| {
        s.window
            .upgrade()
            .is_some_and(|app| app.global::<DetailFeed>().get_tab() == 1)
    })
    .unwrap_or(false);
    // 「显示视频评论」关着就不摆评论区（基线不建评论控制器）。
    if crate::store::current_settings().bool(KEY_SHOW_REPLY) {
        let target = crate::reply::Target {
            oid: d.aid,
            kind: crate::reply::KIND_VIDEO,
        };
        if let Some(jump) = jump {
            crate::reply::open_jump(
                target,
                d.up_mid,
                d.duration_ms,
                d.intro.clone(),
                &d.reply_count,
                jump,
            );
        } else {
            crate::reply::open(
                target,
                d.up_mid,
                d.duration_ms,
                d.intro.clone(),
                &d.reply_count,
                reply_tab,
            );
        }
    } else if jump.is_some() {
        with_state(|s| {
            if let Some(app) = s.window.upgrade() {
                crate::toast::show(&app, "已关闭视频评论显示", false);
            }
        });
    }
    if let Some(((bvid, cid), start_ms, suggest_part)) = start {
        eprintln!("[detail] 开播 {bvid} cid={cid} 起播 {start_ms:?}ms");
        crate::player::play_at(&bvid, cid, start_ms, suggest_part);
    }
    crate::episodes::schedule();
}

/// UP 主那一行的第二行（基线 `queryUserStat` → `RustSpace.memberCard`，
/// 「n粉丝    n视频」）。取过的直接摆；取失败就空着（基线同，不提示）。
fn load_up_stat(mid: i64) {
    let job = with_state(|s| {
        let app = s.window.upgrade()?;
        let ui = app.global::<DetailFeed>();
        let hit = s
            .up_stats
            .iter()
            .find(|(m, _)| *m == mid)
            .map(|(_, t)| t.clone());
        ui.set_up_stat(hit.clone().unwrap_or_default().into());
        (hit.is_none() && mid > 0).then(|| (s.generation, s.rt.clone(), s.session.clone()))
    })
    .flatten();
    let Some((generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
        let anon = session.get().await;
        let ctx = session.context(&anon, api::MEMBER_CARD_INFO);
        let Ok(card) = bili_api::space::fetch_member_card(&transport, &ctx, mid).await else {
            return;
        };
        let text = format!(
            "{}粉丝    {}视频",
            card.follower.map(display_format::count).unwrap_or_default(),
            card.archive_count
                .map(display_format::count)
                .unwrap_or_default()
        );
        let _ = slint::invoke_from_event_loop(move || {
            with_state(|s| {
                s.up_stats.retain(|(m, _)| *m != mid);
                s.up_stats.push((mid, text.clone()));
                if s.up_stats.len() > CACHE {
                    s.up_stats.remove(0);
                }
                if s.generation == generation
                    && let Some(app) = s.window.upgrade()
                {
                    app.global::<DetailFeed>().set_up_stat(text.into());
                }
            });
        });
    });
}

/// 关注按钮（#700，基线 `UgcIntroController.queryFollowStatus`）：登录了、
/// 不是自己的稿件才显示，并查一次关系；未登录照样显示「关注」，点了提示
/// 未登录（基线同）。
fn load_relation(mid: i64) {
    let job = with_state(|s| {
        let app = s.window.upgrade()?;
        let ui = app.global::<DetailFeed>();
        let me = s.session.main_account().and_then(|a| a.mid());
        let status = s.relation.filter(|(m, _)| *m == mid).map_or(0, |(_, r)| r);
        s.relation = Some((mid, status));
        let shown = mid > 0 && me != Some(mid);
        ui.set_follow_shown(shown);
        publish_relation(&ui, status);
        (shown && me.is_some()).then(|| (s.rt.clone(), s.session.clone()))
    })
    .flatten();
    let Some((rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
        let anon = session.get().await;
        let ctx = session.context(&anon, api::RELATION);
        // 失败就按未关注摆着（基线同，不提示）。
        let Ok(r) = bili_api::relation::fetch_relation(&transport, &ctx, mid).await else {
            return;
        };
        let status = space_rules::relation_status(&r);
        let _ = slint::invoke_from_event_loop(move || relation_changed(mid, status));
    });
}

fn publish_relation(ui: &DetailFeed<'_>, status: i64) {
    let text = match crate::space::follow_button(false, status).0 {
        "" => "已关注",
        t => t,
    };
    ui.set_follow_text(text.into());
    ui.set_follow_active(!space_rules::space_relation_is_follow(status));
}

/// 关系变了（关注、取关、特别关注、拉黑，src/space_action.rs 调）：还在看
/// 这位 UP 主的稿件就改按钮。
pub fn relation_changed(mid: i64, status: i64) {
    with_state(|s| {
        if s.relation.is_some_and(|(m, _)| m == mid) {
            s.relation = Some((mid, status));
            if let Some(app) = s.window.upgrade() {
                publish_relation(&app.global::<DetailFeed>(), status);
            }
        }
    });
}

/// 这条视频的 aid 与标题（投屏 #391 用；基线投的标题是稿件标题，不是分 P
/// 名）。详情还没回来时为 `None`。
pub fn video_info(bvid: &str) -> Option<(i64, String)> {
    with_state(|s| {
        s.cache
            .iter()
            .find(|e| e.bvid == bvid)
            .map(|e| (e.detail.aid, e.detail.title.clone()))
    })
    .flatten()
}

/// 分享要的（#389）：当前视频的 BV 号、当前分 P 的下标、标题、UP 主名。
/// 详情还没摆出来时为 `None`。
pub struct ShareTarget {
    pub bvid: String,
    pub part_index: Option<usize>,
    pub title: String,
    pub up_name: String,
    /// 分享至消息的卡片要的（#560）。
    pub up_mid: i64,
    /// 分享至动态要的（#499）。
    pub aid: i64,
    pub pic: Option<String>,
    /// 发布时间（Unix 秒），「保存评论」卡片的来源条用（#659）。
    pub pubdate: Option<i64>,
}

pub fn share_target() -> Option<ShareTarget> {
    with_state(|s| {
        let app = s.window.upgrade()?;
        let ui = app.global::<DetailFeed>();
        if ui.get_phase() != FeedPhase::Ready {
            return None;
        }
        let entry = s.cache.iter().find(|e| e.bvid == s.current)?;
        let part_index = usize::try_from(ui.get_current_part())
            .ok()
            .filter(|i| *i < entry.detail.parts.len());
        Some(ShareTarget {
            bvid: entry.bvid.clone(),
            part_index,
            title: entry.detail.title.clone(),
            up_name: entry.detail.up_name.clone(),
            up_mid: entry.detail.up_mid,
            aid: entry.detail.aid,
            pic: entry.detail.pic.clone(),
            pubdate: entry.detail.raw.as_ref().and_then(|r| r.pubdate),
        })
    })
    .flatten()
}

/// 离线播放（#652）占用详情页：作废在途的详情请求、不再记网络视频在播，
/// 页面直接就绪，只有「离线视频」一个标签（基线 `isFileSource` 时
/// `showReply` / `showRelatedVideo` 为假）。
pub fn enter_offline() {
    crate::reply::cancel_jump();
    crate::pgc_detail::deactivate();
    let was_playing = with_state(|s| {
        s.generation += 1;
        s.current.clear();
        s.comment_jump = None;
        s.resume = None;
        s.scroll_token = s.scroll_token.wrapping_add(1);
        s.related.set_vec(Vec::new());
        s.parts.set(&[], "");
        s.season.set(&[], "");
        bump_strips(s);
        if let Some(app) = s.window.upgrade() {
            app.set_detail_scroll_token(s.scroll_token);
            let ui = app.global::<DetailFeed>();
            clear_more(s, &ui);
            ui.set_offline(true);
            ui.set_pgc(false);
            ui.set_tab(0);
            ui.set_show_reply(false);
            ui.set_show_related(false);
            ui.set_argue(SharedString::new());
            ui.set_season_current(-1);
            ui.set_phase(FeedPhase::Ready);
            ui.set_related_phase(FeedPhase::Ready);
        }
        s.playing.take().is_some()
    })
    .unwrap_or(false);
    if was_playing {
        crate::player::stop();
    }
    crate::play_all::clear();
    crate::download::panel::bind(0);
}

/// 番剧详情播放页（#903）占用详情页：作废在途的详情请求、不再记普通视频
/// 在播，页面换成 PGC 模式（信息卡、分集横条由 [`crate::pgc_detail`] 摆）。
/// 标签与滚动位置由调用方按是否换了季决定。
pub fn enter_pgc() {
    crate::reply::cancel_jump();
    crate::download::play::leave();
    let was_playing = with_state(|s| {
        s.generation += 1;
        s.current.clear();
        s.comment_jump = None;
        s.resume = None;
        s.relation = None;
        s.related.set_vec(Vec::new());
        s.parts.set(&[], "");
        s.season.set(&[], "");
        bump_strips(s);
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<DetailFeed>();
            clear_more(s, &ui);
            ui.set_offline(false);
            ui.set_pgc(true);
            ui.set_show_related(false);
            ui.set_related_phase(FeedPhase::Ready);
            ui.set_argue(SharedString::new());
            ui.set_current_part(0);
            ui.set_season_title(SharedString::new());
            ui.set_season_current(-1);
            ui.set_season_position(SharedString::new());
            ui.set_follow_shown(false);
            ui.set_up_name(SharedString::new());
            ui.set_up_stat(SharedString::new());
            ui.set_up_face(Image::default());
            ui.set_bvid(SharedString::new());
            ui.set_avid(SharedString::new());
        }
        s.playing.take().is_some()
    })
    .unwrap_or(false);
    if was_playing {
        crate::player::stop();
    }
    crate::download::panel::bind(0);
}

/// 滚回顶部（换季、从别处进番剧页）。
pub fn scroll_to_top() {
    with_state(|s| {
        s.scroll_token = s.scroll_token.wrapping_add(1);
        if let Some(app) = s.window.upgrade() {
            app.set_detail_scroll_token(s.scroll_token);
        }
    });
}

/// 进一个新的详情（普通视频换了一条、番剧换了一季）时标签回到默认：基线每条
/// 视频一个新页面，`initialIndex: defaultShowComment ? 1 : 0`。
pub fn reset_tab() {
    with_state(|s| {
        if let Some(app) = s.window.upgrade() {
            let settings = crate::store::current_settings();
            let debug = std::env::var("KK_DETAIL_TAB").is_ok_and(|v| v == "1");
            let comment =
                (debug || settings.bool(KEY_DEFAULT_COMMENT)) && settings.bool(KEY_SHOW_REPLY);
            app.global::<DetailFeed>().set_tab(i32::from(comment));
        }
    });
}

/// 离开详情页（返回到别的页、打开二级页）：停播（#373）。
pub fn leave() {
    crate::reply::cancel_jump();
    with_state(|s| {
        if s.comment_jump.take().is_some() {
            s.generation += 1;
        }
    });
    // 番剧详情播放页（#903）。
    crate::pgc_detail::leave();
    // 离线播放（#652）：记进度、停播。
    crate::download::play::leave();
    let was_playing = with_state(|s| s.playing.take().is_some()).unwrap_or(false);
    if was_playing {
        eprintln!("[detail] 离开详情页，停播");
        crate::player::stop();
    }
    // 左侧竖滑调过的窗口亮度还给系统（#952）。
    crate::player::reset_brightness();
}

/// 播放区封面、UP 主头像、相关推荐的封面。贴图前核对当前页还是不是这一条
/// （封面）或那一行还是不是这张图（`set_cover`）。
fn load_images(s: &State, cover: &str, face: &str) {
    for (url, is_face) in [(cover, false), (face, true)] {
        if url.is_empty() {
            continue;
        }
        let generation = s.generation;
        let paint = move |s: &State, px: crate::covers::Pixels| {
            if s.generation != generation {
                return;
            }
            if let Some(app) = s.window.upgrade() {
                let ui = app.global::<DetailFeed>();
                if is_face {
                    ui.set_up_face(Image::from_rgba8(px));
                } else {
                    ui.set_cover(Image::from_rgba8(px));
                }
            }
        };
        // 缓存命中时直接用手上的 `s` 贴：调用方（`show`）正借着 STATE，这里
        // 再走 `with_state` 会重复借用而 panic（#373 实测：退回看过的视频必崩）。
        if let Some(px) = s.covers.cached(url) {
            paint(s, px);
            continue;
        }
        let apply = move |px| {
            with_state(|s| paint(s, px));
        };
        let covers = s.covers.clone();
        let url = url.to_owned();
        s.rt.spawn(async move {
            if let Some(px) = covers.load(&url).await {
                let _ = slint::invoke_from_event_loop(move || apply(px));
            }
        });
    }
    load_related_covers(s, 0);
}

/// 相关推荐从第 `from` 行起的封面（续页只补新接上的那些，#940）。
fn load_related_covers(s: &State, from: usize) {
    for row in from..s.related.row_count() {
        let Some(card) = s.related.row_data(row) else {
            continue;
        };
        let url = card.cover_url.to_string();
        if url.is_empty() {
            continue;
        }
        if let Some(px) = s.covers.cached(&url) {
            set_related_cover(&s.related, row, &url, &px);
            continue;
        }
        let covers = s.covers.clone();
        s.rt.spawn(async move {
            if let Some(px) = covers.load(&url).await {
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| set_related_cover(&s.related, row, &url, &px));
                });
            }
        });
    }
}

/// 换了一条视频（或离线 / 番剧占用详情页）：续页状态清掉，页脚回到空闲。
/// 在途的续页请求靠 `generation` 作废。
fn clear_more(s: &mut State, ui: &DetailFeed<'_>) {
    s.chain = None;
    ui.set_related_footer(FooterPhase::Idle);
    ui.set_related_footer_error(SharedString::new());
}

/// 相关推荐的下一批（#940）：界面滑到底附近或点页脚重试时调。取哪个种子、
/// 哪些算新的在 `bili_api::video_feed::fetch_related_more`。
fn related_more() {
    let Some(job) = with_state(|s| {
        let app = s.window.upgrade()?;
        let ui = app.global::<DetailFeed>();
        if matches!(
            ui.get_related_footer(),
            FooterPhase::Loading | FooterPhase::End
        ) {
            return None;
        }
        // 在途时 `chain` 已被拿走；没有时（详情没回来、相关推荐失败）也不取。
        let chain = s.chain.take()?;
        if !chain.has_more() {
            s.chain = Some(chain);
            ui.set_related_footer(FooterPhase::End);
            return None;
        }
        ui.set_related_footer(FooterPhase::Loading);
        Some((
            s.generation,
            s.current.clone(),
            chain,
            s.rt.clone(),
            s.session.clone(),
        ))
    })
    .flatten() else {
        return;
    };
    let (generation, bvid, mut chain, rt, session) = job;
    rt.spawn(async move {
        let anon = session.get().await;
        let ctx = session.context(&anon, api::RELATED);
        let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
        let result = match FeedFilter::compile(&crate::blacklist::feed_filter_settings()) {
            Ok(filter) => video_feed::fetch_related_more(&transport, &ctx, &filter, &mut chain)
                .await
                .map_err(LoadError::from),
            Err(e) => Err(LoadError::from(e)),
        };
        let clock = clock();
        let result =
            result.map(|items| items.iter().map(|i| hot_card(i, clock)).collect::<Vec<_>>());
        let _ = slint::invoke_from_event_loop(move || {
            more_loaded(generation, &bvid, chain, result);
        });
    });
}

fn more_loaded(
    generation: u64,
    bvid: &str,
    chain: RelatedChain,
    result: Result<Vec<CardData>, LoadError>,
) {
    let again = with_state(|s| {
        if s.generation != generation || s.current != bvid {
            return false;
        }
        let Some(app) = s.window.upgrade() else {
            return false;
        };
        let ui = app.global::<DetailFeed>();
        let has_more = chain.has_more();
        let again = match result {
            Ok(cards) => {
                // 缓存里的这一条跟着长：退回来时列表与续页位置都接得上。
                if let Some(Entry {
                    related: Ok(cached),
                    chain: cached_chain,
                    ..
                }) = s.cache.iter_mut().find(|e| e.bvid == bvid)
                {
                    cached.extend(cards.iter().cloned());
                    *cached_chain = chain.clone();
                }
                let from = s.related.row_count();
                let empty = cards.is_empty();
                s.related.extend(cards.into_iter().map(to_card));
                load_related_covers(s, from);
                ui.set_related_footer(if has_more {
                    FooterPhase::Idle
                } else {
                    FooterPhase::End
                });
                // 这一轮的几个种子全是旧条目：列表没变长，界面不会再触发，接着取。
                empty && has_more
            }
            Err(e) => {
                ui.set_related_footer_error(e.into());
                ui.set_related_footer(FooterPhase::Error);
                false
            }
        };
        s.chain = Some(chain);
        again
    })
    .unwrap_or(false);
    if again {
        related_more();
    }
}

/// 给相关推荐的一行贴封面。贴法（地址核对、取主色）沿用首页卡片的 [`set_cover`]，
/// 那边认 `VecModel`，这里借一个只有这一行的模型转一手，免得把规则抄一份。
fn set_related_cover(
    list: &SlotList<VideoCard>,
    row: usize,
    url: &str,
    px: &crate::covers::Pixels,
) {
    let Some(card) = list.row_data(row).filter(|c| c.cover_url.as_str() == url) else {
        return;
    };
    let one = VecModel::from(vec![card]);
    set_cover(&one, 0, url, px);
    if let Some(card) = one.row_data(0) {
        list.set_row_data(row, card);
    }
}

/// 当前详情页的 BV 号（播放全部 #433 据此标出当前项）。
pub fn current_bvid() -> String {
    with_state(|s| s.current.clone()).unwrap_or_default()
}

/// 当前视频所在合集的 id（「听音频」，#654）；没有合集或详情还没回来时为
/// `None`。
pub fn season_id() -> Option<i64> {
    with_state(|s| {
        let entry = s.cache.iter().find(|e| e.bvid == s.current)?;
        entry.detail.season_id
    })
    .flatten()
}

/// 换集要的：当前视频的分 P、合集与正在播的 cid（#433）。详情还没回来时为
/// `None`。
pub struct EpisodeContext {
    pub bvid: String,
    pub parts: Vec<Option<i64>>,
    /// 合集条目的 `(cid, bvid)`；没有合集时为 `None`。
    pub season: Option<Vec<(Option<i64>, String)>>,
    /// 选集面板（#400）要的：分 P 与合集各条的 `(标题, 时长)`、当前下标、合集名。
    pub part_rows: Vec<(String, String)>,
    /// 分 P、合集各条的封面候选（#969，选集面板也带封面；与 `*_rows` 同序）。
    pub part_covers: Vec<Vec<String>>,
    pub season_covers: Vec<Vec<String>>,
    pub current_part: usize,
    pub season_rows: Vec<(String, String)>,
    pub season_current: Option<usize>,
    pub season_title: String,
    pub current_cid: i64,
    pub season_cid: Option<i64>,
    /// 相关推荐第一条（自动连播用）。
    pub first_related: Option<String>,
}

pub fn episode_context() -> Option<EpisodeContext> {
    if crate::pgc_detail::active() {
        return crate::pgc_detail::episode_context();
    }
    with_state(|s| {
        let app = s.window.upgrade()?;
        let ui = app.global::<DetailFeed>();
        let entry = s.cache.iter().find(|e| e.bvid == s.current)?;
        let d = &entry.detail;
        let part = usize::try_from(ui.get_current_part()).unwrap_or(0);
        let current_cid = s
            .playing
            .as_ref()
            .filter(|(b, c)| *b == entry.bvid && *c > 0)
            .map(|(_, c)| *c)
            .or_else(|| d.parts.get(part).and_then(|p| p.cid))
            .or(d.cid)
            .unwrap_or(0);
        Some(EpisodeContext {
            bvid: entry.bvid.clone(),
            parts: d.parts.iter().map(|p| p.cid).collect(),
            season: (!d.season.is_empty())
                .then(|| d.season.iter().map(|p| (p.cid, p.bvid.clone())).collect()),
            part_rows: d
                .parts
                .iter()
                .map(|p| (p.title.clone(), p.duration.clone()))
                .collect(),
            part_covers: d.parts.iter().map(|p| p.covers.clone()).collect(),
            season_covers: d.season.iter().map(|p| p.covers.clone()).collect(),
            current_part: part,
            season_rows: d
                .season
                .iter()
                .map(|p| (p.title.clone(), p.duration.clone()))
                .collect(),
            season_current: usize::try_from(d.season_current).ok(),
            season_title: d.season_title.clone(),
            current_cid,
            season_cid: d.cid,
            first_related: s
                .related
                .row_data(0)
                .map(|c| c.bvid.to_string())
                .filter(|b| !b.is_empty()),
        })
    })
    .flatten()
}

/// 缓存面板（#649）要的：当前视频的原始详情、要定位的 cid（有合集时是
/// 稿件的 cid，基线 `seasonCid`；否则是正在播的分 P）、正在播的 cid。
/// 详情还没回来时为 `None`。
pub fn download_target() -> Option<(Arc<VideoDetail>, Option<i64>, i64)> {
    let ctx = episode_context()?;
    with_state(|s| {
        let entry = s.cache.iter().find(|e| e.bvid == s.current)?;
        let raw = entry.detail.raw.clone()?;
        let target = if raw.ugc_season.is_some() {
            raw.cid.or(Some(ctx.current_cid))
        } else {
            Some(ctx.current_cid)
        };
        Some((raw, target, ctx.current_cid))
    })
    .flatten()
}

/// 原版只提示上次观看的分 P，不替用户切换当前分 P。
pub fn suggest_part(
    progress: &bili_domain::play_resume::Progress,
    bvid: &str,
    cid: i64,
    last: Option<i64>,
) {
    with_state(|s| {
        let entry = s
            .cache
            .iter()
            .find(|e| e.bvid == bvid && s.current == bvid)?;
        let parts: Vec<_> = entry.detail.parts.iter().map(|p| p.cid).collect();
        let index = progress.suggested_part(bvid, cid, last, &parts)?;
        let app = s.window.upgrade()?;
        crate::toast::show(
            &app,
            &format!("上次看到第 {} P，可在选集中继续播放", index + 1),
            true,
        );
        Some(())
    });
}

/// 从头重播当前这一条（单个循环、列表循环但没有列表，#433）。
pub fn replay() {
    if crate::pgc_detail::active() {
        crate::pgc_detail::replay();
        return;
    }
    if crate::download::play::active() {
        crate::download::play::replay();
        return;
    }
    let target = with_state(|s| s.playing.clone()).flatten();
    if let Some((bvid, cid)) = target {
        crate::player::play_at(&bvid, cid, Some(0), false);
    }
}

/// 换到第 `i` 个分 P（选集条、播完接着播 #433）。
pub fn select_part(i: i32) {
    if crate::pgc_detail::active() {
        crate::pgc_detail::select(i);
        return;
    }
    with_state(|s| {
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let ui = app.global::<DetailFeed>();
        let Some(entry) = s.cache.iter().find(|e| e.bvid == s.current) else {
            return;
        };
        let Some(part) = usize::try_from(i)
            .ok()
            .and_then(|i| entry.detail.parts.get(i))
        else {
            return;
        };
        ui.set_current_part(i);
        // 切分 P = 用这一 P 的 cid 重新取流（基线同）。
        let target = (s.current.clone(), part.cid.unwrap_or(0));
        if s.playing.as_ref() != Some(&target) {
            eprintln!("[detail] 切分 P {} cid={}", target.0, target.1);
            crate::play_all::report_current(&target.0);
            s.playing = Some(target.clone());
            crate::player::play(&target.0, target.1);
        }
    });
    crate::episodes::schedule();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 一屏 390、从 `offset` 开始看。
    fn view(offset: f32) -> SlotView {
        SlotView {
            offset,
            extent: 390.,
            cross: 130.,
            fixed_size: STRIP_STEP,
            ..Default::default()
        }
    }

    #[test]
    fn strip_reports_only_newly_shown() {
        let list = strip_list(|_| {});
        list.set_vec(vec![PartRow::default(); 100]);
        // 依次报这些可见区，数出要补几次。
        let loads = |offsets: &[f32]| {
            offsets
                .iter()
                .filter(|o| arrange_strip(&list, &view(**o), false).1.is_some())
                .count()
        };
        // 第一次报可见区才摆得出来。
        let (_, first) = arrange_strip(&list, &view(0.), true);
        assert!(first.is_some_and(|r| r.0 == 0));
        // 拖过开头：摆着的只会变少，不补。
        assert_eq!(loads(&[-10., -60., -90., -120.]), 0);
        // 弹回来：远端收掉的那张重新摆上，只补一次，不是每帧一次。
        assert_eq!(loads(&[-90., -60., -30., -20., -10., 0.]), 1);
        // 真滑到别处要补。
        let (_, moved) = arrange_strip(&list, &view(50. * STRIP_STEP), false);
        assert!(moved.is_some_and(|r| (r.0..=r.1).contains(&50)));
        // 拖过末尾同理。
        let end = 100. * STRIP_STEP - 390.;
        assert_eq!(loads(&[end]), 1);
        assert_eq!(loads(&[end + 40., end + 80., end + 120.]), 0);
        assert_eq!(loads(&[end + 80., end + 40., end + 20., end]), 1);
    }
}
