//! UP 主空间「投稿」里的专栏、图文、音频、漫画（#464，EPIC #352 模块 6）。
//!
//! 对应基线 `MemberArticle` / `MemberOpus` / `MemberAudio` / `MemberComic`。
//! 由 [`crate::space_video`] 在二级标签切到这四个之一时经 [`show`] 交过来；列表按
//! （mid, 标签）缓存最近几份（同投稿视频，基线 keep-alive）。
//!
//! - **专栏**：每页 10 条，到底看 `space_article_is_end`（总数缺省即到底）。
//! - **音频**：每页 20 条，到底看 `space_audio_is_end`（总数缺省不到底）；顶部
//!   「共N首 · 播放全部」。
//! - **漫画**：同基线不带页码 / 游标取（每次都是第一页），到底看
//!   `space_comic_is_end`（#464 下沉的 `count` 判定）；点开去 `space_comic_url`。
//! - **图文**：gRPC 游标翻页，`next` 为空即到底；筛选项来自二级标签的 `filters`，
//!   服务端不给时用 `space_opus_default_filter`，选中比较用 `space_tab_filter_same`；
//!   文集区只在刷新那一页给，初始展开状态用服务端的 `expand`，之后是界面状态。
//!   瀑布流的列与位置在这里按宽度排（[`masonry`]），正文行数按字宽估。
//! - 空页一律到底（基线 `endIfNullOrEmpty`）；首屏空或失败按 `crate::retry` 自动重试。
//!
//! **点开去哪**：专栏按 `uri` 进专栏页、图文按 id 进动态详情（评论区类型 12 转
//! 图文页）、文集进文集页（#495）；音频进音频页（#654，点一条或「播放全部」点
//! 第一条，列表 id 是上传者 mid、来源 `memSpace`）；漫画
//! 基线开内置网页，这里用系统浏览器打开。长按存封面没有做。
//!
//! 调试：`KK_NAV=…:space-posts-open=n|-collection|-collection-open=n|-filter|
//! -filter-pick=n|-play|-more`。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::space::SpaceArchiveKind;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::{display_format, image_url};
use bili_domain::space::{
    SpaceArchiveItem, SpaceArchivePage, SpaceArticleItem, SpaceArticlePage, SpaceAudioItem,
    SpaceAudioPage, SpaceOpusCollectionSection, SpaceOpusFlowItem, SpaceOpusFlowPage,
    SpaceTab2Item, SpaceTabFilter,
};
use bili_domain::space_rules;
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::{Covers, Pixels};
use crate::retry::LoadError;
use crate::session::Session;
use crate::slots::SlotList;
use crate::{
    AppWindow, FeedPhase, FooterPhase, SpaceHomeCard, SpaceOpusCard, SpaceOpusCollectionCard,
    SpacePosts,
};

/// 缓存几份列表（同 [`crate::space_video`]）。
const CACHE: usize = 8;

/// 每页条数（基线 `RustSpace.article` / `audio` / `opusFlow`）。
const ARTICLE_PAGE_SIZE: i64 = 10;
const AUDIO_PAGE_SIZE: i64 = 20;
const OPUS_PAGE_SIZE: i64 = 20;

/// 四个标签。数值与 `SpacePosts.kind` 一致。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Article,
    Opus,
    Audio,
    Comic,
}

impl Kind {
    fn index(self) -> i32 {
        match self {
            Self::Article => 0,
            Self::Opus => 1,
            Self::Audio => 2,
            Self::Comic => 3,
        }
    }

    /// 横排卡的封面宽高比（基线 `Style.aspectRatio` 16:10、音频 1:1、漫画 3:4）。
    fn ratio(self) -> f32 {
        match self {
            Self::Audio => 1.0,
            Self::Comic => 0.75,
            Self::Article | Self::Opus => 1.6,
        }
    }
}

/// 二级标签的 `param` 是不是这里管的（基线 `MemberContribute` 的分派）。
pub fn kind_of(param: &str) -> Option<Kind> {
    match param {
        "article" => Some(Kind::Article),
        "opus" => Some(Kind::Opus),
        "audio" => Some(Kind::Audio),
        "comic" => Some(Kind::Comic),
        _ => None,
    }
}

/// 一份列表（某人的某个标签）。
#[derive(Debug, Clone)]
struct List {
    mid: i64,
    kind: Kind,
    articles: Vec<SpaceArticleItem>,
    opus: Vec<SpaceOpusFlowItem>,
    audios: Vec<SpaceAudioItem>,
    comics: Vec<SpaceArchiveItem>,
    /// 下一次要取的页（基线 `page`，从 1 起）。
    page: i64,
    /// 图文的下一页游标。
    cursor: Option<String>,
    /// 服务端给的总数（专栏 / 音频 / 漫画判到底，音频「共N首」）。
    total: Option<i64>,
    end: bool,
    filters: Vec<SpaceTabFilter>,
    filter: SpaceTabFilter,
    collection: Option<SpaceOpusCollectionSection>,
    expanded: bool,
    phase: FeedPhase,
    error: String,
    footer: FooterPhase,
    footer_error: String,
    loading: bool,
    generation: u64,
    started: bool,
}

