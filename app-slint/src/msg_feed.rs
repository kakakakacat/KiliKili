//! 回复我的 / @我（#554，EPIC #354 模块 8）。
//!
//! 对应基线 `ReplyMePage` / `ReplyMeController`、`AtMePage` /
//! `AtMeController` 与 `FeedUnreadSnapshot`。接口在 `bili_api::msg`（取一页、
//! 未读数、删除），规则在 Rust：本次新消息标记是
//! `bili_domain::msg::FeedUnreadSnapshot`，点开去哪是链接路由
//! （[`crate::link::push_with`] → `bili_domain::link_route`，#660）。这里只管
//! 什么时候取、把结果摆到界面上。
//!
//! - **两个列表**：0 回复我的（页号 [`REPLY_PAGE`]），1 @我（[`AT_PAGE`]），
//!   同一个页面组件按 `list` 复用。游标（id + time）原样带回，`is_end` 即到底。
//!   首屏失败或为空按 #376 自动重试。
//! - **本次新消息**：每轮（进入或刷新）取第一页前先取一次未读数（取数会推进
//!   服务端已读），之后每页交给快照判；刷新时重置。
//! - **删除**：长按 / 右键先确认「确定删除该通知?」，`tp` 回复 1、@ 2，成功后
//!   从列表里拿掉这一条并提示「删除成功」，失败提示服务端的话。
//! - **点条目**：`native_uri` 为空或以 `?` 开头不动；否则走链接路由（回复我的
//!   带上评论区类型与 oid，基线 `routePush`）。评论定位（root / second）Slint
//!   还不支持，只打开所在页面；其他评论区的楼中楼与还没迁的去处提示。
//!   点头像进个人空间。
//! - **设置**：右上角进消息设置（[`crate::whisper::msg_setting`]，#559）。
//!
//! 调试：`KK_NAV=…:reply-me` / `at-me` 打开，`msg-feed-open=n` 点当前列表第
//! n 条，`msg-feed-face=n` 点头像，`msg-feed-del=n` 长按第 n 条（弹确认框），
//! `msg-feed-ok` 点确认框的「确定」，`msg-feed-settings` 点设置。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::{RequestContext, TransportConfig};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::{display_format, image_url};
use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::link_route::LinkContext;
use bili_domain::msg::{AtFeedItem, FeedCursor, FeedUnreadSnapshot, ReplyFeedItem};
use slint::{ComponentHandle, Image, Weak};
use tokio::runtime::Handle;

use crate::covers::Covers;
use crate::reply_text::{self, Span};
use crate::retry::LoadError;
use crate::session::Session;
use crate::slots::SlotList;
use crate::{AppWindow, FeedPhase, FooterPhase, MsgFeed, MsgFeedRow};

/// 回复我的的页号（`app.slint` 的 `page`）。
pub const REPLY_PAGE: i32 = 54;
/// @我 的页号。
pub const AT_PAGE: i32 = 55;

const PAGES: [i32; 2] = [REPLY_PAGE, AT_PAGE];

/// 删除接口的 `tp`：回复我的 1、@我 2（基线 `delMsgfeed`）。
const DEL_TP: [i64; 2] = [1, 2];

/// 标题昵称片段的占位链接（只为染主色，点了等于点整行）。
const NAME_LINK: &str = "name";

/// 没量过的一条先按多高占位，逻辑像素（标题、一两行正文、时间）。
const ROW_ESTIMATE: f32 = 110.0;

/// 可见区上下各多摆多远，逻辑像素：约两三条，滚进来之前先量好高度。
const ROW_OVERSCAN: f32 = 300.0;

// ------------------------------------------------------------------ 状态

/// 两种 feed 的一条，摊平成界面与点击要用的几项。
#[derive(Debug, Clone, Default)]
struct Entry {
    id: Option<i64>,
    mid: Option<i64>,
    name: String,
    face: String,
    /// 回复我的：`is_multi == 1`。
    multi: bool,
    business: String,
    /// 回复我的：评论条数。
    counts: Option<i64>,
    source: String,
    target: String,
    root: String,
    image: String,
    time: i64,
    native_uri: Option<String>,
    business_id: Option<i64>,
    subject_id: Option<i64>,
}

