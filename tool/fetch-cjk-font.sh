#!/bin/sh
# 下载 iOS 版 Slint 自带的简体中文字体（#206）到 app-slint/fonts/。
#
# 为什么要自带：iOS 的苹方只有 Apple 的 hvgl 轮廓，Slint 底下的 Rust 字体栈
# 画不了；系统里能画的 CJK 字体只有日文的冬青黑体，缺简体专用字。见
# app-slint/src/fonts_ios.rs。
#
# 为什么不进仓库：可变字重版 17.8 MB，比整个仓库的历史增量都大。钉死上游
# 提交与 SHA-256，下载结果可复现。只有 iOS 构建需要它（build.rs 会检查）。
#
# 许可证：SIL OFL 1.1，原文在 app-slint/fonts/NotoSansSC-OFL.txt（进仓库）。
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
out="$here/app-slint/fonts/NotoSansSC-VF.ttf"
commit=2894aab31764f10f29c421bdfd2340d3b382d384
sha=a3041811a78c361b1de50f953c805e0244951c21c5bd412f7232ef0d899af0da
url="https://raw.githubusercontent.com/google/fonts/$commit/ofl/notosanssc/NotoSansSC%5Bwght%5D.ttf"

if [ -f "$out" ] && echo "$sha  $out" | shasum -a 256 -c - >/dev/null 2>&1; then
  echo "已是最新：$out"
  exit 0
fi
tmp="$out.part"
curl -fsSL -o "$tmp" "$url"
echo "$sha  $tmp" | shasum -a 256 -c - >/dev/null || { rm -f "$tmp"; echo "SHA-256 不符：$url" >&2; exit 1; }
mv "$tmp" "$out"
echo "已下载：$out"
