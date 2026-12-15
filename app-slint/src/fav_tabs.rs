//! 收藏页的其余六个标签：追番、追剧、专栏、笔记、话题、课堂（#426，EPIC #351
//! 模块 5）。
//!
//! 对应基线 `v0.1.0:lib/pages/fav/{pgc,article,note,topic,cheese}/`。接口都在
//! Rust（`bili_api::fav` 的列表与写操作、`bili_api::video_write` 的追番状态），
//! 卡片说明行与笔记删除用的 id 在 `bili_domain::mine`；这里只管什么时候取、
//! 把结果摆到界面上。
//!
//! - **列表**：每个（标签, 子标签）一份，切走再切回来保留（基线
//!   `AutomaticKeepAliveClientMixin`）；进收藏页时全部清空（基线每次进页面都是
//!   新控制器）。追番 / 追剧的子标签「想看 / 在看 / 看过」默认「在看」，笔记的
//!   「未发布笔记 / 公开笔记」默认「未发布」。
//! - **到底**：空页；课堂另看 `has_next == false`、专栏 `has_more == false`、
//!   话题已加载条数达到 `total`（`mine::reached_total`）。
//! - **写操作**：追番 / 追剧卡片的「⋮」改追番状态或取消追番，长按 / 右键多选后
//!   底栏批量改状态；改了状态的项挪到目标子标签的列表头部（那个子标签取过时）。
//!   课堂、专栏卡片的「×」与话题的长按 / 右键先确认再取消收藏；笔记长按 / 右键
//!   多选后删除。
//! - **点开**：话题进话题页（#496），专栏用 `opus_id` 进图文页（#541）；
//!   追番追剧进番剧详情播放页（#904）；课程进课堂页（#919）；笔记还没迁到 Slint，提示。
//!
//! 调试：`KK_NAV=…:fav-tab=n` 切到第 n 个标签（0 起，0 是视频），
//! `fav-sub=n` 切子标签，`fav-tab-select=n` 长按第 n 项，`fav-tab-action=n`
//! 点第 n 项的「⋮ / ×」。

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use bili_api::http::{RequestContext, TransportConfig};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::display_format;
use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::fav::{FavArticleItem, FavNote, FavPgcItem, FavPugvItem, FavTopicItem};
use bili_domain::mine;
use slint::{ComponentHandle, Image, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::Covers;
use crate::session::{Session, api};
use crate::slots::SlotList;
use crate::swap_slots::{Stage, SwapList};
use crate::{AppWindow, FavTabCard, FavTabSlotSet, FavTabs, FeedPhase, FooterPhase};

/// 追番状态「想看 1 / 在看 2 / 看过 3」的文案，按状态值减一取。
///
/// 留在宿主：这是三条文案加上基线对话框的摆放顺序（见 [`FOLLOW_MENU`]），
/// 不是判定；基线那份在 `showPgcFollowDialog` 与追番列表底栏，同为界面
/// 字面量。
const FOLLOW_NAMES: [&str; 3] = ["想看", "在看", "看过"];

/// 「⋮」菜单里的状态行，自上而下（基线 `showPgcFollowDialog`：看过、在看、想看）。
const FOLLOW_MENU: [i64; 3] = [3, 2, 1];

/// 一个标签放的是哪种内容。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// 追番（1）/ 追剧（2），子标签是追番状态。
    Pgc(i64),
    Article,
    /// 子标签 0 未发布、1 公开。
    Note,
    Topic,
    Cheese,
}

impl Kind {
    /// `Fav.tabs` 的下标 → 内容（0 是视频，不归这里）。
    fn of_tab(tab: i32) -> Option<Self> {
        Some(match tab {
            1 => Self::Pgc(1),
            2 => Self::Pgc(2),
            3 => Self::Article,
            4 => Self::Note,
            5 => Self::Topic,
            6 => Self::Cheese,
            _ => return None,
        })
    }

    /// 界面的 `FavTabs.mode`：0 追番竖封面、1 课堂横封面、2 专栏、3 笔记、4 话题。
    fn mode(self) -> i32 {
        match self {
            Self::Pgc(_) => 0,
            Self::Cheese => 1,
            Self::Article => 2,
            Self::Note => 3,
            Self::Topic => 4,
        }
    }

    fn subs(self) -> &'static [&'static str] {
        match self {
            Self::Pgc(_) => &FOLLOW_NAMES,
            Self::Note => &["未发布笔记", "公开笔记"],
            _ => &[],
        }
    }

    /// 默认子标签（基线 `initialIndex`：追番「在看」、笔记第一个）。
    fn default_sub(self) -> i32 {
        match self {
            Self::Pgc(_) => 1,
            _ => 0,
        }
    }

    fn selectable(self) -> bool {
        matches!(self, Self::Pgc(_) | Self::Note)
    }
}

#[derive(Debug, Clone)]
enum Entry {
    Pgc(FavPgcItem),
    Article(FavArticleItem),
    Note(FavNote),
    Topic(FavTopicItem),
    Cheese(FavPugvItem),
}

/// 一页取回来的东西：条目与「服务端说到底了」。
struct Page {
    entries: Vec<Entry>,
    end: bool,
    /// 话题的总数（按已加载条数判到底）。
    total: Option<i64>,
}

