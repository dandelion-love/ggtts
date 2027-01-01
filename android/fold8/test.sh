#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
compiler=(javac -source 8 -target 8)
if [[ -n ${ECJ:-} ]]; then compiler=(java -jar "$ECJ" -1.8 -proc:none); fi
"${compiler[@]}" -encoding UTF-8 -cp "${JSON_JAR:?org.json 20240303 jar path}" -d "$tmp" src/dev/ggtts/fold8/{Fixtures,ModelFile,Run,Generation,Engine,Direction,Hybrid,PromptTrial}.java test/*.java
for cls in FixturesTest ModelFileTest ModelGenerationTest RunTest HybridTest DirectionTest; do
    java -ea -cp "$tmp:$JSON_JAR" dev.ggtts.fold8."$cls"
done
