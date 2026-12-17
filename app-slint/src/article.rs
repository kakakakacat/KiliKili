//! 图文 / 专栏详情页与文集页（#495，EPIC #353 模块 7）。
//!
//! 对应基线 `ArticlePage` / `ArticleController`（`v0.1.0:lib/pages/article/*`）与
//! `ArticleListPage`（`v0.1.0:lib/pages/article_list/*`）。规则都在 `bili_domain::article`：
//! 正文块、字号、颜色对比度、点开去哪、走哪条接口、收藏 / 点赞的写法、何时
//! 上报历史；这里只管什么时候取、怎么摆。
//!
//! - **打开**：[`open`] 按（种类, id）。专栏先探一次 `/read/cv{id}/` 的跳转，
//!   被重定向到图文就改走图文（`read_probe_url` / `redirect_opus_id`）；图文详情
//!   带 `fallback` 时改走专栏。返回栈记（种类, id），返回时从缓存的最近几篇
//!   重摆，没缓存就重取。
//! - **正文**：每块一行 `ArticleRow`；文字类块（正文、引用、小标题、列表）用
//!   评论的行内排版 `ReplyText`（#384，表情、链接、颜色、斜体、删除线、对齐）。
//!   段内字号不一时整段取最大的那个（与基线逐段落字号的差别）。代码块不做语法
//!   高亮、公式显示 LaTeX 源码、富文本节点不画前面的小图标——都列在 PR 的差异里。
//! - **计数**：图文自带 `module_stat` 就用它，否则（以及专栏）补拉
//!   `/x/article/viewinfo`（`stat_from_info`）。底栏转发（转发面板随 #497，先提示）、
//!   收藏（`fav_plan`）、评论（滚到评论区）、点赞（`like_up`，用动态 id）。
//! - **评论**：复用 `reply.rs`，评论区是详情给的（类型, id），专栏是 12 + cv 号。
//! - **历史**：正文取到后按 `should_report_history`（记录观看的账号已登录、没
//!   暂停历史）上报一次，业务类型 `HISTORY_TYPE`，不重试。
//! - **看大图**：大图页还没迁到 Slint，点图片先提示（同评论配图）。
//!
//! 文集页（页号 [`LIST_PAGE`]）：`dynamic::fetch_article_list`，点一篇按
//! `list_item_target`。
//!
//! 调试（`KK_NAV`）：`article=opus:<id>` / `article=read:<cv>` 打开，
//! `article-list=<id>` 打开文集，`article-list-open=n` 点文集第 n 篇，
//! `article-tap=n` 点正文第 n 行，`article-action=k` 底栏第 k 个按钮。

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::{display_format, image_url};
use bili_domain::article::{
    self, ArticleBlock, ArticleBlockKind, ArticleKind, ArticleLinkCard, ArticleNode,
    ArticleNodeKind, ArticlePic, ArticleTap, ArticleTapKind, LinkCardKind, OpusCollection,
};
use bili_domain::dyn_card::{DynBlocked, DynCount, DynStat};
use bili_domain::dynamic::ArticleList;
use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::im_share;
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::{Covers, Pixels};
use crate::reply_text::{self, Span, SpanStyle};
use crate::session::Session;
use crate::slots::SlotList;
use crate::store::Store;
use crate::{
    AppWindow, ArticleCardRow, ArticleFeed, ArticleListFeed, ArticlePicRow, ArticleRow, FeedPhase,
    ReplyPicture, SpaceHomeCard,
};

/// 详情页页号（`app.slint` 的 `page`）。
pub const ARTICLE_PAGE: i32 = 41;
/// 文集页一行的高：卡片 98 加行间 10（`article_page.slint` 的 `ArticleListPage`）。
const LIST_ROW_HEIGHT: f32 = 108.0;
/// 可见区上下各多摆多远（#938）。
const LIST_OVERSCAN: f32 = 400.0;
/// 文集页页号。
pub const LIST_PAGE: i32 = 42;

/// 接口串（账号表的键，基线 `Api.*`）。
const OPUS_API: &str = "/x/polymer/web-dynamic/v1/opus/detail";
const VIEW_API: &str = "/x/article/view";
const INFO_API: &str = "/x/article/viewinfo";
const LIST_API: &str = "/x/article/list/web/articles";
const HISTORY_API: &str = "/x/v2/history/report";
const THUMB_REFERER: &str = "https://t.bilibili.com";

/// 观看历史暂停的存储键（同 `history.rs`）。
const HISTORY_PAUSE_KEY: &str = bili_domain::settings::keys::HISTORY_PAUSE;

/// 返回时重摆用的缓存篇数。
const CACHE: usize = 8;

/// 正文图片的缩略图质量（基线 `thumbnailUrl(url, 60)`）。
const PIC_QUALITY: u32 = 60;
/// 头像、封面、表情的缩略图质量。
const QUALITY: u32 = image_url::DEFAULT_QUALITY;

/// 当前主题的底色（`theme.slint` 的 `surface`），作者指定的文字颜色要和它比
/// 对比度（`color_readable`）。
const SURFACE_LIGHT: u32 = 0xFFFF_F8F8;
const SURFACE_DARK: u32 = 0xFF19_1113;

/// 表情边长基准（基线 `20 × size`）。
const EMOTE_UNIT: f64 = 20.0;

/// 块间距（基线 `SizedBox(height: 10)`）。
const GAP: f32 = 10.0;

/// 取回来的一篇。
#[derive(Debug, Clone)]
struct Loaded {
    /// 打开时用的（种类, id），返回栈按它认。
    key: (ArticleKind, String),
    /// 实际走的（跳转 / fallback 之后）。
    kind: ArticleKind,
    id: String,
    title: Option<String>,
    author_mid: Option<i64>,
    author_name: Option<String>,
    author_face: Option<String>,
    pub_ts: Option<i64>,
    top_pics: Vec<ArticlePic>,
    blocks: Option<Vec<ArticleBlock>>,
    blocked: Option<DynBlocked>,
    collection: Option<OpusCollection>,
    comment_type: i64,
    comment_id: i64,
    /// 点赞用的动态 id（图文 `id_str`、专栏 `dyn_id_str`）。
    dyn_id: Option<String>,
    stat: Option<DynStat>,
    /// 分享至消息的封面（基线 `summary.cover`：专栏正文或专栏信息的第一张原图）。
    cover: Option<String>,
}

/// 正文里可点的东西。
#[derive(Debug, Clone)]
enum Tap {
    Open(ArticleTap),
    /// 商品卡、`items` 形态列表里的链接：通用链接路由。
    Url(String),
    /// 看大图（还没迁）。
    Picture,
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    store: Rc<Store>,
    generation: u64,
    /// 当前这篇（取到之前是 `None`）。
    current: Option<Loaded>,
    /// 正在取的（种类, id）。
    pending: Option<(ArticleKind, String)>,
    cache: Vec<Loaded>,
    scroll_token: i32,
    rows: Rc<VecModel<ArticleRow>>,
    top_pics: Rc<VecModel<ArticlePicRow>>,
    /// `kk:N` → 去处。
    links: Vec<Tap>,
    /// 第 n 行整行点开去哪。
    row_taps: Vec<Option<Tap>>,
    /// 第 n 行长按「复制全部 / 自由复制」的字（#726，`bili_domain::copy_text::article_block`）。
    row_copy: Vec<Option<String>>,
    images_loading: HashSet<String>,
    busy: bool,

