//! 投票面板（#491，EPIC #353 模块 7）：动态附加卡 / 正文投票链接点开的叠层。
//!
//! 对应 Flutter `lib/pages/dynamics/widgets/vote.dart` 的 `showVoteDialog` /
//! `VotePanel`。能不能投、标题行的字、最多选几项、选满后换掉最早选的那项、
//! 各项占比与百分比文字都在 `bili_domain::dyn_attach`；请求在
//! `bili_api::dynamic`（`fetch_vote_info` / `send_do_vote` / `fetch_followee_votes`）。
//!
//! 与 Flutter 的差别：图片投票（`type == 1`）也按文字选项摆（图不画）；关注的人的
//! 投票直接列在标题下（基线是头像，点开弹列表）。
//!
//! 调试：`KK_NAV=…:dyn-vote=<vote_id>`；`KK_VOTE_FIXTURE=<vote/vote_info 响应 JSON>`
//! 不发请求、直接摆这份数据（出图用）。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::{RequestContext, TransportConfig};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::display_format;
use bili_domain::dyn_attach::{self, VotePanel};
use bili_domain::dynamic::{FolloweeVote, VoteInfo};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::session::Session;
use crate::{AppWindow, DynVote, DynVoteOption};

struct Current {
    vote_id: i64,
    dyn_id: Option<i64>,
    info: Option<VoteInfo>,
    panel: VotePanel,
    selected: Vec<i32>,
    followee: Vec<FolloweeVote>,
    /// 每次打开 +1，丢弃旧请求的回包。
    generation: u64,
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    current: Current,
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

fn toast(text: &str) {
    if let Some(app) = with_state(|s| s.window.upgrade()).flatten() {
        crate::toast::show(&app, text, false);
    }
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, session: Arc<Session>) {
    let ui = app.global::<DynVote>();
    ui.on_close(close);
    ui.on_toggle(|i| toggle(usize::try_from(i).unwrap_or(usize::MAX)));
    ui.on_submit(submit);
    let fixture = std::env::var("KK_VOTE_FIXTURE")
        .ok()
        .and_then(|p| std::fs::read_to_string(p).ok());
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        session,
        current: Current {
            vote_id: 0,
            dyn_id: None,
            info: None,
            panel: VotePanel::default(),
            selected: Vec::new(),
            followee: Vec::new(),
            generation: 0,
        },
        fixture,
    }));
}

/// 主账号的上下文；没登录时匿名（看得到投票，投不了）。
fn context(session: &Session, anon: &crate::session::Anonymous) -> (RequestContext, Option<i64>) {
    match session.main_account() {
        Some(a) => match bili_api::account_request::web_context(&a) {
            Some(ctx) => (ctx, a.mid()),
            None => (Session::anonymous_context(anon), None),
        },
        None => (Session::anonymous_context(anon), None),
    }
}

fn now_ms() -> i64 {
    chrono::Local::now().timestamp_millis()
}

/// 打开投票面板（基线 `showVoteDialog`）。`dyn_id`：投票所在的动态，投票时带上。
pub fn open(vote_id: i64, dyn_id: Option<i64>) {
    let job = with_state(|s| {
        let c = &mut s.current;
        c.generation += 1;
        c.vote_id = vote_id;
        c.dyn_id = dyn_id;
        c.info = None;
        c.selected.clear();
        c.followee.clear();
        (
            c.generation,
            s.rt.clone(),
            s.session.clone(),
            s.fixture.clone(),
        )
    });
    let Some((generation, rt, session, fixture)) = job else {
        return;
    };
    if let Some(app) = with_state(|s| s.window.upgrade()).flatten() {
        let ui = app.global::<DynVote>();
        ui.set_shown(true);
        ui.set_loading(true);
        ui.set_error(SharedString::default());
        ui.set_anonymous(false);
        ui.set_submitting(false);
    }
    if let Some(body) = fixture {
        let result = bili_api::dynamic::parse_vote_info(&body).map_err(|e| e.detail().to_owned());
        loaded(generation, result);
        return;
    }
    rt.spawn(async move {
        let anon = session.get().await;
        let (ctx, mid) = context(&session, &anon);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result = bili_api::dynamic::fetch_vote_info(&transport, &ctx, vote_id)
            .await
            .map_err(|e| e.detail().to_owned());
        let ok = result.is_ok();
        let _ = slint::invoke_from_event_loop(move || loaded(generation, result));
        // 关注的人的投票只有登录时取（基线 `isLogin`）。
        if ok && mid.is_some() {
            match bili_api::dynamic::fetch_followee_votes(&transport, &ctx, vote_id).await {
                Ok(list) => {
                    let _ = slint::invoke_from_event_loop(move || followee(generation, list));
                }
                Err(e) => eprintln!("[dyn-vote] 关注的人的投票：{}", e.detail()),
            }
        }
    });
}

