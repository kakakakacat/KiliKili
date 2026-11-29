#![allow(clippy::expect_used)]

//! 默认搜索词的 golden（#361）：真实响应脱敏后，取到的是 `name`。

use std::fs;
use std::path::Path;

#[test]
fn default_word_comes_from_name() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/search_default/real.raw.json");
    let body = fs::read_to_string(path).expect("fixture readable");
    assert_eq!(
        bili_api::search::parse_default_word(&body).expect("real fixture parses"),
        Some("某个搜索词".to_owned())
    );
}
