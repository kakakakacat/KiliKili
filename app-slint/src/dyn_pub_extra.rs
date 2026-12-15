//! 发布页的辅助页：@ 提及、选择话题、发起投票、直播预约（#498，EPIC #353
//! 模块 7）。
//!
//! 对照基线 `dynamics_mention/*`、`dynamics_select_topic/*`、
//! `dynamics_create_vote/*`、`dynamics_create_reserve/*`。
//!
//! - 请求：`bili_api::dyn_list::fetch_mention`（#488）、
//!   `bili_api::dynamic::{fetch_topic_pub_search, fetch_vote_info,
//!   send_save_vote, fetch_reserve_info, send_create_reserve,
//!   send_update_reserve}`、`bili_api::upload::send_upload_bfs`（图片投票的图）；
//! - 规则：`bili_domain::dyn_pub_extra`（能不能点「发起投票 / 添加预约」、
//!   选项上限、单 / 多选回退、时间至少 5 分钟之后、@ 与投票插进正文的样子）。
//!
//! 选好了交回 `dyn_publish`（`insert_mentions` / `set_topic` / `put_vote` /
//! `set_reserve`）。
//!
//! 调试（`KK_NAV`，前缀 `dyn-publish`）：`-at`（打开 @）、`-at-q=词`、
//! `-at-pick=n`、`-at-check=n`、`-at-done`；`-topic`、`-topic-q=词`、
//! `-topic-pick=n`；`-vote`、`-vote-edit=<投票 id>`、`-vote-title=字`、
//! `-vote-opt=i-字`、`-vote-add`、`-vote-del=i`、`-vote-image`、`-vote-choice=n`、
//! `-vote-go`、`-vote-put=<id>-<标题>`（不发请求、直接放进正文，出图用）；
//! `-reserve`、`-reserve-title=字`、`-reserve-type=1`、`-reserve-go`、
//! `-reserve-put=<id>-<标题>`（同上）；`-extra-close`。

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use bili_api::http::{RequestContext, TransportConfig};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::{display_format, image_url};
use bili_domain::dyn_list::MentionGroup;
use bili_domain::dyn_pub_extra::{self as rules, VoteDraft, VoteOptionDraft};
use bili_domain::dynamic::{ReserveInfo, TopicItem, VoteInfo};
use bili_domain::error::{DomainError, ErrorKind};
use chrono::{Datelike, Local, NaiveDate, NaiveDateTime, TimeZone, Timelike};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;
use tokio::task::AbortHandle;
use virtual_list::{Config, Sizing};

use crate::covers::Covers;
use crate::session::Session;
use crate::slots::SlotList;
use crate::{AppWindow, DynMentionRow, DynPubExtra, DynTopicRow, DynVoteOptRow};

/// 话题面板一行的高度（同界面 `TopicItem`）与可见区上下多摆的长度（#938）。
const TOPIC_ROW: f32 = 58.0;
const OVERSCAN: f32 = 300.0;
/// 搜索框停手多久再搜（基线 `DebounceStreamState.duration`）。
const DEBOUNCE: Duration = Duration::from_millis(300);
/// 头像 / 选项图的缩略图质量。
const QUALITY: u32 = image_url::DEFAULT_QUALITY;
/// 投票图上传的 `category` / `biz`（基线 `beginBfs(category: 'daily', biz: 'vote')`）。
const UPLOAD_CATEGORY: &str = "daily";
const UPLOAD_BIZ: &str = "vote";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sheet {
    None,
    Mention,
    Topic,
}

/// 日期 / 时间框是给谁选的。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Picker {
    VoteEnd,
    ReserveStart,
}

struct VoteEdit {
    vote_id: Option<i64>,
    draft: VoteDraft,
    /// 与 `draft.options` 一一对应：上传回来时按它认回那一项（期间可能删过）。
    keys: Vec<u64>,
    uploading: HashSet<u64>,
    end: NaiveDateTime,
    /// 打开页面的时刻（基线 `duration = endtime - now`，`now` 是进页面时）。
    opened_at: i64,
}

