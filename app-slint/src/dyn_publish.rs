//! 发布 / 编辑动态页与转发面板（#497，EPIC #353 模块 7）。
//!
//! 对照基线 `dynamics_create/view.dart`（`CreateDynPanel`）、
//! `dynamics_repost/view.dart`（`RepostPanel`）与 `common/publish/*`。
//!
//! - 请求：`bili_api::dyn_publish`（发布 / 转发 / 编辑，#489）、
//!   `bili_api::upload::send_upload_bfs`（配图）、`bili_api::reply_write`
//!   （转发时「同时评论」）；
//! - 规则：正文节点、`scene`、`option`、`upload_id` 在
//!   `bili_domain::dyn_publish`；编辑时的初值、定时发布的默认值与校验、能不能
//!   点发布、标题截断、转发预览、纯文本分段在 `bili_domain::dyn_compose`。
//!
//! 输入框是纯文本：插表情就是插 `[xxx]`，同时记一个「记号」；编辑时原有的
//! @ / 表情 / 投票 / BV 等也记成记号。发布时按记号把文本切回段落
//! （`dyn_compose::segment`），与基线富文本编辑器交出的段落一致。
//!
//! 配图：桌面用系统文件对话框（`rfd`）；发布时整批并发上传，一张失败就停掉
//! 其余几张（基线 eagerError + cancelToken），上传中可取消、关掉页面也取消
//! （#273）。移动端选图随 #448 / #449。
//!
//! @ 提及、选择话题、发起投票、直播预约的页面在 `dyn_pub_extra`（#498），
//! 选好了经 [`insert_mentions`]、[`set_topic`]、[`put_vote`]、[`set_reserve`]
//! 交回这里；正文里刚敲一个 `@` 也弹出选人（[`body_edited`]）。
//!
//! 发布 / 转发成功后按设置过一会儿检查新动态是否仅自己可见（#612，
//! `crate::antifraud`，基线 `RequestUtils.checkCreatedDyn`）。
//!
//! 与基线不同、先不做的：发布成功后把新动态插进列表
//! （`RequestUtils.insertCreatedDyn`）；图片裁剪（基线只在移动端）。
//!
//! 调试（`KK_NAV`）：`dyn-publish` 打开发布页、`dyn-publish-edit` 编辑动态
//! 详情页上那条、`dyn-publish-text=字`、`dyn-publish-pic=<本地图片>`、
//! `dyn-publish-emote`（开表情面板）、`dyn-publish-emote-pick=p-i`、
//! `dyn-publish-menu=1|2`、`dyn-publish-timer=yyyy-mm-dd-HH-MM`、
//! `dyn-publish-go`（真的发出去）、`dyn-publish-close`；`dyn-repost=n`（当前
//! 标签第 n 条，详情页上 0 是顶部那张）、`dyn-repost-video=<aid>`、
//! `dyn-repost-reply`（勾「同时评论」）、`dyn-repost-go`。

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bili_api::dyn_publish::{self as api, EditSign};
use bili_api::http::{RequestContext, TransportConfig};
use bili_api::reply_write::{self, ReplyAddParams};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::image_url;
use bili_domain::antifraud::DynSent;
use bili_domain::dyn_card::{DynCard, DynCount, DynStat};
use bili_domain::dyn_compose::{self as compose, Token};
use bili_domain::dyn_pub_extra;
use bili_domain::dyn_publish::{
    self as domain, DynDraft, EditKind, PubPic, PublishOption, ReplyOption, RepostSource,
    RepostTarget,
};
use bili_domain::dynamic::ReserveInfo;
use bili_domain::error::{DomainError, ErrorKind};
use chrono::{Datelike, Local, NaiveDate, NaiveDateTime, TimeZone, Timelike};
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel, Weak};
use tokio::runtime::Handle;
use tokio::task::{AbortHandle, JoinSet};

use crate::covers::Covers;
use crate::session::Session;
use crate::{AppWindow, DynPubPicRow, DynPublish};

/// 配图的缩略图质量。
const QUALITY: u32 = image_url::DEFAULT_QUALITY;

/// 编辑成功后隔多久重取详情（基线 `Timer(500ms)`）。
const EDIT_RELOAD_DELAY: Duration = Duration::from_millis(500);

/// 配图上传的 `category` / `biz`（基线 `beginBfs(category: 'daily', biz: 'new_dyn')`）。
const UPLOAD_CATEGORY: &str = "daily";
const UPLOAD_BIZ: &str = "new_dyn";

/// 稿件转发的 `dyn_type`（基线视频页 `dynType: 8`）与评论区类型（视频 1）。
const ARCHIVE_DYN_TYPE: i64 = 8;
const ARCHIVE_REPLY_TYPE: i64 = 1;

/// 收藏夹分享至动态的 `dyn_type`（基线收藏夹详情 `dynType: 4300`，没有「同时评论」）。
const FAV_DYN_TYPE: i64 = 4300;

/// 一张配图：本地新选的，或编辑时原有的网络图。
#[derive(Clone)]
enum Pic {
    Local(PathBuf),
    Remote(PubPic),
}

/// 发布页 / 转发面板各自要的东西。
#[derive(Clone)]
enum Mode {
    /// 发新动态；`edit` 有值时是编辑。
    Publish {
        edit: Option<EditTarget>,
    },
    Repost(RepostJob),
}

#[derive(Clone)]
struct EditTarget {
    dyn_id: String,
    repost_dyn_id: Option<String>,
}