impl From<ReplyFeedItem> for Entry {
    fn from(r: ReplyFeedItem) -> Self {
        let user = r.user.unwrap_or_default();
        let item = r.item.unwrap_or_default();
        Self {
            id: r.id,
            mid: user.mid,
            name: user.nickname.unwrap_or_default(),
            face: user.avatar.unwrap_or_default(),
            multi: r.is_multi == Some(1),
            business: item.business.unwrap_or_default(),
            counts: r.counts,
            source: item.source_content.unwrap_or_default(),
            target: item.target_reply_content.unwrap_or_default(),
            root: item.root_reply_content.unwrap_or_default(),
            image: String::new(),
            time: r.reply_time.unwrap_or(0),
            native_uri: item.native_uri,
            business_id: item.business_id,
            subject_id: item.subject_id,
        }
    }
}

impl From<AtFeedItem> for Entry {
    fn from(a: AtFeedItem) -> Self {
        let user = a.user.unwrap_or_default();
        let item = a.item.unwrap_or_default();
        Self {
            id: a.id,
            mid: user.mid,
            name: user.nickname.unwrap_or_default(),
            face: user.avatar.unwrap_or_default(),
            business: item.business.unwrap_or_default(),
            source: item.source_content.unwrap_or_default(),
            image: item.image.unwrap_or_default(),
            time: a.at_time.unwrap_or(0),
            native_uri: item.native_uri,
            ..Self::default()
        }
    }
}

/// 一页取回来的东西。
struct Page {
    cursor: Option<FeedCursor>,
    items: Vec<Entry>,
    last_view_at: Option<i64>,
}

struct List {
    items: Vec<Entry>,
    rows: Rc<SlotList<MsgFeedRow>>,
    cursor: Option<i64>,
    cursor_time: Option<i64>,
    end: bool,
    unread: FeedUnreadSnapshot,
    phase: FeedPhase,
    error: String,
    footer: FooterPhase,
    footer_error: String,
    loading: bool,
    generation: u64,
    scroll_token: i32,
}

impl List {
    fn new(rows: Rc<SlotList<MsgFeedRow>>) -> Self {
        Self {
            items: Vec::new(),
            rows,
            cursor: None,
            cursor_time: None,
            end: false,
            unread: FeedUnreadSnapshot::default(),
            phase: FeedPhase::Loading,
            error: String::new(),
            footer: FooterPhase::Idle,
            footer_error: String::new(),
            loading: false,
            generation: 0,
            scroll_token: 0,
        }
    }

    /// 刷新 / 重新进入：游标、标记、列表全清（基线 `onRefresh`）。
    fn reset(&mut self) {
        let generation = self.generation + 1;
        let scroll_token = self.scroll_token.wrapping_add(1);
        *self = Self::new(self.rows.clone());
        self.generation = generation;
        self.scroll_token = scroll_token;
        self.rows.clear();
    }
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    covers: Arc<Covers>,
    lists: [List; 2],
    /// 删除确认框：（列表, 条目 id）。
    confirm: Option<(usize, i64)>,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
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
    let ui = app.global::<MsgFeed>();
    ui.on_refresh(|l| refresh(list_index(l)));
    ui.on_load_more(|l| load(list_index(l), false));
    ui.on_retry(|l| retry(list_index(l)));
    ui.on_clicked(|l, i| clicked(list_index(l), i));
    ui.on_face_clicked(|l, i| face_clicked(list_index(l), i));
    ui.on_long_pressed(|l, i| long_pressed(list_index(l), i));
    ui.on_settings(|l| settings(list_index(l)));
    ui.on_confirm_accept(confirm_accept);
    ui.on_confirm_cancel(confirm_cancel);
    let lists = [
        slot_list(app, |ui, extent| ui.set_reply_slot_extent(extent)),
        slot_list(app, |ui, extent| ui.set_at_slot_extent(extent)),
    ];
    ui.set_reply_slots(lists[0].rows(0));
    ui.set_reply_spots(lists[0].spots(0));
    ui.set_at_slots(lists[1].rows(0));
    ui.set_at_spots(lists[1].spots(0));
    // 这两个不经 `with_state`：界面建槽位的途中就会调到，不能要求 STATE 没被借着。
    let pick = {
        let lists = lists.clone();
        move |l: i32| lists[list_index(l)].clone()
    };
    ui.on_arrange({
        let pick = pick.clone();
        move |l, view, fresh| pick(l).arrange(&view, fresh)
    });
    ui.on_sized(move |l, sized, fresh| pick(l).sized(&sized, fresh));