    list_id: String,
    list_generation: u64,
    list: Option<ArticleList>,
    /// 文集的篇目，界面只实例化可见区附近的几行（#938）。
    list_items: Rc<SlotList<SpaceHomeCard>>,
    list_face_url: String,
    list_cover_url: String,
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

fn window() -> Option<AppWindow> {
    with_state(|s| s.window.upgrade()).flatten()
}

fn toast(text: &str) {
    if let Some(app) = window() {
        crate::toast::show(&app, text, false);
    }
}

pub fn install(
    app: &AppWindow,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    store: Rc<Store>,
) {
    let rows = Rc::new(VecModel::<ArticleRow>::default());
    let top_pics = Rc::new(VecModel::<ArticlePicRow>::default());
    let weak = app.as_weak();
    let list_items = Rc::new(SlotList::new(
        virtual_list::Config {
            sizing: virtual_list::Sizing::Fixed(LIST_ROW_HEIGHT),
            lanes: 1,
            spacing: 0.,
            cross_spacing: 0.,
            overscan: LIST_OVERSCAN,
        },
        1,
        |_| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<ArticleListFeed>().set_slot_extent(extent);
            }
        },
    ));
    let ui = app.global::<ArticleFeed>();
    ui.set_rows(ModelRc::from(rows.clone()));
    ui.set_top_pics(ModelRc::from(top_pics.clone()));
    ui.on_retry(retry);
    ui.on_open_author(open_author);
    ui.on_open_collection(open_collection);
    ui.on_link(|url| link(url.as_str()));
    ui.on_tap_row(tap_row);
    ui.on_tap_top(|_| toast("「看大图」还没迁移到这个版本"));
    ui.on_action(action);
    ui.on_menu(menu);
    ui.on_copy_row(copy_row);
    let list = app.global::<ArticleListFeed>();
    list.set_items(list_items.source());
    list.set_slots(list_items.rows(0));
    list.set_spots(list_items.spots(0));
    // 不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    let slots = list_items.clone();
    list.on_arrange(move |view, fresh| slots.arrange(&view, fresh));
    list.on_retry(|| {
        if let Some(id) = with_state(|s| s.list_id.clone()) {
            load_list(&id);
        }
    });
    list.on_open(open_list_item);
    list.on_open_author(|| {
        let mid = with_state(|s| s.list.as_ref().and_then(|l| l.author_mid)).flatten();
        if let Some(mid) = mid {
            crate::nav::open_space(mid);
        }
    });
    list.on_browser(|| {
        let id = with_state(|s| s.list_id.clone()).unwrap_or_default();
        if !id.is_empty() {
            // 基线 `PageUtils.inAppWebview`。
            crate::link::in_app_webview(&article::article_list_url(&id));
        }
    });
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        store,
        generation: 0,
        current: None,
        pending: None,
        cache: Vec::new(),
        scroll_token: 0,
        rows,
        top_pics,
        links: Vec::new(),
        row_taps: Vec::new(),
        row_copy: Vec::new(),
        images_loading: HashSet::new(),
        busy: false,
        list_id: String::new(),
        list_generation: 0,
        list: None,
        list_items,
        list_face_url: String::new(),
        list_cover_url: String::new(),
    }));
}

// ─────────────────────────── 打开与返回 ───────────────────────────

/// 打开一篇（基线 `ArticlePage.toArticlePage`）。
pub fn open(kind: ArticleKind, id: &str) {
    let id = id.trim();
    if id.is_empty() {
        return;
    }
    crate::nav::open_article(kind, id);
    show_or_fetch(kind, id, true);
}

/// 动态详情按 id 取回来发现是图文（评论区类型 12）：把栈顶那条动态换成图文页
/// （基线 `pushDynFromId` 直接进图文页）。
pub fn replace_dyn(id: &str) {
    crate::nav::replace_with_article(ArticleKind::Opus, id);
    show_or_fetch(ArticleKind::Opus, id, true);
}

/// 当前这篇打开时用的 id（基线 `Get.parameters['id']`；「保存评论」卡片的
/// 来源，#659）。还没摆出来时为 `None`。
pub fn current_id() -> Option<String> {
    with_state(|s| s.current.as_ref().map(|c| c.key.1.clone())).flatten()
}

/// 返回栈回到这一篇。
pub fn restore(kind: ArticleKind, id: &str) {
    show_or_fetch(kind, id, false);
}

fn show_or_fetch(kind: ArticleKind, id: &str, fresh: bool) {
    let key = (kind, id.to_owned());
    let hit = with_state(|s| {
        // 离开当前这篇前记进缓存（点赞、收藏改过之后的样子）。
        if let Some(cur) = s.current.clone() {
            remember(s, cur);
        }
        s.cache.iter().find(|c| c.key == key).cloned()
    })
    .flatten();
    match hit {
        Some(loaded) => show(loaded, fresh),
        None => fetch(kind, id),
    }
}

fn remember(s: &mut State, loaded: Loaded) {
    s.cache.retain(|c| c.key != loaded.key);
    s.cache.push(loaded);
    if s.cache.len() > CACHE {
        s.cache.remove(0);
    }
}

fn fetch(kind: ArticleKind, id: &str) {
    let Some((generation, rt, session)) = with_state(|s| {
        s.generation += 1;
        s.current = None;
        s.pending = Some((kind, id.to_owned()));
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<ArticleFeed>();
            ui.set_phase(FeedPhase::Loading);
        }
        (s.generation, s.rt.clone(), s.session.clone())
    }) else {
        return;
    };
    // 评论区先清掉，别露出上一篇的。
    crate::reply::unavailable("", "");
    let id = id.to_owned();
    rt.spawn(async move {
        let result = load(&session, kind, id).await;
        let _ = slint::invoke_from_event_loop(move || loaded(generation, result));
    });
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0)
}

/// 专栏先探跳转（基线 `UrlUtils.parseRedirectUrl`：匿名 HEAD、不跟随跳转，
/// 读 `location`）。探失败当没有跳转。
async fn probe_opus(cv_id: &str) -> Option<String> {
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .ok()?;
    let url = article::read_probe_url(cv_id);
    let resp = client.head(&url).send().await.ok()?;
    if !resp.status().is_redirection() {
        return None;
    }
    let location = resp.headers().get("location")?.to_str().ok()?;
    let absolute = reqwest::Url::parse(&url).ok()?.join(location).ok()?;
    article::redirect_opus_id(absolute.as_str())
}

