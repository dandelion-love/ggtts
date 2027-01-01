#!/usr/bin/env bash
# Build ggtts for Android arm64 with cargo-ndk, and check what was built: ggml at the pin, NEON in the kernels, and
# every shared library the binary needs either on the device or shipped beside it.
#
#   scripts/android_build.sh build [OUT_DIR]   # build ggtts-render for aarch64-linux-android, check it, write
#                                              # OUT_DIR (default dist/android-arm64): the binary, the libraries it
#                                              # needs that a device lacks (libc++_shared.so), and BUILDINFO.json;
#                                              # then `app OUT_DIR`, so it needs everything `app` needs
#   scripts/android_build.sh app OUT_DIR       # build the Android library (AAR) and the demo app (APK) from android/,
#                                              # run the demo's JVM tests, check both, and copy them to OUT_DIR, with
#                                              # the library's unstripped copy in OUT_DIR/symbols/arm64-v8a/
#   scripts/android_build.sh cargo-build TARGET_DIR   # only the cargo build (the planted builds use it)
#   scripts/android_build.sh check-pin PIN     # refuse unless the ggml submodule is at PIN (the planted case)
#   scripts/android_build.sh check-neon BIN    # refuse unless BIN's ggml dot product uses NEON vector instructions
#   scripts/android_build.sh check-variants DIR   # refuse unless DIR's CPU variants carry the instructions they are
#                                              # named for (see "CPU variants" below)
#   scripts/android_build.sh check-align FILE...  # refuse unless every LOAD segment is aligned to 16 KB or more
#   scripts/android_build.sh check-aar AAR     # refuse unless AAR holds the arm64-v8a libraries, the binding classes,
#                                              # and META-INF/ggtts/ (licence notices and build record)
#   scripts/android_build.sh check-apk APK     # refuse unless APK holds the arm64-v8a library and the notices, and
#                                              # no model file (by name or by GGUF's magic bytes)
#
# Needs the NDK (ANDROID_NDK_HOME) and cargo-ndk; `app` (and so `build`) also needs a JDK 17 to 23 (JAVA_HOME, or
# JAVA_HOME_17_X64 where a runner names one), the Android SDK
# (ANDROID_HOME or ANDROID_SDK_ROOT), python3, and the network once, for Gradle (pinned below, checked against its
# sha256) and the Android Gradle plugin. The NEON check reads the disassembly of ggml's Q8_0 dot product,
# the kernel the engines spend their time in, with the NDK's llvm-objdump: NEON's vector registers (`v0.16b` and the
# like) appear only when the build used NEON. `GGML_CPU_ARM_ARCH=armv8-a+nosimd` builds it without, which the check
# must refuse (CI plants that).
#
# On a device, run the binary with its directory on the library path: `LD_LIBRARY_PATH=. ./ggtts-render`.
#
# CPU variants: arm64 Android builds ggml as shared libraries with its CPU code in every Android variant
# (`libggml-cpu-android_armv8.0_1.so` to `..._armv9.2_2.so`, see crates/ggtts-ggml-sys/build.rs), and ggtts loads the
# best one for the phone's CPU at run time (`GGTTS_CPU_VARIANT=<name>` forces one). They ship beside the binary and in
# the AAR with libggml.so and libggml-base.so. The NEON check then reads the baseline variant, and `check-variants`
# refuses a set whose dot-product or int8-matrix variants lack those instructions. A build with `GGML_CPU_ARM_ARCH`
# set (the planted NEON check) or `GGTTS_GGML_CPU_VARIANTS=off` is one static ggml, as before.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
say() { echo "android_build: $*" >&2; }
target=aarch64-linux-android
api=${ANDROID_API:-24}
# The one feature string: the cargo build uses it, and BUILDINFO's features are read from it (see `features_json`).
features=ggtts-cli/ggml,ggtts-cli/litert,ggtts-ggml-sys/bindgen
# The Android library: the C-ABI with its JNI entry points, over ggml. `litert` adds the codec decoder on LiteRT
# (#583, #758, load.codec_runtime litert-cpu and litert-gpu); it opens libLiteRt.so at load with dlopen, so it links
# nothing new, and LiteRT opens its GPU accelerator libLiteRtClGlAccelerator.so from beside it.
ffi_features=ggtts-ffi/ggml,ggtts-ffi/jni,ggtts-ffi/litert,ggtts-ggml-sys/bindgen
# LiteRT's runtime and GPU accelerator libraries, shipped beside libggtts_ffi.so when `litert` is built
# (scripts/litert_runtime.sh pins them).
litert_built() { case ",$ffi_features," in *,ggtts-ffi/litert,*) return 0 ;; *) return 1 ;; esac; }
# Gradle for android/, pinned by version and by the sha256 Gradle publishes for that distribution.
gradle_version=8.11.1
gradle_sha256=f397b287023acdba1e9f6fc5ea72d22dd63669d59ed4a289a29b1a76eee151c6
# What every Android device has (the NDK's stable system libraries the build can link); anything else is shipped.
system_libs=" libc.so libm.so libdl.so liblog.so libandroid.so "

pin() { sed -n 's/^pub const GGML_COMMIT: &str = "\([0-9a-f]\{40\}\)";$/\1/p' "$root/crates/ggtts-ggml-sys/src/lib.rs"; }