    let state = State {
        window: app.as_weak(),
        rt,
        session,
        covers,
        lists: lists.map(List::new),
        confirm: None,
    };
    for l in 0..2 {
        publish(&state, l);
    }
    STATE.with_borrow_mut(|s| *s = Some(state));
}

/// 一列消息的数据与槽位（#938）。只有一种条目：被回复的内容、配图是可选部分。
fn slot_list(
    app: &AppWindow,
    publish: fn(&MsgFeed, crate::SlotExtent),
) -> Rc<SlotList<MsgFeedRow>> {
    let weak = app.as_weak();
    Rc::new(SlotList::new(
        virtual_list::Config::measured(ROW_ESTIMATE, ROW_OVERSCAN),
        1,
        |_| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                publish(&app.global::<MsgFeed>(), extent);
            }
        },
    ))
}

fn list_index(l: i32) -> usize {
    usize::from(l == 1)
}

fn web_context(session: &Session) -> Result<RequestContext, DomainError> {
    session
        .main_account()
        .as_ref()
        .and_then(bili_api::account_request::web_context)
        .ok_or_else(|| DomainError::new(ErrorKind::Auth, "账号未登录"))
}

// ------------------------------------------------------------------ 打开

/// 打开回复我的（`l == 0`）或 @我（`l == 1`）。每次都是新页面（基线
/// `Get.toNamed` 新建控制器）。
pub fn open(l: usize) {
    let l = l.min(1);
    with_state(|s| {
        s.lists[l].reset();
        s.confirm = None;
        publish(s, l);
        publish_confirm(s);
    });
    if let Some(app) = window() {
        app.invoke_open_page(PAGES[l]);
    }
    load(l, true);
}

fn refresh(l: usize) {
    with_state(|s| {
        s.lists[l].reset();
        publish(s, l);
    });
    load(l, true);
}

fn retry(l: usize) {
    let fresh = with_state(|s| {
        let list = &mut s.lists[l];
        if list.phase == FeedPhase::Ready && !list.items.is_empty() {
            list.footer = FooterPhase::Idle;
            false
        } else {
            true
        }
    })
    .unwrap_or(true);
    if fresh {
        refresh(l);
    } else {
        load(l, false);
    }
}

// ------------------------------------------------------------------ 取数

