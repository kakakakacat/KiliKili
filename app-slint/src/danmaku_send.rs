//! 视频发弹幕（#766）。
//!
//! 对应基线 `v0.1.0:lib/pages/video/controller.dart` 的 `showShootDanmakuSheet`
//! 与 `v0.1.0:lib/pages/video/send_danmaku/view.dart`（`SendDanmakuPanel`）。规则都
//! 在 Rust 业务 crate：样式的取值、色板与会员渐变彩色、UP 身份标识在
//! `bili_domain::danmaku_send`，请求的形状在 `bili_api::danmaku_send`。这里只是
//! 把它们接到面板（ui/danmaku_send.slint）、播放器与弹幕层上。
//!
//! - **入口**：播放器顶栏「发弹幕」与回车（没有空降提示时）。没登录提示「账号
//!   未登录」（#757 第 29 项）；UP 主关了弹幕提示「UP主已关闭弹幕」（基线
//!   `dmState`，第一个分段回来后才知道）；正在播先暂停，面板关掉后接着播。
//! - **进度**：打开面板时取（基线 `progress: positionInMilliseconds`）。
//! - **草稿与样式**：关面板不丢，换了视频（BV 号变了）才清（基线二者都挂在
//!   `VideoDetailController` 上，一个视频页一份）。
//! - **发送**：主账号（接口表里没有这条），`rnd` 取当前微秒。成功关面板、清草稿、
//!   提示「发送成功」，并把这条立刻加到弹幕层（自己发的，带绿框）；失败提示
//!   服务端原文，面板与草稿都留着。
//!
//! 已知差异：
//! - 「带 UP 身份标识」是 #766 范围要求加的，基线面板没有这一行（`checkbox_type`
//!   只在 `DanmakuHttp` 里有参数、没有调用点）。只在当前账号是这个视频的 UP 主
//!   时出现，不勾时请求与基线逐字段一致。
//! - 渐变彩色弹幕上屏是白字：基线的渐变只画在描边上，Slint 弹幕层还不画渐变
//!   描边（别人发的会员彩色弹幕同样如此）。
//! - 软键盘不避让（与评论、直播发弹幕面板一样），移动端未验证。
//!
//! 调试（`KK_NAV`）：`dm-send` 走入口打开，`dm-send-show` 跳过登录与播放检查直接
//! 打开（出图用），`dm-send-style` 展开样式区，`dm-send-text=文本` 改草稿，
//! `dm-send-picker` 打开取色框，`dm-send-close` 关面板。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::danmaku_send::{ShootParams, ShootResult};
use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::danmaku_send::{self as rules, DanmakuMode, FontSize, SendColor, SendStyle};
use bili_domain::error::DomainError;
use bili_domain::settings::control::{color_hex, parse_color_hex};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::session::{Session, api};
use crate::{AppWindow, DanmakuSend, DanmakuSwatch};

const NOT_LOGIN: &str = "账号未登录";