check_pin() { # EXPECTED
    local head
    head=$(git -C "$root/crates/ggtts-ggml-sys/ggml" rev-parse HEAD)
    if [ "$head" != "$1" ]; then
        say "ggml is at $head, not the pinned $1"
        return 1
    fi
    say "ggml at the pin $1"
}

llvm_bin() { # TOOL
    local d
    d=$(ls -d "${ANDROID_NDK_HOME:?set ANDROID_NDK_HOME}"/toolchains/llvm/prebuilt/*/bin | head -1)
    echo "$d/$1"
}

sysroot() { ls -d "${ANDROID_NDK_HOME:?set ANDROID_NDK_HOME}"/toolchains/llvm/prebuilt/*/sysroot | head -1; }

# The disassembly of ggml's Q8_0 dot product in BIN.
dot_kernel() { # BIN
    "$(llvm_bin llvm-objdump)" -d --no-show-raw-insn "$1" \
        | awk '/<ggml_vec_dot_q8_0_q8_0>:/{on=1; next} on && /^$/{exit} on'
}

check_neon() { # BIN
    local n
    n=$(dot_kernel "$1" | grep -cE 'v[0-9]+\.(16b|8h|4s|2d)' || true)
    if [ "${n:-0}" -eq 0 ]; then
        say "no NEON vector instructions in ggml_vec_dot_q8_0_q8_0 in $1"
        return 1
    fi
    say "NEON in ggml_vec_dot_q8_0_q8_0: $n vector instructions"
}

cargo_ndk() { # TARGET_DIR PACKAGE FEATURES
    # bindgen runs the host's libclang: point it at the NDK's headers for the Android target, not /usr/include.
    export BINDGEN_EXTRA_CLANG_ARGS_aarch64_linux_android="--sysroot=$(sysroot) --target=$target$api"
    # 16 KB pages: Android 15 and later devices may use them, and a library whose LOAD segments are aligned to 4 KB
    # is flagged there (or does not load). See `check_align`.
    export CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="${CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS:-} -C link-arg=-Wl,-z,max-page-size=16384"
    (cd "$root" && cargo ndk -t arm64-v8a --platform "$api" build --release --locked -p "$2" -p ggtts-ggml-sys \
        --features "$3" --target-dir "$1")
}

cargo_build() { # TARGET_DIR
    cargo_ndk "$1" ggtts-cli "$features"
}

# The ggml shared libraries a variant build leaves beside its artefacts (none for a static build).
ggml_dir() { echo "$1/$target/release/ggml"; } # TARGET_DIR

# The file holding ggml's CPU kernels: the baseline CPU variant on a variant build, else BIN itself.
kernel_lib() { # BIN TARGET_DIR
    local base
    base="$(ggml_dir "$2")/libggml-cpu-android_armv8.0_1.so"
    if [ -f "$base" ]; then echo "$base"; else echo "$1"; fi
}

# Copy the variant build's ggml libraries into OUT (nothing for a static build) and print their names.
ship_ggml() { # TARGET_DIR OUT
    local d names=""
    d=$(ggml_dir "$1")
    [ -d "$d" ] || return 0
    cp "$d"/libggml*.so "$2/"
    names=$(cd "$d" && ls libggml*.so | tr '\n' ' ')
    say "shipped the ggml CPU variants and ggml's shared libraries: $names"
    echo "$names"
}

# Refuse unless DIR's variants carry the instructions they are named for: dot product (sdot) in every variant from
# armv8.2 on, int8 matrix multiply (smmla) in armv8.6 and armv9, and NEON in the baseline. A variant that fell back to
# baseline code would load and run, slowly, with nothing to say so.
check_variants() { # DIR
    local f n missing=""
    for f in "$1"/libggml-cpu-android_armv8.0_1.so "$1"/libggml-cpu-android_armv8.2_1.so \
             "$1"/libggml-cpu-android_armv8.6_1.so; do
        [ -f "$f" ] || missing="$missing $(basename "$f")"
    done
    if [ -n "$missing" ]; then
        say "$1 lacks the CPU variants:$missing"
        return 1
    fi
    check_neon "$1/libggml-cpu-android_armv8.0_1.so" || return 1
    for f in "$1"/libggml-cpu-android_armv8.[2-9]_*.so "$1"/libggml-cpu-android_armv9*.so; do
        [ -f "$f" ] || continue
        n=$("$(llvm_bin llvm-objdump)" -d --no-show-raw-insn "$f" | grep -cE '\bsdot\b' || true)
        if [ "${n:-0}" -eq 0 ]; then say "no dot-product instructions in $f"; return 1; fi
    done
    for f in "$1"/libggml-cpu-android_armv8.6_*.so "$1"/libggml-cpu-android_armv9*.so; do
        [ -f "$f" ] || continue
        n=$("$(llvm_bin llvm-objdump)" -d --no-show-raw-insn "$f" | grep -cE '\bsmmla\b' || true)
        if [ "${n:-0}" -eq 0 ]; then say "no int8 matrix-multiply instructions in $f"; return 1; fi
    done
    say "CPU variants carry their instructions: $(cd "$1" && ls libggml-cpu-*.so | sed 's/^libggml-cpu-//; s/\.so$//' | tr '\n' ' ')"
}

# BUILDINFO's list of the CPU variants in DIR, as a JSON array (empty for a static build).
variants_json() { # DIR
    if [ -d "$1" ]; then
        (cd "$1" && ls libggml-cpu-*.so 2>/dev/null) | sed 's/^libggml-cpu-//; s/\.so$//' \
            | python3 -c 'import json, sys; print(json.dumps([l.strip() for l in sys.stdin if l.strip()]))'
    else
        echo "[]"
    fi
}

# Copy into OUT every library BIN needs that a device lacks, and print their names; refuse one the NDK cannot supply.
ship_libs() { # BIN OUT
    local lib src shipped=""
    for lib in $("$(llvm_bin llvm-readelf)" -d "$1" | sed -n 's/.*Shared library: \[\(.*\)\]/\1/p'); do
        case "$system_libs" in *" $lib "*) continue ;; esac
        # Already shipped beside it: ggml's own shared libraries on a variant build (ship_ggml).
        if [ -f "$2/$lib" ]; then shipped="$shipped $lib"; continue; fi
        src="$(sysroot)/usr/lib/$target/$lib"
        if [ ! -f "$src" ]; then
            say "$1 needs $lib, which is neither on a device nor in the NDK at $src"
            return 1
        fi
        cp "$src" "$2/"
        shipped="$shipped $lib"
    done
    say "shipped beside the binary:${shipped:- nothing}"
    echo "$shipped"
}