/// 取一篇：正文、作者、计数。
async fn load(session: &Session, kind: ArticleKind, id: String) -> Result<Loaded, DomainError> {
    let anon = session.get().await;
    let mixin = anon
        .mixin_key
        .clone()
        .ok_or_else(|| DomainError::new(ErrorKind::Network, "WBI 签名密钥获取失败"))?;
    let wts = now_secs();
    let transport = ReqwestTransport::new(TransportConfig::default());
    let key = (kind, id.clone());
    let (mut kind, mut id) = (kind, id);
    if kind == ArticleKind::Read
        && let Some(opus) = probe_opus(&id).await
    {
        kind = ArticleKind::Opus;
        id = opus;
    }
    let mut loaded = None;
    if kind == ArticleKind::Opus {
        let ctx = session.context(&anon, OPUS_API);
        let (d, _) =
            bili_api::article::fetch_opus_detail(&transport, &ctx, &id, &mixin, wts).await?;
        if let Some(fallback) = d.fallback_id.clone() {
            kind = ArticleKind::Read;
            id = fallback;
        } else {
            let author = d.author.clone().unwrap_or_default();
            loaded = Some(Loaded {
                key: key.clone(),
                kind,
                id: id.clone(),
                title: d.title,
                author_mid: author.mid,
                author_name: author.name,
                author_face: author.face,
                pub_ts: author.pub_ts,
                top_pics: d.top_pics,
                blocks: d.blocks,
                blocked: d.blocked,
                collection: d.collection,
                comment_type: d.comment_type.unwrap_or_else(|| kind.reply_type()),
                comment_id: d.comment_id.unwrap_or(0),
                dyn_id: d.id_str,
                stat: d.stat,
                cover: None,
            });
        }
    }
    let mut loaded = match loaded {
        Some(l) => l,
        None => {
            let ctx = session.context(&anon, VIEW_API);
            let v =
                bili_api::article::fetch_article_view(&transport, &ctx, &id, &mixin, wts).await?;
            Loaded {
                key,
                kind,
                comment_type: kind.reply_type(),
                comment_id: id.parse().unwrap_or(0),
                id,
                title: v.title,
                author_mid: v.author_mid,
                author_name: v.author_name,
                author_face: v.author_face,
                pub_ts: v.publish_time,
                top_pics: Vec::new(),
                blocks: v.blocks,
                blocked: None,
                collection: None,
                dyn_id: v.dyn_id_str,
                stat: None,
                cover: v.origin_image_urls.into_iter().next(),
            }
        }
    };
    // 计数：图文没带 `module_stat`、专栏，都补拉专栏信息（失败只是没有底栏）。
    if article::needs_article_info(true, loaded.stat.is_some()) && loaded.comment_id > 0 {
        let ctx = session.context(&anon, INFO_API);
        if let Ok(info) = bili_api::dynamic::fetch_article_info(
            &transport,
            &ctx,
            &loaded.comment_id.to_string(),
            &mixin,
            wts,
        )
        .await
        {
            loaded.stat = Some(article::stat_from_info(&info));
            if loaded.title.is_none() {
                loaded.title = info.title;
            }
            if loaded.cover.is_none() {
                loaded.cover = info.origin_image_urls.into_iter().next();
            }
        }
    }
    Ok(loaded)
}

fn loaded(generation: u64, result: Result<Loaded, DomainError>) {
    let current = with_state(|s| s.generation == generation).unwrap_or(false);
    if !current {
        return;
    }
    match result {
        Ok(l) => {
            report_history(&l);
            show(l, true);
        }
        Err(e) => {
            if let Some(app) = window() {
                let ui = app.global::<ArticleFeed>();
                ui.set_error(e.detail().into());
                ui.set_phase(FeedPhase::Error);
            }
        }
    }
}

/// 阅读历史上报（基线 `_queryContent` 末尾）：不重试（ADR-013 上报类例外）。
fn report_history(l: &Loaded) {
    let Some((rt, session, paused)) = with_state(|s| {
        (
            s.rt.clone(),
            s.session.clone(),
            s.store.settings().bool(HISTORY_PAUSE_KEY),
        )
    }) else {
        return;
    };
    let account = session.account_for(HISTORY_API);
    if !article::should_report_history(true, account.is_some(), paused) || l.comment_id <= 0 {
        return;
    }
    let Some(ctx) = account
        .as_ref()
        .and_then(bili_api::account_request::web_context)
    else {
        return;
    };
    let aid = l.comment_id;
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig {
            retry_count: 0,
            ..TransportConfig::default()
        });
        let req =
            bili_api::video_write::history_report_request(aid, i64::from(article::HISTORY_TYPE));
        if let Err(e) = bili_api::video_write::send_write(&transport, &ctx, &req).await {
            eprintln!("[article] 历史上报失败：{}", e.detail());
        }
    });
}

/// 摆出一篇。`fresh`：新打开（滚回顶部）。
fn show(l: Loaded, fresh: bool) {
    let up_mid = l.author_mid.unwrap_or(0);
    let comment_count = count_text(l.stat.as_ref().and_then(|s| s.comment.as_ref()), "");
    let target = crate::reply::Target {
        oid: l.comment_id,
        kind: l.comment_type,
    };
    with_state(|s| {
        s.generation += 1;
        s.pending = None;
        s.current = Some(l.clone());
        remember(s, l.clone());
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let ui = app.global::<ArticleFeed>();
        // 动态设置「动态/专栏详情页展示底部操作栏」（#621，基线 `showDynActionBar`）。
        ui.set_show_action_bar(crate::store::current_settings().bool("showDynActionBar"));
        ui.set_title(l.title.clone().unwrap_or_default().into());
        ui.set_author_name(l.author_name.clone().unwrap_or_default().into());
        let face = thumb(l.author_face.as_deref().unwrap_or_default());
        ui.set_author_face(cached(&s.covers, &face));
        let (_, off) = crate_clock();
        ui.set_pub_time(
            l.pub_ts
                .map(|t| display_format::full_date(t, off))
                .unwrap_or_default()
                .into(),
        );
        ui.set_has_collection(l.collection.is_some());
        if let Some(c) = &l.collection {
            ui.set_collection_title(c.title.clone().unwrap_or_default().into());
            ui.set_collection_meta(
                format!(
                    "{} · {}",
                    c.name.as_deref().unwrap_or_default(),
                    c.count.as_deref().unwrap_or_default()
                )
                .into(),
            );
        }
        s.top_pics.set_vec(
            l.top_pics
                .iter()
                .map(|p| pic_row(&s.covers, p))
                .collect::<Vec<_>>(),
        );
        if fresh {
            ui.set_top_index(0);
        }
        build_rows(s, &l);
        publish_stat(&ui, l.stat.as_ref());
        ui.set_can_share_msg(im_share::article_can_share(
            l.comment_type,
            l.stat.is_some(),
            l.blocked.is_some(),
        ));
        if fresh {
            s.scroll_token = s.scroll_token.wrapping_add(1);
            ui.set_scroll_token(s.scroll_token);
        }
        ui.set_phase(FeedPhase::Ready);
        load_images(s, face);
    });
    if target.oid > 0 {
        crate::reply::open(target, up_mid, None, None, &comment_count, true);
    } else {
        crate::reply::unavailable("这篇没有评论区", &comment_count);
    }
}

fn crate_clock() -> (i64, i64) {
    let now = chrono::Local::now();
    (now.timestamp(), i64::from(now.offset().local_minus_utc()))
}

/// 底栏数字：有计数写数，没有写按钮名（基线 `textIconButton`）。
fn count_text(c: Option<&DynCount>, label: &str) -> String {
    c.and_then(|c| c.count)
        .map_or_else(|| label.to_owned(), display_format::count)
}

fn publish_stat(ui: &ArticleFeed<'_>, stat: Option<&DynStat>) {
    ui.set_has_stat(stat.is_some());
    let Some(st) = stat else {
        return;
    };
    ui.set_forward(count_text(st.forward.as_ref(), "转发").into());
    ui.set_favorite(count_text(st.favorite.as_ref(), "收藏").into());
    ui.set_comment(count_text(st.comment.as_ref(), "评论").into());
    ui.set_like(count_text(st.like.as_ref(), "点赞").into());
    ui.set_favorited(st.favorite.as_ref().and_then(|f| f.status).unwrap_or(false));
    ui.set_liked(st.like.as_ref().and_then(|f| f.status).unwrap_or(false));
}

