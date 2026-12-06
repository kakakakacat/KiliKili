#!/usr/bin/env bash
# Slint 桌面安装包的版本与构建信息（#450），三个打包 workflow 共用。
#
# 取代 Flutter 时代的 lib/scripts/build.ps1 + pili_release.json：那边改写
# pubspec.yaml 的版本、再把版本 / commit / 构建时间写进 JSON 经 --dart-define
# 传给 Dart。Slint 宿主的版本名就是 app-slint/Cargo.toml 的 version
#（`env!("CARGO_PKG_VERSION")`），构建时间与 commit 由 app-slint/build.rs 读
# 环境变量 KK_BUILD_TIME / KK_COMMIT_HASH，不需要任何生成文件。
#
# 写进 $GITHUB_ENV 的变量：
#   file_version   产物文件名里的版本，只有版本名（与 Flutter 版同一规则）
#   version        包管理器看的版本：版本名 + 「+提交数」。提交数单调递增，
#                  deb / rpm 才认得出新包比 Flutter 0.1.0 的包新（那边同样是
#                  `0.1.0+<提交数>`）。要求 checkout 时 fetch-depth: 0。
#   build_number   提交数本身（macOS 的 CFBundleVersion）
#   KK_BUILD_TIME  构建时间，Unix 秒
#   KK_COMMIT_HASH 完整 commit
#
# 在仓库根目录运行。不在 Actions 里时（没有 GITHUB_ENV）只打印。
set -euo pipefail

manifest="app-slint/Cargo.toml"
# [package] 段里第一条 version。[workspace] 段在它前面但没有 version。
name="$(sed -n 's/^version = "\([^"]*\)"$/\1/p' "$manifest" | head -n 1)"
if [ -z "$name" ]; then
  printf '在 %s 里没找到 version\n' "$manifest" >&2
  exit 1
fi

if [ "$(git rev-parse --is-shallow-repository)" = "true" ]; then
  printf '仓库是浅克隆，提交数不准：checkout 要设 fetch-depth: 0\n' >&2
  exit 1
fi
count="$(git rev-list --count HEAD)"
hash="$(git rev-parse HEAD)"
now="$(date +%s)"

out="${GITHUB_ENV:-/dev/stdout}"
{
  printf 'file_version=%s\n' "$name"
  printf 'version=%s+%s\n' "$name" "$count"
  printf 'build_number=%s\n' "$count"
  printf 'KK_BUILD_TIME=%s\n' "$now"
  printf 'KK_COMMIT_HASH=%s\n' "$hash"
} >> "$out"

printf '版本 %s+%s，commit %s\n' "$name" "$count" "$hash"
