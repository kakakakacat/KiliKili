//! 收藏页：标签栏 + 我创建的收藏夹（#424，EPIC #351 模块 5）。
//!
//! 对应基线 `FavPage` 与 `FavVideoPage` / `FavController`。接口在 Rust
//! （`bili_api::fav::fav_folder_list_request`，主账号），公开 / 私密判定在
//! `bili_domain::mine`；这里只管什么时候取、把结果摆到界面上。
//!
//! - **标签**：「视频」在这里；其余六个（追番、追剧、专栏、笔记、话题、课堂）
//!   在 [`crate::fav_tabs`]（#426）。顶栏的新建 / 排序 / 搜索只在「视频」标签显示
//!   （基线 `_showVideoFavMenu`）。
//! - **到底**：空页，或服务端 `has_more == false`（基线 `getDataList`）。
//! - **没登录**：不发请求，直接显示「账号未登录」（基线 `queryData`）。
//! - **顶栏**：新建收藏夹与收藏夹排序在 [`crate::fav_edit`]（#425）；搜索打开收藏夹搜索页，
//!   以第一个收藏夹为准、`type = 1`（基线如此：在全部收藏夹里搜）。
//! - **点开**：进收藏夹详情（[`crate::fav_detail`]）；在详情页删掉收藏夹后
//!   回来，这一项从列表摘掉（基线 `res == true` 时 `removeAt`）。
//!
//! 调试：`KK_NAV=…:fav` 打开本页，`fav-open=n` 点开第 n 个收藏夹。

use std::cell::RefCell;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::image_url;
use bili_domain::error::DomainError;
use bili_domain::fav::{FavFolder, FavFolderList};
use bili_domain::mine;
use slint::{ComponentHandle, Image, Weak};
use tokio::runtime::Handle;

use crate::covers::Covers;
use crate::session::{Session, api};
use crate::slots::SlotList;
use crate::swap_slots::{Stage, SwapList};
use crate::{AppWindow, Fav, FavFolderCard, FeedPhase, FolderSlotSet, FooterPhase};

/// 收藏页的页号（`app.slint` 的 `page`）。
pub const FAV_PAGE: i32 = 15;

/// 每页条数（基线 `ps: 20`）。
const PAGE_SIZE: i64 = 20;

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    covers: Arc<Covers>,
    folders: Vec<FavFolder>,
    /// 界面只摆可见区附近的几张（#938）。
    cards: SwapList<FavFolderCard>,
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

