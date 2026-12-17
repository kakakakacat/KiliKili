//! 直播「全部标签」页（#572，EPIC #355 模块 9）。
//!
//! 对应基线 `v0.1.0:lib/pages/live_area/`（`LiveAreaPage` / `LiveAreaController`），
//! 入口是首页直播标签右上角的「全部标签」。
//!
//! - **取数**：分区列表 `bili_api::live::fetch_area_list`（「推荐」槽位，App 身份），
//!   失败或为空时按 `retry.rs` 自动重试，仍失败显示原因与「重试」；登录时同时取
//!   常用 `fetch_fav_tags`（主账号，不重试，失败就不显示常用区块，同基线）。
//!   「重试」两样都重取（基线 `onReload` → `onRefresh`）。
//! - **编辑**：登录时顶栏「编辑」/「完成」。编辑中点宫格加入 / 移出常用、点常用
//!   移出，规则在 `bili_domain::live_area::LiveFavEditor`。「完成」时常用取到了
//!   就保存（`bili_api::live_write::set_fav_tag_request`，主账号），成功退出编辑
//!   并提示「设置成功」，失败提示原文、留在编辑中；没取到常用则直接退出编辑。
//! - **点进分区**：非编辑时点宫格或常用去分区详情页（#573，`live_area_detail`）。
//!
//! 与基线的差别：常用不能拖动排序（基线 `SortableWrap`，拖动时还会进入编辑）；
//! 分组只能点标签切换、不能左右滑，切换后宫格回到顶部（基线每组各留滚动位置）。
//!
//! 调试（`KK_NAV`）：`live-area` 打开，`live-area-group=n` 切分组，
//! `live-area-edit` 点「编辑 / 完成」，`live-area-tap=n` 点宫格第 n 格，
//! `live-area-fav=n` 点常用第 n 项。

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::live_write;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::image_url;
use bili_domain::live::{LiveArea, LiveAreaGroup};
use bili_domain::live_area::{self, LiveFavEditor};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;
use virtual_list::{Config, Sizing};

use crate::covers::Covers;
use crate::retry::{LoadError, auto_retry};
use crate::session::{Session, api};
use crate::slots::SlotList;
use crate::{AppWindow, FeedPhase, LiveTagItem, LiveTags};

/// 页号（`app.slint` 的 `page`）。
pub const PAGE: i32 = 64;

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    /// 每次打开、重试都加一，对不上的回调丢掉。
    generation: u64,
    login: bool,
    editing: bool,
    /// 保存请求在途（防连点）。
    saving: bool,
    groups: Vec<LiveAreaGroup>,
    current: usize,
    editor: LiveFavEditor,
    fav_rows: Rc<VecModel<LiveTagItem>>,
    // 常用与当前分组可能引用同一个官方地址；并发时也只取一次。
    pending_icons: HashSet<String>,
    /// 当前分组的宫格，界面只实例化可见区附近的几格（#938）。
    rows: Rc<SlotList<LiveTagItem>>,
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
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let weak = app.as_weak();
    let rows = Rc::new(SlotList::new(
        area_grid_config(),
        1,
        |_: &LiveTagItem| 0,
        move |e| {
            if let Some(app) = weak.upgrade() {
                app.global::<LiveTags>().set_extent(e);
            }
        },
    ));
    let ui = app.global::<LiveTags>();
    let fav_rows = Rc::new(VecModel::default());
    ui.set_fav(fav_rows.clone().into());
    ui.set_items(rows.source());
    ui.set_slots(rows.rows(0));
    ui.set_spots(rows.spots(0));
    // 不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    let list = rows.clone();
    ui.on_arrange(move |view, fresh| list.arrange(&view, fresh));
    ui.on_edit(edit);
    ui.on_select_group(|i| select_group(usize::try_from(i).unwrap_or(usize::MAX)));
    ui.on_tap_item(|i| tap_item(usize::try_from(i).unwrap_or(usize::MAX)));
    ui.on_tap_fav(|i| tap_fav(usize::try_from(i).unwrap_or(usize::MAX)));
    ui.on_retry(|| load(true));
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        generation: 0,
        login: false,
        editing: false,
        saving: false,
        groups: Vec::new(),
        current: 0,
        editor: LiveFavEditor::new(),
        fav_rows,
        pending_icons: HashSet::new(),
        rows,
    }));
}

