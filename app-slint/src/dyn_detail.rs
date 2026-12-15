//! 动态详情页（#494，EPIC #353 模块 7）。
//!
//! 对应基线 `DynamicDetailPage` / `DynamicDetailController`、`CommonDynPage`
//! 与 `DynLikePage` / `DynRepostPage`。规则都在 Rust 业务 crate 里，这里只管
//! 什么时候取、怎么摆：
//!
//! - **打开**：点卡片 / 评论按钮带着整张卡进来（[`open_card`]，基线
//!   `pushDynDetail`）；只有 id 时（转发列表里点一条、正文链接被折叠的卡）先取
//!   详情（[`open_id`]，基线 `pushDynFromId`：评论区类型 12 是图文，换成图文页，
//!   #495）。返回栈记 id（`nav`），返回时从这里缓存的最近几张卡重摆。
//! - **卡片**：借 `dyn_feed` 的第 [`crate::dyn_feed::DETAIL_TAB`] 个标签摆（详情
//!   模式），点击、点赞、菜单（`DynMenuOps::DETAIL`）、图片回填都走那边。
//! - **评论**：复用 `reply.rs`，评论区按 `dyn_card::reply_target` 判；卡片上判不出
//!   时按 id 取一次详情再判（基线 `onInit`）。
//! - **转发 / 赞**：`dyn_list::fetch_repost_list`（offset 翻页）与
//!   `dynamic::fetch_like_list`（页码 + 上一页最后一个人的 mid），各自第一次露面
//!   才取；标签上的数先用卡片的计数，取回来后换成接口给的总数（基线 `count`）。
//!   两个列表都只摆可见区附近的几条（`SlotList`，#938）。
//! - **底栏**：转发（#497 的转发面板）、分享（同卡片菜单，复制
//!   `opus` 链接）、评论（切到评论标签）、点赞（`dyn_menu::like`）。
//!
//! 线程模型同 `reply.rs`：状态只在 UI 线程上动，跨线程只传 `Send` 的数据。
//!
//! 调试（`KK_NAV`）：`dyn-detail=n` 打开当前标签第 n 条的详情，`dyn-detail-id=<id>`
//! 按 id 打开，`dyn-detail-tab=k` 切到第 k 个标签（0 转发、1 评论、2 赞）。

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::{display_format, image_url};
use bili_domain::dyn_card::{DynCard, DynCount};
use bili_domain::dyn_list::{RepostItem, RepostListPage, RepostNodeKind};
use bili_domain::dynamic::{DynamicAuthor, LikeListPage};
use bili_domain::error::DomainError;
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;
use virtual_list::Config;

use crate::covers::{Covers, Pixels};
use crate::reply_text::{self, Span};
use crate::session::Session;
use crate::slots::SlotList;
use crate::{AppWindow, DynDetail, DynRepostRow, DynUserRow, FeedPhase, FooterPhase, ReplyPicture};

/// 页号（`app.slint` 的 `page`）。
pub const DYN_DETAIL_PAGE: i32 = 40;

/// 动态详情接口（账号表里的键，基线 `Api.dynamicDetail`）。
const DETAIL_API: &str = "/x/polymer/web-dynamic/v1/detail";

/// 返回时重摆用的卡片缓存条数。
const CACHE: usize = 16;

/// 头像、表情、配图的缩略图质量。
const QUALITY: u32 = image_url::DEFAULT_QUALITY;

/// 转发 / 赞一行的估计高度（量到之前先这么排）与可见区上下多摆的长度（#938）。
const REPOST_ESTIMATE: f32 = 90.0;
const LIKE_ESTIMATE: f32 = 60.0;
const OVERSCAN: f32 = 300.0;

/// 表情边长的基准（基线 `emoteScale * 20.0`）。
const EMOTE_UNIT: f64 = 20.0;

/// 三个标签（基线 `DynType`：转发、评论、赞）。
const TAB_REPOST: i32 = 0;
const TAB_REPLY: i32 = 1;
const TAB_LIKE: i32 = 2;

