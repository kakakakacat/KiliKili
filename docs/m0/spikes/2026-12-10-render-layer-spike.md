# Spike 记录：视频在独立渲染线程上画进窗口下方的图层（#784 / ADR-017 决策六）

日期：2026-12-10　设备：DN_ENG41（Android 14 / API 34，bengal，Adreno 610，640×960，60 Hz）——低端机
代码：`spikes/slint-mpv` 的 `--features layer`（`src/layer_android.rs`、`java/.../LayerActivity.java`、`layer-android.sh`）
评估报告：[2026-12-10-render-layer-eval.md](2026-12-10-render-layer-eval.md)　方案：[ADR-017](../../architecture/adr/ADR-017-player-render-thread-and-layer.md)

## 结论

1. **成立。** mpv（mediacodec）→ Anime4K → `player_interp` 60 fps 整条流水线搬到独立渲染线程，画进
   窗口**下方**的 SurfaceView，Slint 窗口半透明挖洞、控件条叠在视频之上。UI 线程每 500 ms 空转
   200–450 ms 时，视频照常出帧；同样的负载下 UI 线程自己一次停 200–450 ms（现有路径下视频就跟着停这么久）。
2. **不是完全免疫。** UI 繁忙时视频偶尔丢一个 vsync（SurfaceFlinger 实测，插帧 60 档 > 20 ms 的帧
   从空闲的 4.8% 升到 11–13.5%，最长 33–50 ms），从不丢更多。按 ADR-017 定的通过线
   （p95 ≤ 目标 × 1.5 = 25 ms），直通档过线、插帧 60 档在 UI 繁忙时不过线（p95 33.4 ms）。
   **所有者 2026-12-10 把通过线改成「相对空闲不劣化超过一个 vsync」，按新线三轮全过**，ADR-017 已 Accepted。
   原因未查（UI 线程空转占满一个大核、或 Slint 每次缓过来后集中画一帧抢 GPU，都可能）；
   开着 Anime4K 时这台机器空闲时就已是 p95 33 ms，瓶颈在 GPU 而不在 UI。
3. **走法与 ADR-017 草稿不同**：NDK 的 `ASurfaceControl_createFromWindow` 在主窗口上返回空，
   `getRootSurfaceControl().buildReparentTransaction()` 只能挂到窗口**上方**；能走通的是
   **SurfaceView**——API 24 就可用，不再需要「API 29 以下回退」。详见下文「图层的三种挂法」。
4. **生命周期全过**：退后台回前台、转屏、画中画进出都对；而且**回前台不用重开视频**（渲染上下文在
   自己的 EGL 上下文上，不随窗口表面销毁），比现在的「记进度 → 重开 → seek」配方（SPIKE-002 坑 5）好。

## 怎么测

- 负载：UI 线程上一个 16 ms 计时器，繁忙相位里每 `周期` 毫秒空转 `忙` 毫秒（`busy=忙/周期`）。
- 相位：预热 6 s（不计）→ 空闲 15 s → 繁忙 15 s。
- 指标：
  - **SF**：`dumpsys SurfaceFlinger --latency <SurfaceView 图层>` 的实际上屏时刻（第 2 列）相邻间隔，
    两个相位末尾各抓一次（只留最近 128 帧 ≈ 2 s）。这是最终画面的口径。
  - 渲染线程 `eglSwapBuffers` 返回间隔：整个相位，反映渲染线程自己出帧稳不稳。
  - UI 计时器间隔：现有路径的**代理**——现在视频帧只在 Slint 帧里出，UI 线程停多久视频就停多久。
    没有另写一份「回调内」对照程序，理由就是这层等价关系。
- 片源：`bbb30.mp4`（1080p 30 fps）；Anime4K 那一轮用 `bbb30-270p.mp4`（480×270，放大才生效），
  着色器为产品「标准」档（`Restore_CNN_S` + `Upscale_CNN_x2_S`）。播放区 640×360。

## 数据

### 插帧 60 档（目标 16.67 ms，通过线 25 ms）

| 轮次 | 相位 | SF 上屏间隔 | > 20 ms | 渲染线程 swap 间隔 | UI 计时器间隔（代理） |
|---|---|---|---|---|---|
| A 繁忙 200/500 | 空闲 | p50 16.71 · p95 17.61 · max 62.18 | 4.8% | p50 15.68 · p95 25.29 | p95 34.97 · max 52.76 |
|  | 繁忙 | p50 16.71 · **p95 33.42** · max 33.59 | 13.5% | p50 15.42 · p95 27.11 | **p95 201.72 · max 202.99** |
| C 繁忙 450/500 | 空闲 | p50 16.71 · p95 16.85 · max 50.04 | 4.8% | p50 15.35 · p95 26.43 | p95 35.23 · max 54.66 |
|  | 繁忙 | p50 16.71 · **p95 33.43** · max 50.11 | 11.2% | p50 15.13 · p95 28.19 | **p95 452.08 · max 452.91** |
| B Anime4K 标准 + 插帧，200/500 | 空闲 | p50 16.71 · p95 33.45 · max 50.20 | 20.0% | p50 17.51 · p95 25.21 | p95 38.86 |
|  | 繁忙 | p50 16.71 · p95 33.43 · max 83.63 | 17.5% | p50 17.66 · p95 25.16 | **p95 201.80 · max 214.03** |

