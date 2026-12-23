# ADR-017: 播放画面与弹幕移出 UI 线程——独立渲染线程 + 系统图层

Status: **Accepted（2026-12-10 仓库所有者批准；依据是决策六的 spike 结果）**
Date: 2026-12-10
Related: issue #784、#782 / #783 / #785（评论区卡顿）、#219（插帧）、#633 / #637（超分）、
#380（弹幕）、ADR-004（播放后端与合成路径）、ADR-016（玻璃的渲染路径）
评估报告：[2026-12-10-render-layer-eval.md](../../m0/spikes/2026-12-10-render-layer-eval.md)
spike 记录：[2026-12-10-render-layer-spike.md](../../m0/spikes/2026-12-10-render-layer-spike.md)

## 背景

本节记录 2026-12-10 的决策起点；后续实现见文末 Android / Apple 两节。

#782 发现：评论区滑动把 UI 线程占满时，视频与弹幕一起掉帧。原因是整条出帧
流水线都挂在 Slint 的 UI 线程上：

| 环节 | 现在在哪 | 代码 |
|---|---|---|
| mpv 解码 | mpv 自己的线程 | `player/mpv.rs` |
| mpv 出帧（含 Anime4K 着色器链） | Slint 渲染回调 `BeforeRendering`，UI 线程 | `player/mod.rs` `before_rendering`、`player/gl.rs` |
| 插帧合成（`player_interp`） | 同上；开着时 `AfterRendering` 里每个 vsync `request_redraw`，**整窗重画** | `player/interp.rs`、`mod.rs` `interp_frame` |
| 弹幕位置 | UI 线程上 16 ms 的 `slint::Timer` 推 `Danmaku.clock` | `src/danmaku.rs` |
| 弹幕绘制 | Slint `Text` 元素，排版与绘制在 UI 线程 | `ui/danmaku.slint` |
| iOS | mpv 用**自己的** EAGLContext 画进 IOSurface，但调用仍在主线程的渲染回调里 | `player/gl_ios.rs` |

Slint 一个窗口只有一个 UI 线程，元素树不能分给别的线程画。只要 UI 线程忙一下
（翻页、复杂页面、以后的新功能），视频与弹幕就跟着停。#783 / #785 去掉的是
评论区这一个来源，不是这一类问题。

范围约束（仓库所有者确认，见 #784 评论）：**超分（Anime4K）与插帧是核心功能，
任何方案都必须保留。**

## 选项

| | 做法 | UI 卡住时视频 | 超分 / 插帧 | 代价 |
|---|---|---|---|---|
| **B 只给 UI 减负** | 继续画在 UI 线程，逐个消掉 UI 线程上的大头开销（#783 / #785 这类） | **仍会停** | 保留 | 每个新页面、新功能都可能再踩；无法给出保证 |
| **A1 共享纹理** | 流水线搬到独立渲染线程，画进 AHardwareBuffer / IOSurface，Slint 只贴图 | **仍会停**（贴图还是 UI 线程画；插帧开着时 Slint 仍要每 vsync 重画） | 保留 | 只把 GPU 命令提交挪出 UI 线程，隔离不彻底 |
| **A2 独立图层（本 ADR 选这个）** | 流水线在独立渲染线程上直接画进系统图层，由系统合成器叠到 Slint 窗口下面；Slint 播放区透明挖洞 | **照常出帧** | 保留 | 平台胶水多；图层位置与 Slint 布局不能原子同步；控件玻璃的背板模糊拿不到视频（决策五） |
| A3 解码器直出 | mediacodec 输出到 Surface / `AVSampleBufferDisplayLayer` 直接显示 | 照常 | **丢失**（mpv 着色器与插帧都不经过） | 违反范围约束，只能当「两者都关」时的省电档（不在本 ADR 范围内） |

A1 与 A2 的渲染线程是同一套代码；A1 的价值是作为 A2 不能用时的**输出方式之一**
（决策三），不单独作为目标。

## 决策一：出帧流水线抽成与线程无关的模块，顺序不变

