# ADR-003: Player Port, Ownership, and Danmaku Clock

Status: **契约与 Flutter 适配器已实现；桌面无窗口运行时验证通过，完整真机行为对照待补（2026-11-24）**；Flutter 适配器已随 #454 删除，现行实现为 `app-slint/src/player/mpv.rs` 的 libmpv 原生适配器
Date: 2026-11-10  
Related: RFC-0001 v0.2, ADR-004

## Context

Phase 1 keeps Flutter `media_kit` while moving business logic to Rust. Phase 2 proposes a native player integrated with Slint. If Dart and Rust both maintain play/pause/position independently, danmaku may drift and seek or buffering may produce inconsistent results.

## Proposed decision

- **Player backend is authoritative** for actual position, duration, pause/buffer state, playback speed, active tracks and seek completion.
- **Rust Player Orchestrator** owns playback intentions, quality selection, navigation-session generation, business progress persistence decisions, and failure recovery policy.
- **UI** only dispatches user intent and consumes derived playback snapshots. No second timer should be used as the authoritative video clock.
- Phase 1: `FlutterMediaKitAdapter` translates media-kit events into the same Player Port events. Phase 2: `NativeMpvAdapter` must implement the identical contract.
- Every asynchronous command and playback event includes `session_id` and monotonic `generation`/sequence; stale events after seek, video swap and widget destruction must be ignored.
- Danmaku scheduler uses backend-reported presentation position; seek resets scheduled items, pause freezes position, speed changes recompute trajectories.

## Contract in code

`rust/crates/bili-domain/src/player.rs` defines the backend-independent contract.
`PlayerPort::dispatch` receives `Stamped<PlayerCommand>`; a backend emits
`Stamped<PlaybackEvent>` through `PlayerEventSink`. The stamp contains
`SessionId` and monotonic `Generation`. Before opening another resource,
seeking, or destroying a player, the caller bumps its `GenerationGate` and
drops events that fail `Stamped::accept`. This is a Rust API, not a frozen FFI
ABI; adapters can map it to Dart streams or native channels.

`Open` carries either separate DASH video/audio URLs or ordered legacy
segments, plus `User-Agent` and `Referer`. The media-kit adapter may encode
those resources as `edl://`, while another backend may use its own track
composition. URLs and headers are redacted in `Debug` output. Commands also
cover play, pause, seek, speed, video/audio track selection, surface attach
and detach, foreground/background lifecycle, and close. The surface ID is
opaque: its native handle stays inside the platform adapter.

`PlayerSnapshot` contains the backend-reported position, duration, playback
state, speed and active tracks. The backend also emits explicit seek-complete,
surface-lost, closed and categorized failure events. Sending a seek command
does not imply that a seek completed. Buffering and pause do not advance
position in Rust. Position events should be coalesced before crossing FFI;
the adapter must not make one call per frame or per danmaku item.

`rust/crates/bili-core/src/player_session.rs` applies this rule in the
application layer: open, seek, track changes and close invalidate older
events. It stores only the last backend snapshot and does not derive position
from wall time or assume that a command succeeded.

## Validation requirements

1. Seek forward/back while danmaku is active; no stale danmaku should appear after a generation switch.
2. Pause, resume, speed 0.5x–2x, network buffering and quality switch maintain correct clock and UI state.
3. Background/foreground and route disposal correctly cancel listeners; no old session overwrites new video.
4. Player event traffic is bounded through batching/coalescing; compare wall time and memory with baseline.
5. Verify identical behavior in a Flutter adapter and a prototype native adapter before adopting the latter.

