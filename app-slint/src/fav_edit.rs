//! 新建 / 编辑收藏夹、收藏夹排序、收藏夹内容排序（#425，EPIC #351 模块 5）。
//!
//! 对应 Flutter `CreateFavPage`、`FavFolderSortPage`、`FavSortPage`。接口都在
//! Rust（`bili_api::fav` 的 `fav_folder_info_request` / `add_folder_request` /
//! `edit_folder_request` / `sort_fav_folder_request` / `sort_fav_request`，
//! 封面 `bili_api::upload::send_upload_image`），字段规则、长度上限、排序串在
//! `bili_domain::mine`（#425）；这里只管什么时候发、把结果摆到界面上。
//!
//! - **入口**：收藏页顶栏「新建」「排序」，收藏夹详情「⋮」里的「排序」
//!   「编辑信息」（只有本人的收藏夹有）。
//! - **封面**：桌面走系统文件对话框（`rfd`）；基线移动端还会先裁成 16:9，
//!   Slint 目前只有桌面，没做裁剪。上传中可取消，失败弹提示。
//! - **排序**：基线是拖动，这里每行一对「上移 / 下移」；每挪一步记一步操作串，
//!   与拖动提交的一致。
//! - **账号**：全部主账号（基线 `RustFav` 按路径查表），没登录时写操作报
//!   「请先登录」。
//!
//! 调试：`KK_NAV=…:fav-create`、`fav-edit=<media_id>`、`fav-cover=<本地图片>`
//! （跳过文件对话框直接上传）、`fav-cover-menu`、`fav-folder-sort`、
//! `fav-item-sort`、`fav-move=from-to`。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::fav::AppSignature;
use bili_api::http::{RequestContext, TransportConfig};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::fav::{FavFolder, FavMedia};
use bili_domain::mine::{self, FAV_INTRO_MAX_CHARS, FAV_TITLE_MAX_CHARS};
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel, Weak};
use tokio::runtime::Handle;
use tokio::task::AbortHandle;

use crate::covers::Covers;
use crate::session::{Session, api};
use crate::{
    AppWindow, FavEdit, FavFolderCard, FavFolderSort, FavItemCard, FavItemSort, FeedPhase,
};

/// 新建 / 编辑页的页号（`app.slint` 的 `page`）。
pub const EDIT_PAGE: i32 = 18;
/// 收藏夹排序页。
pub const FOLDER_SORT_PAGE: i32 = 19;
/// 收藏夹内容排序页。
pub const ITEM_SORT_PAGE: i32 = 20;

/// 封面上传的 `bucket` / `dir`（基线 `RustUpload.beginImage` 的调用点）。
const COVER_BUCKET: &str = "medialist";
const COVER_DIR: &str = "cover";

#[derive(Default)]
struct Edit {
    /// 编辑的收藏夹；新建时为空。
    media_id: Option<i64>,
    /// 编辑时取到的属性位（默认收藏夹的字段规则看它）；新建为空。
    attr: Option<i64>,
    /// 封面地址（上传接口回的、或收藏夹原有的）；空串是没有封面。
    cover: String,
    upload: Option<AbortHandle>,
    /// 每次开始 / 取消上传加一，丢掉过期的结果。
    upload_generation: u64,
    submitting: bool,
    /// 每次打开加一，丢掉上一次打开时在飞的取信息结果。
    generation: u64,
}

#[derive(Default)]
struct FolderSort {
    folders: Vec<FavFolder>,
    cards: Rc<VecModel<FavFolderCard>>,
    submitting: bool,
}

#[derive(Default)]
struct ItemSort {
    media_id: i64,
    items: Vec<FavMedia>,
    cards: Rc<VecModel<FavItemCard>>,
    /// 每挪一步的操作串（`bili_domain::mine::fav_sort_op`），提交时按顺序连接。
    ops: Vec<String>,
    submitting: bool,
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    covers: Arc<Covers>,
    edit: Edit,
    folder: FolderSort,
    item: ItemSort,
}

