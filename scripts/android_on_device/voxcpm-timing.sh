#!/bin/sh
# voxcpm-timing.sh STEP: the host half of timing VoxCPM part by part on one Android device, with the VoxCPM.cpp port
# (https://github.com/bluryar/VoxCPM.cpp, a standalone ggml port; ggtts has no VoxCPM engine). Pins one adb serial,
# puts the port's two programs, the GGUF files and the texts on the device, runs voxcpm-bench.sh for every model and
# flow setting, and pulls the results. Each STEP also runs alone, so a half-finished run resumes where it stopped.
#
# Not yet run on a device: the steps are checked against a stand-in adb only (test_voxcpm_timing.py).
#
# Needs: adb for the host you are on. On Windows run this from Git Bash: adb.exe called from WSL fails.
#
# Required environment:
#   SERIAL   the one adb serial this run may touch (adb devices -l). Never defaulted: other devices may be attached.
# Optional environment:
#   ADB      the adb to run (default adb)
#   BIN      a folder with voxcpm_tts and voxcpm_benchmark built for arm64 Android (see "Build" below)
#   MODELS   a folder with the GGUF files named in MODEL_FILES
#   MODEL_FILES  the files to time, space-separated (default: VoxCPM 1.5 and VoxCPM2, each at q4_k and q8_0)
#   SETTINGS     flow settings as STEPS:GUIDANCE, space-separated (default "10:2.0 7:2.0 5:2.0 10:1.0")
#   PROMPT_WAV, PROMPT_TEXT  a short clip and its text: the benchmark's parts need a prompt to encode
#   OUT      where pull puts results (default ./voxcpm-out-SERIAL)
#   EXPECT_MODEL  refuse unless ro.product.model reads this, a second check on the serial
#
# Build (Linux, NDK 27): in a VoxCPM.cpp checkout,
#   cmake -B build-android -DCMAKE_TOOLCHAIN_FILE=$NDK/build/cmake/android.toolchain.cmake -DANDROID_ABI=arm64-v8a \
#     -DANDROID_PLATFORM=android-24 -DCMAKE_BUILD_TYPE=Release -DVOXCPM_NATIVE=OFF -DVOXCPM_BUILD_TESTS=OFF \
#     -DVOXCPM_ENABLE_OPUS=OFF -DGGML_OPENMP=OFF -DGGML_CPU_ARM_ARCH=armv8.2-a+dotprod+i8mm -DBUILD_SHARED_LIBS=OFF
#   cmake --build build-android --target voxcpm_tts voxcpm_benchmark
# and copy build-android/examples/voxcpm_tts and build-android/benchmark/voxcpm_benchmark into BIN. That -march needs
# a chip with the int8-matrix instructions (Snapdragon 8 Gen 2 has them); check refuses a device without them.
#
# STEP: check | push-build | push-models | run | pull | all
set -eu
here=$(cd "$(dirname "$0")" && pwd)
ADB=${ADB:-adb}
DEV=/data/local/tmp/voxcpm
MODEL_FILES=${MODEL_FILES:-voxcpm1.5-q4_k.gguf voxcpm1.5-q8_0.gguf voxcpm2-q4_k.gguf voxcpm2-q8_0.gguf}
SETTINGS=${SETTINGS:-10:2.0 7:2.0 5:2.0 10:1.0}
step=${1:?usage: voxcpm-timing.sh STEP (check push-build push-models run pull all)}
[ -n "${SERIAL:-}" ] || { echo "voxcpm-timing.sh: set SERIAL to the one device this run may touch (adb devices -l)" >&2; exit 2; }
OUT=${OUT:-./voxcpm-out-$SERIAL}

