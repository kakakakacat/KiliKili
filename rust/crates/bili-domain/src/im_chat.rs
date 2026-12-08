//! 私信详情的发送与消息操作规则（#557，EPIC #354 模块 8）。
//!
//! 基线写在 `v0.1.0:lib/pages/whisper_detail/view.dart`（输入区、长按 / 右键菜单、
//! 选图上传）与 `controller.dart`（`sendMsg` / `onReport`）、
//! `v0.1.0:lib/common/widgets/dialog/report.dart`（`ReportOptions.imMsgReport` 与
//! 默认的补充说明判定）里。换掉宿主都要重写一遍的那几条判断放这里：
//!
//! - 什么时候能发文字（[`can_send_text`]）；
//! - 一条消息的菜单有哪几项（[`chat_actions`]）、复制出什么（[`copy_text`]）；
//! - 举报理由表、补充说明的显示 / 必填、最终发给服务端的说明
//!   （[`report_reasons`]、[`report_with_content`]、
//!   [`report_content_required`]、[`report_desc`]）；
//! - 发送去重键 `dev_id` 的格式（[`dev_id`]）；
//! - 图片消息的 `imageType` 怎么从文件名来（[`picture_image_type`]）。
//!
//! 请求体（`content` 的 JSON、举报的 `comment` / `extra`）在 `bili_api`。

use crate::im::{ImMessage, MsgKind};
use crate::im_content::TextSegment;
use crate::reply_action::ReportReason;

/// 输入框里的字能不能发：去掉首尾空白后非空（基线 `onChanged`：
/// `value.trim().isNotEmpty`）。发出去的仍是原文，不 trim。
#[must_use]
pub fn can_send_text(text: &str) -> bool {
    !text.trim().is_empty()
}

/// 长按 / 右键菜单里的一项。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatAction {
    /// 复制正文（只有文字消息有）。
    Copy,
    /// 自由复制：正文放进只读输入框里自己选（#726，跟着「复制」出现）。
    FreeCopy,
    /// 撤回（自己发的）。
    Revoke,
    /// 举报（对方发的）。
    Report,
}

/// 一条消息的菜单项，顺序即界面顺序。
///
/// 基线自己发的只有「撤回」、对方发的只有「举报」（`isOwner` 二选一，已
/// 撤回的也照样给「撤回」）；#557 的范围另加「复制」，只给能解出正文的
/// 文字消息，放在最前；#726 在它后面跟一项「自由复制」。`me` 是当前登录账号的 mid，未登录时为 `None`，
/// 这时谁发的都算对方。
#[must_use]
pub fn chat_actions(m: &ImMessage, me: Option<i64>) -> Vec<ChatAction> {
    let mut out = Vec::with_capacity(3);
    if copy_text(m).is_some() {
        out.extend([ChatAction::Copy, ChatAction::FreeCopy]);
    }
    if me == Some(m.sender_uid) {
        out.push(ChatAction::Revoke);
    } else {
        out.push(ChatAction::Report);
    }
    out
}

/// 「复制」复制出的文字：文字消息的正文原文（链接、表情都按原文拼回去）。
/// 其余种类、解析失败走兜底的、正文为空的，返回 `None`（不给「复制」）。
#[must_use]
pub fn copy_text(m: &ImMessage) -> Option<String> {
    if m.kind != MsgKind::Text || m.body.fallback {
        return None;
    }
    let text: String = m
        .body
        .text
        .iter()
        .map(|s: &TextSegment| s.text.as_str())
        .collect();
    (!text.is_empty()).then_some(text)
}

const fn r(code: i64, label: &'static str) -> ReportReason {
    ReportReason { code, label }
}

/// 私信的举报理由表（基线 `ReportOptions.imMsgReport`，只有一组、组名为空），
/// 顺序即界面顺序。`code` 是 `reason_type`。
#[must_use]
pub fn report_reasons() -> Vec<ReportReason> {
    vec![
        r(1, "色情低俗"),
        r(2, "政治敏感"),
        r(3, "违法有害"),
        r(4, "广告骚扰"),
        r(5, "人身攻击"),
        r(6, "诈骗"),
        r(0, "其他问题*"),
    ]
}

/// 选了理由之后是否显示补充说明框（基线 `autoWrapReportDialog` 的默认
/// `_kReportCheck`：只有「其他问题」）。
#[must_use]
pub const fn report_with_content(reason: Option<i64>) -> bool {
    matches!(reason, Some(0))
}

/// 补充说明是否必填（同上，默认判定与显示判定是同一个）。
#[must_use]
pub const fn report_content_required(reason: Option<i64>) -> bool {
    matches!(reason, Some(0))
}

/// 发给服务端的 `reason_desc`：显示了补充说明框就用填的内容，否则用理由
/// 文案（基线 `reasonDesc ?? ReportOptions.imMsgReport['']![reasonType]!`，
/// 而 `reasonDesc` 只在 `isWithContent` 时才传）。必填却没填、或理由不在
/// 表里，返回 `None`（不该发出去）。
#[must_use]
pub fn report_desc(reason: i64, content: &str) -> Option<String> {
    if report_with_content(Some(reason)) {
        if report_content_required(Some(reason)) && content.is_empty() {
            return None;
        }
        return Some(content.to_owned());
    }
    report_reasons()
        .into_iter()
        .find(|x| x.code == reason)
        .map(|x| x.label.to_owned())
}

