# KiliKili 0.2.0 发布说明

> 状态：**草稿**。跟踪 issue #806，发布分支 `release/0.2`。
> 本文「给用户看的部分」（下面两行注释之间）就是 Release 正文，改了要同步改 Release。
> 所有者决定（2026-12-11）：五端与 0.1.0 相同、Linux 仍标实验性；Android 只发 arm64-v8a；
> 除 Android 外发未签名包；0.1.0 的数据不迁移，应用内不加提示，只在这里写明。
> **安装说明只写在 README「安装」一节，Release 正文只放链接**（所有者 2026-12-11 定，以后各版照此）。

---

<!-- ===== 给用户看的部分（贴进 Release 正文）从这里开始 ===== -->

## KiliKili 0.2.0

第一个 **Slint 版本**：界面从 Flutter 换成了 [Slint](https://slint.dev)，核心全部是 Rust。
非官方哔哩哔哩客户端，基于 [PiliPlus](https://github.com/bggRGjQaUbCoE/PiliPlus)；
[GPL-3.0](https://github.com/kakakakacat/KiliKili/blob/main/LICENSE)，与哔哩哔哩无关。
**支持的系统版本见 [README](https://github.com/kakakakacat/KiliKili#适配平台)。**

### 这一版有什么

- **全面告别 Flutter**：改用 Slint + Rust 的现代跨平台技术，持续提升性能、减少内存占用。
- **界面重新美化**：首页和视频播放页已重做，其他页面正在逐步适配中。

### 从 0.1.0 升级请注意

0.2.0 可以直接覆盖安装 0.1.0，但**旧版的数据不会带过来**：登录状态、设置、搜索历史、
屏蔽规则、离线缓存都需要重新登录或重新设置。

### 安装

各平台的安装与放行步骤见 [README「安装」](https://github.com/kakakakacat/KiliKili#安装)。
本版 Android 只提供 64 位（arm64-v8a）安装包，32 位机型与 x86_64 模拟器不再提供。

问题反馈：<https://github.com/kakakakacat/KiliKili/issues>，也可以在应用内「反馈」里直接提交。

<!-- ===== 给用户看的部分到这里结束 ===== -->

---

## 附：给维护者

### 待填

- [x] Linux 的 glibc 下限：候选 deb（run 48732646091）`Depends: libc6 (>= 2.39)`，已填进 README。
  0.1 是 2.38；0.2 的 Linux 包在 self-hosted runner（cpu001）上打，下限可能不同。
- [ ] 「已知问题」：回归跑完再填（#806）。
- [x] README 顶部截图换成 0.2 的手机与桌面实机截图（#806）：候选包在 macOS 与 iPhone 16 Pro Max 上实拍，匿名态。
- [ ] **发版前把 release/0.2 的 README 合回 main**：Release 正文链接的是默认分支（main）的 README「安装」一节，main 上还没有这一节，不合回去链接就会落空。

### 最低系统版本

与 0.1.0 不同，Slint 版的下限由 `app-slint/` 的工程配置决定：

| 平台 | 下限 | 依据 |
|---|---|---|
| Android | API 24（7.0） | `app-slint/android/app/build.gradle.kts` 的 `minSdk` |
| iOS | 16.0 | `app-slint/ios/project.yml` 的 `deploymentTarget`（与 `ios-build.sh` 同步） |
| macOS | 11.0 | `app-slint/packaging/macos/Info.plist` 的 `LSMinimumSystemVersion`、`mac.yml` 的 `MACOSX_DEPLOYMENT_TARGET` |
| Windows | 10 x64 | 只构建 x64 |
| Linux | glibc 2.39 | 候选 deb 的 `Depends: libc6 (>= 2.39)`（self-hosted runner 打包） |

### 版本号

版本名就是 `app-slint/Cargo.toml` 的 `version`（`tool/slint-release-env.sh` 读取）；
`rust/` workspace 的版本跟它保持一致（反馈接口的 UA 用的是 `bili-api` 的版本）。
Android 的 `versionCode` 与 macOS 的构建号取提交数，不用手动维护。

### 发版步骤

照 [0.1.0 发布说明](RELEASE-NOTES-0.1.0.md)「发版步骤」，把 tag 换成 `v0.2.0`、
分支换成 `release/0.2`。要点：先把 tag 打在候选提交上（工作流没设 `target_commitish`），
先建带正文的草稿 Release，再 `gh workflow run build.yml --ref release/0.2 -f tag=v0.2.0`，
最后从 Release 页下载产物抽查。

### 已知问题（0.2.0）

回归后填写。

### 许可证与来源

同 0.1.0：GPL-3.0，PiliPlus 的分支（源自 PiliPalaX 与 PiliPala），非官方客户端，
与哔哩哔哩（上海宽娱数码科技有限公司）无关；内容版权归原作者与平台所有；
本软件按「现状」提供，不附带任何担保（GPL v3.0 第 15、16 条）。
