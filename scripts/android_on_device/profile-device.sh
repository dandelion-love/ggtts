#!/bin/sh
# profile-device.sh STEP: the host half of an on-device profile. Pins one adb serial, puts the builds and models on the
# device, runs the per-frame profile (frame-profile.sh) and the memory-bandwidth bench (membw.c), pulls the results to a
# folder and runs the analysis. Each STEP also runs alone, so a half-finished run resumes at the step that failed.
#
# Needs: adb for the host you are on (Git Bash or PowerShell on Windows, or Linux). adb.exe called from WSL fails with
# "Invalid argument", so on Windows run this from Git Bash. python3 for the analysis. An NDK clang only to build membw.
# docs/android/profiling-a-device.md is the runbook: inputs, order, the pitfalls, and what a rejected run is.
#
# Required environment:
#   SERIAL   the one adb serial this run may touch (adb devices -l). Never defaulted: other devices may be attached.
# Optional environment:
#   ADB      the adb to run (default adb)
#   PYTHON   the python for the analysis (default python3; on Windows python3 may be a store stub, so set python)
#   BUILDS   a folder with ggtts-render-timed, ggtts-render-untimed and the libggml*.so they ship with
#            (what scripts/android_build.sh build leaves, with the two binaries renamed)
#   TALKER, CODEC   host paths of the talker and codec GGUFs; pushed to the device when its hash differs
#   OUT      where pull and analyze put results (default ./profile-out-SERIAL)
#   TAG      file-name tag for the run (default fp)
#   VARIANT  the ggml CPU variant forced on every run (default: the one an unforced probe run picks)
#   NDK_CLANG  aarch64-linux-android24-clang to build membw.c with, when scripts/android_on_device/membw is missing
#   EXPECT_MODEL  refuse unless ro.product.model reads this (SM-X710 for the Tab S9), a second check on the serial
#
# STEP: check | push-build | push-models | variant | profile | bandwidth | pull | analyze | all
set -eu
here=$(cd "$(dirname "$0")" && pwd)
ADB=${ADB:-adb}
TAG=${TAG:-fp}
DEV=/data/local/tmp/ggtts
step=${1:?usage: profile-device.sh STEP (check push-build push-models variant profile bandwidth pull analyze all)}
[ -n "${SERIAL:-}" ] || { echo "profile-device.sh: set SERIAL to the one device this run may touch (adb devices -l)" >&2; exit 2; }
OUT=${OUT:-./profile-out-$SERIAL}

# These values reach the device shell (and TAG also reaches host globbing). Treat them as single safe filename
# components, never as shell syntax. Wi-Fi adb serials may contain a colon.
safe_component() { # NAME VALUE ALLOWED_COLON
    name=$1; value=$2; colon=$3
    case "$value" in ''|[-.]*) echo "profile-device.sh: invalid $name" >&2; exit 2 ;; esac
    if [ "$colon" = yes ]; then
        case "$value" in *[!A-Za-z0-9_.:-]*) echo "profile-device.sh: invalid $name" >&2; exit 2 ;; esac
    else
        case "$value" in *[!A-Za-z0-9_.-]*) echo "profile-device.sh: invalid $name" >&2; exit 2 ;; esac
    fi
}
safe_component SERIAL "$SERIAL" yes
safe_component TAG "$TAG" no
[ -z "${VARIANT:-}" ] || safe_component VARIANT "$VARIANT" no
for model_path in "${TALKER:-}" "${CODEC:-}"; do
    [ -z "$model_path" ] || safe_component model "$(basename "$model_path")" no
done

# Every adb call goes through a: the serial is on all of them, and MSYS_NO_PATHCONV stops Git Bash rewriting an
# argument that starts with / (it turned /data/local/tmp/ggtts/ into C:/Program Files/Git/data/local/tmp/ggtts/).
a() { MSYS_NO_PATHCONV=1 "$ADB" -s "$SERIAL" "$@"; }
sh_dev() { a shell "$1"; }
say() { printf '%s\n' "== $*"; }

