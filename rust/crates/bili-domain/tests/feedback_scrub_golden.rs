#![allow(clippy::unwrap_used)]

//! 反馈日志脱敏的 golden 对照（#794）。
//!
//! `fixtures/feedback/log_raw.txt` 是按错误日志的真实格式（`bili_store::error_log`
//! 的 `copy_all_text`）拼的三条报告：APP 接口的网络错误（带 `access_key` / `sign`）、
//! 取流地址（带 `upsig` / `mid` / `buvid`）、一次 panic 里的请求与响应 Debug 输出
//! （Cookie、昵称、头像、手机号、邮箱、用户目录、Bearer）。里面的凭据都是编的，
//! 形状照真实值。`log_scrubbed.txt` 是脱敏后的期望输出，逐行人工核过。
//!
//! 改了脱敏规则、期望输出确实该变时：`UPDATE_GOLDEN=1 cargo test -p bili-domain
//! --test feedback_scrub_golden` 重写期望文件，再逐行核对 diff。

use bili_domain::feedback::{MAX_LOG_BYTES, prepare_log, scrub_log};

const RAW: &str = include_str!("fixtures/feedback/log_raw.txt");
const EXPECTED_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/feedback/log_scrubbed.txt"
);

/// 宿主会交进来的已知值：当前账号的 mid、昵称与 buvid。
fn known() -> Vec<String> {
    vec![
        "3546612345678901".to_owned(),
        "测试昵称阿明".to_owned(),
        "XY1A2B3C4D5E6F7A8B9C0D1E2F3A4B5C6D7E8".to_owned(),
    ]
}

/// 样本里出现过的每一个凭据 / 个人信息片段：脱敏后一个都不许剩。
const SECRETS: &[&str] = &[
    "8f1e2d3c4b5a6978",
    "0a1b2c3d4e5f6071",
    "1f2e3d4c5b6a7988",
    "3546612345678901",
    "XY1A2B3C4D5E6F7A8B9C0D1E2F3A4B5C6D7E8",
    "a1b2c3d4",
    "0123456789abcdef0123456789abcdef",
    "fedcba9876543210",
    "7abc8def",
    "AAAABBBB",
    "1765400000",
    "测试昵称阿明",
    "abcdef0123456789",
    "xiaoming",
    "13812345678",
    "ming@example.com",
    "eyJhbGciOiJIUzI1NiJ9",
    "1871348781",
];

#[test]
fn scrubbed_matches_golden() {
    let out = scrub_log(RAW, &known());
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(EXPECTED_PATH, &out).unwrap();
    }
    let expected = std::fs::read_to_string(EXPECTED_PATH).unwrap();
    assert_eq!(out, expected);
}

#[test]
fn no_secret_survives() {
    let out = scrub_log(RAW, &known());
    for s in SECRETS {
        assert!(!out.contains(s), "脱敏后仍有 {s}");
    }
}

#[test]
fn diagnostics_survive() {
    let out = scrub_log(RAW, &known());
    // 排查要用的不能被抹掉：错误分类、接口路径、栈帧、版本与平台。
    for keep in [
        "network: error sending request for url (https://app.bilibili.com/x/v2/feed/index?",
        "appkey=1d8b6e7d45233436",
        "build=8130300",
        "player: mpv 打开失败：https://upos-sz-mirrorcos.bilivideo.com/upgcxcode/37/52/123456737/123456737-1-30080.m4s?",
        "kilikili_slint::player::mpv::Player::load",
        "at ./src/login.rs:301:9",
        "version: 0.2.0",
        "platform: android",
        "\"code\":0",
        "\"money\":12.5",
        "/Users/<user>/Movies/KiliKili/BV1xx411c7mD",
    ] {
        assert!(out.contains(keep), "脱敏把 {keep} 也抹了");
    }
}

#[test]
fn already_scrubbed_is_stable() {
    let once = scrub_log(RAW, &known());
    assert_eq!(scrub_log(&once, &known()), once);
    assert!(prepare_log(RAW, &known()).len() <= MAX_LOG_BYTES);
}
