//! #986: 用真实二级路由和合成 fixture 出图；不连接账号、网络或数据库。
#![allow(clippy::expect_used)]

use std::rc::Rc;
use std::time::Duration;

use slint::language::ColorScheme;
use slint::{
    ComponentHandle, Image, ModelRc, PhysicalSize, Rgba8Pixel, SharedPixelBuffer, VecModel,
};

use crate::{
    AppWindow, FavItemCard, FeedPhase, History, HistoryCard, HistorySearch, HistorySlotSet, Later,
    LaterCard, LaterSearch, LaterSlotSet, MyReply, ReplyTextSpan, SlotExtent, SlotSpot, Sub,
    SubCard, SubDetail, Theme,
};

fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    Rc::new(VecModel::from(items)).into()
}

fn cover(index: u8) -> Image {
    let mut pixels = SharedPixelBuffer::<Rgba8Pixel>::new(160, 100);
    for (i, px) in pixels.make_mut_slice().iter_mut().enumerate() {
        let dx = u8::try_from((i % 160) / 4).expect("固定像素范围");
        let dy = u8::try_from((i / 160) / 3).expect("固定像素范围");
        *px = Rgba8Pixel {
            r: 45 + dx + index * 33,
            g: 66 + dy + index * 18,
            b: 103 + dx / 2 + index * 8,
            a: 255,
        };
    }
    Image::from_rgba8(pixels)
}

fn media_slots(width: f32, subscriptions: bool) -> (ModelRc<SlotSpot>, SlotExtent) {
    let content = (width - 2. * (width * 0.036).clamp(14., 35.)).min(1180.);
    let lanes = if subscriptions {
        width >= 600.
    } else {
        content >= 620.
    };
    let gap = if lanes { 16. } else { 0. };
    let cross_size = if lanes { (content - gap) / 2. } else { content };
    let pitch = if subscriptions {
        ((cross_size * 0.32).clamp(88., 148.) * 0.625 + 18.).max(84.)
    } else {
        108.
    };
    let spots = model(
        (0_i16..4)
            .map(|i| {
                let (row, col) = if lanes { (i / 2, i % 2) } else { (i, 0) };
                SlotSpot {
                    index: i.into(),
                    main: f32::from(row) * pitch,
                    cross: if col == 0 { 0. } else { cross_size + gap },
                    cross_size,
                }
            })
            .collect(),
    );
    let extent = SlotExtent {
        revision: 1,
        total: if lanes { 2. } else { 4. } * pitch,
    };
    (spots, extent)
}

