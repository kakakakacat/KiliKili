//! 「分享至消息」的卡片内容与发送结果归纳（issue #552，EPIC #354 模块 8）。
//!
//! 基线在六处调用点（视频 / 番剧 / 动态 / 专栏 / 直播 / 音频）各自用 Dart
//! 字面量拼一张 `content` Map，再交给 `RequestUtils.pmShare` 按内容选消息
//! 类型、先发卡片再发附言；分享面板 `SharePanel._onSend` 把多个收件人的
//! 结果归纳成「全部成功 / 全部失败 / 部分失败」。这些都是换宿主就要重写
//! 一遍的规则（AGENTS.md §2），下沉到这里：
//!
//! - [`ShareCard`]：六处调用点的卡片内容，字段与基线 JSON 一一对应；
//!   需要判断的取值（番剧标题、动态的 source / id / 标题 / 缩略图、番剧
//!   类型名）由这里的构造函数决定。
//! - [`ShareCard::msg_type`]：基线 `content['source'] is String` 的判定——
//!   只有直播卡的 `source` 是字符串，走通用分享卡，其余走分享卡 V2。
//! - [`ShareOutcome`]：多收件人结果的归纳。
//!
//! JSON 的编码在 `bili_api::im_content::encode_share`（领域层不碰 JSON，
//! 与 [`crate::im_content`] 同一条线），整段发送流程在
//! `bili_api::grpc_im::pm_share`。
//!
//! ## 基线里的 `null`
//!
//! 基线字面量里有些值是可空的（如番剧的 `url`、动态的作者名），为空时
//! `jsonEncode` 会写出 `"key":null` 而不是省掉这个键；只有动态卡的
//! `thumb` 是 `if (...)` 条件写入，空了就整键省掉。这里用 `Option` 表示
//! 前一种（编码时写 `null`），后一种在构造时就把空串归一成 `None`，编码
//! 时省键。两种行为都照搬，不擅自「修好」。

use serde::Serialize;

use crate::dyn_card::DynCard;
use crate::im::{ShareTarget, msg_type};
use crate::im_content::share_source;

/// 动态菜单「分享至消息」的三种来源（基线 `author_panel.dart` 按评论区
/// 类型查表：11 → 2、12 → 6、17 → 11）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum DynShareSource {
    /// 评论区类型 11：图文动态（`source` 2）。
    Draw,
    /// 评论区类型 12：专栏（`source` 6）。
    Article,
    /// 评论区类型 17：其余动态（`source` 11），id 用动态 id 而不是 rid。
    Dynamic,
}

impl DynShareSource {
    /// 按评论区类型取来源；表外的类型基线抛 `UnsupportedError`，这里
    /// 返回 `None`，由宿主提示。
    #[must_use]
    pub fn from_comment_type(comment_type: i64) -> Option<Self> {
        match comment_type {
            11 => Some(Self::Draw),
            12 => Some(Self::Article),
            17 => Some(Self::Dynamic),
            _ => None,
        }
    }

    /// 卡片里的 `source` 数字。
    #[must_use]
    pub fn source(self) -> i64 {
        match self {
            Self::Draw => share_source::ALBUM,
            Self::Article => share_source::ARTICLE,
            Self::Dynamic => share_source::DYNAMIC,
        }
    }
}

/// 直播卡 `source` 字段的字面值。它是协议内容（对方客户端按它认卡），
/// 不是界面文案，所以放在这里。
pub const LIVE_SOURCE: &str = "直播";

/// 专栏页分享卡的 `title` 字面值（基线写死，真正的标题放在 `headline`）。
pub const ARTICLE_TITLE: &str = "- 哔哩哔哩专栏";

