//! 玻璃卡片太高时不画投影：投影贴图按卡片全高建，超过 GPU 上限会画成灰底（#1050）。
#![allow(clippy::expect_used)]
use slint::ComponentHandle;
slint::slint! {
    #[edition = "1.19"]
    import { GlassCard } from "../../ui/kk_bar.slint";
    export component CardTest inherits Window {
        width: 300px; height: 400px;
        in property <length> content-height: 100px;
        in property <bool> growing;
        out property <bool> has-shadow: card.has-shadow;
        out property <length> card-height: card.height;
        VerticalLayout {
            alignment: start;
            card := GlassCard {
                growing: root.growing;
                pad: 0px;
                Rectangle { height: root.content-height; }
            }
        }
    }
}
#[test]
fn only_cards_that_fit_a_texture_cast_a_shadow() {
    i_slint_backend_testing::init_no_event_loop();
    let app = CardTest::new().expect("建立卡片窗口");
    app.set_growing(true);
    assert!(!app.get_has_shadow(), "会变长的列表一开始就不画");
    app.set_growing(false);
    // 界面缩放越大，同样的卡片贴图越高：按物理像素判。
    for (scale, height, shadow) in [
        (1.0, 100.0, true),
        (1.0, 4060.0, true),
        // 卡片本身不到 4096，加上两边各 18 的模糊就超了。
        (1.0, 4080.0, false),
        (4.0, 980.0, true),
        (4.0, 1000.0, false),
    ] {
        app.window()
            .dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
                scale_factor: scale,
            });
        app.set_content_height(height);
        assert_eq!(app.get_card_height(), height);
        assert_eq!(app.get_has_shadow(), shadow, "缩放 {scale}，高 {height}");
    }
}
