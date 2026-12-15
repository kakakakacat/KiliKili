//! 使用真实页面和本地样例，避免发送私信或写入账号设置。
#![allow(clippy::expect_used)]
use crate::slots::SlotList;
use crate::{
    AppWindow, ChatRow, Contact, FeedPhase, FollowCard, KeywordBlock, LikeRow, LikeUserRow,
    MsgFeed, MsgFeedRow, MsgLike, MsgSetting, MsgSettingRow, ReplyTextSpan, SessionCard,
    SessionMenuItem, SysMsgRow, Whisper, WhisperChat, WhisperSetting,
};
use slint::{ComponentHandle, ModelRc, VecModel, language::ColorScheme};
use std::rc::Rc;
use std::time::Duration;

fn text(value: &str) -> ModelRc<ReplyTextSpan> {
    ModelRc::new(VecModel::from(vec![ReplyTextSpan {
        text: value.into(),
        ..Default::default()
    }]))
}

/// 列表改成只摆可见区的槽位之后（#938），截图要把数据装进 `SlotList`、接上排版回调；
/// 光给全部数据的模型，界面上一条也不摆。
fn slots<T: Clone + 'static>(
    app: &AppWindow,
    config: virtual_list::Config,
    kinds: usize,
    kind_of: fn(&T) -> usize,
    publish: fn(&AppWindow, crate::SlotExtent),
    rows: Vec<T>,
) -> Rc<SlotList<T>> {
    let weak = app.as_weak();
    let list = Rc::new(SlotList::new(config, kinds, kind_of, move |extent| {
        if let Some(app) = weak.upgrade() {
            publish(&app, extent);
        }
    }));
    list.extend(rows);
    list
}

