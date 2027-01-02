#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
L=${LLAMA_DIR:?}
test "$(git -C "$L" rev-parse HEAD)" = 6515fc4bd96fbd8631027319b1a6be75eb0bf7d9
B=${LLAMA_ARM_BUILD:?}
if [[ ! -f "$B/src/libllama.a" ]]; then
 cmake -S "$L" -B "$B" -G Ninja \
   -DCMAKE_TOOLCHAIN_FILE="$ANDROID_NDK_HOME/build/cmake/android.toolchain.cmake" \
   -DANDROID_ABI=arm64-v8a -DANDROID_PLATFORM=android-29 -DANDROID_STL=c++_static \
   -DCMAKE_BUILD_TYPE=Release -DCMAKE_POSITION_INDEPENDENT_CODE=ON -DBUILD_SHARED_LIBS=OFF \
   -DGGML_CPU_ARM_ARCH=armv8.2-a+dotprod+fp16 -DGGML_CPU_REPACK=ON \
   -DGGML_OPENMP=OFF -DGGML_NATIVE=OFF -DGGML_LLAMAFILE=OFF -DLLAMA_BUILD_COMMON=OFF \
   -DLLAMA_BUILD_APP=OFF -DLLAMA_BUILD_TESTS=OFF -DLLAMA_BUILD_TOOLS=OFF -DLLAMA_BUILD_EXAMPLES=OFF
 cmake --build "$B" --target llama -j 4
fi
CXX="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android29-clang++"
"$CXX" -std=c++17 -fPIC -O2 -fvisibility=hidden -DFOLD_HOST_EVAL -DNDEBUG -shared -static-libstdc++ \
 -I"$L/include" -I"$L/src" -I"$L/vendor" -I"$L/ggml/include" -I"$L/ggml/src" \
 bridge.cpp decision.cpp "$B/src/libllama.a" "$B/ggml/src"/libggml{,-cpu,-base}.a \
 -Wl,--exclude-libs,ALL -Wl,--no-undefined -Wl,-z,max-page-size=16384 -Wl,-soname,libggtts_director.so \
 -Wl,-s -llog -landroid -ldl -lm -latomic -o "${OUTPUT:?}"