/// 目录与分区详情共用。格距与 `LiveLabelMetrics.grid-gap` 一致；格高、列数
/// 由 Slint 按字号和窗口宽度报来，此处只给初值。
pub(super) fn area_grid_config() -> Config {
    Config {
        sizing: Sizing::Fixed(48.),
        lanes: 4,
        spacing: 10.,
        cross_spacing: 10.,
        overscan: 200.,
    }
}

/// 首页直播「全部标签」（基线 `Get.to(const LiveAreaPage())`）：每次打开都是
/// 新的一页（基线控制器随页面创建）。
pub fn open() {
    let ready = with_state(|s| {
        s.login = s.session.main_account().is_some();
        s.editing = false;
        s.saving = false;
        s.groups.clear();
        s.current = 0;
        s.editor = LiveFavEditor::new();
        s.rows.set_vec(Vec::new());
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<LiveTags>();
            ui.set_login(s.login);
            ui.set_groups(ModelRc::default());
            ui.set_current(0);
        }
        publish_fav(s);
    })
    .is_some();
    if ready {
        crate::nav::open_page(PAGE);
        load(true);
    }
}

/// 取分区列表与（登录时）常用。`with_fav` 为假时只取分区列表。
fn load(with_fav: bool) {
    let job = with_state(|s| {
        s.generation += 1;
        s.pending_icons.clear();
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<LiveTags>();
            ui.set_phase(FeedPhase::Loading);
            ui.set_error(SharedString::new());
        }
        let fav = with_fav && s.login;
        if fav {
            s.editor.clear_tags();
            publish_fav(s);
        }
        (s.generation, fav, s.rt.clone(), s.session.clone())
    });
    let Some((generation, fav, rt, session)) = job else {
        return;
    };
    if fav {
        let session = session.clone();
        rt.spawn(async move {
            let anon = session.get().await;
            let mut ctx = session.context(&anon, api::LIVE_FAV_TAG);
            bili_api::defaults::LIVE_BASE_URL.clone_into(&mut ctx.base_url);
            let id =
                session.live_identity(&anon, api::LIVE_FAV_TAG, chrono::Local::now().timestamp());
            let transport = ReqwestTransport::new(TransportConfig::default());
            let result = bili_api::live::fetch_fav_tags(&transport, &ctx, &id).await;
            let _ = slint::invoke_from_event_loop(move || fav_loaded(generation, result.ok()));
        });
    }
    rt.spawn(async move {
        let anon = session.get().await;
        let mut ctx = session.context(&anon, api::LIVE_AREA_LIST);
        bili_api::defaults::LIVE_BASE_URL.clone_into(&mut ctx.base_url);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result: Result<Vec<LiveAreaGroup>, LoadError> =
            auto_retry("直播分区", true, Vec::is_empty, || {
                let id = session.live_identity(
                    &anon,
                    api::LIVE_AREA_LIST,
                    chrono::Local::now().timestamp(),
                );
                let (transport, ctx) = (&transport, &ctx);
                async move {
                    bili_api::live::fetch_area_list(transport, ctx, &id)
                        .await
                        .map_err(LoadError::from)
                }
            })
            .await;
        let _ = slint::invoke_from_event_loop(move || areas_loaded(generation, result));
    });
}

fn areas_loaded(generation: u64, result: Result<Vec<LiveAreaGroup>, LoadError>) {
    with_state(|s| {
        if s.generation != generation {
            return;
        }
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let ui = app.global::<LiveTags>();
        match result {
            Ok(groups) => {
                let names: Vec<SharedString> =
                    groups.iter().map(|g| g.name.as_str().into()).collect();
                ui.set_groups(ModelRc::new(VecModel::from(names)));
                s.groups = groups;
                s.current = 0;
                ui.set_current(0);
                ui.set_phase(FeedPhase::Ready);
                show_group(s);
                // 常用接口通常省略 pic；目录到达后可以按同一分区补齐官方图片。
                publish_fav(s);
            }
            Err(e) => {
                eprintln!("[live_area] 取分区列表失败：{e}");
                s.groups.clear();
                ui.set_groups(ModelRc::default());
                ui.set_error(e.message.into());
                ui.set_phase(FeedPhase::Error);
            }
        }
    });
}

fn fav_loaded(generation: u64, tags: Option<Vec<LiveArea>>) {
    with_state(|s| {
        if s.generation != generation {
            return;
        }
        match tags {
            Some(tags) => s.editor.set_tags(tags),
            None => s.editor.clear_tags(),
        }
        publish_fav(s);
        refresh_marks(s);
    });
}

