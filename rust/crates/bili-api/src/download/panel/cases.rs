//! 缓存面板的规则（#649）。详情用接口形状的 JSON 造（字段已脱敏）。

use super::*;
use bili_domain::video::VideoDetail;

fn detail(json: &str) -> VideoDetail {
    crate::video_detail::parse(&format!(r#"{{"code":0,"message":"0","data":{json}}}"#))
        .expect("详情能解析")
}

/// 三个分 P、没有合集的稿件。
fn parts_detail() -> VideoDetail {
    detail(
        r#"{
            "bvid": "BV1xx411c7aa", "aid": 100, "title": "稿件标题", "pic": "http://i0.hdslb.com/a.jpg",
            "owner": {"mid": 7, "name": "UP"},
            "stat": {"view": 12345, "danmaku": 67, "like": 0, "coin": 0, "favorite": 0},
            "pages": [
                {"cid": 11, "page": 1, "part": "第一P", "duration": 61, "ctime": 0, "first_frame": "http://f/1.jpg"},
                {"cid": 12, "page": 2, "part": null, "duration": 0, "badge": "限免"},
                {"page": 3, "part": "没有 cid"}
            ]
        }"#,
    )
}

/// 合集：两小节，第二节里一集有两个 P、一集是充电专属。
fn season_detail() -> VideoDetail {
    detail(
        r#"{
            "bvid": "BV1xx411c7bb", "aid": 200, "cid": 21, "title": "当前单集", "pic": "http://p/x.jpg",
            "owner": {"mid": 8, "name": "合集 UP"},
            "stat": {"danmaku": 3, "like": 0, "coin": 0, "favorite": 0},
            "pages": [{"cid": 21, "page": 1, "part": "P1"}],
            "ugc_season": {
                "id": 900, "title": "合集名", "cover": "http://c/s.jpg", "mid": 8,
                "sections": [
                    {"episodes": [
                        {"aid": 200, "bvid": "BV1xx411c7bb", "cid": 21, "title": "第一集",
                         "arc": {"pic": "http://c/1.jpg", "duration": 3700, "pubdate": 86400,
                                 "stat": {"view": 25000, "danmaku": 9}, "author": {"mid": 8, "name": "合集 UP"}},
                         "pages": [{"cid": 21, "page": 1, "part": "P1", "duration": 3700}]}
                    ]},
                    {"episodes": [
                        {"aid": 300, "bvid": "BV1xx411c7cc", "cid": 31, "title": "两 P 的一集",
                         "arc": {"pic": "http://c/2.jpg"},
                         "pages": [{"cid": 31, "page": 1, "part": "上"}, {"cid": 32, "page": 2, "part": "下"}]},
                        {"aid": 400, "bvid": "BV1xx411c7dd", "cid": 41, "title": "充电", "attribute": 8, "badge": "预告",
                         "arc": {"pic": "http://c/3.jpg"},
                         "pages": [{"cid": 41, "page": 1, "part": "唯一"}]}
                    ]}
                ]
            }
        }"#,
    )
}

#[test]
fn pages_rows_follow_build_item() {
    let list = rows(&parts_detail(), Some(12), 0);
    assert_eq!(list.current, Some(1));
    assert_eq!(list.rows.len(), 3);
    let first = &list.rows[0];
    assert_eq!(first.key, RowKey::Item(0));
    assert_eq!(first.title, "第一P");
    assert_eq!(first.cover.as_deref(), Some("http://f/1.jpg"));
    assert_eq!(first.duration, "01:01");
    // ctime 0 是「没有」。
    assert_eq!(first.date, "");
    assert_eq!(first.view, None);
    // 分 P 没有标题时用稿件标题，没有首帧时用稿件封面；时长 0 不画角标。
    let second = &list.rows[1];
    assert_eq!(second.title, "稿件标题");
    assert_eq!(second.cover.as_deref(), Some("http://i0.hdslb.com/a.jpg"));
    assert_eq!(second.duration, "");
    assert_eq!(second.badge, Some(("限免".to_owned(), BadgeTone::Free)));
    assert_eq!(list.rows[2].cid, None);
}

