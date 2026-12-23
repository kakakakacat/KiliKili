//! 发评论 / 发动态后的「反诈」自检规则（#612）：评论或动态发出去以后，换成
//! 无账号的视角再找一遍，判断它是正常可见、仅自己可见（shadow ban）还是
//! 已经不可见。
//!
//! 原实现在 `v0.1.0:lib/utils/reply_utils.dart`（`ReplyUtils._checkReply`，
//! 参考 freedom-introvert/biliSendCommAntifraud）与 `v0.1.0:lib/utils/request_utils.dart`
//! （`RequestUtils.checkCreatedDyn`）。这里放与宿主无关的部分：
//!
//! - 什么时候查（设置开关、发布方式）与查之前等多久；
//! - 评论自检按什么顺序取哪几页（[`ReplyCheck`] 状态机），每一步的结果怎么
//!   归成 [`ReplyVerdict`]；
//! - 结论的文案与「要不要给申诉入口」。
//!
//! 请求本身（匿名 / 登录两种上下文、翻页）在 `bili_api::antifraud`；弹窗、
//! 复制、打开申诉页是宿主的事。

use std::time::Duration;

use crate::settings::{Settings, keys};

/// 发评论后自动检查前等多久（基线 `Future.pause(8s)`）：服务端要一会儿才
/// 把新评论放进匿名可见的列表。手动检查不等。
pub const REPLY_CHECK_DELAY: Duration = Duration::from_secs(8);

/// 发布 / 转发动态后自动检查前等多久（基线 `Future.pause(5s)`）。
pub const DYN_CHECK_DELAY: Duration = Duration::from_secs(5);

/// 楼中楼不可见时服务端给的业务码（基线 `RustReply.codeReplyInvisible`）。
pub const CODE_REPLY_INVISIBLE: i64 = 12022;

/// 申诉页（基线 `…/appeal?` + `ThemeUtils.themeUrl(isDark)`）。评论与动态
/// 用的是同一个页面。
#[must_use]
pub fn appeal_url(dark: bool) -> String {
    format!(
        "https://www.bilibili.com/h5/comment/appeal?native.theme={}&night={}",
        if dark { 2 } else { 1 },
        u8::from(dark)
    )
}

/// 楼中楼翻页的上限。基线是 `for (i = 1; ; i++)`，靠「出错或空页」停下；
/// 服务端一直回同一页时会死循环，这里给个远超正常楼层页数的兜底。
pub const MAX_FLOOR_PAGES: u32 = 500;

// ─────────────────────────── 什么时候查 ───────────────────────────

/// 评论自检用哪一种。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyCheckMode {
    /// 交给第三方 App「哔哩发评反诈」（只在 Android，基线
    /// `PiliAndroidHelper.biliSendCommAntifraud`）。拉起它是平台调用。
    External,
    /// 本 App 自己查（[`ReplyCheck`]）。
    Builtin,
}

/// 评论自检走哪一种；`None` 表示不查。
///
/// - 自动（发送成功后）：「发评反诈」或「使用哔哩发评反诈」任一开着才查
///   （基线 `enableCommAntifraud || biliSendCommAntifraud`）；
/// - 手动（菜单「检查评论」）：总是查；
/// - 两种情形下，「使用哔哩发评反诈」开着（只在 Android 生效，见
///   [`Settings::bili_send_comm_antifraud`]）就交给第三方 App。
#[must_use]
pub fn reply_check_mode(settings: &Settings, is_manual: bool) -> Option<ReplyCheckMode> {
    let external = settings.bili_send_comm_antifraud();
    if !is_manual && !external && !settings.bool(keys::ENABLE_COMM_ANTIFRAUD) {
        return None;
    }
    Some(if external {
        ReplyCheckMode::External
    } else {
        ReplyCheckMode::Builtin
    })
}

