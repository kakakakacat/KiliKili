//! 音频页的点赞 / 投币 / 收藏 / 三连、评论、分享与看 MV（#654）。
//!
//! 照基线 `v0.1.0:lib/pages/audio/controller.dart` 的 `actionLikeVideo` /
//! `actionTriple` / `onPayCoin` / `showFavBottomSheet` / `showReply` /
//! `actionShareVideo` 与 `view.dart` 的 `_buildActions`。成功后按钮怎么变、
//! 能不能投、分享菜单有哪几项、看 MV 去哪都在
//! `bili_domain::audio_action`；写接口是 `bili_api::audio`（gRPC，主账号）。
//! 这里只发请求、开框、提示。
//!
//! - **收藏**复用详情页的收藏面板（[`crate::fav_panel`] 的音频槽）。
//! - **评论**是单独一页（[`REPLY_PAGE`]，基线 `MainReplyPage`「查看评论」），
//!   评论区复用 [`crate::reply`]，按（oid，视频 1 / 音频 14）打开。
//! - **分享至动态**开 #497 的转发面板（视频 8 / 音频 256，基线不带「同时评论」），
//!   **分享至消息**开 #560 的分享面板（卡片同视频）。
//!
//! 与基线的已知差异（写进 PR）：
//!
//! - 投币框没有硬币余额（「硬币不足」提示与按余额置灰）：用户信息里的余额
//!   Slint 还没有接；基线是全屏一页，这里是按内容定高的弹窗（素材与动画照基线，
//!   见 `ui/coin_dialog.slint`）；
//! - 三连进行中只把三个按钮一起点亮，没有转圈的进度；
//! - 「看MV」按 aid 换 BV 号进详情页并定位到那个 cid。

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::share_link;
use bili_domain::audio::{AudioDetail, AudioWriteReply};
use bili_domain::audio_action::{self, CoinGate};
use bili_domain::error::DomainError;
use slint::ComponentHandle;

use super::{State, toast, with_state};
use crate::fav_panel::{self, Host};
use crate::{AppWindow, Audio, DetailFeed, ShareAction};

/// 「查看评论」的页号。
pub const REPLY_PAGE: i32 = 101;

/// 移动端才有系统分享（基线 `PlatformUtils.isMobile`）。
const MOBILE: bool = cfg!(any(target_os = "android", target_os = "ios"));

/// 「同时点赞」（基线 `SettingBoxKey.coinWithLike`，默认关）。
const KEY_COIN_WITH_LIKE: &str = "coinWithLike";

pub(super) fn install(app: &AppWindow) {
    let g = app.global::<Audio>();
    g.set_triple_delay(i64::try_from(audio_action::triple_hold_ms(MOBILE)).unwrap_or(255));
    g.on_like_tap(like);
    g.on_triple_start(triple_start);
    g.on_triple(triple);
    g.on_coin_tap(coin_tap);
    g.on_coin_pay(|n| coin_pay(i64::from(n)));
    g.on_coin_toggle_like(coin_toggle_like);
    g.on_fav_tap(|| fav(false));
    g.on_fav_long(|| fav(true));
    g.on_open_reply(open_reply);
    g.on_open_share(open_share);
    g.on_share_run(share_run);
    g.on_open_mv(open_mv);
    app.global::<DetailFeed>()
        .on_listen_audio(super::listen_from_detail);
}

/// 摆出一条（基线 `_updateCurrItem`）：按它的统计重建按钮。
pub(super) fn show(s: &mut State, detail: &AudioDetail) {
    s.actions = audio_action::audio_actions(&detail.stat);
    let (oid, kind) = s
        .queue
        .as_ref()
        .map_or((detail.item.oid, 2), super::AudioQueue::fav_rid_type);
    fav_panel::bind_audio(
        oid,
        i64::from(kind),
        i64::from(detail.stat.favourite),
        detail.stat.has_fav,
    );
    let Some(app) = s.app.upgrade() else { return };
    let g = app.global::<Audio>();
    g.set_reply_text(bili_core::display_format::count(i64::from(detail.stat.reply)).into());
    g.set_share_text(bili_core::display_format::count(i64::from(detail.stat.share)).into());
    g.set_has_mv(audio_action::mv_target(detail).is_some());
    publish(s);
}