struct ReserveEdit {
    sid: Option<i64>,
    sub_type: i32,
    start: NaiveDateTime,
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    sheet: Sheet,
    /// 刚敲的那个 `@` 的位置（@ 面板是被它弹出来的）。
    typed: Option<usize>,
    debounce: slint::Timer,
    mention_groups: Vec<MentionGroup>,
    /// 每一行对应的 (组, 人)；组名行是 `None`。
    mention_index: Vec<Option<(usize, usize)>>,
    /// 勾上的人（uid, 昵称），按勾的先后（基线 `Set` 的插入顺序）。
    checked: Vec<(String, String)>,
    mention_rows: Rc<VecModel<DynMentionRow>>,
    topics: Vec<TopicItem>,
    /// 话题搜索会一页页往下翻，只摆可见区附近的几行（#938）。
    topic_rows: Rc<SlotList<DynTopicRow>>,
    topic_page: i64,
    topic_end: bool,
    topic_loading: bool,
    sheet_job: Option<AbortHandle>,
    vote: Option<VoteEdit>,
    vote_rows: Rc<VecModel<DynVoteOptRow>>,
    next_key: u64,
    reserve: Option<ReserveEdit>,
    picker: Picker,
    pending_date: Option<NaiveDate>,
    page_job: Option<AbortHandle>,
    images_loading: HashSet<String>,
    /// 每开一次面板 / 页面 +1，丢掉旧任务的回包。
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

fn with_ui(f: impl FnOnce(DynPubExtra<'_>)) {
    if let Some(app) = window() {
        f(app.global::<DynPubExtra>());
    }
}

fn toast(text: &str) {
    if let Some(app) = window() {
        crate::toast::show(&app, text, false);
    }
}

fn is_current(generation: u64) -> bool {
    with_state(|s| s.generation == generation).unwrap_or(false)
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let mention_rows = Rc::new(VecModel::<DynMentionRow>::default());
    let weak = app.as_weak();
    let topic_rows: Rc<SlotList<DynTopicRow>> = Rc::new(SlotList::new(
        Config {
            sizing: Sizing::Fixed(TOPIC_ROW),
            ..Config::measured(TOPIC_ROW, OVERSCAN)
        },
        1,
        |_| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<DynPubExtra>().set_topic_extent(extent);
            }
        },
    ));
    let vote_rows = Rc::new(VecModel::<DynVoteOptRow>::default());
    let ui = app.global::<DynPubExtra>();
    ui.set_mention_rows(ModelRc::from(mention_rows.clone()));
    ui.set_topic_rows(topic_rows.source());
    ui.set_topic_slots(topic_rows.rows(0));
    ui.set_topic_spots(topic_rows.spots(0));
    // 不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    {
        let list = topic_rows.clone();
        ui.on_topic_arrange(move |view, fresh| list.arrange(&view, fresh));
    }
    ui.set_vote_options(ModelRc::from(vote_rows.clone()));
    ui.on_keyword_edited(|_| schedule_search());
    ui.on_reload(search_now);
    ui.on_sheet_close(close_sheet);
    ui.on_mention_pick(mention_pick);
    ui.on_mention_check(mention_check);
    ui.on_mention_done(mention_done);
    ui.on_topic_pick(topic_pick);
    ui.on_topic_more(topic_more);
    ui.on_vote_set_image(vote_set_image);
    ui.on_vote_title_edited(|t| vote_title_edited(t.as_str()));
    ui.on_vote_desc_edited(|t| vote_desc_edited(t.as_str()));
    ui.on_vote_option_edited(|i, t| vote_option_edited(i, t.as_str()));
    ui.on_vote_option_pick(vote_option_pick);
    ui.on_vote_option_remove(vote_option_remove);
    ui.on_vote_add_option(vote_add_option);
    ui.on_vote_choice_picked(vote_choice_picked);
    ui.on_vote_create(vote_create);
    ui.on_vote_close(close_vote);
    ui.on_reserve_sub_type_picked(|k| {
        with_state(|s| {
            if let Some(r) = s.reserve.as_mut() {
                r.sub_type = k;
            }
        });
        with_ui(|ui| ui.set_reserve_sub_type(k));
    });
    ui.on_reserve_title_edited(|t| reserve_title_edited(t.as_str()));
    ui.on_reserve_create(reserve_create);
    ui.on_reserve_close(close_reserve);
    ui.on_time_clicked(time_clicked);
    ui.on_date_picked(date_picked);
    ui.on_time_picked(time_picked);
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        sheet: Sheet::None,
        typed: None,
        debounce: slint::Timer::default(),
        mention_groups: Vec::new(),
        mention_index: Vec::new(),
        checked: Vec::new(),
        mention_rows,
        topics: Vec::new(),
        topic_rows,
        topic_page: 1,
        topic_end: false,
        topic_loading: false,
        sheet_job: None,
        vote: None,
        vote_rows,
        next_key: 0,
        reserve: None,
        picker: Picker::VoteEnd,
        pending_date: None,
        page_job: None,
        images_loading: HashSet::new(),
        generation: 0,
    }));
}

/// 返回键 / Esc：先关面板，再关投票 / 预约页。关了什么返回 true。
pub fn close_top() -> bool {
    let Some((sheet, vote, reserve)) = with_state(|s| {
        (
            s.sheet != Sheet::None,
            s.vote.is_some(),
            s.reserve.is_some(),
        )
    }) else {
        return false;
    };
    if sheet {
        close_sheet();
    } else if vote {
        close_vote();
    } else if reserve {
        close_reserve();
    } else {
        return false;
    }
    true
}

fn abort(job: &mut Option<AbortHandle>) {
    if let Some(j) = job.take() {
        j.abort();
    }
}

/// 主账号的写操作上下文；未登录给「账号未登录」。
fn write_context(session: &Session) -> Result<RequestContext, DomainError> {
    session
        .main_account()
        .as_ref()
        .and_then(bili_api::account_request::web_context)
        .ok_or_else(|| DomainError::new(ErrorKind::Auth, "账号未登录"))
}

fn error_text(e: &DomainError, fallback: &str) -> String {
    let d = e.detail();
    if d.is_empty() {
        fallback.to_owned()
    } else {
        d.to_owned()
    }
}

// ─────────────────────────── 底部面板（@ / 话题）───────────────────────────

/// 打开 @ 面板。`typed`：被正文里刚敲的 `@` 弹出来时那个 `@` 的位置。
pub fn open_mention(typed: Option<usize>) {
    open_sheet(Sheet::Mention, typed);
}

/// 打开选话题面板。
pub fn open_topic() {
    open_sheet(Sheet::Topic, None);
}

fn open_sheet(sheet: Sheet, typed: Option<usize>) {
    with_state(|s| {
        s.sheet = sheet;
        s.typed = typed;
        s.checked.clear();
    });
    with_ui(|ui| {
        ui.set_keyword("".into());
        ui.set_mention_any_checked(false);
        ui.set_sheet(match sheet {
            Sheet::Mention => 1,
            Sheet::Topic => 2,
            Sheet::None => 0,
        });
    });
    search_now();
}

fn close_sheet() {
    with_state(|s| {
        s.sheet = Sheet::None;
        s.generation += 1;
        s.debounce.stop();
        abort(&mut s.sheet_job);
        s.topic_loading = false;
    });
    with_ui(|ui| ui.set_sheet(0));
}

/// 敲字后等 300ms 再搜（基线防抖）。
fn schedule_search() {
    with_state(|s| {
        s.debounce
            .start(slint::TimerMode::SingleShot, DEBOUNCE, search_now);
    });
}

