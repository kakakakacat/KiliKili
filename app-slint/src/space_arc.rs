//! 最近投币 / 最近点赞的全量页（#461，EPIC #352 模块 6）。
//!
//! 对应基线 `MemberCoinLikeArcPage`（基线是 `MemberCoinArcPage` 与
//! `MemberLikeArcPage` 两份一样的页面）。接口 `bili_api::space::fetch_coin_like_arc`，
//! 点开去哪 `space_rules::space_coin_like_open`；这里只管什么时候取、怎么摆。
//!
//! - **标题**：「我的最近投币」/「<昵称>的最近投币」，点赞那页基线写「…的推荐」。
//! - **翻页**：每页 20 条，空页即到底（基线 `CommonListController`）；首页失败或
//!   为空时同各列表页先自动重试（#376），仍失败显示服务端给的原因（对方关了
//!   隐私设置时就是那句提示）+「重试」，为空显示「没有数据」。
//! - **点开**：视频进详情页；番剧进番剧详情播放页（#904）。长按存封面没有做。
//!
//! 返回栈里只记页号：同一时间只有一份全量页，返回到它时就是最后打开的那一份。
//!
//! 调试：`KK_NAV=…:space=<mid>,…:space-arc=coin|like`，`space-arc-open=n`。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::{display_format, image_url};
use bili_domain::space::{CoinLikeArcItem, CoinLikeArcPage};
use bili_domain::space_rules::{self, SpaceItemOpen};
use slint::{ComponentHandle, Image, Weak};
use tokio::runtime::Handle;

use crate::covers::{Covers, Pixels};
use crate::retry::LoadError;
use crate::session::Session;
use crate::slots::SlotList;
use crate::{AppWindow, FavItemCard, FeedPhase, FooterPhase, SpaceArc};

/// 页号（`app.slint` 的 `page`）。
pub const ARC_PAGE: i32 = 30;

/// 每页条数（基线 `pageSize = 20`）。
const PAGE_SIZE: i64 = 20;

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    mid: i64,
    coin: bool,
    items: Vec<CoinLikeArcItem>,
    /// 网格（#938 虚拟化，见 [`crate::space::grid_slots`]）。
    cards: Rc<SlotList<FavItemCard>>,
    phase: FeedPhase,
    error: String,
    footer: FooterPhase,
    footer_error: String,
    page: i64,
    end: bool,
    loading: bool,
    generation: u64,
    scroll_token: i32,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let ui = app.global::<SpaceArc>();
    let weak = app.as_weak();
    let cards = crate::space::grid_slots(move |extent| {
        if let Some(app) = weak.upgrade() {
            app.global::<SpaceArc>().set_slot_extent(extent);
        }
    });
    ui.set_items(cards.source());
    ui.set_slots(cards.rows(0));
    ui.set_spots(cards.spots(0));
    // 不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    ui.on_arrange({
        let cards = cards.clone();
        move |view, fresh| cards.arrange(&view, fresh)
    });
    ui.on_load_more(|| load(false));
    ui.on_retry(retry);
    ui.on_refresh(|| load(true));
    ui.on_clicked(clicked);
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        mid: 0,
        coin: true,
        items: Vec::new(),
        cards,
        phase: FeedPhase::Loading,
        error: String::new(),
        footer: FooterPhase::Idle,
        footer_error: String::new(),
        page: 1,
        end: false,
        loading: false,
        generation: 0,
        scroll_token: 0,
    }));
}

/// 标题（基线 `'${mid == 我 ? '我' : name}的最近投币'`，点赞页是「…的推荐」）。
fn title(coin: bool, me: bool, name: Option<&str>) -> String {
    let who = if me { "我" } else { name.unwrap_or_default() };
    format!("{who}{}", if coin { "的最近投币" } else { "的推荐" })
}

/// 打开某人的投币（`coin`）/ 点赞全量页。`me` 为看自己。
pub fn open(mid: i64, coin: bool, me: bool, name: Option<String>) {
    with_state(|s| {
        s.mid = mid;
        s.coin = coin;
        s.items.clear();
        s.cards.set_vec(Vec::new());
        s.phase = FeedPhase::Loading;
        s.scroll_token = s.scroll_token.wrapping_add(1);
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<SpaceArc>();
            ui.set_title(title(coin, me, name.as_deref()).into());
            ui.set_scroll_token(s.scroll_token);
        }
    });
    crate::nav::open_page(ARC_PAGE);
    load(true);
}