#[derive(Clone)]
struct RepostJob {
    target: RepostTarget,
    source: Option<RepostSource>,
    /// 「同时评论」评到哪。
    reply: Option<(i64, i64)>,
    /// 转发成功后给哪张卡的转发数 +1：`(标签, 动态 id)`。
    card: Option<(usize, String)>,
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    mode: Option<Mode>,
    tokens: Vec<Token>,
    pics: Vec<Pic>,
    pic_rows: std::rc::Rc<VecModel<DynPubPicRow>>,
    topic: Option<(i64, String)>,
    /// 挂着的直播预约（编辑时不带，基线同）。
    reserve: Option<ReserveInfo>,
    /// 正文上一次的样子：比出「刚敲了一个 `@`」。
    last_body: String,
    private_pub: bool,
    reply_option: ReplyOption,
    timer: Option<NaiveDateTime>,
    /// 日期框选好、还没选时间的那一天。
    pending_date: Option<NaiveDate>,
    /// 上传 / 发布中：在飞的任务（取消、关页面时停掉）。
    job: Option<AbortHandle>,
    uploading: bool,
    /// 每开一次页面 / 每发一次 +1，丢掉旧任务的回包。
    generation: u64,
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

fn with_ui(f: impl FnOnce(DynPublish<'_>)) {
    if let Some(app) = window() {
        f(app.global::<DynPublish>());
    }
}

fn toast(text: &str) {
    if let Some(app) = window() {
        crate::toast::show(&app, text, false);
    }
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let pic_rows = std::rc::Rc::new(VecModel::<DynPubPicRow>::default());
    let ui = app.global::<DynPublish>();
    ui.set_pics(ModelRc::from(pic_rows.clone()));
    ui.on_create(open_create);
    ui.on_close(close);
    ui.on_publish(publish);
    ui.on_repost_send(publish);
    ui.on_title_edited(|t| title_edited(t.as_str()));
    ui.on_body_edited(|t| body_edited(t.as_str()));
    ui.on_emote_toggle(emote_toggle);
    ui.on_emote_pick(emote_pick);
    ui.on_add_pic(pick_pics);
    ui.on_remove_pic(remove_pic);
    ui.on_set_private(set_private);
    ui.on_set_reply(set_reply);
    ui.on_timer_clicked(timer_clicked);
    ui.on_timer_clear(|| {
        with_state(|s| s.timer = None);
        publish_options();
    });
    ui.on_date_picked(date_picked);
    ui.on_time_picked(time_picked);
    ui.on_topic_clicked(crate::dyn_pub_extra::open_topic);
    ui.on_topic_clear(|| {
        with_state(|s| s.topic = None);
        publish_options();
    });
    ui.on_tool(|k| match k {
        0 => crate::dyn_pub_extra::open_mention(None),
        1 => open_vote(),
        _ => open_reserve(),
    });
    ui.on_reserve_clicked(open_reserve);
    ui.on_reserve_clear(|| {
        with_state(|s| s.reserve = None);
        publish_reserve();
    });
    ui.on_cancel_busy(cancel_upload);
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        mode: None,
        tokens: Vec::new(),
        pics: Vec::new(),
        pic_rows,
        topic: None,
        reserve: None,
        last_body: String::new(),
        private_pub: false,
        reply_option: ReplyOption::Allow,
        timer: None,
        pending_date: None,
        job: None,
        uploading: false,
        generation: 0,
    }));
}

fn logged_in() -> bool {
    let ok = with_state(|s| s.session.main_account().is_some()).unwrap_or(false);
    if !ok {
        toast("账号未登录");
    }
    ok
}

/// 页面 / 面板开着没有。
pub fn is_open() -> bool {
    with_state(|s| s.mode.is_some()).unwrap_or(false)
}

/// 返回键 / Esc：先关菜单，再关表情面板，最后关页面。关了什么返回 true。
pub fn close_top() -> bool {
    if !is_open() {
        return false;
    }
    let Some(app) = window() else { return false };
    let ui = app.global::<DynPublish>();
    if ui.get_menu() != 0 {
        ui.set_menu(0);
    } else if ui.get_emote_open() {
        ui.set_emote_open(false);
    } else {
        close();
    }
    true
}

/// 重置成一张空白页，`mode` 是要打开的那种。
fn reset(s: &mut State, mode: Mode) {
    if let Some(job) = s.job.take() {
        job.abort();
    }
    s.generation += 1;
    s.mode = Some(mode);
    s.tokens.clear();
    s.pics.clear();
    s.pic_rows.set_vec(Vec::new());
    s.topic = None;
    s.reserve = None;
    s.last_body.clear();
    s.private_pub = false;
    s.reply_option = ReplyOption::Allow;
    s.timer = None;
    s.pending_date = None;
    s.uploading = false;
}

fn reset_ui(ui: &DynPublish<'_>) {
    ui.set_title_text("".into());
    ui.set_body_text("".into());
    ui.set_emote_open(false);
    ui.set_busy_text("".into());
    ui.set_busy_cancel(false);
    ui.set_menu(0);
    ui.set_repost_reply(false);
    ui.set_reserve_title("".into());
    ui.set_reserve_time("".into());
}

/// 发新动态（动态页顶栏「+」）。
pub fn open_create() {
    if !logged_in() {
        return;
    }
    with_state(|s| reset(s, Mode::Publish { edit: None }));
    with_ui(|ui| {
        reset_ui(&ui);
        ui.set_editing(false);
        ui.set_shown(true);
    });
    publish_options();
    refresh_can_publish();
}

/// 改正文（插 @ / 表情 / 投票、编辑时的初值）：界面和「上一次的样子」一起改。
fn set_body(ui: &DynPublish<'_>, text: String) {
    with_state(|s| s.last_body.clone_from(&text));
    ui.set_body_text(text.into());
}

/// 正文被用户改了：刚敲一个 `@` 就弹出选人（基线 `onMention`）。
fn body_edited(text: &str) {
    let typed = with_state(|s| {
        let typed = dyn_pub_extra::typed_at(&s.last_body, text);
        text.clone_into(&mut s.last_body);
        typed
    })
    .flatten();
    refresh_can_publish();
    if typed.is_some() {
        crate::dyn_pub_extra::open_mention(typed);
    }
}

