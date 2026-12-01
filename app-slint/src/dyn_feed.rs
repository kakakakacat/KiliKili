//! 动态页①（#490，EPIC #353 模块 7）：页面骨架、类型标签与关注动态流的基础卡片。
//!
//! 对应 Flutter `DynamicsPage` / `DynamicsTabPage` 与 `DynamicPanel` 那一族卡片。
//! 规则都在 Rust 业务 crate 里，这里只管什么时候取、怎么摆：
//!
//! - 取数与过滤：`bili_api::dyn_feed::fetch_feed_all`（整页被滤光时自动续取），
//!   过滤设置随模块 10，先用基线默认（屏蔽词空、不屏蔽带货）；
//! - 卡片模型：`bili_domain::dyn_card`；正文分段：`bili_domain::dyn_rich`；
//! - 点开去哪：`dyn_card::open_target`；时间与计数：`bili_core::display_format`。
//!
//! - **标签**：全部 / 投稿 / 番剧 / 专栏，默认「全部」（基线 `defaultDynamicType`）；
//!   UP 标签随横条（#492）。各标签第一次露面才取，之后常驻。
//! - **翻页**：`offset` 续取，空页或 `has_more == false` 即到底；首屏失败或为空
//!   先自动重试（#376）。
//! - **未读数**：入口按钮上的数字（`fetch_dyn_red`，基线 `dynCount`）。启动时、
//!   回到首页时取，五分钟内不重取（基线 `dynamicPeriod` 默认 5）；进动态页、
//!   刷新「全部」时清零（基线 `setDynCount()`）。
//! - **没登录**：不发请求，各标签显示「登录后查看关注动态」+「去登录」。
//! - **折叠**：服务端折叠的（`visible == false`）先不摆，「展开」随 #491。
//!
//! 卡片只做基础几种：文字、图文 / 专栏、稿件 / 合集 / 番剧 / 课程、转发、已失效；
//! 其余类型画通用占位（#491）。点赞、转发、评论、话题、动态详情都还没迁，
//! 点了先提示。
//!
//! 调试：`KK_NAV=…:dyn`、`dyn-tab=n`、`dyn-open=n`、`dyn-orig=n`、`dyn-author=n`；
//! `KK_DYN_FIXTURE=<feed/all 响应 JSON>` 不发请求、当作已登录摆这份数据（出图用）。

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::{display_format, image_url};
use bili_domain::dyn_card::{
    self, DynArchive, DynCard, DynFeedFilter, DynFeedPage, DynFilterSettings, DynOpenKind, DynTab,
    DynType, MajorType,
};
use bili_domain::dyn_rich::{DynRichAction, DynRichText};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::{Covers, Pixels};
use crate::reply_text::{self, Span};
use crate::retry::LoadError;
use crate::session::{Session, api};
use crate::{
    AppWindow, DynFeed, DynPost, DynRow, DynTabView, FeedPhase, FooterPhase, ReplyPicture,
    ReplyTextSpan,
};

/// 页号（`app.slint` 的 `page`）。
pub const DYN_PAGE: i32 = 39;

/// 四个标签，顺序同基线 `DynamicsTabType`（UP 随 #492）。
const TABS: [(DynTab, &str); 4] = [
    (DynTab::All, "全部"),
    (DynTab::Video, "投稿"),
    (DynTab::Pgc, "番剧"),
    (DynTab::Article, "专栏"),
];

/// 未读数多久取一次（基线 `Pref.dynamicPeriod` 默认 5 分钟；设置随模块 10）。
const UNREAD_PERIOD: Duration = Duration::from_secs(5 * 60);

/// 头像、封面、配图、表情的缩略图质量。
const QUALITY: u32 = image_url::DEFAULT_QUALITY;

/// 表情边长的基准：`size` 为 1 时 20 逻辑像素（基线 `emoji.size * 20.0`）。
const EMOTE_UNIT: f32 = 20.0;

/// 正文里一个可点的地方点下去干什么（`kk:N` 的 N 是 [`Tab::links`] 的下标）。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Link {
    Space(i64),
    Search(String),
    Video(String),
    /// 还没迁过来的页面，提示它的名字。
    Unsupported(&'static str),
}

