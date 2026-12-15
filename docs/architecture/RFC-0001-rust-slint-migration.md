# PiliPlus Rust + Slint 跨平台重构：技术方案与目标规划

> **状态**：RFC v0.2 / Review 意见已吸收，待 ADR 验证  
> **版本**：v0.2  
> **日期**：2026-11-10  
> **原始项目**：https://github.com/bggRGjQaUbCoE/PiliPlus  
> **目标平台**：iOS、Android、macOS、Windows、Linux；**不支持 Web**；只支持 64 位（2026-12-08 所有者决定，32 位各平台都不出包、不测试）  
> **核心原则**：先 Rust 化可复用业务核心，再 Slint 替换 UI，最后集中做性能与稳定性；每个阶段保持可运行、可回退。  
> **现状（2026-12-08）**：阶段 2 已完成——五端打包全是 Slint（#448 / #449 / #450），Flutter 已随 #454 从仓库删除（见 §7.3b）。下文凡写 Flutter / Dart / FRB 的段落都是迁移期的记录；Flutter 原实现只能在 tag `v0.1.0` 查看。迁移 Flutter 用户数据（Hive）的功能也已随 #454 删除，不考虑从 0.1.0 升级（见 §7.3b、§16.3）。

---

## 0. 执行摘要 / Review 结论

本项目不是将 Dart 代码机械翻译成 Rust，而是基于 PiliPlus 功能基线重构跨平台客户端。

- **阶段 1：Flutter + Rust Core**。保持 Flutter UI 和现有播放器，逐模块迁移业务逻辑至独立 Rust Workspace，通过 `flutter_rust_bridge` 通信。
- **阶段 2：Slint + Rust Core**。另建 Slint 客户端，复用既有 Core，按页面和平台迁移，最终移除 Flutter 运行时。**已完成**：Flutter 于 #454 删除。视频播放采用平台适配层，不能假设 Slint 能直接嵌入所有视频表面。
- **阶段 3：性能优化 + Bug 修复**。在阶段 1/2 持续保证质量的基础上，集中优化视频、弹幕、图片、滚动、启动时间、CPU、内存和耗电。

**M0 阻断门槛**：阶段 1 启动时限时验证 Slint 视频合成、弹幕覆盖、长列表、富文本和 IME（无障碍已按 §1.2 移出范围）。未通过仅阻断 Phase 2 Slint 完整替换；Phase 1 Flutter + Rust Core 仍可独立发布。

## 1. 背景和现状

PiliPlus 是 Flutter 第三方 Bilibili 客户端。立项时的 `pubspec.yaml`（本仓库已随 #454 删除，见 `v0.1.0:pubspec.yaml`）包含 `media_kit`、`dio`、`protobuf`、`hive_ce`、`get` 等依赖，且对 `media_kit` 等采用 Git override；因此播放器路径不能仅依据上游标准插件行为推断。首个交付应锁定 upstream commit 和依赖版本，并绘制真实依赖图。

### 1.1 目标

1. 以 Rust 共享业务核心覆盖五个平台，UI 和平台细节不侵入 Core。
2. **保留功能和数据兼容性**，迁移期间保持可用的 Flutter 版本。
3. 第二阶段采用 Slint 声明式 UI，形成一套跨平台设计和组件体系。
4. 平台硬解、系统音频/画中画、窗口能力通过可替换适配器实现，不追求所有依赖都为纯 Rust。
5. 建立可重复的功能、兼容性、性能测试与 CI 构建链路。

### 1.2 非目标

- 不做 Web/WASM、不实现网页服务端。
- 不自研 H.264/HEVC/AV1 解码器，不以纯 Rust 取代平台硬件解码。
- 不在第一阶段重写完整 UI、动画和播放渲染。
- 不以 Rust 代码行占比作为成功指标。
- 不承诺规避 iOS 侧载签名有效期、第三方 API 授权或平台审核要求。
- **不适配无障碍**（读屏的名字/角色/朗读与焦点语义：TalkBack、VoiceOver、UIA）。
  2026-11-28 仓库所有者决定：所有功能一律不做，Slint 阶段也不做。这是范围取舍，
  不是技术结论——#10 实测 Windows 与 macOS 这一侧是通的，Android 则是 Slint 后端
  根本没接。**键盘焦点、Tab 轮转与中文 IME 上屏不在此列**，它们是输入，照常要做、
  照常是门槛。既有上游代码里的 `Semantics` 等调用不动（无谓改动会变成同步冲突点）。

### 1.3 边界与假设

- 优先保留 PiliPlus 功能而非界面完全一致；对每项差异记录验收。
- 开发基线：macOS Apple Silicon 开发主机；Android 实机、iPhone、Windows/Linux 验证环境需在里程碑前明确。
- 因上游经常更新，迁移以**固定 commit**为基线，后续通过显式同步窗口合并必要修复。
- GPL-3.0 相关义务须纳入发布前法律/许可证检查，复用代码和资源时保留来源声明。

## 2. 目标架构

```text
Stage 1                               Stage 2/3
┌────────────────────┐                ┌────────────────────┐
│ Flutter UI          │                │ Slint UI            │
│ 现有 Flutter Player │                │ 页面/组件/主题      │
└──────────┬─────────┘                └──────────┬─────────┘
           │ flutter_rust_bridge                 │ Rust callbacks / models
           ▼                                     ▼
┌─────────────────────────────────────────────────────────┐
│ Rust Application / Domain                               │
│ UseCases | Repositories | PlayerController | Events     │
├─────────────────────────────────────────────────────────┤
│ API / Auth / Models / Danmaku / Download / Cache / DB   │
├─────────────────────────────────────────────────────────┤
│ Ports: Http | Storage | Clock | Player | SecureStore    │
└────────────────────────────┬────────────────────────────┘
                             │ platform adapters
              ┌──────────────┼────────────────┐
              ▼              ▼                ▼
         iOS/Android     macOS/Win/Linux   Test adapters
         AVPlayer/Media3      libmpv        fake/in-memory
```

### 2.1 分层职责

| 层 | 内容 | 禁止依赖 |
|---|---|---|
| `domain` | 业务实体、规则、错误、UseCase、Repository Trait | Flutter/Slint、特定平台 SDK |
| `data` | HTTP、序列化、API DTO、会话、数据库、缓存 | UI 组件 |
| `application` | 页面所需聚合查询、任务取消、并发和事件流 | Flutter Widget/Slint 具体类型 |
| `ui_slint` | Slint 页面、主题、输入事件、可访问性 | API 底层细节 |
| `platform-*` | 视频、Keychain/Keystore、文件、分享、通知、窗口 | 业务页面结构 |

（阶段 1 另有一层 `bridge_flutter`：Rust API 转 Dart、事件订阅、生命周期管理。已随 #454 删除。）

### 2.2 设计约束

- Core 对外暴露**粗粒度异步 API**，避免每帧/每条弹幕跨 FFI；高频数据经批处理或原生共享结构传递。
- 事件需携带 `request_id`/`generation`，路由切换、Seek、搜索输入改变时支持取消和丢弃过期结果。
- Core 的错误统一映射为机器可识别的错误码、用户提示与诊断字段；日志中不得包含 Cookie/Token。
- **凭据：Rust 不保存，但可以经过。** 常态是 Cookie / `access_key` / `csrf`
  由宿主按请求传入、用完即弃（Rust 侧无静态变量、无缓存、无磁盘写入）。
  登录流程是唯一的例外方向——它是凭据的**产生地**，接口的响应体本身就是
  token 与 Cookie，必然经由 Rust 解析后交回宿主存储。该片的边界是：
  (1) 仍然不保存；(2) 凭据字段一律由 `bili_domain::redact::Redacted` 包裹，
  解包点集中在一处、便于 review；(3) 明文密码只作为函数参数存在，不进任何
  结构体，加密后即随栈帧消失（见 `bili-api/src/login.rs` 模块文档、issue #65）。
- 网络和存储的所有平台差异封装为 trait 或平台 Adapter。
- 用户数据迁移必须可回滚，避免一次性删除旧数据库或缓存。

直播消息长连接的具体约定见 [ADR-014](adr/ADR-014-live-message-session.md)：
Rust 维护可取消会话、有界消息队列和 typed 事件，宿主每约 100ms 批量取数，
通过 `session_id` / `generation` 丢弃过期结果；token、历史预取和醒目留言
同属该网络边界，宿主不解析协议。