need_serial_attached() {
    "$ADB" devices | awk -v serial="$SERIAL" 'NR > 1 && $1 == serial && $2 == "device" { found=1 } END { exit !found }' ||
        { echo "profile-device.sh: $SERIAL is not attached and ready (adb devices)" >&2; exit 2; }
    if [ -n "${EXPECT_MODEL:-}" ]; then
        model=$(sh_dev 'getprop ro.product.model' | tr -d '\r')
        [ "$model" = "$EXPECT_MODEL" ] || { echo "profile-device.sh: $SERIAL is $model, expected $EXPECT_MODEL; refusing" >&2; exit 2; }
    fi
}
thermal() { sh_dev 'dumpsys thermalservice 2>/dev/null | awk "/^Thermal Status:/ { print \$3; exit }"' | tr -d '\r'; }

# push one host file to a device path; the file is named relative to its own folder, because adb is a Windows program
# under Git Bash and does not read /d/... paths
push_file() { # HOST_FILE DEVICE_PATH
    d=$(dirname "$1"); f=$(basename "$1")
    (cd "$d" && a push "$f" "$2" >/dev/null) || { echo "profile-device.sh: push failed: $1" >&2; exit 1; }
}

do_check() {
    need_serial_attached
    model=$(sh_dev 'getprop ro.product.model' | tr -d '\r')
    say "device $SERIAL model=$model soc=$(sh_dev 'getprop ro.soc.model' | tr -d '\r') abi=$(sh_dev 'getprop ro.product.cpu.abi' | tr -d '\r')"
    if [ -n "${EXPECT_MODEL:-}" ] && [ "$model" != "$EXPECT_MODEL" ]; then
        echo "profile-device.sh: $SERIAL is $model, expected $EXPECT_MODEL; refusing" >&2; exit 2
    fi
    say "thermal status $(thermal) (0 is normal; the profile rejects a run that starts above 0)"
    sh_dev 'dumpsys battery | grep -E "^ +(level|USB powered|AC powered|temperature):"' | tr -d '\r'
    sh_dev 'df -h /data/local/tmp | tail -1' | tr -d '\r'
    say "other attached devices (never touched by this run):"
    "$ADB" devices -l | awk -v s="$SERIAL" 'NR > 1 && $1 != "" && $1 != s'
}

do_push_build() {
    : "${BUILDS:?set BUILDS to the folder with ggtts-render-timed, ggtts-render-untimed and the libggml*.so}"
    for f in ggtts-render-timed ggtts-render-untimed; do [ -f "$BUILDS/$f" ] || { echo "missing $BUILDS/$f" >&2; exit 1; }; done
    sh_dev "mkdir -p $DEV/models"
    for f in "$BUILDS"/*.so "$BUILDS/ggtts-render-timed" "$BUILDS/ggtts-render-untimed" "$here/run.sh" "$here/run-mem.sh" "$here/frame-profile.sh"; do
        push_file "$f" "$DEV/$(basename "$f")"
    done
    if [ -f "$here/membw" ]; then push_file "$here/membw" "$DEV/membw"; fi
    sh_dev "cd $DEV && chmod 755 ggtts-render-* *.sh && sha256sum ggtts-render-timed ggtts-render-untimed" | tr -d '\r'
}

do_push_models() {
    : "${TALKER:?set TALKER to the talker GGUF}" ; : "${CODEC:?set CODEC to the codec GGUF}"
    sh_dev "mkdir -p $DEV/models"
    for f in "$TALKER" "$CODEC"; do
        base=$(basename "$f")
        want=$(sha256sum "$f" | cut -d' ' -f1)
        have=$(sh_dev "sha256sum $DEV/models/$base 2>/dev/null" | tr -d '\r' | cut -d' ' -f1)
        if [ "$want" = "$have" ]; then say "$base already on the device ($want)"; else
            say "pushing $base"; push_file "$f" "$DEV/models/$base"
            have=$(sh_dev "sha256sum $DEV/models/$base" | tr -d '\r' | cut -d' ' -f1)
            [ "$want" = "$have" ] || { echo "hash differs after push: $base" >&2; exit 1; }
        fi
    done
}

# one short unforced render: the log line says which ggml CPU variant this chip picks by itself
do_variant() {
    t=$(basename "${TALKER:?set TALKER}"); c=$(basename "${CODEC:?set CODEC}")
    sh_dev "cd $DEV && cp ggtts-render-timed ggtts-render && LD_LIBRARY_PATH=. ./ggtts-render --model models/$t --codec models/$c --offline --threads 4 --text 你好。 --seed 1 --out probe.flac 2>&1 | grep -m1 'ggml CPU variant'; rm -f probe.flac" | tr -d '\r'
}

picked_variant() {
    do_variant | sed -n 's/.*ggml CPU variant \([^ ]*\) .*/\1/p' | head -1
}