/// 一张要分享出去的卡片。各变体的字段照基线字面量的键，编码顺序见
/// `bili_api::im_content::encode_share`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum ShareCard {
    /// 视频（`ugc/controller.dart`）与音频（`audio/controller.dart`）：两处
    /// 字面量完全一样，`source` 5、`headline` 与 `title` 同值。
    Video {
        aid: i64,
        title: String,
        cover: String,
        author_name: String,
        author_mid: i64,
    },
    /// 番剧（`pgc/controller.dart`），`source` 16。
    Pgc {
        ep_id: i64,
        /// 见 [`pgc_title`]。
        title: String,
        /// 分集的 `share_url`，可空（空了写 `null`）。
        url: Option<String>,
        /// 分集封面，可空（空了写 `null`）。
        cover: Option<String>,
        /// 见 [`pgc_type_label`]，可空（空了写 `null`）。
        type_label: Option<String>,
    },
    /// 动态（`author_panel.dart`），见 [`ShareCard::dynamic`]。
    Dynamic {
        source: DynShareSource,
        id: String,
        title: String,
        /// 空了整键省掉（基线唯一一处条件写入）。
        thumb: Option<String>,
        /// 可空（空了写 `null`）。
        author_name: Option<String>,
        author_mid: i64,
    },
    /// 专栏页（`article/view.dart`），`source` 6，`title` 固定为
    /// [`ARTICLE_TITLE`]，真正的标题在 `headline`。
    Article {
        /// 专栏 cvid（基线 `controller.commentId`，原样是字符串）。
        id: String,
        headline: String,
        cover: String,
        /// 可空（空了写 `null`）。
        author_name: Option<String>,
        author_mid: i64,
    },
    /// 直播间（`live_room/view.dart`），通用分享卡。
    Live {
        room_id: i64,
        cover: String,
        title: String,
        url: String,
        anchor_mid: i64,
        /// 可空（空了写 `null`）。
        anchor_name: Option<String>,
    },
}

impl ShareCard {
    /// 发卡片用的消息类型。基线 `content['source'] is String`：只有直播卡
    /// 的 `source` 是字符串，走通用分享卡；其余都是数字，走分享卡 V2。
    #[must_use]
    pub fn msg_type(&self) -> i32 {
        match self {
            Self::Live { .. } => msg_type::COMMON_SHARE_CARD,
            _ => msg_type::SHARE_V2,
        }
    }

    /// 动态菜单的卡片（基线 `author_panel.dart` 的 `.shareMsg` 分支）。
    ///
    /// - `source` 按评论区类型查表，表外返回 `None`；
    /// - id：评论区类型 17 用动态 id，其余用 `basic.rid_str`；
    /// - 标题：`desc.text`，没有就用图文摘要 `opus.summary.text`；
    /// - 缩略图：类型 17 用作者头像，其余用图文的第一张图；空串当没有。
    ///
    /// 基线里取不到 id 或标题会抛错、被 `catch` 后弹出错误，这里同样返回
    /// `None` 交给宿主提示。
    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub fn dynamic(
        comment_type: i64,
        dyn_id: &str,
        rid: Option<&str>,
        desc_text: Option<&str>,
        summary_text: Option<&str>,
        author_face: Option<&str>,
        first_pic: Option<&str>,
        author_name: Option<&str>,
        author_mid: i64,
    ) -> Option<Self> {
        let source = DynShareSource::from_comment_type(comment_type)?;
        let is_dyn = source == DynShareSource::Dynamic;
        let id = if is_dyn { Some(dyn_id) } else { rid }?;
        let title = desc_text.or(summary_text)?;
        let thumb = if is_dyn { author_face } else { first_pic };
        Some(Self::Dynamic {
            source,
            id: id.to_owned(),
            title: title.to_owned(),
            thumb: thumb.filter(|t| !t.is_empty()).map(str::to_owned),
            author_name: author_name.map(str::to_owned),
            author_mid,
        })
    }
}

impl ShareCard {
    /// 动态卡片右上菜单的卡片（基线 `author_panel.dart`）：从卡片模型里取
    /// [`ShareCard::dynamic`] 要的各项。评论区类型取 `basic.comment_type`，
    /// 正文取 `module_dynamic.desc.text`，摘要取 `major.opus.summary.text`，
    /// 图取 `major.opus.pics` 第一张的 `url`，作者取 `module_author`。
    ///
    /// 作者 mid 缺失时基线写出字符串 `"null"`，这里写 0（卡片模型里
    /// `module_author.mid` 实际总在）。
    #[must_use]
    pub fn from_dyn_card(card: &DynCard) -> Option<Self> {
        let comment_type = card.basic.as_ref()?.comment_type?;
        let content = card.content.as_ref();
        let opus = content
            .and_then(|c| c.major.as_ref())
            .and_then(|m| m.opus.as_ref());
        let author = card.author.as_ref();
        Self::dynamic(
            comment_type,
            card.id_str.as_deref().unwrap_or_default(),
            card.basic.as_ref().and_then(|b| b.rid_str.as_deref()),
            content
                .and_then(|c| c.desc.as_ref())
                .and_then(|d| d.text.as_deref()),
            opus.and_then(|o| o.summary.as_ref())
                .and_then(|t| t.text.as_deref()),
            author.and_then(|a| a.face.as_deref()),
            opus.and_then(|o| o.pics.first())
                .and_then(|p| p.url.as_deref()),
            author.and_then(|a| a.name.as_deref()),
            author.and_then(|a| a.mid).unwrap_or(0),
        )
    }