图片上传见 [ADR-015](adr/ADR-015-uploads.md)，取消沿用的是同一套形状：
`begin` 同步返回 id，宿主拿着它 `await` 或 `cancel`，连接未建立也能取消。
文件由宿主给**真实路径**、Rust 流式读进 multipart 体——让宿主先读成字节
会在跨 FFI 之前就把十几 MB 装进内存，流式也就无从谈起。

### 2.3 宿主可替换：逻辑归属的判据

Stage 2 把 Flutter 换成了 Slint（以后也可能是别的跨平台框架）；**Rust 这一层
不换**。因此迁移时判断一段逻辑该放哪边，标准不是「它算不算展示规则」，
而是：

> 换掉宿主框架时，这段代码要不要重写一遍？要，就说明它放错地方了。

据此：

- **下沉 Rust**：排序与过滤规则、档位/名称的回退链与查表、候选 URL 顺序与
  CDN 选路、重试与降级分支、去重与合并、选流/选码算法——以及任何「协议
  没规定、但两端必须一致」的决定。
- **留在宿主**：字符串字面量与 i18n 文案、Widget/布局/手势、平台 API
  （本地存储、权限、通知、播放后端 SDK）。
- **导出面保持语言中立**：纯数据结构 + 明确的函数，不把宿主语言的习惯
  （sealed 层级、extension、可变模型）泄进 Rust 的导出签名。这条最早是对 FRB
  导出面说的，FRB 随 #454 删除后照样约束 Slint 宿主调用的 Rust 接口。

这条约束是 §2.1 表中「`application` 禁止依赖 Flutter Widget/Slint 具体
类型」的推论，但实践中更常见的违反方式不是依赖了 UI 类型，而是**把算法
留在宿主侧**——迁完一条路径后，宿主里仍躺着一份只有它自己知道的规则。

例外（留在宿主更划算，典型是一张十来行的静态枚举表）允许存在，但必须在
代码注释里写明「为什么留」与「随哪个切片删」，并在对应 issue 留一条。

## 3. 推荐技术栈

| 关注点 | 阶段 1 | 阶段 2/3 | 决策说明 |
|---|---|---|---|
| UI | Flutter 原界面 | Slint | 迁移中同时保留两种 Shell |
| Dart/Rust 桥接 | flutter_rust_bridge v2（固定版本） | 移除 | 仅属于 Stage 1 |
| Rust runtime | Tokio | Tokio | 移动端需处理初始化、后台任务和线程生命周期 |
| HTTP | reqwest + rustls（需审查 API 要求） | 不变 | 定义超时、重试、代理、压缩和 Cookie 策略 |
| 序列化 | serde、serde_json、prost、quick-xml | 不变 | Protobuf schema 版本化 |
| DB | SQLite（rusqlite/sqlx 二选一） | 不变 | 建议先用 rusqlite 封装同步 I/O 工作线程 |
| Secret | iOS Keychain / Android Keystore 适配层 | 不变 | 非敏感设置可在 SQLite/配置文件 |
| 缓存 | 文件存储 + SQLite 索引 + LRU | 不变 | 明确配额和清理策略 |
| 视频 | 保留定制 media-kit/libmpv | 优先验证五端 libmpv；原生 AVPlayer/Media3 作为备选 | ADR-004 以 DASH/硬解/PiP/后台播放实测决定 |
| 弹幕 | Rust 解析/调度，Flutter 呈现 | Slint/GPU Overlay | 跨 FFI 采用批处理 |
| 图片 | 保持 Flutter 图片链路 | image crate + 系统/GPU 解码评估 | 避免全尺寸解码和重复缓存 |
| 诊断 | tracing、统一错误码 | tracing + 崩溃/性能采样 | 自建服务为可选项 |
| CI | cargo fmt/clippy/test + Flutter build | Slint 五平台构建与测试 | 构建成功不等于真机通过 |

## 4. Rust Workspace 初始结构

```text
PiliPlus-Rust/
├── upstream/                  # 可选：固定基线或 Git submodule
├── app-slint/                 # 阶段2独立壳，不在Stage1过早全量开发
├── rust/
│   ├── Cargo.toml
│   └── crates/
│       ├── bili-domain/       # 纯业务实体与 Traits
│       ├── bili-api/          # REST/协议、DTO、网络访问
│       ├── bili-auth/         # 登录状态、Cookie/凭证接口
│       ├── bili-core/         # UseCase、Application Service
│       ├── bili-danmaku/      # 解码、索引、过滤、调度
│       ├── bili-storage/      # DB、下载索引、缓存
│       ├── bili-download/     # 下载任务、续传和资源管理
│       ├── bili-player/       # 播放控制抽象和事件
│       ├── bili-platform/     # 文件、安全存储、系统能力traits
│       ├── player-interp/     # GPU 插帧层（#211），不依赖 mpv 与 UI 框架，已接入 app-slint（#219）
│       ├── virtual-list/      # 列表虚拟化的位置计算与槽位回收（#935），不依赖 UI 框架，已接入 app-slint
│       ├── cast-dlna/         # 投屏 DLNA 客户端（#390），不认识 bilibili，已建立
│       ├── player-mpv/        # 桌面适配
│       ├── player-apple/      # AVPlayer FFI 适配
│       └── player-android/    # JNI/Media3 适配
├── tests/fixtures/            # 脱敏的网络协议样本
├── benchmarks/
├── docs/adr/                  # Architecture Decision Records
└── .github/workflows/
```

注：阶段 1 无需一次性创建所有 crates；按功能边界逐个加入。拆分的原则是**可独立测试和可替换**，而不是目录越多越好。上图原有阶段 1 的 `app-flutter/` 壳与 `bridge-flutter/`（FRB 对外接口），已随 #454 删除，图中不再列出。

实际落地与上表的偏离（更新于 2026-11-13）：

- 2026-11-13 时存在的 crate 是 `bili-domain` / `bili-api` / `bili-protocol` / `bili-core` /
  `bili-danmaku` / `bili-grpc` / `bridge_flutter` 七个；此后加了 `cast-dlna`、`player-interp`、
  `bili-store`，`bridge_flutter` 则随 #454 删除（2026-12-08 现存九个）。`bili-protocol` 不在上表里，是 Review
  后按 §16.7 从 `bili-api` 里拆出来的——易变协议与稳定数据层的改动频率差一个
  量级。
- **弹幕解码没有放进 `bili-danmaku`**：`DmSegMobileReply` 的解码落在 `bili-api`
  （data 层的协议解码），实体落在 `bili-domain`。让一个 protobuf 解码器自己
  占一层没有意义，它与视频详情、取流的解析是同一类工作。
- `bili-danmaku`（issue #42，2026-11-11 落地）只装**引擎**：标记自己、合并、
  过滤、分桶，以及按会话缓存分桶结果。分界线是「换一种弹幕协议，本 crate
  不用改」——这才是上表所说「解码、索引、过滤、调度」里真正独立于协议的
  部分。跨 FFI 的形状（Rust 持有分桶结果，宿主每 100ms 取一桶；当时的宿主是 Dart）与正则不
  等价时的处理见 [ADR-010](adr/ADR-010-danmaku-engine-ffi-and-regex.md)。
  #380（2026-11-30）补上**调度**：`bili_danmaku::layout` 按 canvas_danmaku
  的规则做轨道排布（进哪一轨、速度、何时移除），供 Slint 宿主使用；当时的 Flutter
  宿主仍用 canvas_danmaku 渲染（已随 #454 删除）。时钟用视频进度而非墙钟，两处差异写在模块文档里。文字宽度起初在排版前
  按字符估算，估窄时同轨弹幕会叠（#866）；现在宿主用画弹幕的同一套 Parley 排版
  量出真实宽度再交给 `layout`，量不出时才按字符估，并在同轨前后两条之间留一小段间距。
- **`cast-dlna`（2026-11-30，#390）** 是投屏的 DLNA 客户端：SSDP 发现（20 秒
  一轮、宿主轮询快照）、设备描述解析（含乐播 `controlURL` 兼容）、AVTransport
  的设地址 / 播放 / 暂停 / 停止 / 跳转与查进度 / 状态。属 infrastructure
  层的局域网适配器，**刻意不依赖 bili-***：投送的地址由调用方取好再交进来
  （TV 取流在 `bili_api::tv_play_url`）。不并进 `bili-api`，是因为那边是
  「B 站接口的数据层」，DLNA 换一个站点也不用动；不并进 `bili-core`，是因为
  它要套接字与 HTTP，而 bili-core 是纯逻辑。Slint 直接 path 依赖（Flutter 曾经
  `bridge_flutter::api::cast` 调用，已随 #454 删除）。Android 的本地网络权限仍由宿主申请。