/// 转发正文里可点的地方（`kk:N` 的 N 是 [`State::links`] 的下标）。
#[derive(Debug, Clone)]
enum Link {
    Url(String),
    Vote(i64),
}

#[derive(Debug, Default)]
struct Paging {
    started: bool,
    loading: bool,
    end: bool,
    generation: u64,
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    /// 当前这条的 id；空 = 还没打开过。
    id: String,
    /// 取详情的代数（按 id 打开、补评论区）。
    generation: u64,
    cache: Vec<DynCard>,
    scroll_token: i32,

    reposts: Rc<SlotList<DynRepostRow>>,
    repost_items: Vec<RepostItem>,
    repost_paging: Paging,
    repost_offset: Option<String>,
    links: Vec<Link>,

    likes: Rc<SlotList<DynUserRow>>,
    like_items: Vec<DynamicAuthor>,
    like_paging: Paging,
    like_page: i32,
    like_uid_offset: Option<i64>,

    images_loading: HashSet<String>,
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

pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let reposts: Rc<SlotList<DynRepostRow>> = slot_list(app, REPOST_ESTIMATE, |ui, extent| {
        ui.set_repost_extent(extent)
    });
    let likes: Rc<SlotList<DynUserRow>> =
        slot_list(app, LIKE_ESTIMATE, |ui, extent| ui.set_like_extent(extent));
    let ui = app.global::<DynDetail>();
    ui.set_reposts(reposts.source());
    ui.set_repost_slots(reposts.rows(0));
    ui.set_repost_spots(reposts.spots(0));
    ui.set_likes(likes.source());
    ui.set_like_slots(likes.rows(0));
    ui.set_like_spots(likes.spots(0));
    // 这两个不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    {
        let (repost, like) = (reposts.clone(), likes.clone());
        ui.on_arrange(move |tab, view, fresh| {
            if tab == TAB_LIKE {
                like.arrange(&view, fresh)
            } else {
                repost.arrange(&view, fresh)
            }
        });
    }
    {
        let (repost, like) = (reposts.clone(), likes.clone());
        ui.on_sized(move |tab, sized, fresh| {
            if tab == TAB_LIKE {
                like.sized(&sized, fresh);
            } else {
                repost.sized(&sized, fresh);
            }
        });
    }
    if let Some(rows) = crate::dyn_feed::detail_rows() {
        ui.set_card(rows);
    }
    ui.set_card_tab(i32::try_from(crate::dyn_feed::DETAIL_TAB).unwrap_or(5));
    ui.on_select(select);
    ui.on_retry(retry);
    ui.on_more(|tab| load_list(tab, false));
    ui.on_retry_list(|tab| load_list(tab, true));
    ui.on_open_row(open_row);
    ui.on_open_user(open_user);
    ui.on_repost_link(|url| repost_link(url.as_str()));
    ui.on_action(action);
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        id: String::new(),
        generation: 0,
        cache: Vec::new(),
        scroll_token: 0,
        reposts,
        repost_items: Vec::new(),
        repost_paging: Paging::default(),
        repost_offset: None,
        links: Vec::new(),
        likes,
        like_items: Vec::new(),
        like_paging: Paging::default(),
        like_page: 1,
        like_uid_offset: None,
        images_loading: HashSet::new(),
    }));
}

/// 转发 / 赞的一列（#938）：每列只有一种条目，行高要量。
fn slot_list<T: Clone + 'static>(
    app: &AppWindow,
    estimate: f32,
    publish: fn(&DynDetail, crate::SlotExtent),
) -> Rc<SlotList<T>> {
    let weak = app.as_weak();
    Rc::new(SlotList::new(
        Config::measured(estimate, OVERSCAN),
        1,
        |_| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                publish(&app.global::<DynDetail>(), extent);
            }
        },
    ))
}

// ─────────────────────────── 打开与返回 ───────────────────────────

