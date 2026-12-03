# #410：Slint + Wry 窗口原型

这个原型检查 Wry 的平台接入，不提交登录请求。Linux 暂不适配。

Windows 下已验证 Wry 能在 Slint 的 winit 窗口内创建 WebView2 子窗口，
本地 HTML 的 JavaScript 能通过 IPC 把消息传回 Rust。`KK_GEETEST=1`
另用 `bili-api::login::pre_capture` 取得真实注册参数，加载 Flutter 同款
极验网页并解析成功消息；窗口显示在登录页的遮罩弹层里，关闭按钮和遮罩
都能撤掉它。它目前仍是调试入口，密码和短信标签尚未接入。

## 运行

在 `app-slint/` 下先运行：

```powershell
& "$env:USERPROFILE\.cargo\bin\cargo.exe" build --features wry-probe
```

`WebView2Loader.dll` 需要在程序旁边或 `PATH` 上。本机 GNU 工具链生成的
DLL 在 `target/debug/build/webview2-com-sys/*/out/x64/`；运行前把该目录
加到当前进程的 `PATH`，再设 `KK_WRY_PROBE=1` 启动程序。网页加载后会
自动发送 `auto-ok`，日志应出现：

```text
[wry-probe] WebView2 子窗口已创建
[wry-probe] IPC: auto-ok
```

2026-12-03 本机 `x86_64-pc-windows-gnu` 上 `cargo check`、`cargo build`
和上述运行路径通过。未测登录流程。正式接入前要把 `WebView2Loader.dll`
随 Windows 包分发，并确认 WebView2 Runtime 可用。

## Android 检查（2026-12-04）

隔离工程用 `aarch64-linux-android` 成功 `cargo check` Wry 0.58.2，
其构建脚本生成了 `WryActivity.kt` 等九个 Kotlin / ProGuard 文件。
这只证明 Rust 依赖可编译，**不等于 Slint + Wry APK 能运行**。
当前 `app-slint` 只有桌面 `main`，Android 的 Slint 探针使用
`NativeActivity`；Wry 则要求 `AppCompatActivity` / `WryActivity`、
`android_setup` 和 `android_binding!`。本机还缺 JDK，Slint Android
后端的构建脚本因此失败。要在 Android 真机验证，须先提供兼容的
Activity 与 APK 工程，再安装 JDK 构建并安装到设备。
