#!/bin/sh
# Slint 宿主的 iOS 包（#449，由 spikes/slint-ios 收编）：交叉编译
# libkilikili_slint.a，再用 `ios/` 里的 xcodegen 工程链成 App、打 IPA。
# 本机（macOS）与 CI（.github/workflows/ios.yml）共用这一个脚本。
#
# 用法：./ios-build.sh [--check]
#   默认：编 Rust（release，`KK_RUST_PROFILE` 可换，#759）、生成工程、
#   xcodebuild、打出 ios/KiliKili.ipa。
#   `--check` 只在同样的环境变量下跑 `cargo clippy`，不打包。
#
# 签名（都不给时产出**未签名**的 IPA，侧载工具用使用者自己的 Apple ID 重签，
# 见 docs/release/SIGNING.md §5；日志里会写明）：
#   DEVELOPMENT_TEAM=<团队 ID>          本机：Xcode 自动签名（可用免费 Personal Team）。
#   DEVELOPMENT_TEAM + KK_IOS_PROFILE=<描述文件 UUID>
#                                     CI：手动签名，证书已导入钥匙串（ios.yml）。
#   KK_IOS_DEVICE=<iPhone UDID>        签好后顺手装到这台设备上（本机调试用）。
#   KK_IOS_DEV=1                       验证包用 `.slint` bundle ID，与 Flutter 0.1.0 并存；
#                                     不设时是正式包的 bundle ID，原地覆盖旧版（#451）。
# 版本：MARKETING_VERSION 取 Cargo.toml 的 version，构建序号取 KK_BUILD_NUMBER（默认 1）。
#
# 需要：Xcode、xcodegen（brew install xcodegen）、Rust 的 aarch64-apple-ios 目标。
set -eu
cd "$(dirname "$0")"

TARGET=aarch64-apple-ios
# 与 ios/project.yml 的 deploymentTarget 一致；cc 编 C 依赖与 rustc 链接都看它。
export IPHONEOS_DEPLOYMENT_TARGET=16.0

mode=build
case "${1:-}" in
--check) mode=check; shift ;;
esac

if [ "$(uname -s)" != Darwin ]; then
    echo "iOS 包只能在 macOS 上打（要 Xcode）" >&2
    exit 1
fi

# 自带的简体中文字体（#206）：build.rs 在 iOS 构建时检查它在不在。
../tool/fetch-cjk-font.sh

if [ "$mode" = check ]; then
    cargo clippy --lib --target "$TARGET" -- -D warnings
    exit
fi

# 播放器的 libmpv（ADR-004）：与 Flutter 版同一份 media_kit 构建（mpv 0.39 +
# ffmpeg 等 19 个 xcframework）。URL 与 sha256 抄自 media_kit 的
# `libs/ios/media_kit_libs_ios_video/ios/Makefile`（pubspec.lock 钉的那个提交），
# 换版本时跟着改。下载的包留在 ios/.libmpv/ 里，校验通过就不再下。
LIBMPV_VERSION=v0.39.0
LIBMPV_URL=https://github.com/gungun974/melodink-libmpv-darwin-build/releases/download/$LIBMPV_VERSION/libmpv-xcframeworks_${LIBMPV_VERSION}_ios-universal-video-default.tar.gz
LIBMPV_SHA256=d7a996b2afad622e9bafb53f1f988235938af33fe162840c9c74a1894bde4bfc
fetch_libmpv() {
    tarball=ios/.libmpv/libmpv-$LIBMPV_VERSION-ios.tar.gz
    if [ ! -f "$tarball" ] || ! echo "$LIBMPV_SHA256  $tarball" | shasum -a 256 -c - >/dev/null 2>&1; then
        mkdir -p ios/.libmpv
        curl -fsSL --retry 3 -o "$tarball.part" "$LIBMPV_URL"
        if ! echo "$LIBMPV_SHA256  $tarball.part" | shasum -a 256 -c - >/dev/null 2>&1; then
            rm -f "$tarball.part"
            echo "libmpv 包校验失败：$LIBMPV_URL" >&2
            exit 1
        fi
        mv "$tarball.part" "$tarball"
    fi
    rm -rf ios/Frameworks
    mkdir -p ios/Frameworks
    tar -xzf "$tarball" --strip-components 1 -C ios/Frameworks
    if [ ! -d ios/Frameworks/Mpv.xcframework ]; then
        echo "libmpv 包里没有 Mpv.xcframework，包的目录结构变了？" >&2
        ls ios/Frameworks >&2
        exit 1
    fi
}
fetch_libmpv

