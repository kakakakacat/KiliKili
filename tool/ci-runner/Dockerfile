# KiliKili 的自托管 GitHub runner 镜像（#736），跑在 cpu001 的 rootless Docker 里。
#
# 宿主是 Ubuntu 18.04（glibc 2.27），runner 自带的 node20 要 glibc ≥ 2.28，所以
# runner 必须放进容器。基础镜像与 ubuntu-latest 同为 24.04：Linux 安装包的 glibc
# 要求因此不变。部署与运维见同目录 README.md。
FROM ubuntu:24.04
ENV DEBIAN_FRONTEND=noninteractive
# 第一组是托管 runner 上默认就有、workflow 直接调用的工具（gnupg2 给 rpmsign：
# Ubuntu 的 rpm 把 %__gpg 设成 /usr/bin/gpg2）；第二组是 app-slint /
# linux_x64.yml 编译与打包要的库（workflow 在托管 runner 上自己 apt 装）。
RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates curl wget git git-lfs jq unzip zip xz-utils zstd rsync file \
      gnupg gnupg2 sudo tzdata python3 util-linux \
      build-essential pkg-config clang lld cmake ninja-build libssl-dev \
      libfontconfig1-dev libfreetype-dev libxkbcommon-dev libwayland-dev libgl1-mesa-dev \
      libmpv-dev rpm debsigs \
      libicu74 libkrb5-3 zlib1g liblttng-ust1t64 \
    && rm -rf /var/lib/apt/lists/*
RUN mkdir -p /opt/runner-dist && curl -fsSL \
      https://github.com/actions/runner/releases/download/v2.338.2/actions-runner-linux-x64-2.338.2.tar.gz \
      -o /opt/runner-dist/runner.tar.gz
# /runner：每个实例一份（runner 程序、注册凭据、工作区、常驻 target）。
# /cache：实例共用（rustup、cargo、Android SDK）。
# CARGO_INCREMENTAL=1：Cargo 见到 CI 环境变量（runner 每个 job 都设）默认关增量
# 编译。托管 runner 每次全新机器无所谓，这里 target 常驻，关掉等于白存：改一行
# app-slint 后 clippy + test 编译从 174s + 246s 降到 87s + 83s（#739）。
ENV RUNNER_ALLOW_RUNASROOT=1 CARGO_INCREMENTAL=1 \
    RUSTUP_HOME=/cache/rustup CARGO_HOME=/cache/cargo PATH=/cache/cargo/bin:$PATH \
    ANDROID_HOME=/cache/android-sdk ANDROID_SDK_ROOT=/cache/android-sdk \
    KK_PERSIST_DIR=/runner/persist TZ=Asia/Shanghai
COPY rustc-gate.sh /opt/rustc-gate.sh
COPY entrypoint.sh /entrypoint.sh
ENTRYPOINT ["/entrypoint.sh"]
