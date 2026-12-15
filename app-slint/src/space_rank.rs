//! 充电排行页与大航海舰队页（#467，EPIC #352 模块 6）。
//!
//! 对应基线 `UpowerRankPage` / `UpowerRankController` 与 `MemberGuard` /
//! `MemberGuardController`，入口是空间页头部的充电 / 大航海横条。接口
//! `bili_api::space::{fetch_upower_rank, fetch_member_guard}`，显示哪些档位、
//! 什么时候到底、前三名、头像框在 `bili_domain::space_rank`；这里只管什么时候
//! 取、怎么摆。
//!
//! - **充电排行**：标题「<昵称>的充电排行榜(<人数>)」，右边「充电」打开网页版
//!   充电页（系统浏览器，同空间页其余网页链接）。不指定档位取一页（100 人，
//!   基线只取一页、不翻页）；多于一个档位时摆档位标签，第 0 个标签就是这一页，
//!   其余标签第一次切过去时按档位另取，取过的留着。点一行进那人的空间。
//! - **大航海**：标题「<昵称>的舰队(<人数>)」，每页 20 人、`has_more != 1` 到底；
//!   第一页的前三名单独摆一排（第二、第一、第三），其余一行一个，头像带舰长 /
//!   提督 / 总督的框。点人进空间。
//!
//! 首页失败或为空时同各列表页先自动重试（#376），仍失败显示原因 +「重试」。
//! 返回栈里只记页号：同一时间各只有一份，返回到它时就是最后打开的那一份。
//!
//! 调试：`KK_NAV=…:space=<mid>,…:space-upower`（`-tab=n`、`-open=n`）、
//! `space-guard`（`-open=n`、`-top=n`、`-more`）。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::{RequestContext, TransportConfig};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::image_url;
use bili_domain::space::{GuardItem, MemberGuardPage, UpowerRank, UpowerRankItem};
use bili_domain::space_rank;
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::{Covers, Pixels};
use crate::retry::LoadError;
use crate::session::Session;
use crate::slots::SlotList;
use crate::{AppWindow, FeedPhase, FooterPhase, GuardRow, SpaceGuard, SpaceUpower, UpowerRow};

/// 充电排行页的页号（`app.slint` 的 `page`）。
pub const UPOWER_PAGE: i32 = 34;
/// 大航海舰队页的页号。
pub const GUARD_PAGE: i32 = 35;

/// 充电排行一个档位的列表。
struct UpowerTab {
    /// `None` 为不指定档位（第 0 个标签）。
    privilege: Option<i64>,
    items: Vec<UpowerRankItem>,
    phase: FeedPhase,
    error: String,
    loading: bool,
    /// 取过（成功或失败）。
    fetched: bool,
}

impl UpowerTab {
    fn new(privilege: Option<i64>) -> Self {
        Self {
            privilege,
            items: Vec::new(),
            phase: FeedPhase::Loading,
            error: String::new(),
            loading: false,
            fetched: false,
        }
    }
}

struct Upower {
    mid: i64,
    tabs: Vec<UpowerTab>,
    labels: Vec<String>,
    current: usize,
    /// 排行（#938 虚拟化，见 [`crate::space::grid_slots`]）。
    rows: Rc<SlotList<UpowerRow>>,
    scroll_token: i32,
}