/// 这次面板要发到哪（打开时定下）。
#[derive(Clone)]
struct Target {
    bvid: String,
    cid: i64,
    progress: i64,
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    /// 草稿与样式属于哪个视频；换了就清（基线随视频页的控制器建）。
    owner_bvid: String,
    style: SendStyle,
    badge: bool,
    /// 当前账号是这个视频的 UP 主（打开时算）。
    up: bool,
    vip: bool,
    target: Option<Target>,
    sending: bool,
    /// 打开时暂停了播放，关面板后接着播（基线 `if (isPlaying) play()`）。
    resume: bool,
    /// 取色框里的颜色；`None` = 没开。
    picker: Option<u32>,
    swatches: Rc<VecModel<DanmakuSwatch>>,
    /// 与 `swatches` 一一对应。
    colors: Vec<SendColor>,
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

pub fn install(app: &AppWindow, rt: Handle, session: Arc<Session>) {
    let swatches = Rc::new(VecModel::<DanmakuSwatch>::default());
    let g = app.global::<DanmakuSend>();
    g.set_swatches(ModelRc::from(swatches.clone()));
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        session,
        owner_bvid: String::new(),
        style: SendStyle::default(),
        badge: false,
        up: false,
        vip: false,
        target: None,
        sending: false,
        resume: false,
        picker: None,
        swatches,
        colors: Vec::new(),
    }));
    g.on_close(close);
    g.on_edited(|text| edited(&text));
    g.on_send(send);
    g.on_clear(|| {
        if let Some(app) = window() {
            let g = app.global::<DanmakuSend>();
            g.set_text(SharedString::new());
            g.set_can_send(false);
        }
    });
    g.on_toggle_style(|| {
        if let Some(app) = window() {
            let g = app.global::<DanmakuSend>();
            g.set_style_open(!g.get_style_open());
        }
    });
    g.on_pick_mode(|i| {
        let Some(&mode) = usize::try_from(i)
            .ok()
            .and_then(|i| DanmakuMode::ALL.get(i))
        else {
            return;
        };
        with_state(|s| s.style.mode = mode);
        publish();
    });
    g.on_pick_font(|i| {
        let Some(&size) = usize::try_from(i).ok().and_then(|i| FontSize::ALL.get(i)) else {
            return;
        };
        with_state(|s| s.style.font_size = size);
        publish();
    });
    g.on_pick_swatch(|i| {
        with_state(|s| {
            if let Some(&c) = usize::try_from(i).ok().and_then(|i| s.colors.get(i)) {
                s.style.color = c;
            }
        });
        publish();
    });
    g.on_toggle_badge(|| {
        with_state(|s| s.badge = !s.badge);
        publish();
    });
    g.on_picker_show(picker_show);
    g.on_picker_channel(picker_channel);
    g.on_picker_hex_edited(|text| picker_hex(&text));
    g.on_picker_ok(|| picker_close(true));
    g.on_picker_cancel(|| picker_close(false));
}

// ─────────────────────────── 打开 / 关闭 ───────────────────────────

/// 播放器顶栏「发弹幕」与回车（基线 `showShootDanmakuSheet`）。
pub fn open() {
    let Some(logged_in) = with_state(|s| s.session.main_account().is_some()) else {
        return;
    };
    if !logged_in {
        toast(NOT_LOGIN);
        return;
    }
    if crate::danmaku::closed() {
        toast("UP主已关闭弹幕");
        return;
    }
    // 没在播视频（直播、加载中）时没有可发的对象，按键不响应。
    let Some((cid, bvid, position_ms)) = crate::player::shoot_target() else {
        return;
    };
    let Some(bvid) = bvid.or_else(crate::download::play::current_bvid) else {
        return;
    };
    let target = Target {
        bvid,
        cid,
        progress: i64::try_from(position_ms).unwrap_or(i64::MAX),
    };
    let was_playing = crate::player::is_playing();
    if was_playing {
        crate::player::pause();
    }
    show(Some(target), was_playing);
}

/// 摆出面板。`target` 为 `None` 只在调试出图时用。
fn show(target: Option<Target>, resume: bool) {
    let self_mid = with_state(|s| s.session.main_account().and_then(|a| a.mid())).flatten();
    let owner_mid = crate::detail::share_target().map_or(0, |t| t.up_mid);
    let vip = crate::mine::main_vip();
    let Some(app) = window() else { return };
    let g = app.global::<DanmakuSend>();
    let fresh = with_state(|s| {
        let bvid = target.as_ref().map(|t| t.bvid.clone()).unwrap_or_default();
        let fresh = s.owner_bvid != bvid;
        if fresh {
            // 换了视频：草稿与样式重来（基线新视频页新控制器）。
            s.owner_bvid = bvid;
            s.style = SendStyle::default();
            s.badge = false;
        }
        s.up = rules::is_up(self_mid, owner_mid);
        s.vip = vip;
        s.target = target;
        s.resume = resume;
        s.picker = None;
        fresh
    })
    .unwrap_or(false);
    if fresh {
        g.set_text(SharedString::new());
        g.set_style_open(false);
    }
    g.set_can_send(rules::can_send(&g.get_text()));
    g.set_open(true);
    publish();
}

/// 关面板，草稿留着（基线 `onSave`）。打开时暂停了的接着播。
fn close() {
    let resume = with_state(|s| {
        s.picker = None;
        std::mem::take(&mut s.resume)
    })
    .unwrap_or(false);
    if let Some(app) = window() {
        let g = app.global::<DanmakuSend>();
        g.set_open(false);
        g.set_picker_open(false);
    }
    if resume {
        crate::player::resume();
    }
}

/// 返回键先关面板（取色框开着时先关取色框）。
pub fn close_top() -> bool {
    let Some(app) = window() else { return false };
    let g = app.global::<DanmakuSend>();
    if g.get_picker_open() {
        picker_close(false);
        return true;
    }
    if g.get_open() {
        close();
        return true;
    }
    false
}

