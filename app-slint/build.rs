fn main() {
    // iOS 把简体中文字体编进二进制（#206，`src/fonts_ios.rs`）；字体不进仓库，
    // 缺了就在这里说清楚怎么补，别让 include_bytes! 报一句找不到文件。
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("ios") {
        let font = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts/NotoSansSC-VF.ttf");
        println!("cargo:rerun-if-changed={}", font.display());
        if !font.exists() {
            panic!("iOS 构建缺中文字体：先运行 tool/fetch-cjk-font.sh（#206）");
        }
    }
    // 失败时让构建直接停下：`slint-build` 的报错带行列号，比运行时找不到
    // 组件好查得多。
    if let Err(e) = slint_build::compile("ui/app.slint") {
        panic!("Slint 编译失败: {e}");
    }
}