/// 按当前关键字从第一页搜。
fn search_now() {
    let Some(keyword) = window().map(|app| app.global::<DynPubExtra>().get_keyword().to_string())
    else {
        return;
    };
    let Some((sheet, generation)) = with_state(|s| {
        s.debounce.stop();
        s.generation += 1;
        abort(&mut s.sheet_job);
        // 换了词：勾选清掉（基线 `onRefresh` 清 `mentionList`）。
        s.checked.clear();
        s.topic_page = 1;
        s.topic_end = false;
        s.topic_loading = true;
        (s.sheet, s.generation)
    }) else {
        return;
    };
    with_ui(|ui| {
        ui.set_phase(0);
        ui.set_topic_has_more(false);
        ui.set_mention_any_checked(false);
        ui.set_scroll_token(ui.get_scroll_token().wrapping_add(1));
    });
    match sheet {
        Sheet::Mention => fetch_mention(generation, keyword),
        Sheet::Topic => fetch_topics(generation, keyword, 1),
        Sheet::None => {}
    }
}

fn fetch_mention(generation: u64, keyword: String) {
    with_state(|s| {
        let session = s.session.clone();
        let job = s.rt.spawn(async move {
            let anon = session.get().await;
            let ctx = session.context(&anon, bili_api::dyn_list::path::MENTION);
            let transport = ReqwestTransport::new(TransportConfig::default());
            let r = bili_api::dyn_list::fetch_mention(&transport, &ctx, &keyword).await;
            let _ = slint::invoke_from_event_loop(move || mention_loaded(generation, r));
        });
        s.sheet_job = Some(job.abort_handle());
    });
}

fn mention_loaded(generation: u64, result: Result<Vec<MentionGroup>, DomainError>) {
    if !is_current(generation) {
        return;
    }
    let groups = match result {
        Ok(g) if !g.is_empty() => g,
        Ok(_) => {
            with_ui(|ui| {
                ui.set_error_text("".into());
                ui.set_phase(2);
            });
            return;
        }
        Err(e) => {
            let text = error_text(&e, "加载失败");
            with_ui(|ui| {
                ui.set_error_text(text.into());
                ui.set_phase(2);
            });
            return;
        }
    };
    with_state(|s| {
        let mut rows = Vec::new();
        let mut index = Vec::new();
        for (g, group) in groups.iter().enumerate() {
            // 空组不画（基线同），组名也不画。
            if group.users.is_empty() {
                continue;
            }
            rows.push(DynMentionRow {
                header: true,
                name: group.name.as_str().into(),
                ..DynMentionRow::default()
            });
            index.push(None);
            for (u, user) in group.users.iter().enumerate() {
                let face_url = image_url::thumbnail(&user.face, QUALITY);
                rows.push(DynMentionRow {
                    header: false,
                    name: user.name.as_str().into(),
                    fans: user
                        .fans
                        .map(|f| format!("{}粉丝", display_format::count(f)))
                        .unwrap_or_default()
                        .into(),
                    face: s
                        .covers
                        .cached(&face_url)
                        .map(Image::from_rgba8)
                        .unwrap_or_default(),
                    face_url: face_url.into(),
                    checked: false,
                });
                index.push(Some((g, u)));
            }
        }
        s.mention_groups = groups;
        s.mention_index = index;
        s.mention_rows.set_vec(rows);
        load_images(s);
    });
    with_ui(|ui| ui.set_phase(1));
}

fn mention_user(row: i32) -> Option<(String, String)> {
    with_state(|s| {
        let (g, u) = (*s.mention_index.get(usize::try_from(row).ok()?)?)?;
        let user = s.mention_groups.get(g)?.users.get(u)?;
        Some((user.uid.clone(), user.name.clone()))
    })
    .flatten()
}

/// 点了一个人：只插这一个（基线 `Get.back(result: item)`）。
fn mention_pick(row: i32) {
    let Some((uid, name)) = mention_user(row) else {
        return;
    };
    let typed = with_state(|s| s.typed).flatten();
    close_sheet();
    crate::dyn_publish::insert_mentions(&[(name, uid)], typed);
}

fn mention_check(row: i32, on: bool) {
    let Some((uid, name)) = mention_user(row) else {
        return;
    };
    let any = with_state(|s| {
        s.checked.retain(|(u, _)| *u != uid);
        if on {
            s.checked.push((uid, name));
        }
        if let Ok(r) = usize::try_from(row)
            && let Some(mut d) = s.mention_rows.row_data(r)
        {
            d.checked = on;
            s.mention_rows.set_row_data(r, d);
        }
        !s.checked.is_empty()
    })
    .unwrap_or(false);
    with_ui(|ui| ui.set_mention_any_checked(any));
}

/// 多选后点「✓」：按勾的先后插进正文。
fn mention_done() {
    let Some((people, typed)) = with_state(|s| {
        let people: Vec<(String, String)> = s
            .checked
            .iter()
            .map(|(uid, name)| (name.clone(), uid.clone()))
            .collect();
        (people, s.typed)
    }) else {
        return;
    };
    if people.is_empty() {
        return;
    }
    close_sheet();
    crate::dyn_publish::insert_mentions(&people, typed);
}

fn fetch_topics(generation: u64, keyword: String, page: i64) {
    with_state(|s| {
        let session = s.session.clone();
        let job = s.rt.spawn(async move {
            let r = topic_request(&session, &keyword, page).await;
            let _ = slint::invoke_from_event_loop(move || topics_loaded(generation, page, r));
        });
        s.sheet_job = Some(job.abort_handle());
    });
}

/// 话题搜索走 app 网关、app 签名、不带 Cookie（基线 `RustDynamic.topicPubSearch`）。
async fn topic_request(
    session: &Session,
    keyword: &str,
    page: i64,
) -> Result<bili_domain::dynamic::TopicPubSearch, DomainError> {
    let api = bili_api::dynamic::topic_path::TOPIC_PUB_SEARCH;
    let anon = session.get().await;
    let account = session.account_for(api);
    let mut ctx = session.context(&anon, api);
    bili_api::video_rcmd::APP_BASE_URL.clone_into(&mut ctx.base_url);
    ctx.cookie = None;
    let access_key = bili_api::account_request::access_key(account.as_ref());
    let transport = ReqwestTransport::new(TransportConfig::default());
    bili_api::dynamic::fetch_topic_pub_search(
        &transport,
        &ctx,
        keyword,
        "",
        page,
        access_key.as_deref(),
        bili_api::defaults::APP_KEY,
        bili_api::defaults::APP_SEC,
        chrono::Utc::now().timestamp(),
    )
    .await
}