struct Guard {
    mid: i64,
    tops: Vec<GuardItem>,
    items: Vec<GuardItem>,
    /// 前三名那一排，条数固定，没虚拟化。
    top_rows: Rc<VecModel<GuardRow>>,
    /// 其余舰长（#938 虚拟化，见 [`crate::space::grid_slots`]）。
    rows: Rc<SlotList<GuardRow>>,
    phase: FeedPhase,
    error: String,
    footer: FooterPhase,
    footer_error: String,
    page: i64,
    end: bool,
    loading: bool,
    scroll_token: i32,
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    /// 每次打开（任一页）加一，回来时对不上就丢掉。
    generation: u64,
    upower: Upower,
    guard: Guard,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let weak = app.as_weak();
    let up_rows = crate::space::grid_slots(move |extent| {
        if let Some(app) = weak.upgrade() {
            app.global::<SpaceUpower>().set_slot_extent(extent);
        }
    });
    let ui = app.global::<SpaceUpower>();
    ui.set_items(up_rows.source());
    ui.set_slots(up_rows.rows(0));
    ui.set_spots(up_rows.spots(0));
    // 不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    ui.on_arrange({
        let rows = up_rows.clone();
        move |view, fresh| rows.arrange(&view, fresh)
    });
    ui.on_refresh(|| upower_load(true));
    ui.on_retry(|| upower_load(true));
    ui.on_select_tab(|i| upower_select(usize::try_from(i).unwrap_or(0)));
    ui.on_clicked(upower_clicked);
    ui.on_charge(upower_charge);

    let top_rows = Rc::new(VecModel::default());
    let weak = app.as_weak();
    let guard_rows = crate::space::grid_slots(move |extent| {
        if let Some(app) = weak.upgrade() {
            app.global::<SpaceGuard>().set_slot_extent(extent);
        }
    });
    let ui = app.global::<SpaceGuard>();
    ui.set_tops(ModelRc::from(top_rows.clone()));
    ui.set_items(guard_rows.source());
    ui.set_slots(guard_rows.rows(0));
    ui.set_spots(guard_rows.spots(0));
    ui.on_arrange({
        let rows = guard_rows.clone();
        move |view, fresh| rows.arrange(&view, fresh)
    });
    ui.on_refresh(|| guard_load(true));
    ui.on_load_more(|| guard_load(false));
    ui.on_retry(guard_retry);
    ui.on_clicked(|i| guard_clicked(false, i));
    ui.on_top_clicked(|i| guard_clicked(true, i));

    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        generation: 0,
        upower: Upower {
            mid: 0,
            tabs: Vec::new(),
            labels: Vec::new(),
            current: 0,
            rows: up_rows,
            scroll_token: 0,
        },
        guard: Guard {
            mid: 0,
            tops: Vec::new(),
            items: Vec::new(),
            top_rows,
            rows: guard_rows,
            phase: FeedPhase::Loading,
            error: String::new(),
            footer: FooterPhase::Idle,
            footer_error: String::new(),
            page: 1,
            end: false,
            loading: false,
            scroll_token: 0,
        },
    }));
}

/// 充电排行页的标题（基线 `'$name的充电排行榜${count == null ? '' : '($count)'}'`）。
fn upower_title(name: &str, count: Option<i64>) -> String {
    match count {
        Some(c) => format!("{name}的充电排行榜({c})"),
        None => format!("{name}的充电排行榜"),
    }
}

/// 舰队页的标题（基线 `'$name的舰队${count == null ? '' : '($count)'}'`，人数是
/// 服务端拼好的字）。
fn guard_title(name: &str, count: Option<&str>) -> String {
    match count {
        Some(c) => format!("{name}的舰队({c})"),
        None => format!("{name}的舰队"),
    }
}

fn thumb(url: Option<&str>) -> String {
    url.filter(|u| !u.is_empty())
        .map(|u| image_url::thumbnail(u, image_url::DEFAULT_QUALITY))
        .unwrap_or_default()
}

/// 取一张图：缓存里有就直接交给 `done`，否则后台取，回来时核对还是这一次
/// 打开的再交。
fn fetch_image(s: &State, url: String, done: impl FnOnce(&State, &str, Image) + Send + 'static) {
    if url.is_empty() {
        return;
    }
    if let Some(px) = s.covers.cached(&url) {
        done(s, &url, Image::from_rgba8(px));
        return;
    }
    let generation = s.generation;
    let covers = s.covers.clone();
    s.rt.spawn(async move {
        let Some(px): Option<Pixels> = covers.load(&url).await else {
            return;
        };
        let _ = slint::invoke_from_event_loop(move || {
            with_state(|s| {
                if s.generation == generation {
                    done(s, &url, Image::from_rgba8(px));
                }
            });
        });
    });
}

