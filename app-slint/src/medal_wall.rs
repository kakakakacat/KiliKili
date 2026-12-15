//! 粉丝勋章墙弹框（#467，EPIC #352 模块 6）。
//!
//! 对应基线 `MedalWall` 与 `MemberPage._showLiveMedalWall`：点空间页头部的
//! 直播勋章弹出。接口 `bili_api::live::fetch_medal_wall`，直播中 / 佩戴中 /
//! 认证角标 / 点了去哪在 `bili_domain::space_rank`；这里只管取、缓存与摆放。
//!
//! - 基线先转圈、取到再弹框；这里先弹框显示「加载中…」，取到再填。失败时
//!   关框、轻提示原因（基线 `res.toast()`）。
//! - 取到的按 mid 缓存（基线缓存在那一页上），再点不重新请求。
//! - 点一行：直播中按 `link` 进直播间（#577），否则进勋章主播的空间；
//!   直播中时点头像进空间。跳走时关框（基线框留在原页上，返回时还在）。
//!
//! 调试：`KK_NAV=…:space=<mid>,…:space-medal`（`-open=n`、`-avatar=n`、`-close`）。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::image_url;
use bili_domain::live::{LiveMedalWall, LiveMedalWallItem};
use bili_domain::space_rank::{self, MedalWallOpen};
use slint::{Color, ComponentHandle, Image, Weak};
use tokio::runtime::Handle;

use crate::covers::Covers;
use crate::retry::LoadError;
use crate::session::Session;
use crate::slots::SlotList;
use crate::{AppWindow, MedalWallRow, SpaceMedalWall};

/// 记住最近几个人的勋章墙。
const CACHE: usize = 8;

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    cache: Vec<(i64, LiveMedalWall)>,
    /// 正摆着（或正在取）谁的；0 为关着。
    current: i64,
    generation: u64,
    /// 勋章墙的行（#938 虚拟化，见 [`crate::space::grid_slots`]）。
    rows: Rc<SlotList<MedalWallRow>>,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let weak = app.as_weak();
    let rows = crate::space::grid_slots(move |extent| {
        if let Some(app) = weak.upgrade() {
            app.global::<SpaceMedalWall>().set_slot_extent(extent);
        }
    });
    let ui = app.global::<SpaceMedalWall>();
    ui.set_items(rows.source());
    ui.set_slots(rows.rows(0));
    ui.set_spots(rows.spots(0));
    // 不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    ui.on_arrange({
        let rows = rows.clone();
        move |view, fresh| rows.arrange(&view, fresh)
    });
    ui.on_close(close);
    ui.on_clicked(|i| clicked(i, false));
    ui.on_avatar(|i| clicked(i, true));
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        cache: Vec::new(),
        current: 0,
        generation: 0,
        rows,
    }));
}

/// 弹框开着（返回键先关它）。
pub fn is_open() -> bool {
    with_state(|s| s.current != 0).unwrap_or(false)
}

pub fn close() {
    with_state(|s| {
        s.current = 0;
        s.generation += 1;
        if let Some(app) = s.window.upgrade() {
            app.global::<SpaceMedalWall>().set_shown(false);
        }
    });
}

/// 空间页头部的勋章：当前摆着的那个人。
pub fn open_current() {
    if let Some(e) = crate::space::rank_entry() {
        open(e.mid);
    }
}

