<div align="center">
    <h1>KiliKili</h1>

中文 | [English](README.en.md)

<p>Rust 核心 + Slint 界面的 BiliBili 第三方客户端</p>

<img src="assets/screenshots/kilikili-macos-home.png" width="49%" alt="macOS 首页" />
<img src="assets/screenshots/kilikili-macos-video.png" width="49%" alt="macOS 播放页" />
<br/>
<img src="assets/screenshots/kilikili-ios-home.png" width="24%" alt="iOS 首页" />
<img src="assets/screenshots/kilikili-ios-video.png" width="24%" alt="iOS 播放页" />
<p><sub>截图来自较早版本，展示 macOS 和 iOS 的首页与播放页。</sub></p>

</div>

<br/>

## 适配平台

| 平台 | 最低系统版本 | 架构 |
| --- | --- | --- |
| Android | 7.0（API 24） | arm64-v8a |
| iOS / iPadOS | 16.0 | arm64 |
| macOS | 11 Big Sur | Apple Silicon / Intel |
| Windows | 10（64 位） | x64 |
| Linux | glibc 2.39+（实验性，未在真机上测试过） | x86_64 |

只支持 64 位，32 位系统与 32 位 Android 机型（armeabi-v7a）不提供安装包。

除 Android 外的安装包都没有开发者签名，装之前要绕过系统拦截，办法见下文[安装](#安装)。

## 特点

| | |
| --- | --- |
| **Rust 核心 + Slint 界面** | 五个平台共用 Rust 业务核心，界面由 Slint 实现 |
| **更新的界面** | 首页、播放页、搜索、收藏和动态子页已经改版 |
| **GPU 补帧** | 24/30 fps 视频可跟随屏幕刷新率插帧，负载过高时回退到片源帧率（[实测](docs/m0/spikes/2026-11-24-interp-218.md)） |
| **Liquid Glass 水滴** | 底栏选中指示，切换时拉伸回弹 |
| **灵活倍速** | 自定义倍速档位 |
| **重做「我的」页** | 账户卡片 + 一体工具胶囊 |
| **没有多余东西** | 无广告、无商城、无推送 SDK |

## 0.3.0 更新

- 搜索、收藏与动态子页更新了界面，首页推荐轮播加入粒子转场。
- 番剧、影视和课堂接入专用详情播放页；普通在线视频可续播并同步观看进度。
- 直播支持显示部分直播流携带的官方实时字幕；手机播放左侧竖滑调亮度、右侧调音量。

完整新增功能、Bug 修复和安装说明见 [0.3.0 发布说明](docs/release/RELEASE-NOTES-0.3.0.md)。
[0.3.1](docs/release/RELEASE-NOTES-0.3.1.md) 修复 0.3.0 的构建锁文件，不新增应用功能。
v0.3.1 标签对应 `2f3eaed`；[该 Release](https://github.com/kakakakacat/KiliKili/releases/tag/v0.3.1) 补发的两个 macOS DMG 来自 `319e0e6`，不是原标签的构建。

## `main` 上的界面更新（未发布）

以下重构已合入 `main`，不在 v0.3.1 安装包中：

- [离线缓存与下载](https://github.com/kakakakacat/KiliKili/issues/987)、[播放器操作浮层](https://github.com/kakakakacat/KiliKili/issues/988)。
- [UP 主空间与关注](https://github.com/kakakakacat/KiliKili/issues/989)、[账号与安全](https://github.com/kakakakacat/KiliKili/issues/990)、[发现频道二级页](https://github.com/kakakakacat/KiliKili/issues/991)。
- [音频与音乐](https://github.com/kakakakacat/KiliKili/issues/992)、[共享浮层与通用状态](https://github.com/kakakakacat/KiliKili/issues/993)。

本批更新可从提交 [`ea7e19e5816e`](https://github.com/kakakakacat/KiliKili/commit/ea7e19e5816e7f47beec5f3d41706ae028d6f87a) 构建验证。
该提交的 [Regression CI](https://github.com/kakakakacat/KiliKili/actions/runs/50294676652) 已通过；回归不生成安装包，也不替代真机验证。
需要验证包时，按 [手动构建](docs/ci/OPERATIONS.md#手动构建) 选择平台并将 `tag` 留空，不会创建 Release。

## 即将到来

| | |
| --- | --- |
| 视频内搜索 | [#213](https://github.com/kakakakacat/KiliKili/issues/213) |
| 智能弹幕 | [#214](https://github.com/kakakakacat/KiliKili/issues/214) |
| 玻璃界面扩展 | [#224](https://github.com/kakakakacat/KiliKili/issues/224) |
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

在 AltStore Classic 或 SideStore 的「源」中点「+」，粘贴下方地址即可订阅正式版。
发布新版后刷新源即可查看更新。免费 Apple ID 仍需每 7 天续签。

`https://raw.githubusercontent.com/kakakakacat/KiliKili/altsource/apps.json`

**macOS** —— 按芯片选包：M 系列（M1、M2…）下载 `KiliKili_mac_<版本>_arm64.dmg`，Intel 下载
`KiliKili_mac_<版本>_x86_64.dmg`。不确定是哪种就点屏幕左上角的苹果菜单 →「关于本机」，「芯片」一栏写着
Apple M… 的是 M 系列，「处理器」一栏写着 Intel 的是 Intel。Intel 的包在 M 系列上也能经 Rosetta 运行，但更慢；
M 系列的包在 Intel Mac 上打不开。打开 dmg，把 KiliKili 拖进「应用程序」。首次打开提示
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