/// 离开详情页：面板随之关掉（播放已经停了，不用接着播）。
pub fn leave() {
    with_state(|s| s.resume = false);
    if window().is_some_and(|app| app.global::<DanmakuSend>().get_open()) {
        close();
    }
}

fn edited(text: &str) {
    let Some(app) = window() else { return };
    let g = app.global::<DanmakuSend>();
    // 超过 100 字截掉（基线 `LengthLimitingTextInputFormatter(100)`）。
    let text = match rules::clamp_text(text) {
        Some(cut) => {
            g.set_text(cut.as_str().into());
            cut
        }
        None => text.to_owned(),
    };
    g.set_can_send(rules::can_send(&text));
}

/// 把样式、颜色格、身份标识写到面板上。
fn publish() {
    let Some(app) = window() else { return };
    let g = app.global::<DanmakuSend>();
    with_state(|s| {
        let mode = DanmakuMode::ALL
            .iter()
            .position(|m| *m == s.style.mode)
            .unwrap_or(0);
        let font = FontSize::ALL
            .iter()
            .position(|f| *f == s.style.font_size)
            .unwrap_or(0);
        g.set_mode(i32::try_from(mode).unwrap_or(0));
        g.set_font(i32::try_from(font).unwrap_or(0));
        g.set_up(s.up);
        g.set_badge(s.badge);
        s.colors = rules::swatches(s.style.color, s.vip);
        let rows: Vec<DanmakuSwatch> = s
            .colors
            .iter()
            .map(|&c| DanmakuSwatch {
                color: rgb(match c {
                    SendColor::Rgb(v) => v,
                    SendColor::Colorful => rules::WHITE,
                }),
                colorful: c == SendColor::Colorful,
                selected: same_color(c, s.style.color),
            })
            .collect();
        // 只在条数变了时整体换，免得每点一下都重建格子。
        if s.swatches.row_count() == rows.len() {
            for (i, r) in rows.into_iter().enumerate() {
                s.swatches.set_row_data(i, r);
            }
        } else {
            s.swatches.set_vec(rows);
        }
        if let Some(v) = s.picker {
            g.set_picker_open(true);
            g.set_picker_color(rgb(v));
        } else {
            g.set_picker_open(false);
        }
    });
}

fn same_color(a: SendColor, b: SendColor) -> bool {
    match (a, b) {
        (SendColor::Rgb(x), SendColor::Rgb(y)) => x & rules::WHITE == y & rules::WHITE,
        (SendColor::Colorful, SendColor::Colorful) => true,
        _ => false,
    }
}

fn rgb(v: u32) -> slint::Color {
    let [_, r, g, b] = v.to_be_bytes();
    slint::Color::from_rgb_u8(r, g, b)
}

// ─────────────────────────── 取色框 ───────────────────────────

fn picker_show() {
    let start = with_state(|s| {
        let v = s.style.color.wire_color();
        s.picker = Some(v);
        v
    });
    let Some(v) = start else { return };
    if let Some(app) = window() {
        let g = app.global::<DanmakuSend>();
        set_picker_fields(&g, v);
    }
    publish();
}

#[allow(clippy::cast_precision_loss)] // 0–255
fn set_picker_fields(g: &DanmakuSend<'_>, v: u32) {
    g.set_picker_hex(color_hex(v).into());
    g.set_picker_r(((v >> 16) & 0xff) as f32);
    g.set_picker_g(((v >> 8) & 0xff) as f32);
    g.set_picker_b((v & 0xff) as f32);
}

fn picker_channel(which: i32, value: i32) {
    let shift = match which {
        0 => 16,
        1 => 8,
        _ => 0,
    };
    let value = u32::try_from(value.clamp(0, 255)).unwrap_or(0);
    let next = with_state(|s| {
        let v = s.picker?;
        let v = (v & !(0xff << shift)) | (value << shift);
        s.picker = Some(v);
        Some(v)
    })
    .flatten();
    if let (Some(v), Some(app)) = (next, window()) {
        app.global::<DanmakuSend>()
            .set_picker_hex(color_hex(v).into());
    }
    publish();
}

