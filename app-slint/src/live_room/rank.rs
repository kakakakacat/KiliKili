//! 直播间⑤（#570）：贡献榜。
//!
//! 对应基线 `v0.1.0:lib/pages/live_room/contribution_rank/`（`ContributionRankPanel`
//! 与它的控制器）和 `v0.1.0:lib/pages/live_room/view.dart` 的 `_showRank`。
//!
//! - **入口**：点顶栏「高能观众(n)」。主播 uid（取流响应的 `uid`）还没有时不响应
//!   （基线 `if (ruid case final ruid?)`）。
//! - **四个榜**：`bili_domain::live::LiveContributionRankType`（标签字、请求的
//!   `type` / `switch`、只有在线榜显示贡献值）。每个榜第一次切过去时取，取过的
//!   留着（基线 `AutomaticKeepAliveClientMixin`）；点当前标签滚回顶部。
//! - **取数**：`bili_api::live::fetch_contribution_rank`（WBI 签名，主账号），
//!   一页 100 人。基线面板没有接「到底加载下一页」，只取第一页，这里同样只取
//!   第一页。失败或为空时同各列表页先自动重试（#376），仍不行显示原因（为空时
//!   「没有数据」）+「点击重试」。
//! - **条目**：名次（前三名金 / 银 / 铜）、头像、昵称、粉丝勋章（四项缺一不画）、
//!   在线榜的贡献值；点一行进那人的空间。
//!
//! 面板每次打开都重新取（基线控制器随底部弹层建、随弹层删）。换房间、离开
//! 直播间（包括点条目进空间）时关掉面板。
//!
//! 调试（`KK_NAV`）：`live-rank` 打开面板，`live-rank-tab=n` 点第 n 个标签，
//! `live-rank-open=n` 点第 n 行，`live-rank-close` 关面板。

use std::cell::RefCell;
use std::rc::Rc;

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::image_url;
use bili_domain::live::{LiveContributionRankItem, LiveContributionRankType};
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel};

use super::{medal_parts, window, with_state};
use crate::retry::LoadError;
use crate::session::api;
use crate::slots::SlotList;
use crate::{AppWindow, FeedPhase, LiveRank, LiveRankRow};

/// 一页的人数由 `bili_api` 写死为 100；基线只取第一页。
const FIRST_PAGE: i64 = 1;

/// 没取到 WBI 密钥时的提示（基线 `RustLive.contributionRank`）。
const NO_WBI_KEY: &str = "WBI 密钥获取失败，请稍后重试";

/// 一个榜。
struct Tab {
    kind: LiveContributionRankType,
    items: Vec<LiveContributionRankItem>,
    phase: FeedPhase,
    error: String,
    loading: bool,
    /// 取过（成功或失败）。
    fetched: bool,
}

impl Tab {
    fn new(kind: LiveContributionRankType) -> Self {
        Self {
            kind,
            items: Vec::new(),
            phase: FeedPhase::Loading,
            error: String::new(),
            loading: false,
            fetched: false,
        }
    }
}

#[derive(Default)]
struct RankState {
    /// 每次打开、关闭都加一，在途的请求与取图回来对不上就丢掉。
    generation: u64,
    ruid: i64,
    room_id: i64,
    tabs: Vec<Tab>,
    current: usize,
    /// 界面只实例化可见区附近的几行（#938）。
    rows: Option<Rc<SlotList<LiveRankRow>>>,
    scroll_token: i32,
}

crate::ui_local::ui_local! {
    static RANK: RefCell<RankState> = RefCell::new(RankState::default());
}

fn with_rank<R>(f: impl FnOnce(&mut RankState) -> R) -> Option<R> {
    RANK.with(|cell| cell.try_borrow_mut().ok().map(|mut s| f(&mut s)))
}

/// 一行的高（`RankItem` 的 60）。
const ROW_HEIGHT: f32 = 60.0;
/// 可见区上下各多摆多远（#938）。
const ROW_OVERSCAN: f32 = 300.0;

pub(super) fn install(app: &AppWindow) {
    let g = app.global::<LiveRank>();
    let titles: Vec<SharedString> = LiveContributionRankType::ALL
        .iter()
        .map(|t| t.title().into())
        .collect();
    g.set_tabs(ModelRc::new(VecModel::from(titles)));
    let weak = app.as_weak();
    let rows = Rc::new(SlotList::new(
        virtual_list::Config {
            sizing: virtual_list::Sizing::Fixed(ROW_HEIGHT),
            lanes: 1,
            spacing: 0.,
            cross_spacing: 0.,
            overscan: ROW_OVERSCAN,
        },
        1,
        |_| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<LiveRank>().set_slot_extent(extent);
            }
        },
    ));
    g.set_items(rows.source());
    g.set_slots(rows.rows(0));
    g.set_spots(rows.spots(0));
    // 不经 `with_rank`：界面建槽位的途中就会调到，那时 RANK 可能正借着。
    let list = rows.clone();
    g.on_arrange(move |view, fresh| list.arrange(&view, fresh));
    with_rank(|r| r.rows = Some(rows));
    g.on_open_panel(open);
    g.on_close(close);
    g.on_select_tab(|i| select(usize::try_from(i).unwrap_or(usize::MAX)));
    g.on_retry(|| load(true));
    g.on_clicked(|i| clicked(usize::try_from(i).unwrap_or(usize::MAX)));
}

