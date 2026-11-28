fn main() {
    // 失败时让构建直接停下：`slint-build` 的报错带行列号，比运行时找不到
    // 组件好查得多。
    if let Err(e) = slint_build::compile("ui/app.slint") {
        panic!("Slint 编译失败: {e}");
    }
}