impl List {
    fn new(mid: i64, kind: Kind, item: &SpaceTab2Item) -> Self {
        Self {
            mid,
            kind,
            articles: Vec::new(),
            opus: Vec::new(),
            audios: Vec::new(),
            comics: Vec::new(),
            page: 1,
            cursor: None,
            total: None,
            end: false,
            filters: item.filters.clone(),
            filter: space_rules::space_opus_default_filter(),
            collection: None,
            expanded: false,
            phase: FeedPhase::Loading,
            error: String::new(),
            footer: FooterPhase::Idle,
            footer_error: String::new(),
            loading: false,
            generation: 0,
            started: false,
        }
    }

    fn len(&self) -> usize {
        match self.kind {
            Kind::Article => self.articles.len(),
            Kind::Opus => self.opus.len(),
            Kind::Audio => self.audios.len(),
            Kind::Comic => self.comics.len(),
        }
    }
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    /// 摆着的那份（mid, 标签）；投稿标签不在这四个上时为 `None`。
    current: Option<(i64, Kind)>,
    lists: Vec<List>,
    /// 专栏 / 音频 / 漫画的网格（#938 虚拟化，见 [`crate::space::grid_slots`]）。图文是
    /// 瀑布流、文集区默认只露一行，都没改。
    rows: Rc<SlotList<SpaceHomeCard>>,
    opus: Rc<VecModel<SpaceOpusCard>>,
    collections: Rc<VecModel<SpaceOpusCollectionCard>>,
    /// 界面最近一次报的宽度（瀑布流按它排）。
    width: f32,
    /// 每发一次请求加一（跨列表唯一）。
    generation: u64,
    /// 每换一次卡片加一：封面回来时核对还是不是这一次。
    token: u64,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

/// 音频「播放全部」：按第一条打开（基线 `MemberAudioController.toViewPlayAll`）。
fn play_all() {
    let first = with_state(|s| {
        let list = current_ref(s)?;
        list.audios.first().map(|a| (a.uid, a.id))
    })
    .flatten();
    if let Some((uid, id)) = first {
        crate::audio::open_member_audio(uid, id);
    }
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let ui = app.global::<SpacePosts>();
    let weak = app.as_weak();
    let rows = crate::space::grid_slots(move |extent| {
        if let Some(app) = weak.upgrade() {
            app.global::<SpacePosts>().set_row_extent(extent);
        }
    });
    let opus = Rc::new(VecModel::default());
    let collections = Rc::new(VecModel::default());
    ui.set_rows(rows.source());
    ui.set_row_slots(rows.rows(0));
    ui.set_row_spots(rows.spots(0));
    // 不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    ui.on_arrange_rows({
        let rows = rows.clone();
        move |view, fresh| rows.arrange(&view, fresh)
    });
    ui.set_opus(ModelRc::from(opus.clone()));
    ui.set_collections(ModelRc::from(collections.clone()));
    ui.on_clicked(clicked);
    ui.on_collection_clicked(open_collection);
    ui.on_toggle_collection(toggle_collection);
    ui.on_relayout(relayout);
    ui.on_open_filter(|| set_filter_open(true));
    ui.on_close_filter(|| set_filter_open(false));
    ui.on_pick_filter(pick_filter);
    ui.on_play_all(play_all);
    ui.on_load_more(load_more);
    ui.on_retry(retry);
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        current: None,
        lists: Vec::new(),
        rows,
        opus,
        collections,
        width: 0.0,
        generation: 0,
        token: 0,
    }));
}

/// 投稿标签摆出来、或换了二级标签时（[`crate::space_video`] 的 `publish`）调：
/// `item` 是当前二级标签（不是这四个之一时传 `None`），`active` 为投稿标签是
/// 不是当前标签。只在要摆的那份变了时才重摆。
pub fn show(mid: i64, item: Option<&SpaceTab2Item>, active: bool) {
    let kind = item.and_then(|i| i.param.as_deref()).and_then(kind_of);
    let want = kind.filter(|_| active).map(|k| (mid, k));
    let start = with_state(|s| {
        if s.current == want {
            return false;
        }
        s.current = want;
        let Some((mid, kind)) = want else {
            if let Some(app) = s.window.upgrade() {
                let ui = app.global::<SpacePosts>();
                ui.set_active(false);
                ui.set_filter_open(false);
            }
            return false;
        };
        let start = if let Some(i) = s.lists.iter().position(|l| l.mid == mid && l.kind == kind) {
            // 挪到最后：最近用过的留得最久。
            let list = s.lists.remove(i);
            let start = !list.started;
            s.lists.push(list);
            start
        } else {
            if let Some(item) = item {
                s.lists.push(List::new(mid, kind, item));
            }
            if s.lists.len() > CACHE {
                s.lists.remove(0);
            }
            true
        };
        publish(s, true);
        start
    })
    .unwrap_or(false);
    if start {
        load(true);
    }
}

fn current(s: &mut State) -> Option<&mut List> {
    let (mid, kind) = s.current?;
    s.lists.iter_mut().find(|l| l.mid == mid && l.kind == kind)
}

fn current_ref(s: &State) -> Option<&List> {
    let (mid, kind) = s.current?;
    s.lists.iter().find(|l| l.mid == mid && l.kind == kind)
}

