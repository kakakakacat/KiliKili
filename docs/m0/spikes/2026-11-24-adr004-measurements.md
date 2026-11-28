# ADR-004 §6 补测：编码 / 分辨率 / 操作 / 内存 / 音画同步（#210）

日期 2026-11-24。手写记录（理由同 SPIKE-004：iOS 入口是 App；macOS 部分的逐次
`--record` 产出含签名取流地址的上下文，只留在本机，这里摘数字）。

- **macOS**：Apple M4，macOS 27.3，`spikes/slint-mpv` 脚本化一轮
  （`--scripted --seek-to 30000 --danmaku-rate 30 --flip-y`）。
- **iOS**：iPhone 16 Pro Max，iOS 27.3，`spikes/slint-ios` gl 模式（零拷贝），每组 40 秒，
  取第 4 秒以后的每秒 HUD 行。
- **Android**：一台**低端**设备（Snapdragon 680 / SM6225、Adreno 610、Android 14、屏幕 640×960），
  `spikes/slint-mpv` 的 Android 探针（`hwdec=mediacodec`，零拷贝），每组 30 秒，取第 5 秒以后的
  每秒 STATUS 行。SPIKE-002 用过的 Adreno 740 旗舰机这次不在手边。
- 片源：登录态取流。普通片源一条（H.264 / HEVC / AV1 各有 1080p，H.264 / HEVC 有 4K）；
  杜比视界另用一条带 `dvh1.05.07` 的 4K 片源（同一条也有 4K AV1）。
  记录里只写清晰度与 codec 串；登录态与带签名地址没有离开本机临时目录。
- **Windows**（2026-11-28 补）：Ryzen 5 3600 / RX 7900 GRE / Windows 11，`spikes/slint-mpv` 的
  `--script adr004`（时间线照 iOS 那一轮，§2.1），每组 42 秒，七组片源。片源换了两条（这台机器
  拿不到 macOS 那轮的稿件 id，记录里也没留）：普通片源 H.264 / HEVC / AV1 在 1080p 与 4K 都有，
  杜比视界那条同样是 `dvh1.05.07`。**B 站这两条的 AV1 是 10-bit**（`av01.0.00M.10`），macOS / iOS
  那轮是 8-bit。详见 §2.6。

## 0. 结论

1. **iOS 上 mpv 的零拷贝硬解有一个颜色 bug，已找到绕法。** VideoToolbox 默认输出
   nv12，mpv 0.39 的 iOS GLES interop（CVOpenGLESTextureCache）采样色度平面时
   **V 读成了 U**：肤色发绿、蓝色背景发紫。这个现象由仓库所有者在真机上肉眼发现；
   我们对照 AVPlayer 与软解，确认问题只出在零拷贝 interop（§3）。
   **修法：`hwdec-image-format=bgra`**，让 VT 直接出 BGRA，单平面、仍零拷贝，颜色与
   AVPlayer 一致，出帧耗时和内存反而更低。SPIKE-004 当时的截图也是偏色的，当时没人看出来。
2. **HEVC、杜比视界（P5）在两端都是硬解。** AV1 在 macOS（M4）是硬解；**在 iOS 上是软解**：
   media_kit 带的 ffmpeg 没走 VT 的 AV1，A18 Pro 的硬件没用上。软解 4K AV1 仍然跑满
   24 fps，CPU 约一个核。
3. **seek / 倍速 / 切清晰度在 iOS 上都通**：seek 0.3–0.8 s 恢复出帧，切清晰度约 1 s 并从原位置
   续播，2 倍速实测位置走速 ≈ 2×。音画差（mpv `avsync`）稳态 ≤ 12 ms。
4. **内存**：iOS 峰值 RSS 310–490 MiB（4K 含 3 张零拷贝目标），macOS 450–670 MiB。
5. **Android 低端机的 4K 会静默落到软解。** 解码器能力表写着最大 4096×2176，实际 `configure`
   4K 就失败（`IllegalArgumentException`），mpv 退到软解：UI 10–19 fps、CPU 260–520%，完全不可看。
   1080p 的 H.264 / HEVC 是 `mediacodec` 硬解，UI 58–59 fps；AV1 没有硬件解码器，1080p 软解仍能
   58 fps（CPU 约 190%）。seek / 倍速 / 切清晰度在 Android 上同样都通。
