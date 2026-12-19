//! 链接取自基线注释与真实分享链接，id 已换成不指向真人的数字。

use super::*;

fn r(url: &str) -> Route {
    resolve(url, &LinkContext::default())
}

fn t(url: &str) -> LinkTarget {
    match r(url) {
        Route::Open(t) => t,
        other => panic!("{url} 应在应用内打开，实际 {other:?}"),
    }
}

fn vid(aid: Option<i64>, bvid: Option<&str>) -> LinkTarget {
    video(aid, bvid.map(str::to_owned))
}

fn dyn_id(id: &str) -> LinkTarget {
    LinkTarget::Dyn {
        id: Some(id.to_owned()),
        rid: None,
        root_rpid: None,
        second_rpid: None,
    }
}

const BV: &str = "BV1rc1jz1EdM";

// ------------------------------------------------------------ bilibili://

#[test]
fn bilibili_video() {
    assert_eq!(
        t("bilibili://video/170001?page=0&h5awaken=x"),
        vid(Some(170_001), None)
    );
    assert_eq!(t(&format!("bilibili://video/{BV}")), vid(None, Some(BV)));
    assert_eq!(
        t("bilibili://video/170001?dm_progress=123000&cid=279786&dmid=1"),
        LinkTarget::Video {
            aid: Some(170_001),
            bvid: None,
            cid: Some(279_786),
            part: None,
            progress_ms: Some(120_000),
            root_rpid: None,
            second_rpid: None,
        }
    );
    assert_eq!(
        t("bilibili://video/170001/?comment_root_id=11&comment_secondary_id=22"),
        LinkTarget::Video {
            aid: Some(170_001),
            bvid: None,
            cid: None,
            part: None,
            progress_ms: None,
            root_rpid: Some(11),
            second_rpid: Some(22),
        }
    );
    // 没有 id、cid 不是数字：基线不接手。
    assert_eq!(r("bilibili://video/"), Route::Ignored);
    assert_eq!(r("bilibili://video/1?cid=x"), Route::Ignored);
}

#[test]
fn bilibili_pgc_and_bangumi() {
    assert_eq!(
        t("bilibili://pgc/season/ep/123456?h5_awaken_params=x&start_progress=5000"),
        LinkTarget::Pgc {
            season_id: None,
            ep_id: Some(123_456),
            progress_ms: Some(5000),
        }
    );
    assert_eq!(
        t("bilibili://pgc/season/39708"),
        LinkTarget::Pgc {
            season_id: Some("39708".into()),
            ep_id: None,
            progress_ms: None,
        }
    );
    assert_eq!(
        t("bilibili://bangumi/season/39708?h5_awaken_params=x"),
        LinkTarget::Pgc {
            season_id: Some("39708".into()),
            ep_id: None,
            progress_ms: None,
        }
    );
    assert_eq!(r("bilibili://bangumi/ep/1"), Route::Ignored);
    assert_eq!(
        t("bilibili://cheese/season/123456"),
        LinkTarget::Pugv {
            season_id: Some("123456".into()),
            ep_id: None,
        }
    );
}

#[test]
fn bilibili_space_live_search() {
    assert_eq!(
        t("bilibili://space/12345678?frommodule=XX&h5awaken=x"),
        LinkTarget::Space {
            mid: "12345678".into()
        }
    );
    assert_eq!(
        t("bilibili://space/realname/12345678"),
        LinkTarget::RealName {
            mid: "12345678".into()
        }
    );
    assert_eq!(
        t("bilibili://live/22603245?extra_jump_from=1&from=1&is_room_feed=1"),
        LinkTarget::Live {
            room_id: 22_603_245
        }
    );
    assert_eq!(
        t("bilibili://search?keyword=%E5%8E%9F%E7%A5%9E"),
        LinkTarget::Search {
            keyword: Some("原神".into())
        }
    );
    assert_eq!(t("bilibili://search"), LinkTarget::Search { keyword: None });
}

