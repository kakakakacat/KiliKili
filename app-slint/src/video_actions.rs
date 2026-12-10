//! 视频详情页的点赞 / 投币 / 一键三连（#757）。
//!
//! 照基线 `lib/pages/video/introduction/ugc/controller.dart` 的
//! `queryAllStatus` / `actionLikeVideo` / `actionTriple`、
//! `common_intro_controller.dart` 的 `onPayCoin` 与 `triple_mixin.dart`。按钮怎么
//! 变、能不能投、长按多久算三连都在 `bili_domain::triple_action` /
//! `bili_domain::video_action`（与音频页 #654 同一套）；接口是
//! `bili_api::video_write`（点赞、投币走 APP 端 `access_key` + 签名，三连走 Web
//! 端 cookie + csrf）与 `bili_api::video_page::fetch_relation`。这里只发请求、开框、
//! 提示。
//!
//! - **没登录**：点赞、投币、长按三连都提示「账号未登录」（基线同）。
//! - **初值**：进详情页先按详情接口的计数摆（全灭），登录了再查一次
//!   `archive/relation` 点亮已赞 / 已投币。收藏的高亮仍归收藏面板（#427）。
//! - **三连**：收藏生效时转告收藏面板点亮、计数加一。
//!
//! 与基线的已知差异（写进 PR）：
//!
//! - 投币框没有硬币余额（「硬币不足」提示与按余额置灰）：用户信息里的余额
//!   Slint 还没有接；基线是全屏一页，这里是按内容定高的弹窗（素材与动画照基线，
//!   见 `ui/coin_dialog.slint`，同音频页）；
//! - 三连进行中只把三个按钮一起点亮，没有转圈的进度；
//! - 没有点踩（基线详情页的「不喜欢」按钮，设计稿这一排只有四项）。
//!
//! 调试：`KK_NAV=…:video-like`、`video-triple`、`video-coin`、`video-coin-pay=n`、
//! `video-coin-like`；`video-coin-show` 不查登录直接摆出投币框（出图用）。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::{RequestContext, TransportConfig};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_api::video_page::VideoRef;
use bili_api::video_write::{self, AppAuth};
use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::triple_action::{self, CoinGate, TripleActions};
use bili_domain::video::VideoDetail;
use bili_domain::video_action;
use bili_domain::video_page::VideoRelation;
use slint::{ComponentHandle, Weak};
use tokio::runtime::Handle;

use crate::fav_panel::{self, Host};
use crate::session::Session;
use crate::store::Store;
use crate::{AppWindow, DetailFeed};

/// 移动端长按三连更短（基线 `PlatformUtils.isMobile`）。
const MOBILE: bool = cfg!(any(target_os = "android", target_os = "ios"));

/// 「同时点赞」（基线 `SettingBoxKey.coinWithLike`，默认关；与音频页同一个键）。
const KEY_COIN_WITH_LIKE: &str = "coinWithLike";

/// 按账号表选账号用的完整接口（基线 `Api.likeVideo` / `coinVideo` /
/// `ugcTriple` / `videoRelation`，都落主账号）。
const API_LIKE: &str = "https://app.bilibili.com/x/v2/view/like";
const API_COIN: &str = "https://app.bilibili.com/x/v2/view/coin/add";
const API_TRIPLE: &str = video_write::path::UGC_TRIPLE;
const API_RELATION: &str = bili_api::video_page::path::RELATION;

/// 三连额外带的桌面端 UA（基线 `BrowserUa.pc`，不带会被风控拦）。
const PC_UA: &str = bili_api::defaults::PC_USER_AGENT;

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    store: Rc<Store>,
    /// 当前这条稿件；0 是还没有。
    aid: i64,
    bvid: String,
    /// 版权类型（2 是转载，只能投 1 枚）。
    copyright: i32,
    actions: TripleActions,
    /// 「已查过关系」的 `(aid, mid)`：同一条再摆一次时不重查，登录 / 换号后重查。
    relation_for: Option<(i64, i64)>,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