6. **macOS 帧耗时 p95 那条线跟显示环境有关，跟编码无关**：同一条 1080p H.264，上午
   19.87 ms，下午 28.48 ms；下午六组（含 H.264 基线）全在 28 ms 上下，p50 13.5 ms。
   20 ms 这道线实际量的是窗口在哪块屏、按什么刷新率合成（§1.2）。
7. **Windows 七组全过**：1080p / 4K 的 H.264 / HEVC / AV1（10-bit）与 4K 杜比视界都是
   `d3d11va-copy` 硬解，UI 59.5–60.5 fps、帧耗时 p95 17.2–18.2 ms，VO 与解码器零丢帧；seek 0.16–0.93 s
   完成，2 倍速走速 1.91–2.00×，切清晰度约 1.2–1.6 s 从原位置续播，音画差稳态 ≤ 0.1 ms。
   ADR-004 决策五担心的「`-copy` 在 4K/HDR 下未知」在这块卡上不成问题（CPU 0.6–0.7 个核）。
8. **Windows 上杜比视界颜色是错的，而且是静默的**：画面偏绿、高光发紫，所有自动项照样 PASS。
   mpv 认出了 P5、也解出来了，但 libmpv 的 render API 走 `gpu` 渲染器，杜比视界的重塑只有
   `gpu-next` 才做（§2.6.2）。跟进 #331：没有重塑能力的平台在选流时就不选 DV。
9. **Windows 上播放窗口不在前台时 UI 只剩约 25 fps**，低于 30 fps 的片源；窗口拿到焦点就回到
   60 fps。其中一半是定时器精度（spike 已加 `timeBeginPeriod(1)`），另一半还没查清（§2.6.3，#332）。

## 1. macOS（M4）

| 片源 | codec | 硬解 | 平均 fps | 帧耗时 p50 / p95 | CPU | 峰值 RSS | seek / 暂停 / 分轨 |
|---|---|---|---|---|---|---|---|
| 1080p H.264（上午） | avc1.640032 | videotoolbox | 57.5 | 16.72 / 19.87 | 22% | 562 MiB | PASS |
| 1080p H.264（下午重跑） | avc1.640032 | videotoolbox | 58.6 | 13.46 / 28.48 | 33% | 560 MiB | PASS |
| 1080p HEVC | hvc1.1.6.L150.90 | videotoolbox | 58.6 | 13.54 / 27.88 | 34% | 561 MiB | PASS |
| 1080p AV1 | av01.0.08M.08 | videotoolbox | 58.6 | 13.45 / 28.48 | 36% | 449 MiB | PASS |
| 4K H.264 | avc1.640033 | videotoolbox | 56.4 | 13.92 / 28.49 | 38% | 663 MiB | PASS |
| 4K HEVC | hvc1.1.6.L153.90 | videotoolbox | 55.9 | 13.80 / 28.92 | 35% | 671 MiB | PASS |
| 4K 杜比视界 | dvh1.05.07 | videotoolbox | 55.3 | 14.02 / 28.33 | 31% | 520 MiB | PASS |

（帧耗时是 UI 帧间隔；CPU / RSS 是实验台结束时的读数。）

### 1.1 自动项

六组都是：`hwdec-current = videotoolbox`、收到 SeekCompleted 且落点误差 0 ms、暂停后位置
不动、音频走第二个 demuxer。唯一不过的是 p95 ≤ 20 ms。

### 1.2 p95 为什么不算编码的锅

p50 从 16.7 ms 变成 13.5 ms，说明下午窗口的合成节奏变了（这台机器同时接着内建 ProMotion
屏和一块 60 Hz 外接屏）。p95 ≈ 两个 p50，是「偶尔错过一次合成」的形状。H.264 基线在同一时段
同样 28 ms，所以不同编码之间的对比仍然成立；但 SPIKE-001 那条「p95 19.98 ms 贴线」也该按
同样的方式看待：**它量的是显示环境，不是 mpv**。ADR-004 决策五据此改写。

### 1.3 跑测本身踩到的两件事

- 带签名的地址约 2 小时过期。过期后 mpv 什么都放不出来，但 UI 照样 60 fps，记录会显示
  「帧率 PASS、位置 0 ms、hwdec 取不到」，看起来像能用。第一轮因此作废重跑。
- 屏幕锁定时窗口不重绘，帧率掉到 0.2 fps。