fn populate(app: &AppWindow) {
    let inbox = app.global::<Whisper>();
    inbox.set_logged_in(true);
    inbox.set_dots(
        [crate::DotItem {
            icon: 2,
            title: "消息设置".into(),
        }]
        .into(),
    );
    inbox.set_outside(
        [crate::DotItem {
            icon: 4,
            title: "通讯录".into(),
        }]
        .into(),
    );
    let face = slint::Image::load_from_path(std::path::Path::new("ui/icons/guest_artwork.jpg"))
        .expect("读取本地示例图");
    inbox.set_phase(FeedPhase::Ready);
    inbox.set_feed_unread([3, 0, 12, 1].into());
    let names = [
        "小岛放映室",
        "阿澈",
        "桃子汽水",
        "未关注人消息",
        "林间来信",
        "小满同学",
        "山野日记",
    ];
    let items = names
        .iter()
        .enumerate()
        .map(|(i, name)| SessionCard {
            name: (*name).into(),
            face: face.clone(),
            peer: i.to_string().into(),
            time: "18:42".into(),
            summary: "海边那段晚霞，拍得太好看了！".into(),
            pinned: i == 0,
            muted: i == 2,
            unread: [1, 0, 2, 1, 0, 0, 0][i],
            unread_text: "12".into(),
            ..Default::default()
        })
        .collect::<Vec<_>>();
    let sessions = |publish: fn(&AppWindow, crate::SlotExtent)| {
        slots(
            app,
            virtual_list::Config {
                sizing: virtual_list::Sizing::Fixed(72.),
                ..virtual_list::Config::measured(72., 216.)
            },
            1,
            |_| 0,
            publish,
            items.clone(),
        )
    };
    let main = sessions(|app, extent| app.global::<Whisper>().set_slot_extent(extent));
    let sec = sessions(|app, extent| app.global::<Whisper>().set_sec_slot_extent(extent));
    inbox.set_items(main.source());
    inbox.set_slots(main.rows(0));
    inbox.set_spots(main.spots(0));
    inbox.set_sec_items(sec.source());
    inbox.set_sec_slots(sec.rows(0));
    inbox.set_sec_spots(sec.spots(0));
    inbox.on_arrange(move |l, view, fresh| if l == 1 { &sec } else { &main }.arrange(&view, fresh));
    inbox.set_sec_phase(FeedPhase::Ready);
    inbox.set_sec_title("未关注人消息".into());
    let chat = app.global::<WhisperChat>();
    chat.set_face(face.clone());
    chat.set_name(names[0].into());
    chat.set_can_send(true);
    chat.set_phase(FeedPhase::Ready);
    let messages = slots(
        app,
        virtual_list::Config {
            spacing: 12.,
            ..virtual_list::Config::measured(80., 300.)
        },
        2,
        |r: &ChatRow| usize::from(!(r.kind <= 2 || r.kind == 4)),
        |app, extent| app.global::<WhisperChat>().set_slot_extent(extent),
        vec![
            ChatRow {
                time: "18:26".into(),
                owner: true,
                text: text("上次说的那条海边小路，终于找到啦。"),
                ..Default::default()
            },
            ChatRow {
                time: "18:30".into(),
                text: text("是沿着电车轨道走的那条吗？"),
                ..Default::default()
            },
            ChatRow {
                time: "18:35".into(),
                owner: true,
                text: text("对！刚好赶上了最后一班车。"),
                ..Default::default()
            },
            ChatRow {
                time: "18:42".into(),
                text: text("海边那段晚霞，拍得太好看了！"),
                ..Default::default()
            },
        ],
    );
    chat.set_items(messages.source());
    chat.set_bubble_slots(messages.rows(0));
    chat.set_bubble_spots(messages.spots(0));
    chat.set_card_slots(messages.rows(1));
    chat.set_card_spots(messages.spots(1));
    let sized = messages.clone();
    chat.on_arrange(move |view, fresh| messages.arrange(&view, fresh));
    chat.on_sized(move |size, fresh| sized.sized(&size, fresh));
    let feed = app.global::<MsgFeed>();
    feed.set_reply_phase(FeedPhase::Ready);
    feed.set_at_phase(FeedPhase::Ready);
    let measured = virtual_list::Config::measured(110., 300.);
    let replies = slots(
        app,
        measured,
        1,
        |_| 0,
        |app, extent| app.global::<MsgFeed>().set_reply_slot_extent(extent),
        vec![MsgFeedRow {
            face: face.clone(),
            title: text("阿澈 回复了我的评论"),
            content: text("这个机位真的太美了，想去看看！"),
            target: "我：傍晚六点的光刚刚好。".into(),
            fresh: true,
            has_content: true,
            time: "今天 18:30".into(),
            ..Default::default()
        }],
    );
    let ats = slots(
        app,
        measured,
        1,
        |_| 0,
        |app, extent| app.global::<MsgFeed>().set_at_slot_extent(extent),
        vec![MsgFeedRow {
            face: face.clone(),
            title: text("阿澈 在评论中 @了我"),
            content: text("@一颗柚子 一起去看海吧！"),
            fresh: true,
            has_content: true,
            time: "今天 18:30".into(),
            ..Default::default()
        }],
    );
    feed.set_reply_items(replies.source());
    feed.set_reply_slots(replies.rows(0));
    feed.set_reply_spots(replies.spots(0));
    feed.set_at_items(ats.source());
    feed.set_at_slots(ats.rows(0));
    feed.set_at_spots(ats.spots(0));
    let feeds = [replies, ats];
    let sized = feeds.clone();
    feed.on_arrange(move |l, view, fresh| feeds[usize::from(l == 1)].arrange(&view, fresh));
    feed.on_sized(move |l, size, fresh| sized[usize::from(l == 1)].sized(&size, fresh));
    let like = app.global::<MsgLike>();
    like.set_phase(FeedPhase::Ready);
    let likes = slots(
        app,
        virtual_list::Config::measured(100., 300.),
        1,
        |_| 0,
        |app, extent| app.global::<MsgLike>().set_slot_extent(extent),
        vec![LikeRow {
            face0: face.clone(),
            face1: face.clone(),
            face_count: 2,
            title: text("阿澈 等 12 人赞了我的视频"),
            fresh: true,
            subtitle: "海边慢车｜在日落前抵达".into(),
            time: "今天 18:30".into(),
            ..Default::default()
        }],
    );
    like.set_detail_phase(FeedPhase::Ready);
    like.set_detail_card("海边慢车｜在日落前抵达".into());
    let users = slots(
        app,
        virtual_list::Config {
            sizing: virtual_list::Sizing::Fixed(69.),
            ..virtual_list::Config::measured(69., 300.)
        },
        1,
        |_| 0,
        |app, extent| app.global::<MsgLike>().set_detail_slot_extent(extent),
        vec![LikeUserRow {
            face: face.clone(),
            name: "阿澈".into(),
            time: "今天 18:30".into(),
        }],
    );
    like.set_sys_phase(FeedPhase::Ready);
    let notices = slots(
        app,
        virtual_list::Config::measured(130., 300.),
        1,
        |_| 0,
        |app, extent| app.global::<MsgLike>().set_sys_slot_extent(extent),
        vec![SysMsgRow {
            title: "视频审核通过".into(),
            content: text("你投稿的视频已通过审核。"),
            time: "今天 18:30".into(),
            fresh: true,
        }],
    );
    like.set_items(likes.source());
    like.set_slots(likes.rows(0));
    like.set_spots(likes.spots(0));
    like.set_detail_items(users.source());
    like.set_detail_slots(users.rows(0));
    like.set_detail_spots(users.spots(0));
    like.set_sys_items(notices.source());
    like.set_sys_slots(notices.rows(0));
    like.set_sys_spots(notices.spots(0));
    {
        let (likes, users, notices) = (likes.clone(), users.clone(), notices.clone());
        like.on_arrange(move |l, view, fresh| match l {
            1 => users.arrange(&view, fresh),
            2 => notices.arrange(&view, fresh),
            _ => likes.arrange(&view, fresh),
        });
    }
    like.on_sized(move |l, size, fresh| match l {
        1 => users.sized(&size, fresh),
        2 => notices.sized(&size, fresh),
        _ => likes.sized(&size, fresh),
    });
    let setting = app.global::<WhisperSetting>();
    setting.set_user_phase(1);
    setting.set_ss_phase(1);
    setting.set_dnd_phase(1);
    setting.set_face(face.clone());
    setting.set_name(names[0].into());
    setting.set_pinned(true);
    setting.set_push_shown(true);
    setting.set_push_on(true);
    let settings = app.global::<MsgSetting>();
    settings.set_phase(1);
    settings.set_title("消息设置".into());
    settings.set_rows(ModelRc::new(VecModel::from(vec![
        MsgSettingRow {
            title: "接收陌生人私信".into(),
            on: true,
            ..Default::default()
        },
        MsgSettingRow {
            kind: 1,
            title: "消息屏蔽词".into(),
            ..Default::default()
        },
    ])));
    let keywords = app.global::<KeywordBlock>();
    keywords.set_phase(1);
    keywords.set_keywords(
        [
            "加群".into(),
            "免费领取".into(),
            "兼职推广".into(),
            "互粉互赞".into(),
            "抽奖链接".into(),
            "代运营".into(),
        ]
        .into(),
    );
    let contact = app.global::<Contact>();
    contact.set_follow_phase(FeedPhase::Ready);
    contact.set_follow_items(ModelRc::new(VecModel::from(
        names
            .map(|name| FollowCard {
                face: face.clone(),
                name: name.into(),
                verify: -1,
                ..Default::default()
            })
            .to_vec(),
    )));
}

