# KiliKili 0.2.0 发布说明

> 状态：**草稿**。跟踪 issue #806，发布分支 `release/0.2`。
> 本文「给用户看的部分」（下面两行注释之间）就是 Release 正文，改了要同步改 Release。
> 所有者决定（2026-12-11）：五端与 0.1.0 相同、Linux 仍标实验性；Android 只发 arm64-v8a；
> 除 Android 外发未签名包；0.1.0 的数据不迁移，应用内不加提示，只在这里写明。

---

<!-- ===== 给用户看的部分（贴进 Release 正文）从这里开始 ===== -->

## KiliKili 0.2.0

第一个 **Slint 版本**：界面从 Flutter 换成了 [Slint](https://slint.dev)，核心全部是 Rust。
非官方哔哩哔哩客户端，基于 [PiliPlus](https://github.com/bggRGjQaUbCoE/PiliPlus)；
[GPL-3.0](https://github.com/kakakakacat/KiliKili/blob/main/LICENSE)，与哔哩哔哩无关。
**支持的系统版本见 [README](https://github.com/kakakakacat/KiliKili#适配平台)。**

### 从 0.1.0 升级请注意

0.2.0 可以直接覆盖安装 0.1.0，但**旧版的数据不会带过来**：登录状态、设置、搜索历史、
屏蔽规则、离线缓存都需要重新登录或重新设置。

### 安装

除 Android 外都没有开发者签名，系统会拦一下，这是预期的。请只从本页下载。

**Android** —— 下载 `KiliKili_android_0.2.0_arm64-v8a.apk` 直接安装。**只提供 64 位**：
32 位机型（armeabi-v7a）和 x86_64 模拟器不再有安装包。提示「禁止安装未知应用」就按提示
允许来源；Play 保护提示「未知开发者」点「更多详情 → 仍然安装」。

**iOS / iPadOS** —— IPA 未签名，用 [AltStore](https://altstore.io/)、[SideStore](https://sidestore.io/)
或 [Sideloadly](https://sideloadly.io/) 以自己的 Apple ID 签名安装；装完到「设置 → 通用 →
VPN 与设备管理」信任该开发者，再打开「设置 → 隐私与安全性 → 开发者模式」。
免费账号签出来的 7 天失效，用同一工具重签即可。

**macOS** —— 打开 dmg，把 KiliKili 拖进「应用程序」。首次打开提示「无法验证开发者」时，
到「系统设置 → 隐私与安全性」点「仍要打开」；若提示「已损坏」，在终端执行：

```sh
xattr -dr com.apple.quarantine /Applications/KiliKili.app
```

**Windows** —— 安装版运行 `setup.exe`，出现蓝色「Windows 已保护你的电脑」点「更多信息 →
仍要运行」；便携版解压即用。

**Linux** —— **实验性：没有在真实 Linux 机器上测试过。** 提供 `.deb` / `.rpm` /
`.AppImage` / `.tar.gz`。

问题反馈：<https://github.com/kakakakacat/KiliKili/issues>，也可以在应用内「反馈」里直接提交。

<!-- ===== 给用户看的部分到这里结束 ===== -->

---

## 附：给维护者

### 待填

- [ ] Linux 的 glibc 下限：用候选 deb 的 `Depends: libc6 (>= …)` 填进上面的 Linux 一段和 README。
  0.1 是 2.38；0.2 的 Linux 包在 self-hosted runner（cpu001）上打，下限可能不同。
- [ ] 「已知问题」：回归跑完再填（#806）。
- [ ] README 顶部截图换成 0.2 的手机与桌面实机截图（#806）。

### 最低系统版本

与 0.1.0 不同，Slint 版的下限由 `app-slint/` 的工程配置决定：

| 平台 | 下限 | 依据 |
|---|---|---|
| Android | API 24（7.0） | `app-slint/android/app/build.gradle.kts` 的 `minSdk` |
| iOS | 16.0 | `app-slint/ios/project.yml` 的 `deploymentTarget`（与 `ios-build.sh` 同步） |
| macOS | 11.0 | `app-slint/packaging/macos/Info.plist` 的 `LSMinimumSystemVersion`、`mac.yml` 的 `MACOSX_DEPLOYMENT_TARGET` |
| Windows | 10 x64 | 只构建 x64 |
| Linux | 待填 | 见上 |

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
