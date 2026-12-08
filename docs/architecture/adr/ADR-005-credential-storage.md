# ADR-005: 凭据与设备标识的持久化、Hive 数据导入与回滚

Status: **Proposed（待仓库所有者确认：决策一的存储方式、决策五的 Flutter 是否改接）**；Flutter 侧已随 #454 删除，决策五随之了结（实际按 E1 收尾）。首次启动迁入 Flutter 0.1.0 Hive 数据的功能（#451）也已随 #454 删除，不考虑从 0.1.0 升级；决策四的导入格式保留，作为关于页的账号 / 设置备份格式
Date: 2026-12-01
Related: RFC-0001 §16.3、§7.2 模块 4、EPIC #350、issue #406（账号模型）、#407（本单）、
#408 / #409（登录与账号管理，会用到这里的存储）

## 背景

RFC §16.3 要求：不让 Rust 直接读 hive_ce 二进制，由 Dart 导出带版本的中间
格式、Rust 导入；迁移前备份、成功前不删旧数据；重复执行幂等；敏感凭据优先走
系统安全存储。

现状（`a1bc1bc71`）：

| | Flutter | Slint（#407 之前） |
|---|---|---|
| 登录账号 | Hive `account` box（`LoginAccount`，typeId 9；cookie jar typeId 8、`AccountType` typeId 10），**未加密** | 没有 |
| 槽位（主账号/记录观看/推荐/取流） | 记在每个账号的 `type` 字段里，`Accounts.refresh` 还原 | 没有 |
| 匿名 `buvid3` / `buvid4` | 只在内存 cookie jar，**每次启动重取** | 每次启动重取 |
| 设备 buvid（App 端 `buvid` 头） | `Pref.buvid`（Hive `setting` box） | 进程内生成，每次启动换一个 |
| 导出 / 导入 | `config_archive.dart`（`v0.1.0:lib/utils/config_archive.dart`）：zip 里的 `account.json`（`{mid: LoginAccount.toJson()}`）与 `setting.json` | 没有 |

账号模型与槽位规则已由 #406 下沉到 `bili_domain::account`，缺的是「存在哪、
怎么存、怎么从 Flutter 搬过来」。

## 决策

### 一、存储方式：先用 0600 明文 JSON，安全存储作为选项交所有者定

**本单实现的是选项 A**（最保守、最好回退：与 Flutter 现行 Hive 同级的明文
保护，不引入任何平台依赖），并留好换成 B / C 的接缝（`bili_store::file` 只有
`open` / `save` 两个入口）。

| 选项 | 平台覆盖 | 风险 / 代价 |
|---|---|---|
| **A. 明文 JSON 文件**（Unix 权限 0600，Windows 依赖 `%APPDATA%` 默认只有本用户可读的 ACL）——**当前实现** | 五端都行；移动端只差一个目录（随移动端适配） | 同一用户下的任何进程、未加密的整机备份都能读到 cookie / token。与 Flutter 现行 Hive（未加密）同级，不更差也不更好 |
| B. 全部放系统安全存储（macOS/iOS Keychain、Windows Credential Manager、Linux Secret Service、Android Keystore） | 桌面三端可用 `keyring` 一类 crate；**Linux 无桌面会话（无 Secret Service）时直接失败**；Android 要 JNI 桥到 Keystore + EncryptedSharedPreferences，iOS 要 Keychain 的 Rust 绑定 | Windows Credential Manager 单条上限 2560 字节，多账号的 cookie + token 放不下，要拆条；条目多了难以整份原子更新；无头 CI 测不了 |
| C. 结合：文件照 A 存结构，敏感字段用一把放在系统安全存储里的密钥加密（AES-GCM） | 同 B，但只存一把 32 字节密钥，没有大小问题 | 密钥丢了（重装系统、Keychain 被清、Linux 换机）= 凭据全丢，只能重新登录；要多一个加密依赖；安全存储不可用时要决定是退回 A 还是拒绝保存 |
| D. SQLite（RFC §16.3 原文） | 五端 | 几个账号用不上事务与查询；等收藏 / 历史等大块数据迁移时再按需引入，凭据不需要 |

推荐的长期方向是 C（RFC「敏感凭据优先走系统安全存储」），但它会让「凭据
丢失」成为新的失败方式，且 Android / iOS 的接入要等移动端适配，所以本单不
擅自启用。

### 二、格式：带 `schema_version` 的单个 JSON，整份原子落盘

见 `rust/crates/bili-store/src/credentials.rs` 的模块文档。要点：

- `schema_version` 当前为 1；读到更新的版本不猜，按坏文件处理（见决策三）。
- cookie 存成 `[name, value]` 数组，保留顺序；槽位存 `AccountType` 下标（与
  Hive `AccountTypeAdapter` 同一套下标）。
- 读的时候严格：下标越界、推不出 mid、同 mid 重复都算坏文件——宽松跳过会让
  下一次保存把剩下的部分悄悄丢掉。
- 写：同目录临时文件 → `sync_all` → 改名覆盖。

### 三、读坏不阻塞启动，坏文件留底

- JSON 坏 / 版本太新 / 内容不合法：原文件改名为 `credentials.json.broken-<Unix 秒>`，
  从空开始（相当于未登录），程序照常启动。留底文件不会被下一次覆盖。
- 文件存在却读不了（权限、I/O 错误）：本次运行只在内存里用、**不写盘**，免得
  把读不到但可能完好的凭据覆盖掉。