/// 带着整张卡打开（基线 `pushDynDetail`）。
pub fn open_card(card: DynCard) {
    let Some(id) = card.id_str.clone().filter(|i| !i.is_empty()) else {
        return;
    };
    stash();
    crate::nav::open_dyn(&id);
    show(card, true);
}

/// 只有 id 时打开（基线 `pushDynFromId`）：先取详情。
pub fn open_id(id: &str) {
    if id.is_empty() {
        return;
    }
    stash();
    crate::nav::open_dyn(id);
    fetch_card(id, true);
}

/// 只有评论区的 oid 与类型时打开（基线我的评论 `_replyReply` 的
/// `pushDynFromId(rid: oid, type: type)`：按 `rid` + `type = 2` 取详情，#499）。
/// 先取后压栈（基线先转圈再跳）：图文进图文页，其余进详情；失败提示
/// 「type: 类型 原因」（基线同）。
pub fn open_rid(rid: i64, reply_type: i64) {
    let Some((rt, session)) = with_state(|s| (s.rt.clone(), s.session.clone())) else {
        return;
    };
    rt.spawn(async move {
        let key = bili_api::dyn_read::DynDetailKey::Rid {
            rid: rid.to_string(),
            dyn_type: Some(2),
        };
        let result = detail_by(&session, key).await;
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok(card) if card.opens_as_article() => {
                if let Some(id) = card.id_str.as_deref().filter(|i| !i.is_empty()) {
                    crate::article::open(bili_domain::article::ArticleKind::Opus, id);
                }
            }
            Ok(card) => open_card(card),
            Err(e) => {
                if let Some(app) = window() {
                    let text = format!("type: {reply_type} {}", e.detail());
                    crate::toast::show(&app, &text, false);
                }
            }
        });
    });
}

/// 重取当前这一条（编辑动态成功后，#497）。列表与评论区保留。
pub fn reload() {
    let id = with_state(|s| s.id.clone()).unwrap_or_default();
    if !id.is_empty() {
        fetch_card(&id, false);
    }
}

/// 返回栈回到这一条：缓存里有就直接摆，没有就重取。
pub fn restore(id: &str) {
    let hit = with_state(|s| {
        s.cache
            .iter()
            .find(|c| c.id_str.as_deref() == Some(id))
            .cloned()
    })
    .flatten();
    match hit {
        Some(card) => show(card, false),
        None => fetch_card(id, false),
    }
}

/// 离开当前这条之前，把它（点赞、菜单改过之后的样子）记进缓存。
fn stash() {
    if let Some(card) = crate::dyn_feed::detail_card() {
        remember(card);
    }
}

fn remember(card: DynCard) {
    with_state(|s| {
        s.cache.retain(|c| c.id_str != card.id_str);
        s.cache.push(card);
        if s.cache.len() > CACHE {
            s.cache.remove(0);
        }
    });
}

/// 按 id 取详情再摆。`fresh`：新打开（回到评论标签、滚回顶部）。
fn fetch_card(id: &str, fresh: bool) {
    let Some((generation, rt, session)) = with_state(|s| {
        s.generation += 1;
        s.id = id.to_owned();
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<DynDetail>();
            ui.set_phase(FeedPhase::Loading);
        }
        (s.generation, s.rt.clone(), s.session.clone())
    }) else {
        return;
    };
    let id = id.to_owned();
    rt.spawn(async move {
        let result = detail(&session, &id).await;
        let _ = slint::invoke_from_event_loop(move || card_fetched(generation, fresh, result));
    });
}

/// 取一条动态详情（基线 `RustDynamic.detail`：已登录带 csrf）。
async fn detail(session: &Session, id: &str) -> Result<DynCard, DomainError> {
    detail_by(session, bili_api::dyn_read::DynDetailKey::Id(id.to_owned())).await
}