- **`bili-store`（2026-12-01，#407）** 承担上表 `bili-storage` 里「凭据」那一块：
  账号与 buvid 的磁盘格式、原子落盘、坏文件留底、从 Flutter 导出文件导入（Flutter 删除后仍保留，现在是关于页的账号 / 设置备份格式；读 Hive 数据的迁移已随 #454 删除），
  当时两个宿主共用；账号模型与槽位规则仍在 `bili_domain::account`（#406）。存储
  方式（明文 JSON / 系统安全存储）与 Flutter 是否改接见
  [ADR-005](adr/ADR-005-credential-storage.md)（待所有者选定）；在那之前是
  0600 权限的明文 JSON，只有 Slint 宿主在用。上表的 `bili-auth` 没有单独建。

- **`app-slint/`（2026-11-28，#335）已建立**，在仓库根、**不进 `rust/`
  workspace**：那边的 CI 要交叉编译 Android / iOS，带上 Slint 的窗口与渲染
  依赖会拖慢所有作业。它以 path 依赖调 `bili-api` / `bili-core` /
  `bili-domain`，当时与 `bridge_flutter` 平级（后者已随 #454 删除）；CI 是单独的 `app-slint.yml`
  （fmt / clippy / test，Linux），已并入回归门。首页六个标签都已迁移：直播（#342）、推荐（#336）、热门（#335）、分区（#340）与番剧 / 影视（#343）。热门顶部的「每周必看」「入站必刷」两个二级页见 #359：这两条接口要「装成网页」的请求头在 `bili_api::defaults::with_web_page_headers`，默认期号在 `bili_domain::video_feed::latest_series_number`；二级页先用一层简单的叠页，返回栈随模块 0（#347）。模块 2 的搜索页见 #362；宿主的本地存储（RFC §7.2 模块 0「设置的存储」）随它落地为 `app-slint/src/store.rs`：一个 JSON 文件，保存宿主状态和设置；不与 Flutter 的 Hive 共用。#451 曾在 Slint 首次启动时只读旧 Hive，将设置与本地数据并入它、将账号并入 `bili_store` 的凭据文件；这项迁移已随 #454 删除，不考虑从 0.1.0 升级。模块 3 的详情页骨架见 #369：卡片带 BV 号（哪些卡能进视频页由 `FeedVideoItem::video_bvid` / `RcmdItem::video_bvid` 判），完整日期与简介拼接在 `bili_core::display_format`；模块 0 欠的返回栈随它落地为 `app-slint/src/nav.rs`（栈在 Rust，二级页记页号、详情页记 BV 号），取代原先写死在 `app.slint` 的「结果页回搜索页、其余回首页」。两者在详情页汇合见 #373：播放器全窗口唯一，不放进滚动区，而是叠在当前播放区占位上跟着走、全屏时铺满；开播 / 换片 / 停播由 `detail.rs` 按 `(bvid, cid)` 决定，离开详情页由返回栈通知停播。列表加载失败或首屏为空时的自动重试见 #376：次数、间隔和哪些错误不重试在 `bili_domain::list_retry`，Flutter 当时由 `CommonListController` 统一接入，Slint 由 `app-slint/src/retry.rs` 包住各页取数。首页 / 搜索回归（#375）找出的差异见 #378：搜索框里的视频链接与 BV / av 号由 `bili_protocol::bvid::video_bvid_from_input` 识别后直接进详情页（Flutter 只认 bilibili.com 链接），推荐刷新保留旧卡沿用 `bili_domain::video_rcmd::keep_last_count`。模块 3 的播放器见 #370：`app-slint/src/player/` 是 ADR-003 `PlayerPort` 的 libmpv 适配器（`NativeMpvAdapter`，由 `spikes/slint-mpv` 收来，运行期 dlopen，查找顺序 `KILIKILI_MPV_LIB` → 平台默认名），Windows / Linux 自 #784 起在独立共享 GL 上下文中把 mpv 画进有界纹理池，再作为 `Image` 交给 Slint（最终上屏仍依赖 UI）（Apple 自 #784 起在独立线程上画 IOSurface，交给 Slint Metal 或系统图层，见 ADR-017）（不再像 spike 那样画进整个窗口的 framebuffer），所以能嵌进页面的任意一块区域；取流与补档在 `bili_api::client::fetch_play_url_supplemented`，选清晰度 / 编码 / 音轨 / CDN 与清晰度菜单在 `bili_core::play_plan`（默认偏好与 Flutter 桌面一致），拉流请求头在 `bili_api::defaults::media_headers`。先做未登录；移动端胶水、弹幕层、续播与历史上报不在这一单。
  - 宿主要的查表一律放 Rust，由宿主各自读（下面写的 Flutter / FRB 读法是迁移期的，已随 #454 删除）：分区页的分区表（名称、`rid` /
    `season_type`、PGC 排行榜走哪条接口）在 `bili_domain::rank_zone`，Flutter
    经 FRB 同步函数 `rank_zones()` 读，原先的 `RankType` 枚举已删。番剧 / 影视两个标签按标签分的
    取值（`index_type`、追番列表的 `type`、有没有时间表）与番剧、国创两条时间表的
    合并规则在 `bili_domain::pgc_home`，Flutter 经 `pgc_home_tab_info()` 与
    `fetch_pgc_home_timeline()` 读（#343）。
  - Slint 宿主没有 Dart 可问的默认值放 `bili_api::defaults`（未登录请求的
    base url、UA、referer、超时与匿名请求头，App 端公开 appkey，匿名设备标识
    `spi` 的解析；#342 起还有直播主机、App 端版本号 / UA / `statistics` 与
    未登录直播身份 `anonymous_live_identity`，以及 App 端设备 buvid 的生成规则
    `app_buvid`）；不放 `bili-protocol`，因为那边
    改常量要升 `PROTOCOL_VERSION`（ADR-008），而这些是「请求怎么发」的默认值。
  - 列表卡片的文字规则放 `bili_core::display_format`（计数「万/亿」、时长、
    相对日期）与 `bili_core::image_url`（缩略图后缀、http→https）。迁移期
    Flutter 仍用 Dart 那几份，已随 #454 删除。
  - App 端接口的 `buvid` 头用本地生成的设备 buvid（同基线
    `LoginUtils.generateBuvid`），**不借**网页端 spi 给的 `buvid3`：后者在
    直播分区二级列表上会被风控 `-352`，而首页推荐不会（#342 实测）。
  - 列表「到底」的判断凡是由接口字段决定的（直播的 `has_more` / `count`），
    放 `bili_domain::live::live_feed_reached_end`，宿主的分页状态机只认空页。
- `bili-grpc`（#133 / ADR-012）仅放按消息依赖闭包生成的 prost 类型，不直接导出给
  宿主。生成器是独立开发工具，普通构建不运行它、不需要 protoc；描述符输入自 #454 起是冻结的
  `tool/proto-generator/inputs/bilibili.fds.pb`（原先从 `lib/grpc/bilibili/**/*.pbjson.dart` 读）。首批只覆盖
  metadata 和弹幕/字幕请求；已有两个手写响应解码器继续保留。gRPC 帧、状态头
  与二进制 POST 在 `bili-api`，协议设备常量在 `bili-protocol`。

## 5. 第一阶段：Flutter → Rust Core（P0）

### 5.1 交付目标

- Flutter UI 与原有播放器行为保持一致；业务 API 和数据处理逐步由 Rust 接管。
- Core 不依赖 Flutter 类型；基于同一组测试可以在不启动 Flutter 的情况下运行。
- Rust 模块功能开关允许回退到 Dart 实现，避免出现不可定位的大范围回归。
- 提前执行播放器/Slint 技术 Spike，为阶段 2 设置 Go/No-Go 门槛。

### 5.2 任务拆解（推荐顺序）