把 `before_rendering` / `interp_frame` 里「给我一个 GL 上下文和一个目标 FBO，
我画出这一帧」的部分抽成一个不依赖 Slint 类型的模块（`app-slint/src/player/pipeline.rs`，
已落地：输出端是 `pipeline::Output` trait，「回调内」由 `gl.rs` 的 `VideoSurface` 实现，Apple 输出端见文末）：

```
每张源帧：mpv_render_context_render（Anime4K 在 mpv 着色器链里，跑一次）
  → 每个 vsync：player_interp 合成（关着时直通）
  → 每个 vsync：画弹幕（不参与插帧，用这一 vsync 的 mpv 时钟定位）
  → 交给输出端（决策三）
```

- 抽取本身是纯重构，行为不变：桌面继续在 Slint 渲染回调
  里调用它（输出方式「回调内」）。
- 渲染线程上 mpv 的约束照 ADR-004 决策三：`BLOCK_FOR_TARGET_TIME = 0`、渲染线程不发
  同步 `mpv_command`、render context 在 `loadfile` 之前建好。渲染线程独占时，这几条
  比现在更容易守住。
- 渲染线程与 UI 线程之间只传**值**：播放区矩形、可见性、模式、弹幕条目快照、设置；
  反方向传插帧状态、`audio-delay`、出错信息。不共享 `Core`（它留在 UI 线程的
  thread_local 里）。

## 决策二：弹幕改由流水线用 GL 画，规则仍在 `bili_danmaku`

- 放哪一轨、何时出现、速度、何时消失照旧由 `bili_danmaku::layout` 算；宿主按
  「起点 − (时钟 − 出现时刻) × 速度」平移——这条公式从 `danmaku.slint` 挪进流水线。
- 时钟改用渲染线程上这一 vsync 的 mpv 时钟（插帧模块已经在读），不再用 UI 线程
  16 ms `Timer` 外推。这顺带去掉「播着弹幕时 Slint 每 16 ms 整窗重画一次」。
- 文字：每条弹幕在工作线程上光栅化成一张小图（含描边、合并角标、自己发的绿框），
  渲染线程只画带纹理的四边形。字体与界面共用 `fonts*.rs` 打包的那份；外观要与现在
  逐像素接近，差异列进验收。光栅化用什么库按 AGENTS.md §9 先查已有的（2026-12-10
  `cargo tree -e normal` 实查）：
  - 三端运行时都有 `skrifa`（`i-slint-common`），能取字形轮廓，但不负责光栅化与排版；
  - `swash` / `zeno` 在桌面、iOS 随 femtovg 进来，**Android 上只在构建期**
    （`i-slint-compiler`），用它要新增一项运行时依赖；
  - `skia-safe` 在 Android、iOS 运行时都有（`i-slint-renderer-skia`），桌面没有。
  
  硬要求是 CJK 与 emoji 的字体回退、描边。选型留给步骤 2 的实现 PR，在 PR 里写明理由。
- 五端用同一个 GL 弹幕渲染器（Windows / Linux 也随流水线搬到独立线程），`DanmakuLayer` 删除，
  不留两套实现（ADR-011 决策四的精神：不留旧实现）。

## 决策三：输出端按平台与场景三选一

| 输出方式 | 线程 | 用在哪 |
|---|---|---|
| **图层**（A2） | 渲染线程 | Android（API 26 起独立线程）、iOS、macOS；播放器位置稳定时（固定在顶部、全屏、横屏） |
| **共享缓冲**（A1） | 渲染线程 | Windows / Linux 全程；Android / Apple 播放器在动的时候：跟详情页滚动、封面放大转场（`cover_zoom.slint`）、出图工具（`KK_SCROLL` / `KK_PLAYER_PROBE` / `take_snapshot`） |
| **回调内** | UI 线程 | Android API 24–25 或缺必要扩展 |