/// 弹出 `mid` 的勋章墙。
pub fn open(mid: i64) {
    let job = with_state(|s| {
        s.current = mid;
        s.generation += 1;
        let app = s.window.upgrade()?;
        let ui = app.global::<SpaceMedalWall>();
        ui.set_shown(true);
        if let Some(wall) = s
            .cache
            .iter()
            .find(|(m, _)| *m == mid)
            .map(|(_, w)| w.clone())
        {
            show(s, &wall);
            return None;
        }
        ui.set_loading(true);
        Some((s.generation, s.rt.clone(), s.session.clone()))
    })
    .flatten();
    let Some((generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let anon = session.get().await;
        let mut ctx = session.context(&anon, crate::session::api::LIVE_MEDAL_WALL);
        bili_api::defaults::LIVE_BASE_URL.clone_into(&mut ctx.base_url);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result: Result<LiveMedalWall, LoadError> =
            bili_api::live::fetch_medal_wall(&transport, &ctx, mid)
                .await
                .map_err(Into::into);
        let _ = slint::invoke_from_event_loop(move || loaded(mid, generation, result));
    });
}

fn loaded(mid: i64, generation: u64, result: Result<LiveMedalWall, LoadError>) {
    let failed = with_state(|s| {
        if s.generation != generation || s.current != mid {
            return None;
        }
        match result {
            Ok(wall) => {
                s.cache.retain(|(m, _)| *m != mid);
                s.cache.push((mid, wall.clone()));
                if s.cache.len() > CACHE {
                    s.cache.remove(0);
                }
                show(s, &wall);
                None
            }
            Err(e) => Some(e.message),
        }
    })
    .flatten();
    if let Some(message) = failed {
        eprintln!("[medal_wall] 取 {mid} 的勋章墙失败：{message}");
        close();
        if let Some(app) = with_state(|s| s.window.upgrade()).flatten() {
            crate::toast::show(&app, &message, false);
        }
    }
}

fn thumb(url: Option<&str>) -> String {
    url.filter(|u| !u.is_empty())
        .map(|u| image_url::thumbnail(u, image_url::DEFAULT_QUALITY))
        .unwrap_or_default()
}

/// 勋章底色 `#RRGGBBAA`（基线 `parseMedalColor`）；六位按不透明。
pub(crate) fn medal_bg(text: &str) -> Option<Color> {
    let hex = text.trim().strip_prefix('#')?;
    let v = u32::from_str_radix(hex, 16).ok()?;
    match hex.len() {
        8 => {
            let [r, g, b, a] = v.to_be_bytes();
            Some(Color::from_argb_u8(a, r, g, b))
        }
        6 => {
            let [_, r, g, b] = v.to_be_bytes();
            Some(Color::from_rgb_u8(r, g, b))
        }
        _ => None,
    }
}

/// 勋章字色 `#RRGGBB`（基线 `parseColor`，补不透明）。
pub(crate) fn medal_fg(text: &str) -> Option<Color> {
    let hex = text.trim().strip_prefix('#')?;
    let v = u32::from_str_radix(hex, 16).ok()?;
    let [_, r, g, b] = v.to_be_bytes();
    Some(Color::from_rgb_u8(r, g, b))
}

fn row(item: &LiveMedalWallItem, theme: &crate::Theme) -> MedalWallRow {
    let medal = item.medal.as_ref();
    MedalWallRow {
        name: item.target_name.clone().unwrap_or_default().into(),
        face: Image::default(),
        face_url: thumb(item.target_icon.as_deref()).into(),
        verify: space_rank::medal_wall_official_type(item)
            .and_then(|t| i32::try_from(t).ok())
            .unwrap_or(-1),
        living: space_rank::medal_wall_living(item),
        wearing: space_rank::medal_wall_wearing(item),
        medal_name: medal
            .and_then(|m| m.name.clone())
            .unwrap_or_default()
            .into(),
        medal_level: medal
            .and_then(|m| m.level)
            .map(|l| l.to_string())
            .unwrap_or_default()
            .into(),
        medal_bg: medal
            .and_then(|m| m.color_start.as_deref())
            .and_then(medal_bg)
            .unwrap_or_else(|| theme.get_secondary_container()),
        medal_fg: medal
            .and_then(|m| m.color_text.as_deref())
            .and_then(medal_fg)
            .unwrap_or_else(|| theme.get_on_secondary_container()),
    }
}