| ID | 工作包 | 交付物 | 必过验收 |
|---|---|---|---|
| P1-00 | 基线审计 | upstream commit、页面/功能矩阵、依赖图、数据目录清单 | 可复现原版构建和基础流程 |
| P1-01 | Workspace、Player Port、日志、CI、FRB | 播放时钟、事件、状态契约 | P1-04/P1-05 前批准 Player Port，桥接测试通过 |
| P1-02 | Domain / DTO / API | 统一实体、API Client、fixture 测试 | API 对照数据一致、异常可恢复 |
| P1-03 | 搜索/首页/详情 | Flutter 页面通过 Rust UseCase 加载 | UI 行为和加载状态无明显退化 |
| P1-04 | 播放资源解析 | 视频清晰度、DASH 音视频 URL、签名/请求头处理 | 现有播放器可成功使用 Rust 返回的数据 |
| P1-05 | 弹幕引擎 | Protobuf/XML 解码、过滤、时间线、调度 | 同样 fixture 的过滤/排序结果与基线一致 |
| P1-06 | 认证/用户数据 | Dart Hive 导出、Rust SQLite 导入、会话、历史、收藏 | 中间格式与升级/回滚/幂等校验通过 |
| P1-07 | 存储/缓存/下载 | DASH 分轨合并、URLSession/WorkManager 后台适配、配额 | 下载中断恢复、后台任务和回滚通过 |
| P1-08 | 收尾/替换 Dart Service | 文档、跨平台测试、兼容性报告 | 核心业务通过 Rust 运行且 Flutter 版本稳定 |

### 5.3 对齐旧行为的策略

- `golden fixtures`：对 API 响应脱敏并固定，Rust 与 Dart 使用同一输入数据校验规范化输出。
- ~~`shadow mode`~~：早期仅对非敏感只读功能同时执行 Dart/Rust 解析并比对，结果仍用 Dart 显示；禁止对写操作重复执行。**已于 2026-11-23 删除**，见下方修订。
- `feature flags`：按功能、按平台切换实现；发生故障可降级回 Dart。
- `upgrade tests`：复制旧版用户数据，验证首次启动、数据库迁移、登录状态、下载任务和缓存兼容性。
- 重要外部 API 的变化通过协议适配层修复，避免污染 Domain。

> **2026-11-11 修订（[ADR-011](adr/ADR-011-typed-ffi-direct.md) 决策四、
> 决策五）**：上面的 `shadow mode` 与 `feature flags` 只适用于**早期那七条
> JSON 往返路径**（videoDetail、playurl、danmaku、dmView、subtitle、
> searchSuggest、mediaSelect）。业务层其余接口改为 **typed 结构直连**：迁一条
> 路径就连同 Dart 原实现一起删，**不加 `rust.*` 开关、没有降级分支**，因而
> 也没有可比对的第二份实现。这些路径的对照物只剩两样——Rust 侧的冻结
> golden 快照，以及迁移当次的一次性 parity 测试（把迁移前的 `fromJson`
> 逐行转写进测试文件）。代价是失去运行时兜底，补偿措施是
> [QA-001 §2.1](../qa/RELEASE-VALIDATION.md) 的真机待确认项清单与 Phase 2
> 的统一回归。取流（playurl）那条的 typed 化单独跟踪在 issue #79。

> **2026-11-23 修订（issue #24）**：`shadow mode` 的**运行时比对已经删除**。
> 它只在 videoDetail 一条路径上存在过，而决策五的一次性 parity 在所有维度
> 上都更强——在 CI 里跑、覆盖确定、可重复、零线上成本；shadow 要等真机碰上
> 差异才显形，还得先解脱敏与采样两道难题（#24 原本要的就是这个）。给一个
> 已被取代的机制建上报通道，是在往要删的东西上投入。
>
> **留下来的是 `video_detail_normalize.dart`**：它仍是 fixture 生成器
> （`tool/fixture-gen/video_detail_fixture.dart`）与 parity 测试的 oracle。
> 删掉的只是「运行时拿两份实现对一遍」这一层，不是对照本身。
>
> **2026-12-08 补记（#454）**：这两个 Dart 文件随 Flutter 一起删了（见
> `v0.1.0:lib/services/rust/video_detail_normalize.dart`、`v0.1.0:tool/fixture-gen/video_detail_fixture.dart`）。
> 留下的对照物是 Rust 侧冻结的 golden 快照（`rust/crates/bili-api/tests/video_detail_golden.rs`），
> 不再重新生成。

### 5.4 阶段 1 定义完成（DoD）

1. 按已审计的范围完成核心业务模块 Rust 化；剩余 Dart 仅承担 UI、播放渲染、平台桥接及有记录的遗留功能。
2. 核心 Rust 单测、集成测试、Flutter 回归通过；无阻断性崩溃/数据损坏。
3. 重要流程：首页→详情→播放→弹幕；登录→收藏/历史；搜索；网络断连恢复。
4. 核心 Rust Crates 独立测试；Dart Widget 不存在于 Core。
5. 迁移数据及升级/回滚路径已通过演练。
6. 至少完成 macOS + iOS/Android 的最小播放集成测试；Windows/Linux 构建和后续实测计划明确。
7. 完成下述阶段 2 视频 Spike 并形成书面决策。

## 6. M0 限时执行：Slint 视频与 UI 可行性 Spike（仅阻断 Phase 2）

> 这不是提前开展阶段 2 全量 UI 开发，而是低成本排除最关键的技术风险。

制作独立 Slint 窗口验证视频、弹幕、控制与全屏；同时验证长列表虚拟化、富文本/表情、IME、辅助功能和移动端生命周期。M0 留存测试证据，M4 评审 Phase 2 的 Go/No-Go。

**分别验证：**

- macOS：Slint 与 libmpv 视频输出如何同窗合成、是否支持硬解、弹幕层级与 HiDPI。
- Android：优先 Slint + libmpv 视频表面/触摸分发；Media3 SurfaceView/TextureView 作为备选，避免每帧 CPU RGBA 拷贝。
- iOS：优先验证 Slint + libmpv 合成、旋转、安全区、后台音频/画中画；AVPlayerLayer 为备选。（合成、后台音频、画中画已由 SPIKE-004 验证；旋转与安全区 SPIKE-004 未做，#449 已在正式宿主里接上（winit 视图控制器 + iOS 16 转屏请求），真机待验，见 RELEASE-VALIDATION SL26 / SL27。AVPlayer 备选实测时用的不是 AVPlayerLayer，而是 `AVPlayerItemVideoOutput` → 与 mpv 同一条零拷贝导入，以便叠加弹幕。）
- Windows/Linux：窗口句柄、GPU 后端、视频表面、打包依赖；不能因为 macOS 通过就视为完成。

**决策门槛**：若硬解、弹幕覆盖、全屏/输入、富文本、IME 或长列表不达标，则 Phase 2 No-Go；Phase 1 Flutter + Rust Core 保持独立可发布，并评估替代方案。

## 7. 第二阶段：Slint UI 替换 Flutter（P1）

### 7.1 架构目标

- 建立 `app-slint`，直接调用 `bili-core` / `bili-player`。
- 页面样式和 UI 状态均在 Slint Shell；网络请求、会话管理、业务数据和播放状态仍在 Rust Core。
- 使用单一设计系统：颜色、字号、间距、列表项、对话框、触摸目标、深色模式、响应式窗口。
- 五个平台共享页面结构，但允许触屏和桌面交互规则差异（鼠标悬停、快捷键、手势、窗口行为）。

### 7.2 迁移顺序：按模块，一个模块做完再做下一个

2026-11-28 仓库所有者决定：不再等 Phase 1 全部做完，**直接按页面模块迁到 Slint**。
整个 app 分成 12 个模块（行数是 `v0.1.0:lib/pages/` 下对应目录的 Dart 行数，量级参考）：

| # | 模块 | 对应的 Flutter 页面 | 规模 | 依赖 |
|---|---|---|---|---|
| 0 | 基础设施 | `app-slint` 工程、主题与设计系统、导航框架（底栏/侧栏、返回栈）、图片加载与缓存、通用列表（网格、加载/错误/空态、刷新、到底加载）、设置的存储（Rust） | 新写，对应 `common/` ~4.1k | — |
| 1 | 首页 | home、rcmd、hot、rank、live（列表）、pgc（番剧/影视）、每周必看、入站必刷 | ~3.7k | 0 |
| 2 | 搜索 | search、search_panel、search_result、search_trending 等 | ~3.6k | 0 |
| 3 | 视频详情与播放 | video、选集、弹幕、空降助手、评论、分享、投屏 | ~25k | 0、ADR-004 |
| 4 | 账号 | login、登录设备、各类日志；凭据从 Hive 迁到 Rust（§16.3） | ~2k | 0 |
| 5 | 我的 | mine、历史、稍后再看、收藏、关注/粉丝、订阅、黑名单、我的评论 | ~9k | 4 |
| 6 | UP 主空间 | member* | ~8k | 0（部分要 4） |
| 7 | 动态 | dynamics*、专栏、表情 | ~11k | 4 |
| 8 | 消息与私信 | msg_feed_top、whisper*、联系人 | ~4k | 4 |
| 9 | 直播间 | live_room、分区、直播搜索、直播弹幕屏蔽 | ~6k | 3 的播放器 |
| 10 | 设置 | setting、关于、WebDAV、日志 | ~9k | 0 |
| 11 | 下载、音频与其他 | download、audio、music、webview、赛事等 | ~6k | 3 |

