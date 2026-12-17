//! 我的评论：本地评论记录、导出 / 导入（#432，EPIC #351 模块 5）。
//!
//! 对应基线 `MyReply`（`v0.1.0:lib/pages/my_reply/view.dart`）与 `GStorage.reply`
//! 盒子。不是服务端接口：发评论成功后把那一条存到本地，这一页把存下的按
//! 时间倒序列出来。
//!
//! - **存哪**：宿主本地，`slint-store.json` 同目录的 `slint-replies.json`
//!   （[`Store::sibling`]），内容就是导出文件的格式——一个 proto3 JSON 形状的
//!   评论数组，读写全走 `bili_api::reply_grpc_store`（`import_json` /
//!   `export_json`），与基线导出的文件互通。不放 `bili-store`：那是与界面
//!   无关的凭据库（ADR-005），而这份记录只属于宿主；也不并进 `slint-store.json`：
//!   它每写一次整份落盘，记录多了会拖慢所有设置的写入。
//! - **何时记**：同基线 `RustReplyWrite.replyAdd`——发评论成功、服务端回了那
//!   一条时记下（键是 rpid）；删评论成功时删掉（基线 `RustVideoWrite.replyDel`）。
//!   开关同基线 `Pref.saveReply`（store 键 `save_reply`，默认开）；关着时不记，
//!   「我的」页也不出入口（基线盒子为 null 时同）。开关在评论设置（#621）。
//! - **列表**：`reply_grpc_store::decode_stored_list`（解不开的跳过、按 ctime
//!   倒序，#420）。正文复用评论区的 `reply_text` 排版；点条目去原处：视频
//!   （type 1）打开详情，专栏（type 12，#495）打开专栏页，动态 / 图文（17、11，#499）
//!   按 oid 取动态详情，其余的页面还没迁，提示。
//! - **删除**：「⋮」里的「删除」与基线一样是删服务端的评论（先确认），成功后
//!   连本地记录一起删；菜单项由 `bili_domain::reply_action::reply_menu` 定。
//! - **导出 / 导入**：剪贴板或本地文件（桌面走 `rfd` 文件对话框），文件名
//!   `kilikili_reply_<yyyyMMddHHmmss>.json`。导入与已有的同 rpid 记录覆盖。
//!
//! 调试：`KK_NAV=…:my-reply` 打开，`my-reply-export=clip|<文件>`、
//! `my-reply-import=clip|<文件>`（给文件路径时跳过对话框），`my-reply-open=n`
//! 点第 n 条，`my-reply-more=n` 弹第 n 条的菜单，`my-reply-menu=export|import`
//! 弹顶栏的选项框，`my-reply-choose=n` 选菜单第 n 项，`my-reply-delete=n` 弹第
//! n 条的删除确认，`my-reply-ok` 点确认框的「确定」。

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::reply_grpc_store;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::{display_format, image_url};
use bili_domain::reply_action;
use bili_domain::reply_grpc::ReplyEntity;
use bili_domain::reply_richtext::{
    self, ReplyRichTextInput, ReplyRichTextSettings, ReplySegmentKind,
};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::{Covers, Pixels};
use crate::reply_text::{self, Span};
use crate::session::Session;
use crate::slots::SlotList;
use crate::store::Store;
use crate::{AppWindow, MyReply, MyReplyRow, ReplyPicture};

/// 本页的页号（`app.slint` 的 `page`）。
pub const PAGE: i32 = 28;

/// 记录开关的设置项（基线 `SettingBoxKey.saveReply`，默认开）。
const SAVE_KEY: &str = bili_domain::settings::keys::SAVE_REPLY;
/// 记录文件名（与 `slint-store.json` 同目录）。
pub(crate) const FILE_NAME: &str = "slint-replies.json";
/// 删除评论的接口串（按它查账号，落主账号）。
const API_DEL: &str = "/x/v2/reply/del";
/// 视频稿件的评论区类型（基线 `ReplyType.video`）。
const KIND_VIDEO: i64 = 1;
/// 头像、表情、配图的缩略图质量（同评论区）。
const IMAGE_QUALITY: u32 = image_url::DEFAULT_QUALITY;
/// 表情边长的基准（同评论区：`size` 为 1 时 20）。
const EMOTE_UNIT: f32 = 20.0;

