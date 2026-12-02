//! 发布页的辅助页：@ 提及、选择话题、发起投票、直播预约（issue #498，EPIC
//! #353 模块 7）。
//!
//! 请求在 `bili_api::dyn_list::fetch_mention`（#488）、
//! `bili_api::dynamic::{fetch_topic_pub_search, fetch_vote_info, send_save_vote,
//! fetch_reserve_info, send_create_reserve, send_update_reserve}`；这里是两个
//! 宿主都要做、又不属于协议的那几样决定：
//!
//! - **@ 提及**：插进正文的样子（`@昵称 `，[`at_token`]）；纯文本输入框里
//!   刚敲了一个 `@` 就弹出选人、选好替换掉那个 `@`（[`typed_at`]、
//!   [`insert_mention`]，基线 `RichTextEditingController.onMention` 与
//!   `onInsertText(fromClick: false)`）；
//! - **投票**：能不能点「发起投票」（[`vote_can_create`]）、选项增删的上限与
//!   单 / 多选的回退（[`vote_can_add`]、[`vote_can_remove`]、
//!   [`vote_choice_after_remove`]）、读回的投票是不是图片投票
//!   （[`vote_is_image`]）、保存时交的投票（[`vote_save_info`]）、插进正文的
//!   样子与再次编辑时替换（[`put_vote`]、[`current_vote_id`]）；
//! - **预约**：能不能点「添加预约」（[`reserve_can_create`]）、默认时间；
//! - **截止 / 开播时间**：至少 5 分钟之后、最多 90 天（[`pick_time_ok`]、
//!   [`pick_date_ok`]）。
//!
//! 选话题只是搜索 + 点选，没有要下沉的判定（一行的「浏览 · 讨论」用
//! `bili_core::display_format::count`）。
//!
//! Flutter 的投票页 / 预约页经 FRB 用 [`vote_can_create`]、
//! [`vote_choice_after_remove`]、[`pick_time_ok`]、[`reserve_can_create`]、
//! [`limits`]；@ 与投票插进正文由它自己的富文本编辑器做，规则同这里。

use crate::dyn_compose::{Token, segment};
use crate::dyn_publish::{EditItem, EditKind};
use crate::dynamic::{VoteInfo, VoteOption};

/// 投票标题最多 32 字（基线 `LengthLimitingTextInputFormatter(32)`）。
pub const VOTE_TITLE_MAX: usize = 32;
/// 投票说明最多 100 字。
pub const VOTE_DESC_MAX: usize = 100;
/// 一个选项最多 20 字。
pub const VOTE_OPTION_MAX_CHARS: usize = 20;
/// 选项至少 2 个（不到 3 个时不给删）。
pub const VOTE_OPTIONS_MIN: usize = 2;
/// 选项最多 20 个（满了不给「添加选项」）。
pub const VOTE_OPTIONS_MAX: usize = 20;
/// 预约标题最多 14 字。
pub const RESERVE_TITLE_MAX: usize = 14;
/// 截止 / 开播时间最晚选到今天之后第几天（基线 `now.copyWith(day: now.day + 90)`）。
pub const PICK_MAX_DAYS: i64 = 90;
/// 截止 / 开播时间至少选几秒之后（基线 `>= Duration(minutes: 5)`）。
pub const PICK_LEAD_SECS: i64 = 5 * 60;
/// 预约的默认开播时间：明天 20:00（基线 `DateTime(y, m, d + 1, 20, 0)`）。
pub const RESERVE_DEFAULT_HOUR: u32 = 20;
/// 投票的默认截止时间：明天此刻（基线 `DateTime(y, m, d + 1, h, m)`，秒归零）。
pub const VOTE_DEFAULT_DAYS: i64 = 1;
/// 新插一个投票时先插的一段字（基线 `onInsertText('我发起了一个投票')`）。
pub const VOTE_LEAD_TEXT: &str = "我发起了一个投票";