async fn context(session: &Session, api: &str, live: bool) -> RequestContext {
    let anon = session.get().await;
    let mut ctx = session.context(&anon, api);
    if live {
        bili_api::defaults::LIVE_BASE_URL.clone_into(&mut ctx.base_url);
    }
    ctx
}

// ------------------------------------------------------------------ 充电排行

/// 打开某人的充电排行。`count` 是空间页横条上的人数。
pub fn open_upower(mid: i64, name: &str, count: Option<i64>) {
    with_state(|s| {
        s.generation += 1;
        let u = &mut s.upower;
        u.mid = mid;
        u.tabs = vec![UpowerTab::new(None)];
        u.labels.clear();
        u.current = 0;
        u.rows.set_vec(Vec::new());
        u.scroll_token = u.scroll_token.wrapping_add(1);
        if let Some(app) = s.window.upgrade() {
            app.global::<SpaceUpower>()
                .set_title(upower_title(name, count).into());
        }
        upower_publish(s);
    });
    crate::nav::open_page(UPOWER_PAGE);
    upower_load(true);
}

/// 从空间页的横条进来：当前摆着的那个人。
pub fn open_upower_current() {
    if let Some(e) = crate::space::rank_entry() {
        open_upower(e.mid, &e.name, e.charge_total);
    }
}

/// 取当前档位（`fresh` 为重取）。
fn upower_load(fresh: bool) {
    let job = with_state(|s| {
        let generation = s.generation;
        let u = &mut s.upower;
        let tab = u.current;
        let t = u.tabs.get_mut(tab)?;
        if u.mid <= 0 || t.loading || (!fresh && t.fetched) {
            return None;
        }
        t.loading = true;
        if t.items.is_empty() {
            t.phase = FeedPhase::Loading;
        }
        let job = (u.mid, t.privilege, tab, generation);
        upower_publish(s);
        Some((job, s.rt.clone(), s.session.clone()))
    })
    .flatten();
    let Some(((mid, privilege, tab, generation), rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let sess = &session;
        let result = crate::retry::auto_retry(
            "充电排行",
            true,
            |r: &UpowerRank| r.items.is_empty(),
            || async move {
                let ctx = context(sess, crate::session::api::UPOWER_RANK, false).await;
                let transport = ReqwestTransport::new(TransportConfig::default());
                Ok::<_, LoadError>(
                    bili_api::space::fetch_upower_rank(
                        &transport,
                        &ctx,
                        mid,
                        1,
                        space_rank::UPOWER_RANK_PAGE_SIZE,
                        privilege,
                    )
                    .await?,
                )
            },
        )
        .await;
        let _ = slint::invoke_from_event_loop(move || {
            upower_loaded(generation, tab, privilege, result);
        });
    });
}

fn upower_loaded(
    generation: u64,
    tab: usize,
    privilege: Option<i64>,
    result: Result<UpowerRank, LoadError>,
) {
    with_state(|s| {
        if s.generation != generation {
            return;
        }
        let u = &mut s.upower;
        let Some(t) = u.tabs.get_mut(tab) else {
            return;
        };
        t.loading = false;
        t.fetched = true;
        match result {
            Ok(rank) => {
                let levels = space_rank::upower_rank_tabs(&rank, privilege);
                if tab == 0 && !levels.is_empty() {
                    let labels: Vec<String> = levels
                        .iter()
                        .map(space_rank::upower_rank_tab_label)
                        .collect();
                    // 档位变了才重建其余标签（刷新第 0 个时别把取过的扔掉）。
                    if labels != u.labels {
                        u.labels = labels;
                        u.tabs.truncate(1);
                        u.tabs.extend(
                            levels
                                .iter()
                                .skip(1)
                                .map(|l| UpowerTab::new(l.privilege_type)),
                        );
                    }
                }
                let t = &mut u.tabs[tab];
                t.items = rank.items;
                t.phase = FeedPhase::Ready;
                t.error.clear();
            }
            Err(e) => {
                if t.items.is_empty() {
                    t.phase = FeedPhase::Error;
                    t.error = e.message;
                }
            }
        }
        if tab == s.upower.current {
            upower_rows(s);
        }
        upower_publish(s);
    });
}