struct Tab {
    kind: DynTab,
    /// 与 `rows` 一一对应（折叠的已去掉）。
    cards: Vec<DynCard>,
    /// 每张卡正文里有没有被折叠的链接（点开时要用）：(本条, 原动态)。
    folded: Vec<(bool, bool)>,
    rows: Rc<VecModel<DynRow>>,
    links: Vec<Link>,
    phase: FeedPhase,
    error: String,
    footer: FooterPhase,
    footer_error: String,
    offset: Option<String>,
    end: bool,
    loading: bool,
    started: bool,
    generation: u64,
    scroll_token: i32,
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    tabs: Vec<Tab>,
    views: Rc<VecModel<DynTabView>>,
    current: usize,
    images_loading: HashSet<String>,
    last_unread: Option<Instant>,
    fixture: Option<String>,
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

fn window() -> Option<AppWindow> {
    with_state(|s| s.window.upgrade()).flatten()
}

fn toast(text: &str) {
    if let Some(app) = window() {
        crate::toast::show(&app, text, false);
    }
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let tabs: Vec<Tab> = TABS
        .iter()
        .map(|&(kind, _)| Tab {
            kind,
            cards: Vec::new(),
            folded: Vec::new(),
            rows: Rc::new(VecModel::default()),
            links: Vec::new(),
            phase: FeedPhase::Loading,
            error: String::new(),
            footer: FooterPhase::Idle,
            footer_error: String::new(),
            offset: None,
            end: false,
            loading: false,
            started: false,
            generation: 0,
            scroll_token: 0,
        })
        .collect();
    let views = Rc::new(VecModel::from(
        tabs.iter()
            .zip(TABS)
            .map(|(t, (_, label))| DynTabView {
                label: label.into(),
                phase: FeedPhase::Loading,
                error: SharedString::default(),
                footer: FooterPhase::Idle,
                footer_error: SharedString::default(),
                items: t.rows.clone().into(),
                scroll_token: 0,
            })
            .collect::<Vec<_>>(),
    ));
    let ui = app.global::<DynFeed>();
    ui.set_tabs(views.clone().into());
    ui.on_opened(opened);
    ui.on_select(|i| select(usize::try_from(i).unwrap_or(0)));
    ui.on_refresh(|i| refresh(usize::try_from(i).unwrap_or(0)));
    ui.on_retry(|i| retry(usize::try_from(i).unwrap_or(0)));
    ui.on_load_more(|i| load(usize::try_from(i).unwrap_or(0), false));
    ui.on_open(open);
    ui.on_open_author(open_author);
    ui.on_open_topic(|_, _, _| toast("「话题」还没迁移到这个版本"));
    ui.on_link(|t, url| link(t, url.as_str()));
    ui.on_action(|_, _, which| {
        toast(match which {
            0 => "「转发」还没迁移到这个版本",
            1 => "「动态详情」还没迁移到这个版本",
            _ => "「点赞」还没迁移到这个版本",
        });
    });
    ui.on_login(|| {
        if let Some(app) = window() {
            app.invoke_open_page(crate::login::LOGIN_PAGE);
        }
    });
    let fixture = std::env::var("KK_DYN_FIXTURE")
        .ok()
        .and_then(|p| std::fs::read_to_string(p).ok());
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        tabs,
        views,
        current: 0,
        images_loading: HashSet::new(),
        last_unread: None,
        fixture,
    }));
    publish_login();
    check_unread();
}

fn logged_in(s: &State) -> bool {
    s.fixture.is_some() || s.session.main_account().is_some()
}

fn publish_login() {
    with_state(|s| {
        let on = logged_in(s);
        if let Some(app) = s.window.upgrade() {
            app.global::<DynFeed>().set_logged_in(on);
        }
    });
}

fn set_unread(n: i64) {
    if let Some(app) = window() {
        app.global::<DynFeed>()
            .set_unread(i32::try_from(n.max(0)).unwrap_or(i32::MAX));
    }
}