/// 动态发出去后怎么发的（决定要不要自动检查）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DynSent {
    /// 发布新动态。`private`：仅自己可见；`scheduled`：定时发布。
    Create { private: bool, scheduled: bool },
    /// 转发。
    Repost,
    /// 编辑已有动态（基线编辑成功后不检查）。
    Edit,
}

/// 发布 / 转发成功后要不要自动检查动态（基线 `checkCreatedDyn` 的调用点与
/// `Pref.enableCreateDynAntifraud`）：仅自己可见与定时发布的动态匿名本来就
/// 看不到，不查；编辑不查。
#[must_use]
pub fn should_check_dyn(settings: &Settings, sent: DynSent) -> bool {
    if !settings.bool(keys::ENABLE_CREATE_DYN_ANTIFRAUD) {
        return false;
    }
    match sent {
        DynSent::Create { private, scheduled } => !private && !scheduled,
        DynSent::Repost => true,
        DynSent::Edit => false,
    }
}

// ─────────────────────────── 评论自检 ───────────────────────────

/// 要检查的那条评论。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyCheckTarget {
    pub oid: i64,
    /// 评论区类型（1 视频、17 动态……）。
    pub kind: i64,
    /// 这条评论的 rpid。
    pub id: i64,
    /// 楼主的 rpid；0 = 它自己是根评论。
    pub root: i64,
    /// 评论正文（只用来拼结论文案）。
    pub message: String,
}

/// 下一步要取的东西。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyFetch {
    /// 无账号取根评论列表第一页，按时间排序（`/x/v2/reply/main`）。
    AnonMainList,
    /// 取一页楼中楼（`/x/v2/reply/reply`）。`login`：带登录态（Cookie +
    /// 主账号 csrf）还是无账号。
    Floor { login: bool, root: i64, page: u32 },
}

/// 上一步取回来的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplyObservation {
    /// 取到了：这一页有没有这条评论、这一页是不是空的。
    Page { found: bool, empty: bool },
    /// 失败：业务码（有的话）与说明。
    Failed { code: Option<i64>, detail: String },
}

/// 评论自检的结论。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplyVerdict {
    /// 无账号能找到，正常。
    Visible,
    /// 根评论：无账号翻评论区找不到，但无账号能直接打开这一楼——疑似评论区
    /// 被戒严或者是自己的稿件（只有自动检查会给这个结论）。
    Suspicious,
    /// 登录能看到、无账号看不到：仅自己可见。
    ShadowBan,
    /// 无账号看不到这一楼，服务端给了别的理由。`detail` 为 `None` 时是楼中楼
    /// 两种视角都没翻到。
    Invisible { detail: Option<String> },
    /// 根评论：登录态都打不开这一楼。
    NotFound,
    /// 第一步取根评论列表就失败了：不是结论，宿主只提示一句（基线 toast）。
    MainListFailed { detail: String },
}

impl ReplyVerdict {
    /// 是不是「有问题」的结论（基线 `isBan`：标题标红、给「申诉」按钮）。
    #[must_use]
    pub const fn is_ban(&self) -> bool {
        matches!(
            self,
            Self::ShadowBan | Self::Invisible { .. } | Self::NotFound
        )
    }

    /// 结论文案（基线 `showReplyCheckResult` 的正文；`MainListFailed` 是
    /// toast 的那一句）。
    #[must_use]
    pub fn message(&self, target: &ReplyCheckTarget) -> String {
        let msg = &target.message;
        match self {
            Self::Visible => format!("无账号状态下找到了你的评论，评论正常！\n\n你的评论：{msg}"),
            Self::Suspicious => format!(
                "你评论状态有点可疑，虽然无账号翻找评论区获取不到你的评论，但是无账号可通过\n\
                 https://api.bilibili.com/x/v2/reply/reply?oid={}&pn=1&ps=20&root={}&type={}\n\
                 获取你的评论，疑似评论区被戒严或者这是你的视频。\n\n你的评论：{msg}",
                target.oid, target.id, target.kind
            ),
            Self::ShadowBan => format!("你的评论被shadow ban（仅自己可见）！\n\n你的评论: {msg}"),
            Self::Invisible { detail: Some(d) } => format!("评论不可见({d}): {msg}"),
            Self::Invisible { detail: None } => format!("评论不可见: {msg}"),
            Self::NotFound => format!("无法找到你的评论。\n\n你的评论：{msg}"),
            Self::MainListFailed { detail } => format!("获取评论主列表时发生错误：{detail}"),
        }
    }
}