async fn detail_by(
    session: &Session,
    key: bili_api::dyn_read::DynDetailKey,
) -> Result<DynCard, DomainError> {
    let anon = session.get().await;
    let ctx = session.context(&anon, DETAIL_API);
    let csrf = session
        .main_account()
        .as_ref()
        .and_then(bili_api::account_request::web_context)
        .and_then(|c| c.csrf.map(|v| v.expose().clone()));
    let transport = ReqwestTransport::new(TransportConfig::default());
    bili_api::dyn_read::fetch_detail(&transport, &ctx, &key, csrf.as_deref())
        .await
        .map(|d| d.card)
}

fn card_fetched(generation: u64, fresh: bool, result: Result<DynCard, DomainError>) {
    let current = with_state(|s| s.generation == generation).unwrap_or(false);
    if !current {
        return;
    }
    match result {
        // 图文（评论区类型 12）基线进图文阅读页（#495）：栈顶换成图文页。
        Ok(card) if card.opens_as_article() => {
            let id = card.id_str.clone().unwrap_or_default();
            crate::article::replace_dyn(&id);
        }
        Ok(card) => show(card, fresh),
        Err(e) => {
            if let Some(app) = window() {
                let ui = app.global::<DynDetail>();
                ui.set_error(e.detail().into());
                ui.set_phase(FeedPhase::Error);
            }
        }
    }
}

/// 摆出一条：卡片、标签上的数、评论区；换了一条时清空转发 / 赞列表。
fn show(card: DynCard, fresh: bool) {
    let id = card.id_str.clone().unwrap_or_default();
    remember(card.clone());
    crate::dyn_feed::show_detail(card.clone());
    let stat = card.stat.as_ref();
    let label = |c: Option<&DynCount>| c.and_then(|c| c.count).map(display_format::count);
    let forward = label(stat.and_then(|s| s.forward.as_ref()));
    let like = label(stat.and_then(|s| s.like.as_ref()));
    let comment = label(stat.and_then(|s| s.comment.as_ref())).unwrap_or_default();
    let tab = with_state(|s| {
        let changed = s.id != id || fresh;
        s.id.clone_from(&id);
        s.generation += 1;
        if changed {
            reset_lists(s);
        }
        let app = s.window.upgrade()?;
        let ui = app.global::<DynDetail>();
        if fresh {
            ui.set_tab(TAB_REPLY);
            s.scroll_token = s.scroll_token.wrapping_add(1);
            ui.set_scroll_token(s.scroll_token);
        }
        if changed {
            ui.set_forward_count(forward.unwrap_or_default().into());
            ui.set_like_count(like.unwrap_or_default().into());
        }
        // 动态设置「动态/专栏详情页展示底部操作栏」（#621，基线 `showDynActionBar`）。
        ui.set_show_action_bar(crate::store::current_settings().bool("showDynActionBar"));
        ui.set_phase(FeedPhase::Ready);
        Some(ui.get_tab())
    })
    .flatten()
    .unwrap_or(TAB_REPLY);
    open_reply(&card, &comment, tab == TAB_REPLY);
    if tab != TAB_REPLY {
        load_list(tab, true);
    }
}

fn reset_lists(s: &mut State) {
    s.repost_paging.generation += 1;
    s.like_paging.generation += 1;
    s.repost_paging = Paging {
        generation: s.repost_paging.generation,
        ..Paging::default()
    };
    s.like_paging = Paging {
        generation: s.like_paging.generation,
        ..Paging::default()
    };
    s.repost_items.clear();
    s.repost_offset = None;
    s.links.clear();
    s.reposts.clear();
    s.like_items.clear();
    s.like_page = 1;
    s.like_uid_offset = None;
    s.likes.clear();
    if let Some(app) = s.window.upgrade() {
        let ui = app.global::<DynDetail>();
        ui.set_repost_phase(FeedPhase::Loading);
        ui.set_repost_footer(FooterPhase::Idle);
        ui.set_like_phase(FeedPhase::Loading);
        ui.set_like_footer(FooterPhase::Idle);
    }
}