/// 取一次动态未读数（五分钟内取过就不取）。回到首页时由 `nav` 调。
pub fn check_unread() {
    let job = with_state(|s| {
        s.session.main_account()?;
        if s.last_unread.is_some_and(|t| t.elapsed() < UNREAD_PERIOD) {
            return None;
        }
        s.last_unread = Some(Instant::now());
        Some((s.rt.clone(), s.session.clone()))
    })
    .flatten();
    let Some((rt, session)) = job else { return };
    rt.spawn(async move {
        let anon = session.get().await;
        let ctx = session.grpc_context(&anon);
        let transport = ReqwestTransport::new(TransportConfig::default());
        match bili_api::dynamic::fetch_dyn_red(&transport, &ctx).await {
            Ok(u) => {
                let _ = slint::invoke_from_event_loop(move || set_unread(u.count));
            }
            Err(e) => eprintln!("[dyn] 动态未读数：{}", e.detail()),
        }
    });
}

/// 登录、登出、换主账号之后调（`mine::account_changed`）：清空各标签，正开着
/// 就按新账号重取。
pub fn account_changed() {
    let showing = window().is_some_and(|app| app.get_page() == DYN_PAGE);
    let current = with_state(|s| {
        for (i, t) in s.tabs.iter_mut().enumerate() {
            t.generation += 1;
            t.started = false;
            t.loading = false;
            t.cards.clear();
            t.folded.clear();
            t.links.clear();
            t.rows.set_vec(Vec::new());
            t.phase = FeedPhase::Loading;
            t.footer = FooterPhase::Idle;
            t.scroll_token = t.scroll_token.wrapping_add(1);
            publish_tab(&s.views, i, t);
        }
        s.last_unread = None;
        s.current
    });
    set_unread(0);
    publish_login();
    check_unread();
    if showing && let Some(i) = current {
        load(i, true);
    }
}

/// 进动态页（基线切到动态页时 `setDynCount()`）。
fn opened() {
    set_unread(0);
    let i = with_state(|s| s.current).unwrap_or(0);
    ensure_started(i);
}

fn ensure_started(i: usize) {
    let fresh = with_state(|s| s.tabs.get(i).is_some_and(|t| !t.started)).unwrap_or(false);
    if fresh {
        load(i, true);
    }
}

/// 点标签：切过去；点当前标签回到顶部（基线 `animateToTop`）。
fn select(i: usize) {
    if i >= TABS.len() {
        return;
    }
    let same = with_state(|s| {
        let same = s.current == i;
        s.current = i;
        if same && let Some(t) = s.tabs.get_mut(i) {
            t.scroll_token = t.scroll_token.wrapping_add(1);
            publish_tab(&s.views, i, t);
        }
        same
    })
    .unwrap_or(false);
    if let Some(app) = window() {
        app.global::<DynFeed>()
            .set_current(i32::try_from(i).unwrap_or(0));
    }
    if !same {
        ensure_started(i);
    }
}

/// F5 / ⌘R（基线下拉刷新）。刷新「全部」时清掉未读数。
fn refresh(i: usize) {
    if i == 0 {
        set_unread(0);
    }
    load(i, true);
}

fn retry(i: usize) {
    let fresh = with_state(|s| {
        let t = s.tabs.get_mut(i)?;
        if t.cards.is_empty() {
            Some(true)
        } else {
            t.footer = FooterPhase::Idle;
            Some(false)
        }
    })
    .flatten()
    .unwrap_or(true);
    load(i, fresh);
}

struct Job {
    tab: DynTab,
    offset: Option<String>,
    generation: u64,
    rt: Handle,
    session: Arc<Session>,
    fixture: Option<String>,
}

fn load(i: usize, fresh: bool) {
    let job = with_state(|s| {
        let logged = logged_in(s);
        let (rt, session, fixture) = (s.rt.clone(), s.session.clone(), s.fixture.clone());
        let t = s.tabs.get_mut(i)?;
        t.started = true;
        if !logged {
            // 不发请求；界面按 `logged-in` 摆登录入口。
            t.phase = FeedPhase::Ready;
            publish_tab(&s.views, i, t);
            return None;
        }
        if fresh {
            t.generation += 1;
            t.offset = None;
            t.end = false;
            t.footer = FooterPhase::Idle;
        } else if t.loading || t.end || t.phase != FeedPhase::Ready || t.footer != FooterPhase::Idle
        {
            return None;
        } else {
            t.footer = FooterPhase::Loading;
        }
        t.loading = true;
        publish_tab(&s.views, i, t);
        Some(Job {
            tab: t.kind,
            offset: t.offset.clone(),
            generation: t.generation,
            rt,
            session,
            fixture,
        })
    })
    .flatten();
    let Some(job) = job else { return };
    let Job {
        tab,
        offset,
        generation,
        rt,
        session,
        fixture,
    } = job;
    let first = offset.is_none();
    rt.spawn(async move {
        let sess = &session;
        let (offset, fixture) = (&offset, &fixture);
        let result = crate::retry::auto_retry(
            "关注动态",
            first,
            |p: &DynFeedPage| p.items.is_empty(),
            || async move { fetch(sess, tab, offset.clone(), fixture.as_deref()).await },
        )
        .await;
        let _ = slint::invoke_from_event_loop(move || loaded(i, generation, fresh, result));
    });
}

