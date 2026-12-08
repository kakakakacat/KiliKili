//! 空降助手设置页（#625，页号 [`PAGE`]；对应基线 `SponsorBlockPage`，
//! `v0.1.0:lib/pages/sponsor_block/view.dart`）。从其它设置的「空降助手」整行进来。
//!
//! 项与顺序照基线：服务器状态 ｜ 最短片段时长、显示跳过Toast、跳过次数统计跟踪、
//! 您的信息 ｜ 12 个分类（颜色点 + 名称 + 跳过方式，副标题是分类说明）｜ 用户ID、
//! 服务器地址 ｜ 关于空降助手。
//!
//! 规则都在 Rust：分类表、默认颜色、`blockSettings` / `blockColor` 的读法与写法
//! （`bili_domain::settings::{Settings::sponsor_skip_codes, Settings::sponsor_colors,
//! control::sponsor_skip_value, control::sponsor_color_value}`）、取色框的十六进制
//! 输入（`control::parse_color_hex`）、用户 ID 的校验（`submit::parse_user_id`）、
//! 统计的数字与时长写法（`bili_core::display_format::{grouped, time_span_minutes}`）、
//! 服务器状态与用户统计（`bili_api::sponsor_block`）。这里只摆、把点击转回去。
//!
//! 改了之后在哪里生效见 [`crate::sponsor`] 的模块文档：跳过方式、最短时长与颜色
//! 下一条视频生效，Toast 与上报下一次跳过时生效，服务器地址下一次请求时生效。
//!
//! 与基线的差异：跳过方式用单选框选（基线是行尾的弹出菜单）；输入框不合规时
//! 用轻提示说原因、框不关（基线在输入框下面标红）；「用户ID」「服务器地址」框
//! 的确定键写作「确认」（设置页对话框带第三个按钮时的写法）。
//!
//! 调试：`KK_NAV=…:settings-sponsor` 打开本页；`settings-sponsor-tap=n` 点第 n 行
//! （0 服务器状态、1 最短时长、2 Toast、3 上报、4 您的信息、5–16 分类、17 用户ID、
//! 18 服务器地址），`settings-sponsor-mode=i` 点第 i 个分类的跳过方式，
//! `settings-sponsor-hex=RRGGBB` 在取色框里填十六进制，`settings-sponsor-rgb=w:v`
//! 拖第 w 条（0 R、1 G、2 B）滑杆，`settings-sponsor-picker=ok|reset|cancel`；
//! 对话框用通用的 `settings-input=…` / `settings-ok` / `settings-remove`（会真的写
//! 设置，配 `KK_STORE` 用）。

use std::cell::RefCell;

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::display_format::{grouped, time_span_minutes};
use bili_domain::settings::{SPONSOR_SKIP_DISABLED, SettingValue, control, keys};
use bili_domain::sponsor_block::submit;
use slint::{Color, ComponentHandle, ModelRc, VecModel};

use super::{Dialog, render, set_input, toast, window, with_state};
use crate::sponsor::CATEGORIES;
use crate::{SponsorSetting, SponsorSettingRow};

/// 页号（`app.slint` 的 `page`）。
pub const PAGE: i32 = 86;

/// 「关于空降助手」打开的地址（基线 `_url`）。
const ABOUT_URL: &str = "https://github.com/hanydd/BilibiliSponsorBlock";

/// 跳过方式的名称（基线 `SkipType.values` 的 label），下标即 `blockSettings` 里存的值。
const SKIP_TYPES: [&str; 5] = ["总是跳过", "跳过一次", "手动跳过", "仅显示", "禁用"];

/// 「您的信息」要的统计字段（基线 `_getUserInfo`）。
const INFO_VALUES: [&str; 3] = ["viewCount", "minutesSaved", "segmentCount"];

/// 第一个分类所在的行（调试入口的行号）。
const FIRST_CATEGORY_ROW: usize = 5;

/// 服务器状态（基线 `_serverStatus`：null / true / false）。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    Unknown,
    Ok,
    Error,
}

enum Info {
    Loading,
    Ok(String),
    Error(String),
}

/// 开着的取色框（基线 `SlideColorPicker`）。
struct Picker {
    index: usize,
    rgb: u32,
    hex: String,
}