fn picker_hex(text: &str) {
    let (hex, parsed) = parse_color_hex(text);
    let Some(app) = window() else { return };
    let g = app.global::<DanmakuSend>();
    if g.get_picker_hex().as_str() != hex {
        g.set_picker_hex(hex.as_str().into());
    }
    if let Some(v) = parsed {
        with_state(|s| s.picker = Some(v));
        set_picker_fields(&g, v);
    }
    publish();
}

/// 「确定」用取色框里的颜色，「取消」不变（基线 `SlideColorPicker`；这里没有
/// 「重置」，基线发弹幕面板也不显示它）。
fn picker_close(ok: bool) {
    with_state(|s| {
        if let Some(v) = s.picker.take()
            && ok
        {
            s.style.color = SendColor::Rgb(v);
        }
    });
    publish();
}

// ─────────────────────────── 发送 ───────────────────────────

fn send() {
    let Some(app) = window() else { return };
    let text = app.global::<DanmakuSend>().get_text().to_string();
    if !rules::can_send(&text) {
        return;
    }
    // 基线 `onPublishThrottle`：发送中不再发。
    let job = with_state(|s| {
        if s.sending {
            return None;
        }
        let target = s.target.clone()?;
        let ctx = s
            .session
            .account_for(api::SHOOT_DANMAKU)
            .as_ref()
            .and_then(bili_api::account_request::web_context);
        s.sending = ctx.is_some();
        Some((ctx, target, s.style, s.up, s.badge, s.rt.clone()))
    })
    .flatten();
    let Some((ctx, target, style, up, badge, rt)) = job else {
        return;
    };
    let Some(ctx) = ctx else {
        toast(NOT_LOGIN);
        return;
    };
    app.global::<DanmakuSend>().set_sending(true);
    let params = ShootParams {
        oid: target.cid,
        bvid: target.bvid.clone(),
        msg: text.clone(),
        style,
        progress: Some(target.progress),
        checkbox_type: rules::checkbox_type(up, badge),
        rnd: chrono::Utc::now().timestamp_micros(),
    };
    rt.spawn(async move {
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result = bili_api::danmaku_send::shoot(&transport, &ctx, &params).await;
        let _ = slint::invoke_from_event_loop(move || on_sent(&target, &text, style, result));
    });
}

fn on_sent(
    target: &Target,
    text: &str,
    style: SendStyle,
    result: Result<ShootResult, DomainError>,
) {
    with_state(|s| s.sending = false);
    let Some(app) = window() else { return };
    let g = app.global::<DanmakuSend>();
    g.set_sending(false);
    match result {
        Ok(_) => {
            // 草稿清掉（基线 `savedDanmaku = null`），面板关掉、接着播。
            g.set_text(SharedString::new());
            g.set_can_send(false);
            if g.get_open() {
                close();
            }
            toast("发送成功");
            // 还在播同一条时才上屏（发送期间换了分 P / 视频就不加）。
            let same = crate::player::shoot_target().is_some_and(|(cid, _, _)| cid == target.cid);
            if same {
                crate::danmaku::push_self(text, style.color.display_rgb(), style.mode.code());
            }
        }
        Err(e) => toast(e.detail()),
    }
}

// ─────────────────────────── 调试 ───────────────────────────

/// `KK_NAV` 的发弹幕动作；认得就返回真。
pub fn debug_run(action: &str) -> bool {
    let Some(app) = window() else { return false };
    let g = app.global::<DanmakuSend>();
    if action == "dm-send" {
        open();
    } else if action == "dm-send-show" {
        show(None, false);
    } else if action == "dm-send-style" {
        g.set_style_open(true);
    } else if action == "dm-send-picker" {
        picker_show();
    } else if action == "dm-send-close" {
        close();
    } else if let Some(t) = action.strip_prefix("dm-send-text=") {
        g.set_text(t.into());
        edited(t);
    } else {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shoot_api_key_is_the_request_path() {
        // 接口表按基线常量原值查；两边写的必须是同一条路径。
        assert_eq!(api::SHOOT_DANMAKU, bili_api::danmaku_send::PATH);
    }

    #[test]
    fn same_color_ignores_alpha() {
        assert!(same_color(
            SendColor::Rgb(0xFF12_3456),
            SendColor::Rgb(0x12_3456)
        ));
        assert!(!same_color(
            SendColor::Rgb(rules::WHITE),
            SendColor::Colorful
        ));
        assert!(same_color(SendColor::Colorful, SendColor::Colorful));
    }
}