/// 宿主输入框要的几个上限（FRB 导出给 Flutter 的输入框限长）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub vote_title: usize,
    pub vote_desc: usize,
    pub vote_option: usize,
    pub vote_options_max: usize,
    pub reserve_title: usize,
    pub pick_max_days: i64,
}

#[must_use]
pub fn limits() -> Limits {
    Limits {
        vote_title: VOTE_TITLE_MAX,
        vote_desc: VOTE_DESC_MAX,
        vote_option: VOTE_OPTION_MAX_CHARS,
        vote_options_max: VOTE_OPTIONS_MAX,
        reserve_title: RESERVE_TITLE_MAX,
        pick_max_days: PICK_MAX_DAYS,
    }
}

/// 按字符截到 `max`（输入框的限长；Slint 的 LineEdit 没有 maxLength）。
#[must_use]
pub fn clamp_chars(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

// ─────────────────────────── @ 提及 ───────────────────────────

/// @ 一个人插进正文的记号：`@昵称 `（带尾随空格，基线 `'@${e.name} '`），
/// 原文是昵称，id 是 mid。
#[must_use]
pub fn at_token(name: &str, uid: &str) -> Token {
    let text = format!("@{name} ");
    Token {
        text: text.clone(),
        item: EditItem {
            kind: EditKind::At,
            text,
            raw_text: name.to_owned(),
            id: Some(uid.to_owned()),
        },
    }
}

/// 纯文本输入框从 `old` 改成 `new` 时，是不是只多敲了一个 `@`；是就返回
/// 那个 `@` 在 `new` 里的字节位置（之后选好人替换掉它）。粘贴一段带 `@` 的字、
/// 删字都不算（基线只在输入法提交单个 `@` 时弹）。
#[must_use]
pub fn typed_at(old: &str, new: &str) -> Option<usize> {
    if new.len() != old.len() + 1 {
        return None;
    }
    let head = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    // 回退到字符边界（多字节字符的前几个字节可能凑巧相同）。
    let head = (0..=head).rev().find(|&i| new.is_char_boundary(i))?;
    let rest = new.get(head..)?;
    (rest.starts_with('@') && old.get(head..)? == &rest[1..]).then_some(head)
}

/// 把 @ 插进正文：`typed` 是刚敲的那个 `@` 的位置（[`typed_at`]），有就替换掉
/// 它（基线 `fromClick: false`），没有就接在末尾（点工具栏的 @，同表情）。
#[must_use]
pub fn insert_mention(body: &str, name: &str, typed: Option<usize>) -> String {
    let text = format!("@{name} ");
    match typed {
        Some(at) if body.get(at..).is_some_and(|r| r.starts_with('@')) => {
            let mut out = String::with_capacity(body.len() + text.len());
            out.push_str(&body[..at]);
            out.push_str(&text);
            out.push_str(&body[at + 1..]);
            out
        }
        _ => format!("{body}{text}"),
    }
}

// ─────────────────────────── 投票 ───────────────────────────

/// 投票页上的一个选项。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VoteOptionDraft {
    pub desc: String,
    pub img_url: String,
    /// 编辑已有投票时读回来的，原样带回（基线 `optIdx` / `cnt`）。
    pub opt_idx: Option<i32>,
    pub cnt: i64,
}

/// 「发起投票」可不可以点：有标题、每个选项都有字；图片投票还要每个选项
/// 都有图（基线 `updateCanCreate`；标题不去空白，照搬）。
#[must_use]
pub fn vote_can_create(title: &str, image_vote: bool, options: &[VoteOptionDraft]) -> bool {
    !title.is_empty()
        && options
            .iter()
            .all(|o| !o.desc.is_empty() && (!image_vote || !o.img_url.is_empty()))
}

/// 还能不能「添加选项」。
#[must_use]
pub fn vote_can_add(len: usize) -> bool {
    len < VOTE_OPTIONS_MAX
}

/// 选项能不能删（多于 2 个才显示「移除」）。
#[must_use]
pub fn vote_can_remove(len: usize) -> bool {
    len > VOTE_OPTIONS_MIN
}