fn show(s: &State, wall: &LiveMedalWall) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<SpaceMedalWall>();
    let theme = app.global::<crate::Theme>();
    ui.set_loading(false);
    ui.set_name(wall.name.clone().unwrap_or_default().into());
    ui.set_count(wall.count.unwrap_or(0).to_string().into());
    ui.set_icon(Image::default());
    let rows: Vec<MedalWallRow> = wall.list.iter().map(|i| row(i, &theme)).collect();
    let urls: Vec<String> = rows.iter().map(|r| r.face_url.to_string()).collect();
    s.rows.set_vec(rows);
    let generation = s.generation;
    let icon = thumb(wall.icon.as_deref());
    let jobs = std::iter::once((None, icon))
        .chain(urls.into_iter().enumerate().map(|(i, u)| (Some(i), u)));
    for (row, url) in jobs {
        if url.is_empty() {
            continue;
        }
        if let Some(px) = s.covers.cached(&url) {
            put(s, row, &url, Image::from_rgba8(px));
            continue;
        }
        let covers = s.covers.clone();
        s.rt.spawn(async move {
            if let Some(px) = covers.load(&url).await {
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| {
                        if s.generation == generation {
                            put(s, row, &url, Image::from_rgba8(px));
                        }
                    });
                });
            }
        });
    }
}

/// 图回来：`row` 为 `None` 是墙主头像。
fn put(s: &State, row: Option<usize>, url: &str, image: Image) {
    match row {
        None => {
            if let Some(app) = s.window.upgrade() {
                app.global::<SpaceMedalWall>().set_icon(image);
            }
        }
        Some(row) => {
            if let Some(mut r) = s.rows.row_data(row)
                && r.face_url.as_str() == url
            {
                r.face = image;
                s.rows.set_row_data(row, r);
            }
        }
    }
}

/// 点第 `i` 行（`avatar` 为点头像）。
fn clicked(i: i32, avatar: bool) {
    let item = with_state(|s| {
        let wall = s.cache.iter().find(|(m, _)| *m == s.current)?;
        wall.1.list.get(usize::try_from(i).ok()?).cloned()
    })
    .flatten();
    let Some(item) = item else {
        return;
    };
    let go = if avatar {
        space_rank::medal_wall_avatar_open(&item)
    } else {
        space_rank::medal_wall_open(&item)
    };
    match go {
        MedalWallOpen::Space(mid) => {
            close();
            crate::nav::open_space(mid);
        }
        // 基线 `PiliScheme.routePushFromUrl(link)`。
        MedalWallOpen::Link(link) => {
            close();
            crate::link::push_from_url(&link);
        }
        MedalWallOpen::None => {}
    }
}

/// `KK_NAV` 的 `space-medal…`（`rest` 是去掉 `-medal` 之后的部分）：空串弹出
/// 当前空间的勋章墙，`-open=n` / `-avatar=n` 点第 n 行 / 它的头像，`-close` 关。
pub fn debug_run(rest: &str) -> bool {
    let num = |p: &str| rest.strip_prefix(p).and_then(|n| n.parse::<i32>().ok());
    if rest.is_empty() {
        open_current();
    } else if let Some(n) = num("-open=") {
        clicked(n, false);
    } else if let Some(n) = num("-avatar=") {
        clicked(n, true);
    } else if rest == "-close" {
        close();
    } else {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn medal_colors_parse_like_the_baseline() {
        assert_eq!(
            medal_bg("#5762A799"),
            Some(Color::from_argb_u8(0x99, 0x57, 0x62, 0xa7))
        );
        assert_eq!(
            medal_bg("#FF6699"),
            Some(Color::from_rgb_u8(0xff, 0x66, 0x99))
        );
        assert_eq!(medal_fg("#FFFFFF"), Some(Color::from_rgb_u8(255, 255, 255)));
        assert_eq!(medal_bg("oops"), None);
    }
}