B 轮插帧状态：`Interp(Cadence 60)`，输出 58.8 fps（片源 30）。对照 #218 记录里同机 Anime4K「增强」档
走 Slint 回调时只有 3–4 fps——档位不同（增强 vs 标准），不能直接比，只说明标准档在这台机上跑得动。

### 直通（片源 30 fps，目标 33.3 ms，通过线 50 ms）

| 相位 | 渲染线程 swap 间隔 | UI 计时器间隔（代理） |
|---|---|---|
| 空闲 | p50 33.47 · p95 40.65 · max 59.96 | p95 35.86 |
| 繁忙 200/500 | p50 33.42 · p95 39.96 · max 55.78 | **p95 201.77 · max 206.48** |

### 生命周期（插帧 60 档，`exit=0` 长跑）

| 项 | 结果 |
|---|---|
| 退后台 → 回前台 | PASS。SurfaceView 表面销毁（第 2 代），渲染线程在 `surfaceDestroyed` 返回前放手（握手见下），回来建第 3 代，接着出帧；**mpv 没有重开** |
| 转屏（横） | PASS。播放区 960×540，SurfaceView 跟着改尺寸，EGL 表面自动跟上，控件条仍在视频之上 |
| 转回竖屏 | PASS |
| 画中画 | PASS。小窗里有画面；插帧调速器在小窗里降了一档（`steps_down=1`） |
| 小窗回全屏 | PASS |

## 图层的三种挂法（两条走不通）

| 做法 | 结果 | 原因 |
|---|---|---|
| NDK `ASurfaceControl_createFromWindow(主窗口)` | **返回空** | 主窗口的 Surface 由 `BLASTBufferQueue.createSurface()` 建，刻意不带 SurfaceControl 句柄，AOSP 里这个函数见到它直接返回空 |
| `Window.getRootSurfaceControl().buildReparentTransaction()`（API 33） | 挂上了，但在 Slint **上面** | 子层被挂在「Bounds for …」容器下，那个容器是窗口缓冲层 z=0 的子层；`setLayer(-1)` 只在容器内排序。这个 API 是给覆盖层用的 |
| **SurfaceView 加到 DecorView** | **成立** | 框架把它的表面放在窗口缓冲层的相对下方；API 1 起就有 |

细节（实现时照做）：

- **窗口半透明**：`MainActivity.onCreate` 里 `window.setFormat(PixelFormat.TRANSLUCENT)`（NativeActivity 默认 RGB_565）。Slint 的 Skia 选到了带 alpha 的 EGL 配置，`background: transparent` 的区域确实透出下层。
- **加到 DecorView，不用 `addContentView`**：后者的原点是内容区，实测下移 160 px，与 Slint 报的窗口物理像素坐标对不上。
- **销毁握手**：`surfaceDestroyed` 返回后就不许再往表面画。spike 里 Java 等渲染线程把 `releasedGen` 写成新代号（最多 500 ms）再返回，渲染线程看到代号变了就先换回 pbuffer、销毁 EGL 表面、放掉 ANativeWindow。
- **渲染线程自己的 EGL 上下文 + pbuffer**：视频表面没到手前也能建 mpv render context（`loadfile` 之前必须建好，ADR-004 决策三）；表面来去只换 draw surface，上下文不动——这就是回前台不用重开的原因。
- **节奏**：渲染线程自己 `ALooper_prepare` + `AChoreographer_postFrameCallback64`，`eglSwapInterval(0)`。
- mediacodec 零拷贝在独立上下文上照常（`hwdec-current=mediacodec`）。

## 没测 / 留给实现

- 播放器跟着详情页滚动、封面放大转场时的「图层 ↔ 共享缓冲」切换（ADR-017 决策三）：spike 只有固定位置。
- 弹幕：留给 #789（GL 弹幕渲染器），spike 没画。
- 「UI 繁忙时偶尔丢一个 vsync」的成因与缓解（渲染线程优先级、ADPF hint session、把空转换成真实页面负载再测）。
- 中高端机（DN-ENG81 等）与 iOS。
- 测完把设备的自动旋转关成了 0（`accelerometer_rotation`），原值未记录。