fn toast(text: &str) {
    if let Some(app) = with_state(|s| s.window.upgrade()).flatten() {
        crate::toast::show(&app, text, false);
    }
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, session: Arc<Session>, store: Rc<Store>) {
    STATE.with_borrow_mut(|s| {
        *s = Some(State {
            window: app.as_weak(),
            rt,
            session,
            store,
            aid: 0,
            bvid: String::new(),
            copyright: 1,
            actions: TripleActions::default(),
            relation_for: None,
        });
    });
    let g = app.global::<DetailFeed>();
    g.set_triple_delay(i64::try_from(triple_action::triple_hold_ms(MOBILE)).unwrap_or(255));
    g.on_like_tap(like);
    g.on_triple_start(triple_start);
    g.on_triple(triple);
    g.on_coin_tap(coin_tap);
    g.on_coin_pay(|n| coin_pay(i64::from(n)));
    g.on_coin_toggle_like(coin_toggle_like);
}

/// 摆出一条稿件（`detail::show`）：按详情的计数建初值；登录了再查关系点亮。
/// 同一条再摆一次（刷新、返回命中缓存）时保留本页点过的状态。
pub fn bind(bvid: &str, aid: i64, detail: Option<&VideoDetail>) {
    let fetch = with_state(|s| {
        let stat = detail.and_then(|d| d.stat.as_ref());
        let mid = s.session.main_account().and_then(|a| a.mid());
        // 换了稿件，或换了号 / 退出登录（上次查关系的账号不是现在这个）：按详情
        // 的计数重建，免得别的账号点过的状态还亮着。
        let account_changed = s.relation_for.is_some_and(|(_, m)| Some(m) != mid);
        if s.aid != aid || account_changed {
            s.aid = aid;
            s.bvid = bvid.to_owned();
            s.actions = video_action::video_actions(
                stat.map_or(0, |st| st.like),
                stat.map_or(0, |st| st.coin),
                None,
            );
            s.relation_for = None;
        }
        s.copyright = detail
            .and_then(|d| d.copyright)
            .and_then(|c| i32::try_from(c).ok())
            .unwrap_or(1);
        if let Some(app) = s.window.upgrade() {
            app.global::<DetailFeed>().set_coin_open(false);
        }
        publish(s);
        let mid = mid?;
        if aid <= 0 || s.relation_for == Some((aid, mid)) {
            return None;
        }
        s.relation_for = Some((aid, mid));
        Some((
            s.rt.clone(),
            s.session.clone(),
            stat.map(|st| (st.like, st.coin)),
        ))
    })
    .flatten();
    let Some((rt, session, counts)) = fetch else {
        return;
    };
    let bvid = bvid.to_owned();
    rt.spawn(async move {
        let result = fetch_relation(&session, aid, bvid).await;
        let _ = slint::invoke_from_event_loop(move || match result {
            Ok(rel) => with_state(|s| {
                if s.aid != aid {
                    return;
                }
                let (like, coin) = counts.unwrap_or((s.actions.like, s.actions.coin));
                s.actions = video_action::video_actions(like, coin, Some(&rel));
                publish(s);
            })
            .unwrap_or(()),
            // 查不到就按全灭摆着（基线 `queryAllStatus` 失败时什么也不做），
            // 允许下次摆出时再查。
            Err(e) => {
                eprintln!("[video-actions] 查稿件关系失败：{}", e.detail());
                with_state(|s| {
                    if s.aid == aid {
                        s.relation_for = None;
                    }
                });
            }
        });
    });
}

async fn fetch_relation(
    session: &Session,
    aid: i64,
    bvid: String,
) -> Result<VideoRelation, DomainError> {
    let ctx = web_context(session, API_RELATION)?;
    let transport = ReqwestTransport::new(TransportConfig::default());
    bili_api::video_page::fetch_relation(
        &transport,
        &ctx,
        &VideoRef {
            aid: Some(aid),
            bvid: Some(bvid),
        },
    )
    .await
}

fn publish(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let g = app.global::<DetailFeed>();
    let a = &s.actions;
    g.set_like(bili_core::display_format::count(a.like).into());
    g.set_liked(a.has_like);
    g.set_coin(bili_core::display_format::count(a.coin).into());
    g.set_coined(a.has_coin());
}

fn logged_in(s: &State) -> bool {
    s.session.main_account().is_some()
}

/// Web 写接口的上下文：账号的 cookie 与 csrf；没登录（或账号不完整）报「账号未登录」。
fn web_context(session: &Session, api: &str) -> Result<RequestContext, DomainError> {
    session
        .account_for(api)
        .as_ref()
        .and_then(bili_api::account_request::web_context)
        .ok_or_else(|| DomainError::new(ErrorKind::Auth, "账号未登录"))
}

