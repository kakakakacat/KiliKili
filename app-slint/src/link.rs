//! 链接路由的宿主一侧（「链接路由②」#660，判定在 `bili_domain::link_route`，#647）。
//!
//! 对应基线的四个入口，调用处按基线那一处用的是哪个来选：
//!
//! - [`push_from_url`] / [`push_with`]：`PiliScheme.routePushFromUrl` /
//!   `routePush`（评论区里的链接带上评论区类型与 oid）；
//! - [`handle_webview`]：`PageUtils.handleWebview`，看「使用外部浏览器打开链接」
//!   设置（#624）：开着时认不出的链接交给系统浏览器；
//! - [`in_app_webview`]：`PageUtils.inAppWebview`，按同一个设置选内置网页还是
//!   系统浏览器；
//! - [`webview`]：基线直接 `Get.toNamed('/webview')` 的地方（不看设置）。
//!
//! 这里只按 [`Route`] / [`LinkTarget`] 开页面、开网页，不做判定。`b23.tv`
//! 短链在运行时里展开（`bili_api::short_link::expand`），回到 UI 线程再交给
//! `link_route::resolve_expanded`。
//!
//! 内置网页交给 [`crate::web_page`]（#661）：Windows / macOS 是系统 WebView，
//! 其余平台在那里退回系统浏览器。应用内还没迁的目标页按
//! 「「…」还没迁移到这个版本」提示。

use std::cell::RefCell;

use bili_domain::article::ArticleKind;
use bili_domain::link_route::{self, LinkContext, LinkTarget, Pending, RelationKind, Route};
use bili_domain::web_page::UaType;
use slint::{ComponentHandle, Weak};
use tokio::runtime::Handle;

use crate::AppWindow;

/// 「使用外部浏览器打开链接」（基线 `Pref.openInBrowser`，设置页 #624）。
const KEY_OPEN_IN_BROWSER: &str = "openInBrowser";

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle) {
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
    }));
}

fn window() -> Option<AppWindow> {
    STATE.with_borrow(|s| s.as_ref().and_then(|s| s.window.upgrade()))
}

fn toast(text: &str) {
    if let Some(app) = window() {
        crate::toast::show(&app, text, false);
    }
}

fn not_migrated(what: &str) {
    toast(&format!("「{what}」还没迁移到这个版本"));
}

fn open_in_browser() -> bool {
    crate::store::current_settings().bool(KEY_OPEN_IN_BROWSER)
}

// ─────────────────────────── 入口 ───────────────────────────

/// 基线 `PiliScheme.routePushFromUrl(url)`。空链接什么也不做。
pub fn push_from_url(url: &str) {
    push_with(url, &LinkContext::default());
}

/// 同 [`push_from_url`]，可选的链接（卡片上的 `jump_url` 之类）。
pub fn push_opt(url: Option<&str>) {
    if let Some(url) = url {
        push_from_url(url);
    }
}

/// 基线 `PiliScheme.routePush(uri, businessId:, oid:)`：评论区 / 消息里的链接
/// 带上所在评论区，影响 `bilibili://following` 是否按评论定位。
pub fn push_with(url: &str, ctx: &LinkContext) {
    let url = url.trim();
    if url.is_empty() {
        return;
    }
    go(link_route::resolve(url, ctx));
}

/// 基线 `PageUtils.handleWebview(url, inApp:)`。
pub fn handle_webview(url: &str, in_app: bool) {
    let url = url.trim();
    if url.is_empty() {
        return;
    }
    go(link_route::handle_webview(url, in_app, open_in_browser()));
}

/// 同 [`handle_webview`]（`inApp: false`），可选的链接。
pub fn handle_webview_opt(url: Option<&str>) {
    if let Some(url) = url {
        handle_webview(url, false);
    }
}

/// 基线 `PageUtils.inAppWebview(url)`：不认链接，按设置开内置网页或系统浏览器。
/// 内置网页带 `inApp`：网页里点的链接不再走链接路由。
pub fn in_app_webview(url: &str) {
    match link_route::in_app_webview(url, open_in_browser()) {
        Route::Web(url) => crate::web_page::open(
            &url,
            crate::web_page::Opts {
                in_app: true,
                ..crate::web_page::Opts::default()
            },
        ),
        route => go(route),
    }
}

/// 基线直接 `Get.toNamed('/webview', parameters: {'url': …})` 的地方：不看设置，
/// 开内置网页。
pub fn webview(url: &str) {
    go(Route::Web(url.to_owned()));
}