fn topic_row(t: &TopicItem) -> DynTopicRow {
    DynTopicRow {
        name: t.name.as_str().into(),
        stat: format!(
            "{}浏览 · {}讨论",
            display_format::count(t.view),
            display_format::count(t.discuss)
        )
        .into(),
    }
}

fn topics_loaded(
    generation: u64,
    page: i64,
    result: Result<bili_domain::dynamic::TopicPubSearch, DomainError>,
) {
    if !is_current(generation) {
        return;
    }
    with_state(|s| {
        s.topic_loading = false;
        s.sheet_job = None;
    });
    match result {
        Ok(found) => {
            let empty = found.items.is_empty();
            // 基线：`has_more == false` 或这一页是空的就到底了。
            let has_more = found.has_more != Some(false) && !empty;
            with_state(|s| {
                s.topic_end = !has_more;
                s.topic_page = page;
                if page <= 1 {
                    s.topics.clear();
                    s.topic_rows.clear();
                }
                s.topic_rows.extend(found.items.iter().map(topic_row));
                s.topics.extend(found.items);
            });
            with_ui(|ui| {
                ui.set_topic_has_more(has_more);
                if page <= 1 {
                    ui.set_error_text("".into());
                    ui.set_phase(if empty { 2 } else { 1 });
                }
            });
        }
        Err(e) => {
            if page <= 1 {
                let text = error_text(&e, "加载失败");
                with_ui(|ui| {
                    ui.set_error_text(text.into());
                    ui.set_phase(2);
                });
            } else {
                with_ui(|ui| ui.set_topic_has_more(false));
                toast(&error_text(&e, "加载失败"));
            }
        }
    }
}

/// 滚到最后一条：取下一页。
fn topic_more() {
    let Some(keyword) = window().map(|app| app.global::<DynPubExtra>().get_keyword().to_string())
    else {
        return;
    };
    let next = with_state(|s| {
        if s.sheet != Sheet::Topic || s.topic_end || s.topic_loading || s.topics.is_empty() {
            return None;
        }
        s.topic_loading = true;
        Some((s.generation, s.topic_page + 1))
    })
    .flatten();
    if let Some((generation, page)) = next {
        fetch_topics(generation, keyword, page);
    }
}

fn topic_pick(row: i32) {
    let picked = with_state(|s| {
        let t = s.topics.get(usize::try_from(row).ok()?)?;
        Some((t.id, t.name.clone()))
    })
    .flatten();
    let Some((id, name)) = picked else { return };
    close_sheet();
    crate::dyn_publish::set_topic(id, name);
}

// ─────────────────────────── 图片 ───────────────────────────

fn load_images(s: &mut State) {
    let mut urls: Vec<String> = s
        .mention_rows
        .iter()
        .map(|r| r.face_url.to_string())
        .collect();
    if let Some(v) = &s.vote {
        urls.extend(
            v.draft
                .options
                .iter()
                .filter(|o| !o.img_url.is_empty())
                .map(|o| image_url::thumbnail(&o.img_url, QUALITY)),
        );
    }
    urls.retain(|u| !u.is_empty());
    for url in urls {
        if s.covers.cached(&url).is_some() || !s.images_loading.insert(url.clone()) {
            continue;
        }
        let covers = s.covers.clone();
        s.rt.spawn(async move {
            let px = covers.load(&url).await;
            let _ = slint::invoke_from_event_loop(move || {
                with_state(|s| {
                    s.images_loading.remove(&url);
                    if let Some(px) = px {
                        paint(s, &url, &Image::from_rgba8(px));
                    }
                });
            });
        });
    }
}

fn paint(s: &State, url: &str, image: &Image) {
    for k in 0..s.mention_rows.row_count() {
        if let Some(mut r) = s.mention_rows.row_data(k)
            && r.face_url.as_str() == url
        {
            r.face = image.clone();
            s.mention_rows.set_row_data(k, r);
        }
    }
    if let Some(v) = &s.vote {
        for (k, o) in v.draft.options.iter().enumerate() {
            if !o.img_url.is_empty()
                && image_url::thumbnail(&o.img_url, QUALITY) == url
                && let Some(mut r) = s.vote_rows.row_data(k)
            {
                r.image = image.clone();
                s.vote_rows.set_row_data(k, r);
            }
        }
    }
}

// ─────────────────────────── 投票 ───────────────────────────

fn fmt_time(t: NaiveDateTime) -> SharedString {
    t.format("%Y-%m-%d %H:%M").to_string().into()
}

fn now_minute() -> NaiveDateTime {
    let now = Local::now().naive_local();
    now.with_second(0)
        .and_then(|t| t.with_nanosecond(0))
        .unwrap_or(now)
}

fn local_secs(t: NaiveDateTime) -> i64 {
    Local
        .from_local_datetime(&t)
        .earliest()
        .map_or_else(|| t.and_utc().timestamp(), |t| t.timestamp())
}