/// 删掉一个选项后「最多选几项」：超过剩下的选项数就收到选项数（基线 `onDel`）。
#[must_use]
pub fn vote_choice_after_remove(choice_cnt: i32, remaining: usize) -> i32 {
    let remaining = i32::try_from(remaining).unwrap_or(i32::MAX);
    if choice_cnt > remaining {
        remaining
    } else {
        choice_cnt
    }
}

/// 「单选 / 多选」的字：1 是「单选」，其余「最多选n项」。
#[must_use]
pub fn vote_choice_label(n: i32) -> String {
    if n == 1 {
        "单选".to_owned()
    } else {
        format!("最多选{n}项")
    }
}

/// 读回的投票是不是图片投票：第一个选项有图（基线
/// `options.first.imgUrl?.isNotEmpty == true`）。
#[must_use]
pub fn vote_is_image(info: &VoteInfo) -> bool {
    info.options
        .first()
        .and_then(|o| o.img_url.as_deref())
        .is_some_and(|u| !u.is_empty())
}

/// 读回的投票 → 投票页的选项。
#[must_use]
pub fn vote_option_drafts(info: &VoteInfo) -> Vec<VoteOptionDraft> {
    info.options
        .iter()
        .map(|o| VoteOptionDraft {
            desc: o.opt_desc.clone().unwrap_or_default(),
            img_url: o.img_url.clone().unwrap_or_default(),
            opt_idx: o.opt_idx,
            cnt: o.cnt,
        })
        .collect()
}

/// 投票页上填好的内容。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VoteDraft {
    pub title: String,
    pub desc: String,
    pub image_vote: bool,
    pub options: Vec<VoteOptionDraft>,
    pub choice_cnt: i32,
}

/// 投票页交给保存接口的投票（基线 `onCreate` 组的 `VoteInfoData`）。
/// `publisher` 是主账号 mid；`duration` 是截止时间减现在的秒数。文字投票
/// 也把选项上的图原样带上（基线同）。
#[must_use]
pub fn vote_save_info(
    draft: &VoteDraft,
    duration: i64,
    publisher: i64,
    vote_id: Option<i64>,
) -> VoteInfo {
    let options = &draft.options;
    VoteInfo {
        choice_cnt: Some(draft.choice_cnt),
        default_share: None,
        desc: Some(draft.desc.clone()),
        end_time: None,
        status: None,
        uid: Some(publisher),
        vote_id,
        join_num: 0,
        title: Some(draft.title.clone()),
        ctime: None,
        my_votes: None,
        options: options
            .iter()
            .map(|o| VoteOption {
                opt_idx: o.opt_idx,
                opt_desc: Some(o.desc.clone()),
                cnt: o.cnt,
                img_url: Some(o.img_url.clone()),
            })
            .collect(),
        options_cnt: i32::try_from(options.len()).ok(),
        voter_level: None,
        face: None,
        name: None,
        vote_type: Some(i32::from(draft.image_vote)),
        vote_publisher: Some(publisher),
        duration: Some(duration),
        only_fans_level: Some(0),
    }
}

/// 投票插进正文的记号：` 标题 `（前后各一个空格，基线同），id 是投票 id。
#[must_use]
pub fn vote_token(title: &str, vote_id: i64) -> Token {
    let text = format!(" {title} ");
    Token {
        text: text.clone(),
        item: EditItem {
            kind: EditKind::Vote,
            text,
            raw_text: title.to_owned(),
            id: Some(vote_id.to_string()),
        },
    }
}

/// 正文里现在挂着的投票 id（再点「投票」时编辑它，基线
/// `items.firstWhereOrNull((e) => e.type == vote)`）。
#[must_use]
pub fn current_vote_id(body: &str, tokens: &[Token]) -> Option<i64> {
    segment(body, tokens)
        .into_iter()
        .find(|i| i.kind == EditKind::Vote)
        .and_then(|i| i.id?.parse().ok())
}