顺序就是编号顺序。理由：

- 0→3 做完，「打开、刷首页、搜索、看视频」这条主路径就通了，而且全程不需要登录。
- 4 解锁一切需要登录的功能，所以排在 5–8 前面。
- 设置**界面**放到 10：前面的模块先用默认值；设置的**存储**在 0 里先建好，各模块往里加自己的项。

每个模块内部的做法相同：

1. 该模块还在 Dart 里的逻辑先下沉到 Rust（AGENTS.md §2）。~~Flutter 同时改接~~：2026-12-04 起 Flutter 冻结（#582），只下沉、只接 Slint，`lib/` 不再改动；`lib/` 已随 #454 删除。
2. 写 Slint 页面。宿主只做展示与平台调用；排序、过滤、阈值、格式化一律在 Rust。
3. 迁移时对照 Flutter 原实现（`git show v0.1.0:lib/...`）检查代码逻辑，并确认编译通过；不按每个 issue 做人工功能验证，也不以模块人工回归通过作为开始下一个模块的前置条件。已知差异与未验证路径记入对应 issue / PR，仓库所有者后续统一做人工回归；发版前做全量回归。

模块与 issue 的对应见各模块的 EPIC（标题以「模块 N：」开头）。下面这些横切项不单列模块，
随首个需要它的模块做：Android / iOS 的触控、IME、安全区域、系统返回键、后台恢复（模块 0 先做桌面，
移动端随模块 3 的播放器一起）；桌面快捷键与窗口管理（模块 0，#347 已做）；深色模式（模块 0，#347 已做）。

### 7.3 五端播放器策略

| 平台 | 目标播放后端 | 关键问题 |
|---|---|---|
| iOS | libmpv（ADR-004）；AVPlayer 为 GLES 被移除时的退路 | ~~DASH 音视频分轨、必要请求头、硬解、PiP、合成覆盖~~ 合成/硬解/PiP/后台音频已实测（SPIKE-004）；HEVC/AV1/DV 待测 |
| Android | libmpv（ADR-004）；Media3 为退路，启用即换宿主形态 | ~~DASH/分轨、Surface 生命周期、HDR、后台音频、PiP~~ 已实测（SPIKE-002），HDR 待测 |
| macOS | libmpv（候选） | Video surface、硬解、全屏、HiDPI、沙盒签名 |
| Windows | libmpv（候选） | GPU 视频输出、DPI、DLL 分发、驱动兼容 |
| Linux | libmpv（候选） | Wayland/X11、视频输出、系统库兼容 |

**注意**：Bilibili 视频可能提供分离音视频 DASH 资源；AVPlayer/Media3 是否能使用相同清单/封装，需用真实、合法可访问的样本验证。必要时对不同平台使用适配后的 Manifest/资源描述，不能仅用单 URL 接口硬编码。

### 7.3a Flutter 冻结（2026-12-04，#582）

仓库所有者决定：Slint 迁移基本完成后，**Flutter 立即冻结，不再写任何 Dart 代码**；删除仍按模块 12（#455）放在 Slint 正式版发布之后（#454）。（删除时点后来改了，见 §7.3b。）

- 理由：冻结前每个下沉单都要多改一份 Dart、重跑 FRB 生成，这份双端成本在 Flutter 被删前没有收益。
- 做法：`bridge_flutter` 移出 cargo workspace；`ci.yml` 去掉 Flutter 测试、Flutter APK 与四个 Flutter 打包 job；对照基准改用 GitHub Release `v0.1.0` 安装包。
- 代价：main 上的 Flutter 不保证能编；Slint 移动端正式包（#448 / #449）出来之前，移动端只有 0.1.0。0.1.0 的紧急修复从 tag `v0.1.0` 拉分支做。

### 7.3b Flutter 删除（2026-12-08，#454）

仓库所有者改为**先删 Flutter、再做 #453 的 Slint 全量回归与正式版发布**，不再等正式版发布后才删。

- 前提：五端打包已全部是 Slint（#448 Android、#449 iOS、#450 桌面三端），Flutter 在 main 上冻结后已没有任何产物依赖它。
- 删了什么：`lib/`、`test/`、`pubspec.yaml`、FRB 配置与 `rust/crates/bridge_flutter/`、`rust_builder/`、根目录 Flutter 外壳 `android/ ios/ macos/ windows/ linux/`、根目录 `assets/` 与 `shaders/`、`flutter-test.yml`，以及 `tool/` 下只为 Flutter 服务的脚本（`prepare-build.sh`、`frb-generate.sh`、`ci-apt-install.sh`、`fixture-gen/`、`navigation_profile/`、`player_port_probe/` 等）。
- 挪动：Linux 签名公钥移到 `app-slint/packaging/linux/signing-key.asc`，图标源图移到 `app-slint/packaging/icon-source.png`；proto 生成器改读冻结的描述符集 `tool/proto-generator/inputs/bilibili.fds.pb`。
- 对照：Flutter 原实现只能在 tag `v0.1.0` 看（`git show v0.1.0:lib/...`），行为对照用 Release `v0.1.0` 的安装包。首次启动迁入 Flutter 0.1.0 Hive 数据的功能（#451）一并删除：不考虑从 0.1.0 升级，0.1.0 的账号、设置与缓存不会自动带到 Slint 版；Slint 版也不再读 Flutter 版的数据目录，桌面 / iOS 的默认下载目录改为应用数据目录下的 `KiliKili/download`。
- CI：必需检查 `regression gate` 聚合 rust / proto / app-slint 三组。

### 7.4 Slint 阶段完成标准

- 五端能够启动并运行核心路径；每个平台完成实际设备/系统测试。
- 与第一阶段相比，用户数据可以升级迁移；不要求完全共用旧 Flutter 运行时存储目录。（#454 起改为不迁移 0.1.0 的数据，见 §7.3b；此条只约束 Slint 版本之间的升级。）
- 视频播放、弹幕覆盖、触摸/鼠标操作、音频焦点和前后台恢复通过专项验收。
- 安装包及版本信息齐全；正式 Slint 客户端不再依赖 Flutter 运行时（已达成：仓库里已无 Flutter，#454）。
- 无重大可访问性、输入法或多 DPI 回归。

## 8. 第三阶段：性能优化与 Bug 修复（P2）

> 性能与 Bug 修复从阶段 1 就开始实施；第三阶段仅表示集中专项优化。

### 8.1 必须有基线的指标

| 指标 | 场景 | 衡量方法 | 建议门槛 |
|---|---|---|---|
| 冷启动 | 设备重启/杀进程后至可交互 | 多次采样 p50/p95 | 不劣于基线；专项优化后再设目标 |
| 内存 | 空闲首页、长列表、1080p 视频 | RSS/PSS + GPU 指标 | 无持续增长/泄漏，比较峰值 |
| CPU | 1080p + 固定弹幕密度 | 多次稳态采样 | 不劣于基线，明确环境 |
| 帧耗时 | 首页快速滚动、视频弹幕 | p95/p99 帧耗时和丢帧 | 针对目标刷新率设预算 |
| Seek 延迟 | 同一视频、固定网络 | 点击至有效帧时间 | 不劣于基线 |
| 网络 | 弱网/断线/恢复 | 超时、重试、首帧 | 不出现无限重试/重复请求风暴 |
| 电量 | 固定亮度、音量、网络、播放时长 | 能耗工具/设备统计 | 优化前后 A/B |
| 安装体积 | Release 包 | 各平台实际产物 | 每次增量可解释 |

### 8.2 优化顺序