struct List {
    entries: Vec<Entry>,
    /// 界面只摆可见区附近的几项（#938）。
    cards: SwapList<FavTabCard>,
    phase: FeedPhase,
    error: String,
    footer: FooterPhase,
    footer_error: String,
    page: i64,
    end: bool,
    total: Option<i64>,
    loading: bool,
    generation: u64,
    selecting: bool,
    selected: HashSet<usize>,
}

impl List {
    fn new() -> Self {
        Self {
            entries: Vec::new(),
            cards: SwapList::default(),
            phase: FeedPhase::Loading,
            error: String::new(),
            footer: FooterPhase::Idle,
            footer_error: String::new(),
            page: 1,
            end: false,
            total: None,
            loading: false,
            generation: 0,
            selecting: false,
            selected: HashSet::new(),
        }
    }
}

/// 等确认的写操作。
#[derive(Debug, Clone)]
enum Pending {
    /// 取消收藏第 n 项（课堂、专栏、话题）。
    Unfav(usize),
    /// 删除勾选的笔记。
    DeleteNotes,
}

type Key = (i32, i32);

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    covers: Arc<Covers>,
    lists: HashMap<Key, List>,
    /// 每个标签当前的子标签。
    subs: HashMap<i32, i32>,
    tab: i32,
    /// 全局递增，每份列表取数时记下，切走再回来的旧回包据此丢弃。
    generation: u64,
    scroll_token: i32,
    pending: Option<Pending>,
    /// 「⋮」菜单开着时对着哪一项。
    menu_row: Option<usize>,
    /// 网格眼下摆的是哪一份（#938）。
    stage: Stage<FavTabCard>,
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

fn not_migrated(what: &str) {
    toast(&format!("「{what}」还没迁移到这个版本"));
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let ui = app.global::<FavTabs>();
    ui.on_select_sub(select_sub);
    ui.on_load_more(|| load(false));
    ui.on_retry(retry);
    ui.on_refresh(refresh);
    ui.on_clicked(clicked);
    ui.on_long_pressed(long_pressed);
    ui.on_action(action);
    ui.on_select_all(select_all);
    ui.on_cancel_select(cancel_select);
    ui.on_batch(batch);
    ui.on_menu_chosen(menu_chosen);
    ui.on_menu_cancel(|| {
        with_state(|s| {
            s.menu_row = None;
            publish(s);
        });
    });
    ui.on_confirm_accept(confirm_accept);
    ui.on_confirm_cancel(|| {
        with_state(|s| {
            s.pending = None;
            publish(s);
        });
    });
    // 可见区直接交给眼下摆的那份，不经 `with_state`（见 `swap_slots::Stage`）。
    let stage = Stage::default();
    let shown = stage.clone();
    ui.on_arrange(move |view, fresh| shown.arrange(&view, fresh));
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        session,
        covers,
        lists: HashMap::new(),
        subs: HashMap::new(),
        tab: 0,
        generation: 0,
        scroll_token: 0,
        pending: None,
        menu_row: None,
        stage,
    }));
}

/// 进收藏页：各标签的列表全部丢掉，回到「视频」。
pub fn reset() {
    with_state(|s| {
        s.lists.clear();
        s.subs.clear();
        s.tab = 0;
        s.pending = None;
        s.menu_row = None;
        publish(s);
    });
}

/// 切到第 `tab` 个标签（`Fav.tabs` 的下标）。0（视频）由 [`crate::fav`] 管，
/// 这里只记下、收起叠层；其余没取过就取。
pub fn show(tab: i32) {
    let again = with_state(|s| s.tab == tab && tab != 0).unwrap_or(false);
    if again {
        // 基线：点已选中的标签回到顶部。
        scroll_top();
    }
    let fresh = with_state(|s| {
        s.tab = tab;
        s.pending = None;
        s.menu_row = None;
        let fresh = Kind::of_tab(tab).is_some() && !s.lists.contains_key(&key(s));
        if fresh {
            s.lists.insert(key(s), List::new());
        }
        publish(s);
        fresh
    })
    .unwrap_or(false);
    if fresh {
        load(true);
    }
}

/// 顶栏刷新键 / 重新进页（当前不是视频标签时）。
pub fn refresh() {
    scroll_top();
    load(true);
}

fn key(s: &State) -> Key {
    let sub = s
        .subs
        .get(&s.tab)
        .copied()
        .or_else(|| Kind::of_tab(s.tab).map(Kind::default_sub))
        .unwrap_or(0);
    (s.tab, sub)
}

fn select_sub(sub: i32) {
    let fresh = with_state(|s| {
        s.subs.insert(s.tab, sub);
        s.menu_row = None;
        s.pending = None;
        let fresh = !s.lists.contains_key(&key(s));
        if fresh {
            s.lists.insert(key(s), List::new());
        }
        publish(s);
        fresh
    })
    .unwrap_or(false);
    if fresh {
        load(true);
    } else {
        // 基线点已选中的子标签回到顶部。
        scroll_top();
    }
}

fn scroll_top() {
    with_state(|s| {
        s.scroll_token = s.scroll_token.wrapping_add(1);
        if let Some(app) = s.window.upgrade() {
            app.global::<FavTabs>().set_scroll_token(s.scroll_token);
        }
    });
}