## 2. iOS（iPhone 16 Pro Max，零拷贝 + `hwdec-image-format=bgra`）

| 片源 | codec | 解码 | 视频 fps | 出帧 p95 最大 | CPU 均值 | 峰值 RSS | \|avsync\| 最大 |
|---|---|---|---|---|---|---|---|
| 1080p H.264 | avc1.640032 | videotoolbox → bgra | 25.0 | 2.10 ms | 65% | 426 MiB | 0.000 s |
| 1080p HEVC＋操作 | hvc1.1.6.L150.90 → 720p | videotoolbox → bgra | — | 12.03 ms | 87% | 428 MiB | 0.002 s |
| 1080p AV1 | av01.0.08M.08 | **软解** yuv420p | 25.0 | 3.34 ms | 86% | 493 MiB | 0.000 s |
| 4K H.264 | avc1.640033 | videotoolbox → bgra | 25.0 | 1.31 ms | 51% | 445 MiB | 0.000 s |
| 4K HEVC | hvc1.1.6.L153.90 | videotoolbox → bgra | 25.0（稳态） | 12.19 ms | 62% | 477 MiB | 0.012 s |
| 4K AV1 | av01.0.12M.08 | **软解** yuv420p | 24.0 | 8.09 ms | 102% | 482 MiB | 0.000 s |
| 4K 杜比视界 | dvh1.05.07 | videotoolbox → bgra | 24.0 | 1.62 ms | 42% | 311 MiB | 0.000 s |

- UI 全程 55–60 fps（封顶 60，见 SPIKE-004 §7）。CPU 是整个进程，含 12 行合成弹幕与 HUD。
- 「出帧」= mpv 渲染进 IOSurface + glFlush 占 UI 线程的时间。两个 12 ms 的峰都出现在起播或换流
  那一秒，稳态都在 2 ms 以内。
- 4K HEVC 前 3 秒有两次缓冲停顿（网络），之后稳定 25 fps。
- 杜比视界 P5 不需要任何设置：VT 本来就输出 BGRA，所以它是这一轮里唯一「颜色一直是对的」的片源。

### 2.1 操作时间线（1080p HEVC，`SPIKE_SCRIPT`）

| t（秒） | 动作 | 结果 |
|---|---|---|
| 10.0 | `seek 60 absolute`（当时 pos 9.0） | 10.31 s 收到 PLAYBACK_RESTART，pos 60.04 |
| 16.0 | `set speed 2` | 8 秒内 pos 65.5 → 81.2（≈ 2×），音画差不变 |
| 24.0 | `set speed 1` | — |
| 28.0 | `quality`：换到 720p HEVC（视频＋音频两路都换，从当前位置续播） | 29.00 s 恢复出帧，pos 85.56（原位置 85.52）；零拷贝目标按新尺寸重建 |
| 36.0 | `seek 10 absolute` | 36.84 s 恢复，pos 10.04 |

切清晰度在这里的做法是 `start=<当前位置>` 加 `loadfile … replace`，是整条重载，不是无缝切换。
无缝切换要 mpv 的 `edl` 或 DASH 自适应，不在这一轮的范围里。

## 2.5 Android（SM6225 / Adreno 610，`hwdec=mediacodec`）

| 片源 | 解码 | UI fps | mpv 渲染 均值 / 最大 | CPU 均值 | 峰值 RSS | \|avsync\| 最大 | 丢帧 |
|---|---|---|---|---|---|---|---|
| 1080p H.264 | mediacodec | 58.8 | 3.9 / 39 ms | 119% | 439 MiB | 0.000 s | 1 |
| 1080p HEVC＋操作 | mediacodec（720p 后同） | 58.0 | 3.9 / 103 ms | 102% | 310 MiB | 0.003 s | 15（倍速时） |
| 1080p AV1 | **软解**（没有硬件解码器） | 58.0 | 5.5 / 27 ms | 188% | 432 MiB | 0.000 s | 3 |
| 4K H.264 | **软解**（configure 失败） | 19.1 | 14.0 / 82 ms | 262% | 611 MiB | 0.012 s | 23 → 208 |
| 4K HEVC | **软解**（同上） | 16.2 | 20.0 / 110 ms | 393% | 733 MiB | 0.000 s | 52 → 281 |
| 4K 杜比视界 | **软解**（同上） | 10.8 | 70.1 / 210 ms | 521% | 861 MiB | 5.978 s | 56 → 426 |

