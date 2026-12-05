//! 「分享至消息」面板（#560，EPIC #354 模块 8；基线 `PageUtils.pmShare` +
//! `SharePanel`）。
//!
//! 卡片内容由各入口用 `bili_domain::im_share::ShareCard` 的构造函数给（详情页
//! 分享菜单 `share.rs`、动态卡片菜单 `dyn_menu.rs`、专栏页 `article.rs`）；面板上
//! 的人怎么来、选回来的人放哪、发送与结果归纳都在 Rust（`im_share`、
//! `bili_api::grpc_im::pm_share`）。这里只管什么时候取、怎么摆。
//!
//! - **打开**（[`open`]）：没登录提示「请先登录」（基线入口本身大多只在登录后
//!   显示）。先取「最近聊过的人」（`share_list`，取失败当空）；为空时先进通讯录
//!   选人（[`crate::follow::open_contact`]`(true)`），选了就带着这个人、没选就空着
//!   打开面板（基线 `userList.isEmpty` 分支）。
//! - **面板**：点人切换选中；「更多」进通讯录选人，选回来的人（已选中）挪到最前
//!   面、横排滚回开头；附言最多 100 字（`im_share::clip_message`）。
//! - **发送**：一个人都没选提示「请选择分享的用户」；否则逐人先发卡片再发附言
//!   （`grpc_im::pm_share`，每条消息各一个 `dev_id`），按结果提示「分享成功 /
//!   分享失败 / 部分分享失败」，全部成功才关面板。发送中按钮变灰，不能重复点。
//!
//! 调试：`KK_NAV=…:whisper-share-demo` 摆一个不发请求的面板（两个假联系人），
//! `whisper-share-toggle=n` 点第 n 个人，`whisper-share-add` 点「更多」，
//! `whisper-share-text=附言` 填附言，`whisper-share-close` 关面板。没有「发送」
//! 的调试动作——本机有真实登录凭据时会真的发出去。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::grpc_im::PmShare as PmShareJob;
use bili_api::http::TransportConfig;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::image_url;
use bili_domain::im_share::{self, ShareCard, ShareOutcome, ShareReceiver};
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::Covers;
use crate::session::Session;
use crate::{AppWindow, PmShare, ShareUser};

/// 进通讯录是为了什么（回来时怎么处理）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Awaiting {
    /// 最近联系人为空，打开面板前先选一个。
    Initial,
    /// 面板上点了「更多」。
    Add,
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    /// 这次要分享的卡片；面板关了就清掉。
    card: Option<ShareCard>,
    users: Vec<ShareReceiver>,
    model: Rc<VecModel<ShareUser>>,
    awaiting: Option<Awaiting>,
    sending: bool,
    /// 每次打开加一，丢掉上一次的「最近联系人」结果。
    generation: u64,
    scroll_token: i32,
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

pub(super) fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let model = Rc::new(VecModel::<ShareUser>::default());
    let ui = app.global::<PmShare>();
    ui.set_users(ModelRc::from(model.clone()));
    ui.on_toggle(toggle);
    ui.on_add(add);
    ui.on_edited(edited);
    ui.on_send(send);
    ui.on_close(close);
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        card: None,
        users: Vec::new(),
        model,
        awaiting: None,
        sending: false,
        generation: 0,
        scroll_token: 0,
    }));
}

/// 分享一张卡片：取最近联系人，然后打开面板（或先进通讯录选人）。
pub fn open(card: ShareCard) {
    let job = with_state(|s| {
        s.session.main_account().and_then(|a| a.mid())?;
        s.generation += 1;
        s.card = Some(card);
        s.users.clear();
        s.awaiting = None;
        s.sending = false;
        Some((s.generation, s.rt.clone(), s.session.clone()))
    })
    .flatten();
    let Some((generation, rt, session)) = job else {
        toast("请先登录");
        return;
    };
    if let Some(app) = window() {
        let ui = app.global::<PmShare>();
        ui.set_message("".into());
        ui.set_sending(false);
    }
    rt.spawn(async move {
        let anon = session.get().await;
        let ctx = session.grpc_context(&anon);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let result =
            bili_api::grpc_im::share_list(&transport, &ctx, im_share::SHARE_LIST_SIZE).await;
        if let Err(e) = &result {
            eprintln!("[pm-share] 取最近联系人失败：{}", e.detail());
        }
        let _ = slint::invoke_from_event_loop(move || {
            let targets = result.unwrap_or_default();
            listed(generation, &im_share::receivers_from_targets(&targets));
        });
    });
}