thread_local! {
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
    let ui = app.global::<FavEdit>();
    ui.on_submit(submit);
    ui.on_retry(load_info);
    ui.on_cover_clicked(cover_clicked);
    ui.on_replace_cover(pick_cover);
    ui.on_remove_cover(|| set_cover(String::new()));
    ui.on_cancel_upload(cancel_upload);
    ui.on_title_edited(|t| clamp_input(&t, FAV_TITLE_MAX_CHARS, true));
    ui.on_intro_edited(|t| clamp_input(&t, FAV_INTRO_MAX_CHARS, false));

    let ui = app.global::<FavFolderSort>();
    ui.on_move(move_folder);
    ui.on_submit(submit_folder_sort);

    let ui = app.global::<FavItemSort>();
    ui.on_move(move_item);
    ui.on_submit(submit_item_sort);
    ui.on_load_more(crate::fav_detail::load_more_for_sort);
    ui.on_retry(crate::fav_detail::load_more_for_sort);

    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        session,
        covers,
        edit: Edit::default(),
        folder: FolderSort::default(),
        item: ItemSort::default(),
    }));
}

/// 写操作的请求上下文：要带 csrf，没登录就没有。
fn write_context(session: &Session, path: &str) -> Result<RequestContext, DomainError> {
    session
        .account_for(path)
        .as_ref()
        .and_then(bili_api::account_request::web_context)
        .ok_or_else(|| DomainError::new(ErrorKind::Auth, "请先登录"))
}

/// 两条排序接口的 APP 签名材料（csrf 被签名覆盖，见 `bili_api::fav`）。
fn signature() -> AppSignature {
    AppSignature {
        appkey: bili_api::defaults::APP_KEY.to_owned(),
        appsec: bili_api::defaults::APP_SEC.to_owned(),
        ts: chrono::Utc::now().timestamp(),
    }
}

fn csrf_of(ctx: &RequestContext) -> String {
    ctx.csrf
        .as_ref()
        .map(|c| c.expose().clone())
        .unwrap_or_default()
}

// ------------------------------------------------------------ 新建 / 编辑

/// 收藏页顶栏「新建收藏夹」。
pub fn open_create() {
    reset_edit(None);
    if let Some(app) = window() {
        app.invoke_open_page(EDIT_PAGE);
    }
}

/// 收藏夹详情「编辑信息」：先取一次收藏夹信息（基线每次进来都取）。
pub fn open_edit(media_id: i64) {
    reset_edit(Some(media_id));
    if let Some(app) = window() {
        app.invoke_open_page(EDIT_PAGE);
    }
    load_info();
}

fn reset_edit(media_id: Option<i64>) {
    with_state(|s| {
        if let Some(h) = s.edit.upload.take() {
            h.abort();
        }
        let generation = s.edit.generation + 1;
        let upload_generation = s.edit.upload_generation + 1;
        s.edit = Edit {
            media_id,
            generation,
            upload_generation,
            ..Edit::default()
        };
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let ui = app.global::<FavEdit>();
        ui.set_editing(media_id.is_some());
        ui.set_phase(if media_id.is_some() {
            FeedPhase::Loading
        } else {
            FeedPhase::Ready
        });
        ui.set_error("".into());
        ui.set_title_text("".into());
        ui.set_intro_text("".into());
        ui.set_is_public(true);
        ui.set_cover_menu(false);
        ui.set_submitting(false);
        publish_fields(s);
        publish_cover(s, None);
    });
}

fn publish_fields(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<FavEdit>();
    let f = mine::fav_edit_fields(s.edit.attr);
    ui.set_show_cover(f.cover);
    ui.set_title_editable(f.title_editable);
    ui.set_show_intro(f.intro);
    ui.set_uploading(s.edit.upload.is_some());
}