fn retry() {
    let Some((pending, current)) =
        with_state(|s| (s.pending.clone(), s.current.as_ref().map(|c| c.key.clone())))
    else {
        return;
    };
    if let Some((kind, id)) = pending {
        fetch(kind, &id);
    } else if let Some((kind, id)) = current {
        // 刷新：丢掉缓存重取。
        with_state(|s| s.cache.retain(|c| c.key != (kind, id.clone())));
        fetch(kind, &id);
    }
}

// ─────────────────────────── 正文 → 行 ───────────────────────────

fn thumb(url: &str) -> String {
    if url.is_empty() {
        String::new()
    } else {
        image_url::thumbnail(url, QUALITY)
    }
}

fn pic_thumb(url: &str) -> String {
    if url.is_empty() {
        String::new()
    } else {
        image_url::thumbnail(url, PIC_QUALITY)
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

#[allow(clippy::cast_possible_truncation)]
fn dim(v: Option<f64>) -> f32 {
    v.filter(|v| *v > 0.0).map_or(0.0, |v| v as f32)
}

fn pic_row(covers: &Covers, p: &ArticlePic) -> ArticlePicRow {
    let url = pic_thumb(&p.url);
    ArticlePicRow {
        image: cached(covers, &url),
        url: url.into(),
        w: dim(p.width),
        h: dim(p.height),
        long: p.is_long_pic,
    }
}

fn empty_row(kind: i32, gap: f32) -> ArticleRow {
    ArticleRow {
        kind,
        gap,
        font_size: 16.0,
        spans: ModelRc::default(),
        pics: ModelRc::default(),
        ..ArticleRow::default()
    }
}

/// 作者给的颜色：在浅 / 深两种底色上分别判看不看得清，看不清就用默认色。
/// 深色主题优先用作者给的深色配色（`dark_color`，#1002），没给再用浅色那个。
fn node_style(n: &ArticleNode) -> SpanStyle {
    let pick = |c: Option<u32>, surface| c.filter(|c| article::color_readable(*c, surface));
    SpanStyle {
        color: pick(n.color, SURFACE_LIGHT),
        dark_color: pick(n.dark_color.or(n.color), SURFACE_DARK),
        italic: n.italic,
        strike: n.strikethrough,
    }
}

/// 一段的节点 → 行内片段。`plain`：`items` 形态列表（富文本只画文字 + 链接）。
fn spans_of(s: &mut State, nodes: &[ArticleNode], plain: bool, out: &mut Vec<Span>) {
    for n in nodes {
        match n.kind {
            ArticleNodeKind::Emoji => {
                let url = thumb(n.emoji_url.as_deref().unwrap_or_default());
                if url.is_empty() {
                    out.push(Span {
                        text: n.text.clone(),
                        ..Span::default()
                    });
                } else {
                    #[allow(clippy::cast_possible_truncation)]
                    let size = (EMOTE_UNIT * n.emoji_size.max(0.0)) as f32;
                    out.push(Span::emote(url, size));
                }
            }
            ArticleNodeKind::Formula => out.push(Span {
                text: n.text.clone(),
                style: node_style(n),
                ..Span::default()
            }),
            ArticleNodeKind::Word => out.push(Span {
                text: n.text.clone(),
                bold: n.bold,
                style: node_style(n),
                ..Span::default()
            }),
            ArticleNodeKind::Rich if plain => {
                let url = n.jump_url.clone().filter(|u| !u.is_empty());
                match url {
                    Some(u) => {
                        s.links.push(Tap::Url(u));
                        out.push(Span {
                            text: format!("\u{1F517}{}", n.text),
                            link: format!("kk:{}", s.links.len() - 1),
                            ..Span::default()
                        });
                    }
                    None => out.push(Span {
                        text: n.text.clone(),
                        ..Span::default()
                    }),
                }
            }
            ArticleNodeKind::Rich => {
                // 基线：`RICH_TEXT_NODE_TYPE_TEXT` 不上色；老专栏的 `<a>`
                // （没有 rich_type）上色可点。
                let is_rich = n.rich_type.as_deref() != Some("RICH_TEXT_NODE_TYPE_TEXT");
                let style = SpanStyle {
                    italic: n.italic,
                    strike: n.strikethrough,
                    ..SpanStyle::default()
                };
                match n.tap.clone() {
                    Some(tap) if is_rich => {
                        s.links.push(Tap::Open(tap));
                        out.push(Span {
                            text: n.text.clone(),
                            link: format!("kk:{}", s.links.len() - 1),
                            bold: n.bold,
                            style,
                            ..Span::default()
                        });
                    }
                    _ => out.push(Span {
                        text: n.text.clone(),
                        bold: n.bold,
                        style,
                        ..Span::default()
                    }),
                }
            }
        }
    }
}

/// 一段的字号：节点里最大的那个（表情不算），没有文字时 16。
#[allow(clippy::cast_possible_truncation)]
fn font_size(nodes: &[ArticleNode]) -> f32 {
    nodes
        .iter()
        .filter(|n| n.kind != ArticleNodeKind::Emoji && n.font_size > 0.0)
        .map(|n| n.font_size as f32)
        .fold(0.0, f32::max)
        .max(if nodes.is_empty() { 16.0 } else { 0.0 })
        .max(1.0)
}

fn text_row(s: &mut State, kind: i32, gap: f32, align: i64, nodes: &[ArticleNode]) -> ArticleRow {
    let mut spans = Vec::new();
    spans_of(s, nodes, false, &mut spans);
    let covers = s.covers.clone();
    ArticleRow {
        align: i32::try_from(align).unwrap_or(0),
        font_size: font_size(nodes),
        spans: reply_text::model_with_images(spans, |u| covers.cached(u).map(Image::from_rgba8)),
        ..empty_row(kind, gap)
    }
}

fn build_rows(s: &mut State, l: &Loaded) {
    s.links.clear();
    s.row_taps.clear();
    let mut rows: Vec<ArticleRow> = Vec::new();
    let mut taps: Vec<Option<Tap>> = Vec::new();
    let mut copies: Vec<Option<String>> = Vec::new();
    match &l.blocks {
        Some(blocks) => {
            for b in blocks {
                let gap = if rows.is_empty() { 0.0 } else { GAP };
                block_rows(s, b, gap, &mut rows, &mut taps);
                // 一段可能摆成好几行（链接卡）：可复制的段落都只占一行，其余为 `None`。
                let text = bili_domain::copy_text::article_block(b);
                copies.resize(rows.len(), text);
            }
        }
        None => {
            // 基线：图文没有正文画 `MODULE_TYPE_BLOCKED`，都没有画「NULL」。
            let text = l.blocked.as_ref().map_or_else(
                || "NULL".to_owned(),
                |b| {
                    [b.title.as_deref(), b.hint_message.as_deref()]
                        .into_iter()
                        .flatten()
                        .filter(|t| !t.is_empty())
                        .collect::<Vec<_>>()
                        .join("\n")
                },
            );
            rows.push(ArticleRow {
                text: text.into(),
                ..empty_row(11, 0.0)
            });
            taps.push(None);
        }
    }
    s.row_taps = taps;
    copies.resize(rows.len(), None);
    s.row_copy = copies;
    s.rows.set_vec(rows);
}

fn block_rows(
    s: &mut State,
    b: &ArticleBlock,
    gap: f32,
    rows: &mut Vec<ArticleRow>,
    taps: &mut Vec<Option<Tap>>,
) {
    match b.kind {
        ArticleBlockKind::Text => {
            rows.push(text_row(s, 0, gap, b.align, &b.nodes));
            taps.push(None);
        }
        ArticleBlockKind::Quote => {
            rows.push(text_row(s, 1, gap, b.align, &b.nodes));
            taps.push(None);
        }
        ArticleBlockKind::Heading if !b.nodes.is_empty() => {
            rows.push(text_row(s, 2, gap, 0, &b.nodes));
            taps.push(None);
        }
        ArticleBlockKind::Pic if b.pics.len() == 1 => {
            let p = &b.pics[0];
            rows.push(ArticleRow {
                pic: pic_row(&s.covers, p),
                tappable: b.tap.is_some(),
                ..empty_row(4, gap)
            });
            taps.push(Some(b.tap.clone().map_or(Tap::Picture, Tap::Open)));
        }
        ArticleBlockKind::Pic if !b.pics.is_empty() => {
            let pics: Vec<ReplyPicture> = b
                .pics
                .iter()
                .map(|p| {
                    let url: SharedString = pic_thumb(&p.url).into();
                    let d = |v: Option<f64>| {
                        let v = dim(v);
                        if v > 0.0 { v } else { 1.0 }
                    };
                    ReplyPicture {
                        image: cached(&s.covers, &url),
                        gif: bili_core::image_url::is_gif(&url),
                        url,
                        w: d(p.width),
                        h: d(p.height),
                    }
                })
                .collect();
            rows.push(ArticleRow {
                pics: ModelRc::new(VecModel::from(pics)),
                ..empty_row(5, gap)
            });
            taps.push(Some(Tap::Picture));
        }
        ArticleBlockKind::Line => {
            match b.pics.first() {
                Some(p) => rows.push(ArticleRow {
                    pic: pic_row(&s.covers, p),
                    ..empty_row(7, gap)
                }),
                None => rows.push(empty_row(6, gap)),
            }
            taps.push(None);
        }
        ArticleBlockKind::List if !b.list_items.is_empty() => {
            // 基线：一段 Text.rich，每项前一个圆点，项之间换行。
            let mut spans = Vec::new();
            let mut sizes = Vec::new();
            for (i, item) in b.list_items.iter().enumerate() {
                if i > 0 {
                    spans.push(Span {
                        text: "\n".into(),
                        ..Span::default()
                    });
                }
                spans.push(Span {
                    text: "• ".into(),
                    ..Span::default()
                });
                spans_of(s, &item.nodes, b.list_plain, &mut spans);
                sizes.extend(item.nodes.iter().cloned());
            }
            let covers = s.covers.clone();
            rows.push(ArticleRow {
                font_size: font_size(&sizes),
                spans: reply_text::model_with_images(spans, |u| {
                    covers.cached(u).map(Image::from_rgba8)
                }),
                ..empty_row(3, gap)
            });
            taps.push(None);
        }
        ArticleBlockKind::LinkCard if b.link_card.is_some() => {
            if let Some(card) = &b.link_card {
                card_rows(s, card, gap, rows, taps);
            }
        }
        ArticleBlockKind::Code if b.code.is_some() => {
            rows.push(ArticleRow {
                text: b
                    .code
                    .as_ref()
                    .map(|c| c.content.clone())
                    .unwrap_or_default()
                    .into(),
                ..empty_row(9, gap)
            });
            taps.push(None);
        }
        _ => {
            // 基线 default：只画文字节点；一个都没有就红字「不支持的类型」。
            let words: Vec<ArticleNode> = b
                .nodes
                .iter()
                .filter(|n| n.kind == ArticleNodeKind::Word)
                .cloned()
                .collect();
            if words.is_empty() {
                rows.push(ArticleRow {
                    text: format!("不支持的类型 ({})", b.para_type).into(),
                    ..empty_row(10, gap)
                });
            } else {
                let align = if b.align == 1 { 1 } else { 0 };
                rows.push(text_row(s, 0, gap, align, &words));
            }
            taps.push(None);
        }
    }
}

fn card_base(s: &State, cover: Option<&str>, w: f32) -> ArticleCardRow {
    let url = thumb(cover.unwrap_or_default());
    ArticleCardRow {
        cover: cached(&s.covers, &url),
        cover_url: url.into(),
        cover_w: w,
        title_lines: 2,
        fixed: true,
        ..ArticleCardRow::default()
    }
}

fn subs(list: Vec<String>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        list.into_iter().map(SharedString::from).collect::<Vec<_>>(),
    ))
}