struct Page {
    status: Status,
    info: Info,
    /// 状态与统计的请求批次：页面重开后，旧请求的结果不再写。
    status_seq: u64,
    info_seq: u64,
    picker: Option<Picker>,
    /// 正在选跳过方式的分类（单选框的 `on_pick` 只给选项下标）。
    mode_row: usize,
}

crate::ui_local::ui_local! {
    static PAGE_STATE: RefCell<Page> = const {
        RefCell::new(Page {
            status: Status::Unknown,
            info: Info::Loading,
            status_seq: 0,
            info_seq: 0,
            picker: None,
            mode_row: 0,
        })
    };
}

pub fn install(app: &crate::AppWindow) {
    let ui = app.global::<SponsorSetting>();
    ui.on_status_tap(|| tap(0));
    ui.on_limit_tap(|| tap(1));
    ui.on_toast_tap(|| tap(2));
    ui.on_track_tap(|| tap(3));
    ui.on_info_tap(|| tap(4));
    ui.on_category_tap(|i| {
        if let Ok(i) = usize::try_from(i) {
            tap(FIRST_CATEGORY_ROW + i);
        }
    });
    ui.on_mode_tap(|i| {
        if let Ok(i) = usize::try_from(i) {
            ask_mode(i);
        }
    });
    ui.on_user_id_tap(|| tap(FIRST_CATEGORY_ROW + CATEGORIES.len()));
    ui.on_server_tap(|| tap(FIRST_CATEGORY_ROW + CATEGORIES.len() + 1));
    ui.on_about_tap(|| {
        if let Err(e) = webbrowser::open(ABOUT_URL) {
            toast(&format!("打开浏览器失败：{e}"));
        }
    });
    ui.on_picker_channel(picker_channel);
    ui.on_hex_edited(|text| picker_hex(&text));
    ui.on_picker_ok(|| picker_close(PickerEnd::Ok));
    ui.on_picker_reset(|| picker_close(PickerEnd::Reset));
    ui.on_picker_cancel(|| picker_close(PickerEnd::Cancel));
}

/// 打开本页：状态与统计各取一次（基线 `initState`）。
pub fn open() {
    PAGE_STATE.with_borrow_mut(|p| {
        p.status = Status::Unknown;
        p.info = Info::Loading;
        p.picker = None;
    });
    publish();
    check_status();
    fetch_info();
    crate::nav::open_page(PAGE);
}

/// 点了第 `row` 行（行号见模块文档）。
fn tap(row: usize) {
    match row {
        0 => {
            PAGE_STATE.with_borrow_mut(|p| p.status = Status::Unknown);
            publish();
            check_status();
        }
        1 => ask_limit(),
        2 => flip(keys::BLOCK_TOAST),
        3 => flip(keys::BLOCK_TRACK),
        4 => {
            PAGE_STATE.with_borrow_mut(|p| p.info = Info::Loading);
            publish();
            fetch_info();
        }
        r if (FIRST_CATEGORY_ROW..FIRST_CATEGORY_ROW + CATEGORIES.len()).contains(&r) => {
            open_picker(r - FIRST_CATEGORY_ROW);
        }
        r if r == FIRST_CATEGORY_ROW + CATEGORIES.len() => ask_user_id(),
        r if r == FIRST_CATEGORY_ROW + CATEGORIES.len() + 1 => ask_server(),
        _ => {}
    }
}

fn settings() -> Option<bili_domain::settings::Settings> {
    with_state(|s| s.store.settings())
}

fn write(key: &str, value: impl Into<SettingValue>) -> bool {
    let ok = with_state(|s| s.store.set_setting(key, value)).unwrap_or(false);
    publish();
    ok
}

fn flip(key: &str) {
    if let Some(s) = settings() {
        write(key, !s.bool(key));
    }
}

fn color(argb: u32) -> Color {
    Color::from_argb_encoded(argb)
}