// ------------------------------------------------------------------ 取数

/// 到底加载（空间页离底部不到一屏时经 `SpaceVideo.load-more` 调来）。
pub fn load_more() {
    load(false);
}

/// 下拉刷新（空间页经 `SpaceVideo.refresh` 调来）：从头取，已有卡片留到新数据回来。
pub fn refresh() {
    load(true);
}

fn retry() {
    let fresh = with_state(|s| {
        let list = current(s)?;
        if list.len() == 0 {
            Some(true)
        } else {
            list.footer = FooterPhase::Idle;
            Some(false)
        }
    })
    .flatten()
    .unwrap_or(true);
    load(fresh);
}

/// 取一页要的参数。
struct Job {
    mid: i64,
    kind: Kind,
    page: i64,
    cursor: Option<String>,
    filter: String,
    generation: u64,
    rt: Handle,
    session: Arc<Session>,
}

/// 取回来的一页。
enum Page {
    Article(SpaceArticlePage),
    Opus(SpaceOpusFlowPage),
    Audio(SpaceAudioPage),
    Comic(SpaceArchivePage),
}

impl Page {
    fn is_empty(&self) -> bool {
        match self {
            Self::Article(p) => p.items.is_empty(),
            Self::Opus(p) => p.items.is_empty(),
            Self::Audio(p) => p.items.is_empty(),
            Self::Comic(p) => p.items.is_empty(),
        }
    }
}

/// `fresh` 从头取（首屏 / 刷新 / 换筛选），否则取下一页。
fn load(fresh: bool) {
    let job = with_state(|s| {
        s.generation += 1;
        let generation = s.generation;
        let list = current(s)?;
        if fresh {
            list.page = 1;
            list.cursor = None;
            list.end = false;
            list.footer = FooterPhase::Idle;
            if list.len() == 0 {
                list.phase = FeedPhase::Loading;
            }
        } else if list.loading
            || list.end
            || list.phase != FeedPhase::Ready
            || list.footer != FooterPhase::Idle
            || list.len() == 0
        {
            return None;
        } else {
            list.footer = FooterPhase::Loading;
        }
        list.started = true;
        list.loading = true;
        list.generation = generation;
        let job = Job {
            mid: list.mid,
            kind: list.kind,
            page: list.page,
            cursor: list.cursor.clone(),
            filter: list.filter.meta.clone(),
            generation,
            rt: s.rt.clone(),
            session: s.session.clone(),
        };
        publish(s, false);
        Some(job)
    })
    .flatten();
    let Some(job) = job else {
        return;
    };
    let Job {
        mid,
        kind,
        page,
        cursor,
        filter,
        generation,
        rt,
        session,
    } = job;
    rt.spawn(async move {
        let sess = &session;
        let cursor = cursor.as_deref();
        let filter = filter.as_str();
        let result = crate::retry::auto_retry("空间投稿", fresh, Page::is_empty, || async move {
            fetch(sess, kind, mid, page, cursor, filter).await
        })
        .await;
        let _ = slint::invoke_from_event_loop(move || {
            loaded(mid, kind, generation, fresh, result);
        });
    });
}

/// 主账号的 App 端上下文（同 [`crate::space`] 取空间主页）：挂在 app 域上、
/// 不带 Web cookie，凭 `access_key` 认人。
pub(crate) fn app_context(
    session: &Session,
    anon: &crate::session::Anonymous,
) -> (bili_api::http::RequestContext, Option<String>) {
    let account = session.main_account();
    let mut ctx = account
        .as_ref()
        .and_then(bili_api::account_request::web_context)
        .unwrap_or_else(|| Session::anonymous_context(anon));
    bili_api::video_rcmd::APP_BASE_URL.clone_into(&mut ctx.base_url);
    ctx.cookie = None;
    (ctx, bili_api::account_request::access_key(account.as_ref()))
}

