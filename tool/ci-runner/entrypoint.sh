#!/bin/bash
# 自托管 runner 容器入口（#736）。首次启动注册，之后凭 /runner 里的凭据直接连。
set -euo pipefail
mkdir -p /runner /cache

# 共享缓存的初始化三个实例可能同时做，用锁串起来。
(
  flock 9
  if [ ! -x /cache/cargo/bin/rustup ]; then
    curl -fsSL https://sh.rustup.rs | sh -s -- -y --no-modify-path --profile minimal --default-toolchain none
  fi
  # cmdline-tools 要够新：旧版写出的 package.xml 是旧 schema，新版 AGP 读不出
  # android-37.0 这类带次版本号的 platform（「Failed to find target with hash
  # string 'android-37'」）。换版本时改这里，入口会自动重装；已用旧版装过的
  # platform / build-tools 要删掉重装（见 README）。
  tools_ver=17093898
  if [ "$(cat "$ANDROID_HOME/cmdline-tools/latest/.kk-version" 2>/dev/null)" != "$tools_ver" ]; then
    tmp="$(mktemp -d)"
    curl -fsSL -o "$tmp/tools.zip" \
      "https://dl.google.com/android/repository/commandlinetools-linux-${tools_ver}_latest.zip"
    unzip -q "$tmp/tools.zip" -d "$tmp"
    mkdir -p "$ANDROID_HOME/cmdline-tools"
    rm -rf "$ANDROID_HOME/cmdline-tools/latest"
    mv "$tmp/cmdline-tools" "$ANDROID_HOME/cmdline-tools/latest"
    echo "$tools_ver" > "$ANDROID_HOME/cmdline-tools/latest/.kk-version"
    rm -rf "$tmp"
  fi
  # kilikili_slint 编译排队（见 rustc-gate.sh）：每次启动都覆盖，改脚本后重建镜像即生效。
  mkdir -p /cache/bin
  install -m 755 /opt/rustc-gate.sh /cache/bin/rustc-gate
  printf '[build]\nrustc-wrapper = "/cache/bin/rustc-gate"\n' > /cache/cargo/config.toml
) 9>/cache/.init.lock

cd /runner
[ -x ./run.sh ] || tar xzf /opt/runner-dist/runner.tar.gz
if [ ! -f .runner ]; then
  : "${RUNNER_TOKEN:?首次注册需要 RUNNER_TOKEN}"
  ./config.sh --unattended --replace --url "$RUNNER_URL" --token "$RUNNER_TOKEN" \
    --name "$RUNNER_NAME" --labels cpu001 --work /runner/_work
fi
unset RUNNER_TOKEN
# 与每天 05:00 的 gigglepal 打包共机：最低 CPU 优先级。宿主是 cgroup v1，
# rootless 下 --cpus / --memory 不生效，只能靠 nice（用户的取舍：不限核、不限内存）。
exec nice -n 19 ./run.sh
