# KiliKili 0.3.0

本版基于 `main`，以下变化均相较于 [v0.2.1](https://github.com/kakakakacat/KiliKili/releases/tag/v0.2.1)。KiliKili 是基于 Rust + Slint 的非官方哔哩哔哩客户端。

## 新增功能

- **搜索、收藏和动态**：更新搜索首页、筛选与结果布局，视频结果显示时长；收藏夹详情、搜索、编辑、排序及动态子页换用新版界面。[#832](https://github.com/kakakakacat/KiliKili/pull/832) [#839](https://github.com/kakakakacat/KiliKili/pull/839) [#841](https://github.com/kakakakacat/KiliKili/pull/841) [#970](https://github.com/kakakakacat/KiliKili/pull/970)
- **首页和相关推荐**：首页轮播加入粒子转场，桌面可手动刷新；播放页推荐滑到底会继续加载关联视频。[#846](https://github.com/kakakakacat/KiliKili/pull/846) [#853](https://github.com/kakakakacat/KiliKili/pull/853) [#953](https://github.com/kakakakacat/KiliKili/pull/953)
- **番剧、影视和课堂**：加入专用详情播放页。番剧支持分集、多季、追番、播放进度同步和可缓存内容下载；课堂加入课程详情与选集播放。[#907](https://github.com/kakakakacat/KiliKili/pull/907) [#908](https://github.com/kakakakacat/KiliKili/pull/908) [#920](https://github.com/kakakakacat/KiliKili/pull/920) [#922](https://github.com/kakakakacat/KiliKili/pull/922) [#924](https://github.com/kakakakacat/KiliKili/pull/924) [#925](https://github.com/kakakakacat/KiliKili/pull/925)
- **续播与移动端手势**：普通在线视频可在登录且允许记录历史时同步观看进度；再次打开可回到上次位置并显示提示。触屏播放左侧竖滑调亮度，右侧调音量；长按临时倍速默认改为 2×，保留自定义设置。[#900](https://github.com/kakakakacat/KiliKili/pull/900) [#927](https://github.com/kakakakacat/KiliKili/pull/927) [#953](https://github.com/kakakakacat/KiliKili/pull/953) [#968](https://github.com/kakakakacat/KiliKili/pull/968) [#970](https://github.com/kakakakacat/KiliKili/pull/970)
- **直播和点播字幕**：支持显示部分直播流携带的官方实时字幕；在线与 AI 字幕开关全局记忆，字幕在全屏时避开系统安全区。[#844](https://github.com/kakakakacat/KiliKili/pull/844) [#870](https://github.com/kakakakacat/KiliKili/pull/870) [#915](https://github.com/kakakakacat/KiliKili/pull/915) [#923](https://github.com/kakakakacat/KiliKili/pull/923)
- **启动和加载**：换用眨眼猫图标及配套的启动、加载动画。[#855](https://github.com/kakakakacat/KiliKili/pull/855) [#961](https://github.com/kakakakacat/KiliKili/pull/961)
- **macOS 打包**：生成独立的 Apple Silicon `_arm64.dmg` 和 Intel `_x86_64.dmg`；实际可下载平台及文件以本版 Release 附件为准。[#977](https://github.com/kakakakacat/KiliKili/pull/977)

## Bug 修复

- 修复极短竖甩时部分嵌套列表不滚动的问题；评论、动态、搜索、收藏和多种长列表按可见范围渲染。[#937](https://github.com/kakakakacat/KiliKili/pull/937) [#938](https://github.com/kakakakacat/KiliKili/issues/938) [#954](https://github.com/kakakakacat/KiliKili/pull/954)
- 修复停播时仍会自动进入画中画、播放结束状态异常，以及详情页切换标签后部分滚动问题。[#872](https://github.com/kakakakacat/KiliKili/pull/872) [#873](https://github.com/kakakakacat/KiliKili/pull/873) [#929](https://github.com/kakakakacat/KiliKili/pull/929)
- 修复关闭超分后插帧可能长期停留在低档的问题；减少渲染负载后重新评估，仍保留过载与温控保护。[#955](https://github.com/kakakakacat/KiliKili/pull/955)
- 修复部分中文标题字形缺失、Android 字幕字体覆盖不足及 iOS 中文输入法组合输入问题。[#887](https://github.com/kakakakacat/KiliKili/pull/887) [#931](https://github.com/kakakakacat/KiliKili/pull/931) [#965](https://github.com/kakakakacat/KiliKili/pull/965)
- 修复部分评论和动态链接无法跳转，以及移动端双击判定过严、点按进度条意外暂停与双指触摸误触播放手势等问题。[#953](https://github.com/kakakakacat/KiliKili/pull/953) [#956](https://github.com/kakakakacat/KiliKili/pull/956) [#970](https://github.com/kakakakacat/KiliKili/pull/970)

## 安装和升级

- 下载本版 Release 附件，安装步骤见 [README](https://github.com/kakakakacat/KiliKili#安装)。
- Android 只提供 arm64-v8a。iOS / iPadOS 的 IPA 未签名，需要自行签名安装。macOS 按芯片选包。
- 从 0.2.x 升级请使用相同应用标识及签名的安装包；Flutter 版 0.1.0 的登录、设置和缓存不自动迁移。

[与 v0.2.1 比较](https://github.com/kakakakacat/KiliKili/compare/v0.2.1...v0.3.0) · [反馈问题](https://github.com/kakakakacat/KiliKili/issues)
