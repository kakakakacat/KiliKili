#!/bin/bash
# cargo 的 rustc-wrapper：同一台机器上最多 KK_GATE_SLOTS 个 kilikili_slint 在编。
#
# 三个 runner 实例同时跑 cargo test 时，每个会并行编 kilikili_slint 的 lib 和
# 单元测试两份，每份 15–25G，6 份加起来把 cpu001 的 125G 内存和 swap 撑满，内核
# OOM 杀 rustc，整台共用机器陷入换页。rootless + cgroup v1 下 --memory 无效，只能
# 在这里排队。锁文件放在三个容器共用的 /cache 里，flock 跨容器生效。
#
# 由 entrypoint.sh 装到 /cache/bin，并写进 /cache/cargo/config.toml 的
# build.rustc-wrapper。其他 crate 直接放行。
set -euo pipefail

heavy=0
prev=
for a in "$@"; do
  if [ "$prev" = --crate-name ] && [ "$a" = kilikili_slint ]; then heavy=1; break; fi
  prev=$a
done
[ "$heavy" = 1 ] || exec "$@"

slots=${KK_GATE_SLOTS:-2}
mkdir -p /cache/locks
while :; do
  for ((i = 0; i < slots; i++)); do
    exec 9>"/cache/locks/kilikili_slint.$i"
    # 拿到锁就 exec：fd 9 随进程继承，rustc 退出时自动释放。
    if flock -n 9; then exec "$@"; fi
    exec 9>&-
  done
  sleep 5
done
