//! 登录设备与三张日志表（#412，EPIC #350 模块 4）。
//!
//! 对应基线 `v0.1.0:lib/pages/login_devices/`（已登录设备）与
//! `v0.1.0:lib/pages/log_table/` + `login_log` / `coin_log` / `exp_log` 三个
//! controller。接口与解析都在 Rust（`bili_api::login::fetch_login_devices`、
//! `bili_api::user::fetch_{login,coin,exp}_log`），返回的字段全是服务端排好版
//! 的展示串，这里只把它们摆进界面。
//!
//! - **账号**：登录设备与基线 `RustLogin.loginDevices` 一样固定用主账号，请求发往
//!   passport（基线 `HttpString.passBaseUrl`），`access_key` 也取主账号的；三张
//!   日志按接口表选账号（基线 `RustUser._context(path: Api.coinLog)`，落在主账号
//!   槽位，测试钉在 `session.rs`）。
//! - **未登录**：选不到账号就不发请求，直接显示「账号未登录」——基线会照发、
//!   等服务端回 `-101` 再显示同一句话，结果一样，少一次请求。登录失效（`-101`）
//!   时除了页面上的错误文案，还经 [`crate::login::note_error_code`] 弹统一提示。
//! - **表头与列宽**：照基线各 controller 的 `header` / `getFlexAndText`，
//!   是展示，留在宿主。登录记录第二列基线写成了「变化」（上游笔误），这里
//!   写「IP」。
//!
//! 调试：`KK_NAV=…:devices` 打开登录设备页，`KK_NAV=…:log=n`（0 登录记录、
//! 1 硬币记录、2 经验记录）打开日志页。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::error::DomainError;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::session::{Session, api};
use crate::slots::SlotList;
use crate::{AppWindow, DeviceRow, FeedPhase, LogRow, SlotExtent, UserLogs};

/// 登录设备页的页号（`app.slint` 的 `page`）。日志表格页是 9，三种日志
/// 共用一页、换数据源，由 `app.slint` 的 `open-log` 打开。
pub const DEVICES_PAGE: i32 = 8;

/// 没有账号可用时的文案，同服务端 `-101` 的 message。
const NOT_LOGGED_IN: &str = "账号未登录";

/// 三种日志。顺序即 `UserLogs.open-log(n)` 的 `n`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LogKind {
    Login,
    Coin,
    Exp,
}

/// 一张日志表的外观：标题、三列表头与列宽比例（基线 `Expanded.flex`）。
struct TableSpec {
    title: &'static str,
    headers: [&'static str; 3],
    flex: [i32; 3],
}

impl LogKind {
    fn from_index(n: i32) -> Option<Self> {
        match n {
            0 => Some(Self::Login),
            1 => Some(Self::Coin),
            2 => Some(Self::Exp),
            _ => None,
        }
    }

    /// 照基线各 controller 的 `title` / `header` / `getFlexAndText`。
    fn spec(self) -> TableSpec {
        match self {
            Self::Login => TableSpec {
                title: "登录记录",
                // 基线写成「时间 / 变化 / 地理位置」，第二列其实是 IP。
                headers: ["时间", "IP", "地理位置"],
                flex: [3, 2, 3],
            },
            Self::Coin => TableSpec {
                title: "硬币记录",
                headers: ["时间", "变化", "原因"],
                flex: [3, 1, 4],
            },
            Self::Exp => TableSpec {
                title: "经验记录",
                headers: ["时间", "变化", "原因"],
                flex: [2, 1, 2],
            },
        }
    }

    /// 接口串（选账号用）。
    fn api(self) -> &'static str {
        match self {
            Self::Login => api::LOGIN_LOG,
            Self::Coin => api::COIN_LOG,
            Self::Exp => api::EXP_LOG,
        }
    }
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    /// 每次打开 / 刷新加一：在飞的结果回来对不上就丢掉（连点两种日志时，
    /// 先发的那个晚回来不能盖住后一个）。
    generation: u64,
    /// 日志页当前是哪一种（刷新用）。
    kind: LogKind,
    /// 设备与日志行，界面只实例化可见区附近的几行（#938）。
    devices: Rc<SlotList<DeviceRow>>,
    rows: Rc<SlotList<LogRow>>,
}

/// 一行大约多高（设备两行字、日志一行字）；量到几行后改用平均值。
const DEVICE_ESTIMATE: f32 = 58.0;
const ROW_ESTIMATE: f32 = 33.0;
/// 可见区上下各多摆多远。
const OVERSCAN: f32 = 300.0;

