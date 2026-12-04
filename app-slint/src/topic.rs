//! 话题页与话题推荐（#496，EPIC #353 模块 7）。
//!
//! 对应 Flutter `DynTopicPage` / `DynTopicController` 与 `DynTopicRcmdPage` /
//! `DynTopicRcmdController`。规则都在 Rust 业务 crate 里，这里只管什么时候取、
//! 怎么摆：
//!
//! - **头部**：`bili_api::dynamic::fetch_topic_top`（App 签名、App 域、不带 Web
//!   cookie，同基线 `RustDynamic.topicTop`）。服务端没给顶部信息时只摆标题。
//! - **列表**：`bili_api::dyn_list::fetch_topic_feed`，`offset` 翻页；每页都拿服务端
//!   给的排序项与当前排序覆盖（`TopicFeedPage::sort_by`，基线同）；到底同基线：
//!   `has_more == false`，或者翻到空页。首屏失败或为空先自动重试（#376）。
//!   刷新时 `offset` 传空串（基线 `onRefresh`），排序不变。
//! - **卡片**：借 `dyn_feed` 的第 [`crate::dyn_feed::TOPIC_TAB`] 个「标签」摆，点击、
//!   点赞、菜单（只读，`DynMenuOps::NONE`）、图片回填都走那边。
//! - **折叠**：列表里的「查看折叠内容」卡摆成列表末尾的一条；点了按当前排序取
//!   `fetch_topic_fold`，有内容就把那条换成取回来的卡（基线 `topicFold`：
//!   `removeLast` + `addAll`），没有就不动。只有 `topic_type`、既不是动态也不是
//!   折叠的卡不摆（基线画一行原始类型名）。
//! - **点赞 / 收藏**：没登录提示「账号未登录」；成功后本地加减一（基线乐观更新，
//!   服务端下一次返回才是真值）。
//! - **分享**：同其它分享（#389），文字同基线 `'$name https://m.bilibili.com/…'`。
//!   **举报**：基线是应用内网页，这里交给系统浏览器。**参与话题**：发动态随
//!   #497，先提示。
//! - **话题推荐**：`fetch_topic_rcmd`（25 条，基线默认），点一行进话题页。Flutter
//!   现行版本里没有入口（上游已删掉搜索页的「话题」按钮），这里同样不加入口，
//!   只有调试入口能进。
//!
//! 入口：卡片上的话题标签（`dyn_feed::open_topic`）、正文 / 附加卡里的话题链接
//! （`dyn_feed::open_link` → `bili_domain::dyn_list::topic_link`）。正文里的
//! `#话题#` 节点基线是搜索，不进这里。
//!
//! 调试（`KK_NAV`）：`topic=<id>` 打开话题页，`topic-sort=k` 选第 k 个排序，
//! `topic-unfold` 点「查看折叠内容」，`topic-action=k`（同 `TopicFeed.action`），
//! `topic-rcmd` 打开话题推荐，`topic-rcmd-open=n` 点第 n 个推荐话题；
//! `KK_TOPIC_RCMD_FIXTURE=<rcmd 响应 JSON>` 让话题推荐不发请求、摆这份数据。

use std::cell::RefCell;
use std::sync::Arc;

use bili_api::http::{RequestContext, TransportConfig};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::{display_format, image_url};
use bili_domain::dyn_card::DynCard;
use bili_domain::dyn_list::{TopicFeedPage, TopicSortOption};
use bili_domain::dynamic::{TopicItem, TopicTop};
use bili_domain::error::{DomainError, ErrorKind};
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::Covers;
use crate::retry::LoadError;
use crate::session::{Session, api};
use crate::{AppWindow, FeedPhase, FooterPhase, TopicFeed, TopicRcmd, TopicRcmdRow};

/// 页号（`app.slint` 的 `page`）。
pub const TOPIC_PAGE: i32 = 43;
pub const TOPIC_RCMD_PAGE: i32 = 44;

/// 推荐话题一次取多少（基线 `topicRcmd(pageSize: 25)`）。
const RCMD_SIZE: i64 = 25;

