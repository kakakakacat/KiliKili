//! 动态页③（#492，EPIC #353 模块 7）：UP 主横条与单个 UP 的动态。
//!
//! 对应基线 `UpPanel` 与 `DynamicsController` 里横条那一段。规则都在
//! `bili_domain::dyn_up`，这里只管什么时候取、怎么摆：
//!
//! - **取数**：`bili_api::dyn_read::fetch_up_panel`，游标 `DynUpCursor` 原样存着、
//!   原样传回。首屏走 `portal`（带直播中的 UP），之后按模式翻页；「显示全部关注
//!   的 UP」取外观设置（#622，默认关）。到底前 300px 取下一页。
//! - **摆法**：取外观设置「动态页UP主显示位置」（#722）：顶部横排、左右常驻、
//!   左右抽屉。首屏没取到、失败、没登录都不摆。直播中的 UP 默认收起
//!   （外观设置「动态页展开正在直播UP列表」，默认关），点「Live(N)」展开。
//! - **点一个人**：切哪个标签、重取什么由 `dyn_up::select_up` 定，交给
//!   `dyn_feed::apply_select` 去做；点过的人不再显示小红点（刷新即复原，同基线）。
//!   直播中的 UP 点了进直播间（#577）；长按 / 右键进空间。
//! - **刷新**：动态页刷新时横条一起从首屏重取（基线 `onRefresh` → `singleRefresh`）。
//!
//! 调试：`KK_NAV=…:dyn-up=n`（点 UP 列表第 n 个）、`dyn-up-all`、`dyn-up-me`、
//! `dyn-up-live`（展开 / 收起直播中的 UP）；`KK_DYN_UP_FIXTURE=<portal 响应 JSON>`
//! 不发请求、摆这份数据（可用 bili-api/tests/fixtures/dyn_read/portal.raw.json）。

use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::image_url;
use bili_domain::dyn_up::{self, ALL_MID, DynUpCursor, DynUpPage, DynUpUser};
use slint::{ComponentHandle, Image, Model, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::Covers;
use crate::session::{Session, api};
use crate::slots::SlotList;
use crate::{AppWindow, DynUp, DynUpItem};

/// 外观设置里横条那几项（#622）。都是「重启生效」，启动时读一次（基线
/// `DynamicsController` 建出来时读）。
struct Prefs {
    /// 「动态页显示所有已关注UP主」（`dynamicsShowAllFollowedUp`，默认关）。
    show_all: bool,
    /// 「动态页展开正在直播UP列表」（`expandDynLivePanel`，默认关）。
    show_live: bool,
    /// 「动态页UP主显示位置」的索引与设置表一致。
    position: i32,
}

impl Prefs {
    fn read() -> Self {
        let s = crate::store::current_settings();
        Self {
            show_all: s.bool("dynamicsShowAllFollowedUp"),
            show_live: s.bool("expandDynLivePanel"),
            position: i32::try_from(s.int("upPanelPosition")).unwrap_or(1),
        }
    }
}

/// 横条里的分组（`DynUp.pick` 的第一个参数）。
const GROUP_LIVE: i32 = 0;
const GROUP_UPS: i32 = 1;
const GROUP_ALL: i32 = 2;
const GROUP_ME: i32 = 3;

/// UP 列表一项的主轴尺寸初值（横排 64 + 间距 9）；实际值随摆法由界面报来。
const UP_ITEM: f32 = 73.;

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    cursor: DynUpCursor,
    /// 见 [`Prefs::show_all`]。
    show_all: bool,
    live: Vec<DynUpUser>,
    ups: Vec<DynUpUser>,
    live_model: std::rc::Rc<VecModel<DynUpItem>>,
    /// UP 列表的数据与槽位（#938，只摆可见区附近那几个）。
    ups_model: std::rc::Rc<SlotList<DynUpItem>>,
    /// 点过的人不再显示小红点（基线 `UpPanelState.markSeen`），刷新即清空。
    seen: HashSet<i64>,
    /// 当前项与 UP 标签的 `host_mid`（基线 `currentMid` / `hostMid`）。
    current_mid: i64,
    host_mid: i64,
    show_live: bool,
    /// 取过首屏（换账号后复位，下次进动态页再取）。
    started: bool,
    loading: bool,
    generation: u64,
    images_loading: HashSet<String>,
    fixture: Option<String>,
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

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let live_model = std::rc::Rc::new(VecModel::default());
    let weak = app.as_weak();
    // 每项一样大，尺寸（含间距）随摆法由界面报来，这里只是初值。
    let ups_model = std::rc::Rc::new(SlotList::new(
        virtual_list::Config {
            sizing: virtual_list::Sizing::Fixed(UP_ITEM),
            lanes: 1,
            spacing: 0.,
            cross_spacing: 0.,
            overscan: 3. * UP_ITEM,
        },
        1,
        |_: &DynUpItem| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<DynUp>().set_up_extent(extent);
            }
        },
    ));
    let ui = app.global::<DynUp>();
    ui.set_live(live_model.clone().into());
    ui.set_ups(ups_model.source());
    ui.set_up_slots(ups_model.rows(0));
    ui.set_up_spots(ups_model.spots(0));
    // 不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    let list = ups_model.clone();
    ui.on_arrange(move |view, fresh| list.arrange(&view, fresh));
    let prefs = Prefs::read();
    ui.set_show_live(prefs.show_live);
    ui.set_position(prefs.position);
    ui.on_toggle_live(toggle_live);
    ui.on_live_follow(crate::feeds::live_follow::open);
    ui.on_pick(pick);
    ui.on_space(space);
    ui.on_load_more(|| load(false));
    let fixture = std::env::var("KK_DYN_UP_FIXTURE")
        .ok()
        .and_then(|p| std::fs::read_to_string(p).ok());
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        cursor: DynUpCursor::new(prefs.show_all),
        show_all: prefs.show_all,
        live: Vec::new(),
        ups: Vec::new(),
        live_model,
        ups_model,
        seen: HashSet::new(),
        current_mid: ALL_MID,
        host_mid: ALL_MID,
        show_live: prefs.show_live,
        started: false,
        loading: false,
        generation: 0,
        images_loading: HashSet::new(),
        fixture,
    }));
    publish_fixed();
}