/// 没量过的一条先按多高占位，逻辑像素（同评论区：两三行正文）。
const ROW_ESTIMATE: f32 = 150.0;

/// 可见区上下各多摆多远，逻辑像素：约两条，滚进来之前先量好高度。
const ROW_OVERSCAN: f32 = 300.0;

/// 选项框在问什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Menu {
    Export,
    Import,
    /// 第 n 条的「⋮」；`delete` = 菜单里有「删除」。
    Item {
        index: usize,
        delete: bool,
    },
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    /// 记录文件；`None` = 只存在内存里（取不到数据目录时）。
    path: Option<PathBuf>,
    /// rpid 的十进制串 → 存档字节（`encode_stored` 的输出）。
    records: BTreeMap<String, Vec<u8>>,
    /// 页面上的那几条，与 `rows` 一一对应。
    ents: Vec<ReplyEntity>,
    rows: Rc<SlotList<MyReplyRow>>,
    menu: Option<Menu>,
    /// 等确认删除的那一条（rpid）。
    confirm: Option<i64>,
    images_loading: HashSet<String>,
}

crate::ui_local::ui_local! {
    /// `None` = 记录开关关着（[`install`] 不放状态）。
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

/// 接到窗口上。必须在 UI 线程调。
pub fn install(
    app: &AppWindow,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    store: &Store,
) {
    let ui = app.global::<MyReply>();
    ui.on_refresh(reload);
    ui.on_open_item(|i| {
        if let Ok(i) = usize::try_from(i) {
            open_item(i);
        }
    });
    ui.on_more(|i| {
        if let Ok(i) = usize::try_from(i) {
            more(i);
        }
    });
    ui.on_export(|| show_menu(Menu::Export));
    ui.on_import(|| show_menu(Menu::Import));
    ui.on_choose(|i| {
        if let Ok(i) = usize::try_from(i) {
            choose(i);
        }
    });
    ui.on_menu_close(close_menu);
    ui.on_confirm_accept(confirm_accept);
    ui.on_confirm_cancel(confirm_cancel);

    if !store.settings().bool(SAVE_KEY) {
        return;
    }
    let path = store.sibling(FILE_NAME);
    let records = path.as_deref().map(load).unwrap_or_default();
    // 只摆可见区附近的几条（#938）。只有一种条目：配图是可选部分，不另分池。
    let weak = app.as_weak();
    let rows = Rc::new(SlotList::new(
        virtual_list::Config::measured(ROW_ESTIMATE, ROW_OVERSCAN),
        1,
        |_| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<MyReply>().set_slot_extent(extent);
            }
        },
    ));
    ui.set_items(rows.source());
    ui.set_slots(rows.rows(0));
    ui.set_spots(rows.spots(0));
    // 这两个不经 `with_state`：界面建槽位的途中就会调到，不能要求 STATE 没被借着。
    let list = rows.clone();
    ui.on_arrange(move |view, fresh| list.arrange(&view, fresh));
    let list = rows.clone();
    ui.on_sized(move |sized, fresh| list.sized(&sized, fresh));
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        path,
        records,
        ents: Vec::new(),
        rows,
        menu: None,
        confirm: None,
        images_loading: HashSet::new(),
    }));
}

/// 记录开关开着（「我的」页据此显示入口）。
pub fn enabled() -> bool {
    STATE.with_borrow(Option::is_some)
}

/// 打开本页。
pub fn open() {
    if !enabled() {
        return;
    }
    crate::nav::open_page(PAGE);
    reload();
}

// ------------------------------------------------------------ 记录的读写

/// 读记录文件。文件就是导出格式，按导入的规则读；读不出来时把坏文件改名
/// 留底、从空开始（同 `store.rs`：丢的只是记录，不该让程序起不来）。
pub(crate) fn load(path: &Path) -> BTreeMap<String, Vec<u8>> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return BTreeMap::new();
    };
    match reply_grpc_store::import_json(&text) {
        Ok(items) => items.into_iter().collect(),
        Err(e) => {
            let aside = path.with_extension("json.broken");
            eprintln!(
                "[my_reply] 评论记录读不出来，改名为 {} 后从空开始：{e}",
                aside.display()
            );
            let _ = std::fs::rename(path, aside);
            BTreeMap::new()
        }
    }
}