# These values reach the device shell. Treat them as single safe filename components, never as shell syntax.
safe_component() { # NAME VALUE ALLOWED_COLON
    name=$1; value=$2; colon=$3
    case "$value" in ''|[-.]*) echo "voxcpm-timing.sh: invalid $name" >&2; exit 2 ;; esac
    if [ "$colon" = yes ]; then
        case "$value" in *[!A-Za-z0-9_.:-]*) echo "voxcpm-timing.sh: invalid $name" >&2; exit 2 ;; esac
    else
        case "$value" in *[!A-Za-z0-9_.-]*) echo "voxcpm-timing.sh: invalid $name" >&2; exit 2 ;; esac
    fi
}
safe_component SERIAL "$SERIAL" yes
for m in $MODEL_FILES; do safe_component model "$m" no; done
for s in $SETTINGS; do
    case "$s" in *:*) ;; *) echo "voxcpm-timing.sh: invalid setting $s (want STEPS:GUIDANCE)" >&2; exit 2 ;; esac
    safe_component setting "$s" yes
done

# Every adb call goes through a: the serial is on all of them, and MSYS_NO_PATHCONV stops Git Bash rewriting an
# argument that starts with /.
a() { MSYS_NO_PATHCONV=1 "$ADB" -s "$SERIAL" "$@"; }
sh_dev() { a shell "$1"; }
say() { printf '%s\n' "== $*"; }

need_serial_attached() {
    "$ADB" devices | awk -v serial="$SERIAL" 'NR > 1 && $1 == serial && $2 == "device" { found=1 } END { exit !found }' ||
        { echo "voxcpm-timing.sh: $SERIAL is not attached and ready (adb devices)" >&2; exit 2; }
    if [ -n "${EXPECT_MODEL:-}" ]; then
        model=$(sh_dev 'getprop ro.product.model' | tr -d '\r')
        [ "$model" = "$EXPECT_MODEL" ] || { echo "voxcpm-timing.sh: $SERIAL is $model, expected $EXPECT_MODEL; refusing" >&2; exit 2; }
    fi
}

# push one host file to a device path; the file is named relative to its own folder, because adb is a Windows program
# under Git Bash and does not read /d/... paths
push_file() { # HOST_FILE DEVICE_PATH
    d=$(dirname "$1"); f=$(basename "$1")
    (cd "$d" && a push "$f" "$2" >/dev/null) || { echo "voxcpm-timing.sh: push failed: $1" >&2; exit 1; }
}

do_check() {
    need_serial_attached
    say "device $SERIAL model=$(sh_dev 'getprop ro.product.model' | tr -d '\r') soc=$(sh_dev 'getprop ro.soc.model' | tr -d '\r')"
    sh_dev 'grep -m1 Features /proc/cpuinfo' | tr -d '\r' | grep -qw i8mm ||
        { echo "voxcpm-timing.sh: this chip has no int8-matrix instructions (i8mm); the build would stop with an illegal instruction" >&2; exit 2; }
    say "thermal status $(sh_dev 'dumpsys thermalservice 2>/dev/null | awk "/^Thermal Status:/ { print \$3; exit }"' | tr -d '\r') (0 is normal; a run waits for 0)"
    sh_dev 'df -h /data/local/tmp | tail -1' | tr -d '\r'
    say "other attached devices (never touched by this run):"
    "$ADB" devices -l | awk -v s="$SERIAL" 'NR > 1 && $1 != "" && $1 != s'
}

do_push_build() {
    : "${BIN:?set BIN to the folder with voxcpm_tts and voxcpm_benchmark}"
    : "${PROMPT_WAV:?set PROMPT_WAV to a short clip}" ; : "${PROMPT_TEXT:?set PROMPT_TEXT to that clip's text}"
    for f in voxcpm_tts voxcpm_benchmark; do [ -f "$BIN/$f" ] || { echo "missing $BIN/$f" >&2; exit 1; }; done
    sh_dev "mkdir -p $DEV/models"
    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT
    # the three whole-read texts and the benchmark's text: the 15, 60, 150 and 100 character texts of the size fixture
    "${PYTHON:-python3}" - "$here/../../crates/ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json" "$tmp" "$PROMPT_TEXT" <<'PY'
import json
import sys
fixture, out, prompt = sys.argv[1:4]
texts = {t["id"]: t["text"] for t in json.load(open(fixture, encoding="utf-8"))}
for n in (15, 60, 100, 150):
    open("%s/text-%03d.txt" % (out, n), "w", encoding="utf-8", newline="\n").write(texts["hk-%03d-a" % n])
open(out + "/prompt.txt", "w", encoding="utf-8", newline="\n").write(prompt)
PY
    cp "$PROMPT_WAV" "$tmp/prompt.wav"
    for f in "$BIN/voxcpm_tts" "$BIN/voxcpm_benchmark" "$here/voxcpm-bench.sh" "$tmp"/text-*.txt "$tmp/prompt.txt" "$tmp/prompt.wav"; do
        push_file "$f" "$DEV/$(basename "$f")"
    done
    sh_dev "cd $DEV && chmod 755 voxcpm_tts voxcpm_benchmark voxcpm-bench.sh && sha256sum voxcpm_tts voxcpm_benchmark" | tr -d '\r'
}

