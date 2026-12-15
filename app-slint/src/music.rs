//! 音乐（BGM）详情页与「使用该 BGM 的视频」（#655，EPIC #357 模块 11）。
//!
//! 对应基线 `MusicDetailPage` / `MusicDetailController` 与
//! `MusicRecommendPage`。规则都在 Rust 业务 crate 里，这里只管什么时候取、
//! 怎么摆：
//!
//! - **详情**：`bili_api::music::fetch_bgm_detail`（WBI 签名，主账号），成功后
//!   才开评论区（基线 `getMusicDetail` 成功才 `queryData`）。
//! - **详情卡、热度曲线、想听计数**：`bili_core::music_view`（艺人点了去哪、
//!   信息行、榜单数、曲线路径与刻度、想听翻转）。
//! - **想听**：`bili_api::music::update_wish`（传目标状态），未登录提示「请先
//!   登录」，成功后本地翻转、计数加减一（基线不写回详情）。
//! - **评论区**：`oid` 与类型（缺省 47）取自详情的 `music_comment`，复用
//!   `reply.rs`（#494）。
//! - **使用该 BGM 的视频**：`bili_api::music::fetch_bgm_recommend`（推荐槽位），
//!   一次取完（基线 `checkIsEnd` 恒为到底），卡片字在 `music_view::recommend_card`。
//!
//! 与基线不同的地方：
//! - 详情取失败时基线页面一片空白，这里摆出错误与「重试」；
//! - 点标题「搜同名音乐」：基线只有 Android 调起系统音乐 app，其余平台复制
//!   标题；Slint 还没有 Android 的这条平台桥，各平台一律复制标题；
//! - 点封面看大图：Slint 还没有图片查看器，先不响应；
//! - 横屏不分左右两栏（基线可调比例的双栏），一律单栏居中。
//!
//! 入口：视频简介的标签行（`detail.rs`，BGM 标签）与各处链接
//! （`link::push_from_url` → `bili_domain::link_route` 的 `MusicDetail`）。
//!
//! 调试（`KK_NAV`）：`music=<MA…>` 打开音乐详情，`music-videos` 打开使用该 BGM
//! 的视频，`music-wish` 点想听，`music-artist=n` 点第 n 位艺人。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::{RequestContext, TransportConfig};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::image_url;
use bili_core::music_view::{self, ArtistTap, MusicCard};
use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::music::{BgmRecommend, MusicDetail};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::Covers;
use crate::feed_slots::{self, FeedList};
use crate::reply::Target;
use crate::session::{Session, api};
use crate::{
    AppWindow, FeedPhase, FeedSlots, MusicArtist, MusicFeed, MusicTick, MusicVideos, VideoCard,
};

/// 页号（`app.slint` 的 `page`）。
pub const PAGE: i32 = 110;
/// 「使用该 BGM 的视频」的页号。
pub const VIDEOS_PAGE: i32 = 111;

/// 封面、头像的缩略图质量。
const QUALITY: u32 = image_url::DEFAULT_QUALITY;

/// 热度曲线横轴最多写几个日期（基线每天都斜着写一个，见
/// `music_view::heat_chart`）。
const CHART_LABELS: usize = 6;

/// 记住标题与封面的条数：「使用该 BGM 的视频」返回时按 id 找回标题栏。
const HEADERS: usize = 16;

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    /// 当前这首；空 = 还没打开过。
    id: String,
    generation: u64,
    scroll_token: i32,
    card: Option<MusicCard>,
    reply: Option<Target>,
    reply_count: String,
    wished: bool,
    wish_count: i64,
    writing: bool,
    /// 艺人头像（与 `MusicFeed.artists` 一一对应）。
    artists: Rc<VecModel<MusicArtist>>,
    /// （id，标题，封面地址）：最近打开过的几首。
    headers: Vec<(String, String, String)>,

    videos_id: String,
    videos_generation: u64,
    /// 只摆可见区附近的几行（#938）。
    videos: Rc<FeedList>,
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

fn copy(text: &str) {
    if let Some(app) = window() {
        crate::share::copy_text(&app, text, "已复制");
    }
}

pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let artists = Rc::new(VecModel::<MusicArtist>::default());
    let videos = FeedList::attach(&app.global::<FeedSlots>(), feed_slots::MUSIC);
    let ui = app.global::<MusicFeed>();
    ui.set_artists(ModelRc::from(artists.clone()));
    ui.on_retry(reload);
    ui.on_refresh(refresh);
    ui.on_artist(artist);
    ui.on_title_clicked(search_music);
    ui.on_mv(mv);
    ui.on_videos(open_videos);
    ui.on_share(share);
    ui.on_wish(wish);
    let v = app.global::<MusicVideos>();
    v.set_items(videos.items());
    v.on_retry(reload_videos);
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        id: String::new(),
        generation: 0,
        scroll_token: 0,
        card: None,
        reply: None,
        reply_count: String::new(),
        wished: false,
        wish_count: 0,
        writing: false,
        artists,
        headers: Vec::new(),
        videos_id: String::new(),
        videos_generation: 0,
        videos,
    }));
}

// ─────────────────────────── 打开与返回 ───────────────────────────

/// 打开音乐详情（基线 `Get.toNamed('/musicDetail', {'musicId': …})`）。
pub fn open(music_id: &str) {
    let id = music_id.trim();
    if id.is_empty() {
        return;
    }
    crate::nav::open_music(id);
    show(id);
}

/// 返回栈回到这一首：还是同一首就原样留着（评论区交回这一页），否则重取。
pub fn restore(music_id: &str) {
    let same = with_state(|s| {
        (s.id == music_id && s.card.is_some()).then(|| (s.reply, s.reply_count.clone()))
    })
    .flatten();
    match same {
        Some((Some(target), count)) => crate::reply::open(target, 0, None, None, &count, true),
        Some((None, _)) => crate::reply::unavailable("", ""),
        None => show(music_id),
    }
}

/// 换成 `music_id`：清空、回顶、取详情。
fn show(music_id: &str) {
    with_state(|s| {
        s.id = music_id.to_owned();
        s.scroll_token = s.scroll_token.wrapping_add(1);
        if let Some(app) = s.window.upgrade() {
            app.global::<MusicFeed>().set_scroll_token(s.scroll_token);
        }
    });
    reload();
}

/// F5 / ⌘R（基线下拉刷新）：详情与评论区一起重取。
fn refresh() {
    let has_reply = with_state(|s| s.reply.is_some()).unwrap_or(false);
    reload();
    if has_reply {
        crate::reply::reload();
    }
}

fn reload() {
    let Some((generation, id, rt, session)) = with_state(|s| {
        if s.id.is_empty() {
            return None;
        }
        s.generation += 1;
        s.card = None;
        s.reply = None;
        s.writing = false;
        if let Some(app) = s.window.upgrade() {
            app.global::<MusicFeed>().set_phase(FeedPhase::Loading);
        }
        Some((s.generation, s.id.clone(), s.rt.clone(), s.session.clone()))
    })
    .flatten() else {
        return;
    };
    // 详情回来之前评论区先清掉（不让上一首的评论露出来）。
    crate::reply::unavailable("", "");
    rt.spawn(async move {
        let result = fetch(&session, &id).await;
        if result.is_err() {
            // 多半是跨天换了 WBI key：下一次重试重新取会话。
            session.invalidate();
        }
        let _ = slint::invoke_from_event_loop(move || loaded(generation, &id, result));
    });
}

async fn fetch(session: &Session, id: &str) -> Result<MusicDetail, DomainError> {
    let anon = session.get().await;
    let mixin = anon
        .mixin_key
        .clone()
        .ok_or_else(|| DomainError::new(ErrorKind::Network, "WBI 签名密钥获取失败"))?;
    let ctx = session.context(&anon, api::BGM_DETAIL);
    let transport = ReqwestTransport::new(TransportConfig::default());
    let wts = chrono::Utc::now().timestamp();
    bili_api::music::fetch_bgm_detail(&transport, &ctx, id, &mixin, wts).await
}

fn utc_offset() -> i64 {
    i64::from(chrono::Local::now().offset().local_minus_utc())
}

fn thumb(url: &str) -> String {
    image_url::thumbnail(url, QUALITY)
}