/// 整份写回（先写临时文件再改名）。失败只打日志：本次运行内照样可用。
fn save(s: &State) {
    let Some(path) = &s.path else { return };
    if let Err(e) = write_records(path, &s.records) {
        eprintln!("[my_reply] 评论记录写入失败（{}）：{e}", path.display());
    }
}

/// 把记录整份写进文件（导出格式）。
fn write_records(path: &Path, records: &BTreeMap<String, Vec<u8>>) -> Result<(), String> {
    let values: Vec<Vec<u8>> = records.values().cloned().collect();
    reply_grpc_store::export_json(&values)
        .map_err(|e| e.to_string())
        .and_then(|json| write_atomic(path, json.as_bytes()).map_err(|e| e.to_string()))
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(tmp, path)
}

/// 发评论成功后记下这一条（基线 `RustReplyWrite.replyAdd`）。开关关着时不记。
pub fn record(reply: &ReplyEntity) {
    let Ok(bytes) = reply_grpc_store::encode_stored(reply) else {
        return;
    };
    with_state(|s| {
        s.records.insert(reply.id.to_string(), bytes);
        save(s);
    });
}

/// 评论删掉了：连本地记录一起删（基线 `RustVideoWrite.replyDel`）。
pub fn forget(rpid: i64) {
    with_state(|s| {
        if s.records.remove(&rpid.to_string()).is_some() {
            save(s);
        }
    });
}

/// 导入：解析 JSON 数组，按 rpid 覆盖进记录。返回导入的条数。
fn import_text(s: &mut State, text: &str) -> Result<usize, String> {
    // 先认是不是 JSON（基线先 `jsonDecode`，失败报「解析json失败」）。
    serde_json::from_str::<serde_json::Value>(text).map_err(|e| format!("解析json失败：{e}"))?;
    let items = reply_grpc_store::import_json(text).map_err(|e| format!("导入失败：{e}"))?;
    let n = items.len();
    s.records.extend(items);
    save(s);
    Ok(n)
}

/// 「导出所有数据」里的那一份（关于页，#627）。记录开关关着、或导不出来时为
/// `None`，整项不带（基线 `ConfigArchive._exportReply`）。
pub fn export_all() -> Option<String> {
    with_state(|s| export_text(s).ok()).flatten()
}

/// 数据包里的评论记录并进来（基线 `_importReply`：按 rpid 覆盖）。记录开关关着
/// 时跳过（基线 `GStorage.reply == null`）。
pub fn import_all(json: &str) -> Result<(), String> {
    match with_state(|s| import_text(s, json)) {
        Some(Err(e)) => Err(e),
        _ => Ok(()),
    }
}

/// 清空记录（关于页「重置所有数据」，基线清 `reply` 盒子）。
pub fn clear_all() {
    with_state(|s| {
        s.records.clear();
        s.ents.clear();
        s.rows.clear();
        save(s);
    });
}

fn export_text(s: &State) -> Result<String, String> {
    let values: Vec<Vec<u8>> = s.records.values().cloned().collect();
    reply_grpc_store::export_json(&values).map_err(|e| format!("导出失败：{e}"))
}

// ------------------------------------------------------------------ 列表

fn clock() -> (i64, i64) {
    let now = chrono::Local::now();
    (now.timestamp(), i64::from(now.offset().local_minus_utc()))
}

/// 重读记录、重摆整页。
fn reload() {
    with_state(|s| {
        let values: Vec<&Vec<u8>> = s.records.values().collect();
        s.ents = reply_grpc_store::decode_stored_list(&values);
        let now = clock();
        let rows: Vec<MyReplyRow> = s.ents.iter().map(|e| row(s, e, now)).collect();
        s.rows.set_vec(rows);
        load_images(s);
    });
}

