#!/bin/sh
# 原生正确性探针，不构建 Slint、不启动窗口、不采样性能。
set -eu
root=$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)
probe=$(mktemp -d "${TMPDIR:-/tmp}/kk-apple-layer.XXXXXX")
trap 'rm -rf "$probe"' EXIT
xcrun clang -fobjc-arc -Wall -Wextra -Werror -Wno-deprecated-declarations \
  "$root/spikes/apple-render-layer/smoke.m" "$root/app-slint/apple/render.m" \
  -framework AppKit -framework QuartzCore -framework AVFoundation -framework CoreMedia \
  -framework CoreVideo -framework Metal -framework IOSurface -framework OpenGL \
  -o "$probe/smoke"
# 无可用显示设备时显示时钟可能不来，限定探针运行时间，避免占住 SSH。
python3 - "$probe/smoke" <<'PY'
import subprocess
import sys
result = subprocess.run([sys.argv[1]], timeout=15)
if result.returncode not in (0, 77):
    raise SystemExit(result.returncode)
PY