/// 常用区块与编辑状态。
fn publish_fav(s: &mut State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<LiveTags>();
    ui.set_editing(s.editing);
    let tags = s.editor.tags();
    ui.set_fav_loaded(tags.is_some());
    let rows: Vec<LiveTagItem> = tags
        .unwrap_or_default()
        .iter()
        .map(|area| label_row(s, area, fav_icon_url(area, &s.groups)))
        .collect();
    let pending = pending_icons(&rows);
    s.fav_rows.set_vec(rows);
    load_icons(s, pending);
}

pub(super) fn icon_url(area: &LiveArea) -> String {
    area.pic
        .as_deref()
        .filter(|u| !u.is_empty())
        .map(|u| image_url::thumbnail(u, image_url::DEFAULT_QUALITY))
        .unwrap_or_default()
}

// 常用接口通常省略 pic；只按领域层定义的分区身份匹配目录中同一官方图标。
fn fav_icon_url(area: &LiveArea, groups: &[LiveAreaGroup]) -> String {
    let own = icon_url(area);
    if !own.is_empty() || !live_area::can_toggle(area) {
        return own;
    }
    groups
        .iter()
        .flat_map(|group| &group.areas)
        .filter(|candidate| live_area::same_area(candidate, area))
        .map(icon_url)
        .find(|url| !url.is_empty())
        .unwrap_or_default()
}

fn label_row(s: &State, area: &LiveArea, url: String) -> LiveTagItem {
    LiveTagItem {
        name: area.name.clone().unwrap_or_default().into(),
        icon: s
            .covers
            .cached(&url)
            .map(Image::from_rgba8)
            .unwrap_or_default(),
        icon_url: url.into(),
        can_toggle: live_area::can_toggle(area),
        fav: s.editor.is_fav(area),
    }
}

fn pending_icons(rows: &[LiveTagItem]) -> Vec<String> {
    rows.iter()
        .filter(|r| !r.icon_url.is_empty() && r.icon.size().width == 0)
        .map(|r| r.icon_url.to_string())
        .collect()
}

/// 摆当前分组的宫格并取图标。
fn show_group(s: &mut State) {
    let Some(group) = s.groups.get(s.current) else {
        s.rows.set_vec(Vec::new());
        return;
    };
    let rows: Vec<LiveTagItem> = group
        .areas
        .iter()
        .map(|a| label_row(s, a, icon_url(a)))
        .collect();
    let pending = pending_icons(&rows);
    s.rows.set_vec(rows);
    load_icons(s, pending);
}

fn load_icons(s: &mut State, urls: Vec<String>) {
    let generation = s.generation;
    for url in urls {
        if !s.pending_icons.insert(url.clone()) {
            continue;
        }
        let covers = s.covers.clone();
        s.rt.spawn(async move {
            let pixels = covers.load(&url).await;
            let _ = slint::invoke_from_event_loop(move || {
                with_state(|s| {
                    if s.generation != generation {
                        return;
                    }
                    s.pending_icons.remove(&url);
                    let Some(pixels) = pixels else { return };
                    let icon = Image::from_rgba8(pixels);
                    // 等图的过程中用户可能切分组或编辑常用；按当前 URL 而不是旧下标回填。
                    for i in 0..s.rows.row_count() {
                        if let Some(mut row) = s.rows.row_data(i)
                            && row.icon_url.as_str() == url
                        {
                            row.icon = icon.clone();
                            s.rows.set_row_data(i, row);
                        }
                    }
                    for i in 0..s.fav_rows.row_count() {
                        if let Some(mut row) = s.fav_rows.row_data(i)
                            && row.icon_url.as_str() == url
                        {
                            row.icon = icon.clone();
                            s.fav_rows.set_row_data(i, row);
                        }
                    }
                });
            });
        });
    }
}

/// 常用变了：刷新宫格右上角的「+」/「✓」。
fn refresh_marks(s: &State) {
    let Some(group) = s.groups.get(s.current) else {
        return;
    };
    for (i, a) in group.areas.iter().enumerate() {
        if let Some(mut r) = s.rows.row_data(i) {
            let fav = s.editor.is_fav(a);
            if r.fav != fav {
                r.fav = fav;
                s.rows.set_row_data(i, r);
            }
        }
    }
}

fn select_group(i: usize) {
    with_state(|s| {
        if i >= s.groups.len() || i == s.current {
            return;
        }
        s.current = i;
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<LiveTags>();
            ui.set_current(i32::try_from(i).unwrap_or(0));
            ui.set_scroll_token(ui.get_scroll_token() + 1);
        }
        show_group(s);
    });
}

