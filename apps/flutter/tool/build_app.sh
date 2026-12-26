#!/usr/bin/env bash
# Build and bundle the engine and Flutter app for the selected platform.
#
#   apps/flutter/tool/build_app.sh linux|android|android-icl [--no-tests]
#
# --no-tests skips the app's own test suites (the audio control and null-backend tests, through them the read
# fixture tests, and on Android the app's Kotlin unit tests) and says so loudly. The Android release and flutter-packaging run them by default.
set -euo pipefail
app=$(cd "$(dirname "$0")/.." && pwd)
platform=${1:-}
tests=1
case "${2:-}" in
  "") ;;
  --no-tests) tests=0 ;;
  *) echo "usage: $0 linux | android | android-icl [--no-tests]" >&2; exit 2 ;;
esac
# The tests below run flutter test --no-pub, so the package config must exist first.
(cd "$app" && flutter pub get)
app_tests() {
  if [ "$tests" = 1 ]; then
    "$app/tool/test_audio_control.sh"
    "$app/tool/test_audio_null_backend.sh"
    bash "$app/tool/test_read_timing_replay.sh"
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
  android|android-icl)
    app_tests
    python3 "$app/tool/test_check_android_apk.py"
    "$app/tool/build_native.sh" android
    checks=()
    if [[ "$platform" == android-icl ]]; then
      bash "$app/tool/icl/release.sh"
      checks+=(--require-icl)
    fi
    cd "$app"
    # Leave ordinary local builds on pubspec.yaml's defaults.
    version_flags=()
    if [[ -n "${GGTTS_RELEASE_VERSION:-}" ]]; then
      flags=$(python3 "$app/tool/android_version.py" "$GGTTS_RELEASE_VERSION")
      read -r -a version_flags <<< "$flags"
    fi
    flutter build apk --release --target-platform android-arm64,android-x64 "${version_flags[@]}"
    : "${ANDROID_NDK_HOME:?set ANDROID_NDK_HOME to the NDK used to build the native library}"
    llvm="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin"
    python3 "$app/tool/check_android_apk.py" "$app/build/app/outputs/flutter-apk/app-release.apk" \
      "$app/android/app/src/main/jniLibs" "$llvm/llvm-nm" "$llvm/llvm-strip" "${checks[@]}"
    # The app's own Kotlin unit tests (src/test/kotlin: the shared model folder's publish-on-match transactions, its
    # leases and discovery, the PCM queue, playback). Flutter's build has just written the Gradle wrapper, and Gradle
    # runs on the JDK Flutter used.
    if [ "$tests" = 1 ]; then
      (cd "$app/android" && JAVA_HOME="${FLUTTER_JAVA_HOME:-${JAVA_HOME:-}}" ./gradlew --no-daemon --console=plain \
        :app:testDebugUnitTest)
    else
      echo "build_app: SKIPPED the app's Kotlin unit tests (:app:testDebugUnitTest)" >&2
    fi
    ;;
  *) echo "usage: $0 linux | android | android-icl [--no-tests]" >&2; exit 2 ;;
esac