/// 选好的人插进正文（`typed`：刚敲的那个 `@` 的位置，替换掉它；多选时只有
/// 第一个替换，其余接末尾，基线同）。
pub fn insert_mentions(people: &[(String, String)], typed: Option<usize>) {
    let Some(app) = window() else { return };
    let ui = app.global::<DynPublish>();
    let mut body = ui.get_body_text().to_string();
    let mut typed = typed;
    with_state(|s| {
        for (name, uid) in people {
            body = dyn_pub_extra::insert_mention(&body, name, typed.take());
            let token = dyn_pub_extra::at_token(name, uid);
            if !s.tokens.iter().any(|t| t.text == token.text) {
                s.tokens.push(token);
            }
        }
    });
    set_body(&ui, body);
    refresh_can_publish();
}

/// 选好了话题。
pub fn set_topic(id: i64, name: String) {
    with_state(|s| s.topic = Some((id, name)));
    publish_options();
}

/// 投票：正文里已有就编辑它，否则新建（基线 `voteBtn`）。
fn open_vote() {
    let vote_id = window().and_then(|app| {
        let body = app.global::<DynPublish>().get_body_text().to_string();
        with_state(|s| dyn_pub_extra::current_vote_id(&body, &s.tokens)).flatten()
    });
    crate::dyn_pub_extra::open_vote(vote_id);
}

/// 投票存好了：放进正文（已有的换掉）。
pub fn put_vote(title: &str, vote_id: i64) {
    let Some(app) = window() else { return };
    let ui = app.global::<DynPublish>();
    let body = ui.get_body_text().to_string();
    let Some(body) = with_state(|s| dyn_pub_extra::put_vote(&body, &mut s.tokens, title, vote_id))
    else {
        return;
    };
    set_body(&ui, body);
    refresh_can_publish();
}

/// 直播预约：已挂着就编辑它。
fn open_reserve() {
    let sid = with_state(|s| s.reserve.as_ref().map(|r| r.id)).flatten();
    crate::dyn_pub_extra::open_reserve(sid);
}

/// 预约存好了：挂到发布内容上。
pub fn set_reserve(reserve: ReserveInfo) {
    with_state(|s| s.reserve = Some(reserve));
    publish_reserve();
}

fn publish_reserve() {
    let reserve = with_state(|s| s.reserve.clone()).flatten();
    with_ui(|ui| match reserve {
        Some(r) => {
            ui.set_reserve_title(r.title.as_str().into());
            ui.set_reserve_time(
                Local
                    .timestamp_opt(r.live_plan_start_time, 0)
                    .single()
                    .map(|t| t.format("%Y-%m-%d %H:%M").to_string())
                    .unwrap_or_default()
                    .into(),
            );
        }
        None => {
            ui.set_reserve_title("".into());
            ui.set_reserve_time("".into());
        }
    });
}

/// 编辑一条已发布的动态（动态详情右上角菜单「编辑动态」，基线 `_onEdit`）。
pub fn open_edit(card: &DynCard) {
    if !logged_in() {
        return;
    }
    let Some(seed) = compose::edit_seed(card) else {
        toast("动态 id 缺失");
        return;
    };
    let closed = compose::repost_reply_target(card)
        .is_some_and(|(oid, _)| compose::edit_reply_closed(crate::reply::main_error_code(oid)));
    let text = compose::seed_text(&seed.items);
    with_state(|s| {
        reset(
            s,
            Mode::Publish {
                edit: Some(EditTarget {
                    dyn_id: seed.dyn_id.clone(),
                    repost_dyn_id: seed.repost_dyn_id.clone(),
                }),
            },
        );
        s.tokens = compose::seed_tokens(&seed.items);
        s.topic = seed.topic.clone();
        s.private_pub = seed.private_pub;
        s.reply_option = if closed {
            ReplyOption::Close
        } else {
            ReplyOption::Allow
        };
        s.pics = seed.pics.iter().cloned().map(Pic::Remote).collect();
    });
    with_ui(|ui| {
        reset_ui(&ui);
        ui.set_editing(true);
        ui.set_title_text(seed.title.clone().unwrap_or_default().into());
        set_body(&ui, text);
        ui.set_shown(true);
    });
    publish_pics();
    publish_options();
    refresh_can_publish();
}

/// 转发一条动态（卡片 / 详情底栏的「转发」）。`tab` 是卡片所在的标签，
/// 转发成功后给它的转发数 +1。
pub fn open_repost(card: &DynCard, tab: usize) {
    if !logged_in() {
        return;
    }
    let preview = compose::repost_preview(card);
    let job = RepostJob {
        target: RepostTarget {
            dyn_id_str: card.id_str.clone(),
            rid: None,
            dyn_type: None,
        },
        source: compose::repost_source(card),
        reply: compose::repost_reply_target(card),
        card: card.id_str.clone().map(|id| (tab, id)),
    };
    show_repost(job, "转发动态", "转发", preview);
}

/// 把稿件分享至动态（视频详情的分享菜单，#499）。
pub fn open_repost_video(aid: i64, cover: Option<String>, title: &str, uname: Option<String>) {
    open_share(
        aid,
        ARCHIVE_DYN_TYPE,
        Some((aid, ARCHIVE_REPLY_TYPE)),
        compose::RepostPreview {
            pic: cover,
            text: title.to_owned(),
            uname,
        },
    );
}