fn row(s: &State, r: &ReplyEntity, now: (i64, i64)) -> MyReplyRow {
    let member = &r.member;
    let time = display_format::relative_date(r.ctime, now.0, now.1);
    let meta = match &r.control.location {
        Some(loc) if !loc.is_empty() => format!("{time} • {loc}"),
        _ => time,
    };
    let message = reply_text::model_with_images(message_spans(r), |url| {
        s.covers.cached(url).map(Image::from_rgba8)
    });
    let face_url = if member.face.is_empty() {
        String::new()
    } else {
        image_url::thumbnail(&member.face, IMAGE_QUALITY)
    };
    let face = s
        .covers
        .cached(&face_url)
        .map(Image::from_rgba8)
        .unwrap_or_default();
    let pictures: Vec<ReplyPicture> = r
        .content
        .pictures
        .iter()
        .map(|p| {
            let url: SharedString = image_url::animated_thumbnail(&p.img_src, IMAGE_QUALITY).into();
            ReplyPicture {
                image: s
                    .covers
                    .cached(&url)
                    .map(Image::from_rgba8)
                    .unwrap_or_default(),
                gif: image_url::is_gif(&url),
                url,
                w: positive(p.img_width),
                h: positive(p.img_height),
            }
        })
        .collect();
    MyReplyRow {
        name: member.name.clone().into(),
        face,
        face_url: face_url.into(),
        level: i32::try_from(member.level).unwrap_or(0),
        vip: member.vip_status > 0 && member.vip_type == 2,
        meta: meta.into(),
        message,
        pictures: ModelRc::new(VecModel::from(pictures)),
        like: if r.like > 0 {
            display_format::count(r.like).into()
        } else {
            SharedString::new()
        },
    }
}

/// 图床给的宽高缺失或为 0 时按 1（同基线 `ImageModel`）。
fn positive(v: f64) -> f32 {
    if v > 0.0 { v as f32 } else { 1.0 }
}

/// 正文片段：分词同评论区（`reply_richtext::segment`），表情行内摆图；可点
/// 的片段照样上色，点了与点条目一样去原处（这一页没有播放进度可跳）。
fn message_spans(r: &ReplyEntity) -> Vec<Span> {
    let c = &r.content;
    let input = ReplyRichTextInput {
        message: c.message.clone(),
        emotes: c.emotes.clone(),
        topics: c.topics.clone(),
        at_name_to_mid: c.at_name_to_mid.clone(),
        urls: c.urls.clone(),
        vote: c.vote.clone(),
        note: c.note.clone(),
        is_note: r.control.is_note,
        is_note_v2: r.control.is_note_v2,
    };
    let settings = ReplyRichTextSettings {
        // 评论设置「评论区搜索关键词」（#621）；不知道视频时长，时间戳不可点。
        enable_word_re: crate::store::current_settings().bool("enableWordRe"),
        video_duration_ms: None,
    };
    let mut out = Vec::new();
    for seg in reply_richtext::segment(&input, &settings) {
        if seg.kind == ReplySegmentKind::Emote
            && let Some(emote) = &seg.emote
            && !emote.display_url.is_empty()
        {
            out.push(Span::emote(
                image_url::animated_thumbnail(&emote.display_url, IMAGE_QUALITY),
                EMOTE_UNIT * emote.size.max(1) as f32,
            ));
            continue;
        }
        let linked = !matches!(
            seg.kind,
            ReplySegmentKind::Text | ReplySegmentKind::Emote | ReplySegmentKind::Vote
        );
        out.push(Span {
            text: seg.text.clone(),
            link: if linked { "kk:0".into() } else { String::new() },
            ..Span::default()
        });
    }
    out
}

// ------------------------------------------------------------ 头像、表情与配图

fn load_images(s: &mut State) {
    let mut urls: Vec<String> = Vec::new();
    for i in 0..s.rows.row_count() {
        let Some(r) = s.rows.row_data(i) else {
            continue;
        };
        if !r.face_url.is_empty() {
            urls.push(r.face_url.to_string());
        }
        for sp in r.message.iter() {
            if sp.emote_size > 0. {
                urls.push(sp.emote_url.to_string());
            }
        }
        urls.extend(r.pictures.iter().map(|p| p.url.to_string()));
    }
    for url in urls {
        if url.is_empty()
            || s.covers.cached(&url).is_some()
            || !s.images_loading.insert(url.clone())
        {
            continue;
        }
        let covers = s.covers.clone();
        s.rt.spawn(async move {
            let px = covers.load(&url).await;
            let _ = slint::invoke_from_event_loop(move || {
                with_state(|s| {
                    s.images_loading.remove(&url);
                    if let Some(px) = px {
                        paint(s, &url, &px);
                    }
                });
            });
        });
    }
}

