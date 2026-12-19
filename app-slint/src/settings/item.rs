//! 设置页的一行是什么（#615，对应基线 `v0.1.0:lib/pages/setting/models/model.dart`
//! 的 `SettingsModel` 与 `getVideoFilterSelectModel` / `getBanWordModel`）。
//!
//! 每个分类的设置项列表随 #616–#628 逐页填进来（[`super::items_of`]）。这里只
//! 有「一行长什么样、点下去弹哪种对话框、当前值怎么显示」：标题、副标题、
//! 选项名是界面文案，留在宿主（AGENTS.md §2）；键、类型、默认值、取值范围与
//! 写入校验在 `bili_domain::settings`，控件的取值规则（滑杆吸附、标签格式、
//! 「选一个或自定义」的选项、有序多选）在 `bili_domain::settings::control`。

use bili_domain::settings::{SettingValue, Settings, control};

/// 副标题。
#[derive(Clone, Copy)]
pub enum Subtitle {
    None,
    Fixed(&'static str),
    /// 按当前设置算（基线 `getSubtitle`）。
    Dyn(fn(&Settings) -> String),
}

/// 一行的形态与点下去做什么。
#[derive(Clone, Copy)]
pub enum Kind {
    /// 普通项（基线 `NormalModel`）：点了调 `tap`。
    Normal { tap: Option<fn()> },
    /// 开关（基线 `SwitchModel`）。`split` 有值时是分栏开关（基线 `SplitModel`）：
    /// 整行点进 `split`、右边的开关单独切，开关关着时整行变灰不可点。
    Switch {
        key: &'static str,
        split: Option<fn()>,
    },
    /// 弹出选择（基线 `PopupModel`）：存的是枚举下标，选项名按下标排。
    Popup {
        key: &'static str,
        labels: &'static [&'static str],
    },
    /// 单选对话框（基线 `SelectDialog`）：存整数，选项是（值, 名字）。`read`
    /// 有值时当前值按它算（存的值要经规则换算的，如视频清晰度上限）。
    Select {
        key: &'static str,
        dialog_title: &'static str,
        choices: &'static [(i64, &'static str)],
        read: Option<fn(&Settings) -> i64>,
    },
    /// 选一个或自定义（基线 `getVideoFilterSelectModel`）：预设档位 + 「自定义」
    /// 输入框。`filter` 为真时标题加「过滤」、副标题说过滤掉多少以下的视频。
    CustomInt {
        key: &'static str,
        presets: &'static [i64],
        suffix: &'static str,
        filter: bool,
        /// 基线 `filterScope`：副标题第一行「作用域: …」。
        scope: &'static str,
    },
    /// 多选对话框（基线 `MultiSelectDialog`）：存枚举下标的列表，升序。
    MultiSelect {
        key: &'static str,
        labels: &'static [&'static str],
    },
    /// 有序多选对话框（基线 `OrderedMultiSelectDialog`）：存枚举下标的列表，按
    /// 勾选先后。
    OrderedMultiSelect {
        key: &'static str,
        labels: &'static [&'static str],
    },
    /// 滑杆对话框（基线 `SliderDialog`）：范围取设置项表的约束。
    Slider {
        key: &'static str,
        divisions: Option<u32>,
        precise: u32,
        suffix: &'static str,
    },
    /// 范围写在这里的滑杆（基线 `showVolumeDialog`：设置项表里没有范围，或
    /// 显示的与存的差一个倍数）。显示值 = 存的值 × `scale`，写回时除回去并按
    /// `store_precise` 取整（基线 `(rawValue / 100).toPrecision(2)`）。
    RangeSlider {
        key: &'static str,
        min: f64,
        max: f64,
        divisions: Option<u32>,
        precise: u32,
        suffix: &'static str,
        scale: f64,
        store_precise: u32,
    },
    /// 双滑杆对话框（基线 `DualSliderDialog`）：两项共用范围（取第一项的约束）。
    DualSlider {
        keys: [&'static str; 2],
        descs: [&'static str; 2],
        divisions: Option<u32>,
        precise: u32,
        suffix: &'static str,
    },
    /// 文本输入（基线 `getBanWordModel`：多个词用 `|` 隔开）。
    Text {
        key: &'static str,
        hint: &'static str,
        scope: &'static str,
    },
    /// 存字符串的单选（基线 `SelectDialog<String>`）：选项是（值, 名字）。
    SelectStr {
        key: &'static str,
        dialog_title: &'static str,
        choices: &'static [(&'static str, &'static str)],
    },
    /// 存字符串的有序多选（基线 `OrderedMultiSelectDialog<String>` 等）：
    /// `values` 是存的值、`labels` 是选项名，一一对应。`joined` 为真时存成
    /// 逗号连接的一个字符串（`hardwareDecoding`、`audioOutput`），否则存字符串
    /// 列表（`preferCodecs`）。一项都不勾时不写（基线 `res.isNotEmpty`）。
    OrderedStr {
        key: &'static str,
        values: &'static [&'static str],
        labels: &'static [&'static str],
        joined: bool,
    },
    /// 单行输入框（基线 `_showDecimalDialog`、`_showAutoSyncDialog`、
    /// `_showLiveCDNDialog`）：初值是 `initial`，确定时 `parse` 出要写的值——
    /// `Ok(None)` 删掉这一项、`Err` 提示且框不关。
    Input {
        key: &'static str,
        dialog_title: &'static str,
        suffix: &'static str,
        initial: fn(&Settings) -> String,
        parse: fn(&str) -> Result<Option<SettingValue>, String>,
    },
}