fn slot_list<T: Clone + 'static>(
    app: &AppWindow,
    estimate: f32,
    publish: fn(&UserLogs<'_>, SlotExtent),
) -> Rc<SlotList<T>> {
    let weak = app.as_weak();
    Rc::new(SlotList::new(
        virtual_list::Config::measured(estimate, OVERSCAN),
        1,
        |_| 0,
        move |extent| {
            if let Some(app) = weak.upgrade() {
                publish(&app.global::<UserLogs>(), extent);
            }
        },
    ))
}

/// 收到的结果交给对应的列表（`deliver` 的回调里用：那时 STATE 已经放开）。
fn devices() -> Option<Rc<SlotList<DeviceRow>>> {
    with_state(|s| s.devices.clone())
}

fn log_rows() -> Option<Rc<SlotList<LogRow>>> {
    with_state(|s| s.rows.clone())
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, session: Arc<Session>) {
    let ui = app.global::<UserLogs>();
    ui.on_open_devices(load_devices);
    ui.on_open_log(|n| {
        if let Some(kind) = LogKind::from_index(n) {
            load_log(kind);
        }
    });
    ui.on_refresh_log(|| {
        if let Some(kind) = with_state(|s| s.kind) {
            load_log(kind);
        }
    });
    let devices = slot_list(app, DEVICE_ESTIMATE, |ui, e| ui.set_device_extent(e));
    let rows = slot_list(app, ROW_ESTIMATE, |ui, e| ui.set_row_extent(e));
    ui.set_devices(devices.source());
    ui.set_device_slots(devices.rows(0));
    ui.set_device_spots(devices.spots(0));
    ui.set_rows(rows.source());
    ui.set_row_slots(rows.rows(0));
    ui.set_row_spots(rows.spots(0));
    // 这两个不经 `with_state`：界面建槽位的途中就会调到，那时 STATE 可能正借着。
    {
        let (devices, rows) = (devices.clone(), rows.clone());
        ui.on_arrange(move |list, view, fresh| {
            if list == 0 {
                devices.arrange(&view, fresh)
            } else {
                rows.arrange(&view, fresh)
            }
        });
    }
    {
        let (devices, rows) = (devices.clone(), rows.clone());
        ui.on_sized(move |list, sized, fresh| {
            if list == 0 {
                devices.sized(&sized, fresh);
            } else {
                rows.sized(&sized, fresh);
            }
        });
    }
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        session,
        generation: 0,
        kind: LogKind::Login,
        devices,
        rows,
    }));
}

/// 开始一次加载：代数加一，返回新代数与运行时、会话。
fn begin() -> Option<(u64, Handle, Arc<Session>)> {
    with_state(|s| {
        s.generation += 1;
        (s.generation, s.rt.clone(), s.session.clone())
    })
}

/// 结果回到 UI 线程后，代数还对得上才交给 `f`。
fn deliver(generation: u64, f: impl FnOnce(&UserLogs<'_>) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        let app = with_state(|s| (s.generation == generation).then(|| s.window.upgrade()))
            .flatten()
            .flatten();
        if let Some(app) = app {
            f(&app.global::<UserLogs>());
        }
    });
}

/// 请求失败的文案；`-101` 顺带弹统一提示。
fn error_text(e: &DomainError) -> String {
    crate::login::note_error_code(e.code());
    e.detail().to_owned()
}

/// 已登录设备（`UserLogs.open-devices`）。
fn load_devices() {
    let Some((generation, rt, session)) = begin() else {
        return;
    };
    if let Some(app) = with_state(|s| s.window.upgrade()).flatten() {
        let ui = app.global::<UserLogs>();
        ui.set_device_phase(FeedPhase::Loading);
        ui.set_device_error("".into());
    }
    rt.spawn(async move {
        let result = fetch_devices(&session).await;
        deliver(generation, move |ui| match result {
            Ok(rows) => {
                if let Some(list) = devices() {
                    list.set_vec(rows);
                }
                ui.set_device_phase(FeedPhase::Ready);
            }
            Err(text) => {
                if let Some(list) = devices() {
                    list.clear();
                }
                ui.set_device_error(text.into());
                ui.set_device_phase(FeedPhase::Error);
            }
        });
    });
}

