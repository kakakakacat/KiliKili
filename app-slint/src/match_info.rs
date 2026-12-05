//! 比赛详情（#656，EPIC #357 模块 11）。
//!
//! 对应 Flutter `MatchInfoPage` / `MatchInfoController`。规则都在 Rust 业务
//! crate 里，这里只管什么时候取、怎么摆：
//!
//! - **赛事**：`bili_api::match_info::fetch_match_info`（主账号），成功后才开
//!   评论区（基线 `getMatchInfo` 成功才 `queryData`）。服务端没给 `contest`、或
//!   两队缺一支时不画赛事卡、只摆评论区（基线 `Success(null)` / `try` 退成空白）。
//! - **赛事卡**：`bili_core::match_view::card` 排出赛段与时间、比分位、按钮；
//!   队徽走 `covers.rs` 的图片缓存。
//! - **按钮**：观看直播 / 直播间进直播间（#577 的入口，`nav::open_live_room`），
//!   回放按链接路由打开（基线 `PiliScheme.routePushFromUrl`，这里同
//!   `dyn_feed::open_link`）。
//! - **评论区**：类型 27、`oid` 是比赛 id（基线 `replyType = 27`），复用
//!   `reply.rs`（#494）。
//!
//! 与基线不同的地方：基线赛事取失败时页面一直停在评论区的骨架屏，这里摆出
//! 错误与「重试」。
//!
//! 入口：综合搜索的赛事卡（`search_result`）、动态赛事附加卡与各处链接
//! （`dyn_feed::open_link` → `bili_domain::link_route` 的 `Match`）。
//!
//! 调试（`KK_NAV`）：`match=<id>` 打开比赛详情，`match-button=k` 点第 k 个按钮。

use std::cell::RefCell;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::match_view::{self, MatchButton, MatchCard};
use bili_domain::error::DomainError;
use bili_domain::match_info::MatchContest;
use slint::{ComponentHandle, Image, ModelRc, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::Covers;
use crate::reply::Target;
use crate::session::{Session, api};
use crate::{AppWindow, FeedPhase, MatchFeed};

/// 页号（`app.slint` 的 `page`）。
pub const PAGE: i32 = 102;

/// 比赛的评论区类型（基线 `MatchInfoController.replyType`）。
const REPLY_KIND: i64 = 27;

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    /// 当前比赛；0 = 还没打开过。
    cid: i64,
    generation: u64,
    buttons: Vec<MatchButton>,
    scroll_token: i32,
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

pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let ui = app.global::<MatchFeed>();
    ui.on_button(button);
    ui.on_retry(reload);
    ui.on_refresh(refresh);
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        cid: 0,
        generation: 0,
        buttons: Vec::new(),
        scroll_token: 0,
    }));
}

/// 打开比赛详情（基线 `Get.toNamed('/matchInfo', parameters: {'cid': …})`）。
pub fn open(cid: i64) {
    if cid <= 0 {
        return;
    }
    crate::nav::open_match(cid);
    show(cid);
}

/// 返回栈回到这场比赛：还是同一场就原样留着（评论区交回这一页），否则重取。
pub fn restore(cid: i64) {
    let same = with_state(|s| s.cid == cid).unwrap_or(false);
    if same {
        crate::reply::open(reply_target(cid), 0, None, None, "", true);
    } else {
        show(cid);
    }
}

fn reply_target(cid: i64) -> Target {
    Target {
        oid: cid,
        kind: REPLY_KIND,
    }
}

/// 换成比赛 `cid`：清空、回顶、取赛事。
fn show(cid: i64) {
    with_state(|s| {
        s.cid = cid;
        s.scroll_token = s.scroll_token.wrapping_add(1);
        if let Some(app) = s.window.upgrade() {
            app.global::<MatchFeed>().set_scroll_token(s.scroll_token);
        }
    });
    reload();
}

/// F5 / ⌘R（基线下拉刷新）：赛事与评论区一起重取。
pub fn refresh() {
    let cid = with_state(|s| s.cid).unwrap_or(0);
    if cid == 0 {
        return;
    }
    reload();
    crate::reply::reload();
}

fn reload() {
    let Some((generation, cid, rt, session)) = with_state(|s| {
        if s.cid == 0 {
            return None;
        }
        s.generation += 1;
        s.buttons.clear();
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<MatchFeed>();
            ui.set_phase(FeedPhase::Loading);
            ui.set_has_card(false);
        }
        Some((s.generation, s.cid, s.rt.clone(), s.session.clone()))
    })
    .flatten() else {
        return;
    };
    // 赛事回来之前评论区先清掉（不让上一场的评论露出来）。
    crate::reply::unavailable("", "");
    rt.spawn(async move {
        let result = fetch(&session, cid).await;
        let _ = slint::invoke_from_event_loop(move || loaded(generation, cid, result));
    });
}