async fn fetch(
    session: &Session,
    kind: Kind,
    mid: i64,
    page: i64,
    cursor: Option<&str>,
    filter: &str,
) -> Result<Page, LoadError> {
    let anon = session.get().await;
    let transport = ReqwestTransport::new(TransportConfig::default());
    let ts = chrono::Utc::now().timestamp();
    Ok(match kind {
        // 基线 `RustSpace.article`：App 签名，另带 App 端 UA 与
        // `bili-http-engine: cronet`。
        Kind::Article => {
            let (mut ctx, access_key) = app_context(session, &anon);
            ctx.headers
                .retain(|(k, _)| !k.eq_ignore_ascii_case("user-agent"));
            ctx.headers.push((
                "user-agent".to_owned(),
                bili_api::defaults::APP_USER_AGENT.to_owned(),
            ));
            ctx.headers
                .push(("bili-http-engine".to_owned(), "cronet".to_owned()));
            Page::Article(
                bili_api::space::fetch_space_article(
                    &transport,
                    &ctx,
                    mid,
                    page,
                    ARTICLE_PAGE_SIZE,
                    access_key.as_deref(),
                    bili_api::defaults::APP_KEY,
                    bili_api::defaults::APP_SEC,
                    ts,
                )
                .await?,
            )
        }
        // 基线 `RustSpace.audio`：Web 接口，主账号的 cookie。
        Kind::Audio => {
            let ctx = session
                .main_account()
                .as_ref()
                .and_then(bili_api::account_request::web_context)
                .unwrap_or_else(|| Session::anonymous_context(&anon));
            Page::Audio(
                bili_api::space::fetch_space_audio(&transport, &ctx, mid, page, AUDIO_PAGE_SIZE)
                    .await?,
            )
        }
        // 基线 `RustSpace.opusFlow`：gRPC（`RustGrpc.context`）。
        Kind::Opus => {
            let ctx = session.grpc_context(&anon);
            Page::Opus(
                bili_api::grpc_space::fetch_opus_space_flow(
                    &transport,
                    &ctx,
                    mid,
                    cursor,
                    filter,
                    OPUS_PAGE_SIZE,
                )
                .await?,
            )
        }
        // 基线 `MemberComicController`：投稿接口的漫画那一种，按页码翻、不带游标。
        // 基线漏了页码，加载更多一直拿第一页；上游 `ba1456055` 补上 `pn`（#998）。
        Kind::Comic => {
            let (ctx, access_key) = app_context(session, &anon);
            Page::Comic(
                bili_api::space::fetch_space_archive(
                    &transport,
                    &ctx,
                    SpaceArchiveKind::Comic,
                    Some(mid),
                    None,
                    None,
                    None,
                    Some(page),
                    None,
                    None,
                    None,
                    None,
                    access_key.as_deref(),
                    bili_api::defaults::APP_KEY,
                    bili_api::defaults::APP_SEC,
                    ts,
                )
                .await?,
            )
        }
    })
}