/// 取一页（基线 `RustDynamic.followFeed`）：Web 接口，主账号的 cookie。
async fn fetch(
    session: &Session,
    tab: DynTab,
    offset: Option<String>,
    fixture: Option<&str>,
) -> Result<DynFeedPage, LoadError> {
    // 过滤设置界面随模块 10；先用基线默认（屏蔽词空、不屏蔽带货、没有临时屏蔽）。
    let filter = DynFeedFilter::compile(&DynFilterSettings::default(), tab)?;
    if let Some(body) = fixture {
        // 调试数据只有一页。
        if offset.is_some() {
            return Ok(DynFeedPage::default());
        }
        let page = bili_api::dyn_feed::parse_feed_all(body)?;
        let (items, _) = filter.apply(page.items, page.has_more);
        return Ok(DynFeedPage {
            items,
            has_more: Some(false),
            ..page
        });
    }
    let anon = session.get().await;
    let ctx = session.context(&anon, api::FOLLOW_DYNAMIC);
    let transport = ReqwestTransport::new(TransportConfig::default());
    let raw =
        bili_api::dyn_feed::fetch_feed_all(&transport, &ctx, tab, None, offset, &filter).await?;
    Ok(raw.page)
}

fn loaded(i: usize, generation: u64, fresh: bool, result: Result<DynFeedPage, LoadError>) {
    with_state(|s| {
        let Some(t) = s.tabs.get_mut(i) else { return };
        if t.generation != generation {
            return;
        }
        t.loading = false;
        let from = match result {
            Ok(page) => {
                if fresh {
                    t.cards.clear();
                    t.folded.clear();
                    t.links.clear();
                    t.rows.set_vec(Vec::new());
                    t.scroll_token = t.scroll_token.wrapping_add(1);
                }
                let from = t.rows.row_count();
                let raw_empty = page.items.is_empty();
                let (now, offset) = clock();
                for card in page.items.into_iter().filter(|c| !c.is_hidden()) {
                    let (row, folded) = row(&s.covers, t, &card, now, offset);
                    t.rows.push(row);
                    t.folded.push(folded);
                    t.cards.push(card);
                }
                t.end = raw_empty || page.has_more == Some(false);
                t.offset = page.offset;
                t.phase = FeedPhase::Ready;
                t.error.clear();
                t.footer = if t.end {
                    FooterPhase::End
                } else {
                    FooterPhase::Idle
                };
                Some(from)
            }
            Err(e) => {
                if fresh || t.cards.is_empty() {
                    t.phase = FeedPhase::Error;
                    t.error = e.message;
                } else {
                    t.footer = FooterPhase::Error;
                    t.footer_error = e.message;
                }
                None
            }
        };
        publish_tab(&s.views, i, t);
        if let Some(from) = from {
            load_images(s, i, from);
        }
    });
}

fn publish_tab(views: &VecModel<DynTabView>, i: usize, t: &Tab) {
    let Some(mut v) = views.row_data(i) else {
        return;
    };
    // 首屏还在取（含自动重试）时整页骨架。
    v.phase = if t.loading && t.cards.is_empty() {
        FeedPhase::Loading
    } else {
        t.phase
    };
    v.error = t.error.as_str().into();
    v.footer = t.footer;
    v.footer_error = t.footer_error.as_str().into();
    v.scroll_token = t.scroll_token;
    views.set_row_data(i, v);
}

fn clock() -> (i64, i64) {
    let now = chrono::Local::now();
    (now.timestamp(), i64::from(now.offset().local_minus_utc()))
}