fn retry() {
    let fresh = with_state(|s| {
        let k = key(s);
        let l = s.lists.get_mut(&k)?;
        if l.phase == FeedPhase::Ready {
            l.footer = FooterPhase::Idle;
            Some(false)
        } else {
            Some(true)
        }
    })
    .flatten()
    .unwrap_or(true);
    load(fresh);
}

// ------------------------------------------------------------------ 取数

/// 一次取数要的东西（在 UI 线程上拼好，带进异步任务）。
struct Job {
    kind: Kind,
    sub: i32,
    key: Key,
    mid: i64,
    page: i64,
    generation: u64,
    rt: Handle,
    session: Arc<Session>,
}

fn load(fresh: bool) {
    let job = with_state(|s| {
        let k = key(s);
        let kind = Kind::of_tab(k.0)?;
        s.generation += 1;
        let generation = s.generation;
        let mid = s.session.main_account().and_then(|a| a.mid());
        let l = s.lists.entry(k).or_insert_with(List::new);
        if fresh {
            l.generation = generation;
            l.page = 1;
            l.end = false;
            l.total = None;
            l.loading = false;
            l.footer = FooterPhase::Idle;
        } else if l.loading || l.end || l.phase != FeedPhase::Ready || l.footer != FooterPhase::Idle
        {
            return None;
        } else {
            l.generation = generation;
        }
        // 基线：「我的」页入口要求登录；没登录不发请求。
        let Some(mid) = mid else {
            l.phase = FeedPhase::Error;
            l.error = "账号未登录".to_owned();
            l.entries.clear();
            l.cards.set_vec(Vec::new());
            publish(s);
            return None;
        };
        l.loading = true;
        if !fresh {
            l.footer = FooterPhase::Loading;
        }
        let page = l.page;
        publish(s);
        Some(Job {
            kind,
            sub: k.1,
            key: k,
            mid,
            page,
            generation,
            rt: s.rt.clone(),
            session: s.session.clone(),
        })
    })
    .flatten();
    let Some(job) = job else {
        return;
    };
    let Job {
        kind,
        sub,
        key,
        mid,
        page,
        generation,
        rt,
        session,
    } = job;
    rt.spawn(async move {
        let result = fetch(&session, kind, sub, mid, page).await;
        if let Err(e) = &result {
            crate::login::note_error_code(e.code());
        }
        let _ = slint::invoke_from_event_loop(move || loaded(key, generation, fresh, result));
    });
}

async fn fetch(
    session: &Session,
    kind: Kind,
    sub: i32,
    mid: i64,
    page: i64,
) -> Result<Page, DomainError> {
    use bili_api::fav;
    let transport = ReqwestTransport::new(TransportConfig::default());
    let anon = session.get().await;
    match kind {
        Kind::Pgc(t) => {
            let ctx = session.context(&anon, api::FAV_PGC);
            let req = fav::fav_pgc_request(mid, t, Some(i64::from(sub) + 1), page);
            let l = fav::fetch(&transport, &ctx, &req, fav::parse_fav_pgc).await?;
            Ok(Page {
                end: l.list.is_empty(),
                entries: l.list.into_iter().map(Entry::Pgc).collect(),
                total: None,
            })
        }
        Kind::Cheese => {
            let ctx = session.context(&anon, api::FAV_PUGV);
            let req = fav::fav_pugv_request(mid, page);
            let l = fav::fetch(&transport, &ctx, &req, fav::parse_fav_pugv).await?;
            Ok(Page {
                end: l.items.is_empty() || l.has_next == Some(false),
                entries: l.items.into_iter().map(Entry::Cheese).collect(),
                total: None,
            })
        }
        Kind::Article => {
            let ctx = session.context(&anon, api::FAV_ARTICLE);
            let req = fav::fav_article_request(page);
            let l = fav::fetch(&transport, &ctx, &req, fav::parse_fav_article).await?;
            Ok(Page {
                end: l.items.is_empty() || l.has_more == Some(false),
                entries: l.items.into_iter().map(Entry::Article).collect(),
                total: None,
            })
        }
        Kind::Topic => {
            let ctx = session.context(&anon, api::FAV_TOPIC_LIST);
            let req = fav::fav_topic_request(page);
            let l = fav::fetch(&transport, &ctx, &req, fav::parse_fav_topic).await?;
            Ok(Page {
                end: l.items.is_empty(),
                entries: l.items.into_iter().map(Entry::Topic).collect(),
                total: l.total,
            })
        }
        Kind::Note => {
            let published = sub == 1;
            let path = if published {
                api::USER_NOTE_LIST
            } else {
                api::NOTE_LIST
            };
            let ctx = session.context(&anon, path);
            // 这条 GET 要在查询串里带 csrf（基线如此）；没有就发空串。
            let csrf = ctx
                .csrf
                .as_ref()
                .map(|c| c.expose().clone())
                .unwrap_or_default();
            let req = fav::note_list_request(page, published, &csrf);
            let l = fav::fetch(&transport, &ctx, &req, fav::parse_fav_notes).await?;
            Ok(Page {
                end: l.is_empty(),
                entries: l.into_iter().map(Entry::Note).collect(),
                total: None,
            })
        }
    }
}