#[test]
fn season_rows_flatten_sections_and_list_parts() {
    let list = rows(&season_detail(), Some(21), 8 * 3600);
    let keys: Vec<RowKey> = list.rows.iter().map(|r| r.key).collect();
    assert_eq!(
        keys,
        [
            RowKey::Item(0),
            RowKey::Item(1),
            RowKey::Part { item: 1, part: 0 },
            RowKey::Part { item: 1, part: 1 },
            RowKey::Item(2),
        ]
    );
    assert_eq!(list.current, Some(0));
    let first = &list.rows[0];
    assert_eq!(first.duration, "01:01:40");
    assert_eq!(first.date, "1970-01-02 08:00");
    assert_eq!(first.view.as_deref(), Some("2.5万"));
    assert_eq!(first.danmaku.as_deref(), Some("9"));
    assert!(list.rows[1].has_parts);
    assert_eq!(list.rows[3].number, 2);
    assert_eq!(list.rows[3].title, "下");
    // 充电专属压过自带角标。
    assert_eq!(
        list.rows[4].badge,
        Some(("充电专属".to_owned(), BadgeTone::Error))
    );
    assert_eq!(badge_tone("预告"), BadgeTone::Gray);
    assert_eq!(badge_tone("会员"), BadgeTone::Primary);
}

#[test]
fn tapping_a_page_uses_the_video_fields() {
    let d = parts_detail();
    let seed = seed_for(&d, RowKey::Item(1), |_| false).expect("建任务");
    assert_eq!(seed.cid, 12);
    assert_eq!(seed.page, 2);
    assert_eq!(seed.title, "稿件标题");
    assert_eq!(seed.avid, 100);
    assert_eq!(seed.danmaku_count, 67);
    assert_eq!(seed.owner_name.as_deref(), Some("UP"));
    assert_eq!(seed.season_info, None);
    assert_eq!(
        seed_for(&d, RowKey::Item(0), |c| c == 11),
        Err(Skip::Cached)
    );
    assert_eq!(seed_for(&d, RowKey::Item(2), |_| false), Err(Skip::NoCid));
}

#[test]
fn tapping_season_rows_uses_the_episode_and_season_info() {
    let d = season_detail();
    let seed = seed_for(&d, RowKey::Item(0), |_| false).expect("建任务");
    assert_eq!(seed.title, "第一集");
    assert_eq!(seed.cover, "http://c/1.jpg");
    assert_eq!(seed.danmaku_count, 9);
    let info = seed.season_info.expect("合集信息");
    assert_eq!(
        (info.index, info.id, info.uname.as_str()),
        (0, 900, "合集 UP")
    );

    assert_eq!(
        seed_for(&d, RowKey::Item(1), |_| false),
        Err(Skip::HasParts)
    );
    let part = seed_for(&d, RowKey::Part { item: 1, part: 1 }, |_| false).expect("建任务");
    assert_eq!((part.cid, part.page, part.avid), (32, 2, 300));
    assert_eq!(part.title, "两 P 的一集");
    assert_eq!(part.season_info.map(|s| s.index), Some(1));
    // 单集没有作者时 owner 为空（基线取 `arc.author`）。
    assert_eq!(part.owner_id, None);
}

#[test]
fn download_all_expands_parts_and_skips_cached() {
    let d = season_detail();
    let (seeds, skipped) = seeds_for_all(&d, |c| c == 41);
    let cids: Vec<i64> = seeds.iter().map(|s| s.cid).collect();
    assert_eq!(cids, [21, 31, 32]);
    assert_eq!(skipped, [Skip::Cached]);

    let (seeds, skipped) = seeds_for_all(&parts_detail(), |_| false);
    assert_eq!(seeds.iter().map(|s| s.cid).collect::<Vec<_>>(), [11, 12]);
    assert_eq!(skipped, [Skip::NoCid]);
}

#[test]
fn season_info_needs_every_field() {
    let mut d = season_detail();
    assert!(season_info(&d, 3).is_some());
    if let Some(o) = d.owner.as_mut() {
        o.name = None;
    }
    assert_eq!(season_info(&d, 3), None);
}