// ─────────────────────────── 卡片 → 行 ───────────────────────────

/// 一条动态 → 一行；顺带返回正文里有没有被折叠的链接 (本条, 原动态)。
fn row(covers: &Covers, t: &mut Tab, card: &DynCard, now: i64, off: i64) -> (DynRow, (bool, bool)) {
    let (main, main_folded) = post(covers, t, card, false, now, off);
    let (has_orig, orig, orig_folded) = if card.kind == DynType::Forward {
        match card.orig.as_deref() {
            Some(o) => {
                let (p, f) = post(covers, t, o, true, now, off);
                (true, p, f)
            }
            None => (
                true,
                DynPost {
                    none_tips: "已失效".into(),
                    ..DynPost::default()
                },
                false,
            ),
        }
    } else {
        (false, DynPost::default(), false)
    };
    let stat = card.stat.as_ref();
    let count = |c: Option<&dyn_card::DynCount>, label: &str| -> SharedString {
        c.and_then(|c| c.count)
            .map_or_else(|| label.to_owned(), display_format::count)
            .into()
    };
    (
        DynRow {
            main,
            has_orig,
            orig,
            forward: count(stat.and_then(|s| s.forward.as_ref()), "转发"),
            comment: count(stat.and_then(|s| s.comment.as_ref()), "评论"),
            like: count(stat.and_then(|s| s.like.as_ref()), "点赞"),
            liked: stat
                .and_then(|s| s.like.as_ref())
                .and_then(|l| l.status)
                .unwrap_or(false),
        },
        (main_folded, orig_folded),
    )
}

fn thumb(url: Option<&str>) -> String {
    url.filter(|u| !u.is_empty())
        .map(|u| image_url::thumbnail(u, QUALITY))
        .unwrap_or_default()
}

/// 一层（本条或原动态）→ [`DynPost`]。`orig`：转发里的原动态（作者写成
/// 「@昵称」、时间不带动作，基线 `_forwardAuthor`）。
fn post(
    covers: &Covers,
    t: &mut Tab,
    card: &DynCard,
    orig: bool,
    now: i64,
    off: i64,
) -> (DynPost, bool) {
    let mut p = DynPost::default();
    if let Some(a) = &card.author {
        let name = a.name.clone().unwrap_or_default();
        let normal = a.author_type.as_deref() == Some("AUTHOR_TYPE_NORMAL");
        p.name = if orig && normal {
            format!("@{name}")
        } else {
            name
        }
        .into();
        p.face_url = thumb(a.face.as_deref()).into();
        p.face = cached(covers, &p.face_url);
        p.vip = a.vip_status.unwrap_or(0) > 0 && a.vip_type == Some(2);
        let time = a
            .pub_ts
            .map(|ts| display_format::relative_date(ts, now, off))
            .or_else(|| a.pub_time.clone())
            .unwrap_or_default();
        p.meta = match (&a.pub_action, orig) {
            (Some(action), false) if !time.is_empty() => format!("{time} {action}"),
            _ => time,
        }
        .into();
        if !orig {
            p.badge = a.badge_text.clone().unwrap_or_default().into();
        }
    }
    if !orig {
        p.tag = card
            .tag
            .clone()
            .filter(|t| !t.is_empty())
            .unwrap_or_default()
            .into();
    }
    let content = card.content.as_ref();
    let major = content.and_then(|c| c.major.as_ref());
    // 基线 `noneWidget`：主体是 NONE（原动态已删除等）时只摆这一行。
    if major.is_some_and(|m| m.kind == MajorType::None) || card.kind == DynType::None {
        p.none_tips = major
            .and_then(|m| m.none_tips.clone())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "已失效".to_owned())
            .into();
        return (p, false);
    }
    p.topic = content
        .and_then(|c| c.topic.as_ref())
        .and_then(|t| t.name.clone())
        .unwrap_or_default()
        .into();
    let rich = card.rich_text();
    let folded = rich.as_ref().is_some_and(|r| r.link_folded);
    let mut pics = Vec::new();
    if let Some(rich) = rich {
        p.has_text = !rich.segments.is_empty();
        pics.extend(
            rich.pics
                .iter()
                .map(|i| picture(covers, i.src.as_deref(), i.width, i.height)),
        );
        p.text = text_model(covers, spans(t, &rich));
    }
    if let Some(opus) = major.and_then(|m| m.opus.as_ref()) {
        pics.extend(
            opus.pics
                .iter()
                .map(|i| picture(covers, i.url.as_deref(), i.width, i.height)),
        );
    }
    p.pictures = ModelRc::new(VecModel::from(pics));
    match card.kind {
        DynType::Word | DynType::Draw | DynType::Article | DynType::Forward => {}
        DynType::Av
        | DynType::UgcSeason
        | DynType::Pgc
        | DynType::PgcUnion
        | DynType::CoursesSeason => {
            if let Some(arc) = archive(card) {
                video(covers, &mut p, arc);
            }
        }
        _ => {
            // 基线 `module` 的 default 分支文案；直播 / 活动 / 音频 / 收藏夹等
            // 卡片随 #491。
            p.placeholder = format!(
                "暂未支持的类型: \n{}\n{}",
                card.id_str.as_deref().unwrap_or_default(),
                card.type_name.as_deref().unwrap_or_default()
            )
            .into();
        }
    }
    (p, folded)
}