#[test]
fn bilibili_dyn_article_comment() {
    assert_eq!(
        t("bilibili://opus/detail/832703053858603029"),
        dyn_id("832703053858603029")
    );
    assert_eq!(
        t("bilibili://following/detail/2?type=2"),
        LinkTarget::Dyn {
            id: None,
            rid: Some("2".into()),
            root_rpid: None,
            second_rpid: None,
        }
    );
    assert_eq!(
        t("bilibili://article/40679479?jump_opus=1&jump_opus_type=1&opus_type=article"),
        LinkTarget::Article {
            cvid: "40679479".into()
        }
    );
    assert_eq!(
        t("bilibili://following/detail/CV123"),
        LinkTarget::Article { cvid: "123".into() }
    );
    assert_eq!(
        t("bilibili://album/99"),
        LinkTarget::Dyn {
            id: None,
            rid: Some("99".into()),
            root_rpid: None,
            second_rpid: None,
        }
    );
    // 动态评论（类型 17：oid 就是动态 id）。
    assert_eq!(
        t(
            "bilibili://comment/detail/17/832703053858603029/238686570016/?subType=0&anchor=238686628816&enterUri=bilibili://following/detail/832703053858603029"
        ),
        LinkTarget::Dyn {
            id: Some("832703053858603029".into()),
            rid: None,
            root_rpid: Some(238_686_570_016),
            second_rpid: Some(238_686_628_816),
        }
    );
    // 类型 11：动态 id 从入口链接里取，取不到不接手。
    assert_eq!(
        t(
            "bilibili://comment/msg_fold/11/22222/33333/11111/?enterUri=bilibili%3A%2F%2Ffollowing%2Fdetail%2F44444"
        ),
        LinkTarget::Dyn {
            id: Some("44444".into()),
            rid: None,
            root_rpid: Some(33333),
            second_rpid: None,
        }
    );
    assert_eq!(
        r("bilibili://comment/msg_fold/11/22222/33333/"),
        Route::Ignored
    );
    // 视频评论。
    assert_eq!(
        t("bilibili://comment/msg_fold/1/22222/33333/11111/?enterUri=bilibili://video/22222"),
        LinkTarget::Video {
            aid: Some(22222),
            bvid: None,
            cid: None,
            part: None,
            progress_ms: None,
            root_rpid: Some(33333),
            second_rpid: None,
        }
    );
    // 其他评论区进评论面板；16 没给入口时补动态入口。
    assert_eq!(
        t("bilibili://comment/detail/16/5/6/?anchor=7"),
        LinkTarget::Comment {
            oid: 5,
            kind: 16,
            root_rpid: 6,
            second_rpid: Some(7),
            enter_uri: Some("bilibili://following/detail/5".into()),
        }
    );
    assert_eq!(
        t("bilibili://comment/detail/14/5/6/"),
        LinkTarget::Comment {
            oid: 5,
            kind: 14,
            root_rpid: 6,
            second_rpid: None,
            enter_uri: None,
        }
    );
    assert_eq!(r("bilibili://comment/detail/x/5/6/"), Route::Ignored);
    assert_eq!(r("bilibili://comment/other/1/5/6/"), Route::Ignored);
}

#[test]
fn bilibili_following_in_reply() {
    let url = "bilibili://following/detail/12345678?comment_root_id=654321&comment_on=1&type=2";
    // 评论区上下文里：按动态 id 进，忽略 type=2。
    let ctx = LinkContext {
        business_id: Some(17),
        ..LinkContext::default()
    };
    assert_eq!(
        resolve(url, &ctx),
        Route::Open(LinkTarget::Dyn {
            id: Some("12345678".into()),
            rid: None,
            root_rpid: Some(654_321),
            second_rpid: None,
        })
    );
    // 不在评论区：照 `_onPushDynDetail`，type=2 是业务 id。
    assert_eq!(
        t(url),
        LinkTarget::Dyn {
            id: None,
            rid: Some("12345678".into()),
            root_rpid: Some(654_321),
            second_rpid: None,
        }
    );
}