fn loaded(key: Key, generation: u64, fresh: bool, result: Result<Page, DomainError>) {
    with_state(|s| {
        let (now, offset) = clock();
        let Some(l) = s.lists.get_mut(&key) else {
            return;
        };
        if l.generation != generation {
            return;
        }
        l.loading = false;
        match result {
            Ok(page) => {
                if fresh {
                    l.entries.clear();
                    l.cards.set_vec(Vec::new());
                    l.selected.clear();
                    l.selecting = false;
                }
                let from = l.cards.row_count();
                l.cards
                    .extend(page.entries.iter().map(|e| card(e, false, now, offset)));
                l.entries.extend(page.entries);
                l.page += 1;
                if page.total.is_some() {
                    l.total = page.total;
                }
                l.end = page.end || mine::reached_total(l.entries.len(), l.total);
                l.phase = FeedPhase::Ready;
                l.error.clear();
                l.footer = if l.end {
                    FooterPhase::End
                } else {
                    FooterPhase::Idle
                };
                load_covers(s, key, from);
            }
            Err(e) => {
                if fresh || l.entries.is_empty() {
                    l.phase = FeedPhase::Error;
                    l.error = e.detail().to_owned();
                } else {
                    l.footer = FooterPhase::Error;
                    l.footer_error = e.detail().to_owned();
                }
            }
        }
        publish(s);
    });
}

fn clock() -> (i64, i64) {
    let now = chrono::Local::now();
    (now.timestamp(), i64::from(now.offset().local_minus_utc()))
}

// ------------------------------------------------------------------ 卡片

/// 一项的卡片。文案在这里给，判定来自 `bili_domain::mine`。
fn card(e: &Entry, checked: bool, now: i64, offset: i64) -> FavTabCard {
    let cover = |c: Option<&str>| c.map(crate::fav::cover_url).unwrap_or_default().into();
    let text = |t: &Option<String>| t.clone().unwrap_or_default().into();
    match e {
        // 基线 `FavPgcCard`：封面右上角角标，底部「最新一集 · 更新时间 · 进度」。
        Entry::Pgc(i) => FavTabCard {
            title: text(&i.title),
            meta: i.meta().into(),
            badge: text(&i.badge),
            cover_url: cover(i.cover.as_deref()),
            checked,
            ..Default::default()
        },
        // 基线 `MemberCheeseItem`：角标是 `marks` 用「|」连起来（连接符在
        // `space_rules::space_cheese_marks`，与个人空间课堂共用，#465），底部
        // 状态，右下角「收藏于…」。
        Entry::Cheese(i) => FavTabCard {
            title: text(&i.title),
            meta: text(&i.status),
            badge: bili_domain::space_rules::space_cheese_marks(&i.marks).into(),
            date: i
                .ctime
                .as_deref()
                .and_then(|t| t.parse::<i64>().ok())
                .map(|t| display_format::relative_date(t, now, offset))
                .filter(|d| !d.is_empty())
                .map(|d| format!("收藏于{d}"))
                .unwrap_or_default()
                .into(),
            cover_url: cover(i.cover.as_deref()),
            ..Default::default()
        },
        // 基线 `FavArticleCard`：正文两行、作者、「赞数  ·  发布时间」。
        Entry::Article(i) => FavTabCard {
            title: text(&i.content),
            sub: text(&i.author_name),
            meta: i.like.clone().unwrap_or_default().into(),
            date: text(&i.pub_time),
            cover_url: cover(i.cover_url.as_deref()),
            ..Default::default()
        },
        // 基线 `FavNoteCard`：标题两行、摘要、底部一行说明。
        Entry::Note(n) => FavTabCard {
            title: text(&n.title),
            sub: text(&n.summary),
            meta: text(&n.message),
            cover_url: cover(n.pic.as_deref()),
            checked,
            ..Default::default()
        },
        // 基线：「# 话题名」的小块。
        Entry::Topic(t) => FavTabCard {
            title: format!("# {}", t.name.as_deref().unwrap_or_default()).into(),
            ..Default::default()
        },
    }
}

fn load_covers(s: &State, key: Key, from: usize) {
    let Some(l) = s.lists.get(&key) else {
        return;
    };
    let generation = l.generation;
    for row in from..l.cards.row_count() {
        let Some(c) = l.cards.row_data(row) else {
            continue;
        };
        let url = c.cover_url.to_string();
        if url.is_empty() {
            continue;
        }
        if let Some(px) = s.covers.cached(&url) {
            put_cover(&l.cards, row, &url, px);
            continue;
        }
        let covers = s.covers.clone();
        s.rt.spawn(async move {
            if let Some(px) = covers.load(&url).await {
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| {
                        if let Some(l) = s.lists.get(&key)
                            && l.generation == generation
                        {
                            put_cover(&l.cards, row, &url, px);
                        }
                    });
                });
            }
        });
    }
}

fn put_cover(model: &SlotList<FavTabCard>, row: usize, url: &str, px: crate::covers::Pixels) {
    if let Some(mut c) = model.row_data(row)
        && c.cover_url.as_str() == url
    {
        c.cover = Image::from_rgba8(px);
        model.set_row_data(row, c);
    }
}

fn set_checked(l: &List, row: usize, checked: bool) {
    if let Some(mut c) = l.cards.row_data(row)
        && c.checked != checked
    {
        c.checked = checked;
        l.cards.set_row_data(row, c);
    }
}

// ------------------------------------------------------------------ 界面

