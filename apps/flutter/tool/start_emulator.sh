#!/usr/bin/env bash
# Start a disposable Android emulator for tool/update_flow.py and tool/happy_path.py, and wait until it has booted.
#
#   apps/flutter/tool/start_emulator.sh API [MEMORY_MB]     # such as 36, on emulator-5554
#
# Needs ANDROID_HOME with cmdline-tools/latest, a JDK, and hardware virtualization (KVM on Linux). It installs the
# emulator and the system image when they are missing, accepts their licences, and makes the device again each time. The
# image is a "google_apis" one: the tests need `adb root`, which a Play Store image refuses. The device and its log are
# in GGTTS_EMULATOR_DIR (default: a folder in the temporary directory). Stop it with `adb -s emulator-5554 emu kill`.
set -euo pipefail
api=${1:?API level, such as 36}
memory=${2:-4096}
: "${ANDROID_HOME:?set ANDROID_HOME to the Android SDK}"
dir=${GGTTS_EMULATOR_DIR:-${TMPDIR:-/tmp}/ggtts-emulator}
# avdmanager and the emulator otherwise look in different folders where XDG_CONFIG_HOME is set.
export ANDROID_AVD_HOME="$dir/avd"
mkdir -p "$ANDROID_AVD_HOME"
sdk="$ANDROID_HOME/cmdline-tools/latest/bin"
adb="$ANDROID_HOME/platform-tools/adb"
image="system-images;android-$api;google_apis;x86_64"
{ yes || true; } | "$sdk/sdkmanager" --licenses > /dev/null
"$sdk/sdkmanager" emulator platform-tools "$image" > /dev/null
echo no | "$sdk/avdmanager" create avd --force --name ggtts-test --package "$image" --device pixel_6
nohup "$ANDROID_HOME/emulator/emulator" -avd ggtts-test -port 5554 -no-window -no-audio -no-boot-anim -no-snapshot \
    -gpu swiftshader_indirect -memory "$memory" -partition-size 12288 > "$dir/emulator.log" 2>&1 &
emulator=$!
booted=
for _ in $(seq 200); do
    kill -0 "$emulator" 2>/dev/null || { tail -50 "$dir/emulator.log" >&2; echo "start_emulator: it ended" >&2; exit 1; }
    booted=$("$adb" -s emulator-5554 shell getprop sys.boot_completed 2>/dev/null | tr -d '\r' || true)
    [ "$booted" = 1 ] && break
    sleep 3
done
[ "$booted" = 1 ] || { tail -50 "$dir/emulator.log" >&2; echo "start_emulator: not booted after 10 minutes" >&2; exit 1; }
for scale in window_animation_scale transition_animation_scale animator_duration_scale; do
    "$adb" -s emulator-5554 shell settings put global "$scale" 0
done
sleep 20 # the launcher and Android's services settle
echo "start_emulator: emulator-5554 is ready (API $api)"
