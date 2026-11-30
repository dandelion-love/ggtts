#!/usr/bin/env bash
# Build and bundle the engine and Flutter app for the selected platform.
#
#   apps/flutter/tool/build_app.sh linux|android [--no-tests]
#
# --no-tests skips the app's own test suites (the audio control and null-backend tests, and through them the read
# fixture tests) and says so loudly. The release passes it while those tests are red (#651); CI's
# flutter-packaging never does, so it keeps running them.
set -euo pipefail
app=$(cd "$(dirname "$0")/.." && pwd)
platform=${1:-}
tests=1
case "${2:-}" in
  "") ;;
  --no-tests) tests=0 ;;
  *) echo "usage: $0 linux | android [--no-tests]" >&2; exit 2 ;;
esac
# The tests below run flutter test --no-pub, so the package config must exist first.
(cd "$app" && flutter pub get)
app_tests() {
  if [ "$tests" = 1 ]; then
    "$app/tool/test_audio_control.sh"
    "$app/tool/test_audio_null_backend.sh"
  else
    echo "::warning::build_app.sh --no-tests: SKIPPED the app's test suites (tool/test_audio_control.sh, which runs the read fixture tests: cancellation and the error message; tool/test_audio_null_backend.sh). This build is untested by them; see https://github.com/dandelion-love/ggtts/issues/651" >&2
    echo "build_app: SKIPPED app tests: test_audio_control.sh (read fixture tests: cancellation, error message), test_audio_null_backend.sh" >&2
  fi
}
case "$platform" in
  linux)
    app_tests
    "$app/tool/build_native.sh" linux
    cd "$app"
    flutter build linux --release
    ;;
  android)
    app_tests
    python3 "$app/tool/test_check_android_apk.py"
    "$app/tool/build_native.sh" android
    cd "$app"
    flutter build apk --release --target-platform android-arm64,android-x64
    : "${ANDROID_NDK_HOME:?set ANDROID_NDK_HOME to the NDK used to build the native library}"
    llvm="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin"
    python3 "$app/tool/check_android_apk.py" "$app/build/app/outputs/flutter-apk/app-release.apk" \
      "$app/android/app/src/main/jniLibs" "$llvm/llvm-nm" "$llvm/llvm-strip"
    ;;
  *) echo "usage: $0 linux | android [--no-tests]" >&2; exit 2 ;;
esac