fn len_i64(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

fn loaded(mid: i64, kind: Kind, generation: u64, fresh: bool, result: Result<Page, LoadError>) {
    with_state(|s| {
        let Some(list) = s.lists.iter_mut().find(|l| l.mid == mid && l.kind == kind) else {
            return;
        };
        if list.generation != generation {
            return;
        }
        list.loading = false;
        match result {
            Ok(page) => {
                let empty = page.is_empty();
                match page {
                    Page::Article(p) => {
                        list.total = p.count;
                        if fresh {
                            list.articles = p.items;
                        } else {
                            list.articles.extend(p.items);
                        }
                        list.end = bili_domain::space::space_article_is_end(
                            len_i64(list.articles.len()),
                            list.total,
                        );
                    }
                    Page::Audio(p) => {
                        list.total = p.total_size;
                        if fresh {
                            list.audios = p.items;
                        } else {
                            list.audios.extend(p.items);
                        }
                        list.end = bili_domain::space::space_audio_is_end(
                            len_i64(list.audios.len()),
                            list.total,
                        );
                    }
                    Page::Comic(p) => {
                        list.total = p.count;
                        if fresh {
                            list.comics = p.items;
                        } else {
                            list.comics.extend(p.items);
                        }
                        list.end =
                            space_rules::space_comic_is_end(len_i64(list.comics.len()), list.total);
                    }
                    Page::Opus(p) => {
                        // 文集区只在刷新那一页给（基线 `customHandleResponse`）。
                        if fresh {
                            list.expanded = p.collection.as_ref().is_some_and(|c| c.expand);
                            list.collection = p.collection;
                            list.opus = p.items;
                        } else {
                            list.opus.extend(p.items);
                        }
                        list.end = p.next.is_none();
                        list.cursor = p.next;
                    }
                }
                // 空页即到底（基线 `endIfNullOrEmpty`）。
                list.end |= empty;
                list.page += 1;
                list.phase = FeedPhase::Ready;
                list.error.clear();
                list.footer = if list.end && list.len() > 0 {
                    FooterPhase::End
                } else {
                    FooterPhase::Idle
                };
            }
            Err(e) => {
                if fresh && list.len() == 0 {
                    list.phase = FeedPhase::Error;
                    list.error = e.message;
                } else {
                    list.footer = FooterPhase::Error;
                    list.footer_error = e.message;
                }
            }
        }
        if s.current == Some((mid, kind)) {
            publish(s, true);
        }
    });
}

// ------------------------------------------------------------------ 摆放

fn thumb(url: Option<&str>) -> String {
    url.filter(|u| !u.is_empty())
        .map(|u| image_url::thumbnail(u, image_url::DEFAULT_QUALITY))
        .unwrap_or_default()
}

fn clock() -> (i64, i64) {
    let now = chrono::Local::now();
    (now.timestamp(), i64::from(now.offset().local_minus_utc()))
}

/// 专栏一行（基线 `MemberArticleItem`）：发布时间，阅读与评论数（同主页那块）。
fn article_card(a: &SpaceArticleItem) -> SpaceHomeCard {
    SpaceHomeCard {
        title: a.title.clone().unwrap_or_default().into(),
        line1: a.publish_time_text.clone().unwrap_or_default().into(),
        line2: format!(
            "{}阅读  {}评论",
            display_format::count(a.view.unwrap_or(0)),
            display_format::count(a.reply.unwrap_or(0))
        )
        .into(),
        cover_url: thumb(a.cover.as_deref()).into(),
        ..SpaceHomeCard::default()
    }
}

/// 音频一行（基线 `MemberAudioItem`）：发布日期；有播放 / 评论数时再一行。
fn audio_card(a: &SpaceAudioItem, now: i64, offset: i64) -> SpaceHomeCard {
    let date = a
        .ctime
        .map(|t| display_format::relative_date(t, now, offset))
        .unwrap_or_default();
    let stat = (a.play.is_some() || a.comment.is_some()).then(|| {
        format!(
            "{}播放  {}评论",
            display_format::count(a.play.unwrap_or(0)),
            display_format::count(a.comment.unwrap_or(0))
        )
    });
    let (line1, line2) = match stat {
        Some(stat) => (date, stat),
        None => (String::new(), date),
    };
    SpaceHomeCard {
        title: a.title.clone().unwrap_or_default().into(),
        line1: line1.into(),
        line2: line2.into(),
        cover_url: thumb(a.cover.as_deref()).into(),
        ..SpaceHomeCard::default()
    }
}

/// 漫画一行（基线 `MemberComicItem`）：题材、更新状态。
fn comic_card(v: &SpaceArchiveItem) -> SpaceHomeCard {
    SpaceHomeCard {
        title: v.title.clone().unwrap_or_default().into(),
        line1: v.styles.clone().unwrap_or_default().into(),
        line2: v.label.clone().unwrap_or_default().into(),
        cover_url: thumb(v.cover.as_deref()).into(),
        ..SpaceHomeCard::default()
    }
}

fn opus_card(o: &SpaceOpusFlowItem) -> SpaceOpusCard {
    SpaceOpusCard {
        content: o.content.clone().unwrap_or_default().into(),
        like: o.like_text.clone().unwrap_or_default().into(),
        has_cover: o.cover.is_some(),
        long_pic: o.cover.as_ref().is_some_and(|c| c.is_long_pic),
        cover_url: thumb(o.cover.as_ref().and_then(|c| c.src.as_deref())).into(),
        ..SpaceOpusCard::default()
    }
}

/// 把当前那份写到 `SpacePosts` 上。`cards` 为假时只改状态（发请求时），不换卡片。
fn publish(s: &mut State, cards: bool) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<SpacePosts>();
    let Some(list) = current_ref(s) else {
        ui.set_active(false);
        return;
    };
    ui.set_active(true);
    ui.set_kind(list.kind.index());
    ui.set_phase(list.phase);
    ui.set_refreshing(list.loading && list.footer != FooterPhase::Loading);
    ui.set_error(list.error.as_str().into());
    ui.set_footer(list.footer);
    ui.set_footer_error(list.footer_error.as_str().into());
    ui.set_ratio(list.kind.ratio());
    ui.set_header_text(format!("共{}首", list.total.unwrap_or(0)).into());
    // 筛选（基线：服务端给了筛选条才有按钮）。
    let label = |f: &SpaceTabFilter| {
        f.text
            .clone()
            .or_else(|| f.tab_name.clone())
            .unwrap_or_default()
    };
    let has_filters = list.kind == Kind::Opus && !list.filters.is_empty();
    ui.set_filter_text(
        if has_filters {
            label(&list.filter)
        } else {
            String::new()
        }
        .into(),
    );
    let names: Vec<SharedString> = list.filters.iter().map(|f| label(f).into()).collect();
    ui.set_filters(ModelRc::new(VecModel::from(names)));
    ui.set_filter_selected(
        list.filters
            .iter()
            .position(|f| space_rules::space_tab_filter_same(f, &list.filter))
            .and_then(|i| i32::try_from(i).ok())
            .unwrap_or(-1),
    );
    ui.set_collection_title(
        list.collection
            .as_ref()
            .and_then(|c| c.title.clone())
            .unwrap_or_default()
            .into(),
    );
    ui.set_collection_expanded(list.expanded);
    ui.set_count(i32::try_from(list.len()).unwrap_or(i32::MAX));
    if !cards {
        return;
    }
    let (now, offset) = clock();
    let rows: Vec<SpaceHomeCard> = match list.kind {
        Kind::Article => list.articles.iter().map(article_card).collect(),
        Kind::Audio => list
            .audios
            .iter()
            .map(|a| audio_card(a, now, offset))
            .collect(),
        Kind::Comic => list.comics.iter().map(comic_card).collect(),
        Kind::Opus => Vec::new(),
    };
    let opus: Vec<SpaceOpusCard> = list.opus.iter().map(opus_card).collect();
    let collections: Vec<SpaceOpusCollectionCard> = list
        .collection
        .iter()
        .flat_map(|c| &c.items)
        .map(|c| SpaceOpusCollectionCard {
            title: c.title.clone().unwrap_or_default().into(),
            sub_title: c.sub_title.clone().unwrap_or_default().into(),
            bottom_text: c.cover_bottom_text.clone().unwrap_or_default().into(),
            cover_url: thumb(c.cover.as_deref()).into(),
            ..SpaceOpusCollectionCard::default()
        })
        .collect();
    let ratios: Vec<Option<f64>> = list
        .opus
        .iter()
        .map(|o| o.cover.as_ref().map(|c| c.ratio))
        .collect();
    s.token = s.token.wrapping_add(1);
    sync_slots(&s.rows, rows, |a, b| {
        a.cover_url == b.cover_url && a.title == b.title
    });
    sync(&s.opus, opus, |a, b| {
        a.cover_url == b.cover_url && a.content == b.content
    });
    sync(&s.collections, collections, |a, b| {
        a.cover_url == b.cover_url && a.title == b.title
    });
    lay_out(s, &ratios);
    load_covers(s);
}

