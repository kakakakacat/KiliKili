//! 「保存为图片」（#659，基线 `lib/pages/save_panel/view.dart` 与醒目留言的
//! `_screenShot`）：评论 / 评论链、动态的分享卡片，直播醒目留言的卡片图。
//!
//! 规则在 `bili_core::save_card`：二维码链接（按打开时所在的页面分支）、提示语、
//! 文件名、评论链挑哪几条、截图裁哪一块。这里只做宿主的活：
//!
//! - **摆卡片**：`ui/save_card.slint` 的浮层，评论行 / 动态卡直接用界面上那一行
//!   （`ReplyRow` / `DynRow`，图已经加载好）。
//! - **出图**（#659 选定的 A）：`Window::take_snapshot()` 截整窗，按界面回报的
//!   卡片几何裁出来、编 PNG。分辨率等于屏幕缩放（基线是 3 倍）；卡片最高到按钮条，
//!   超出时只存露出来的那一段（界面上有提示）。
//! - **存**：桌面弹系统保存对话框（`file_dialog::save_file`）；Android 写进缓存目录
//!   再插进系统相册（`android_host::save_image_to_gallery`）。
//! - **分享**（只在移动端摆按钮，基线同）：Android 写进缓存目录的 `share/`，经
//!   FileProvider 交给系统分享面板（#448）；iOS 还没有那半，先提示改用保存。
//!
//! 与基线不同：来源条只在视频详情页的评论里有（基线音乐页也有方形封面那一种，
//! 没做）；番剧评论按普通视频拼链接（Slint 详情页没有 ep 信息）。

use std::cell::RefCell;
use std::time::Duration;

use bili_core::display_format;
use bili_core::save_card::{self, DynRef, ReplyPlace, ReplyRef};
use bili_domain::dyn_card::DynCard;
use bili_domain::reply_grpc::ReplyEntity;
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel, Weak};

use crate::{AppWindow, DetailFeed, DynRow, LiveScCard, ReplyRow, SaveCard};

/// 移动端才有「分享」按钮（基线 `PlatformUtils.isMobile`）。
const MOBILE: bool = cfg!(any(target_os = "android", target_os = "ios"));

/// 卡片种类（`SaveCard.kind`）。
const KIND_REPLY: i32 = 0;
const KIND_DYN: i32 = 1;
const KIND_SUPERCHAT: i32 = 2;

struct State {
    window: Weak<AppWindow>,
    /// 二维码里的链接（点二维码复制它）。
    uri: String,
    /// 保存的文件名（不含扩展名）。
    stem: String,
    /// 正在出图，连点只出一次。
    busy: bool,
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

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow) {
    let ui = app.global::<SaveCard>();
    ui.set_mobile(MOBILE);
    ui.on_close(close);
    ui.on_save(save);
    ui.on_copy_link(copy_link);
    STATE.set(Some(State {
        window: app.as_weak(),
        uri: String::new(),
        stem: String::new(),
        busy: false,
    }));
}

/// 返回键 / Esc：浮层开着就关掉。关了返回 true。
pub fn close_top() -> bool {
    let Some(app) = window() else { return false };
    if !app.global::<SaveCard>().get_shown() {
        return false;
    }
    close();
    true
}

fn close() {
    with_state(|s| {
        s.busy = false;
        s.uri.clear();
    });
    if let Some(app) = window() {
        let ui = app.global::<SaveCard>();
        ui.set_shown(false);
        ui.set_replies(ModelRc::default());
    }
}

fn utc_offset() -> i64 {
    i64::from(chrono::Local::now().offset().local_minus_utc())
}

/// 文件名里的时间戳：本地时间 `yyyyMMddHHmmss`（基线 `DateFormatUtils.only0_9`）。
fn stamp() -> String {
    chrono::Local::now().format("%Y%m%d%H%M%S").to_string()
}

/// 底栏共用的部分：二维码、提示语、当前时间。`uri` 为空时不摆二维码（基线同）。
fn fill_bottom(ui: &SaveCard<'_>, target: &save_card::CardTarget, uname: &str) {
    let qr = (!target.uri.is_empty())
        .then(|| crate::login::qr_pixels(&target.uri))
        .flatten();
    ui.set_has_qr(qr.is_some());
    ui.set_qr(qr.map(Image::from_rgba8).unwrap_or_default());
    ui.set_caption(save_card::qr_caption(target).into());
    ui.set_uname(uname.into());
    let now = chrono::Local::now().timestamp();
    ui.set_now(display_format::full_date_seconds(now, utc_offset()).into());
    ui.set_show_bottom(true);
}

