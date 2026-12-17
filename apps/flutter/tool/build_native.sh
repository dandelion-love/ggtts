#!/usr/bin/env bash
# Build the ggtts C library (crates/ggtts-ffi, over ggml) for the Flutter spike and put it where the app loads it.
#
#   apps/flutter/tool/build_native.sh linux     # -> apps/flutter/native/linux-x64/libggtts_ffi.so
#   apps/flutter/tool/build_native.sh android   # -> apps/flutter/android/app/src/main/jniLibs/{arm64-v8a,x86_64}/
#
# android needs the NDK (ANDROID_NDK_HOME, 27.2.12479018 as scripts/android_build.sh) and cargo-ndk. It also builds
# the JNI entry points (`jni`), so the one libggtts_ffi.so serves dart:ffi and the Kotlin binding (android/ggtts) that
# the app's Android system TTS engine (android/system) calls; tool/check_android_apk.py refuses an APK without them.
# android also builds
# `litert` (the codec decoder on LiteRT, load.codec_runtime litert-cpu and litert-gpu) and ships LiteRT's runtime
# libLiteRt.so and its GPU accelerator libLiteRtClGlAccelerator.so beside the library, pinned by
# scripts/litert_runtime.sh, with their licence notices as Java resources under the APK's
# META-INF/ggtts/licenses/ (android/app/src/main/resources/, generated, like jniLibs/).
set -euo pipefail

app=$(cd "$(dirname "$0")/.." && pwd)
root=$(cd "$app/../.." && pwd)
features=ggtts-ffi/ggml
say() { echo "build_native: $*" >&2; }

linux() {
    local tdir="$root/target/flutter-linux"
    (cd "$root" && cargo build --release --locked -p ggtts-ffi --features "$features" --target-dir "$tdir")
    mkdir -p "$app/native/linux-x64"
    cp "$tdir/release/libggtts_ffi.so" "$app/native/linux-x64/"
    say "linux: $app/native/linux-x64/libggtts_ffi.so"
}

android() {
    local api=${ANDROID_API:-24}
    : "${ANDROID_NDK_HOME:?set ANDROID_NDK_HOME to the NDK}"
    # CMake (ggml's build) finds the NDK through ANDROID_NDK_ROOT, not cargo-ndk's ANDROID_NDK_HOME.
    export ANDROID_NDK_ROOT=${ANDROID_NDK_ROOT:-$ANDROID_NDK_HOME}
    # ggml has committed bindings for x86_64 Linux only, so Android regenerates them with bindgen, which needs a host
    # libclang: set LIBCLANG_PATH to the directory holding libclang.so (any recent LLVM).
    [[ -n "${LIBCLANG_PATH:-}" ]] || say "LIBCLANG_PATH unset: bindgen looks for libclang in the system paths"
    local sysroot="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/sysroot"
    export BINDGEN_EXTRA_CLANG_ARGS_aarch64_linux_android="--sysroot=$sysroot --target=aarch64-linux-android$api"
    export BINDGEN_EXTRA_CLANG_ARGS_x86_64_linux_android="--sysroot=$sysroot --target=x86_64-linux-android$api"
    # 16 KB pages, as scripts/android_build.sh.
    export CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="${CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS:-} -C link-arg=-Wl,-z,max-page-size=16384"
    export CARGO_TARGET_X86_64_LINUX_ANDROID_RUSTFLAGS="${CARGO_TARGET_X86_64_LINUX_ANDROID_RUSTFLAGS:-} -C link-arg=-Wl,-z,max-page-size=16384"
    local tdir="$root/target/flutter-android"
    (cd "$root" && cargo ndk -t arm64-v8a -t x86_64 --platform "$api" build --release --locked -p ggtts-ffi -p ggtts-ggml-sys \
        --features "$features,ggtts-ffi/jni,ggtts-ffi/litert,ggtts-ggml-sys/bindgen" --target-dir "$tdir")
    local litert
    litert=$(bash "$root/scripts/litert_runtime.sh" dir)
    local abi target out
    for abi in arm64-v8a x86_64; do
        case "$abi" in
            arm64-v8a) target=aarch64-linux-android ;;
            x86_64) target=x86_64-linux-android ;;
        esac
        out="$app/android/app/src/main/jniLibs/$abi"
        mkdir -p "$out"
        # ggml's CPU variants and shared libraries (arm64; see scripts/android_build.sh), and none left from an
        # earlier build that had them.
        rm -f "$out"/libggml*.so
        if [ -d "$tdir/$target/release/ggml" ]; then cp "$tdir/$target/release/ggml"/libggml*.so "$out/"; fi
        cp "$tdir/$target/release/libggtts_ffi.so" "$out/"
        cp "$sysroot/usr/lib/$target/libc++_shared.so" "$out/"
        cp "$litert/$abi/libLiteRt.so" "$litert/$abi/libLiteRtClGlAccelerator.so" "$out/"
        say "android: $out"
    done
    local notices="$app/android/app/src/main/resources/META-INF/ggtts/licenses"
    mkdir -p "$notices"
    cp "$litert/LICENSE" "$notices/LiteRT-LICENSE.txt"
    cp "$litert/THIRD_PARTY_NOTICE.txt" "$notices/LiteRT-THIRD_PARTY_NOTICE.txt"
}

case "${1:-}" in
    linux) linux ;;
    android) android ;;
    android-icl) android; bash "$app/tool/icl/android.sh" ;;
    *) echo "usage: $0 linux | android | android-icl" >&2; exit 2 ;;
esac
