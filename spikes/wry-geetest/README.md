# #410：Slint + Wry 窗口原型

这个原型检查 Wry 的平台接入，不提交登录请求。Linux 暂不适配。

Windows 下已验证 Wry 能在 Slint 的 winit 窗口内创建 WebView2 子窗口，
本地 HTML 的 JavaScript 能通过 IPC 把消息传回 Rust。`KK_GEETEST=1`
另用 `bili-api::login::pre_capture` 取得真实注册参数，加载 Flutter 同款
极验网页并解析成功消息；窗口显示在登录页的遮罩弹层里，关闭按钮和遮罩
都能撤掉它。上述为探针记录；正式密码 / 短信与风控表单现已接入
`app-slint/src/login_forms.rs`，见下方「正式宿主边界」。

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

## macOS / Android / iOS 验证（2026-12-04）

三端均在本机编译并运行，未使用 iPhone 模拟器。极验都复用
`app-slint/src/geetest_page.rs` 与 `geetest.html`；预注册调用既有
`bili_api::login::pre_capture`，不复制协议实现，不发送密码、短信或登录请求。
完整验证结果只检查三个字段非空，日志不打印字段值或注册 token。

| 平台 | 承载方式 | 结果 |
|---|---|---|
| macOS arm64 | 完整 `app-slint` 宿主中的 WKWebView 子视图 | 编译、页面显示、`auto-ok`、真实极验完整结果回调通过 |
| Android 14 / DN-ENG41 真机 | Slint NativeActivity + 同进程独立 Wry Activity | APK 构建安装、网页显示、外部极验脚本、自动和手动 IPC、真实极验完整结果、关闭返回与重开通过 |
| iOS 27.3 / iPhone 16 Pro Max 真机 | 最小 Slint 宿主中的 WKWebView 子视图 | 静态库与 Xcode 构建安装、自动 IPC、外部脚本、真实极验通过；所有者在手机上完成验证并确认关闭、重开正常，日志收到对应消息 |

Android 另验证了：网页打开时切后台，从启动器回到同一个 Slint 宿主（原生入口
只执行一次），再次打开网页仍收到自动 / 手动 IPC，并能关闭返回。
`SlintActivity` 使用 `singleTask`，从启动器返回会撤掉上层 Wry Activity；
这不证明原验证码页面在这种切换后仍能续验。

这轮证明的是 WebView 接入可行性，当时尚未接入密码 / 短信与风控登录链
（正式桌面表单见文末），也不代表完整 `app-slint` 移动版已能打包或通过
功能回归。Linux 未适配；
Windows 沿用上面的既有记录，本轮没有 Windows 设备复验。

### macOS

```sh
cd app-slint
cargo build --features wry-probe
KK_WRY_PROBE=1 KK_CREDENTIALS=/tmp/kk-probe-credentials.json ./target/debug/kilikili-slint
# 退出上面的进程后，换成真实极验；不提交登录请求。
KK_GEETEST=1 KK_CREDENTIALS=/tmp/kk-probe-credentials.json ./target/debug/kilikili-slint
```

普通探针日志应出现 `系统 WebView 子窗口已创建` 和 `IPC: auto-ok`；
真实极验完成后出现 `[geetest] 收到完整验证结果`。
`KK_CREDENTIALS` 隔离账号凭据；完整宿主仍会读取正常的显示设置和缓存。

### Android

```sh
cd spikes/wry-geetest
./android-build.sh
adb install -r android/app/build/outputs/apk/debug/app-debug.apk
adb shell am start -n dev.kilikili.spike.wryprobe/dev.kilikili.wryprobe.SlintActivity
adb logcat -s kk-wry:I
# 与构建相同的 NDK / Kotlin 生成环境下做静态检查。
./android-build.sh --clippy
```

默认 SDK 路径为 macOS 的 `~/Library/Android/sdk`，可用 `ANDROID_HOME` /
`ANDROID_NDK_HOME` 覆盖；默认 NDK 30.0.16248370，须有 JDK 17 或更新版本。
Slint 的 Skia 预编译库用了 NDK 30 的 `__hash_memory`，NDK 28 的 libc++
缺这个符号；脚本把匹配的 `libc++_shared.so` 随 APK 打包。APK 用独立包名与
调试签名，不替换正式应用。

Android 的两处集成差异不能靠 `cfg` 放开就解决：

- NativeActivity 接管整个 Window 的 Surface。直接往它的内容视图加 WebView，
  JavaScript 和 IPC 都能跑，画面却被 Slint 覆盖；本轮实际截图发现了这个问题。
  改用独立 Activity 后，Wry 在 Java UI Looper 创建 WebView，退出后恢复 Slint。
