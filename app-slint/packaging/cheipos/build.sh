#!/usr/bin/env bash
# Cheip OS（Alpine edge，aarch64 + musl）平板包：在 x64 Linux 上交叉编译，
# 和 libmpv 一起打成一个从根目录解开的 tgz。
#
#   app-slint/packaging/cheipos/build.sh <工作目录> <输出.tgz>
#
# 需要 clang、lld、llvm、python3 和 rustup。由 cheipos_arm64.yml 调用。
#
# 刻意不用 aarch64 的 Alpine 容器原生编译：自托管 runner 是 x64，本身又在
# rootless 容器里，跑 aarch64 容器只能靠模拟，太慢。
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../../.." && pwd)"
work="${1:?用法: build.sh <工作目录> <输出.tgz>}"
out="${2:?用法: build.sh <工作目录> <输出.tgz>}"
mirror=https://dl-cdn.alpinelinux.org/alpine/edge
target=aarch64-unknown-linux-musl
profile="${KK_RUST_PROFILE:-fast-release}"
mkdir -p "$work"/{idx,apk,boot,wrap}
work="$(cd "$work" && pwd)"
sys="$work/sysroot"
fetch() { curl -fsSL --retry 4 --retry-all-errors -o "$1" "$2"; }

# 1. 头文件与链接库：用 Alpine 自己的 apk 装进一个目录。alpine-keys 随 HTTPS
#    取得，之后每个包都由 apk 按它校验签名。
fetch "$work/boot/index.tgz" "$mirror/main/x86_64/APKINDEX.tar.gz"
tar xzOf "$work/boot/index.tgz" APKINDEX > "$work/boot/index"
for name in apk-tools-static alpine-keys; do
  version="$(awk -v n="$name" 'BEGIN{RS="";FS="\n"}{p="";v="";for(i=1;i<=NF;i++){if($i ~ /^P:/)p=substr($i,3);if($i ~ /^V:/)v=substr($i,3)};if(p==n){print v;exit}}' "$work/boot/index")"
  fetch "$work/boot/$name.apk" "$mirror/main/x86_64/$name-$version.apk"
  # apk 是几段 gzip 接起来的，tar 会对签名段报警告，文件照样解得出来。
  tar xzf "$work/boot/$name.apk" -C "$work/boot" 2>/dev/null || true
done
rm -rf "$sys"
mkdir -p "$sys/etc/apk/keys"
cp "$work"/boot/usr/share/apk/keys/aarch64/* "$sys/etc/apk/keys/"
"$work/boot/sbin/apk.static" --arch aarch64 --root "$sys" --initdb --no-cache --no-scripts \
  -X "$mirror/main" -X "$mirror/community" \
  add gcc g++ musl-dev fontconfig-dev freetype-dev libxkbcommon-dev wayland-dev mesa-dev

# 2. 编译。cc-rs 会传自己的 --target / -march，去掉后统一用下面这组。
for c in clang clang++; do
  cat > "$work/wrap/$c" <<W
#!/usr/bin/env bash
args=()
for a in "\$@"; do
  case "\$a" in --target=*|-march=*|-mcpu=*) ;; *) args+=("\$a") ;; esac
done
exec /usr/bin/$c --target=aarch64-alpine-linux-musl --sysroot="$sys" --gcc-toolchain="$sys/usr" \
  -mcpu=cortex-a76 -Wno-unused-command-line-argument -fuse-ld=lld "\${args[@]}"
W
  chmod +x "$work/wrap/$c"
done
export CC_aarch64_unknown_linux_musl="$work/wrap/clang"
export CXX_aarch64_unknown_linux_musl="$work/wrap/clang++"
export AR_aarch64_unknown_linux_musl=llvm-ar
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER="$work/wrap/clang"
# 宿主要 dlopen libmpv 和 EGL，不能静态链接 musl。
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_RUSTFLAGS="-C target-feature=-crt-static -C target-cpu=cortex-a76"
export PKG_CONFIG_ALLOW_CROSS=1 PKG_CONFIG_SYSROOT_DIR="$sys"
export PKG_CONFIG_LIBDIR="$sys/usr/lib/pkgconfig:$sys/usr/share/pkgconfig"
(
  cd "$root/app-slint"
  rustup target add "$target"
  cargo build --locked --profile "$profile" --target "$target"
)

# 3. libmpv 和平板上没有的依赖。have.txt 是平板系统自带的 .so 名单，已有的不带。
for r in main community; do
  fetch "$work/idx/$r.tgz" "$mirror/$r/aarch64/APKINDEX.tar.gz"
  tar xzOf "$work/idx/$r.tgz" APKINDEX > "$work/idx/$r"
done
cp "$here/have.txt" "$work/"
(cd "$work" && python3 -I "$here/mpv-deps.py") > "$work/list"
rm -rf "$work/lib" "$work/pkg"
mkdir "$work/lib"
while read -r f _; do
  b="$work/apk/$(basename "$f")"
  [ -s "$b" ] || fetch "$b" "$mirror/${f%/*}/aarch64/${f##*/}"
  tar xzf "$b" -C "$work/lib" 2>/dev/null || true
done < "$work/list"
[ -e "$work/lib/usr/lib/libmpv.so.2" ] || { echo "没有取到 libmpv.so.2" >&2; exit 1; }

# 4. 组包
usr="$work/pkg/usr"
mkdir -p "$usr"/{bin,lib/kilikili/lib,share/applications,share/icons/hicolor/256x256/apps}
find "$work/lib/usr/lib" -maxdepth 1 -name '*.so*' -exec cp -P {} "$usr/lib/kilikili/lib/" \;
llvm-strip -o "$usr/lib/kilikili/kilikili" "$root/app-slint/target/$target/$profile/kilikili-slint"
chmod 755 "$usr/lib/kilikili/kilikili"
install -m755 "$here/kilikili" "$usr/bin/kilikili"
cp "$root/LICENSE" "$usr/lib/kilikili/"
cp "$root/app-slint/packaging/linux/io.github.kakacat.kilikili.desktop" "$usr/share/applications/"
cp "$root/app-slint/packaging/linux/kilikili.png" "$usr/share/icons/hicolor/256x256/apps/"

# 产物必须是 aarch64，且只依赖平板有的库。
readelf -h "$usr/lib/kilikili/kilikili" | grep -q AArch64
for so in $(readelf -d "$usr/lib/kilikili/kilikili" | sed -n 's/.*NEEDED.*\[\(.*\)\]/\1/p'); do
  echo "依赖 $so"
  grep -qxF "$so" "$here/have.txt" || [ -e "$usr/lib/kilikili/lib/$so" ] || { echo "平板上没有 $so" >&2; exit 1; }
done
tar --owner=root:0 --group=root:0 --sort=name -C "$work/pkg" -czf "$out" usr
ls -l "$out"