/// 链接卡（基线 `_linkCard`）→ 一行（商品卡每件一行）。
fn card_rows(
    s: &mut State,
    c: &ArticleLinkCard,
    gap: f32,
    rows: &mut Vec<ArticleRow>,
    taps: &mut Vec<Option<Tap>>,
) {
    let t = |o: &Option<String>| o.clone().unwrap_or_default();
    let opt = |o: &Option<String>| o.iter().cloned().collect::<Vec<_>>();
    let title = t(&c.title);
    let mut card = match c.kind {
        LinkCardKind::Ugc => ArticleCardRow {
            title: title.into(),
            subs: subs(opt(&c.desc1)),
            ..card_base(s, c.cover.as_deref(), 104.0)
        },
        LinkCardKind::ItemNull => ArticleCardRow {
            style: 4,
            title: format!("{title}({})", t(&c.oid)).into(),
            title_lines: 0,
            fixed: false,
            ..ArticleCardRow::default()
        },
        LinkCardKind::Common | LinkCardKind::Music => ArticleCardRow {
            title: title.into(),
            title_lines: if c.kind == LinkCardKind::Common { 1 } else { 2 },
            subs: subs([opt(&c.desc1), opt(&c.desc2)].concat()),
            ..card_base(s, c.cover.as_deref(), 104.0)
        },
        LinkCardKind::Live => ArticleCardRow {
            title: title.into(),
            title_lines: 1,
            subs: subs([opt(&c.desc1), opt(&c.desc2)].concat()),
            badge: if c.live_on {
                "直播中"
            } else {
                "直播结束"
            }
            .into(),
            badge_primary: c.live_on,
            ..card_base(s, c.cover.as_deref(), 104.0)
        },
        LinkCardKind::Opus => ArticleCardRow {
            title: title.into(),
            subs: subs(vec![format!(
                "{} · {}阅读",
                t(&c.author_name),
                c.view_count.unwrap_or(0)
            )]),
            ..card_base(s, c.cover.as_deref(), 104.0)
        },
        LinkCardKind::Vote => ArticleCardRow {
            style: 2,
            title: title.into(),
            subs: subs(vec![format!("{}人参与", c.join_num.unwrap_or(0))]),
            ..card_base(s, None, 70.0)
        },
        LinkCardKind::Goods => {
            // 基线：一张卡里竖排每一件，各自可点。
            for (i, g) in c.goods.iter().enumerate() {
                let mut lines = Vec::new();
                if let Some(b) = g.brief.clone().filter(|b| !b.is_empty()) {
                    lines.push(b);
                }
                if let Some(p) = g.price.clone().filter(|p| !p.is_empty()) {
                    lines.push(format!("{p}起"));
                }
                let url = g.jump_url.clone().filter(|u| !u.is_empty());
                rows.push(ArticleRow {
                    card: ArticleCardRow {
                        title: g.name.clone().unwrap_or_default().into(),
                        title_lines: 1,
                        subs: subs(lines),
                        tappable: url.is_some(),
                        ..card_base(s, g.cover.as_deref(), 104.0)
                    },
                    ..empty_row(8, if i == 0 { gap } else { 0.0 })
                });
                taps.push(url.map(Tap::Url));
            }
            return;
        }
        LinkCardKind::Eva3Video => ArticleCardRow {
            title: title.into(),
            subs: subs(if c.stat_texts.is_empty() {
                Vec::new()
            } else {
                vec![c.stat_texts.join("    ")]
            }),
            badge: t(&c.badge).into(),
            badge_bottom: true,
            ..card_base(s, c.cover.as_deref(), 104.0)
        },
        LinkCardKind::Eva3Opus => {
            let mut meta = Vec::new();
            meta.extend(c.badge.clone());
            if let Some(a) = &c.author_name {
                meta.push(format!("UP: {a}"));
            }
            meta.extend(c.view.clone());
            meta.extend(c.reply.clone());
            let mut lines = opt(&c.desc1);
            lines.push(meta.join(" "));
            ArticleCardRow {
                style: if c.cover.is_some() { 0 } else { 3 },
                title: title.into(),
                subs: subs(lines),
                ..card_base(s, c.cover.as_deref(), 104.0)
            }
        }
        LinkCardKind::Eva3User => ArticleCardRow {
            style: 1,
            title: title.into(),
            title_lines: 1,
            subs: subs(
                [
                    vec![format!("{}   {}", t(&c.desc1), t(&c.desc2))],
                    opt(&c.desc3),
                ]
                .concat(),
            ),
            fixed: false,
            ..card_base(s, c.cover.as_deref(), 48.0)
        },
        LinkCardKind::Eva3Toy => ArticleCardRow {
            title: title.into(),
            title_lines: 1,
            subs: subs(vec![format!("{}   {}", t(&c.desc1), t(&c.desc2))]),
            ..card_base(s, c.cover.as_deref(), 65.0)
        },
        LinkCardKind::Eva3Vote => {
            let join = c.join_text.clone().unwrap_or_default();
            let join = join.parse::<i64>().map_or(join, display_format::count);
            ArticleCardRow {
                style: 2,
                title: title.into(),
                title_lines: 1,
                subs: subs(vec![format!("{join}人参与")]),
                fixed: false,
                ..card_base(s, None, 60.0)
            }
        }
        LinkCardKind::Eva3Comment => ArticleCardRow {
            style: 3,
            title: format!("{title}:\n{}", t(&c.desc1)).into(),
            title_lines: 0,
            fixed: false,
            ..ArticleCardRow::default()
        },
        LinkCardKind::Unknown => {
            rows.push(ArticleRow {
                text: format!("错误的类型 \ncard type: {}", c.card_type).into(),
                ..empty_row(10, gap)
            });
            taps.push(None);
            return;
        }
    };
    if c.kind != LinkCardKind::ItemNull {
        card.tappable = c.tap.is_some();
    }
    rows.push(ArticleRow {
        card,
        ..empty_row(8, gap)
    });
    taps.push(if c.kind == LinkCardKind::ItemNull {
        None
    } else {
        c.tap.clone().map(Tap::Open)
    });
}

