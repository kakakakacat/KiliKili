//! 播放器底栏的上一集 / 下一集与选集面板（#400）。
//!
//! 基线（`PLVideoPlayer.buildBottomControl`）：有分 P、合集或播放全部
//! 时，底栏播放键旁有上一集 / 下一集，右边有选集按钮；按钮调
//! `UgcIntroController.prevPlay/nextPlay`，换不了时提示「已经是第一集了」/
//! 「已经是最后一集了」。选集按钮打开的列表：播放全部且不是分 P 时是播放列表，
//! 否则有合集时是合集，再否则是分 P。
//!
//! 下一集 / 上一集是谁（分 P → 播放全部 → 合集，按「播放顺序」决定到头时怎么
//! 办）全在 `bili_domain::play_queue::next_episode/prev_episode`；这里把三层的
//! cid 交进去，按结果换集。按钮的亮暗也用同一判定（结果是「不动」就暗），
//! 暗的照样能点，点了给基线那句提示。
//!
//! 播完自动接下一集（`play_all::on_ended`）同样走 [`next`]。
//!
//! 调试：`KK_NAV=…:episode-prev`、`episode-next`、`episode-panel`、`episode-pick=n`、
//! `episode-close`。

use bili_domain::play_queue::{self, EpisodeAction, EpisodeLevel, EpisodeLevels};
use slint::{ComponentHandle, Image, Model, Weak};
use std::cell::RefCell;
use std::rc::Rc;

use crate::detail::EpisodeContext;
use crate::play_all::ListView;
use crate::slots::SlotList;
use crate::{AppWindow, EpisodeRow, Episodes};

/// 选集面板的行高，与 episodes.slint 的 `EpisodeList.row-h` 一致（#969 带封面后
/// 从 52 加到 64）。
const ROW: f32 = 64.;

struct State {
    window: Weak<AppWindow>,
    /// 面板列表的数据与槽位（#938，只摆可见区附近那几行）。
    rows: Rc<SlotList<EpisodeRow>>,
    /// 面板正摆着哪一层（点选时按它换集）。
    panel: Option<EpisodeLevel>,
    panel_identity: Option<String>,
    /// 面板各行的封面候选（#969），与 `rows` 同序；按可见区取，取过的记在
    /// `asked`，来回滑不重复发请求。
    covers: Vec<Vec<String>>,
    asked: Vec<bool>,
    /// 已经排了一次刷新、还没跑。
    scheduled: bool,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow) {
    let ui = app.global::<Episodes>();
    let weak = app.as_weak();
    let rows = Rc::new(SlotList::new(
        virtual_list::Config {
            sizing: virtual_list::Sizing::Fixed(ROW),
            lanes: 1,
            spacing: 0.,
            cross_spacing: 0.,
            overscan: 4. * ROW,
        },
        1,
        |_: &EpisodeRow| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                app.global::<Episodes>().set_extent(extent);
            }
        },
    ));
    ui.set_rows(rows.source());
    ui.set_slots(rows.rows(0));
    ui.set_spots(rows.spots(0));
    // 不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    let list = rows.clone();
    ui.on_arrange(move |view, fresh| {
        let distance = list.arrange(&view, fresh);
        // 摆完再取可见行的封面（#969）：推到下一轮，这里可能正在界面建槽位的途中。
        if let Some((first, last)) = shown_range(&list) {
            let _ = slint::invoke_from_event_loop(move || load_covers(first, last));
        }
        distance
    });
    ui.on_prev(|| prev(true));
    ui.on_next(|| next(true));
    ui.on_open_panel(open_panel);
    ui.on_pick(pick);
    STATE.set(Some(State {
        window: app.as_weak(),
        rows,
        panel: None,
        panel_identity: None,
        covers: Vec::new(),
        asked: Vec::new(),
        scheduled: false,
    }));
}