/// 评论区：卡片上判得出就直接开；判不出按 id 取一次详情再判（基线 `onInit`）。
fn open_reply(card: &DynCard, count: &str, active: bool) {
    let up_mid = card.author.as_ref().and_then(|a| a.mid).unwrap_or(0);
    if let Some(t) = card.reply_target() {
        crate::reply::open(
            crate::reply::Target {
                oid: t.oid,
                kind: t.kind,
            },
            up_mid,
            None,
            None,
            count,
            active,
        );
        return;
    }
    let Some(id) = card.id_str.clone() else {
        crate::reply::unavailable("这条动态没有评论区", count);
        return;
    };
    let Some((generation, rt, session)) =
        with_state(|s| (s.generation, s.rt.clone(), s.session.clone()))
    else {
        return;
    };
    crate::reply::unavailable("", count);
    let count = count.to_owned();
    rt.spawn(async move {
        let result = detail(&session, &id).await;
        let _ = slint::invoke_from_event_loop(move || {
            if with_state(|s| s.generation != generation).unwrap_or(true) {
                return;
            }
            match result.map(|c| c.reply_target()) {
                Ok(Some(t)) => crate::reply::open(
                    crate::reply::Target {
                        oid: t.oid,
                        kind: t.kind,
                    },
                    up_mid,
                    None,
                    None,
                    &count,
                    active,
                ),
                Ok(None) => crate::reply::unavailable("这条动态没有评论区", &count),
                Err(e) => crate::reply::unavailable(e.detail(), &count),
            }
        });
    });
}

/// 卡片取失败后的重试；卡片好好的就刷新当前标签（F5 / ⌘R）。
fn retry() {
    let Some((phase, id, tab)) = with_state(|s| {
        let app = s.window.upgrade()?;
        let ui = app.global::<DynDetail>();
        Some((ui.get_phase(), s.id.clone(), ui.get_tab()))
    })
    .flatten() else {
        return;
    };
    if id.is_empty() {
        return;
    }
    if phase != FeedPhase::Ready {
        fetch_card(&id, false);
    } else if tab == TAB_REPLY {
        crate::reply::reload();
    } else {
        load_list(tab, true);
    }
}

// ─────────────────────────── 标签 ───────────────────────────

/// 切标签（基线 `TabBarView`）：评论标签露出来时才取评论，转发 / 赞第一次露面才取。
fn select(tab: i32) {
    if let Some(app) = window() {
        let ui = app.global::<DynDetail>();
        ui.set_tab(tab);
        let reply = app.global::<crate::ReplyFeed>();
        reply.set_active(tab == TAB_REPLY);
        if tab == TAB_REPLY {
            reply.invoke_activate();
        }
    }
    let fresh = with_state(|s| match tab {
        TAB_REPOST => !s.repost_paging.started,
        TAB_LIKE => !s.like_paging.started,
        _ => false,
    })
    .unwrap_or(false);
    if fresh {
        load_list(tab, true);
    }
}

/// 取转发 / 赞列表的一页。`first`：从头取（首屏、重试、刷新）。
fn load_list(tab: i32, first: bool) {
    match tab {
        TAB_REPOST => load_reposts(first),
        TAB_LIKE => load_likes(first),
        _ => {}
    }
}

fn load_reposts(first: bool) {
    let Some(job) = with_state(|s| {
        let p = &mut s.repost_paging;
        if s.id.is_empty() || (p.loading && !first) || (!first && p.end) {
            return None;
        }
        p.generation += 1;
        p.started = true;
        p.loading = true;
        let app = s.window.upgrade()?;
        let ui = app.global::<DynDetail>();
        if first || s.repost_items.is_empty() {
            ui.set_repost_phase(FeedPhase::Loading);
        } else {
            ui.set_repost_footer(FooterPhase::Loading);
        }
        let offset = if first { None } else { s.repost_offset.clone() };
        Some((
            p.generation,
            s.id.clone(),
            offset,
            s.rt.clone(),
            s.session.clone(),
        ))
    })
    .flatten() else {
        return;
    };
    let (generation, id, offset, rt, session) = job;
    rt.spawn(async move {
        let anon = session.get().await;
        let ctx = session.grpc_context(&anon);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result =
            bili_api::dyn_list::fetch_repost_list(&transport, &ctx, &id, offset.as_deref()).await;
        let _ = slint::invoke_from_event_loop(move || reposts_loaded(generation, first, result));
    });
}

