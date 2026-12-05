//! 提交片段时的编辑规则（#388）。
//!
//! 原先在 Flutter 的提交面板（`lib/pages/video/post_panel/view.dart` 的
//! `updateSegment` 与两个下拉框的 `onSelected`）以及 `SegmentType.toActionType`
//! 那张表里。它们是「分类 × 动作 × 起止」三者的约束，两个宿主必须一致，按
//! AGENTS.md §2 下沉到这里；宿主只负责把用户点的东西传进来、把结果画出来。
//!
//! 行为逐条照搬基线。单位沿用基线的**秒（浮点）**：提交接口要的就是秒，
//! 编辑过程中不取整，避免「设为当前」之后再提交出现毫秒级偏差。

/// 动作类型，顺序与 Flutter `ActionType` 一致（skip / mute / full / poi）。
pub const ACTIONS: [&str; 4] = ["skip", "mute", "full", "poi"];

/// 分类 → 允许的动作。来自上游扩展的分类表，与基线 `SegmentType` 构造参数
/// 逐条对应。
///
/// 未知分类返回空表：服务端新加的分类客户端还不认识，不让提交（基线的
/// 下拉框本来就只列它认识的分类）。
#[must_use]
pub fn allowed_actions(category: &str) -> &'static [&'static str] {
    match category {
        "sponsor" | "selfpromo" => &["skip", "mute", "full"],
        "exclusive_access" => &["full"],
        "interaction" | "intro" | "outro" | "preview" | "filler" => &["skip", "mute"],
        "poi_highlight" => &["poi"],
        "padding" | "music_offtopic" => &["skip"],
        "jumpscare" => &["mute"],
        _ => &[],
    }
}