- **Android 图层**（2026-12-10 spike 改定，见 spike 记录）：`MainActivity` 往 DecorView 里加一个
  **SurfaceView**（框架把它放在窗口缓冲层的相对下方），渲染线程拿它的 Surface 建 EGL 窗口表面，
  用自己的 EGL 上下文与 `AChoreographer`（渲染线程自己的 looper）出帧；窗口在 `onCreate` 里改成
  半透明格式（NativeActivity 默认 `RGB_565`）。草稿里的子 `SurfaceControl` 两条路都走不通：
  NDK `ASurfaceControl_createFromWindow` 在主窗口上返回空，`buildReparentTransaction` 只能挂到窗口上方。
  SurfaceView 从 API 1 就有，所以**不再需要 API 29 以下的回退**。`surfaceDestroyed` 要等渲染线程
  放掉 EGL 表面再返回。
- **Apple 图层**：在 Slint 的 `CAMetalLayer` 下面插 `AVSampleBufferDisplayLayer`，
  显示的是渲染线程已处理完超分、插帧与弹幕的 CVPixelBuffer，属于 A2，
  **不是** A3 的解码器直出。iOS 用 EAGL，macOS 用 CGL，详见文末。
- **Android 共享缓冲**：AHardwareBuffer（API 26+）池 + EGLImage，Slint 侧用 `BorrowedOpenGLTextureBuilder` 包。
  实现时改定（2026-12-11，见下文「实现」）：API 24–25 **整段会话**走「回调内」，不是只在动时；同步用
  `EGL_KHR_fence_sync`（同一显示上的同步对象跨上下文可等），不用 native fence fd。
- **切换**：先让新输出出第一帧，再撤旧输出（图层的第一帧以 `ASurfaceTransaction_setOnComplete`
  / `CATransaction` 完成回调为准），同一帧内容在同一位置，允许重叠一帧、不许黑一帧。Android 用的是
  SurfaceView，拿不到前者，改为「Java 报 SurfaceView 已就位 + 缓冲尺寸对上 + 之后又上屏 2 帧」（见「实现」）。
- 位置稳定的判定是宿主规则（布局状态），但「哪些场景必须回退」写成一张表放在
  `player::pipeline` 的模块文档里，便于核对。

## 决策四：Slint 一侧挖洞

- 图层模式下播放区的 `Image` 不画，换成透明；窗口背景改由「挖了一个洞的不透明底」
  提供，不靠整窗透明——否则所有没画背景的区域都会透出桌面。实现时改定：不用四块矩形，
  而是在 `BeforeRendering` 里把播放区清成透明（Skia 先用窗口底色清屏、再调这个回调；
  Android 上不做局部重画），见「实现」。
- 控制层、手势、字幕设置、发弹幕面板照旧在 Slint 里，位于图层之上，命中测试不变。
- 窗口半透明的前提要验：Android 上 Skia 的 EGL 配置会优先选带 alpha 的
  （`i-slint-renderer-skia` 1.19.1 `opengl_surface.rs` 的 reduce），但窗口格式要
  `MainActivity` 改；iOS 的 wgpu 表面在 `set_transparent` 时用 `PostMultiplied`。

## 决策五：播放器控件组放弃毛玻璃（所有者 2026-12-10 定）

播放器底栏的控件组原是 `backdrop-blur: 12px` 的玻璃（`ui/player.slint` `ControlGroup`，
设计规格 v1.0）。Slint 的背板模糊只能采到 Slint 自己的帧缓冲，**图层模式下那里没有
视频**，模糊会失效。备选过三条：接受降级 / 控件显示期间切回共享缓冲 / 流水线自己模糊
控件矩形。

**所有者定：控件组放弃毛玻璃**，只留深色半透明底（`#140F19A3` 与 1px 描边不变）。
三种输出方式下外观一致，不为模糊引入模式切换或额外的渲染线程工作。改动随 Android
图层的实现 PR 一起做，届时同步改设计规格里那一句。ADR-016 的 GL 覆盖玻璃若以后要
放到播放区上，同样采不到视频，到时另议。

## 决策六：先 spike，按结果决定做不做——已做（2026-12-10，DN_ENG41 / Adreno 610）

spike 在 `spikes/slint-mpv --features layer`，记录见
[2026-12-10-render-layer-spike.md](../../m0/spikes/2026-12-10-render-layer-spike.md)。原定通过线：UI 线程被
占满期间视频图层帧间隔 p95 ≤ 目标 × 1.5，且 PiP、旋转、退后台回前台、全屏切换都对。结果：