/// 举报页（基线 `${HttpString.baseUrl}/h5/topic-active/topic-report`）。
const REPORT_URL: &str = "https://www.bilibili.com/h5/topic-active/topic-report";

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,

    /// 当前话题；空 = 还没打开过。
    id: String,
    name: String,
    /// 头部与列表各自的代数（换话题、刷新时作废在途的请求）。
    top_generation: u64,
    generation: u64,
    creator_mid: Option<i64>,
    is_fav: bool,
    is_like: bool,
    fav_count: i64,
    like_count: i64,
    writing: bool,

    sort_by: i32,
    sort_options: Vec<TopicSortOption>,
    offset: Option<String>,
    end: bool,
    loading: bool,
    /// 已摆出来的动态卡数（判空用）。
    cards: usize,
    /// 末尾的「查看折叠内容」（`fold_desc`），`None` 没有。
    fold: Option<String>,
    fold_loading: bool,
    scroll_token: i32,

    rcmd: Vec<TopicItem>,
    rcmd_generation: u64,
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

pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let ui = app.global::<TopicFeed>();
    if let Some(rows) = crate::dyn_feed::tab_rows(crate::dyn_feed::TOPIC_TAB) {
        ui.set_rows(rows);
    }
    ui.set_card_tab(i32::try_from(crate::dyn_feed::TOPIC_TAB).unwrap_or(6));
    ui.on_sort(sort);
    ui.on_more(more);
    ui.on_retry(retry);
    ui.on_refresh(refresh);
    ui.on_unfold(unfold);
    ui.on_action(action);
    let rcmd = app.global::<TopicRcmd>();
    rcmd.on_open(open_rcmd_row);
    rcmd.on_retry(load_rcmd);
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        id: String::new(),
        name: String::new(),
        top_generation: 0,
        generation: 0,
        creator_mid: None,
        is_fav: false,
        is_like: false,
        fav_count: 0,
        like_count: 0,
        writing: false,
        sort_by: 0,
        sort_options: Vec::new(),
        offset: None,
        end: false,
        loading: false,
        cards: 0,
        fold: None,
        fold_loading: false,
        scroll_token: 0,
        rcmd: Vec::new(),
        rcmd_generation: 0,
    }));
}

// ─────────────────────────── 打开与返回 ───────────────────────────

/// 打开话题页（基线 `Get.toNamed('/dynTopic', {id, name})`）。`name` 可空：
/// 头部取回来之后换成服务端给的名字。
pub fn open(id: &str, name: &str) {
    let id = id.trim();
    if id.is_empty() {
        return;
    }
    crate::nav::open_topic(id, name);
    show(id, name);
}

/// 返回栈回到这个话题：还是同一个就原样留着，否则重取。
pub fn restore(id: &str, name: &str) {
    let same = with_state(|s| s.id == id).unwrap_or(false);
    if !same {
        show(id, name);
    }
}

/// 换成话题 `id`：清空、回顶、取头部与首屏（基线 `onInit`）。
fn show(id: &str, name: &str) {
    with_state(|s| {
        s.id = id.to_owned();
        s.name = name.to_owned();
        s.creator_mid = None;
        s.is_fav = false;
        s.is_like = false;
        s.fav_count = 0;
        s.like_count = 0;
        s.sort_by = 0;
        s.sort_options.clear();
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<TopicFeed>();
            ui.set_name(name.into());
            ui.set_has_top(false);
            ui.set_creator_name(SharedString::default());
            ui.set_creator_face(Image::default());
            ui.set_description(SharedString::default());
            ui.set_stat(SharedString::default());
            ui.set_sorts(ModelRc::default());
            ui.set_sort_index(-1);
        }
    });
    load_top();
    reload(None);
}

/// 清空列表、回顶、从头取（基线 `onReload`）。`offset`：首屏 `None`，刷新 `Some("")`。
fn reload(offset: Option<String>) {
    with_state(|s| {
        s.generation += 1;
        s.loading = false;
        s.end = false;
        s.cards = 0;
        s.fold = None;
        s.fold_loading = false;
        s.offset = offset;
        s.scroll_token = s.scroll_token.wrapping_add(1);
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<TopicFeed>();
            ui.set_phase(FeedPhase::Loading);
            ui.set_footer(FooterPhase::Idle);
            ui.set_fold(SharedString::default());
            ui.set_scroll_token(s.scroll_token);
        }
    });
    crate::dyn_feed::put_cards(crate::dyn_feed::TOPIC_TAB, Vec::new(), true);
    load(true);
}