/// 错误态的「重试」与页脚的「点击重试」。
fn retry() {
    let fresh = with_state(|s| {
        if s.items.is_empty() {
            s.phase = FeedPhase::Loading;
            true
        } else {
            s.footer = FooterPhase::Idle;
            false
        }
    })
    .unwrap_or(true);
    load(fresh);
}

fn load(fresh: bool) {
    let job = with_state(|s| {
        if s.mid <= 0 {
            return None;
        }
        if fresh {
            s.generation += 1;
            s.page = 1;
            s.end = false;
            s.footer = FooterPhase::Idle;
        } else if s.loading || s.end || s.phase != FeedPhase::Ready || s.footer != FooterPhase::Idle
        {
            return None;
        } else {
            s.footer = FooterPhase::Loading;
        }
        s.loading = true;
        publish(s);
        Some((
            s.mid,
            s.coin,
            s.page,
            s.generation,
            s.rt.clone(),
            s.session.clone(),
        ))
    })
    .flatten();
    let Some((mid, coin, page, generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let sess = &session;
        let result = crate::retry::auto_retry(
            if coin { "最近投币" } else { "最近点赞" },
            page == 1,
            |p: &CoinLikeArcPage| p.items.is_empty(),
            || async move { fetch(sess, coin, mid, page).await },
        )
        .await;
        let _ = slint::invoke_from_event_loop(move || loaded(generation, fresh, result));
    });
}

/// 取一页（基线 `RustSpace.coinLikeArc`）：挂在 app 域上、APP 签名，不带 Web
/// cookie，凭主账号的 `access_key` 认人。
async fn fetch(
    session: &Session,
    coin: bool,
    mid: i64,
    page: i64,
) -> Result<CoinLikeArcPage, LoadError> {
    let anon = session.get().await;
    let account = session.main_account();
    let mut ctx = account
        .as_ref()
        .and_then(bili_api::account_request::web_context)
        .unwrap_or_else(|| Session::anonymous_context(&anon));
    bili_api::video_rcmd::APP_BASE_URL.clone_into(&mut ctx.base_url);
    ctx.cookie = None;
    let access_key = bili_api::account_request::access_key(account.as_ref());
    let transport = ReqwestTransport::new(TransportConfig::default());
    Ok(bili_api::space::fetch_coin_like_arc(
        &transport,
        &ctx,
        coin,
        mid,
        page,
        PAGE_SIZE,
        access_key.as_deref(),
        bili_api::defaults::APP_KEY,
        bili_api::defaults::APP_SEC,
        chrono::Utc::now().timestamp(),
    )
    .await?)
}

fn loaded(generation: u64, fresh: bool, result: Result<CoinLikeArcPage, LoadError>) {
    with_state(|s| {
        if s.generation != generation {
            return;
        }
        s.loading = false;
        match result {
            Ok(p) => {
                if fresh {
                    s.items.clear();
                    s.cards.set_vec(Vec::new());
                }
                let from = s.cards.row_count();
                let (now, offset) = clock();
                s.cards
                    .extend(p.items.iter().map(|item| card(item, now, offset)));
                s.end = p.items.is_empty();
                s.items.extend(p.items);
                s.page += 1;
                s.phase = FeedPhase::Ready;
                s.error.clear();
                s.footer = if s.end {
                    FooterPhase::End
                } else {
                    FooterPhase::Idle
                };
                load_covers(s, from);
            }
            Err(e) => {
                if fresh || s.items.is_empty() {
                    s.phase = FeedPhase::Error;
                    s.error = e.message;
                } else {
                    s.footer = FooterPhase::Error;
                    s.footer_error = e.message;
                }
            }
        }
        publish(s);
    });
}

fn publish(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<SpaceArc>();
    // 首页还在取（含自动重试）时整页骨架。
    ui.set_phase(if s.loading && s.items.is_empty() {
        FeedPhase::Loading
    } else {
        s.phase
    });
    ui.set_refreshing(s.loading && s.footer != FooterPhase::Loading);
    ui.set_error(s.error.as_str().into());
    ui.set_footer(s.footer);
    ui.set_footer_error(s.footer_error.as_str().into());
}

fn clock() -> (i64, i64) {
    let now = chrono::Local::now();
    (now.timestamp(), i64::from(now.offset().local_minus_utc()))
}

