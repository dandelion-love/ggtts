#!/usr/bin/env bash
set -eu
cd "$(dirname "$0")/.."
rev=6515fc4bd96fbd8631027319b1a6be75eb0bf7d9
test "$(git -C "${LLAMA_DIR:?}" rev-parse HEAD)" = "$rev" || { echo "Need llama.cpp $rev"; exit 1; }
cmake -S native -B build/arm -G Ninja \
    -DCMAKE_TOOLCHAIN_FILE="${ANDROID_NDK_HOME:?}/build/cmake/android.toolchain.cmake" \
    -DANDROID_ABI=arm64-v8a -DANDROID_PLATFORM=android-29 -DANDROID_STL=c++_static \
    -DGGML_CPU_ARM_ARCH=armv8.2-a+dotprod+fp16 -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_CXX_FLAGS_RELEASE="-O2 -DNDEBUG" -DCMAKE_C_FLAGS_RELEASE="-O3 -DNDEBUG"
cmake --build build/arm --target "${1:-fold}" -j "${JOBS:-3}"