do_profile() {
    t=$(basename "${TALKER:?set TALKER}"); c=$(basename "${CODEC:?set CODEC}")
    v=${VARIANT:-$(picked_variant)}
    [ -n "$v" ] || { echo "profile-device.sh: could not read the ggml CPU variant; set VARIANT" >&2; exit 1; }
    safe_component VARIANT "$v" no
    say "profile variant=$v tag=$TAG (about 9 minutes: three timed and three untimed renders, 30 s apart)"
    sh_dev "cd $DEV && rm -f $TAG-*; sh frame-profile.sh $v $DEV/models/$t $DEV/models/$c $TAG > frame-profile.stdout 2>&1; echo exit=\$? >> frame-profile.stdout; tail -25 frame-profile.stdout" | tr -d '\r'
    sh_dev "tail -1 $DEV/frame-profile.stdout" | tr -d '\r' | grep -qx 'exit=0' || { echo "profile-device.sh: frame-profile.sh failed; see frame-profile.stdout on the device" >&2; exit 1; }
}

# membw: read bandwidth at 4 threads three times, then 1 and 8, the thermal status before each
do_bandwidth() {
    if [ ! -f "$here/membw" ]; then
        : "${NDK_CLANG:?scripts/android_on_device/membw is missing: set NDK_CLANG to aarch64-linux-android24-clang to build it}"
        "$NDK_CLANG" -O2 -o "$here/membw" "$here/membw.c"
    fi
    push_file "$here/membw" "$DEV/membw"
    sh_dev "cd $DEV && chmod 755 membw && for n in 4 4 4 1 8; do dumpsys thermalservice | grep -m1 'Thermal Status'; ./membw \$n; sleep 20; done > membw.txt 2>&1; cat membw.txt" | tr -d '\r'
}

do_pull() {
    mkdir -p "$OUT"
    for f in $(sh_dev "cd $DEV && ls $TAG-* frame-profile.stdout membw.txt 2>/dev/null" | tr -d '\r'); do
        (cd "$OUT" && a pull "$DEV/$f" "$f" >/dev/null) || { echo "pull failed: $f" >&2; exit 1; }
    done
    { (cd "$OUT" && sha256sum $TAG-*.flac); sh_dev "cd $DEV && sha256sum ggtts-render-timed ggtts-render-untimed" | tr -d '\r'; } > "$OUT/sha256.txt"
    rm -f "$OUT"/$TAG-*.flac   # the audio is not kept; its hashes are in sha256.txt
    say "pulled to $OUT: $(ls "$OUT" | wc -l) files"
    cat "$OUT/sha256.txt"
}

do_analyze() {
    "${PYTHON:-python3}" "$here/frame-profile-analyze.py" "$OUT" "$TAG" | tee "$OUT/analysis.txt"
}

case $step in
    check) do_check ;;
    push-build) need_serial_attached; do_push_build ;;
    push-models) need_serial_attached; do_push_models ;;
    variant) need_serial_attached; do_variant ;;
    profile) need_serial_attached; do_profile ;;
    bandwidth) need_serial_attached; do_bandwidth ;;
    pull) need_serial_attached; do_pull ;;
    analyze) do_analyze ;;
    all) do_check; do_push_build; do_push_models; do_profile; do_bandwidth; do_pull; do_analyze ;;
    *) echo "unknown step: $step" >&2; exit 2 ;;
esac