    /// 专栏页右上菜单的卡片（基线 `article/view.dart`）：标题、封面、作者
    /// 三样缺一样基线就抛空指针、弹错误，这里返回 `None` 交给宿主提示。
    /// `author` 是（昵称, mid），昵称可空。
    #[must_use]
    pub fn article(
        cv_id: i64,
        title: Option<&str>,
        cover: Option<&str>,
        author: Option<(Option<&str>, Option<i64>)>,
    ) -> Option<Self> {
        let (author_name, author_mid) = author?;
        Some(Self::Article {
            id: cv_id.to_string(),
            headline: title?.to_owned(),
            cover: cover?.to_owned(),
            author_name: author_name.map(str::to_owned),
            author_mid: author_mid.unwrap_or(0),
        })
    }
}

/// 专栏页菜单里有没有「分享至消息」（基线 `article/view.dart`）：评论区类型
/// 是专栏（12）、计数已取到、主体没被屏蔽。
#[must_use]
pub fn article_can_share(comment_type: i64, has_stat: bool, blocked: bool) -> bool {
    comment_type == 12 && has_stat && !blocked
}

/// 分享面板一打开取几个「最近聊过的人」（基线 `RustIm.shareListSize`）。
pub const SHARE_LIST_SIZE: i32 = 5;

/// 附言最多几个字（基线 `LengthLimitingTextInputFormatter(100)`）。
pub const MESSAGE_MAX_CHARS: usize = 100;

/// 把附言截到上限（按字符数，超出的部分丢掉）。
#[must_use]
pub fn clip_message(text: &str) -> String {
    text.chars().take(MESSAGE_MAX_CHARS).collect()
}

/// 分享面板上的一个人（基线 `UserModel`）：按 mid 认人。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShareReceiver {
    pub mid: i64,
    pub name: String,
    pub avatar: String,
    pub selected: bool,
}

/// 「最近聊过的人」→ 面板上的人，默认都不选。名字与头像缺失时兜底成空串
/// （基线 `item.name ?? ''`）。
#[must_use]
pub fn receivers_from_targets(targets: &[ShareTarget]) -> Vec<ShareReceiver> {
    targets
        .iter()
        .map(|t| ShareReceiver {
            mid: t.talker_id,
            name: t.name.clone().unwrap_or_default(),
            avatar: t.avatar.clone().unwrap_or_default(),
            selected: false,
        })
        .collect()
}

/// 从通讯录选回来的人（基线 `UserModel(selected: true)`）放进面板：同一个人
/// 已在列表里就先拿掉，再插到最前面（基线 `remove` + `insert(0, …)`）。
pub fn add_picked(list: &mut Vec<ShareReceiver>, picked: ShareReceiver) {
    list.retain(|r| r.mid != picked.mid);
    list.insert(0, picked);
}

/// 选中的人的 mid，按面板上的顺序。
#[must_use]
pub fn selected_mids(list: &[ShareReceiver]) -> Vec<i64> {
    list.iter().filter(|r| r.selected).map(|r| r.mid).collect()
}

/// 番剧分享卡的标题（基线 `pgc/controller.dart`）：分集有 `share_copy` 就用
/// 它，否则「剧名 + 空格 + 分集短标题（没有就用长标题）」。
///
/// 两个标题都没有时基线的字符串插值会印出 `null`，照抄。
#[must_use]
pub fn pgc_title(
    share_copy: Option<&str>,
    season_title: Option<&str>,
    show_title: Option<&str>,
    long_title: Option<&str>,
) -> String {
    if let Some(copy) = share_copy {
        return copy.to_owned();
    }
    format!(
        "{} {}",
        season_title.unwrap_or("null"),
        show_title.or(long_title).unwrap_or("null"),
    )
}

/// 番剧类型号 → 类型名（基线 `BiliUtils.pgcType2Label`），番剧分享卡的
/// `source_desc`。表外返回 `None`。
#[must_use]
pub fn pgc_type_label(pgc_type: i64) -> Option<&'static str> {
    Some(match pgc_type {
        -1 => "课程",
        1 => "番剧",
        2 => "电影",
        3 => "纪录片",
        4 => "国创",
        5 => "电视剧",
        6 => "漫画",
        7 => "综艺",
        _ => return None,
    })
}