/// 按当前档位重摆列表，并取头像。
fn upower_rows(s: &State) {
    let u = &s.upower;
    let Some(t) = u.tabs.get(u.current) else {
        u.rows.set_vec(Vec::new());
        return;
    };
    let rows: Vec<UpowerRow> = t
        .items
        .iter()
        .enumerate()
        .map(|(i, item)| UpowerRow {
            rank: (i + 1).to_string().into(),
            tone: i32::try_from(i.min(3)).unwrap_or(3),
            name: item.nickname.clone().unwrap_or_default().into(),
            face: Image::default(),
            face_url: thumb(item.avatar.as_deref()).into(),
            day: item.day.unwrap_or(0).to_string().into(),
        })
        .collect();
    let urls: Vec<String> = rows.iter().map(|r| r.face_url.to_string()).collect();
    u.rows.set_vec(rows);
    for (row, url) in urls.into_iter().enumerate() {
        fetch_image(s, url, move |s, url, image| {
            let rows = &s.upower.rows;
            if let Some(mut r) = rows.row_data(row)
                && r.face_url.as_str() == url
            {
                r.face = image;
                rows.set_row_data(row, r);
            }
        });
    }
}

fn upower_publish(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let u = &s.upower;
    let ui = app.global::<SpaceUpower>();
    let labels: Vec<slint::SharedString> = u.labels.iter().map(Into::into).collect();
    ui.set_tabs(ModelRc::new(VecModel::from(labels)));
    ui.set_current_tab(i32::try_from(u.current).unwrap_or(0));
    let (phase, error) = u.tabs.get(u.current).map_or((FeedPhase::Loading, ""), |t| {
        (
            if t.loading && t.items.is_empty() {
                FeedPhase::Loading
            } else {
                t.phase
            },
            t.error.as_str(),
        )
    });
    ui.set_phase(phase);
    ui.set_refreshing(u.tabs.get(u.current).is_some_and(|t| t.loading));
    ui.set_error(error.into());
    ui.set_scroll_token(u.scroll_token);
}

/// 切到第 `i` 个档位：没取过就取。
fn upower_select(i: usize) {
    let changed = with_state(|s| {
        if i >= s.upower.tabs.len() || i == s.upower.current {
            return false;
        }
        s.upower.current = i;
        s.upower.scroll_token = s.upower.scroll_token.wrapping_add(1);
        upower_rows(s);
        upower_publish(s);
        true
    })
    .unwrap_or(false);
    if changed {
        upower_load(false);
    }
}

fn upower_clicked(i: i32) {
    let mid = with_state(|s| {
        let u = &s.upower;
        let t = u.tabs.get(u.current)?;
        t.items.get(usize::try_from(i).ok()?)?.mid
    })
    .flatten();
    if let Some(mid) = mid.filter(|&m| m > 0) {
        crate::nav::open_space(mid);
    }
}

/// 「充电」：网页版充电页。
fn upower_charge() {
    let Some(mid) = with_state(|s| s.upower.mid).filter(|&m| m > 0) else {
        return;
    };
    let url = format!("https://member.bilibili.com/mall/upower-pay?mid={mid}&oid={mid}");
    // 基线 `Get.toNamed('/webview')`。
    crate::link::webview(&url);
}

// ------------------------------------------------------------------ 大航海

/// 打开某人的舰队。`count` 是空间页横条上的人数（服务端拼好的字）。
pub fn open_guard(mid: i64, name: &str, count: Option<&str>) {
    with_state(|s| {
        s.generation += 1;
        let g = &mut s.guard;
        g.mid = mid;
        g.tops.clear();
        g.items.clear();
        g.top_rows.set_vec(Vec::new());
        g.rows.set_vec(Vec::new());
        g.phase = FeedPhase::Loading;
        g.error.clear();
        g.scroll_token = g.scroll_token.wrapping_add(1);
        if let Some(app) = s.window.upgrade() {
            app.global::<SpaceGuard>()
                .set_title(guard_title(name, count).into());
        }
    });
    crate::nav::open_page(GUARD_PAGE);
    guard_load(true);
}