### 四、从 Flutter 导入：复用现有导出格式，全部校验、按 mid 合并、幂等

不新写 Dart 导出器：`config_archive` 的 `account.json` 已经是版本化 zip 里的
一份 JSON（RFC §16.3「Dart 导出中间格式」已经存在）。`bili_store::import`：

1. 全部校验通过才生效（不是对象、cookie 值不是字符串、槽位越界、推不出 mid、
   主键与 `DedeUserID` 不一致，任一即整次失败、不改动）。
2. 按 mid 合并：同 mid 原位替换，新的追加（同基线 `putAll`）。
3. 导入账号占的槽位从其余账号身上摘掉；同一文件里争同一槽位的，后者胜
   （同基线 `refresh` 的遍历顺序）。基线不摘，Hive 里可能两个账号都记着主账号。
4. 幂等：同一份文件导两次，结果逐字节相同（测试钉住）。
5. `setting.json` 只取 `buvid`（设备 buvid），其余设置不归这里。

**回滚**：导入前把现有文件复制为 `credentials.json.bak-<Unix 秒>`；导入在副本
上进行、落盘成功才替换内存值。落盘失败时内存与磁盘都不变；导入内容本身不对
时，把 `.bak-*` 改名回 `credentials.json` 即回滚。**Flutter 侧的 Hive 数据完全
不动**（只读导出），满足「验收前不删旧数据」。

Slint 的导入入口暂为启动环境变量 `KK_IMPORT_ACCOUNTS` / `KK_IMPORT_SETTINGS`，
界面入口随账号管理页 #409。

**更新（#454）**：「从 Flutter 导入」已不再是迁移手段——Flutter 0.1.0 的数据不迁移，
也不读 Hive。这套格式与规则原样保留，作为关于页导出 / 导入的账号与设备 buvid 备份
（`bili_store::import::import_accounts` / `import_device_buvid`，
`CredentialFile::import_accounts`；fixture 测试在
`rust/crates/bili-store/tests/accounts_import.rs`）。启动环境变量
`KK_IMPORT_ACCOUNTS` / `KK_IMPORT_SETTINGS` 仍在，关于页的导入见 #627。

### 五、Flutter 是否同时改到这份存储：先不改（选项交所有者定）

| 选项 | 做法 | 风险 |
|---|---|---|
| **E1. 先不改**（当前实现） | Flutter 继续用 Hive；两个宿主之间靠「导出 → 导入」搬账号 | 两个宿主各有一份存储实现（Hive 与 `bili-store`），在 Flutter 退役前并存；AGENTS.md「不留两份」在这里以「两个宿主各自的平台存储」为由例外，写在此处 |
| E2. 同改 | Flutter 账号经 FRB 读写 `bili-store`；首次启动把 Hive `account` box 导出后导入，成功后保留 Hive box 一个版本作回滚，再删 `LoginAccountAdapter` 等三个 adapter | `LoginAccount` 是可变模型、`onChange` 即时落盘、请求拦截器同步取 cookie，改接面大；不带原生库的 Dart 测试取不到同步 FRB（见 #406 的坑）；回滚要保留 Hive 读路径一个版本 |

E1 不改变 Flutter 任何现行行为，所以本单按 E1 做。（Flutter 侧连同 Hive 存储已随 #454 删除，E1 / E2 之争不再存在。）

### 六、匿名 buvid3 / buvid4 在 Slint 持久化（与 Flutter 刻意不同）

Flutter 每次启动重取 `buvid3` / `buvid4`；Slint 第一次取到后存下、之后沿用，
服务端看到的是同一台设备（#407 验收要求）。这只影响 Slint；E2 时 Flutter
是否跟着改，随决策五一起定。

### 七、日志里不出现凭据

`Account`、`AnonymousIds`、`Credentials` 的 `Debug` 只打 mid、个数与 8 位
FNV 指纹（用于比对「重启后是不是同一个 buvid」），测试钉住 cookie / token /
buvid 原值不出现在 `Debug` 里。

### 八、设置（`app-slint/src/store.rs`）暂不并入

设置文件可以随手删、坏了丢掉无妨；凭据不行，两者分开存。设置要不要也做成
两个宿主共用的 crate，随 Flutter 设置迁移再定。

**更新（#610）**：设置的「是什么」已下沉共用——设置项表、默认值、取值约束、
读写校验与各模块参数装配在 `bili_domain::settings`，JSON 形状与导出 / 导入 /
恢复默认在 `bili_store::settings`。**文件仍归宿主**：Slint 存在 `store.rs` 那个
文件的 `settings` 键下，与凭据文件分开，理由同上。

## 后果

- Slint 重启后 buvid3 / buvid4 / 设备 buvid 不变，有了能放账号的地方，#408
  登录可以直接 `upsert_login` 后 `save`（#408 已这样接入：
  `app-slint/src/credentials.rs` 的 `login`，请求上下文的拼法在
  `bili_api::account_request`）。
- 换成 B / C 时：在 `bili_store::file` 加一层「敏感字段加解密 / 外置」，
  `schema_version` 升到 2，读 1 的路径保留（自动升级）。
- Flutter 与 Slint 的账号暂不共享存储，同一台机器上两个宿主各登各的。（Flutter 侧已随 #454 删除，现在只剩 Slint 一个宿主。）
