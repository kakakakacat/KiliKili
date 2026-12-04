//! 私信消息内容 → typed 结构的对照（issue #550）。
//!
//! 输入 `fixtures/grpc_im/msg_contents.json` 是**手工构造、已脱敏**的
//! `content` 样本，每种消息至少一条（理由同 `grpc_im_golden.rs`：私信
//! 内容脱敏之后剩不下可证明的东西）。输出冻结在 `msg_contents.rust.json`。
//!
//! 这份对照就是 #550 的一次性 parity：基线 `chat_item.dart` 的取字段
//! 规则逐条对着写在 `bili_api::im_content` 的注释里，下面的断言再把最
//! 容易改错的分支（`source` 查表、失效判定、BV 号匹配、必需字段）单独
//! 点名。基线随本 PR 删除，此后以快照为准。
//!
//! 重新生成：
//! ```sh
//! UPDATE_GOLDEN=1 cargo test -p bili-api --test im_content_golden
//! ```

#![allow(clippy::expect_used, clippy::indexing_slicing)]

use std::fs;
use std::path::Path;

use bili_api::im_content::parse_body;
use bili_domain::im::{ImEmote, msg_kind};
use bili_domain::im_content::{MsgBody, MsgTargetKind, TextSegmentKind, TextSegmenter};
use serde_json::Value;

fn dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/grpc_im")
}

fn bodies() -> Vec<(String, MsgBody)> {
    let raw = fs::read_to_string(dir().join("msg_contents.json")).expect("fixture 可读");
    let items: Vec<Value> = serde_json::from_str(&raw).expect("fixture 是 JSON");
    let segmenter = TextSegmenter::new(&[ImEmote {
        text: "[doge]".to_owned(),
        url: "https://i0.example.invalid/emote/doge.png".to_owned(),
        size: 1,
        gif_url: None,
    }]);
    items
        .iter()
        .map(|i| {
            let case = i["case"].as_str().expect("case").to_owned();
            let ty = i32::try_from(i["msg_type"].as_i64().expect("msg_type")).expect("i32");
            let content = i["content"].as_str().expect("content");
            (case, parse_body(msg_kind(ty), content, &segmenter))
        })
        .collect()
}

fn body(case: &str) -> MsgBody {
    bodies()
        .into_iter()
        .find(|(c, _)| c == case)
        .map(|(_, b)| b)
        .expect("有这个样本")
}

#[test]
fn contents_match_the_frozen_snapshot() {
    let got: Vec<Value> = bodies()
        .into_iter()
        .map(|(case, b)| {
            serde_json::json!({ "case": case, "body": serde_json::to_value(b).expect("可序列化") })
        })
        .collect();
    let got = Value::Array(got);
    let path = dir().join("msg_contents.rust.json");
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        let pretty = serde_json::to_string_pretty(&got).expect("可序列化");
        fs::write(&path, format!("{pretty}\n")).expect("快照可写");
        return;
    }
    let expected: Value = serde_json::from_str(
        &fs::read_to_string(&path).expect("缺少快照，用 UPDATE_GOLDEN=1 重新生成"),
    )
    .expect("快照必须是合法 JSON");
    assert_eq!(got, expected, "消息内容的解析结果与冻结快照不一致");
}