/// 一张图回来了：填进所有用到它的行（只换图、不重排）。
fn paint(s: &State, url: &str, px: &Pixels) {
    let image = Image::from_rgba8(px.clone());
    for i in 0..s.rows.row_count() {
        let Some(mut r) = s.rows.row_data(i) else {
            continue;
        };
        reply_text::paint(&r.message, url, &image);
        for j in 0..r.pictures.row_count() {
            if let Some(mut p) = r.pictures.row_data(j)
                && p.url.as_str() == url
            {
                p.image = image.clone();
                r.pictures.set_row_data(j, p);
            }
        }
        if r.face_url.as_str() == url {
            r.face = image.clone();
            s.rows.set_row_data(i, r);
        }
    }
}

// ------------------------------------------------------------------ 点击

/// 点条目：去原处（基线 `_replyReply`）。只有视频页迁过来了。
fn open_item(i: usize) {
    let Some(e) = with_state(|s| s.ents.get(i).cloned()).flatten() else {
        return;
    };
    if e.kind == KIND_VIDEO
        && let Some(bvid) = bili_protocol::bvid::av_to_bv(e.oid)
    {
        if let Some(jump) = bili_domain::reply_jump::ReplyJump::from_saved(&e) {
            crate::nav::open_video_comment(&bvid, None, jump);
        } else {
            crate::nav::open_video(&bvid);
        }
    } else if e.kind == bili_domain::article::ArticleKind::Read.reply_type() && e.oid > 0 {
        // 专栏评论（12）：oid 是 cv 号（#495）。
        crate::article::open(bili_domain::article::ArticleKind::Read, &e.oid.to_string());
    } else if bili_domain::dyn_menu::is_dyn_or_article(Some(e.kind)) {
        // 动态 / 图文评论（17、11）：按 oid 取动态详情（#499）。
        crate::dyn_detail::open_rid(e.oid, e.kind);
    } else {
        // 其它评论区（基线单开评论面板）还没迁到 Slint。
        toast("这条评论所在的页面还没迁移");
    }
}

fn more(i: usize) {
    let Some((author, viewer)) = with_state(|s| {
        let e = s.ents.get(i)?;
        let viewer = s.session.main_account().and_then(|a| a.mid()).unwrap_or(0);
        Some((e.member.mid, viewer))
    })
    .flatten() else {
        return;
    };
    // 不知道 UP 主（存档里没有），按 -1：只有自己发的能删（基线传 `upMid ?? -1`）。
    let delete = reply_action::reply_menu(viewer, -1, author, false).delete;
    show_menu(Menu::Item { index: i, delete });
}

fn menu_labels(menu: Menu) -> Vec<&'static str> {
    match menu {
        Menu::Export => vec!["导出至剪贴板", "导出文件至本地"],
        Menu::Import => vec!["从剪贴板导入", "从本地文件导入"],
        Menu::Item { delete, .. } => {
            let mut v = vec!["复制"];
            if delete {
                v.push("删除");
            }
            v
        }
    }
}

fn show_menu(menu: Menu) {
    let Some(app) = with_state(|s| {
        s.menu = Some(menu);
        s.window.upgrade()
    })
    .flatten() else {
        return;
    };
    let labels: Vec<SharedString> = menu_labels(menu).into_iter().map(Into::into).collect();
    app.global::<MyReply>()
        .set_menu_items(ModelRc::new(VecModel::from(labels)));
}

fn close_menu() {
    let app = with_state(|s| {
        s.menu = None;
        s.window.upgrade()
    })
    .flatten();
    if let Some(app) = app {
        app.global::<MyReply>()
            .set_menu_items(ModelRc::new(VecModel::<SharedString>::default()));
    }
}