/// F5 / ⌘R（基线下拉刷新）：头部重取，列表 `offset` 传空串、保留排序。
pub fn refresh() {
    if with_state(|s| s.id.is_empty()).unwrap_or(true) {
        return;
    }
    load_top();
    reload(Some(String::new()));
}

pub fn retry() {
    let first = with_state(|s| s.cards == 0).unwrap_or(true);
    if first {
        reload(None);
    } else {
        if let Some(app) = window() {
            app.global::<TopicFeed>().set_footer(FooterPhase::Idle);
        }
        load(false);
    }
}

pub fn more() {
    load(false);
}

/// 选第 k 个排序（基线 `onSort` → `onReload`）。
fn sort(k: i32) {
    let sort_by = with_state(|s| {
        s.sort_options
            .get(usize::try_from(k).ok()?)
            .map(|o| o.sort_by)
    })
    .flatten();
    let Some(sort_by) = sort_by else { return };
    with_state(|s| {
        s.sort_by = sort_by;
        if let Some(app) = s.window.upgrade() {
            app.global::<TopicFeed>().set_sort_index(k);
        }
    });
    reload(None);
}

// ─────────────────────────── 头部 ───────────────────────────

fn load_top() {
    let Some((generation, id, rt, session)) = with_state(|s| {
        s.top_generation += 1;
        (
            s.top_generation,
            s.id.clone(),
            s.rt.clone(),
            s.session.clone(),
        )
    }) else {
        return;
    };
    rt.spawn(async move {
        let result = fetch_top(&session, &id).await;
        let _ = slint::invoke_from_event_loop(move || top_loaded(generation, result));
    });
}

/// 基线 `RustDynamic.topicTop`：App 域、App 签名，不带 Web cookie，凭
/// `access_key` 认人（按接口表选账号）。
async fn fetch_top(session: &Session, id: &str) -> Result<TopicTop, DomainError> {
    let anon = session.get().await;
    let account = session.account_for(api::TOPIC_TOP);
    let mut ctx = account
        .as_ref()
        .and_then(bili_api::account_request::web_context)
        .unwrap_or_else(|| Session::anonymous_context(&anon));
    bili_api::video_rcmd::APP_BASE_URL.clone_into(&mut ctx.base_url);
    ctx.cookie = None;
    let access_key = bili_api::account_request::access_key(account.as_ref());
    let transport = ReqwestTransport::new(TransportConfig::default());
    bili_api::dynamic::fetch_topic_top(
        &transport,
        &ctx,
        id,
        access_key.as_deref(),
        bili_api::defaults::APP_KEY,
        bili_api::defaults::APP_SEC,
        chrono::Utc::now().timestamp(),
    )
    .await
}

fn stat_text(view: i64, discuss: i64) -> String {
    format!(
        "{}浏览 · {}讨论",
        display_format::count(view),
        display_format::count(discuss)
    )
}