/// 把番剧这一集分享至动态（番剧页的分享菜单，#905）：`rid` 是 `ep_id`，`dyn_type`
/// 按季类型（`bili_domain::pgc_play::repost_dyn_type`），「同时评论」落到本集稿件
/// 的评论区（基线 `replyInfo: (oid: aid, replyType: 1)`）；没有作者名（基线 `uname: ''`）。
pub fn open_repost_pgc(ep_id: i64, dyn_type: i64, aid: i64, cover: Option<String>, text: &str) {
    open_share(
        ep_id,
        dyn_type,
        (aid > 0).then_some((aid, ARCHIVE_REPLY_TYPE)),
        compose::RepostPreview {
            pic: cover,
            text: text.to_owned(),
            uname: None,
        },
    );
}

/// 把音频分享至动态（音频页的分享菜单，#654）：视频的音频 `dyn_type` 8、音频区
/// 稿件 256；基线不带「同时评论」。
pub fn open_repost_audio(
    rid: i64,
    dyn_type: i64,
    cover: Option<String>,
    title: &str,
    uname: Option<String>,
) {
    open_share(
        rid,
        dyn_type,
        None,
        compose::RepostPreview {
            pic: cover,
            text: title.to_owned(),
            uname,
        },
    );
}

/// 把公开收藏夹分享至动态（收藏夹详情的菜单，#499）。
pub fn open_share_fav(media_id: i64, cover: Option<String>, title: &str, uname: Option<String>) {
    open_share(
        media_id,
        FAV_DYN_TYPE,
        None,
        compose::RepostPreview {
            pic: cover,
            text: title.to_owned(),
            uname,
        },
    );
}

/// 分享至动态（基线 `RepostPanel(rid:, dynType:)`）：没登录提示「账号未登录」。
fn open_share(rid: i64, dyn_type: i64, reply: Option<(i64, i64)>, preview: compose::RepostPreview) {
    if !logged_in() {
        return;
    }
    let job = RepostJob {
        target: RepostTarget {
            dyn_id_str: None,
            rid: Some(rid),
            dyn_type: Some(dyn_type),
        },
        source: None,
        reply,
        card: None,
    };
    show_repost(job, "分享至动态", "发布", preview);
}

fn show_repost(job: RepostJob, title: &str, button: &str, preview: compose::RepostPreview) {
    let reply_shown = job.reply.is_some();
    with_state(|s| reset(s, Mode::Repost(job)));
    with_ui(|ui| {
        reset_ui(&ui);
        ui.set_repost_title(title.into());
        ui.set_repost_button(button.into());
        ui.set_repost_uname(preview.uname.clone().unwrap_or_default().into());
        ui.set_repost_text(preview.text.clone().into());
        ui.set_repost_has_pic(preview.pic.is_some());
        ui.set_repost_pic(Image::default());
        ui.set_repost_reply_shown(reply_shown);
        ui.set_repost_shown(true);
    });
    if let Some(url) = preview.pic {
        load_image(image_url::thumbnail(&url, QUALITY), |ui, img| {
            ui.set_repost_pic(img);
        });
    }
}

/// 关页面 / 面板。上传中就停掉整批（#273）；发布请求已经发出去时不让关
/// （基线的加载框挡着返回）。
pub fn close() {
    let blocked = with_state(|s| s.job.is_some() && !s.uploading).unwrap_or(false);
    if blocked {
        return;
    }
    with_state(|s| {
        if let Some(job) = s.job.take() {
            job.abort();
        }
        s.generation += 1;
        s.mode = None;
        s.uploading = false;
    });
    with_ui(|ui| {
        ui.set_shown(false);
        ui.set_repost_shown(false);
        ui.set_emote_open(false);
        ui.set_busy_text("".into());
        ui.set_menu(0);
    });
}

// ─────────────────────────── 字段 ───────────────────────────

fn title_edited(t: &str) {
    let clamped = compose::clamp_title(t);
    if clamped != t {
        with_ui(|ui| ui.set_title_text(clamped.into()));
    }
}

fn refresh_can_publish() {
    let count = with_state(|s| s.pics.len()).unwrap_or(0);
    with_ui(|ui| {
        let ok = compose::can_publish(&ui.get_body_text(), count);
        ui.set_can_publish(ok);
    });
}

/// 把可见范围、评论设置、定时、话题写到界面上。
fn publish_options() {
    let Some((private_pub, reply, timer, topic, editing)) = with_state(|s| {
        let editing = matches!(&s.mode, Some(Mode::Publish { edit: Some(_) }));
        (
            s.private_pub,
            s.reply_option,
            s.timer,
            s.topic.as_ref().map(|t| t.1.clone()),
            editing,
        )
    }) else {
        return;
    };
    with_ui(|ui| {
        ui.set_private(private_pub);
        ui.set_reply_option(match reply {
            ReplyOption::Allow => 0,
            ReplyOption::Close => 1,
            ReplyOption::Choose => 2,
        });
        ui.set_timer_label(
            timer
                .map(|t| t.format("%Y-%m-%d %H:%M").to_string())
                .unwrap_or_default()
                .into(),
        );
        ui.set_can_timer(!editing && !private_pub);
        ui.set_topic(topic.unwrap_or_default().into());
    });
}

fn set_private(on: bool) {
    with_state(|s| s.private_pub = on);
    publish_options();
}

fn set_reply(k: i32) {
    with_state(|s| {
        s.reply_option = match k {
            1 => ReplyOption::Close,
            2 => ReplyOption::Choose,
            _ => ReplyOption::Allow,
        };
    });
    publish_options();
}

// ─────────────────────────── 表情 ───────────────────────────

fn emote_toggle() {
    let open = window().is_some_and(|app| {
        let ui = app.global::<DynPublish>();
        let open = !ui.get_emote_open();
        ui.set_emote_open(open);
        open
    });
    if open {
        crate::reply_write::load_emotes();
    }
}

