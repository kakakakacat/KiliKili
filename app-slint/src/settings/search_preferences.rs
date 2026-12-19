//! 搜索建议、发现与本地历史沿用各自的原有设置键；历史单列为隐私选项。

use bili_domain::settings::keys;

use super::item::{Item, Kind};

fn switch(key: &'static str) -> Kind {
    Kind::Switch { key, split: None }
}

pub fn items() -> Vec<Item> {
    vec![
        Item::new("搜索建议", switch("searchSuggestion")),
        Item::new("大家都在搜", switch("enableHotKey")).subtitle("是否展示「大家都在搜」"),
        Item::new("搜索发现", switch("enableSearchRcmd")).subtitle("是否展示「搜索发现」"),
        Item::new("搜索默认词", switch("enableSearchWord"))
            .subtitle("是否展示搜索框默认词")
            .on_change(crate::search::search_word_changed),
        Item::new("记录搜索历史", switch(keys::RECORD_SEARCH_HISTORY)),
    ]
}
