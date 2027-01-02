#!/usr/bin/env bash
# Run from apps/flutter after building libggtts_director.so into WORK.
set -euo pipefail
W=${WORK:?}
BT=${BUILD_TOOLS:?}
E="$FLUTTER_ROOT/bin/cache/artifacts/engine/android-arm64-release"
test "$(cat "$FLUTTER_ROOT/bin/cache/engine.stamp")" = 4d35714800b9266b6693a58e1225ecd7e9e45ed7
flutter assemble -dTargetPlatform=android-arm64 -dBuildMode=release -dTargetFile=lib/main.dart \
  -dDartDefines="$(printf IMMERSIVE=true | base64)" --output="$W/aot" kernel_snapshot_program
DILL=$(find .dart_tool/flutter_build -name app.dill -print)
test -f "$DILL" || { echo "Use a clean Flutter build directory with one kernel"; exit 1; }
"$E/linux-x64/gen_snapshot" --deterministic --snapshot_kind=app-aot-elf --elf="$W/libapp.so" --strip "$DILL"
unzip -p "$W/artifacts/flutter.jar" lib/arm64-v8a/libflutter.so >"$W/engine.so"
"$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-strip" --strip-unneeded "$W/engine.so"
cp "$FLUTTER_ROOT/bin/cache/artifacts/material_fonts/MaterialIcons-Regular.otf" "$W/icons.otf"
python3 tool/director/package.py "$W/reader.apk" "$W" "$SCORER" "$MODEL_LICENSE" "$MODEL_NOTICE" "$LLAMA_DIR"
"$BT/zipalign" -P 16 -f 4 "$W/unsigned.apk" "$W/aligned.apk"
"$BT/apksigner" sign --ks "$LAB_KEYSTORE" --ks-pass "file:$PASS_FILE" --out "$APK" "$W/aligned.apk"
"$BT/apksigner" verify --verbose "$APK"
"$BT/zipalign" -c -P 16 4 "$APK"
"$BT/aapt" dump badging "$APK" >"$W/badging"
grep -E '^(package:|native-code:|application-label:|launchable-activity:)' "$W/badging"
sha256sum "$APK"