fn reposts_loaded(generation: u64, first: bool, result: Result<RepostListPage, DomainError>) {
    with_state(|s| {
        if s.repost_paging.generation != generation {
            return;
        }
        s.repost_paging.loading = false;
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let ui = app.global::<DynDetail>();
        let page = match result {
            Ok(page) => page,
            Err(e) => {
                if first || s.repost_items.is_empty() {
                    ui.set_repost_error(e.detail().into());
                    ui.set_repost_phase(FeedPhase::Error);
                } else {
                    ui.set_repost_footer_error(e.detail().into());
                    ui.set_repost_footer(FooterPhase::Error);
                }
                return;
            }
        };
        if first {
            s.repost_items.clear();
            s.links.clear();
            s.reposts.clear();
        }
        s.repost_offset = Some(page.offset.clone());
        s.repost_paging.end = !page.has_more;
        ui.set_forward_count(display_format::count(page.total_count).into());
        // 没有作者的条目基线画成空，这里不建行。一页接完再交给列表，只排一次。
        let mut rows = Vec::with_capacity(page.items.len());
        for item in page.items {
            let Some(a) = item.author.clone() else {
                continue;
            };
            rows.push(repost_row(s, &item, &a));
            s.repost_items.push(item);
        }
        s.reposts.extend(rows);
        ui.set_repost_phase(FeedPhase::Ready);
        ui.set_repost_footer(if s.repost_paging.end {
            FooterPhase::End
        } else {
            FooterPhase::Idle
        });
        load_images(s);
    });
}

fn load_likes(first: bool) {
    let Some(job) = with_state(|s| {
        let p = &mut s.like_paging;
        if s.id.is_empty() || (p.loading && !first) || (!first && p.end) {
            return None;
        }
        p.generation += 1;
        p.started = true;
        p.loading = true;
        let app = s.window.upgrade()?;
        let ui = app.global::<DynDetail>();
        if first || s.like_items.is_empty() {
            ui.set_like_phase(FeedPhase::Loading);
        } else {
            ui.set_like_footer(FooterPhase::Loading);
        }
        // 刷新时从第一页、不带 uid 游标（基线 `onRefresh`）。
        let (page, uid_offset) = if first {
            (1, None)
        } else {
            (s.like_page, s.like_uid_offset)
        };
        Some((
            p.generation,
            s.id.clone(),
            page,
            uid_offset,
            s.rt.clone(),
            s.session.clone(),
        ))
    })
    .flatten() else {
        return;
    };
    let (generation, id, page, uid_offset, rt, session) = job;
    rt.spawn(async move {
        let anon = session.get().await;
        let ctx = session.grpc_context(&anon);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result =
            bili_api::dynamic::fetch_like_list(&transport, &ctx, &id, None, None, uid_offset, page)
                .await;
        let _ =
            slint::invoke_from_event_loop(move || likes_loaded(generation, first, page, result));
    });
}

fn likes_loaded(
    generation: u64,
    first: bool,
    page: i32,
    result: Result<LikeListPage, DomainError>,
) {
    with_state(|s| {
        if s.like_paging.generation != generation {
            return;
        }
        s.like_paging.loading = false;
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let ui = app.global::<DynDetail>();
        let list = match result {
            Ok(list) => list,
            Err(e) => {
                if first || s.like_items.is_empty() {
                    ui.set_like_error(e.detail().into());
                    ui.set_like_phase(FeedPhase::Error);
                } else {
                    ui.set_like_footer_error(e.detail().into());
                    ui.set_like_footer(FooterPhase::Error);
                }
                return;
            }
        };
        if first {
            s.like_items.clear();
            s.likes.clear();
        }
        // 基线 `CommonListController`：成功一页页码加一，游标是这页最后一个人。
        s.like_page = page + 1;
        s.like_uid_offset = list.items.last().map(|a| a.mid);
        s.like_paging.end = !list.has_more || list.items.is_empty();
        ui.set_like_count(display_format::count(list.total_count).into());
        let rows: Vec<DynUserRow> = list.items.iter().map(|a| user_row(&s.covers, a)).collect();
        s.likes.extend(rows);
        s.like_items.extend(list.items);
        ui.set_like_phase(FeedPhase::Ready);
        ui.set_like_footer(if s.like_paging.end {
            FooterPhase::End
        } else {
            FooterPhase::Idle
        });
        load_images(s);
    });
}