# BUILDINFO's features, from what was built rather than written down: the backend and engines that `$features` turns
# on (ggtts-render's `engine_lines` lists exactly these for the ggml feature, and a cuda feature would add a backend),
# then the CPU extensions the dot-product kernel actually uses.
features_json() { # BIN [FEATURES]
    local f=() kernel fs=${2:-$features}
    case ",$fs," in *,ggtts-cli/ggml,*|*,ggtts-ffi/ggml,*) f+=(cpu ggml qwen3-tts kitten-tts-2 voxcpm) ;; esac
    case ",$fs," in *,ggtts-cli/cuda,*) f+=(cuda) ;; esac
    case ",$fs," in *,ggtts-ffi/jni,*) f+=(jni) ;; esac
    kernel=$(dot_kernel "$1")
    grep -qE 'v[0-9]+\.(16b|8h|4s|2d)' <<<"$kernel" && f+=(neon)
    grep -qE '^\s*[0-9a-f]+:\s+sdot\b' <<<"$kernel" && f+=(dotprod)
    printf '"%s", ' "${f[@]}" | sed 's/, $//; s/^/[/; s/$/]/'
}

# Refuse unless every LOAD segment of each FILE is aligned to 16 KB or more, so it loads on a 16 KB-page device.
check_align() { # FILE...
    local f a aligns bad
    for f in "$@"; do
        aligns=$("$(llvm_bin llvm-readelf)" -lW "$f" | awk '$1 == "LOAD" { print $NF }')
        bad=""
        for a in $aligns; do
            [ $((a)) -ge 16384 ] || bad="$bad $a"
        done
        if [ -z "$aligns" ] || [ -n "$bad" ]; then
            say "$f has LOAD segments aligned below 16 KB (${bad:- none found}): a 16 KB-page device flags or refuses it"
            return 1
        fi
    done
    say "16 KB-aligned: $*"
}

# The entries of a zip file (an AAR or an APK), one per line.
zip_entries() { # ZIP
    python3 -c 'import sys, zipfile; print("\n".join(zipfile.ZipFile(sys.argv[1]).namelist()))' "$1"
}