/// 面板里正摆着的第一、最后一行。
fn shown_range(list: &SlotList<EpisodeRow>) -> Option<(i64, i64)> {
    list.spots(0)
        .iter()
        .filter(|s| s.index >= 0)
        .map(|s| i64::from(s.index))
        .fold(None, |range, i| match range {
            None => Some((i, i)),
            Some((a, b)) => Some((a.min(i), b.max(i))),
        })
}

/// 可见第 `first`～`last` 行时，把附近还没取的封面取上（同详情页横条，范围规则
/// 在 `bili_core::strip_cover::rows_to_load`）。
fn load_covers(first: i64, last: i64) {
    let pending = with_state(|s| {
        let mut pending = Vec::new();
        for row in bili_core::strip_cover::rows_to_load(s.covers.len(), first, last) {
            if s.asked[row] {
                continue;
            }
            s.asked[row] = true;
            let urls = s.covers[row].clone();
            if !urls.is_empty() {
                pending.push((row, urls));
            }
        }
        pending
    })
    .unwrap_or_default();
    for (row, urls) in pending {
        let key = urls[0].clone();
        crate::detail::fetch_cover(urls, move |px| {
            let Some(list) = with_state(|s| s.rows.clone()) else {
                return;
            };
            // 取回来时面板可能已换了一批（换层、换视频）：按第一候选地址核对。
            if let Some(mut r) = list.row_data(row)
                && r.cover_url.as_str() == key
            {
                r.cover = Image::from_rgba8(px);
                list.set_row_data(row, r);
            }
        });
    }
}

/// 详情页 / 播放列表 / 播放顺序变了：下一轮事件循环重算按钮状态。推迟是为了
/// 不在详情页、播放全部各自借着状态时重入（这几处都在 `with_state` 里调）。
pub fn schedule() {
    let first = with_state(|s| !std::mem::replace(&mut s.scheduled, true)).unwrap_or(false);
    if first {
        let _ = slint::invoke_from_event_loop(refresh);
    }
}

/// 换集要的全部：详情页的分 P / 合集、当前这条所在的播放列表、三层 cid。
struct Context {
    detail: EpisodeContext,
    list: Option<ListView>,
    levels: EpisodeLevels,
}

fn context() -> Option<Context> {
    let detail = crate::detail::episode_context()?;
    let list = crate::play_all::list_view(&detail.bvid);
    let levels = EpisodeLevels {
        parts: detail.parts.clone(),
        play_all: list
            .as_ref()
            .map(|l| l.items.iter().map(|(c, _)| *c).collect()),
        season: detail
            .season
            .as_ref()
            .map(|l| l.iter().map(|(c, _)| *c).collect()),
    };
    Some(Context {
        detail,
        list,
        levels,
    })
}

impl Context {
    fn has_parts(&self) -> bool {
        self.detail.parts.len() > 1
    }

    /// 基线 `anySeason`（UGC 部分）：有分 P、合集或播放全部才出这几个按钮。
    fn any(&self) -> bool {
        self.has_parts() || self.detail.season.is_some() || self.list.is_some()
    }

    /// 选集按钮打开哪一层（基线：播放全部且不是分 P → 播放列表；否则合集
    /// 优先于分 P）。
    fn panel_level(&self) -> Option<EpisodeLevel> {
        if self.list.is_some() && !self.has_parts() {
            Some(EpisodeLevel::PlayAll)
        } else if self.detail.season.is_some() {
            Some(EpisodeLevel::Season)
        } else if self.has_parts() {
            Some(EpisodeLevel::Parts)
        } else {
            None
        }
    }

    fn next_step(&self) -> play_queue::EpisodeStep {
        play_queue::next_episode(
            &self.levels,
            self.detail.current_cid,
            self.detail.season_cid,
            crate::play_all::repeat(),
            self.detail.first_related.is_some(),
        )
    }