// ─────────────────────────── 行 ───────────────────────────

fn thumb(url: &str) -> String {
    if url.is_empty() {
        String::new()
    } else {
        image_url::thumbnail(url, QUALITY)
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

/// 大会员粉色昵称（基线 `vipStatus > 0 && vipType == 2`）。
fn vip(a: &DynamicAuthor) -> bool {
    a.vip_status.unwrap_or(0) > 0 && a.vip_type == Some(2)
}

fn user_row(covers: &Covers, a: &DynamicAuthor) -> DynUserRow {
    let face_url = thumb(&a.face);
    DynUserRow {
        face: cached(covers, &face_url),
        face_url: face_url.into(),
        name: a.name.as_str().into(),
        vip: vip(a),
        level: a.level,
        // 基线签名只摆一行：多行签名并成一行再省略。
        sign: a
            .sign
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .into(),
    }
}

fn repost_row(s: &mut State, item: &RepostItem, a: &DynamicAuthor) -> DynRepostRow {
    let user = user_row(&s.covers, a);
    let mut spans = Vec::new();
    let mut pics = Vec::new();
    for n in &item.nodes {
        match n.kind {
            RepostNodeKind::Text => spans.push(Span {
                text: n.text.clone(),
                ..Span::default()
            }),
            RepostNodeKind::Emote => {
                #[allow(clippy::cast_possible_truncation)]
                let size = (EMOTE_UNIT * n.emote_scale.max(0.0)) as f32;
                spans.push(Span::emote(
                    image_url::animated_thumbnail(&n.url, QUALITY),
                    size,
                ));
            }
            RepostNodeKind::Link => {
                s.links.push(Link::Url(n.url.clone()));
                spans.push(Span {
                    text: n.text.clone(),
                    link: format!("kk:{}", s.links.len() - 1),
                    ..Span::default()
                });
            }
            RepostNodeKind::Vote => {
                s.links.push(Link::Vote(n.vote_id));
                spans.push(Span {
                    text: format!("投票：{}", n.text),
                    link: format!("kk:{}", s.links.len() - 1),
                    ..Span::default()
                });
            }
            RepostNodeKind::Pics => {
                for p in &n.pics {
                    let url: SharedString = image_url::animated_thumbnail(&p.src, QUALITY).into();
                    #[allow(clippy::cast_precision_loss)]
                    let dim = |v: i64| if v > 0 { v as f32 } else { 1.0 };
                    pics.push(ReplyPicture {
                        image: cached(&s.covers, &url),
                        gif: image_url::is_gif(&url),
                        url,
                        w: dim(p.width),
                        h: dim(p.height),
                    });
                }
            }
        }
    }
    let covers = s.covers.clone();
    DynRepostRow {
        face: user.face,
        face_url: user.face_url,
        name: user.name,
        vip: user.vip,
        level: user.level,
        time: item.ptime_label_text.as_str().into(),
        has_text: !spans.is_empty(),
        text: reply_text::model_with_images(spans, |url| covers.cached(url).map(Image::from_rgba8)),
        pictures: ModelRc::new(VecModel::from(pics)),
    }
}

// ─────────────────────────── 图片 ───────────────────────────

fn load_images(s: &mut State) {
    let mut urls: Vec<String> = Vec::new();
    for r in (0..s.likes.row_count()).filter_map(|k| s.likes.row_data(k)) {
        urls.push(r.face_url.to_string());
    }
    for r in (0..s.reposts.row_count()).filter_map(|k| s.reposts.row_data(k)) {
        urls.push(r.face_url.to_string());
        urls.extend(r.text.iter().map(|x| x.emote_url.to_string()));
        urls.extend(r.pictures.iter().map(|x| x.url.to_string()));
    }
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
    for k in 0..s.likes.row_count() {
        if let Some(mut r) = s.likes.row_data(k)
            && r.face_url.as_str() == url
        {
            r.face = image.clone();
            s.likes.set_row_data(k, r);
        }
    }
    for k in 0..s.reposts.row_count() {
        let Some(mut r) = s.reposts.row_data(k) else {
            continue;
        };
        reply_text::paint(&r.text, url, &image);
        for j in 0..r.pictures.row_count() {
            if let Some(mut p) = r.pictures.row_data(j)
                && p.url.as_str() == url
            {
                p.image = image.clone();
                r.pictures.set_row_data(j, p);
            }
        }
        if r.face_url.as_str() == url {
            r.face = image.clone();
            s.reposts.set_row_data(k, r);
        }
    }
}

// ─────────────────────────── 点击 ───────────────────────────

/// 点转发列表的一行：进那条转发（基线 `pushDynFromId`）。
fn open_row(tab: i32, index: i32) {
    if tab != TAB_REPOST {
        return;
    }
    let id = with_state(|s| {
        s.repost_items
            .get(usize::try_from(index).ok()?)
            .map(|i| i.dyn_id_str.clone())
    })
    .flatten();
    if let Some(id) = id.filter(|i| !i.is_empty()) {
        open_id(&id);
    }
}

/// 点头像 / 昵称（赞列表点整行）：进空间。
fn open_user(tab: i32, index: i32) {
    let mid = with_state(|s| {
        let i = usize::try_from(index).ok()?;
        match tab {
            TAB_REPOST => s.repost_items.get(i)?.author.as_ref().map(|a| a.mid),
            TAB_LIKE => s.like_items.get(i).map(|a| a.mid),
            _ => None,
        }
    })
    .flatten();
    if let Some(mid) = mid {
        crate::nav::open_space(mid);
    }
}

fn repost_link(url: &str) {
    let Some(index) = url
        .strip_prefix("kk:")
        .and_then(|n| n.parse::<usize>().ok())
    else {
        return;
    };
    match with_state(|s| s.links.get(index).cloned()).flatten() {
        // 转发列表正文里的链接：基线 `routePushFromUrl(e.url)`。
        Some(Link::Url(u)) => crate::link::push_from_url(&u),
        Some(Link::Vote(id)) => crate::dyn_vote::open(id, None),
        None => {}
    }
}

/// 底栏：0 转发、1 分享、2 评论、3 点赞。
fn action(which: i32) {
    let tab = i32::try_from(crate::dyn_feed::DETAIL_TAB).unwrap_or(5);
    match which {
        // 转发面板（#497）。
        0 => {
            if let Some(card) = crate::dyn_feed::detail_card() {
                crate::dyn_publish::open_repost(&card, crate::dyn_feed::DETAIL_TAB);
            }
        }
        1 => {
            let id = with_state(|s| s.id.clone()).unwrap_or_default();
            if let Some(app) = window()
                && !id.is_empty()
            {
                crate::share::system_share(&app, &bili_domain::dyn_menu::share_url(&id));
            }
        }
        2 => select(TAB_REPLY),
        _ => crate::dyn_menu::like(tab, 0),
    }
}

/// `KK_NAV` 的 `dyn-detail…`（`rest` 是去掉 `dyn-detail` 之后的部分）：
/// `-id=<id>` 按 id 打开，`-tab=k` 切标签。
pub fn debug_run(rest: &str) -> bool {
    if let Some(id) = rest.strip_prefix("-id=") {
        open_id(id.trim());
    } else if let Some(k) = rest.strip_prefix("-tab=").and_then(|v| v.parse().ok()) {
        select(k);
    } else {
        return false;
    }
    true
}