/// 同 [`webview`]，指定 UA 类型（基线路由参数 `uaType`）。
pub fn webview_ua(url: &str, ua: UaType) {
    crate::web_page::open(
        url,
        crate::web_page::Opts {
            ua,
            ..crate::web_page::Opts::default()
        },
    );
}

/// 基线 `PageUtils.launchURL`：交给系统浏览器（分享菜单的「浏览器打开」、
/// 检查更新的下载页之类）。
pub fn launch(url: &str) {
    if let Err(e) = webbrowser::open(url) {
        eprintln!("[link] 打开 {url} 失败：{e}");
        toast("打开失败");
    }
}

// ─────────────────────────── 按去向开 ───────────────────────────

/// 按去向开（网页页里拦下来的导航也走这里）。
pub fn go(route: Route) {
    match route {
        Route::Open(target) => open(target),
        Route::Web(url) => open_web(&url),
        Route::External(url) => launch(&url),
        Route::Unknown(text) => toast(&text),
        Route::Expand(pending) => expand(pending),
        Route::Ignored => {}
    }
}

/// 内置网页（基线 `_toWebview`）。
fn open_web(url: &str) {
    crate::web_page::open(url, crate::web_page::Opts::default());
}

/// 短链展开后接着走（基线 `UrlUtils.parseRedirectUrl` 之后的 `_fullPathPush`）。
fn expand(pending: Pending) {
    let Some(rt) = STATE.with_borrow(|s| s.as_ref().map(|s| s.rt.clone())) else {
        return;
    };
    rt.spawn(async move {
        let location = bili_api::short_link::expand(&pending.url).await;
        let _ = slint::invoke_from_event_loop(move || {
            go(link_route::resolve_expanded(pending, location.as_deref()));
        });
    });
}

/// 认出来的应用内页面。基线在路由里先取 cid 再进视频页，这里交给视频页自己取。
fn open(target: LinkTarget) {
    match target {
        LinkTarget::Root => {
            if let Some(app) = window() {
                app.invoke_switch_root(0);
            }
        }
        LinkTarget::Video {
            aid,
            bvid,
            cid,
            part,
            progress_ms,
            root_rpid,
            second_rpid,
        } => open_video(
            aid,
            bvid.as_deref(),
            cid,
            part,
            progress_ms,
            bili_domain::reply_jump::ReplyJump::new(root_rpid, second_rpid),
        ),
        // 番剧 / 影视详情播放页（#903，基线 `viewPgc`）。季 id 在链接里是字符串。
        LinkTarget::Pgc {
            season_id,
            ep_id,
            progress_ms,
        } => crate::nav::open_pgc(season_id.and_then(|s| s.parse().ok()), ep_id, progress_ms),
        // 课堂（课程）详情播放页（#919，基线 `viewPugv`）。
        LinkTarget::Pugv { season_id, ep_id } => {
            crate::nav::open_pugv(season_id.and_then(|s| s.parse().ok()), ep_id, None, None);
        }
        LinkTarget::Space { mid } => {
            if let Ok(mid) = mid.parse() {
                crate::nav::open_space(mid);
            }
        }
        LinkTarget::RealName { .. } => not_migrated("实名认证信息"),
        LinkTarget::Relation { mid, kind } => {
            let Ok(mid) = mid.parse() else { return };
            match kind {
                RelationKind::Follow => crate::follow::open(mid, None),
                RelationKind::Fans => crate::follow::open_fans(mid, None),
                RelationKind::Followed => crate::follow_type::open_followed(mid, None),
            }
        }
        LinkTarget::SubDetail { season_id } => crate::sub::open_detail(season_id, None),
        LinkTarget::Live { room_id } => crate::live_room::open_live_room(room_id),
        LinkTarget::Dyn { id: Some(id), .. } => crate::dyn_detail::open_id(&id),
        LinkTarget::Dyn { rid: Some(rid), .. } => {
            // 基线 `pushDynFromId(rid:)`：相簿之类按评论区类型 2 取。
            if let Ok(rid) = rid.parse() {
                crate::dyn_detail::open_rid(rid, 2);
            }
        }
        LinkTarget::Dyn { .. } => {}
        LinkTarget::Article { cvid } => crate::article::open(ArticleKind::Read, &cvid),
        LinkTarget::ArticleList { id } => crate::article::open_list(&id),
        LinkTarget::Comment { .. } => not_migrated("评论详情"),
        LinkTarget::Search { keyword } => open_search(keyword),
        LinkTarget::FavDetail { media_id } => {
            if let Ok(id) = media_id.parse() {
                crate::fav_detail::open(id);
            }
        }
        // 播放列表（倒序、连播）还没迁：先进这条视频。
        LinkTarget::Playlist { bvid, .. } => open_video(None, Some(&bvid), None, None, None, None),
        LinkTarget::Topic { id } => crate::topic::open(&id, ""),
        LinkTarget::History => open_page(crate::history::HISTORY_PAGE),
        LinkTarget::Favorite { tab } => {
            open_page(crate::fav::FAV_PAGE);
            let tab = link_route::fav_tab_index(tab.as_deref());
            if tab > 0
                && let Some(app) = window()
            {
                app.global::<crate::Fav>()
                    .invoke_select_tab(i32::try_from(tab).unwrap_or(0));
            }
        }
        // 基线另开一页放首页的「直播」「排行榜」；Slint 里它们是首页的标签，
        // 回首页切过去。
        LinkTarget::LiveArea => home_tab(HOME_TAB_LIVE),
        LinkTarget::Rank => home_tab(HOME_TAB_RANK),
        LinkTarget::Login => open_page(crate::login::LOGIN_PAGE),
        LinkTarget::Download => open_page(crate::download::pages::OFFLINE_PAGE),
        LinkTarget::MusicDetail { music_id } => crate::music::open(&music_id),
        LinkTarget::Match { cid } => {
            if let Ok(cid) = cid.parse() {
                crate::match_info::open(cid);
            }
        }
        LinkTarget::Audio { oid } => crate::audio::open_audio_card(Some(oid)),
        LinkTarget::Bubble { id } => crate::bubble::open(&id),
        LinkTarget::Vote {
            vote_id,
            dynamic_id,
        } => crate::dyn_vote::open(vote_id, dynamic_id),
        // `bilibili://browser/?url=`：基线不看外部浏览器设置。
        LinkTarget::Browser { url } => open_web(&url),
    }
}

