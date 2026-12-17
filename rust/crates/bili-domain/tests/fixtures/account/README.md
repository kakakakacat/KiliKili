# account fixture（#406）

`baseline.json` 由删除前的基线代码生成，供 `tests/account_golden.rs` 逐条对照：

- `request_account`：`ApiType.loginApi`（→ `anonymous`）与 `ApiType.apiTypeSet` 展开成
  「接口原值 → 槽位」，判定顺序同 `AccountManager._findAccount`。
- `aurora_eid`：`IdUtils.genAuroraEid`。
- `validate_cookie`：`LoginPageController.validateCookie`（判据是基线 SDK
  3.13.7 的 `Cookie.fromSetCookieValue`）。
- `cookie_header`：`AccountManager.getCookies`。

生成脚本是一次性的（直接 import 了已删除的 `api_type.dart`），没有进仓库；
原实现删掉之后，这份文件就是基线的唯一记录，**不要重新生成**，要改规则就
手改这里并在 PR 里写明为什么与基线不同。没有凭据：cookie 值都是占位串。

手改记录：

- #1005：`request_account` 加了直播观看心跳的两条（`x25Kn/E`、`x25Kn/X` →
  `heartbeat`）。不是与基线不同，而是跟进上游：PiliPlus `bd93f4792` 在
  `ApiType.apiTypeSet[heartbeat]` 里加了这两条（`// live trace`）。
