// iOS App 的入口：把控制权交给 Rust（`src/lib.rs` 的 `kilikili_ios_main`）。
// Slint 的 winit 后端在里面调 UIApplicationMain，不会返回。
extern void kilikili_ios_main(void);

int main(void) {
    kilikili_ios_main();
    return 0;
}