/// 把投票放进正文：正文里已有投票就把它换成新的（标题可能改了），否则在
/// 末尾接 `我发起了一个投票` 和投票本身。返回新正文，`tokens` 就地更新。
#[must_use]
pub fn put_vote(body: &str, tokens: &mut Vec<Token>, title: &str, vote_id: i64) -> String {
    let token = vote_token(title, vote_id);
    let existing = tokens
        .iter()
        .position(|t| t.item.kind == EditKind::Vote && body.contains(t.text.as_str()));
    if let Some(i) = existing {
        let new_body = body.replacen(tokens[i].text.as_str(), &token.text, 1);
        tokens[i] = token;
        return new_body;
    }
    let out = format!("{body}{VOTE_LEAD_TEXT}{}", token.text);
    tokens.retain(|t| t.item.kind != EditKind::Vote);
    tokens.push(token);
    out
}

// ─────────────────────────── 预约 ───────────────────────────

/// 「添加预约」可不可以点：标题去掉首尾空白后不空（基线 `trim().isNotEmpty`）。
#[must_use]
pub fn reserve_can_create(title: &str) -> bool {
    !title.trim().is_empty()
}

/// 预约类型的字：0 公开直播、1 大航海直播。
#[must_use]
pub fn reserve_sub_type_label(sub_type: i32) -> &'static str {
    if sub_type == 1 {
        "大航海直播"
    } else {
        "公开直播"
    }
}

// ─────────────────────────── 时间 ───────────────────────────

/// 选好的截止 / 开播时间能不能用：至少现在之后 5 分钟（秒）。
#[must_use]
pub fn pick_time_ok(target_secs: i64, now_secs: i64) -> bool {
    target_secs - now_secs >= PICK_LEAD_SECS
}

