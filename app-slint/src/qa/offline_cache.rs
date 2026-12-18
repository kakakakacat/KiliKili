//! #987：用合成数据出图；不连接下载引擎、不读写真实缓存。
#![allow(clippy::expect_used)]

use std::rc::Rc;
use std::time::Duration;

use slint::language::ColorScheme;
use slint::{
    ComponentHandle, Image, ModelRc, PhysicalSize, Rgba8Pixel, SharedPixelBuffer, VecModel,
};

use crate::{
    AppWindow, CacheCard, DownloadPanel, DownloadQuality, Downloading, OfflineCache,
    OfflineEntries, OfflineSearch, OfflineSeason, SlotExtent, SlotSpot, Theme,
};

fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    Rc::new(VecModel::from(items)).into()
}

fn poster(index: u8) -> Image {
    let mut pixels = SharedPixelBuffer::<Rgba8Pixel>::new(160, 100);
    for (i, pixel) in pixels.make_mut_slice().iter_mut().enumerate() {
        let dx = u8::try_from(i % 160 / 4).expect("横向分色");
        let dy = u8::try_from(i / 160 / 3).expect("纵向分色");
        *pixel = Rgba8Pixel {
            r: 37 + dx + index * 24,
            g: 54 + dy + index * 12,
            b: 104 + dx + index * 8,
            a: 255,
        };
    }
    Image::from_rgba8(pixels)
}

fn seed(app: &AppWindow) {
    let titles = [
        "街角声场：门廊有限的空间里怎样留下光和脚步声",
        "夜车里的一杯热茶",
        "山谷来信：第 2 段",
        "屋檐下的夏末",
    ];
    let items = model(
        titles
            .into_iter()
            .enumerate()
            .map(|(index, title)| CacheCard {
                title: title.into(),
                up_name: "漫行笔记".into(),
                duration: "09:41".into(),
                badge: if index == 0 { "合集" } else { "1080P" }.into(),
                count: if index == 0 { "3个视频" } else { "" }.into(),
                meta: if index == 0 { "" } else { "89 MB" }.into(),
                cover: poster(u8::try_from(index).expect("四条合成素材")),
                more: index != 0,
                checked: index == 1,
                ..Default::default()
            })
            .collect(),
    );
    let tasks = model(
        [
            ("正在下载", "暂停", 1),
            ("暂停中", "继续", 0),
            ("获取播放地址失败", "重试", 2),
            ("等待中", "开始", 0),
        ]
        .into_iter()
        .enumerate()
        .map(|(index, (status, action, tone))| CacheCard {
            title: titles[index].into(),
            meta: status.into(),
            task_action: action.into(),
            task_tone: tone,
            cover: poster(u8::try_from(index).expect("四条合成素材")),
            checked: index == 1,
            ..Default::default()
        })
        .collect(),
    );
    let slots = model(
        [0_i16, 1, 2, 3]
            .into_iter()
            .map(|index| SlotSpot {
                index: i32::from(index),
                main: f32::from(index) * 85.,
                cross: 0.,
                cross_size: 300.,
            })
            .collect(),
    );
    let extent = SlotExtent {
        total: 340.,
        revision: 1,
    };
    let cache = app.global::<OfflineCache>();
    cache.set_loading(false);
    cache.set_items(items.clone());
    cache.set_slots(items.clone());
    cache.set_spots(slots.clone());
    cache.set_extent(extent.clone());
    cache.set_queue_count(4);
    cache.set_head(CacheCard {
        title: titles[1].into(),
        meta: "正在下载".into(),
        ..Default::default()
    });
    let queue = app.global::<Downloading>();
    queue.set_items(tasks.clone());
    queue.set_slots(tasks);
    queue.set_spots(slots.clone());
    queue.set_extent(extent.clone());
    let search = app.global::<OfflineSearch>();
    search.set_searched(true);
    search.set_keyword("街角".into());
    search.set_items(items.clone());
    search.set_slots(items.clone());
    search.set_spots(slots.clone());
    search.set_extent(extent.clone());
    let season = app.global::<OfflineSeason>();
    season.set_title("街角声场".into());
    season.set_items(items.clone());
    season.set_slots(items.clone());
    season.set_spots(slots.clone());
    season.set_extent(extent.clone());
    let parts = app.global::<OfflineEntries>();
    parts.set_title("街角声场 · 雨声留白".into());
    parts.set_items(items.clone());
    parts.set_slots(items);
    parts.set_spots(slots);
    parts.set_extent(extent);
}

#[test]
fn show_actual_offline_routes_in_each_theme() {
    let Some(output) = std::env::var_os("KK_OFFLINE_SNAPSHOT_DIR") else {
        return;
    };
    slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
        i_slint_backend_testing::TestingBackendOptions {
            mock_time: true,
            renderer_name: Some("software".into()),
            ..Default::default()
        },
    )))
    .expect("初始化 Slint 软件后端");
    let app = AppWindow::new().expect("创建真实路由窗口");
    app.show().expect("显示应用");
    seed(&app);
    let panel = app.global::<DownloadPanel>();
    panel.set_video(model(vec![
        DownloadQuality {
            label: "1080P".into(),
            enabled: true,
        },
        DownloadQuality {
            label: "更高档位（需大会员）".into(),
            enabled: false,
        },
    ]));
    panel.set_audio(model(vec![DownloadQuality {
        label: "高音质".into(),
        enabled: true,
    }]));
    panel.set_video_index(0);
    panel.set_audio_index(0);
    panel.set_play_info(true);

    for (layout, w, h, touch) in [
        ("phone", 360, 800, true),
        ("landscape", 844, 390, true),
        ("desktop", 1280, 800, false),
    ] {
        app.global::<Theme>().set_touch(touch);
        app.global::<OfflineCache>().set_desktop(!touch);
        app.window().set_size(PhysicalSize::new(w, h));
        for (theme, scheme) in [("light", ColorScheme::Light), ("dark", ColorScheme::Dark)] {
            app.invoke_set_color_scheme(scheme);
            for (page, name) in [
                (90, "library"),
                (91, "queue"),
                (92, "search"),
                (96, "season"),
                (97, "entries"),
                (91, "queue-confirm"),
                (5, "picker"),
                (5, "picker-loading"),
                (5, "picker-confirm"),
            ] {
                let queue = app.global::<Downloading>();
                let confirm = name == "queue-confirm";
                queue.set_selecting(confirm);
                queue.set_checked_count(i32::from(confirm));
                queue.set_confirm_text(
                    if confirm {
                        "确定删除选中视频？"
                    } else {
                        ""
                    }
                    .into(),
                );
                app.set_page(page);
                panel.set_shown(page == 5);
                panel.set_loading(name == "picker-loading");
                panel.set_confirming(name == "picker-confirm");
                for _ in 0..3 {
                    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(400));
                }
                let image = app.window().take_snapshot().expect("真实 Slint 路由截图");
                assert_eq!((image.width(), image.height()), (w, h));
                image::save_buffer(
                    std::path::Path::new(&output).join(format!("{name}-{layout}-{theme}.png")),
                    image.as_bytes(),
                    w,
                    h,
                    image::ColorType::Rgba8,
                )
                .expect("保存截图");
            }
        }
    }
}