/// 把当前设置与页面状态写到界面上。
fn publish() {
    let (Some(app), Some(settings)) = (window(), settings()) else {
        return;
    };
    let ui = app.global::<SponsorSetting>();
    let (status, kind) = PAGE_STATE.with_borrow(|p| match p.status {
        Status::Unknown => ("——", 0),
        Status::Ok => ("正常", 1),
        Status::Error => ("错误", 2),
    });
    ui.set_status_text(status.into());
    ui.set_status_kind(kind);
    ui.set_limit_text(
        format!(
            "{}s",
            control::decimal_text(settings.double(keys::BLOCK_LIMIT))
        )
        .into(),
    );
    ui.set_toast_on(settings.bool(keys::BLOCK_TOAST));
    ui.set_track_on(settings.bool(keys::BLOCK_TRACK));
    PAGE_STATE.with_borrow(|p| {
        let (text, error) = match &p.info {
            Info::Loading => (String::new(), false),
            Info::Ok(t) => (t.clone(), false),
            Info::Error(t) => (t.clone(), true),
        };
        ui.set_info_text(text.into());
        ui.set_info_error(error);
    });
    let codes = settings.sponsor_skip_codes();
    let colors = settings.sponsor_colors();
    let rows: Vec<SponsorSettingRow> = CATEGORIES
        .iter()
        .zip(codes.iter().zip(colors))
        .map(|(c, (&code, argb))| SponsorSettingRow {
            title: c.1.into(),
            desc: c.3.into(),
            color: color(argb),
            mode: SKIP_TYPES
                .get(usize::from(code))
                .copied()
                .unwrap_or_default()
                .into(),
            disabled: code == SPONSOR_SKIP_DISABLED,
        })
        .collect();
    ui.set_rows(ModelRc::new(VecModel::from(rows)));
    ui.set_user_id(settings.string(keys::BLOCK_USER_ID).into());
    ui.set_server(settings.string(keys::BLOCK_SERVER).into());
    PAGE_STATE.with_borrow(|p| {
        ui.set_picker_visible(p.picker.is_some());
        if let Some(pk) = &p.picker {
            let title = CATEGORIES.get(pk.index).map_or("", |c| c.1);
            ui.set_picker_title(title.into());
            ui.set_picker_color(color(0xff00_0000 | pk.rgb));
            ui.set_picker_hex(pk.hex.as_str().into());
            #[allow(clippy::cast_precision_loss)] // 单个分量不超过 255
            {
                ui.set_picker_r(((pk.rgb >> 16) & 0xff) as f32);
                ui.set_picker_g(((pk.rgb >> 8) & 0xff) as f32);
                ui.set_picker_b((pk.rgb & 0xff) as f32);
            }
        }
    });
}

// ------------------------------------------------------------- 服务器与统计

fn check_status() {
    let Some(rt) = with_state(|s| s.rt.clone()) else {
        return;
    };
    let seq = PAGE_STATE.with_borrow_mut(|p| {
        p.status_seq += 1;
        p.status_seq
    });
    let base = crate::sponsor::base_url();
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let ok = bili_api::sponsor_block::fetch_uptime_status(
            &transport,
            &crate::sponsor::request_context(),
            &base,
        )
        .await
        .is_ok();
        let _ = slint::invoke_from_event_loop(move || {
            let fresh = PAGE_STATE.with_borrow_mut(|p| {
                if p.status_seq != seq {
                    return false;
                }
                p.status = if ok { Status::Ok } else { Status::Error };
                true
            });
            if fresh {
                publish();
            }
        });
    });
}

/// 统计的展示文案（基线 `_userInfoText`）。
fn info_text(info: &bili_domain::sponsor_block::SponsorUserInfo) -> String {
    #[allow(clippy::cast_possible_truncation)] // 节省的分钟数远在 i64 内
    let mut minutes = time_span_minutes(info.minutes_saved.round() as i64);
    if minutes.is_empty() {
        "0分钟".clone_into(&mut minutes);
    }
    format!(
        "您提交了 {} 片段\n您为大家节省了 {} 片段\n({minutes} 的生命)",
        grouped(info.segment_count),
        grouped(info.view_count)
    )
}

fn fetch_info() {
    let Some((rt, store)) = with_state(|s| (s.rt.clone(), s.store.clone())) else {
        return;
    };
    let user_id = crate::sponsor::user_id_or_create(&store);
    let seq = PAGE_STATE.with_borrow_mut(|p| {
        p.info_seq += 1;
        p.info_seq
    });
    let base = crate::sponsor::base_url();
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let values: Vec<String> = INFO_VALUES.iter().map(|&v| v.to_owned()).collect();
        let r = bili_api::sponsor_block::fetch_user_info(
            &transport,
            &crate::sponsor::request_context(),
            &base,
            &user_id,
            &values,
        )
        .await;
        let info = match r {
            Ok(info) => Info::Ok(info_text(&info)),
            Err(e) => {
                let detail = e.detail().to_owned();
                Info::Error(if detail.is_empty() {
                    "服务器错误".to_owned()
                } else {
                    detail
                })
            }
        };
        let _ = slint::invoke_from_event_loop(move || {
            let fresh = PAGE_STATE.with_borrow_mut(|p| {
                if p.info_seq != seq {
                    return false;
                }
                p.info = info;
                true
            });
            if fresh {
                publish();
            }
        });
    });
}

