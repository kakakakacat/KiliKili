# 搜索建议 fixture

`*.raw.json` 是合成的脱敏响应；`*.normalized.json` 由现有 Dart
`SearchSuggestModel.fromJson` 生成，作为 Rust 解析器的对照基线。

**`*.normalized.json` 已冻结**（#361）：联想词迁到 typed 直连后，Dart 模型与
生成脚本 `tool/fixture-gen/search_suggest_fixture.dart` 一并删除（ADR-011 决策四）。
删除前那次 parity 测试（Dart 模型 vs Rust 规范化结果）在本机通过；此后这两份
快照只由 `tests/search_suggest_golden.rs` 守住 Rust 解析不变。

`rich` 覆盖中文建议、富文本标记和额外字段；`empty` 覆盖缺失的 `tag`。
