#!/bin/sh
# #410：探针专用调试包，不使用正式发布签名，也不替换主应用。
set -eu
cd "$(dirname "$0")"
: "${ANDROID_HOME:=$HOME/Library/Android/sdk}"
: "${ANDROID_NDK_HOME:=$ANDROID_HOME/ndk/30.0.16248370}"
: "${JAVA_HOME:=$(/usr/libexec/java_home -v 17)}"
export ANDROID_HOME ANDROID_NDK_HOME JAVA_HOME
toolchain="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/darwin-x86_64/bin"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$toolchain/aarch64-linux-android24-clang"
export CC_aarch64_linux_android="$toolchain/aarch64-linux-android24-clang"
export CXX_aarch64_linux_android="$toolchain/aarch64-linux-android24-clang++"
export AR_aarch64_linux_android="$toolchain/llvm-ar"
export WRY_ANDROID_PACKAGE=dev.kilikili.wryprobe
export WRY_ANDROID_LIBRARY=wry_geetest_probe
export WRY_ANDROID_KOTLIN_FILES_OUT_DIR="$PWD/android/app/src/main/kotlin/dev/kilikili/wryprobe/generated"
mkdir -p "$WRY_ANDROID_KOTLIN_FILES_OUT_DIR"
if [ "${1:-}" = "--clippy" ]; then
    cargo clippy --lib --target aarch64-linux-android
    exit
fi
cargo rustc --lib --crate-type cdylib --target aarch64-linux-android
# NativeActivity 胶水是手写文件；其余八个文件直接用 Wry 构建脚本生成。
rm -f "$WRY_ANDROID_KOTLIN_FILES_OUT_DIR/WryActivity.kt"
mkdir -p android/app/src/main/jniLibs/arm64-v8a
cp target/aarch64-linux-android/debug/libwry_geetest_probe.so android/app/src/main/jniLibs/arm64-v8a/
# Slint 的 Skia 预编译包依赖 NDK 的共享 C++ 运行时，必须与 so 一起打包。
cp "$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/darwin-x86_64/sysroot/usr/lib/aarch64-linux-android/libc++_shared.so" android/app/src/main/jniLibs/arm64-v8a/
cd android
./gradlew --no-daemon :app:assembleDebug