// ------------------------------------------------------------- 输入框

fn prompt(
    title: &str,
    text: &str,
    suffix: &'static str,
    on_ok: fn(String),
    extra: Option<(&'static str, fn())>,
) {
    set_input(text);
    with_state(|s| {
        s.dialog = Dialog::Prompt {
            title: title.to_owned(),
            text: String::new(),
            hint: "",
            suffix,
            on_ok,
            extra,
        };
    });
    render();
}

/// 「最短片段时长」（基线 `_blockLimitItem`）：初值是存的数（`0.0` 这种写法）。
fn ask_limit() {
    let Some(s) = settings() else { return };
    let text = control::decimal_text(s.double(keys::BLOCK_LIMIT));
    prompt("最短片段时长", &text, "s", limit_ok, None);
}

fn limit_ok(text: String) {
    match control::parse_decimal(&text) {
        Some(v) => {
            write(keys::BLOCK_LIMIT, v);
        }
        // 基线 `double.parse` 抛错时提示、框不关。
        None => {
            toast("请输入有效的数字");
            prompt("最短片段时长", &text, "s", limit_ok, None);
        }
    }
}

/// 「用户ID」（基线 `_userIdItem`）：随机 / 取消 / 确定。
fn ask_user_id() {
    let Some(store) = with_state(|s| s.store.clone()) else {
        return;
    };
    let id = crate::sponsor::user_id_or_create(&store);
    prompt(
        "用户ID",
        &id,
        "",
        user_id_ok,
        Some(("随机", random_user_id)),
    );
}

fn user_id_ok(text: String) {
    match submit::parse_user_id(&text) {
        Some(id) => {
            write(keys::BLOCK_USER_ID, id);
        }
        None => {
            toast("用户ID要求至少为30个字符长度的纯字符串");
            prompt(
                "用户ID",
                &text,
                "",
                user_id_ok,
                Some(("随机", random_user_id)),
            );
        }
    }
}

fn random_user_id() {
    write(keys::BLOCK_USER_ID, crate::sponsor::random_user_id());
}

/// 「服务器地址」（基线 `_blockServerItem`）：重置 / 取消 / 确定。确定后重查状态
/// 与统计（重置不查，同基线）。
fn ask_server() {
    let Some(s) = settings() else { return };
    let server = s.string(keys::BLOCK_SERVER);
    prompt(
        "服务器地址",
        &server,
        "",
        server_ok,
        Some(("重置", reset_server)),
    );
}

fn server_ok(text: String) {
    write(keys::BLOCK_SERVER, text);
    check_status();
    fetch_info();
}

fn reset_server() {
    write(
        keys::BLOCK_SERVER,
        bili_api::sponsor_block::DEFAULT_BASE_URL,
    );
}

// ------------------------------------------------------------- 跳过方式

/// 第 `i` 个分类的跳过方式（基线行尾 `PopupMenuButton<SkipType>`；分类禁用时
/// 也能点）。
fn ask_mode(i: usize) {
    let (Some(c), Some(s)) = (CATEGORIES.get(i), settings()) else {
        return;
    };
    let code = s.sponsor_skip_codes()[i];
    PAGE_STATE.with_borrow_mut(|p| p.mode_row = i);
    with_state(|st| {
        st.dialog = Dialog::Choice {
            title: c.1.to_owned(),
            options: SKIP_TYPES.iter().map(|&t| t.to_owned()).collect(),
            selected: i32::from(code),
            on_pick: mode_picked,
        };
    });
    render();
}

fn mode_picked(k: usize) {
    let (Some(s), Ok(code)) = (settings(), u8::try_from(k)) else {
        return;
    };
    let row = PAGE_STATE.with_borrow(|p| p.mode_row);
    write(
        keys::BLOCK_SETTINGS,
        control::sponsor_skip_value(&s, row, code),
    );
}

// ------------------------------------------------------------- 取色框

/// 点了第 `i` 个分类：开取色框（基线 `onSelectColor`；分类禁用时整行不可点）。
fn open_picker(i: usize) {
    let Some(s) = settings() else { return };
    if s.sponsor_skip_codes().get(i) == Some(&SPONSOR_SKIP_DISABLED) {
        return;
    }
    let rgb = s.sponsor_colors()[i] & 0x00ff_ffff;
    PAGE_STATE.with_borrow_mut(|p| {
        p.picker = Some(Picker {
            index: i,
            rgb,
            hex: control::color_hex(rgb),
        });
    });
    publish();
}

fn picker_channel(which: i32, v: i32) {
    let shift = match which {
        0 => 16,
        1 => 8,
        _ => 0,
    };
    let v = u32::try_from(v.clamp(0, 255)).unwrap_or(0);
    PAGE_STATE.with_borrow_mut(|p| {
        if let Some(pk) = &mut p.picker {
            pk.rgb = (pk.rgb & !(0xff << shift)) | (v << shift);
            pk.hex = control::color_hex(pk.rgb);
        }
    });
    publish();
}

fn picker_hex(text: &str) {
    let (hex, rgb) = control::parse_color_hex(text);
    PAGE_STATE.with_borrow_mut(|p| {
        if let Some(pk) = &mut p.picker {
            pk.hex = hex;
            if let Some(rgb) = rgb {
                pk.rgb = rgb;
            }
        }
    });
    publish();
}

enum PickerEnd {
    Ok,
    Reset,
    Cancel,
}

fn picker_close(end: PickerEnd) {
    let Some(pk) = PAGE_STATE.with_borrow_mut(|p| p.picker.take()) else {
        return;
    };
    let rgb = match end {
        PickerEnd::Ok => Some(pk.rgb),
        PickerEnd::Reset => None,
        PickerEnd::Cancel => {
            publish();
            return;
        }
    };
    if let Some(s) = settings() {
        write(
            keys::BLOCK_COLOR,
            control::sponsor_color_value(&s, pk.index, rgb),
        );
    }
}

/// 返回键：先关取色框。
pub fn close_picker() -> bool {
    let open = PAGE_STATE.with_borrow(|p| p.picker.is_some());
    if open {
        picker_close(PickerEnd::Cancel);
    }
    open
}

/// 调试（`KK_NAV` 的 `settings-sponsor…`），见模块文档。
pub fn debug_run(action: &str) -> bool {
    if action.is_empty() {
        open();
    } else if let Some(n) = action.strip_prefix("-tap=").and_then(|n| n.parse().ok()) {
        tap(n);
    } else if let Some(n) = action.strip_prefix("-mode=").and_then(|n| n.parse().ok()) {
        ask_mode(n);
    } else if let Some(t) = action.strip_prefix("-hex=") {
        picker_hex(t);
    } else if let Some(v) = action.strip_prefix("-rgb=") {
        if let Some((w, v)) = v.split_once(':')
            && let (Ok(w), Ok(v)) = (w.parse(), v.parse())
        {
            picker_channel(w, v);
        }
    } else if let Some(e) = action.strip_prefix("-picker=") {
        match e {
            "ok" => picker_close(PickerEnd::Ok),
            "reset" => picker_close(PickerEnd::Reset),
            _ => picker_close(PickerEnd::Cancel),
        }
    } else {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn info_text_matches_baseline_wording() {
        let info = bili_domain::sponsor_block::SponsorUserInfo {
            view_count: 12_345,
            minutes_saved: 90.4,
            segment_count: 3,
        };
        assert_eq!(
            info_text(&info),
            "您提交了 3 片段\n您为大家节省了 12,345 片段\n(1小时30分钟 的生命)"
        );
        let none = bili_domain::sponsor_block::SponsorUserInfo {
            view_count: 0,
            minutes_saved: 0.2,
            segment_count: 0,
        };
        assert!(info_text(&none).ends_with("(0分钟 的生命)"));
    }

    #[test]
    fn skip_type_labels_cover_every_code() {
        assert_eq!(SKIP_TYPES.len(), usize::from(SPONSOR_SKIP_DISABLED) + 1);
    }
}