/// 发起 / 编辑投票（`vote_id` 有值时先读回原投票）。
pub fn open_vote(vote_id: Option<i64>) {
    let end = now_minute() + chrono::Duration::days(rules::VOTE_DEFAULT_DAYS);
    let Some(generation) = with_state(|s| {
        abort(&mut s.page_job);
        s.generation += 1;
        let mut keys = Vec::new();
        for _ in 0..rules::VOTE_OPTIONS_MIN {
            keys.push(s.next_key);
            s.next_key += 1;
        }
        s.vote = Some(VoteEdit {
            vote_id,
            draft: VoteDraft {
                options: vec![VoteOptionDraft::default(); rules::VOTE_OPTIONS_MIN],
                choice_cnt: 1,
                ..VoteDraft::default()
            },
            keys,
            uploading: HashSet::new(),
            end,
            opened_at: Local::now().timestamp(),
        });
        s.generation
    }) else {
        return;
    };
    with_ui(|ui| {
        ui.set_vote_title("".into());
        ui.set_vote_desc("".into());
        ui.set_busy_text("".into());
        ui.set_vote_editing(vote_id.is_some());
        ui.set_vote_loading(vote_id.is_some());
        ui.set_vote_shown(true);
    });
    publish_vote(true);
    if let Some(id) = vote_id {
        with_state(|s| {
            let session = s.session.clone();
            let job = s.rt.spawn(async move {
                let r = async {
                    let ctx = write_context(&session)?;
                    let transport = ReqwestTransport::new(TransportConfig::default());
                    bili_api::dynamic::fetch_vote_info(&transport, &ctx, id).await
                }
                .await;
                let _ = slint::invoke_from_event_loop(move || vote_loaded(generation, r));
            });
            s.page_job = Some(job.abort_handle());
        });
    }
}

fn vote_loaded(generation: u64, result: Result<VoteInfo, DomainError>) {
    if !is_current(generation) {
        return;
    }
    with_ui(|ui| ui.set_vote_loading(false));
    let info = match result {
        Ok(info) => info,
        Err(e) => {
            // 基线弹框后返回。
            toast(&error_text(&e, "投票信息读取失败"));
            close_vote();
            return;
        }
    };
    let title = info.title.clone().unwrap_or_default();
    let desc = info.desc.clone().unwrap_or_default();
    with_state(|s| {
        let options = rules::vote_option_drafts(&info);
        let mut keys = Vec::new();
        for _ in &options {
            keys.push(s.next_key);
            s.next_key += 1;
        }
        if let Some(v) = s.vote.as_mut() {
            v.draft = VoteDraft {
                title: title.clone(),
                desc: desc.clone(),
                image_vote: rules::vote_is_image(&info),
                options,
                choice_cnt: info.choice_cnt.unwrap_or(1),
            };
            v.keys = keys;
            if let Some(end) = info
                .end_time
                .and_then(|t| Local.timestamp_opt(t, 0).single())
            {
                v.end = end.naive_local();
            }
        }
    });
    with_ui(|ui| {
        ui.set_vote_title(title.into());
        ui.set_vote_desc(desc.into());
    });
    publish_vote(true);
    with_state(load_images);
}

/// 把投票页的状态摆到界面上（`rows`：连选项一起重摆）。
fn publish_vote(rows: bool) {
    let Some(Some((draft, end, list))) = with_state(|s| {
        let v = s.vote.as_ref()?;
        let list: Vec<DynVoteOptRow> = v
            .draft
            .options
            .iter()
            .zip(&v.keys)
            .map(|(o, k)| vote_row(&s.covers, o, v.uploading.contains(k)))
            .collect();
        Some((v.draft.clone(), v.end, list))
    }) else {
        return;
    };
    if rows {
        with_state(|s| s.vote_rows.set_vec(list));
    }
    let len = draft.options.len();
    with_ui(|ui| {
        ui.set_vote_image(draft.image_vote);
        ui.set_vote_can_add(rules::vote_can_add(len));
        ui.set_vote_can_remove(rules::vote_can_remove(len));
        ui.set_vote_choice(draft.choice_cnt);
        ui.set_vote_choice_label(rules::vote_choice_label(draft.choice_cnt).into());
        let n = i32::try_from(len).unwrap_or(i32::MAX);
        let items: Vec<SharedString> = (1..=n)
            .map(|k| rules::vote_choice_label(k).into())
            .collect();
        ui.set_vote_choice_items(ModelRc::new(VecModel::from(items)));
        ui.set_vote_choice_enabled(ModelRc::new(VecModel::from(vec![true; len])));
        ui.set_vote_end_label(fmt_time(end));
        ui.set_vote_can_create(rules::vote_can_create(
            &draft.title,
            draft.image_vote,
            &draft.options,
        ));
    });
}

fn vote_row(covers: &Covers, o: &VoteOptionDraft, uploading: bool) -> DynVoteOptRow {
    let image = if o.img_url.is_empty() {
        None
    } else {
        covers
            .cached(&image_url::thumbnail(&o.img_url, QUALITY))
            .map(Image::from_rgba8)
    };
    DynVoteOptRow {
        desc: o.desc.as_str().into(),
        has_image: !o.img_url.is_empty(),
        image: image.unwrap_or_default(),
        uploading,
    }
}

fn with_vote<R>(f: impl FnOnce(&mut VoteEdit) -> R) -> Option<R> {
    with_state(|s| s.vote.as_mut().map(f)).flatten()
}

fn vote_set_image(on: bool) {
    with_vote(|v| v.draft.image_vote = on);
    publish_vote(false);
}

fn vote_title_edited(t: &str) {
    let clamped = rules::clamp_chars(t, rules::VOTE_TITLE_MAX);
    with_vote(|v| v.draft.title.clone_from(&clamped));
    if clamped != t {
        with_ui(|ui| ui.set_vote_title(clamped.into()));
    }
    publish_vote(false);
}

fn vote_desc_edited(t: &str) {
    let clamped = rules::clamp_chars(t, rules::VOTE_DESC_MAX);
    with_vote(|v| v.draft.desc.clone_from(&clamped));
    if clamped != t {
        with_ui(|ui| ui.set_vote_desc(clamped.into()));
    }
}

fn vote_option_edited(i: i32, t: &str) {
    let Ok(i) = usize::try_from(i) else { return };
    let clamped = rules::clamp_chars(t, rules::VOTE_OPTION_MAX_CHARS);
    with_vote(|v| {
        if let Some(o) = v.draft.options.get_mut(i) {
            o.desc.clone_from(&clamped);
        }
    });
    if clamped != t {
        // 输入框没有限长：把这一行重建一次，让它显示截断后的字。
        with_state(|s| {
            if let Some(mut r) = s.vote_rows.row_data(i) {
                r.desc = clamped.as_str().into();
                s.vote_rows.remove(i);
                s.vote_rows.insert(i, r);
            }
        });
    }
    publish_vote(false);
}

