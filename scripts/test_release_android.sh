#!/usr/bin/env bash
# scripts/release_android.sh check refuses a release directory missing an Android file, holding an empty one or an
# unexpected one, and passes the full set: the planted cases for #634's "a tag never ships without its APK".
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
s="$root/scripts/release_android.sh"
tag=v0.0.0-test
d=$(mktemp -d); trap 'rm -rf "$d"' EXIT
pin=$(sed -n 's/^pub const GGML_COMMIT: &str = "\([0-9a-f]\{7\}\)[0-9a-f]*";$/\1/p' "$root/crates/ggtts-ggml-sys/src/lib.rs")
files=("ggtts-$tag-android-arm64-cli-ggml-$pin.tar.gz" "ggtts-$tag-android-arm64.aar"
    "ggtts-$tag-android-demo-debug.apk" "ggtts-$tag-flutter-android.apk")
fill() { local g; rm -rf "$d/out"; mkdir -p "$d/out"; for g in "${files[@]}"; do echo x > "$d/out/$g"; done; }
refused() { # WHAT
    if bash "$s" check "$tag" "$d/out" 2> "$d/err"; then echo "FAILED: $1 passed the check" >&2; exit 1; fi
    echo "ok: $1 refused: $(tail -1 "$d/err")"
}
fill; bash "$s" check "$tag" "$d/out"
for f in "${files[@]}"; do fill; rm "$d/out/$f"; refused "missing $f"; done
fill; : > "$d/out/${files[3]}"; refused "an empty Flutter APK"
fill; echo x > "$d/out/stray.apk"; refused "an unexpected file"
echo "test_release_android: all cases as expected"
