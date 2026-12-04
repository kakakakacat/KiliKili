//! 消息设置页与私信关键词屏蔽的规则（#559，EPIC #354 模块 8）。
//!
//! 对应 Flutter `WhisperSettingsPage` / `ImSettingsItem` 与
//! `WhisperBlockPage` / `WhisperBlockController`。设置表的取数、写回（只把
//! 改的那一项发回去，#276）与 trailing 文字在 `bili_api::grpc_im`；这里是
//! 界面上的分支：一行长成什么样、跳转项点下去去哪、屏蔽词输入框怎么截断、
//! 计数怎么写。宿主只管发请求与摆界面。

use serde::Serialize;

use crate::im::{ImSetting, ImSettingRedirect};

/// 设置页一行的形态（基线 `ImSettingsItem.build` 的分支，顺序一样：开关 →
/// 跳转 → 选择 → 什么都不画）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum SettingRowKind {
    Switch,
    Redirect,
    Select,
    Empty,
}

/// 这一项画成哪种。
#[must_use]
pub fn row_kind(item: &ImSetting) -> SettingRowKind {
    if item.switch_on.is_some() {
        SettingRowKind::Switch
    } else if item.redirect.is_some() {
        SettingRowKind::Redirect
    } else if !item.options.is_empty() {
        SettingRowKind::Select
    } else {
        SettingRowKind::Empty
    }
}

/// 选择型第 `i` 个选项是不是选中（基线 `selectedIndex == i`）。
#[must_use]
pub fn option_selected(selected_index: Option<i32>, i: usize) -> bool {
    selected_index.and_then(|s| usize::try_from(s).ok()) == Some(i)
}

/// 选择型点第 `i` 个选项要写回的 value；点的是已选中的那个（基线
/// `onTap: null`）或下标越界时为 `None`。
#[must_use]
pub fn select_value(item: &ImSetting, i: usize) -> Option<i32> {
    if option_selected(item.selected_index, i) {
        return None;
    }
    item.options.get(i).map(|o| o.value)
}

/// 弹窗选择里点第 `i` 个选项要写回的 value；点已选中的那个不做事（基线
/// `if (selected) return;`，弹窗也不关）。
#[must_use]
pub fn window_select_value(redirect: &ImSettingRedirect, i: usize) -> Option<i32> {
    if option_selected(redirect.window_selected_index, i) {
        return None;
    }
    redirect.window_options.get(i).map(|o| o.value)
}

/// 跳转项点下去去哪（基线 `_onRedirect`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum RedirectTap {
    /// 下一级设置页，带它的 `ImSettingType`。返回时父页重取。
    SubPage(i32),
    /// 弹窗选择（选项在 `redirect.window_options`）。
    WindowSelect,
    /// 黑名单页（标题是「黑名单」的外部页）。
    Blacklist,
    /// 私信关键词屏蔽页（标题是「消息屏蔽词」的子页）。
    KeywordBlock,
    /// 用网页打开。
    Web(String),
    /// 既不是 http 也不认识：把 url 原样提示出来（基线 `showToast(url)`）。
    Toast(String),
    /// 没有去向：不做事。
    None,
}

/// 标题是这个的外部页按黑名单页开（基线就是靠标题认的）。
pub const BLACKLIST_TITLE: &str = "黑名单";
/// 标题是这个的子页按屏蔽词页开。
pub const KEYWORD_BLOCK_TITLE: &str = "消息屏蔽词";

/// 跳转项的去向。分支顺序与基线一致：子设置页 → 弹窗选择 → 外部页 → 子页
/// url。两处按**标题文字**分流的特例照搬（换成按 url 认一样脆，还会与基线
/// 分叉）。
#[must_use]
pub fn redirect_tap(item: &ImSetting) -> RedirectTap {
    let Some(redirect) = item.redirect.as_ref() else {
        return RedirectTap::None;
    };
    if let Some(t) = redirect.parent_setting_type {
        return RedirectTap::SubPage(t);
    }
    if !redirect.window_options.is_empty() {
        return RedirectTap::WindowSelect;
    }
    let title = item.title.as_deref();
    if let Some(url) = redirect.other_url.as_deref() {
        if title == Some(BLACKLIST_TITLE) {
            return RedirectTap::Blacklist;
        }
        return url_tap(url);
    }
    if let Some(url) = redirect.page_url.as_deref() {
        if title == Some(KEYWORD_BLOCK_TITLE) {
            return RedirectTap::KeywordBlock;
        }
        return url_tap(url);
    }
    RedirectTap::None
}

