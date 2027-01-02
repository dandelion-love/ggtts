#!/usr/bin/env bash
# scripts/release_android.sh check refuses a release directory missing an Android file, holding an empty one or an
# unexpected one, and passes the full set: the planted cases for #634's "a tag never ships without its APK".
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
s="$root/scripts/release_android.sh"
python3 "$root/apps/flutter/tool/test_android_version.py"
tag=v0.0.1-rc.1
d=$(mktemp -d); trap 'rm -rf "$d"' EXIT
pin=$(sed -n 's/^pub const GGML_COMMIT: &str = "\([0-9a-f]\{7\}\)[0-9a-f]*";$/\1/p' "$root/crates/ggtts-ggml-sys/src/lib.rs")
files=("ggtts-$tag-android-arm64-cli-ggml-$pin.tar.gz" "ggtts-$tag-android-arm64.aar"
    "ggtts-$tag-android-sample-debug.apk" "ggtts-$tag-flutter-android.apk")
fill() { local g; rm -rf "$d/out"; mkdir -p "$d/out"; for g in "${files[@]}"; do echo x > "$d/out/$g"; done; }
refused() { # WHAT
    if bash "$s" check "$tag" "$d/out" 2> "$d/err"; then echo "FAILED: $1 passed the check" >&2; exit 1; fi
    echo "ok: $1 refused: $(tail -1 "$d/err")"
}
fill; bash "$s" check "$tag" "$d/out"
for f in "${files[@]}"; do fill; rm "$d/out/$f"; refused "missing $f"; done
fill; : > "$d/out/${files[3]}"; refused "an empty Flutter APK"
fill; echo x > "$d/out/stray.apk"; refused "an unexpected file"
# Exercise the actual release recipe with disposable native and Flutter builders.
mock="$d/mock"
mkdir -p "$mock/scripts" "$mock/apps/flutter/tool" "$mock/apps/flutter/build/app/outputs/flutter-apk" \
    "$mock/crates/ggtts-ggml-sys/src" "$mock/licenses" "$d/bin"
cp "$s" "$mock/scripts/release_android.sh"
cp "$root/crates/ggtts-ggml-sys/src/lib.rs" "$mock/crates/ggtts-ggml-sys/src/lib.rs"
for f in LICENSE THIRD_PARTY.md; do : > "$mock/$f"; done
for f in Apache-2.0.txt android-crates.txt ggml-LICENSE.txt; do : > "$mock/licenses/$f"; done
cat > "$d/bin/git" <<'EOF'
#!/usr/bin/env bash
printf '%s\n' fake-commit
EOF
cat > "$mock/scripts/android_build.sh" <<'EOF'
#!/usr/bin/env bash
set -e
mkdir -p "$2"
for f in ggtts-render libggml.so BUILDINFO.json ggtts.aar ggtts-sample-debug.apk; do echo x > "$2/$f"; done
EOF
cat > "$mock/apps/flutter/tool/build_app.sh" <<'EOF'
#!/usr/bin/env bash
set -e
[ "$#" -eq 1 ] && [ "$1" = android-icl ] || { echo 'unexpected Flutter arguments' >&2; exit 3; }
[ "${GGTTS_RELEASE_VERSION:-}" = v0.0.1-rc.1 ] || exit 5
[ "${MOCK_FLUTTER_FAIL:-0}" != 1 ] || exit 4
echo x > "$(dirname "$0")/../build/app/outputs/flutter-apk/app-release.apk"
EOF
chmod +x "$d/bin/git"
PATH="$d/bin:$PATH" bash "$mock/scripts/release_android.sh" build "$tag" "$d/mock-out"
if MOCK_FLUTTER_FAIL=1 PATH="$d/bin:$PATH" bash "$mock/scripts/release_android.sh" build "$tag" "$d/fail-out"; then
    echo "FAILED: release succeeded when Flutter tests failed" >&2; exit 1
fi
echo "test_release_android: all cases as expected"