/// 点了一个表情：接在正文末尾（同评论框），并记成记号。
fn emote_pick(pack: i32, index: i32) {
    let Some(text) = crate::reply_write::emote_text(pack, index) else {
        return;
    };
    if text.is_empty() {
        return;
    }
    with_state(|s| {
        if !s.tokens.iter().any(|t| t.text == text) {
            s.tokens.push(compose::emote_token(&text));
        }
    });
    with_ui(|ui| {
        let mut body = ui.get_body_text().to_string();
        body.push_str(&text);
        set_body(&ui, body);
    });
    refresh_can_publish();
}

// ─────────────────────────── 配图 ───────────────────────────

/// 选图（系统文件对话框，可多选）。
fn pick_pics() {
    crate::file_dialog::pick_files("选择图片", crate::file_dialog::IMAGES, add_pics);
}

/// 加几张本地图（超过上限的丢掉并提示，基线同）。调试入口 `dyn-publish-pic=` 也走这里。
fn add_pics(paths: Vec<PathBuf>) {
    let full = with_state(|s| {
        let mut full = false;
        for p in paths {
            if s.pics.len() >= compose::PIC_LIMIT {
                full = true;
                break;
            }
            s.pics.push(Pic::Local(p));
        }
        full
    })
    .unwrap_or(false);
    if full {
        toast(&format!("最多选择{}张图片", compose::PIC_LIMIT));
    }
    publish_pics();
    refresh_can_publish();
}

fn remove_pic(i: i32) {
    with_state(|s| {
        if let Ok(i) = usize::try_from(i)
            && i < s.pics.len()
        {
            s.pics.remove(i);
        }
    });
    publish_pics();
    refresh_can_publish();
}

/// 把配图列表重新摆一遍：本地图直接读文件，网络图走封面缓存。
fn publish_pics() {
    let Some((pics, rows)) = with_state(|s| (s.pics.clone(), s.pic_rows.clone())) else {
        return;
    };
    let mut remote = Vec::new();
    let list: Vec<DynPubPicRow> = pics
        .iter()
        .map(|p| {
            let image = match p {
                Pic::Local(path) => Image::load_from_path(path).unwrap_or_default(),
                Pic::Remote(pic) => {
                    if let Some(src) = pic.img_src.as_deref() {
                        remote.push(image_url::thumbnail(src, QUALITY));
                    }
                    Image::default()
                }
            };
            DynPubPicRow { image }
        })
        .collect();
    rows.set_vec(list);
    with_ui(|ui| ui.set_can_add_pic(pics.len() < compose::PIC_LIMIT));
    for url in remote {
        load_image(url.clone(), move |_, img| {
            with_state(|s| {
                // 期间可能删过图：按地址认回那一行。
                let at = s.pics.iter().position(|p| match p {
                    Pic::Remote(r) => r
                        .img_src
                        .as_deref()
                        .is_some_and(|src| image_url::thumbnail(src, QUALITY) == url),
                    Pic::Local(_) => false,
                });
                if let Some(at) = at.filter(|&at| at < s.pic_rows.row_count()) {
                    s.pic_rows.set_row_data(at, DynPubPicRow { image: img });
                }
            });
        });
    }
}