# cargo profile：默认 release；CI 验证包给 `KK_RUST_PROFILE=fast-release`（#759）。
rust_profile=${KK_RUST_PROFILE:-release}

# Rust 静态库。`--print native-static-libs` 列出它要链的系统库，交给 Xcode；
# rustc 走缓存时不会再打印，那时用 project.yml 里的兜底列表。
rust_log=$(mktemp)
# 管道里 cargo 的退出码会被 tee 吞掉，单独记下来。
{
    cargo rustc --lib --crate-type staticlib --target "$TARGET" --profile "$rust_profile" \
        -- --print native-static-libs 2>&1
    echo $? >"$rust_log.status"
} | tee "$rust_log"
if [ "$(cat "$rust_log.status")" != 0 ]; then
    rm -f "$rust_log" "$rust_log.status"
    echo "Rust 静态库编译失败" >&2
    exit 1
fi
rm -f "$rust_log.status"
rust_ldflags=$(sed -n 's/.*native-static-libs: //p' "$rust_log" | tail -n 1)
rm -f "$rust_log"
if [ ! -f "target/$TARGET/$rust_profile/libkilikili_slint.a" ]; then
    echo "没编出 libkilikili_slint.a" >&2
    exit 1
fi
echo "Rust 静态库要链的系统库：${rust_ldflags:-（缓存命中，用 project.yml 的兜底列表）}"

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
build_number=${KK_BUILD_NUMBER:-1}

cd ios
xcodegen generate --quiet

bundle_id=io.github.kakacat.kilikili
if [ "${KK_IOS_DEV:-}" = 1 ]; then
    bundle_id=io.github.kakacat.kilikili.slint
fi

signed=
if [ -n "${DEVELOPMENT_TEAM:-}" ] && [ -n "${KK_IOS_PROFILE:-}" ]; then
    set -- CODE_SIGN_STYLE=Manual DEVELOPMENT_TEAM="$DEVELOPMENT_TEAM" \
        PROVISIONING_PROFILE_SPECIFIER="$KK_IOS_PROFILE" CODE_SIGN_IDENTITY="${KK_IOS_IDENTITY:-Apple Development}"
    signed=1
elif [ -n "${DEVELOPMENT_TEAM:-}" ]; then
    set -- DEVELOPMENT_TEAM="$DEVELOPMENT_TEAM" -allowProvisioningUpdates
    signed=1
else
    set -- CODE_SIGNING_ALLOWED=NO CODE_SIGNING_REQUIRED=NO CODE_SIGN_IDENTITY=
    msg="没有签名材料（DEVELOPMENT_TEAM 未设），产出未签名的 IPA：侧载时由使用者自己的 Apple ID 重签，见 docs/release/SIGNING.md §5"
    if [ -n "${GITHUB_ACTIONS:-}" ]; then
        echo "::warning title=iOS 包未签名::$msg"
    else
        echo "注意：$msg"
    fi
fi

xcodebuild -project KiliKili.xcodeproj -scheme KiliKili -configuration Release \
    -sdk iphoneos -destination generic/platform=iOS -derivedDataPath build \
    MARKETING_VERSION="$version" CURRENT_PROJECT_VERSION="$build_number" \
    PRODUCT_BUNDLE_IDENTIFIER="$bundle_id" \
    KK_RUST_LDFLAGS="$rust_ldflags" \
    LIBRARY_SEARCH_PATHS="\$(PROJECT_DIR)/../target/$TARGET/$rust_profile" \
    "$@" build

app=build/Build/Products/Release-iphoneos/KiliKili.app
rm -rf Payload KiliKili.ipa
mkdir Payload
cp -R "$app" Payload/
if [ -z "$signed" ]; then
    # 只给框架写一个 ad-hoc 占位签名，让侧载工具重签时不出错；不是发布签名
    # （与原 Flutter 版 ios.yml 同一做法）。
    find Payload/KiliKili.app/Frameworks -type d -name '*.framework' \
        -exec codesign --force --sign - --preserve-metadata=identifier,entitlements {} \;
fi
zip -qry KiliKili.ipa Payload
rm -rf Payload
echo "已打包：$(pwd)/KiliKili.ipa（${bundle_id}，版本 ${version} (${build_number})，$([ -n "$signed" ] && echo 已签名 || echo 未签名)）"

if [ -n "${KK_IOS_DEVICE:-}" ]; then
    if [ -z "$signed" ]; then
        echo "未签名的包装不上真机：设 DEVELOPMENT_TEAM 再来" >&2
        exit 1
    fi
    xcrun devicectl device install app --device "$KK_IOS_DEVICE" "$app"
fi