#[test]
fn bilibili_misc_hosts() {
    assert_eq!(t("bilibili://root"), LinkTarget::Root);
    assert_eq!(t("bilibili://history"), LinkTarget::History);
    assert_eq!(t("bilibili://livearea"), LinkTarget::LiveArea);
    assert_eq!(t("bilibili://rank"), LinkTarget::Rank);
    assert_eq!(t("bilibili://login"), LinkTarget::Login);
    assert_eq!(t("bilibili://download"), LinkTarget::Download);
    assert_eq!(
        t("bilibili://main/favorite?tab=video"),
        LinkTarget::Favorite {
            tab: Some("video".into())
        }
    );
    assert_eq!(r("bilibili://main/home"), Route::Ignored);
    assert_eq!(
        t("bilibili://medialist/detail/77"),
        LinkTarget::FavDetail {
            media_id: "77".into()
        }
    );
    assert_eq!(
        t("bilibili://music/playlist/88"),
        LinkTarget::FavDetail {
            media_id: "88".into()
        }
    );
    assert_eq!(r("bilibili://music/detail/88"), Route::Ignored);
    assert_eq!(
        t("bilibili://m.bilibili.com/topic-detail?topic_id=1028161&frommodule=H5&h5awaken=x"),
        LinkTarget::Topic {
            id: "1028161".into()
        }
    );
    assert_eq!(
        t("bilibili://browser/?url=https%3A%2F%2Fwww.bilibili.com%2F"),
        LinkTarget::Browser {
            url: "https://www.bilibili.com/".into()
        }
    );
    // host 大小写不敏感（基线 `Uri` 会转小写）。
    assert_eq!(t("bilibili://Live/1"), LinkTarget::Live { room_id: 1 });
}

#[test]
fn bilibili_unknown() {
    assert_eq!(
        r("bilibili://nowhere/1"),
        Route::Unknown("未知路径:bilibili://nowhere/1，请截图反馈给开发者".into())
    );
    let quiet = LinkContext {
        self_handle: true,
        ..LinkContext::default()
    };
    assert_eq!(resolve("bilibili://nowhere/1", &quiet), Route::Ignored);
    assert_eq!(resolve("bilibili://browser/?url=x", &quiet), Route::Ignored);
}

#[test]
fn other_scheme() {
    // 不带 `://` 的会被补成 https，`https://kilikili:av1` 解析不了（基线同样
    // `Uri.parse` 抛错、不接手）；整段路径是 av / BV 号那支只有系统直接递来的
    // app link 走得到，这里直接喂解析好的 `Url`。
    assert_eq!(r("kilikili:av170001"), Route::Ignored);
    let direct = |s: &str| {
        route(
            &Url::parse(s).expect("测试链接"),
            s,
            &LinkContext::default(),
        )
    };
    assert_eq!(
        direct("kilikili:av170001"),
        Route::Open(vid(Some(170_001), None))
    );
    assert_eq!(
        direct(&format!("kilikili:{BV}")),
        Route::Open(vid(None, Some(BV)))
    );
    assert!(matches!(r("kilikili://x/av1"), Route::Unknown(_)));
}

// ------------------------------------------------------------ http(s)

#[test]
fn http_video() {
    assert_eq!(
        t(&format!(
            "https://www.bilibili.com/video/{BV}/?p=2&t=12.5&share_source=copy_web"
        )),
        LinkTarget::Video {
            aid: None,
            bvid: Some(BV.into()),
            cid: None,
            part: Some(2),
            progress_ms: Some(12_500),
            root_rpid: None,
            second_rpid: None,
        }
    );
    assert_eq!(
        t("https://m.bilibili.com/video/av170001"),
        vid(Some(170_001), None)
    );
    // 不带协议、`//` 开头都补成 https。
    assert_eq!(
        t(&format!("www.bilibili.com/video/{BV}")),
        vid(None, Some(BV))
    );
    assert_eq!(
        t(&format!("//www.bilibili.com/video/{BV}")),
        vid(None, Some(BV))
    );
    // 路径里直接是 BV 号。
    assert_eq!(
        t(&format!("https://www.bilibili.com/{BV}")),
        vid(None, Some(BV))
    );
    assert_eq!(
        r("https://www.bilibili.com/video/BV1"),
        Route::Web("https://www.bilibili.com/video/BV1".into())
    );
}

#[test]
fn http_pgc() {
    assert_eq!(
        t("https://www.bilibili.com/bangumi/play/ep733316?start_progress=90000&thumb_up_dm_id=1"),
        LinkTarget::Pgc {
            season_id: None,
            ep_id: Some(733_316),
            progress_ms: Some(90_000),
        }
    );
    assert_eq!(
        t("https://m.bilibili.com/bangumi/play/ss39708"),
        LinkTarget::Pgc {
            season_id: Some("39708".into()),
            ep_id: None,
            progress_ms: None,
        }
    );
    assert_eq!(
        t("https://www.bilibili.com/cheese/play/ss123456"),
        LinkTarget::Pugv {
            season_id: Some("123456".into()),
            ep_id: None,
        }
    );
    let web = "https://www.bilibili.com/bangumi/media/md1";
    assert_eq!(r(web), Route::Web(web.into()));
}