fn loaded(generation: u64, id: &str, result: Result<MusicDetail, DomainError>) {
    // `Some((封面, 头像们, 评论区))`：成功，接着取图、开评论区。
    let done = with_state(|s| {
        if s.generation != generation || s.id != id {
            return None;
        }
        let app = s.window.upgrade()?;
        let ui = app.global::<MusicFeed>();
        let d = match result {
            Ok(d) => d,
            Err(e) => {
                ui.set_error(e.detail().into());
                ui.set_phase(FeedPhase::Error);
                return None;
            }
        };
        let card = music_view::card(&d);
        ui.set_title(card.title.clone().into());
        ui.set_publish(card.publish.clone().unwrap_or_default().into());
        ui.set_badges(ModelRc::new(VecModel::from(
            card.badges
                .iter()
                .map(|b| SharedString::from(b.as_str()))
                .collect::<Vec<_>>(),
        )));
        ui.set_has_mv(card.mv.is_some());
        ui.set_info(card.info.clone().into());
        ui.set_heat(card.heat.clone().into());
        ui.set_listen(card.listen.clone().into());
        ui.set_relation(card.relation.clone().into());
        s.artists.set_vec(
            card.artists
                .iter()
                .map(|a| MusicArtist {
                    label: a.label.clone().into(),
                    face: Image::default(),
                    has_face: a.face.is_some(),
                })
                .collect::<Vec<_>>(),
        );
        // 热度曲线。
        let chart = d
            .hot_song_heat
            .as_ref()
            .and_then(|h| music_view::heat_chart(&h.song_heat, utc_offset(), CHART_LABELS));
        ui.set_has_chart(chart.is_some());
        if let Some(c) = chart {
            ui.set_chart_heading(c.heading.into());
            ui.set_chart_line(c.line.into());
            ui.set_chart_area(c.area.into());
            ui.set_chart_y(ModelRc::new(VecModel::from(
                c.y_labels
                    .iter()
                    .map(|l| SharedString::from(l.as_str()))
                    .collect::<Vec<_>>(),
            )));
            ui.set_chart_x(ModelRc::new(VecModel::from(
                c.x_labels
                    .iter()
                    .map(|(at, text)| MusicTick {
                        at: *at as f32,
                        text: text.as_str().into(),
                    })
                    .collect::<Vec<_>>(),
            )));
        }
        // 想听。
        let (wished, wish_count) = music_view::wish_state(&d);
        s.wished = wished;
        s.wish_count = wish_count;
        publish_wish(s, &ui);
        ui.set_show_action_bar(crate::store::current_settings().bool("showDynActionBar"));
        // 封面：缓存命中当场贴上。
        let cover = card.cover.as_deref().map(thumb).unwrap_or_default();
        ui.set_cover(
            s.covers
                .cached(&cover)
                .filter(|_| !cover.is_empty())
                .map(Image::from_rgba8)
                .unwrap_or_default(),
        );
        remember_header(s, id, &card.title, &cover);
        let faces: Vec<String> = card
            .artists
            .iter()
            .map(|a| a.face.as_deref().map(thumb).unwrap_or_default())
            .collect();
        s.reply = music_view::reply_target(&d).map(|(oid, kind)| Target { oid, kind });
        s.reply_count = music_view::reply_count(&d)
            .map(bili_core::display_format::count)
            .unwrap_or_default();
        s.card = Some(card);
        ui.set_phase(FeedPhase::Ready);
        Some((cover, faces, s.reply, s.reply_count.clone()))
    })
    .flatten();
    let Some((cover, faces, reply, count)) = done else {
        return;
    };
    // 详情成功才开评论区（基线 `getMusicDetail` 成功才 `queryData`）。
    match reply {
        Some(target) => crate::reply::open(target, 0, None, None, &count, true),
        None => crate::reply::unavailable("", ""),
    }
    load_images(generation, cover, faces);
}

fn publish_wish(s: &State, ui: &MusicFeed) {
    ui.set_wished(s.wished);
    ui.set_wish_count(bili_core::display_format::count(s.wish_count).into());
}

fn remember_header(s: &mut State, id: &str, title: &str, cover: &str) {
    s.headers.retain(|h| h.0 != id);
    s.headers
        .push((id.to_owned(), title.to_owned(), cover.to_owned()));
    if s.headers.len() > HEADERS {
        s.headers.remove(0);
    }
}

fn load_images(generation: u64, cover: String, faces: Vec<String>) {
    let Some((rt, covers)) = with_state(|s| (s.rt.clone(), s.covers.clone())) else {
        return;
    };
    // 下标 `None` = 封面，`Some(i)` = 第 i 位艺人的头像。
    let jobs = std::iter::once((None, cover))
        .chain(faces.into_iter().enumerate().map(|(i, url)| (Some(i), url)));
    for (slot, url) in jobs {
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
                    let img = Image::from_rgba8(px);
                    match slot {
                        None => {
                            if let Some(app) = s.window.upgrade() {
                                app.global::<MusicFeed>().set_cover(img);
                            }
                        }
                        Some(i) => {
                            if let Some(mut row) = s.artists.row_data(i) {
                                row.face = img;
                                s.artists.set_row_data(i, row);
                            }
                        }
                    }
                });
            });
        });
    }
}

// ─────────────────────────── 卡片上的点击 ───────────────────────────