fn top_loaded(generation: u64, result: Result<TopicTop, DomainError>) {
    let face = with_state(|s| {
        if s.top_generation != generation {
            return None;
        }
        let app = s.window.upgrade()?;
        let ui = app.global::<TopicFeed>();
        // 失败、或服务端没给顶部信息：只摆标题（基线 `_ => SliverAppBar(title)`）。
        let top = match result {
            Ok(top) => top,
            Err(e) => {
                eprintln!("[topic] 话题顶部：{}", e.detail());
                ui.set_has_top(false);
                return None;
            }
        };
        let Some(topic) = top.topic else {
            ui.set_has_top(false);
            return None;
        };
        s.name.clone_from(&topic.name);
        s.is_fav = topic.is_fav.unwrap_or(false);
        s.is_like = topic.is_like.unwrap_or(false);
        s.fav_count = topic.fav;
        s.like_count = topic.like;
        s.creator_mid = top.creator.as_ref().and_then(|c| c.uid);
        ui.set_name(topic.name.as_str().into());
        ui.set_description(topic.description.unwrap_or_default().into());
        ui.set_stat(stat_text(topic.view, topic.discuss).into());
        let creator = top.creator.unwrap_or(bili_domain::dynamic::TopicCreator {
            uid: None,
            face: None,
            name: None,
        });
        ui.set_creator_name(creator.name.unwrap_or_default().into());
        publish_counts(s);
        ui.set_has_top(true);
        let face = creator
            .face
            .filter(|f| !f.is_empty())
            .map(|f| image_url::thumbnail(&f, image_url::DEFAULT_QUALITY))?;
        if let Some(px) = s.covers.cached(&face) {
            ui.set_creator_face(Image::from_rgba8(px));
            return None;
        }
        ui.set_creator_face(Image::default());
        Some((face, s.covers.clone(), s.rt.clone()))
    })
    .flatten();
    let Some((url, covers, rt)) = face else {
        return;
    };
    rt.spawn(async move {
        let px = covers.load(&url).await;
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(px) = px
                && with_state(|s| s.top_generation == generation).unwrap_or(false)
                && let Some(app) = window()
            {
                app.global::<TopicFeed>()
                    .set_creator_face(Image::from_rgba8(px));
            }
        });
    });
}

fn publish_counts(s: &State) {
    if let Some(app) = s.window.upgrade() {
        let ui = app.global::<TopicFeed>();
        ui.set_liked(s.is_like);
        ui.set_faved(s.is_fav);
        ui.set_like_count(display_format::count(s.like_count).into());
        ui.set_fav_count(display_format::count(s.fav_count).into());
    }
}

// ─────────────────────────── 列表 ───────────────────────────

struct Job {
    id: String,
    sort_by: i32,
    offset: Option<String>,
    generation: u64,
    rt: Handle,
    session: Arc<Session>,
}

/// 取一页。`first`：首屏（换话题、换排序、刷新、首屏重试）。
fn load(first: bool) {
    let job = with_state(|s| {
        if s.id.is_empty() || (!first && (s.loading || s.end || s.cards == 0)) {
            return None;
        }
        s.loading = true;
        if !first && let Some(app) = s.window.upgrade() {
            app.global::<TopicFeed>().set_footer(FooterPhase::Loading);
        }
        Some(Job {
            id: s.id.clone(),
            sort_by: s.sort_by,
            offset: s.offset.clone(),
            generation: s.generation,
            rt: s.rt.clone(),
            session: s.session.clone(),
        })
    })
    .flatten();
    let Some(Job {
        id,
        sort_by,
        offset,
        generation,
        rt,
        session,
    }) = job
    else {
        return;
    };
    rt.spawn(async move {
        let (sess, id, offset) = (&session, &id, &offset);
        let result = crate::retry::auto_retry(
            "话题动态",
            first,
            |p: &Option<TopicFeedPage>| p.as_ref().is_none_or(|p| p.cards.is_empty()),
            || async move {
                let anon = sess.get().await;
                let ctx = sess.context(&anon, api::TOPIC_FEED);
                let transport = ReqwestTransport::new(TransportConfig::default());
                bili_api::dyn_list::fetch_topic_feed(
                    &transport,
                    &ctx,
                    id,
                    sort_by,
                    offset.as_deref(),
                )
                .await
                .map(|raw| raw.page)
                .map_err(LoadError::from)
            },
        )
        .await;
        let _ = slint::invoke_from_event_loop(move || loaded(generation, first, result));
    });
}

/// 一页里的动态卡与折叠卡（只有 `topic_type` 的不摆）。
fn split(page: &mut TopicFeedPage) -> (Vec<DynCard>, Option<String>) {
    let mut cards = Vec::new();
    let mut fold = None;
    for c in std::mem::take(&mut page.cards) {
        if let Some(d) = c.dynamic {
            cards.push(d);
        } else if let Some(f) = c.fold {
            fold = Some(f.desc);
        }
    }
    (cards, fold)
}