/// 从空间页的横条进来：当前摆着的那个人。
pub fn open_guard_current() {
    if let Some(e) = crate::space::rank_entry() {
        open_guard(e.mid, &e.name, e.guard_count.as_deref());
    }
}

fn guard_retry() {
    let fresh = with_state(|s| {
        if s.guard.items.is_empty() && s.guard.tops.is_empty() {
            s.guard.phase = FeedPhase::Loading;
            true
        } else {
            s.guard.footer = FooterPhase::Idle;
            false
        }
    })
    .unwrap_or(true);
    guard_load(fresh);
}

fn guard_load(fresh: bool) {
    let job = with_state(|s| {
        let generation = s.generation;
        let g = &mut s.guard;
        if g.mid <= 0 {
            return None;
        }
        if fresh {
            g.page = 1;
            g.end = false;
            g.footer = FooterPhase::Idle;
        } else if g.loading || g.end || g.phase != FeedPhase::Ready || g.footer != FooterPhase::Idle
        {
            return None;
        } else {
            g.footer = FooterPhase::Loading;
        }
        g.loading = true;
        let job = (g.mid, g.page, generation);
        guard_publish(s);
        Some((job, s.rt.clone(), s.session.clone()))
    })
    .flatten();
    let Some(((mid, page, generation), rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let sess = &session;
        let result = crate::retry::auto_retry(
            "大航海名单",
            page == 1,
            |p: &MemberGuardPage| p.items.is_empty(),
            || async move {
                let ctx = context(sess, crate::session::api::MEMBER_GUARD, true).await;
                let transport = ReqwestTransport::new(TransportConfig::default());
                Ok::<_, LoadError>(
                    bili_api::space::fetch_member_guard(
                        &transport,
                        &ctx,
                        mid,
                        page,
                        space_rank::GUARD_PAGE_SIZE,
                    )
                    .await?,
                )
            },
        )
        .await;
        let _ = slint::invoke_from_event_loop(move || guard_loaded(generation, fresh, result));
    });
}

fn guard_row(g: &GuardItem) -> GuardRow {
    GuardRow {
        name: g.username.clone().unwrap_or_default().into(),
        face: Image::default(),
        face_url: thumb(g.face.as_deref()).into(),
        pendant: Image::default(),
        pendant_url: space_rank::guard_pendant(g.guard_level)
            .unwrap_or_default()
            .into(),
    }
}

fn guard_loaded(generation: u64, fresh: bool, result: Result<MemberGuardPage, LoadError>) {
    with_state(|s| {
        if s.generation != generation {
            return;
        }
        let g = &mut s.guard;
        g.loading = false;
        match result {
            Ok(mut p) => {
                let end = space_rank::guard_is_end(&p);
                if fresh {
                    g.tops = space_rank::guard_split_tops(&mut p.items);
                    g.items.clear();
                    g.top_rows
                        .set_vec(g.tops.iter().map(guard_row).collect::<Vec<_>>());
                    g.rows.set_vec(Vec::new());
                }
                let from = g.rows.row_count();
                g.rows.extend(p.items.iter().map(guard_row));
                g.items.extend(p.items);
                g.end = end;
                g.page += 1;
                g.phase = FeedPhase::Ready;
                g.error.clear();
                // 基线到底后不显示页脚。
                g.footer = FooterPhase::Idle;
                let tops = if fresh { g.top_rows.row_count() } else { 0 };
                guard_images(s, true, 0, tops);
                guard_images(s, false, from, s.guard.rows.row_count());
            }
            Err(e) => {
                if fresh || (g.items.is_empty() && g.tops.is_empty()) {
                    g.phase = FeedPhase::Error;
                    g.error = e.message;
                } else {
                    g.footer = FooterPhase::Error;
                    g.footer_error = e.message;
                }
            }
        }
        guard_publish(s);
    });
}

/// 前三名或列表的第 `row` 行。
fn guard_row_at(s: &State, top: bool, row: usize) -> Option<GuardRow> {
    if top {
        s.guard.top_rows.row_data(row)
    } else {
        s.guard.rows.row_data(row)
    }
}