/// 把封面写到界面：`px` 为空时按地址去取（缓存命中直接用）。
fn publish_cover(s: &State, px: Option<crate::covers::Pixels>) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<FavEdit>();
    ui.set_has_cover(!s.edit.cover.is_empty());
    if let Some(px) = px {
        ui.set_cover(Image::from_rgba8(px));
        return;
    }
    ui.set_cover(Image::default());
    let url = crate::fav::cover_url(&s.edit.cover);
    if url.is_empty() {
        return;
    }
    if let Some(px) = s.covers.cached(&url) {
        ui.set_cover(Image::from_rgba8(px));
        return;
    }
    let covers = s.covers.clone();
    let raw = s.edit.cover.clone();
    s.rt.spawn(async move {
        if let Some(px) = covers.load(&url).await {
            let _ = slint::invoke_from_event_loop(move || {
                with_state(|s| {
                    if s.edit.cover == raw {
                        publish_cover(s, Some(px));
                    }
                });
            });
        }
    });
}

fn load_info() {
    let job = with_state(|s| {
        let media_id = s.edit.media_id?;
        if let Some(app) = s.window.upgrade() {
            app.global::<FavEdit>().set_phase(FeedPhase::Loading);
        }
        Some((media_id, s.edit.generation, s.rt.clone(), s.session.clone()))
    })
    .flatten();
    let Some((media_id, generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let anon = session.get().await;
        let ctx = session.context(&anon, api::FAV_FOLDER_INFO);
        let req = bili_api::fav::fav_folder_info_request(media_id);
        let result =
            bili_api::fav::fetch(&transport, &ctx, &req, bili_api::fav::parse_fav_folder).await;
        if let Err(e) = &result {
            crate::login::note_error_code(e.code());
        }
        let _ = slint::invoke_from_event_loop(move || info_loaded(generation, result));
    });
}

fn info_loaded(generation: u64, result: Result<FavFolder, DomainError>) {
    with_state(|s| {
        if s.edit.generation != generation {
            return;
        }
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let ui = app.global::<FavEdit>();
        match result {
            Ok(f) => {
                ui.set_title_text(f.title.as_str().into());
                ui.set_intro_text(f.intro.as_deref().unwrap_or_default().into());
                ui.set_is_public(mine::fav_folder_is_public(f.attr));
                ui.set_phase(FeedPhase::Ready);
                s.edit.attr = Some(f.attr);
                s.edit.cover = f.cover;
                publish_fields(s);
                publish_cover(s, None);
            }
            Err(e) => {
                ui.set_error(e.detail().into());
                ui.set_phase(FeedPhase::Error);
            }
        }
    });
}

/// 输入框超长时截断写回（规则在 `bili_domain::mine`）。
fn clamp_input(text: &str, max: usize, title: bool) {
    let clamped = mine::fav_edit_clamp(text, max);
    if clamped.len() == text.len() {
        return;
    }
    if let Some(app) = window() {
        let ui = app.global::<FavEdit>();
        if title {
            ui.set_title_text(clamped.into());
        } else {
            ui.set_intro_text(clamped.into());
        }
    }
}

fn cover_clicked() {
    let state = with_state(|s| (s.edit.upload.is_some(), !s.edit.cover.is_empty()));
    match state {
        // 上传中：只能取消。
        Some((true, _)) | None => {}
        Some((false, true)) => {
            if let Some(app) = window() {
                app.global::<FavEdit>().set_cover_menu(true);
            }
        }
        Some((false, false)) => pick_cover(),
    }
}

/// 选图（桌面：系统文件对话框，模态，返回前事件循环停着）。
fn pick_cover() {
    let picked = rfd::FileDialog::new()
        .set_title("选择封面")
        .add_filter("图片", &["jpg", "jpeg", "png", "webp", "gif", "bmp"])
        .pick_file();
    if let Some(path) = picked {
        upload_cover(&path.to_string_lossy());
    }
}