fn loaded(generation: u64, first: bool, result: Result<Option<TopicFeedPage>, LoadError>) {
    let Some(put) = with_state(|s| {
        if s.generation != generation {
            return None;
        }
        s.loading = false;
        let app = s.window.upgrade()?;
        let ui = app.global::<TopicFeed>();
        let page = match result {
            Ok(page) => page,
            Err(e) => {
                if first || s.cards == 0 {
                    ui.set_error(e.message.into());
                    ui.set_phase(FeedPhase::Error);
                } else {
                    ui.set_footer_error(e.message.into());
                    ui.set_footer(FooterPhase::Error);
                }
                return None;
            }
        };
        // 没有这一页（`data` 缺失）：当空页、到底（基线 `getDataList` 返回 null）。
        let (cards, fold) = match page {
            Some(mut page) => {
                s.offset.clone_from(&page.offset);
                s.sort_by = page.sort_by;
                if page.is_end {
                    s.end = true;
                }
                // 基线每页都拿服务端给的排序项覆盖（为空时不画排序条）。
                {
                    let names: Vec<SharedString> = page
                        .sort_options
                        .iter()
                        .map(|o| o.name.as_str().into())
                        .collect();
                    let index = page
                        .sort_options
                        .iter()
                        .position(|o| o.sort_by == page.sort_by)
                        .and_then(|i| i32::try_from(i).ok())
                        .unwrap_or(-1);
                    s.sort_options = std::mem::take(&mut page.sort_options);
                    ui.set_sorts(ModelRc::new(VecModel::from(names)));
                    ui.set_sort_index(index);
                }
                split(&mut page)
            }
            None => (Vec::new(), None),
        };
        if cards.is_empty() && fold.is_none() {
            s.end = true;
        }
        s.cards += cards.len();
        if let Some(desc) = fold {
            ui.set_fold(desc.as_str().into());
            s.fold = Some(desc);
        }
        ui.set_phase(FeedPhase::Ready);
        ui.set_footer(if s.end {
            FooterPhase::End
        } else {
            FooterPhase::Idle
        });
        Some(cards)
    })
    .flatten() else {
        return;
    };
    crate::dyn_feed::put_cards(crate::dyn_feed::TOPIC_TAB, put, first);
}

/// 「查看折叠内容」（基线 `topicFold`）。
fn unfold() {
    let Some((generation, id, sort_by, rt, session)) = with_state(|s| {
        if s.fold.is_none() || s.fold_loading {
            return None;
        }
        s.fold_loading = true;
        Some((
            s.generation,
            s.id.clone(),
            s.sort_by,
            s.rt.clone(),
            s.session.clone(),
        ))
    })
    .flatten() else {
        return;
    };
    rt.spawn(async move {
        let anon = session.get().await;
        let ctx = session.context(&anon, api::TOPIC_FOLD);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result = bili_api::dyn_list::fetch_topic_fold(&transport, &ctx, &id, sort_by)
            .await
            .map(|raw| raw.page);
        let _ = slint::invoke_from_event_loop(move || folded(generation, result));
    });
}

fn folded(generation: u64, result: Result<Option<TopicFeedPage>, DomainError>) {
    let cards = with_state(|s| {
        if s.generation != generation {
            return None;
        }
        s.fold_loading = false;
        let mut page = match result {
            Ok(Some(page)) => page,
            Ok(None) => return None,
            Err(e) => {
                eprintln!("[topic] 折叠内容：{}", e.detail());
                return None;
            }
        };
        let (cards, _) = split(&mut page);
        // 基线只在取到内容时才把折叠条换掉。
        if cards.is_empty() {
            return None;
        }
        s.fold = None;
        s.cards += cards.len();
        if let Some(app) = s.window.upgrade() {
            app.global::<TopicFeed>().set_fold(SharedString::default());
        }
        Some(cards)
    })
    .flatten();
    if let Some(cards) = cards {
        crate::dyn_feed::put_cards(crate::dyn_feed::TOPIC_TAB, cards, false);
    }
}

// ─────────────────────────── 头部按钮 ───────────────────────────