fn loaded(generation: u64, result: Result<VoteInfo, String>) {
    let failed = with_state(|s| {
        let c = &mut s.current;
        if c.generation != generation {
            return None;
        }
        match result {
            Ok(info) => {
                c.selected = info.my_votes.clone().unwrap_or_default();
                c.panel = VotePanel::new(&info, now_ms());
                c.info = Some(info);
                Some(None)
            }
            Err(e) => Some(Some(e)),
        }
    })
    .flatten();
    let Some(failed) = failed else { return };
    if let Some(e) = failed {
        // 基线：读不到就提示、不开面板。
        close();
        toast(if e.is_empty() {
            "投票信息读取失败"
        } else {
            &e
        });
        return;
    }
    publish(true);
}

fn followee(generation: u64, list: Vec<FolloweeVote>) {
    with_state(|s| {
        if s.current.generation == generation {
            s.current.followee = list;
        }
    });
    publish(false);
}

/// 把当前状态写到界面。`reset_percent`：按面板初值重置「显示比例」。
fn publish(reset_percent: bool) {
    let Some((app, c)) = with_state(|s| {
        let app = s.window.upgrade()?;
        let c = &s.current;
        let info = c.info.as_ref()?;
        let offset = chrono::Local::now().offset().local_minus_utc();
        let options: Vec<DynVoteOption> = info
            .options
            .iter()
            .zip(
                c.panel
                    .percentages
                    .iter()
                    .copied()
                    .chain(std::iter::repeat(0.0)),
            )
            .map(|(o, p)| DynVoteOption {
                text: o.opt_desc.clone().unwrap_or_default().into(),
                selected: o.opt_idx.is_some_and(|i| c.selected.contains(&i)),
                #[allow(clippy::cast_possible_truncation)]
                percent: p as f32,
                percent_text: dyn_attach::vote_percent_text(p).into(),
            })
            .collect();
        let followee: Vec<SharedString> = c
            .followee
            .iter()
            .map(|f| {
                let picks: Vec<&str> = f
                    .votes
                    .iter()
                    .filter_map(|v| {
                        info.options
                            .iter()
                            .find(|o| o.opt_idx == Some(*v))
                            .and_then(|o| o.opt_desc.as_deref())
                    })
                    .collect();
                format!("{} 投给了 {}", f.name, picks.join("、")).into()
            })
            .collect();
        let view = (
            info.title.clone().unwrap_or_default(),
            info.desc.clone().unwrap_or_default(),
            info.end_time
                .map(|t| {
                    format!(
                        "至 {}",
                        display_format::full_date_seconds(t, i64::from(offset))
                    )
                })
                .unwrap_or_default(),
            display_format::count(info.join_num),
            c.panel.clone(),
            dyn_attach::vote_counter_text(c.selected.len(), c.panel.max_choices),
            !c.selected.is_empty(),
            options,
            followee,
        );
        Some((app, view))
    })
    .flatten() else {
        return;
    };
    let (title, desc, deadline, joined, panel, counter, can_submit, options, followee) = c;
    let ui = app.global::<DynVote>();
    ui.set_loading(false);
    ui.set_title(title.into());
    ui.set_desc(desc.into());
    ui.set_deadline(deadline.into());
    ui.set_joined(joined.into());
    ui.set_status(panel.status_label.into());
    ui.set_can_vote(panel.can_vote);
    ui.set_counter(counter.into());
    ui.set_can_submit(can_submit);
    if reset_percent {
        ui.set_show_percent(panel.show_percentage);
    }
    ui.set_options(ModelRc::from(Rc::new(VecModel::from(options))));
    ui.set_followee(ModelRc::from(Rc::new(VecModel::from(followee))));
}