/// UP 标签当前的 `host_mid`（基线 `hostMid`，没选过 UP 时为 -1）。
pub fn host_mid() -> i64 {
    with_state(|s| s.host_mid).unwrap_or(ALL_MID)
}

/// 还没取过就取首屏（进动态页时调）。
pub fn ensure_started() {
    let fresh = with_state(|s| !s.started).unwrap_or(false);
    if fresh {
        load(true);
    }
}

/// 从首屏重取（基线 `singleRefresh`）。动态页刷新、再点「全部动态」时调。
pub fn refresh() {
    load(true);
}

/// 换账号：清空，正开着动态页时由 `dyn_feed` 接着调 [`refresh`]。
pub fn account_changed() {
    with_state(|s| {
        s.generation += 1;
        s.started = false;
        s.loading = false;
        s.cursor = DynUpCursor::new(s.show_all);
        s.live.clear();
        s.ups.clear();
        s.seen.clear();
        s.live_model.set_vec(Vec::new());
        s.ups_model.set_vec(Vec::new());
        if let Some(app) = s.window.upgrade() {
            app.global::<DynUp>().set_shown(false);
        }
    });
    publish_fixed();
}

struct Job {
    rt: Handle,
    session: Arc<Session>,
    cursor: DynUpCursor,
    generation: u64,
    fixture: Option<String>,
}

fn load(fresh: bool) {
    let job = with_state(|s| {
        if s.fixture.is_none() && s.session.main_account().is_none() {
            return None;
        }
        if fresh {
            s.started = true;
            s.generation += 1;
            s.cursor = DynUpCursor::new(s.show_all);
        } else if s.loading || s.cursor.end || s.cursor.is_first() {
            // 首屏还没回来、已到底、在取：都不翻页。
            return None;
        }
        s.loading = true;
        Some(Job {
            rt: s.rt.clone(),
            session: s.session.clone(),
            cursor: s.cursor.clone(),
            generation: s.generation,
            fixture: s.fixture.clone(),
        })
    })
    .flatten();
    let Some(Job {
        rt,
        session,
        mut cursor,
        generation,
        fixture,
    }) = job
    else {
        return;
    };
    let first = cursor.is_first();
    rt.spawn(async move {
        let result = match fixture {
            // 调试数据只有首屏。
            Some(body) => bili_api::dyn_read::parse_portal(&body).map(|page| {
                let page = cursor.apply(page);
                cursor.end = true;
                Some(page)
            }),
            None => {
                let anon = session.get().await;
                let ctx = session.context(&anon, api::DYN_UP_PORTAL);
                let vmid = session
                    .main_account()
                    .and_then(|a| a.mid())
                    .unwrap_or_default();
                let transport = ReqwestTransport::new(TransportConfig::default());
                bili_api::dyn_read::fetch_up_panel(&transport, &ctx, &mut cursor, vmid).await
            }
        };
        let _ = slint::invoke_from_event_loop(move || {
            loaded(generation, first, cursor, result);
        });
    });
}

