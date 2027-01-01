#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
bt=${BUILD_TOOLS:-${ANDROID_HOME:?}/build-tools/35.0.0}
jar=${ANDROID_JAR:-${ANDROID_HOME:?}/platforms/android-35/android.jar}
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
mkdir -p "$out"/{classes,dex,metadata} build
rev=$(git rev-parse HEAD 2>/dev/null || echo snapshot)
echo "$rev" > "$out/metadata/revision"
find src assets res -type f -print0 | sort -z | xargs -0 sha256sum > "$out/metadata/files.sha256"
sha256sum AndroidManifest.xml build.sh >> "$out/metadata/files.sha256"
"$bt/aapt2" compile --dir res -o "$out/res.zip"
"$bt/aapt2" link -o "$out/base.apk" -I "$jar" --manifest AndroidManifest.xml -A assets -A "$out/metadata" "$out/res.zip"
compiler=(javac -source 8 -target 8)
if [[ -n ${ECJ:-} ]]; then compiler=(java -jar "$ECJ" -1.8 -proc:none); fi
"${compiler[@]}" -encoding UTF-8 -bootclasspath "$jar:$bt/core-lambda-stubs.jar" -d "$out/classes" $(find src -name '*.java')
"$bt/d8" --release --min-api 29 --lib "$jar" --output "$out/dex" $(find "$out/classes" -name '*.class')
(cd "$out/dex"; "$bt/aapt" add ../base.apk classes.dex >/dev/null)
"$bt/zipalign" -f 4 "$out/base.apk" "$out/aligned.apk"
apk=build/ggtts-fold-lab.apk
"$bt/apksigner" sign --ks "${LAB_KEYSTORE:?Set path to private test keystore}" --ks-pass env:LAB_PASS --out "$apk" "$out/aligned.apk"
"$bt/apksigner" verify --verbose --print-certs "$apk"
"$bt/aapt" dump xmltree "$apk" AndroidManifest.xml > build/manifest.txt
sha256sum "$apk" | tee build/apk.sha256