/// 开始上传一张本地图片当封面。调试入口 `fav-cover=<路径>` 也走这里。
pub fn upload_cover(path: &str) {
    let job = with_state(|s| {
        if let Some(h) = s.edit.upload.take() {
            h.abort();
        }
        s.edit.upload_generation += 1;
        let generation = s.edit.upload_generation;
        let session = s.session.clone();
        let path = path.to_owned();
        let handle = s.rt.spawn(async move {
            let result = match write_context(&session, api::UPLOAD_IMAGE) {
                Ok(ctx) => {
                    let transport = ReqwestTransport::new(TransportConfig::default());
                    bili_api::upload::send_upload_image(
                        &transport,
                        &ctx,
                        &path,
                        COVER_BUCKET,
                        COVER_DIR,
                    )
                    .await
                }
                Err(e) => Err(e),
            };
            let _ = slint::invoke_from_event_loop(move || uploaded(generation, result));
        });
        s.edit.upload = Some(handle.abort_handle());
        publish_fields(s);
    });
    if job.is_none() {
        toast("上传没有开始");
    }
}

fn uploaded(generation: u64, result: Result<String, DomainError>) {
    let error = with_state(|s| {
        if s.edit.upload_generation != generation {
            return None;
        }
        s.edit.upload = None;
        publish_fields(s);
        match result {
            Ok(url) => {
                s.edit.cover = url;
                publish_cover(s, None);
                None
            }
            Err(e) => Some(e.detail().to_owned()),
        }
    })
    .flatten();
    if let Some(e) = error {
        toast(&format!("封面上传失败：{e}"));
    }
}

/// 取消上传：丢掉在飞的请求（基线 `RustUpload` 可取消，取消后不提示）。
fn cancel_upload() {
    with_state(|s| {
        if let Some(h) = s.edit.upload.take() {
            h.abort();
        }
        s.edit.upload_generation += 1;
        publish_fields(s);
    });
}

fn set_cover(url: String) {
    with_state(|s| {
        s.edit.cover = url;
        publish_cover(s, None);
    });
}

/// 离开编辑页（返回）：上传还在跑就取消，免得传完了写到下一次打开的页面上。
pub fn leave_edit() {
    cancel_upload();
}

/// 「完成」（基线：名称为空提示；新建 / 编辑成功后带着结果返回）。
fn submit() {
    let Some(app) = window() else {
        return;
    };
    let ui = app.global::<FavEdit>();
    if ui.get_phase() != FeedPhase::Ready {
        return;
    }
    let title = ui.get_title_text().to_string();
    if mine::fav_edit_check(&title).is_some() {
        toast("名称不能为空");
        return;
    }
    let intro = ui.get_intro_text().to_string();
    let privacy = mine::fav_privacy(ui.get_is_public());
    let job = with_state(|s| {
        if s.edit.submitting {
            return None;
        }
        s.edit.submitting = true;
        ui.set_submitting(true);
        Some((
            s.edit.media_id,
            s.edit.cover.clone(),
            s.edit.generation,
            s.rt.clone(),
            s.session.clone(),
        ))
    })
    .flatten();
    let Some((media_id, cover, generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let path = if media_id.is_some() {
            api::EDIT_FOLDER
        } else {
            api::ADD_FOLDER
        };
        let result = match write_context(&session, path) {
            Ok(ctx) => {
                let transport = ReqwestTransport::new(TransportConfig::default());
                // 新建与编辑是两条幂等级别不同的接口，见 `bili_api::fav`。
                let prepared = match media_id {
                    Some(id) => {
                        bili_api::fav::edit_folder_request(id, &title, &intro, privacy, &cover)
                    }
                    None => bili_api::fav::add_folder_request(&title, &intro, privacy, &cover),
                };
                bili_api::fav::send_parsed(
                    &transport,
                    &ctx,
                    &prepared,
                    bili_api::fav::parse_fav_folder,
                )
                .await
            }
            Err(e) => Err(e),
        };
        let _ = slint::invoke_from_event_loop(move || submitted(generation, media_id, result));
    });
}

fn submitted(generation: u64, media_id: Option<i64>, result: Result<FavFolder, DomainError>) {
    let current = with_state(|s| {
        if s.edit.generation != generation {
            return false;
        }
        s.edit.submitting = false;
        if let Some(app) = s.window.upgrade() {
            app.global::<FavEdit>().set_submitting(false);
        }
        true
    })
    .unwrap_or(false);
    if !current {
        return;
    }
    match result {
        Ok(folder) => {
            toast(if media_id.is_some() {
                "编辑成功"
            } else {
                "创建成功"
            });
            if media_id.is_some() {
                crate::fav_detail::folder_edited(folder);
            } else {
                // 从详情页的收藏面板来的（#427）：插进面板并勾上。
                crate::fav_panel::folder_created(&folder);
                crate::fav::folder_created(folder);
            }
            back_from(EDIT_PAGE);
        }
        Err(e) => toast(e.detail()),
    }
}