- **生命周期全过**，且回前台不用重开视频（比现状好）。
- **直通档过线**；**插帧 60 档在 UI 繁忙时 p95 33.4 ms，不过线**——UI 线程一次停 200–450 ms 时，
  视频只偶尔丢一个 vsync（> 20 ms 的帧 4.8% → 11–13.5%），从不丢更多；现有路径下视频跟着停 200–450 ms。
- 开 Anime4K 标准档时这台低端机空闲时就已是 p95 33 ms，瓶颈在 GPU，UI 负载基本不再叠加。

**所有者 2026-12-10 定**：ADR 改为 Accepted；通过线改为「UI 线程被占满期间，视频图层的上屏间隔
相对 UI 空闲时**不劣化超过一个 vsync**（p95 不超过空闲 p95 + 一个刷新周期），且生命周期四项全过」。
原线「p95 ≤ 目标 × 1.5」把设备本身的 GPU 余量也算了进来（这台低端机开着 Anime4K 时空闲就不过），
量不出本 ADR 关心的「UI 线程对视频的影响」。按新线：直通、插帧 60、Anime4K + 插帧三轮都过
（繁忙 p95 33.4 ms ≤ 空闲 p95 17.6 / 16.9 / 33.5 ms + 16.7 ms）。

## 实现（步骤 3，Android，2026-12-11）

代码：`app-slint/src/player/render_thread.rs`（渲染线程与两种输出）、`egl_android.rs`（运行时 dlsym 的
EGL / NDK 符号）、`layer.rs`（UI 线程这一侧：图层还是共享缓冲、挖洞），Java 半边在 `MainActivity.kt`。
场景与输出的对照表在 `player/pipeline.rs` 模块文档。与上面几条决策的草稿不同、或草稿没写到的：

- **每帧都先画进 AHardwareBuffer**（三块轮换），图层模式再把同一块 blit 到 SurfaceView 的 EGL 表面。
  多一次整块 blit，换来两种输出共用一条出帧路径：播放器一动，UI 线程当帧就能拿最新那块贴上，切回
  共享缓冲不用等渲染线程。性能影响未量（AGENTS.md §5），留给性能那一轮。
- **API 24–25 整段走「回调内」**：mpv 的 render context 绑在建它的 GL 上下文上，不能在动的时候临时搬回
  UI 线程。判据就是运行时找不找得到 `AHardwareBuffer_allocate` 与那几个 EGL 扩展；`MainActivity` 只在
  API 26 起把窗口改成半透明，更早的机器窗口保持不透明。
- **位置稳定的判定**：`VideoPlayer` 用 change handler 报播放区位置（Slint 在 `draw_contents` 开头先跑
  change handler、再调 `BeforeRendering`，所以这一帧的位置在这一帧画之前就到了）。位置一变当帧回到
  共享缓冲；连续 200 ms 不变、且宿主页面声明能挖洞（`VideoPlayer.layer-ok`）才请求图层。
- **挖洞**：`BeforeRendering` 里剪裁 + `glClear` 成透明。垫在播放器下面的元素看 `Player.hole` 不画：
  `VideoPlayer` 的黑底、详情页的 `PlayerSlot`、详情页正文滚到播放器下面的那段（外面套一层裁切）、直播间
  全屏时的页面底色。铺满整窗、压在所有页面下面的晕染底（`CanvasWash`，#769）不能整块藏，挖洞时按
  `Player.hole-x/y/width/height` 拆成洞四周四条来画（填充面积比整块画还少）。目前声明能挖洞的只有：
  全屏、竖屏详情页固定在顶部的播放器、直播间全屏。圆角播放区不挖（洞是直角矩形）。
- **渲染线程**不再轮询：`ALooper` + `AChoreographer`，只在有活（mpv 新帧、插帧、弹幕在动、图层待就绪）
  时才挂下一次帧回调；`THREAD_PRIORITY_DISPLAY` 提优先级（spike 里 UI 繁忙时偶尔丢一帧的一条缓解）。
- **mpv 实例的销毁顺序**：`MpvCore` 由 `MpvPlayer` 与 `MpvRender` 各持一份 `Arc`，最后一份放掉时才
  `mpv_terminate_destroy`，render context 一定先放——UI 线程丢掉播放器时不用等渲染线程。