#[test]
fn http_subdomains() {
    assert_eq!(
        t("https://t.bilibili.com/832703053858603029"),
        dyn_id("832703053858603029")
    );
    assert_eq!(
        t("https://t.bilibili.com/vote/h5/index?vote_id=123#/result"),
        LinkTarget::Vote {
            vote_id: 123,
            dynamic_id: None,
        }
    );
    let web = "https://t.bilibili.com/vote/h5/index";
    assert_eq!(r(web), Route::Web(web.into()));
    assert_eq!(
        t("https://live.bilibili.com/h5/22603245?broadcast_type=0"),
        LinkTarget::Live {
            room_id: 22_603_245
        }
    );
    assert_eq!(
        t("https://search.bilibili.com/all?keyword=abc"),
        LinkTarget::Search {
            keyword: Some("abc".into())
        }
    );
    assert_eq!(
        t("https://music.bilibili.com/pc/music-detail?music_id=MA123"),
        LinkTarget::MusicDetail {
            music_id: "MA123".into()
        }
    );
    let web = "https://music.bilibili.com/h5-music-detail?music_id=123";
    assert_eq!(r(web), Route::Web(web.into()));
}

#[test]
fn http_space() {
    let space = |mid: &str| LinkTarget::Space { mid: mid.into() };
    assert_eq!(
        t("https://space.bilibili.com/12345678?spm_id_from=x"),
        space("12345678")
    );
    assert_eq!(
        t("https://space.bilibili.com/h5/follow?mid=1&type=fans"),
        LinkTarget::Relation {
            mid: "1".into(),
            kind: RelationKind::Fans,
        }
    );
    assert_eq!(
        t("https://space.bilibili.com/h5/follow?mid=1&type=x"),
        space("1")
    );
    assert_eq!(
        t("https://space.bilibili.com/12/relation/followed"),
        LinkTarget::Relation {
            mid: "12".into(),
            kind: RelationKind::Followed,
        }
    );
    for url in [
        "https://space.bilibili.com/12/lists/345",
        "https://space.bilibili.com/12/lists?sid=345",
        "https://space.bilibili.com/12/channel/collectiondetail?sid=345",
    ] {
        assert_eq!(t(url), LinkTarget::SubDetail { season_id: 345 }, "{url}");
    }
    assert_eq!(
        r("https://space.bilibili.com/12/lists?sid=x"),
        Route::Ignored
    );
    assert_eq!(t("https://www.bilibili.com/space/12"), space("12"));
    let web = "https://space.bilibili.com/";
    assert_eq!(r(web), Route::Web(web.into()));
}

#[test]
fn http_article_and_dyn() {
    let cv = |id: &str| LinkTarget::Article { cvid: id.into() };
    assert_eq!(t("https://www.bilibili.com/read/cv123/?a=1"), cv("123"));
    assert_eq!(t("https://www.bilibili.com/read/mobile/CV123"), cv("123"));
    assert_eq!(
        t("https://www.bilibili.com/read/mobile-readlist/rl77"),
        LinkTarget::ArticleList { id: "77".into() }
    );
    let web = "https://www.bilibili.com/read/readlist/x";
    assert_eq!(r(web), Route::Web(web.into()));
    assert_eq!(t("https://www.bilibili.com/h5/note-app?cvid=55"), cv("55"));
    assert_eq!(t("//m.bilibili.com/opus/99"), dyn_id("99"));
    assert_eq!(t("https://m.bilibili.com/dynamic/99?type=1"), dyn_id("99"));
    // 专栏链接不认外站。
    let web = "https://example.com/read/cv1";
    assert_eq!(r(web), Route::Web(web.into()));
}

