//! 通讯录（#560，EPIC #354 模块 8；基线 `ContactPage`）。
//!
//! 「我的关注 / 我的粉丝」两个标签 + 右上角搜索。两份列表与搜索都沿用父模块的
//! [`List`](super::List) / [`load`](super::load)（`Which::Contact(n)`、关注搜索页），
//! 不另写列表：
//!
//! - 我的关注：基线 `FollowChildPage(mid, onSelect)` 不带关注页的控制器——全部
//!   关注、最近关注序、不显示关注按钮、没有共同关注；按 `total` 判到底。
//! - 我的粉丝：基线 `FansPage(showName: false)`，同粉丝页（网格、按 `total` 判到底）。
//!   选人模式下基线不能长按移除粉丝；非选人模式（消息页「⋮」菜单打开）基线能
//!   长按移除，这里没接（PR 里记了差异）。
//! - **选人模式**（分享面板打开，[`open_contact`]`(true)`）：点人就把这个人交给
//!   [`crate::whisper::pm_share::picked`] 并退出通讯录（从搜索页点的连搜索页一起
//!   退）；什么都没选就返回时 [`contact_left`] 告诉分享面板（基线 `userModel == null`）。
//! - 非选人模式：点人进个人空间（基线 `Get.toNamed('/member?mid=…')`）。
//!
//! 调试：`KK_NAV=…:follow-contact` 打开（非选人模式），`follow-contact-pick` 以
//! 选人模式打开（不经分享面板时选了人只会被丢掉），`follow-contact-tab=n` 切标签，
//! `follow-contact-open=n` 点当前标签第 n 个人，`follow-contact-search` 点右上角搜索。

use bili_domain::user_list::FollowUser;
use slint::ComponentHandle;

use super::{Which, arrange, load, main_mid, open_search_for, open_space, publish, scroll_top};
use super::{face_url, toast, window, with_state};
use crate::{AppWindow, Contact};

/// 通讯录的页号（`app.slint` 的 `page`）。
pub const CONTACT_PAGE: i32 = 67;

pub(super) fn install(app: &AppWindow) {
    let ui = app.global::<Contact>();
    ui.on_select_tab(select_tab);
    ui.on_clicked(clicked);
    ui.on_load_more(|t| load(Which::Contact(tab_index(t)), false));
    ui.on_retry(|t| super::retry(Which::Contact(tab_index(t))));
    ui.on_search(search);
    ui.on_arrange(|t, view, fresh| arrange(Which::Contact(tab_index(t)), &view, fresh));
}

fn tab_index(t: i32) -> usize {
    usize::from(t == 1)
}

/// 打开通讯录。`pick`：选人模式（分享面板「更多」、或最近联系人为空时）。每次
/// 都是新页面（基线每次 push 新的 `ContactPage`）。
pub fn open_contact(pick: bool) {
    let mid = with_state(|s| main_mid(s)).flatten();
    let Some(mid) = mid else {
        toast("请先登录");
        if pick {
            crate::whisper::pm_share::contact_closed();
        }
        return;
    };
    with_state(|s| {
        s.contact_mid = mid;
        s.contact_pick = pick;
        s.contact_tab = 0;
        // `reset` 加代数：上一次打开还在飞的结果回来会被丢掉。
        for l in &mut s.contact {
            l.reset();
        }
        publish(s, Which::Contact(0));
        publish(s, Which::Contact(1));
    });
    if let Some(app) = window() {
        app.global::<Contact>().set_tab(0);
        app.invoke_open_page(CONTACT_PAGE);
    }
    scroll_top(Which::Contact(0));
    scroll_top(Which::Contact(1));
    load(Which::Contact(0), true);
}

/// 切标签：第一次切到才取（基线 `TabBarView` 切过去才建子页）。
fn select_tab(t: i32) {
    let i = tab_index(t);
    let fetch = with_state(|s| {
        s.contact_tab = i;
        s.contact[i].untouched()
    })
    .unwrap_or(false);
    if let Some(app) = window() {
        app.global::<Contact>().set_tab(t.clamp(0, 1));
    }
    if fetch {
        load(Which::Contact(i), true);
    }
}

fn clicked(t: i32, i: i32) {
    let tab = tab_index(t);
    let picked = with_state(|s| {
        if !s.contact_pick {
            return None;
        }
        s.contact[tab].items.get(usize::try_from(i).ok()?).cloned()
    })
    .flatten();
    match picked {
        Some(u) => deliver(&u, 1),
        None => open_space(Which::Contact(tab), i),
    }
}

/// 右上角搜索：搜主账号的关注（基线 `FollowSearchPage(mid, isFromSelect)`）。
fn search() {
    let Some((mid, pick)) = with_state(|s| (s.contact_mid, s.contact_pick)) else {
        return;
    };
    open_search_for(mid, pick);
}

/// 选中了一个人：先退出选人模式、退 `pops` 页（通讯录，或搜索页 + 通讯录），再
/// 交给分享面板。顺序要紧——面板一露出来，返回键就先关面板了。
pub(super) fn deliver(u: &FollowUser, pops: usize) {
    with_state(|s| {
        s.contact_pick = false;
        s.search_pick = false;
    });
    for _ in 0..pops {
        crate::nav::back();
    }
    crate::whisper::pm_share::picked(u.mid, u.uname.clone().unwrap_or_default(), face_url(u));
}

/// 从通讯录返回（返回栈弹出这一页之前调，见 `nav::back`）：选人模式下什么都
/// 没选，告诉分享面板。
pub fn contact_left() {
    let was_picking = with_state(|s| {
        s.search_pick = false;
        std::mem::replace(&mut s.contact_pick, false)
    })
    .unwrap_or(false);
    if was_picking {
        crate::whisper::pm_share::contact_closed();
    }
}

/// `KK_NAV` 里 `follow-contact…`，`rest` 是去掉 `-contact` 之后的部分。
pub(super) fn debug_run(rest: &str) {
    if rest.is_empty() {
        open_contact(false);
    } else if rest == "-pick" {
        open_contact(true);
    } else if rest == "-search" {
        search();
    } else if let Some(n) = rest.strip_prefix("-tab=").and_then(|n| n.parse().ok()) {
        select_tab(n);
    } else if let Some(n) = rest.strip_prefix("-open=").and_then(|n| n.parse().ok()) {
        let tab = with_state(|s| s.contact_tab).unwrap_or(0);
        clicked(i32::from(tab == 1), n);
    }
}