fn listed(generation: u64, users: &[ShareReceiver]) {
    let empty = with_state(|s| {
        if s.generation != generation || s.card.is_none() {
            return None;
        }
        s.users = users.to_vec();
        if s.users.is_empty() {
            s.awaiting = Some(Awaiting::Initial);
        }
        Some(s.users.is_empty())
    })
    .flatten();
    match empty {
        Some(true) => crate::follow::open_contact(true),
        Some(false) => show(),
        None => {}
    }
}

/// 把面板摆出来（或从通讯录回来时重新露出来）。
fn show() {
    with_state(|s| {
        publish(s);
        load_faces(s);
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<PmShare>();
            ui.set_scroll_token(s.scroll_token);
            ui.set_shown(true);
        }
    });
}

fn avatar_url(raw: &str) -> String {
    if raw.is_empty() {
        String::new()
    } else {
        image_url::thumbnail(raw, image_url::DEFAULT_QUALITY)
    }
}

fn publish(s: &State) {
    let rows: Vec<ShareUser> = s
        .users
        .iter()
        .map(|u| {
            let url = avatar_url(&u.avatar);
            let face = s
                .covers
                .cached(&url)
                .map(Image::from_rgba8)
                .unwrap_or_default();
            ShareUser {
                name: u.name.as_str().into(),
                face,
                face_url: url.into(),
                selected: u.selected,
            }
        })
        .collect();
    s.model.set_vec(rows);
}

fn load_faces(s: &State) {
    for row in 0..s.model.row_count() {
        let Some(url) = s
            .model
            .row_data(row)
            .map(|u| u.face_url.to_string())
            .filter(|u| !u.is_empty())
        else {
            continue;
        };
        if s.covers.cached(&url).is_some() {
            continue;
        }
        let covers = s.covers.clone();
        s.rt.spawn(async move {
            if let Some(px) = covers.load(&url).await {
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| {
                        let image = Image::from_rgba8(px);
                        for row in 0..s.model.row_count() {
                            if let Some(mut u) = s.model.row_data(row)
                                && u.face_url.as_str() == url
                            {
                                u.face = image.clone();
                                s.model.set_row_data(row, u);
                            }
                        }
                    });
                });
            }
        });
    }
}

/// 点第 `i` 个人：切换选中。
fn toggle(i: i32) {
    with_state(|s| {
        let Some(i) = usize::try_from(i).ok().filter(|i| *i < s.users.len()) else {
            return;
        };
        s.users[i].selected = !s.users[i].selected;
        if let Some(mut row) = s.model.row_data(i) {
            row.selected = s.users[i].selected;
            s.model.set_row_data(i, row);
        }
    });
}

/// 「更多」：先把面板收起来，进通讯录选一个人。
fn add() {
    let ok = with_state(|s| {
        if s.card.is_none() || s.sending {
            return false;
        }
        s.awaiting = Some(Awaiting::Add);
        true
    })
    .unwrap_or(false);
    if !ok {
        return;
    }
    if let Some(app) = window() {
        app.global::<PmShare>().set_shown(false);
    }
    crate::follow::open_contact(true);
}

/// 通讯录选回来一个人（基线 `UserModel(selected: true)`）。
pub fn picked(mid: i64, name: String, avatar: String) {
    let ok = with_state(|s| {
        if s.awaiting.take().is_none() || s.card.is_none() {
            return false;
        }
        im_share::add_picked(
            &mut s.users,
            ShareReceiver {
                mid,
                name,
                avatar,
                selected: true,
            },
        );
        s.scroll_token = s.scroll_token.wrapping_add(1);
        true
    })
    .unwrap_or(false);
    if ok {
        show();
    }
}

/// 从通讯录什么都没选就回来了：照样把面板摆出来（最近联系人为空时就是空面板，
/// 同基线）。
pub fn contact_closed() {
    let ok = with_state(|s| s.awaiting.take().is_some() && s.card.is_some()).unwrap_or(false);
    if ok {
        show();
    }
}

/// 附言超过上限就截掉。
fn edited() {
    let Some(app) = window() else { return };
    let ui = app.global::<PmShare>();
    let text = ui.get_message();
    let clipped = im_share::clip_message(&text);
    if clipped.as_str() != text.as_str() {
        ui.set_message(clipped.into());
    }
}