#[test]
fn http_topic() {
    let topic = |id: &str| LinkTarget::Topic { id: id.into() };
    assert_eq!(
        t("https://m.bilibili.com/topic-detail?topic_id=1028161&frommodule=H5"),
        topic("1028161")
    );
    assert_eq!(
        t("https://www.bilibili.com/v/topic/detail?topic_id=42"),
        topic("42")
    );
    assert_eq!(t("//m.bilibili.com/topic-detail?topic_id=9"), topic("9"));
    let web = "https://m.bilibili.com/topic-detail";
    assert_eq!(r(web), Route::Web(web.into()));
    let web = "https://example.com/topic-detail?topic_id=1";
    assert_eq!(r(web), Route::Web(web.into()));
}

#[test]
fn http_comment() {
    assert_eq!(
        t("https://www.bilibili.com/h5/comment/sub?oid=123456&pageType=1&root=87654321"),
        LinkTarget::Video {
            aid: Some(123_456),
            bvid: None,
            cid: None,
            part: None,
            progress_ms: None,
            root_rpid: Some(87_654_321),
            second_rpid: None,
        }
    );
    assert_eq!(
        t(
            "https://www.bilibili.com/h5/comment/sub?oid=9&pageType=17&root=8&comment_secondary_id=7"
        ),
        LinkTarget::Dyn {
            id: Some("9".into()),
            rid: None,
            root_rpid: Some(8),
            second_rpid: Some(7),
        }
    );
    let web = "https://www.bilibili.com/h5/comment/sub?oid=9";
    assert_eq!(r(web), Route::Web(web.into()));
}

#[test]
fn http_others() {
    assert_eq!(
        t("https://m.bilibili.com/playlist/pl12345678?bvid=BV1rc1jz1EdM&page_type=4"),
        LinkTarget::Playlist {
            media_id: "12345678".into(),
            bvid: BV.into(),
        }
    );
    assert_eq!(
        t(&format!("https://m.bilibili.com/playlist/{BV}")),
        vid(None, Some(BV))
    );
    assert_eq!(
        t("https://www.bilibili.com/medialist/detail/ml77"),
        LinkTarget::FavDetail {
            media_id: "77".into()
        }
    );
    assert_eq!(
        t("https://www.bilibili.com/h5/match/data/detail/1234"),
        LinkTarget::Match { cid: "1234".into() }
    );
    assert_eq!(
        t("https://www.bilibili.com/audio/au123456"),
        LinkTarget::Audio { oid: 123_456 }
    );
    assert_eq!(
        t("https://www.bilibili.com/tribee/home/1"),
        LinkTarget::Bubble { id: "1".into() }
    );
    assert_eq!(
        t("https://www.bilibili.com/h5/vote?vote_id=5&dynamic_id=6"),
        LinkTarget::Vote {
            vote_id: 5,
            dynamic_id: Some(6),
        }
    );
    // 缺 vote_id：基线也不开网页。
    assert_eq!(r("https://www.bilibili.com/h5/vote"), Route::Ignored);
    let web = "https://www.bilibili.com/";
    assert_eq!(r(web), Route::Web(web.into()));
    let web = "https://www.bilibili.com/blackboard/activity.html";
    assert_eq!(r(web), Route::Web(web.into()));
}

#[test]
fn foreign_and_self_handle() {
    let web = "https://example.com/a?b=1";
    assert_eq!(r(web), Route::Web(web.into()));
    let quiet = LinkContext {
        self_handle: true,
        ..LinkContext::default()
    };
    assert_eq!(resolve(web, &quiet), Route::Ignored);
    assert_eq!(r("https://"), Route::Ignored);
}

#[test]
fn progress() {
    let q = |pairs: &[(&str, &str)]| -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).into(), (*v).into()))
            .collect()
    };
    assert_eq!(
        video_progress(&q(&[("start_progress", "5"), ("t", "9")])),
        Some(5)
    );
    // 出现了但不是数字，不再看后面的。
    assert_eq!(
        video_progress(&q(&[("start_progress", "x"), ("t", "9")])),
        None
    );
    assert_eq!(video_progress(&q(&[("dm_progress", "2000")])), Some(0));
    assert_eq!(video_progress(&q(&[("dm_progress", "5000")])), Some(2000));
    assert_eq!(video_progress(&q(&[("t", "1.9999")])), Some(1999));
    assert_eq!(video_progress(&q(&[("t", "NaN")])), None);
    assert_eq!(video_progress(&q(&[])), None);
}