    fn prev_action(&self) -> EpisodeAction {
        play_queue::prev_episode(
            &self.levels,
            self.detail.current_cid,
            self.detail.season_cid,
            crate::play_all::repeat(),
        )
    }
}

fn refresh() {
    let window = with_state(|s| {
        s.scheduled = false;
        s.window.clone()
    });
    let Some(app) = window.and_then(|w| w.upgrade()) else {
        return;
    };
    let ui = app.global::<Episodes>();
    // 离线播放（#652）：上一集 / 下一集按离线列表（基线 file 源总出这两个
    // 按钮），选集面板不出（基线点了什么也不做）。
    let offline = crate::download::play::neighbors();
    ui.set_offline(offline.is_some());
    if let Some((has_prev, has_next)) = offline {
        ui.set_shown(true);
        ui.set_has_prev(has_prev);
        ui.set_has_next(has_next);
        ui.set_panel_open(false);
        return;
    }
    let ctx = context().filter(Context::any);
    ui.set_shown(ctx.is_some());
    ui.set_has_prev(
        ctx.as_ref()
            .is_some_and(|c| c.prev_action() != EpisodeAction::Stay),
    );
    ui.set_has_next(
        ctx.as_ref()
            .is_some_and(|c| c.next_step().action != EpisodeAction::Stay),
    );
    // 面板开着时跟着换集更新高亮（列表本身也可能翻了页）。
    if ui.get_panel_open() {
        match ctx {
            Some(c) => fill_panel(&app, &c),
            None => ui.set_panel_open(false),
        }
    }
}

fn toast(text: &str) {
    let window = with_state(|s| s.window.clone());
    if let Some(app) = window.and_then(|w| w.upgrade()) {
        crate::toast::show(&app, text, false);
    }
}

/// 上一集（基线 `prevPlay`）。`manual`：点按钮时换不了要提示。
pub fn prev(manual: bool) {
    if crate::download::play::active() {
        crate::download::play::prev(manual);
        return;
    }
    let Some(ctx) = context() else { return };
    let action = ctx.prev_action();
    eprintln!("[episodes] 上一集 → {action:?}");
    if !apply(&ctx, action) && manual {
        toast("已经是第一集了");
    }
}

/// 下一集（基线 `nextPlay`）。
pub fn next(manual: bool) {
    advance(manual);
}

/// 同 [`next`]，返回是否真的换了（或重播了）。播完自动连播走这里（`manual`
/// 为假），换不了时播放区显示「已播放结束」（#864）。
pub fn advance(manual: bool) -> bool {
    if crate::download::play::active() {
        return crate::download::play::next(manual);
    }
    let Some(ctx) = context() else { return false };
    let step = ctx.next_step();
    eprintln!("[episodes] 下一集 → {step:?}");
    if step.load_more {
        crate::play_all::load_more();
    }
    let moved = apply(&ctx, step.action);
    if !moved && manual {
        toast("已经是最后一集了");
    }
    moved
}

/// 按判定换集；什么都没做时返回假。
fn apply(ctx: &Context, action: EpisodeAction) -> bool {
    match action {
        EpisodeAction::Stay => false,
        EpisodeAction::Replay => {
            crate::detail::replay();
            true
        }
        EpisodeAction::PlayRelated => match &ctx.detail.first_related {
            Some(bvid) => {
                crate::nav::replace_video(bvid);
                true
            }
            None => false,
        },
        EpisodeAction::Play { level, index } => play_at(ctx, level, index),
    }
}

fn play_at(ctx: &Context, level: EpisodeLevel, index: usize) -> bool {
    let bvid = match level {
        EpisodeLevel::Parts => {
            if index >= ctx.detail.parts.len() {
                return false;
            }
            crate::detail::select_part(i32::try_from(index).unwrap_or(0));
            return true;
        }
        EpisodeLevel::PlayAll => ctx
            .list
            .as_ref()
            .and_then(|l| l.items.get(index))
            .map(|(_, b)| b.clone()),
        EpisodeLevel::Season => ctx
            .detail
            .season
            .as_ref()
            .and_then(|l| l.get(index))
            .map(|(_, b)| b.clone()),
    };
    match bvid.filter(|b| !b.is_empty()) {
        Some(b) if b != ctx.detail.bvid => {
            crate::nav::replace_video(&b);
            true
        }
        _ => false,
    }
}