/// 名次的颜色档（基线 `ColourUtils.index2Color`）：前三名 0、1、2，其余 3。
fn tone(index: usize) -> i32 {
    i32::try_from(index.min(3)).unwrap_or(3)
}

/// 贡献值（基线 `item.score.toString()`；缺省时不显示）。
fn score_text(kind: LiveContributionRankType, score: Option<i64>) -> String {
    if !kind.shows_score() {
        return String::new();
    }
    score.map(|s| s.to_string()).unwrap_or_default()
}

fn thumb(url: Option<&str>) -> String {
    url.filter(|u| !u.is_empty())
        .map(|u| image_url::thumbnail(u, image_url::DEFAULT_QUALITY))
        .unwrap_or_default()
}

/// 打开贡献榜（基线 `_showRank`）。
fn open() {
    let Some((ruid, room_id)) = with_state(|s| s.ruid.map(|r| (r, s.room_id))).flatten() else {
        return;
    };
    with_rank(|r| {
        r.generation += 1;
        r.ruid = ruid;
        r.room_id = room_id;
        r.tabs = LiveContributionRankType::ALL
            .iter()
            .map(|&k| Tab::new(k))
            .collect();
        r.current = 0;
        r.scroll_token = r.scroll_token.wrapping_add(1);
        if let Some(rows) = &r.rows {
            rows.clear();
        }
    });
    if let Some(app) = window() {
        app.global::<LiveRank>().set_open(true);
    }
    publish();
    load(false);
}

/// 关掉面板，作废在途的请求。
pub(super) fn close() {
    with_rank(|r| {
        r.generation += 1;
        r.tabs.clear();
        if let Some(rows) = &r.rows {
            rows.clear();
        }
    });
    if let Some(app) = window() {
        app.global::<LiveRank>().set_open(false);
    }
}

/// 返回键：面板开着就关面板。
pub(super) fn close_top() -> bool {
    let open = window().is_some_and(|app| app.global::<LiveRank>().get_open());
    if open {
        close();
    }
    open
}

/// 点标签：换榜，没取过就取；点的是当前标签就滚回顶部（基线 `onTap` 里
/// `!indexIsChanging` 时 `animToTop`）。
fn select(i: usize) {
    let changed = with_rank(|r| {
        if i >= r.tabs.len() {
            return None;
        }
        if i == r.current {
            r.scroll_token = r.scroll_token.wrapping_add(1);
            return Some(false);
        }
        r.current = i;
        Some(true)
    })
    .flatten();
    match changed {
        Some(true) => {
            rebuild_rows();
            publish();
            load(false);
        }
        Some(false) => publish(),
        None => {}
    }
}

/// 取当前榜（`fresh` 为重取：「点击重试」）。
fn load(fresh: bool) {
    let job = with_rank(|r| {
        let generation = r.generation;
        let (ruid, room_id) = (r.ruid, r.room_id);
        let tab = r.current;
        let t = r.tabs.get_mut(tab)?;
        if t.loading || (!fresh && t.fetched) {
            return None;
        }
        t.loading = true;
        t.phase = FeedPhase::Loading;
        Some((generation, tab, t.kind, ruid, room_id))
    })
    .flatten();
    let Some((generation, tab, kind, ruid, room_id)) = job else {
        return;
    };
    publish();
    let Some((rt, session)) = with_state(|s| (s.rt.clone(), s.session.clone())) else {
        return;
    };
    rt.spawn(async move {
        let sess = &session;
        let result = crate::retry::auto_retry(
            "贡献榜",
            true,
            |items: &Vec<LiveContributionRankItem>| items.is_empty(),
            || async move {
                let anon = sess.get().await;
                let Some(key) = anon.mixin_key.clone() else {
                    return Err(LoadError::from(NO_WBI_KEY));
                };
                let mut ctx = sess.context(&anon, api::LIVE_CONTRIBUTION_RANK);
                bili_api::defaults::LIVE_BASE_URL.clone_into(&mut ctx.base_url);
                let transport = ReqwestTransport::new(TransportConfig::default());
                let wts = chrono::Local::now().timestamp();
                Ok(bili_api::live::fetch_contribution_rank(
                    &transport,
                    &ctx,
                    ruid,
                    room_id,
                    FIRST_PAGE,
                    kind.kind(),
                    kind.switch_name(),
                    &key,
                    wts,
                )
                .await?)
            },
        )
        .await;
        let _ = slint::invoke_from_event_loop(move || loaded(generation, tab, result));
    });
}