- **弹幕**：弹幕宿主每次改状态都把快照（条目、样式、时钟）交给渲染线程（`danmaku_overlay::Feed`），
  渲染线程每个 vsync 自己外推时钟。排版用的字体集合（`slint::fontique_012::shared_collection()`）读的是
  **当前线程**的 Slint 上下文，渲染线程上调会 panic，所以由 `Handle::spawn` 在 UI 线程上取好交过去。
- **渲染线程意外退出**：线程 panic 时经 `thread_render_failed` 报播放失败，不会让播放器无声地停在加载中。
- **截图与刷新率**：`Window::take_snapshot` 本身不包含独立图层；宿主截图入口已在 Apple 切片中
  统一先撤洞、取共享缓冲。刷新率请求仍挂在 Slint 的窗口上，没给 SurfaceView 单独请求
  （未验证系统是否按它选刷新率）。

## 实现（步骤 4 与 macOS，2026-12-14）

所有者明确授权同一切片覆盖 iOS 和 macOS。原生边界在 `app-slint/apple/render.m`，
渲染线程在 `player/render_thread_apple.rs`，输出与导入分别在 `gl_apple.rs`、`apple_import.rs`。

- **独立出帧**：iOS 在渲染线程 run loop 上挂 CADisplayLink；macOS 用 CVDisplayLink
  通知该线程。mpv 更新与 UI 消息只唤醒 run loop，GL 操作都归这一个线程；不再需要
  iOS 主线程的 display link 或后台 PiP pump。暂停、无新帧和无弹幕动画时停显示时钟。
- **保留流水线**：复用 `pipeline::Pipeline`，Anime4K 仍在 mpv 的源帧着色器链里，
  插帧后再合成弹幕，显示层只消费最终像素。PiP 维持原帧率且不画弹幕。
- **共享缓冲同步**：CVPixelBufferPool 按尺寸分池，最多 8 块，显示端仍持有时不能复用。
  GL 完成写入后才发布只读缓冲；Slint 导入的 wgpu 纹理通过 drop 回调保有 CVPixelBuffer，
  活到 GPU 不再读取；系统显示层也自己持有引用。当前写端用 `glFinish` 明确同步，
  是否增加 GPU 等待、对低端机有何影响未量，留待性能轮次。
- **macOS 改用 Slint Metal**：与 iOS 共用零拷贝导入。保留桌面原有的动图、读屏与
  自绘标题栏能力；其他桌面平台的渲染器不变。macOS 普通详情页带圆角，仍用共享缓冲；
  全屏的直角播放区用图层，只有这个模式保证 UI 阻塞时仍能独立上屏。
- **透明洞**：Apple Window 在首次创建 Metal 表面前就保留 alpha，`WindowBacking` 平时铺满
  原窗口底色，挖洞时改为只填四周，避免切换当帧重新配置 alpha 模式；现有 CanvasWash、
  PlayerSlot 与正文裁切继续绕开洞。控件仍由 Slint 画，不改变命中与既定外观。
- **输出选择**：共享缓冲期间停止给独立层排队，保留它的最后一帧，待 Slint 不透明帧覆盖，
  避免过早隐藏旧输出。图层模式持续更新同一条流水线，不依赖 UI 交帧。
- **切换**：沿用 200 ms 稳定期。新位置收到至少两次提交、显示层报告可显示之后再挖洞；
  等待期间暂停视频也会重复交出最近帧。两秒仍未就绪则当前表面使用共享缓冲，避免永久重复提交。
  位置变化当帧取最近共享缓冲，图层被不透明 UI 遮住。跨显示器改变缩放时也在绘制前用保留的
  原始逻辑坐标重新换算，并重新等待稳定，避免逻辑布局不变时沿用旧物理像素或反复取整漂移。
  这两个提交不等同于逐帧上屏测量，切换闪黑与一像素错位仍须按 RELEASE-VALIDATION 实测。
- **生命周期**：退后台无 PiP 时先等当前帧收尾、禁止新的 GLES 提交；前台恢复后重新择输出。
  关闭播放器也先收尾，再清 PiP 显示层，避免旧帧在清空后又被交回。
