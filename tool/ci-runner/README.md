# cpu001 自托管 runner（#736）

KiliKili 的自托管 GitHub Actions runner，跑在内网 cpu001（`kakacat@192.168.0.2`，
96 核 / 125G）上。接替 #690 的笔记本 runner（2026-12-07 已从仓库注销）。

## 哪些 job 跑在这里

`runs-on` 里写了 `self-hosted, Linux, X64` 分支的 job，**只在本仓库触发时**才会派过来：

| workflow | 什么时候用自托管 |
|---|---|
| `rust.yml`、`proto.yml`、`ci.yml` 的 gate | main 的 push / 定时 / 手动 |
| `app-slint.yml` | 同上，**加上本仓库分支提的 PR** |
| `linux_x64.yml`、`app-slint-android.yml` | 本仓库的手动触发 |

fork 来的 PR 一律走托管 runner：仓库公开，不让未受信代码上内网机器。

## 机器上的布局

宿主是 Ubuntu 18.04，没有 sudo，用户 `kakacat` 自己起一套 rootless Docker。全部在
`/mnt/disk1/kakacat`：

```
bin/start-docker.sh   起 rootless dockerd（crontab @reboot 调它）
bin/slirp4netns       rootless 网络用（宿主没装，放的是官方静态二进制 v1.3.1）
run/                  dockerd 的 XDG_RUNTIME_DIR：没开 linger，不能用 /run/user
docker-data/          镜像与容器
runner/               本目录的 Dockerfile、entrypoint.sh
runner/data<N>/       第 N 个实例的 /runner（程序、凭据、工作区、常驻 target）
runner/cache/         实例共用的 /cache（rustup、cargo、Android SDK）
```

用 docker 前先 `export DOCKER_HOST=unix:///mnt/disk1/kakacat/run/docker.sock`。

## 资源

宿主是 cgroup v1，rootless 下 `--cpus` / `--memory` 不生效。runner 以 `nice -n 19`
运行，CPU 让给机器上的其他任务（每天 05:00 有 gigglepal 打包，峰值约 102G 内存）；
不限核、不限内存是有意的取舍。如果出现内存不够或打包变慢，可以选择绑核（taskset）、
限 `CARGO_BUILD_JOBS`，或在打包时段停掉 runner。

例外是 kilikili_slint：debug 编译一份就要 15–25G，cargo test 会并行编 lib 和单元
测试两份，三个实例同时跑就是 6 份、上百 G，2026-12-18 把整机内存和 swap 撑满、
内核 OOM 杀 rustc。现在 `/cache/cargo/config.toml` 把 `build.rustc-wrapper` 指向
`/cache/bin/rustc-gate`（`rustc-gate.sh`，入口脚本每次启动时装），整机同时最多
2 个 kilikili_slint 在编，其余排队，别的 crate 不受影响。名额由容器环境变量
`KK_GATE_SLOTS` 调；锁文件在 `/cache/locks`。

## 磁盘

常驻 target（`runner/dataN/persist/target`）由 `tool/ci-persist-target.sh` 管：每个
job 开始前删 3 天没动的增量编译目录，整个目录还超过 150G 就清空冷编译（容器环境
变量 `KK_PERSIST_STALE_DAYS`、`KK_PERSIST_MAX_GB` 可调）。2026-12-18 之前没有这一
步，三个实例涨到 1.3T。

## 重建镜像 / 加减实例

```bash
# 在 cpu001 上
export DOCKER_HOST=unix:///mnt/disk1/kakacat/run/docker.sock
cd /mnt/disk1/kakacat/runner && docker build -t kilikili-runner:latest .

# 第 N 个实例（已注册过的实例重建容器不需要 token，凭据在 dataN 里）
docker rm -f kilikili-runner-N
docker run -d --name kilikili-runner-N --restart unless-stopped \
  --env-file <(printf 'RUNNER_TOKEN=%s\nRUNNER_URL=https://github.com/kakakakacat/KiliKili\nRUNNER_NAME=cpu001-N\n' "$TOKEN") \
  -v $PWD/dataN:/runner -v $PWD/cache:/cache kilikili-runner:latest
```

第 1 个实例当初注册名是 `cpu001`（不是 `cpu001-1`），其余是 `cpu001-2`、`cpu001-3`。

`TOKEN` 只在首次注册时要：在本机 `gh api -X POST repos/kakakakacat/KiliKili/actions/runners/registration-token -q .token`。

注销一个实例：GitHub 上删掉对应 runner，再 `docker rm -f` 并删掉 `dataN`。

## Android SDK

`/cache/android-sdk` 由入口脚本装 cmdline-tools（版本钉在 `entrypoint.sh` 的
`tools_ver`，改了会自动重装），NDK / platform / build-tools / platform-tools 由
`app-slint-android.yml` 按需装，装过就留在共享缓存里。

排查记录：Gradle 报「Failed to find target with hash string 'android-37'」时，先看
`platform-tools` 在不在——缺它时 AGP 9.1 认不出任何 platform，报错却像是 platform
版本不对。在容器里一分钟就能复现，不用等完整构建：

```bash
docker exec kilikili-runner-1 bash -c 'cd /runner/_work/KiliKili/KiliKili/app-slint/android &&
  JAVA_HOME=$(ls -d /runner/_work/_tool/Java_Zulu_jdk/*/x64 | head -1) \
  ./gradlew -q --no-daemon :app:compileReleaseJavaWithJavac --dry-run -Pdev'
```
