# account fixture（#406）

`dart_baseline.json` 由删除前的 Dart 基线生成，供 `tests/account_golden.rs` 逐条对照：

- `request_account`：`ApiType.loginApi`（→ `anonymous`）与 `ApiType.apiTypeSet` 展开成
  「接口原值 → 槽位」，判定顺序同 `AccountManager._findAccount`。
- `aurora_eid`：`IdUtils.genAuroraEid`。
- `validate_cookie`：`LoginPageController.validateCookie`（判据是 dart:io
  `Cookie.fromSetCookieValue`，Dart SDK 3.13.7）。
- `cookie_header`：`AccountManager.getCookies`。

生成脚本是一次性的（直接 import 了已删除的 `api_type.dart`），没有进仓库；
Dart 原实现删掉之后，这份文件就是基线的唯一记录，**不要重新生成**，要改规则就
手改这里并在 PR 里写明为什么与基线不同。没有凭据：cookie 值都是占位串。