fn window() -> Option<AppWindow> {
    with_state(|s| s.window.upgrade()).flatten()
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let ui = app.global::<Fav>();
    ui.on_open(open);
    ui.on_refresh(|| {
        let tab = window().map_or(0, |app| app.global::<Fav>().get_tab());
        if tab == 0 {
            scroll_top();
            load(true);
        } else {
            crate::fav_tabs::refresh();
        }
    });
    ui.on_load_more(|| load(false));
    ui.on_retry(retry);
    ui.on_clicked(clicked);
    ui.on_select_tab(|i| {
        let Some(app) = window() else {
            return;
        };
        let ui = app.global::<Fav>();
        if ui.get_tab() == i && i == 0 {
            // 基线：点已选中的「视频」回到顶部。
            scroll_top();
        }
        ui.set_tab(i);
        crate::fav_tabs::show(i);
    });
    ui.on_create(crate::fav_edit::open_create);
    ui.on_sort(crate::fav_edit::open_folder_sort);
    ui.on_search(search);
    // 只有一份，建好就摆上；可见区直接交给它，不经 `with_state`（见 `swap_slots::Stage`）。
    let cards = SwapList::default();
    let stage = Stage::default();
    stage.show(&cards);
    ui.on_arrange(move |view, fresh| stage.arrange(&view, fresh));
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        session,
        covers,
        folders: Vec::new(),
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

/// 打开收藏页（压栈时；基线每次进页面都是新控制器）。从详情页返回不走这里。
fn open() {
    if let Some(app) = window() {
        app.global::<Fav>().set_tab(0);
    }
    crate::fav_tabs::reset();
    with_state(|s| {
        s.folders.clear();
        s.cards.set_vec(Vec::new());
        s.phase = FeedPhase::Loading;
        publish(s);
    });
    scroll_top();
    load(true);
}

/// 登录、登出、换主账号之后调（`mine::account_changed`）：按新账号重取。
/// 未登录态（#769）就在收藏页上点「登录」，登录后列表不能停在原先那次
/// 「账号未登录」；登出则回到未登录态，不留上个账号的收藏夹。
pub fn account_changed() {
    open();
}

fn scroll_top() {
    with_state(|s| {
        s.scroll_token = s.scroll_token.wrapping_add(1);
        if let Some(app) = s.window.upgrade() {
            app.global::<Fav>().set_scroll_token(s.scroll_token);
        }
    });
}

fn retry() {
    let fresh = with_state(|s| s.phase != FeedPhase::Ready).unwrap_or(true);
    if !fresh {
        with_state(|s| s.footer = FooterPhase::Idle);
    }
    load(fresh);
}

fn load(fresh: bool) {
    let job = with_state(|s| {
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
        // 基线：没登录不发请求。
        let Some(mid) = s.session.main_account().and_then(|a| a.mid()) else {
            s.phase = FeedPhase::Error;
            s.error = "账号未登录".to_owned();
            s.folders.clear();
            s.cards.set_vec(Vec::new());
            publish(s);
            return None;
        };
        s.loading = true;
        if !fresh {
            s.footer = FooterPhase::Loading;
        }
        publish(s);
        Some((mid, s.page, s.generation, s.rt.clone(), s.session.clone()))
    })
    .flatten();
    let Some((mid, page, generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let anon = session.get().await;
        let ctx = session.context(&anon, api::USER_FAV_FOLDER);
        let req = bili_api::fav::fav_folder_list_request(mid, page, PAGE_SIZE);
        let result =
            bili_api::fav::fetch(&transport, &ctx, &req, bili_api::fav::parse_fav_folder_list)
                .await;
        if let Err(e) = &result {
            crate::login::note_error_code(e.code());
        }
        let _ = slint::invoke_from_event_loop(move || loaded(generation, fresh, result));
    });
}

fn loaded(generation: u64, fresh: bool, result: Result<FavFolderList, DomainError>) {
    with_state(|s| {
        if s.generation != generation {
            return;
        }
        s.loading = false;
        match result {
            Ok(list) => {
                if fresh {
                    s.folders.clear();
                    s.cards.set_vec(Vec::new());
                }
                let empty = list.list.is_empty();
                let from = s.cards.row_count();
                s.cards.extend(list.list.iter().map(folder_card));
                s.folders.extend(list.list);
                s.page += 1;
                s.end = empty || list.has_more == Some(false);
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
                if fresh || s.folders.is_empty() {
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
    let ui = app.global::<Fav>();
    ui.set_items(s.cards.items());
    ui.set_slots(FolderSlotSet {
        rows: s.cards.rows(),
        spots: s.cards.spots(),
        extent: s.cards.extent(),
    });
    ui.set_phase(s.phase);
    ui.set_refreshing(s.loading && s.footer != FooterPhase::Loading);
    ui.set_error(s.error.as_str().into());
    ui.set_footer(s.footer);
    ui.set_footer_error(s.footer_error.as_str().into());
}

/// 公开 / 私密文案（基线 `BiliUtils.isPublicFavText`），判定在 Rust。
pub fn public_text(attr: i64) -> &'static str {
    if mine::fav_folder_is_public(attr) {
        "公开"
    } else {
        "私密"
    }
}

/// 一个收藏夹的卡片：「n个内容 · 公开 · 简介」（基线 `FavVideoItem`）。
fn folder_card(f: &FavFolder) -> FavFolderCard {
    let mut meta = vec![
        format!("{}个内容", f.media_count),
        public_text(f.attr).to_owned(),
    ];
    if let Some(intro) = f.intro.as_deref().filter(|i| !i.is_empty()) {
        meta.push(intro.to_owned());
    }
    FavFolderCard {
        title: f.title.as_str().into(),
        meta: meta.join(" · ").into(),
        cover_url: cover_url(&f.cover).into(),
        ..Default::default()
    }
}

pub fn cover_url(raw: &str) -> String {
    if raw.is_empty() {
        String::new()
    } else {
        image_url::thumbnail(raw, image_url::DEFAULT_QUALITY)
    }
}

fn load_covers(s: &State, from: usize) {
    let generation = s.generation;
    for row in from..s.cards.row_count() {
        let Some(card) = s.cards.row_data(row) else {
            continue;
        };
        let url = card.cover_url.to_string();
        if url.is_empty() {
            continue;
        }
        if let Some(px) = s.covers.cached(&url) {
            put_cover(&s.cards, row, &url, px);
            continue;
        }
        let covers = s.covers.clone();
        s.rt.spawn(async move {
            if let Some(px) = covers.load(&url).await {
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| {
                        if s.generation == generation {
                            put_cover(&s.cards, row, &url, px);
                        }
                    });
                });
            }
        });
    }
}

fn put_cover(model: &SlotList<FavFolderCard>, row: usize, url: &str, px: crate::covers::Pixels) {
    if let Some(mut card) = model.row_data(row)
        && card.cover_url.as_str() == url
    {
        card.cover = Image::from_rgba8(px);
        model.set_row_data(row, card);
    }
}

fn clicked(i: i32) {
    let folder = usize::try_from(i)
        .ok()
        .and_then(|i| with_state(|s| s.folders.get(i).cloned()).flatten());
    if let Some(f) = folder {
        crate::fav_detail::open_folder(&f);
    }
}

/// 顶栏搜索（基线：取列表第一个收藏夹，`type = 1`；列表还没取到时不动）。
fn search() {
    let first = with_state(|s| s.folders.first().cloned()).flatten();
    if let Some(f) = first {
        crate::fav_detail::open_search(f.id, 1, &f.title, f.media_count, true);
    }
}

/// 收藏夹排序页要的那一份（基线：列表取到了才进得去）。
pub struct SortSnapshot {
    pub folders: Vec<FavFolder>,
    pub cards: Vec<FavFolderCard>,
    /// 全部收藏夹都取完了（没取完不让排）。
    pub end: bool,
}

/// 列表取到了时给排序页一份拷贝（卡片连已取到的封面一起）。
pub fn sort_snapshot() -> Option<SortSnapshot> {
    with_state(|s| {
        (s.phase == FeedPhase::Ready && !s.folders.is_empty()).then(|| SortSnapshot {
            folders: s.folders.clone(),
            cards: s.cards.to_vec(),
            end: s.end,
        })
    })
    .flatten()
}

/// 新建了收藏夹：插到第二个（默认收藏夹之后；列表为空时就它一个），基线
/// `list.insert(1, data)`。
pub fn folder_created(f: FavFolder) {
    with_state(|s| {
        let row = if s.folders.is_empty() { 0 } else { 1 };
        s.cards.insert(row, folder_card(&f));
        s.folders.insert(row, f);
        if s.phase != FeedPhase::Ready {
            s.phase = FeedPhase::Ready;
            s.error.clear();
        }
        load_covers(s, row);
        publish(s);
    });
}

/// 收藏夹排序提交成功：列表换成排好的顺序（基线 `loadingState = sortList`）。
pub fn folders_sorted(folders: Vec<FavFolder>, cards: Vec<FavFolderCard>) {
    with_state(|s| {
        s.folders = folders;
        s.cards.set_vec(cards);
        publish(s);
    });
}

/// 在详情页删掉了收藏夹：从列表里摘掉。
pub fn folder_deleted(media_id: i64) {
    with_state(|s| {
        if let Some(row) = s.folders.iter().position(|f| f.id == media_id) {
            s.folders.remove(row);
            s.cards.remove(row);
        }
        publish(s);
    });
}

/// 调试（`KK_NAV=…:fav-open=n`）：点开第 n 个收藏夹。
pub fn debug_open(i: i32) {
    clicked(i);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_card_meta_joins_count_privacy_and_intro() {
        let f = FavFolder {
            title: "默认收藏夹".to_owned(),
            media_count: 12,
            attr: 1,
            intro: Some("简介".to_owned()),
            ..Default::default()
        };
        let c = folder_card(&f);
        assert_eq!(c.title.as_str(), "默认收藏夹");
        assert_eq!(c.meta.as_str(), "12个内容 · 私密 · 简介");
        let f = FavFolder {
            media_count: 0,
            attr: 0,
            intro: Some(String::new()),
            ..Default::default()
        };
        assert_eq!(folder_card(&f).meta.as_str(), "0个内容 · 公开");
    }
}