/// 取一页（基线 `customGetData`）：这一轮还没取过未读数就先取。
fn load(l: usize, fresh: bool) {
    let job = with_state(|s| {
        let list = &mut s.lists[l];
        if list.loading {
            return None;
        }
        if !fresh
            && (list.end || list.phase != FeedPhase::Ready || list.footer != FooterPhase::Idle)
        {
            return None;
        }
        list.loading = true;
        if !fresh {
            list.footer = FooterPhase::Loading;
        }
        let job = (
            list.cursor,
            list.cursor_time,
            list.unread.needs_capture(),
            list.generation,
            s.rt.clone(),
            s.session.clone(),
        );
        publish(s, l);
        Some(job)
    })
    .flatten();
    let Some((cursor, cursor_time, capture, generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        // 进入前的未读数（取失败按 `None`，不猜）。
        let count = if capture {
            match web_context(&session) {
                Ok(ctx) => bili_api::msg::fetch_feed_unread(&transport, &ctx)
                    .await
                    .ok()
                    .map(|u| if l == 0 { u.reply } else { u.at }),
                Err(_) => None,
            }
        } else {
            None
        };
        let label = if l == 0 { "回复我的" } else { "@我的" };
        let result = crate::retry::auto_retry(
            label,
            fresh,
            |p: &Page| p.items.is_empty(),
            || {
                let session = session.clone();
                let transport = transport.clone();
                async move {
                    let ctx = web_context(&session)?;
                    let page = if l == 0 {
                        let f =
                            bili_api::msg::fetch_reply_feed(&transport, &ctx, cursor, cursor_time)
                                .await?;
                        Page {
                            cursor: f.cursor,
                            items: f.items.into_iter().map(Entry::from).collect(),
                            last_view_at: f.last_view_at,
                        }
                    } else {
                        let f = bili_api::msg::fetch_at_feed(&transport, &ctx, cursor, cursor_time)
                            .await?;
                        Page {
                            cursor: f.cursor,
                            items: f.items.into_iter().map(Entry::from).collect(),
                            last_view_at: None,
                        }
                    };
                    Ok::<_, LoadError>(page)
                }
            },
        )
        .await;
        let _ = slint::invoke_from_event_loop(move || {
            loaded(l, generation, fresh, capture.then_some(count), result);
        });
    });
}

fn loaded(
    l: usize,
    generation: u64,
    fresh: bool,
    captured: Option<Option<i64>>,
    result: Result<Page, LoadError>,
) {
    with_state(|s| {
        let list = &mut s.lists[l];
        if list.generation != generation {
            return;
        }
        list.loading = false;
        if let Some(count) = captured {
            list.unread.capture(count);
        }
        match result {
            Ok(page) => {
                // 基线 `getDataList`：`is_end` 为真即到底，游标照搬。
                let cursor = page.cursor.unwrap_or_default();
                list.end = cursor.is_end == Some(true);
                list.cursor = cursor.id;
                list.cursor_time = cursor.time;
                let ids: Vec<Option<i64>> = page.items.iter().map(|e| e.id).collect();
                let times: Vec<i64> = page.items.iter().map(|e| e.time).collect();
                list.unread.add(&ids, &times, page.last_view_at, false);
                if fresh {
                    list.items.clear();
                    list.rows.clear();
                }
                let from = list.items.len();
                list.items.extend(page.items);
                let (now, off) = clock();
                list.rows.extend(
                    list.items[from..]
                        .iter()
                        .map(|e| row(l, e, &list.unread, now, off)),
                );
                list.phase = FeedPhase::Ready;
                list.error.clear();
                list.footer = if list.end {
                    FooterPhase::End
                } else {
                    FooterPhase::Idle
                };
                load_images(s, l, from);
            }
            Err(e) => {
                if fresh || list.items.is_empty() {
                    list.phase = FeedPhase::Error;
                    list.error = e.message;
                } else {
                    list.footer = FooterPhase::Error;
                    list.footer_error = e.message;
                }
            }
        }
        publish(s, l);
    });
}

fn clock() -> (i64, i64) {
    let now = chrono::Local::now();
    (now.timestamp(), i64::from(now.offset().local_minus_utc()))
}

fn thumb(url: &str) -> String {
    if url.is_empty() {
        String::new()
    } else {
        image_url::thumbnail(url, image_url::DEFAULT_QUALITY)
    }
}

fn plain(text: &str) -> Span {
    Span {
        text: text.to_owned(),
        ..Span::default()
    }
}

