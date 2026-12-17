//! 直播间里的粉丝勋章（#1006）：进房自动佩戴与发弹幕面板上的勋章按钮。
//!
//! 对应上游 PiliPlus `6a1090102` / `9999f21d4` 的 `_LiveMedalMixin`
//! （`getUserMedal` / `_handleMedalInfo` / `_autoWearMedal`）与
//! `LiveMedalMixin.buildMedalBtn`。判定在 `bili_domain::fans_medal`
//! （`auto_wear_plan`、`medal_button`、`shows_other_medal`），接口在
//! `bili_api::fans_medal`；这里只管什么时候取、把结果摆到 `LiveSend` 上。
//!
//! - **何时取**：第一次取流成功后（主账号已登录、知道主播 uid）取一次自己在这个
//!   主播下的勋章；设置「自动佩戴直播间粉丝牌」开着时按 `auto_wear_plan` 佩戴。
//!   打开发弹幕面板、勋章页 / 选择框里换了佩戴时重取（上游 `getUserMedal`）。
//! - **与上游的差别**：上游进房时取的是 `getInfoByUser`（「记录观看」槽位，顺带带回
//!   勋章），那里 `lookup_v2.id` 可能是 0，于是再补取 `user_medal_info`；这里进房就
//!   直接取主账号的 `user_medal_info`——佩戴用的是主账号的 csrf，读写取自同一个账号，
//!   两个槽位指向不同账号时不会拿 A 的勋章去给 B 佩戴。
//! - **按钮**：有正在显示的勋章就画它，有这个主播的勋章但没显示就画「未佩戴」，
//!   都没有不画；点了弹「我的粉丝勋章」（[`crate::fans_medal::open_picker`]）。
//!
//! 换房间时整个作废（代号加一），在途的结果丢掉。

use std::cell::RefCell;

use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::fans_medal::{self, AutoWearPlan, LiveUserMedal, MedalButton};
use bili_domain::live::LiveMedal;
use slint::{ComponentHandle, SharedString};

use super::{toast, window, with_state};
use crate::session::api;
use crate::{AppWindow, LiveSend};

#[derive(Default)]
struct MedalState {
    generation: u64,
    /// 当前在显示的勋章（`curr_show`，或自动佩戴成功后的那一枚）。
    shown: Option<LiveMedal>,
    has_medal: bool,
}

crate::ui_local::ui_local! {
    static MEDAL: RefCell<MedalState> = RefCell::new(MedalState::default());
}

fn with_medal<R>(f: impl FnOnce(&mut MedalState) -> R) -> Option<R> {
    MEDAL.with(|cell| cell.try_borrow_mut().ok().map(|mut s| f(&mut s)))
}

pub(super) fn install(app: &AppWindow) {
    app.global::<LiveSend>()
        .on_medal_clicked(crate::fans_medal::open_picker);
}

/// 换房间：作废在途的结果，按钮收起。
pub(super) fn reset() {
    with_medal(|m| {
        m.generation += 1;
        m.shown = None;
        m.has_medal = false;
    });
    publish();
}

/// 第一次取流成功（上游 `_fetchBlockRules` 里的 `_handleMedalInfo(isInit: true)`）。
pub(super) fn on_room_loaded() {
    fetch(true, None);
}

/// 重取自己在这个主播下的勋章。`worn` 是刚在选择框里佩戴的那一枚：重取后这个
/// 直播间显示的若不是它，提示「该直播间不支持展示其他粉丝牌」。
pub(super) fn refresh(worn: Option<i64>) {
    fetch(false, worn);
}

/// 一次取数的结果：显示哪一枚、有没有这个主播的勋章。
struct Outcome {
    shown: Option<LiveMedal>,
    has_medal: bool,
}