fn url_tap(url: &str) -> RedirectTap {
    if url.starts_with("http") {
        RedirectTap::Web(url.to_owned())
    } else {
        RedirectTap::Toast(url.to_owned())
    }
}

/// 屏蔽词输入框最多几个字：服务端给的 `char_limit`（基线 `maxLength`）与
/// 写死的 20（基线 `LengthLimitingTextInputFormatter(20)`）取小。
pub const KEYWORD_MAX_CHARS: usize = 20;

/// 输入框的上限。`char_limit` 不是正数时按没给处理。
#[must_use]
pub fn keyword_max_chars(char_limit: Option<i32>) -> usize {
    char_limit
        .and_then(|n| usize::try_from(n).ok())
        .filter(|n| *n > 0)
        .map_or(KEYWORD_MAX_CHARS, |n| n.min(KEYWORD_MAX_CHARS))
}

/// 把输入截到上限（按字符数；超出的部分丢掉，同基线输入框的行为）。
#[must_use]
pub fn clip_keyword(text: &str, char_limit: Option<i32>) -> String {
    text.chars().take(keyword_max_chars(char_limit)).collect()
}

/// 输入框下面的计数（基线 `maxLength` 的 counter：只有服务端给了
/// `char_limit` 才显示）。
#[must_use]
pub fn keyword_counter(text: &str, char_limit: Option<i32>) -> Option<String> {
    let limit = char_limit.filter(|n| *n > 0)?;
    Some(format!("{}/{limit}", text.chars().count()))
}

/// 「添加」按钮点下去发不发：空串不发（基线 `keyword.isNotEmpty`，不去空格）。
#[must_use]
pub fn keyword_addable(text: &str) -> bool {
    !text.is_empty()
}

/// 列表右上的「已加 / 上限」（基线只在 `listLimit != null` 时显示）。
#[must_use]
pub fn keyword_count_text(count: usize, list_limit: Option<i32>) -> Option<String> {
    list_limit.map(|l| format!("{count}/{l}"))
}

/// 加成功后就地追加（基线 `data.add(keyword)`，不去重、不重取）。
pub fn apply_add(keywords: &mut Vec<String>, keyword: &str) {
    keywords.push(keyword.to_owned());
}