fn choose(i: usize) {
    let Some(menu) = with_state(|s| s.menu).flatten() else {
        return;
    };
    close_menu();
    match (menu, i) {
        (Menu::Export, 0) => export_clipboard(),
        (Menu::Export, _) => export_file(None),
        (Menu::Import, 0) => import_clipboard(),
        (Menu::Import, _) => import_file(None),
        (Menu::Item { index, .. }, 0) => copy(index),
        (Menu::Item { index, .. }, _) => ask_delete(index),
    }
}

fn copy(i: usize) {
    let Some(text) = with_state(|s| s.ents.get(i).map(|e| e.content.message.clone())).flatten()
    else {
        return;
    };
    if let Some(app) = window() {
        crate::share::copy_text(&app, &text, "已复制");
    }
}

// ------------------------------------------------------------------ 删除

fn ask_delete(i: usize) {
    let Some(text) = with_state(|s| {
        let e = s.ents.get(i)?;
        s.confirm = Some(e.id);
        Some(format!("确定删除这条评论吗？\n\n{}", e.content.message))
    })
    .flatten() else {
        return;
    };
    if let Some(app) = window() {
        app.global::<MyReply>().set_confirm_text(text.into());
    }
}

fn confirm_cancel() {
    with_state(|s| s.confirm = None);
    if let Some(app) = window() {
        app.global::<MyReply>()
            .set_confirm_text(SharedString::new());
    }
}

fn confirm_accept() {
    let target = with_state(|s| {
        let rpid = s.confirm.take()?;
        let e = s.ents.iter().find(|e| e.id == rpid)?;
        Some((
            e.kind,
            e.oid,
            rpid,
            s.session.clone(),
            s.rt.clone(),
            s.window.clone(),
        ))
    })
    .flatten();
    if let Some(app) = window() {
        app.global::<MyReply>()
            .set_confirm_text(SharedString::new());
    }
    let Some((kind, oid, rpid, session, rt, weak)) = target else {
        return;
    };
    if session.main_account().is_none() {
        toast("账号未登录");
        return;
    }
    let prepared = bili_api::video_write::reply_del_request(kind, oid, rpid);
    rt.spawn(async move {
        let anon = session.get().await;
        let ctx = session.context(&anon, API_DEL);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result = bili_api::reply_write::send(&transport, &ctx, &prepared)
            .await
            .map_err(|e| e.to_string());
        let _ = slint::invoke_from_event_loop(move || {
            let Some(app) = weak.upgrade() else { return };
            match result {
                Ok(()) => {
                    crate::toast::show(&app, "删除成功", false);
                    forget(rpid);
                    with_state(|s| {
                        if let Some(i) = s.ents.iter().position(|e| e.id == rpid) {
                            s.ents.remove(i);
                            s.rows.remove(i);
                        }
                    });
                }
                Err(e) => {
                    eprintln!("[my_reply] 删除失败：{e}");
                    crate::toast::show(&app, &format!("删除失败, {e}"), false);
                }
            }
        });
    });
}

// ------------------------------------------------------------ 导出 / 导入

fn export_clipboard() {
    let Some(result) = with_state(|s| export_text(s)) else {
        return;
    };
    match result {
        Ok(json) => {
            if let Some(app) = window() {
                crate::share::copy_text(&app, &json, "已复制");
            }
        }
        Err(e) => toast(&e),
    }
}

/// 导出文件至本地。`path` 给了就不弹对话框（调试用）。
fn export_file(path: Option<PathBuf>) {
    let json = match with_state(|s| export_text(s)) {
        Some(Ok(json)) => json,
        Some(Err(e)) => return toast(&e),
        None => return,
    };
    let name = format!(
        "kilikili_reply_{}.json",
        chrono::Local::now().format("%Y%m%d%H%M%S")
    );
    let Some(path) = path else {
        use crate::file_dialog::Saved;
        let bytes = json.into_bytes();
        crate::file_dialog::save_bytes(
            "导出评论记录",
            &name,
            ("JSON", "json"),
            bytes,
            |saved| match saved {
                Saved::Done => toast("已保存"),
                Saved::Cancelled => toast("取消保存"),
                Saved::Failed(e) => toast(&format!("保存失败: {e}")),
            },
        );
        return;
    };
    match std::fs::write(&path, json) {
        Ok(()) => toast("已保存"),
        Err(e) => toast(&format!("保存失败: {e}")),
    }
}