1. 正确性、卡死和崩溃优先；依赖数据和实测，而非理论加速比例。
2. 避免大对象跨 FFI 重复序列化；使用批处理和粗粒度接口。
3. 视频硬解与零拷贝/低拷贝路径；减少 UI 与播放器抢占 GPU。
4. 弹幕：预索引、轨道缓存、文本测量缓存、批量渲染和同步时钟。
5. 图片：按展示尺寸解码、分页预取、内存和磁盘分级缓存。
6. 列表：虚拟化、稳定 item key、减少重复布局与无意义状态通知。
7. Rust 端 profiling：`cargo flamegraph`（支持平台）、Instruments、Android Perfetto、Windows WPA 等。

## 9. CI、测试与发布矩阵

### 9.1 CI 分层

- 每个 PR：`cargo fmt --check`、`cargo clippy`、`cargo test`、协议 fixture、基础静态检查。
- 阶段 1：Flutter 单测、Widget 测试、至少 macOS/Android/iOS 构建检查。
- 阶段 2：macOS、Windows、Linux 构建；iOS/Android 构建与模拟器冒烟（能力允许时）。
- 现状（#454 后）：Flutter 相关作业已全部删除；PR 的必需检查是 `regression gate`，聚合 rust / proto / app-slint 三组。
- 每夜：跨平台集成测试、性能基准样本、依赖许可证报告。
- 发布前：真机播放与后台行为、安装包签名、断网恢复、升级路径和用户数据回归。

### 9.2 测试等级

- **Unit**：API Model/弹幕/缓存策略/时间线/错误映射，无网络。
- **Contract**：脱敏 HTTP fixtures；固定预期；覆盖协议变化。
- **Integration**：沙盒存储、数据库升级、播放器模拟器、真实 API 的受控测试。
- **E2E**：账号、首页、搜索、详情、播放、Seek、全屏、弹幕、评论与数据升级。
- **Performance**：固定机器、网络、视频样本、分辨率、弹幕密度，重复采样。

候选版本的逐项操作、判定标准、性能记录和发布前清单见
[QA-001 端到端功能矩阵](../qa/RELEASE-VALIDATION.md)。

### 9.3 平台覆盖注意

> 完整的实测能力矩阵、硬件探测证据与排除记录见 [docs/m0/VALIDATION-CAPABILITY.md](../m0/VALIDATION-CAPABILITY.md)。

编译打包全部放 GitHub Actions（上游已有五端 workflow 可继承），本机只做 CI 证明不了的事。

| 平台 | 编译 | 真机 GUI | 硬解 | 结论 |
|---|---|---|---|---|
| macOS | Actions + 本机 | ✅ 本机 | ✅ videotoolbox | 完整验收 |
| iOS | Actions | ✅ 真机 | ✅ videotoolbox | 完整验收（签名待配置） |
| Android | Actions | ✅ 真机 | ✅ mediacodec | 完整验收 |
| Windows | Actions | ✅ 家中设备 | ✅ d3d11va | 完整验收 |
| Linux | Actions | ❌ | ❌ | **best-effort** |

- **CI 证明不了核心风险**：硬解、Slint + libmpv 合成、PiP、后台音频、IME、渲染性能。CI runner 为虚拟化环境，`hwdec` 必然回落软解。性能基线（§8.1）必须固定同一台机器采样。
- **Linux 降级为 best-effort**：仅保证 Actions 编译通过 + Docker 多发行版 glibc/动态库兼容性矩阵 + Rust Core headless 单测；放弃 vaapi 硬解、Wayland/X11 合成、渲染性能与音频验收。Docker 是编译与兼容性闸门，不是验收手段——macOS 宿主下无 GPU 直通与显示输出。
- **已评估并排除**：家用 iStoreOS 软路由（x86_64、具备 `/dev/dri`），因 Celeron J1900 为 Bay Trail Gen7，仅支持 H.264 硬解，不支持 HEVC/AV1/DV，且驱动栈（i965）与现代 Linux 桌面（iHD）不一致，验证结论不可外推。
- **成本**：私有仓库 macOS runner 为 10 倍分钟倍率，需公开仓库、限制触发时机或使用 self-hosted runner。
- **Rust 进入后 CI 需补**：各端 target、NDK 配置与 `~/.cargo`、`target/` 缓存，归入 `RUST-003`。
- iOS 侧载免费签名 7 天限制独立于客户端技术架构；此项目不承诺绕过限制。

## 10. 工程管理与上线策略

### 10.1 分支与 upstream 同步

- `main`：稳定可构建。
- `feature/rust-*`：按模块迁移；小 PR。
- `spike/slint-player-*`：技术探索，未经 Review 不并入正式功能。
- `release/*`：测试发布；upstream 同步须配合回归。
- 设定 `UPSTREAM_COMMIT` 并记录 rebase/merge 策略，避免基础代码不断变化。

### 10.2 ADR 决策记录

ADR 路径：docs/architecture/adr/。每篇记录候选、测试证据、决策、后果、回退与复审条件；无证据时标记 Proposed。

| ADR | 决策范围 | 截止时点 |
|---|---|---|
| ADR-001 | Domain/Application/Data 对应 crates | M1 |
| ADR-002 | Flutter/Slint/Tokio 线程与生命周期 | M1 |
| ADR-003 | Player Port、状态归属、弹幕时钟 | P1-04/P1-05 前 |
| ADR-004 | libmpv 与 AVPlayer/Media3 比较、视频合成 | [已批准](adr/ADR-004-player-backend.md)（2026-11-24）；§6 补测已做完（#210，Windows 2026-11-28） |
| ADR-005 | Hive Dart 导出 → Rust 导入与回滚（Hive 迁移已随 #454 作废）；凭据存储方式 | [Proposed](adr/ADR-005-credential-storage.md)（#407，待所有者选定存储方式） |
| ADR-006 | DASH 分轨 mux、URLSession/WorkManager 后台下载 | P1-07 前 |
| ADR-007 | Slint 视频/列表/富文本/IME 及失败回退（无障碍已出范围，见 §1.2） | M0/M4 |
| ADR-008 | WBI、协议版本化与上游同步 | M1 |
| ADR-009 | GPL、播放器依赖和分发合规 | 发布前 |
| ADR-010 | 弹幕引擎的跨 FFI 形状；正则不等价时整条降级 | P1-05（已批准） |
| ADR-011 | typed 直连的跨 FFI 约定；旧模型删掉后拿什么做对照 | 业务层迁移期（已完成 / 被取代：FRB 桥随 #454 删除，typed 结果约定仍约束 Rust 与 Slint 宿主） |
| ADR-012 | gRPC 传输：不用 tonic，帧 + 元数据 + prost 生成 | 业务层迁移期（已提出，待批准）；挡着 S2/S5/S6/S12 |
| ADR-013 | 写操作的幂等、CSRF 与重试策略 | 写操作迁移前（已批准，决策一已实现） |

### 10.3 发布与合规

- PiliPlus 使用 GPL-3.0；若派生代码用于分发，遵守许可证、版权和对应源码义务。
- Slint 可选择 GPLv3 等官方许可路径；需结合项目发布方式确认。
- 审查视频和 API 的使用条款、账号凭据处理、日志脱敏、用户内容下载授权及各应用商店规则。
- 不嵌入硬编码账户凭据、设备私钥或不可公开的 API 秘钥。

## 11. 风险登记簿

