//! 番剧 / 课程的缓存面板规则（#918）。详情用接口形状的 JSON 造（字段已脱敏）。

use super::*;
use crate::pgc::{SeasonKind, parse_season_detail};

fn bangumi() -> PgcSeasonDetail {
    parse_season_detail(
        r#"{"code":0,"message":"success","result":{
            "season_id": 33, "season_title": "第一季", "title": "番剧名", "type": 1,
            "up_info": {"mid": 9, "uname": "出品方"},
            "stat": {"danmakus": 500, "coins": 0, "favorites": 0, "likes": 0},
            "episodes": [
                {"id": 301, "aid": 1001, "cid": 2001, "title": "1", "long_title": "开端",
                 "show_title": "第1话 开端", "cover": "http://c/1.jpg", "duration": 1440000,
                 "pub_time": 0, "badge": "", "from": "bangumi", "link": "https://l/301"},
                {"id": 302, "aid": 1002, "cid": 2002, "title": "2", "cover": "http://c/2.jpg",
                 "duration": 1380000, "badge": "会员"},
                {"id": 303, "aid": 1003, "title": "3", "cover": "http://c/3.jpg"}
            ]
        }}"#,
        SeasonKind::Pgc,
    )
    .expect("详情能解析")
}

#[test]
fn rows_follow_the_main_episodes() {
    let d = bangumi();
    let list = pgc_rows(&d, Some(2002), 0);
    assert_eq!(list.rows.len(), 3);
    assert_eq!(list.current, Some(1));
    let first = &list.rows[0];
    assert_eq!(first.title, "第1话 开端");
    // 番剧时长是毫秒。
    assert_eq!(first.duration, "24:00");
    assert_eq!(first.view, None);
    assert_eq!(first.badge, None);
    // 没有 show_title 退到 title。
    assert_eq!(list.rows[1].title, "2");
    assert_eq!(
        list.rows[1].badge,
        Some(("会员".to_owned(), BadgeTone::Primary))
    );
}

#[test]
fn seed_carries_the_season_and_episode() {
    let d = bangumi();
    let seed = pgc_seed_for(&d, 0, |_| false).expect("能建");
    assert_eq!(seed.index, 0);
    assert_eq!(seed.season_id, 33);
    assert_eq!(seed.episode_id, 301);
    assert_eq!((seed.aid, seed.cid), (1001, 2001));
    assert_eq!(seed.ep_title, "1");
    assert_eq!(seed.danmaku_count, 500);
    assert_eq!(seed.up_name.as_deref(), Some("出品方"));
    assert_eq!(seed.duration, 1_440_000);

    assert_eq!(pgc_seed_for(&d, 0, |c| c == 2001), Err(Skip::Cached));
    assert_eq!(pgc_seed_for(&d, 2, |_| false), Err(Skip::NoCid));
}

#[test]
fn download_all_skips_cached_and_missing_cid() {
    let d = bangumi();
    let (seeds, skipped) = pgc_seeds_for_all(&d, |c| c == 2002);
    assert_eq!(seeds.iter().map(|s| s.cid).collect::<Vec<_>>(), [2001]);
    assert_eq!(skipped, [Skip::Cached, Skip::NoCid]);
}
