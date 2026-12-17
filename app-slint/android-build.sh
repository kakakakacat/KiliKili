#!/bin/sh
# Slint 宿主的 Android 包（#448）：交叉编译 libkilikili_slint.so，再用
# `android/` 里的 Gradle 外壳打 APK。本机（macOS / Linux / Windows 的 Git Bash）
# 与 CI 共用这一个脚本。
#
# 用法：./android-build.sh [--debug-rust] [Gradle 参数...]
#   默认 Gradle 参数是 `:app:assembleRelease -Pdev`（验证包：应用 ID 带 `.dev`，
#   有 android/key.properties 就用它签，没有就退回 debug 签名）。
#   `--debug-rust` 用 dev profile 编 Rust（本机调试快得多；包大、跑得慢）。
#   环境变量 `KK_RUST_PROFILE` 指定别的 cargo profile（CI 验证包用
#   `fast-release`，#759）；不给就是 release。
#   `--check` 只在同样的环境变量下跑 `cargo clippy`，不打包。
#
# 需要：Rust 的 aarch64-linux-android 目标、Android SDK（ANDROID_HOME）、
# NDK 30.0.16248370（ANDROID_NDK_HOME，默认取 SDK 下那一版）、JDK 17+（JAVA_HOME）。
set -eu
cd "$(dirname "$0")"

NDK_VERSION=30.0.16248370
TARGET=aarch64-linux-android
API=24

profile=${KK_RUST_PROFILE:-release}
mode=build
case "${1:-}" in
--debug-rust) profile=debug; shift ;;
--check) mode=check; shift ;;
esac

case "$(uname -s)" in
Darwin) : "${ANDROID_HOME:=$HOME/Library/Android/sdk}"; host=darwin-x86_64; ext= ;;
Linux) : "${ANDROID_HOME:=$HOME/Android/Sdk}"; host=linux-x86_64; ext= ;;
MINGW* | MSYS* | CYGWIN*) : "${ANDROID_HOME:=$LOCALAPPDATA/Android/Sdk}"; host=windows-x86_64; ext=.cmd ;;
*) echo "不认识的宿主系统：$(uname -s)" >&2; exit 1 ;;
esac
: "${ANDROID_NDK_HOME:=$ANDROID_HOME/ndk/$NDK_VERSION}"
export ANDROID_HOME ANDROID_NDK_HOME
# skia-bindings 的构建脚本读的是 ANDROID_NDK。
export ANDROID_NDK="$ANDROID_NDK_HOME"
if [ ! -d "$ANDROID_NDK_HOME" ]; then
    echo "找不到 NDK：$ANDROID_NDK_HOME（需要 $NDK_VERSION）" >&2
    exit 1
fi

toolchain="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/$host/bin"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$toolchain/$TARGET$API-clang$ext"
export CC_aarch64_linux_android="$toolchain/$TARGET$API-clang$ext"
export CXX_aarch64_linux_android="$toolchain/$TARGET$API-clang++$ext"
export AR_aarch64_linux_android="$toolchain/llvm-ar"
[ -x "$AR_aarch64_linux_android" ] || export AR_aarch64_linux_android="$toolchain/llvm-ar.exe"

# Wry 的构建脚本按这三个变量生成它要的 Kotlin 文件（RustWebView 等）。
package_dir=android/app/src/main/kotlin/io/github/kakacat/kilikili
export WRY_ANDROID_PACKAGE=io.github.kakacat.kilikili
export WRY_ANDROID_LIBRARY=kilikili_slint
export WRY_ANDROID_KOTLIN_FILES_OUT_DIR="$PWD/$package_dir/generated"
mkdir -p "$WRY_ANDROID_KOTLIN_FILES_OUT_DIR"

# 播放器的 libmpv.so（ADR-004）：media_kit 的 libmpv-android-video-build 构建，运行期
# dlopen（`src/player/sys.rs`）。URL 与 sha256 抄自 media_kit 的
# `libs/android/media_kit_libs_android_video/android/build.gradle`，换版本时跟着改。
# 下载的 jar 留在 android/.libmpv/ 里，校验通过就不再下。
LIBMPV_URL=https://github.com/My-Responsitories/libmpv-android-video-build/releases/download/20260906/default-arm64-v8a.jar
LIBMPV_SHA256=98df6410375cc7a4be7e6eff56f9ccd88fa52678973cc23bcf7e934ab8c8682d
sha256_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | cut -d' ' -f1
    else
        shasum -a 256 "$1" | cut -d' ' -f1
    fi
}
fetch_libmpv() {
    jar=android/.libmpv/$(basename "$(dirname "$LIBMPV_URL")")-$(basename "$LIBMPV_URL")
    if [ ! -f "$jar" ] || [ "$(sha256_of "$jar")" != "$LIBMPV_SHA256" ]; then
        mkdir -p android/.libmpv
        curl -fsSL --retry 3 -o "$jar.part" "$LIBMPV_URL"
        got=$(sha256_of "$jar.part")
        if [ "$got" != "$LIBMPV_SHA256" ]; then
            rm -f "$jar.part"
            echo "libmpv jar 校验失败：期望 $LIBMPV_SHA256，得到 $got" >&2
            exit 1
        fi
        mv "$jar.part" "$jar"
    fi
    # jar 就是 zip；Linux 用 unzip，Windows / macOS 自带的 bsdtar 也认 zip。
    if command -v unzip >/dev/null 2>&1; then
        unzip -q -o -j "$jar" lib/arm64-v8a/libmpv.so -d "$1"
    else
        tar -xf "$jar" -C "$1" --strip-components 2 lib/arm64-v8a/libmpv.so
    fi
}

if [ "$mode" = check ]; then
    cargo clippy --lib --target "$TARGET" -- -D warnings
    exit
fi

# dev profile 的产物目录叫 debug，其余与 profile 同名。
case "$profile" in
debug) cargo_profile= ;;
*) cargo_profile="--profile $profile" ;;
esac
cargo rustc --locked --lib --crate-type cdylib --target "$TARGET" $cargo_profile

# 生成的 WryActivity 带一套 Tao 事件循环；我们用手写的那份（见 WryActivity.kt）。
rm -f "$WRY_ANDROID_KOTLIN_FILES_OUT_DIR/WryActivity.kt"

libs=android/app/src/main/jniLibs/arm64-v8a
rm -rf android/app/src/main/jniLibs
mkdir -p "$libs"
cp "target/$TARGET/$profile/libkilikili_slint.so" "$libs/"
fetch_libmpv "$libs"
# Slint 的 Skia 预编译库依赖 NDK 的共享 C++ 运行时（且要 NDK 30 的
# `__hash_memory`，#410 探针实测），必须随包带同一版。
cp "$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/$host/sysroot/usr/lib/$TARGET/libc++_shared.so" "$libs/"

cd android
if [ "$#" -eq 0 ]; then
    set -- :app:assembleRelease -Pdev
fi
./gradlew --no-daemon "$@"