- CPU 是整个进程，100% = 一个核（这台 8 核）。「mpv 渲染」是 `BeforeRendering` 里 mpv 往
  Slint 的 FBO 画一帧的耗时；最大值都出在起播或换流那一秒。
- 4K 失败的原文：`h264_mediacodec: Failed to configure codec c2.qti.avc.decoder ... MediaCodec failed
  to start` → `Using software decoding`。`/vendor/etc/media_codecs*.xml` 里 `c2.qti.avc.decoder` 与
  `c2.qti.hevc.decoder` 的 size 上限都写着 4096×2176，**只看尺寸会判断成支持**。
- 杜比视界在这台机器上没有专门的解码器，按 HEVC 软解；画面颜色没有判定（不可看，没意义）。

操作时间线（1080p HEVC，驱动脚本经 `cmd.txt` 下发）：

| 动作 | 结果 |
|---|---|
| `prop time-pos 60`（pos 7.7） | 下一秒 pos 60.84、音频在走（< 1 s） |
| `prop speed 2` | 每秒走 2.0 s，音画差 0 |
| `prop speed 1` | 换回时一次性丢 15 帧，之后不再丢 |
| `switch`：换到 720p HEVC，从 86.64 s 续播 | 1 s 内恢复，pos 86.96，仍是 mediacodec |
| `prop time-pos 10` | < 1 s 恢复 |

## 2.6 Windows（Ryzen 5 3600 / RX 7900 GRE，`d3d11va-copy`）

2026-11-28。`spikes/slint-mpv --scripted --script adr004 --seek-to 60000 --danmaku-rate 30 --flip-y`，
窗口**激活**、不限核、正常优先级、`timeBeginPeriod(1)`（为什么这三条都要，见 §2.6.3 与 §2.6.4）。
libmpv 用的是 media_kit 给 app 的那一份（mpv v0.41.0 开发版，client API 2.5）。

| 片源 | codec | UI fps | 帧耗时 p50 / p95 | CPU 均值 | 峰值 RSS | seek 60 s / 10 s | 2× 走速 | 切清晰度 | \|avsync\| 稳态 / 全程 |
|---|---|---|---|---|---|---|---|---|---|
| 1080p H.264 | avc1.640032 | 59.5 | 16.25 / 17.24 ms | 51% | 450 MiB | 156 / 733 ms | 1.99× | → 720p，≤ 1.6 s | 0.0 / 16.3 ms |
| 1080p HEVC | hev1.1.6.L150.90 | 60.5 | 16.24 / 17.69 ms | 55% | 416 MiB | 178 / 928 ms | 1.99× | → 720p，≤ 1.3 s | 0.0 / 173.5 ms |
| 1080p AV1 | av01.0.00M.10 | 60.5 | 16.25 / 17.21 ms | 47% | 376 MiB | 227 / 813 ms | 1.99× | → 720p，≤ 1.2 s | 0.0 / 20.1 ms |
| 4K H.264 | avc1.640033 | 60.0 | 16.25 / 18.20 ms | 71% | 637 MiB | 493 / 831 ms | 2.00× | → 1080p，≤ 1.2 s | 0.1 / 16.5 ms |
| 4K HEVC | hev1.1.6.L153.90 | 60.5 | 16.28 / 17.66 ms | 62% | 681 MiB | 525 / 686 ms | 2.00× | → 1080p，≤ 1.2 s | 0.1 / 6.8 ms |
| 4K AV1 | av01.0.00M.10 | 60.5 | 16.29 / 17.50 ms | 70% | 525 MiB | 868 / 817 ms | 1.91× | → 1080p，≤ 1.2 s | 0.0 / 22.4 ms |
| 4K 杜比视界 | dvh1.05.07（3996×2160，24 fps） | 60.3 | 16.21 / 17.84 ms | 70% | 714 MiB | 624 / 443 ms | 1.97× | → 1080p HEVC，≤ 1.3 s | 0.1 / 6.7 ms |

- 七组 `hwdec-current` 全程都是 `d3d11va-copy`，切清晰度之后也是；VO 与解码器丢帧都是 0。
- CPU 是整个进程，100% = 一个逻辑核（这台 12 个）。「seek」是从发出到收到 SeekCompleted 的时间，
  落点误差全是 0 ms。「切清晰度」是每秒采样，只能给上界。