fn guard_set_row(s: &State, top: bool, row: usize, r: GuardRow) {
    if top {
        s.guard.top_rows.set_row_data(row, r);
    } else {
        s.guard.rows.set_row_data(row, r);
    }
}

/// 取 `top`（前三名）或列表第 `from..to` 行的头像与头像框。
fn guard_images(s: &State, top: bool, from: usize, to: usize) {
    for row in from..to {
        let Some(r) = guard_row_at(s, top, row) else {
            continue;
        };
        for pendant in [false, true] {
            let url = if pendant {
                r.pendant_url.to_string()
            } else {
                r.face_url.to_string()
            };
            fetch_image(s, url, move |s, url, image| {
                let Some(mut r) = guard_row_at(s, top, row) else {
                    return;
                };
                if pendant && r.pendant_url.as_str() == url {
                    r.pendant = image;
                } else if !pendant && r.face_url.as_str() == url {
                    r.face = image;
                } else {
                    return;
                }
                guard_set_row(s, top, row, r);
            });
        }
    }
}

fn guard_publish(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let g = &s.guard;
    let ui = app.global::<SpaceGuard>();
    ui.set_phase(if g.loading && g.items.is_empty() && g.tops.is_empty() {
        FeedPhase::Loading
    } else {
        g.phase
    });
    ui.set_refreshing(g.loading && g.footer != FooterPhase::Loading);
    ui.set_error(g.error.as_str().into());
    ui.set_footer(g.footer);
    ui.set_footer_error(g.footer_error.as_str().into());
    ui.set_scroll_token(g.scroll_token);
}

fn guard_clicked(top: bool, i: i32) {
    let uid = with_state(|s| {
        let list = if top { &s.guard.tops } else { &s.guard.items };
        list.get(usize::try_from(i).ok()?)?.uid
    })
    .flatten();
    if let Some(uid) = uid.filter(|&u| u > 0) {
        crate::nav::open_space(uid);
    }
}

// ------------------------------------------------------------------ 调试

/// `KK_NAV` 的 `space-upower…`（`rest` 是去掉 `-upower` 之后的部分）：空串
/// 打开当前空间的充电排行，`-tab=n` 切档位，`-open=n` 点第 n 行。
pub fn debug_upower(rest: &str) -> bool {
    let num = |p: &str| rest.strip_prefix(p).and_then(|n| n.parse::<i32>().ok());
    if rest.is_empty() {
        open_upower_current();
    } else if let Some(n) = num("-tab=") {
        upower_select(usize::try_from(n).unwrap_or(0));
    } else if let Some(n) = num("-open=") {
        upower_clicked(n);
    } else {
        return false;
    }
    true
}

/// `KK_NAV` 的 `space-guard…`：空串打开当前空间的舰队，`-open=n` / `-top=n`
/// 点列表 / 前三名的第 n 个，`-more` 取下一页。
pub fn debug_guard(rest: &str) -> bool {
    let num = |p: &str| rest.strip_prefix(p).and_then(|n| n.parse::<i32>().ok());
    if rest.is_empty() {
        open_guard_current();
    } else if let Some(n) = num("-open=") {
        guard_clicked(false, n);
    } else if let Some(n) = num("-top=") {
        guard_clicked(true, n);
    } else if rest == "-more" {
        guard_load(false);
    } else {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_follow_the_baseline() {
        assert_eq!(upower_title("某人", Some(12)), "某人的充电排行榜(12)");
        assert_eq!(upower_title("某人", None), "某人的充电排行榜");
        assert_eq!(guard_title("某人", Some("2")), "某人的舰队(2)");
        assert_eq!(guard_title("某人", None), "某人的舰队");
    }

    #[test]
    fn guard_rows_carry_the_pendant() {
        let r = guard_row(&GuardItem {
            username: Some("a".to_owned()),
            guard_level: Some(1),
            ..GuardItem::default()
        });
        assert_eq!(r.name.as_str(), "a");
        assert!(r.pendant_url.contains("a454275d"));
        assert_eq!(r.face_url.as_str(), "");
    }
}
