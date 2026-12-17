# AGENTS.md

本文件只放跨会话的工作约定；决策与理由在 `docs/`，任务状态在 GitHub
Issues。两者冲突时以 `docs/` 为准。

---

## 1. 当前结构

Slint 宿主在 `app-slint/`，Rust 业务层在 `rust/`；架构决策见
`docs/architecture/`。

---

## 2. 架构铁律：宿主是可替换的

**宿主可替换，Rust 业务层保持稳定。** 更换宿主时需要重写的决定，应放 Rust：
排序、过滤、阈值、名称回退、候选 URL 顺序、CDN 选路、重试降级、去重合并、
选流选码，以及协议未规定但不同宿主必须一致的规则。具体文案、布局、动画、
手势和平台 API 调用可留在宿主。

Rust 公开接口使用宿主中立的数据结构和函数。`app-slint/src/*.rs` 只做状态绑定
与平台调用；业务规则写在 `rust/crates/`。

### 例外要写下来

确需留在宿主的业务规则，**在代码注释中写明原因和移除条件**，并在对应
issue 留言。

---

## 3. Rust 接口与 fixture

- Rust 失败通过 `XxxResult { data, error_kind, error_detail, error_code }`
  等 typed 返回值表达，不抛宿主异常；不留被替代的实现或降级开关。
- golden fixture 取自真实响应并脱敏：CDN 地址、稿件 id、昵称、mid 均替换。
- 账号选择遵守 `bili_domain::account` 接口表；接口约定见
  `docs/architecture/adr/ADR-011-typed-ffi-direct.md`。

---

## 4. 共享模块清单

- 共享的手写模块清单（`bili-domain/src/lib.rs`、`bili-api/src/lib.rs`）
  **只追加自己的行**，冲突时取并集、按字母序排回去。
- protobuf 描述符来自冻结的 `tool/proto-generator/inputs/bilibili.fds.pb`。
  加新消息时用 `protoc --descriptor_set_out` 从 `.proto` 产出描述符并合入，
  再登记 `ROOTS` / `KEEP`，跑 `tool/proto-generate.sh`。

---

## 5. 改完要跑什么

Rust（**三条都要**，只跑刚写的那个测试不够）：

```sh
cd rust
cargo fmt --check          # rustfmt 按字符宽度判行长，中文注释极易超
cargo clippy --workspace --all-targets
cargo test --workspace
```

动了 `tool/proto-generator` 再补一条；它是独立的 cargo 工程：

```sh
cd rust
cargo fmt --manifest-path ../tool/proto-generator/Cargo.toml --check
```

Slint 宿主（另一个 cargo workspace，CI 的 `app-slint.yml` 跑同样三条）：

```sh
cd app-slint
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

### 性能与功耗测试

帧耗时、GPU、内存、启动耗时、温度、功耗只在专门的性能优化任务里测。
其他改动若有性能风险，在 issue 或 PR 写明场景、可能的劣化方向和所需设备，
标为未验证；采样方法见 [发布验证](docs/qa/RELEASE-VALIDATION.md) §4。

---

## 6. 文档与代码同改

每完成一项改动都要检查并更新 `docs/` 下被它证伪的句子，**与代码进同一个
PR**，不要只留在代码和 Issues 里：

| 文件 | 什么时候要改 |
|---|---|
| `docs/m0/VALIDATION-CAPABILITY.md` | 任何 CI / 验证能力的增减 |
| `docs/architecture/RFC-0001-rust-slint-migration.md` | 架构、crate 结构、阶段范围变化 |
| `docs/architecture/adr/ADR-*.md` | 架构决策及其例外 |
| `docs/architecture/protocol-changelog.md` | 只在改**协议实现**（请求面/签名）时记一行，响应解析不算 |
| `docs/qa/RELEASE-VALIDATION.md` | 新增或删除需要人工验证的路径 |

状态仍以 Issues 为准，不在文档里维护副本。

---

## 7. 分支、PR 与 CI

- **动手之前先有 issue，并挂上 milestone。** 不做「顺手改的、没有单子」的
  改动；PR 正文引用那条 issue。

- **开工前先认领 issue。** 动手的第一步是改 issue 状态：
  `gh issue edit <N> --add-assignee @me`，再发一条认领评论，写明谁（哪个
  工具 / 会话）、在哪个 worktree 与分支上做。开工前也先看一眼 assignee 和
  最新评论，已有人认领就先问仓库所有者，别直接接着做。中途放弃要撤掉
  指派并留言说明进度。

- **关 issue 前对着它自己写的「范围」逐项核一遍。**

- **PR 正文用英文关键词自动关 issue**，例如 `Closes #58`；正文其余部分
  用中文。合并后确认 issue 确实关闭，中文「关闭 #58」不会触发自动关闭。