/// 来源条（视频评论区）：封面、标题、发布时间。
struct Source {
    cover: Image,
    title: String,
    date: String,
}

/// 「保存评论」时所在的页面 → 链接要的 [`ReplyPlace`]、来源条与 @昵称（基线
/// `_parseReply` 按 `Get.currentRoute` 分支）。
fn reply_context(
    app: &AppWindow,
    reply: &ReplyEntity,
) -> (save_card::CardTarget, Option<Source>, String) {
    let r = ReplyRef {
        kind: reply.kind,
        oid: reply.oid,
        id: reply.id,
        root: reply.root,
    };
    let page = app.get_page();
    if page == crate::nav::VIDEO_PAGE {
        let t = crate::detail::share_target();
        let place = ReplyPlace::Ugc {
            part_index: t.as_ref().and_then(|t| t.part_index),
        };
        let target = save_card::reply_target(&r, &place);
        let source = t
            .as_ref()
            .filter(|t| t.pic.as_deref().is_some_and(|p| !p.is_empty()) && !t.title.is_empty())
            .map(|t| Source {
                cover: app.global::<DetailFeed>().get_cover(),
                title: t.title.clone(),
                date: t
                    .pubdate
                    .map(|p| display_format::full_date_seconds(p, utc_offset()))
                    .unwrap_or_default(),
            });
        let uname = t.map(|t| t.up_name).unwrap_or_default();
        return (target, source, uname);
    }
    if page == crate::dyn_detail::DYN_DETAIL_PAGE {
        let card = crate::dyn_feed::detail_card();
        let dyn_uri = card.as_ref().map(|c| dyn_target(c).uri);
        let place = ReplyPlace::DynamicDetail {
            dyn_uri: dyn_uri.as_deref(),
        };
        let uname = card
            .as_ref()
            .and_then(|c| c.author.as_ref())
            .and_then(|a| a.name.clone())
            .unwrap_or_default();
        return (save_card::reply_target(&r, &place), None, uname);
    }
    let target = if page == crate::article::ARTICLE_PAGE {
        match crate::article::current_id() {
            Some(id) => save_card::reply_target(&r, &ReplyPlace::Article { id: &id }),
            None => save_card::reply_target(&r, &ReplyPlace::Other),
        }
    } else if page == crate::music::PAGE {
        let share_url = crate::music::current_share_url();
        save_card::reply_target(
            &r,
            &ReplyPlace::Music {
                share_url: share_url.as_deref(),
            },
        )
    } else {
        save_card::reply_target(&r, &ReplyPlace::Other)
    };
    (target, None, String::new())
}

/// 动态卡片 → 链接要的字段（`DynRef` 的字段都直接取自 `DynCard`）。
fn dyn_target(c: &DynCard) -> save_card::CardTarget {
    let major = c.content.as_ref().and_then(|m| m.major.as_ref());
    let pgc = major.and_then(|m| m.pgc.as_ref());
    let medialist_id = major
        .and_then(|m| m.medialist.as_ref())
        .and_then(|m| m.id.as_deref())
        .and_then(|id| id.trim().parse().ok());
    save_card::dyn_target(&DynRef {
        kind: c.type_name.as_deref().unwrap_or_default(),
        id_str: c.id_str.as_deref().unwrap_or_default(),
        comment_id_str: c.basic.as_ref().and_then(|b| b.comment_id_str.as_deref()),
        live_room_id: major
            .and_then(|m| m.live_rcmd.as_ref())
            .and_then(|l| l.room_id),
        ugc_season_aid: major
            .and_then(|m| m.ugc_season.as_ref())
            .and_then(|u| u.aid),
        pgc_ep_id: pgc.and_then(|p| p.epid),
        pgc_badge: pgc.and_then(|p| p.badge.as_deref()),
        medialist_id,
    })
}

