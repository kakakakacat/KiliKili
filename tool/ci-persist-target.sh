#!/usr/bin/env bash
# 自托管 runner 上把 <crate>/target 指到 runner 实例本地的常驻目录（#736）。
#
#   tool/ci-persist-target.sh app-slint
#
# actions/checkout 每次都 `git clean -ffdx`，工作区里的 target 会被清空；换成
# 软链以后清掉的只是链接本身，常驻目录里的产物留着，下次运行是增量编译——这
# 也是自托管 runner 不用 rust-cache 的原因（#697 的 key 对不上问题随之消失）。
#
# 托管 runner（RUNNER_ENVIRONMENT=github-hosted）与本机运行时什么也不做。
# 常驻目录的根由 runner 镜像的 KK_PERSIST_DIR 给出，每个 runner 实例一份：
# 同一实例同一时刻只跑一个 job，不会两个 cargo 抢同一个 target。
set -euo pipefail

crate="${1:?用法: tool/ci-persist-target.sh <crate 目录>}"

if [ "${RUNNER_ENVIRONMENT:-}" != "self-hosted" ]; then
  exit 0
fi

root="${KK_PERSIST_DIR:?自托管 runner 镜像应设置 KK_PERSIST_DIR}"
dest="$root/target/$crate"
mkdir -p "$dest"

# 常驻目录不清理会一直涨：每换一个分支、依赖或 rustflags，增量编译就多一个
# incremental/<crate>-<hash> 目录，2026-12-18 时每个实例 430G、三个实例吃掉 1.3T。
# 先删 KK_PERSIST_STALE_DAYS 天没动过的增量目录，还超过 KK_PERSIST_MAX_GB 就整个
# 清掉，下一次冷编译。
stale_days="${KK_PERSIST_STALE_DAYS:-3}"
max_gb="${KK_PERSIST_MAX_GB:-150}"
find "$dest" -mindepth 3 -maxdepth 4 -type d -path '*/incremental/*' -prune \
  -mtime +"$stale_days" -print0 | xargs -0 -r rm -rf
size_gb="$(du -s --block-size=1G "$dest" | cut -f1)"
if [ "$size_gb" -gt "$max_gb" ]; then
  printf '%s 有 %sG，超过 %sG，清空后冷编译\n' "$dest" "$size_gb" "$max_gb"
  find "$dest" -mindepth 1 -maxdepth 1 -exec rm -rf {} +
  size_gb=0
fi

rm -rf "$crate/target"
ln -s "$dest" "$crate/target"
printf '%s/target -> %s（已有 %sG）\n' "$crate" "$dest" "$size_gb"