async fn fetch_devices(session: &Session) -> Result<Vec<DeviceRow>, String> {
    let main = session.main_account().ok_or(NOT_LOGGED_IN)?;
    // 基线的 `LoginContext`：主账号的 cookie / csrf / 账号头，发往 passport。
    let mut ctx = bili_api::account_request::web_context(&main).ok_or(NOT_LOGGED_IN)?;
    bili_api::defaults::PASSPORT_BASE_URL.clone_into(&mut ctx.base_url);
    let env = crate::login::login_env(session);
    let access_key = bili_api::account_request::access_key(Some(&main));
    let transport = ReqwestTransport::new(TransportConfig::default());
    let devices =
        bili_api::login::fetch_login_devices(&transport, &ctx, &env, access_key.as_deref())
            .await
            .map_err(|e| error_text(&e))?;
    Ok(devices
        .into_iter()
        .map(|d| DeviceRow {
            name: d.device_name.unwrap_or_default().into(),
            detail: device_detail(d.latest_login_at.as_deref(), d.source.as_deref()).into(),
            current: d.is_current_device,
        })
        .collect())
}

/// 设备行的副标题：最近登录时间与地点，空格隔开（基线
/// `'${item.latestLoginAt} ${item.source}'`，缺的那一项不写——基线会写出
/// 字面的 `null`）。
fn device_detail(latest_login_at: Option<&str>, source: Option<&str>) -> String {
    [latest_login_at, source]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// 打开一种日志（`UserLogs.open-log`）或刷新当前这种。
fn load_log(kind: LogKind) {
    let Some((generation, rt, session)) = begin() else {
        return;
    };
    let spec = kind.spec();
    if let Some(app) = with_state(|s| {
        s.kind = kind;
        s.window.upgrade()
    })
    .flatten()
    {
        let ui = app.global::<UserLogs>();
        ui.set_title(spec.title.into());
        ui.set_header(LogRow {
            a: spec.headers[0].into(),
            b: spec.headers[1].into(),
            c: spec.headers[2].into(),
        });
        ui.set_flex(ModelRc::new(VecModel::from(spec.flex.to_vec())));
        if let Some(list) = log_rows() {
            list.clear();
        }
        ui.set_log_error("".into());
        ui.set_log_phase(FeedPhase::Loading);
    }
    rt.spawn(async move {
        let result = fetch_log(&session, kind).await;
        deliver(generation, move |ui| match result {
            Ok(rows) => {
                if let Some(list) = log_rows() {
                    list.set_vec(rows);
                }
                ui.set_log_phase(FeedPhase::Ready);
            }
            Err(text) => {
                ui.set_log_error(text.into());
                ui.set_log_phase(FeedPhase::Error);
            }
        });
    });
}

async fn fetch_log(session: &Session, kind: LogKind) -> Result<Vec<LogRow>, String> {
    let account = session.account_for(kind.api()).ok_or(NOT_LOGGED_IN)?;
    let ctx = bili_api::account_request::web_context(&account).ok_or(NOT_LOGGED_IN)?;
    let transport = ReqwestTransport::new(TransportConfig::default());
    let row = |a: String, b: String, c: String| LogRow {
        a: SharedString::from(a),
        b: b.into(),
        c: c.into(),
    };
    match kind {
        LogKind::Login => bili_api::user::fetch_login_log(&transport, &ctx)
            .await
            .map(|items| {
                items
                    .into_iter()
                    .map(|i| row(i.time_at, i.ip, i.geo))
                    .collect()
            }),
        LogKind::Coin | LogKind::Exp => {
            let items = if kind == LogKind::Coin {
                bili_api::user::fetch_coin_log(&transport, &ctx).await
            } else {
                bili_api::user::fetch_exp_log(&transport, &ctx).await
            };
            items.map(|items| {
                items
                    .into_iter()
                    .map(|i| row(i.time, i.delta, i.reason))
                    .collect()
            })
        }
    }
    .map_err(|e| error_text(&e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_detail_skips_missing_parts() {
        assert_eq!(
            device_detail(Some("2026-11-30 12:00"), Some("上海")),
            "2026-11-30 12:00 上海"
        );
        assert_eq!(device_detail(None, Some("上海")), "上海");
        assert_eq!(device_detail(Some(""), None), "");
    }

    #[test]
    fn log_kinds_follow_the_baseline_controllers() {
        assert_eq!(LogKind::from_index(0), Some(LogKind::Login));
        assert_eq!(LogKind::from_index(2), Some(LogKind::Exp));
        assert_eq!(LogKind::from_index(3), None);
        assert_eq!(LogKind::Coin.spec().flex, [3, 1, 4]);
        assert_eq!(LogKind::Exp.spec().flex, [2, 1, 2]);
        // 登录记录第二列是 IP，不照抄基线的「变化」。
        assert_eq!(LogKind::Login.spec().headers[1], "IP");
    }
}