/// 点了第 `i` 位艺人：有 mid 进空间，否则复制名字（基线 `_buildArtist`）。
fn artist(i: i32) {
    let tap = with_state(|s| {
        s.card
            .as_ref()?
            .artists
            .get(usize::try_from(i).ok()?)
            .map(|a| a.tap.clone())
    })
    .flatten();
    match tap {
        Some(ArtistTap::Space(mid)) => crate::nav::open_space(mid),
        Some(ArtistTap::Copy(name)) => copy(&name),
        None => {}
    }
}

/// 点标题「搜同名音乐」（基线 `_searchMusic`）：非 Android 复制标题；Android
/// 调起音乐 app 的平台桥还没接（见模块文档），一律复制。长按同样复制。
fn search_music() {
    if let Some(title) = with_state(|s| s.card.as_ref().map(|c| c.title.clone())).flatten() {
        copy(&title);
    }
}

/// 「看 MV」（基线 `toVideoPage(bvid, cid, aid)`）：没有 BV 号时按 aid 换算。
fn mv() {
    let Some(link) = with_state(|s| s.card.as_ref()?.mv.clone()).flatten() else {
        return;
    };
    let bvid = link
        .bvid
        .or_else(|| link.aid.and_then(bili_protocol::bvid::av_to_bv));
    if let Some(bvid) = bvid {
        crate::nav::open_video(&bvid);
    }
}

/// 当前这首的分享链接（「保存评论」卡片的来源，#659）；还没打开过为 `None`。
pub fn current_share_url() -> Option<String> {
    with_state(|s| s.id.clone())
        .filter(|id| !id.is_empty())
        .map(|id| music_view::share_url(&id))
}

/// 底栏「分享」（基线 `ShareUtils.shareText(shareUrl)`：桌面复制，移动端系统分享）。
fn share() {
    let Some(id) = with_state(|s| s.id.clone()) else {
        return;
    };
    if id.is_empty() {
        return;
    }
    if let Some(app) = window() {
        crate::share::system_share(&app, &music_view::share_url(&id));
    }
}

fn write_context(session: &Session) -> Result<RequestContext, DomainError> {
    session
        .account_for(api::BGM_WISH)
        .as_ref()
        .and_then(bili_api::account_request::web_context)
        .ok_or_else(|| DomainError::new(ErrorKind::Auth, "请先登录"))
}

/// 底栏「想听」（基线点赞按钮）：未登录提示，传目标状态，成功后本地翻转。
fn wish() {
    let Some(job) = with_state(|s| {
        if s.id.is_empty() || s.card.is_none() || s.writing {
            return None;
        }
        if s.session.main_account().is_none() {
            return Some(Err(()));
        }
        s.writing = true;
        Some(Ok((
            s.id.clone(),
            !s.wished,
            s.rt.clone(),
            s.session.clone(),
        )))
    })
    .flatten() else {
        return;
    };
    let Ok((id, target, rt, session)) = job else {
        toast("请先登录");
        return;
    };
    rt.spawn(async move {
        let result = async {
            let ctx = write_context(&session)?;
            let transport = ReqwestTransport::new(TransportConfig::default());
            bili_api::music::update_wish(&transport, &ctx, &id, target).await
        }
        .await;
        let _ = slint::invoke_from_event_loop(move || wished(&id, result));
    });
}