// ─────────────────────────── 图片 ───────────────────────────

fn load_images(s: &mut State, face: String) {
    let mut urls = vec![face];
    for r in s.top_pics.iter() {
        urls.push(r.url.to_string());
    }
    for r in s.rows.iter() {
        urls.extend(r.spans.iter().map(|x| x.emote_url.to_string()));
        urls.push(r.pic.url.to_string());
        urls.extend(r.pics.iter().map(|x| x.url.to_string()));
        urls.push(r.card.cover_url.to_string());
    }
    fetch_images(s, urls);
}

fn fetch_images(s: &mut State, mut urls: Vec<String>) {
    urls.retain(|u| !u.is_empty());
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

fn paint(s: &State, url: &str, px: &Pixels) {
    let image = Image::from_rgba8(px.clone());
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<ArticleFeed>();
    if let Some(cur) = &s.current
        && thumb(cur.author_face.as_deref().unwrap_or_default()) == url
    {
        ui.set_author_face(image.clone());
    }
    for k in 0..s.top_pics.row_count() {
        if let Some(mut r) = s.top_pics.row_data(k)
            && r.url.as_str() == url
        {
            r.image = image.clone();
            s.top_pics.set_row_data(k, r);
        }
    }
    for k in 0..s.rows.row_count() {
        let Some(mut r) = s.rows.row_data(k) else {
            continue;
        };
        reply_text::paint(&r.spans, url, &image);
        for j in 0..r.pics.row_count() {
            if let Some(mut p) = r.pics.row_data(j)
                && p.url.as_str() == url
            {
                p.image = image.clone();
                r.pics.set_row_data(j, p);
            }
        }
        let mut changed = false;
        if r.pic.url.as_str() == url {
            r.pic.image = image.clone();
            changed = true;
        }
        if r.card.cover_url.as_str() == url {
            r.card.cover = image.clone();
            changed = true;
        }
        if changed {
            s.rows.set_row_data(k, r);
        }
    }
    let list = app.global::<ArticleListFeed>();
    if s.list_face_url == url {
        list.set_author_face(image.clone());
    }
    if s.list_cover_url == url {
        list.set_cover(image.clone());
    }
    for k in 0..s.list_items.row_count() {
        if let Some(mut r) = s.list_items.row_data(k)
            && r.cover_url.as_str() == url
        {
            r.cover = image.clone();
            s.list_items.set_row_data(k, r);
        }
    }
}

// ─────────────────────────── 点击 ───────────────────────────

/// 正文里可点的东西点下去（基线 `OpusContent._onTap`）。
fn run_tap(tap: Tap) {
    match tap {
        Tap::Picture => toast("「看大图」还没迁移到这个版本"),
        Tap::Url(u) => crate::link::push_from_url(&u),
        Tap::Open(t) => match t.kind {
            ArticleTapKind::Url => crate::link::push_from_url(&t.value),
            // 基线直接开内置网页。
            ArticleTapKind::Web => crate::link::webview(&t.value),
            ArticleTapKind::Member => {
                if let Ok(mid) = t.value.parse() {
                    crate::nav::open_space(mid);
                }
            }
            ArticleTapKind::Vote => {
                if let Ok(id) = t.value.parse() {
                    crate::dyn_vote::open(id, None);
                }
            }
            ArticleTapKind::Article => open(ArticleKind::Read, &t.value),
            ArticleTapKind::Video => match bili_protocol::bvid::video_bvid_from_input(&t.value) {
                Some(bvid) => crate::nav::open_video(&bvid),
                None => toast("暂不支持打开这个链接"),
            },
        },
    }
}

fn link(url: &str) {
    let Some(index) = url
        .strip_prefix("kk:")
        .and_then(|n| n.parse::<usize>().ok())
    else {
        return;
    };
    if let Some(tap) = with_state(|s| s.links.get(index).cloned()).flatten() {
        run_tap(tap);
    }
}

fn tap_row(i: i32) {
    let tap = with_state(|s| s.row_taps.get(usize::try_from(i).ok()?).cloned().flatten()).flatten();
    if let Some(tap) = tap {
        run_tap(tap);
    }
}

/// 长按 / 右键正文的第 i 行（#726）。
fn copy_row(i: i32) {
    let text =
        with_state(|s| s.row_copy.get(usize::try_from(i).ok()?).cloned().flatten()).flatten();
    if let (Some(text), Some(app)) = (text, window()) {
        crate::text_copy::offer(&app, &text);
    }
}

fn open_author() {
    let mid = with_state(|s| s.current.as_ref().and_then(|c| c.author_mid)).flatten();
    if let Some(mid) = mid {
        crate::nav::open_space(mid);
    }
}

fn open_collection() {
    let id = with_state(|s| {
        s.current
            .as_ref()
            .and_then(|c| c.collection.as_ref())
            .and_then(|c| c.id)
    })
    .flatten();
    if let Some(id) = id {
        open_list(&id.to_string());
    }
}

fn current_url() -> Option<String> {
    with_state(|s| s.current.as_ref().map(|c| c.kind.page_url(&c.id))).flatten()
}

/// 右上角：0 浏览器打开、1 分享、2 复制链接、3 分享至消息。
fn menu(which: i32) {
    if which == 3 {
        share_msg();
        return;
    }
    let Some(url) = current_url() else {
        return;
    };
    match which {
        // 基线 `PageUtils.inAppWebview`。
        0 => crate::link::in_app_webview(&url),
        1 => {
            if let Some(app) = window() {
                crate::share::system_share(&app, &url);
            }
        }
        _ => {
            if let Some(app) = window() {
                crate::share::copy_text(&app, &url, "已复制");
            }
        }
    }
}

/// 分享至消息（#560，基线 `article/view.dart`）：还没有封面时先补拉一次专栏信息
/// （失败就提示错误），再用标题、封面、作者构造卡片开分享面板。
fn share_msg() {
    let Some((key, cv_id, has_cover)) = with_state(|s| {
        s.current
            .as_ref()
            .map(|c| (c.key.clone(), c.comment_id, c.cover.is_some()))
    })
    .flatten() else {
        return;
    };
    if has_cover {
        share_msg_now();
        return;
    }
    let Some((rt, session)) = with_state(|s| (s.rt.clone(), s.session.clone())) else {
        return;
    };
    rt.spawn(async move {
        let anon = session.get().await;
        let result = match anon.mixin_key.clone() {
            Some(mixin) => {
                let ctx = session.context(&anon, INFO_API);
                let transport = ReqwestTransport::new(TransportConfig::default());
                bili_api::dynamic::fetch_article_info(
                    &transport,
                    &ctx,
                    &cv_id.to_string(),
                    &mixin,
                    now_secs(),
                )
                .await
            }
            None => Err(DomainError::new(ErrorKind::Network, "WBI 签名密钥获取失败")),
        };
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok(info) => {
                let fill = |l: &mut Loaded| {
                    if l.cover.is_none() {
                        l.cover = info.origin_image_urls.first().cloned();
                    }
                    if l.title.is_none() {
                        l.title.clone_from(&info.title);
                    }
                };
                let still_here = with_state(|s| {
                    for l in s.cache.iter_mut().filter(|l| l.key == key) {
                        fill(l);
                    }
                    match s.current.as_mut() {
                        Some(c) if c.key == key => {
                            fill(c);
                            true
                        }
                        _ => false,
                    }
                })
                .unwrap_or(false);
                if still_here {
                    share_msg_now();
                }
            }
            Err(e) => toast(e.detail()),
        });
    });
}

