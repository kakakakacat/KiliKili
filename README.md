<div align="center">
    <h1>KiliKili</h1>

中文 | [English](README.en.md)

<p>Rust 核心 + Slint 界面的 BiliBili 第三方客户端</p>

<img src="https://raw.githubusercontent.com/kakakakacat/KiliKili/v0.1.0/assets/screenshots/kilikili-android-home.png" width="24%" alt="Android 首页" />
<img src="https://raw.githubusercontent.com/kakakakacat/KiliKili/v0.1.0/assets/screenshots/kilikili-android-video.png" width="24%" alt="Android 播放页" />
<img src="https://raw.githubusercontent.com/kakakakacat/KiliKili/v0.1.0/assets/screenshots/kilikili-ios-home.png" width="24%" alt="iOS 首页" />
<img src="https://raw.githubusercontent.com/kakakakacat/KiliKili/v0.1.0/assets/screenshots/kilikili-ios-video.png" width="24%" alt="iOS 播放页" />

</div>

<br/>

## 适配平台

| 平台 | 最低系统版本 | 架构 |
| --- | --- | --- |
| Android | 7.0（API 24） | arm64-v8a |
| iOS / iPadOS | 16.0 | arm64 |
| macOS | 11 Big Sur | Apple Silicon / Intel |
| Windows | 10（64 位） | x64 |
| Linux | glibc 2.38+（实验性，未在真机上测试过） | x86_64 |

只支持 64 位，32 位系统与 32 位 Android 机型（armeabi-v7a）不提供安装包。

除 Android 外的安装包都没有开发者签名，装之前要绕过系统拦截，办法见下文[安装](#安装)。

## 特点

| | |
| --- | --- |
| **全面告别 Flutter** | 改用 Slint + Rust 的现代跨平台技术，持续提升性能、减少内存占用 |
| **界面重新美化** | 首页和视频播放页已重做，其他页面正在逐步适配中 |
| **GPU 补帧** | 24/30 fps 补到 60，低端机也跑满（[实测](docs/m0/spikes/2026-11-24-interp-218.md)） |
| **Liquid Glass 水滴** | 底栏选中指示，切换时拉伸回弹 |
| **灵活倍速** | 自定义倍速档位 |
| **重做「我的」页** | 账户卡片 + 一体工具胶囊 |
| **没有多余东西** | 无广告、无开屏、无商城、无推送 SDK |

## 即将到来

| | |
| --- | --- |
| 视频内搜索 | [#213](https://github.com/kakakakacat/KiliKili/issues/213) |
| 智能弹幕 | [#214](https://github.com/kakakakacat/KiliKili/issues/214) |
| 玻璃界面扩展 | [#224](https://github.com/kakakakacat/KiliKili/issues/224) |
| 实时超分 | [#633](https://github.com/kakakakacat/KiliKili/issues/633) |
| 酷炫皮肤 | [#316](https://github.com/kakakakacat/KiliKili/issues/316) |

## 下载

[最新版本](https://github.com/kakakakacat/KiliKili/releases/latest) · [全部版本](https://github.com/kakakakacat/KiliKili/releases) · [反馈](https://github.com/kakakakacat/KiliKili/issues)

## 安装

安装包都在 [Release 页](https://github.com/kakakakacat/KiliKili/releases/latest)，请只从这里下载。
除 Android 外都没有开发者签名，系统会拦一下，这是预期的，按下面的步骤放行即可。
文件名里的 `<版本>` 换成实际版本号。

**Android** —— 下载 `KiliKili_android_<版本>_arm64-v8a.apk` 直接安装。提示「禁止安装未知应用」
就按提示允许该来源；Play 保护提示「未知开发者」时点「更多详情 → 仍然安装」。新版本直接覆盖安装。

**iOS / iPadOS** —— 下载 `.ipa`。它没有签名，要用 [AltStore](https://altstore.io/)、
[SideStore](https://sidestore.io/) 或 [Sideloadly](https://sideloadly.io/) 以自己的 Apple ID 签名安装。
装完到「设置 → 通用 → VPN 与设备管理」信任该开发者，再打开「设置 → 隐私与安全性 → 开发者模式」。
免费 Apple ID 签出来的应用 7 天后失效，用同一个工具重签即可。

**macOS** —— 打开 `KiliKili_macos_<版本>.dmg`，把 KiliKili 拖进「应用程序」。首次打开提示
「无法验证开发者」时，到「系统设置 → 隐私与安全性」点「仍要打开」；若提示「已损坏」，在终端执行：

```sh
xattr -dr com.apple.quarantine /Applications/KiliKili.app
```

**Windows** —— 安装版运行 `KiliKili_windows_<版本>_x64_setup.exe`，出现蓝色「Windows 已保护你的电脑」
时点「更多信息 → 仍要运行」；便携版解压 `KiliKili_windows_<版本>_x64_portable.zip` 即用。

**Linux（实验性，没有在真机上测试过）** —— 任选一种：

```sh
sudo apt install ./KiliKili_linux_<版本>_amd64.deb      # Debian / Ubuntu
sudo dnf install ./KiliKili_linux_<版本>_amd64.rpm      # Fedora 等
chmod +x KiliKili_linux_<版本>_amd64.AppImage && ./KiliKili_linux_<版本>_amd64.AppImage
```

`.tar.gz` 是解开即用的目录。

## 从源码构建

界面是 [Slint](https://slint.dev)，宿主工程在 [`app-slint/`](app-slint)，业务核心在
[`rust/`](rust) workspace。0.1.0 及以前的 Flutter 版本已从仓库删除（#454），源码只在
tag [`v0.1.0`](https://github.com/kakakakacat/KiliKili/tree/v0.1.0)。

- 桌面（macOS / Windows / Linux）：`cd app-slint && cargo run --release`。播放需要
  libmpv，运行期按 `KILIKILI_MPV_LIB` → 平台默认库名查找。
- Android：`app-slint/android-build.sh`（需 Android SDK、NDK、JDK 17+，见脚本头注释）。
- iOS：只能在 macOS 上用 `app-slint/ios-build.sh` 打。

各平台的正式安装包由 GitHub Actions 打出，签名约定见
[docs/release/SIGNING.md](docs/release/SIGNING.md)。

## 致谢

基于 [PiliPlus](https://github.com/bggRGjQaUbCoE/PiliPlus)，感谢 [PiliPalaX](https://github.com/orz12/PiliPalaX)、[PiliPala](https://github.com/guozhigq/pilipala) 及所有贡献者。非官方客户端，遵循 [GPL-3.0](LICENSE)。