fn loaded(
    generation: u64,
    first: bool,
    cursor: DynUpCursor,
    result: Result<Option<DynUpPage>, bili_domain::error::DomainError>,
) {
    with_state(|s| {
        if s.generation != generation {
            return;
        }
        s.loading = false;
        let shown = match result {
            // 已到底：没发请求。
            Ok(None) => {
                s.cursor = cursor;
                return;
            }
            Ok(Some(page)) => {
                s.cursor = cursor;
                if first {
                    s.seen.clear();
                    s.live = page.live_users;
                    s.ups = page.up_list;
                    if let Some(app) = s.window.upgrade() {
                        app.global::<DynUp>().set_live_count(
                            i32::try_from(page.live_count.unwrap_or(0)).unwrap_or(i32::MAX),
                        );
                    }
                    rebuild(s);
                } else {
                    let from = s.ups.len();
                    s.ups.extend(page.up_list);
                    let rows: Vec<DynUpItem> = s.ups[from..].iter().map(|u| item(s, u)).collect();
                    s.ups_model.extend(rows);
                    load_images(s);
                }
                true
            }
            Err(e) => {
                eprintln!("[dyn] UP 主横条：{}", e.detail());
                // 基线：首屏失败整条不摆；翻页失败保持原样。
                !first
                    && s.window
                        .upgrade()
                        .is_some_and(|app| app.global::<DynUp>().get_shown())
            }
        };
        if let Some(app) = s.window.upgrade() {
            app.global::<DynUp>().set_shown(shown);
        }
    });
}

fn item(s: &State, u: &DynUpUser) -> DynUpItem {
    let face_url: SharedString = u
        .face
        .as_deref()
        .filter(|f| !f.is_empty())
        .map(|f| image_url::thumbnail(f, image_url::DEFAULT_QUALITY))
        .unwrap_or_default()
        .into();
    let live = u.live.is_some();
    DynUpItem {
        name: u.uname.clone().unwrap_or_default().into(),
        face: cached(&s.covers, &face_url),
        face_url,
        dot: u.has_update == Some(true) && !s.seen.contains(&u.mid),
        live,
        dimmed: dyn_up::up_item_dimmed(s.current_mid, u.mid, live),
        selected: s.current_mid == u.mid,
    }
}

fn cached(covers: &Covers, url: &str) -> Image {
    if url.is_empty() {
        return Image::default();
    }
    covers
        .cached(url)
        .map(Image::from_rgba8)
        .unwrap_or_default()
}

/// 「全部动态」「我」两项（文字固定，高亮随当前项）。
fn publish_fixed() {
    with_state(|s| {
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let me = s
            .session
            .main_account()
            .and_then(|a| a.mid())
            .unwrap_or_default();
        let ui = app.global::<DynUp>();
        ui.set_all(DynUpItem {
            name: "全部动态".into(),
            dimmed: dyn_up::up_item_dimmed(s.current_mid, ALL_MID, false),
            selected: s.current_mid == ALL_MID,
            ..DynUpItem::default()
        });
        ui.set_me(DynUpItem {
            name: "我".into(),
            dimmed: dyn_up::up_item_dimmed(s.current_mid, me, false),
            selected: s.current_mid == me,
            ..DynUpItem::default()
        });
    });
}

/// 整体重建两组（首屏、当前项变了、红点变了）。
fn rebuild(s: &mut State) {
    let live: Vec<DynUpItem> = s.live.iter().map(|u| item(s, u)).collect();
    let ups: Vec<DynUpItem> = s.ups.iter().map(|u| item(s, u)).collect();
    s.live_model.set_vec(live);
    if s.ups_model.row_count() == ups.len() {
        // 人没变（点了一个人、红点变了）：只改变了的那几行，摆着的槽位留着接着用。
        for (k, row) in ups.into_iter().enumerate() {
            if s.ups_model.row_data(k).as_ref() != Some(&row) {
                s.ups_model.set_row_data(k, row);
            }
        }
    } else {
        s.ups_model.set_vec(ups);
    }
    load_images(s);
}