/// 稿件类卡片用哪一份（基线 `videoSeasonWidget` 的 switch）。
fn archive(card: &DynCard) -> Option<&DynArchive> {
    let major = card.content.as_ref()?.major.as_ref()?;
    match card.kind {
        DynType::Av => major.archive.as_ref(),
        DynType::UgcSeason => major.ugc_season.as_ref(),
        DynType::Pgc | DynType::PgcUnion => major.pgc.as_ref(),
        DynType::CoursesSeason => major.courses.as_ref(),
        _ => None,
    }
}

fn video(covers: &Covers, p: &mut DynPost, arc: &DynArchive) {
    p.video = true;
    p.video_cover_url = thumb(arc.cover.as_deref()).into();
    p.video_cover = cached(covers, &p.video_cover_url);
    p.video_title = arc.title.clone().unwrap_or_default().into();
    p.video_badge = arc.badge.clone().unwrap_or_default().into();
    p.video_duration = arc.duration_text.clone().unwrap_or_default().into();
    // 接口给的已是「12.3万」这样的字，原样摆（基线 `numFormat` 对字符串不改）。
    p.video_stat = match (&arc.play, &arc.danmaku) {
        (None, None) => String::new(),
        (play, dm) => format!(
            "{}播放 · {}弹幕",
            play.as_deref().unwrap_or("0"),
            dm.as_deref().unwrap_or("0")
        ),
    }
    .into();
}

fn picture(covers: &Covers, url: Option<&str>, w: Option<i64>, h: Option<i64>) -> ReplyPicture {
    let url: SharedString = thumb(url).into();
    // 图床给的宽高缺失或为 0 时按 1（同 Flutter `ImageModel`）。
    #[allow(clippy::cast_precision_loss)]
    let dim = |v: Option<i64>| v.filter(|&v| v > 0).map_or(1.0, |v| v as f32);
    ReplyPicture {
        image: cached(covers, &url),
        url,
        w: dim(w),
        h: dim(h),
    }
}

fn cached(covers: &Covers, url: &str) -> Image {
    if url.is_empty() {
        return Image::default();
    }
    covers
        .cached(url)
        .map(Image::from_rgba8)
        .unwrap_or_default()
}

fn text_model(covers: &Covers, spans: Vec<Span>) -> ModelRc<ReplyTextSpan> {
    reply_text::model_with_images(spans, |url| covers.cached(url).map(Image::from_rgba8))
}