/// 0 点赞、1 收藏、2 分享、3 举报、4 参与话题、5 发起人。
fn action(which: i32) {
    let Some((id, name, logged_in, creator)) = with_state(|s| {
        (
            s.id.clone(),
            s.name.clone(),
            s.session.main_account().is_some(),
            s.creator_mid,
        )
    }) else {
        return;
    };
    if id.is_empty() {
        return;
    }
    match which {
        0 | 1 if !logged_in => toast("账号未登录"),
        0 => write(false),
        1 => write(true),
        2 => {
            if let Some(app) = window() {
                crate::share::system_share(
                    &app,
                    &format!("{name} https://m.bilibili.com/topic-detail?topic_id={id}"),
                );
            }
        }
        3 if !logged_in => toast("账号未登录"),
        3 => {
            let url = format!("{REPORT_URL}?topic_id={id}&topic_name={name}");
            if let Err(e) = webbrowser::open(&url) {
                eprintln!("[topic] 打开举报页失败：{e}");
                toast("打开网页失败");
            }
        }
        4 if !logged_in => toast("账号未登录"),
        4 => toast("「发动态」还没迁移到这个版本"),
        5 => {
            if let Some(mid) = creator {
                crate::nav::open_space(mid);
            }
        }
        _ => {}
    }
}

fn write_context(session: &Session, path: &str) -> Result<RequestContext, DomainError> {
    session
        .account_for(path)
        .as_ref()
        .and_then(bili_api::account_request::web_context)
        .ok_or_else(|| DomainError::new(ErrorKind::Auth, "账号未登录"))
}

/// 点赞（`fav == false`）或收藏（`true`）：传目标状态，成功后本地加减一。
fn write(fav: bool) {
    let Some((id, target, rt, session)) = with_state(|s| {
        if s.writing {
            return None;
        }
        let id: i64 = s.id.parse().ok()?;
        s.writing = true;
        let target = if fav { !s.is_fav } else { !s.is_like };
        Some((id, target, s.rt.clone(), s.session.clone()))
    })
    .flatten() else {
        return;
    };
    let topic = with_state(|s| s.id.clone()).unwrap_or_default();
    rt.spawn(async move {
        let result = async {
            let (path, prepared) = if fav {
                let path = if target {
                    api::ADD_FAV_TOPIC
                } else {
                    api::DEL_FAV_TOPIC
                };
                (path, bili_api::fav::fav_topic_write_request(id, target))
            } else {
                let up_mid = session
                    .main_account()
                    .and_then(|a| a.mid())
                    .unwrap_or_default();
                (
                    api::LIKE_TOPIC,
                    bili_api::fav::like_topic_request(id, up_mid, target),
                )
            };
            let ctx = write_context(&session, path)?;
            let transport = ReqwestTransport::new(TransportConfig::default());
            bili_api::video_write::send_parsed(
                &transport,
                &ctx,
                &prepared,
                bili_api::envelope::check_envelope,
            )
            .await
        }
        .await;
        let _ = slint::invoke_from_event_loop(move || written(&topic, fav, target, result));
    });
}

fn written(topic: &str, fav: bool, target: bool, result: Result<(), DomainError>) {
    let err = with_state(|s| {
        s.writing = false;
        // 期间换了话题：不动新话题的计数。
        if s.id != topic {
            return None;
        }
        match result {
            Ok(()) => {
                let delta = if target { 1 } else { -1 };
                if fav {
                    s.is_fav = target;
                    s.fav_count += delta;
                } else {
                    s.is_like = target;
                    s.like_count += delta;
                }
                publish_counts(s);
                None
            }
            Err(e) => Some(e.detail().to_owned()),
        }
    })
    .flatten();
    if let Some(e) = err {
        toast(if e.is_empty() { "操作失败" } else { &e });
    }
}

// ─────────────────────────── 话题推荐 ───────────────────────────

/// 打开话题推荐（基线 `/dynTopicRcmd`）：每次进来都重取（基线 `onInit`）。
pub fn open_rcmd() {
    crate::nav::open_page(TOPIC_RCMD_PAGE);
    load_rcmd();
}

