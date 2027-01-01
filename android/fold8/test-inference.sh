#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
: "${MODEL_DIR:?Directory holding exact GGUF filenames from assets/models.json}"
: "${JSON_JAR:?org.json jar path}"
: "${LLAMA_DIR:?Path to pinned llama.cpp checkout}"
: "${JNI_INCLUDE:?Host directory with jni.h and platform includes}"
export LLAMA_DIR JNI_INCLUDE
cmake -S native -B build/host -G Ninja -DCMAKE_BUILD_TYPE=Release
cmake --build build/host --target fold check_decision -j "${JOBS:-3}"
compiler=(javac -source 8 -target 8)
if [[ -n ${ECJ:-} ]]; then compiler=(java -jar "$ECJ" -1.8 -proc:none); fi
mkdir -p build/tests
"${compiler[@]}" -encoding UTF-8 -cp "$JSON_JAR" -d build/tests src/dev/ggtts/fold8/{Fixtures,ModelFile,Generation,Engine,Direction,Hybrid,PromptTrial,Run}.java test/InferenceTest.java test/PromptSmoke.java test/HybridTest.java test/DirectionTest.java
if [[ ${1:-} == direction ]]; then
    exec java -ea -Djava.library.path=build/host -cp "build/tests:$JSON_JAR" dev.ggtts.fold8.DirectionTest full "$MODEL_DIR"
fi
if [[ ${1:-} == hybrid || ${1:-} == cast ]]; then
    exec java -ea -Djava.library.path=build/host -cp "build/tests:$JSON_JAR" dev.ggtts.fold8.HybridTest "$MODEL_DIR" "$1"
fi
if [[ ${1:-} == prompts ]]; then
    exec java -ea -Djava.library.path=build/host -cp "build/tests:$JSON_JAR" dev.ggtts.fold8.PromptSmoke "$MODEL_DIR"
fi
for index in "${@:-0}"; do
    java -ea -Djava.library.path=build/host -cp "build/tests:$JSON_JAR" dev.ggtts.fold8.InferenceTest "$MODEL_DIR" "$index"
done
