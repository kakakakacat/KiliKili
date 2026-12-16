# KiliKili 0.3.1

这是 v0.3.0 的打包修复版，未新增应用功能。若从 v0.2.1 升级，请看 [0.3.0 发布说明](https://github.com/kakakakacat/KiliKili/releases/tag/v0.3.0) 中分列的新增功能和 Bug 修复。

## Bug 修复

- 补齐两个 Rust 工作区锁文件中的 `virtual-list` 版本，修复 v0.3.0 正式版在 Windows 和 Linux 打包时被 Cargo 的 `--locked` 检查拒绝的问题。
- Rust 与 Slint 回归构建，以及 Android、iOS 正式打包均使用已提交的锁文件，不再让 Cargo 静默更新锁文件。
- 保留原 v0.3.0 标签；请从 v0.3.1 Release 的实际附件获取安装包。iOS IPA 仍需自行签名。

[与 v0.3.0 比较](https://github.com/kakakakacat/KiliKili/compare/v0.3.0...v0.3.1)