fn row(title: &str, sub: &str, covers: Option<&Vec<String>>) -> EpisodeRow {
    EpisodeRow {
        title: title.into(),
        sub: sub.into(),
        cover: Image::default(),
        cover_url: covers
            .and_then(|c| c.first())
            .cloned()
            .unwrap_or_default()
            .into(),
    }
}

fn fill_panel(app: &AppWindow, ctx: &Context) {
    let ui = app.global::<Episodes>();
    let level = ctx.panel_level();
    let (title, rows, covers, current) = match level {
        Some(EpisodeLevel::PlayAll) => {
            let l = ctx.list.as_ref();
            (
                l.map(|l| l.title.clone()).unwrap_or_default(),
                l.map(|l| {
                    l.rows
                        .iter()
                        .enumerate()
                        .map(|(i, r)| row(r.title.as_str(), r.sub.as_str(), l.covers.get(i)))
                        .collect()
                })
                .unwrap_or_default(),
                l.map(|l| l.covers.clone()).unwrap_or_default(),
                l.map(|l| l.current),
            )
        }
        Some(EpisodeLevel::Season) => (
            ctx.detail.season_title.clone(),
            ctx.detail
                .season_rows
                .iter()
                .enumerate()
                .map(|(i, (t, d))| row(t, d, ctx.detail.season_covers.get(i)))
                .collect(),
            ctx.detail.season_covers.clone(),
            ctx.detail.season_current,
        ),
        Some(EpisodeLevel::Parts) => (
            "视频选集".to_owned(),
            ctx.detail
                .part_rows
                .iter()
                .enumerate()
                .map(|(i, (t, d))| row(t, d, ctx.detail.part_covers.get(i)))
                .collect(),
            ctx.detail.part_covers.clone(),
            Some(ctx.detail.current_part),
        ),
        None => (String::new(), Vec::new(), Vec::new(), None),
    };
    let mut rows: Vec<EpisodeRow> = rows;
    let count = rows.len();
    ui.set_panel_title(format!("{title}（{count}）").into());
    // 面板开着时换集也会整批重填：同一位置还是同一张图的，把已贴上的封面接过来，
    // 免得闪一下占位底色；其余的按可见区重新取。
    let mut covers = covers;
    covers.resize(count, Vec::new());
    let list = with_state(|s| s.rows.clone());
    let mut asked = vec![false; count];
    if let Some(list) = &list {
        for (i, r) in rows.iter_mut().enumerate() {
            if let Some(old) = list.row_data(i)
                && !r.cover_url.is_empty()
                && old.cover_url == r.cover_url
                && old.cover.size().width > 0
            {
                r.cover = old.cover;
                asked[i] = true;
            }
        }
    }
    with_state(|s| {
        s.asked = asked;
        s.covers = covers;
    });
    if let Some(list) = list {
        list.set_vec(rows);
    }
    ui.set_current(current.and_then(|i| i32::try_from(i).ok()).unwrap_or(-1));
    let identity = match level {
        Some(EpisodeLevel::PlayAll) => ctx.list.as_ref().and_then(|l| l.items.first()),
        Some(EpisodeLevel::Season) => ctx.detail.season.as_ref().and_then(|l| l.first()),
        _ => None,
    }
    .map_or_else(|| ctx.detail.bvid.clone(), |(_, bvid)| bvid.clone());
    let changed = with_state(|s| {
        let changed = s.panel != level || s.panel_identity.as_ref() != Some(&identity);
        s.panel = level;
        s.panel_identity = Some(identity);
        changed
    })
    .unwrap_or(false);
    if changed {
        ui.set_saved_scroll_y(1.0);
    }
}