fn fetch(init: bool, worn: Option<i64>) {
    let job = with_state(|s| {
        let uid = s.self_mid?;
        let ruid = s.ruid.filter(|r| *r > 0)?;
        let auto_wear = init
            && s.store
                .settings()
                .bool(bili_domain::settings::keys::AUTO_WEAR_MEDAL);
        Some((uid, ruid, auto_wear, s.rt.clone(), s.session.clone()))
    })
    .flatten();
    let Some((uid, ruid, auto_wear, rt, session)) = job else {
        return;
    };
    let Some(generation) = with_medal(|m| m.generation) else {
        return;
    };
    rt.spawn(async move {
        let result: Result<Outcome, DomainError> = async {
            let context = |endpoint: &str| {
                let mut ctx = session
                    .account_for(endpoint)
                    .as_ref()
                    .and_then(bili_api::account_request::web_context)
                    .ok_or_else(|| DomainError::new(ErrorKind::Auth, "账号未登录"))?;
                bili_api::defaults::LIVE_BASE_URL.clone_into(&mut ctx.base_url);
                Ok::<_, DomainError>(ctx)
            };
            let transport = ReqwestTransport::new(TransportConfig::default());
            let ctx = context(api::FANS_MEDAL_USER_INFO)?;
            let info: LiveUserMedal =
                bili_api::fans_medal::fetch_user_medal_info(&transport, &ctx, uid, ruid).await?;
            let shown = match fans_medal::auto_wear_plan(&info, auto_wear) {
                AutoWearPlan::Show(shown) => shown,
                AutoWearPlan::Wear {
                    medal,
                    medal_id,
                    fallback,
                } => {
                    let ctx = context(api::FANS_MEDAL_WEAR)?;
                    let prepared = bili_api::fans_medal::wear_request(medal_id);
                    // 自动佩戴失败不提示（上游同），按钮显示原来那一枚。
                    match bili_api::fans_medal::send(&transport, &ctx, &prepared).await {
                        Ok(()) => Some(medal),
                        Err(e) => {
                            eprintln!("[live_medal] 自动佩戴失败：{}", e.detail());
                            fallback
                        }
                    }
                }
            };
            Ok(Outcome {
                shown,
                has_medal: info.has_medal,
            })
        }
        .await;
        let _ = slint::invoke_from_event_loop(move || loaded(generation, worn, result));
    });
}

fn loaded(generation: u64, worn: Option<i64>, result: Result<Outcome, DomainError>) {
    let applied = with_medal(|m| {
        if m.generation != generation {
            return None;
        }
        match result {
            Ok(o) => {
                m.shown = o.shown;
                m.has_medal = o.has_medal;
                Some(Ok(m.shown.clone()))
            }
            // 上游失败时什么也不改。
            Err(e) => Some(Err(e)),
        }
    })
    .flatten();
    match applied {
        Some(Ok(shown)) => {
            publish();
            if worn.is_some_and(|id| fans_medal::shows_other_medal(id, shown.as_ref())) {
                toast(fans_medal::OTHER_MEDAL_HINT);
            }
        }
        Some(Err(e)) => eprintln!("[live_medal] 取勋章失败：{}", e.detail()),
        None => {}
    }
}

fn publish() {
    let Some((shown, has_medal)) = with_medal(|m| (m.shown.clone(), m.has_medal)) else {
        return;
    };
    let Some(app) = window() else { return };
    let g = app.global::<LiveSend>();
    match fans_medal::medal_button(shown.as_ref(), has_medal) {
        MedalButton::Medal(m) => {
            let (name, level, bg, fg) = super::medal_parts(Some(&m));
            // 名字或颜色不全时 `medal_parts` 给空串：画不出来，按「未佩戴」处理。
            if name.is_empty() {
                g.set_medal_kind(2);
            } else {
                g.set_medal_kind(1);
                g.set_medal_name(name.into());
                g.set_medal_level(level.into());
                g.set_medal_bg(bg);
                g.set_medal_fg(fg);
            }
        }
        MedalButton::Unworn => g.set_medal_kind(2),
        MedalButton::Hidden => {
            g.set_medal_kind(0);
            g.set_medal_name(SharedString::new());
        }
    }
}