/// 取一张网络图（缓存命中直接用），回到 UI 线程交给 `put`。
fn load_image(url: String, put: impl FnOnce(DynPublish<'_>, Image) + 'static) {
    let Some((covers, rt)) = with_state(|s| (s.covers.clone(), s.rt.clone())) else {
        return;
    };
    if let Some(px) = covers.cached(&url) {
        with_ui(|ui| put(ui, Image::from_rgba8(px)));
        return;
    }
    // `put` 不是 Send，先存起来，图回来按地址认领。
    let key = PENDING.with_borrow_mut(|p| {
        p.push((url.clone(), Box::new(put)));
        url.clone()
    });
    rt.spawn(async move {
        if let Some(px) = covers.load(&key).await {
            let _ = slint::invoke_from_event_loop(move || {
                let puts: Vec<_> = PENDING.with_borrow_mut(|p| {
                    let (hit, rest): (Vec<_>, Vec<_>) =
                        std::mem::take(p).into_iter().partition(|(u, _)| *u == key);
                    *p = rest;
                    hit
                });
                for (_, put) in puts {
                    with_ui(|ui| put(ui, Image::from_rgba8(px.clone())));
                }
            });
        }
    });
}

type ImagePut = Box<dyn FnOnce(DynPublish<'_>, Image)>;

crate::ui_local::ui_local! {
    static PENDING: RefCell<Vec<(String, ImagePut)>> = const { RefCell::new(Vec::new()) };
}

// ─────────────────────────── 定时发布 ───────────────────────────

fn timer_clicked() {
    let today = Local::now().date_naive();
    with_ui(|ui| {
        ui.set_date_year(today.year());
        ui.set_date_month(i32::try_from(today.month()).unwrap_or(1));
        ui.set_date_day(i32::try_from(today.day()).unwrap_or(1));
        ui.set_date_token(ui.get_date_token().wrapping_add(1));
    });
}

fn date_picked(y: i32, m: i32, d: i32) {
    let (Ok(m), Ok(d)) = (u32::try_from(m), u32::try_from(d)) else {
        return;
    };
    let Some(date) = NaiveDate::from_ymd_opt(y, m, d) else {
        return;
    };
    let now = Local::now();
    let days = (date - now.date_naive()).num_days();
    if !compose::timer_pub_date_ok(days) {
        toast(&format!(
            "只能选今天起{}天内的日期",
            compose::TIMER_MAX_DAYS
        ));
        return;
    }
    with_state(|s| s.pending_date = Some(date));
    let (h, mi) = compose::timer_pub_default(
        i32::try_from(now.hour()).unwrap_or(0),
        i32::try_from(now.minute()).unwrap_or(0),
    );
    with_ui(|ui| {
        ui.set_time_hour(h);
        ui.set_time_minute(mi);
        ui.set_time_token(ui.get_time_token().wrapping_add(1));
    });
}

fn time_picked(h: i32, m: i32) {
    let Some(date) = with_state(|s| s.pending_date.take()).flatten() else {
        return;
    };
    set_timer(date, h, m);
}

fn set_timer(date: NaiveDate, h: i32, m: i32) {
    let now = Local::now();
    let ok = compose::timer_pub_ok(
        date == now.date_naive(),
        i32::try_from(now.hour()).unwrap_or(0),
        i32::try_from(now.minute()).unwrap_or(0),
        h,
        m,
    );
    if !ok {
        toast("时间设置错误，至少选择6分钟之后");
        return;
    }
    let (Ok(h), Ok(m)) = (u32::try_from(h), u32::try_from(m)) else {
        return;
    };
    let Some(at) = date.and_hms_opt(h, m, 0) else {
        return;
    };
    with_state(|s| s.timer = Some(at));
    publish_options();
}

// ─────────────────────────── 发布 ───────────────────────────

/// 主账号的写操作上下文；未登录给「账号未登录」。
fn write_context(session: &Session) -> Result<RequestContext, DomainError> {
    session
        .main_account()
        .as_ref()
        .and_then(bili_api::account_request::web_context)
        .ok_or_else(|| DomainError::new(ErrorKind::Auth, "账号未登录"))
}

fn clock() -> (i64, u32) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    (
        i64::try_from(now.as_secs()).unwrap_or_default(),
        now.subsec_nanos(),
    )
}

/// 发布（发布页的「发布」、转发面板的「转发 / 发布」）。有本地图先整批上传。
fn publish() {
    let Some((mode, generation, locals, busy)) = with_state(|s| {
        let locals: Vec<(usize, PathBuf)> = s
            .pics
            .iter()
            .enumerate()
            .filter_map(|(i, p)| match p {
                Pic::Local(path) => Some((i, path.clone())),
                Pic::Remote(_) => None,
            })
            .collect();
        (s.mode.clone(), s.generation, locals, s.job.is_some())
    }) else {
        return;
    };
    if busy {
        return;
    }
    let Some(mode) = mode else { return };
    if let Mode::Publish { .. } = mode {
        let ok = window().is_some_and(|app| app.global::<DynPublish>().get_can_publish());
        if !ok {
            return;
        }
    }
    if locals.is_empty() {
        submit(generation, Vec::new());
        return;
    }
    upload_all(generation, locals);
}

/// 整批并发上传；一张失败就停掉其余几张（`JoinSet` 一丢全停）。
fn upload_all(generation: u64, locals: Vec<(usize, PathBuf)>) {
    let total = locals.len();
    with_ui(|ui| {
        ui.set_busy_text(format!("正在上传图片 0/{total}…").into());
        ui.set_busy_cancel(true);
    });
    with_state(|s| {
        s.uploading = true;
        let session = s.session.clone();
        let handle = s.rt.spawn(async move {
            let ctx = match write_context(&session) {
                Ok(ctx) => ctx,
                Err(e) => {
                    let _ = slint::invoke_from_event_loop(move || upload_failed(generation, &e));
                    return;
                }
            };
            let mut set = JoinSet::new();
            for (i, path) in locals {
                let ctx = ctx.clone();
                set.spawn(async move {
                    let transport = ReqwestTransport::new(TransportConfig::default());
                    let path = path.to_string_lossy().into_owned();
                    let r = bili_api::upload::send_upload_bfs(
                        &transport,
                        &ctx,
                        &path,
                        Some(UPLOAD_CATEGORY),
                        Some(UPLOAD_BIZ),
                    )
                    .await;
                    (i, r)
                });
            }
            let mut done = Vec::new();
            while let Some(joined) = set.join_next().await {
                let (i, r) = match joined {
                    Ok(v) => v,
                    Err(e) => {
                        let e =
                            DomainError::new(ErrorKind::Network, format!("上传任务未完成: {e}"));
                        let _ =
                            slint::invoke_from_event_loop(move || upload_failed(generation, &e));
                        return;
                    }
                };
                match r {
                    Ok(img) => {
                        done.push((
                            i,
                            PubPic {
                                img_width: img.width,
                                img_height: img.height,
                                img_size: img.size,
                                img_src: Some(img.url),
                            },
                        ));
                        let n = done.len();
                        let _ = slint::invoke_from_event_loop(move || {
                            if with_state(|s| s.generation == generation).unwrap_or(false) {
                                with_ui(|ui| {
                                    ui.set_busy_text(format!("正在上传图片 {n}/{total}…").into());
                                });
                            }
                        });
                    }
                    Err(e) => {
                        // 其余几张随 `set` 一起丢掉（abort）。已传完的在服务端留着，
                        // 没有删除接口，基线也是这样。
                        let _ =
                            slint::invoke_from_event_loop(move || upload_failed(generation, &e));
                        return;
                    }
                }
            }
            let _ = slint::invoke_from_event_loop(move || uploaded(generation, done));
        });
        s.job = Some(handle.abort_handle());
    });
}

fn upload_failed(generation: u64, e: &DomainError) {
    let current = with_state(|s| {
        if s.generation != generation {
            return false;
        }
        s.job = None;
        s.uploading = false;
        true
    })
    .unwrap_or(false);
    if !current {
        return;
    }
    with_ui(|ui| ui.set_busy_text("".into()));
    if e.kind() != ErrorKind::Cancelled {
        toast(&format!("图片上传失败：{}", e.detail()));
    }
}

fn uploaded(generation: u64, done: Vec<(usize, PubPic)>) {
    let current = with_state(|s| {
        if s.generation != generation {
            return false;
        }
        s.job = None;
        s.uploading = false;
        true
    })
    .unwrap_or(false);
    if current {
        submit(generation, done);
    }
}

/// 上传中点「取消」：停掉整批，不提示（基线同，#273）。
fn cancel_upload() {
    let cancelled = with_state(|s| {
        if !s.uploading {
            return false;
        }
        if let Some(job) = s.job.take() {
            job.abort();
        }
        s.generation += 1;
        s.uploading = false;
        true
    })
    .unwrap_or(false);
    if cancelled {
        with_ui(|ui| ui.set_busy_text("".into()));
    }
}

/// 拼好正文与配图，发请求。`uploaded` 是刚传好的本地图（按原下标）。
fn submit(generation: u64, uploaded: Vec<(usize, PubPic)>) {
    let Some(app) = window() else { return };
    let ui = app.global::<DynPublish>();
    let text = ui.get_body_text().to_string();
    let title = ui.get_title_text().to_string();
    let also_reply = ui.get_repost_reply();
    let Some((mode, draft, session, rt)) = with_state(|s| {
        let mode = s.mode.clone()?;
        let items = compose::segment(&text, &s.tokens);
        let draft = match &mode {
            Mode::Publish { edit } => {
                let pics = (!s.pics.is_empty()).then(|| {
                    s.pics
                        .iter()
                        .enumerate()
                        .filter_map(|(i, p)| match p {
                            Pic::Remote(r) => Some(r.clone()),
                            Pic::Local(_) => uploaded
                                .iter()
                                .find(|(at, _)| *at == i)
                                .map(|(_, p)| p.clone()),
                        })
                        .collect()
                });
                DynDraft {
                    contents: domain::publish_contents(&text, &items, None),
                    title: Some(title.clone()),
                    pics,
                    option: PublishOption {
                        private_pub: s.private_pub.then_some(1),
                        timer_pub_time: if edit.is_some() {
                            None
                        } else {
                            s.timer
                                .and_then(|t| Local.from_local_datetime(&t).single())
                                .map(|t| t.timestamp())
                        },
                        reply_option: Some(s.reply_option),
                    },
                    topic: s.topic.clone(),
                    // 编辑时不带预约（基线 `_isEdit ? null : ...`）。
                    attach_reserve_id: if edit.is_some() {
                        None
                    } else {
                        s.reserve.as_ref().map(|r| r.id)
                    },
                }
            }
            Mode::Repost(job) => DynDraft {
                contents: domain::publish_contents(&text, &items, job.source.as_ref()),
                ..DynDraft::default()
            },
        };
        Some((mode, draft, s.session.clone(), s.rt.clone()))
    })
    .flatten() else {
        return;
    };
    ui.set_busy_text(
        match &mode {
            Mode::Publish { .. } => "正在发布…",
            Mode::Repost(_) => "正在转发…",
        }
        .into(),
    );
    ui.set_busy_cancel(false);
    // 「同时评论」与转发并行发，不等它（基线同，失败另提示）。
    if let Mode::Repost(job) = &mode
        && let Some((oid, kind)) = job.reply
        && compose::repost_also_reply(also_reply, &text)
    {
        send_reply(&rt, &session, oid, kind, text.clone(), &items_at(&text));
    }
    let kind = sent_kind(&mode, &draft);
    let job = rt.spawn(async move {
        let result = send(&session, &mode, &draft).await;
        let _ = slint::invoke_from_event_loop(move || {
            let id = sent(generation, &mode, result);
            // 反诈：过一会儿换无账号看看新动态在不在（#612，基线
            // `checkCreatedDyn`）。
            if let Some(id) = id {
                crate::antifraud::dyn_sent(id, kind, text);
            }
        });
    });
    with_state(|s| s.job = Some(job.abort_handle()));
}

/// 正文里的 @（昵称 → mid），给「同时评论」用。
fn items_at(text: &str) -> Vec<(String, i64)> {
    let tokens = with_state(|s| s.tokens.clone()).unwrap_or_default();
    let mut out: Vec<(String, i64)> = Vec::new();
    for item in compose::segment(text, &tokens) {
        if item.kind == EditKind::At
            && let Some(mid) = item.id.as_deref().and_then(|v| v.parse().ok())
            && !out.iter().any(|(n, _)| *n == item.raw_text)
        {
            out.push((item.raw_text, mid));
        }
    }
    out
}

/// 新动态的 id（反诈检查用，#612）。
fn created_id(c: api::DynCreated) -> Option<String> {
    c.dyn_id_str
        .filter(|s| !s.is_empty())
        .or_else(|| c.dyn_id.map(|i| i.to_string()))
}

/// 发出去的是哪一种（决定要不要做反诈检查，`antifraud::should_check_dyn`）。
fn sent_kind(mode: &Mode, draft: &DynDraft) -> DynSent {
    match mode {
        Mode::Publish { edit: None } => DynSent::Create {
            private: draft.option.private_pub.is_some(),
            scheduled: draft.option.timer_pub_time.is_some(),
        },
        Mode::Publish { edit: Some(_) } => DynSent::Edit,
        Mode::Repost(_) => DynSent::Repost,
    }
}

/// 发出去，成功时给新动态的 id（编辑没有）。
async fn send(
    session: &Session,
    mode: &Mode,
    draft: &DynDraft,
) -> Result<Option<String>, DomainError> {
    let ctx = write_context(session)?;
    let mid = session.main_account().and_then(|a| a.mid()).unwrap_or(0);
    let transport = ReqwestTransport::new(TransportConfig::default());
    let (now, seed) = clock();
    match mode {
        Mode::Publish { edit: None } => {
            let upload_id = domain::upload_id(mid, false, now, seed);
            let req = api::create_request(draft, &RepostTarget::default(), &upload_id);
            api::send_create(&transport, &ctx, &req)
                .await
                .map(created_id)
        }
        Mode::Publish { edit: Some(e) } => {
            let anon = session.get().await;
            let mixin_key = anon
                .mixin_key
                .ok_or_else(|| DomainError::new(ErrorKind::Protocol, "WBI 签名不可用"))?;
            let csrf = ctx
                .csrf
                .as_ref()
                .map(|c| c.expose().clone())
                .unwrap_or_default();
            let upload_id = domain::upload_id(mid, false, now, seed);
            let req = api::edit_request(
                draft,
                &e.dyn_id,
                e.repost_dyn_id.as_deref(),
                &upload_id,
                &EditSign {
                    csrf: &csrf,
                    mixin_key: &mixin_key,
                    wts: now,
                },
            );
            api::send(&transport, &ctx, &req).await.map(|()| None)
        }
        Mode::Repost(job) => {
            let upload_id = domain::upload_id(mid, job.target.rid.is_some(), now, seed);
            let req = api::create_request(draft, &job.target, &upload_id);
            api::send_create(&transport, &ctx, &req)
                .await
                .map(created_id)
        }
    }
}

/// 发完的收尾；成功时交回新动态的 id。
fn sent(
    generation: u64,
    mode: &Mode,
    result: Result<Option<String>, DomainError>,
) -> Option<String> {
    let current = with_state(|s| {
        if s.generation != generation {
            return false;
        }
        s.job = None;
        true
    })
    .unwrap_or(false);
    if !current {
        return None;
    }
    with_ui(|ui| ui.set_busy_text("".into()));
    let id = match result {
        Ok(id) => id,
        Err(e) => {
            let detail = e.detail();
            toast(if detail.is_empty() {
                "发布失败"
            } else {
                detail
            });
            return None;
        }
    };
    close();
    match mode {
        Mode::Publish { edit } => {
            toast("发布成功");
            if edit.is_some() {
                // 基线隔 500ms 重取详情，让编辑后的样子摆出来。
                slint::Timer::single_shot(EDIT_RELOAD_DELAY, crate::dyn_detail::reload);
            }
        }
        Mode::Repost(job) => {
            toast("转发成功");
            if let Some((tab, id)) = &job.card {
                crate::dyn_feed::update_card(*tab, id, |c| {
                    let stat = c.stat.get_or_insert_with(DynStat::default);
                    let f = stat.forward.get_or_insert_with(DynCount::default);
                    f.count = Some(f.count.unwrap_or(0) + 1);
                });
            }
        }
    }
    id
}

fn send_reply(
    rt: &Handle,
    session: &Arc<Session>,
    oid: i64,
    kind: i64,
    message: String,
    at: &[(String, i64)],
) {
    let session = session.clone();
    let params = ReplyAddParams {
        kind,
        oid,
        message,
        at_name_to_mid: at.to_vec(),
        ..ReplyAddParams::default()
    };
    rt.spawn(async move {
        let result = async {
            let ctx = write_context(&session)?;
            let transport = ReqwestTransport::new(TransportConfig::default());
            reply_write::send_add(&transport, &ctx, &params).await
        }
        .await;
        if let Err(e) = result {
            let text = format!("评论失败: {}", e.detail());
            let _ = slint::invoke_from_event_loop(move || toast(&text));
        }
    });
}

// ─────────────────────────── 调试 ───────────────────────────

/// `KK_NAV` 的 `dyn-publish…` / `dyn-repost…`（`rest` 是去掉 `dyn` 之后的部分）。
/// 认了返回 true。
pub fn debug_run(rest: &str, current: i32) -> bool {
    if let Some(p) = rest.strip_prefix("-publish") {
        debug_publish(p);
    } else if let Some(r) = rest.strip_prefix("-repost") {
        debug_repost(r, current);
    } else {
        return false;
    }
    true
}

fn debug_publish(p: &str) {
    if crate::dyn_pub_extra::debug_run(p) {
        // @ / 话题 / 投票 / 预约（#498），见 `dyn_pub_extra::debug_run`。
    } else if p.is_empty() {
        open_create();
    } else if p == "-edit" {
        if let Some(card) = crate::dyn_feed::detail_card() {
            open_edit(&card);
        }
    } else if let Some(t) = p.strip_prefix("-text=") {
        with_ui(|ui| set_body(&ui, t.to_owned()));
        refresh_can_publish();
    } else if let Some(path) = p.strip_prefix("-pic=") {
        add_pics(vec![PathBuf::from(path)]);
    } else if p == "-emote" {
        emote_toggle();
    } else if let Some((pack, i)) = p
        .strip_prefix("-emote-pick=")
        .and_then(|v| v.split_once('-'))
        .and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))
    {
        emote_pick(pack, i);
    } else if let Some(k) = p.strip_prefix("-menu=").and_then(|v| v.parse().ok()) {
        with_ui(|ui| ui.set_menu(k));
    } else if let Some(v) = p.strip_prefix("-timer=") {
        // yyyy-mm-dd-HH-MM（KK_NAV 按逗号与冒号拆，只好都用 `-`）。
        let n: Vec<i32> = v.split('-').filter_map(|x| x.parse().ok()).collect();
        if let [y, mo, d, h, mi] = n[..]
            && let (Ok(mo), Ok(d)) = (u32::try_from(mo), u32::try_from(d))
            && let Some(date) = NaiveDate::from_ymd_opt(y, mo, d)
        {
            set_timer(date, h, mi);
        }
    } else if p == "-go" {
        publish();
    } else if p == "-close" {
        close();
    }
}

fn debug_repost(r: &str, current: i32) {
    if let Some(n) = r.strip_prefix('=').and_then(|v| v.parse().ok()) {
        if let Some((tab, _, card)) = crate::dyn_feed::card_for_menu(current, n) {
            open_repost(&card, tab);
        }
    } else if let Some(aid) = r.strip_prefix("-video=").and_then(|v| v.parse().ok()) {
        open_repost_video(aid, None, &format!("av{aid}"), None);
    } else if r == "-reply" {
        with_ui(|ui| ui.set_repost_reply(true));
    } else if r == "-go" {
        publish();
    }
}