async fn fetch(session: &Session, cid: i64) -> Result<Option<MatchContest>, DomainError> {
    let anon = session.get().await;
    let ctx = session.context(&anon, api::MATCH_INFO);
    let transport = ReqwestTransport::new(TransportConfig::default());
    bili_api::match_info::fetch_match_info(&transport, &ctx, cid).await
}

fn utc_offset() -> i64 {
    i64::from(chrono::Local::now().offset().local_minus_utc())
}

fn loaded(generation: u64, cid: i64, result: Result<Option<MatchContest>, DomainError>) {
    // `None`：作废或失败；`Some(logos)`：成功，`logos` 是要取的队徽。
    let done = with_state(|s| {
        if s.generation != generation {
            return None;
        }
        let app = s.window.upgrade()?;
        let ui = app.global::<MatchFeed>();
        let contest = match result {
            Ok(c) => c,
            Err(e) => {
                ui.set_error(e.detail().into());
                ui.set_phase(FeedPhase::Error);
                return None;
            }
        };
        let now = chrono::Utc::now().timestamp();
        let card = contest
            .as_ref()
            .and_then(|c| match_view::card(c, now, utc_offset()));
        ui.set_phase(FeedPhase::Ready);
        Some(match card {
            Some(card) => put_card(s, &ui, card),
            None => {
                ui.set_has_card(false);
                [String::new(), String::new()]
            }
        })
    })
    .flatten();
    let Some(logos) = done else { return };
    // 赛事成功才开评论区（基线 `getMatchInfo` 成功才 `queryData`）。
    crate::reply::open(reply_target(cid), 0, None, None, "", true);
    load_logos(generation, logos);
}

/// 摆赛事卡，返回要取的两个队徽地址（主、客）。
fn put_card(s: &mut State, ui: &MatchFeed, card: MatchCard) -> [String; 2] {
    ui.set_season(card.season.unwrap_or_default().into());
    ui.set_info(card.info.into());
    ui.set_score(card.score.into());
    ui.set_home_title(card.home.title.unwrap_or_default().into());
    ui.set_away_title(card.away.title.unwrap_or_default().into());
    let kinds: Vec<i32> = card
        .buttons
        .iter()
        .map(|b| match b {
            MatchButton::WatchLive { .. } => 0,
            MatchButton::LiveRoom { .. } => 1,
            MatchButton::Playback { .. } => 2,
        })
        .collect();
    ui.set_buttons(ModelRc::new(VecModel::from(kinds)));
    s.buttons = card.buttons;
    let mut urls = [card.home.logo, card.away.logo];
    for (i, url) in urls.iter_mut().enumerate() {
        let cached = if url.is_empty() {
            None
        } else {
            s.covers.cached(url)
        };
        let img = cached.map(Image::from_rgba8).unwrap_or_default();
        let hit = img.size().width > 0;
        if i == 0 {
            ui.set_home_logo(img);
        } else {
            ui.set_away_logo(img);
        }
        // 已经在缓存里的不用再取。
        if hit {
            url.clear();
        }
    }
    ui.set_has_card(true);
    urls
}

fn load_logos(generation: u64, urls: [String; 2]) {
    let Some((rt, covers)) = with_state(|s| (s.rt.clone(), s.covers.clone())) else {
        return;
    };
    for (i, url) in urls.into_iter().enumerate() {
        if url.is_empty() {
            continue;
        }
        let covers = covers.clone();
        rt.spawn(async move {
            let px = covers.load(&url).await;
            let _ = slint::invoke_from_event_loop(move || {
                let Some(px) = px else { return };
                with_state(|s| {
                    if s.generation != generation {
                        return;
                    }
                    if let Some(app) = s.window.upgrade() {
                        let ui = app.global::<MatchFeed>();
                        if i == 0 {
                            ui.set_home_logo(Image::from_rgba8(px));
                        } else {
                            ui.set_away_logo(Image::from_rgba8(px));
                        }
                    }
                });
            });
        });
    }
}

/// 点了第 `k` 个按钮（基线 `buildMatchBtn` 各按钮的 `onPressed`）。
fn button(k: i32) {
    let Some(b) = with_state(|s| s.buttons.get(usize::try_from(k).ok()?).cloned()).flatten() else {
        return;
    };
    match b {
        MatchButton::WatchLive { room } | MatchButton::LiveRoom { room } => {
            crate::live_room::open_live_room(room);
        }
        MatchButton::Playback { url } => crate::dyn_feed::open_link(Some(&url)),
    }
}

/// `KK_NAV` 的 `match…`（`rest` 是去掉 `match` 之后的部分）。
pub fn debug_run(rest: &str) -> bool {
    if let Some(id) = rest.strip_prefix('=') {
        if let Ok(cid) = id.trim().parse() {
            open(cid);
        }
    } else if let Some(k) = rest
        .strip_prefix("-button=")
        .and_then(|n| n.trim().parse().ok())
    {
        button(k);
    } else {
        return false;
    }
    true
}