- 稳态 = 起播、跳转、变速、切换之后 3 秒以外。全程最大值都出在那几个过渡点上（1080p HEVC 的
  173.5 ms 在切清晰度那一秒）。
- 切清晰度的做法与 iOS、Android 相同：`start=<当前位置>` 再整条 `loadfile replace`。
- 片源是 29.97 fps（杜比视界那条 24 fps），UI 在 60 fps 上出帧，每帧都让 mpv 画一次（README「已知偏差」）。

### 2.6.1 自动项之外看了什么

每组 4 张截图（起播、seek 后、切清晰度后、收尾）。H.264 / HEVC / AV1 的画面正常；杜比视界见下一节。

### 2.6.2 杜比视界：颜色错，而且是静默的

同一条片源、同一时刻（60 s 处）分别放 qn 126 的杜比视界和 qn 120 的普通 4K HEVC：

| 流 | 光晕 | 气泡 |
|---|---|---|
| 4K HEVC（`hev1.1.6.L153.90`） | 红 | 蓝/青 |
| 4K 杜比视界（`dvh1.05.07`） | **紫** | **绿** |

mpv 日志里是 `Found Dolby Vision config record: profile 5 level 7` 和 `VO: [libmpv] 3996x2160 p010`：
认出来了，也解出来了，只是显示时没做重塑。P5 的信号是 IPTPQc2，当成 YCbCr 显示就是这种绿＋紫。
杜比视界的重塑只在 `gpu-next`（libplacebo）那条路上做，而 libmpv 的 render API 走的是 `gpu`——
这份 libmpv 明明带着 libplacebo 也没用。macOS / iOS 不受影响，因为 VideoToolbox 自己做重塑。

**形状与 iOS 的偏绿一样：HUD 一切正常、自动项全过，只有人眼看得出来。** 处理跟踪在 #331：
没有重塑能力的平台在选流时就不选 DV，回落到同档 HEVC（选流算法，按 AGENTS.md §2 落在 Rust）。
现有 Flutter app 在 Windows 上也走 libmpv 的 render API，**很可能现在就有同样的偏色**，没有在
app 里实测。

### 2.6.3 窗口不在前台时，UI 只剩约 25 fps

这一轮先是按「窗口放在副屏、不激活、不抢焦点」跑的（`--window-pos`），七组 UI 全在 23–27 fps，
连 1080p H.264 也是——比片源的 30 fps 还低，mpv 只能丢帧。不带视频、只跑弹幕层也一样，
所以与解码无关：

| 条件（不带视频，同一台机器、同一份二进制） | 平均 fps | 帧耗时 p50 |
|---|---|---|
| 非激活，系统默认定时器精度 | 21.1 | 47.05 ms（= 3 × 15.625） |
| 非激活，外部关掉功耗节流（`ProcessPowerThrottling`） | 21.2 | 47.05 ms |
| 非激活，`timeBeginPeriod(1)` | 27.2 | 37.12 ms |
| 非激活，`timeBeginPeriod(1)` + 关掉功耗节流 | 27.4 | 36.78 ms |
| **激活**，`timeBeginPeriod(1)` | **59.5** | **16.25 ms** |

- 一半是**定时器精度**：spike 靠 16 ms 的 `slint::Timer` 驱动重绘，Windows 默认粒度 15.625 ms，
  而且从 Windows 10 2004 起精度按进程算，别的程序申请了也不再惠及本进程。p50 正好 3 × 15.625 ms
  就是这个形状。spike 现在启动时申请 1 ms（`--coarse-timer` 可以复现旧行为）。
- 另一半**没查清**：不是功耗节流，不是刷新率（两块屏都是 144 Hz），也不是 CPU（约 0.2 个核）。
  跟进 #332。

在副屏开着视频、在主屏干别的，是 Windows 上的常见用法，所以这不只是测量方法的问题。
2026-11-21 的 dryrun 是激活窗口跑的（58.6 fps），所以当时没暴露。

### 2.6.4 跟游戏同机跑的那一轮（作废，但留个记录）

