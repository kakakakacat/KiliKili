//! 共同关注与「我关注的人也关注了 TA」（#468，EPIC #352 模块 6）。
//!
//! 对应基线 `v0.1.0:lib/pages/follow_type/`：`FollowSamePage`（`/sameFollowing`，
//! 接口 `/x/relation/same/followings`）与 `FollowedPage`（`/followed`，接口
//! `/x/relation/followings/followed_upper`）。两页共用一套列表（基线
//! `FollowTypeController` / `FollowTypePageState`）：网格、每格最宽两张小卡、
//! 行高 66，列表项同关注页（基线 `FollowItem`，没有关注按钮）。接口都在 Rust
//! （`bili_api::relation::fetch_same_following` / `fetch_followed_up`），到底判定
//! `mine::reached_total`（总数缺省当 0，同基线 `total.value = response.total ?? 0`）。
//!
//! - **入口**：空间头部「xx 等人也关注了TA」→ [`open_followed`]；别人的关注页
//!   「我们的共同关注」的「查看更多」→ [`open_same`]（[`crate::follow`]）。
//! - **标题**：共同关注是「我与<昵称>的共同关注」（还没昵称时只写「共同关注」），
//!   另一页是「我关注的<总数>人也关注了<昵称|TA>」，总数随首屏回来更新。没带
//!   昵称时取一次用户卡片（基线 `queryUserName`）。
//! - 两个接口只读却要 csrf（服务端要求），上下文与 csrf 都来自主账号；没登录
//!   时同基线照发，服务端回错误，显示在错误态里。
//! - 点人进 UP 主空间。返回栈里只记页号：同一时间只有一份，返回到它时就是最后
//!   打开的那一份（同 [`crate::space_arc`]）。
//!
//! 调试：`KK_NAV=…:follow-same=<mid>` / `followed=<mid>` 打开，`followed-open=n`
//! 点第 n 个（两页都用这个）。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::error::DomainError;
use bili_domain::mine;
use bili_domain::user_list::{FollowList, FollowUser};
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::{Covers, Pixels};
use crate::session::{Session, api};
use crate::{AppWindow, FeedPhase, FollowCard, FollowType, FooterPhase};

/// 页号（`app.slint` 的 `page`）。
pub const PAGE: i32 = 36;

/// 哪一页。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// 共同关注。
    Same,
    /// 我关注的人里也关注了 TA 的。
    Followed,
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    kind: Kind,
    mid: i64,
    name: Option<String>,
    total: i64,
    items: Vec<FollowUser>,
    cards: Rc<VecModel<FollowCard>>,
    phase: FeedPhase,
    error: String,
    footer: FooterPhase,
    footer_error: String,
    page: i64,
    end: bool,
    loading: bool,
    /// 每次打开 / 刷新加一，丢掉在飞的旧结果。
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
    let ui = app.global::<FollowType>();
    let cards = Rc::new(VecModel::default());
    ui.set_items(ModelRc::from(cards.clone()));
    ui.on_refresh(|| {
        scroll_top();
        load(true);
    });
    ui.on_load_more(|| load(false));
    ui.on_retry(retry);
    ui.on_clicked(clicked);
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        kind: Kind::Same,
        mid: 0,
        name: None,
        total: 0,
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

/// 标题（基线两页 `appBar` 的字）。
fn title(kind: Kind, name: Option<&str>, total: i64) -> String {
    match kind {
        Kind::Same => match name {
            Some(n) => format!("我与{n}的共同关注"),
            None => "共同关注".to_owned(),
        },
        Kind::Followed => format!("我关注的{total}人也关注了{}", name.unwrap_or("TA")),
    }
}

/// 打开共同关注（基线 `FollowSamePage.toFollowSamePage`）。
pub fn open_same(mid: i64, name: Option<String>) {
    open(Kind::Same, mid, name);
}