fn vote_add_option() {
    let added = with_state(|s| {
        let key = s.next_key;
        let v = s.vote.as_mut()?;
        if !rules::vote_can_add(v.draft.options.len()) {
            return None;
        }
        v.draft.options.push(VoteOptionDraft::default());
        v.keys.push(key);
        s.next_key += 1;
        Some(())
    })
    .flatten();
    if added.is_some() {
        publish_vote(true);
    }
}

fn vote_option_remove(i: i32) {
    let Ok(i) = usize::try_from(i) else { return };
    with_vote(|v| {
        if i < v.draft.options.len() && rules::vote_can_remove(v.draft.options.len()) {
            v.draft.options.remove(i);
            let key = v.keys.remove(i);
            v.uploading.remove(&key);
            v.draft.choice_cnt =
                rules::vote_choice_after_remove(v.draft.choice_cnt, v.draft.options.len());
        }
    });
    publish_vote(true);
}

fn vote_choice_picked(n: i32) {
    with_vote(|v| v.draft.choice_cnt = n);
    publish_vote(false);
}

/// 点选项右边的图：选一张本地图并上传（基线 `_onPickImg` + `onUpload`）。
fn vote_option_pick(i: i32) {
    let Ok(i) = usize::try_from(i) else { return };
    crate::file_dialog::pick_file("选择图片", crate::file_dialog::IMAGES, move |path| {
        upload_option_image(i, path);
    });
}

fn upload_option_image(i: usize, path: PathBuf) {
    let Some((key, generation, session, rt)) = with_state(|s| {
        let v = s.vote.as_mut()?;
        let key = *v.keys.get(i)?;
        v.uploading.insert(key);
        Some((key, s.generation, s.session.clone(), s.rt.clone()))
    })
    .flatten() else {
        return;
    };
    publish_vote(true);
    rt.spawn(async move {
        let r = async {
            let ctx = write_context(&session)?;
            let transport = ReqwestTransport::new(TransportConfig::default());
            let path = path.to_string_lossy().into_owned();
            bili_api::upload::send_upload_bfs(
                &transport,
                &ctx,
                &path,
                Some(UPLOAD_CATEGORY),
                Some(UPLOAD_BIZ),
            )
            .await
        }
        .await
        .map(|img| img.url);
        let _ = slint::invoke_from_event_loop(move || option_uploaded(generation, key, r));
    });
}

fn option_uploaded(generation: u64, key: u64, result: Result<String, DomainError>) {
    if !is_current(generation) {
        return;
    }
    let ok = with_vote(|v| {
        v.uploading.remove(&key);
        let at = v.keys.iter().position(|k| *k == key)?;
        match &result {
            Ok(url) => {
                v.draft.options.get_mut(at)?.img_url.clone_from(url);
                Some(true)
            }
            Err(_) => Some(false),
        }
    })
    .flatten();
    if let Err(e) = &result
        && ok.is_some()
        && e.kind() != ErrorKind::Cancelled
    {
        toast(&format!("图片上传失败：{}", e.detail()));
    }
    publish_vote(true);
    with_state(load_images);
}

fn vote_create() {
    let Some(Some((draft, vote_id, duration, generation))) = with_state(|s| {
        let v = s.vote.as_ref()?;
        if s.page_job.is_some() {
            return None;
        }
        Some((
            v.draft.clone(),
            v.vote_id,
            local_secs(v.end) - v.opened_at,
            s.generation,
        ))
    }) else {
        return;
    };
    if !rules::vote_can_create(&draft.title, draft.image_vote, &draft.options) {
        return;
    }
    with_ui(|ui| ui.set_busy_text("正在保存投票…".into()));
    with_state(|s| {
        let session = s.session.clone();
        let job = s.rt.spawn(async move {
            let r = async {
                let ctx = write_context(&session)?;
                let mid = session.main_account().and_then(|a| a.mid()).unwrap_or(0);
                let info = rules::vote_save_info(&draft, duration, mid, vote_id);
                let transport = ReqwestTransport::new(TransportConfig::default());
                bili_api::dynamic::send_save_vote(&transport, &ctx, &info, vote_id.is_some())
                    .await
                    .map(|id| (id, draft.title))
            }
            .await;
            let _ = slint::invoke_from_event_loop(move || vote_saved(generation, r));
        });
        s.page_job = Some(job.abort_handle());
    });
}

fn vote_saved(generation: u64, result: Result<(i64, String), DomainError>) {
    if !is_current(generation) {
        return;
    }
    with_state(|s| s.page_job = None);
    with_ui(|ui| ui.set_busy_text("".into()));
    match result {
        Ok((id, title)) => {
            close_vote();
            crate::dyn_publish::put_vote(&title, id);
        }
        Err(e) => toast(&error_text(&e, "投票保存失败")),
    }
}

fn close_vote() {
    with_state(|s| {
        abort(&mut s.page_job);
        s.generation += 1;
        s.vote = None;
        s.vote_rows.set_vec(Vec::new());
    });
    with_ui(|ui| {
        ui.set_vote_shown(false);
        ui.set_vote_loading(false);
        ui.set_busy_text("".into());
    });
}

// ─────────────────────────── 直播预约 ───────────────────────────