| ID | 风险 | 概率/影响 | 缓解策略 | 阶段阻断？ |
|---|---|---|---|---|
| R1 | Slint 与原生视频表面难以合成 | 高/高 | M0 限时视频 Spike | **是（Phase 2）** |
| R2 | iOS/Android DASH、清晰度、请求头差异 | 中/高 | 单独播放器契约与真机样本 | **是** |
| R3 | 原 Flutter 的定制 media-kit 行为未摸清 | 高/中 | 固定 commit 和依赖审计 | 是（阶段1） |
| R4 | 登录/数据库迁移损坏数据 | 中/高 | 复制数据演练、双读、回滚 | **是** |
| R5 | FFI 高频调用拖慢性能 | 中/中 | 粗粒度接口、事件批处理 | 否 |
| R6 | 上游 Bilibili API 变化频繁 | 高/中 | 版本化 Protocol Adapter 和 fixtures | 否 |
| R7 | 五平台发布/签名/依赖问题 | 中/高 | 早期 CI、逐平台验收 | 是（发布） |
| R8 | GPL/平台分发条款不满足 | 中/高 | 发布前许可证与合规 Review | 是（发布） |
| R9 | ~~Slint 列表虚拟化、富文本、IME、无障碍及移动端成熟度~~ → 收敛为三条：**跨元素文本选择**（含表情参与复制）、**嵌套滚动的手势消歧**、**文本测量/自排版**。虚拟化与触控惯性在 Windows + Android 真机上都已验过，不是风险 | 高/高 | SPIKE-003 已跑 Windows、Android 真机与 macOS，三条见 `2026-11-22-flutter-patches-slint-eval.md` §2。**2026-11-28：原第四条「Android 上的无障碍」作废**——无障碍已按 §1.2 移出项目范围，它曾是四条里唯一「应用层绕不过去、只能等上游」的一条，随之 macOS 那条「`ListView` 虚拟化对无障碍不透明」也不再是风险。Flutter + Rust Core 为回退 | **是（Phase 2）** |
| R11 | ~~基线给 Flutter 框架打 34–37 个补丁，Slint 需全部重新实现~~ → 逐项评估完毕：去重后是 **26 个独立问题**（9 个 material 补丁里 8 个是框架补丁的同形复制），其中 4 个不适用、3 个 Slint 原生、12 个需自写、7 个做不到。**真正的工作量不在补丁，在它们服务的 `v0.1.0:lib/common/widgets/flutter/` 那 2.9 万行自写控件** | 高/高 | 评估见 `docs/m0/spikes/2026-11-22-flutter-patches-slint-eval.md`；要排期的清单在该文 §4 | **是（Phase 2）** |
| R12 | ~~media-kit 系插件未适配 Swift Package Manager，Flutter 将来版本会报错；该 fork 上游不会适配~~ 随 #454 删除 Flutter 作废 | 中/中 | 跟踪 Flutter SPM 强制时间点，必要时自行适配 | 否 |
| R10 | 过早追求纯 Rust 导致过度重写 | 高/中 | 以可验证价值为前提，硬解保留原生 | 否 |

## 12. 里程碑与交付物

> M0 是限时 Spike；Phase 1 发布和 Phase 2 准入分别判断，禁止将 CI 编译等同于真机验收。

| 里程碑 | 主要成果 | Go / No-Go |
|---|---|---|
| M0：基线与风险 Spike | 固定上游 commit、审计 Hive/media-kit；macOS+Android 的 Slint 视频/弹幕/长列表/IME 验证 | 产出测试报告；未通过阻断 Phase 2 而非 Phase 1 |
| M1：Rust Core 基础 | Workspace、FRB、Player Port、协议 crate、CI、线程模型 | 播放器状态所有权与时钟契约批准 |
| M2：Rust 业务迁移 | API、签名、首页、详情、DASH、弹幕 | 行为/fixture 与 Flutter 基线一致 |
| M3：Flutter + Rust Core 稳定发布 | Hive 迁移、认证、缓存、下载、恢复与回滚 | **正式可独立发布** |
| M4：Slint 首批平台 | ADR-004/007 审批；macOS+Android 播放/弹幕/UI | 实机通过，否则维持 M3 |
| M5：其余平台逐项交付 | iOS、Windows、Linux 分别验证与发布 | 各平台独立 Go/No-Go |
| M6：优化及正式版本 | CPU/内存/流畅度/崩溃/耗电对照 | 性能、稳定性与合规检查通过 |

## 13. Review 需确定的问题

1. **项目关系**：Fork PiliPlus 继续公开协作，还是独立新仓库并保留来源与许可证？
2. **第一阶段范围**：直播、下载、动态、字幕、番剧是否都要求进入 M3，还是允许按功能矩阵后移？
3. **数据库策略**：沿用原版持久化格式，还是采取一次性导入 Rust SQLite + 回滚？
4. **播放器策略**：接受移动端保留 AVPlayer/Media3 的原生桥接，还是为五端统一 mpv 承担额外集成成本？→ **已定：五端统一 mpv**，原生播放器只留退路，见 [ADR-004](adr/ADR-004-player-backend.md)（2026-11-24 批准）。
5. **Slint 失败回退**：播放器 Spike 不达标时，允许更换 UI/合成技术方案吗？
6. **支持的 OS 最低版本**：iOS、Android、macOS、Windows、Linux 发行版和架构范围要明确。
7. **交付发布**：仅 GitHub Releases 侧载，还是考虑 App Store / TestFlight / 各商店？
8. ~~**测试资源**~~：**已确定**。macOS/iOS/Android/Windows 四端均具备真机验证条件；Linux 无 GUI/GPU 环境，已决定降级为 best-effort。详见 [VALIDATION-CAPABILITY.md](../m0/VALIDATION-CAPABILITY.md)。
9. **团队/Agent 实施方式**：每个 PR 的最大范围、Review 人、自动测试及完成判断。

## 14. 第一批 Issue

已全部建为 GitHub Issues，不在本文维护副本（避免状态双写漂移）：
<https://github.com/kakakakacat/KiliKili/issues>

- **Milestones** 对应 §12 的 M0–M6
- **Labels**：`phase:P1`/`phase:P2`、`area:*`、`type:spike`/`type:blocker`/`type:chore`
- 本文与 ADR 保留**决策与证据**；**状态**一律以 Issues 为准

## 15. 参考资料（2026-11-10 检索）

- PiliPlus 官方仓库：https://github.com/bggRGjQaUbCoE/PiliPlus
- PiliPlus 当前依赖配置：https://github.com/bggRGjQaUbCoE/PiliPlus/blob/main/pubspec.yaml
- flutter_rust_bridge：https://pub.dev/packages/flutter_rust_bridge
- Slint 框架及平台：https://slint.dev/faqs
- Slint 移动端开发：https://docs.slint.dev/latest/docs/slint/guide/platforms/mobile/general/
- Slint Android：https://docs.slint.dev/latest/docs/slint/guide/platforms/mobile/android/
- Slint 许可证：https://github.com/slint-ui/slint/blob/master/LICENSE.md
- mpv：https://github.com/mpv-player/mpv
- Media3：https://developer.android.com/media/media3

---

**Review 建议**：原则上批准三阶段路线，但阶段 2 的完整 Slint 替换以视频合成 Spike 通过为前置条件；第一阶段优先交付一个可以继续使用的 Flutter + Rust 客户端，而不是过早追求所有代码全部 Rust 化。

## 16. v0.2 Review 意见与架构约束

### 16.1 Player Port 和单一播放时钟（P0）
- 阶段 1 的真实播放状态由 Dart media-kit/libmpv 拥有，阶段 2 由 Native libmpv Adapter 拥有。包括 position、duration、paused、buffering、speed、音轨以及 Seek 完成事实。
- Rust Player Orchestrator 负责播放意图、清晰度选择、业务状态、错误恢复策略、进度持久化以及对 UI 发布状态快照；不自行累计时间模拟播放器时钟。
- 播放器事件附加 sequence/generation。Flutter/Slint 消费 Rust 快照，Seek/暂停/倍速/缓冲时弹幕以真实播放器时钟重新定位。跨 FFI 使用合并/限频快照，避免每帧调用。
- P1-04 与 P1-05 开始前完成 ADR-003、Player Port 资源/音轨/事件/渲染表面/生命周期接口评审。
- 落地（2026-11-11）：其中的**清晰度选择**已在 `bili-core::media_select`
  （清晰度 / 编码 / 音质三者），基线 `VideoUtils.findTargetVideo` 在开关后面
  改调它、失败回退。跨 FFI 传的是下标而非对象——Stage 1 的取流响应仍由
  Dart 持有。对照用例两边共用一份
  （`rust/crates/bili-core/tests/fixtures/media_select/cases.json`），判据是
  跑真正 `VideoUtils` 的 `test/utils/media_select_golden_test.dart`（这份 Dart 测试已于 #79 删除；`cases.json` 仍在，由
  `rust/crates/bili-core/tests/media_select_golden.rs` 读）。

### 16.2 ADR-004：播放器后端选择（P0）
> 已据下列要求写成 [ADR-004](adr/ADR-004-player-backend.md)（2026-11-24 批准）：五端统一 libmpv，原生播放器只留退路；批准时仍缺的测量见该文 §6，补测已做完（#210）。