fn seed(app: &AppWindow, width: u32) {
    let lane_width = f32::from(u16::try_from(width).expect("测试尺寸范围"));
    let (spots, extent) = media_slots(lane_width, false);
    let titles = [
        "从旧机取回一段影像",
        "夜车里的一杯热茶",
        "布置一张小桌子：在门廊有限的空间里留下光和声音",
        "楼道里的一阵风",
    ];
    let history = model(
        titles
            .iter()
            .enumerate()
            .map(|(i, title)| HistoryCard {
                title: (*title).into(),
                up_name: "白帆频道".into(),
                date: "今天 08:35".into(),
                progress: "已看至 04:10".into(),
                show_bar: true,
                ratio: 0.48,
                cover: cover(u8::try_from(i).expect("合成封面索引")),
                has_up: true,
                can_later: true,
                ..Default::default()
            })
            .collect(),
    );
    let history_slots = HistorySlotSet {
        rows: history.clone(),
        spots: spots.clone(),
        extent: model(vec![extent.clone()]),
    };
    app.global::<History>().set_items(history.clone());
    app.global::<History>().set_slots(history_slots.clone());
    app.global::<History>().set_tabs(model(
        ["全部", "视频", "直播"]
            .into_iter()
            .map(Into::into)
            .collect(),
    ));
    app.global::<History>().set_phase(FeedPhase::Ready);
    app.global::<HistorySearch>().set_items(history);
    app.global::<HistorySearch>().set_slots(history_slots);
    app.global::<HistorySearch>().set_phase(FeedPhase::Ready);
    app.global::<HistorySearch>().set_searched(true);
    app.global::<HistorySearch>().set_keyword("夜车".into());

    let later = model(
        titles
            .iter()
            .enumerate()
            .map(|(i, title)| LaterCard {
                title: (*title).into(),
                up_name: "漫行笔记".into(),
                duration: "12:08".into(),
                cover: cover(u8::try_from(i).expect("合成封面索引")),
                checked: i == 1,
                ..Default::default()
            })
            .collect(),
    );
    let later_slots = LaterSlotSet {
        rows: later.clone(),
        spots: spots.clone(),
        extent: model(vec![extent.clone()]),
    };
    app.global::<Later>().set_items(later.clone());
    app.global::<Later>().set_slots(later_slots.clone());
    app.global::<Later>().set_phase(FeedPhase::Ready);
    app.global::<LaterSearch>().set_items(later);
    app.global::<LaterSearch>().set_slots(later_slots);
    app.global::<LaterSearch>().set_phase(FeedPhase::Ready);
    app.global::<LaterSearch>().set_searched(true);
    app.global::<LaterSearch>().set_selecting(true);
    app.global::<LaterSearch>().set_checked_count(1);
    app.global::<LaterSearch>().set_keyword("城市".into());

    let (spots, extent) = media_slots(lane_width, true);
    let sub = app.global::<Sub>();
    let subscriptions = model(
        ["街角声场", "光影小课", "小城的清晨", "山谷来信"]
            .into_iter()
            .enumerate()
            .map(|(i, title)| SubCard {
                title: title.into(),
                up_name: "漫行笔记".into(),
                meta: "共 8 条视频".into(),
                badge: "合集".into(),
                cover: cover(u8::try_from(i).expect("合成封面索引")),
                ..Default::default()
            })
            .collect(),
    );
    sub.set_items(subscriptions.clone());
    sub.set_slots(subscriptions);
    sub.set_spots(spots.clone());
    sub.set_extent(extent.clone());
    sub.set_phase(FeedPhase::Ready);

    let detail = app.global::<SubDetail>();
    let episodes = model(
        titles
            .iter()
            .enumerate()
            .map(|(i, title)| FavItemCard {
                title: (*title).into(),
                up_name: "漫行笔记".into(),
                duration: "08:10".into(),
                cover: cover(u8::try_from(i).expect("合成封面索引")),
                ..Default::default()
            })
            .collect(),
    );
    detail.set_title("街角声场".into());
    detail.set_up_name("漫行笔记".into());
    detail.set_count_text("共 8 条视频".into());
    detail.set_cover(cover(1));
    detail.set_items(episodes.clone());
    detail.set_slots(episodes);
    detail.set_spots(spots);
    detail.set_extent(extent);
    detail.set_phase(FeedPhase::Ready);

    // 类型通过模型字段推导，不另向生产代码导出测试结构体。
    let comments = app.global::<MyReply>();
    let old = comments.get_items();
    let mut row = slint::Model::row_data(&old, 0).unwrap_or_default();
    row.name = "漫行笔记".into();
    row.meta = "今天 08:35".into();
    row.like = "12".into();
    row.message = model(vec![ReplyTextSpan {
        text: "这段声音剪得很舒服。背景的脚步和车窗后的车流一前一后，保留了一点呼吸。".into(),
        ..Default::default()
    }]);
    let items = model(vec![row]);
    comments.set_items(items.clone());
    comments.set_slots(items);
    comments.set_spots(model(vec![SlotSpot {
        index: 0,
        main: 0.,
        cross: 0.,
        cross_size: lane_width - 32.,
    }]));
    comments.set_slot_extent(SlotExtent {
        total: 160.,
        revision: 1,
    });
}

#[test]
fn captures_mine_tool_routes_when_requested() {
    let Some(dir) = std::env::var_os("KK_MINE_TOOLS_SNAPSHOT_DIR") else {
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
    let app = AppWindow::new().expect("创建真实路由窗口");
    app.show().expect("显示真实路由窗口");
    for (viewport, w, h, touch) in [
        ("phone", 360, 800, true),
        ("landscape", 844, 390, true),
        ("desktop", 1280, 800, false),
    ] {
        app.global::<Theme>().set_touch(touch);
        app.window().set_size(PhysicalSize::new(w, h));
        seed(&app, w);
        for (theme, scheme) in [("light", ColorScheme::Light), ("dark", ColorScheme::Dark)] {
            app.invoke_set_color_scheme(scheme);
            for (page, name) in [
                (11, "history"),
                (12, "history-search"),
                (13, "later"),
                (14, "later-search-select"),
                (21, "subscriptions"),
                (22, "subscription-detail"),
                (28, "my-comments"),
            ] {
                app.set_page(page);
                i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(400));
                let shot = app.window().take_snapshot().expect("截取真实 Slint 路由");
                assert_eq!((shot.width(), shot.height()), (w, h));
                image::save_buffer(
                    std::path::Path::new(&dir).join(format!("{name}-{viewport}-{theme}.png")),
                    shot.as_bytes(),
                    shot.width(),
                    shot.height(),
                    image::ColorType::Rgba8,
                )
                .expect("保存 Slint 截图");
            }
        }
    }
}