fn share_msg_now() {
    let card = with_state(|s| {
        let c = s.current.as_ref()?;
        let author = (c.author_mid.is_some() || c.author_name.is_some())
            .then_some((c.author_name.as_deref(), c.author_mid));
        Some(im_share::ShareCard::article(
            c.comment_id,
            c.title.as_deref(),
            c.cover.as_deref(),
            author,
        ))
    })
    .flatten();
    match card {
        Some(Some(card)) => crate::whisper::pm_share::open(card),
        Some(None) => toast("这篇缺少分享需要的标题、封面或作者"),
        None => {}
    }
}

/// 底栏：0 转发、1 收藏、2 评论、3 点赞。
fn action(which: i32) {
    match which {
        // 转发面板随 #497。
        0 => toast("「转发」还没迁移到这个版本"),
        1 => favorite(),
        2 => {}
        _ => like(),
    }
}

fn write_context(session: &Session) -> Option<bili_api::http::RequestContext> {
    session
        .main_account()
        .as_ref()
        .and_then(bili_api::account_request::web_context)
}

/// 改当前这篇的计数并重摆底栏。
fn update_stat(f: impl FnOnce(&mut DynStat)) {
    with_state(|s| {
        let Some(cur) = s.current.as_mut() else {
            return;
        };
        let stat = cur.stat.get_or_insert_with(DynStat::default);
        f(stat);
        let stat = cur.stat.clone();
        let cur = cur.clone();
        remember(s, cur);
        if let Some(app) = s.window.upgrade() {
            publish_stat(&app.global::<ArticleFeed>(), stat.as_ref());
        }
    });
}

/// 收藏 / 取消（基线 `onFav`，走哪条接口见 `fav_plan`）。
fn favorite() {
    let Some((cur, rt, session)) = with_state(|s| {
        if s.busy {
            return None;
        }
        let cur = s.current.clone()?;
        s.busy = true;
        Some((cur, s.rt.clone(), s.session.clone()))
    })
    .flatten() else {
        return;
    };
    let Some(fav) = cur.stat.as_ref().and_then(|st| st.favorite.clone()) else {
        with_state(|s| s.busy = false);
        return;
    };
    let is_fav = fav.status.unwrap_or(false);
    let plan = article::fav_plan(cur.kind, is_fav);
    let Some(ctx) = write_context(&session) else {
        with_state(|s| s.busy = false);
        toast("账号未登录");
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let req = if plan.use_article_api {
            bili_api::fav::fav_article_write_request(cur.comment_id, plan.fav)
        } else {
            bili_api::fav::community_action_request(&cur.id, i64::from(plan.community_action))
        };
        let result = bili_api::fav::send_write(&transport, &ctx, &req).await;
        let _ = slint::invoke_from_event_loop(move || {
            with_state(|s| s.busy = false);
            match result {
                Ok(()) => {
                    update_stat(|st| {
                        let f = st.favorite.get_or_insert_with(DynCount::default);
                        f.status = Some(!is_fav);
                        f.count = Some((f.count.unwrap_or(0) + if is_fav { -1 } else { 1 }).max(0));
                    });
                    toast(if is_fav {
                        "取消收藏成功"
                    } else {
                        "收藏成功"
                    });
                }
                Err(e) => toast(if e.detail().is_empty() {
                    "操作失败"
                } else {
                    e.detail()
                }),
            }
        });
    });
}

