#!/usr/bin/env bash
# Run after build_native.sh android. QWEN is a recursive qwentts.cpp checkout.
set -euo pipefail
cd "$(dirname "$0")"
: "${ANDROID_NDK_HOME:?}" "${QWEN:?}" "${ENCODERS:?directory produced by prepare.py}"
test "$(git -C "$QWEN" rev-parse HEAD)" = 95b4840ad3722b0b67acb945cd57682aae1ac9ca
test "$(git -C "$QWEN/ggml" rev-parse HEAD)" = 9e2947f17583acc2f657a77c29b6593ca0fbc6c4
main=../../android/app/src/main
for abi in arm64-v8a x86_64; do
    out=../../../../target/reference-$abi
    cmake -S . -B "$out" -G Ninja -DQWEN="$QWEN" -DCMAKE_BUILD_TYPE=Release \
      -DCMAKE_TOOLCHAIN_FILE="$ANDROID_NDK_HOME/build/cmake/android.toolchain.cmake" \
      -DANDROID_ABI="$abi" -DANDROID_PLATFORM=android-24 -DANDROID_STL=c++_static
    cmake --build "$out" -j 6
    cp "$out/libggtts_reference.so" "$main/jniLibs/$abi/"
done
mkdir -p "$main/assets/icl"
cp "$ENCODERS"/{1024,2048,codec}.gguf "$main/assets/icl/"
licenses=$main/resources/META-INF/ggtts/licenses
cp "$QWEN/LICENSE" "$licenses/qwentts.cpp.txt"
cp "$QWEN/ggml/LICENSE" "$licenses/ggml-reference.txt"
cp /usr/share/common-licenses/Apache-2.0 "$licenses/Qwen3-TTS-Apache-2.0.txt"
echo 'Qwen3-TTS 12Hz Base (0.6B and 1.7B), Qwen Team. Converted speaker and tokenizer encoder tensors only.' > "$licenses/Qwen3-TTS.txt"