/// 一条 → 一行（基线 `ListTile`）。
fn row(l: usize, e: &Entry, unread: &FeedUnreadSnapshot, now: i64, off: i64) -> MsgFeedRow {
    let mut title = vec![Span {
        text: e.name.clone(),
        link: NAME_LINK.to_owned(),
        ..Span::default()
    }];
    if e.multi {
        title.push(plain(" 等人"));
    }
    // 基线把可空值直接插进字符串（缺了就是「null」）；这里缺了留空。
    let counts = e.counts.map(|c| c.to_string()).unwrap_or_default();
    title.push(plain(&if l == 0 {
        format!(" 对我的{}发布了{counts}条评论", e.business)
    } else {
        format!(" 在{}中@了我", e.business)
    }));
    MsgFeedRow {
        title: reply_text::model(title),
        fresh: e.id.is_some_and(|id| unread.contains(id)),
        face_url: thumb(&e.face).into(),
        // 回复我的总是占一行正文（基线 `sourceContent ?? ""`）；@我 空了不显示。
        has_content: l == 0 || !e.source.is_empty(),
        content: reply_text::model(vec![plain(&e.source)]),
        target: e.target.as_str().into(),
        root_text: e.root.as_str().into(),
        time: display_format::relative_date(e.time, now, off).into(),
        image_url: thumb(&e.image).into(),
        ..Default::default()
    }
}

fn load_images(s: &State, l: usize, from: usize) {
    let generation = s.lists[l].generation;
    let mut urls: Vec<String> = Vec::new();
    for row in from..s.lists[l].rows.row_count() {
        let Some(r) = s.lists[l].rows.row_data(row) else {
            continue;
        };
        for url in [r.face_url.to_string(), r.image_url.to_string()] {
            if !url.is_empty() && !urls.contains(&url) {
                urls.push(url);
            }
        }
    }
    for url in urls {
        if let Some(px) = s.covers.cached(&url) {
            put_image(s, l, &url, &Image::from_rgba8(px));
            continue;
        }
        let covers = s.covers.clone();
        s.rt.spawn(async move {
            if let Some(px) = covers.load(&url).await {
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| {
                        if s.lists[l].generation == generation {
                            put_image(s, l, &url, &Image::from_rgba8(px));
                        }
                    });
                });
            }
        });
    }
}

/// 按地址填图（删除后行号会挪，不按行号找）。
fn put_image(s: &State, l: usize, url: &str, image: &Image) {
    let rows = &s.lists[l].rows;
    for i in 0..rows.row_count() {
        let Some(mut r) = rows.row_data(i) else {
            continue;
        };
        let mut hit = false;
        if r.face_url.as_str() == url {
            r.face = image.clone();
            hit = true;
        }
        if r.image_url.as_str() == url {
            r.image = image.clone();
            hit = true;
        }
        if hit {
            rows.set_row_data(i, r);
        }
    }
}

fn publish(s: &State, l: usize) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<MsgFeed>();
    let list = &s.lists[l];
    let rows = list.rows.source();
    if l == 0 {
        ui.set_reply_items(rows);
        ui.set_reply_phase(list.phase);
        ui.set_reply_error(list.error.as_str().into());
        ui.set_reply_footer(list.footer);
        ui.set_reply_footer_error(list.footer_error.as_str().into());
        ui.set_reply_scroll_token(list.scroll_token);
    } else {
        ui.set_at_items(rows);
        ui.set_at_phase(list.phase);
        ui.set_at_error(list.error.as_str().into());
        ui.set_at_footer(list.footer);
        ui.set_at_footer_error(list.footer_error.as_str().into());
        ui.set_at_scroll_token(list.scroll_token);
    }
}

// ------------------------------------------------------------------ 点击

fn item(l: usize, i: i32) -> Option<Entry> {
    let i = usize::try_from(i).ok()?;
    with_state(|s| s.lists[l].items.get(i).cloned()).flatten()
}

/// 点一条（基线 `onTap`）：`native_uri` 无效不动，否则按 Rust 给的目标跳。
fn clicked(l: usize, i: i32) {
    let Some(e) = item(l, i) else {
        return;
    };
    let Some(uri) = e
        .native_uri
        .as_deref()
        .filter(|u| !u.is_empty() && !u.starts_with('?'))
    else {
        return;
    };
    // 基线回复我的 `routePush(uri, businessId:, oid:)`；@我 不带评论区类型与 oid。
    let ctx = if l == 0 {
        LinkContext {
            business_id: e.business_id,
            oid: e.subject_id,
            ..LinkContext::default()
        }
    } else {
        LinkContext::default()
    };
    crate::link::push_with(uri, &ctx);
}

