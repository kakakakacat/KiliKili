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
rm -rf "$crate/target"
ln -s "$dest" "$crate/target"
printf '%s/target -> %s（已有 %s）\n' "$crate" "$dest" "$(du -sh "$dest" | cut -f1)"
