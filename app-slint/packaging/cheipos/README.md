# Cheip OS 平板包

Cheip OS 是基于 Alpine edge 的平板系统（aarch64、musl）。`build.sh` 在 x64 Linux 上
交叉编译，产物由 `.github/workflows/cheipos_arm64.yml` 上传，保留两天。

- 程序、libmpv 及系统没有的依赖都放在 `/usr/lib/kilikili`，不影响系统。
- `have.txt` 是平板系统自带的 `.so` 名单，`mpv-deps.py` 据此只取缺的包。系统升级后
  要重新导出这份名单。
- `kilikili` 是启动脚本，装到 `/usr/bin`。