/// 换上新的一组卡。同一列表只是往后接时不整表替换（保留已贴的封面），
/// 否则整表换。
fn sync<T: Clone + 'static>(model: &VecModel<T>, cards: Vec<T>, same: impl Fn(&T, &T) -> bool) {
    let old = model.row_count();
    let same_prefix = old > 0
        && old <= cards.len()
        && (0..old).all(|r| model.row_data(r).is_some_and(|c| same(&c, &cards[r])));
    if same_prefix {
        for c in cards.into_iter().skip(old) {
            model.push(c);
        }
    } else {
        model.set_vec(cards);
    }
}

/// 同 [`sync`]，给虚拟化的网格（#938）。
fn sync_slots<T: Clone + 'static>(
    model: &SlotList<T>,
    cards: Vec<T>,
    same: impl Fn(&T, &T) -> bool,
) {
    let old = model.row_count();
    let same_prefix = old > 0
        && old <= cards.len()
        && (0..old).all(|r| model.row_data(r).is_some_and(|c| same(&c, &cards[r])));
    if same_prefix {
        model.extend(cards.into_iter().skip(old));
    } else {
        model.set_vec(cards);
    }
}

// ------------------------------------------------------------------ 瀑布流

/// 卡片外边距与间距（基线 `Style.safeSpace`）。
const GAP: f32 = 12.0;
/// 正文字号与行高（14px，约 1.4 倍）。
const FONT: f32 = 14.0;
const LINE_H: f32 = 20.0;
/// 无图时底部那行点赞（18 高 + 下边距 8）。
const LIKE_ROW: f32 = 26.0;

/// 一段文字按宽度大约占几行：全角字算一个字宽，其余算半个多。`max` 封顶。
/// 只用来排瀑布流——估多了卡片下面空一点，估少了正文提前省略，不会叠在一起。
fn estimate_lines(text: &str, width: f32, max: u32) -> u32 {
    if text.is_empty() || width <= 0.0 {
        return 0;
    }
    let mut lines = 0u32;
    for para in text.split('\n') {
        let w: f32 = para
            .chars()
            .map(|c| {
                if c == ' ' {
                    FONT * 0.3
                } else if (c as u32) >= 0x2E80 {
                    FONT
                } else {
                    FONT * 0.55
                }
            })
            .sum();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let n = (w / width).ceil().max(1.0) as u32;
        lines += n;
        if lines >= max {
            return max;
        }
    }
    lines.min(max)
}

/// 一张卡排好的位置与尺寸（逻辑像素）。
#[derive(Debug, Clone, Copy, PartialEq)]
struct Placed {
    x: f32,
    y: f32,
    w: f32,
    cover_h: f32,
    text_h: f32,
    h: f32,
}

/// 瀑布流（基线 `SliverMasonryGrid` + `maxCrossAxisExtent: smallCardWidth`）：
/// 列数按宽度取，每张放到当前最矮的那一列。`ratio` 为 `None` 表示没有封面。
/// 返回各张的位置与总高。
fn masonry(width: f32, card_max: f32, items: &[(Option<f64>, &str)]) -> (Vec<Placed>, f32) {
    let avail = (width - 2.0 * GAP).max(1.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let cols = ((avail / (card_max + GAP)).ceil() as usize).max(1);
    #[allow(clippy::cast_precision_loss)]
    let cell_w = (avail - GAP * (cols as f32 - 1.0)) / cols as f32;
    let mut heights = vec![0.0f32; cols];
    let placed = items
        .iter()
        .map(|(ratio, content)| {
            #[allow(clippy::cast_possible_truncation)]
            let cover_h = ratio.map_or(0.0, |r| cell_w * r as f32);
            let lines = estimate_lines(content, cell_w - 16.0, if ratio.is_some() { 4 } else { 6 });
            #[allow(clippy::cast_precision_loss)]
            let text_h = lines as f32 * LINE_H;
            let h = cover_h
                + if lines > 0 { text_h + 20.0 } else { 0.0 }
                + if ratio.is_none() { LIKE_ROW } else { 0.0 };
            let (col, top) = heights
                .iter()
                .copied()
                .enumerate()
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap_or((0, 0.0));
            #[allow(clippy::cast_precision_loss)]
            let x = GAP + col as f32 * (cell_w + GAP);
            heights[col] = top + h + GAP;
            Placed {
                x,
                y: top,
                w: cell_w,
                cover_h,
                text_h,
                h,
            }
        })
        .collect();
    let total = heights.iter().copied().fold(0.0f32, f32::max);
    (placed, (total - GAP).max(0.0))
}

/// 按最近一次的宽度把图文卡排好。
fn lay_out(s: &State, ratios: &[Option<f64>]) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    if s.width <= 0.0 {
        return;
    }
    let contents: Vec<SharedString> = (0..s.opus.row_count())
        .map(|r| s.opus.row_data(r).map(|c| c.content).unwrap_or_default())
        .collect();
    let items: Vec<(Option<f64>, &str)> = ratios
        .iter()
        .copied()
        .zip(contents.iter().map(SharedString::as_str))
        .collect();
    let (placed, total) = masonry(s.width, CARD_MAX_WIDTH, &items);
    for (r, p) in placed.iter().enumerate() {
        if let Some(mut c) = s.opus.row_data(r) {
            c.x = p.x;
            c.y = p.y;
            c.w = p.w;
            c.cover_h = p.cover_h;
            c.text_h = p.text_h;
            c.h = p.h;
            s.opus.set_row_data(r, c);
        }
    }
    app.global::<SpacePosts>().set_opus_h(total);
}

