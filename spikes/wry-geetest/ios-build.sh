#!/bin/sh
set -eu
cd "$(dirname "$0")"
: "${DEVELOPMENT_TEAM:?请在环境变量中指定签名团队}"
: "${SPIKE_DEVICE:?请在环境变量中指定 iPhone UDID}"
cargo rustc --lib --crate-type staticlib --target aarch64-apple-ios
cd ios
xcodegen generate -q
xcodebuild -project WryGeetestProbe.xcodeproj -scheme WryGeetestProbe \
  -configuration Debug -destination "id=$SPIKE_DEVICE" \
  -derivedDataPath ../target/xcode DEVELOPMENT_TEAM="$DEVELOPMENT_TEAM" \
  -allowProvisioningUpdates build -quiet
xcrun devicectl device install app --device "$SPIKE_DEVICE" \
  ../target/xcode/Build/Products/Debug-iphoneos/WryGeetestProbe.app