do_push_models() {
    : "${MODELS:?set MODELS to the folder with the GGUF files}"
    sh_dev "mkdir -p $DEV/models"
    for base in $MODEL_FILES; do
        f=$MODELS/$base
        [ -f "$f" ] || { echo "missing $f" >&2; exit 1; }
        want=$(sha256sum "$f" | cut -d' ' -f1)
        have=$(sh_dev "sha256sum $DEV/models/$base 2>/dev/null" | tr -d '\r' | cut -d' ' -f1)
        if [ "$want" = "$have" ]; then say "$base already on the device ($want)"; else
            say "pushing $base"; push_file "$f" "$DEV/models/$base"
            have=$(sh_dev "sha256sum $DEV/models/$base" | tr -d '\r' | cut -d' ' -f1)
            [ "$want" = "$have" ] || { echo "hash differs after push: $base" >&2; exit 1; }
        fi
    done
}

# one voxcpm-bench.sh per model and setting. A run whose status file ends in voxcpm-bench.sh's `complete` line is
# skipped, so a stopped run resumes; a status file without that line is a run that stopped partway, and it runs again. A model that cannot load or is killed for memory is a result: it is recorded and the run goes on.
do_run() {
    failed=0
    for base in $MODEL_FILES; do
        for s in $SETTINGS; do
            steps=${s%%:*}; cfg=${s##*:}
            tag=$(printf '%s' "${base%.gguf}-s$steps-g$cfg" | tr -c 'A-Za-z0-9_.-' '_')
            last=$(sh_dev "tail -n 1 $DEV/$tag.status 2>/dev/null" | tr -d '\r')
            case $last in
                'complete exit='*) say "$tag already run ($last)"; continue ;;
                '') say "$tag" ;;
                *) say "$tag stopped partway before (its status ends: $last); running it again" ;;
            esac
            sh_dev "cd $DEV && sh voxcpm-bench.sh $tag $base $steps $cfg > $tag.stdout 2>&1; echo exit=\$? >> $tag.stdout; tail -8 $tag.stdout" | tr -d '\r'
            sh_dev "tail -1 $DEV/$tag.stdout" | tr -d '\r' | grep -qx 'exit=0' || { say "$tag did not finish cleanly; recorded"; failed=1; }
        done
    done
    return $failed
}

do_pull() {
    mkdir -p "$OUT"
    for f in $(sh_dev "cd $DEV && ls *.status *.stdout *.json *.log *.mem 2>/dev/null" | tr -d '\r'); do
        (cd "$OUT" && a pull "$DEV/$f" "$f" >/dev/null) || { echo "pull failed: $f" >&2; exit 1; }
    done
    { sh_dev "cd $DEV && sha256sum voxcpm_tts voxcpm_benchmark models/*.gguf" | tr -d '\r'
      sh_dev 'getprop ro.product.model; getprop ro.soc.model; getprop ro.build.version.release' | tr -d '\r'; } > "$OUT/device.txt"
    say "pulled to $OUT: $(ls "$OUT" | wc -l) files"
}

case $step in
    check) do_check ;;
    push-build) need_serial_attached; do_push_build ;;
    push-models) need_serial_attached; do_push_models ;;
    run) need_serial_attached; do_run ;;
    pull) need_serial_attached; do_pull ;;
    all) do_check; do_push_build; do_push_models; do_run || true; do_pull ;;
    *) echo "unknown step: $step" >&2; exit 2 ;;
esac