/// 「保存评论」/「保存评论链」：`rows` 自上而下；`first` 是拼链接用的那条（单条
/// 就是它自己，评论链是链里第一条，基线 `_parseReply(i.first)`）。
pub fn open_replies(rows: Vec<ReplyRow>, split: bool, first: &ReplyEntity) {
    let Some(app) = window() else { return };
    let (target, source, uname) = reply_context(&app, first);
    let stem = save_card::file_stem(&target.item_label, &stamp());
    let ui = app.global::<SaveCard>();
    ui.set_kind(KIND_REPLY);
    ui.set_replies(ModelRc::new(VecModel::from(rows)));
    ui.set_split(split);
    match source {
        Some(s) => {
            ui.set_cover(s.cover);
            ui.set_title(s.title.into());
            ui.set_date(s.date.into());
        }
        None => {
            ui.set_cover(Image::default());
            ui.set_title(SharedString::new());
            ui.set_date(SharedString::new());
        }
    }
    fill_bottom(&ui, &target, &uname);
    with_state(|s| {
        s.uri = target.uri;
        s.stem = stem;
        s.busy = false;
    });
    ui.set_shown(true);
}

/// 「保存动态」：`row` 是菜单打开时那一行的样子。基线这里不摆 @昵称。
pub fn open_dyn(card: &DynCard, row: DynRow) {
    let Some(app) = window() else { return };
    let target = dyn_target(card);
    let stem = save_card::file_stem(&target.item_label, &stamp());
    let ui = app.global::<SaveCard>();
    ui.set_kind(KIND_DYN);
    ui.set_dyn(row);
    ui.set_replies(ModelRc::default());
    ui.set_title(SharedString::new());
    ui.set_date(SharedString::new());
    fill_bottom(&ui, &target, "");
    with_state(|s| {
        s.uri = target.uri;
        s.stem = stem;
        s.busy = false;
    });
    ui.set_shown(true);
}

/// 直播醒目留言「保存为图片」：没有预览，浮层一建出来就出图、存完就关（基线
/// 点了就存）。`stem` 是 `save_card::superchat_file_stem`。
pub fn open_superchat(card: LiveScCard, stem: String) {
    let Some(app) = window() else { return };
    let ui = app.global::<SaveCard>();
    if ui.get_shown() {
        return;
    }
    ui.set_kind(KIND_SUPERCHAT);
    ui.set_sc(card);
    ui.set_replies(ModelRc::default());
    with_state(|s| {
        s.uri.clear();
        s.stem = stem;
        s.busy = false;
    });
    ui.set_shown(true);
}

fn copy_link() {
    let Some(uri) = with_state(|s| s.uri.clone()).filter(|u| !u.is_empty()) else {
        return;
    };
    if let Some(app) = window() {
        crate::share::copy_text(&app, &uri, "已复制");
    }
}

/// 点了「保存」/「分享」：界面已经把卡片几何写进 `SaveCard.card-*`。截图推迟到
/// 下一轮事件循环，免得在界面的回调（醒目留言是 `init`）里重入渲染。
fn save(share: bool) {
    let started = with_state(|s| {
        if s.busy {
            return false;
        }
        s.busy = true;
        true
    })
    .unwrap_or(false);
    if !started {
        return;
    }
    slint::Timer::single_shot(Duration::from_millis(30), move || shoot(share));
}

fn shoot(share: bool) {
    let Some(app) = window() else { return };
    let ui = app.global::<SaveCard>();
    let superchat = ui.get_kind() == KIND_SUPERCHAT;
    let png = snapshot_png(
        &app,
        ui.get_card_x(),
        ui.get_card_y(),
        ui.get_card_w(),
        ui.get_card_h(),
    );
    let stem = with_state(|s| s.stem.clone()).unwrap_or_default();
    let result = png.and_then(|png| {
        if share {
            share_png(&png, &stem)
        } else {
            save_png(&png, &stem)
        }
    });
    with_state(|s| s.busy = false);
    match result {
        Ok(Some(done)) => {
            if !done.is_empty() {
                toast(done);
            }
            // 存好了就关（基线 `Get.back()`）；醒目留言本来就没有预览。
            close();
        }
        // 用户取消了保存对话框：留着浮层。
        Ok(None) => {
            toast("取消保存");
            if superchat {
                close();
            }
        }
        Err(e) => {
            eprintln!("[save_card] 出图失败：{e}");
            toast(&e);
            if superchat {
                close();
            }
        }
    }
}

