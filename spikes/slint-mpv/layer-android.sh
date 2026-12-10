#!/usr/bin/env bash
# #784 独立渲染线程 + 子 SurfaceControl spike 的 Android 驱动。
#
#   ./layer-android.sh [--shot <秒>]... [--sf] -- <layer 参数>
#
# 例：
#   ./layer-android.sh --shot 8 --sf -- video=bbb30.mp4 interp=on busy=200/500
#
# 包要先 `cargo apk build --release --lib --features layer` 再 `android-repack.sh`
# （PiP 要那份 manifest），装 target/release/apk/spike-pip.apk。
# --shot N：开跑后第 N 秒截一张系统截图（SurfaceFlinger 合成结果，图层也在里面）。
# --sf：繁忙相位里抓一次 `dumpsys SurfaceFlinger --latency`（视频图层与 Slint 窗口各一份）。
set -euo pipefail
cd "$(dirname "$0")"

PKG=io.github.kakacat.kilikili.spike
DIR=/sdcard/Android/data/$PKG/files
OUT=android-out/layer
SHOTS=()
SF=0
while [[ $# -gt 0 && "$1" != "--" ]]; do
    case "$1" in
        --shot) SHOTS+=("$2"); shift 2 ;;
        --sf) SF=1; shift ;;
        *) echo "不认识的参数 $1" >&2; exit 2 ;;
    esac
done
[[ "${1:-}" == "--" ]] && shift
ARGS="$*"
mkdir -p "$OUT"
TAG=$(date +%H%M%S)

printf '%s\n' "$ARGS" > "$OUT/args.txt"
adb push "$OUT/args.txt" "$DIR/args.txt" >/dev/null
adb shell input keyevent KEYCODE_WAKEUP
adb shell am force-stop "$PKG"
adb logcat -c
adb shell am start -n "$PKG/.LayerActivity" >/dev/null
START=$(date +%s)

# 预热 + 两个相位的总长（默认 6 + 15 × 2）。
WARM=$(sed -n 's/.*warmup=\([0-9]*\).*/\1/p' <<<"$ARGS"); WARM=${WARM:-6}
PHASE=$(sed -n 's/.*phase=\([0-9]*\).*/\1/p' <<<"$ARGS"); PHASE=${PHASE:-15}
# 空闲相位末尾、繁忙相位末尾各抓一次（latency 只留最近 128 帧 ≈ 2 s）。
SF_AT=( $(( WARM + PHASE - 1 )) $(( WARM + PHASE * 2 - 1 )) )
SF_NAME=(idle busy)
SF_I=0
while true; do
    NOW=$(( $(date +%s) - START ))
    for s in "${SHOTS[@]+"${SHOTS[@]}"}"; do
        if [[ $NOW -eq $s ]]; then
            adb exec-out screencap -p > "$OUT/$TAG-shot-$s.png"
            echo "截图 $OUT/$TAG-shot-$s.png"
        fi
    done
    if [[ $SF -eq 1 && $SF_I -lt 2 && $NOW -ge ${SF_AT[$SF_I]} ]]; then
        label=${SF_NAME[$SF_I]}
        SF_I=$(( SF_I + 1 ))
        adb shell dumpsys SurfaceFlinger --list | grep -E "^SurfaceView.*LayerActivity.*BLAST|^io.github.kakacat.kilikili.spike/.*LayerActivity#" > "$OUT/$TAG-layers.txt" || true
        while IFS= read -r layer; do
            kind=video; [[ "$layer" == SurfaceView* ]] || kind=slint
            adb shell dumpsys SurfaceFlinger --latency "\"$layer\"" > "$OUT/$TAG-sf-$label-$kind.txt" || true
        done < "$OUT/$TAG-layers.txt"
    fi
    if adb logcat -d -s 'kk-layer:*' | grep -qE "DONE|FAILED"; then
        break
    fi
    [[ $NOW -gt $(( WARM + PHASE * 2 + 60 )) ]] && { echo "超时"; break; }
    sleep 1
done
adb logcat -d -s 'kk-layer:*' | sed 's/^.*layer_android: //' > "$OUT/$TAG-log.txt"
grep -E "^(REPORT|FAILED|ARGS)" "$OUT/$TAG-log.txt" | sed 's/^REPORT //' || true
echo "日志 $OUT/$TAG-log.txt"
# SurfaceFlinger 的实际上屏时刻（--latency 第 2 列，ns）→ 相邻间隔。
for f in "$OUT/$TAG"-sf-*.txt; do
    [[ -f "$f" ]] || continue
    python3 - "$f" <<'PY'
import sys
rows = [l.split() for l in open(sys.argv[1]) if len(l.split()) == 3]
ts = sorted(int(r[1]) for r in rows if 0 < int(r[1]) < (1 << 62))
d = sorted((b - a) / 1e6 for a, b in zip(ts, ts[1:]))
name = sys.argv[1].split("-sf-", 1)[1]
if not d:
    print(f"SF {name}: 无样本"); sys.exit()
q = lambda p: d[min(len(d) - 1, round((len(d) - 1) * p))]
print(f"SF {name[:60]}: n={len(d)} p50 {q(.5):.2f} p95 {q(.95):.2f} max {d[-1]:.2f} ms")
PY
done