fn publish(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<FavTabs>();
    let k = key(s);
    let kind = Kind::of_tab(s.tab);
    ui.set_mode(kind.map_or(-1, Kind::mode));
    let subs: Vec<slint::SharedString> = kind
        .map(Kind::subs)
        .unwrap_or_default()
        .iter()
        .map(|t| (*t).into())
        .collect();
    ui.set_subs(slint::ModelRc::new(VecModel::from(subs)));
    ui.set_sub(k.1);
    let Some(l) = s.lists.get(&k) else {
        s.stage.clear();
        ui.set_items(slint::ModelRc::default());
        ui.set_slots(FavTabSlotSet::default());
        ui.set_phase(FeedPhase::Loading);
        ui.set_refreshing(false);
        ui.set_selecting(false);
        ui.set_menu_open(false);
        ui.set_confirming(false);
        return;
    };
    s.stage.show(&l.cards);
    ui.set_items(l.cards.items());
    ui.set_slots(FavTabSlotSet {
        rows: l.cards.rows(),
        spots: l.cards.spots(),
        extent: l.cards.extent(),
    });
    ui.set_phase(l.phase);
    ui.set_refreshing(l.loading && l.footer != FooterPhase::Loading);
    ui.set_error(l.error.as_str().into());
    ui.set_footer(l.footer);
    ui.set_footer_error(l.footer_error.as_str().into());
    ui.set_selecting(l.selecting);
    ui.set_checked_count(i32::try_from(l.selected.len()).unwrap_or(i32::MAX));
    ui.set_all_checked(!l.entries.is_empty() && l.selected.len() == l.entries.len());
    // 底栏：追番是「标记为」另外两种状态（按想看、在看、看过），笔记是删除。
    let batch: Vec<slint::SharedString> = match kind {
        Some(Kind::Pgc(_)) => (1..=3)
            .filter(|st| *st != i64::from(k.1) + 1)
            .map(|st| format!("标记为{}", follow_name(st)).into())
            .collect(),
        Some(Kind::Note) => vec!["删除".into()],
        _ => Vec::new(),
    };
    ui.set_batch_actions(slint::ModelRc::new(VecModel::from(batch)));
    // 「⋮」菜单。
    ui.set_menu_open(s.menu_row.is_some());
    if let Some(Kind::Pgc(t)) = kind {
        let mut rows: Vec<slint::SharedString> = FOLLOW_MENU
            .iter()
            .map(|st| format!("标记为 {}", follow_name(*st)).into())
            .collect();
        rows.push(format!("取消{}", pgc_word(t)).into());
        ui.set_menu_rows(slint::ModelRc::new(VecModel::from(rows)));
        let current = i64::from(k.1) + 1;
        ui.set_menu_current(
            FOLLOW_MENU
                .iter()
                .position(|st| *st == current)
                .and_then(|i| i32::try_from(i).ok())
                .unwrap_or(-1),
        );
    }
    // 确认框。
    ui.set_confirming(s.pending.is_some());
    let (text, ok) = match (&s.pending, kind) {
        (Some(Pending::DeleteNotes), _) => ("确定删除已选中的笔记吗？", "确定"),
        (Some(Pending::Unfav(_)), Some(Kind::Cheese)) => ("确定取消收藏该课堂？", "确定"),
        (Some(Pending::Unfav(_)), _) => ("确定取消收藏？", "确定"),
        (None, _) => ("", ""),
    };
    ui.set_confirm_text(text.into());
    ui.set_confirm_ok(ok.into());
}

fn follow_name(status: i64) -> &'static str {
    usize::try_from(status - 1)
        .ok()
        .and_then(|i| FOLLOW_NAMES.get(i))
        .copied()
        .unwrap_or_default()
}

/// 「取消追番 / 取消追剧」（基线 `type == 1 ? '追番' : '追剧'`）。
fn pgc_word(kind: i64) -> &'static str {
    if kind == 1 { "追番" } else { "追剧" }
}

// ------------------------------------------------------------------ 点击

fn current_kind(s: &State) -> Option<Kind> {
    Kind::of_tab(s.tab)
}

fn clicked(i: i32) {
    let Ok(row) = usize::try_from(i) else {
        return;
    };
    let open = with_state(|s| {
        let k = key(s);
        let kind = current_kind(s)?;
        let l = s.lists.get_mut(&k)?;
        if l.selecting {
            toggle(l, row);
            publish(s);
            return None;
        }
        let entry = l.entries.get(row).cloned();
        Some((kind, entry))
    })
    .flatten();
    // 话题用话题 id，收藏专栏用 opus_id；沿用基线各自的入口类型。
    if let Some((_, Some(Entry::Topic(t)))) = &open {
        if let Some(id) = t.id {
            crate::topic::open(&id.to_string(), t.name.as_deref().unwrap_or_default());
        }
        return;
    }
    match open {
        Some((Kind::Article, Some(Entry::Article(a)))) => {
            if let Some(id) = a.opus_id.as_deref() {
                crate::nav::open_article(bili_domain::article::ArticleKind::Opus, id);
            }
        }
        // 基线 `viewPgc(seasonId: item.seasonId)`（#904）。
        Some((Kind::Pgc(_), Some(Entry::Pgc(p)))) => {
            if p.season_id.is_some() {
                crate::nav::open_pgc(p.season_id, None, None);
            }
        }
        // 基线 `MemberCheeseItem` 的 `viewPugv(seasonId:)`（#919）。
        Some((Kind::Cheese, Some(Entry::Cheese(c)))) => {
            crate::nav::open_pugv(c.season_id, None, None, None);
        }
        Some((Kind::Note, _)) => not_migrated("笔记"),
        _ => {}
    }
}