- **合并前要仓库所有者明确许可。**
- **合并排队，一次只合一个**——生成产物决定了并行合必冲突。
- **合并到 main 的必需检查是 `regression gate`**，聚合 rust / proto /
  app-slint。检查未上报时先排查 CI，不要绕过；故障处理见
  [CI 操作手册](docs/ci/OPERATIONS.md)。

- **仅解决远端 PR 冲突时**，解决并推送后由必需 CI 验证，不在本机编译或
  测试；用户明确要求本机验证时例外。正常改动合并前按 §5 本机验证，
  开 PR 前运行 `gh workflow run "Regression CI" --ref <分支>`。
- 合并后确认 main 上的回归运行出现并通过。
- **回归运行缺席或失败时**，先按 [CI 操作手册](docs/ci/OPERATIONS.md)
  核对 Actions、runner 和检查结果；不要按产物用量猜原因或直接清空产物。
- PR 合并条件看 `mergeable=MERGEABLE` 且 `mergeStateStatus=CLEAN`；
  `BLOCKED` 可能只是必需检查尚未上报。
- **不要 rebase 已开 PR 的分支**，用 `git merge origin/main` 跟上 main。
- **堆叠 PR**：`gh pr create --base <上一个分支>`，合并顺序必须从下往上。
  注意上一个分支被删时 GitHub 会把堆在它上面的 PR 一并关掉——先把 base
  改到 `main` 再合，或恢复那个 ref 后重开。
- **五端安装包只手动 dispatch**，不接入 PR 回归；`build.yml` 的 `tag`
  非空会创建 Release。命令、签名身份和 APK 产物下载方法见
  [CI 操作手册](docs/ci/OPERATIONS.md)。

---

## 8. 本地工具链

Rust 版本由 `rust/` 和 `app-slint/` 各自的 `rust-toolchain.toml` 决定；
Windows 用 MinGW-w64 的 MSVCRT 变体。Android 的 NDK 版本及 JDK 要求见
`app-slint/android-build.sh`，iOS 只能在 macOS 上用 `app-slint/ios-build.sh`
构建。手工安装 NDK 时还须提供匹配的 `package.xml`。

**签名材料、私钥和口令不进仓库**；五端各用自己的发布身份，后续版本须沿用。
具体配置、验证包与发布包的身份区别、`secrets: inherit` 和无口令 GPG
子钥的要求见 [发布签名](docs/release/SIGNING.md)。

---

## 9. 代码风格

- 注释与文档写**中文**，与现有代码保持一致。
- 注释解释**为什么**，不解释代码在做什么；尤其要写下「刻意没做 X」及其
  理由——那是下一个人最容易白走一遍的地方。
- 不要为了「更干净」顺手重构与本次改动无关的代码：无谓的改动会变成并行
  分支之间的冲突点，也让 review 看不清真正的改动。
- **动手前先查已有的，再决定写不写。** 先看两个 `Cargo.lock`
  里已经在用的依赖，和 `rust/crates/`、`app-slint/src/` 里已有的模块能不能
  直接用（例：剪贴板和开浏览器，Slint 的 winit 早就带了 `arboard`、
  `webbrowser`，#389 直接复用了它们）。没有现成的，优先选成熟、有人维护的库；
  要自己写，在 PR 里写一句为什么不用现成的。
- **已发布版本的用户数据必须可升级。** store 键与取值、`credentials.json`、
  缓存目录等改名或改格式时，带读旧写新的迁移，并在
  `docs/qa/RELEASE-VALIDATION.md` 增加升级验证。被替代的代码可直接删除。

---

## 10. UI 设计与视觉验证

改 Slint 页面、弹窗、导航、图标、主题、动画、响应式布局或共享组件前，
先读 `.agents/skills/kilikili-ui-design/SKILL.md` 并执行其中的设计、实现与
验证流程。视觉方向以 `design/ui/DESIGN.md` 为准，未经所有者要求不重选风格。
复用共享 token 和组件，保留业务行为与平台约束；支持截图的平台要截真实图，
如实报告视觉差异与未验证平台。未经明确授权，不加硬性覆盖率门槛或永久
视觉 CI。没有可见影响的纯业务逻辑改动不走此流程；其余约定仍适用。