/// 点赞 / 取消（基线 `onLike`：用动态 id 走 `thumb`）。
fn like() {
    let Some((cur, rt, session)) = with_state(|s| {
        if s.busy {
            return None;
        }
        let cur = s.current.clone()?;
        s.busy = true;
        Some((cur, s.rt.clone(), s.session.clone()))
    })
    .flatten() else {
        return;
    };
    let release = || {
        with_state(|s| s.busy = false);
    };
    let Some(like) = cur.stat.as_ref().and_then(|st| st.like.clone()) else {
        release();
        return;
    };
    let Some(dyn_id) = cur.dyn_id.clone().filter(|d| !d.is_empty()) else {
        release();
        toast("动态点赞失败");
        return;
    };
    let Some(mut ctx) = write_context(&session) else {
        release();
        toast("账号未登录");
        return;
    };
    ctx.headers
        .retain(|(k, _)| !k.eq_ignore_ascii_case("referer"));
    ctx.headers
        .push(("referer".to_owned(), THUMB_REFERER.to_owned()));
    let is_like = like.status.unwrap_or(false);
    let up = article::like_up(is_like);
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result = bili_api::dynamic::send_thumb(&transport, &ctx, &dyn_id, up).await;
        let _ = slint::invoke_from_event_loop(move || {
            with_state(|s| s.busy = false);
            match result {
                Ok(()) => {
                    update_stat(|st| {
                        let l = st.like.get_or_insert_with(DynCount::default);
                        l.status = Some(!is_like);
                        l.count =
                            Some((l.count.unwrap_or(0) + if is_like { -1 } else { 1 }).max(0));
                    });
                    toast(if is_like { "取消赞" } else { "点赞成功" });
                }
                Err(e) => toast(if e.detail().is_empty() {
                    "动态点赞失败"
                } else {
                    e.detail()
                }),
            }
        });
    });
}

// ─────────────────────────── 文集 ───────────────────────────

/// 打开文集（基线 `/articleList?id=`）。
pub fn open_list(id: &str) {
    let id = id.trim();
    if id.is_empty() {
        return;
    }
    crate::nav::open_page(LIST_PAGE);
    let same = with_state(|s| s.list_id == id && s.list.is_some()).unwrap_or(false);
    if !same {
        load_list(id);
    }
}

fn load_list(id: &str) {
    let Some((generation, rt, session)) = with_state(|s| {
        s.list_generation += 1;
        s.list_id = id.to_owned();
        s.list = None;
        s.list_items.set_vec(Vec::new());
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<ArticleListFeed>();
            ui.set_phase(FeedPhase::Loading);
            ui.set_name(SharedString::default());
        }
        (s.list_generation, s.rt.clone(), s.session.clone())
    }) else {
        return;
    };
    let id = id.to_owned();
    rt.spawn(async move {
        let anon = session.get().await;
        let ctx = session.context(&anon, LIST_API);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result = bili_api::dynamic::fetch_article_list(&transport, &ctx, &id).await;
        let _ = slint::invoke_from_event_loop(move || list_loaded(generation, result));
    });
}

fn list_loaded(generation: u64, result: Result<ArticleList, DomainError>) {
    with_state(|s| {
        if s.list_generation != generation {
            return;
        }
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let ui = app.global::<ArticleListFeed>();
        let list = match result {
            Ok(l) => l,
            Err(e) => {
                ui.set_error(e.detail().into());
                ui.set_phase(FeedPhase::Error);
                return;
            }
        };
        let (now, off) = crate_clock();
        let info = list.info.clone();
        let name = info
            .as_ref()
            .and_then(|i| i.name.clone())
            .unwrap_or_default();
        ui.set_name(name.into());
        let n = |v: Option<i64>| display_format::count(v.unwrap_or(0));
        ui.set_line1(
            format!(
                "{}篇专栏  |  {}个字  |  {}次阅读",
                n(info.as_ref().and_then(|i| i.articles_count)),
                n(info.as_ref().and_then(|i| i.words)),
                n(info.as_ref().and_then(|i| i.read)),
            )
            .into(),
        );
        let update = info
            .as_ref()
            .and_then(|i| i.update_time)
            .map(|t| display_format::relative_date(t, now, off))
            .unwrap_or_default();
        ui.set_line2(
            format!(
                "{update}更新  |  文集号: {}",
                info.as_ref()
                    .and_then(|i| i.id)
                    .map(|i| i.to_string())
                    .unwrap_or_default()
            )
            .into(),
        );
        let cover = thumb(
            info.as_ref()
                .and_then(|i| i.image_url.as_deref())
                .unwrap_or_default(),
        );
        ui.set_has_cover(!cover.is_empty());
        ui.set_cover(cached(&s.covers, &cover));
        ui.set_has_author(list.author_mid.is_some());
        ui.set_author_name(list.author_name.clone().unwrap_or_default().into());
        let face = thumb(list.author_face.as_deref().unwrap_or_default());
        ui.set_author_face(cached(&s.covers, &face));
        let cards: Vec<SpaceHomeCard> = list
            .articles
            .iter()
            .map(|a| {
                let url = thumb(a.image_urls.first().map(String::as_str).unwrap_or_default());
                let st = a.stats.as_ref();
                SpaceHomeCard {
                    title: a.title.clone().unwrap_or_default().into(),
                    line1: a.summary.clone().unwrap_or_default().into(),
                    line2: format!(
                        "{}阅读  {}点赞  {}评论",
                        n(st.and_then(|x| x.view)),
                        n(st.and_then(|x| x.like)),
                        n(st.and_then(|x| x.reply)),
                    )
                    .into(),
                    cover: cached(&s.covers, &url),
                    cover_url: url.into(),
                    ..SpaceHomeCard::default()
                }
            })
            .collect();
        let mut urls = vec![face.clone(), cover.clone()];
        urls.extend(cards.iter().map(|c| c.cover_url.to_string()));
        s.list_items.set_vec(cards);
        s.list_face_url = face;
        s.list_cover_url = cover;
        s.list = Some(list);
        ui.set_phase(FeedPhase::Ready);
        fetch_images(s, urls);
    });
}

fn open_list_item(i: i32) {
    let target = with_state(|s| {
        let a = s.list.as_ref()?.articles.get(usize::try_from(i).ok()?)?;
        article::list_item_target(a.dyn_id_str.as_deref(), a.id)
    })
    .flatten();
    if let Some(t) = target {
        open(t.kind, &t.id);
    }
}

// ─────────────────────────── 调试 ───────────────────────────

/// `KK_NAV` 的 `article…`（`rest` 是去掉 `article` 之后的部分）。
pub fn debug_run(rest: &str) -> bool {
    if let Some(v) = rest.strip_prefix('=') {
        match v.split_once(':') {
            Some(("opus", id)) => open(ArticleKind::Opus, id),
            Some(("read", id)) => open(ArticleKind::Read, id),
            _ => return false,
        }
    } else if let Some(id) = rest.strip_prefix("-list=") {
        open_list(id);
    } else if let Some(n) = rest
        .strip_prefix("-list-open=")
        .and_then(|n| n.parse().ok())
    {
        open_list_item(n);
    } else if let Some(n) = rest.strip_prefix("-tap=").and_then(|n| n.parse().ok()) {
        tap_row(n);
    } else if let Some(n) = rest.strip_prefix("-action=").and_then(|n| n.parse().ok()) {
        action(n);
    } else if rest == "-collection" {
        open_collection();
    } else {
        return false;
    }
    true
}