/// APP 写接口的上下文与签名材料：`app.bilibili.com`、不带 cookie（基线
/// `RustVideoWrite._appContext`）。
fn app_context(session: &Session, api: &str) -> Result<(RequestContext, AppAuth), DomainError> {
    let account = session.account_for(api);
    let mut ctx = account
        .as_ref()
        .and_then(bili_api::account_request::web_context)
        .ok_or_else(|| DomainError::new(ErrorKind::Auth, "账号未登录"))?;
    bili_api::video_rcmd::APP_BASE_URL.clone_into(&mut ctx.base_url);
    ctx.cookie = None;
    ctx.csrf = None;
    let auth = AppAuth {
        appkey: bili_api::defaults::APP_KEY.to_owned(),
        appsec: bili_api::defaults::APP_SEC.to_owned(),
        access_key: bili_api::account_request::access_key(account.as_ref()),
        ts: chrono::Utc::now().timestamp(),
    };
    Ok((ctx, auth))
}

/// 当前稿件与会话；没登录时提示「账号未登录」并返回 `None`。
fn ready() -> Option<(Handle, Arc<Session>, i64, String)> {
    let got = with_state(|s| {
        if !logged_in(s) {
            return None;
        }
        Some((s.rt.clone(), s.session.clone(), s.aid, s.bvid.clone()))
    })
    .flatten();
    let Some(got) = got else {
        toast("账号未登录");
        return None;
    };
    (got.2 > 0).then_some(got)
}

/// 发一个写请求，回到界面线程处理。`aid` 用来丢掉换了稿件之后才回来的结果。
fn write<R: Send + 'static>(
    f: impl FnOnce(
        Arc<Session>,
        i64,
        String,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<R, DomainError>> + Send>,
    > + Send
    + 'static,
    done: impl FnOnce(&mut State, R) -> String + Send + 'static,
) {
    let Some((rt, session, aid, bvid)) = ready() else {
        return;
    };
    rt.spawn(async move {
        let result = f(session, aid, bvid).await;
        let _ = slint::invoke_from_event_loop(move || match result {
            // `done` 只改状态、交回提示文案：提示要等借用放开再弹，`toast` 自己
            // 还要借一次 `STATE`，在 `with_state` 里调会重复借用而崩溃。
            Ok(r) => {
                let text = with_state(|s| (s.aid == aid).then(|| done(s, r))).flatten();
                if let Some(text) = text {
                    toast(&text);
                }
            }
            Err(e) => toast(e.detail()),
        });
    });
}

/// 点赞 / 取消点赞（基线 `actionLikeVideo`），成功提示服务端的文案。
fn like() {
    let Some(like) = with_state(|s| !s.actions.has_like) else {
        return;
    };
    write(
        move |session, aid, _| {
            Box::pin(async move {
                let (ctx, auth) = app_context(&session, API_LIKE)?;
                let transport = ReqwestTransport::new(TransportConfig::default());
                let prepared = video_write::like_request(aid, like, &auth);
                video_write::send_parsed(&transport, &ctx, &prepared, video_write::parse_like_toast)
                    .await
            })
        },
        move |s, server| {
            s.actions.liked(like);
            publish(s);
            video_action::like_toast(like, server.as_deref())
        },
    );
}

/// 按住点赞到时间（基线 `onStartTriple`）：没登录、已三连只提示。
fn triple_start() -> bool {
    let Some((logged, done)) = with_state(|s| {
        (
            logged_in(s),
            s.actions.has_triple(fav_panel::faved(Host::Detail)),
        )
    }) else {
        return false;
    };
    if !logged {
        toast("账号未登录");
        return false;
    }
    if done {
        toast("已完成三连");
    }
    !done
}