/// 一行设置。
#[derive(Clone, Copy)]
pub struct Item {
    pub title: &'static str,
    /// 已迁移入口的旧称，仅供设置搜索使用。
    pub search_alias: &'static str,
    pub subtitle: Subtitle,
    pub kind: Kind,
    /// 日常设置页默认不显示；不改变设置键、值或动作。
    pub advanced: bool,
    /// 写入成功后的提示（基线各处 `showToast('设置成功')` / `'重启生效'`）。
    /// 设置项表里标了重启生效的开关不用填，见 [`super`] 的 `after_write`。
    pub toast: Option<&'static str>,
    /// 写入成功后要做的事（基线各项的 `onChanged` / `onSelected`）。
    pub on_change: Option<fn()>,
    /// 普通项右边的当前值（基线 `NormalModel.getTrailing`，如「弹幕行高」）。
    pub trailing: Option<fn(&Settings) -> String>,
    /// 多选对话框（[`Kind::MultiSelect`]）的初值按它算（存的值要经规则换算的，
    /// 如「消息未读类型」没存过 = 全勾）。
    pub read_list: Option<fn(&Settings) -> Vec<usize>>,
    /// 单行输入框（[`Kind::Input`]）多一个删掉这一项的按钮，值是按钮上的字
    /// （基线「屏蔽评论@数量」的「禁用」）。
    pub remove_label: Option<&'static str>,
}

impl Item {
    pub const fn new(title: &'static str, kind: Kind) -> Self {
        Self {
            title,
            search_alias: "",
            subtitle: Subtitle::None,
            kind,
            advanced: false,
            toast: None,
            on_change: None,
            trailing: None,
            read_list: None,
            remove_label: None,
        }
    }

    pub const fn search_alias(mut self, alias: &'static str) -> Self {
        self.search_alias = alias;
        self
    }

    pub const fn advanced(mut self) -> Self {
        self.advanced = true;
        self
    }

    pub const fn subtitle(mut self, s: &'static str) -> Self {
        self.subtitle = Subtitle::Fixed(s);
        self
    }

    pub const fn subtitle_with(mut self, f: fn(&Settings) -> String) -> Self {
        self.subtitle = Subtitle::Dyn(f);
        self
    }

    pub const fn toast(mut self, t: &'static str) -> Self {
        self.toast = Some(t);
        self
    }

    pub const fn trailing(mut self, f: fn(&Settings) -> String) -> Self {
        self.trailing = Some(f);
        self
    }

    pub const fn read_list(mut self, f: fn(&Settings) -> Vec<usize>) -> Self {
        self.read_list = Some(f);
        self
    }

    pub const fn remove_button(mut self, label: &'static str) -> Self {
        self.remove_label = Some(label);
        self
    }

    pub const fn on_change(mut self, f: fn()) -> Self {
        self.on_change = Some(f);
        self
    }

    /// 显示的标题（基线 `getVideoFilterSelectModel` 的过滤项加「过滤」）。
    pub fn display_title(&self) -> String {
        match self.kind {
            Kind::CustomInt { filter: true, .. } => format!("{}过滤", self.title),
            _ => self.title.to_owned(),
        }
    }

    /// 显示的副标题。
    pub fn display_subtitle(&self, s: &Settings) -> String {
        match self.subtitle {
            Subtitle::Fixed(t) => return t.to_owned(),
            Subtitle::Dyn(f) => return f(s),
            Subtitle::None => {}
        }
        match self.kind {
            Kind::CustomInt {
                key,
                suffix,
                filter,
                scope,
                ..
            } => {
                let v = s.int(key);
                let text = if filter {
                    format!("过滤掉{}小于「{v}{suffix}」的视频", self.title)
                } else {
                    format!("当前{}:「{v}{suffix}」", self.title)
                };
                with_scope(scope, text)
            }
            Kind::Text { key, scope, .. } => {
                let v = s.string(key);
                with_scope(
                    scope,
                    if v.is_empty() {
                        "点击添加".to_owned()
                    } else {
                        v
                    },
                )
            }
            _ => String::new(),
        }
    }

    /// 「选一个或自定义」对话框的选项值（不含最后的「自定义」）。
    pub fn custom_choices(&self, s: &Settings) -> Vec<i64> {
        match self.kind {
            Kind::CustomInt { key, presets, .. } => control::choice_list(presets, s.int(key)),
            _ => Vec::new(),
        }
    }
}