fn face_clicked(l: usize, i: i32) {
    if let Some(mid) = item(l, i).and_then(|e| e.mid) {
        crate::nav::open_space(mid);
    }
}

/// 右上角「设置」：回复我的 / @我 各自的通知设置（#559）。
fn settings(l: usize) {
    use bili_domain::im::setting_page_type as t;
    let ty = if l == 0 {
        t::OLD_REPLY_ME
    } else {
        t::OLD_AT_ME
    };
    crate::whisper::msg_setting::open(ty);
}

// ------------------------------------------------------------------ 删除

fn long_pressed(l: usize, i: i32) {
    let Some(id) = item(l, i).and_then(|e| e.id) else {
        return;
    };
    with_state(|s| {
        s.confirm = Some((l, id));
        publish_confirm(s);
    });
}

fn publish_confirm(s: &State) {
    if let Some(app) = s.window.upgrade() {
        let title = if s.confirm.is_some() {
            "确定删除该通知?"
        } else {
            ""
        };
        app.global::<MsgFeed>().set_confirm_title(title.into());
    }
}

pub fn overlay_open() -> bool {
    with_state(|s| s.confirm.is_some()).unwrap_or(false)
}

pub fn close_overlay() {
    confirm_cancel();
}

fn confirm_cancel() {
    with_state(|s| {
        s.confirm = None;
        publish_confirm(s);
    });
}

/// 确认删除（基线 `onRemove`）：成功后从列表拿掉这一条。
fn confirm_accept() {
    let job = with_state(|s| {
        let (l, id) = s.confirm.take()?;
        publish_confirm(s);
        Some((
            l,
            id,
            s.lists[l].generation,
            s.rt.clone(),
            s.session.clone(),
        ))
    })
    .flatten();
    let Some((l, id, generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let result = async {
            let ctx = web_context(&session)?;
            let transport = ReqwestTransport::new(TransportConfig::default());
            // id 按字符串过去：服务端对它既可能回整数也可能回字符串（同类问题见 #166）。
            bili_api::msg::del_msg_feed(&transport, &ctx, DEL_TP[l], &id.to_string()).await
        }
        .await;
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok(()) => {
                with_state(|s| {
                    let list = &mut s.lists[l];
                    if list.generation != generation {
                        return;
                    }
                    if let Some(i) = list.items.iter().position(|e| e.id == Some(id)) {
                        list.items.remove(i);
                        list.rows.remove(i);
                    }
                    publish(s, l);
                });
                toast("删除成功");
            }
            Err(e) => {
                crate::login::note_error_code(e.code());
                toast(e.detail());
            }
        });
    });
}

// ------------------------------------------------------------------ 调试

/// `KK_NAV` 的调试动作，认得返回真。见模块文档。
pub fn debug_run(action: &str) -> bool {
    let current = || window().map_or(0, |app| usize::from(app.get_page() == AT_PAGE));
    let num = |v: &str| v.parse::<i32>().ok();
    match action {
        "reply-me" => open(0),
        "at-me" => open(1),
        "msg-feed-ok" => confirm_accept(),
        "msg-feed-settings" => settings(current()),
        _ => {
            let Some(rest) = action.strip_prefix("msg-feed-") else {
                return false;
            };
            let Some((key, val)) = rest.split_once('=') else {
                return false;
            };
            match (key, num(val)) {
                ("open", Some(n)) => clicked(current(), n),
                ("face", Some(n)) => face_clicked(current(), n),
                ("del", Some(n)) => long_pressed(current(), n),
                _ => eprintln!("[msg_feed] 不认识的调试动作：{action}"),
            }
        }
    }
    true
}