fn load_images(s: &mut State) {
    let urls: Vec<String> = s
        .live_model
        .iter()
        .chain((0..s.ups_model.row_count()).filter_map(|k| s.ups_model.row_data(k)))
        .map(|x| x.face_url.to_string())
        .filter(|u| !u.is_empty())
        .collect();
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
                        let image = Image::from_rgba8(px);
                        paint(&s.live_model, &url, &image);
                        paint_list(&s.ups_model, &url, &image);
                    }
                });
            });
        });
    }
}

fn paint(model: &VecModel<DynUpItem>, url: &str, image: &Image) {
    for k in 0..model.row_count() {
        if let Some(mut x) = model.row_data(k)
            && x.face_url.as_str() == url
        {
            x.face = image.clone();
            model.set_row_data(k, x);
        }
    }
}

/// 同 [`paint`]，给 UP 列表（槽位里摆着的那几个由 `SlotList` 顺手换掉）。
fn paint_list(list: &SlotList<DynUpItem>, url: &str, image: &Image) {
    for k in 0..list.row_count() {
        if let Some(mut x) = list.row_data(k)
            && x.face_url.as_str() == url
        {
            x.face = image.clone();
            list.set_row_data(k, x);
        }
    }
}

fn toggle_live() {
    with_state(|s| {
        s.show_live = !s.show_live;
        if let Some(app) = s.window.upgrade() {
            app.global::<DynUp>().set_show_live(s.show_live);
        }
    });
}

/// (组, 下标) → 直播中 / UP 列表里的那个人。
fn user_at(s: &State, group: i32, i: i32) -> Option<&DynUpUser> {
    let i = usize::try_from(i).ok()?;
    match group {
        GROUP_LIVE => s.live.get(i),
        GROUP_UPS => s.ups.get(i),
        _ => None,
    }
}

/// (组, 下标) → 那个人的 mid（「全部动态」为 -1，「我」为主账号）。
fn mid_at(s: &State, group: i32, i: i32) -> Option<i64> {
    let i = usize::try_from(i).ok();
    match group {
        GROUP_LIVE => s.live.get(i?).map(|u| u.mid),
        GROUP_UPS => s.ups.get(i?).map(|u| u.mid),
        GROUP_ALL => Some(ALL_MID),
        GROUP_ME => s.session.main_account().and_then(|a| a.mid()),
        _ => None,
    }
}

/// 点横条里的一项（基线 `_onSelect` / 直播中的 UP 进直播间）。
fn pick(group: i32, i: i32) {
    // 基线按 `isLive` 分：直播中的人点了进直播间（房间号缺失不响应），
    // 不再选中。
    let live =
        with_state(|s| user_at(s, group, i).and_then(|u| u.live.as_ref().map(|l| l.room_id)))
            .flatten();
    if let Some(room) = live {
        if let Some(room) = room {
            crate::live_room::open_live_room(room);
        }
        return;
    }
    let select = with_state(|s| {
        let mid = mid_at(s, group, i)?;
        s.seen.insert(mid);
        let sel = dyn_up::select_up(s.current_mid, s.host_mid, mid);
        s.current_mid = sel.current_mid;
        s.host_mid = sel.host_mid;
        rebuild(s);
        Some(sel)
    })
    .flatten();
    let Some(sel) = select else { return };
    publish_fixed();
    crate::dyn_feed::apply_select(&sel);
}

/// 长按 / 右键：进空间（「全部动态」除外）。
fn space(group: i32, i: i32) {
    if let Some(mid) = with_state(|s| mid_at(s, group, i)).flatten()
        && mid != ALL_MID
    {
        crate::nav::open_space(mid);
    }
}

/// `KK_NAV` 的 `dyn-up…`（`rest` 是去掉 `dyn-up` 之后的部分）。
pub fn debug_run(rest: &str) -> bool {
    if let Some(n) = rest.strip_prefix('=').and_then(|n| n.parse::<i32>().ok()) {
        pick(GROUP_UPS, n);
    } else if rest == "-all" {
        pick(GROUP_ALL, 0);
    } else if rest == "-me" {
        pick(GROUP_ME, 0);
    } else if rest == "-live" {
        toggle_live();
    } else {
        return false;
    }
    true
}
