# 验证能力矩阵 — 五端各能验到什么程度

状态：**已实测**（硬件探测结果，非推断）
日期：2026-11-10
修订：2026-12-14 — #849 增加独立 HLS 字幕调研探针，区分空响应、有效媒体与
字幕载荷，并可选用本机 libmpv 回放；不接入 CI，不扩展产品支持，见文末。
修订：2026-12-12 — 搜索结果浮层（#831）新增 `KK_SEARCH_FILTERS=1` 出图入口，
可配合现有 `KK_SNAPSHOT` 捕获真实 Slint 静态画面；能力边界见 §2.3。
修订：2026-12-08 — **删除 Flutter**（#454）：Flutter 客户端连同只为它存在的验证能力
一并删除——`flutter-test.yml`（Dart 测试与真实 FFI）、FRB 桥与生成、`tool/prepare-build.sh`、
`tool/ci-apt-install.sh` 等，逐项见 §2.3。CI 现在只有 Rust / Protobuf / Slint 宿主三项，
五端安装包全部是 Slint。下文写 Dart 测试、bridge job、`flutter test` 的段落是删除前的
历史记录，原文件用 `git show v0.1.0:<路径>` 查看。从 Flutter 0.1.0 升级的 Hive 数据迁移
（#451）连同它的测试也一并删除，不再验证从 0.1.0 升级
修订：2026-12-06 — #449 把 iOS 打包工作流改为 Slint 宿主的 Rust staticlib +
Xcode 工程，输出未签名 IPA；CI 仅覆盖编译与打包，不代表完整宿主已通过真机验收。
2026-12-08 起正式包的 bundle ID 为 `io.github.kakacat.kilikili`，不带 `tag` 的
验证包用 `.slint`；§4「iOS 签名」随之更正。
修订：2026-11-10 — §2 / §3.1 原先把「每个 PR 自动编译」与 Docker 多发行版矩阵
写成既有保障，与仓库里的 workflow 配置不符，已按实际配置更正；§2.1 补入五端产物核查的
实测结论（Android 与 macOS 为首次构建）；§5 勾掉四条已完成项
修订：2026-11-11 — `rust.yml` 的交叉编译矩阵拆分：PR 只跑 x86_64 的 Linux/Windows，
Apple 与 Android 改为手动 dispatch（理由见 §2.1）；「成本约束」按仓库已公开的事实重写；
「Rust 进入后 CI 需补」已完成，改为记录现状
修订：2026-11-11 — `flutter-test.yml` 新增 bridge job：编出原生库、打开开关，
在 CI 里真正跨 FFI 跑一遍（§3.1 的 Dart 单测那一行改写）。在此之前桥接层从未被
执行过一次；`bili-danmaku` 已建立，§3.1 末尾那段随之更正
修订：2026-12-05 — Slint 宿主检查在 main 上也回到托管 runner、缓存只在 main 上存、
main 上不再取消运行，PR 上去掉 x86_64 Linux 交叉编译（#697，理由见 §2.2）
修订：2026-12-04 — **Flutter 冻结**（#582）：`ci.yml` 去掉 flutter（Dart 测试与
真实 FFI）、android（Flutter APK）及 ios / macos / windows / linux 四个 Flutter
打包 job，`regression gate` 只聚合 rust / proto / app-slint；`bridge_flutter` 移出
cargo workspace。下文写 Flutter CI、Flutter 打包能验到什么的段落是冻结前的历史
记录；Flutter 侧的对照基准改为 Release `v0.1.0` 安装包。五端 Slint 安装包进 CI
见 #450
修订：2026-12-06 — 桌面三端打包换成 Slint（#450）：`win_x64.yml` / `mac.yml` /
`linux_x64.yml` 改为编 `app-slint` 并随包分发 libmpv，仍只手动触发；§2 的表格
随之更新。CI 只证明「出得了包、包里东西齐」，干净机器上安装与首次播放仍要人工
修订：2026-11-28 — **PR 上的回归检查恢复**（issue #114）：`pull_request:` 触发
2026-11-27 恢复，ruleset「main regression gate」2026-11-28 改回 `active`；
§2.2 按此重写，下文凡写「每个 PR」的地方重新成立
修订：2026-11-12 — **PR 上的回归检查暂停**（issue #114）：`ci.yml` 的
`pull_request:` 触发注释掉、ruleset「main regression gate」改为 `disabled`；
§2.2 按此重写，下文凡写「每个 PR」的地方当前只在 push/定时/手动运行时成立
修订：2026-11-11 — `ci.yml` 成为统一 PR/main 入口：每次运行 Rust、Dart 基线、
真实 FFI 和 Android 产物检查；定时/按需调用五端打包工作流。下文 §2.1 保留
原先手动流程的历史说明；当前触发与发布门槛以 [QA-001](../qa/RELEASE-VALIDATION.md)
和 `ci.yml` 为准。
修订：2026-11-21 — 五端发布包签名接入 CI（#121）：Linux 的 GPG 签名与校验
已实现并在打包流程里**当场复核**，Windows / macOS 的签名与公证步骤已接好、
等证书；本文末尾新增一节记这条链在 CI 里能验到什么、必须留给人工的是什么
修订：2026-11-21 — Slint + libmpv 实验台（`spikes/slint-mpv`）落地并在 Windows
上实跑一次，本文末尾新增一节记它能验到什么、验不到什么。它**不进 CI**，
也不改动上表任何一格的结论
修订：2026-11-22 — 界面侧的实验台（`spikes/slint-ui`，#10）落地并在 Windows
上实跑，本文末尾新增一节。同样**不进 CI**，同样不改动上表任何一格
修订：2026-11-24 — Liquid Glass 的实验台（`spikes/slint-glass`，#130）落地并在
Windows 上实跑一轮：**`backdrop-blur` 在 FemtoVG 上生效**（官方文档滞后），
但**帧代价被 vsync 掩盖、量不出来**。本文末尾新增一节分「已验 / 试过没测出来 /
还没跑」三栏，并记下为什么它和前两个 spike 一样**连进 CI 都不该考虑**。
上表任何一格不变
关联：RFC-0001 §9.3 / §16.7，ADR-004

本文回答一个 RFC 里此前含糊带过的问题：五个目标平台，**哪些能做真机验收、哪些只能做编译验证、哪些根本没覆盖**。结论直接影响 M4/M5 的准入范围，以及 ADR-004 能拿到多少实测数据。

## 1. 结论矩阵

| 平台 | 编译 | 真机 GUI | 硬解 | 结论 |
|---|---|---|---|---|
| macOS | Actions + 本机 | ✅ 本机 M4 | ✅ videotoolbox | **完整验收** |
| iOS | Actions | ✅ 真机 | ✅ videotoolbox | **完整验收**（签名见 §4） |
| Android | Actions | ✅ 真机 | ✅ mediacodec | **完整验收** |
| Windows | Actions | ✅ 家中设备 | ✅ d3d11va | **完整验收** |
| Linux | Actions | ❌ | ❌ | **best-effort，见 §3** |

对应 RFC §16.7 的修订：Slint 首批验收目标从「macOS + Android」扩大为 **macOS + Android + Windows**，iOS 紧随，Linux 单独降级。

**2026-11-22 补充：Android 真机上的 Slint GUI 实验现在是脚本化的。**
`spikes/slint-ui/android-drive.sh` 从宿主机经 adb 驱动一轮完整实验并把证据
收回来（帧耗时、截图、触摸、软键盘状态、无障碍树）。两条能力边界要写清楚，
否则下次会把「没做」当成「做过了」：

- **无障碍只能抓树，不能实读。** `uiautomator dump` 导出的是
  AccessibilityNodeInfo 树，TalkBack 读的也是它，但「树里有这个节点」与
  「读屏软件念出这句话」是两件事，后者本机答不了。**2026-11-28 起这条不再是
  缺口**：项目不适配无障碍（RFC-0001 §1.2），抓树只作为「屏幕上确实有这个
  控件」的取证手段保留。
- **中文组字驱动不了。** `adb input text` 直接上屏，走的不是输入法的组字
  路径；候选栏要在屏幕上点，脚本点不了。要验这一项得有带硬件键盘的设备或
  一个测试用 IME。

## 2. 构建与验证的分工

编译打包全部放 GitHub Actions，本机只做 CI 证明不了的事。上游已配好五端 workflow，可直接继承：

| workflow | runner | 触发 | 产物 |
|---|---|---|---|
| `app-slint-android.yml` | 自托管 / `ubuntu-latest` | 手动 / 被 `build.yml` 调用 | 2026-12-04 起为 Slint 版（#448）：签名 APK；`build.yml` 按输入调用它与下面四个 |
| `ios.yml` | `macos-26` | 手动 / 被 `build.yml` 调用 | Slint Rust staticlib + Xcode；未签名 IPA（#449，真机验收待执行） |
| `mac.yml` | `macos-26` | 手动 / 被 `build.yml` 调用 | 2026-12-06 起为 Slint 版（#450）：.app + dmg，libmpv 框架随包；#967 起按芯片出两个 dmg（`KiliKili_mac_<版本>_arm64.dmg` / `_x86_64.dmg`），可执行文件与框架都只含对应架构，组装后自检架构、rpath 与框架依赖 |
| `win_x64.yml` | `windows-latest` | 手动 / 被 `build.yml` 调用 | 2026-12-06 起为 Slint 版（#450）：Inno Setup 安装包 + 便携 zip，`libmpv-2.dll` 随包 |
| `linux_x64.yml` | `ubuntu-latest` | 手动 / 被 `build.yml` 调用 | 2026-12-06 起为 Slint 版（#450）：deb / rpm 依赖系统 libmpv，AppImage / tar.gz 随包带 libmpv |
| `cheipos_arm64.yml` | 自托管 x64（交叉编译） | 手动 / 推送 `feat/cheipos-*` | Cheip OS 平板（Alpine edge，aarch64 + musl）验证包，随包带 libmpv；只证明能编译、能组包，运行效果要真机验证 |

### 2.1 五端构建不在 push / PR 上自动运行

核对于 2026-11-10。上表五个 workflow 均只有 `workflow_dispatch`（后四个另有
`workflow_call`，由 `build.yml` 按平台开关调用）。`build.yml` 的 `pull_request`
触发自上游 `3ae3955f5` 起即为注释状态，本 fork 保持原样——这是明确保留的现状，
不是遗漏：macOS runner 的 10 倍倍率见下「成本约束」，且少改上游 workflow 可以
减少同步冲突。

push / PR 上自动运行的只有两个，都**不产出任何平台产物**：

| workflow | 触发路径 | 内容 |
|---|---|---|
| `flutter-test.yml`（已随 #454 删除） | `lib/**` `test/**` `pubspec.*` `tool/prepare-build.sh` `rust/crates/bili-api/tests/fixtures/**` | `ubuntu-latest`；`tool/prepare-build.sh Linux` 打补丁后跑 `flutter test` |
| `rust.yml` | `rust/**` | `cargo fmt` / `clippy` / `test`，外加 **x86_64 Windows** 的交叉编译（x86_64 Linux 2026-12-05 去掉，#697） |

`flutter-test.yml` 把 fixture 目录也列为触发路径，是因为 Dart 侧有测试读 `rust/`
下的 golden（核对它们确实出自基线）；只改 fixture 时若不触发，唯一检查它们的
job 就跑不到。

Windows 宿主打 Flutter Android 包的本地前置检查原为
`tool/check-windows-android-env.ps1`（#232，已随 #454 删除，见 `030ec0ca1:tool/check-windows-android-env.ps1`）：
`prepare-build.sh` 在清理全局状态前检查 Git 长路径开关和 NDK 的
`package.xml`，跨盘符 pub cache 则警告。此检查只在 Windows 宿主上运行，
Linux 的 PR 回归不会验证这些 Windows 环境条件。

##### Apple 与 Android 的交叉编译为何不在 PR 上

2026-11-11 起，`aarch64-apple-darwin` / `aarch64-apple-ios` / `aarch64-linux-android`
三个 target 移到 `rust.yml` 的 `cross-build-dispatch` job，只在手动 dispatch 时运行。

直接起因：PR #41 上 `aarch64-apple-darwin` 连续两次在 **15 分钟**后失败，错误是
"The job was not acquired by Runner of type hosted even after multiple attempts"
——GitHub 的 macOS arm64 hosted runner 容量不足，job 根本没有启动。它是那个 PR
唯一的红灯，而关于代码的信息量为零。这种红灯重复几次就会训练出「红了也先合」的
习惯，比没有这个检查更糟。

判断依据是**交叉编译能证明什么**：它只回答「代码里有没有写死某个平台」，而
x86_64 的 Windows 已经能回答这个问题，且几分钟内结束（x86_64 Linux 与 check 同平台，
2026-12-05 去掉，见 §2.2）。真正的平台级断裂
（链接器、NDK、cargokit 把 Rust 接进 app 构建）本来就不是 `cargo build --target`
能发现的，要靠五个 app workflow——而它们一直是手动 dispatch。