- **出图**：`KK_SCROLL`、`KK_SNAPSHOT`、`KK_PLAYER_PROBE` 与含 probe 的 `KK_PLAY_STEPS`
  固定走共享缓冲。Apple 探针经 Slint Metal 的离屏快照出图，不再声称是 GL 窗口 framebuffer
  读回。反馈、卡片与定时截图入口先经 `player::prepare_snapshot` 撤洞，在截图的渲染回调中
  取最新共享缓冲，随后恢复稳定计时；不直接截系统图层。原生窗口合成必须看系统截图或实际设备。

原生正确性探针：`spikes/apple-render-layer/run.sh`，检查 CGL 像素、Metal 导入、
显示端持有缓冲时不复用、缓冲池上限和独立显示时钟；不要求开窗口，不采样性能。
图层叠放、转场、iOS PiP / 前后台、多显示器与真实视频播放仍按发布验收清单验证。

## Windows / Linux 实现补充（2026-12-14，所有者追加范围）

- `render_thread_desktop.rs` 使用自己的共享 GL 上下文与 pbuffer，复用既有 glutin，
  不另造上下文生命周期管理。Windows 从当前 WGL 上下文取像素格式；Linux 优先识别当前
  EGL（Wayland / X11），否则识别 GLX。只选择与 Slint 当前上下文相同的配置和 API，
  共享创建失败时明确报错，不切换 GPU、API 或悄悄恢复 UI 线程渲染。
- 输出是有界的 8 块 GL 纹理池，只有读端和交接处都放手的纹理才能重用。写端先
  `glFinish` 再发布；UI 重新绑定以取得共享对象修改的可见性，旧纹理保留到 Slint 完成
  GPU 读取后再归还。窗口销毁必须握手，先释放工作线程上下文，再释放 UI 的显示连接。
- mpv → Anime4K → 插帧 → 弹幕的顺序不变。节奏由独立定时等待驱动，以窗口当前显示器
  报告的刷新率为目标（无读数为 60 Hz），普通弹幕封顶 60 Hz；没有新帧、插帧或弹幕动画
  时阻塞等待消息。这个定时器不是系统 vsync，不能用它证明插帧与显示器精确同步。
- 两端本切片全程由 Slint 贴共享纹理，不挖洞、不改窗口透明、不建子窗口。UI 繁忙时
  出帧计算仍能继续，但最终上屏仍受 UI 调度影响；Windows 原生图层和 X11 / Wayland
  独立合成须另作平台实现。截图继续读取同一窗口，圆角、标题栏和控件叠放沿用现状。
- 实际播放、驱动共享兼容性、跨屏缩放 / 刷新率、全屏与截图按 SL82–SL84 后续验证。
  `glFinish` 可能引入 GPU 等待，8 块池的峰值由播放区尺寸决定；性能采样留专门轮次。

### 直接画进窗口（#1049，2026-12-23）

性能采样在 Mali-G57 平板上做了（1080p 30 fps 加弹幕，横屏全屏）：GPU 占用 95% 上下，弹幕
只有 33 fps。整屏贴图太多：底图拷进输出纹理一遍，Slint 再贴进窗口一遍。改动如下，
上面「写端先 `glFinish`」「全程由 Slint 贴共享纹理，不挖洞」两条因此只适用于其余情况：

- 宿主声明播放区下面可以留空时，渲染线程把视频纹理与弹幕备料分开交，UI 在
  `BeforeRendering` 里直接画进自己的窗口，Slint 再画控件。让开的办法沿用 `Player.hole`，
  但画面就在同一个窗口里：窗口仍不透明，没有子窗口，截图照旧，UI 繁忙时照旧受影响。
- 两个上下文之间改用 GL 栅栏：读端让 GPU 队列等，两个线程都不用干等整条队列。插帧
  没有叠加层时仍 `glFinish`，它靠出帧耗时降档。写端开画前等自己上一帧的栅栏：GPU 忙
  不过来时不等的话，驱动每次上传都另分内存，平板竖屏小窗写端线程占用从 16% 涨到 52%。