fn toggle(l: &mut List, row: usize) {
    if row >= l.entries.len() {
        return;
    }
    let checked = if l.selected.remove(&row) {
        false
    } else {
        l.selected.insert(row);
        true
    };
    set_checked(l, row, checked);
}

/// 长按 / 右键：追番、笔记进多选并勾上这一项；话题确认取消收藏；其余不动
/// （课堂在基线是存封面，不在本单）。
fn long_pressed(i: i32) {
    let Ok(row) = usize::try_from(i) else {
        return;
    };
    with_state(|s| {
        let k = key(s);
        let Some(kind) = current_kind(s) else {
            return;
        };
        let Some(l) = s.lists.get_mut(&k) else {
            return;
        };
        if row >= l.entries.len() {
            return;
        }
        if kind.selectable() {
            if !l.selecting {
                l.selecting = true;
                toggle(l, row);
            }
        } else if kind == Kind::Topic {
            s.pending = Some(Pending::Unfav(row));
        }
        publish(s);
    });
}

/// 卡片上的「⋮」（追番）或「×」（课堂、专栏）。
fn action(i: i32) {
    let Ok(row) = usize::try_from(i) else {
        return;
    };
    with_state(|s| {
        match current_kind(s) {
            Some(Kind::Pgc(_)) => s.menu_row = Some(row),
            Some(Kind::Cheese | Kind::Article | Kind::Topic) => {
                s.pending = Some(Pending::Unfav(row))
            }
            _ => return,
        }
        publish(s);
    });
}

fn select_all() {
    with_state(|s| {
        let k = key(s);
        let Some(l) = s.lists.get_mut(&k) else {
            return;
        };
        // 基线：全选框勾着时点它是全不选。
        let all = !l.entries.is_empty() && l.selected.len() == l.entries.len();
        for row in 0..l.entries.len() {
            if all {
                l.selected.remove(&row);
            } else {
                l.selected.insert(row);
            }
            set_checked(l, row, !all);
        }
        publish(s);
    });
}

fn cancel_select() {
    with_state(|s| {
        let k = key(s);
        let Some(l) = s.lists.get_mut(&k) else {
            return;
        };
        for row in std::mem::take(&mut l.selected) {
            set_checked(l, row, false);
        }
        l.selecting = false;
        publish(s);
    });
}

/// 底栏第 n 个按钮：追番是「标记为…」，笔记是删除（先确认）。
fn batch(n: i32) {
    let target = with_state(|s| {
        let k = key(s);
        let kind = current_kind(s)?;
        let l = s.lists.get(&k)?;
        if l.selected.is_empty() {
            return None;
        }
        match kind {
            Kind::Pgc(_) => {
                let current = i64::from(k.1) + 1;
                let st = (1..=3)
                    .filter(|st| *st != current)
                    .nth(usize::try_from(n).ok()?)?;
                let mut rows: Vec<usize> = l.selected.iter().copied().collect();
                rows.sort_unstable();
                Some((rows, st))
            }
            Kind::Note => {
                s.pending = Some(Pending::DeleteNotes);
                publish(s);
                None
            }
            _ => None,
        }
    })
    .flatten();
    if let Some((rows, st)) = target {
        update_follow(rows, st);
    }
}

fn menu_chosen(n: i32) {
    let Some(row) = with_state(|s| {
        let row = s.menu_row.take();
        publish(s);
        row
    })
    .flatten() else {
        return;
    };
    match usize::try_from(n).ok().and_then(|i| FOLLOW_MENU.get(i)) {
        Some(st) => update_follow(vec![row], *st),
        None => pgc_del(row),
    }
}

fn confirm_accept() {
    let Some(p) = with_state(|s| {
        let p = s.pending.take();
        publish(s);
        p
    })
    .flatten() else {
        return;
    };
    match p {
        Pending::Unfav(row) => unfav(row),
        Pending::DeleteNotes => delete_notes(),
    }
}

// ------------------------------------------------------------------ 写操作

/// 写操作的请求上下文：要带 csrf，没登录就没有。
fn write_context(session: &Session, path: &str) -> Result<RequestContext, DomainError> {
    session
        .account_for(path)
        .as_ref()
        .and_then(bili_api::account_request::web_context)
        .ok_or_else(|| DomainError::new(ErrorKind::Auth, "请先登录"))
}

/// 发一条写请求，回到 UI 线程交给 `done`。`parse` 解响应（追番那三条有一句
/// 提示文案）。
fn spawn_write<R: Send + 'static>(
    path: &'static str,
    prepared: bili_api::request::PreparedWrite,
    parse: fn(&str) -> Result<R, DomainError>,
    done: impl FnOnce(Result<R, DomainError>) + Send + 'static,
) {
    let Some((rt, session)) = with_state(|s| (s.rt.clone(), s.session.clone())) else {
        return;
    };
    rt.spawn(async move {
        let result = match write_context(&session, path) {
            Ok(ctx) => {
                let transport = ReqwestTransport::new(TransportConfig::default());
                bili_api::video_write::send_parsed(&transport, &ctx, &prepared, parse).await
            }
            Err(e) => Err(e),
        };
        let _ = slint::invoke_from_event_loop(move || done(result));
    });
}

