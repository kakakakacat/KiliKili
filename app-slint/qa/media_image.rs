//! 验证滚出视口、切页与回到前台时切换动图和静帧。
#![allow(clippy::expect_used)]

use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};

slint::slint! {
    #[edition = "1.19"]
    import { MediaImage } from "../ui/media_image.slint";
    export { MediaAnimation } from "../ui/media_image.slint";

    export component Probe inherits Window {
        width: 100px;
        height: 100px;
        in property <image> still;
        in property <bool> page-active: true;
        in property <length> offset;
        out property <int> image-width: media.source.width;
        media := MediaImage {
            y: root.offset;
            width: 20px;
            height: 20px;
            still: root.still;
            url: "https://example.invalid/test.gif";
            page-active: root.page-active;
            viewport: { x: 0px, y: 0px, width: 100px, height: 100px };
        }
    }
}

fn pixels(width: u32) -> Image {
    Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::new(width, 2))
}

fn assert_image_width(probe: &Probe, expected: i32) {
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::ZERO);
    assert_eq!(probe.get_image_width(), expected);
}

#[test]
fn checks_both_viewport_and_lifecycle() {
    i_slint_backend_testing::init_no_event_loop();
    let probe = Probe::new().expect("创建动图测试窗口");
    let media = probe.global::<MediaAnimation>();
    media.on_lookup(|_| pixels(3));
    probe.set_still(pixels(2));
    assert_image_width(&probe, 3);

    probe.set_offset(100.);
    assert_image_width(&probe, 2);
    probe.set_offset(99.);
    assert_image_width(&probe, 3);

    probe.set_page_active(false);
    assert_image_width(&probe, 2);
    probe.set_page_active(true);
    assert_image_width(&probe, 3);

    media.set_foreground(false);
    assert_image_width(&probe, 2);
    media.set_foreground(true);
    assert_image_width(&probe, 3);
}