# Refuse unless AAR packs the Android library and every library it ships, and the binding's classes.
check_aar() { # AAR
    local entries classes lib missing=""
    entries=$(zip_entries "$1")
    for lib in libggtts_ffi.so $(ls "$root/target/android-jniLibs/arm64-v8a" 2>/dev/null | grep -v '^libggtts_ffi.so$'); do
        grep -qx "jni/arm64-v8a/$lib" <<<"$entries" || missing="$missing jni/arm64-v8a/$lib"
    done
    grep -qx classes.jar <<<"$entries" || missing="$missing classes.jar"
    if [ -z "$missing" ]; then
        classes=$(python3 -c 'import io, sys, zipfile
z = zipfile.ZipFile(sys.argv[1])
print("\n".join(zipfile.ZipFile(io.BytesIO(z.read("classes.jar"))).namelist()))' "$1")
        for c in ggtts/Ggtts.class ggtts/Native.class ggtts/GgttsException.class ggtts/Pcm.class $notice_files; do
            grep -qx "$c" <<<"$classes" || missing="$missing classes.jar:$c"
        done
    fi
    if [ -n "$missing" ]; then
        say "$1 lacks:$missing"
        return 1
    fi
    say "$1 holds $(grep -c '^jni/arm64-v8a/.*\.so$' <<<"$entries") libraries in jni/arm64-v8a/, the binding's classes," \
        "and its licence notices and build record under META-INF/ggtts/"
}

# Inspect the actual packaged ELF, not a build-tree or staging copy. Duplicate ZIP names are ambiguous.
check_apk_evidence_jni() ( # APK
    local tmp lib symbols header
    tmp=$(mktemp -d) || return 1
    trap 'rm -rf -- "$tmp"' EXIT
    lib="$tmp/libggtts_ffi.so"
    if ! python3 - "$1" "$lib" <<'PYJNI'
import sys, zipfile
name = "lib/arm64-v8a/libggtts_ffi.so"
try:
    with zipfile.ZipFile(sys.argv[1]) as apk:
        matches = [i for i in apk.infolist() if i.filename == name]
        if len(matches) != 1 or matches[0].is_dir():
            raise ValueError("expected exactly one packaged JNI library")
        with apk.open(matches[0]) as source, open(sys.argv[2], "wb") as target:
            while True:
                block = source.read(1024 * 1024)
                if not block:
                    break
                target.write(block)
except (OSError, ValueError, zipfile.BadZipFile, RuntimeError) as exc:
    print("android_build: cannot extract packaged JNI library: " + str(exc), file=sys.stderr)
    sys.exit(1)
PYJNI
    then return 1; fi
    if ! header=$("$(llvm_bin llvm-readelf)" -h "$lib"); then
        say "cannot inspect packaged JNI ELF in $1"
        return 1
    fi
    if ! grep -Eq 'Class: +ELF64' <<<"$header" || ! grep -Eq 'Machine: +AArch64' <<<"$header" ||
       ! grep -Eq 'Type: +DYN' <<<"$header"; then
        say "packaged JNI library is not an ELF64 AArch64 shared ELF: $1"
        return 1
    fi
    if ! symbols=$("$(llvm_bin llvm-nm)" -D --defined-only "$lib"); then
        say "cannot read packaged JNI exports in $1"
        return 1
    fi
    if ! awk '$2 == "T" && $3 == "Java_ggtts_Native_renderStreamEvidence" { found=1 } END { exit !found }' <<<"$symbols"; then
        say "$1 lacks defined JNI export Java_ggtts_Native_renderStreamEvidence"
        return 1
    fi
    say "$1 packages the AArch64 JNI evidence export"
)

# Refuse unless APK holds the Android library for arm64-v8a and the library's licence notices, and refuse any model
# file in it, by name or by content: an entry named like weights, or any entry that starts with GGUF's magic bytes.
check_apk() { # APK
    local entries models f missing=""
    entries=$(zip_entries "$1")
    models=$(grep -iE '\.(gguf|safetensors|bin|pt|onnx)$' <<<"$entries" || true)
    models="$models $(python3 -c 'import sys, zipfile
z = zipfile.ZipFile(sys.argv[1])
print(" ".join(i.filename for i in z.infolist() if not i.is_dir() and z.open(i).read(4) == b"GGUF"))' "$1")"
    if [ -n "${models// /}" ]; then
        say "$1 carries model files: $(tr '\n' ' ' <<<"$models")"
        return 1
    fi
    # An APK from a CPU-variant build (it packs any of ggml's shared libraries) must pack ggml, ggml-base and the
    # baseline, dot-product and int8-matrix variants: the library does not load without the first two, and a phone
    # falls back to slower code without the others.
    local ggml_needed="" litert_needed=""
    # A build with `litert` must pack LiteRT's runtime and its GPU accelerator, or load.codec_runtime litert-cpu or
    # litert-gpu fails on the phone.
    if litert_built; then litert_needed="lib/arm64-v8a/libLiteRt.so lib/arm64-v8a/libLiteRtClGlAccelerator.so"; fi
    if grep -q '^lib/arm64-v8a/libggml.*\.so$' <<<"$entries"; then
        ggml_needed="libggml.so libggml-base.so libggml-cpu-android_armv8.0_1.so libggml-cpu-android_armv8.2_1.so
                     libggml-cpu-android_armv8.6_1.so"
    fi
    for f in lib/arm64-v8a/libggtts_ffi.so $litert_needed $notice_files $(for l in $ggml_needed; do echo "lib/arm64-v8a/$l"; done); do
        grep -qx "$f" <<<"$entries" || missing="$missing $f"
    done
    if [ -n "$missing" ]; then
        say "$1 lacks:$missing"
        return 1
    fi
    check_apk_evidence_jni "$1" || return 1
    say "$1 holds lib/arm64-v8a/libggtts_ffi.so and the licence notices, and no model file"
}

# Refuse a manifest that asks for the internet permission. The demo's privacy statement says it collects no data
# because it cannot send any; this holds it to the merged manifest (the APK's, dependencies included), parsed as XML,
# so a comment naming the permission does not trip it and a dependency that adds it does.
check_permissions() { # MANIFEST
    python3 - "$1" <<'PY'
import sys
import xml.etree.ElementTree as ET
NAME = "{http://schemas.android.com/apk/res/android}name"
root = ET.parse(sys.argv[1]).getroot()
asked = [e.get(NAME) for tag in ("uses-permission", "uses-permission-sdk-23") for e in root.iter(tag)]
if "android.permission.INTERNET" in asked:
    print(f"android_build: {sys.argv[1]} asks for android.permission.INTERNET; the privacy statement says it does not",
          file=sys.stderr)
    sys.exit(1)
print(f"android_build: {sys.argv[1]} asks for no internet permission ({len(asked)} permissions)")
PY
}

# A copy of zip IN at OUT with ENTRY removed (MODE drop) or added with GGUF's magic bytes (MODE add); with MODE
# drop-jar, ENTRY is removed from the classes.jar inside IN. The planted cases below.
plant_zip() { # MODE IN OUT ENTRY
    python3 - "$@" <<'EOF'
import io, sys, zipfile
mode, src, dst, entry = sys.argv[1:5]
replacement = sys.argv[5] if len(sys.argv) > 5 else None

def without(data, name):
    out = io.BytesIO()
    with zipfile.ZipFile(io.BytesIO(data)) as zin, zipfile.ZipFile(out, "w") as zout:
        for item in zin.infolist():
            if item.filename != name:
                zout.writestr(item, zin.read(item.filename))
    return out.getvalue()

with zipfile.ZipFile(src) as zin, zipfile.ZipFile(dst, "w") as zout:
    for item in zin.infolist():
        data = zin.read(item.filename)
        if mode == "drop" and item.filename == entry:
            continue
        if mode == "replace" and item.filename == entry:
            with open(replacement, "rb") as f:
                data = f.read()
        if mode == "drop-jar" and item.filename == "classes.jar":
            data = without(data, entry)
        zout.writestr(item, data)
    if mode == "add":
        zout.writestr(entry, b"GGUF planted")
EOF
}

# The licence notices and build record the AAR carries as Java resources under META-INF/ggtts/ (so they also reach
# every APK that uses it).
notice_files="META-INF/ggtts/LICENSE META-INF/ggtts/THIRD_PARTY.md META-INF/ggtts/BUILDINFO.json
META-INF/ggtts/licenses/Apache-2.0.txt META-INF/ggtts/licenses/ggml-LICENSE.txt
META-INF/ggtts/licenses/android-crates.txt META-INF/ggtts/licenses/libc++-LICENSE.txt"
if litert_built; then
    notice_files="$notice_files META-INF/ggtts/licenses/LiteRT-LICENSE.txt
META-INF/ggtts/licenses/LiteRT-THIRD_PARTY_NOTICE.txt"
fi

# Write DIR/META-INF/ggtts: ggtts's licence and THIRD_PARTY.md, the licences of ggml, of every Rust crate linked into
# LIB (licenses/android-crates.txt, checked against Cargo.lock first) and of the NDK's libc++, and the build record.
notices() { # DIR LIB
    local d="$1/META-INF/ggtts" llvm version
    python3 "$root/scripts/third_party_notices.py" --check-android >&2 \
        || { say "the Android library's licence notices are incomplete"; return 1; }
    rm -rf "$1"
    mkdir -p "$d/licenses"
    cp "$root/LICENSE" "$root/THIRD_PARTY.md" "$d/"
    cp "$root/licenses/Apache-2.0.txt" "$root/licenses/ggml-LICENSE.txt" "$root/licenses/android-crates.txt" \
        "$d/licenses/"
    # libLiteRt.so's licence and the notices of what it bundles, as its AAR carries them.
    if litert_built; then
        local lr
        lr=$(bash "$root/scripts/litert_runtime.sh" dir)
        cp "$lr/LICENSE" "$d/licenses/LiteRT-LICENSE.txt"
        cp "$lr/THIRD_PARTY_NOTICE.txt" "$d/licenses/LiteRT-THIRD_PARTY_NOTICE.txt"
    fi
    # libc++_shared.so is LLVM's libc++, built by the NDK: its licence is the LLVM block of the NDK's own notice.
    llvm=$(awk '/^The LLVM Project is under the Apache License v2.0 with LLVM Exceptions:/ { on = 1 }
                on && /^Software from third parties included in the LLVM Project/ { exit }
                on { print }' "${ANDROID_NDK_HOME:?}/NOTICE.toolchain" | sed '$d')
    if [ -z "$llvm" ] || ! grep -q 'LLVM Exceptions to the Apache 2.0 License' <<<"$llvm"; then
        say "no LLVM licence in $ANDROID_NDK_HOME/NOTICE.toolchain for libc++_shared.so"
        return 1
    fi
    { echo "libc++_shared.so is libc++ from the LLVM Project, as built by the Android NDK $(basename "$ANDROID_NDK_HOME")."
      echo "Its licence, from the NDK's NOTICE.toolchain:"
      echo
      echo "$llvm"; } > "$d/licenses/libc++-LICENSE.txt"
    version=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' "$root/Cargo.toml")
    # ggtts_commit is what was built. On a pull request, CI builds its merge into the base, so the record also names
    # the pull request's head, read from the event GitHub Actions describes the run with (empty elsewhere).
    local pr_head
    pr_head=$(python3 -c 'import json, os
p = os.environ.get("GITHUB_EVENT_PATH")
print(json.load(open(p)).get("pull_request", {}).get("head", {}).get("sha", "") if p and os.path.isfile(p) else "")')
    cat > "$d/BUILDINFO.json" <<EOF
{
  "artifact": "ggtts Android library (AAR)",
  "version": "$version",
  "ggtts_commit": "$(git -C "$root" rev-parse HEAD)",
  "pull_request_head": "$pr_head",
  "ggml_commit": "$(pin)",
  "ggml_describe": "$(sed -n 's/^ *pub const DESCRIBE: &str = "\(.*\)";$/\1/p' "$root/crates/ggtts-core/src/lib.rs")",
  "rustc": "$(rustc -V)",
  "target": "$target",
  "abi": "arm64-v8a",
  "min_sdk": $api,
  "ndk": "$(basename "$ANDROID_NDK_HOME")",
  "cargo_features": "$ffi_features",
  "litert": "$(if litert_built; then bash "$root/scripts/litert_runtime.sh" version; fi)",
  "features": $(features_json "$(kernel_lib "$2" "$root/target")" "$ffi_features"),
  "cpu_variants": $(variants_json "$(ggml_dir "$root/target")"),
  "libraries": [$(cd "$root/target/android-jniLibs/arm64-v8a" && ls *.so | sed 's/.*/"&"/' | paste -sd, - | sed 's/,/, /g')],
  "stripped": "both libraries are stripped of debug symbols when packed; libggtts_ffi.so with its symbols is symbols/arm64-v8a/libggtts_ffi.so beside the AAR in the build's output"
}
EOF
    python3 -c 'import json, sys; json.load(open(sys.argv[1]))' "$d/BUILDINFO.json"
}

# A pinned Gradle, downloaded once into a cache and checked against its sha256 before it is used.
gradle_bin() {
    local home=${GGTTS_GRADLE_HOME:-${XDG_CACHE_HOME:-$HOME/.cache}/ggtts-gradle}
    local dir="$home/gradle-$gradle_version" zip
    if [ ! -x "$dir/bin/gradle" ]; then
        mkdir -p "$home"
        zip="$home/gradle-$gradle_version-bin.zip"
        curl -fsSL -o "$zip.part" "https://services.gradle.org/distributions/gradle-$gradle_version-bin.zip"
        if ! echo "$gradle_sha256  $zip.part" | sha256sum -c --quiet - >&2; then
            say "the Gradle $gradle_version download does not match its pinned sha256"
            return 1
        fi
        mv "$zip.part" "$zip"
        (cd "$home" && unzip -q -o "$zip")
    fi
    echo "$dir/bin/gradle"
}

app() { # OUT_DIR
    local out=${1:?app OUT_DIR} tdir="$root/target"
    mkdir -p "$out"
    cargo_ndk "$tdir" ggtts-ffi "$ffi_features"
    local lib="$tdir/$target/release/libggtts_ffi.so"
    check_neon "$(kernel_lib "$lib" "$tdir")"
    if [ -d "$(ggml_dir "$tdir")" ]; then check_variants "$(ggml_dir "$tdir")"; fi
    if ! "$(llvm_bin llvm-nm)" -D --defined-only "$lib" | grep -q ' Java_ggtts_Native_loadWithModels$'; then
        say "$lib does not export the JNI entry points"
        return 1
    fi
    local jni="$tdir/android-jniLibs"
    rm -rf "$jni"
    mkdir -p "$jni/arm64-v8a"
    cp "$lib" "$jni/arm64-v8a/"
    ship_ggml "$tdir" "$jni/arm64-v8a" > /dev/null
    ship_libs "$lib" "$jni/arm64-v8a" > /dev/null
    if litert_built; then
        local lr
        lr=$(bash "$root/scripts/litert_runtime.sh" dir)
        cp "$lr/arm64-v8a/libLiteRt.so" "$lr/arm64-v8a/libLiteRtClGlAccelerator.so" "$jni/arm64-v8a/"
    fi
    check_align "$jni"/arm64-v8a/*.so
    local meta="$tdir/android-meta"
    notices "$meta" "$lib"
    # Gradle strips the packed libraries; keep this one's symbols beside the AAR, for reading a native crash.
    mkdir -p "$out/symbols/arm64-v8a"
    cp "$lib" "$out/symbols/arm64-v8a/"

    # Gradle 8.11 runs on JDK 17 to 23. A runner may default to a newer one (GitHub's ubuntu-latest has 25, which
    # fails with nothing but its version number), so take its JDK 17 when it names one.
    export JAVA_HOME=${JAVA_HOME_17_X64:-${JAVA_HOME:?set JAVA_HOME to a JDK 17 to 23}}
    local major
    major=$("$JAVA_HOME/bin/java" -XshowSettings:properties -version 2>&1 | sed -n 's/^ *java.specification.version = //p')
    if [ "${major:-0}" -lt 17 ] || [ "${major:-0}" -gt 23 ]; then
        say "JAVA_HOME ($JAVA_HOME) is Java ${major:-unknown}; Gradle $gradle_version needs 17 to 23"
        return 1
    fi
    local gradle
    gradle=$(gradle_bin)
    export ANDROID_HOME=${ANDROID_HOME:-${ANDROID_SDK_ROOT:?set ANDROID_HOME or ANDROID_SDK_ROOT}}
    # The library's release AAR, the demo's debug APK (debug-signed, so it installs with adb), and the demo's JVM tests
    # (its error path, against a fake binding).
    "$gradle" --no-daemon --console=plain -p "$root/android" -Pggtts.jniLibs="$jni" -Pggtts.meta="$meta" \
        :ggtts:assembleRelease :demo:assembleDebug :system:testDebugUnitTest :demo:testDebugUnitTest
    cp "$root/android/ggtts/build/outputs/aar/ggtts-release.aar" "$out/ggtts.aar"
    cp "$root/android/demo/build/outputs/apk/debug/demo-debug.apk" "$out/ggtts-demo-debug.apk"
    check_aar "$out/ggtts.aar"
    check_apk "$out/ggtts-demo-debug.apk"
    python3 "$root/scripts/test_android_apk_evidence.py" -v
    local merged
    merged=$(find "$root/android/demo/build/intermediates" -path '*merged_manifest*debug*' -name AndroidManifest.xml | head -1)
    [ -n "$merged" ] || { say "no merged manifest under android/demo/build/intermediates"; return 1; }
    check_permissions "$merged"

    # Planted: each check must refuse what it exists to refuse.
    local p="$tdir/android-planted"
    mkdir -p "$p"
    plant_zip drop "$out/ggtts.aar" "$p/no-lib.aar" jni/arm64-v8a/libggtts_ffi.so
    if check_aar "$p/no-lib.aar" 2>/dev/null; then say "planted: an AAR without libggtts_ffi.so passed"; return 1; fi
    plant_zip drop-jar "$out/ggtts.aar" "$p/no-notice.aar" META-INF/ggtts/licenses/android-crates.txt
    if check_aar "$p/no-notice.aar" 2>/dev/null; then say "planted: an AAR without its crate notices passed"; return 1; fi
    if litert_built; then
        plant_zip drop "$out/ggtts-demo-debug.apk" "$p/no-litert.apk" lib/arm64-v8a/libLiteRt.so
        if check_apk "$p/no-litert.apk" 2>/dev/null; then say "planted: an APK without libLiteRt.so passed"; return 1; fi
        plant_zip drop "$out/ggtts-demo-debug.apk" "$p/no-litert-gpu.apk" lib/arm64-v8a/libLiteRtClGlAccelerator.so
        if check_apk "$p/no-litert-gpu.apk" 2>/dev/null; then
            say "planted: an APK without libLiteRtClGlAccelerator.so passed"
            return 1
        fi
    fi
    plant_zip add "$out/ggtts-demo-debug.apk" "$p/with-model.apk" assets/model.gguf
    if check_apk "$p/with-model.apk" 2>/dev/null; then say "planted: an APK carrying a .gguf passed"; return 1; fi
    plant_zip add "$out/ggtts-demo-debug.apk" "$p/with-renamed-model.apk" assets/voice.dat
    if check_apk "$p/with-renamed-model.apk" 2>/dev/null; then
        say "planted: an APK carrying a GGUF under another name passed"
        return 1
    fi
    # A valid arm64 JNI library with an older entry point but no evidence entry point.
    echo 'void Java_ggtts_Native_loadWithModels(void) {}' > "$p/no-evidence.c"
    "$(llvm_bin clang)" --target="$target$api" -shared -nostdlib -o "$p/no-evidence.so" "$p/no-evidence.c"
    plant_zip replace "$out/ggtts-demo-debug.apk" "$p/no-evidence.apk" \
        lib/arm64-v8a/libggtts_ffi.so "$p/no-evidence.so"
    if check_apk "$p/no-evidence.apk" 2>"$p/no-evidence.err"; then
        say "planted: an APK without the JNI evidence export passed"
        return 1
    fi
    grep -Fq 'lacks defined JNI export Java_ggtts_Native_renderStreamEvidence' "$p/no-evidence.err" || {
        cat "$p/no-evidence.err" >&2
        say "planted APK was refused for the wrong reason"
        return 1
    }
    sed 's#<application#<uses-permission android:name="android.permission.INTERNET" />\n    <application#' "$merged" > "$p/internet.xml"
    if check_permissions "$p/internet.xml" 2>/dev/null; then say "planted: a manifest asking for INTERNET passed"; return 1; fi
    sed 's#<application#<!-- not android.permission.INTERNET -->\n    <application#' "$merged" > "$p/comment.xml"
    check_permissions "$p/comment.xml" >/dev/null || { say "planted: a comment naming INTERNET was refused"; return 1; }
    echo 'int ggtts_planted(void) { return 0; }' > "$p/planted.c"
    "$(llvm_bin clang)" --target="$target$api" -shared -Wl,-z,max-page-size=4096 -o "$p/lib4k.so" "$p/planted.c"
    if check_align "$p/lib4k.so" 2>/dev/null; then say "planted: a 4 KB-aligned library passed"; return 1; fi
    if [ -d "$(ggml_dir "$tdir")" ]; then
        # A variant set whose int8-matrix variant is really the baseline code, and one missing a variant.
        rm -rf "$p/variants" && mkdir -p "$p/variants" && cp "$(ggml_dir "$tdir")"/libggml-cpu-*.so "$p/variants/"
        cp "$p/variants/libggml-cpu-android_armv8.0_1.so" "$p/variants/libggml-cpu-android_armv8.6_1.so"
        if check_variants "$p/variants" 2>/dev/null; then say "planted: an armv8.6 variant without smmla passed"; return 1; fi
        rm "$p/variants/libggml-cpu-android_armv8.6_1.so"
        if check_variants "$p/variants" 2>/dev/null; then say "planted: a set without armv8.6 passed"; return 1; fi
        plant_zip drop "$out/ggtts-demo-debug.apk" "$p/no-variant.apk" lib/arm64-v8a/libggml-cpu-android_armv8.6_1.so
        if check_apk "$p/no-variant.apk" 2>/dev/null; then say "planted: an APK without a CPU variant passed"; return 1; fi
        say "planted: a variant without its instructions, a set missing a variant and an APK missing one are refused"
    fi
    say "planted: an AAR without the library, an AAR without its notices, an APK with a .gguf, an APK with GGUF bytes" \
        "under another name, a manifest asking for INTERNET and a 4 KB-aligned library are all refused (a comment" \
        "naming INTERNET is not)"
    if litert_built; then say "planted: an APK without libLiteRt.so, and one without libLiteRtClGlAccelerator.so, are refused"; fi
    sample "$out" "$gradle" "$p"
    say "built $out/ggtts.aar, $out/ggtts-demo-debug.apk and $out/ggtts-sample-debug.apk"
}

# The sample app (android/sample), a Gradle project of its own, built against the AAR just made: the file a release
# publishes, so an AAR an app cannot be built with fails here.
sample() { # OUT_DIR GRADLE PLANTED_DIR
    local aar merged dir="$root/android/sample"
    aar="$(cd "$1" && pwd)/ggtts.aar"
    "$2" --no-daemon --console=plain -p "$dir" -Pggtts.aar="$aar" assembleDebug
    cp "$dir/build/outputs/apk/debug/ggtts-sample-debug.apk" "$1/ggtts-sample-debug.apk"
    check_apk "$1/ggtts-sample-debug.apk"
    merged=$(find "$dir/build/intermediates" -path '*merged_manifest*debug*' -name AndroidManifest.xml | head -1)
    [ -n "$merged" ] || { say "no merged manifest under android/sample/build/intermediates"; return 1; }
    check_permissions "$merged"
    # Planted: the sample must not build without the AAR, or with one that lost its library ($3/no-lib.aar, from app).
    if "$2" --no-daemon --console=plain -p "$dir" -Pggtts.aar="$3/absent.aar" assembleDebug > "$3/sample.log" 2>&1; then
        say "planted: the sample built with no AAR"
        return 1
    fi
    grep -Fq 'no ggtts AAR at' "$3/sample.log" || { cat "$3/sample.log" >&2; say "planted: refused for the wrong reason"; return 1; }
    if "$2" --no-daemon --console=plain -p "$dir" -Pggtts.aar="$(cd "$3" && pwd)/no-lib.aar" assembleDebug > "$3/sample.log" 2>&1; then
        say "planted: the sample built with an AAR that has no library"
        return 1
    fi
    grep -Fq 'it has no jni/arm64-v8a/libggtts_ffi.so' "$3/sample.log" || { cat "$3/sample.log" >&2; say "planted: refused for the wrong reason"; return 1; }
    say "planted: the sample is refused with no AAR, and with an AAR that has no library"
}

build() { # OUT_DIR
    local out=${1:-dist/android-arm64}
    check_pin "$(pin)"
    cargo_build "$root/target"
    local bin="$root/target/$target/release/ggtts-render"
    check_neon "$(kernel_lib "$bin" "$root/target")"
    if [ -d "$(ggml_dir "$root/target")" ]; then check_variants "$(ggml_dir "$root/target")"; fi
    check_align "$bin"
    mkdir -p "$out"
    cp "$bin" "$out/"
    local shipped ggml_libs
    ggml_libs=$(ship_ggml "$root/target" "$out")
    [ -z "$ggml_libs" ] || check_align $(for l in $ggml_libs; do echo "$out/$l"; done)
    shipped=$(ship_libs "$bin" "$out")
    shipped="$shipped $ggml_libs"
    shipped=$(tr ' ' '\n' <<<"$shipped" | sort -u | tr '\n' ' ')
    local commit describe
    commit=$(pin)
    describe=$(sed -n 's/^ *pub const DESCRIBE: &str = "\(.*\)";$/\1/p' "$root/crates/ggtts-core/src/lib.rs")
    cat > "$out/BUILDINFO.json" <<EOF
{
  "ggtts_commit": "$(git -C "$root" rev-parse HEAD)",
  "ggml_commit": "$commit",
  "ggml_describe": "$describe",
  "rustc": "$(rustc -V)",
  "target": "$target",
  "android_api": $api,
  "ndk": "$(basename "$ANDROID_NDK_HOME")",
  "cargo_features": "$features",
  "features": $(features_json "$(kernel_lib "$bin" "$root/target")"),
  "cpu_variants": $(variants_json "$(ggml_dir "$root/target")"),
  "ships": [$(for l in $shipped; do printf '"%s",' "$l"; done | sed 's/,$//')]
}
EOF
    cat "$out/BUILDINFO.json" >&2
    say "built $out"
    app "$out"
}

case "${1:-}" in
    build) build "${2:-}" ;;
    app) app "${2:-}" ;;
    cargo-build) cargo_build "$2" ;;
    check-pin) check_pin "$2" ;;
    check-neon) check_neon "$2" ;;
    check-variants) check_variants "$2" ;;
    check-align) shift; check_align "$@" ;;
    check-aar) check_aar "$2" ;;
    check-apk) check_apk "$2" ;;
    *) echo "usage: $0 build [OUT_DIR] | app OUT_DIR | cargo-build TARGET_DIR | check-pin PIN | check-neon BIN" \
            "| check-variants DIR | check-align FILE... | check-aar AAR | check-apk APK" >&2; exit 2 ;;
esac
