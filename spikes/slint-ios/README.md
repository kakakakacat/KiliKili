# slint-ios — SPIKE-004 的实验台（issue #11）

一个跑在 iPhone 真机上的 Slint App，回答 #11：iOS 上 Slint + libmpv 能不能走、
PiP 与后台音频怎么做、AVPlayer 作为备选的代价。**结论在
[docs/m0/spikes/SPIKE-004-ios.md](../../docs/m0/spikes/SPIKE-004-ios.md)**，这里只放跑法与代码地图。

## 跑

```sh
# 一次性：跑一遍 app-slint/ios-build.sh（下载 media_kit 同款 iOS libmpv 到
# app-slint/ios/Frameworks/）、brew install xcodegen、
# tool/fetch-cjk-font.sh（iOS 自带的中文字体，#206）
DEVELOPMENT_TEAM=<你的团队 ID> SPIKE_DEVICE=<iPhone UDID> \
  spikes/slint-ios/build-run.sh <env.json> [秒数] [日志文件]
```

`env.json` 是给 `devicectl --environment-variables` 的 JSON：

| 变量 | 含义 |
|---|---|
| `SPIKE_VIDEO` / `SPIKE_AUDIO` | DASH 两路地址（playurl 的 `baseUrl`）；不给就只跑「Slint 能不能起来」 |
| `SPIKE_UA` / `SPIKE_REFERER` | 请求头，B 站 CDN 要 |
| `SPIKE_MODE` | `gl`（默认，零拷贝）/ `sw`（软件渲染基线）/ `avplayer`（对照组） |
| `SPIKE_AVP` | avplayer 模式的喂法：`hls`（默认）/ `two`（两个播放器）/ `composition` |
| `SPIKE_HWDEC` / `SPIKE_FLIP` / `SPIKE_GLFINISH` | 对照用：`videotoolbox-copy`、`1`（会倒）、`1` |
| `SPIKE_PIP` / `SPIKE_BG_VIDNO` / `SPIKE_BG_RENDER` | 后台实验：`0` 不装 PiP、`0` 不关视频轨、`1` 后台也画 |
| `SPIKE_SCRIPT` | 定时动作 `秒=动作;…`：mpv 命令（`seek 60 absolute`、`set speed 2`）或 `quality`（换到下一对流续播） |
| `SPIKE_VIDEO2` / `SPIKE_AUDIO2` | `quality` 动作要换到的那一对流 |
| `SPIKE_MPV_OPTS` | 追加 mpv 选项 `k=v,k=v`（值里不能有逗号）；gl 模式默认已带 `hwdec-image-format=bgra`，见 #210 |

**取流地址带签名与客户端 IP、约 2 小时过期**：`env.json` 放临时目录，别进仓库。
从桌面图标直接点开 App 是没有视频的（没有环境变量）。

切后台不用人：`xcrun devicectl device process launch --device <UDID> com.apple.Preferences`。

团队 ID 不写进仓库。免费 Personal Team 可以用，但**一台设备最多装 3 个**用它签的 App，
装满了会报「maximum number of installed apps using a free developer profile」。

## 插帧（#218）

gl 模式下设 `SPIKE_INTERP=mc|blend|hold` 就走插帧路径：mpv 的新帧先画进纹理环，每个 tick
插一张画进零拷贝目标，后面的 Slint / PiP 路径不变。GPU 侧来自正式 crate
`rust/crates/player-interp`（#219 之前是 `#[path]` 引 slint-mpv 的源文件）。

**#219**：设 `SPIKE_INTERP_SETTING=off|45|60|follow` 改走 `player_interp::Interpolator`，
出帧由 CADisplayLink 驱动、按档位请求帧率（`ios/bridge.m` 第 4 节），Info.plist 开了
ProMotion（`CADisableMinimumFrameDurationOnPhone`）。`SPIKE_INTERP_FOLLOW_CAP=120` 放开
「跟随」的上限，`SPIKE_INTERP_THERMAL` 盖掉系统温控读数。`SPIKE_INTERP_UPSCALE=1` 配合
`SPIKE_MPV_OPTS=glsl-shaders=~/Documents/…`：零拷贝目标与源帧槽按窗口放大，Anime4K 这类放大
着色器才生效。`SPIKE_SCRIPT` 里的 `set speed X` 同时告诉 Interpolator。结论见
[`docs/m0/spikes/2026-11-24-interp-219.md`](../../docs/m0/spikes/2026-11-24-interp-219.md)。
其余开关见 `src/lib.rs` 开头。视频可以用 `devicectl device copy to --domain-type
appDataContainer` 推进 `Documents/`，再用 `SPIKE_VIDEO=~/Documents/<文件>` 指过去。
真机结果见
[`docs/m0/spikes/2026-11-24-interp-218.md`](../../docs/m0/spikes/2026-11-24-interp-218.md) §6。

## 代码地图

| 文件 | 内容 |
|---|---|
| `src/lib.rs` | 三种模式、每秒一行 HUD/日志、前后台与 PiP 状态机 |
| `src/zerocopy.rs` | CVPixelBuffer → MTLTexture → `wgpu::Texture` → `slint::Image` |
| `src/mpv.rs` | libmpv 最小绑定（sw 与 OpenGL 两种 render API） |
| `ios/bridge.m` | 平台胶水：EAGL + IOSurface 目标、PiP、AVPlayer（含 DASH→HLS） |
| `ios/project.yml` | xcodegen 工程描述（踩过的 Info.plist 坑都在注释里） |

## 环境里踩过的坑

- **iOS 27 SDK 要求 UIScene 生命周期**：Info.plist 不声明 scene delegate，App 一连上 scene
  就被 UIKit 断言掉。Slint 1.19 自带 `SlintWindowSceneDelegate`，要在清单里写上它。
- **iOS 上 Slint 没有 OpenGL 渲染器**；winit 后端还**强制**链上 Skia（要 `-lc++`）。
  不开 `unstable-wgpu-30` 时选中 femtovg-wgpu，开了以后选中 Skia（都是 Metal）。
- **中文全是方块**（#206）：fontique 在 iOS 上看不到苹方，汉字回退列表是空的；
  UI 暂用 Hiragino，缺简体专用字。
- 嵌入 media_kit 的 framework 要 `STRIP_BITCODE_FROM_COPIED_FILES: NO`。
- 免费 Personal Team 一台设备最多 3 个 App。
