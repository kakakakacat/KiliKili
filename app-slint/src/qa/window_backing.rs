//! 透明洞只能透出播放区：覆盖初始不透明底、洞的移动 / 裁切与撤销（#784）。
#![allow(clippy::expect_used)]
use slint::ComponentHandle;
slint::slint! {
    #[edition = "1.19"]
    import { WindowBacking } from "../../ui/window_backing.slint";
    export component BackingTest inherits Window {
        // 小尺寸便于逐像素检查边界，非产品布局尺寸。
        width: 32px; height: 24px; background: transparent;
        in-out property <bool> hole;
        in-out property <length> hx: 8px;
        in-out property <length> hy: 6px;
        WindowBacking {
            width: parent.width; height: parent.height;
            fill: #236487; hole: root.hole;
            hole-x: root.hx; hole-y: root.hy; hole-width: 12px; hole-height: 10px;
        }
    }
}
#[test]
fn backing_preserves_alpha_only_inside_the_current_video_rect() {
    i_slint_backend_testing::init_no_event_loop();
    let app = BackingTest::new().expect("建立底色窗口");
    app.show().expect("显示测试窗口");
    for (hole, hx, hy) in [
        (false, 8., 6.),
        (true, 8., 6.),
        (true, -4., 19.),
        (false, -4., 19.),
    ] {
        app.set_hole(hole);
        app.set_hx(hx);
        app.set_hy(hy);
        let pixels = app.window().take_snapshot().expect("截取底色");
        for y in 0..pixels.height() {
            for x in 0..pixels.width() {
                let clear = hole
                    && (x as f32) >= hx
                    && (x as f32) < hx + 12.
                    && (y as f32) >= hy
                    && (y as f32) < hy + 10.;
                let pixel = pixels.as_slice()[(y * pixels.width() + x) as usize];
                if clear {
                    assert_eq!(pixel.a, 0, "洞内必须透明：({x}, {y})");
                } else {
                    assert_eq!(
                        (pixel.r, pixel.g, pixel.b, pixel.a),
                        (35, 100, 135, 255),
                        "洞外必须保留窗口底色：({x}, {y})"
                    );
                }
            }
        }
    }
}
