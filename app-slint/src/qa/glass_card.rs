//! 很高的玻璃卡片只画窗口附近的一段底：按全高画会超过 GPU 上限，画成灰底和锯齿（#1050）。
#![allow(clippy::expect_used)]
use slint::ComponentHandle;
slint::slint! {
    #[edition = "1.19"]
    import { GlassCard } from "../../ui/kk_bar.slint";
    import { TallCardBacking } from "../../ui/tall_card.slint";
    import { Design } from "../../ui/design.slint";
    export component CardTest inherits Window {
        width: 300px; height: 400px;
        in property <length> content-height: 100px;
        in property <length> card-top;
        out property <bool> tall: card.tall;
        out property <length> card-height: card.height;
        out property <length> from: backing.y;
        out property <length> shown: backing.height;
        out property <length> margin: Design.glass-radius + 2 * Design.glass-shadow-blur;
        init => { Design.viewport-height = root.height; }
        VerticalLayout {
            alignment: start;
            card := GlassCard {
                pad: 0px;
                Rectangle { height: root.content-height; }
            }
        }
        backing := TallCardBacking {
            card-height: root.content-height;
            card-top: root.card-top;
        }
    }
}
#[test]
fn only_cards_too_big_for_a_texture_are_trimmed() {
    i_slint_backend_testing::init_no_event_loop();
    let app = CardTest::new().expect("建立卡片窗口");
    // 界面缩放越大，同样的卡片贴图越高：按物理像素判。
    for (scale, height, tall) in [
        (1.0, 100.0, false),
        (1.0, 4060.0, false),
        // 卡片本身不到 4096，加上两边各 18 的模糊就超了。
        (1.0, 4080.0, true),
        (4.0, 980.0, false),
        (4.0, 1000.0, true),
    ] {
        app.window()
            .dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
                scale_factor: scale,
            });
        app.set_content_height(height);
        assert_eq!(app.get_card_height(), height);
        assert_eq!(app.get_tall(), tall, "缩放 {scale}，高 {height}");
    }
}
#[test]
fn trimmed_backing_always_covers_the_window() {
    i_slint_backend_testing::init_no_event_loop();
    let app = CardTest::new().expect("建立卡片窗口");
    app.show().expect("显示测试窗口");
    let (window, margin, card) = (400.0, app.get_margin(), 20_000.0);
    app.set_content_height(card);
    let mut middle = Vec::new();
    for top in (-20_000..=400).step_by(37) {
        let top = top as f32;
        app.set_card_top(top);
        let (from, shown) = (app.get_from(), app.get_shown());
        assert!(
            shown <= window + 2.0 * margin + 256.0,
            "只画一小段：{shown}"
        );
        // 卡片在窗口里露出的部分全盖住；截断处离窗口至少 `margin`，圆角和投影露不出来。
        let end = from + shown;
        assert!(
            from == 0.0 || top + from <= -margin,
            "上端露出：{top} {from}"
        );
        assert!(
            end >= card || top + end >= window + margin,
            "下端露出：{top} {end}"
        );
        if from > 0.0 && end < card {
            middle.push(shown);
        }
    }
    middle.dedup();
    assert_eq!(middle.len(), 1, "滚动时长度不变，投影不用重算");
}