fn open_panel() {
    let window = with_state(|s| s.window.clone());
    let Some(app) = window.and_then(|w| w.upgrade()) else {
        return;
    };
    let Some(ctx) = context().filter(Context::any) else {
        return;
    };
    fill_panel(&app, &ctx);
    let ui = app.global::<Episodes>();
    ui.set_panel_open(true);
}

/// 返回键先关选集，保留其列表位置。
pub fn close_panel() -> bool {
    let window = with_state(|s| s.window.clone());
    let Some(app) = window.and_then(|w| w.upgrade()) else {
        return false;
    };
    let ui = app.global::<Episodes>();
    if !ui.get_panel_open() {
        return false;
    }
    ui.set_panel_open(false);
    true
}

/// 面板里点了第 `i` 条：原地换过去（基线 `onChangeEpisode`），关掉面板。
fn pick(i: i32) {
    let Some(level) = with_state(|s| s.panel).flatten() else {
        return;
    };
    let Some(index) = usize::try_from(i).ok() else {
        return;
    };
    if let Some(ctx) = context() {
        play_at(&ctx, level, index);
    }
    let window = with_state(|s| s.window.clone());
    if let Some(app) = window.and_then(|w| w.upgrade()) {
        app.global::<Episodes>().set_panel_open(false);
    }
}

/// 调试（`KK_NAV`）：`-prev`、`-next`、`-panel`、`-pick=n`、`-close`。
pub fn debug_run(rest: &str) {
    match rest {
        "-prev" => prev(true),
        "-next" => next(true),
        "-panel" => open_panel(),
        "-close" => {
            let window = with_state(|s| s.window.clone());
            if let Some(app) = window.and_then(|w| w.upgrade()) {
                app.global::<Episodes>().set_panel_open(false);
            }
        }
        _ => {
            if let Some(n) = rest.strip_prefix("-pick=").and_then(|n| n.parse().ok()) {
                pick(n);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(parts: usize, season: bool, play_all: bool) -> Context {
        let detail = EpisodeContext {
            bvid: "BV1".to_owned(),
            parts: (1..=parts)
                .map(|c| Some(i64::try_from(c).unwrap_or(0)))
                .collect(),
            season: season.then(|| vec![(Some(1), "BV1".to_owned())]),
            part_rows: Vec::new(),
            part_covers: Vec::new(),
            season_covers: Vec::new(),
            current_part: 0,
            season_rows: Vec::new(),
            season_current: None,
            season_title: String::new(),
            current_cid: 1,
            season_cid: Some(1),
            first_related: None,
        };
        let list = play_all.then(|| ListView {
            title: String::new(),
            items: vec![(Some(1), "BV1".to_owned())],
            rows: Vec::new(),
            covers: Vec::new(),
            current: 0,
        });
        Context {
            detail,
            list,
            levels: EpisodeLevels::default(),
        }
    }

    #[test]
    fn buttons_need_parts_season_or_play_all() {
        assert!(!ctx(1, false, false).any());
        assert!(ctx(2, false, false).any());
        assert!(ctx(1, true, false).any());
        assert!(ctx(1, false, true).any());
    }

    #[test]
    fn panel_follows_baseline_priority() {
        assert_eq!(
            ctx(1, true, true).panel_level(),
            Some(EpisodeLevel::PlayAll)
        );
        assert_eq!(ctx(2, true, true).panel_level(), Some(EpisodeLevel::Season));
        assert_eq!(
            ctx(2, true, false).panel_level(),
            Some(EpisodeLevel::Season)
        );
        assert_eq!(
            ctx(2, false, false).panel_level(),
            Some(EpisodeLevel::Parts)
        );
        assert_eq!(ctx(1, false, false).panel_level(), None);
    }
}