/// 一张卡（基线 `MemberCoinLikeItem`）：播放 / 弹幕数、时长、投币 / 点赞的日期、
/// 「合作」「互动」角标。
fn card(i: &CoinLikeArcItem, now: i64, offset: i64) -> FavItemCard {
    let count = |n: Option<i64>| n.map(display_format::count).unwrap_or_default();
    FavItemCard {
        title: i.title.clone().unwrap_or_default().into(),
        view: count(i.play).into(),
        danmaku: count(i.danmaku).into(),
        duration: i
            .duration
            .filter(|&d| d > 0)
            .map(display_format::duration)
            .unwrap_or_default()
            .into(),
        date: i
            .ctime
            .map(|t| display_format::relative_date_compact(t, now, offset))
            .unwrap_or_default()
            .into(),
        badge: if i.is_cooperation == Some(true) {
            "合作"
        } else if i.is_steins == Some(true) {
            "互动"
        } else {
            ""
        }
        .into(),
        cover_url: i
            .cover
            .as_deref()
            .filter(|u| !u.is_empty())
            .map(|u| image_url::thumbnail(u, image_url::DEFAULT_QUALITY))
            .unwrap_or_default()
            .into(),
        ..FavItemCard::default()
    }
}

fn load_covers(s: &State, from: usize) {
    for row in from..s.cards.row_count() {
        let Some(url) = s
            .cards
            .row_data(row)
            .map(|c| c.cover_url.to_string())
            .filter(|u| !u.is_empty())
        else {
            continue;
        };
        if let Some(px) = s.covers.cached(&url) {
            put(s, row, &url, px);
            continue;
        }
        let generation = s.generation;
        let covers = s.covers.clone();
        s.rt.spawn(async move {
            if let Some(px) = covers.load(&url).await {
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| {
                        if s.generation == generation {
                            put(s, row, &url, px);
                        }
                    });
                });
            }
        });
    }
}

fn put(s: &State, row: usize, url: &str, px: Pixels) {
    if let Some(mut card) = s.cards.row_data(row)
        && card.cover_url.as_str() == url
    {
        card.cover = Image::from_rgba8(px);
        s.cards.set_row_data(row, card);
    }
}

/// 点开第 `i` 张（`space_rules::space_coin_like_open`）。
fn clicked(i: i32) {
    let Some(item) = usize::try_from(i)
        .ok()
        .and_then(|i| with_state(|s| s.items.get(i).cloned()).flatten())
    else {
        return;
    };
    match space_rules::space_coin_like_open(&item) {
        SpaceItemOpen::Video => {
            if let Some(b) = item
                .param
                .as_deref()
                .and_then(|p| p.parse().ok())
                .and_then(bili_protocol::bvid::av_to_bv)
            {
                crate::nav::open_video(&b);
            }
        }
        // 基线 `viewPgcFromUri(item.uri)`（#904）。
        SpaceItemOpen::PgcUri => {
            crate::nav::open_pgc_uri(item.uri.as_deref().unwrap_or_default(), None);
        }
        SpaceItemOpen::PgcEp => {
            if let Some(ep) = item.param.as_deref().and_then(|p| p.parse().ok()) {
                crate::nav::open_pgc(None, Some(ep), None);
            }
        }
        SpaceItemOpen::Uri | SpaceItemOpen::None => {}
    }
}

/// `KK_NAV` 的 `space-arc…`（`rest` 是去掉 `space-arc` 之后的部分）：
/// `=coin|like` 打开当前空间的投币 / 点赞全量页，`-open=n` 点第 n 张。
pub fn debug_run(rest: &str) -> bool {
    if let Some(which) = rest.strip_prefix('=') {
        if let Some(snap) = crate::space::snapshot() {
            open(snap.mid, which != "like", snap.owner, snap.name);
        }
    } else if let Some(n) = rest.strip_prefix("-open=").and_then(|n| n.parse().ok()) {
        clicked(n);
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
        assert_eq!(title(true, true, Some("x")), "我的最近投币");
        assert_eq!(title(true, false, Some("某人")), "某人的最近投币");
        assert_eq!(title(false, false, Some("某人")), "某人的推荐");
    }

    #[test]
    fn card_badges_and_hidden_duration() {
        let item = CoinLikeArcItem {
            title: Some("t".to_owned()),
            duration: Some(0),
            is_cooperation: Some(true),
            is_steins: Some(true),
            play: Some(12345),
            ..CoinLikeArcItem::default()
        };
        let c = card(&item, 0, 0);
        assert_eq!(c.badge.as_str(), "合作");
        assert_eq!(c.duration.as_str(), "");
        assert_eq!(c.view.as_str(), "1.2万");
    }
}