- Wry 0.58.2 的 Android `AndroidNdkWindowHandle` 字段实际接收
  WindowManager 的 JNI 对象，不能传 Slint 的 ANativeWindow 指针。
  探针用 GlobalRef 保活并局部封装这一版本特性；Wry 升级时必须重查。

Wry 构建脚本生成八个 Kotlin / ProGuard 文件；唯独 `WryActivity` 用本地
Activity 胶水替换，不引入第二套 Tao 事件循环。IPC 来自 Java Bridge 线程，
关闭操作须投回 UI Looper，不能从该线程取 UI 线程的 thread-local WebView。
探针不覆盖文件选择、相机、录音、进程被杀恢复或 Android 多窗口。

### iOS 真机

```sh
cd spikes/wry-geetest
DEVELOPMENT_TEAM=<签名团队> SPIKE_DEVICE=<iPhone-UDID> ./ios-build.sh
xcrun devicectl device process launch --device <iPhone-UDID> --console \
  --terminate-existing dev.kilikili.spike.wryprobe
# 自动打开真实极验（只预注册），让用户在手机上完成验证。
xcrun devicectl device process launch --device <iPhone-UDID> --console \
  --terminate-existing --environment-variables '{"KK_GEETEST":"1"}' \
  dev.kilikili.spike.wryprobe
```

需要 Xcode、xcodegen 和有效的开发签名。`cargo rustc --crate-type staticlib`
只生成给 Xcode 的静态库；Xcode 需要显式链接 Rust 的 framework 依赖，详见
`ios/project.yml`。本机 Skia / ring 预编译对象要求 iOS 27.2，故探针最低版本
也设为 27.2；本轮不声称验证了旧 iOS 兼容性。UIWindowScene 使用 Slint 自带的
`SlintWindowSceneDelegate`，不另起 UIKit 事件循环。

默认打开的本地页应收到 `auto-ok` / `geetest-js-ok`；真实极验收到 `ready`，
人工完成后收到 `success` 和 `完整极验结果已收到（未提交登录）`。
点击网页「关闭」回到 Slint，再点「打开 / 重开 WebView」检查生命周期。

### 自动检查

在 `rust/` 运行 `cargo fmt --check`、`cargo clippy --workspace --all-targets`、
`cargo test --workspace`；在 `app-slint/` 运行 `cargo fmt --check` 与
`cargo clippy --features wry-probe --all-targets`；在本目录运行
`cargo fmt --check`、`cargo clippy --lib`、`cargo test --lib`、
`cargo clippy --lib --target aarch64-apple-ios` 与 Android 上述静态检查。
共享页面保留原注册参数成组、HTML 转义与不泄漏 token 的测试。
这次没有运行性能或功耗测量，也未改变 CI 工作流。

## 正式宿主边界（#410，2026-12-04）

正式 `app-slint` 默认启用 `webview`，Windows / macOS 不必再开探针 feature
即可在密码 / 短信登录时使用极验。`wry-probe` 仅增加调试入口。验证码关闭、
加载错误和超时会释放提交状态；切标签、离页或取消风控后丢弃在飞结果，旧
WebView 的 IPC 和超时回调不会串到新窗口。原生内容随窗口尺寸调整。
短信保留 60 秒发送冷却和 5 分钟有效期，凭证绑定发送时的区号与号码；
标签切换保留短信状态，退出登录页时销毁临时凭证并停止冷却计时。
区号表由 `bili_domain::dial_prefix` 提供，Flutter 同读 FRB 导出，原 Dart 表删除。
冷却与五分钟失效判断也由共享 Rust 函数给出，Flutter 不再硬编码阈值。

这次交付按迁移规则验证代码与编译，没有再次发送真实短信或提交真实账号。
iOS 仍是本目录的独立接入探针。Android 已由 #448 接进正式宿主：
`app-slint/android/` 照本探针的独立 Wry Activity 接法（`app-slint/src/android_host.rs`），
打包见 `app-slint/android-build.sh`；本目录的 Android 工程只留作对照。Linux 尚未接入 GTK WebView，遇到
服务端要求人机验证时明确提示使用其它登录方式；普通密码 / 短信请求仍可发出。
以上差异随正式移动宿主与 Linux 平台集成统一补齐，不能把探针结果当成完整
移动登录链已通过。Windows 发布目录仍须附上匹配的 WebView2Loader.dll，
并在目标设备安装 WebView2 Runtime。