/// 本地 SponsorBlock 用户 ID：16 个随机字节的小写十六进制（基线
/// `Pref.blockUserID` 是 `Digest(16 字节).toString()`，同一形状）。
///
/// 随机字节由宿主给：熵源是平台的事，规则（长度与编码）在这里。
#[must_use]
pub fn user_id_from_bytes(bytes: [u8; 16]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::with_capacity(32), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// 设置页「用户ID」输入框的值（基线 `_userIdItem`）：只留字母与数字（基线
/// `FilteringTextInputFormatter.allow(RegExp(r'[a-zA-Z\d]+'))`），不少于 30 个
/// 字符才收（基线 validator）。收不下时 `None`，宿主提示
/// 「用户ID要求至少为30个字符长度的纯字符串」、框不关。
#[must_use]
pub fn parse_user_id(input: &str) -> Option<String> {
    let id: String = input.chars().filter(char::is_ascii_alphanumeric).collect();
    (id.len() >= 30).then_some(id)
}

/// 一条待提交的片段。
#[derive(Debug, Clone, PartialEq)]
pub struct NewSegment {
    /// 起止（秒）。
    pub start_sec: f64,
    pub end_sec: f64,
    pub category: String,
    pub action_type: String,
}

impl NewSegment {
    /// 新加一条：赞助 / 跳过，从 0 到当前播放位置（基线「添加片段」与
    /// `onBlock` 的初始条目）。
    #[must_use]
    pub fn at_position(position_sec: f64) -> Self {
        Self {
            start_sec: 0.0,
            end_sec: position_sec,
            category: "sponsor".to_owned(),
            action_type: "skip".to_owned(),
        }
    }

    /// 这条只有一个时间点（精彩时刻）：界面只给「开始」。
    #[must_use]
    pub fn is_point(&self) -> bool {
        self.category == "poi_highlight"
    }

    /// 整个视频：界面不给起止。
    #[must_use]
    pub fn is_whole_video(&self) -> bool {
        self.action_type == "full"
    }

    /// 改起点或终点（基线 `PostPanel.updateSegment`）。
    ///
    /// 精彩时刻与「整个视频」的终点恒等于起点——基线就是这么提交的，服务端
    /// 也按这个形状收。
    pub fn set_bound(&mut self, is_start: bool, value: f64) {
        if is_start {
            self.start_sec = value;
        } else {
            self.end_sec = value;
        }
        if self.is_point() || self.is_whole_video() {
            self.end_sec = value;
        }
    }

    /// 改分类（基线「分类」下拉框的 `onSelected`）。
    ///
    /// 当前动作不在新分类的允许表里时换成表里第一个；改成精彩时刻时终点并到
    /// 起点，改成「独家访问」时起点置 0。
    pub fn set_category(&mut self, category: &str) {
        category.clone_into(&mut self.category);
        let allowed = allowed_actions(category);
        if !allowed.contains(&self.action_type.as_str())
            && let Some(first) = allowed.first()
        {
            (*first).clone_into(&mut self.action_type);
        }
        match category {
            "poi_highlight" => self.set_bound(false, self.start_sec),
            "exclusive_access" => self.set_bound(true, 0.0),
            _ => {}
        }
    }

    /// 改动作（基线「行为类别」下拉框的 `onSelected`）。不在当前分类允许表
    /// 里的动作忽略（基线是把那几项置灰、点不了）。
    ///
    /// 改成「整个视频」时起止都置 0。
    pub fn set_action(&mut self, action: &str) {
        if !allowed_actions(&self.category).contains(&action) {
            return;
        }
        action.clone_into(&mut self.action_type);
        if action == "full" {
            self.set_bound(true, 0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_id_input_keeps_alnum_and_needs_thirty() {
        let id = "a".repeat(30);
        assert_eq!(parse_user_id(&id), Some(id.clone()));
        assert_eq!(parse_user_id(&format!(" {id}-_ ")), Some(id));
        assert_eq!(parse_user_id(&"a".repeat(29)), None);
        assert_eq!(parse_user_id(&format!("{}--", "b".repeat(29))), None);
        assert_eq!(parse_user_id(""), None);
    }

    #[test]
    fn every_category_allows_at_least_one_action_from_the_table() {
        for c in [
            "sponsor",
            "selfpromo",
            "exclusive_access",
            "interaction",
            "poi_highlight",
            "intro",
            "outro",
            "preview",
            "padding",
            "filler",
            "music_offtopic",
            "jumpscare",
        ] {
            let allowed = allowed_actions(c);
            assert!(!allowed.is_empty(), "{c}");
            assert!(allowed.iter().all(|a| ACTIONS.contains(a)), "{c}");
        }
        assert!(allowed_actions("brand_new").is_empty());
    }

    #[test]
    fn switching_category_fixes_up_the_action() {
        let mut s = NewSegment::at_position(30.0);
        s.set_category("jumpscare");
        assert_eq!(s.action_type, "mute", "skip 不在允许表里，换成第一个");
        s.set_category("sponsor");
        assert_eq!(s.action_type, "mute", "mute 仍然允许，不动");
    }

    #[test]
    fn point_category_collapses_the_end_onto_the_start() {
        let mut s = NewSegment::at_position(30.0);
        s.set_bound(true, 12.5);
        s.set_category("poi_highlight");
        assert_eq!(s.action_type, "poi");
        assert!((s.end_sec - 12.5).abs() < f64::EPSILON);
        // 之后改起点，终点跟着走。
        s.set_bound(true, 20.0);
        assert!((s.end_sec - 20.0).abs() < f64::EPSILON);
    }

    #[test]
    fn exclusive_access_and_full_reset_to_zero() {
        let mut s = NewSegment::at_position(30.0);
        s.set_bound(true, 5.0);
        s.set_category("exclusive_access");
        assert_eq!(s.action_type, "full");
        assert!(s.start_sec.abs() < f64::EPSILON);
        assert!(s.end_sec.abs() < f64::EPSILON, "full 的终点跟着起点");

        let mut s = NewSegment::at_position(30.0);
        s.set_bound(true, 5.0);
        s.set_action("full");
        assert!(s.start_sec.abs() < f64::EPSILON && s.end_sec.abs() < f64::EPSILON);
    }

    #[test]
    fn user_id_is_32_lowercase_hex() {
        let mut bytes = [0u8; 16];
        bytes[0] = 0xab;
        bytes[15] = 0x01;
        let id = user_id_from_bytes(bytes);
        assert_eq!(id, "ab000000000000000000000000000001");
    }

    #[test]
    fn disallowed_action_is_ignored() {
        let mut s = NewSegment::at_position(30.0);
        s.set_action("poi");
        assert_eq!(s.action_type, "skip");
        assert!((s.end_sec - 30.0).abs() < f64::EPSILON);
    }
}