/// 小卡最宽（`Theme.card-max-width`，基线 `Pref.smallCardWidth` 默认值）。
const CARD_MAX_WIDTH: f32 = 240.0;

fn relayout(width: f32) {
    with_state(|s| {
        if (s.width - width).abs() < 0.5 {
            return;
        }
        s.width = width;
        let ratios: Vec<Option<f64>> = current_ref(s)
            .filter(|l| l.kind == Kind::Opus)
            .map(|l| {
                l.opus
                    .iter()
                    .map(|o| o.cover.as_ref().map(|c| c.ratio))
                    .collect()
            })
            .unwrap_or_default();
        if ratios.len() == s.opus.row_count() {
            lay_out(s, &ratios);
        }
    });
}

// ------------------------------------------------------------------ 封面

fn load_covers(s: &State) {
    let token = s.token;
    let urls = |n: usize, get: &dyn Fn(usize) -> Option<SharedString>| -> Vec<(usize, String)> {
        (0..n)
            .filter_map(|r| get(r).map(|u| (r, u.to_string())))
            .filter(|(_, u)| !u.is_empty())
            .collect()
    };
    let jobs: [(u8, Vec<(usize, String)>); 3] = [
        (
            0,
            urls(s.rows.row_count(), &|r| {
                s.rows
                    .row_data(r)
                    .filter(|c| c.cover.size().width == 0)
                    .map(|c| c.cover_url)
            }),
        ),
        (
            1,
            urls(s.opus.row_count(), &|r| {
                s.opus
                    .row_data(r)
                    .filter(|c| c.cover.size().width == 0)
                    .map(|c| c.cover_url)
            }),
        ),
        (
            2,
            urls(s.collections.row_count(), &|r| {
                s.collections
                    .row_data(r)
                    .filter(|c| c.cover.size().width == 0)
                    .map(|c| c.cover_url)
            }),
        ),
    ];
    for (which, list) in jobs {
        for (row, url) in list {
            // 缓存命中时直接贴：调用方正借着 STATE。
            if let Some(px) = s.covers.cached(&url) {
                put(s, which, row, &url, px);
                continue;
            }
            let covers = s.covers.clone();
            s.rt.spawn(async move {
                if let Some(px) = covers.load(&url).await {
                    let _ = slint::invoke_from_event_loop(move || {
                        with_state(|s| {
                            if s.token == token {
                                put(s, which, row, &url, px);
                            }
                        });
                    });
                }
            });
        }
    }
}

fn put(s: &State, which: u8, row: usize, url: &str, px: Pixels) {
    match which {
        0 => {
            if let Some(mut c) = s.rows.row_data(row)
                && c.cover_url.as_str() == url
            {
                c.cover = Image::from_rgba8(px);
                s.rows.set_row_data(row, c);
            }
        }
        1 => {
            if let Some(mut c) = s.opus.row_data(row)
                && c.cover_url.as_str() == url
            {
                c.cover = Image::from_rgba8(px);
                s.opus.set_row_data(row, c);
            }
        }
        _ => {
            if let Some(mut c) = s.collections.row_data(row)
                && c.cover_url.as_str() == url
            {
                c.cover = Image::from_rgba8(px);
                s.collections.set_row_data(row, c);
            }
        }
    }
}

// ------------------------------------------------------------------ 点击

fn clicked(i: i32) {
    let Ok(i) = usize::try_from(i) else {
        return;
    };
    let Some((kind, url)) = with_state(|s| {
        let list = current_ref(s)?;
        let url = match list.kind {
            Kind::Comic => space_rules::space_comic_url(list.comics.get(i)?.param.as_deref()),
            Kind::Article => list.articles.get(i)?.uri.clone(),
            Kind::Opus => list.opus.get(i)?.oid.map(|o| o.to_string()),
            Kind::Audio => None,
        };
        Some((list.kind, url))
    })
    .flatten() else {
        return;
    };
    match kind {
        // 专栏（#495）：基线 `PiliScheme.routePushFromUrl(uri)`。
        Kind::Article => crate::link::push_opt(url.as_deref()),
        // 图文（#495）：基线 `pushDynFromId`，评论区类型 12 再转图文页。
        Kind::Opus => {
            if let Some(id) = url {
                crate::dyn_detail::open_id(&id);
            }
        }
        Kind::Audio => {
            let item = with_state(|s| {
                let list = current_ref(s)?;
                list.audios.get(i).map(|a| (a.uid, a.id))
            })
            .flatten();
            if let Some((uid, id)) = item {
                crate::audio::open_member_audio(uid, id);
            }
        }
        Kind::Comic => {
            // 基线直接开内置网页（`Get.toNamed('/webview')`）。
            if let Some(url) = url {
                crate::link::webview(&url);
            }
        }
    }
}