- Mali 上 1:1 播放时设 mpv `gpu-dumb-mode=yes`（`player_upscale::single_pass_gpu`）。

## 字幕（#889，2026-12-15）

在线 CC / AI 字幕与离线字幕原来转成 WebVTT 交给 mpv、由 libass 画，字体回退与彩色
emoji 都做不到（#861、#877），而且 libass 画在 mpv 的源帧里、要经过插帧。所有者
2026-12-14 定：字幕和弹幕一样自己画，走决策二同一条路。

- **流水线**：`每张源帧 mpv → 每个 vsync 插帧 → 贴弹幕 → 贴字幕 → 输出端`。字幕在弹幕之上，
  不参与插帧；弹幕或字幕任一显示时就走「底图 + 合成」。画中画「不显示弹幕」只藏弹幕，
  字幕照画（iOS PiP 交出去的帧里也有字幕）。
- **规则在 Rust**：时间轴、外推时钟（快照校准、暂停、倍速、seek 后到新快照前不显示）在
  `bili_core::subtitle_track`；外观与摆放在 `bili_core::subtitle_style`。宿主
  （`player/subtitles.rs`，UI 线程）只把播放器事件转成调用，变了就把快照
  （`subtitle_overlay::SubtitleFeed`）交给出帧那边；交接处总在，「回调内」出帧也从那里读。
- **光栅化**：与弹幕同一套 Parley + skrifa + tiny-skia（`Rasterizer::draw_subtitle`），
  整形与双向交给 Parley 内部的 harfrust + ICU，不新增依赖；弹幕与字幕各一个工作线程。
- **节奏**：字幕时钟在走时，渲染线程按 vsync 醒来检查（与弹幕在动时相同，封顶 60 Hz），
  句子没变的那些帧不做 GPU 工作——正常播放时视频新帧本来就会带出合成，这一条是给静止
  画面用的。「回调内」出帧不连续重画，只按下一次换句的时刻挂定时器。
- **摆放**（所有者 2026-12-15 定）：参照整个播放区（叠加层视图），不是视频画面本身——
  画面有上下 / 左右黑边时字幕照样贴播放区底边居中（方案 B）。全屏时页面树铺满整窗，
  字幕左右、底边距各加上对应一侧的系统安全区（刘海、圆角、Home 条），控件显示时
  「底边距至少 70」量在安全区以内（`SubtitlePrefs::resolve_in`）。字幕设置界面暂不做；
  16 MB 精灵缓存与按换句时刻唤醒维持现状。
- **直播实时字幕**（#921，所有者 2026-12-15 定）：同样画在这条流水线上，外观与摆放跟点播
  字幕同一套。字幕数据仍由 `player/live_cc.rs` 的 `kililive://` 读流协议边喂 mpv 边从 FLV
  里解析（它是数据来源，不是 mpv 字幕路径）；哪一刻哪一句由 `bili_core::live_subtitle::Timeline`
  在 UI 线程按播放进度决定，结果作为「常亮的一句」（`SubtitleTrack::still`）交给字幕宿主，
  不走视频时钟、不按 vsync 检查。原来那块 Slint 字幕框（深底圆角、最多两行、淡入淡出）删掉。

## 不做的事

- 不改播放后端（ADR-004 决策一维持 libmpv）。
- 不做 A3 解码器直出（违反「保留超分与插帧」）。
- Windows / Linux 暂不做独立系统图层：平台窗口的叠放与透明各不相同，本切片已迁到
  独立渲染线程和共享纹理输出。Apple 采用上面的系统图层方案。
- 不追求图层位置与 Slint 布局逐帧同步：做不到原子，所以在动的场景一律回退到共享缓冲。

## 影响

- `docs/qa/RELEASE-VALIDATION.md` 要加：图层 / 共享缓冲切换（滚动、转场、全屏、PiP、
  回前台）、弹幕外观与位置、控件组玻璃、截图出图工具——随实现 PR 加，本 ADR 不加。
- ADR-004 决策二「合成路径」将多出图层一类，接受本 ADR 时同步修订。
- ADR-016：玻璃覆盖在图层模式下同样拿不到视频背板，见决策五。
