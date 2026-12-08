#!/bin/sh
# 把 media_kit 带的 iOS libmpv（mpv 0.39 + ffmpeg 等 19 个 xcframework）软链到
# ios/Frameworks/，供 project.yml 链接与嵌入。不进仓库：65MB。
#
# 当初取自根目录 Flutter 工程 `flutter pub get` 下到 pub 缓存里的那份；Flutter
# 已删除（#454），现在优先用 app-slint/ios-build.sh 下载解包的同一份构建
# （app-slint/ios/Frameworks/），pub 缓存里还有旧的也认。
set -eu
here=$(cd "$(dirname "$0")" && pwd)
src="$here/../../../app-slint/ios/Frameworks"
[ -d "$src/Mpv.xcframework" ] || src=$(find "${PUB_CACHE:-$HOME/.pub-cache}" -type d -path "*media_kit_libs_ios_video/ios/Frameworks" 2>/dev/null | head -1)
[ -n "$src" ] || { echo "找不到 libmpv xcframework：先跑一遍 app-slint/ios-build.sh，它会下载解到 app-slint/ios/Frameworks/" >&2; exit 2; }
mkdir -p "$here/Frameworks"
for fw in "$src"/*.xcframework; do
  ln -sfn "$fw" "$here/Frameworks/$(basename "$fw")"
done
ls "$here/Frameworks" | sed 's/^/  /'