- libmpv 为五端统一的首选验证方案，因现有 media-kit 已与 mpv 相关；不能预设它在移动端具备完整 PiP、后台音频、硬解和 Slint 表面合成能力。
- AVPlayer 不直接支持常规分轨 DASH manifest，若用作 iOS fallback 必须评估 HLS 转换/本地代理的功能、性能和维护代价；Android Media3 作为另一个 fallback。
  - **已实测（SPIKE-004，#11）**：不需要转码也不需要本地代理。B 站 m4s 自带 sidx，读开头 32KB 即可生成字节范围寻址的 fMP4 HLS 播放列表（`EXT-X-MAP` + `EXT-X-BYTERANGE`，分片直连 CDN），0.85 秒起播、CPU 低于 mpv；直接喂 m4s 则要 46 秒。剩余风险是设 Referer 只能用私有键 `AVURLAssetHTTPHeaderFieldsKey`，以及 HEVC/AV1/DV 未覆盖。libmpv 在 iOS 上零拷贝合成、PiP、后台音频均已走通，见 [SPIKE-004-ios.md](../m0/spikes/SPIKE-004-ios.md)。
- 使用相同合法样本测量 DASH 分轨、Seek、倍速、请求头、清晰度、HDR/硬解、音画同步、弹幕叠加、CPU/GPU/内存、PiP、后台音频、包体与构建复杂度。记录设备、系统、版本与日志；据此决定。

### 16.3 Hive 数据兼容和回滚（P0）
> **已作废（#454）**：Hive 数据迁移（#451 曾在 Slint 首次启动时直接读 Hive 迁入）已随 Flutter 一并删除，不考虑从 0.1.0 升级。下列要求是当时的方案；其中「迁移前备份、幂等、坏数据不阻塞」仍适用于 Slint 版本之间的数据格式升级，凭据部分的现行做法见 [ADR-005](adr/ADR-005-credential-storage.md)。

- 不要求 Rust 直接读取 hive_ce 二进制。先由 Dart Exporter 导出版本化 JSON/SQLite 中间格式，带 schema_version、记录数量和校验信息；Rust Importer 用 SQLite 事务导入。
- 迁移前备份，迁移成功验收前不删除旧数据；必须验证重复执行幂等、失败中断、用户收藏/历史完整性和账号安全。敏感凭据优先走系统安全存储，不导出明文。
- ADR-005 必须在 P1-06 前批准。凭据部分已写成 [ADR-005](adr/ADR-005-credential-storage.md)（#407，待选定）；收藏/历史等其余数据随各自模块补进同一份 ADR。

### 16.4 DASH 下载与后台运行（P0）
- Rust 负责下载状态机、任务队列和持久化，分轨音视频下载后需 mux，评估 FFmpeg/替代实现的包体、性能与许可。
- iOS 长时间后台传输依赖 URLSession 等系统机制，Android 采用 WorkManager 或适用的前台任务策略；应用内 Tokio 不等于后台保活。
- 断点续传、任务恢复、磁盘配额、失败清理、跨进程恢复需要独立测试。ADR-006 在 P1-07 前通过。

### 16.5 Slint UI 可行性与线程模型（P0）
- M0 限时 Spike 除视频外必须包含：大列表虚拟化、评论/动态富文本与表情、中文 IME/焦点、触控、HiDPI、前后台与窗口生命周期。（辅助功能已按 §1.2 移出范围。）
- Slint UI 只在其事件循环线程被更新；Tokio 处理网络/IO/调度，使用 slint::invoke_from_event_loop 或等价消息队列切换，处理弱引用、任务取消与移动端挂起/恢复。
- 任一关键风险无法接受则 Phase 2 No-Go，M3 Flutter + Rust Core 保持正式可发布且持续维护。

### 16.6 分层与 crate 映射（P1）
- domain：bili-domain 中的实体、规则和 Ports traits。
- application：bili-core 中 UseCase、播放器意图编排、事件/快照。
- 补充（2026-11-12，issue #108）：bili-core 还放**与宿主无关的呈现算法**，
  目前是 `cover_scrim`（按封面缩略图算底部辅助信息遮罩的配色与对比度；
  #295 起标题移到封面下方，遮罩里只剩辅助信息）。它不是
  UseCase，但符合 AGENTS.md 第 2 节的判据——阈值判断与收敛算法，换掉宿主
  框架不该重写。边界是：**算颜色**在 Rust，**画渐变**在宿主；bili-core 不
  碰像素解码，输入是宿主给的一小块 RGBA。
- data：bili-api、bili-auth、bili-protocol、bili-storage 的 HTTP/认证/协议/DB Adapters。
- infrastructure：player-mpv、platform-download、secure-storage 等平台 Adapters。
- presentation：app-slint（阶段 1 还有 bridge-flutter，已随 #454 删除）；不得直接依赖具体协议实现。

### 16.7 协议变更、上游同步和平台分级（P1）
- WBI 签名、必要请求头、设备信息格式等易变协议放在单独 bili-protocol crate，使用版本化 fixtures、变更记录和独立回归测试；遵守第三方服务规则。
- 固定 UPSTREAM_COMMIT，按同步窗口审计上游 API/签名/播放器修复。先改 Rust Protocol/Adapter 与 fixture，再验证 Flutter 旧实现差异；避免只同步 Dart 修复遗漏 Rust。（#454 后本仓库已无 Dart；上游 PiliPlus 仍是 Dart，同步时读它的修复、改到 Rust。）
- Slint 首批验收目标为 **macOS + Android + Windows**（三端均具备真机与硬解验证条件），iOS 紧随其后，Linux 单独降级为 best-effort。编译成功不代表视频/IME/硬解等真实功能可用。依据见 §9.3 与 [VALIDATION-CAPABILITY.md](../m0/VALIDATION-CAPABILITY.md)。

### 16.8 Review 逐项处理结果
| Review 问题 | 结论 |
|---|---|
| Spike 阻断与 M4 排期冲突 | M0 限时 Spike，M4 审批/复核 |
| 播放器所有权断层 | 真实时间归播放器，意图与快照归 Rust |
| 移动端 AVPlayer/Media3 候选 | libmpv 优先实测，ADR-004 裁决 → 已实测，ADR-004 定为五端统一 libmpv |
| Hive 隐含迁移成本 | Dart 导出 + Rust 导入，保留回滚（#454 起不迁移，见 §16.3） |
| DASH 下载/后台任务 | mux + URLSession/WorkManager |
| Slint 长列表/富文本/IME | Phase 2 阻断风险，M3 可发布回退 |
| 线程与运行时生命周期 | Slint 事件循环单线程，Tokio 后台 |
| Crate 与分层不一致 | 增加明确映射 |
| 签名与风控协议易变 | bili-protocol 版本化 |
| 上游变更映射缺失 | UPSTREAM_COMMIT + Rust fixtures 回归 |
| 弹幕时钟不明 | 使用单一播放器事实时钟 |
| 五端同时卡验收 | macOS/Android 先行，其余单独准入 |

### 登录页的系统 WebView 边界（#410，2026-12-04）

密码 / 短信和风控判定复用 `bili-api::login`，区号数据移至
`bili-domain::dial_prefix`；短信冷却与失效边界由 Rust 纯函数决定，
宿主只提供时钟和计时器。Flutter 按 #582 冻结，后随 #454 删除。Slint 桌面宿主
默认使用 Wry 承载极验（Windows WebView2、macOS WKWebView），宿主只处理
网页 IPC、窗口生命周期与表单交互，不复制登录协议或注册回退规则。
Android / iOS 原生承载方式已在独立探针验证，完整移动宿主接入随移动端工程
建设执行；Linux 尚无 GTK WebView 承载，遇到人机验证时提示其它登录方式。
此处说明平台覆盖边界，不将未完成的平台集成视为与 Flutter 功能齐平。

### 内置网页页的平台方案（#661，2026-12-06）

内置网页页（基线 `/webview`）沿用上面的 Wry 方案：Windows / macOS 把系统
WebView 作为子窗口叠在 Slint 页面正文上，判定（地址规整、UA、B 站域名与 cookie
注入内容、导航拦截、页面脚本、下载文件名）在 `bili-domain::web_page`，宿主只管
WebView 的生命周期与摆放。Linux（Wry 需要 WebKitGTK 与 GTK 窗口，Slint 用 winit）
与 Android / iOS（Wry 只用于极验的独立 Activity，没有导航拦截与 cookie 接口）
先退回系统浏览器；之后要补内置网页，只换 `app-slint/src/web_page.rs` 里的平台
实现，判定不动。