/// 添加 / 编辑直播预约（`sid` 有值时先读回原预约）。
pub fn open_reserve(sid: Option<i64>) {
    let tomorrow = Local::now().date_naive() + chrono::Duration::days(1);
    let start = tomorrow
        .and_hms_opt(rules::RESERVE_DEFAULT_HOUR, 0, 0)
        .unwrap_or_else(now_minute);
    let Some(generation) = with_state(|s| {
        abort(&mut s.page_job);
        s.generation += 1;
        s.reserve = Some(ReserveEdit {
            sid,
            sub_type: 0,
            start,
        });
        s.generation
    }) else {
        return;
    };
    with_ui(|ui| {
        ui.set_reserve_title("".into());
        ui.set_reserve_sub_type(0);
        ui.set_reserve_time_label(fmt_time(start));
        ui.set_reserve_can_create(false);
        ui.set_busy_text("".into());
        ui.set_reserve_loading(sid.is_some());
        ui.set_reserve_shown(true);
    });
    if let Some(sid) = sid {
        with_state(|s| {
            let session = s.session.clone();
            let job = s.rt.spawn(async move {
                let r = async {
                    let ctx = write_context(&session)?;
                    let transport = ReqwestTransport::new(TransportConfig::default());
                    bili_api::dynamic::fetch_reserve_info(&transport, &ctx, sid).await
                }
                .await;
                let _ = slint::invoke_from_event_loop(move || reserve_loaded(generation, r));
            });
            s.page_job = Some(job.abort_handle());
        });
    }
}

fn reserve_loaded(generation: u64, result: Result<ReserveInfo, DomainError>) {
    if !is_current(generation) {
        return;
    }
    with_state(|s| s.page_job = None);
    with_ui(|ui| ui.set_reserve_loading(false));
    match result {
        Ok(info) => {
            let start = Local
                .timestamp_opt(info.live_plan_start_time, 0)
                .single()
                .map(|t| t.naive_local());
            with_state(|s| {
                if let (Some(r), Some(start)) = (s.reserve.as_mut(), start) {
                    r.start = start;
                }
            });
            with_ui(|ui| {
                ui.set_reserve_title(info.title.as_str().into());
                ui.set_reserve_can_create(rules::reserve_can_create(&info.title));
                if let Some(start) = start {
                    ui.set_reserve_time_label(fmt_time(start));
                }
            });
        }
        // 基线只提示，页面留着。
        Err(e) => toast(&error_text(&e, "预约信息请求失败")),
    }
}

fn reserve_title_edited(t: &str) {
    let clamped = rules::clamp_chars(t, rules::RESERVE_TITLE_MAX);
    with_ui(|ui| {
        if clamped != t {
            ui.set_reserve_title(clamped.as_str().into());
        }
        ui.set_reserve_can_create(rules::reserve_can_create(&clamped));
    });
}

fn reserve_create() {
    let Some(title) =
        window().map(|app| app.global::<DynPubExtra>().get_reserve_title().to_string())
    else {
        return;
    };
    if !rules::reserve_can_create(&title) {
        return;
    }
    let Some(Some((sid, sub_type, start, generation))) = with_state(|s| {
        let r = s.reserve.as_ref()?;
        if s.page_job.is_some() {
            return None;
        }
        Some((r.sid, r.sub_type, local_secs(r.start), s.generation))
    }) else {
        return;
    };
    with_ui(|ui| ui.set_busy_text("正在保存预约…".into()));
    with_state(|s| {
        let session = s.session.clone();
        let job = s.rt.spawn(async move {
            let r = async {
                let ctx = write_context(&session)?;
                let transport = ReqwestTransport::new(TransportConfig::default());
                match sid {
                    None => {
                        bili_api::dynamic::send_create_reserve(
                            &transport, &ctx, sub_type, &title, start,
                        )
                        .await
                    }
                    Some(sid) => {
                        bili_api::dynamic::send_update_reserve(
                            &transport, &ctx, sid, sub_type, &title, start,
                        )
                        .await
                    }
                }
                .map(|id| ReserveInfo {
                    id,
                    title,
                    live_plan_start_time: start,
                })
            }
            .await;
            let _ = slint::invoke_from_event_loop(move || reserve_saved(generation, r));
        });
        s.page_job = Some(job.abort_handle());
    });
}

fn reserve_saved(generation: u64, result: Result<ReserveInfo, DomainError>) {
    if !is_current(generation) {
        return;
    }
    with_state(|s| s.page_job = None);
    with_ui(|ui| ui.set_busy_text("".into()));
    match result {
        Ok(info) => {
            close_reserve();
            crate::dyn_publish::set_reserve(info);
        }
        Err(e) => toast(&error_text(&e, "预约保存失败")),
    }
}

fn close_reserve() {
    with_state(|s| {
        abort(&mut s.page_job);
        s.generation += 1;
        s.reserve = None;
    });
    with_ui(|ui| {
        ui.set_reserve_shown(false);
        ui.set_reserve_loading(false);
        ui.set_busy_text("".into());
    });
}

// ─────────────────────────── 日期 / 时间 ───────────────────────────

/// 点了截止 / 开播时间：先弹日期框（初值是现在选的那天）。
fn time_clicked() {
    let Some((picker, current)) = with_state(|s| {
        if let Some(v) = &s.vote {
            Some((Picker::VoteEnd, v.end))
        } else {
            s.reserve.as_ref().map(|r| (Picker::ReserveStart, r.start))
        }
    })
    .flatten() else {
        return;
    };
    with_state(|s| s.picker = picker);
    with_ui(|ui| {
        ui.set_picker_title(
            match picker {
                Picker::VoteEnd => "投票截止时间",
                Picker::ReserveStart => "直播时间",
            }
            .into(),
        );
        ui.set_date_year(current.year());
        ui.set_date_month(i32::try_from(current.month()).unwrap_or(1));
        ui.set_date_day(i32::try_from(current.day()).unwrap_or(1));
        ui.set_date_token(ui.get_date_token().wrapping_add(1));
    });
}

fn current_pick() -> Option<NaiveDateTime> {
    with_state(|s| match s.picker {
        Picker::VoteEnd => s.vote.as_ref().map(|v| v.end),
        Picker::ReserveStart => s.reserve.as_ref().map(|r| r.start),
    })
    .flatten()
}

