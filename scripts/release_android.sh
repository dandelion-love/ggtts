#!/usr/bin/env bash
# The Android files of a release, built from this checkout and named for TAG, in OUT:
#
#   ggtts-TAG-android-arm64-cli-ggml-<pin7>.tar.gz   the ggtts-render command line, ggml's shared libraries (one per
#                                                    CPU variant), BUILDINFO.json, the licences and a README
#   ggtts-TAG-android-arm64.aar                      the Android library (Kotlin binding and JNI)
#   ggtts-TAG-android-demo-debug.apk                 the native demo app (debug-signed, for sideloading)
#   ggtts-TAG-flutter-android.apk                    the Flutter app, arm64-v8a and x86_64, on the C ABI
#
#   scripts/release_android.sh build TAG OUT   # build all four (scripts/android_build.sh build, then the Flutter
#                                              # app with apps/flutter/tool/build_app.sh android), then `check`
#   scripts/release_android.sh check TAG OUT   # refuse unless OUT holds exactly those four, each non-empty: a
#                                              # release never ships without one of its Android files
#
# release.yml runs `build` on the tagged commit and ci.yml runs it on pull requests that touch the Android or Flutter
# builds, so the recipe a tag uses is the one a pull request proved. Needs what scripts/android_build.sh needs (the
# NDK, cargo-ndk, a JDK, the Android SDK) and Flutter on the PATH. FLUTTER_JAVA_HOME, when set, is the JDK the Flutter
# build runs on: the Flutter app's release lint needs a newer JDK than 17 (#538).
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
say() { echo "release_android: $*" >&2; }
die() { say "FAILED: $*"; exit 1; }

pin7() { sed -n 's/^pub const GGML_COMMIT: &str = "\([0-9a-f]\{7\}\)[0-9a-f]*";$/\1/p' "$root/crates/ggtts-ggml-sys/src/lib.rs"; }

names() { # TAG
    local p; p=$(pin7); [ ${#p} -eq 7 ] || die "no ggml pin in crates/ggtts-ggml-sys/src/lib.rs"
    printf '%s\n' "ggtts-$1-android-arm64-cli-ggml-$p.tar.gz" "ggtts-$1-android-arm64.aar" \
        "ggtts-$1-android-demo-debug.apk" "ggtts-$1-flutter-android.apk"
}

check() { # TAG OUT
    local tag=$1 out=$2 n f extra
    [ -d "$out" ] || die "no directory $out"
    n=0
    while read -r f; do
        [ -s "$out/$f" ] || die "missing or empty: $f"
        n=$((n + 1))
    done < <(names "$tag")
    extra=$(cd "$out" && ls -1 | grep -vxF -f <(names "$tag") || true)
    [ -z "$extra" ] || die "unexpected files in $out: $extra"
    say "ok: $n Android files for $tag in $out"
}

build() { # TAG OUT
    # The native build is staged outside OUT, so OUT holds the four release files and nothing else.
    local tag=$1 out=$2 dist="$root/target/release-android/android-arm64" p cli commit
    mkdir -p "$out"
    out=$(cd "$out" && pwd)
    commit=$(git -C "$root" rev-parse HEAD)
    GGTTS_RELEASE_VERSION=$tag bash "$root/scripts/android_build.sh" build "$dist"

    p=$(pin7)
    cli="ggtts-$tag-android-arm64-cli-ggml-$p"
    local stage; stage=$(mktemp -d)
    mkdir -p "$stage/$cli/licenses"
    cp "$dist/ggtts-render" "$dist"/libggml*.so "$dist/BUILDINFO.json" "$stage/$cli/"
    if [ -f "$dist/libc++_shared.so" ]; then cp "$dist/libc++_shared.so" "$stage/$cli/"; fi
    cp "$root/LICENSE" "$root/THIRD_PARTY.md" "$stage/$cli/"
    cp "$root/licenses/Apache-2.0.txt" "$root/licenses/android-crates.txt" "$root/licenses/ggml-LICENSE.txt" \
        "$stage/$cli/licenses/"
    cat > "$stage/$cli/README.txt" <<TXT
ggtts $tag for Android arm64 (API 24+), command line. Built from commit $commit.
Push this directory to the device and run it with its directory on the library path:
  adb push . /data/local/tmp/ggtts && adb shell 'cd /data/local/tmp/ggtts && LD_LIBRARY_PATH=. ./ggtts-render --help'
ggml's CPU code ships as one library per CPU variant (libggml-cpu-android_*.so); the engine loads the fastest one
the CPU can run and says which. GGTTS_CPU_VARIANT=<name> forces one. No model weights are included.
TXT
    (cd "$stage" && tar czf "$out/$cli.tar.gz" "$cli")
    rm -rf "$stage"
    cp "$dist/ggtts.aar" "$out/ggtts-$tag-android-arm64.aar"
    cp "$dist/ggtts-demo-debug.apk" "$out/ggtts-$tag-android-demo-debug.apk"

    # The Flutter app, on its own JDK when one is given (#538).
    (
        if [ -n "${FLUTTER_JAVA_HOME:-}" ]; then export JAVA_HOME=$FLUTTER_JAVA_HOME PATH="$FLUTTER_JAVA_HOME/bin:$PATH"; fi
        # --no-tests while the app's read fixture tests are red (#651); CI's flutter-packaging still runs them.
        bash "$root/apps/flutter/tool/build_app.sh" android --no-tests
    )
    cp "$root/apps/flutter/build/app/outputs/flutter-apk/app-release.apk" "$out/ggtts-$tag-flutter-android.apk"
    check "$tag" "$out"
}

case "${1:-}" in
    build) build "${2:?TAG}" "${3:?OUT}" ;;
    check) check "${2:?TAG}" "${3:?OUT}" ;;
    *) echo "usage: $0 build TAG OUT | check TAG OUT" >&2; exit 2 ;;
esac
