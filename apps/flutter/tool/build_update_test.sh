#!/usr/bin/env bash
# The three x86_64 reader APKs that tool/update_flow.py drives on an emulator, in OUT:
#
#   apps/flutter/tool/build_update_test.sh OUT
#
#   real.apk   this checkout, unchanged, numbered v1.1.4: it asks the real GitHub release for an update
#   old.apk    numbered v20.0.1, with its update address changed to the emulator's host
#   new.apk    the same, numbered v20.0.2: the update old.apk installs
#
# The address is changed in a copy of lib/app_update.dart for the length of the build and put back afterwards: the
# shipped app has no option for it. All three are signed with this machine's debug key, so old.apk can be updated to
# new.apk, and Android must refuse the published APK over real.apk. The engine libraries come from the published
# v1.1.5 APK, checked against its SHA-256: the update loads no model, and building them takes longer than its test.
#
# ENGINE=checkout builds them from this checkout instead (tool/build_native.sh android: Rust, cargo-ndk and the NDK).
# tool/happy_path.py needs that: it reads and exports with the engine, and must not judge an older one.
set -euo pipefail
app=$(cd "$(dirname "$0")/.." && pwd)
out=${1:?OUT}
mkdir -p "$out"
out=$(cd "$out" && pwd)
work=$(mktemp -d)
source=$app/lib/app_update.dart
cp "$source" "$work/app_update.dart"
trap 'cp "$work/app_update.dart" "$source"; rm -rf "$work"' EXIT

engine=${ENGINE:-published}
if [ "$engine" = checkout ]; then
    "$app/tool/build_native.sh" android
    # The emulator is x86_64, and these APKs are for it alone.
    rm -rf "$app/android/app/src/main/jniLibs/arm64-v8a"
    test -s "$app/android/app/src/main/jniLibs/x86_64/libggtts_ffi.so"
elif [ "$engine" = published ]; then
    curl --fail --silent --show-error --location --retry 4 --proto '=https' -o "$work/release.apk" \
        https://github.com/dandelion-love/ggtts/releases/download/v1.1.5/ggtts-v1.1.5-flutter-android.apk
    echo "a5c7b6736091af5ff6892cd017f6639d27691434093b1c1d197c45ebb9eb58af  $work/release.apk" | sha256sum -c -
    libs=$app/android/app/src/main/jniLibs/x86_64
    mkdir -p "$libs"
    for lib in libggtts_ffi.so libc++_shared.so libLiteRt.so libLiteRtClGlAccelerator.so; do
        unzip -p "$work/release.apk" "lib/x86_64/$lib" > "$libs/$lib"
        test -s "$libs/$lib"
    done
else
    echo "build_update_test: ENGINE is published or checkout, not $engine" >&2
    exit 1
fi
echo "build_update_test: $engine engine $(sha256sum "$app/android/app/src/main/jniLibs/x86_64/libggtts_ffi.so")"

build() { # TAG NAME
    local flags
    flags=$(python3 "$app/tool/android_version.py" "$1")
    # shellcheck disable=SC2086 # two flags
    (cd "$app" && flutter build apk --release --target-platform android-x64 $flags)
    cp "$app/build/app/outputs/flutter-apk/app-release.apk" "$out/$2.apk"
}

(cd "$app" && flutter pub get)
build v1.1.4 real
python3 - "$source" <<'PY'
import sys
path = sys.argv[1]
text = open(path, encoding="utf-8").read()
host = "http://10.0.2.2:8123"
for old, new in (
    ("'https://github.com/dandelion-love/ggtts/releases/download'", f"'{host}/download'"),
    ("'https://api.github.com/repos/dandelion-love/ggtts/releases/latest'", f"'{host}/latest'"),
    ("bool githubReleaseHost(Uri uri) =>\n", "bool githubReleaseHost(Uri uri) =>\n    uri.host == '10.0.2.2' ||\n"),
):
    if text.count(old) != 1:
        raise SystemExit(f"build_update_test: expected once in {path}: {old}")
    text = text.replace(old, new)
open(path, "w", encoding="utf-8").write(text)
PY
build v20.0.1 old
build v20.0.2 new
ls -l "$out"