#[test]
fn capture_messages_when_requested() {
    let Some(dir) = std::env::var_os("KK_MESSAGE_SNAPSHOT_DIR") else {
        return;
    };
    slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
        i_slint_backend_testing::TestingBackendOptions {
            mock_time: true,
            renderer_name: Some("software".into()),
            ..Default::default()
        },
    )))
    .expect("初始化软件截图后端");
    let app = AppWindow::new().expect("创建消息页测试窗口");
    crate::reply_text::install(&app);
    app.set_app_font_weight(400);
    app.set_app_font_family("Noto Sans CJK SC".into());
    app.show().expect("显示截图窗口");
    populate(&app);
    let inbox = app.global::<Whisper>();
    for (w, h) in [
        (360, 800),
        (393, 852),
        (852, 393),
        (1280, 800),
        (1920, 1080),
    ] {
        app.window().set_size(slint::PhysicalSize::new(w, h));
        for (mode, scheme) in [("light", ColorScheme::Light), ("dark", ColorScheme::Dark)] {
            app.invoke_set_color_scheme(scheme);
            for page in [52, 53, 54, 55, 56, 57, 58, 61, 62, 63, 65, 67, 0] {
                if w != 393 && !matches!(page, 52 | 61 | 0) {
                    continue;
                }
                inbox.set_selected_peer(if page == 61 { "0" } else { "" }.into());
                app.set_page(if page == 0 { 52 } else { page });
                if page == 61 {
                    let chat = app.global::<WhisperChat>();
                    chat.set_draft(
                        if mode == "dark" {
                            "下次一起去看海吧！"
                        } else {
                            ""
                        }
                        .into(),
                    );
                    chat.set_can_publish(mode == "dark");
                }
                if page == 0 {
                    inbox.set_menu_face(app.global::<WhisperChat>().get_face());
                    inbox.set_menu_name("小岛放映室".into());
                    inbox.set_anchor_x(350.);
                    inbox.set_anchor_y(280.);
                    inbox.set_menu_items(ModelRc::new(VecModel::from(
                        ["移除置顶", "标为已读", "开启免打扰", "删除"]
                            .into_iter()
                            .enumerate()
                            .map(|(i, label)| SessionMenuItem {
                                text: label.into(),
                                icon: i as i32,
                                danger: i == 3,
                            })
                            .collect::<Vec<_>>(),
                    )));
                }
                for ms in [20, 400] {
                    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
                }
                let shot = app.window().take_snapshot().expect("截取消息页");
                image::save_buffer(
                    std::path::Path::new(&dir).join(format!("{w}-{page}-{mode}.png")),
                    shot.as_bytes(),
                    shot.width(),
                    shot.height(),
                    image::ColorType::Rgba8,
                )
                .expect("保存截图");
                inbox.set_menu_items(Default::default());
                i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(400));
            }
        }
    }
}
