#!/usr/bin/env bash
# LiteRT's runtime library for Android, from Google's published AAR, pinned by version and sha256.
#
#   scripts/litert_runtime.sh dir     # print a directory holding <abi>/libLiteRt.so, LICENSE and THIRD_PARTY_NOTICE.txt
#
# The codec decoder's `litert-cpu` runtime (load.codec_runtime) opens libLiteRt.so with dlopen and calls LiteRT's C
# API (crates/ggtts-qwen3-tts/src/litert.rs). Nothing links it, so the Android builds ship it beside libggtts_ffi.so:
# scripts/android_build.sh in the AAR and the demo APK, apps/flutter/tool/build_native.sh in the Flutter APK.
#
# The AAR is downloaded once into a cache (GGTTS_LITERT_HOME, else $XDG_CACHE_HOME/ggtts-litert) and checked against
# its sha256 before anything is taken from it. Each library taken from it is checked against its own sha256 too, and
# against 16 KB LOAD alignment by the callers. Moving the pin means updating every sha256 below together.
set -euo pipefail

litert_version=2.4.1
litert_url="https://dl.google.com/android/maven2/com/google/ai/edge/litert/litert/$litert_version/litert-$litert_version.aar"
litert_aar_sha256=0d49ab9546289cba4fd3124fcb4fdec000b782735e666bed4941968e26e73373
# The libraries the AAR carries, per ABI ggtts ships.
litert_so_sha256_arm64_v8a=5ec8af1570c2e9e150e0489f3bcdd15e1398ffa73999c3daa2eb5959dd5e5e88
litert_so_sha256_x86_64=f29dacaa093d9a1b972372b059c5a74371a05f360eebb7407ccfa7469a99bc61
# Its licence (Apache-2.0) and the notices of what it bundles, both shipped with the library.
litert_license_sha256=71c6915d04265772a0339bed47276942c678b45cc01534210ebe6984fd1aec65
litert_notice_sha256=9822e25c5bf0312dd1ddb0e223e15a2cd616e844a8c7cb842297a5a4d6b40782

say() { echo "litert_runtime: $*" >&2; }

check_sha() { # FILE SHA256
    if ! echo "$2  $1" | sha256sum -c --quiet - >&2; then
        say "$1 does not match its pinned sha256 $2"
        return 1
    fi
}

dir() {
    local home=${GGTTS_LITERT_HOME:-${XDG_CACHE_HOME:-$HOME/.cache}/ggtts-litert}
    local aar="$home/litert-$litert_version.aar" out="$home/litert-$litert_version"
    mkdir -p "$home"
    if [ ! -f "$aar" ]; then
        curl -fsSL -o "$aar.part" "$litert_url"
        check_sha "$aar.part" "$litert_aar_sha256" || return 1
        mv "$aar.part" "$aar"
    fi
    check_sha "$aar" "$litert_aar_sha256" || return 1
    if [ ! -f "$out/.done" ]; then
        rm -rf "$out.part"
        mkdir -p "$out.part"
        python3 - "$aar" "$out.part" <<'EOF'
import pathlib, sys, zipfile
aar, out = zipfile.ZipFile(sys.argv[1]), pathlib.Path(sys.argv[2])
for abi in ("arm64-v8a", "x86_64"):
    (out / abi).mkdir()
    (out / abi / "libLiteRt.so").write_bytes(aar.read(f"jni/{abi}/libLiteRt.so"))
for name in ("LICENSE", "THIRD_PARTY_NOTICE.txt"):
    (out / name).write_bytes(aar.read(name))
EOF
        rm -rf "$out"
        mv "$out.part" "$out"
        touch "$out/.done"
    fi
    check_sha "$out/arm64-v8a/libLiteRt.so" "$litert_so_sha256_arm64_v8a" || return 1
    check_sha "$out/x86_64/libLiteRt.so" "$litert_so_sha256_x86_64" || return 1
    check_sha "$out/LICENSE" "$litert_license_sha256" || return 1
    check_sha "$out/THIRD_PARTY_NOTICE.txt" "$litert_notice_sha256" || return 1
    say "LiteRT $litert_version at $out"
    echo "$out"
}

case "${1:-}" in
    dir) dir ;;
    version) echo "$litert_version" ;;
    *) echo "usage: $0 dir | version" >&2; exit 2 ;;
esac