/// 写操作发出时的列表与对象，回包时按它找回那几项（期间列表可能刷新过）。
struct Target {
    key: Key,
    generation: u64,
    /// 各项的身份：追番 `season_id`、笔记删除 id、其余各自的 id。
    ids: Vec<String>,
}

fn entry_id(e: &Entry, published: bool) -> String {
    match e {
        Entry::Pgc(i) => i.season_id.map(|v| v.to_string()).unwrap_or_default(),
        Entry::Cheese(i) => i.season_id.map(|v| v.to_string()).unwrap_or_default(),
        Entry::Topic(t) => t.id.map(|v| v.to_string()).unwrap_or_default(),
        Entry::Article(a) => a.opus_id.clone().unwrap_or_default(),
        Entry::Note(n) => n.del_id(published),
    }
}

fn target(s: &State, rows: &[usize]) -> Option<(Target, Vec<Entry>)> {
    let k = key(s);
    let l = s.lists.get(&k)?;
    let entries: Vec<Entry> = rows
        .iter()
        .filter_map(|r| l.entries.get(*r).cloned())
        .collect();
    if entries.is_empty() {
        return None;
    }
    let ids = entries.iter().map(|e| entry_id(e, k.1 == 1)).collect();
    Some((
        Target {
            key: k,
            generation: l.generation,
            ids,
        },
        entries,
    ))
}

/// 从列表里摘掉这些项，返回摘下来的（按原顺序）。基线 `afterDeleteIds`：
/// 摘空了且没到底就重新取；勾选的都摘掉了就退出多选。
fn remove_entries(t: &Target) -> Vec<Entry> {
    let reload = with_state(|s| {
        let tab = t.key.0;
        let Some(l) = s.lists.get_mut(&t.key) else {
            return (Vec::new(), false);
        };
        let published = t.key.1 == 1;
        let mut removed = Vec::new();
        let mut kept = Vec::new();
        for e in std::mem::take(&mut l.entries) {
            if t.ids.contains(&entry_id(&e, published)) {
                removed.push(e);
            } else {
                kept.push(e);
            }
        }
        l.entries = kept;
        let (now, offset) = clock();
        let old: Vec<FavTabCard> = l.cards.to_vec();
        // 封面留着：按 URL 找回已取到的图。
        let cards: Vec<FavTabCard> = l
            .entries
            .iter()
            .map(|e| {
                let mut c = card(e, false, now, offset);
                if let Some(o) = old.iter().find(|o| o.cover_url == c.cover_url) {
                    c.cover = o.cover.clone();
                }
                c
            })
            .collect();
        l.cards.set_vec(cards);
        l.selected.clear();
        if l.selecting && Kind::of_tab(tab).is_some_and(Kind::selectable) {
            l.selecting = false;
        }
        let reload = l.entries.is_empty() && !l.end;
        publish(s);
        (removed, reload)
    });
    let Some((removed, reload)) = reload else {
        return Vec::new();
    };
    if reload && with_state(|s| key(s) == t.key).unwrap_or(false) {
        load(true);
    }
    removed
}

/// 课堂、专栏、话题取消收藏。
fn unfav(row: usize) {
    let Some((kind, (t, entries))) =
        with_state(|s| Some((current_kind(s)?, target(s, &[row])?))).flatten()
    else {
        return;
    };
    let (path, prepared) = match (&entries[0], kind) {
        (Entry::Cheese(i), _) => {
            let Some(id) = i.season_id else { return };
            (
                api::DEL_FAV_PUGV,
                bili_api::fav::fav_pugv_write_request(id, false),
            )
        }
        (Entry::Topic(i), _) => {
            let Some(id) = i.id else { return };
            (
                api::DEL_FAV_TOPIC,
                bili_api::fav::fav_topic_write_request(id, false),
            )
        }
        (Entry::Article(i), _) => {
            let Some(id) = i.opus_id.as_deref() else {
                return;
            };
            // 基线 `communityAction(opusId, action: 4)`：4 是取消收藏。
            (
                api::COMMUNITY_ACTION,
                bili_api::fav::community_action_request(id, 4),
            )
        }
        _ => return,
    };
    spawn_write(path, prepared, check_ok, move |r| match r {
        Ok(()) => {
            if still_current(&t) {
                remove_entries(&t);
            }
            toast("已取消收藏");
        }
        Err(e) => toast(e.detail()),
    });
}

/// 删除勾选的笔记（基线 `FavNoteController.onRemove`）。
fn delete_notes() {
    let Some((t, _)) = with_state(|s| {
        let k = key(s);
        let l = s.lists.get(&k)?;
        let mut rows: Vec<usize> = l.selected.iter().copied().collect();
        rows.sort_unstable();
        target(s, &rows)
    })
    .flatten() else {
        return;
    };
    let prepared = bili_api::fav::del_note_request(&t.ids.join(","), t.key.1 == 1);
    spawn_write(api::DEL_NOTE, prepared, check_ok, move |r| match r {
        Ok(()) => {
            if still_current(&t) {
                remove_entries(&t);
            }
            toast("删除成功");
        }
        Err(e) => toast(e.detail()),
    });
}