pub fn load_rcmd() {
    let Some((generation, rt, session)) = with_state(|s| {
        s.rcmd_generation += 1;
        if let Some(app) = s.window.upgrade() {
            app.global::<TopicRcmd>().set_phase(FeedPhase::Loading);
        }
        (s.rcmd_generation, s.rt.clone(), s.session.clone())
    }) else {
        return;
    };
    rt.spawn(async move {
        let result = crate::retry::auto_retry(
            "推荐话题",
            true,
            |v: &Vec<TopicItem>| v.is_empty(),
            || async {
                // 出图用：`KK_TOPIC_RCMD_FIXTURE=<rcmd 响应 JSON>` 不发请求（匿名时
                // 服务端回 `data: null`，看不到列表）。
                if let Some(body) = std::env::var("KK_TOPIC_RCMD_FIXTURE")
                    .ok()
                    .and_then(|p| std::fs::read_to_string(p).ok())
                {
                    return bili_api::dynamic::parse_topic_rcmd(&body).map_err(LoadError::from);
                }
                let anon = session.get().await;
                let ctx = session.context(&anon, api::TOPIC_RCMD);
                let transport = ReqwestTransport::new(TransportConfig::default());
                bili_api::dynamic::fetch_topic_rcmd(&transport, &ctx, RCMD_SIZE)
                    .await
                    .map_err(LoadError::from)
            },
        )
        .await;
        let _ = slint::invoke_from_event_loop(move || rcmd_loaded(generation, result));
    });
}

fn rcmd_loaded(generation: u64, result: Result<Vec<TopicItem>, LoadError>) {
    with_state(|s| {
        if s.rcmd_generation != generation {
            return;
        }
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let ui = app.global::<TopicRcmd>();
        match result {
            Ok(items) => {
                let rows: Vec<TopicRcmdRow> = items
                    .iter()
                    .map(|t| TopicRcmdRow {
                        name: t.name.as_str().into(),
                        stat: stat_text(t.view, t.discuss).into(),
                    })
                    .collect();
                s.rcmd = items;
                ui.set_items(ModelRc::new(VecModel::from(rows)));
                ui.set_phase(FeedPhase::Ready);
            }
            Err(e) => {
                ui.set_error(e.message.into());
                ui.set_phase(FeedPhase::Error);
            }
        }
    });
}

fn open_rcmd_row(index: i32) {
    let item = with_state(|s| s.rcmd.get(usize::try_from(index).ok()?).cloned()).flatten();
    if let Some(t) = item {
        open(&t.id.to_string(), &t.name);
    }
}

/// `KK_NAV` 的 `topic…`（`rest` 是去掉 `topic` 之后的部分）。
pub fn debug_run(rest: &str) -> bool {
    let num = |p: &str| {
        rest.strip_prefix(p)
            .and_then(|n| n.trim().parse::<i32>().ok())
    };
    if let Some(id) = rest.strip_prefix('=') {
        open(id, "");
    } else if rest == "-rcmd" {
        open_rcmd();
    } else if let Some(n) = num("-rcmd-open=") {
        open_rcmd_row(n);
    } else if let Some(k) = num("-sort=") {
        sort(k);
    } else if rest == "-unfold" {
        unfold();
    } else if let Some(k) = num("-action=") {
        action(k);
    } else {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use bili_domain::dyn_list::{TopicCard, TopicFoldCard};

    fn card(dynamic: bool, fold: Option<&str>) -> TopicCard {
        TopicCard {
            dynamic: dynamic.then(DynCard::default),
            fold: fold.map(|d| TopicFoldCard {
                count: None,
                desc: d.to_owned(),
            }),
            topic_type: Some("X".to_owned()),
        }
    }

    #[test]
    fn split_keeps_dynamics_and_last_fold() {
        let mut page = TopicFeedPage {
            cards: vec![
                card(true, None),
                card(false, None),
                card(true, None),
                card(false, Some("查看折叠内容")),
            ],
            offset: None,
            is_end: true,
            sort_options: Vec::new(),
            sort_by: 0,
        };
        let (cards, fold) = split(&mut page);
        assert_eq!(cards.len(), 2);
        assert_eq!(fold.as_deref(), Some("查看折叠内容"));
    }

    #[test]
    fn stat_uses_count_format() {
        assert_eq!(stat_text(48_990_000_000, 12), "489.9亿浏览 · 12讨论");
    }
}