`rust/rust-toolchain.toml` 仍钉着七个 target，手动跑与本地跑的覆盖面不变。
直接运行 Rust 检查时，工具链固定为 Rust 1.100.0；两台开发机与
Rust workflow 均从该文件选择版本。
`rust/Cargo.toml` 的 `rust-version = "1.97"` 仍表示最低支持版本，
不会仅因升级验证工具链就提高。七个 target 与检查项目保持不变。
**建议 dispatch 的时机**：改动触及平台相关代码、升级工具链、发版前。

以下一段是 Flutter 时期的情况（cargokit 与 `rust_builder/` 已随 #454 删除），留作历史：

**含义：一个只改 Dart 的 PR，在合并前没有任何环节验证过它还能编译出 app。**
需要这个保证时，必须在合并前手动 dispatch 对应 workflow 并把结论记进 PR。
自 `ee41df52c`（cargokit 接入 app 构建）之后尤其要注意：五个 app workflow 里
没有任何 rust/cargo 设置步骤，cargokit 会显式执行
`rustup run stable cargo`，因此 app 使用 runner 的
`stable` 工具链，不会自动遵循 `rust/rust-toolchain.toml` 固定的 1.100.0。
Rust workflow 与直接在 `rust/` 下执行的 Cargo 命令才使用固定版本；
验证 app 构建时须核对实际的 stable 版本，Android 侧还要
`android.ndkVersion` 对得上。这条路径只能靠手动 dispatch 验证。

#### 已验证：五端产物均含 Rust 库（2026-11-10）

**构建日志不是证据。** `flutter build` 会吞掉插件的编译输出，Windows 那次
成功构建的日志里 `cargo` / `rustc` **零出现**。如果 cargokit 没被触发，构建
照样成功，产物只是少一个 Rust 动态库，`RustCore.isReady` 在用户机上恒为
false，四条 Rust 路径全部静默回退 Dart。**这种失败不会让任何 status check
变红**，只能查产物。

五端各手动 dispatch 一次，逐个解开产物核对：

