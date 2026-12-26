# CI 与安装包操作

本页放按需查阅的操作细节；日常协作规则见根目录 `AGENTS.md` §7，
验证能力与历史决策见 [M0 验证能力](../m0/VALIDATION-CAPABILITY.md)，
发布身份见 [签名约定](../release/SIGNING.md)。

## 回归门

`.github/workflows/ci.yml` 在 PR、main push、每日 02:17 和手动 dispatch 时运行。
必需检查 `regression gate` 聚合 rust、proto、app-slint 三项；五端安装包不在
这条回归里。开 PR 前手动跑完整回归：

```sh
gh workflow run "Regression CI" --ref <分支>
```

PR 需 `mergeable=MERGEABLE` 且 `mergeStateStatus=CLEAN`；`BLOCKED` 可能只是
gate 未上报。合并后检查 main 对应 commit 的回归运行。

若 gate 永远无法上报，ruleset「main regression gate」的 `bypass_actors` 为空，
仓库所有者也不能豁免。应先恢复 Actions；必须解除全仓库合并阻塞时，
可暂时关闭 ruleset，再按 [M0 验证能力](../m0/VALIDATION-CAPABILITY.md)
§2.2 所述顺序恢复：先确认 PR 的 gate 能报绿，再把 ruleset 设回 `active`。

```sh
gh api -X PUT repos/<owner>/<repo>/rulesets/27013798 -f enforcement=disabled
```

## Actions 没有运行

先看同账号其他仓库是否仍有新运行，区分账号级与本仓库故障；不要根据产物
用量猜测账单原因或直接删除产物。若 `actions/permissions` 显示
`enabled: true`，但 `gh workflow run` 返回
`HTTP 422: Actions has been disabled for this repository.`，检查仓库
**Actions 标签页顶部的 fork workflow 总开关**。它与 Settings → Actions
里的权限开关不同，API 不会显示其状态（#279）。

托管 runner 没抢到时，job 可能在 15 分钟处取消，`steps` 为空，注解为
`The job was not acquired by Runner of type hosted even after multiple attempts`；
此时重跑即可。若要改 `needs.<job>.result` 的判断，读 gate 日志里的实际值：
运行页可能显示 `cancelled`，表达式却得到 `abandoned`（#223）。

长期保留的安装包放 Release 附件；验证包的 Actions artifact 保留两天。
检查产物数量和保留期：

```sh
gh api 'repos/<owner>/<repo>/actions/artifacts?per_page=100' -q '.total_count'
gh api repos/<owner>/<repo>/actions/permissions/artifact-and-log-retention
```

## 手动构建

五端 Slint 安装包只手动 dispatch。直接触发平台 workflow 出验证包；
`build.yml` 带非空 `tag` 会创建 GitHub Release，验证构建须把 `tag` 留空，
并把不需要的平台显式设为 `false`：

```sh
gh workflow run build.yml --ref <分支> \
    -f build_android=true -f build_ios=false -f build_mac=false \
    -f build_win_x64=false -f build_linux_x64=false -f tag=""
```

桌面三端直接触发 `win_x64.yml`、`mac.yml`、`linux_x64.yml`；缺签名材料时
仍可能产出未签名包，不能作为正式发布包。Android 直接触发
`app-slint-android.yml` 出 arm64-v8a 验证包，应用 ID 带 `.slint.dev`；
带 `tag` 经 `build.yml` 出正式包，应用 ID 为
`io.github.kakacat.kilikili`，使用另一把发布密钥。iOS 的 `ios.yml`
出未签名 IPA；本机 iOS 构建只能在 macOS 上执行
`app-slint/ios-build.sh`。签名与平台身份以[签名约定](../release/SIGNING.md)为准。

## 取 Android 验证包

上传步骤使用 `archive: false`，artifact 名称就是 APK 文件名。APK 本身是 zip，
`gh run download` 会把它展开；Windows 上还可能因 `res/` 中大小写同名
条目而失败。按 artifact ID 取原始字节，并与 API 的 `size_in_bytes` 核对：

```sh
gh api 'repos/<owner>/<repo>/actions/runs/<run-id>/artifacts' \
    --jq '.artifacts[] | [.id, .name, .size_in_bytes] | @tsv'
gh api repos/<owner>/<repo>/actions/artifacts/<artifact-id>/zip > KiliKili.apk
```

### iOS 软件源（#1052）

在 `build.yml` 勾选 iOS 或直接运行 `ios.yml`，正式标签用与 IPA 版本一致的
`vX.Y.Z` 或 `X.Y.Z`。首次成功后自动创建独立分支 `altsource`，以后更新
`apps.json`，只展示最新正式版。无需配置 Pages、额外令牌或签名材料。
草稿、预发布、版本回退或资产不一致会阻止更新。若推送失败，先核对分支写权限和远端版本，
确认仍为当前版本后可重跑该发布任务（会重新构建并上传 IPA）。更新说明取上传时的 Release
正文，空时显示发布页链接，事后编辑不会触发同步。

本地使用 Python 3.11+ 在仓库根目录运行 `python -m unittest discover -s tool -p test_altsource.py`。