fn send() {
    let message = window()
        .map(|app| app.global::<PmShare>().get_message().to_string())
        .unwrap_or_default();
    let job = with_state(|s| {
        if s.sending {
            return None;
        }
        let card = s.card.clone()?;
        let receivers = im_share::selected_mids(&s.users);
        if receivers.is_empty() {
            return Some(Err(()));
        }
        let me = s.session.main_account().and_then(|a| a.mid())?;
        s.sending = true;
        Some(Ok((
            card,
            receivers,
            me,
            s.generation,
            s.rt.clone(),
            s.session.clone(),
        )))
    })
    .flatten();
    let (card, receivers, me, generation, rt, session) = match job {
        Some(Ok(job)) => job,
        Some(Err(())) => {
            toast("请选择分享的用户");
            return;
        }
        None => return,
    };
    if let Some(app) = window() {
        app.global::<PmShare>().set_sending(true);
    }
    rt.spawn(async move {
        let anon = session.get().await;
        let ctx = session.grpc_context(&anon);
        let transport = ReqwestTransport::new(TransportConfig::default());
        let job = PmShareJob {
            sender_uid: me,
            receivers: &receivers,
            card: &card,
            message: &message,
            timestamp: chrono::Utc::now().timestamp(),
        };
        let outcome = bili_api::grpc_im::pm_share(&transport, &ctx, &job, new_dev_id).await;
        let _ = slint::invoke_from_event_loop(move || sent(generation, outcome));
    });
}

/// 每条消息一个 `dev_id`（见 `bili_api::grpc_im` 模块文档）。
fn new_dev_id() -> String {
    let mut bytes = [0_u8; 16];
    if let Err(e) = getrandom::fill(&mut bytes) {
        eprintln!("[pm-share] 取随机数失败：{e}");
    }
    bili_domain::im_chat::dev_id(bytes)
}

fn sent(generation: u64, outcome: ShareOutcome) {
    let same = with_state(|s| {
        s.sending = false;
        s.generation == generation
    })
    .unwrap_or(false);
    if let Some(app) = window() {
        app.global::<PmShare>().set_sending(false);
    }
    if same && outcome.closes_panel() {
        close();
    }
    match outcome {
        ShareOutcome::NoReceiver => toast("请选择分享的用户"),
        ShareOutcome::AllSucceeded => toast("分享成功"),
        ShareOutcome::AllFailed => toast("分享失败"),
        ShareOutcome::PartlyFailed => toast("部分分享失败"),
    }
}

/// 关面板（右上角「×」、点遮罩、返回键）。
fn close() {
    with_state(|s| {
        s.card = None;
        s.awaiting = None;
        s.users.clear();
        s.model.set_vec(Vec::new());
    });
    if let Some(app) = window() {
        app.global::<PmShare>().set_shown(false);
    }
}

/// 返回键：面板开着就先关它。
pub fn close_top() -> bool {
    let shown = window().is_some_and(|app| app.global::<PmShare>().get_shown());
    if shown {
        close();
    }
    shown
}

/// `KK_NAV` 里 `whisper-share…`，`rest` 是去掉 `-share` 之后的部分。
pub(super) fn debug_run(rest: &str) {
    if rest == "-demo" {
        let demo = |mid: i64, name: &str| ShareReceiver {
            mid,
            name: name.to_owned(),
            avatar: String::new(),
            selected: false,
        };
        with_state(|s| {
            s.generation += 1;
            s.card = Some(ShareCard::Video {
                aid: 0,
                title: "调试".to_owned(),
                cover: String::new(),
                author_name: String::new(),
                author_mid: 0,
            });
            s.users = vec![demo(1, "联系人甲"), demo(2, "一个名字很长很长的联系人乙")];
            s.awaiting = None;
            s.sending = false;
        });
        show();
    } else if rest == "-add" {
        add();
    } else if rest == "-close" {
        close();
    } else if let Some(t) = rest.strip_prefix("-text=") {
        if let Some(app) = window() {
            app.global::<PmShare>().set_message(t.into());
        }
        edited();
    } else if let Some(n) = rest.strip_prefix("-toggle=").and_then(|n| n.parse().ok()) {
        toggle(n);
    }
}