/// 选的日期能不能用：今天起 [`PICK_MAX_DAYS`] 天内（基线日期选择器
/// `firstDate: now`、`lastDate: now + 90 天`）。
#[must_use]
pub fn pick_date_ok(days_from_today: i64) -> bool {
    (0..=PICK_MAX_DAYS).contains(&days_from_today)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::dyn_compose::emote_token;

    fn opt(desc: &str, img: &str) -> VoteOptionDraft {
        VoteOptionDraft {
            desc: desc.to_owned(),
            img_url: img.to_owned(),
            ..VoteOptionDraft::default()
        }
    }

    #[test]
    fn at_token_matches_baseline_insert() {
        let t = at_token("张三", "42");
        assert_eq!(t.text, "@张三 ");
        assert_eq!(t.item.kind, EditKind::At);
        assert_eq!(t.item.raw_text, "张三");
        assert_eq!(t.item.id.as_deref(), Some("42"));
        // 发布时切回段落：@ 段 + 后面的文字。
        let items = segment("你好@张三 呀", &[t]);
        assert_eq!(items.len(), 3);
        assert_eq!(items[1].kind, EditKind::At);
        assert_eq!(items[2].text, "呀");
    }

    #[test]
    fn typed_at_only_for_a_single_typed_at() {
        assert_eq!(typed_at("", "@"), Some(0));
        assert_eq!(typed_at("你好", "你好@"), Some(6));
        assert_eq!(typed_at("你好", "你@好"), Some(3));
        assert_eq!(typed_at("ab", "abc"), None);
        assert_eq!(typed_at("ab", "ab@@"), None);
        assert_eq!(typed_at("ab@", "ab"), None);
        // 重复的 @：插在哪个位置都一样，取第一个不同处。
        assert_eq!(typed_at("@", "@@"), Some(1));
    }

    #[test]
    fn insert_mention_replaces_typed_or_appends() {
        assert_eq!(insert_mention("你@好", "张三", Some(3)), "你@张三 好");
        assert_eq!(insert_mention("你好", "张三", None), "你好@张三 ");
        // 位置上不是 @（期间又改过字）就接末尾。
        assert_eq!(insert_mention("你好", "张三", Some(3)), "你好@张三 ");
    }

    #[test]
    fn vote_can_create_rules() {
        let opts = [opt("a", ""), opt("b", "")];
        assert!(vote_can_create("标题", false, &opts));
        assert!(!vote_can_create("", false, &opts));
        assert!(!vote_can_create(
            "标题",
            false,
            &[opt("a", ""), opt("", "")]
        ));
        assert!(!vote_can_create("标题", true, &opts));
        assert!(vote_can_create(
            "标题",
            true,
            &[opt("a", "https://i/1.png"), opt("b", "https://i/2.png")]
        ));
        // 标题只有空白也算有（基线不 trim）。
        assert!(vote_can_create(" ", false, &opts));
    }

    #[test]
    fn vote_option_bounds_and_choice() {
        assert!(vote_can_add(19));
        assert!(!vote_can_add(20));
        assert!(!vote_can_remove(2));
        assert!(vote_can_remove(3));
        assert_eq!(vote_choice_after_remove(3, 2), 2);
        assert_eq!(vote_choice_after_remove(1, 2), 1);
        assert_eq!(vote_choice_label(1), "单选");
        assert_eq!(vote_choice_label(3), "最多选3项");
    }

    #[test]
    fn vote_save_info_matches_baseline_fields() {
        let draft = VoteDraft {
            title: "选哪个".to_owned(),
            options: vec![opt("a", ""), opt("b", "")],
            choice_cnt: 1,
            ..VoteDraft::default()
        };
        let info = vote_save_info(&draft, 86_400, 42, None);
        assert_eq!(info.vote_type, Some(0));
        assert_eq!(info.vote_publisher, Some(42));
        assert_eq!(info.uid, Some(42));
        assert_eq!(info.options_cnt, Some(2));
        assert_eq!(info.duration, Some(86_400));
        assert_eq!(info.only_fans_level, Some(0));
        assert_eq!(info.vote_id, None);
        assert_eq!(info.options[0].img_url.as_deref(), Some(""));
        let image = VoteDraft {
            image_vote: true,
            options: vec![opt("a", "u")],
            ..draft.clone()
        };
        assert!(vote_is_image(&vote_save_info(&image, 1, 1, Some(7))));
        assert!(!vote_is_image(&info));
    }

    #[test]
    fn put_vote_appends_then_replaces() {
        let mut tokens = vec![emote_token("[doge]")];
        let body = put_vote("你好[doge]", &mut tokens, "选哪个", 7);
        assert_eq!(body, "你好[doge]我发起了一个投票 选哪个 ");
        assert_eq!(current_vote_id(&body, &tokens), Some(7));
        let items = segment(&body, &tokens);
        assert_eq!(
            items.iter().map(|i| i.kind).collect::<Vec<_>>(),
            vec![
                EditKind::Text,
                EditKind::Emoji,
                EditKind::Text,
                EditKind::Vote
            ]
        );
        // 再编辑：替换原处，不再接引导语。
        let body = put_vote(&body, &mut tokens, "改了", 7);
        assert_eq!(body, "你好[doge]我发起了一个投票 改了 ");
        assert_eq!(
            tokens
                .iter()
                .filter(|t| t.item.kind == EditKind::Vote)
                .count(),
            1
        );
        // 用户把投票删了：当没有，重新接在末尾。
        let body = put_vote("你好", &mut tokens, "新的", 8);
        assert_eq!(body, "你好我发起了一个投票 新的 ");
        assert_eq!(current_vote_id(&body, &tokens), Some(8));
        assert_eq!(current_vote_id("你好", &tokens), None);
    }

    #[test]
    fn reserve_and_time_rules() {
        assert!(reserve_can_create(" 开播 "));
        assert!(!reserve_can_create("  "));
        assert_eq!(reserve_sub_type_label(0), "公开直播");
        assert_eq!(reserve_sub_type_label(1), "大航海直播");
        assert!(pick_time_ok(1300, 1000));
        assert!(!pick_time_ok(1299, 1000));
        assert!(pick_date_ok(0));
        assert!(pick_date_ok(90));
        assert!(!pick_date_ok(91));
        assert!(!pick_date_ok(-1));
        assert_eq!(clamp_chars("一二三四五", 3), "一二三");
        assert_eq!(limits().vote_options_max, 20);
    }
}