// ------------------------------------------------------------ 短链与网页

#[test]
fn short_link() {
    let Route::Expand(p) = r("https://b23.tv/AbCdEf1") else {
        panic!("短链应先展开");
    };
    assert_eq!(p.url, "https://b23.tv/AbCdEf1");
    assert_eq!(
        resolve_expanded(
            p.clone(),
            Some(&format!(
                "https://www.bilibili.com/video/{BV}?share_source=copy"
            )),
        ),
        Route::Open(vid(None, Some(BV)))
    );
    // 展开失败：短链原样走网页。
    assert_eq!(
        resolve_expanded(p.clone(), None),
        Route::Web("https://b23.tv/AbCdEf1".into())
    );
    // 展开到外站：按展开后的地址走网页。
    assert_eq!(
        resolve_expanded(p.clone(), Some("https://example.com/x")),
        Route::Web("https://example.com/x".into())
    );
    // 展开到的又是短链：不再展开。
    assert_eq!(
        resolve_expanded(p, Some("https://b23.tv/x")),
        Route::Web("https://b23.tv/x".into())
    );
}

#[test]
fn webview_fallback() {
    let web = "https://example.com/x";
    assert_eq!(handle_webview(web, false, false), Route::Web(web.into()));
    assert_eq!(
        handle_webview(web, false, true),
        Route::External(web.into())
    );
    assert_eq!(handle_webview(web, true, true), Route::Web(web.into()));
    // 开了外部浏览器，站内链接照样应用内打开。
    assert_eq!(
        handle_webview("https://live.bilibili.com/1", false, true),
        Route::Open(LinkTarget::Live { room_id: 1 })
    );
    // 认得结构但缺 id：基线 `routePushFromUrl` 返回 false，于是交给外部浏览器。
    assert_eq!(
        handle_webview("https://www.bilibili.com/h5/vote", false, true),
        Route::External("https://www.bilibili.com/h5/vote".into())
    );
    // 短链展开后认不出：外部浏览器打开原链接。
    let Route::Expand(p) = handle_webview("https://b23.tv/x", false, true) else {
        panic!("短链应先展开");
    };
    assert_eq!(
        resolve_expanded(p, Some("https://example.com/y")),
        Route::External("https://b23.tv/x".into())
    );
    assert_eq!(in_app_webview(web, true), Route::External(web.into()));
    assert_eq!(in_app_webview(web, false), Route::Web(web.into()));
}

#[test]
fn handled() {
    assert!(Route::Open(LinkTarget::Root).handled());
    assert!(!Route::Web(String::new()).handled());
    assert!(!Route::Ignored.handled());
}

#[test]
fn fav_tab_by_baseline_name() {
    assert_eq!(fav_tab_index(None), 0);
    assert_eq!(fav_tab_index(Some("video")), 0);
    assert_eq!(fav_tab_index(Some("cinema")), 2);
    assert_eq!(fav_tab_index(Some("cheese")), 6);
    // 基线 `byName` 区分大小写，认不出按第一个。
    assert_eq!(fav_tab_index(Some("Topic")), 0);
    assert_eq!(fav_tab_index(Some("x")), 0);
}

#[test]
fn pugv_from_uri_reads_the_first_ep_or_ss() {
    assert_eq!(
        pugv_from_uri("https://www.bilibili.com/cheese/play/ep123?x=1"),
        Some(LinkTarget::Pugv {
            season_id: None,
            ep_id: Some(123),
        })
    );
    assert_eq!(
        pugv_from_uri("bilibili://cheese/ss45"),
        Some(LinkTarget::Pugv {
            season_id: Some("45".to_owned()),
            ep_id: None,
        })
    );
    assert_eq!(pugv_from_uri("https://www.bilibili.com/video/BV1"), None);
}

#[test]
fn video_comment_without_valid_root_still_opens_the_video() {
    for url in [
        "bilibili://comment/detail/1/22222/invalid/?anchor=9000000001",
        "bilibili://comment/detail/1/22222",
        "https://www.bilibili.com/h5/comment/sub?oid=22222&pageType=1",
    ] {
        assert!(matches!(
            t(url),
            LinkTarget::Video {
                aid: Some(22222),
                root_rpid: None,
                ..
            }
        ));
    }
}