/// 三连（基线 UGC `actionTriple`）。
fn triple() {
    write(
        |session, aid, bvid| {
            Box::pin(async move {
                let mut ctx = web_context(&session, API_TRIPLE)?;
                // 基线额外带 origin / referer / 桌面 UA（不带会被风控拦），同名头覆盖。
                let referer = format!("{}/video/{bvid}", bili_api::defaults::WWW_BASE_URL);
                let extra = [
                    ("origin", bili_api::defaults::WWW_BASE_URL.to_owned()),
                    ("referer", referer),
                    ("user-agent", PC_UA.to_owned()),
                ];
                ctx.headers
                    .retain(|(k, _)| !extra.iter().any(|(e, _)| k.eq_ignore_ascii_case(e)));
                ctx.headers
                    .extend(extra.into_iter().map(|(k, v)| (k.to_owned(), v)));
                let transport = ReqwestTransport::new(TransportConfig::default());
                let prepared = video_write::ugc_triple_request(aid);
                video_write::send_parsed(&transport, &ctx, &prepared, video_write::parse_ugc_triple)
                    .await
            })
        },
        |s, receipt| {
            let outcome = video_action::video_tripled(&mut s.actions, &receipt);
            if outcome.fav {
                fav_panel::mark_faved(Host::Detail, s.aid, true);
            }
            publish(s);
            outcome.toast.to_owned()
        },
    );
}

/// 点「投币」（基线 `actionCoinVideo`）。
fn coin_tap() {
    let Some(gate) = with_state(|s| {
        logged_in(s).then(|| {
            (
                s.actions.coin_gate(s.copyright),
                s.store.settings().bool(KEY_COIN_WITH_LIKE),
            )
        })
    }) else {
        return;
    };
    let Some((gate, with_like)) = gate else {
        toast("账号未登录");
        return;
    };
    match gate {
        CoinGate::LimitReached => toast("达到投币上限啦~"),
        CoinGate::Open {
            single_only,
            paid_one,
        } => {
            let Some(app) = with_state(|s| s.window.upgrade()).flatten() else {
                return;
            };
            let g = app.global::<DetailFeed>();
            g.set_coin_single_only(single_only);
            g.set_coin_paid_one(paid_one);
            g.set_coin_with_like(with_like);
            g.set_coin_open(true);
        }
    }
}

fn coin_toggle_like() {
    let Some((app, v)) = with_state(|s| {
        let v = !s.store.settings().bool(KEY_COIN_WITH_LIKE);
        s.store.set_setting(KEY_COIN_WITH_LIKE, v);
        Some((s.window.upgrade()?, v))
    })
    .flatten() else {
        return;
    };
    app.global::<DetailFeed>().set_coin_with_like(v);
}

/// 投币框里点了投几枚（基线 `onPayCoin`）。不自动重试：重发会多扣硬币
/// （ADR-013），失败了让用户自己再按一次。
fn coin_pay(coins: i64) {
    let Some((app, with_like)) = with_state(|s| {
        Some((
            s.window.upgrade()?,
            s.store.settings().bool(KEY_COIN_WITH_LIKE),
        ))
    })
    .flatten() else {
        return;
    };
    let g = app.global::<DetailFeed>();
    if !triple_action::can_pay(coins, g.get_coin_paid_one()) {
        return;
    }
    g.set_coin_open(false);
    write(
        move |session, aid, _| {
            Box::pin(async move {
                let (ctx, auth) = app_context(&session, API_COIN)?;
                let transport = ReqwestTransport::new(TransportConfig::default());
                let prepared = video_write::coin_request(aid, coins, i64::from(with_like), &auth);
                video_write::send_write(&transport, &ctx, &prepared).await
            })
        },
        move |s, ()| {
            s.actions.coined(coins, with_like);
            publish(s);
            "投币成功".to_owned()
        },
    );
}

/// 返回键先关投币框。关了返回 `true`。
pub fn close_top() -> bool {
    let Some(app) = with_state(|s| s.window.upgrade()).flatten() else {
        return false;
    };
    let g = app.global::<DetailFeed>();
    if g.get_coin_open() {
        g.set_coin_open(false);
        return true;
    }
    false
}

/// 调试（`KK_NAV`）：`video-like`、`video-triple`、`video-coin`、`video-coin-pay=n`、
/// `video-coin-like`；`video-coin-show` 不查登录直接摆出投币框（出图用）。认出了返回 `true`。
pub fn debug_run(action: &str) -> bool {
    let (name, value) = action.split_once('=').unwrap_or((action, ""));
    match name {
        "video-like" => like(),
        "video-triple" => {
            if triple_start() {
                triple();
            }
        }
        "video-coin" => coin_tap(),
        "video-coin-pay" => coin_pay(value.parse().unwrap_or(1)),
        "video-coin-like" => coin_toggle_like(),
        "video-coin-show" => {
            if let Some(app) = with_state(|s| s.window.upgrade()).flatten() {
                app.global::<DetailFeed>().set_coin_open(true);
            }
        }
        _ => return false,
    }
    true
}