/// 仍停在 `page` 时返回上一页（结果回来前用户可能已经自己返回了）。
fn back_from(page: i32) {
    if let Some(app) = window()
        && app.get_page() == page
    {
        crate::nav::back();
    }
}

/// 封面菜单开着（返回键先关它）。
pub fn cover_menu_open() -> bool {
    window().is_some_and(|app| app.global::<FavEdit>().get_cover_menu())
}

pub fn close_cover_menu() {
    if let Some(app) = window() {
        app.global::<FavEdit>().set_cover_menu(false);
    }
}

// ------------------------------------------------------------ 收藏夹排序

/// 收藏页顶栏「收藏夹排序」（基线：没取完全部收藏夹不让排）。
pub fn open_folder_sort() {
    let Some(snap) = crate::fav::sort_snapshot() else {
        return;
    };
    if !snap.end {
        toast("加载全部收藏夹再排序");
        return;
    }
    with_state(|s| {
        s.folder.folders = snap.folders;
        s.folder.cards = Rc::new(VecModel::from(snap.cards));
        s.folder.submitting = false;
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<FavFolderSort>();
            ui.set_items(ModelRc::from(s.folder.cards.clone()));
            ui.set_submitting(false);
        }
    });
    if let Some(app) = window() {
        app.invoke_open_page(FOLDER_SORT_PAGE);
    }
}

fn index(i: i32, len: usize) -> Option<usize> {
    usize::try_from(i).ok().filter(|&i| i < len)
}

fn move_folder(from: i32, to: i32) {
    let refused = with_state(|s| {
        let len = s.folder.folders.len();
        let (Some(from), Some(to)) = (index(from, len), index(to, len)) else {
            return false;
        };
        if !mine::fav_folder_reorder_allowed(from, to) {
            return true;
        }
        let f = s.folder.folders.remove(from);
        s.folder.folders.insert(to, f);
        if let Some(card) = s.folder.cards.row_data(from) {
            s.folder.cards.remove(from);
            s.folder.cards.insert(to, card);
        }
        false
    })
    .unwrap_or(false);
    if refused {
        toast("默认收藏夹不支持排序");
    }
}

fn submit_folder_sort() {
    let job = with_state(|s| {
        if s.folder.submitting {
            return None;
        }
        s.folder.submitting = true;
        if let Some(app) = s.window.upgrade() {
            app.global::<FavFolderSort>().set_submitting(true);
        }
        let ids: Vec<i64> = s.folder.folders.iter().map(|f| f.id).collect();
        Some((
            mine::fav_folder_sort_payload(&ids),
            s.rt.clone(),
            s.session.clone(),
        ))
    })
    .flatten();
    let Some((sort, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let result = match write_context(&session, api::SORT_FAV_FOLDER) {
            Ok(ctx) => {
                let transport = ReqwestTransport::new(TransportConfig::default());
                let prepared =
                    bili_api::fav::sort_fav_folder_request(&sort, &csrf_of(&ctx), &signature());
                bili_api::fav::send_write(&transport, &ctx, &prepared).await
            }
            Err(e) => Err(e),
        };
        let _ = slint::invoke_from_event_loop(move || folder_sorted(result));
    });
}

fn folder_sorted(result: Result<(), DomainError>) {
    let sorted = with_state(|s| {
        s.folder.submitting = false;
        if let Some(app) = s.window.upgrade() {
            app.global::<FavFolderSort>().set_submitting(false);
        }
        let cards: Vec<FavFolderCard> = s.folder.cards.iter().collect();
        (s.folder.folders.clone(), cards)
    });
    match result {
        Ok(()) => {
            toast("排序完成");
            if let Some((folders, cards)) = sorted {
                crate::fav::folders_sorted(folders, cards);
            }
            back_from(FOLDER_SORT_PAGE);
        }
        Err(e) => toast(e.detail()),
    }
}