/// 评论自检结论的标题（基线弹窗标题）。
pub const REPLY_CHECK_TITLE: &str = "评论检查结果";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// 根评论：无账号翻根评论列表。
    MainList,
    /// 根评论：登录态打开这一楼。
    LoginOwnFloor,
    /// 根评论：无账号打开这一楼。
    AnonOwnFloor,
    /// 楼中楼：无账号逐页翻楼主那一楼。
    AnonFloor(u32),
    /// 楼中楼：登录态逐页翻。
    LoginFloor(u32),
}

/// 一步的结果：要么再取一样东西，要么有结论了。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplyStep {
    Fetch(ReplyFetch),
    Done(ReplyVerdict),
}

/// 评论自检的顺序（基线 `ReplyUtils._checkReply`），做成状态机，请求由调用方
/// 发：[`Self::new`] 给第一步，之后每取回一样东西交给 [`Self::feed`]。
///
/// 根评论（`root == 0`）：
/// 1. 无账号按时间取根评论列表第一页，找到 → 正常；取失败 → 只提示失败；
/// 2. 登录态打开这一楼（`root = id`），失败 → 找不到；
/// 3. 无账号打开这一楼：失败且业务码 12022 → 仅自己可见，其他失败 → 不可见
///    （带服务端理由）；成功 → 手动检查算正常，自动检查算可疑。
///
/// 楼中楼：无账号从第 1 页往后翻楼主那一楼，找到 → 正常；翻到出错或空页就
/// 换登录态从头翻，找到 → 仅自己可见；还是没有 → 不可见。
#[derive(Debug, Clone)]
pub struct ReplyCheck {
    target: ReplyCheckTarget,
    is_manual: bool,
    stage: Stage,
}

impl ReplyCheck {
    /// 开始检查，同时给出第一步。
    #[must_use]
    pub fn new(target: ReplyCheckTarget, is_manual: bool) -> (Self, ReplyStep) {
        let stage = if target.root == 0 {
            Stage::MainList
        } else {
            Stage::AnonFloor(1)
        };
        let me = Self {
            target,
            is_manual,
            stage,
        };
        let step = ReplyStep::Fetch(me.fetch());
        (me, step)
    }

    #[must_use]
    pub const fn target(&self) -> &ReplyCheckTarget {
        &self.target
    }

    fn fetch(&self) -> ReplyFetch {
        let t = &self.target;
        match self.stage {
            Stage::MainList => ReplyFetch::AnonMainList,
            Stage::LoginOwnFloor => ReplyFetch::Floor {
                login: true,
                root: t.id,
                page: 1,
            },
            Stage::AnonOwnFloor => ReplyFetch::Floor {
                login: false,
                root: t.id,
                page: 1,
            },
            Stage::AnonFloor(page) => ReplyFetch::Floor {
                login: false,
                root: t.root,
                page,
            },
            Stage::LoginFloor(page) => ReplyFetch::Floor {
                login: true,
                root: t.root,
                page,
            },
        }
    }

    fn go(&mut self, stage: Stage) -> ReplyStep {
        self.stage = stage;
        ReplyStep::Fetch(self.fetch())
    }