/// 点进分区详情（#573，基线 `parentName ?? ''`）。
fn open_detail(area: &LiveArea) {
    super::live_area_detail::open(
        area.id,
        area.parent_id,
        area.parent_name.as_deref().unwrap_or_default(),
    );
}

/// 点宫格第 `i` 格（基线 `_tagItem` 的 onTap）。
fn tap_item(i: usize) {
    let detail = with_state(|s| {
        let area = s.groups.get(s.current)?.areas.get(i)?.clone();
        if !s.editing {
            return Some(area);
        }
        if s.editor.toggle(&area) {
            publish_fav(s);
            refresh_marks(s);
        }
        None
    })
    .flatten();
    if let Some(area) = detail {
        open_detail(&area);
    }
}

/// 点常用第 `i` 项（基线 `_favTagItem` 的 onTap）。
fn tap_fav(i: usize) {
    let detail = with_state(|s| {
        if !s.editing {
            return s.editor.tags()?.get(i).cloned();
        }
        if s.editor.remove_at(i) {
            publish_fav(s);
            refresh_marks(s);
        }
        None
    })
    .flatten();
    if let Some(area) = detail {
        open_detail(&area);
    }
}

/// 顶栏「编辑」/「完成」（基线 `onEdit`）。
fn edit() {
    let job = with_state(|s| {
        if !s.editing {
            s.editing = true;
            publish_fav(s);
            return None;
        }
        if s.saving {
            return None;
        }
        let Some(tags) = s.editor.save_param() else {
            s.editing = false;
            publish_fav(s);
            return None;
        };
        s.saving = true;
        Some((tags, s.generation, s.rt.clone(), s.session.clone()))
    })
    .flatten();
    let Some((tags, generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let anon = session.get().await;
        let mut ctx = session.context(&anon, api::LIVE_SET_FAV_TAG);
        bili_api::defaults::LIVE_BASE_URL.clone_into(&mut ctx.base_url);
        let id = session.live_identity(
            &anon,
            api::LIVE_SET_FAV_TAG,
            chrono::Local::now().timestamp(),
        );
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result = live_write::send(
            &transport,
            &ctx,
            &live_write::set_fav_tag_request(&tags, &id),
        )
        .await;
        let _ = slint::invoke_from_event_loop(move || saved(generation, result));
    });
}

fn saved(generation: u64, result: Result<(), bili_domain::error::DomainError>) {
    let message = with_state(|s| {
        s.saving = false;
        if s.generation != generation {
            return None;
        }
        match result {
            Ok(()) => {
                s.editing = false;
                publish_fav(s);
                Some("设置成功".to_owned())
            }
            Err(e) => Some(e.detail().to_owned()),
        }
    })
    .flatten();
    if let Some(m) = message {
        toast(&m);
    }
}

/// 调试（`KK_NAV`）。认得就返回 `true`。
pub fn debug_run(action: &str) -> bool {
    let Some(rest) = action.strip_prefix("live-area") else {
        return false;
    };
    let num = |p: &str| rest.strip_prefix(p).and_then(|n| n.parse::<usize>().ok());
    if rest.is_empty() {
        open();
    } else if rest == "-edit" {
        edit();
    } else if let Some(n) = num("-group=") {
        select_group(n);
    } else if let Some(n) = num("-tap=") {
        tap_item(n);
    } else if let Some(n) = num("-fav=") {
        tap_fav(n);
    } else {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn favorite_icon_uses_own_url_or_exact_upstream_area() {
        let favorite = LiveArea {
            id: 7,
            parent_id: 2,
            name: Some("常用名称".into()),
            pic: None,
            parent_name: None,
        };
        let different_parent = LiveArea {
            parent_id: 3,
            pic: Some("https://i0.example-cdn.test/wrong.png".into()),
            ..favorite.clone()
        };
        let exact = LiveArea {
            name: Some("目录名称".into()),
            pic: Some("https://i0.example-cdn.test/area.png".into()),
            ..favorite.clone()
        };
        let groups = [LiveAreaGroup {
            name: "测试分组".into(),
            areas: vec![different_parent.clone()],
        }];
        assert!(fav_icon_url(&favorite, &groups).is_empty());

        let groups = [LiveAreaGroup {
            name: "测试分组".into(),
            areas: vec![different_parent, exact.clone()],
        }];
        assert_eq!(fav_icon_url(&favorite, &groups), icon_url(&exact));
        let custom = LiveArea {
            pic: Some("https://i0.example-cdn.test/favorite.png".into()),
            ..favorite
        };
        assert_eq!(fav_icon_url(&custom, &groups), icon_url(&custom));
    }
}