// ------------------------------------------------------------ 内容排序

/// 收藏夹详情「⋮ → 排序」（基线 `onSort`：列表非空、内容不超过 1000）。
pub fn open_item_sort() {
    let Some(snap) = crate::fav_detail::sort_snapshot() else {
        return;
    };
    if snap.items.is_empty() {
        return;
    }
    if !mine::fav_sort_allowed(snap.media_count) {
        toast("内容太多啦！超过1000不支持排序");
        return;
    }
    with_state(|s| {
        s.item.media_id = snap.media_id;
        s.item.items = snap.items;
        s.item.cards = Rc::new(VecModel::from(snap.cards));
        s.item.ops.clear();
        s.item.submitting = false;
        load_item_covers(s, 0);
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<FavItemSort>();
            ui.set_title(format!("排序: {}", snap.title).into());
            ui.set_items(ModelRc::from(s.item.cards.clone()));
            ui.set_footer(snap.footer);
            ui.set_footer_error(snap.footer_error.into());
            ui.set_submitting(false);
        }
    });
    if let Some(app) = window() {
        app.invoke_open_page(ITEM_SORT_PAGE);
    }
}

/// 详情页取完一页（含排序页触发的翻页）：新的那几条接到排序列表后面
/// （基线 `sortList.addAll(response.skip(sortList.length))`），页脚跟着变。
pub fn detail_loaded() {
    let open = window().is_some_and(|app| app.get_page() == ITEM_SORT_PAGE);
    if !open {
        return;
    }
    let Some(snap) = crate::fav_detail::sort_snapshot() else {
        return;
    };
    with_state(|s| {
        if s.item.media_id != snap.media_id {
            return;
        }
        let from = s.item.items.len();
        if snap.items.len() > from {
            s.item.items.extend(snap.items.into_iter().skip(from));
            for card in snap.cards.into_iter().skip(from) {
                s.item.cards.push(card);
            }
            load_item_covers(s, from);
        }
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<FavItemSort>();
            ui.set_footer(snap.footer);
            ui.set_footer_error(snap.footer_error.into());
        }
    });
}

/// 卡片是从详情页的列表抄来的，封面还没回来的自己取（缓存命中直接用）。
fn load_item_covers(s: &State, from: usize) {
    let model = s.item.cards.clone();
    for row in from..model.row_count() {
        let Some(card) = model.row_data(row) else {
            continue;
        };
        let url = card.cover_url.to_string();
        if url.is_empty() || card.cover.size().width > 0 {
            continue;
        }
        if let Some(px) = s.covers.cached(&url) {
            put_item_cover(&model, &url, px);
            continue;
        }
        let covers = s.covers.clone();
        s.rt.spawn(async move {
            if let Some(px) = covers.load(&url).await {
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| put_item_cover(&s.item.cards, &url, px));
                });
            }
        });
    }
}

/// 按地址找行（挪动过之后行号会变）。
fn put_item_cover(model: &VecModel<FavItemCard>, url: &str, px: crate::covers::Pixels) {
    let image = Image::from_rgba8(px);
    for row in 0..model.row_count() {
        if let Some(mut card) = model.row_data(row)
            && card.cover_url.as_str() == url
            && card.cover.size().width == 0
        {
            card.cover = image.clone();
            model.set_row_data(row, card);
        }
    }
}

fn move_item(from: i32, to: i32) {
    with_state(|s| {
        let len = s.item.items.len();
        let (Some(from), Some(to)) = (index(from, len), index(to, len)) else {
            return;
        };
        let keys: Vec<(Option<i64>, Option<i64>)> =
            s.item.items.iter().map(|m| (m.id, m.kind)).collect();
        let Some(op) = mine::fav_sort_op(&keys, from, to) else {
            return;
        };
        s.item.ops.push(op);
        let m = s.item.items.remove(from);
        s.item.items.insert(to, m);
        if let Some(card) = s.item.cards.row_data(from) {
            s.item.cards.remove(from);
            s.item.cards.insert(to, card);
        }
    });
}