    /// 交上一步的结果，得到下一步。
    pub fn feed(&mut self, obs: ReplyObservation) -> ReplyStep {
        use ReplyObservation::{Failed, Page};
        match (self.stage, obs) {
            (Stage::MainList, Failed { detail, .. }) => {
                ReplyStep::Done(ReplyVerdict::MainListFailed { detail })
            }
            (Stage::MainList, Page { found: true, .. }) => ReplyStep::Done(ReplyVerdict::Visible),
            (Stage::MainList, Page { .. }) => self.go(Stage::LoginOwnFloor),

            (Stage::LoginOwnFloor, Failed { .. }) => ReplyStep::Done(ReplyVerdict::NotFound),
            (Stage::LoginOwnFloor, Page { .. }) => self.go(Stage::AnonOwnFloor),

            (Stage::AnonOwnFloor, Failed { code, detail }) => {
                ReplyStep::Done(if code == Some(CODE_REPLY_INVISIBLE) {
                    ReplyVerdict::ShadowBan
                } else {
                    ReplyVerdict::Invisible {
                        detail: Some(detail),
                    }
                })
            }
            (Stage::AnonOwnFloor, Page { .. }) => ReplyStep::Done(if self.is_manual {
                ReplyVerdict::Visible
            } else {
                ReplyVerdict::Suspicious
            }),

            (Stage::AnonFloor(_), Page { found: true, .. }) => {
                ReplyStep::Done(ReplyVerdict::Visible)
            }
            (Stage::AnonFloor(page), Page { empty: false, .. }) if page < MAX_FLOOR_PAGES => {
                self.go(Stage::AnonFloor(page + 1))
            }
            (Stage::AnonFloor(_), _) => self.go(Stage::LoginFloor(1)),

            (Stage::LoginFloor(_), Page { found: true, .. }) => {
                ReplyStep::Done(ReplyVerdict::ShadowBan)
            }
            (Stage::LoginFloor(page), Page { empty: false, .. }) if page < MAX_FLOOR_PAGES => {
                self.go(Stage::LoginFloor(page + 1))
            }
            (Stage::LoginFloor(_), _) => ReplyStep::Done(ReplyVerdict::Invisible { detail: None }),
        }
    }
}

// ─────────────────────────── 动态自检 ───────────────────────────

/// 动态自检结论的标题（基线弹窗标题）。
pub const DYN_CHECK_TITLE: &str = "动态检查结果";

/// 动态自检的结论文案（基线 `checkCreatedDyn`）：无账号取得到详情就是正常，
/// 取不到就当仅自己可见。`dyn_text` 是发布时的正文（手动检查时没有）。
#[must_use]
pub fn dyn_check_message(visible: bool, dyn_text: Option<&str>) -> String {
    let head = if visible {
        "无账号状态下找到了你的动态，动态正常！"
    } else {
        "你的动态被shadow ban（仅自己可见）！"
    };
    match dyn_text {
        Some(t) => format!("{head} \n\n动态内容: {t}"),
        None => head.to_owned(),
    }
}