/// 删成功后就地移除第一个相同的（基线 `List.remove(keyword)`）。
pub fn apply_remove(keywords: &mut Vec<String>, keyword: &str) {
    if let Some(i) = keywords.iter().position(|k| k == keyword) {
        keywords.remove(i);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::im::ImSettingOption;

    fn opt(v: i32) -> ImSettingOption {
        ImSettingOption {
            title: Some(format!("o{v}")),
            value: v,
        }
    }

    fn redirect_item(title: &str, r: ImSettingRedirect) -> ImSetting {
        ImSetting {
            title: Some(title.to_owned()),
            redirect: Some(r),
            ..ImSetting::default()
        }
    }

    #[test]
    fn row_kind_follows_baseline_order() {
        let mut item = ImSetting {
            switch_on: Some(false),
            redirect: Some(ImSettingRedirect::default()),
            options: vec![opt(1)],
            ..ImSetting::default()
        };
        assert_eq!(row_kind(&item), SettingRowKind::Switch);
        item.switch_on = None;
        assert_eq!(row_kind(&item), SettingRowKind::Redirect);
        item.redirect = None;
        assert_eq!(row_kind(&item), SettingRowKind::Select);
        item.options.clear();
        assert_eq!(row_kind(&item), SettingRowKind::Empty);
    }

    #[test]
    fn select_skips_the_selected_option_and_sends_value() {
        let item = ImSetting {
            selected_index: Some(1),
            options: vec![opt(10), opt(20), opt(30)],
            ..ImSetting::default()
        };
        assert_eq!(select_value(&item, 0), Some(10));
        assert_eq!(select_value(&item, 1), None);
        assert_eq!(select_value(&item, 2), Some(30));
        assert_eq!(select_value(&item, 3), None);
        assert!(!option_selected(None, 0));
    }

    #[test]
    fn window_select_skips_the_selected_option() {
        let r = ImSettingRedirect {
            window_options: vec![opt(1), opt(2)],
            window_selected_index: Some(0),
            ..ImSettingRedirect::default()
        };
        assert_eq!(window_select_value(&r, 0), None);
        assert_eq!(window_select_value(&r, 1), Some(2));
    }

    #[test]
    fn redirect_branches_in_baseline_order() {
        // 子设置页优先于一切。
        let r = ImSettingRedirect {
            parent_setting_type: Some(5),
            window_options: vec![opt(1)],
            other_url: Some("https://a".into()),
            ..ImSettingRedirect::default()
        };
        assert_eq!(
            redirect_tap(&redirect_item("x", r)),
            RedirectTap::SubPage(5)
        );
        // 弹窗选择优先于 url。
        let r = ImSettingRedirect {
            window_options: vec![opt(1)],
            other_url: Some("https://a".into()),
            ..ImSettingRedirect::default()
        };
        assert_eq!(
            redirect_tap(&redirect_item("x", r)),
            RedirectTap::WindowSelect
        );
        // 外部页：标题「黑名单」走原生页，其余按 http 分。
        let r = ImSettingRedirect {
            other_url: Some("bilibili://x".into()),
            page_url: Some("https://b".into()),
            ..ImSettingRedirect::default()
        };
        assert_eq!(
            redirect_tap(&redirect_item(BLACKLIST_TITLE, r.clone())),
            RedirectTap::Blacklist
        );
        assert_eq!(
            redirect_tap(&redirect_item("x", r)),
            RedirectTap::Toast("bilibili://x".into())
        );
        // 子页 url：标题「消息屏蔽词」走原生页。
        let r = ImSettingRedirect {
            page_url: Some("https://b".into()),
            ..ImSettingRedirect::default()
        };
        assert_eq!(
            redirect_tap(&redirect_item(KEYWORD_BLOCK_TITLE, r.clone())),
            RedirectTap::KeywordBlock
        );
        assert_eq!(
            redirect_tap(&redirect_item("x", r)),
            RedirectTap::Web("https://b".into())
        );
        // 「黑名单」标题只在外部页分支里认。
        let r = ImSettingRedirect {
            page_url: Some("https://b".into()),
            ..ImSettingRedirect::default()
        };
        assert_eq!(
            redirect_tap(&redirect_item(BLACKLIST_TITLE, r)),
            RedirectTap::Web("https://b".into())
        );
        assert_eq!(
            redirect_tap(&redirect_item("x", ImSettingRedirect::default())),
            RedirectTap::None
        );
        assert_eq!(redirect_tap(&ImSetting::default()), RedirectTap::None);
    }

    #[test]
    fn keyword_input_limits() {
        assert_eq!(keyword_max_chars(None), 20);
        assert_eq!(keyword_max_chars(Some(10)), 10);
        assert_eq!(keyword_max_chars(Some(30)), 20);
        assert_eq!(keyword_max_chars(Some(0)), 20);
        assert_eq!(clip_keyword("一二三四五", Some(3)), "一二三");
        assert_eq!(clip_keyword("abc", None), "abc");
        assert_eq!(keyword_counter("一二", Some(10)).as_deref(), Some("2/10"));
        assert_eq!(keyword_counter("一二", None), None);
        assert!(keyword_addable(" "));
        assert!(!keyword_addable(""));
    }

    #[test]
    fn keyword_list_edits() {
        assert_eq!(keyword_count_text(3, Some(50)).as_deref(), Some("3/50"));
        assert_eq!(keyword_count_text(3, None), None);
        let mut list = vec!["a".to_owned(), "b".to_owned(), "a".to_owned()];
        apply_remove(&mut list, "a");
        assert_eq!(list, ["b", "a"]);
        apply_add(&mut list, "c");
        assert_eq!(list, ["b", "a", "c"]);
        apply_remove(&mut list, "zz");
        assert_eq!(list.len(), 3);
    }
}