fn import_clipboard() {
    match crate::share::read_text() {
        Ok(text) if !text.trim().is_empty() => finish_import(&text),
        Ok(_) => toast("剪贴板无数据"),
        Err(e) => toast(&format!("读取剪贴板失败：{e}")),
    }
}

/// 从本地文件导入。`path` 给了就不弹对话框（调试用）。
fn import_file(path: Option<PathBuf>) {
    let Some(path) = path else {
        crate::file_dialog::pick_file("导入评论记录", ("JSON", &["json", "txt"]), |p| {
            import_file(Some(p));
        });
        return;
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => finish_import(&text),
        Err(e) => toast(&format!("导入失败：{e}")),
    }
}

fn finish_import(text: &str) {
    let Some(result) = with_state(|s| import_text(s, text)) else {
        return;
    };
    match result {
        Ok(n) => {
            eprintln!("[my_reply] 导入 {n} 条");
            toast("导入成功");
            reload();
        }
        Err(e) => toast(&e),
    }
}

// ------------------------------------------------------------------ 调试

/// `KK_NAV` 里 `my-reply…` 那几个动作，`rest` 是去掉 `my-reply` 之后的部分。
pub fn debug_run(rest: &str) {
    let arg = |p: &str| rest.strip_prefix(p);
    let index = |p: &str| arg(p).and_then(|n| n.parse::<usize>().ok());
    if rest.is_empty() {
        open();
    } else if let Some(t) = arg("-export=") {
        if t == "clip" {
            export_clipboard();
        } else {
            export_file(Some(PathBuf::from(t)));
        }
    } else if let Some(t) = arg("-import=") {
        if t == "clip" {
            import_clipboard();
        } else {
            import_file(Some(PathBuf::from(t)));
        }
    } else if let Some(n) = index("-open=") {
        open_item(n);
    } else if let Some(n) = index("-more=") {
        more(n);
    } else if let Some(m) = arg("-menu=") {
        show_menu(if m == "import" {
            Menu::Import
        } else {
            Menu::Export
        });
    } else if let Some(n) = index("-delete=") {
        ask_delete(n);
    } else if let Some(n) = index("-choose=") {
        choose(n);
    } else if rest == "-ok" {
        confirm_accept();
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("kk-my-reply-test-{}-{name}", std::process::id()))
    }

    #[test]
    fn the_record_file_is_the_export_format() {
        let path = temp("roundtrip.json");
        let entity = ReplyEntity {
            id: 42,
            oid: 7,
            kind: 1,
            ctime: 1_700_000_000,
            ..ReplyEntity::default()
        };
        let bytes = reply_grpc_store::encode_stored(&entity).expect("encode");
        let json = reply_grpc_store::export_json(&[bytes]).expect("export");
        write_atomic(&path, json.as_bytes()).expect("write");
        let loaded = load(&path);
        assert_eq!(loaded.keys().collect::<Vec<_>>(), vec!["42"]);
        let back = reply_grpc_store::decode_stored(&loaded["42"]).expect("decode");
        assert_eq!((back.id, back.oid, back.kind), (42, 7, 1));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_broken_record_file_is_set_aside() {
        let path = temp("broken.json");
        std::fs::write(&path, "{not json").expect("write");
        assert!(load(&path).is_empty());
        assert!(!path.exists());
        let aside = path.with_extension("json.broken");
        assert!(aside.exists());
        let _ = std::fs::remove_file(aside);
    }

    #[test]
    fn item_menu_offers_delete_only_for_my_own() {
        assert_eq!(
            menu_labels(Menu::Item {
                index: 0,
                delete: true
            }),
            vec!["复制", "删除"]
        );
        assert_eq!(
            menu_labels(Menu::Item {
                index: 0,
                delete: false
            }),
            vec!["复制"]
        );
    }
}