/// 发送去重键 `dev_id`：把 16 个随机字节写成 UUID v4 的样子（基线
/// `const UuidV4().generate()`，小写十六进制）。随机数由宿主给——**一次逻辑发送
/// 生成一次**，失败了用户再点就是新的一条（见 `bili_api::grpc_im` 模块文档）。
#[must_use]
pub fn dev_id(mut bytes: [u8; 16]) -> String {
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

/// 图片消息 `content` 里的 `imageType`：按文件扩展名查 MIME 的子类型，查不到
/// 用 `jpg`（基线 `lookupMimeType(path)?.split('/')[1] ?? 'jpg'`；`mime`
/// 包按扩展名查，所以 `.jpg` 得到的是 `jpeg`）。只列图片扩展名——选图对话框
/// 只给这些。
#[must_use]
pub fn picture_image_type(path: &str) -> &'static str {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "jpg" | "jpeg" | "jpe" => "jpeg",
        "png" => "png",
        "gif" => "gif",
        "webp" => "webp",
        "bmp" => "bmp",
        "heic" => "heic",
        "heif" => "heif",
        "avif" => "avif",
        "tif" | "tiff" => "tiff",
        "svg" => "svg+xml",
        _ => "jpg",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::im_content::{MsgBody, TextSegmentKind};

    fn seg(kind: TextSegmentKind, text: &str) -> TextSegment {
        TextSegment {
            kind,
            text: text.to_owned(),
            emote_url: None,
            emote_size: 1,
        }
    }

    fn text_msg(sender: i64, segs: Vec<TextSegment>) -> ImMessage {
        ImMessage {
            sender_uid: sender,
            kind: MsgKind::Text,
            body: MsgBody {
                text: segs,
                ..MsgBody::default()
            },
            ..ImMessage::default()
        }
    }

    #[test]
    fn send_needs_non_blank_text() {
        assert!(!can_send_text(""));
        assert!(!can_send_text(" \n\t"));
        assert!(can_send_text(" a "));
        assert!(can_send_text("[doge]"));
    }

    #[test]
    fn menu_is_revoke_for_owner_and_report_for_others() {
        let m = text_msg(7, vec![seg(TextSegmentKind::Plain, "hi")]);
        assert_eq!(
            chat_actions(&m, Some(7)),
            [ChatAction::Copy, ChatAction::FreeCopy, ChatAction::Revoke]
        );
        assert_eq!(
            chat_actions(&m, Some(8)),
            [ChatAction::Copy, ChatAction::FreeCopy, ChatAction::Report]
        );
        assert_eq!(
            chat_actions(&m, None),
            [ChatAction::Copy, ChatAction::FreeCopy, ChatAction::Report]
        );
        let pic = ImMessage {
            sender_uid: 7,
            kind: MsgKind::Picture,
            ..ImMessage::default()
        };
        assert_eq!(chat_actions(&pic, Some(7)), [ChatAction::Revoke]);
        assert_eq!(chat_actions(&pic, Some(1)), [ChatAction::Report]);
    }

    #[test]
    fn copy_joins_segments_back_to_source_text() {
        let m = text_msg(
            1,
            vec![
                seg(TextSegmentKind::Plain, "看 "),
                seg(TextSegmentKind::Link, "https://b23.tv/x"),
                seg(TextSegmentKind::Emote, "[doge]"),
            ],
        );
        assert_eq!(copy_text(&m).as_deref(), Some("看 https://b23.tv/x[doge]"));
        let mut broken = m.clone();
        broken.body.fallback = true;
        assert_eq!(copy_text(&broken), None);
        assert_eq!(copy_text(&text_msg(1, Vec::new())), None);
    }

    #[test]
    fn report_table_and_desc_match_baseline() {
        let codes: Vec<i64> = report_reasons().iter().map(|x| x.code).collect();
        assert_eq!(codes, [1, 2, 3, 4, 5, 6, 0]);
        assert!(!report_with_content(None));
        assert!(!report_with_content(Some(3)));
        assert!(report_with_content(Some(0)) && report_content_required(Some(0)));
        // 没有补充说明框时发理由文案，填了也不带。
        assert_eq!(report_desc(4, "随便").as_deref(), Some("广告骚扰"));
        assert_eq!(report_desc(0, "").as_deref(), None);
        assert_eq!(report_desc(0, "骚扰").as_deref(), Some("骚扰"));
        assert_eq!(report_desc(99, ""), None);
    }

    #[test]
    fn dev_id_is_uuid_v4_shaped() {
        let id = dev_id([0xff; 16]);
        assert_eq!(id, "ffffffff-ffff-4fff-bfff-ffffffffffff");
        let id = dev_id([0; 16]);
        assert_eq!(id, "00000000-0000-4000-8000-000000000000");
    }

    #[test]
    fn image_type_from_extension() {
        assert_eq!(picture_image_type("/a/b/IMG_1.JPG"), "jpeg");
        assert_eq!(picture_image_type("C:\\x\\a.png"), "png");
        assert_eq!(picture_image_type("a.webp"), "webp");
        assert_eq!(picture_image_type("/a.b/noext"), "jpg");
        assert_eq!(picture_image_type("a.unknown"), "jpg");
    }
}