#[test]
fn share_v2_targets_and_type_names_follow_source() {
    let album = body("分享 V2 相簿").card.expect("卡");
    assert_eq!(album.target.kind, MsgTargetKind::DynamicRid);
    assert_eq!(album.target.id.as_deref(), Some("100001"));
    assert_eq!(album.subtitle.as_deref(), Some("作者甲 · 相簿"));

    // 只有字符串 aid：按基线 int.tryParse 后换算 bvid。
    let video = body("分享 V2 视频（只有字符串 aid，没有 bvid）")
        .card
        .expect("卡");
    assert_eq!(video.target.kind, MsgTargetKind::Video);
    assert_eq!(video.target.aid, Some(170_001));
    assert_eq!(
        video.target.bvid,
        bili_protocol::bvid::av_to_bv(170_001),
        "没有 bvid 时由 aid 换算"
    );
    assert_eq!(video.target.cover.as_deref(), video.cover.as_deref());

    let article = body("分享 V2 专栏（带 headline）").card.expect("卡");
    assert_eq!(article.headline.as_deref(), Some("副标题"));
    assert_eq!(article.target.kind, MsgTargetKind::Article);

    // 数字作者照基线插值。
    let dynamic = body("分享 V2 动态（数字作者）").card.expect("卡");
    assert_eq!(dynamic.subtitle.as_deref(), Some("12345 · 动态"));
    assert_eq!(dynamic.target.id.as_deref(), Some("900000000000000001"));

    let pgc = body("分享 V2 番剧").card.expect("卡");
    assert_eq!(pgc.target.kind, MsgTargetKind::Pgc);
    assert_eq!(pgc.target.num_id, Some(300_001));
    assert_eq!(pgc.subtitle.as_deref(), Some("番剧"), "番剧没有类型名");

    let unknown = body("分享 V2 不认识的来源").card.expect("卡");
    assert_eq!(unknown.target.kind, MsgTargetKind::UnsupportedShare);
    assert_eq!(unknown.target.source.as_deref(), Some("8"));
    assert_eq!(unknown.subtitle, None, "没有 author 就没有那一行");
}

#[test]
fn video_card_invalid_and_duration() {
    let ok = body("视频卡").card.expect("卡");
    assert!(!ok.invalid);
    assert_eq!(ok.duration.as_deref(), Some("01:02:05"));
    assert_eq!(ok.target.bvid.as_deref(), Some("BV1xx411c7mD"));
    assert!(ok.attach.iter().any(|s| s.kind == TextSegmentKind::Emote));

    let gone = body("视频卡（失效）").card.expect("卡");
    assert!(gone.invalid, "times == 0 判失效");
    assert_eq!(gone.duration, None);
    assert!(gone.attach.is_empty());
}

#[test]
fn multi_card_matches_bvid_or_falls_back_to_web() {
    let multi = body("16 号多子卡").multi_card.expect("卡");
    assert_eq!(multi.sub_cards[0].target.kind, MsgTargetKind::Video);
    assert_eq!(
        multi.sub_cards[0].target.bvid.as_deref(),
        Some("BV1xx411c7mF")
    );
    assert_eq!(multi.sub_cards[1].target.kind, MsgTargetKind::Web);
}

#[test]
fn notify_jumps_keep_only_non_empty_uris_in_order() {
    let n = body("通知消息").notify.expect("通知");
    assert_eq!(n.jumps.len(), 2);
    assert_eq!(
        n.jumps[0].text, None,
        "空的 jump_text 交给宿主显示「查看详情」"
    );
    assert_eq!(n.jumps[1].text.as_deref(), Some("去看看"));
    assert_eq!(n.jumps[1].target.kind, MsgTargetKind::Scheme);
}

#[test]
fn live_share_card_and_fallbacks() {
    let live = body("通用分享卡（直播）").card.expect("卡");
    assert_eq!(live.target.kind, MsgTargetKind::LiveRoom);
    assert_eq!(live.target.num_id, Some(500_001));
    assert_eq!(live.subtitle.as_deref(), Some("主播 · 直播"));

    let other = body("通用分享卡（非直播，画原文）");
    assert!(other.fallback && other.error.is_none());

    let broken = body("文字缺字段（画原文 + 错误）");
    assert!(broken.fallback && broken.error.is_some());

    assert!(body("撤回").fallback);
    assert!(body("不支持的种类").fallback);
    assert_eq!(body("提示条").tip.as_deref(), Some("第一行\n第二行"));
    assert_eq!(
        body("图片卡（无跳转）")
            .picture_card
            .expect("卡")
            .target
            .kind,
        MsgTargetKind::None
    );
}