/// 截整窗、按卡片几何裁出来、编成 PNG。
fn snapshot_png(app: &AppWindow, x: f32, y: f32, w: f32, h: f32) -> Result<Vec<u8>, String> {
    let buf = app
        .window()
        .take_snapshot()
        .map_err(|e| format!("截图失败，{e}"))?;
    let (bw, bh) = (buf.width(), buf.height());
    let scale = app.window().scale_factor();
    let rect = save_card::crop_rect(x, y, w, h, scale, bw, bh).ok_or("卡片不在窗口里")?;
    let img = image::RgbaImage::from_raw(bw, bh, buf.as_bytes().to_vec())
        .ok_or("截图的像素尺寸对不上")?;
    let card = image::imageops::crop_imm(&img, rect.x, rect.y, rect.width, rect.height).to_image();
    let mut out = std::io::Cursor::new(Vec::new());
    card.write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| format!("编码 PNG 失败，{e}"))?;
    Ok(out.into_inner())
}

/// 存到本地。`Ok(None)` 是用户取消。
fn save_png(png: &[u8], stem: &str) -> Result<Option<&'static str>, String> {
    #[cfg(target_os = "android")]
    {
        let dir = crate::android_host::cache_dir()
            .ok_or("找不到缓存目录")?
            .join("save_card");
        std::fs::create_dir_all(&dir).map_err(|e| format!("保存失败，{e}"))?;
        let path = dir.join(format!("{stem}.png"));
        std::fs::write(&path, png).map_err(|e| format!("保存失败，{e}"))?;
        let result = crate::android_host::save_image_to_gallery(&path, stem);
        let _ = std::fs::remove_file(&path);
        result.map_err(|e| format!("保存失败，{e}"))?;
        Ok(Some("已保存到相册"))
    }
    // iOS（#449）：写进应用私有的临时目录（iOS 的 `TMPDIR` 在沙盒里），交给
    // 系统相册。图片在调用里整份读进内存，写完就能删。
    #[cfg(target_os = "ios")]
    {
        let path = ios_temp_png(png, stem)?;
        let result = crate::ios_host::save_image_to_gallery(&path);
        let _ = std::fs::remove_file(&path);
        result.map_err(|e| format!("保存失败，{e}"))?;
        Ok(Some("已保存到相册"))
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let name = format!("{stem}.png");
        let Some(path) = crate::file_dialog::save_file("保存图片", &name, ("PNG", "png"))
        else {
            return Ok(None);
        };
        std::fs::write(&path, png).map_err(|e| format!("保存失败，{e}"))?;
        Ok(Some("已保存"))
    }
}

/// 系统分享图片（基线 `SharePlus.share` 带图）。成功不提示（返回空串）。
///
/// Android：写进 `share/`（只留这一张，上一次的删掉）再交给分享面板（#448）。
/// iOS 走下面单独的 `UIActivityViewController` 实现（#449）。
#[cfg(not(target_os = "ios"))]
fn share_png(png: &[u8], stem: &str) -> Result<Option<&'static str>, String> {
    #[cfg(target_os = "android")]
    {
        let dir = crate::android_host::share_dir().ok_or("找不到缓存目录")?;
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| format!("分享失败，{e}"))?;
        let path = dir.join(format!("{stem}.png"));
        std::fs::write(&path, png).map_err(|e| format!("分享失败，{e}"))?;
        crate::android_host::share_image(&path).map_err(|e| format!("分享失败，{e}"))?;
        Ok(Some(""))
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let _ = (png, stem);
        Err("系统分享图片还没接上，请先保存".to_owned())
    }
}

/// 分享面板异步读文件，这里不删；放在系统会清理的临时目录里，同名覆盖。
#[cfg(target_os = "ios")]
fn share_png(png: &[u8], stem: &str) -> Result<Option<&'static str>, String> {
    let path = ios_temp_png(png, stem)?;
    crate::ios_host::share_file(&path).map_err(|e| format!("分享失败，{e}"))?;
    // `Ok(None)` 在调用方是「取消保存」，这里给一句实话并收起浮层。
    Ok(Some("已打开系统分享"))
}

#[cfg(target_os = "ios")]
fn ios_temp_png(png: &[u8], stem: &str) -> Result<std::path::PathBuf, String> {
    let dir = std::env::temp_dir().join("save_card");
    std::fs::create_dir_all(&dir).map_err(|e| format!("写临时文件失败，{e}"))?;
    let path = dir.join(format!("{stem}.png"));
    std::fs::write(&path, png).map_err(|e| format!("写临时文件失败，{e}"))?;
    Ok(path)
}