/// 申诉前复制到剪贴板的链接（基线：动态是 opus 链接；评论按评论区类型，视频
/// 是 BV 号，由 `bili_api::antifraud` 换算，动态是 opus 链接，其余不复制）。
#[must_use]
pub fn opus_url(id: impl std::fmt::Display) -> String {
    format!("https://www.bilibili.com/opus/{id}")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::settings::HostPlatform;

    fn target(root: i64) -> ReplyCheckTarget {
        ReplyCheckTarget {
            oid: 10,
            kind: 1,
            id: 99,
            root,
            message: "hi".to_owned(),
        }
    }

    fn page(found: bool, empty: bool) -> ReplyObservation {
        ReplyObservation::Page { found, empty }
    }

    fn failed(code: Option<i64>) -> ReplyObservation {
        ReplyObservation::Failed {
            code,
            detail: "啥".to_owned(),
        }
    }

    fn floor(login: bool, root: i64, page: u32) -> ReplyStep {
        ReplyStep::Fetch(ReplyFetch::Floor { login, root, page })
    }

    fn done(v: ReplyVerdict) -> ReplyStep {
        ReplyStep::Done(v)
    }

    #[test]
    fn root_reply_found_anonymously_is_visible() {
        let (mut c, s) = ReplyCheck::new(target(0), false);
        assert_eq!(s, ReplyStep::Fetch(ReplyFetch::AnonMainList));
        assert_eq!(c.feed(page(true, false)), done(ReplyVerdict::Visible));
    }

    #[test]
    fn root_reply_main_list_failure_only_reports_it() {
        let (mut c, _) = ReplyCheck::new(target(0), false);
        assert_eq!(
            c.feed(failed(Some(-400))),
            done(ReplyVerdict::MainListFailed {
                detail: "啥".to_owned()
            })
        );
    }

    #[test]
    fn root_reply_missing_walks_login_then_anon_own_floor() {
        // 登录也打不开 → 找不到
        let (mut c, _) = ReplyCheck::new(target(0), false);
        assert_eq!(c.feed(page(false, false)), floor(true, 99, 1));
        assert_eq!(c.feed(failed(None)), done(ReplyVerdict::NotFound));

        // 匿名打不开、12022 → 仅自己可见
        let (mut c, _) = ReplyCheck::new(target(0), false);
        c.feed(page(false, true));
        assert_eq!(c.feed(page(false, true)), floor(false, 99, 1));
        assert_eq!(c.feed(failed(Some(12022))), done(ReplyVerdict::ShadowBan));

        // 匿名打不开、别的码 → 不可见（带理由）
        let (mut c, _) = ReplyCheck::new(target(0), false);
        c.feed(page(false, false));
        c.feed(page(false, false));
        assert_eq!(
            c.feed(failed(Some(-404))),
            done(ReplyVerdict::Invisible {
                detail: Some("啥".to_owned())
            })
        );
    }

    #[test]
    fn root_reply_anon_floor_ok_is_suspicious_only_when_automatic() {
        let (mut c, _) = ReplyCheck::new(target(0), false);
        c.feed(page(false, false));
        c.feed(page(false, false));
        assert_eq!(c.feed(page(false, false)), done(ReplyVerdict::Suspicious));

        let (mut c, _) = ReplyCheck::new(target(0), true);
        c.feed(page(false, false));
        c.feed(page(false, false));
        assert_eq!(c.feed(page(false, false)), done(ReplyVerdict::Visible));
    }

    #[test]
    fn sub_reply_pages_anon_then_login() {
        let (mut c, s) = ReplyCheck::new(target(7), false);
        assert_eq!(s, floor(false, 7, 1));
        assert_eq!(c.feed(page(false, false)), floor(false, 7, 2));
        assert_eq!(c.feed(page(true, false)), done(ReplyVerdict::Visible));

        let (mut c, _) = ReplyCheck::new(target(7), false);
        c.feed(page(false, false));
        // 空页 → 换登录态从第 1 页翻
        assert_eq!(c.feed(page(false, true)), floor(true, 7, 1));
        assert_eq!(c.feed(page(false, false)), floor(true, 7, 2));
        assert_eq!(c.feed(page(true, false)), done(ReplyVerdict::ShadowBan));

        let (mut c, _) = ReplyCheck::new(target(7), true);
        // 出错同样换登录态；登录也出错 → 不可见
        assert_eq!(c.feed(failed(None)), floor(true, 7, 1));
        assert_eq!(
            c.feed(failed(None)),
            done(ReplyVerdict::Invisible { detail: None })
        );
    }

    #[test]
    fn sub_reply_paging_is_bounded() {
        let (mut c, _) = ReplyCheck::new(target(7), false);
        let mut last = None;
        for _ in 0..(MAX_FLOOR_PAGES * 2 + 5) {
            match c.feed(page(false, false)) {
                ReplyStep::Done(v) => {
                    last = Some(v);
                    break;
                }
                ReplyStep::Fetch(_) => {}
            }
        }
        assert_eq!(last, Some(ReplyVerdict::Invisible { detail: None }));
    }

    #[test]
    fn verdict_texts_and_ban_flags_match_baseline() {
        let t = target(0);
        assert!(!ReplyVerdict::Visible.is_ban());
        assert!(!ReplyVerdict::Suspicious.is_ban());
        assert!(ReplyVerdict::ShadowBan.is_ban());
        assert!(ReplyVerdict::NotFound.is_ban());
        assert!(ReplyVerdict::Invisible { detail: None }.is_ban());
        assert_eq!(
            ReplyVerdict::Visible.message(&t),
            "无账号状态下找到了你的评论，评论正常！\n\n你的评论：hi"
        );
        assert_eq!(
            ReplyVerdict::ShadowBan.message(&t),
            "你的评论被shadow ban（仅自己可见）！\n\n你的评论: hi"
        );
        assert_eq!(
            ReplyVerdict::Invisible {
                detail: Some("x".to_owned())
            }
            .message(&t),
            "评论不可见(x): hi"
        );
        assert!(
            ReplyVerdict::Suspicious
                .message(&t)
                .contains("reply?oid=10&pn=1&ps=20&root=99&type=1\n获取你的评论")
        );
        assert_eq!(
            dyn_check_message(true, Some("正文")),
            "无账号状态下找到了你的动态，动态正常！ \n\n动态内容: 正文"
        );
        assert_eq!(
            dyn_check_message(false, None),
            "你的动态被shadow ban（仅自己可见）！"
        );
    }

    #[test]
    fn appeal_url_carries_theme() {
        assert_eq!(
            appeal_url(true),
            "https://www.bilibili.com/h5/comment/appeal?native.theme=2&night=1"
        );
        assert!(appeal_url(false).ends_with("?native.theme=1&night=0"));
    }

    #[test]
    fn when_to_check() {
        let mut desktop = Settings::new(HostPlatform::current());
        assert_eq!(reply_check_mode(&desktop, false), None);
        assert_eq!(
            reply_check_mode(&desktop, true),
            Some(ReplyCheckMode::Builtin)
        );
        desktop.set(keys::ENABLE_COMM_ANTIFRAUD, true).unwrap();
        assert_eq!(
            reply_check_mode(&desktop, false),
            Some(ReplyCheckMode::Builtin)
        );

        let mut android = Settings::new(HostPlatform {
            mobile: true,
            touch: true,
            ios: false,
            android: true,
            tablet: false,
            debug: false,
        });
        android.set(keys::BILI_SEND_COMM_ANTIFRAUD, true).unwrap();
        assert_eq!(
            reply_check_mode(&android, false),
            Some(ReplyCheckMode::External)
        );
        assert_eq!(
            reply_check_mode(&android, true),
            Some(ReplyCheckMode::External)
        );
        // 桌面上这个开关不生效。
        desktop.set(keys::BILI_SEND_COMM_ANTIFRAUD, true).unwrap();
        assert_eq!(
            reply_check_mode(&desktop, true),
            Some(ReplyCheckMode::Builtin)
        );

        let sent = DynSent::Create {
            private: false,
            scheduled: false,
        };
        assert!(!should_check_dyn(&desktop, sent));
        desktop
            .set(keys::ENABLE_CREATE_DYN_ANTIFRAUD, true)
            .unwrap();
        assert!(should_check_dyn(&desktop, sent));
        assert!(should_check_dyn(&desktop, DynSent::Repost));
        assert!(!should_check_dyn(&desktop, DynSent::Edit));
        assert!(!should_check_dyn(
            &desktop,
            DynSent::Create {
                private: true,
                scheduled: false
            }
        ));
        assert!(!should_check_dyn(
            &desktop,
            DynSent::Create {
                private: false,
                scheduled: true
            }
        ));
    }
}