/// 打开「我关注的人也关注了 TA」（基线 `FollowedPage.toFollowedPage`）。
pub fn open_followed(mid: i64, name: Option<String>) {
    open(Kind::Followed, mid, name);
}

fn open(kind: Kind, mid: i64, name: Option<String>) {
    with_state(|s| {
        s.kind = kind;
        s.mid = mid;
        s.name = name;
        s.total = 0;
        s.generation += 1;
        s.items.clear();
        s.cards.set_vec(Vec::new());
        s.phase = FeedPhase::Loading;
        s.footer = FooterPhase::Idle;
        s.loading = false;
        s.end = false;
        s.page = 1;
        publish(s);
    });
    scroll_top();
    crate::nav::open_page(PAGE);
    load_name();
    load(true);
}

fn scroll_top() {
    with_state(|s| {
        s.scroll_token = s.scroll_token.wrapping_add(1);
        if let Some(app) = s.window.upgrade() {
            app.global::<FollowType>().set_scroll_token(s.scroll_token);
        }
    });
}

/// 没带昵称：取一次用户卡片（基线 `queryUserName`）。
fn load_name() {
    let Some((mid, rt, session)) = with_state(|s| {
        s.name
            .is_none()
            .then(|| (s.mid, s.rt.clone(), s.session.clone()))
    })
    .flatten() else {
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let anon = session.get().await;
        let ctx = session.context(&anon, api::MEMBER_CARD_INFO);
        let name = bili_api::space::fetch_member_card(&transport, &ctx, mid)
            .await
            .ok()
            .and_then(|c| c.name);
        let _ = slint::invoke_from_event_loop(move || {
            with_state(|s| {
                // 按 mid 认（刷新也会加 generation，但人没换）。
                if s.mid == mid && s.name.is_none() {
                    s.name = name;
                    publish(s);
                }
            });
        });
    });
}

/// 错误态的「重试」与页脚的「点击重试」。
fn retry() {
    let fresh = with_state(|s| {
        if s.phase == FeedPhase::Ready {
            s.footer = FooterPhase::Idle;
            false
        } else {
            true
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
            s.loading = false;
            s.footer = FooterPhase::Idle;
        } else if s.loading || s.end || s.phase != FeedPhase::Ready || s.footer != FooterPhase::Idle
        {
            return None;
        }
        s.loading = true;
        if !fresh {
            s.footer = FooterPhase::Loading;
        }
        publish(s);
        Some((
            s.kind,
            s.mid,
            s.page,
            s.generation,
            s.rt.clone(),
            s.session.clone(),
        ))
    })
    .flatten();
    let Some((kind, mid, page, generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let result = fetch(&session, kind, mid, page).await;
        if let Err(e) = &result {
            crate::login::note_error_code(e.code());
        }
        let _ = slint::invoke_from_event_loop(move || loaded(generation, fresh, result));
    });
}

async fn fetch(
    session: &Session,
    kind: Kind,
    mid: i64,
    page: i64,
) -> Result<FollowList, DomainError> {
    let transport = ReqwestTransport::new(TransportConfig::default());
    let anon = session.get().await;
    let path = match kind {
        Kind::Same => api::SAME_FOLLOWING,
        Kind::Followed => api::FOLLOWED_UP,
    };
    // 只读却要 csrf（服务端要求）：基线把主账号的 csrf 当查询参数传，没登录
    // 时是空串。
    let ctx = session.context(&anon, path);
    let csrf = ctx
        .csrf
        .as_ref()
        .map(|c| c.expose().clone())
        .unwrap_or_default();
    match kind {
        Kind::Same => {
            bili_api::relation::fetch_same_following(&transport, &ctx, mid, Some(page), &csrf).await
        }
        Kind::Followed => {
            bili_api::relation::fetch_followed_up(&transport, &ctx, mid, page, &csrf).await
        }
    }
}