fn date_picked(y: i32, m: i32, d: i32) {
    let (Ok(m), Ok(d)) = (u32::try_from(m), u32::try_from(d)) else {
        return;
    };
    let Some(date) = NaiveDate::from_ymd_opt(y, m, d) else {
        return;
    };
    let days = (date - Local::now().date_naive()).num_days();
    if !rules::pick_date_ok(days) {
        toast(&format!("只能选今天起{}天内的日期", rules::PICK_MAX_DAYS));
        return;
    }
    with_state(|s| s.pending_date = Some(date));
    let current = current_pick().unwrap_or_else(now_minute);
    with_ui(|ui| {
        ui.set_time_hour(i32::try_from(current.hour()).unwrap_or(0));
        ui.set_time_minute(i32::try_from(current.minute()).unwrap_or(0));
        ui.set_time_token(ui.get_time_token().wrapping_add(1));
    });
}

fn time_picked(h: i32, m: i32) {
    let Some(date) = with_state(|s| s.pending_date.take()).flatten() else {
        return;
    };
    let (Ok(h), Ok(m)) = (u32::try_from(h), u32::try_from(m)) else {
        return;
    };
    let Some(at) = date.and_hms_opt(h, m, 0) else {
        return;
    };
    set_pick(at);
}

fn set_pick(at: NaiveDateTime) {
    if !rules::pick_time_ok(local_secs(at), Local::now().timestamp()) {
        toast("至少选择5分钟之后");
        return;
    }
    let picker = with_state(|s| {
        match s.picker {
            Picker::VoteEnd => {
                if let Some(v) = s.vote.as_mut() {
                    v.end = at;
                }
            }
            Picker::ReserveStart => {
                if let Some(r) = s.reserve.as_mut() {
                    r.start = at;
                }
            }
        }
        s.picker
    });
    match picker {
        Some(Picker::VoteEnd) => publish_vote(false),
        Some(Picker::ReserveStart) => with_ui(|ui| ui.set_reserve_time_label(fmt_time(at))),
        None => {}
    }
}

// ─────────────────────────── 调试 ───────────────────────────

/// `KK_NAV` 的 `dyn-publish-at…` / `-topic…` / `-vote…` / `-reserve…`（`p` 是去掉
/// `dyn-publish` 之后的部分）。认了返回 true。
pub fn debug_run(p: &str) -> bool {
    if let Some(a) = p.strip_prefix("-at") {
        debug_at(a);
    } else if let Some(t) = p.strip_prefix("-topic") {
        if t.is_empty() {
            open_topic();
        } else if let Some(q) = t.strip_prefix("-q=") {
            with_ui(|ui| ui.set_keyword(q.into()));
            search_now();
        } else if let Some(n) = t.strip_prefix("-pick=").and_then(|v| v.parse().ok()) {
            topic_pick(n);
        }
    } else if let Some(v) = p.strip_prefix("-vote") {
        debug_vote(v);
    } else if let Some(r) = p.strip_prefix("-reserve") {
        debug_reserve(r);
    } else if p == "-extra-close" {
        close_top();
    } else {
        return false;
    }
    true
}

fn debug_at(a: &str) {
    if a.is_empty() {
        open_mention(None);
    } else if let Some(q) = a.strip_prefix("-q=") {
        with_ui(|ui| ui.set_keyword(q.into()));
        search_now();
    } else if let Some(n) = a.strip_prefix("-pick=").and_then(|v| v.parse().ok()) {
        mention_pick(n);
    } else if let Some(n) = a.strip_prefix("-check=").and_then(|v| v.parse().ok()) {
        mention_check(n, true);
    } else if a == "-done" {
        mention_done();
    }
}

fn debug_vote(v: &str) {
    if v.is_empty() {
        open_vote(None);
    } else if let Some(id) = v.strip_prefix("-edit=").and_then(|x| x.parse().ok()) {
        open_vote(Some(id));
    } else if let Some(t) = v.strip_prefix("-title=") {
        with_ui(|ui| ui.set_vote_title(t.into()));
        vote_title_edited(t);
    } else if let Some((i, t)) = v
        .strip_prefix("-opt=")
        .and_then(|x| x.split_once('-'))
        .and_then(|(i, t)| Some((i.parse().ok()?, t)))
    {
        vote_option_edited(i, t);
        publish_vote(true);
    } else if v == "-add" {
        vote_add_option();
    } else if let Some(i) = v.strip_prefix("-del=").and_then(|x| x.parse().ok()) {
        vote_option_remove(i);
    } else if v == "-image" {
        vote_set_image(true);
    } else if let Some(n) = v.strip_prefix("-choice=").and_then(|x| x.parse().ok()) {
        vote_choice_picked(n);
    } else if v == "-go" {
        vote_create();
    } else if let Some((id, title)) = v
        .strip_prefix("-put=")
        .and_then(|x| x.split_once('-'))
        .and_then(|(id, t)| Some((id.parse().ok()?, t)))
    {
        crate::dyn_publish::put_vote(title, id);
    }
}

fn debug_reserve(r: &str) {
    if r.is_empty() {
        open_reserve(None);
    } else if let Some(t) = r.strip_prefix("-title=") {
        with_ui(|ui| ui.set_reserve_title(t.into()));
        reserve_title_edited(t);
    } else if let Some(k) = r.strip_prefix("-type=").and_then(|x| x.parse().ok()) {
        with_state(|s| {
            if let Some(r) = s.reserve.as_mut() {
                r.sub_type = k;
            }
        });
        with_ui(|ui| ui.set_reserve_sub_type(k));
    } else if r == "-go" {
        reserve_create();
    } else if let Some((id, title)) = r
        .strip_prefix("-put=")
        .and_then(|x| x.split_once('-'))
        .and_then(|(id, t)| Some((id.parse().ok()?, t)))
    {
        let start = local_secs(now_minute() + chrono::Duration::days(1));
        crate::dyn_publish::set_reserve(ReserveInfo {
            id,
            title: title.to_owned(),
            live_plan_start_time: start,
        });
    }
}