fn wished(id: &str, result: Result<(), DomainError>) {
    let err = with_state(|s| {
        s.writing = false;
        // 期间换了一首：不动新那首的计数。
        if s.id != id {
            return None;
        }
        match result {
            Ok(()) => {
                (s.wished, s.wish_count) = music_view::wish_toggled(s.wished, s.wish_count);
                if let Some(app) = s.window.upgrade() {
                    publish_wish(s, &app.global::<MusicFeed>());
                }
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

// ─────────────────────────── 使用该 BGM 的视频 ───────────────────────────

/// 点「使用稿件量」（基线 `Get.to(MusicRecommendPage, arguments: (id, item))`）。
fn open_videos() {
    let Some(id) = with_state(|s| s.card.as_ref().map(|_| s.id.clone())).flatten() else {
        return;
    };
    crate::nav::open_music_videos(&id);
    show_videos(&id);
}

/// 返回栈回到「使用该 BGM 的视频」：同一首原样留着，否则重取。
pub fn restore_videos(music_id: &str) {
    let same = with_state(|s| s.videos_id == music_id).unwrap_or(false);
    if !same {
        show_videos(music_id);
    }
}

fn show_videos(music_id: &str) {
    with_state(|s| {
        s.videos_id = music_id.to_owned();
        let header = s.headers.iter().find(|h| h.0 == music_id).cloned();
        let (title, cover) = header.map(|h| (h.1, h.2)).unwrap_or_default();
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<MusicVideos>();
            ui.set_title(title.into());
            // 标题栏的封面就是详情页那张：缓存里一般已经有了。
            ui.set_cover(
                s.covers
                    .cached(&cover)
                    .filter(|_| !cover.is_empty())
                    .map(Image::from_rgba8)
                    .unwrap_or_default(),
            );
            ui.set_scroll_token(ui.get_scroll_token().wrapping_add(1));
        }
    });
    reload_videos();
}

fn reload_videos() {
    let Some((generation, id, rt, session)) = with_state(|s| {
        if s.videos_id.is_empty() {
            return None;
        }
        s.videos_generation += 1;
        s.videos.set_vec(Vec::new());
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<MusicVideos>();
            ui.set_phase(FeedPhase::Loading);
            ui.set_count(SharedString::default());
        }
        Some((
            s.videos_generation,
            s.videos_id.clone(),
            s.rt.clone(),
            s.session.clone(),
        ))
    })
    .flatten() else {
        return;
    };
    rt.spawn(async move {
        let anon = session.get().await;
        let ctx = session.context(&anon, api::BGM_RECOMMEND);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result = bili_api::music::fetch_bgm_recommend(&transport, &ctx, &id).await;
        let _ = slint::invoke_from_event_loop(move || videos_loaded(generation, result));
    });
}

fn videos_loaded(generation: u64, result: Result<Vec<BgmRecommend>, DomainError>) {
    let urls = with_state(|s| {
        if s.videos_generation != generation {
            return None;
        }
        let app = s.window.upgrade()?;
        let ui = app.global::<MusicVideos>();
        let list = match result {
            Ok(l) => l,
            Err(e) => {
                ui.set_error(e.detail().into());
                ui.set_phase(FeedPhase::Error);
                return None;
            }
        };
        let cards: Vec<VideoCard> = list
            .iter()
            .map(music_view::recommend_card)
            .map(|c| {
                let cover_url = c.cover.as_deref().map(thumb).unwrap_or_default();
                VideoCard {
                    title: c.title.into(),
                    up_name: c.up_name.into(),
                    view: c.play.into(),
                    danmaku: c.danmu.into(),
                    duration: c.duration.into(),
                    // 标签摆在日期那一格（基线 `metaBuilder` 也占那一行）。
                    date: c.labels.into(),
                    follow_stat: false,
                    badge: SharedString::default(),
                    corner: SharedString::default(),
                    corner_error: false,
                    glow: Default::default(),
                    cover: s
                        .covers
                        .cached(&cover_url)
                        .filter(|_| !cover_url.is_empty())
                        .map(Image::from_rgba8)
                        .unwrap_or_default(),
                    cover_url: cover_url.into(),
                    bvid: c.bvid.unwrap_or_default().into(),
                    menu: false,
                }
            })
            .collect();
        // 基线：空列表也走错误页（`HttpError`，可重试）。
        ui.set_count(music_view::video_count(cards.len()).into());
        let urls: Vec<(usize, String)> = cards
            .iter()
            .enumerate()
            .filter(|(_, c)| c.cover.size().width == 0 && !c.cover_url.is_empty())
            .map(|(i, c)| (i, c.cover_url.to_string()))
            .collect();
        s.videos.set_vec(cards);
        ui.set_phase(FeedPhase::Ready);
        Some(urls)
    })
    .flatten();
    let Some(urls) = urls else { return };
    let Some((rt, covers)) = with_state(|s| (s.rt.clone(), s.covers.clone())) else {
        return;
    };
    for (row, url) in urls {
        let covers = covers.clone();
        rt.spawn(async move {
            let px = covers.load(&url).await;
            let _ = slint::invoke_from_event_loop(move || {
                let Some(px) = px else { return };
                with_state(|s| {
                    if s.videos_generation == generation {
                        crate::feeds::set_cover(&s.videos, row, &url, &px);
                    }
                });
            });
        });
    }
}

/// `KK_NAV` 的 `music…`（`rest` 是去掉 `music` 之后的部分）。
pub fn debug_run(rest: &str) -> bool {
    if let Some(id) = rest.strip_prefix('=') {
        open(id);
    } else if rest == "-videos" {
        open_videos();
    } else if rest == "-wish" {
        wish();
    } else if let Some(i) = rest
        .strip_prefix("-artist=")
        .and_then(|n| n.trim().parse().ok())
    {
        artist(i);
    } else {
        return false;
    }
    true
}