| 平台 | run | 产物 | Rust 库路径 | 字节 |
|---|---|---|---|---|
| Windows | [42813991420](https://github.com/kakakakacat/KiliKili/actions/runs/42813991420) | portable zip | `bridge_flutter.dll` | 6,110,720 |
| Android | [42819477559](https://github.com/kakakakacat/KiliKili/actions/runs/42819477559) | arm64-v8a APK | `lib/arm64-v8a/libbridge_flutter.so` | 5,178,952 |
| iOS | [42802714845](https://github.com/kakakakacat/KiliKili/actions/runs/42802714845) | ipa | `Payload/Runner.app/Frameworks/bridge_flutter.framework/bridge_flutter` | 12,396,752 |
| macOS | [42819477559](https://github.com/kakakakacat/KiliKili/actions/runs/42819477559) | dmg | `KiliKili.app/Contents/Frameworks/bridge_flutter.framework/Versions/A/bridge_flutter` | 25,453,584 |
| Linux | [42822338947](https://github.com/kakakakacat/KiliKili/actions/runs/42822338947) | rpm | `/opt/KiliKili/lib/libbridge_flutter.so` | 见 RPM 文件列表 |

五个二进制内均含 `bili_api`、`rustc`、`frb_` 字符串，确为本项目 crate 编出。
**Android 与 macOS 是本仓库首次构建**，此前这两个 workflow 一次都没跑过。

播放器依赖同样在位：Windows `libmpv-2.dll` 37,981,184 字节；Android
`libmpv.so` 14,869,024；iOS `Mpv.framework` 与整套 ffmpeg framework；macOS
`Mpv.framework` 7,445,680。Linux 不随包分发 libmpv，由 rpmbuild 自动生成的
`Requires: libmpv.so.2()(64bit)` 声明为系统依赖（deb 侧当时有缺口，已修，见下）。

Windows 安装包与 portable 同源：`windows/packaging/exe/inno_setup.iss` 的
`[Files]` 递归整个 Release 目录。这回答了 §5 第 3 条里「libmpv DLL 的安装包
分发方式需在 Windows 首次构建时确认」——无需额外处理。

##### 核对方法

每种产物的打开方式不同，记在这里以免下次重新摸索：

| 产物 | 方法 |
|---|---|
| apk / ipa | 本身就是 zip，直接解 |
| portable zip | 直接解 |
| dmg | 7-Zip 可解（本例 LZFSE 压缩）。Windows 上建符号链接会失败，实体文件在 `Versions/A/` 下，不影响核对 |
| rpm | header 未压缩，可直接解析 `BASENAMES`(1117) / `DIRNAMES`(1118) / `REQUIRENAME`(1049) 拿到文件列表与依赖，无需 rpm 工具 |

##### 这次核对发现的两个缺陷

- **Linux RPM 发布的是 debuginfo 子包**，11,289 字节，不含应用。构建全程绿。
  已修（#34），并给产物加了体积闸门（#35）。
- **deb 的 `Depends` 少声明 webkit2gtk 与 libsoup3**，干净系统上可能起不来。
  体积闸门拦不住这一类——包的体积是对的，错的是元数据。已修（issue #36 / PR #38），
  并在 #39 里改为构建期用 `dpkg-shlibdeps` 从 ELF 生成，不再手工维护；缺关键库则
  构建失败。**未在干净系统上实际安装验证**，结论来自 ELF 与包元数据的静态比对
  （本机无 Linux GUI 环境，见 §3）。

**仍未验证**：产物里有 Rust 库 ≠ 运行时加载成功。`RustCore.isReady` 在真机上
是否为 true、四条 Rust 路径在登录态下行为是否与 Dart 一致，都还没验（issue #25）。
本节只证明「编出来了、装进去了」。

**CI 能证明的**（前提是手动 dispatch 了对应 workflow）：编译通过、依赖完整、单测与协议 fixture 通过。
**CI 证明不了的**（全部是本项目的核心风险）：硬解、Slint + libmpv 同窗合成、PiP、后台音频、音频焦点、中文 IME、渲染性能。CI runner 是虚拟化的，`hwdec` 必然回落软解。

性能基线（RFC §8.1 的八项指标）**必须固定在同一台机器采样**，CI runner 的性能抖动使其数据不可比。

### 成本与可用性约束

本节原先按私有仓库写（macOS runner 10 倍分钟倍率、2000 分钟免费额度只够 200
分钟 macOS 构建）。**仓库现已公开**，Actions 分钟数不再计费，当初列出的三个
选项里「仓库公开」已经发生。

剩下的约束不是钱，是**可用性**：GitHub 的 macOS arm64 hosted runner 容量紧张，
排不到时 job 会在 15 分钟后以 "not acquired by Runner" 失败。已据此把 Apple 与
Android 的 Rust 交叉编译改为手动 dispatch（§2.1）；五个 app workflow 本就是手动。
若将来需要稳定的 macOS CI，剩下的路是把开发机注册为 self-hosted runner。

### Rust CI 现状（原「进入后需补」，已完成）

`RUST-003`（issue #3，已关闭）落地了 `rust.yml`：工具链由 `rust-toolchain.toml`
决定（不在 workflow 里重复指定，避免两处版本漂移）、`Swatinem/rust-cache` 缓存
`~/.cargo` 与 `target/`、Android 侧配 NDK r29 的 clang 作为链接器（`rustup target`
只给标准库，不给链接器与 C 编译器，而依赖链含 C 代码）。NDK 刻意不用
`local-cache`，否则恢复出的 NDK 残缺、故障只在第二次之后出现。

### 2.2 回归门（`ci.yml` 的 `regression gate`）

> **当前状态（2026-11-28 起，issue #114）：PR 上照常跑，并且是必需检查。**
> 2026-11-12 到 2026-11-27 之间曾暂停：重构期一条接口一个 PR，每个 PR 等一次
> 完整回归（最慢的 Android 打包 11–15 分钟）的成本一度超过收益，所有者决定
> 先停，两处同时改——`ci.yml` 的 `pull_request:` 触发注释掉、ruleset
> 「main regression gate」（id 27013798）`enforcement` 改成 `disabled`。
>
> **为什么停的时候必须两处一起改**：ruleset 要的 `regression gate` 只由
> `ci.yml` 产出。只注释触发而留着 ruleset，检查永不上报，PR 全部永久
> `BLOCKED`；而个人账号仓库给 ruleset 加 bypass 会 422，没有退路。反之只停
> ruleset 则白等。
>
> **恢复时反过来必须分两步**：先恢复 `pull_request:` 触发，在真实 PR 上确认
> `regression gate` 报过绿（#309 / #310），再把 `enforcement` 改回 `active`。
> 要再停一次就是反向操作：`-f enforcement=disabled`。
>
> 门本身与 `gate` job 从头到尾没有删：暂停期间 `push: main`、每日 02:17 定时、
> `workflow_dispatch` 一直跑完整回归，代价只是坏改动的发现点后移到合并之后。

2026-11-11 加。仓库 ruleset「main regression gate」把一个名为
`regression gate` 的状态检查设成合并到 main 的必需项。产出这个检查的是
`.github/workflows/ci.yml`（工作流名 **Regression CI**）里的 `gate` job——
**job 的 `name:` 就是 ruleset 认的那个检查名**，改掉它 ruleset 就对不上，
所有 PR 会永久停在 `BLOCKED`。这是本机制唯一会静默失效的方式。

门本身**只聚合、不跑测试**：`needs: [rust, proto, app-slint]`，再逐个核对 `needs.*.result`。`app-slint`
（2026-11-28，#335）是 Slint 宿主的 fmt / clippy / test，见 `app-slint.yml`：
它是另一个 cargo workspace，所以单独一条工作流，只在 Linux 上跑，测试不开
窗口；#384 增加 `app-slint/qa/reply_text.rs`（#739 起移到 `app-slint/src/qa/reply_text.rs`，作库的单元测试）：测试后端使用真实字体度量并注入
指针事件，覆盖评论正文宽窄重排、链接命中和两行预览裁剪、字宽与 Slint Text 的对比及 RTL 链接命中，无需显示器或联网。
`KK_TEXT_SNAPSHOT=<PNG路径> cargo test --lib qa::reply_text::real_text_metrics` 可在
同一夹具上用软件渲染器出图；出图仍需人工检查观感，不把它算成跨平台验收。
#935 增加 `src/qa/tree_walk.rs`（给 `vendor/i-slint-core` 的遍历补丁计数，并验证改了条件 /
模型 / 弹窗内容后立刻点得到）与 `src/qa/slots.rs`（真实 `ReplyList`：20 条与 500 条时
实例数相同、回收后点到的是眼前那条）；帧耗时与内存仍要真机量。
#939 增加 `src/qa/fast_fling.rs`（给 `vendor/i-slint-core` 的快甩补丁：真实 `TabPager` 里的列表
50 ms 甩动要跟手并带惯性，轻点、按住、横甩翻页、横条快甩照旧）；真手指的手感仍要真机看。
2026-12-04（#663）起这条作业只编行号表（`CARGO_PROFILE_DEV_DEBUG` / `CARGO_PROFILE_TEST_DEBUG=line-tables-only`），完整调试信息会把托管 runner 撑到收 shutdown 信号。
这三项都是必需检查，门只汇总它们的结果。

本仓库 `main` 的 push、定时和手动运行使用已注册的 Linux x64 自托管 runner 跑
Rust fmt / clippy / test、手动 Android 交叉构建、Protobuf 检查和回归门（#692）。
PR、其他分支、fork、macOS 和 Windows 仍用托管 runner。自托管机器在宿主机上以专用账户运行，
预装仓库指定的 Rust 工具链、C/C++ 编译器、pkg-config 和 Slint 原生开发库。
自托管 runner 离线时，匹配到它的任务会排队。

**Slint 宿主检查例外，main 上也用托管 runner（2026-12-05，#697）。**
`Swatinem/rust-cache` 的 key 里有一段环境哈希，由已装 rustc 版本与 `CARGO_*`
环境变量算出；PR 只能读自己 ref 与 main 的缓存。#692 把 main 的 Slint 检查挪到
自托管机器后，main 存下的缓存（`…-0d79e2c3-…`）与托管 runner 上 PR 要找的
（`…-ef702ee1-…`）对不上，每个 PR 首次运行都冷编译：clippy 16–33 分钟、test
30–55 分钟，整项 48–92 分钟；命中缓存时 clippy 约 2 分钟、test 约 5.5 分钟，整项
约 10 分钟。自托管那台 14 GiB 机器两路 rustc 会 OOM，只能逐个编译，冷编译一次
92 分钟，所以这一项留在那里没有收益。同一单里一并做了：

- 托管 runner 腾磁盘、加 16 GiB swap。只有 Clippy 那一步 `CARGO_BUILD_JOBS=2`（只出元数据，
  冷编译从 16–33 分钟降到约 6 分钟）；Test 仍逐个编译——#698 上 test 开 2 路，冷编译约
  50 分钟后 runner 失联（"lost communication with the server"，内存被耗尽）。
- Slint 的 rust-cache 只在 main 上保存，PR 只读。一份约 1 GB，仓库缓存上限 10 GB，
  12-05 实测已占 10.1 GB；每个 PR 各存一份会把 main 那份挤掉。
- `ci.yml`、`rust.yml`、`app-slint.yml` 的 `cancel-in-progress` 只对 PR 生效：
  main 上连续合并时取消前一次（12-05 取消了 4 次），被取消的那次不存缓存。
- PR 上的 `cross-build x86_64-unknown-linux-gnu` 去掉，只留 Windows：Linux 那项与
  `fmt / clippy / test` 同一平台，只多编一遍 release。

Rust 的 `fmt / clippy / test` 同样存在 main 与 PR 哈希不一致的问题，但冷编译只要
几分钟，不影响整条回归的耗时，暂不处理。

回归门的判断规则：

- **`if: always()` 不能去掉。** 默认语义下任一 `needs` 失败就会把 `gate`
  置为 skipped，必需检查于是永远不上报——失败的 PR 会卡在 pending，比通过的
  PR 更难看出原因。
- **被聚合的可复用工作流刻意不加 `paths` 过滤。** 必需检查一旦在某些 PR
  上缺席就是永久 pending，只改 fixture 或 workflow 的 PR 会卡死。ci.yml 里
  那条注释说的就是这件事。
- **Rust、Protobuf 和 Slint 宿主检查都必须返回 `success`。**

Flutter 冻结前的平台打包记录（2026-11-24，issue #181）：

- **当时的四项平台打包仅将 `failure` 判为失败**，`abandoned` 和 `cancelled` 会记录警告。托管 macOS runner 容量紧张时，job 会在
  **15 分钟整**处结束：`steps` 为空、`gh run view --log-failed` 拉不到日志、
  运行注解写着 `The job was not acquired by Runner of type hosted even after
  multiple attempts`——这不是构建失败，是这个 job 根本没开始跑。原先一律要求
  `success`，结果最近 8 次定时跑里有 4 次不是 success，其中两次就是这个（
  [44715385523](https://github.com/kakakakacat/KiliKili/actions/runs/44715385523) 的
  `ios`、[44282401120](https://github.com/kakakakacat/KiliKili/actions/runs/44282401120)
  的 `macos`）。现在这两种值各打一条 `::warning::` 注解并写进 step summary。

  **这里有个坑，第一版就栽在上面**：运行页与 Jobs API 把这种 job 显示成
  `conclusion: cancelled`，而 `gate` 读的 `needs.<job>.result` 给的是
  **`abandoned`**。照着页面上看到的写 `cancelled)` 不管用——#223 合进来的第一版
  就是这么写的，当天分支上那次完整回归
  （[45401214363](https://github.com/kakakakacat/KiliKili/actions/runs/45401214363)）
  照旧红，拉 gate 日志才看见 `IOS_RESULT: abandoned`。回查 11-18、11-20、11-24
  三次定时失败，值全是 `abandoned`。**判断要照着 gate 日志里那几个
  `*_RESULT:` 写，不是照着运行页。**

  **这是一处真实的验证能力下降，别当成没有**：有人手动取消那一次、以及
  `concurrency` 的 `cancel-in-progress` 掐掉的那一次，平台打包都会被放过而
  整次跑仍然绿。所以**看定时回归不能只看红绿，要扫一眼有没有那条 warning**。
  rust / flutter / proto / android 不在放宽范围内，它们任何非 `success` 仍判红。

**等 CI 的时间尺度**：#582 之前每个 PR 都会打一次 Flutter Android APK（实测约 15
分钟），是全流程最慢的一项；现在最慢的是 `app-slint`（命中缓存约 10 分钟，冷编译见上）。
`gh pr checks <n> --watch` 仍可能超过 600 秒，要放后台跑。判断一个 PR 能
不能合看 `mergeable=MERGEABLE` 且 `mergeStateStatus=CLEAN`；只要
`regression gate` 还没上报就是 `BLOCKED`，那通常只代表 `app-slint` 还没跑完。

**依赖安装失败的重试与归因**（2026-11-24 加，issue #91）已随 #454 删除：那是
`flutter-test.yml` 装 GTK 依赖时 DNS 抖动的对策（`tool/ci-apt-install.sh` 最多试 3 次，
打 `Dependency install retried` / `Dependency install failed` 注解，并由
`tool/test-ci-apt-install.sh` 用假的 `apt-get` 自测），两者随 Flutter 一起删掉，原文与脚本见
`v0.1.0`。现存的 `app-slint.yml` 直接 `apt-get install`，没有这层重试；红在装依赖那一步时
要自己翻日志看是不是 `Temporary failure resolving`。

### 2.3 已随 #454 删除的验证能力

下列能力只为 Flutter 客户端存在，2026-12-08 随 #454 删除；其中进过 CI 的，#582（2026-12-04）
起就已不在 `regression gate` 里。原文件除注明者外都在 tag `v0.1.0`（`git show v0.1.0:<路径>`）。

| 能力 | 原位置 | 去向 |
|---|---|---|
| Dart 单测、golden 的 Dart 裁判与一次性 Dart parity | `flutter-test.yml` 的 `test` job，`test/**` | 删除。Rust 侧冻结快照与单测仍在 `rust.yml` 的 `cargo test --workspace` 里 |
| 真实 FFI（bridge job） | `flutter-test.yml` 的 `bridge` job，`test/bridge/**` | 删除；Slint 宿主直接调 Rust，没有 FFI 层 |
| FRB 绑定生成与桥接 crate | `tool/frb-generate.sh`、`flutter_rust_bridge.yaml`、`rust/crates/bridge_flutter/`、`rust_builder/`（cargokit） | 删除 |
| Flutter 构建准备（打 SDK 补丁等） | `tool/prepare-build.sh` | 删除 |
| CI 依赖安装重试及其自测 | `tool/ci-apt-install.sh`、`tool/test-ci-apt-install.sh` | 删除，见 §2.2 |
| Windows 打 Flutter Android 包的环境检查 | `tool/check-windows-android-env.ps1`（v0.1.0 之后加的，见 `030ec0ca1:<路径>`） | 删除 |
| Player Port 的 Flutter 宿主探针与 media-kit 对照脚本 | `tool/player_port_probe/`、`tool/player-port-*.sh`、`test/player_port/` | 删除；见下文 #4 一节 |
| 首页导航切换的 profile 采样包 | `tool/navigation_profile/` | 删除；已有采样只作 Flutter 版基线，见下文 #127 一节 |
| 基线 fixture 生成器 | `tool/fixture-gen/` | 删除；它产出的 Rust golden 已冻结在 `rust/` 下，不再重新生成 |

proto 生成器（`tool/proto-generator`）原先从 `lib/grpc/bilibili/**/*.pbjson.dart` 读描述符，
现改读冻结的 `tool/proto-generator/inputs/bilibili.fds.pb`（从那批 Dart 文件一次性导出的
未裁剪全集，生成产物逐字节不变）；`proto.yml` 的检查不变。以后加新消息要用
`protoc --descriptor_set_out` 从 `.proto` 产出描述符再合进去。

### 2.3 Slint 关键交互组件测试

启动动画（#973）通过真实 `CatSplash` 组件测试两种退场、首屏提前完成 / 初始已完成、
点按跳过、超时与减弱动效；逐帧软件渲染后确认遮罩移除且点击、列表拖动恢复，
另覆盖不渲染末帧时的清理与完成回调只触发一次。测试随 `cargo test` 运行，
五端共用组件，但软件测试不代表各平台 GPU、系统启动图衔接或触屏链路已验；
原生验证仍按 SL176 执行。

登录面板与搜索页的组件测试用无窗口后端注入点击和按键，断言切换登录方式、
关闭面板、搜索输入及提交后的跳转。这些行为断言由宿主测试运行。
登录键盘避让（#775）额外模拟可用高度变化，检查抬升后的字段命中、输入、收起恢复与
短窗口聚焦字段滚动；可用 `KK_LOGIN_SNAPSHOT_DIR=<已有目录> cargo test --lib
qa::login_panel::captures_keyboard_layouts_when_requested` 输出 Slint 软件渲染截图。
模拟占区不验证系统键盘通知、设备输入法或原生动画；这些仍按 SL32 在目标平台验收。

消息模块（#847）在 `app-slint/` 下运行
`KK_MESSAGE_SNAPSHOT_DIR=<已有目录> cargo test --lib qa::messages::capture_messages_when_requested`，
可用本地样例和软件渲染器输出浅深色 12 页、会话菜单及宽屏聊天截图。截图不调用联网接口，
不能验证服务端读写、真实头像和系统键盘。未设置输出目录时跳过截图。

搜索结果浮层（#831）可用 `KK_PAGE=4 KK_SEARCH=词 KK_SEARCH_FILTERS=1`
配合 `KK_SNAPSHOT` 捕获 Slint 实际画面。它只能证明该次窗口尺寸与主题下的静态
布局；拖动、键盘避让与真机安全区仍需人工验收。

## 3. Linux：明确降级为 best-effort

### 3.1 保留的保障

区分**已落地**与**计划中**，下表核对于 2026-11-10。

| 保障 | 状态 | 实际情况 |
|---|---|---|
| PR 上跑 Dart 单测 | ❌ 已随 #454 删除（#582 起不在 CI） | `flutter-test.yml` 的 `test` job，`ubuntu-latest`，命中 `lib/**` / `test/**` / `rust/**` 等路径时触发。**只跑测试，不产出 Linux 产物**。该 job 不加载原生库，`RustCore.isReady` 恒为 false，因此它验的是**开关关闭**下的 Dart 原路径、纯算法单测，以及 golden 的裁判（「这份期望值确实是基线会得出的结果」） |
| PR 上真正跨 FFI 跑一遍 | ❌ 已随 #454 删除（2026-11-11 落地，#582 起不在 CI） | 同一 workflow 的 `bridge` job：`cargo build -p bridge_flutter --release` 之后打开开关跑 `test/bridge`。在它之前，FRB 的类型映射、弹幕会话的生命周期、失败降级在 CI 里一次也没被执行过——Rust 单测证明引擎算得对，这个 job 证明那个结果能原样回到 Dart。原生库没加载起来时**直接失败而不是跳过**（理由见 `test/bridge/bridge_env.dart`：这组测试最可能的退化就是悄悄变成 0 个测试） |
| PR 上跑 Rust 单测与交叉编译 | ✅ 已落地（交叉编译部分收窄） | `rust.yml`，命中 `rust/**` 时触发；`bili-domain` / `bili-api` / `bili-protocol` / `bili-core` 的单测与 fixture 对照在 `ubuntu-latest` 上直接运行（非容器内）。交叉编译在 PR 上只剩 x86_64 Windows（Linux 2026-12-05 去掉，#697），Apple 与 Android 改为手动，见 §2.1 |
| PR 上跑 Slint 宿主检查 | ✅ 已落地（2026-11-28，#335） | `app-slint.yml` 的 fmt / clippy / test，只在 Linux 上跑、测试不开窗口，见 §2.2 |
| Linux 产物构建 | ⚠️ 手动 | `linux_x64.yml` 只有 `workflow_dispatch` / `workflow_call`，见 §2.1 |
| Docker 多发行版矩阵（`ubuntu:22.04` / `ubuntu:24.04` / `debian:12` / `fedora:41`）验证 **glibc 版本与动态库符号兼容性** | ❌ 计划，尚未落地 | 仓库中没有对应 workflow 或 compose 文件。这是 Linux 桌面应用最常见的发布事故（构建机能跑、用户机 glibc 过旧起不来），在该矩阵建起来之前，Linux 的兼容性保障实际为零 |

上表只列已存在的 crate。弹幕的**解码**落在 `bili-api`、实体在 `bili-domain`，`bili-danmaku`（2026-11-11 建立）只装引擎——标记自己、合并、过滤、分桶（RFC §4 的注里记了这条分界线）。它们的单测与 golden 对照包含在上面第二行里，跨 FFI 的那一半原在 `bridge` 那行（已删）。`player-interp`（2026-11-24 建立，#219）在同一条 `cargo test --workspace` 里跑档位、回退、选帧与刷新率测量的单测；**它的 GPU 一半（GLSL、transform feedback 回读）CI 上不执行**——runner 没有 GL 上下文，只能在实验台与真机上验（`docs/m0/spikes/2026-11-24-interp-219.md`）。

### 3.2 放弃的保障
vaapi/vdpau 硬解、Wayland 与 X11 合成行为、渲染性能与帧耗时、音频（PulseAudio/PipeWire）、HiDPI 缩放。

### 3.3 Docker 的定位
Docker 是 **Linux 编译与兼容性闸门，不是 Linux 验收手段**。开发宿主为 macOS 时，Docker 运行在 Linux VM 中，无 GPU 直通、无显示输出；即便加 Xvfb + VNC，所得也仅为「窗口能创建、进程未崩溃」的冒烟级结论。
（注：Linux 宿主可用 `--device /dev/dri` 透传 GPU 并实测 vaapi；本项目宿主为 macOS，此路不通。）

本节描述的是该矩阵建成后的定位；按 §3.1，它目前仍是计划。

### 3.4 已评估并排除的硬件：家用软路由

实测探测结果（2026-11-10，SSH 直连）：

```
iStoreOS 25.12.5 / kernel 6.12.94 / x86_64
CPU   Intel Celeron J1900 @ 1.99GHz
GPU   Bay Trail "VALLEYVIEW" (PCI 0f31), display version 7.00
      i915 已加载，/dev/dri/{card0,renderD128} 存在
内存  3.8GB（可用 2.8GB）
磁盘  /mnt/sda4 12.1G，可用 5.7G
Docker 27.3.1，已承载 6 个生产容器
```

具备 `/dev/dri` 与充足磁盘，但 **J1900 为 2013 年 Bay Trail，Gen7 核显**，硬解能力与本项目需求严重错配：

| 编码 | Bay Trail 硬解 | 项目需求 |
|---|---|---|
| H.264 `avc1` | ✅ | 在用，退场中 |
| HEVC `hev1`/`hvc1` | ❌ | **主力** |
| AV1 `av01` | ❌ | **推进中** |
| Dolby Vision `dvh1` | ❌ | 高码率内容 |

对照 `v0.1.0:lib/models/common/video/video_decode_type.dart` 枚举的四种格式，该硬件仅覆盖其中最不关键的一种。Intel HEVC 硬解自 Broadwell/Skylake 起，AV1 自 Gen12 起。驱动栈亦不同：Bay Trail 需老的 `i965-va-driver`，而现代 Linux 桌面使用 `intel-media-driver`（iHD），后者不支持 Bay Trail。

**排除理由**：在此机器上验出「vaapi 通路 OK」**不能**外推至真实 Linux 用户——他们的硬件走 HEVC/AV1 与完全不同的驱动路径。一个仅覆盖 25% 编码、驱动栈又不一致的验证，提供的信心高于其实际保障，属于有害验证。此外该设备承载家庭网络生产服务，不适合施加编译或长时间视频负载。

## 4. 遗留缺口

- **iOS 签名**：仓库里不存团队 ID。#449 起 iOS 包由 `app-slint/ios-build.sh` 打，bundle ID 为 `io.github.kakacat.kilikili`（`KK_IOS_DEV=1` 的验证包加 `.slint`）；CI 只出未签名 IPA，真机安装要在 macOS 上设 `DEVELOPMENT_TEAM` 由 Xcode 自动签名（可用免费 Personal Team）。（spike 同理：`spikes/slint-ios` 用免费 Personal Team 签名装上了真机，团队 ID 由构建命令传入、不进仓库；代价是**一台设备最多 3 个**这样签名的 App、7 天过期。见下面「iOS 真机的 Slint/libmpv 实测能力」。）（macOS 为 `CODE_SIGN_IDENTITY = "-"` ad-hoc 签名，不受影响。）这说的是**开发期真机安装**；对外分发的发布签名是另一件事，结论见[发布签名](../release/SIGNING.md) §5：iOS 侧载的签名身份属于使用者，仓库侧没有、也不该有可复用的发布身份。
- **iOS 模拟器 runtime**：本机 `simctl list runtimes` 为空，模拟器冒烟测试需额外下载 runtime。
- **Linux GPU/合成**：如后续确有必要，比 Docker 可靠得多的路径是在 Windows 设备上安装双系统，或使用支持 GPU 分区直通的 VM。当前判断为投入产出比不足，暂不投入。
- **CI 本身可能整个停掉，而仓库里没有任何提示**（#279，2026-11-26）。那次 `gh workflow run` 返回 `HTTP 422: Actions has been disabled for this repository.`，而仓库设置页与 `actions/permissions` 都显示 `enabled: true`、十个工作流全 `active`。后来确认是本仓库作为 fork 的 workflow 总开关未开；开关只在仓库 Actions 标签页顶部，不能用 `actions/permissions` 判断。表现是回归安静地不再运行，连着三次合并进 main 都未触发。判别账号级还是仓库级、恢复开关及检查产物用量的方法见 [CI 操作手册](../ci/OPERATIONS.md)。

## 5. 跨机协作约定（macOS ↔ Windows）

开发在两台机器间通过 git 同步，需提前规避：

1. ~~**`.gitattributes` 需补全**~~ ✅ 已完成（`f113d9136`，现 49 行）。原问题：跨 macOS/Windows 换行符不统一会产生大量假 diff，并使 `cargo fmt --check` 与 `dart format` 在两端判定不一致导致 CI 红。
2. ~~**工具链版本两端钉死**~~ ✅ 已完成。Flutter 原由 `.fvmrc` 锁 3.47.9（已随 #454 删除）；`rust/rust-toolchain.toml` 钉 1.100.0 + rustfmt/clippy + 七个 target；`rust/Cargo.lock` 已提交。
3. **Windows 侧已知障碍**（本机开发用，CI 不受影响）：需开启开发者模式（symlink 支持）；Rust `target/` 嵌套深，易触发 260 字符路径限制，仓库应置于短路径并开启长路径支持。~~libmpv DLL 的安装包分发方式~~ ✅ 已确认随包分发，见 §2.1。
4. ~~**`.gitignore` 补 Rust `target/`**~~ ✅ 已完成（`.gitignore:157` `/rust/target/`）。仍需遵守：**仅用 git 同步**，不要将仓库置于 iCloud/OneDrive/Dropbox；`build/`、`target/`、`Pods/` 等产物不得跨机同步。


### gRPC 描述符与传输验证（#133，2026-11-13）

`proto.yml` 在 Ubuntu 独立运行生成器格式检查、描述符校验测试和
`tool/proto-generate.sh --check`，其结果由 regression gate 强制聚合。
不增加五端构建依赖，不恢复 PR 触发或 ruleset。描述符编译使用 compile_fds，
没有 protoc 外部二进制要求；普通 app 构建只编译签入的 prost 生成代码。

Rust 测试覆盖帧阈值/压缩、截断、缺失状态头、嵌套业务码、metadata 五头、
真实 reqwest 字节响应与读写超时重试差异。Flutter bridge 测试新增 metadata、
分段字节、typed 字幕、损坏响应错误值与嵌套业务码，替换旧的字幕解析开关测试。
离线 Dart/Rust 解帧 parity 不 import lib/，对照同一真实脱敏帧的载荷。
这些能力不替代登录态、系统代理、证书与设备上的人工验证。


本机 macOS 的 Rust 1.97 release 动态库在默认 `strip=debuginfo` 后出现
`mis-aligned LINKEDIT string pool`，dyld 在进入任何业务测试前拒绝加载。
同份代码用 `CARGO_PROFILE_RELEASE_STRIP=none cargo build -p bridge_flutter --release`
可加载，故本轮真实 FFI 验证使用该临时产物。仓库 release profile 未改动；
此记录只限定本机 dylib 验证，不推断五端 app 打包结果。工具链升级另见 #134。

搜索发现的 bridge 回归（#120）经本地 HTTP 服务核对 App 请求路径、
签名字段和登录凭据，并跨 FFI 检查推荐词及业务 `-400` 错误值。
Rust 取数测试另用独立计算的签名快照锁定匿名、空凭据和登录参数集。
这不能替代设备上 App 主机连通性与真实账号的人工验证。

### 视频页写操作的请求面验证（#54，2026-11-13）

S4 的十四条写操作在 CI 上有两层保护，分工是 ADR-013 决策六定的：

- **Rust 单测**（`bili-api::video_write::tests`）钉住**构造出来的**
  `PreparedWrite`：路径、字段名与取值、参数在查询串还是体里、幂等级别。
- **bridge job**（`test/bridge/video_write_bridge_test.dart`，十条用例）
  起一个本地 HTTP 桩服务端，钉住**真的发出去的**那一个——跨过 FFI、经过
  `send_write` 补 csrf、经过 reqwest 编码之后落到服务端手上的东西：
  方法（「不感兴趣」必须仍是 GET）、content-type（`roomEntryAction` 必须
  是 JSON）、csrf 的位置（体 / 查询串 / 不带）、APP 签名字段是否随请求
  发出、以及非法 BV 号与「两个 id 都给」时**一个字节都不发**。

第二层是必需的：content-type 与 csrf 位置这两类错误在任何单测里都不会
出现——单测看的是构造产物，而它们是发送时才成形的。ADR-013 补充三记过
同一件事（写操作信封「没有载荷才是正常」也是桩服务端抓到的）。

另有 `bili-protocol/tests/bvid_golden.rs` 对照 Dart 基线的 BV↔av 编码，
期望值由 `tool/fixture-gen/bvid_fixture.dart` 产出（ADR-008 决策三；生成器已随 #454 删除，
见 `v0.1.0:tool/fixture-gen/bvid_fixture.dart`，fixture 冻结不再重生成）。

**这些都不替代真机验证**：登录态下的 csrf、风控（gaia）拦截、以及
APP 端接口在真实 `access_key` 下的行为，按 EPIC #67 统一留到 Phase 2。


### 直播弹幕长连接验证（#62，2026-11-16）

新增离线协议/压缩与 typed golden、真实本地 WebSocket 服务器和会话注册表测试，
覆盖候选地址、鉴权错误码、30 秒心跳序号、连接/鉴权/接收中取消、有界队列和
终止错误排空。历史弹幕与 SC 的真实脱敏样本先经独立 Dart 全字段 parity，
再删除旧模型和一次性对照测试。

`test/bridge/live_danmaku_bridge_test.dart` 沿用 `KILIKILI_RUST_BRIDGE_TESTS=1`
门槛，实际加载原生库，验证三条 REST 的 typed 字段、请求头覆盖、zlib 消息批次
和 generation；默认未启用时跳过。宿主另有不加载账号/Pref 的订阅寿命和 SC
延迟移除测试。新增 WebSocket 不引入另一套 TLS 后端，使用既有 reqwest Upgrade；
brotli 与 Aho-Corasick 复用已有依赖版本。CI 触发与合并门槛不变。

这些证据不代表五端人工回归已执行，登录态、代理/证书、后台和高频房间仍留
Phase 2，见 RELEASE-VALIDATION。当前机器验证原生库可通过
`KILIKILI_LIVE_BRIDGE_LIBRARY=<绝对动态库路径>` 指定，与 CI 默认 release 路径隔离。

### 短信验证码页面回归（#140）

`flutter test --no-pub test/pages/login/geetest` 包含注册整组刷新测试和 WebView
页面脚本测试。后者需要 PATH 中有 Node.js，使用其内置 `node:vm` 执行实际
生成的脚本，覆盖 SDK 错误、配置失效、脚本异常、ready 通知和桥接延迟；
不访问外网、不启动 Widget、不依赖 Flutter SDK 补丁。
这不覆盖 Android/iOS 原生 WebView、原生 iOS 极验 SDK 或短信实际发送；
它们仍须按 QA 矩阵 F09a 在最终安装包上验证。

#140 交互补充：`flutter test --no-pub test/pages/login` 新增输入框与弹窗外壳
Widget 测试，覆盖六位自动提交、粘贴过滤、重复提交保护、失败返回后编辑重试、
焦点，以及 240px 窄屏、手机、平板、横屏和键盘避让。该组 Widget 测试需使用
构建准备后的 material_ui/Flutter SDK；不将弹窗外壳测试视为真实 WebView 内部
验证码布局或真实短信登录的端到端验证。

### Slint + Wry 极验接入探针（#410，2026-12-04）

`spikes/wry-geetest/` 提供 Android APK 与 iOS 真机 Xcode 工程；macOS 直接启用
`app-slint` 的 `wry-probe` feature。三端共用极验页面生成器和既有 Rust
预注册接口，普通 HTML 检查 JS→Rust IPC，真实网页检查 `ready` 与完整成功结果。
共享页面单元测试检查参数成组、转义及 token 不进入 HTML；构建、运行方式与
设备证据见 [探针记录](../../spikes/wry-geetest/README.md)。

Android 用 Slint NativeActivity 加独立 Wry Activity，不能把「IPC 有回传但页面
被原生 Surface 遮住」视为通过；iOS 仅使用已连接的真机，未用模拟器。
这些手动探针没有加入 CI，也不覆盖密码 / 短信登录和风控整条链，不能代替
Flutter 的 F09a 或最终 Slint 安装包回归。

### Slint 密码 / 短信正式接入（#410，2026-12-04）

桌面宿主默认启用系统 WebView；现有 Slint fmt / clippy / test 覆盖表单编译，
macOS 本地检查覆盖 Wry 后端。`bili-domain` 增加短信凭证的号码绑定、冷却与
失效边界单测，以及区号表条数、顺序与重复国际区号保留测试；迁移时将 215 项
区号与旧 Dart 表逐字段、按顺序一次性比对。Flutter 已按 #582 冻结，
本切片不增加 FFI 用例。共享网页测试会重新解析嵌入 JSON，
保证 HTML 转义后 gt / challenge 的原值仍可还原，不只比转义字面量。
Slint 无事件循环测试执行真实标签切换回调，验证重复提交拦截、在飞结果作废、
风控弹窗关闭和密码 / 风控验证码清除，并区分切标签保留短信状态与离页销毁
临时短信凭证，不访问网络或实际凭据文件。

没有新增 CI 工作流；Linux 既有 Slint job 不编译 Windows / macOS Wry 后端。
本次未重做真实账号、短信发送与风控人工验证；完整移动宿主和 Linux WebView
仍未覆盖，发布验证入口为 SL10。

### Slint Android 打包（#448，2026-12-04）

`app-slint` 拆成库加薄 `main.rs`，Android 从同一个库的 `android_main` 进入。
新增手动触发的 `app-slint-android.yml`：装 NDK 30.0.16248370、交叉编译
`aarch64-linux-android` 的 release so、用 CI 验证密钥签 APK，并用
`tool/android-signing.py verify` 核对证书与应用 ID。它不进 `regression gate`
（一次十几分钟），与五端 Flutter 打包一样只手动触发；Android 目标的
`cargo clippy -D warnings` 目前只在本机由 `android-build.sh --check` 跑，
CI 的 `app-slint.yml` 仍只查 Linux 桌面。人工验证入口为 SL11。

2026-12-05 第二段起 APK 带 `libmpv.so`：`android-build.sh` 按 media_kit
`media_kit_libs_android_video` 里写的 URL 下载 jar、校验 sha256 再取出，
与基线 v0.1.0 是同一份构建；jar 缓存在 `app-slint/android/.libmpv/`（不进仓库）。
播放与前后台的人工验证入口为 SL12。

2026-12-07 第三段：`app-slint-android.yml` 改成可被 `build.yml` 调用
（`build_android_slint`，默认不勾）。带 `tag` 时不加 `-Pdev`、用 Android 发布
密钥签（与基线 v0.1.0 同一套 secrets / variable），核对指纹与应用
`io.github.kakacat.kilikili` 后传进 Release；不带 `tag` 仍是验证包
`io.github.kakacat.kilikili.slint.dev`。
versionCode / versionName 改由 `tool/slint-release-env.sh` 给（提交数、Cargo
版本名），checkout 因此要 `fetch-depth: 0`。系统分享、文件选择（SAF）、横竖屏
与全屏、常亮、画中画、外部链接只有 `android-build.sh --check` 与本机打包证明
能编译，`MainActivity.kt` 没有自动化测试；人工验证入口为 SL22。

2026-12-08 第四段：`build.yml` 的 `build_android` 直接调 `app-slint-android.yml`，
Flutter 的 Android 打包与 `build_android_slint` 输入删掉；Release 里的 APK 名回到
`KiliKili_android_<版本>_arm64-v8a.apk`。只出 arm64-v8a，不再有 armeabi-v7a 与
x86_64 包。

2026-12-08 第五段（#759）：不带 `tag` 的验证包改用 cargo profile
`fast-release`（`app-slint/Cargo.toml`：继承 release，`lto = false`、
`codegen-units = 16`、增量编译），带 `tag` 的正式包仍用 `release`
（thin LTO、`codegen-units = 1`）。五端一致：`app-slint-android.yml`、
`linux_x64.yml`、`mac.yml`、`win_x64.yml` 按 `inputs.tag` 设 `KK_RUST_PROFILE`，
`ios.yml` 同理；`android-build.sh` 与 `ios-build.sh` 读这个变量，不给时仍是
release。原因：打包时间几乎全花在 `kilikili-slint` 这一个 crate（.slint 生成的
巨型模块）上，`codegen-units = 1` 加 LTO 让它的后端只能单线程，自托管 runner
的多核用不上，一次 Android 验证包 30–60 分钟。代价是验证包运行速度略低于
正式包：**性能相关的人工验证以带 tag 的正式包为准**。

### 用户与空间切片的离线验证（#56、#57）

`relation_golden`、`user_golden`、`history_golden`、`space_golden` 与
`space_tabs_golden` 冻结
关注分组、账号资料、观看历史及用户空间的 Rust 解析结果；一次性 Dart
parity 已用迁移前的解析规则逐字段核对，通过后随旧模型删除。私有账号分支使用构造样本，只能证明
映射一致，不能代替真实账号与请求网关验证。资料缓存另有 Rust JSON
序列化往返与损坏缓存测试，不证明跨版本升级过程。

投稿搜索的 protobuf 样本由基线 Dart 编码器生成；基线解码结果另存
`search_archive.baseline.json`，同时记录原始字节的 SHA-256；图文流按同样方式保存 `opus.baseline.json`。一次性 parity 未
导入 `lib/`，通过原始样本哈希与两端冻结结果完成对照，避免把 Widget 或本地
存储依赖带入测试。测试已随模型删除；更新字节时仍须重跑 fixture 生成器
并复核基线结果。

本次不改变 CI 触发与门禁，也不增加真机验证结论；升级缓存、账号选择与
空间各入口按 QA 矩阵 M16、M23、M24 留到 Phase 2。

### 收藏夹切片的离线验证（#58）

`fav_golden` 冻结 12 条只读接口的 Rust 解析结果（收藏夹列表与详情、合集
详情、追番、课程、话题、专栏、笔记、个人空间收藏页）。fixture 全部是**手工
构造的脱敏样本**——这一族整条都是「我的」数据，匿名一条也取不到；它们证明
的是映射一致，不能证明我们对协议的理解正确。

写操作的对照物是**请求面**（ADR-013 决策六），不在 golden 里：
`bili-api::fav::write_tests` 用一张表钉住 22 条写请求的路径、字段名、取值、
csrf 位置与幂等级别。

`test/bridge/fav_bridge_test.dart` 跨 FFI 验六条，挑的是「写错了也能编译、
CI 也全绿」的那几处：排序的 csrf 被 APP 签名覆盖、图文收藏是 JSON 体 +
csrf 在查询串、没有 data 的响应判成功、未登录不伪造空 csrf、业务失败是
返回值、以及只读详情原样回到 Dart。

一次性 Dart parity（`test/services/rust/fav_parity_test.dart`）不 import
`lib/`，把被删模型的 `fromJson` 逐行转写后与冻结快照逐字段比对。它是一次性
的，下一个碰这一族的 PR 可以连同它一起删。

本次不改变 CI 触发与门禁，也不增加真机验证结论；收藏、订阅、追番、课程、
话题、专栏与笔记的真实入口按 QA 矩阵 M25～M27 留到 Phase 2。

### 评论过滤规则的离线验证（#52）

本次迁的是**规则**，不是取数：gRPC 传输与 `reply/v1` 的消息解码仍在 Dart
（留给 #52 的续单），所以没有新的 golden 快照，对照物是一份用例文件。

`rust/crates/bili-domain/tests/fixtures/reply_filter/cases.json` 的 31 条
用例由两侧各跑一遍：Rust 的 `bili-domain/tests/reply_filter_golden.rs`，
与基线侧的 `test/services/rust/reply_filter_parity_test.dart`。后者逐行
转写了迁移前 `ReplyGrpc` 的四个方法，**判据在它那一侧**——期望值与基线
不符时它会红。它不 import `lib/`，也不构造 protobuf 对象，因此在没打
Flutter SDK 补丁的机器上也跑得起来，并且不会随 pb 子树被删而失效。

这份用例覆盖的是「字段进去、判定出来」。它**证明不了**真实评论里这些
字段长什么样——带货标记的三个字段、楼中楼抬头的冒号、服务端给不给
`atNameToMid`，都要真机看，列在 QA 矩阵 M28。

另外 `bili-domain` 的单测（15 条）记的是**为什么是这个行为**：`>=` 而非
`>` 的阈值、`goodsCmControl == 1` 而非非零、抬头缺冒号时放行、emoji 昵称
在 UTF-16 与 UTF-8 两种扫描下切分边界一致。

本次不改变 CI 触发与门禁。新增的两个测试都落在已有的 job 里（Rust 走
`cargo test --workspace`，Dart 走 `flutter-test.yml`），不需要新的 runner
或外部二进制。

### 评论取数的离线验证（#176）

#52 那一节写着「gRPC 传输与 `reply/v1` 的消息解码仍在 Dart（留给 #52 的
续单）」——续单就是本次，那句话不再成立。

#### 新增的能力

`rust/crates/bili-api/tests/reply_grpc_golden.rs` 把「pb 响应 → 领域实体」
的投影冻结成一份 JSON 快照
（`tests/fixtures/reply_grpc/main_list.rust.json`）。投影改了之后 diff 直接
显示动了哪个字段。覆盖：表情图的三档回退链、按埋点串前缀认笔记、
`official_verify_type == 0` 与「没有认证」的区别、粉丝牌与装扮卡的有无、
UP 置顶并入列表头部、被拉黑的根评论连同其楼中楼一起消失。

`bili-api::reply_grpc_store` 的单测覆盖「我的评论」的存档格式：新旧两种
格式都读得进来（老盒子里是 protobuf 字节，老导出文件是 proto3 JSON）、
超过 53 位的 id 写成字符串、一条坏数据让整次导出失败而不是导出半份。

`tool/proto-generator` 多两条自检：`KEEP` 规则点名的消息或字段在上游消失
时生成器失败（见 ADR-012「评论落地」）。`tool/proto-generate.sh --check`
不变。

#### 证明不了什么

**这份快照不是抓包。** `fixtures/grpc/README.md` 里那两份是真实响应的
脱敏投影；评论拿不到同样的东西——`MainList` 的每条评论都带昵称、头像、
正文与 IP 属地，脱敏完剩下的就是手工构造的消息。所以快照里的 pb 消息
写在测试代码里而不是提交成二进制：它证明的是**投影规则**，不是「线上
响应能解开」。

于是这几件事仍然只能真机看，按 QA 矩阵走 Phase 2：服务端到底给不给
`memberV2.garb`、折叠卡的游标能不能原样回填、翻译接口对没有译文的评论
返回什么、整页被过滤光时自动翻页会不会翻不完。

#52 留下的 `test/services/rust/reply_filter_parity_test.dart` **不受影响**：
它当初就刻意不 import `lib/`、不构造 protobuf 对象，正是为了熬过 pb 子树
被删的这一片。

#### CI

不改变触发与门禁。新增测试落在已有的 `cargo test --workspace` 里，不需要
新 runner 或外部二进制。

### 评论正文分词与线程化视图的离线验证（#179）

#176 那一节说「正文里的表情、@、话题、链接…逐个点一遍」只能真机看——
那是指**服务端给的字段**。字段**怎么被切成段**这一半，本次可以离线验了。

#### 新增的能力

两组「fixture 两侧共用、判据在 Dart」的对照，机制与 #52 的
`reply_filter_parity_test.dart` 相同：

| fixture | 被验的那一侧 | 判据（逐行转写基线） |
| --- | --- | --- |
| `bili-domain/tests/fixtures/reply_richtext/cases.json` | `reply_richtext_golden.rs` | `test/services/rust/reply_richtext_parity_test.dart` |
| `bili-domain/tests/fixtures/reply_thread/cases.json` | `reply_thread_golden.rs` | `test/services/rust/reply_thread_parity_test.dart` |

分词那组 27 条，钉住：备选词的拼接顺序、同一条链接只渲染一次、词条搜索
开关、时间戳的有效性与全角冒号归一化、`[笔记]` 的位置与可点性、链接的
跳转目标判定（av/bv、`/read/cv`、`note-app/view?cvid=`、scheme、词条）。

线程化那组 13 条，钉住：排序（ctime 升序、同 ctime 比 id）、缺失父评论的
合成与 `ctime` 取子评论最小值、沿 `removed` 的多级上溯、交叉 id 与
deferred 的 dialog、`foldDepth` 的折叠层级与条数、「回复了谁」的四级优先级。

两份判据都**不 import `lib/`**，和 #52 那份一样能在没打 Flutter SDK 补丁
的机器上跑。

#### 证明不了什么

**它们证明的是判定，不是渲染。** 段落怎么变成 `InlineSpan`——表情图加载
不加载得出来、笔记前缀排版歪没歪、手势识别器会不会和外层的长按打架——
一条都没覆盖，只能真机看（QA 矩阵 M30）。

分词那组有**一条用例 Dart 侧是跳过的**（`baseline_order_dependent`）：
互为前缀的两个 `@` 名谁先匹配，基线取决于一次哈希迭代，本来就不确定，
拿它当判据只是在判今天这次哈希。Rust 侧把顺序定死成长度降序并单独测，
`only_the_known_divergence_is_marked` 守着这个标记别被滥用。

线程化那组喂的是**手工构造的字段**，不是真实响应：真实响应里难得见到
「被屏蔽的祖先链」「dialog 比父评论先到」这些形状，而那正是这段代码最
容易错的地方。反过来，服务端到底会不会下发这些形状，fixture 说了不算。

#### CI

不改变触发与门禁。Rust 那两个测试落在 `cargo test --workspace`，Dart 那
两个落在 `flutter-test.yml`，不需要新 runner 或外部二进制。

### Slint + libmpv 的 GUI/性能实测能力（#8，2026-11-21）

此前本文只能回答「某端能不能跑 GUI」，回答不了「**Slint 形态下**能不能」——
Phase 2 的播放路径一行实测数据都没有。`spikes/slint-mpv` 补上的就是这段：
一个脚本化的实验台，跑一次产出一份带环境、媒体、测量与验证项的记录
（见 [spikes/](spikes/README.md)）。

**它能自动判的**：平均帧率、帧耗时 p50/p95/p99、掉帧数、进程 CPU 与 RSS、
`hwdec-current` 是否真的不是 `no`、暂停后位置是否冻结、`SeekCompleted` 是否
真的来过且位置对、seek 期间旧代际事件是否被闸门丢掉、有无 `Failed` /
`SurfaceLost`。

**它判不了、必须人看的**：层级对不对、画面方向与比例、HiDPI 下的清晰度、
音画同步。这些只产出截图，结论栏写「人工确认」——程序不替人按 PASS。

**它不在 CI 里，也不该进 CI**：需要 GPU 合成、显示输出与声音，GitHub 的
runner 一样都没有；编译成功与「视频能不能垫在 UI 底下」是两个问题。因此
§1 结论矩阵里 Linux 那一行的「真机 GUI ❌」对它同样成立——Linux 上这条路
仍然只能靠编译证明。

已跑：Windows 11 / RX 7900 GRE，自动项全 PASS（58 fps、p95 17ms、
`d3d11va-copy`）；macOS 27.3 / M4，真实 DASH 480p，自动项与人工项全 PASS
（58 fps、p95 19.98ms、`videotoolbox` 零拷贝），见
[2026-11-23-slint-mpv-macos-notes.md](spikes/2026-11-23-slint-mpv-macos-notes.md)。
Android（#9）走的是下面那条路。

### Android 真机的 Slint/libmpv 实测能力（#9，2026-11-21）

上面那条「Slint + libmpv 的 GUI/性能实测能力」说的是桌面。Android 这边本轮
也打通了，用的是另一条路：`spikes/slint-mpv` 多出一个 cdylib 入口
（`android_main`），cargo-apk 打包，装到真机上跑，证据走 logcat + mpv 日志 +
**进程内回读帧缓冲**（`glReadPixels` 存 PNG），记录见
[SPIKE-002-android.md](spikes/SPIKE-002-android.md)。

**CI 替不了这一条**：GitHub 的 runner 没有 Android 真机，模拟器走 SwiftShader
软渲染——而这次要问的恰恰是「真 GPU 上 Slint 的渲染回调给不给 OpenGL
上下文」，软渲染给出的答案没有意义。这台开发机连着一台 Android 14 /
Adreno 740 的真机，所以能验；换一台没有真机的机器，这一格就回到「不能」。

**第一轮验到的**：GL 上下文可用、mpv 的 render context 能建、视频画进同一个
FBO 且画面正确、UI 压在视频之上、`hwdec-current=mediacodec`（零拷贝）。

**第二轮（同日）把 #9 的范围补完了**，并且把这条能力从「能手动跑一次」变成
**脚本化的一整轮**：`spikes/slint-mpv/android-drive.sh` 依次驱动触摸、转屏、
PiP、切后台，每一步留系统截图、帧缓冲回读与 `dumpsys` 片段；探针那边多了一条
命令通道（往应用外部数据目录写一行，4Hz 轮询），所以实验顺序由脚本定，不靠
手点。新增两样配套：

- `make-probe-audio.py`——本机没有 ffmpeg，用标准库合成一条带节拍的 WAV。
  没有它「后台还出不出声」测不了（手上那份 probe.mp4 没有音频轨）。
- `android-repack.sh`——cargo-apk 的 manifest 模型里没有
  `supportsPictureInPicture`，PiP 那一项要靠打完包换 manifest 才测得了。
  顺带能打一个「不声明 configChanges」的对照包，用来测转屏重建 activity 的
  那条路。

**Media3 的回退对照**另起一个 Kotlin/Gradle 工程 `spikes/media3-probe`，
阶段与上面一一对应、素材同一份。它也是本仓库第一个独立的 Android 原生工程，
AGP/Gradle 版本跟 `android/` 对齐。

**仍然替不了 CI 的部分没变**：所有这些都要真机，GitHub runner 上做不到。

### iOS 真机的 Slint/libmpv 实测能力（#11，2026-11-24）

`spikes/slint-ios` 是一个 Xcode 工程（xcodegen 生成）链 Rust staticlib 的 App，
装到有线连接的 iPhone 上跑，证据走 `devicectl device process launch --console`
收到的 `[spike]` 行 + mpv 日志 + `devicectl device capture screenshot`。
构建、安装、启动一条命令：`spikes/slint-ios/build-run.sh`。

**切后台不需要人手**：`devicectl device process launch com.apple.Preferences`
把「设置」顶到前台，被测 App 随之退后台（自动 PiP 也由此触发）；再 launch
一次被测 App 就回到前台。所以 PiP、后台音频、回前台恢复这几项都能脚本化，
只有「耳朵听到没有」和「点 PiP 小窗上的按钮」还要人。

**边界**：免费签名一台设备最多 3 个 App，AVPlayer 对照组因此做进了同一个 App
（`SPIKE_MODE=avplayer`），没有再起一个探针工程。取流地址约 2 小时过期，
每轮实验前重新取，地址带签名与客户端 IP，只放临时目录。

### Slint 界面侧的实测能力（#10，2026-11-22）

上面两条说的是播放。界面这一半由 `spikes/slint-ui` 补上，产出同一套格式的
记录（[2026-11-22-slint-ui-windows.md](spikes/2026-11-22-slint-ui-windows.md)，
人看出来的结论在[同名 notes](spikes/2026-11-22-slint-ui-windows-notes.md)）。

**它能自动判的**：两万行列表的虚拟化（实例化了多少个行组件）、每一段的
**单帧渲染耗时**与帧间隔分位数、`StyledText` 能不能解析行内样式与行内图片、
Tab 焦点轮转、外部按键与中文 IME 上屏、UIA 无障碍树（角色/名字/取值/是否
屏幕外）、最小化期间是否还在满帧渲染、RSS 与 CPU。

**它判不了、必须人看的**：图文混排排得对不对、HiDPI 下糊不糊、缩放与全屏
后的布局。这些只出截图，结论栏写「人工确认」。

**三条边界，不写明就会被当成已验**：

1. ~~**UIA ≠ 读屏实读。**~~ **2026-11-28 起不适用**：无障碍不在项目范围内
   （RFC-0001 §1.2）。原文：树里有的，VoiceOver 与 TalkBack 怎么念是另一回事；
   macOS 已能脚本化实读（见下面的补充），TalkBack 仍只能抓树。UIA / AX 树现在
   只当取证手段用。
2. ~~**只有 Windows。**~~ macOS 也跑了一轮（2026-11-23），外部驱动
   `mac/drive.sh` 与 Windows 一一对应，四项自动判定（含简体拼音组字）全过。
   **Android 的中文组字仍没验。**
3. **没有触摸屏**，惯性与下拉刷新这一类测不了。

**它同样不进 CI**：要 GPU 合成、显示输出，还要系统的无障碍接口，runner
一样都没有。

**2026-11-23 补充：macOS 上旁白（VoiceOver）可以脚本化实读。**
（2026-11-28：无障碍移出项目范围后，这套能力**保留但不再是验收项**。）
`spikes/slint-ui/mac/vo-drive.sh` 用 System Events 发真实的 VO 键，再通过
AppleScript 读回旁白**刚念的那句话**（`last phrase`），所以记下来的是「念出
了什么」，不只是「树里有什么」——这是三个平台里唯一能做到这一步的。
`mac/ax-dump.swift` 抓 AX 树，对应 Windows 的 `uia-dump.ps1`；按键、切输入源
（Carbon `TISSelectInputSource`）、最小化由 `mac/drive.sh` 做，实验台在 macOS
上自动调它。边界：

- 要本机手动开四个开关（辅助功能、旁白实用工具里的「允许使用 AppleScript
  控制旁白」、自动化授权、旁白本身），缺一个都静默失败，见脚本开头；
- 旁白自己的 `move` 命令在 27.3 上不动光标，只能发按键；
- 记录由人整理进 notes，不是实验台自动产出的。

结论见 [2026-11-23-slint-ui-macos-notes.md](spikes/2026-11-23-slint-ui-macos-notes.md)。

**一条教训写进本文而不是只留在 spike 里**：记录里每个数都自洽，不等于
实验是对的。#10 第一轮「虚拟化极好 + 滚动极卡」两条结论来自同一个 bug
（列表根本没滚动），**只有截图能戳破**。自动产出的记录是证据，不是结论；
拿它判 Go/No-Go 之前，跑的人得自己看一遍画面。

### 发布包签名（#121，2026-11-21）

约定与材料在[发布签名](../release/SIGNING.md)，这里只记**验证能力的边界**。

**CI 现在能验到的**（打包流程内，失败即红。Linux 这条已在
[run 44876645273](https://github.com/kakakakacat/KiliKili/actions/runs/44876645273)
上实跑通过，不是纸面设计）：

- Linux：分离签名逐个 `gpg --verify`、`sha256sum --check`、`rpm --checksig`；
  deb 的 `_gpgorigin` 确认签名写进去了，且 `gpg --list-packets` 认出签它的
  就是我们那把钥匙。导入密钥时还会**空签一次**确认子钥无口令，并与
  `app-slint/packaging/linux/signing-key.asc`（#454 前在 `assets/linux/`）比对指纹。AppImage 没有包内签名，理由见
  [发布签名](../release/SIGNING.md) §2.1——`appimagetool --sign` 会把 squashfs
  截掉，只剩 runtime，而它自己报 `[sign] Success`；拦下这一次的是体积闸门。
- Windows：`signtool verify /pa`，配了 `WINDOWS_CERT_SHA1` 时比对证书指纹。
- macOS：`codesign --verify --strict`、`notarytool` 的 `Accepted` 状态、
  `stapler validate`、`spctl -a -t open`。
- Android（#146）：配置密钥后，构建前校验证书 SHA-256，构建后对每个 APK
  执行 `apksigner verify --print-certs` 并比对指纹；密钥缺失、指纹不符或
  APK 签名无效都会让构建失败。验证包使用固定身份与 `.dev` 应用 ID，
  正式包使用另一把身份与正式应用 ID。指纹解析兼容旧版与 SDK 37 的
  `apksigner` 输出；`python3 -m unittest discover -s tool -p test_android_signing.py`
  覆盖两种格式及错误证书、多签名者、错误应用 ID 的拒绝路径。
  验证包已在 [run 45318556187](https://github.com/kakakakacat/KiliKili/actions/runs/45318556187)
  与 [run 45318560355](https://github.com/kakakakacat/KiliKili/actions/runs/45318560355)
  实跑通过，并在 DN_ENG41 上验证覆盖安装和主题设置保留。该新装验证应用
  没有登录账号或离线视频，登录态和真实离线缓存保留尚未实测。

**CI 验不了、必须人工的**（对应 [QA-001](../qa/RELEASE-VALIDATION.md) 的 S01–S04）：

1. **身份是不是「那一个」。** CI 比对的是仓库里钉的指纹，而指纹文件和 secret
   都在同一批人手里；「这把钥匙确实属于这个项目」只能由人对着记录表核。
2. **原地升级。** 签名验过只说明包的来源可信，不说明它能覆盖安装上一版——
   后者是 Android 当年真正出问题的地方（#146），而 runner 上没有「上一版」。
3. **干净系统上的首次打开。** Gatekeeper 与 SmartScreen 的实际行为取决于
   用户机器的状态（是否联网、是否已信任过该发布者）。runner 的环境和开发机
   都不能代表它。
4. **包管理器视角的安装**（`dnf install` 本地 rpm、`appimaged` 下的 AppImage）：
   需要对应发行版环境，受 §3 的 Linux best-effort 约束，当前只能记
   `NOT TESTED`。

**未配 secret 时的状态**：Android 的验证包与正式包直接构建失败，防止再产出
一次性 debug 签名或把它挂到 Release。其余平台仍产出未签名的包，并在日志中
显式提示。Android 密钥到位前，`regression gate` 的 Android job 会失败（#582 起 gate 里已没有
Android job，现在聚合的是 rust / proto / app-slint；Android 签名失败只在打包工作流里出现）；
这一步必须由仓库所有者先配置，不能把失败当作可忽略的红叉。

### Player Port 的真实桥与无窗口播放器验证（#4，2026-11-24）

新增 `test/bridge/player_port_bridge_test.dart`：在既有 bridge job 中随
`KILIKILI_RUST_BRIDGE_TESTS=1` 加载真实原生库，验证 typed 播放命令、不可变采样
代际、关闭、确认超时、过期命令、网络重建重试及初始化交接。不需要 Flutter SDK
补丁、Pref 或 Widget 环境；没有新增 CI 触发条件。

另有手动脚本 `tool/player-port-runtime-test.sh`，生成本地媒体并编译事件循环
辅助库，运行 `test/player_port/media_kit_runtime_test.dart`。macOS 本机实跑
media-kit/libmpv，覆盖暂停、前后 Seek、0.5×/2×、切资源、DASH 分轨、HTTP 请求头
和实际选轨，并覆盖不同分辨率、受控 HTTP 缓冲冻结/恢复。Linux 分支尚未实跑；
移动端与视频表面不在此无窗口脚本覆盖面。
无窗口软件解码的结果不能用作画面合成、弹幕、硬解或 PiP 的通过证据。
记录与完整五项缺口见 [Player Port 运行记录](../qa/player-port-2026-11-24.md)。


`tool/player-port-benchmark.sh` 在 macOS 分别启动 raw media-kit / Player Port
独立进程，交替顺序各三轮，输出播放窗口回调率、wall time、RSS 与命令耗时。
`tool/player-port-native-runtime-test.sh` 使用同一素材，对照 Slint 原型的真实
MpvPlayer，含暂停、前后 Seek、倍速、分辨率和受控缓冲恢复。

另有 `tool/player_port_probe/` 独立 Flutter 宿主及设备驱动，复用生产适配器、
视频纹理与真实弹幕 fixture。macOS 可见画面/弹幕，Android 14 与 iOS 27.3
真机缓冲、前后台、PiP 和销毁重建已执行；两端小窗视频画面已复核。
它们是手动能力，没有新增 CI job/触发条件。本节的 bridge 测试、media-kit 脚本与
`tool/player_port_probe/` 均已随 #454 删除（见 `v0.1.0`）；Player Port 的 Rust 契约测试
`rust/crates/bili-domain/tests/player_port_contract.rs` 仍在。
### Liquid Glass 的实测能力（#130，2026-11-24 起，2026-11-25 更新）

纸面评估见 [2026-11-24-glass-wgpu-eval.md](spikes/2026-11-24-glass-wgpu-eval.md)，
实测两轮：
[Windows / FemtoVG](spikes/2026-11-24-glass-windows-notes.md)、
[Android / Skia](spikes/2026-11-25-glass-android-notes.md)。

**已经验到的**：

- **`backdrop-blur` 在 FemtoVG 与 Skia 上都生效**，官方 Rectangle 参考页
  那句「only supported by the Skia renderer」是过时的。多条玻璃各自独立
  模糊。Android 侧有量化判据：边缘能量掉 **42.8%**。
- **帧代价量到了**（Android，骁龙 8 Gen 2 / Adreno 740）：
  **一条导航栏约 0.64 ms/帧，十条约 1.66 ms/帧**；1/5/10 三档都有富余，
  拐点在 40 条 ×sigma 240。方法是读 Adreno 的 `gpubusy`（免 root、读一次
  清零）**绕开 vsync**，不是看帧率。
- **wgpu 关口 2 的判据有了运行时证据**：`GraphicsAPI::WGPU30` 只给
  `instance/device/queue`，**没有渲染目标**，所以「在 Slint 这一帧上直接
  加画」这条路（候选 A）出局；而**自绘纹理导入 Slint 这条通**
  （`Image::try_from(wgpu::Texture)` 一次过）。`shaders/glass.wgsl` 也
  第一次过了 naga，零报错。
- 构建开销：桌面首次 6 min 01 s / 增量 12 s；Android 首次 2 min 48 s /
  增量 4 s（Skia 是**下载的预编译包**，不是源码构建）。

**试过但没测出来的**（这一条要写清楚，否则会被当成已验）：

- **靠帧率量 `backdrop-blur` 的代价，两端都失败。** 桌面六组全是 144，
  Android 六组全是 61——都是刷新率，`refresh_full_speed` 绕不过 vsync。
  **这不是「不贵」，是「这个方法测不出」。** 真正量到它靠的是换方法
  （GPU 占用计数），不是换设备。
- **用 GPU 占用率算成本，在 vsync 锁死的设备上会被 DVFS 骗。** Android
  60Hz 下量出的那组是非单调的（sigma=60 比 sigma=10 便宜），按它外推到
  120Hz 应当掉帧，**实测 121 fps 当场证伪**。把面板顶到 120Hz 之后读数
  才单调。#226 的基准要用这个方法，先读
  [第二轮记录 §3.4](spikes/2026-11-25-glass-android-notes.md)。
- **低端机的情况完全未知。** 已测的是 2023 年的旗舰，而低端机才是 #130
  的风险所在。

**2026-11-25 第三轮新增的能力**（见
[第三轮记录](spikes/2026-11-25-glass-gl-overlay-notes.md)）：

- **拿得到 Slint 本帧的真实帧缓冲**，并在其上跑自己的 GLSL
  （`AfterRendering` + `NativeOpenGL` + `glCopyTexSubImage2D`）。
  Windows/FemtoVG 与 Android/Skia 两个后端各验一次，零 GL 错误。
  于是 P0 五项（模糊 / 半透明材质 / 折射 / Fresnel / 高光）都能在真实
  背板上验，不再只能验原生 `backdrop-blur` 那两项。
- **多档 GPU 占用与显存对照**可脚本化复跑（`./android-measure.sh`，
  2026-11-26 起七档）。
  原生模糊 +0.65 ms 这个数与第二轮独立量到的 0.64 ms 对上了，
  **等于把那套 `gpubusy` 测法交叉验证了一次**。
- **Apple 两端的可行性有了源码级判据**（Skia 走 Metal-via-wgpu，
  notifier 拿不到渲染目标）。它是推断不是实测，但足以把 #225 的优先级
  排出来。

**2026-11-26 第四轮（Phase 2）新增的能力**（见
[第四轮记录](spikes/2026-11-25-glass-phase2-notes.md)）：

- **像素级判据可以脚本化了。** 三条都只要一张截图加十几行 PIL：
  过圆头的一行亮度剖面（判「描边有没有被折射抹开」，数双峰）、
  按深度扫亮度标准差（判「模糊是不是随深度变」）、
  沿边缘等距线采一圈并减掉其余档的均值（判「高光跟不跟着光源走」，
  这一减消掉了背景差异）。**判据本身记在第四轮记录里，脚本不进仓库。**
- **静态证据可复跑了。** `GLASS_GL_LIGHT` 钉死光源角、`GLASS_MERGE_GAP`
  钉死融合间距、`GLASS_TICK=10000` 冻住背景动画。在此之前这三件事都由
  动画相位决定，而相位取决于启动耗时——**同一条命令跑两次得到的不是同一张图**。
- **ADR-016 决策四那个组合验过了**：可用，但只有「原生只画模糊、材质层整个
  归自绘」这一种摆法可用；另一种会把 1px 白描边折射成两道。
- **七档代价对照**把「多尺度再加两级 +0.19 ms」「融合 ≈0」量出来了，并把
  第三轮的「自绘单级模糊 +1.71 ms」第三次量到同一个数（1.70）。

**本机还能验、但还没跑的**：

- 滚动时的背景更新延迟与残影（对照 #126）。四轮的背景都是匀速横移的条带，
  没有滚动列表。
- 功耗与温度。采样窗口 12 秒，热降频根本来不及发生。
- 按压 / 拖动形变（#130 P1）。实验台连输入都没接。

> 与 Flutter 版 `GlassNavigationSurface` 的**并排对照已移出 #130 的范围**
> （2026-11-25，仓库所有者定：观感一致性由人用眼睛判，不作为产出项）。
> 这里保留一行是因为它曾经被记成「挡住组件库」的那一条。

**必须真机才能验的**：

- Android / iOS 上 Slint 能不能以 **wgpu** 渲染。第二轮走的是
  `backend-android-activity-06` 自带的 Skia，wgpu 探针只在桌面跑过
  （而且用的是 `renderer-femtovg-wgpu`）。`femtovg_renderer` 整个模块标着
  `non-Android only`，而仓库里已验证过的移动端 GPU 路径（#218 / #219
  的插帧）走的是 GL，不是 wgpu。
- iOS / macOS 两端一次都没跑过。

**它判不了、必须人看的**：玻璃观感本身——折射带宽、高光强度、模糊程度在
不同背景下「像不像玻璃」。这些只出截图，结论栏写「人工确认」。

**一条跨 spike 的教训，第一轮就撞上了**：`GLASS_COUNT=10` 的那组读数照常
产出，而窗口高度只装得下 6 条，多出的 4 条被裁在窗口外——**场景根本不是
记录上写的那个**。和 #10 那次「虚拟化极好 + 滚动极卡」同一个形状，同样是
**只有截图戳破了它**。在这台机器上截 GUI 还有个 DPI 坑：缩放 1.5 时必须
先调 `SetProcessDPIAware()`，否则 `GetWindowRect` 与 `CopyFromScreen` 差
1.5 倍，截到的是旁边的桌面。两条都记在 notes §4。

**第三轮把截图这件事整个换掉了，值得推广到任何要截 GUI 的 spike**：
不再截屏，改成**让程序自己用 Slint 的 `take_snapshot()` 出图**
（`GLASS_SNAPSHOT=path`）。截屏在这台机器上有三种失败方式，都撞过——
主屏跑全屏程序时 GDI 对**另一块屏**也返回全黑、锁屏时窗口不渲染、
缩放 1.5 的坐标系差 1.5 倍——而**三种失败都会静默产出一个文件**。
自出图把三条一次绕开，实测快照里也包含 `AfterRendering` 画上去的覆盖层。

配套的两条：**窗口必须在创建之前就定好位置并 `with_active(false)`**
（`BackendSelector::with_winit_window_attributes_hook`），事后挪是没用的，
焦点那一下已经发生——这台机器上有人在主屏打游戏，被踢出来过两次；
以及 **pwsh 的 `$env:` 会跨调用残留**，连跑几轮时上一轮的档位会静默带进
下一轮，脚本每轮必须先清掉所有 `GLASS_*`。

**第二轮给出的修法值得推广到别的 spike**：根因不是布局没算对，而是
**档位只活在环境变量和脚本参数里，画面上看不出来**，于是「记录写的」和
「实际跑的」没有任何地方能对上。修法是**把实际参数印进画面**，让截图自带
档位。另外三条 Android 侧的工具教训（`gfxinfo` 对 NativeActivity 无效、
`am start` 传不了环境变量、面板刷新率必须和截图同时取）记在
[第二轮记录 §6](spikes/2026-11-25-glass-android-notes.md)。

**它同样不进 CI，而且比前两个 spike 更没得商量**：前两个是「runner 没有
GPU 合成与显示输出」，这个还要再加一条——#130 要的交付物就是帧时间、掉帧、
显存、功耗，而托管 runner 上只有软件光栅器（Linux 的 lavapipe、Windows 没
GPU、macOS 的 Metal 设备历史上反复拿不到）。**软件光栅器上的性能数字写进
ADR 比没有更坏**，因为它看起来像证据。

### Flutter 侧 Android 渲染后端的实测能力（#230，2026-11-25）

（本节随 #454 失效：Impeller 是 Flutter 引擎的渲染后端，`android/` 工程已删除，Slint Android
不经过它。以下保留为历史记录。）

#230 把 Android 的 `EnableImpeller` 由关改开。这是**整个 app 的渲染后端**，
不是一块导航栏，所以验证能力边界要单独记一笔。

**能验、已经验到的**（骁龙 8 Gen 2 / Adreno 740 / Android 15 真机）：

- **后端本身可判定**：`adb logcat` 的
  `Using the Impeller rendering backend (Vulkan)` 对
  `[Action Required]: Impeller opt-out deprecated`，两句互斥。
  **必须每轮都读**——分支名、包名、甚至同一个工作树里的并发会话切分支，
  都让「以为装的那个」和「实际跑的那个」对不上，本单实际踩过一次。
- **`ImageFilter.isShaderFilterSupported` 可用 `debugPrint` 当场取**，
  它是 shader 路径与 `blur` 回退的分水岭。
- 功能面：播放（硬解解码器名可从 logcat 取）、全屏、后台恢复、弹幕、
  离线缓存封面。
- 性能面：feed 滚动帧间隔（`dumpsys SurfaceFlinger --latency`）、
  GPU 占用（Adreno `gpubusy`）、冷启动（`am start -W`）、
  内存（`dumpsys meminfo`）。本轮数值与结论见 issue #230 与
  [RELEASE-VALIDATION](../qa/RELEASE-VALIDATION.md) 的 #230 一节。

**本机验不了的**（这几条决定了 #230 不能只凭一台设备收口）：

- ~~**GLES 回退**~~ ✅ **能验，而且必须验**。手上虽然只有 Vulkan 设备，但
  manifest 里临时加一条
  `io.flutter.embedding.android.ImpellerBackend = opengles` 打包，就能把任意
  Vulkan 机器逼到 GLES 后端（logcat：`Using the Impeller rendering backend
  (OpenGLES)`）。**第一次真跑就抓到了那个早就被担心的失败**：
  `shaders/liquid_glass.frag` 里 `#ifdef IMPELLER_TARGET_OPENGLES` 的 uv.y
  翻转补偿是盲写的（写它的时候 iOS 走 Metal、Android 走 Skia，这个分支从未
  执行过），Flutter 3.47 根本不需要它，于是导航栏映出屏幕对称位置的内容，
  看起来既倒置又不透明。删掉那三行后两条后端一致。
  **这类失败不进日志，只能靠人看截图**——这正是它能躺一年没被发现的原因。
- **低端 / 老设备**。已测的是 2023 年旗舰，而 GPU 开销涨了近一倍
  （37.6% → 65.5%）、PSS 涨 11%。**低端机与 GLES 是同一件事的两面**：
  退到 GLES 的设备通常也正是吃不下这份开销的设备。
- **实际功耗与温度**。只有 GPU 占用这一个间接指标；采样窗口是秒级，
  热降频来不及发生。与 #130 第二轮同一条限制。

**本轮补验的两项**：

- **PiP**：开「播放器设置 → 后台画中画」后按 HOME 进小窗，Impeller 下画面与
  弹幕都正常绘制、不黑屏不倒置，回前台后纹理正常恢复。注意这条默认是关的，
  `autoPiP` 在 `PlPlayerController` 里是 `late final`，**改完设置必须重启 app
  才生效**，否则会误判成「PiP 坏了」。
- **高密度弹幕的帧时间**：这是目前唯一量到 **Impeller 更差**的场景。同一支
  视频（约 5.6 万条弹幕 / 4 分 18 秒）在 120 Hz 面板上，Skia 每帧 8.33 ms
  （有效 120.7 fps，GPU 40%），Impeller 有 46% 的帧要两个 vsync（有效
  82.6 fps，GPU 61%），复现一轮一致，且无超过 2.5 周期的重掉帧。
  **和首页滚动的结论方向相反**，所以「Impeller 更顺」这句话不能笼统地说。
  关掉弹幕后两边都只按视频帧率出帧（约 30 fps，GPU 24%），说明差距出在
  弹幕这层的持续重绘上，不在视频纹理通道。

**三条方法上的硬约束**，踩过才知道，已同步进
[RELEASE-VALIDATION §4 P04](../qa/RELEASE-VALIDATION.md)：

- **debug（JIT）包的帧数据一律作废**，性能结论只认 profile/release 的 AOT 包。
- **面板刷新率必须在滚动当中取**。多数 Android 面板触摸时才升到高刷，
  滑动前后读到的都是休息档，按它判掉帧会整个错掉。这与 #130 第二轮
  notes §6 是同一条教训，本单又撞了一次——说明它值得写进流程而不是记在人脑里。
- **`dumpsys SurfaceFlinger --latency` 的环形缓冲只有 128 帧**（120 Hz 下
  约 1 秒），一次只拿得到滚动的尾巴；要分段取样再按时间戳去重合并。

**一个会覆盖用户数据的坑**：`flutter build apk --profile` 的 applicationId
与正式包同名（`android/app/build.gradle.kts` 只给 `debug` 和 `-Pdev` 的
release 加了后缀，`profile` 没有）。装之前先 `aapt2 dump packagename` 核一遍。

**对 #130 / #225 的影响**：`GlassMaterial::FLUTTER_BASELINE`（折射 7 /
glint 0.18 / 不模糊）此前只代表 iOS，Android 线上跑的是 sigma=10 的纯高斯
模糊——也就是 Slint `backdrop-blur` 给出的那个东西。**#230 合入后两端统一到
折射这一侧**，于是 Slint 侧「糊得像不像」的对照目标也跟着变了：不再是
「像 Android 现状」（那是白捡的），而是「像 iOS 的清透折射」，正是
[wgpu 评估](spikes/2026-11-24-glass-wgpu-eval.md) §2 卡在关口 2 的那一项。



## 首页导航切换回归（#127）

`test/pages/main/navigation_switch_test.dart` 通过真实 `MainController.setIndex`
核查三种底栏的点击：关闭「首页切换页面动画」时，选中态同步更新，下一帧
直接显示目标，不构建途经的中间页；侧栏同样直接切换。另核查开启动画时
保留转场，以及连续切换后最终页面与选中态一致。

测试使用临时 Hive 设置与无网络的页面占位，需使用已打补丁的 Flutter SDK。
（本测试与下面的 `tool/navigation_profile/` 均已随 #454 删除，见 `v0.1.0`。）
它覆盖开关与首帧行为，不测真实页面初始化、网络、图片解码或 GPU 开销；
真机采样方法见 `docs/qa/RELEASE-VALIDATION.md` 的 P09。CI 触发方式未变。


`tool/navigation_profile/` 可在独立包名的完整产品 profile 包上，自动采集真实
导航回调、选中态、目标页进入可见合成帧、对应 `FrameTiming` 及请求结果时刻。
它保留原应用数据，不伪造登录；每个进程首访一次、回访两次，支持新进程重复。
当前示例记录见 [#127 未登录采样](../qa/measurements/nav-127-anonymous-2026-11-26/README.md)与[登录态采样](../qa/measurements/nav-127-authenticated-2026-11-26/README.md)，各 30 条有效样本；缺失 FrameTiming 的轮次明确拒绝并另存。
光栅完成不等于面板显示，轮询终态不等于精确请求完成；该工具不能替代完整的
CPU/GPU 调用栈分析。CI 触发方式未变，真实登录由用户在独立测试包完成。


### 「我的」融合布局的本地 Widget 回归（#262）

`flutter test test/pages/mine/mine_surfaces_test.dart` 不依赖账号、存储或原生桥接，
覆盖七个工具在 320 宽度下换行且保持至少 44 的点击区域、无痕真实选中语义与
回调、四个快捷入口在 320/600/1000 宽度和两倍字体下可操作，以及长昵称、统计、
收藏的窄屏大字布局。另验证「我的」背景从视口顶部开始、内容仅避让一次状态栏，
以及其他主页面仍保留原顶部留白。另覆盖账户工具在宽屏同行靠右、窄屏/两倍字体/
七个工具时独立成行，右边距保持 16、点击工具不触发资料跳转。它证明组件约束与回调，不证明登录服务、主题持久化或
网络图片；完整页面和真实账号路径仍按 QA 清单人工确认。未增加 CI 触发条件。
（该 Widget 测试已随 #454 删除，见 `v0.1.0:test/pages/mine/mine_surfaces_test.dart`。）


### 消息新消息边界与已读位点（#107）

Rust workspace 单测覆盖 `feed_unread_flags` 的时间边界（相等为已读）、缺时间
时的计数回退、跨页位置、未知 / 零 / 负计数、赞的未读段，以及私信已读取最新
序号和独立提示的例外。`test/bridge/msg_bridge_test.dart` 增加真实 FFI 往返，
验证宿主的 Int64 列表、可空计数与分页位置经过生成绑定后得到正确的标记。
沿用现有 bridge job 和环境变量门槛，未增加 CI 触发条件。（这条 FFI 往返测试已随
#454 删除；Rust 单测仍在。）

这些测试不证明真实账号的服务端已读时机、计数与合并通知的逐条对应、深色模式
观感或平板排版；这些路径列在 `docs/qa/RELEASE-VALIDATION.md` 的 #107 补充。

### 首页推荐轮播（#845）

Rust 工作区单测覆盖三路交错、去重、来源缺失和排除轮播稿件。
在 `app-slint/` 运行 `cargo test qa::hero_banner`，用 Slint 测试时钟和指针事件
验证自动切换、短拖回弹、快甩、暂停恢复、减弱动效下的首尾循环、点击目标与标签归属。
设置 `KK_BANNER_SNAPSHOT_DIR` 为已有目录可输出 360×800、834×1194、1920×1080
的浅深色及切换中截图。样例使用纯色封面，实际账号取数、GPU 光晕与真机手感见
[发布验证 SL72](../qa/RELEASE-VALIDATION.md)，不增加 CI 门槛。

### 首页刷新（#852）

在 `app-slint/` 运行 `cargo test --lib qa::home_refresh`，通过 Slint 主窗口点击桌面刷新按钮、
底栏和侧栏「首页」，检查推荐与热门的刷新次数，以及从动态返回首页的导航回调。
设置 `KK_HOME_REFRESH_SNAPSHOT_DIR` 为已有目录可保存软件渲染截图。真实取数及其余频道见发布验证 F01a。

### Apple 播放缓冲原生探针（#784）

`spikes/apple-render-layer/run.sh` 在 macOS 直接编译产品的 `app-slint/apple/render.m`，
验证 CGL 像素、IOSurface 到 Metal 的导入、显示端持有期、缓冲池 8 块上限与独立显示时钟。
不构建 Slint、不启动原生窗口、不采样性能；无显示设备时显示时钟可能超时。
它不能证明 Slint 透明洞、图层叠放、真实播放、动画或 iOS 生命周期正确，仍需按
RELEASE-VALIDATION 的 SL78–SL81 验收。未增加覆盖率阈值或常设视觉 CI 门槛。

`app-slint/src/qa/window_backing.rs` 使用测试后端对真实 `WindowBacking` 逐像素检查：
未挖洞、挖洞、洞移动到窗口边缘并被裁切、撤销后恢复底色；只查 alpha 与底色，不以软件图
冒充 Metal 系统图层截图。

### Windows / Linux 共享 GL 渲染线程（#784）

编译检查沿用 Slint 的 fmt / Clippy / 全量测试；Linux 回归编译 EGL 与 GLX 接线，
Windows 使用手动 `win_x64.yml` 构建验证 WGL 接线。普通单元测试不创建真实共享上下文，
不把编译通过当作驱动或窗口验证。人工播放、跨屏、关闭握手和截图见 SL82–SL84。
未增加性能采样、覆盖率阈值或常设视觉 CI 门槛。

### HLS 官方字幕调研（#849）

`python3 tool/live-hls-research.py` 匿名取公开直播的有限分片，以 ffprobe 解复用后
核实 TS / fMP4 视频中的字幕封装、修订与媒体时间戳，只输出脱敏结构统计。
可选 `--mpv-lib <动态库路径>` 回放本机环回 HTTP 分片，核实清单回调与子请求的边界。
macOS arm64、libmpv 0.42.0 / FFmpeg 9.0.2 已实跑；网络失败或空响应不判作无字幕。
探针不证明线上代理、切流重连、时间不连续、移动端或实际显示同步，未测性能。
不增加 CI 门槛，也不改变当前仅 FLV 可显示官方字幕的产品边界。
方法、支持限制与复现见 [调研报告](../research/2026-12-14-live-hls-subtitles.md)。

### 服务端人像遮罩验证（#971）

`cargo test --workspace` 增加 webmask 真实脱敏样本解码、重复时间戳、坏索引、截断、
解压上限、时间选择与缺帧回退测试；Slint 的 `cargo test` 增加 SVG 栅格化与坏图回退。
这些离线测试不验证实际视频的轮廓精度、GL 合成、五端坐标对齐或官方客户端行为。
没有新增视觉 CI gate 或覆盖率阈值。具体边界见
[实现说明](../architecture/danmaku-mask-971.md)，人工路径见 RELEASE-VALIDATION 的 #971 条目。

### Cargo 锁文件校验（#978）

Rust 与 Slint 回归在编译前分别运行 `cargo metadata --locked`，随后带
`--locked` 运行 Clippy 和测试。Android、iOS 打包也使用锁定的 Cargo 解析，
与桌面打包一致。更新版本或依赖时，包括继承工作区版本的 crate，须同步更新两份锁文件。

### iOS 软件源（#1052）

带 tag 的 iOS 工作流上传 IPA 后运行软件源单测，并校验正式包标识、版本、大小和 SHA-256。
校验成功才更新独立的 `altsource` 分支。无 tag 的验证包不写软件源。