/// 分享给多个人之后的结果（基线 `SharePanel._onSend`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ShareOutcome {
    /// 一个人都没选：基线提示「请选择分享的用户」，不发请求。
    NoReceiver,
    /// 全部成功：基线关面板并提示「分享成功」。
    AllSucceeded,
    /// 全部失败：基线提示「分享失败」，面板留着。
    AllFailed,
    /// 有成有败：基线提示「部分分享失败」，面板留着。
    PartlyFailed,
}

impl ShareOutcome {
    /// 发完之后要不要关面板：只有全部成功才关（基线 `Get.back()`）。
    #[must_use]
    pub fn closes_panel(self) -> bool {
        self == Self::AllSucceeded
    }

    /// 按每个收件人的成败归纳。顺序与基线一致：先判全成，再判全败。
    #[must_use]
    pub fn from_results(results: &[bool]) -> Self {
        if results.is_empty() {
            Self::NoReceiver
        } else if results.iter().all(|ok| *ok) {
            Self::AllSucceeded
        } else if results.iter().all(|ok| !ok) {
            Self::AllFailed
        } else {
            Self::PartlyFailed
        }
    }
}

/// 附言要不要发：基线 `message?.isNotEmpty == true`，不 trim——只有空格的
/// 附言也会发出去。
#[must_use]
pub fn should_send_message(message: &str) -> bool {
    !message.is_empty()
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn only_the_live_card_uses_the_common_share_card() {
        let live = ShareCard::Live {
            room_id: 1,
            cover: "c".into(),
            title: "t".into(),
            url: "u".into(),
            anchor_mid: 2,
            anchor_name: None,
        };
        assert_eq!(live.msg_type(), msg_type::COMMON_SHARE_CARD);
        let video = ShareCard::Video {
            aid: 1,
            title: "t".into(),
            cover: "c".into(),
            author_name: "a".into(),
            author_mid: 2,
        };
        assert_eq!(video.msg_type(), msg_type::SHARE_V2);
    }

    #[test]
    fn dyn_source_table() {
        assert_eq!(
            DynShareSource::from_comment_type(11).map(DynShareSource::source),
            Some(2)
        );
        assert_eq!(
            DynShareSource::from_comment_type(12).map(DynShareSource::source),
            Some(6)
        );
        assert_eq!(
            DynShareSource::from_comment_type(17).map(DynShareSource::source),
            Some(11)
        );
        assert_eq!(DynShareSource::from_comment_type(1), None);
    }

    #[test]
    fn dynamic_card_picks_id_title_and_thumb_by_type() {
        // 类型 17：动态 id、作者头像。
        let card = ShareCard::dynamic(
            17,
            "900",
            Some("rid"),
            None,
            Some("摘要"),
            Some("face"),
            Some("pic"),
            Some("作者"),
            7,
        )
        .expect("能构造");
        assert_eq!(
            card,
            ShareCard::Dynamic {
                source: DynShareSource::Dynamic,
                id: "900".into(),
                title: "摘要".into(),
                thumb: Some("face".into()),
                author_name: Some("作者".into()),
                author_mid: 7,
            }
        );

        // 类型 11：rid、第一张图；desc 优先于摘要；空图当没有。
        let card = ShareCard::dynamic(
            11,
            "900",
            Some("rid"),
            Some("正文"),
            Some("摘要"),
            Some("face"),
            Some(""),
            None,
            7,
        )
        .expect("能构造");
        let ShareCard::Dynamic {
            id, title, thumb, ..
        } = card
        else {
            panic!("应是动态卡");
        };
        assert_eq!((id.as_str(), title.as_str(), thumb), ("rid", "正文", None));
    }

    #[test]
    fn dynamic_card_fails_like_the_baseline_throws() {
        // 表外的评论区类型。
        assert!(
            ShareCard::dynamic(1, "1", Some("r"), Some("t"), None, None, None, None, 0).is_none()
        );
        // 非 17 缺 rid。
        assert!(ShareCard::dynamic(11, "1", None, Some("t"), None, None, None, None, 0).is_none());
        // 标题两处都没有。
        assert!(ShareCard::dynamic(17, "1", None, None, None, None, None, None, 0).is_none());
    }

    #[test]
    fn pgc_title_prefers_share_copy_then_show_title() {
        assert_eq!(
            pgc_title(Some("文案"), Some("剧"), Some("第1话"), None),
            "文案"
        );
        assert_eq!(
            pgc_title(None, Some("剧"), Some("第1话"), Some("长")),
            "剧 第1话"
        );
        assert_eq!(pgc_title(None, Some("剧"), None, Some("长")), "剧 长");
        // 基线字符串插值的 null 照抄。
        assert_eq!(pgc_title(None, Some("剧"), None, None), "剧 null");
    }

    #[test]
    fn pgc_type_label_table() {
        assert_eq!(pgc_type_label(-1), Some("课程"));
        assert_eq!(pgc_type_label(1), Some("番剧"));
        assert_eq!(pgc_type_label(7), Some("综艺"));
        assert_eq!(pgc_type_label(0), None);
        assert_eq!(pgc_type_label(8), None);
    }

    #[test]
    fn outcome_summary() {
        assert_eq!(ShareOutcome::from_results(&[]), ShareOutcome::NoReceiver);
        assert_eq!(
            ShareOutcome::from_results(&[true, true]),
            ShareOutcome::AllSucceeded
        );
        assert_eq!(
            ShareOutcome::from_results(&[false, false]),
            ShareOutcome::AllFailed
        );
        assert_eq!(
            ShareOutcome::from_results(&[true, false]),
            ShareOutcome::PartlyFailed
        );
    }

    #[test]
    fn message_is_not_trimmed() {
        assert!(!should_send_message(""));
        assert!(should_send_message(" "));
    }

    #[test]
    fn dyn_card_feeds_the_dynamic_constructor() {
        use crate::dyn_card::{
            DynAuthor, DynBasic, DynContent, DynImage, DynMajor, DynOpus, DynText,
        };
        let text = |t: &str| DynText {
            text: Some(t.into()),
            ..Default::default()
        };
        let mut card = DynCard {
            id_str: Some("900".into()),
            basic: Some(DynBasic {
                comment_type: Some(11),
                rid_str: Some("rid".into()),
                ..Default::default()
            }),
            author: Some(DynAuthor {
                mid: Some(7),
                name: Some("作者".into()),
                face: Some("face".into()),
                ..Default::default()
            }),
            content: Some(DynContent {
                desc: None,
                major: Some(DynMajor {
                    opus: Some(DynOpus {
                        summary: Some(text("摘要")),
                        pics: vec![DynImage {
                            url: Some("pic".into()),
                            ..Default::default()
                        }],
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(
            ShareCard::from_dyn_card(&card),
            Some(ShareCard::Dynamic {
                source: DynShareSource::Draw,
                id: "rid".into(),
                title: "摘要".into(),
                thumb: Some("pic".into()),
                author_name: Some("作者".into()),
                author_mid: 7,
            })
        );
        // 没有评论区类型：基线 `item.basic!.commentType` 抛错。
        card.basic = None;
        assert_eq!(ShareCard::from_dyn_card(&card), None);
    }

    #[test]
    fn article_card_needs_title_cover_and_author() {
        let card = ShareCard::article(5, Some("标题"), Some("c"), Some((None, Some(9))));
        assert_eq!(
            card,
            Some(ShareCard::Article {
                id: "5".into(),
                headline: "标题".into(),
                cover: "c".into(),
                author_name: None,
                author_mid: 9,
            })
        );
        assert!(ShareCard::article(5, None, Some("c"), Some((None, None))).is_none());
        assert!(ShareCard::article(5, Some("t"), None, Some((None, None))).is_none());
        assert!(ShareCard::article(5, Some("t"), Some("c"), None).is_none());
        assert!(article_can_share(12, true, false));
        assert!(!article_can_share(17, true, false));
        assert!(!article_can_share(12, false, false));
        assert!(!article_can_share(12, true, true));
    }

    #[test]
    fn receivers_and_picks() {
        let targets = [
            ShareTarget {
                talker_id: 1,
                name: Some("甲".into()),
                avatar: None,
            },
            ShareTarget {
                talker_id: 2,
                name: None,
                avatar: Some("a".into()),
            },
        ];
        let mut list = receivers_from_targets(&targets);
        assert_eq!(list[0].avatar, "");
        assert_eq!(list[1].name, "");
        assert!(selected_mids(&list).is_empty());
        add_picked(
            &mut list,
            ShareReceiver {
                mid: 2,
                name: "乙".into(),
                avatar: "b".into(),
                selected: true,
            },
        );
        assert_eq!(list.iter().map(|r| r.mid).collect::<Vec<_>>(), [2, 1]);
        assert_eq!(selected_mids(&list), [2]);
        assert!(ShareOutcome::AllSucceeded.closes_panel());
        assert!(!ShareOutcome::PartlyFailed.closes_panel());
    }

    #[test]
    fn message_is_clipped_by_chars() {
        let long = "字".repeat(120);
        assert_eq!(clip_message(&long).chars().count(), MESSAGE_MAX_CHARS);
        assert_eq!(clip_message("短"), "短");
    }
}