fn loaded(generation: u64, fresh: bool, result: Result<FollowList, DomainError>) {
    with_state(|s| {
        if s.generation != generation {
            return;
        }
        s.loading = false;
        match result {
            Ok(page) => {
                // 基线 `getDataList`：`total.value = response.total ?? 0`。
                s.total = page.total.unwrap_or(0);
                if fresh {
                    s.items.clear();
                    s.cards.set_vec(Vec::new());
                }
                let from = s.cards.row_count();
                let empty = page.list.is_empty();
                for u in &page.list {
                    s.cards.push(crate::follow::card(u, false));
                }
                s.items.extend(page.list);
                s.page += 1;
                s.end = empty || mine::reached_total(s.items.len(), Some(s.total));
                s.phase = FeedPhase::Ready;
                s.error.clear();
                s.footer = if s.end {
                    FooterPhase::End
                } else {
                    FooterPhase::Idle
                };
                load_faces(s, from);
            }
            Err(e) => {
                if fresh || s.items.is_empty() {
                    s.phase = FeedPhase::Error;
                    s.error = e.detail().to_owned();
                } else {
                    s.footer = FooterPhase::Error;
                    s.footer_error = e.detail().to_owned();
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
    let ui = app.global::<FollowType>();
    ui.set_title(title(s.kind, s.name.as_deref(), s.total).into());
    ui.set_phase(s.phase);
    ui.set_refreshing(s.loading && s.footer != FooterPhase::Loading);
    ui.set_error(s.error.as_str().into());
    ui.set_footer(s.footer);
    ui.set_footer_error(s.footer_error.as_str().into());
}

fn load_faces(s: &State, from: usize) {
    let generation = s.generation;
    for row in from..s.cards.row_count() {
        let Some(url) = s
            .cards
            .row_data(row)
            .map(|c| c.face_url.to_string())
            .filter(|u| !u.is_empty())
        else {
            continue;
        };
        if let Some(px) = s.covers.cached(&url) {
            put_face(s, row, &url, px);
            continue;
        }
        let covers = s.covers.clone();
        s.rt.spawn(async move {
            if let Some(px) = covers.load(&url).await {
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| {
                        if s.generation == generation {
                            put_face(s, row, &url, px);
                        }
                    });
                });
            }
        });
    }
}

fn put_face(s: &State, row: usize, url: &str, px: Pixels) {
    if let Some(mut card) = s.cards.row_data(row)
        && card.face_url.as_str() == url
    {
        card.face = Image::from_rgba8(px);
        s.cards.set_row_data(row, card);
    }
}

/// 点第 `i` 个人进 UP 主空间（基线 `FollowItem` 的 `/member?mid=`）。
fn clicked(i: i32) {
    let mid = usize::try_from(i)
        .ok()
        .and_then(|i| with_state(|s| s.items.get(i).map(|u| u.mid)).flatten());
    if let Some(mid) = mid {
        crate::nav::open_space(mid);
    }
}

// ------------------------------------------------------------------ 调试

/// `KK_NAV` 的 `follow-same=<mid>` / `followed=<mid>` / `followed-open=n`
/// （`rest` 是去掉 `follow-same` / `followed` 之后的部分）。
pub fn debug_run(kind: Kind, rest: &str) {
    if let Some(mid) = rest.strip_prefix('=').and_then(|n| n.parse().ok()) {
        open(kind, mid, None);
    } else if let Some(n) = rest.strip_prefix("-open=").and_then(|n| n.parse().ok()) {
        clicked(n);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_follow_the_baseline() {
        assert_eq!(title(Kind::Same, Some("甲"), 0), "我与甲的共同关注");
        assert_eq!(title(Kind::Same, None, 3), "共同关注");
        assert_eq!(
            title(Kind::Followed, Some("甲"), 12),
            "我关注的12人也关注了甲"
        );
        assert_eq!(title(Kind::Followed, None, 0), "我关注的0人也关注了TA");
    }
}