第一轮是在主屏全屏跑着游戏的时候、把 spike 绑在 4 个逻辑核上以低于正常优先级跑的：UI 4–25 fps，
2 倍速的 H.264 两组走不到 2×，音画差 0.16–2.2 s，4K H.264 的第二次 seek 没收到完成事件。换到空闲
机器（窗口仍非激活）后这些全部消失，只剩 §2.6.3 那个上限。数字不进上表；只说明一件事：
**资源被抢时 seek 完成事件可能迟到 10 s 以上**，Phase 2 的超时不能按空闲机器的数字定。

跑测本身踩到一件事：**只调 `SetProcessAffinityMask` 管不住这个进程**——启动前设成 0xF00、回读也是
0xF00，跑起来以后又变回 0xFFF（进程里有组件自己改了亲和性；同样的做法对 `ping` 有效）。要限核得把
进程放进 Job 对象，用 job 的亲和性当上限。

## 3. 偏绿：定位过程

同一帧（pos 11.1 s）在真机上截图对照：

| 路径 | VO 格式 | 颜色 |
|---|---|---|
| AVPlayer（对照） | — | 正常 |
| mpv `hwdec=videotoolbox`（默认） | `videotoolbox[nv12]` | **肤色绿、背景紫** |
| mpv `fbo-format=rgba8` | `videotoolbox[nv12]` | 同上，与中间 FBO 无关 |
| mpv `hwdec=videotoolbox-copy` | `nv12`（拷回内存再上传） | 正常 |
| mpv `hwdec=no` | `yuv420p` | 正常 |
| mpv `hwdec-image-format=bgra` | `videotoolbox[bgra]` | **正常** |

- 「绿＋紫」的方向说明 Cr 取到了 Cb 的值：暖色肤色（Cb 低）变成 Cr 也低，也就是绿；冷色背景
  （Cb 高）变成 Cr 也高，也就是紫。
- mpv 自己判断的 GL 环境是对的（`GL_VERSION='OpenGL ES 3.0 Metal - 105'`、Detected GLES 3.0），
  软解和 copy 两条路都用 mpv 自建的纹理，颜色正常；只有 CVOpenGLESTextureCache 给第二个平面
  建的纹理不对。根因在 mpv 的 `hwdec_ios` 与 iOS 的 GLES-on-Metal 之间，没有往下挖。
- 1080p H.264 下几种做法的代价：

  | 做法 | 出帧 p95 | CPU | 峰值 RSS |
  |---|---|---|---|
  | nv12 零拷贝（颜色错） | 1.3–1.5 ms | 53–61% | 255 MiB |
  | **bgra 零拷贝** | 1.1–1.3 ms | 64–73% | 208 MiB |
  | videotoolbox-copy | 2.4–3.0 ms | 61–89% | 294 MiB |
  | 软解 | 2.0–2.8 ms | 69–72% | 345 MiB |

  （每种只跑 18 秒，CPU 波动大，只能看量级。）

## 4. 对 ADR-004 的影响

- 方向不变：没有哪个平台出现需要启用退路的硬伤。Android 4K 的问题看起来与播放器选型无关：
  Media3 用的也是系统的 `c2.qti.*` 解码器（这台机器上 Media3 跑 4K **没有实测**）；该做的是选清晰度。
- 决策三加一条 Android 必做项：按解码器的**尺寸＋帧率**能力
  （`VideoCapabilities.areSizeAndRateSupported`）给清晰度上限；mediacodec 起不来时降一档重开，
  不接受静默软解。
- 决策三加一条 iOS 必做项：`hwdec-image-format=bgra`。不做的后果是**静默**偏色，HUD 一切正常。
- 决策五改写 macOS p95 那条，并加一条风险：iOS 上 AV1 是软解。
- Windows（2026-11-28）：方向同样不变，`d3d11va-copy` 在 4K / 10-bit AV1 / 杜比视界下都跟得上。
  决策三加两条：**不支持 DV 重塑的渲染路径不选杜比视界流**（#331，选流算法，落在 Rust）；
  **Windows 上靠定时器驱动出帧要先 `timeBeginPeriod(1)`**，非激活窗口的另一半降帧待 #332 查清后补。
  决策五里「`-copy` 在 4K/HDR 下未知」那条据此改写。
- 还没测的：Android 旗舰机（Adreno 740）上的 4K / AV1；iOS 的电量与发热；AVPlayer 在 HEVC / AV1 / DV 上的表现
  （决策四的退路是否覆盖这些编码）；Windows 上非 AMD 显卡（NVIDIA / 集显）。这几项不再挂在 #210 上。