fn with_scope(scope: &str, text: String) -> String {
    if scope.is_empty() {
        text
    } else {
        format!("作用域: {scope}\n{text}")
    }
}

/// 弹出选择 / 单选的当前下标（值不在选项里时 `-1`）。
pub fn selected_index(item: &Item, s: &Settings) -> i32 {
    let i = match item.kind {
        Kind::Popup { key, labels } => usize::try_from(s.int(key))
            .ok()
            .filter(|i| *i < labels.len()),
        Kind::Select {
            key, choices, read, ..
        } => {
            let v = read.map_or_else(|| s.int(key), |f| f(s));
            choices.iter().position(|c| c.0 == v)
        }
        Kind::SelectStr { key, choices, .. } => {
            let v = s.string(key);
            choices.iter().position(|c| c.0 == v)
        }
        _ => None,
    };
    i.and_then(|i| i32::try_from(i).ok()).unwrap_or(-1)
}

/// 下标列表（多选 / 有序多选存的值），去掉越界与重复的。
pub fn index_list(s: &Settings, key: &str, n: usize) -> Vec<usize> {
    let mut out = Vec::new();
    for i in s.int_list(key).unwrap_or_default() {
        if let Ok(i) = usize::try_from(i)
            && i < n
            && !out.contains(&i)
        {
            out.push(i);
        }
    }
    out
}

/// 存字符串的有序多选的当前顺序（值的下标）。认不出的、重复的去掉。
pub fn str_order(s: &Settings, key: &str, values: &[&str], joined: bool) -> Vec<usize> {
    let stored: Vec<String> = if joined {
        s.string(key).split(',').map(str::to_owned).collect()
    } else {
        s.str_list(key).unwrap_or_default()
    };
    let mut out = Vec::new();
    for v in stored {
        if let Some(i) = values.iter().position(|x| *x == v)
            && !out.contains(&i)
        {
            out.push(i);
        }
    }
    out
}

/// 存字符串的有序多选写回存储的形状。
pub fn str_order_value(order: &[usize], values: &[&str], joined: bool) -> SettingValue {
    let picked: Vec<String> = order
        .iter()
        .filter_map(|i| values.get(*i))
        .map(|v| (*v).to_owned())
        .collect();
    if joined {
        SettingValue::Str(picked.join(","))
    } else {
        SettingValue::StrList(picked)
    }
}

/// 下标列表写回存储的形状。
pub fn index_value(list: &[usize]) -> SettingValue {
    SettingValue::IntList(list.iter().filter_map(|i| i64::try_from(*i).ok()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use bili_domain::settings::HostPlatform;

    const FILTER: Item = Item::new(
        "视频时长",
        Kind::CustomInt {
            key: "minDurationForRcmd",
            presets: &[0, 30, 60, 90, 120],
            suffix: "s",
            filter: true,
            scope: "",
        },
    );

    #[test]
    fn custom_int_title_and_subtitle_follow_baseline() {
        let mut s = Settings::new(HostPlatform::current());
        assert_eq!(FILTER.display_title(), "视频时长过滤");
        assert_eq!(
            FILTER.display_subtitle(&s),
            "过滤掉视频时长小于「0s」的视频"
        );
        s.set("minDurationForRcmd", 45_i64).ok();
        assert_eq!(FILTER.custom_choices(&s), vec![0, 30, 45, 60, 90, 120]);
    }

    #[test]
    fn text_subtitle_shows_scope_and_placeholder() {
        let item = Item::new(
            "标题关键词过滤",
            Kind::Text {
                key: "banWordForRecommend",
                hint: "",
                scope: "推荐、热门",
            },
        );
        let s = Settings::new(HostPlatform::current());
        assert_eq!(item.display_subtitle(&s), "作用域: 推荐、热门\n点击添加");
    }

    #[test]
    fn string_orders_round_trip() {
        let mut s = Settings::new(HostPlatform::current());
        let values = ["DVH1", "AV1", "HEVC", "AVC"];
        assert_eq!(str_order(&s, "preferCodecs", &values, false), vec![3, 1]);
        assert_eq!(
            str_order_value(&[2, 0], &values, false),
            SettingValue::StrList(vec!["HEVC".to_owned(), "DVH1".to_owned()])
        );
        s.set("hardwareDecoding", "x,auto,auto").ok();
        assert_eq!(
            str_order(&s, "hardwareDecoding", &["no", "auto"], true),
            vec![1]
        );
        assert_eq!(
            str_order_value(&[1, 0], &["no", "auto"], true),
            SettingValue::Str("auto,no".to_owned())
        );
    }

    #[test]
    fn index_lists_drop_out_of_range_and_duplicates() {
        let mut s = Settings::new(HostPlatform::current());
        s.set("mineTabs", vec![2_i64, 0]).ok();
        assert_eq!(index_list(&s, "mineTabs", 4), vec![2, 0]);
        assert_eq!(index_list(&s, "mineTabs", 2), vec![0]);
        assert_eq!(index_value(&[2, 0]), SettingValue::IntList(vec![2, 0]));
    }
}