/// 首页「直播」标签（`app.slint` 的 `tabs` 第 0 个）。
const HOME_TAB_LIVE: i32 = 0;
/// 首页「分区」标签（排行榜，第 3 个）。
const HOME_TAB_RANK: i32 = 3;

fn home_tab(tab: i32) {
    if let Some(app) = window() {
        app.invoke_switch_root(0);
        app.set_current_tab(tab);
    }
}

fn open_page(page: i32) {
    if let Some(app) = window() {
        app.invoke_open_page(page);
    }
}

/// 视频页。bvid 链接里的大小写不一定规整，交给 `bvid` 换一遍；只有 aid 时换成
/// BV 号。起播位置和评论锚点是独立的意图。
fn open_video(
    aid: Option<i64>,
    bvid: Option<&str>,
    cid: Option<i64>,
    part: Option<i64>,
    progress_ms: Option<i64>,
    jump: Option<bili_domain::reply_jump::ReplyJump>,
) {
    let bvid = bvid
        .and_then(bili_protocol::bvid::video_bvid_from_input)
        .or_else(|| aid.and_then(bili_protocol::bvid::av_to_bv));
    let Some(bvid) = bvid else {
        return;
    };
    if let Some(jump) = jump {
        let resume = (cid.is_some() || part.is_some() || progress_ms.is_some()).then_some(
            crate::detail::Resume {
                cid,
                page: part,
                start_ms: progress_ms,
            },
        );
        crate::nav::open_video_comment(&bvid, resume, jump);
    } else if cid.is_none() && part.is_none() && progress_ms.is_none() {
        crate::nav::open_video(&bvid);
    } else {
        crate::nav::open_video_at(
            &bvid,
            crate::detail::Resume {
                cid,
                page: part,
                start_ms: progress_ms,
            },
        );
    }
}

/// 有关键词进结果页（基线 `/searchResult`），没有进搜索页。
fn open_search(keyword: Option<String>) {
    let Some(app) = window() else { return };
    match keyword {
        Some(word) => {
            app.global::<crate::SearchFeed>()
                .set_result_keyword(word.clone().into());
            crate::nav::open_page(4);
            app.global::<crate::SearchResults>()
                .invoke_open(word.into());
        }
        None => app.invoke_open_page(3),
    }
}