fn publish(s: &State) {
    let Some(app) = s.app.upgrade() else { return };
    let g = app.global::<Audio>();
    let a = &s.actions;
    g.set_like_text(bili_core::display_format::count(a.like).into());
    g.set_liked(a.has_like);
    g.set_coin_text(bili_core::display_format::count(a.coin).into());
    g.set_coined(a.has_coin());
}

/// 关页面时收起框。
pub(super) fn reset_ui(app: &AppWindow) {
    let g = app.global::<Audio>();
    g.set_coin_open(false);
    g.set_share_open(false);
    g.set_has_mv(false);
}

/// 返回键先关投币框、分享菜单与收藏面板。
pub(super) fn close_top(app: &AppWindow) -> bool {
    let g = app.global::<Audio>();
    if g.get_coin_open() {
        g.set_coin_open(false);
        return true;
    }
    if g.get_share_open() {
        g.set_share_open(false);
        return true;
    }
    if fav_panel::is_open() {
        fav_panel::close();
        return true;
    }
    false
}

/// 换页时：回到音频页让收藏按钮重新对着音频（看完 MV 返回），到了评论页
/// （含从评论里点进别处再返回）摆出这条的评论区。
pub(super) fn page_shown(p: i32) {
    if p == super::AUDIO_PAGE {
        fav_panel::activate(Host::Audio);
    } else if p == REPLY_PAGE {
        show_reply();
    }
}

fn logged_in(s: &State) -> bool {
    s.session.main_account().is_some()
}

/// 当前条目的请求参数与要用的东西；没有条目时为 `None`。
fn current(s: &State) -> Option<bili_api::audio::AudioRequestItem> {
    Some(s.queue.as_ref()?.current().clone().into())
}