/// 点文集区的第 `i` 个（#495，基线 `/articleList?id=`）。
fn open_collection(i: i32) {
    let id = with_state(|s| {
        let list = current_ref(s)?;
        list.collection
            .as_ref()?
            .items
            .get(usize::try_from(i).ok()?)?
            .collection_id
    })
    .flatten();
    if let Some(id) = id {
        crate::article::open_list(&id.to_string());
    }
}

fn toggle_collection() {
    with_state(|s| {
        if let Some(list) = current(s) {
            list.expanded = !list.expanded;
            publish(s, false);
        }
    });
}

fn set_filter_open(open: bool) {
    if let Some(app) = with_state(|s| s.window.upgrade()).flatten() {
        app.global::<SpacePosts>().set_filter_open(open);
    }
}

/// 选第 `i` 个筛选项：与当前相同就什么都不做，否则换筛选从头取（基线
/// `type.value = e; onReload()`）。
fn pick_filter(i: i32) {
    let changed = with_state(|s| {
        let list = current(s)?;
        let f = list.filters.get(usize::try_from(i).ok()?)?.clone();
        if space_rules::space_tab_filter_same(&f, &list.filter) {
            return Some(false);
        }
        list.filter = f;
        // 换筛选：清空重取（基线 `onReload` 把列表打回加载中）。
        list.opus.clear();
        list.collection = None;
        list.phase = FeedPhase::Loading;
        publish(s, true);
        Some(true)
    })
    .flatten();
    if changed.is_some() {
        set_filter_open(false);
    }
    if changed == Some(true) {
        load(true);
    }
}

// ------------------------------------------------------------------ 调试

/// `KK_NAV` 的 `space-posts…`（`rest` 是去掉 `space-posts` 之后的部分）。
pub fn debug_run(rest: &str) -> bool {
    if let Some(n) = rest.strip_prefix("-open=").and_then(|n| n.parse().ok()) {
        clicked(n);
    } else if let Some(n) = rest
        .strip_prefix("-filter-pick=")
        .and_then(|n| n.parse().ok())
    {
        pick_filter(n);
    } else if let Some(n) = rest
        .strip_prefix("-collection-open=")
        .and_then(|n| n.parse().ok())
    {
        open_collection(n);
    } else {
        match rest {
            "-collection" => toggle_collection(),
            "-filter" => set_filter_open(true),
            "-play" => play_all(),
            "-more" => load_more(),
            _ => return false,
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params_map_to_kinds() {
        assert_eq!(kind_of("article"), Some(Kind::Article));
        assert_eq!(kind_of("opus"), Some(Kind::Opus));
        assert_eq!(kind_of("audio"), Some(Kind::Audio));
        assert_eq!(kind_of("comic"), Some(Kind::Comic));
        assert_eq!(kind_of("video"), None);
    }

    #[test]
    fn lines_are_capped_and_wrap_by_width() {
        assert_eq!(estimate_lines("", 100.0, 4), 0);
        // 10 个全角字 = 140px，宽 100 → 两行。
        assert_eq!(estimate_lines("一二三四五六七八九十", 100.0, 4), 2);
        assert_eq!(estimate_lines("a\nb\nc\nd\ne\nf", 100.0, 4), 4);
        assert_eq!(estimate_lines("a\nb", 100.0, 6), 2);
    }

    #[test]
    fn masonry_fills_the_shortest_column() {
        // 宽 528：可用 504，(504 / 252).ceil() = 2 列，每列 246。
        let items = [(Some(1.0), ""), (Some(2.0), ""), (Some(1.0), "")];
        let (p, total) = masonry(528.0, 240.0, &items);
        assert_eq!(p.len(), 3);
        assert!((p[0].w - 246.0).abs() < 0.01);
        assert!((p[0].x - 12.0).abs() < 0.01);
        assert!((p[1].x - 270.0).abs() < 0.01);
        // 第三张落到较矮的第一列，在第一张下面。
        assert!((p[2].x - 12.0).abs() < 0.01);
        assert!((p[2].y - (246.0 + 12.0)).abs() < 0.01);
        // 第一列 246 + 12 + 246，第二列 492。
        assert!((total - 504.0).abs() < 0.01);
    }

    #[test]
    fn card_without_cover_gets_like_row() {
        let (p, _) = masonry(300.0, 240.0, &[(None, "一")]);
        assert!(p[0].cover_h.abs() < 0.01);
        assert!((p[0].h - (LINE_H + 20.0 + LIKE_ROW)).abs() < 0.01);
    }

    #[test]
    fn audio_card_puts_stats_last() {
        let a = SpaceAudioItem {
            title: Some("t".into()),
            ctime: Some(0),
            play: Some(12),
            comment: Some(3),
            ..SpaceAudioItem::default()
        };
        let c = audio_card(&a, 0, 0);
        assert_eq!(c.line2.as_str(), "12播放  3评论");
        let a = SpaceAudioItem {
            play: None,
            comment: None,
            ..a
        };
        assert_eq!(audio_card(&a, 0, 0).line1.as_str(), "");
    }
}