/// 正文片段 → 排版片段；可点的记进 `t.links`，用 `kk:N` 指过去。
fn spans(t: &mut Tab, rich: &DynRichText) -> Vec<Span> {
    let mut out = Vec::new();
    for seg in &rich.segments {
        if let Some(e) = &seg.emoji
            && let Some(url) = e.url.as_deref().filter(|u| !u.is_empty())
        {
            #[allow(clippy::cast_possible_truncation)]
            let size = EMOTE_UNIT * e.size.max(0.0) as f32;
            out.push(Span::emote(image_url::thumbnail(url, QUALITY), size));
            continue;
        }
        let target = match &seg.action {
            DynRichAction::None => None,
            DynRichAction::Space(mid) => Some(Link::Space(*mid)),
            DynRichAction::Search(w) => Some(Link::Search(w.clone())),
            DynRichAction::Video(bvid) => Some(Link::Video(bvid.clone())),
            DynRichAction::Web(_) => Some(Link::Unsupported("网页")),
            DynRichAction::Vote(_) => Some(Link::Unsupported("投票")),
            DynRichAction::ViewPicture(_) => Some(Link::Unsupported("查看图片")),
            DynRichAction::Opus(_) => Some(Link::Unsupported("图文")),
        };
        // 有主题色就算链接（`ReplyText` 只有链接才上主题色）；点不了的给个
        // 指向「什么也不做」的下标外链接。
        let link = match target {
            Some(l) => {
                t.links.push(l);
                format!("kk:{}", t.links.len() - 1)
            }
            None if seg.accent => "kk:-".to_owned(),
            None => String::new(),
        };
        out.push(Span {
            text: seg.text.clone(),
            link,
            bold: seg.bold,
            emote: None,
        });
    }
    out
}

// ─────────────────────────── 图片 ───────────────────────────

fn row_urls(r: &DynRow) -> Vec<String> {
    let mut urls = Vec::new();
    for p in [&r.main, &r.orig] {
        urls.push(p.face_url.to_string());
        urls.push(p.video_cover_url.to_string());
        urls.extend(p.pictures.iter().map(|x| x.url.to_string()));
        urls.extend(p.text.iter().map(|x| x.emote_url.to_string()));
    }
    urls.retain(|u| !u.is_empty());
    urls
}

fn load_images(s: &mut State, i: usize, from: usize) {
    let Some(t) = s.tabs.get(i) else { return };
    let mut urls = Vec::new();
    for row in from..t.rows.row_count() {
        if let Some(r) = t.rows.row_data(row) {
            urls.extend(row_urls(&r));
        }
    }
    for url in urls {
        if s.covers.cached(&url).is_some() || !s.images_loading.insert(url.clone()) {
            continue;
        }
        let covers = s.covers.clone();
        s.rt.spawn(async move {
            let px = covers.load(&url).await;
            let _ = slint::invoke_from_event_loop(move || {
                with_state(|s| {
                    s.images_loading.remove(&url);
                    if let Some(px) = px {
                        paint(s, &url, &px);
                    }
                });
            });
        });
    }
}

/// 一张图回来了：填进所有用到它的地方（各标签可能有同一个头像）。
fn paint(s: &State, url: &str, px: &Pixels) {
    let image = Image::from_rgba8(px.clone());
    for t in &s.tabs {
        for row in 0..t.rows.row_count() {
            let Some(mut r) = t.rows.row_data(row) else {
                continue;
            };
            let mut changed = false;
            for p in [&mut r.main, &mut r.orig] {
                if p.face_url.as_str() == url {
                    p.face = image.clone();
                    changed = true;
                }
                if p.video_cover_url.as_str() == url {
                    p.video_cover = image.clone();
                    changed = true;
                }
                reply_text::paint(&p.text, url, &image);
                for k in 0..p.pictures.row_count() {
                    if let Some(mut pic) = p.pictures.row_data(k)
                        && pic.url.as_str() == url
                    {
                        pic.image = image.clone();
                        p.pictures.set_row_data(k, pic);
                    }
                }
            }
            if changed {
                t.rows.set_row_data(row, r);
            }
        }
    }
}

// ─────────────────────────── 点击 ───────────────────────────

fn card_at(t: i32, i: i32, orig: bool) -> Option<(DynCard, bool)> {
    let (t, i) = (usize::try_from(t).ok()?, usize::try_from(i).ok()?);
    with_state(|s| {
        let tab = s.tabs.get(t)?;
        let card = tab.cards.get(i)?;
        let folded = tab.folded.get(i).copied().unwrap_or_default();
        if orig {
            Some(((**card.orig.as_ref()?).clone(), folded.1))
        } else {
            Some((card.clone(), folded.0))
        }
    })
    .flatten()
}