/// 发一个写请求，回到界面线程处理。`oid` 用来丢掉切了条目之后才回来的结果。
fn write(
    f: impl FnOnce(
        ReqwestTransport,
        bili_api::http::RequestContext,
        bili_api::audio::AudioRequestItem,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<AudioWriteReply, DomainError>> + Send>,
    > + Send
    + 'static,
    done: impl FnOnce(&mut State, AudioWriteReply) -> Option<String> + Send + 'static,
) {
    let Some((rt, session, item)) = with_state(|s| {
        if !logged_in(s) {
            return None;
        }
        Some((s.rt.clone(), s.session.clone(), current(s)?))
    })
    .flatten() else {
        toast("账号未登录");
        return;
    };
    let oid = item.oid;
    rt.spawn(async move {
        let anon = session.get().await;
        let ctx = session.grpc_context(&anon);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result = f(transport, ctx, item).await;
        let _ = slint::invoke_from_event_loop(move || match result {
            // `done` 只改状态、交回提示文案：`toast` 自己还要借一次 `STATE`，
            // 在 `with_state` 里调会借不到而把提示吞掉。
            Ok(reply) => {
                let text = with_state(|s| {
                    s.queue
                        .as_ref()
                        .is_some_and(|q| q.current().oid == oid)
                        .then(|| done(s, reply))
                })
                .flatten()
                .flatten();
                if let Some(text) = text {
                    toast(&text);
                }
            }
            Err(e) => toast(e.detail()),
        });
    });
}

/// 点赞 / 取消点赞（基线 `actionLikeVideo`），成功提示服务端的文案。
fn like() {
    let Some(like) = with_state(|s| !s.actions.has_like) else {
        return;
    };
    write(
        move |t, ctx, item| {
            Box::pin(async move { bili_api::audio::thumb_up(&t, &ctx, item, like).await })
        },
        move |s, reply| {
            s.actions.liked(like);
            publish(s);
            Some(reply.message)
        },
    );
}

/// 按住点赞到时间（基线 `onStartTriple`）：已三连只提示。
fn triple_start() -> bool {
    let done = with_state(|s| s.actions.has_triple(fav_panel::faved(Host::Audio))).unwrap_or(false);
    if done {
        toast("已完成三连");
    }
    !done
}

/// 三连（基线 `actionTriple`）。
fn triple() {
    write(
        |t, ctx, item| Box::pin(async move { bili_api::audio::triple_like(&t, &ctx, item).await }),
        |s, reply| {
            let outcome = audio_action::audio_tripled(&mut s.actions, reply.coin_ok);
            if let Some(oid) = s.queue.as_ref().map(|q| q.current().oid) {
                fav_panel::mark_faved(Host::Audio, oid, false);
            }
            publish(s);
            Some(outcome.toast.to_owned())
        },
    );
}

/// 点「投币」（基线 `actionCoinVideo`）。
fn coin_tap() {
    let Some(gate) = with_state(|s| {
        if !logged_in(s) {
            return None;
        }
        let copyright = s.shown.as_ref().map_or(1, |d| d.arc.copyright);
        Some((
            s.actions.coin_gate(copyright),
            s.store.settings().bool(KEY_COIN_WITH_LIKE),
        ))
    }) else {
        return;
    };
    let Some((gate, with_like)) = gate else {
        toast("账号未登录");
        return;
    };
    match gate {
        CoinGate::LimitReached => toast("达到投币上限啦~"),
        CoinGate::Open {
            single_only,
            paid_one,
        } => {
            let Some(app) = with_state(|s| s.app.upgrade()).flatten() else {
                return;
            };
            let g = app.global::<Audio>();
            g.set_coin_single_only(single_only);
            g.set_coin_paid_one(paid_one);
            g.set_coin_with_like(with_like);
            g.set_coin_open(true);
        }
    }
}

fn coin_toggle_like() {
    let Some((app, v)) = with_state(|s| {
        let v = !s.store.settings().bool(KEY_COIN_WITH_LIKE);
        s.store.set_setting(KEY_COIN_WITH_LIKE, v);
        Some((s.app.upgrade()?, v))
    })
    .flatten() else {
        return;
    };
    app.global::<Audio>().set_coin_with_like(v);
}

/// 投币框里点了投几枚（基线 `onPayCoin`）。
fn coin_pay(coins: i64) {
    let Some((app, with_like, paid_one)) = with_state(|s| {
        let app = s.app.upgrade()?;
        let paid_one = app.global::<Audio>().get_coin_paid_one();
        Some((app, s.store.settings().bool(KEY_COIN_WITH_LIKE), paid_one))
    })
    .flatten() else {
        return;
    };
    if !audio_action::can_pay(coins, paid_one) {
        return;
    }
    app.global::<Audio>().set_coin_open(false);
    let num = i32::try_from(coins).unwrap_or(1);
    write(
        move |t, ctx, item| {
            Box::pin(async move { bili_api::audio::coin_add(&t, &ctx, item, num, with_like).await })
        },
        move |s, _| {
            s.actions.coined(coins, with_like);
            publish(s);
            None
        },
    );
}

/// 点 / 长按「收藏」：没登录先提示（基线 `showFavBottomSheet`），其余交给收藏面板。
fn fav(long: bool) {
    fav_panel::activate(Host::Audio);
    fav_panel::fav_pressed(long);
}

/// 这条的评论区：`(Target, UP 主 mid, 评论数)`。
fn reply_target(s: &State) -> Option<(crate::reply::Target, i64, String)> {
    let queue = s.queue.as_ref()?;
    let detail = s.shown.as_ref()?;
    Some((
        crate::reply::Target {
            oid: queue.current().oid,
            kind: i64::from(queue.reply_type()),
        },
        detail.owner.mid,
        bili_core::display_format::count(i64::from(detail.stat.reply)),
    ))
}

/// 点「评论」（基线 `showReply` → `MainReplyPage`）。
fn open_reply() {
    if with_state(|s| reply_target(s).is_some()) != Some(true) {
        return;
    }
    // 摆评论区在 `page_shown` 里（返回到这一页时也要重摆）。
    crate::nav::open_page(REPLY_PAGE);
}

fn show_reply() {
    let Some((target, up_mid, count)) = with_state(|s| reply_target(s)).flatten() else {
        return;
    };
    crate::reply::open(target, up_mid, None, None, &count, true);
}

/// 点「分享」：按登录态与平台定菜单项（基线 `actionShareVideo`）。
fn open_share() {
    let Some((app, menu)) = with_state(|s| {
        let is_ugc = s.queue.as_ref()?.is_ugc();
        Some((
            s.app.upgrade()?,
            audio_action::share_menu(is_ugc, logged_in(s), MOBILE),
        ))
    })
    .flatten() else {
        return;
    };
    let g = app.global::<Audio>();
    g.set_share_system(menu.system);
    g.set_share_dynamic(menu.dynamic);
    g.set_share_message(menu.message);
    g.set_share_open(true);
}

/// 分享的目标：`(链接, 是否视频音频, oid, 条目)`。
fn share_target(s: &State) -> Option<(String, bool, i64, AudioDetail)> {
    let queue = s.queue.as_ref()?;
    let oid = queue.current().oid;
    let is_ugc = queue.is_ugc();
    let bvid = if is_ugc {
        bili_protocol::bvid::av_to_bv(oid)
    } else {
        None
    };
    let url = share_link::audio(is_ugc, oid, bvid.as_deref());
    Some((url, is_ugc, oid, s.shown.clone()?))
}

fn share_run(action: ShareAction) {
    let Some((app, (url, is_ugc, oid, detail))) =
        with_state(|s| Some((s.app.upgrade()?, share_target(s)?))).flatten()
    else {
        return;
    };
    match action {
        ShareAction::Copy | ShareAction::CopyPrecise => {
            crate::share::copy_text(&app, &url, "已复制");
        }
        ShareAction::OpenExternal => {
            if let Err(e) = webbrowser::open(&url) {
                eprintln!("[audio] 打开 {url} 失败：{e}");
                toast("打开失败");
            }
        }
        ShareAction::System => {
            let text = share_link::audio_share_text(&detail.arc.title, &detail.owner.name, &url);
            crate::share::system_share(&app, &text);
        }
        ShareAction::Dynamic => crate::dyn_publish::open_repost_audio(
            oid,
            i64::from(if is_ugc { 8 } else { 256 }),
            Some(detail.arc.cover.clone()).filter(|c| !c.is_empty()),
            &detail.arc.title,
            Some(detail.owner.name.clone()),
        ),
        ShareAction::Message => {
            crate::whisper::pm_share::open(bili_domain::im_share::ShareCard::Video {
                aid: oid,
                title: detail.arc.title.clone(),
                cover: detail.arc.cover.clone(),
                author_name: detail.owner.name.clone(),
                author_mid: detail.owner.mid,
            });
        }
    }
}

/// 看 MV（基线：先暂停，再按关联稿件的 aid 与第一个 cid 进视频页）。
fn open_mv() {
    let Some((aid, cid)) =
        with_state(|s| s.shown.as_ref().and_then(audio_action::mv_target)).flatten()
    else {
        return;
    };
    let Some(bvid) = bili_protocol::bvid::av_to_bv(aid) else {
        return;
    };
    super::pause();
    crate::nav::open_video_at(
        &bvid,
        crate::detail::Resume {
            cid: Some(cid),
            page: None,
            start_ms: None,
        },
    );
}

/// 调试（`KK_NAV`）：`audio-like`、`audio-triple`、`audio-coin`、`audio-coin-pay=n`、
/// `audio-coin-like`、`audio-fav`、`audio-fav-long`、`audio-reply`、`audio-share`、
/// `audio-share-run=copy|open|system|dynamic|message`、`audio-mv`、`audio-listen`（视频
/// 详情页上「听音频」）。认出了返回 `true`。
pub(super) fn debug_run(name: &str, value: &str) -> bool {
    match name {
        "like" => like(),
        "triple" => {
            if triple_start() {
                triple();
            }
        }
        "coin" => coin_tap(),
        "coin-pay" => coin_pay(value.parse().unwrap_or(1)),
        "coin-like" => coin_toggle_like(),
        "fav" => fav(false),
        "fav-long" => fav(true),
        "reply" => open_reply(),
        "share" => open_share(),
        "share-run" => {
            let action = match value {
                "copy" => ShareAction::Copy,
                "open" => ShareAction::OpenExternal,
                "system" => ShareAction::System,
                "dynamic" => ShareAction::Dynamic,
                "message" => ShareAction::Message,
                _ => return true,
            };
            share_run(action);
        }
        "mv" => open_mv(),
        "listen" => super::listen_from_detail(),
        _ => return false,
    }
    true
}