fn loaded(generation: u64, tab: usize, result: Result<Vec<LiveContributionRankItem>, LoadError>) {
    let current = with_rank(|r| {
        if r.generation != generation {
            return None;
        }
        let t = r.tabs.get_mut(tab)?;
        t.loading = false;
        t.fetched = true;
        match result {
            Ok(items) => {
                t.items = items;
                t.phase = FeedPhase::Ready;
                t.error.clear();
            }
            Err(e) => {
                // 基线 `Error` 只在刷新时替换页面：失败就丢掉旧列表、显示原因。
                t.items.clear();
                t.phase = FeedPhase::Error;
                t.error = e.message;
            }
        }
        Some(tab == r.current)
    })
    .flatten();
    if current == Some(true) {
        rebuild_rows();
    }
    if current.is_some() {
        publish();
    }
}

/// 按当前榜重摆列表，并取头像。
fn rebuild_rows() {
    let job = with_rank(|r| {
        let rows = r.rows.clone()?;
        let Some(t) = r.tabs.get(r.current) else {
            rows.clear();
            return None;
        };
        let list: Vec<LiveRankRow> = t
            .items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let (medal_name, medal_level, medal_bg, medal_fg) =
                    medal_parts(item.medal.as_ref());
                LiveRankRow {
                    rank: (i + 1).to_string().into(),
                    tone: tone(i),
                    name: item.name.clone().unwrap_or_default().into(),
                    face: Image::default(),
                    face_url: thumb(item.face.as_deref()).into(),
                    medal_name: medal_name.into(),
                    medal_level: medal_level.into(),
                    medal_bg,
                    medal_fg,
                    score: score_text(t.kind, item.score).into(),
                }
            })
            .collect();
        let urls: Vec<String> = list.iter().map(|row| row.face_url.to_string()).collect();
        rows.set_vec(list);
        Some((r.generation, urls))
    })
    .flatten();
    let Some((generation, urls)) = job else {
        return;
    };
    for (row, url) in urls.into_iter().enumerate() {
        fetch_face(generation, row, url);
    }
}

fn fetch_face(generation: u64, row: usize, url: String) {
    if url.is_empty() {
        return;
    }
    let Some((rt, covers)) = with_state(|s| (s.rt.clone(), s.covers.clone())) else {
        return;
    };
    if let Some(px) = covers.cached(&url) {
        paint_face(generation, row, &url, Image::from_rgba8(px));
        return;
    }
    rt.spawn(async move {
        let Some(px) = covers.load(&url).await else {
            return;
        };
        let _ = slint::invoke_from_event_loop(move || {
            paint_face(generation, row, &url, Image::from_rgba8(px));
        });
    });
}

fn paint_face(generation: u64, row: usize, url: &str, image: Image) {
    with_rank(|r| {
        if r.generation != generation {
            return;
        }
        let Some(rows) = &r.rows else { return };
        if let Some(mut data) = rows.row_data(row)
            && data.face_url.as_str() == url
        {
            data.face = image;
            rows.set_row_data(row, data);
        }
    });
}

fn publish() {
    let Some(app) = window() else { return };
    let Some((current, phase, error, token)) = with_rank(|r| {
        let (phase, error) = r
            .tabs
            .get(r.current)
            .map_or((FeedPhase::Loading, String::new()), |t| {
                (t.phase, t.error.clone())
            });
        (r.current, phase, error, r.scroll_token)
    }) else {
        return;
    };
    let g = app.global::<LiveRank>();
    g.set_current(i32::try_from(current).unwrap_or(0));
    g.set_phase(phase);
    g.set_error(error.into());
    g.set_scroll_token(token);
}

/// 点一行进那人的空间（基线 `/member?mid=${item.uid}`）。
fn clicked(i: usize) {
    let mid = with_rank(|r| {
        r.tabs
            .get(r.current)
            .and_then(|t| t.items.get(i))
            .and_then(|item| item.uid)
    })
    .flatten();
    if let Some(mid) = mid {
        crate::nav::open_space(mid);
    }
}

/// 调试（`KK_NAV`）：处理了返回真。
pub(super) fn debug_run(action: &str) -> bool {
    if action == "live-rank" {
        open();
    } else if action == "live-rank-close" {
        close();
    } else if let Some(n) = action
        .strip_prefix("live-rank-tab=")
        .and_then(|n| n.parse().ok())
    {
        select(n);
    } else if let Some(n) = action
        .strip_prefix("live-rank-open=")
        .and_then(|n| n.parse().ok())
    {
        clicked(n);
    } else {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_top_three_get_medal_colors() {
        assert_eq!((0..5).map(tone).collect::<Vec<_>>(), [0, 1, 2, 3, 3]);
    }

    #[test]
    fn score_shows_only_on_the_online_rank() {
        assert_eq!(score_text(LiveContributionRankType::Online, Some(42)), "42");
        assert_eq!(score_text(LiveContributionRankType::Online, None), "");
        assert_eq!(score_text(LiveContributionRankType::Daily, Some(42)), "");
    }
}