/// 改追番状态（基线 `onUpdate` / `onUpdateList`）：成功后从当前列表摘掉，
/// 插到目标状态那份列表的头部（那份取过且已有内容时；没取过的下次进去自己取）。
fn update_follow(rows: Vec<usize>, status: i64) {
    let Some((t, _)) = with_state(|s| target(s, &rows)).flatten() else {
        return;
    };
    let ids = t.ids.join(",");
    if ids.is_empty() {
        return;
    }
    let prepared = bili_api::video_write::pgc_update_request(&ids, status);
    spawn_write(
        api::PGC_UPDATE,
        prepared,
        bili_api::video_write::parse_season_toast,
        move |r| match r {
            Ok(msg) => {
                if still_current(&t) {
                    let moved = remove_entries(&t);
                    move_to(t.key.0, status, moved);
                }
                toast(msg.as_deref().unwrap_or("操作成功"));
            }
            Err(e) => toast(e.detail()),
        },
    );
}

/// 取消追番 / 追剧（基线 `pgcDel`）。
fn pgc_del(row: usize) {
    let Some((t, entries)) = with_state(|s| target(s, &[row])).flatten() else {
        return;
    };
    let Some(Entry::Pgc(FavPgcItem {
        season_id: Some(id),
        ..
    })) = entries.first()
    else {
        return;
    };
    let prepared = bili_api::video_write::pgc_del_request(*id);
    spawn_write(
        api::PGC_DEL,
        prepared,
        bili_api::video_write::parse_season_toast,
        move |r| match r {
            Ok(msg) => {
                if still_current(&t) {
                    remove_entries(&t);
                }
                toast(msg.as_deref().unwrap_or("操作成功"));
            }
            Err(e) => toast(e.detail()),
        },
    );
}

/// 改完状态的项挪到目标子标签那份列表的头部（基线 `_moveTo`：那份列表是
/// 成功态才插，并清掉它的勾选）。
fn move_to(tab: i32, status: i64, moved: Vec<Entry>) {
    if moved.is_empty() {
        return;
    }
    with_state(|s| {
        let Ok(sub) = i32::try_from(status - 1) else {
            return;
        };
        let (now, offset) = clock();
        let Some(l) = s.lists.get_mut(&(tab, sub)) else {
            return;
        };
        if l.phase != FeedPhase::Ready {
            return;
        }
        for row in std::mem::take(&mut l.selected) {
            set_checked(l, row, false);
        }
        for (i, e) in moved.iter().enumerate() {
            l.cards.insert(i, card(e, false, now, offset));
        }
        l.entries.splice(0..0, moved);
        load_covers(s, (tab, sub), 0);
        publish(s);
    });
}

fn still_current(t: &Target) -> bool {
    with_state(|s| {
        s.lists
            .get(&t.key)
            .is_some_and(|l| l.generation == t.generation)
    })
    .unwrap_or(false)
}

fn check_ok(body: &str) -> Result<(), DomainError> {
    bili_api::envelope::check_envelope(body)
}

// ------------------------------------------------------------------ 调试

/// `KK_NAV` 的 `fav-tab…` / `fav-sub=` 动作；认出来返回 true。
pub fn debug_run(app: &AppWindow, rest: &str) -> bool {
    let ui = app.global::<FavTabs>();
    let n = |p: &str| rest.strip_prefix(p).and_then(|v| v.parse::<i32>().ok());
    if let Some(v) = n("tab=") {
        app.global::<crate::Fav>().invoke_select_tab(v);
    } else if let Some(v) = n("sub=") {
        ui.invoke_select_sub(v);
    } else if let Some(v) = n("tab-select=") {
        ui.invoke_long_pressed(v);
    } else if let Some(v) = n("tab-action=") {
        ui.invoke_action(v);
    } else {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_map_to_kinds_in_baseline_order() {
        assert_eq!(Kind::of_tab(0), None);
        assert_eq!(Kind::of_tab(1), Some(Kind::Pgc(1)));
        assert_eq!(Kind::of_tab(2), Some(Kind::Pgc(2)));
        assert_eq!(Kind::of_tab(3), Some(Kind::Article));
        assert_eq!(Kind::of_tab(4), Some(Kind::Note));
        assert_eq!(Kind::of_tab(5), Some(Kind::Topic));
        assert_eq!(Kind::of_tab(6), Some(Kind::Cheese));
        assert_eq!(Kind::Pgc(1).default_sub(), 1);
        assert_eq!(Kind::Note.default_sub(), 0);
    }

    #[test]
    fn follow_menu_reads_top_down_and_names_by_status() {
        let names: Vec<&str> = FOLLOW_MENU.iter().map(|s| follow_name(*s)).collect();
        assert_eq!(names, ["看过", "在看", "想看"]);
        assert_eq!(pgc_word(1), "追番");
        assert_eq!(pgc_word(2), "追剧");
    }

    #[test]
    fn note_id_follows_sub_tab() {
        let n = Entry::Note(FavNote {
            cvid: Some("1".to_owned()),
            note_id: Some("2".to_owned()),
            ..Default::default()
        });
        assert_eq!(entry_id(&n, true), "1");
        assert_eq!(entry_id(&n, false), "2");
    }
}