fn close() {
    with_state(|s| {
        s.current.generation += 1;
        s.current.info = None;
    });
    if let Some(app) = with_state(|s| s.window.upgrade()).flatten() {
        app.global::<DynVote>().set_shown(false);
    }
}

/// 点选项（基线 `_onSelected`）。
pub fn toggle(i: usize) {
    let changed = with_state(|s| {
        let c = &mut s.current;
        if !c.panel.can_vote {
            return false;
        }
        let Some(opt) = c.info.as_ref().and_then(|x| x.options.get(i)?.opt_idx) else {
            return false;
        };
        let on = !c.selected.contains(&opt);
        c.selected = dyn_attach::vote_toggle(&c.selected, opt, on, c.panel.max_choices);
        true
    })
    .unwrap_or(false);
    if changed {
        publish(false);
    }
}

/// 投票（基线 `RustDynamic.doVote`）。成功后按新结果重算面板（已完成、显示占比）。
fn submit() {
    let job = with_state(|s| {
        let c = &s.current;
        if !c.panel.can_vote || c.selected.is_empty() {
            return None;
        }
        Some((
            c.generation,
            c.vote_id,
            c.dyn_id,
            c.selected.clone(),
            s.rt.clone(),
            s.session.clone(),
        ))
    })
    .flatten();
    let Some((generation, vote_id, dyn_id, votes, rt, session)) = job else {
        return;
    };
    let Some(app) = with_state(|s| s.window.upgrade()).flatten() else {
        return;
    };
    let ui = app.global::<DynVote>();
    let anonymous = ui.get_anonymous();
    ui.set_submitting(true);
    rt.spawn(async move {
        let anon = session.get().await;
        let (ctx, mid) = context(&session, &anon);
        let result = if mid.is_none() {
            Err("账号未登录".to_owned())
        } else {
            let transport = ReqwestTransport::new(TransportConfig::default());
            bili_api::dynamic::send_do_vote(
                &transport, &ctx, vote_id, &votes, anonymous, dyn_id, mid,
            )
            .await
            .map_err(|e| e.detail().to_owned())
        };
        let _ = slint::invoke_from_event_loop(move || voted(generation, result));
    });
}

fn voted(generation: u64, result: Result<VoteInfo, String>) {
    if let Some(app) = with_state(|s| s.window.upgrade()).flatten() {
        app.global::<DynVote>().set_submitting(false);
    }
    let ok = with_state(|s| {
        let c = &mut s.current;
        if c.generation != generation {
            return None;
        }
        match result {
            Ok(info) => {
                c.panel = VotePanel::from_parts(
                    &c.selected,
                    info.end_time,
                    info.choice_cnt,
                    &info.options.iter().map(|o| o.cnt).collect::<Vec<_>>(),
                    now_ms(),
                );
                c.info = Some(info);
                Some(Ok(()))
            }
            Err(e) => Some(Err(e)),
        }
    })
    .flatten();
    match ok {
        Some(Ok(())) => publish(true),
        Some(Err(e)) => toast(if e.is_empty() {
            "投票提交失败"
        } else {
            &e
        }),
        None => {}
    }
}