/// 点卡片（基线 `PageUtils.pushDynDetail`，去哪由 `dyn_card::open_target` 定）。
fn open(t: i32, i: i32, orig: bool) {
    let Some((card, folded)) = card_at(t, i, orig) else {
        return;
    };
    let target = dyn_card::open_target(&card.open_input(folded), false);
    match target.kind {
        // 番剧稿件（`try_pgc`）基线先按链接试番剧页，失败再进视频页；番剧页还没
        // 迁，直接进视频页。
        DynOpenKind::Video => {
            if let Some(bvid) = target.bvid {
                crate::nav::open_video(&bvid);
            }
        }
        DynOpenKind::UgcSeason => {
            if let Some(bvid) = target.aid.and_then(bili_protocol::bvid::av_to_bv) {
                crate::nav::open_video(&bvid);
            }
        }
        DynOpenKind::FavDetail => {
            if let Some(id) = target.media_id.and_then(|m| m.parse().ok()) {
                crate::fav_detail::open(id);
            }
        }
        DynOpenKind::Detail | DynOpenKind::DetailById => toast("「动态详情」还没迁移到这个版本"),
        DynOpenKind::Opus | DynOpenKind::Article => toast("「图文 / 专栏」还没迁移到这个版本"),
        DynOpenKind::PgcEp => toast("「番剧播放」还没迁移到这个版本"),
        DynOpenKind::Pugv => toast("「课程」还没迁移到这个版本"),
        DynOpenKind::LiveRoom => toast("「直播间」还没迁移到这个版本"),
        DynOpenKind::Web => toast("「网页」还没迁移到这个版本"),
        DynOpenKind::Unsupported => toast("暂不支持打开这类动态"),
        DynOpenKind::Nothing => {}
    }
}

/// 点头像 / 昵称：普通用户进空间（基线只有 `AUTHOR_TYPE_NORMAL` 可点）。
fn open_author(t: i32, i: i32, orig: bool) {
    let Some((card, _)) = card_at(t, i, orig) else {
        return;
    };
    if let Some(a) = &card.author
        && a.author_type.as_deref() == Some("AUTHOR_TYPE_NORMAL")
        && let Some(mid) = a.mid
    {
        crate::nav::open_space(mid);
    }
}

fn link(t: i32, url: &str) {
    let Some(index) = url
        .strip_prefix("kk:")
        .and_then(|n| n.parse::<usize>().ok())
    else {
        return;
    };
    let Some(target) = usize::try_from(t)
        .ok()
        .and_then(|t| with_state(|s| s.tabs.get(t)?.links.get(index).cloned()).flatten())
    else {
        return;
    };
    match target {
        Link::Space(mid) => crate::nav::open_space(mid),
        Link::Video(bvid) => crate::nav::open_video(&bvid),
        Link::Search(word) => {
            if let Some(app) = window() {
                app.global::<crate::SearchFeed>()
                    .set_result_keyword(word.clone().into());
                crate::nav::open_page(4);
                app.global::<crate::SearchResults>()
                    .invoke_open(word.into());
            }
        }
        Link::Unsupported(what) => toast(&format!("「{what}」还没迁移到这个版本")),
    }
}

/// `KK_NAV` 的 `dyn…`（`rest` 是去掉 `dyn` 之后的部分）：空 = 进动态页，
/// `-tab=n` 切标签，`-open=n` / `-orig=n` 点第 n 条 / 它的原动态，
/// `-author=n` 点第 n 条的头像，`-scroll=n` 往下滚 n 屏。
pub fn debug_run(rest: &str) -> bool {
    let num = |p: &str| rest.strip_prefix(p).and_then(|n| n.parse::<i32>().ok());
    let current = with_state(|s| i32::try_from(s.current).unwrap_or(0)).unwrap_or(0);
    if rest.is_empty() {
        if let Some(app) = window() {
            app.invoke_open_page(DYN_PAGE);
        }
    } else if let Some(n) = num("-tab=") {
        select(usize::try_from(n).unwrap_or(0));
    } else if let Some(n) = num("-open=") {
        open(current, n, false);
    } else if let Some(n) = num("-orig=") {
        open(current, n, true);
    } else if let Some(n) = num("-scroll=") {
        // 同 `KK_SCROLL`，但按 `KK_NAV` 的时间点滚（列表要先摆出来才量得到高度）。
        if let Some(app) = window() {
            app.invoke_debug_scroll(n);
        }
    } else if let Some(n) = num("-author=") {
        open_author(current, n, false);
    } else {
        return false;
    }
    true
}
