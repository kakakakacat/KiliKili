//! 搜索页切片的 Dart 导出（#361）。
//!
//! 旧的「Rust 解析成 JSON 字符串」往返已删除；联想词与默认词的取数要联网，
//! 由 `bili-api` 的单测与 golden 守住请求形状和解析。这里只测两条同步导出：
//! Dart 拿到的确实是改过的列表，且「变没变」与规则一致（Dart 据此决定写不写
//! Hive）。

use bridge_flutter::api::search::{search_history_record, search_history_remove};

fn list(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_owned()).collect()
}

#[test]
fn recording_moves_the_word_to_the_front() {
    let update = search_history_record(list(&["a", "b"]), "b".to_owned());
    assert!(update.changed);
    assert_eq!(update.history, list(&["b", "a"]));

    let unchanged = search_history_record(update.history, "b".to_owned());
    assert!(!unchanged.changed);
}

#[test]
fn removing_a_missing_word_reports_no_change() {
    let update = search_history_remove(list(&["a"]), "zz".to_owned());
    assert!(!update.changed);
    assert_eq!(update.history, list(&["a"]));
}