fn submit_item_sort() {
    let job = with_state(|s| {
        if s.item.submitting {
            return Err(());
        }
        // 基线：一步没挪直接返回。
        if s.item.ops.is_empty() {
            return Ok(None);
        }
        s.item.submitting = true;
        if let Some(app) = s.window.upgrade() {
            app.global::<FavItemSort>().set_submitting(true);
        }
        Ok(Some((
            s.item.media_id,
            s.item.ops.join(","),
            s.rt.clone(),
            s.session.clone(),
        )))
    });
    let (media_id, sort, rt, session) = match job {
        Some(Ok(Some(job))) => job,
        Some(Ok(None)) => {
            back_from(ITEM_SORT_PAGE);
            return;
        }
        _ => return,
    };
    rt.spawn(async move {
        let result = match write_context(&session, api::SORT_FAV) {
            Ok(ctx) => {
                let transport = ReqwestTransport::new(TransportConfig::default());
                let prepared =
                    bili_api::fav::sort_fav_request(media_id, &sort, &csrf_of(&ctx), &signature());
                bili_api::fav::send_write(&transport, &ctx, &prepared).await
            }
            Err(e) => Err(e),
        };
        let _ = slint::invoke_from_event_loop(move || item_sorted(media_id, result));
    });
}

fn item_sorted(media_id: i64, result: Result<(), DomainError>) {
    let items = with_state(|s| {
        s.item.submitting = false;
        if let Some(app) = s.window.upgrade() {
            app.global::<FavItemSort>().set_submitting(false);
        }
        s.item.items.clone()
    });
    match result {
        Ok(()) => {
            toast("排序完成");
            // 基线：详情页的列表换成排好的这份。
            if let Some(items) = items {
                crate::fav_detail::items_sorted(media_id, items);
            }
            with_state(|s| s.item.ops.clear());
            back_from(ITEM_SORT_PAGE);
        }
        Err(e) => toast(e.detail()),
    }
}

// ------------------------------------------------------------ 调试

/// 调试（`KK_NAV=…:fav-create|fav-edit=id|fav-cover=路径|fav-cover-menu|
/// fav-folder-sort|fav-item-sort|fav-move=from-to`）。认领了返回真。
pub fn debug_run(rest: &str) -> bool {
    if rest == "create" {
        open_create();
    } else if let Some(id) = rest.strip_prefix("edit=") {
        if let Ok(id) = id.parse() {
            open_edit(id);
        }
    } else if let Some(path) = rest.strip_prefix("cover=") {
        upload_cover(path);
    } else if rest == "cover-menu" {
        if let Some(app) = window() {
            app.global::<FavEdit>().set_cover_menu(true);
        }
    } else if rest == "folder-sort" {
        open_folder_sort();
    } else if rest == "item-sort" {
        open_item_sort();
    } else if let Some(args) = rest.strip_prefix("move=") {
        let mut it = args.split('-').filter_map(|n| n.parse::<i32>().ok());
        if let (Some(from), Some(to)) = (it.next(), it.next()) {
            match window().map(|app| app.get_page()) {
                Some(FOLDER_SORT_PAGE) => move_folder(from, to),
                Some(ITEM_SORT_PAGE) => move_item(from, to),
                _ => {}
            }
        }
    } else {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_paths_match_bili_api() {
        use bili_api::fav::path;
        assert_eq!(api::FAV_FOLDER_INFO, path::FAV_FOLDER_INFO);
        assert_eq!(api::ADD_FOLDER, path::ADD_FOLDER);
        assert_eq!(api::EDIT_FOLDER, path::EDIT_FOLDER);
        assert_eq!(api::SORT_FAV_FOLDER, path::SORT_FAV_FOLDER);
        assert_eq!(api::SORT_FAV, path::SORT_FAV);
        assert_eq!(api::UPLOAD_IMAGE, bili_api::upload::path::UPLOAD_IMAGE);
    }
}