The pure contract tests in `rust/crates/bili-domain/tests/player_port_contract.rs`
and `rust/crates/bili-core/tests/player_session.rs` cover resource/header
representation, redaction, stale event filtering and backend clock ownership.
They do not satisfy the five runtime requirements above. The Flutter adapter
and native prototype must be measured on devices before this ADR is accepted
or the player backend is changed. (The Flutter adapter was removed in #454; only the native adapter remains.)

## Consequences

The Rust Core receives a unified player state model but must accommodate platform-specific capabilities (PiP, background audio, hardware decoding and overlay). Platform-specific video rendering stays out of Domain. No claim is made that libmpv is production-ready on all platforms; ADR-004 will decide after tests. (Update 2026-11-24: ADR-004 is accepted — libmpv on all five platforms, native players kept only as fallbacks; its decision 3 maps each platform's required glue onto this contract's surface/lifecycle events, so no change to the contract is needed.)

## Fallback

Continue shipping Flutter + Rust Core with the current media-kit backend if native playback or Slint compositor tests fail. (No longer available: Flutter was removed in #454; the last Flutter build is Release `v0.1.0`.)

## 原生适配器的首批实测（2026-11-21）

`spikes/slint-mpv/src/mpv/mod.rs` 是 `NativeMpvAdapter` 的原型：libmpv 包成
同一个 `PlayerPort`，事件经 `PlayerEventSink` 过 channel 回 UI 线程。
在 Windows 上按脚本跑了一次（记录见
[docs/m0/spikes/2026-11-21-windows-dryrun.md](../../m0/spikes/2026-11-21-windows-dryrun.md)），
上面「Validation requirements」的第 1、2、4 条拿到了第一批真实数据：

- **暂停不推进位置**：暂停 1.4 秒后两次采样都是 4866ms。
- **Seek 完成是事实事件**：收到一次 `SeekCompleted`，位置与目标相差 0ms；
  seek 期间有 2 条旧代际事件被 `Stamped::accept` 丢掉，没有进 UI。
- **事件被合并而非逐帧过桥**：`time-pos` 在适配器里合并成最多每 40ms 一个
  快照，25.7 秒的运行共 458 条事件（渲染了 1506 帧）。

实现上有一处值得写进 ADR：**代际不能在事件泵里用「当前值」盖章**。
调用方 bump 闸门的那一刻，旧事件还在 mpv 的队列里；用当前代际盖章会把它们
一并盖成新代际，闸门就白做了。原型的做法是拿 mpv 自己的确认点分段——
发出 Seek/Open 后事件泵**继续用旧代际盖章**，直到 `PLAYBACK_RESTART`
（seek）或 `FILE_LOADED`（open）到达才切到新代际并发出 `SeekCompleted`。
「发了 Seek 不等于 seek 完成了」这句话在实现里就是这段状态机，任何后端的
适配器都要给出等价的确认点。

另外两条给未来适配器的硬约束，是实测撞出来的，不是推演：

- **命令不能用同步 API 从渲染线程发出。** `mpv_command` 等核心处理完，
  核心又会等渲染线程画完一帧；UI 线程同时承担两者时必然有互等的时机，
  表现为整个窗口冻死。原型改用 `mpv_command_async` /
  `mpv_set_property_async`。注意这和「命令必须是异步的」在契约层已经一致：
  `PlayerPort::dispatch` 返回的本来就只是「已受理」，不是「已完成」。
- **渲染表面必须先于 `Open` 就绪。** 渲染上下文还没建好就 `loadfile`，
  mpv 会照常解码、走进度、出声，但画面永远是黑的，且不报任何错误。
  契约里的 `AttachSurface` 因此不是可选步骤：适配器要么等表面就绪再接受
  `Open`，要么在表面就绪时自行重开。

## 第 3 条（前后台与表面销毁）：Android 真机实测，2026-11-21

SPIKE-002 第二轮在小米 13 Ultra / Android 14 上把这条验完了，记录与证据在
[SPIKE-002-android](../../m0/spikes/SPIKE-002-android.md)。契约本身不用改，
但多了三条**对适配器的硬约束**，都是实测撞出来的：

- **`SetLifecycle(Background)` 必须赶在表面销毁之前生效。** Android 上
  `Pause` 比 `TerminateWindow` 早到，而 `PlayerPort::dispatch` 是异步受理，
  下发不等于落地。原型的做法是在销毁渲染上下文之前确认 `vid` 已经变成 `no`。
  不这么做的后果不是「画面多画了几帧」：render context 一没，mpv 的 VO 跟着
  死，**整个文件会被卸掉**（`EOF code: 6`，连音频一起停）——在没有音频轨的
  素材上百分之百复现。
- **`Pause` 不等于「进了后台」。** 进画中画同样走 `Pause`。适配器要能区分，
  否则一进小窗就把视频轨自己关掉了。契约这边的含义是：`Lifecycle` 的切换点
  由平台适配器判断，领域层给的只是两种状态。
- **表面重建之后，零拷贝硬解这条路要靠一次完整重载才接得回来。** Android +
  `hwdec=mediacodec` 下，新的渲染上下文建好、`vid` 重选、`hwdec` 重写都不出
  画面（软解则没事），只有重新 `Open` 才行。所以 `AttachSurface` 在这类后端上
  不只是「接一个新表面」，而是**要带着「记住位置 → 重开 → seek 回去」这套
  恢复动作**。这条与上面「渲染表面必须先于 `Open` 就绪」是同一件事的两面。

第 5 条（两种适配器行为一致）仍未完整验收：Flutter/Android 真实表面、缓冲和基线的新增证据与缺项见下节。

## Flutter media-kit 适配与自动化证据（2026-11-24，#4）

> Flutter 侧（适配器、探针宿主、复跑脚本）已随 #454 删除，下文这些路径只能在 tag `v0.1.0` 查看；本节保留为历史证据。

`v0.1.0:lib/plugin/pl_player/player_port/` 已接入 `PlPlayerController`，Open、刷新、
Seek、播放/暂停、倍速以及主状态订阅统一经过 Player Port。暂停按钮、
自动跳过与片段预览也使用权威快照流，播放器重建不会使 UI 订阅失效。
`bili-core::media_kit_port` 复用 `PlayerSession`，拥有后端确认闸门、资源选择与
EDL 编码、错误分类和网络重试决策。桥接只转换 typed DTO、管理会话表。
Dart 只执行 media-kit 和平台 API，不再另存 `_seekEpoch` 或分类错误日志。

> #454 删除 Flutter 时，`media_kit_port` 里只为 media-kit 适配器服务的后端确认
> 状态机（`MediaKitPort` 等）随之删除；现存的只有 Slint 播放器在用的 EDL 编码
> （`media_uri` / `media_source`）与错误分类（`failure_code`）。

media-kit 的公开流不提供完整的原生确认点，所以适配器为同一 mpv 核心创建
独立 weak client；绝不在 media-kit 自己的 handle 上 `wait_event`。40ms 非阻塞
排空事件，一批事实最多产生一个快照。属性通过异步请求取得，携带**请求发起时**
的代际；旧请求的回复不能在 Seek 确认后盖成新代际。Open 要先收到 START_FILE
再收到 FILE_LOADED，Seek 要先收到 SEEK 再收到 PLAYBACK_RESTART；确认之后还要
等新代际的真实位置采样。切轨以采样到的实际轨道 ID 确认。

超时或队列溢出后永久停用该后端，不能继续执行下一次 Seek；只有新建后端才可
恢复。已确认网络失败可按 Rust 返回的重试许可重建，旧会话、旧资源的延迟重试
不能恢复新视频。

**停用必须被用户看见**（#244，2026-11-26）。最初的实现停用是静默的：轮询一停，
UI 永远停在最后一张「播放中」快照上——断网 Seek 时画面冻住、控制层显示在播、
恢复网络也接不上。现在分两层：

- Rust 的批次带 `awaiting`：Open/Seek/切轨已交给后端、尚未确认。这段时间旧代际
  快照被闸门丢弃、新代际还没有快照，宿主据此显示加载态，而不是沿用旧状态。
- 适配器停用时发一次 `faults` 通知，宿主退出「播放中」，在播放器中央给出
  「播放失败，点击重试」，点击走 `refreshPlayer` 新建后端。**超时仍不自动重试**
  （与上面一致，Rust `should_retry` 对超时恒为 false）；网络失败那一次 Rust 许可
  的自动重建保留。重试的起点是最近一次 Seek 目标或停用前的位置，**直到新后端
  报上第一张快照才清除**——离线时那次自动重建同样会失败，若发起时就清除，
  下一次手动重试只能从 0 开始。关闭时先立即删除 Rust 会话并移除观察端，再等待 media-kit
内部已在途调用退出，最后物理销毁，避免 dispose 与 open 内部 continuation 并行。
纹理、PiP、平台前后台策略仍由 Flutter VideoController 和平台插件管理，不套用
Slint 的 `vid=no` 恢复配方。

复跑：配置 Flutter/Rust 工具链、ffmpeg、C++ 编译器和带客户端头文件的 libmpv，
执行 `v0.1.0:tool/player-port-runtime-test.sh`（macOS 已实跑；Linux 脚本分支未实跑）。
脚本编译 pub cache 中**已锁定版本**的事件循环辅助库到 `build/`，不修改缓存或 SDK；
生成 15 秒媒体、分轨音视频和不同分辨率的 30 秒媒体，通过真实 FRB、media-kit、
libmpv 验证；受控 Range 服务停发数据，让实际后端报告缓冲/恢复，不依赖账号或 CDN。
详见 [运行记录](../../qa/player-port-2026-11-24.md)。

| 原验收项 | 本轮证据 | 尚未覆盖 |
|---|---|---|
| 1 Seek 与弹幕 | macOS/Android/iOS 可见真实 fixture 弹幕，前跳清屏、回跳再发；旧渲染项为空；Rust/FRB 过期事件回归 | 完整产品视频页 |
| 2 暂停/倍速/缓冲/清晰度 | 真实暂停、0.5×/2×、320→640；受控断流时位置/弹幕冻结、恢复继续；DASH 双轨/请求头/选轨 | 产品设置、可听声音与硬解 |
| 3 生命周期 | Android 14、iOS 27.3 真机前后台、可见 PiP 往返、纹理移除/会话释放/重建，旧订阅回写 0；在途 Open 销毁回归 | 完整产品页面交互及 PiP 服务编排 |
| 4 事件流量 | 同素材各三轮独立进程；两路均约 25 回调/s，Port 平均 RSS 增约 6.13MiB，wall time 含约 71ms 确认成本 | 长时、重负载生产性能 |
| 5 适配器一致 | 两侧同素材暂停 1.4s、前后 Seek、0.5×/2×、不同分辨率、受控缓冲/恢复与销毁通过；Slint 真实窗口另验弹幕/全屏/缩放 | 跨宿主移动表面/PiP 完整矩阵 |

独立图形宿主由 `v0.1.0:tool/player_port_probe/prepare.py` 生成，直接引用生产适配器、
`SimpleVideo`、canvas_danmaku、Rust 弹幕引擎和游标。Android 调用系统 PiP API，
iOS 复制产品当前 `PipPlugin.swift`；不另写播放器算法。基线与原生对照脚本分别为
`v0.1.0:tool/player-port-benchmark.sh`、`v0.1.0:tool/player-port-native-runtime-test.sh`。
未知 error 级日志不再直接判失败：Seek 可出现可恢复缺参考帧；真正终止以
END_FILE 的错误码为准，已知错误仍由 Rust 分类，日志仍由宿主记录。

完整产品/跨宿主移动表面矩阵仍未验完，不能把这些证据写成全部通过。
